//! Local owner-startup observation, not proof of ownership or responsiveness.
use super::{StartupProgress, StartupStage};
use crate::protocol::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

const FILE: &str = "startup-stage.json";
const MAX_RECORD_BYTES: u64 = 512;
type StartTime = chrono::DateTime<chrono::Utc>;

// None means the PID is gone or its process has exited. An error means the
// system did not let us establish a start time; this is not proof of exit.
#[cfg(target_os = "linux")]
fn process_start(pid: u32) -> io::Result<Option<StartTime>> {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut fields = stat
        .rsplit_once(") ")
        .ok_or_else(invalid)?
        .1
        .split_whitespace();
    if matches!(fields.next(), Some("Z" | "X")) {
        return Ok(None);
    }
    let ticks: u64 = fields
        .nth(18)
        .and_then(|value| value.parse().ok())
        .ok_or_else(invalid)?;
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .ok()
        .filter(|&n| n != 0)
        .ok_or_else(invalid)?;
    let boot: i64 = std::fs::read_to_string("/proc/stat")?
        .lines()
        .find_map(|line| line.strip_prefix("btime ")?.parse().ok())
        .ok_or_else(invalid)?;
    let seconds = boot
        .checked_add(i64::try_from(ticks / hz).map_err(|_| invalid())?)
        .ok_or_else(invalid)?;
    let nanos = (ticks % hz * 1_000_000_000 / hz) as u32;
    StartTime::from_timestamp(seconds, nanos)
        .map(Some)
        .ok_or_else(invalid)
}

#[cfg(target_os = "macos")]
fn process_start(pid: u32) -> io::Result<Option<StartTime>> {
    let pid = i32::try_from(pid).map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    let info = unsafe { info.assume_init() };
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    StartTime::from_timestamp(
        info.pbi_start_tvsec as i64,
        info.pbi_start_tvusec as u32 * 1000,
    )
    .map(Some)
    .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[cfg(windows)]
fn process_start(pid: u32) -> io::Result<Option<StartTime>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::SYNCHRONIZE,
        System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
        },
    };
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
        WAIT_OBJECT_0 => return Ok(None),
        WAIT_TIMEOUT => {}
        _ => return Err(io::Error::last_os_error()),
    }
    // FILETIME counts 100 ns ticks since 1601-01-01 UTC.
    let ticks = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
    let ticks = ticks
        .checked_sub(116_444_736_000_000_000)
        .ok_or(io::ErrorKind::InvalidData)?;
    StartTime::from_timestamp(
        (ticks / 10_000_000) as i64,
        (ticks % 10_000_000) as u32 * 100,
    )
    .map(Some)
    .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn process_start(_: u32) -> io::Result<Option<StartTime>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    stage: StartupStage,
    pid: u32,
    started_at: StartTime,
}

#[derive(Serialize)]
pub struct Observation {
    #[serde(flatten)]
    record: Record,
    process_running: Option<bool>,
}

impl Observation {
    pub fn attach_to(&self, error: &mut ApiError) {
        let details = error.details.get_or_insert_with(|| json!({}));
        if !details.is_object() {
            *details = json!({"cause_details": details.take()});
        }
        details["last_startup_record"] = json!(self);
    }
}

pub(crate) fn present_last_record(error: &mut ApiError, observation: Observation) {
    let record = &observation.record;
    let stage = json!(record.stage);
    let stage = stage.as_str().unwrap_or_default();
    let process = match observation.process_running {
        Some(true) => "PID and start time match a running process",
        Some(false) => "the recorded process is no longer running",
        None => "could not verify whether the recorded process is running",
    };
    error.message.push_str(&format!(
        "\nLast startup record: PID {}, started at {}, stage {stage}; {process}. This does not identify the lock holder.",
        record.pid, record.started_at
    ));
    observation.attach_to(error);
    if observation.process_running == Some(true)
        && error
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
    pub(super) fn start(directory: PathBuf, instance: uuid::Uuid) -> Self {
        let (wake, receive) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None));
        let slot = pending.clone();
        let _ = std::thread::Builder::new()
            .name("shellboy-startup-stage".into())
            .spawn(move || {
                let pid = std::process::id();
                let Ok(Some(started_at)) = process_start(pid) else {
                    return;
                };
                while receive.recv().is_ok() {
                    let stage = slot.lock().expect("stage slot is available").take();
                    if let Some(stage) = stage {
                        let _ = publish(
                            &directory,
                            instance,
                            Record {
                                stage,
                                pid,
                                started_at,
                            },
                        );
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

fn publish(directory: &Path, instance: uuid::Uuid, record: Record) -> io::Result<()> {
    let mut output = crate::atomic_file::AtomicFile::new(
        directory.join(format!("startup-stage-{instance}.tmp")),
        true,
    )?;
    output.file().write_all(&serde_json::to_vec(&record)?)?;
    output.publish_snapshot(&directory.join(FILE))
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
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.pid != 0).then_some(record)
}

/// Read the last completed startup record without contacting the owner.
pub async fn read(directory: &Path) -> Option<Observation> {
    let directory = directory.to_owned();
    tokio::task::spawn_blocking(move || {
        let record = read_snapshot(&directory)?;
        let process_running = process_start(record.pid)
            .ok()
            .map(|start| start == Some(record.started_at));
        Some(Observation {
            record,
            process_running,
        })
    })
    .await
    .ok()?
}
