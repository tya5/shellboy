//! Local owner-startup observation, not an endpoint or liveness signal.
use super::{StartupProgress, StartupStage};
use crate::protocol::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, mpsc},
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
    stage: StartupStage,
    pid: u32,
    started_at: String,
}

pub(crate) fn add_last_record(mut error: ApiError, record: Record) -> ApiError {
    let stage = json!(record.stage);
    let stage = stage.as_str().unwrap_or_default();
    error.message.push_str(&format!(
        "\nLast startup record: PID {}, started at {}, stage {stage}. This record does not verify who holds the lock.",
        record.pid, record.started_at
    ));
    error.details.get_or_insert_with(|| json!({}))["last_startup_record"] = json!(record);
    if error
        .details
        .as_ref()
        .and_then(|details| details["reason"].as_str())
        == Some("owner_lock_held")
    {
        error.hint = Some("In Task Manager or your system process viewer, confirm that the recorded PID and start time match an unresponsive Shellboy process before ending it and reopening Shellboy.".into());
    }
    error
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
    pending: Arc<Mutex<Option<Update>>>,
    wake: mpsc::SyncSender<()>,
}

enum Update {
    Stage(StartupStage),
    Clear(tokio::sync::oneshot::Sender<()>),
}

impl Writer {
    pub(super) fn start(directory: PathBuf, lock: Arc<super::OwnerLock>) -> Self {
        let (wake, receive) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None));
        let slot = pending.clone();
        let _ = std::thread::Builder::new()
            .name("shellboy-startup-stage".into())
            .spawn(move || {
                // Serialize with the next owner's writer, including during cleanup.
                let _lock = lock;
                while receive.recv().is_ok() {
                    let update = slot.lock().expect("stage slot is available").take();
                    match update {
                        Some(Update::Stage(stage)) => publish(&directory, stage),
                        Some(Update::Clear(done)) => {
                            let _ = remove_if_present(&directory.join(FILE));
                            drop(_lock);
                            let _ = done.send(());
                            break;
                        }
                        None => {}
                    }
                }
            });
        Self { pending, wake }
    }

    fn submit(&self, update: Update) {
        let mut pending = self.pending.lock().expect("stage slot is available");
        if matches!(
            self.wake.try_send(()),
            Err(mpsc::TrySendError::Disconnected(()))
        ) {
            return;
        }
        *pending = Some(update);
    }

    pub(crate) fn record(&self, stage: StartupStage) {
        self.submit(Update::Stage(stage));
    }

    pub(super) async fn clear(&self) {
        let (done, cleared) = tokio::sync::oneshot::channel();
        self.submit(Update::Clear(done));
        let _ = cleared.await;
    }
}

fn publish(directory: &Path, stage: StartupStage) {
    let Some(started_at) = mark_start() else {
        return;
    };
    let _ = (|| -> io::Result<()> {
        let temporary = directory.join("startup-stage.tmp");
        remove_if_present(&temporary)?;
        let bytes = serde_json::to_vec(&Record {
            stage,
            pid: std::process::id(),
            started_at: started_at.to_owned(),
        })?;
        let mut output = crate::atomic_file::AtomicFile::new(temporary, true)?;
        output.file().write_all(&bytes)?;
        output.publish_snapshot(&directory.join(FILE))
    })();
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Sample once without postponing the outcome of the readiness probe.
pub(crate) async fn observe_while<T>(
    directory: &Path,
    work: impl std::future::Future<Output = T>,
) -> (T, Option<Record>) {
    tokio::pin!(work);
    tokio::select! { biased;
        result = &mut work => (result, None),
        record = read(directory) => (work.await, record),
    }
}

/// Read the last startup record without connecting or opening the database.
pub async fn read(directory: &Path) -> Option<Record> {
    let path = directory.join(FILE);
    tokio::task::spawn_blocking(move || {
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
            options.custom_flags(
                windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
            );
        }
        let file = options.open(path).ok()?;
        let metadata = file.metadata().ok()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes()
                & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                != 0
            {
                return None;
            }
        }
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > MAX_RECORD_BYTES
        {
            return None;
        }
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
    })
    .await
    .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_stage_migration_crash_child() {
        let Some(directory) = std::env::var_os("SB_STARTUP_STAGE_CRASH_FIXTURE") else {
            return;
        };
        let directory = PathBuf::from(directory);
        let _owner = super::super::OwnerLock::acquire(&directory).unwrap();
        publish(&directory, StartupStage::DatabaseMigration);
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
