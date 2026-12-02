//! Data-directory ownership and asynchronous startup/shutdown.
mod boot_identity;
pub(crate) mod lock_holder;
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
use std::{
    fs::{File, OpenOptions},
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
impl OwnerLock {
    pub(crate) fn begin_session(&self) -> Result<bool, ApiError> {
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut file = &self._file;
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        let mut previous = Vec::new();
        file.take(128)
            .read_to_end(&mut previous)
            .map_err(io_error)?;
        let clean = previous == b"shellboy-owner-clean-v1\n";
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        file.set_len(0).map_err(io_error)?;
        file.write_all(&lock_holder::Holder::record())
            .map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        Ok(clean)
    }

    pub(crate) fn finish_session(&self) -> Result<(), ApiError> {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = &self._file;
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        file.set_len(0).map_err(io_error)?;
        file.write_all(b"shellboy-owner-clean-v1\n")
            .map_err(io_error)?;
        file.sync_all().map_err(io_error)
    }

    /// Blocking file I/O: call from startup's file worker, never the UI thread.
    pub fn acquire(data_dir: &Path) -> Result<Arc<Self>, ApiError> {
        let lock = Self::acquire_file(data_dir)?;
        prepare_owner_directories(lock.resolved_directory(data_dir))?;
        Ok(lock)
    }

    fn resolved_directory<'a>(&'a self, _requested: &'a Path) -> &'a Path {
        #[cfg(windows)]
        return &self.directory;
        #[cfg(not(windows))]
        _requested
    }

    fn acquire_file(data_dir: &Path) -> Result<Arc<Self>, ApiError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(data_dir)
                .map_err(io_error)?;
            let directory = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
                .open(data_dir.components().collect::<PathBuf>())
                .map_err(|error| {
                    ApiError::new(
                        ErrorCode::IoFailed,
                        "The data directory cannot be opened safely. The final path component must be a real directory you own, not a symlink.",
                    )
                    .hint("Use --data-dir to specify a real directory you own, and check its read and write permissions.")
                    .details(serde_json::json!({"component":"data_directory", "reason":"directory_open_failed", "os_error":error.raw_os_error(), "cause":error.to_string()}))
                })?;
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
        }
        #[cfg(windows)]
        let resolved = windows_data_dir(data_dir)?;
        #[cfg(windows)]
        let data_dir = resolved.as_path();
        #[cfg(not(any(unix, windows)))]
        std::fs::create_dir_all(data_dir).map_err(io_error)?;
        let file = open_owner_lock(data_dir, true).map_err(io_error)?;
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
            #[cfg(windows)]
            directory: resolved.clone(),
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
pub(crate) fn open_owner_lock(data_dir: &Path, create: bool) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(create)
        .truncate(false);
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
    let file = options.open(data_dir.join("owner.lock"))?;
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
            "Preserve the database and inspect it with shellboy storage check."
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
            "shellboy storage check",
        ),
        (
            DatabaseQuickCheck,
            "database_quick_check",
            "shellboy storage check",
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
    pub(crate) ipc_refusals: Arc<crate::ipc::AdmissionRefusals>,
    _lock: Arc<OwnerLock>,
}
impl DataOwner {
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
        Self::start_with_localized_progress(config_path, data_dir, cwd, None, move |stage, _, _| {
            progress(stage)
        })
        .await
    }
    pub(crate) async fn start_with_localized_progress(
        config_path: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        cwd: PathBuf,
        migration_progress: Option<tokio::sync::watch::Sender<StartupProgress>>,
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
        let loaded = tokio::task::spawn_blocking(move || {
            let env = PathEnvironment::current();
            let selected = crate::config_setup::selected_path(config_path.as_deref(), &cwd, &env)?;
            Config::load_with_overrides(config_path.as_deref(), data_dir.as_deref(), &cwd, &env)
                .map_err(|error| {
                    ApiError::new(ErrorCode::ConfigInvalid, error.to_string())
                        .hint(crate::config_setup::NEXT)
                        .details(serde_json::json!({"config_path":selected}))
                })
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
        let (lock, clean, boot_identity) = tokio::task::spawn_blocking(move || {
            let lock = OwnerLock::acquire_file(&directory)?;
            let clean = lock.begin_session()?;
            let directory = lock.resolved_directory(&directory);
            prepare_owner_directories(directory)?;
            startup_stage::publish(directory, StartupStage::Database);
            Ok::<_, ApiError>((lock, clean, boot_identity::read()))
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Owner lock worker failed"))
        .and_then(|result| result)
        .map_err(|error| startup_failure(StartupStage::OwnerLock, error))?;
        // Keep database and endpoint I/O on the same resolved directory as the lock.
        #[cfg(windows)]
        let loaded = LoadedConfig {
            data_dir: lock.directory.clone(),
            ..loaded
        };
        let diagnostics = crate::diagnostics::Diagnostics::start(
            loaded.data_dir.join("logs"),
            loaded.config.logging.clone(),
        );
        diagnostics.record_startup_stage(StartupStage::Configuration, configuration_elapsed, None);
        diagnostics.record_startup_owner_lock(
            lock_started.elapsed(),
            boot_identity,
            boot_identity::uptime_estimate_seconds(),
        );
        progress(StartupStage::Database, language, motion);
        let db = DbWorker::open_owned_reporting(
            loaded.data_dir.join("shellboy.db"),
            lock.clone(),
            startup_stage::DbProgress {
                directory: loaded.data_dir.clone(),
                watch: migration_progress,
            },
            diagnostics.clone(),
            clean,
        )
        .await
        .map_err(|error| startup_failure(StartupStage::Database, storage_error(error)))?;
        db.attach_diagnostics(diagnostics.clone());
        diagnostics.record(
            crate::diagnostics::DiagnosticEvent::Startup,
            Default::default(),
        );
        let now = chrono::Utc::now().to_rfc3339();
        let recovery_started = std::time::Instant::now();
        let directory = loaded.data_dir.clone();
        let stage_lock = lock.clone();
        let cleanup = crate::attachments::BlockingFiles::new(loaded.config.workers.attachment)
            .execute_owned(move || {
                let _owner = stage_lock;
                startup_stage::publish(&directory, StartupStage::InterruptedWork);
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
        let recovery_diagnostics = diagnostics.clone();
        let recovery = db
            .call(move |connection| {
                let mut timings = crate::diagnostics::RecoveryTimings::default();
                let result =
                    recover_previous_work(connection, &now, preserve_usage_waits, &mut timings);
                timings.record(&recovery_diagnostics);
                result
            })
            .await;
        diagnostics.record_startup_stage(
            StartupStage::InterruptedWork,
            recovery_started.elapsed(),
            None,
        );
        let report = match recovery {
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
        for failure in report.failures {
            diagnostics.record_tool_repair_failure(failure);
        }
        let instance_id = uuid::Uuid::new_v4().to_string();
        Ok(Self {
            operation_epoch: crate::control::OperationEpoch::new(&instance_id),
            instance_id,
            loaded,
            db,
            diagnostics,
            endpoint: Arc::new(RwLock::new(None)),
            ipc_refusals: Arc::default(),
            _lock: lock,
        })
    }

    pub(crate) async fn publish_startup_stage(&self, stage: StartupStage) {
        let directory = self.loaded.data_dir.clone();
        let lock = self._lock.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _owner = lock;
            startup_stage::publish(&directory, stage);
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
        tokio::task::spawn_blocking(move || {
            let temporary = dir.join(format!("endpoint-{}.tmp", endpoint.instance_id));
            let data = serde_json::to_vec(&endpoint)
                .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Cannot serialize endpoint"))?;
            use std::io::Write;
            let mut file =
                crate::atomic_file::AtomicFile::new(temporary, true).map_err(io_error)?;
            file.file().write_all(&data).map_err(io_error)?;
            file.publish(&dir.join("endpoint.json")).map_err(io_error)
        })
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
            lock.finish_session()?;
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

fn recover_previous_work(
    connection: &mut rusqlite::Connection,
    now: &str,
    preserve_usage_waits: bool,
    timings: &mut crate::diagnostics::RecoveryTimings,
) -> Result<crate::control::state::RepairReport, StorageError> {
    use crate::diagnostics::RecoveryStage::{Capture, Settlement};
    let tx = connection.transaction()?;
    let (has_thread_work, capture_failures) =
        crate::control::interruption::capture_startup_interrupted_context(&tx, now, timings)?;
    #[cfg(test)]
    crate::app::startup_crash_tests::crash_at("after_capture");
    let mut report = if has_thread_work {
        crate::control::state::interrupt_previous_work(&tx, now, preserve_usage_waits, timings)?
    } else {
        crate::control::state::RepairReport::default()
    };
    timings.measure(Capture, || {
        let capture_threads = crate::control::interruption::staged_capture_threads(&tx)?;
        for thread in capture_threads {
            crate::control::interruption::consume_staged_captures(&tx, &thread, now)?;
        }
        Ok::<_, StorageError>(())
    })?;
    #[cfg(test)]
    crate::app::startup_crash_tests::crash_at("after_capture_publication");
    let repair_failures = std::mem::take(&mut report.failures);
    report.failures = capture_failures;
    report
        .failures
        .extend(repair_failures.into_iter().take(32 - report.failures.len()));
    timings.measure(Settlement, || {
    let queued = tx
        .prepare(STARTUP_QUEUED_SELECT)?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if !queued.is_empty() {
        let cancelled=serde_json::json!({"kind":"compact","state":"failed","result_uncertain":true,"ended_at":now,"outcome":{"error":ApiError::new(ErrorCode::InvalidState,"Previous instance ended; compaction was cancelled without replay")}}).to_string();
        for body in queued {
            if let Ok(ids) = serde_json::from_str::<Vec<String>>(&body) {
                for operation in ids {
                    tx.execute(
                        "INSERT OR REPLACE INTO app_meta(key,value) VALUES(?1,?2)",
                        rusqlite::params![
                            crate::compaction::CompactionKeys::result(&operation),
                            cancelled
                        ],
                    )?;
                }
            }
        }
    }
    tx.execute(STARTUP_QUEUED_DELETE, [])?;
        #[cfg(test)]
        startup_crash_tests::crash_at("after_compaction");
    tx.execute(STARTUP_WAIT_DELETE, [])?;
        #[cfg(test)]
        startup_crash_tests::crash_at("after_waits");
    tx.execute("DELETE FROM runtime_pin", [])?;
        #[cfg(test)]
        startup_crash_tests::crash_at("before_recovery_commit");
    tx.commit().map_err(StorageError::from)
    })?;
    #[cfg(test)]
    crate::app::startup_crash_tests::crash_at("after_recovery_commit");
    Ok(report)
}

#[cfg(test)]
mod startup_range_tests {
    use super::*;

    #[test]
    fn settled_history_does_not_add_startup_recovery_vm_work() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        fn steps(db: &mut rusqlite::Connection) -> usize {
            let count = Arc::new(AtomicUsize::new(0));
            let counter = count.clone();
            db.progress_handler(
                1,
                Some(move || {
                    counter.fetch_add(1, Relaxed);
                    false
                }),
            )
            .unwrap();
            let report =
                recover_previous_work(db, "2026-01-01T00:00:00Z", true, &mut Default::default())
                    .unwrap();
            db.progress_handler(0, None::<fn() -> bool>).unwrap();
            assert!(report.failures.is_empty());
            count.load(Relaxed)
        }

        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        let empty = steps(&mut db);
        db.execute_batch(r#"
            WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<4096)
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT 't'||x,'/','AGENTS.md','p','m','before' FROM n;
            INSERT INTO run(id,thread_id,state,created_at) SELECT 'r'||id,id,'completed','before' FROM thread;
            INSERT INTO turn(id,thread_id,run_id,state,created_at) SELECT 'u'||id,thread_id,id,'completed','before' FROM run;
            INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)
                SELECT 'a'||id,id,'conversation',thread_id,0,0,'p','m',0,'completed','{}','before' FROM turn;
            INSERT INTO tool_group SELECT 'g'||id,id,turn_id,'completed','before' FROM model_attempt;
            INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)
                SELECT 'e'||id,'context_changed','{}',id,'{"kind":"selection_changed"}','before' FROM thread;
            INSERT INTO node(id,kind,created_at,payload_json) SELECT id,'message','before','{}' FROM thread;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)
                SELECT id,id,'{}',id,id,'applied','before' FROM thread;
            INSERT INTO attachment_delivery(node_id,thread_id,status,operation_id,origin_json,created_at)
                SELECT id,id,'applied',id,'{}','before' FROM thread;
            INSERT INTO schedule(id,thread_id,kind,enabled,cwd,command)
                SELECT id,id,'service',0,'/','false' FROM thread;
            INSERT INTO shell_execution(id,schedule_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                SELECT id,id,id,'exited','/','{}','UTF-8','UTF-8','closed','before' FROM schedule;
            INSERT INTO app_meta SELECT 'summary.part.'||id,'{}' FROM thread;
        "#).unwrap();
        let populated = steps(&mut db);
        // Each visited settled row costs at least one VM instruction. Allow a
        // small fixed difference for cursor setup; a scan of any populated
        // table would exceed this bound regardless of host speed.
        assert!(
            empty > 0 && populated > 0 && populated <= empty + 128,
            "settled history changed startup VM steps from {empty} to {populated}"
        );
    }

    const OLD_SELECT: &str = "SELECT key FROM app_meta WHERE key LIKE 'compact.pending.%' OR key LIKE 'compact.inflight.%' ORDER BY key";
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
    fn range_predicates_match_like_and_use_the_primary_key() {
        let db = fixture();
        let old = keys(&db, OLD_SELECT);
        assert_eq!(old.len(), 3);
        assert_eq!(keys(&db, NEW_SELECT), old);
        let old_wait = keys(
            &db,
            "SELECT key FROM app_meta WHERE key LIKE 'wait.pending.%' ORDER BY key",
        );
        let new_wait = keys(
            &db,
            "SELECT key FROM app_meta WHERE key>='wait.pending.' AND key<'wait.pending/' ORDER BY key",
        );
        assert_eq!(old_wait, new_wait);
        let removed = db.execute(STARTUP_QUEUED_DELETE, []).unwrap();
        assert_eq!(removed, 3);
        assert_eq!(db.execute(STARTUP_WAIT_DELETE, []).unwrap(), 1);
    }
}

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

#[cfg(test)]
mod integrity_marker_tests {
    use super::*;

    #[test]
    fn owner_marker_defaults_to_unclean_and_requires_explicit_finish() {
        let root = tempfile::tempdir().unwrap();
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert!(!lock.begin_session().unwrap());
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert!(!lock.begin_session().unwrap());
        lock.finish_session().unwrap();
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert!(lock.begin_session().unwrap());
        drop(lock);
        let lock = OwnerLock::acquire(root.path()).unwrap();
        assert!(!lock.begin_session().unwrap());
    }
}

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
