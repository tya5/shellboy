//! Data-directory ownership and asynchronous startup/shutdown.
mod boot_identity;
pub(crate) mod launch;
pub(crate) mod lock_holder;
mod retired_config;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod startup_crash_tests;
pub mod startup_stage;

use crate::shared::startup::{StartupProgress, StartupStage};
use crate::{
    config::{Config, LoadedConfig, PathEnvironment},
    protocol::{ApiError, ErrorCode, PROTOCOL_VERSION},
    storage::{DbWorker, StorageError},
};
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::fs::OpenOptions;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

pub fn storage_error(error: StorageError) -> ApiError {
    error.into_api_error()
}
fn io_error(error: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, error.to_string())
}

/// Shared with the DB OS thread. Its destructor unlocks only when both owner and
/// actual writer have released it; cancelling an observer does not release early.
pub struct OwnerLock {
    _file: File,
    marker: std::sync::Mutex<()>,
    #[cfg(unix)]
    directory: crate::storage::directory::Dir,
    #[cfg(windows)]
    directory: PathBuf,
}
impl Drop for OwnerLock {
    fn drop(&mut self) {
        // Closing only our descriptor can leave flock held by a fork/dup of
        // the same open-file description. The last legitimate owner releases
        // exclusion explicitly, after the DB writer has dropped its Arc too.
        let _ = unlock_owner_file(&self._file);
    }
}
const CLEAN_OWNER: &[u8] = b"shellboy-owner-clean-v1\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartupRecovery {
    Clean,
    Scoped,
    Full,
}

impl OwnerLock {
    pub(crate) fn begin_session(
        &self,
        mode: lock_holder::Mode,
    ) -> Result<StartupRecovery, ApiError> {
        use std::io::{Read, Seek, SeekFrom};
        let _marker = self.marker.lock().unwrap();
        let mut file = &self._file;
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        let mut previous = Vec::new();
        let readable = file.take(1025).read_to_end(&mut previous).is_ok();
        let recovery = if readable && previous == CLEAN_OWNER {
            StartupRecovery::Clean
        } else if readable
            && lock_holder::Holder::parse(&previous).is_some_and(|h| h.permits_scoped_recovery())
        {
            StartupRecovery::Scoped
        } else {
            StartupRecovery::Full
        };
        self.write_marker(
            &lock_holder::Holder::record(mode, recovery == StartupRecovery::Full),
            [
                "owner_begin_truncated",
                "owner_begin_written",
                "owner_begin_synced",
            ],
        )?;
        Ok(recovery)
    }

    pub(crate) fn require_full_verification(&self) -> Result<(), ApiError> {
        let _marker = self.marker.lock().unwrap();
        self.write_marker(
            &lock_holder::Holder::record(lock_holder::Mode::Serve, true),
            [
                "corruption_marker_truncated",
                "corruption_marker_written",
                "corruption_marker_synced",
            ],
        )
    }

    pub(crate) async fn persist_recovery_marker(
        self: &Arc<Self>,
        required: bool,
    ) -> Result<(), ApiError> {
        let owner = self.clone();
        tokio::task::spawn_blocking(move || {
            if required {
                owner.require_full_verification()
            } else {
                owner.allow_scoped_recovery()
            }
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Owner marker worker failed"))?
    }

    fn allow_scoped_recovery(&self) -> Result<(), ApiError> {
        let _marker = self.marker.lock().unwrap();
        self.write_marker(
            &lock_holder::Holder::record(lock_holder::Mode::Serve, false),
            [
                "verified_marker_truncated",
                "verified_marker_written",
                "verified_marker_synced",
            ],
        )
    }

    pub(crate) fn finish_session(&self) -> Result<(), ApiError> {
        let _marker = self.marker.lock().unwrap();
        self.write_marker(
            CLEAN_OWNER,
            [
                "clean_marker_truncated",
                "clean_marker_written",
                "clean_marker_synced",
            ],
        )
    }

    fn write_marker(&self, bytes: &[u8], _points: [&str; 3]) -> Result<(), ApiError> {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = &self._file;
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        file.set_len(0).map_err(io_error)?;
        #[cfg(test)]
        startup_crash_tests::crash_at(_points[0]);
        file.write_all(bytes).map_err(io_error)?;
        #[cfg(test)]
        startup_crash_tests::crash_at(_points[1]);
        file.sync_all().map_err(io_error)?;
        #[cfg(test)]
        startup_crash_tests::crash_at(_points[2]);
        Ok(())
    }

    /// Blocking file I/O: call from startup's file worker, never the UI thread.
    pub fn acquire(data_dir: &Path) -> Result<Arc<Self>, ApiError> {
        let lock = Self::acquire_file(data_dir)?;
        prepare_owner_directories(lock.resolved_directory(data_dir))?;
        Ok(lock)
    }

    pub(crate) fn resolved_directory<'a>(&'a self, _requested: &'a Path) -> &'a Path {
        #[cfg(windows)]
        return &self.directory;
        #[cfg(not(windows))]
        _requested
    }

    pub(crate) fn acquire_file(data_dir: &Path) -> Result<Arc<Self>, ApiError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(data_dir)
                .map_err(io_error)?;
            Self::acquire_existing(data_dir)
        }
        #[cfg(windows)]
        {
            let resolved = windows_data_dir(data_dir)?;
            let file = open_owner_lock(&resolved, true).map_err(io_error)?;
            Self::lock_file(&resolved, file)
        }
    }

    #[cfg(unix)]
    pub(crate) fn acquire_existing(data_dir: &Path) -> Result<Arc<Self>, ApiError> {
        let directory = crate::storage::directory::Dir::open(&data_dir.components().collect::<PathBuf>())
                .map_err(|error| {
                    ApiError::new(
                        ErrorCode::IoFailed,
                        "The data directory cannot be opened safely. The final path component must be a real directory you own, not a symlink.",
                    )
                    .hint("Use --data-dir to specify a real directory you own, and check its read and write permissions.")
                    .details(serde_json::json!({"component":"data_directory", "reason":"directory_open_failed", "os_error":error.raw_os_error(), "cause":error.to_string()}))
                })?;
        Self::lock_directory(data_dir, directory)
    }

    #[cfg(unix)]
    pub(crate) fn lock_directory(
        data_dir: &Path,
        mut directory: crate::storage::directory::Dir,
    ) -> Result<Arc<Self>, ApiError> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = directory.metadata().map_err(io_error)?;
        // Never chmod through a symlink or alter another user's directory.
        if !metadata.is_dir()
            || metadata.file_type().is_symlink()
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(ApiError::new(
                ErrorCode::IoFailed,
                "The data directory cannot be secured for private use. Use --data-dir to specify a real directory you own.",
            ));
        }
        if metadata.mode() & 0o7777 != 0o700 {
            directory
                .set_permissions(std::fs::Permissions::from_mode(0o700))
                .map_err(io_error)?;
        }
        let file = open_owner_lock_at(&directory, true).map_err(io_error)?;
        Self::lock_file(data_dir, file, directory)
    }

    #[cfg(unix)]
    pub(crate) fn directory(&self) -> &crate::storage::directory::Dir {
        &self.directory
    }

    #[cfg(windows)]
    pub(crate) fn lock_directory(
        directory: &crate::storage::directory::Dir,
    ) -> Result<Arc<Self>, ApiError> {
        let resolved = windows_data_dir(directory.path())?;
        let file = open_owner_lock(&resolved, true).map_err(io_error)?;
        Self::lock_file(&resolved, file)
    }

    #[cfg(unix)]
    pub(crate) fn lock_existing_directory(
        data_dir: &Path,
        directory: crate::storage::directory::Dir,
    ) -> Result<Arc<Self>, ApiError> {
        let file = open_owner_lock_at(&directory, false).map_err(io_error)?;
        Self::lock_file(data_dir, file, directory)
    }

    #[cfg(windows)]
    pub(crate) fn lock_existing_directory(
        directory: &crate::storage::directory::Dir,
    ) -> Result<Arc<Self>, ApiError> {
        let file = open_owner_lock(directory.path(), false).map_err(io_error)?;
        Self::lock_file(directory.path(), file)
    }

    fn lock_file(
        data_dir: &Path,
        file: File,
        #[cfg(unix)] directory: crate::storage::directory::Dir,
    ) -> Result<Arc<Self>, ApiError> {
        try_lock_owner_file(&file).map_err(|error| {
            if is_owner_lock_contended(&error) {
                crate::serve::owner_lock_refused(
                    data_dir,
                    ErrorCode::InvalidState,
                    lock_holder::Holder::read(&file).as_ref(),
                )
            } else {
                crate::serve::startup_diagnostic(
                    data_dir,
                    ErrorCode::InvalidState,
                    "owner_lock_unavailable",
                    "The selected owner lock could not be acquired",
                    "Check the selected data directory and its permissions.",
                )
            }
        })?;
        // Establish RAII ownership immediately after acquiring exclusion, so
        // a subsequent directory-setup failure also explicitly unlocks it.
        let owner = Arc::new(Self {
            _file: file,
            marker: std::sync::Mutex::new(()),
            #[cfg(unix)]
            directory,
            #[cfg(windows)]
            directory: data_dir.to_path_buf(),
        });
        Ok(owner)
    }
}

fn prepare_owner_directories(data_dir: &Path) -> Result<(), ApiError> {
    for relative in ["managed/clipboard", "tmp", "logs"] {
        std::fs::create_dir_all(data_dir.join(relative)).map_err(io_error)?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn try_lock_owner_file(file: &File) -> std::io::Result<()> {
    fs2::FileExt::try_lock_exclusive(file)
}

#[cfg(not(windows))]
pub(crate) fn unlock_owner_file(file: &File) -> std::io::Result<()> {
    fs2::FileExt::unlock(file)
}

#[cfg(windows)]
fn owner_lock_range() -> windows_sys::Win32::System::IO::OVERLAPPED {
    use windows_sys::Win32::System::IO::{OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0};
    // Leave the content readable, but overlap the previous full-file fs2 lock.
    OVERLAPPED {
        Anonymous: OVERLAPPED_0 {
            Anonymous: OVERLAPPED_0_0 {
                Offset: 0x40000000,
                OffsetHigh: 0,
            },
        },
        ..Default::default()
    }
}

#[cfg(windows)]
pub(crate) fn try_lock_owner_file(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
    };
    let mut range = owner_lock_range();
    // The handle and synchronous OVERLAPPED remain valid for the call.
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut range,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) fn unlock_owner_file(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::UnlockFileEx;
    let mut range = owner_lock_range();
    // Release the same byte on the same handle that acquired it.
    let ok = unsafe { UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut range) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn is_owner_lock_contended(error: &std::io::Error) -> bool {
    error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
}

/// Open the authority file without following a replaced lock path. When
/// probing, do not create the file or change its contents.
#[cfg(unix)]
pub(crate) fn open_owner_lock(data_dir: &Path, create: bool) -> std::io::Result<File> {
    open_owner_lock_at(&crate::storage::directory::Dir::open(data_dir)?, create)
}

#[cfg(unix)]
fn open_owner_lock_at(
    directory: &crate::storage::directory::Dir,
    create: bool,
) -> std::io::Result<File> {
    let flags = libc::O_RDWR | libc::O_NONBLOCK | if create { libc::O_CREAT } else { 0 };
    validate_owner_lock(directory.open_at(c"owner.lock", flags, 0o600)?)
}

#[cfg(windows)]
pub(crate) fn open_owner_lock(data_dir: &Path, create: bool) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    validate_owner_lock(
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)
            .open(data_dir.join("owner.lock"))?,
    )
}

fn validate_owner_lock(file: File) -> std::io::Result<File> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Owner lock is not a regular file",
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Owner lock is a reparse point",
            ));
        }
    }
    Ok(file)
}

#[cfg(windows)]
fn windows_data_dir(path: &Path) -> Result<PathBuf, ApiError> {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    fn check_local(path: &Path) -> Result<(), ApiError> {
        let remote = match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    let root = [u16::from(drive), b':' as u16, b'\\' as u16, 0];
                    // DRIVE_REMOTE (Win32): includes paths using mapped drive letters.
                    unsafe { GetDriveTypeW(root.as_ptr()) == 4 }
                }
                _ => false,
            },
            _ => false,
        };
        if remote {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "SQLite WAL requires a local disk; a network data directory is not supported",
            )
            .hint("Choose a local folder with --data-dir")
            .details(serde_json::json!({"reason":"network_data_directory"})));
        }
        Ok(())
    }

    // Check the existing ancestor too, before creating a directory behind a redirect.
    check_local(path)?;
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()) {
        return Err(ApiError::new(
            ErrorCode::IoFailed,
            "The final data directory component must not be a symlink",
        ));
    }
    for ancestor in path.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(resolved) => {
                check_local(&resolved)?;
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error(error)),
        }
    }
    std::fs::create_dir_all(path).map_err(io_error)?;
    if std::fs::symlink_metadata(path)
        .map_err(io_error)?
        .file_type()
        .is_symlink()
    {
        return Err(ApiError::new(
            ErrorCode::IoFailed,
            "The final data directory component must not be a symlink",
        ));
    }
    let resolved = std::fs::canonicalize(path).map_err(io_error)?;
    check_local(&resolved)?;
    Ok(resolved)
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Endpoint {
    pub protocol_version: u32,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::ipc::decode_owner_version"
    )]
    #[schemars(length(max = 128))]
    pub owner_version: Option<String>,
    pub instance_id: String,
    pub transport: String,
    pub address: String,
}

pub(crate) const INTEGRITY_RECOVERY_HINT: &str = "Stop the owner and preserve the original data directory. Copy it to another volume and check only the copy with shellboy --data-dir COPY storage check.";

pub(crate) fn startup_failure(stage: StartupStage, mut error: ApiError) -> ApiError {
    let hint = match stage {
        StartupStage::Configuration => {
            "Check the selected configuration with shellboy config check."
        }
        StartupStage::OwnerLock => "Check whether this data directory already has a running owner.",
        StartupStage::Database | StartupStage::DatabasePragmas => {
            "Check the selected data directory's storage and permissions."
        }
        StartupStage::DatabaseMigration | StartupStage::DatabaseValidate => {
            "Check that the selected Shellboy version supports this data directory's database schema."
        }
        StartupStage::DatabaseForeignKeys | StartupStage::DatabaseQuickCheck => {
            INTEGRITY_RECOVERY_HINT
        }
        StartupStage::InterruptedWork | StartupStage::Control | StartupStage::Closing => {
            "Read the owner log for the selected data directory."
        }
        StartupStage::Endpoint => {
            "Check the selected data directory's local IPC endpoint and permissions."
        }
    };
    error.hint.get_or_insert_with(|| hint.to_owned());
    let details = error.details.get_or_insert_with(|| serde_json::json!({}));
    if let Some(fields) = details.as_object_mut() {
        fields
            .entry("startup_stage")
            .or_insert_with(|| serde_json::json!(stage));
    }
    error
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn startup_failure_reports_stage_and_one_action() {
    use StartupStage::*;
    for (stage, key, action) in [
        (Configuration, "configuration", "shellboy config check"),
        (OwnerLock, "owner_lock", "running owner"),
        (Database, "database", "storage and permissions"),
        (
            DatabasePragmas,
            "database_pragmas",
            "storage and permissions",
        ),
        (
            DatabaseMigration,
            "database_migration",
            "supports this data directory's database schema",
        ),
        (
            DatabaseValidate,
            "database_validate",
            "supports this data directory's database schema",
        ),
        (
            DatabaseForeignKeys,
            "database_foreign_keys",
            "shellboy --data-dir COPY storage check",
        ),
        (
            DatabaseQuickCheck,
            "database_quick_check",
            "shellboy --data-dir COPY storage check",
        ),
        (InterruptedWork, "interrupted_work", "owner log"),
        (Control, "control", "owner log"),
        (Endpoint, "endpoint", "local IPC endpoint"),
        (Closing, "closing", "owner log"),
    ] {
        let error = startup_failure(
            stage,
            ApiError::new(ErrorCode::IoFailed, "evidence")
                .details(serde_json::json!({"fact": true})),
        );
        assert_eq!(error.message, "evidence");
        let details = error.details.unwrap();
        assert_eq!(details["fact"], true);
        assert_eq!(details["startup_stage"], key);
        assert!(error.hint.unwrap().contains(action), "{key}");
    }
    let explicit = startup_failure(
        Endpoint,
        ApiError::new(ErrorCode::IoFailed, "evidence").hint("specific action"),
    );
    assert_eq!(explicit.hint.as_deref(), Some("specific action"));
}

pub struct DataOwner {
    pub instance_id: String,
    /// Operation-ID epoch shared by the IPC handshake and the receipt store.
    pub operation_epoch: Arc<crate::control::OperationEpoch>,
    pub loaded: LoadedConfig,
    pub db: DbWorker,
    pub diagnostics: crate::diagnostics::Diagnostics,
    pub(crate) endpoint: Arc<RwLock<Option<Endpoint>>>,
    pub(crate) launch: Arc<launch::LaunchInputs>,
    pub(crate) ipc_admission: Arc<crate::ipc::IpcAdmission>,
    _lock: Arc<OwnerLock>,
    startup_progress: startup_stage::Publisher,
}
impl DataOwner {
    /// A live handler slot for `token`, for tests that drive the handler relay
    /// without a handler child. It lasts as long as the returned value.
    #[doc(hidden)]
    pub fn handler_slot_fixture(&self, token: &str) -> impl Send + use<> {
        self.ipc_admission.reserve_handler(token)
    }
    /// Keep owner exclusion alive during a background width-cache update.
    pub fn width_cache_guard(&self) -> Arc<OwnerLock> {
        self._lock.clone()
    }
    pub async fn start(
        config_path: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        cwd: PathBuf,
    ) -> Result<Self, ApiError> {
        Self::start_with_progress(config_path, data_dir, cwd, |_| {}).await
    }
    pub async fn start_with_progress(
        config_path: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        cwd: PathBuf,
        progress: impl Fn(StartupStage) + Send,
    ) -> Result<Self, ApiError> {
        Self::start_with_localized_progress(
            config_path,
            data_dir,
            cwd,
            None,
            Default::default(),
            |_, _| Ok(()),
            move |stage, _, _| progress(stage),
        )
        .await
    }
    pub(crate) async fn start_with_localized_progress(
        config_path: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        cwd: PathBuf,
        migration_progress: Option<tokio::sync::watch::Sender<StartupProgress>>,
        options: crate::cli::ServeArgs,
        starting: impl FnOnce(&Path, uuid::Uuid) -> Result<(), ApiError> + Send + 'static,
        progress: impl Fn(
            StartupStage,
            crate::shared::startup::UiLanguage,
            crate::shared::startup::MotionMode,
        ) + Send,
    ) -> Result<Self, ApiError> {
        let configuration_started = std::time::Instant::now();
        progress(
            StartupStage::Configuration,
            crate::shared::startup::UiLanguage::En,
            crate::shared::startup::MotionMode::On,
        );
        let (loaded, launch) = tokio::task::spawn_blocking(move || {
            let env = PathEnvironment::current();
            let selected = crate::config_setup::selected_path(config_path.as_deref(), &cwd, &env)?;
            let loaded = Config::load_with_overrides(
                config_path.as_deref(),
                data_dir.as_deref(),
                &cwd,
                &env,
            )
            .map_err(|error| {
                ApiError::new(ErrorCode::ConfigInvalid, error.to_string())
                    .hint(crate::config_setup::NEXT)
                    .details(serde_json::json!({"config_path":selected}))
            })?;
            Ok((
                loaded,
                Arc::new(launch::LaunchInputs::prepare(options, &cwd)?),
            ))
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Configuration worker failed"))
        .and_then(|result| result)
        .map_err(|error| startup_failure(StartupStage::Configuration, error))?;
        let language = loaded.config.ui.language;
        let motion = loaded.config.ui.motion;
        let configuration_elapsed = configuration_started.elapsed();
        let lock_started = std::time::Instant::now();
        progress(StartupStage::OwnerLock, language, motion);
        let directory = loaded.data_dir.clone();
        let (lock, recovery, startup_progress, instance_id, boot_id, uptime) =
            tokio::task::spawn_blocking(move || {
                let lock = OwnerLock::acquire_file(&directory)?;
                let directory = lock.resolved_directory(&directory);
                let instance_id = uuid::Uuid::new_v4();
                starting(directory, instance_id)?;
                let recovery = lock.begin_session(lock_holder::Mode::Serve)?;
                prepare_owner_directories(directory)?;
                startup_stage::publish(directory, StartupStage::Database);
                let startup_progress = startup_stage::Publisher::new(
                    lock.clone(),
                    directory.into(),
                    instance_id,
                    recovery == StartupRecovery::Clean,
                );
                Ok::<_, ApiError>((
                    lock,
                    recovery,
                    startup_progress,
                    instance_id,
                    boot_identity::read(),
                    boot_identity::uptime_estimate_seconds(),
                ))
            })
            .await
            .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Owner lock worker failed"))
            .and_then(|result| result)
            .map_err(|error| startup_failure(StartupStage::OwnerLock, error))?;
        // Keep database and endpoint I/O on the same resolved directory as the lock.
        let mut loaded = loaded;
        #[cfg(windows)]
        {
            loaded.data_dir = lock.directory.clone();
        }
        let diagnostics = crate::diagnostics::Diagnostics::start_owned(
            loaded.data_dir.join("logs"),
            loaded.config.logging.clone(),
            lock.clone(),
        )
        .with_startup_instance(instance_id);
        diagnostics.record_startup_stage(StartupStage::Configuration, configuration_elapsed, None);
        diagnostics.record_startup_owner_lock(lock_started.elapsed(), boot_id, uptime);
        progress(StartupStage::Database, language, motion);
        let db = match DbWorker::open_owned_reporting(
            loaded.data_dir.join("shellboy.db"),
            lock.clone(),
            startup_stage::DbProgress {
                directory: loaded.data_dir.clone(),
                watch: migration_progress,
                publisher: Some(startup_progress.clone()),
            },
            diagnostics.clone(),
            recovery,
            loaded.config.recovery.quiet_time_ms,
        )
        .await
        {
            Ok(db) => db,
            Err(error) => {
                if crate::storage::is_corruption(error.sqlite_primary_code()) {
                    lock.persist_recovery_marker(true)
                        .await
                        .map_err(|error| startup_failure(StartupStage::OwnerLock, error))?;
                }
                return Err(startup_failure(
                    StartupStage::Database,
                    storage_error(error),
                ));
            }
        };
        if recovery == StartupRecovery::Full {
            lock.persist_recovery_marker(false)
                .await
                .map_err(|error| startup_failure(StartupStage::OwnerLock, error))?;
        }

        let retired = std::mem::take(&mut loaded.config.docs);
        let selected = loaded
            .config
            .source
            .as_ref()
            .expect("loaded configuration source")
            .path
            .clone();
        let instructions = loaded.config.extra_instructions.take();
        let moved = db
            .call({
                let launch = launch.clone();
                move |conn| {
                    retired_config::copy(conn, &selected, retired, instructions, |tx| {
                        crate::docs::registry::reserve_launch(tx, &launch.docs)
                    })
                }
            })
            .await;
        match moved {
            Ok((docs, instructions)) => {
                loaded.config.docs_move = Some(docs);
                loaded.config.instructions_move = Some(instructions);
            }
            Err(error) => {
                let _ = db.shutdown().await;
                return Err(startup_failure(
                    StartupStage::Database,
                    storage_error(error),
                ));
            }
        }
        db.attach_diagnostics(diagnostics.clone());
        diagnostics.record(
            crate::diagnostics::DiagnosticEvent::Startup,
            Default::default(),
        );
        let now = chrono::Utc::now().to_rfc3339();
        let recovery_started = std::time::Instant::now();
        let directory = loaded.data_dir.clone();
        let stage_lock = lock.clone();
        let settlement_progress = startup_progress.clone();
        let cleanup = crate::attachments::BlockingFiles::new(loaded.config.workers.attachment)
            .execute_owned(move || {
                let _owner = stage_lock;
                startup_stage::publish(&directory, StartupStage::InterruptedWork);
                settlement_progress.stage(StartupStage::InterruptedWork, None);
                crate::control::service_endpoint::recover(&directory).map_err(|_| {
                    ApiError::new(
                        ErrorCode::IoFailed,
                        "Cannot remove retired service endpoint files",
                    )
                })
            })
            .await;
        if let Err(error) = cleanup {
            let _ = db.shutdown().await;
            return Err(startup_failure(StartupStage::InterruptedWork, error));
        }
        progress(StartupStage::InterruptedWork, language, motion);
        let preserve_usage_waits = loaded.config.recovery.auto_retry_usage_limit;
        let settlement_progress = startup_progress.clone();
        let recovery = db.call(move |connection| {
            crate::storage::startup_activity::observe(
                connection, Some(settlement_progress.clone()), startup_stage::Unit::SqliteProgressCallbacks, |connection| {
                    use crate::diagnostics::{RecoveryStage, RecoveryTimings};
                    let mut timings = RecoveryTimings::default();
                    let tx=connection.transaction()?;
                    let capture_failures = crate::control::interruption::capture_startup_interrupted_context(&tx,&now,preserve_usage_waits,&mut timings)?;
                    let mut report = crate::control::state::interrupt_previous_work(&tx, &now, preserve_usage_waits, &mut timings)?;
                    timings.measure(RecoveryStage::Capture, || -> Result<(), StorageError> {
                    let capture_threads = crate::control::interruption::staged_capture_threads(&tx)?;
                    let total = capture_threads.len() as u64;
                    let note_capture = |done| settlement_progress.sample(startup_stage::Work {
                        unit: startup_stage::Unit::StagedCaptureThreads, done, total: Some(total),
                    });
                    if total > 0 { note_capture(0); }
                    for (index, thread) in capture_threads.into_iter().enumerate() {
                        crate::control::interruption::consume_staged_captures(&tx,&thread,&now)?;
                        note_capture(index as u64 + 1);
                    }
                    settlement_progress.captures_finished();
                    Ok(())
                    })?;
                    let repair_failures = std::mem::take(&mut report.failures);
                    report.failures = capture_failures;
                    report.failures.extend(repair_failures.into_iter().take(32-report.failures.len()));
                    let settlement_started = std::time::Instant::now();
                    let queued=tx.prepare(STARTUP_QUEUED_SELECT)?.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
                    let cancelled=serde_json::json!({"kind":"compact","state":"failed","result_uncertain":true,"ended_at":now,"outcome":{"error":ApiError::new(ErrorCode::InvalidState,"Previous instance ended; compaction was cancelled without replay")}}).to_string();
                    for body in queued{if let Ok(ids)=serde_json::from_str::<Vec<String>>(&body){for operation in ids{tx.execute("INSERT OR REPLACE INTO app_meta(key,value) VALUES(?1,?2)",rusqlite::params![crate::compaction::CompactionKeys::result(&operation),cancelled])?;}}}
                    tx.execute(STARTUP_QUEUED_DELETE,[])?;
                    tx.execute(STARTUP_WAIT_DELETE,[])?;
                    tx.execute("DELETE FROM runtime_pin",[])?;
                    crate::control::foreground_hold::commit(tx, crate::control::foreground_hold::Transition::Startup)?;
                    timings.add(RecoveryStage::Settlement, settlement_started.elapsed());
                    Ok((report, timings))
                })
        }).await;
        diagnostics.record_startup_stage(
            StartupStage::InterruptedWork,
            recovery_started.elapsed(),
            None,
        );
        let (report, timings) = match recovery {
            Ok(report) => report,
            Err(error) => {
                progress(StartupStage::Closing, language, motion);
                let _ = db.shutdown().await;
                let _ = tokio::time::timeout(
                    std::time::Duration::from_millis(loaded.config.io.shutdown_grace_ms),
                    diagnostics.shutdown(),
                )
                .await;
                return Err(startup_failure(
                    StartupStage::InterruptedWork,
                    storage_error(error),
                ));
            }
        };
        timings.record(&diagnostics);
        for failure in report.failures {
            diagnostics.record_tool_repair_failure(failure);
        }
        loaded
            .config
            .live_connections
            .clients(&loaded.config)
            .set_diagnostics(diagnostics.clone());
        let instance_id = instance_id.to_string();
        Ok(Self {
            operation_epoch: crate::control::OperationEpoch::new(&instance_id),
            instance_id,
            loaded,
            db,
            diagnostics,
            endpoint: Arc::new(RwLock::new(None)),
            launch,
            ipc_admission: Arc::default(),
            _lock: lock,
            startup_progress,
        })
    }

    pub(crate) async fn publish_startup_stage(&self, stage: StartupStage) {
        let directory = self.loaded.data_dir.clone();
        let publisher = self.startup_progress.clone();
        let _ = tokio::task::spawn_blocking(move || {
            startup_stage::publish(&directory, stage);
            publisher.stage(stage, None);
        })
        .await;
    }

    pub async fn publish_endpoint(&self, mut endpoint: Endpoint) -> Result<(), ApiError> {
        if endpoint.instance_id != self.instance_id || endpoint.protocol_version != PROTOCOL_VERSION
        {
            return Err(ApiError::new(
                ErrorCode::ProtocolMismatch,
                "Endpoint does not match this owner",
            ));
        }
        let dir = self.loaded.data_dir.clone();
        endpoint.owner_version = crate::ipc::current_owner_version();
        let published = endpoint.clone();
        spawn_endpoint_publication(
            dir,
            endpoint,
            self._lock.clone(),
            #[cfg(test)]
            None,
        )
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Endpoint worker failed"))??;
        *self.endpoint.write().map_err(|_| {
            ApiError::new(
                ErrorCode::IoFailed,
                "Endpoint publication state unavailable",
            )
        })? = Some(published);
        Ok(())
    }

    /// Control must stop/reap all owned executions before calling this method.
    pub async fn shutdown(self) -> Result<(), ApiError> {
        self.shutdown_after_core(true).await
    }

    pub(crate) async fn shutdown_after_core(self, core_clean: bool) -> Result<(), ApiError> {
        use crate::diagnostics::{ShutdownBoundary as Edge, ShutdownScope, ShutdownStage as Stage};
        let started = std::time::Instant::now();
        let trace = |stage, boundary| {
            self.diagnostics.record_shutdown(
                ShutdownScope::Owner,
                stage,
                boundary,
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            )
        };
        trace(Stage::Database, Edge::Begin);
        let database_result = self.db.shutdown().await.map_err(storage_error);
        if database_result
            .as_ref()
            .is_err_and(|error| crate::storage::is_corruption(error.sqlite_primary_code()))
            && let Err(error) = self._lock.persist_recovery_marker(true).await
        {
            eprintln!("Could not persist required storage verification: {error}");
        }
        trace(Stage::Database, Edge::End);
        trace(Stage::Endpoint, Edge::Begin);
        let path = self.loaded.data_dir.join("endpoint.json");
        let instance = self.instance_id.clone();
        let metadata_result = tokio::task::spawn_blocking(move || {
            let ours = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Endpoint>(&b).ok())
                .is_some_and(|e| e.instance_id == instance);
            if ours {
                std::fs::remove_file(path).map_err(io_error)?;
            }
            Ok(())
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Shutdown metadata worker failed"));
        trace(Stage::Endpoint, Edge::End);
        // Keep the writer alive through DB/metadata cleanup, including errors.
        // It cannot record its own completed join after closing its sender.
        trace(Stage::Diagnostics, Edge::Begin);
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(self.loaded.config.io.shutdown_grace_ms),
            self.diagnostics.shutdown(),
        )
        .await;
        let metadata_result = metadata_result?;
        database_result.and(metadata_result)?;
        let lock = self._lock.clone();
        let directory = self.loaded.data_dir.clone();
        tokio::task::spawn_blocking(move || {
            if core_clean {
                lock.finish_session()?;
            }
            let _ = startup_stage::clear(&directory);
            Ok(())
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Owner marker worker failed"))?
    }
}

// Startup recovery prefix predicates as primary-key ranges (#219). The old
// `key LIKE 'prefix.%'` form cannot use the app_meta primary key (LIKE is
// case-insensitive and the column is BINARY), so it scanned every summary.part.* /
// index.* row (660 ms on a real database). These keys are only ever written by
// CompactionKeys::{pending,inflight} and `wait.pending.{operation}` as exact
// lowercase ASCII prefixes, so the byte range [`prefix.`, `prefix/`) ('/' is '.'+1)
// selects the same rows as LIKE; LIKE's `_`/`%` wildcards do not occur in the prefixes.
const STARTUP_QUEUED_SELECT: &str = "SELECT value FROM app_meta WHERE (key>='compact.pending.' AND key<'compact.pending/') OR (key>='compact.inflight.' AND key<'compact.inflight/')";
const STARTUP_QUEUED_DELETE: &str = "DELETE FROM app_meta WHERE (key>='compact.pending.' AND key<'compact.pending/') OR (key>='compact.inflight.' AND key<'compact.inflight/')";
const STARTUP_WAIT_DELETE: &str =
    "DELETE FROM app_meta WHERE key>='wait.pending.' AND key<'wait.pending/'";

fn spawn_endpoint_publication(
    dir: PathBuf,
    endpoint: Endpoint,
    lock: Arc<OwnerLock>,
    #[cfg(test)] gate: Option<(
        tokio::sync::oneshot::Sender<()>,
        std::sync::mpsc::Receiver<()>,
    )>,
) -> tokio::task::JoinHandle<Result<(), ApiError>> {
    tokio::task::spawn_blocking(move || {
        // The writer, not just the caller awaiting it, holds cleanup exclusion.
        let _lock = lock;
        let temporary = dir.join(crate::storage::endpoint_temps::name(&endpoint.instance_id));
        let data = serde_json::to_vec(&endpoint)
            .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Cannot serialize endpoint"))?;
        use std::io::Write;
        let mut file = crate::atomic_file::AtomicFile::new(temporary, true).map_err(io_error)?;
        #[cfg(test)]
        if let Some((entered, released)) = gate {
            let _ = entered.send(());
            let _ = released.recv();
        }
        file.file().write_all(&data).map_err(io_error)?;
        file.publish(&dir.join("endpoint.json")).map_err(io_error)
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[tokio::test]
async fn endpoint_temps_clear_waits_for_detached_publication_writer() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path();
    let owner = OwnerLock::acquire(data).unwrap();
    let instance_id = uuid::Uuid::new_v4().to_string();
    let endpoint = Endpoint {
        protocol_version: PROTOCOL_VERSION,
        owner_version: None,
        instance_id: instance_id.clone(),
        transport: "test".into(),
        address: "test".into(),
    };
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    let mut writer = spawn_endpoint_publication(
        data.to_owned(),
        endpoint,
        owner.clone(),
        Some((entered, released)),
    );
    // Cancel this wait, but retain the handle to observe exact worker completion.
    tokio::select! {
        result = ready => result.unwrap(),
        result = &mut writer => panic!("writer completed before reaching its gate: {result:?}"),
    }
    drop(owner);
    let temp = data.join(crate::storage::endpoint_temps::name(&instance_id));
    assert!(temp.is_file());
    let error = crate::storage::endpoint_temps::clear(data).unwrap_err();
    assert_eq!(error.details.unwrap()["reason"], "owner_lock_held");
    assert!(temp.is_file());
    release.send(()).unwrap();
    writer.await.unwrap().unwrap();
    crate::storage::endpoint_temps::clear(data).unwrap();
    assert!(data.join("endpoint.json").is_file());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod startup_range_tests {
    use super::*;

    const NEW_SELECT: &str = "SELECT key FROM app_meta WHERE (key>='compact.pending.' AND key<'compact.pending/') OR (key>='compact.inflight.' AND key<'compact.inflight/') ORDER BY key";

    fn fixture() -> rusqlite::Connection {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE app_meta(key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)",
        )
        .unwrap();
        let keys = [
            crate::compaction::CompactionKeys::new("thread:1").pending(),
            crate::compaction::CompactionKeys::new("thread:日本").pending(),
            crate::compaction::CompactionKeys::new("a%_b").inflight(),
            crate::compaction::CompactionKeys::new("thread:1").automatic_active(),
            crate::compaction::CompactionKeys::result("op"),
            "compact.pending".into(),
            "compact.pendingx.t".into(),
            "compact.pending/t".into(),
            "wait.pending.w1".into(),
            "wait.pending".into(),
            "summary.part.abc".into(),
            "index.preview.x".into(),
        ];
        for key in keys {
            db.execute("INSERT INTO app_meta VALUES(?1,'v')", [key])
                .unwrap();
        }
        db
    }

    fn keys(db: &rusqlite::Connection, sql: &str) -> Vec<String> {
        db.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn range_predicates_select_exactly_the_prefixed_keys() {
        let db = fixture();
        let all = keys(&db, "SELECT key FROM app_meta ORDER BY key");
        let under = |prefixes: &[&str]| {
            all.iter()
                .filter(|key| prefixes.iter().any(|prefix| key.starts_with(prefix)))
                .cloned()
                .collect::<Vec<_>>()
        };
        let queued = under(&["compact.pending.", "compact.inflight."]);
        assert_eq!(queued.len(), 3);
        assert_eq!(keys(&db, NEW_SELECT), queued);
        let wait = keys(
            &db,
            "SELECT key FROM app_meta WHERE key>='wait.pending.' AND key<'wait.pending/' ORDER BY key",
        );
        assert_eq!(wait, under(&["wait.pending."]));
        let removed = db.execute(STARTUP_QUEUED_DELETE, []).unwrap();
        assert_eq!(removed, 3);
        assert_eq!(db.execute(STARTUP_WAIT_DELETE, []).unwrap(), 1);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod owner_lock_tests {
    use super::*;

    #[test]
    fn data_directory_is_private_under_group_writable_umask() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        const CHILD: &str = "SHELLBOY_TEST_PRIVATE_DIRECTORY";
        if let Some(data) = std::env::var_os(CHILD) {
            // Isolated test subprocess: never mutate the parent test process's umask.
            unsafe { libc::umask(0o002) };
            let data = PathBuf::from(data);
            let lock = OwnerLock::acquire(&data).unwrap();
            assert_eq!(std::fs::metadata(&data).unwrap().mode() & 0o777, 0o700);
            drop(lock);
            std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o775)).unwrap();
            let reopened = OwnerLock::acquire(&data).unwrap();
            assert_eq!(std::fs::metadata(&data).unwrap().mode() & 0o777, 0o700);
            drop(reopened);
            let target = data.parent().unwrap().join("unrelated");
            std::fs::create_dir(&target).unwrap();
            let before = std::fs::metadata(&target).unwrap().mode();
            let alias = data.parent().unwrap().join("alias");
            std::os::unix::fs::symlink(&target, &alias).unwrap();
            let error = match OwnerLock::acquire(&PathBuf::from(format!("{}/", alias.display()))) {
                Ok(_) => panic!("symlink data directory must be refused"),
                Err(error) => error,
            };
            assert!(error.message.contains("symlink"));
            assert!(error.hint.as_deref().unwrap().contains("--data-dir"));
            assert_eq!(error.details.unwrap()["reason"], "directory_open_failed");
            assert_eq!(std::fs::metadata(target).unwrap().mode(), before);
            let config = data.parent().unwrap().join("config.toml");
            std::fs::write(&config, "").unwrap();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let owner = DataOwner::start(Some(config), Some(data.clone()), data.clone())
                        .await
                        .unwrap();
                    let (sender, _) = tokio::sync::mpsc::channel(1);
                    let server = crate::ipc::LocalServer::bind(&owner, sender).await.unwrap();
                    let endpoint: Endpoint =
                        serde_json::from_slice(&std::fs::read(data.join("endpoint.json")).unwrap())
                            .unwrap();
                    let folder = Path::new(&endpoint.address).parent().unwrap();
                    let metadata = std::fs::symlink_metadata(folder).unwrap();
                    let uid = unsafe { libc::geteuid() };
                    assert!(metadata.is_dir() && !metadata.file_type().is_symlink());
                    assert_eq!(metadata.uid(), uid);
                    assert_eq!(metadata.mode() & 0o7777, 0o700);
                    assert!(endpoint.address.len() <= 103);
                    let base = folder.parent().unwrap();
                    let fallback = std::fs::canonicalize("/tmp").unwrap();
                    #[cfg(target_os = "macos")]
                    let expected = {
                        use std::os::unix::ffi::OsStringExt;
                        // Ask the OS directly, independently of inherited TMPDIR.
                        let mut bytes = vec![0u8; 4096];
                        let length = unsafe {
                            libc::confstr(
                                libc::_CS_DARWIN_USER_TEMP_DIR,
                                bytes.as_mut_ptr().cast(),
                                bytes.len(),
                            )
                        };
                        let user = (length > 0 && length <= bytes.len()).then(|| {
                            bytes.truncate(length - 1);
                            PathBuf::from(std::ffi::OsString::from_vec(bytes))
                        });
                        user.and_then(|path| std::fs::canonicalize(path).ok())
                            .filter(|path| {
                                let socket = path.join(folder.file_name().unwrap()).join("s");
                                let private = std::fs::symlink_metadata(path).is_ok_and(|m| {
                                    m.is_dir() && m.uid() == uid && m.mode() & 0o7777 == 0o700
                                });
                                private
                                    && socket.to_str().is_some()
                                    && socket.as_os_str().len() <= 103
                                    && path.ancestors().all(|parent| {
                                        std::fs::symlink_metadata(parent).is_ok_and(|m| {
                                            m.is_dir()
                                                && !m.file_type().is_symlink()
                                                && (m.uid() == 0 || m.uid() == uid)
                                                && (m.mode() & 0o022 == 0 || m.mode() & 0o1000 != 0)
                                        })
                                    })
                            })
                            .unwrap_or(fallback)
                    };
                    #[cfg(not(target_os = "macos"))]
                    let expected = fallback;
                    assert_eq!(base, expected);
                    server.shutdown().await.unwrap();
                    owner.shutdown().await.unwrap();
                });
            return;
        }
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o775)).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "app::owner_lock_tests::data_directory_is_private_under_group_writable_umask",
                "--nocapture",
            ])
            .env(CHILD, root.path().join("data"))
            .env_remove("XDG_RUNTIME_DIR")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            std::fs::metadata(root.path()).unwrap().mode() & 0o777,
            0o775
        );
    }

    #[tokio::test]
    async fn completed_owner_releases_lock_even_when_a_duplicated_descriptor_is_still_open() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root.path().join("data");
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        // Like fork before exec, dup retains the same open-file description.
        // This models the ownership boundary, not proof of a particular fork.
        let inherited = owner._lock._file.try_clone().unwrap();
        let weak = Arc::downgrade(&owner._lock);
        owner.shutdown().await.unwrap();
        assert!(weak.upgrade().is_none(), "both legitimate owners finished");
        assert!(inherited.metadata().unwrap().is_file());
        let reopened = OwnerLock::acquire(&data);
        drop(inherited);
        assert!(
            reopened.is_ok(),
            "an unrelated retained descriptor must not outlive owner exclusion"
        );
        assert!(
            OwnerLock::acquire(&data).is_err(),
            "closing the old duplicate must not unlock the new owner"
        );
    }

    #[tokio::test]
    async fn live_database_retains_exclusion_until_its_real_writer_is_joined() {
        let root = tempfile::tempdir().unwrap();
        let lock = OwnerLock::acquire(root.path()).unwrap();
        let inherited = lock._file.try_clone().unwrap();
        let weak = Arc::downgrade(&lock);
        let database = DbWorker::open_owned(root.path().join("shellboy.db"), lock.clone())
            .await
            .unwrap();
        drop(lock);
        assert!(weak.upgrade().is_some());
        assert!(
            OwnerLock::acquire(root.path()).is_err(),
            "a live writer still owns its directory"
        );
        database.shutdown().await.unwrap();
        assert!(weak.upgrade().is_none());
        assert!(inherited.metadata().unwrap().is_file());
        let reopened = OwnerLock::acquire(root.path());
        drop(inherited);
        assert!(
            reopened.is_ok(),
            "writer join ends ownership despite an inherited descriptor"
        );
        assert!(
            OwnerLock::acquire(root.path()).is_err(),
            "new owner remains exclusive after the old duplicate closes"
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod integrity_marker_tests {
    use super::*;

    #[test]
    fn owner_marker_defaults_to_unclean_and_requires_explicit_finish() {
        let root = tempfile::tempdir().unwrap();
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert_eq!(
            lock.begin_session(lock_holder::Mode::Serve).unwrap(),
            StartupRecovery::Full
        );
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert_eq!(
            lock.begin_session(lock_holder::Mode::Serve).unwrap(),
            StartupRecovery::Full
        );
        lock.finish_session().unwrap();
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert_eq!(
            lock.begin_session(lock_holder::Mode::Serve).unwrap(),
            StartupRecovery::Clean
        );
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert_eq!(
            lock.begin_session(lock_holder::Mode::Serve).unwrap(),
            StartupRecovery::Scoped
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, windows))]
mod windows_owner_tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[tokio::test]
    async fn owner_starts_in_locally_redirected_directory_and_replaces_stale_endpoint() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("local target");
        let redirect = root.path().join("redirect");
        std::fs::create_dir(&local).unwrap();
        let junction = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&redirect)
            .arg(&local)
            .output()
            .unwrap();
        assert!(junction.status.success(), "{junction:?}");
        let data = redirect.join("data");
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().to_owned())
            .await
            .unwrap();
        assert_eq!(
            owner.loaded.data_dir,
            local.join("data").canonicalize().unwrap()
        );
        assert!(local.join("data/shellboy.db").is_file());
        let target = data.join("endpoint.json");
        std::fs::write(&target, b"stale endpoint").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&target)
            .unwrap();
        let endpoint = Endpoint {
            protocol_version: PROTOCOL_VERSION,
            owner_version: None,
            instance_id: owner.instance_id.clone(),
            transport: "test".into(),
            address: "test".into(),
        };
        assert!(owner.publish_endpoint(endpoint.clone()).await.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"stale endpoint");
        assert!(
            !data
                .join(format!("endpoint-{}.tmp", owner.instance_id))
                .exists()
        );
        drop(lock);
        owner.publish_endpoint(endpoint).await.unwrap();
        let actual: Endpoint = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
        assert_eq!(actual.instance_id, owner.instance_id);
        owner.shutdown().await.unwrap();
    }

    #[test]
    fn owner_refuses_network_data_directory_without_contacting_server() {
        for path in [
            r"\\uncontacted.invalid\share\data",
            r"\\?\UNC\uncontacted.invalid\share\data",
        ] {
            let Err(error) = OwnerLock::acquire(Path::new(path)) else {
                panic!("expected network refusal")
            };
            assert_eq!(error.details.unwrap()["reason"], "network_data_directory");
        }
    }
}
