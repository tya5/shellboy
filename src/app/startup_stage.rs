//! Local owner-startup observation, not an endpoint or liveness signal.
use super::{StartupProgress, StartupStage};
use crate::protocol::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const FILE: &str = "startup-stage.json";
const MAX_RECORD_BYTES: u64 = 512;
static STARTED_AT: OnceLock<Option<String>> = OnceLock::new();

pub(super) fn mark_start() -> Option<&'static str> {
    STARTED_AT.get_or_init(writer_started_at).as_deref()
}

#[cfg(not(windows))]
fn writer_started_at() -> Option<String> {
    Some(chrono::Utc::now().to_rfc3339())
}

#[cfg(windows)]
fn writer_started_at() -> Option<String> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return None;
    }
    // FILETIME counts 100 ns ticks since 1601-01-01 UTC.
    let ticks = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    let unix_ticks = ticks.checked_sub(116_444_736_000_000_000)?;
    let seconds = i64::try_from(unix_ticks / 10_000_000).ok()?;
    let nanos = (unix_ticks % 10_000_000) as u32 * 100;
    chrono::DateTime::from_timestamp(seconds, nanos).map(|time| time.to_rfc3339())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    instance: uuid::Uuid,
    stage: StartupStage,
    pid: u32,
    started_at: String,
}

impl Record {
    pub fn attach_to(&self, error: &mut ApiError) {
        let details = error.details.get_or_insert_with(|| json!({}));
        if !details.is_object() {
            *details = json!({"cause_details": details.take()});
        }
        details["last_startup_record"] = json!(self);
    }
}

pub(crate) fn present_last_record(error: &mut ApiError, record: Record) {
    let stage = json!(record.stage);
    let stage = stage.as_str().unwrap_or_default();
    error.message.push_str(&format!(
        "\nLast startup record: PID {}, started at {}, stage {stage}. This record does not verify who holds the lock.",
        record.pid, record.started_at
    ));
    record.attach_to(error);
    if error
        .details
        .as_ref()
        .and_then(|details| details["reason"].as_str())
        == Some("owner_lock_held")
    {
        error.hint = Some("In Task Manager or your system process viewer, confirm that the recorded PID and start time match an unresponsive Shellboy process before ending it and reopening Shellboy.".into());
    }
}

pub(crate) fn startup_context(
    profile: &crate::config::LoadedConfig,
    mut error: ApiError,
) -> ApiError {
    use std::fmt::Write as _;

    let data = profile.data_dir.display();
    let config = profile
        .config_path
        .as_deref()
        .map(|path| path.to_string_lossy());
    let log = profile.data_dir.join("logs").join("shellboy.log");
    let _ = write!(
        error.message,
        "\nData directory: {data}\nConfiguration: {}\nOwner startup log: {}",
        config.as_deref().unwrap_or("built-in defaults"),
        log.display()
    );
    let details = error.details.get_or_insert_with(|| json!({}));
    if !details.is_object() {
        *details = json!({"cause_details": details.take()});
    }
    details["data_dir"] = json!(profile.data_dir.to_string_lossy());
    details["config_path"] = json!(config);
    details["startup_log"] = json!(log.to_string_lossy());
    if error.hint.is_none() {
        error.hint =
            Some("Open the owner startup log shown above and check its latest entries.".into());
    }
    error
}

pub(crate) struct DbProgress {
    pub stages: Writer,
    pub watch: Option<tokio::sync::watch::Sender<StartupProgress>>,
}

#[derive(Clone)]
pub(crate) struct Writer {
    pending: Arc<Mutex<Option<StartupStage>>>,
    wake: mpsc::SyncSender<()>,
}

impl Writer {
    pub(super) fn start(directory: PathBuf, instance: uuid::Uuid, active: Arc<AtomicBool>) -> Self {
        let (wake, receive) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None));
        let slot = pending.clone();
        let _ = std::thread::Builder::new()
            .name("shellboy-startup-stage".into())
            .spawn(move || {
                while receive.recv().is_ok() {
                    let stage = slot.lock().expect("stage slot is available").take();
                    if let Some(stage) = stage {
                        let _ = publish(&directory, instance, &active, stage);
                    }
                }
            });
        Self { pending, wake }
    }

    pub(crate) fn record(&self, stage: StartupStage) {
        let mut pending = self.pending.lock().expect("stage slot is available");
        if matches!(
            self.wake.try_send(()),
            Err(mpsc::TrySendError::Disconnected(()))
        ) {
            return;
        }
        *pending = Some(stage);
    }
}

fn publish(
    directory: &Path,
    instance: uuid::Uuid,
    active: &AtomicBool,
    stage: StartupStage,
) -> io::Result<()> {
    if !active.load(Ordering::Acquire) {
        return Ok(());
    }
    let Some(started_at) = mark_start() else {
        return Ok(());
    };
    let previous = read_snapshot(directory).map(|record| record.instance);
    let record = Record {
        instance,
        stage,
        pid: std::process::id(),
        started_at: started_at.to_owned(),
    };
    let output = prepare(directory, &record)?;
    publish_prepared(directory, instance, active, previous, output)
}

fn prepare(directory: &Path, record: &Record) -> io::Result<crate::atomic_file::AtomicFile> {
    let mut output = crate::atomic_file::AtomicFile::new(
        directory.join(format!("startup-stage-{}.tmp", record.instance)),
        true,
    )?;
    output.file().write_all(&serde_json::to_vec(record)?)?;
    Ok(output)
}

fn publish_prepared(
    directory: &Path,
    instance: uuid::Uuid,
    active: &AtomicBool,
    previous: Option<uuid::Uuid>,
    output: crate::atomic_file::AtomicFile,
) -> io::Result<()> {
    let current = read_snapshot(directory).map(|record| record.instance);
    if current != previous && current.is_some_and(|other| other != instance) {
        return Ok(());
    }
    // Authorization is best effort: rename is atomic but is not a conditional rename.
    if active.load(Ordering::Acquire) {
        output.publish_snapshot(&directory.join(FILE))?;
    }
    Ok(())
}

fn open_record(directory: &Path) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(directory.join(FILE))?;
    let metadata = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn read_snapshot(directory: &Path) -> Option<Record> {
    let file = open_record(directory).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return None;
    }
    let mut record: Record = serde_json::from_slice(&bytes).ok()?;
    if record.pid == 0 {
        return None;
    }
    record.started_at = chrono::DateTime::parse_from_rfc3339(&record.started_at)
        .ok()?
        .to_utc()
        .to_rfc3339();
    Some(record)
}

/// Read the last completed startup record without contacting the owner.
pub async fn read(directory: &Path) -> Option<Record> {
    let directory = directory.to_owned();
    tokio::task::spawn_blocking(move || read_snapshot(&directory))
        .await
        .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_snapshot_neither_hides_the_published_record_nor_blocks_a_successor() {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let old = super::super::OwnerLock::acquire(dir).unwrap();
        let old_active = old.stage_active.clone();
        let old_instance = uuid::Uuid::new_v4();
        publish(dir, old_instance, &old_active, StartupStage::Database).unwrap();
        let late = prepare(
            dir,
            &Record {
                instance: old_instance,
                stage: StartupStage::DatabaseMigration,
                pid: std::process::id(),
                started_at: mark_start().unwrap().into(),
            },
        )
        .unwrap();
        assert!(matches!(
            read_snapshot(dir).unwrap().stage,
            StartupStage::Database
        ));
        drop(old);
        let next = super::super::OwnerLock::acquire(dir).unwrap();
        let successor = uuid::Uuid::new_v4();
        publish(dir, successor, &next.stage_active, StartupStage::Endpoint).unwrap();
        publish_prepared(dir, old_instance, &old_active, Some(old_instance), late).unwrap();
        assert_eq!(read_snapshot(dir).unwrap().instance, successor);
    }

    #[test]
    fn startup_stage_migration_crash_child() {
        let Some(directory) = std::env::var_os("SB_STARTUP_STAGE_CRASH_FIXTURE") else {
            return;
        };
        let directory = PathBuf::from(directory);
        let _owner = super::super::OwnerLock::acquire(&directory).unwrap();
        publish(
            &directory,
            uuid::Uuid::new_v4(),
            &_owner.stage_active,
            StartupStage::DatabaseMigration,
        )
        .unwrap();
        // Abrupt process exit bypasses lock and snapshot cleanup.
        std::process::exit(42);
    }

    #[tokio::test]
    async fn startup_stage_is_readable_after_mid_migration_exit() {
        let directory = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::startup_stage::tests::startup_stage_migration_crash_child",
            ])
            .env("SB_STARTUP_STAGE_CRASH_FIXTURE", directory.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(42), "{output:?}");
        assert_eq!(
            read(directory.path()).await.map(|record| record.stage),
            Some(StartupStage::DatabaseMigration)
        );
        assert!(!directory.path().join("endpoint.json").exists());
    }
}
