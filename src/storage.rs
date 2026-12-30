//! One SQLite connection on a dedicated OS thread, with bounded async admission.
//!
//! Hold the data-directory owner lock until [`DbWorker::shutdown`] completes.
//! Jobs must perform only short database work, never file/network/process waits.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use crate::app::StartupRecovery;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../tests/support/schema42_fixture.rs"]
mod schema42_test_fixture;

use rusqlite::{Connection, OpenFlags};
use tokio::sync::{Notify, mpsc, oneshot, watch};

pub(crate) const MAX_VECTOR_DIMENSIONS: usize = 8192;

include!(concat!(env!("SHELLBOY_SCHEMA_DIR"), "/migration_names.rs"));
pub const SCHEMA_VERSION: i64 = MIGRATION_NAMES.len() as i64;
pub const DEFAULT_QUEUE_CAPACITY: usize = 128;

pub(crate) fn decode_spill_override(
    value: rusqlite::types::ValueRef<'_>,
    column: usize,
) -> rusqlite::Result<Option<bool>> {
    use rusqlite::types::{FromSqlError, Type, ValueRef};
    match value {
        ValueRef::Null => Ok(None),
        ValueRef::Integer(0) => Ok(Some(false)),
        ValueRef::Integer(1) => Ok(Some(true)),
        _ => Err(rusqlite::Error::FromSqlConversionFailure(
            column,
            Type::Integer,
            Box::new(FromSqlError::InvalidType),
        )),
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod spill_override_decode_tests {
    use super::decode_spill_override;
    use rusqlite::Connection;

    #[test]
    fn accepts_only_null_and_integer_zero_or_one() {
        let db = Connection::open_in_memory().unwrap();
        for (literal, expected) in [("NULL", None), ("0", Some(false)), ("1", Some(true))] {
            let value = db
                .query_row(&format!("SELECT {literal}"), [], |row| {
                    decode_spill_override(row.get_ref(0)?, 0)
                })
                .unwrap();
            assert_eq!(value, expected, "{literal}");
        }
        for literal in ["2", "-1", "'bad'", "0.5", "x'00'"] {
            let error = db
                .query_row(&format!("SELECT {literal}"), [], |row| {
                    decode_spill_override(row.get_ref(0)?, 0)
                })
                .unwrap_err();
            assert!(
                matches!(
                    &error,
                    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Integer, _)
                ),
                "{literal}: {error:?}"
            );
        }
    }
}

pub(crate) mod directory;
mod key_range;
pub(crate) use key_range::key_range;
pub(crate) mod endpoint_temps;
pub use endpoint_temps::clear_endpoint_temps;
pub(crate) mod logs;
mod migrate;
mod migration_integrity;
pub use logs::clear_rotated_logs;
pub(crate) mod scratch;
pub(crate) mod startup_activity;
pub use scratch::{ScratchGroup, clear_scratch};
mod dirty_units;
mod unit_verify;
mod vacuum;
pub use vacuum::vacuum;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "storage/migration_startup_tests.rs"]
mod migration_startup_tests;
pub(crate) mod statement_observation;
const CURRENT_SCHEMA: &str = include_str!(concat!(env!("SHELLBOY_SCHEMA_DIR"), "/current.sql"));
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) use schema42_test_fixture::{build_historical_schema, copy_schema_snapshot};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn historical_memory(version: usize) -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    build_historical_schema(&mut db, version);
    db
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("{0}")]
    Operation(Box<crate::protocol::ApiError>),
    #[error("SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database schema is not supported: {0}; existing files were preserved")]
    Schema(String),
    #[error("database configuration: {0}")]
    Configuration(String),
    #[error("Storage observation cancelled")]
    ObservationCancelled,
    #[error("writer transaction cleanup failed: {0}")]
    CleanupRollback(Arc<rusqlite::Error>),
    #[error("database worker has shut down")]
    Closed,
    #[error("input preparation: {0}")]
    InvalidInput(String),
    #[error("database worker failed: {0}")]
    Worker(String),
    #[error("database closure panicked; its open transaction was rolled back")]
    JobPanicked,
    #[error(
        "database closure returned without committing its transaction; transaction was rolled back"
    )]
    UncommittedTransaction,
}

impl From<crate::protocol::ApiError> for StorageError {
    fn from(error: crate::protocol::ApiError) -> Self {
        Self::Operation(Box::new(error))
    }
}

impl StorageError {
    pub(crate) fn sqlite_primary_code(&self) -> Option<i32> {
        match self {
            Self::Sqlite(error) => sqlite_primary_code(error).map(|code| i32::from(code.get())),
            Self::CleanupRollback(error) => {
                sqlite_primary_code(error).map(|code| i32::from(code.get()))
            }
            Self::Operation(error) => error.sqlite_primary_code(),
            _ => None,
        }
    }

    pub(crate) fn is_operation_scoped(&self) -> bool {
        !self.is_cleanup_failure() && is_operation_scoped_sqlite(self.sqlite_primary_code())
    }

    fn is_cleanup_failure(&self) -> bool {
        matches!(self, Self::CleanupRollback(_))
            || matches!(self, Self::Operation(error) if error.storage_cleanup_failed)
    }

    /// Preserve domain failures across DB work without turning them into fatal
    /// persistence failures. Missing rows are classified at their query site.
    pub fn into_api_error(self) -> crate::protocol::ApiError {
        use crate::protocol::{ApiError, ErrorCode};
        match self {
            Self::Operation(error) => *error,
            Self::Sqlite(error) => sqlite_api_error(&error, format!("SQLite: {error}"))
                .hint("Check storage capacity and permissions; existing data was preserved"),
            Self::CleanupRollback(error) => {
                let mut api = sqlite_api_error(&error, format!("Writer rollback failed; transaction outcome is unresolved: {error}"))
                    .hint("Resolve the storage failure, restart the owner, and inspect the saved outcome before repeating the operation");
                api.storage_cleanup_failed = true;
                api
            }
            Self::InvalidInput(message) => ApiError::new(ErrorCode::InvalidState, message),
            error @ (Self::Closed | Self::ObservationCancelled) => {
                ApiError::new(ErrorCode::InvalidState, error.to_string())
            }
            error => save_error(error.to_string())
                .hint("Check storage capacity and permissions; existing data was preserved"),
        }
    }
}

/// The caller must establish that no admitted effect is unresolved before using this.
pub(crate) fn is_operation_scoped_sqlite(code: Option<i32>) -> bool {
    use rusqlite::ffi::{SQLITE_BUSY, SQLITE_FULL, SQLITE_INTERRUPT, SQLITE_LOCKED};
    matches!(
        code,
        Some(SQLITE_FULL | SQLITE_BUSY | SQLITE_LOCKED | SQLITE_INTERRUPT)
    )
}

/// Common classification for genuine source-store failures; callers retain
/// responsibility for diagnostic context and redaction of the message.
pub(crate) fn save_error(message: impl Into<String>) -> crate::protocol::ApiError {
    crate::protocol::ApiError::new(crate::protocol::ErrorCode::SaveFailed, message)
}

pub(crate) fn is_corruption(code: Option<i32>) -> bool {
    matches!(
        code,
        Some(rusqlite::ffi::SQLITE_CORRUPT | rusqlite::ffi::SQLITE_NOTADB)
    )
}

fn sqlite_primary_code(error: &rusqlite::Error) -> Option<std::num::NonZeroU8> {
    match error {
        rusqlite::Error::SqliteFailure(code, _) => {
            std::num::NonZeroU8::new((code.extended_code & 0xff) as u8)
        }
        _ => None,
    }
}

pub(crate) fn sqlite_api_error(
    error: &rusqlite::Error,
    message: impl Into<String>,
) -> crate::protocol::ApiError {
    let mut api = save_error(message);
    api.sqlite_primary_code = sqlite_primary_code(error);
    api
}

#[derive(Clone)]
struct ObservationInterrupt {
    cancel: tokio_util::sync::CancellationToken,
    fired: Arc<AtomicBool>,
}

impl ObservationInterrupt {
    fn new(cancel: tokio_util::sync::CancellationToken) -> Self {
        Self {
            cancel,
            fired: Arc::new(AtomicBool::new(false)),
        }
    }

    fn progress(&self) -> bool {
        if self.cancel.is_cancelled() {
            self.fired.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    fn classify(&self, error: StorageError) -> StorageError {
        let interrupted = !error.is_cleanup_failure()
            && error.sqlite_primary_code() == Some(rusqlite::ffi::SQLITE_INTERRUPT);
        if interrupted && self.fired.swap(false, Ordering::Relaxed) {
            StorageError::ObservationCancelled
        } else {
            error
        }
    }
}

/// Step budget of one background unit while a foreground job waits: the
/// smallest power of two at or above the largest healthy unit measured in
/// the historical maintenance benchmark (87,040 steps, managed-image retention, on the
/// synthetic large fixture; storage design #171). Not a time bound.
pub(crate) const BACKGROUND_STEP_BUDGET: u64 = 1 << 17;
/// Progress-handler interval in VM steps; overshoot is at most one interval.
pub(crate) const PROGRESS_GRANULARITY: u64 = 1024;

/// Outcome of a background job. `Deferred` means the job was interrupted at its
/// step budget while foreground work waited and its open transaction rolled
/// back; the caller resumes later from committed state. It is not a failure.
#[derive(Debug)]
pub enum Background<T> {
    Done(T),
    Deferred,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DbJobLane {
    Foreground,
    Background,
}
impl DbJobLane {
    fn as_str(self) -> &'static str {
        match self {
            Self::Foreground => "foreground",
            Self::Background => "background",
        }
    }
}
type Lane = DbJobLane;

/// In-memory view of the DB worker's active job and background no-progress state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DbWorkerActivity {
    pub(crate) active: Option<ActiveDbJob>,
    pub(crate) no_progress: Vec<NoProgressJob>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveDbJob {
    pub id: u64,
    pub kind: &'static str,
    pub lane: DbJobLane,
    pub started_at: SystemTime,
    pub started: Instant,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoProgressJob {
    pub kind: &'static str,
    pub deferrals: u32,
}
struct ActiveJobState {
    job: ActiveDbJob,
    slow_reported: bool,
    requester: Option<&'static str>,
    counters: Option<Arc<Mutex<statement_observation::Counters>>>,
    backtrace: Option<statement_observation::SlowBacktrace>,
}
type ActiveJob = Arc<Mutex<Option<ActiveJobState>>>;

/// What the worker observes about one executed job.
#[derive(Default, Clone, Copy)]
struct JobOutcome {
    /// Counted VM steps (multiples of PROGRESS_GRANULARITY); background only.
    steps: u64,
    deferred: bool,
    background: bool,
}

type CleanupLatch = watch::Sender<Option<Arc<rusqlite::Error>>>;

type Job = Box<
    dyn FnOnce(
            &mut Connection,
            &Arc<AtomicUsize>,
            statement_observation::SlowBacktrace,
            &mut crate::compaction::WriterGcCoordinator,
            &CleanupLatch,
            Option<i32>,
        ) -> JobOutcome
        + Send
        + 'static,
>;
enum Command {
    Run {
        job: Job,
        queued_at: Instant,
        kind: &'static str,
        lane: Lane,
        requester: Option<&'static str>,
    },
    #[cfg(test)]
    QuietTest {
        fire: bool,
        reply: oneshot::Sender<Option<Instant>>,
    },
    Shutdown,
}

struct Lanes {
    foreground: mpsc::Sender<Command>,
    background: mpsc::Sender<Command>,
}
impl Lanes {
    fn get(&self, lane: Lane) -> &mpsc::Sender<Command> {
        match lane {
            Lane::Foreground => &self.foreground,
            Lane::Background => &self.background,
        }
    }
}

/// Consecutive deferrals per background kind, with no completed job of that
/// kind in between. Bounded by the finite set of background call sites.
type NoProgress = Arc<Mutex<HashMap<&'static str, u32>>>;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
async fn wait_for_activity(
    activity: &mut watch::Receiver<DbWorkerActivity>,
    mut matches: impl FnMut(&DbWorkerActivity) -> bool,
) -> DbWorkerActivity {
    crate::test_watchdog::watchdog("DB worker activity snapshot", async {
        loop {
            let snapshot = activity.borrow_and_update().clone();
            if matches(&snapshot) {
                return snapshot;
            }
            activity
                .changed()
                .await
                .expect("DB activity watch remains open");
        }
    })
    .await
    .expect("DB worker publishes the requested activity snapshot")
}

fn activity_snapshot(active_job: &ActiveJob, no_progress: &NoProgress) -> DbWorkerActivity {
    let active = active_job
        .lock()
        .expect("DB active-job mutex poisoned")
        .as_ref()
        .map(|active| active.job.clone());
    let mut no_progress: Vec<_> = no_progress
        .lock()
        .expect("DB no-progress mutex poisoned")
        .iter()
        .filter(|(_, count)| **count >= NO_PROGRESS_DEFERRALS)
        .map(|(kind, deferrals)| NoProgressJob {
            kind,
            deferrals: *deferrals,
        })
        .collect();
    no_progress.sort_unstable_by_key(|job| job.kind);
    DbWorkerActivity {
        active,
        no_progress,
    }
}

fn publish_activity(
    updates: &watch::Sender<DbWorkerActivity>,
    active_job: &ActiveJob,
    no_progress: &NoProgress,
) {
    updates.send_replace(activity_snapshot(active_job, no_progress));
}

struct ActiveJobGuard {
    id: u64,
    active_job: ActiveJob,
    no_progress: NoProgress,
    updates: watch::Sender<DbWorkerActivity>,
}
impl ActiveJobGuard {
    fn start(
        id: u64,
        kind: &'static str,
        lane: DbJobLane,
        started: Instant,
        active_job: ActiveJob,
        no_progress: NoProgress,
        updates: watch::Sender<DbWorkerActivity>,
    ) -> Self {
        *active_job.lock().expect("DB active-job mutex poisoned") = Some(ActiveJobState {
            job: ActiveDbJob {
                id,
                kind,
                lane,
                started_at: SystemTime::now(),
                started,
            },
            slow_reported: false,
            requester: None,
            counters: None,
            backtrace: None,
        });
        publish_activity(&updates, &active_job, &no_progress);
        Self {
            id,
            active_job,
            no_progress,
            updates,
        }
    }
}
impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if let Ok(mut current) = self.active_job.lock()
            && current
                .as_ref()
                .is_some_and(|active| active.job.id == self.id)
        {
            *current = None;
        }
        publish_activity(&self.updates, &self.active_job, &self.no_progress);
    }
}

/// Test-only record of (kind, counted steps, deferred) per background unit.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type StepLog = Arc<Mutex<Vec<(&'static str, u64, bool)>>>;
/// Test-only record of (kind, rows read) per worker job, while a test asks for it.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type RowLog = Arc<Mutex<Option<Vec<(&'static str, u64)>>>>;
/// A kind is reported after this many consecutive deferrals. Every deferral
/// already consumed the full step budget, and the retry starts from the same
/// committed state, so a second one shows the unit does not fit one slot.
pub(crate) const NO_PROGRESS_DEFERRALS: u32 = 2;

#[derive(Clone, Default)]
struct DiagnosticClock {
    #[cfg(test)]
    offset_secs: Arc<AtomicU64>,
}
impl DiagnosticClock {
    fn now(&self) -> Instant {
        let now = Instant::now();
        #[cfg(test)]
        let now = now + Duration::from_secs(self.offset_secs.load(Ordering::Acquire));
        now
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn advance(&self) {
        self.offset_secs
            .fetch_add(SLOW_JOB_THRESHOLD.as_secs(), Ordering::AcqRel);
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static INSPECTION_SNAPSHOT_STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) struct InspectionProgressProbe {
    pub kind: &'static str,
    pub entered: Option<oneshot::Sender<()>>,
    pub release: std::sync::mpsc::Receiver<()>,
    pub interrupted: Option<oneshot::Sender<()>>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type InjectedSqliteErrors = Arc<Mutex<HashMap<&'static str, i32>>>;

struct Shared {
    #[cfg(test)]
    injected_sqlite_errors: InjectedSqliteErrors,
    cleanup_failure: CleanupLatch,
    diagnostic_clock: DiagnosticClock,
    wait_wakes: crate::control::wait::wakes::Wakes,
    path: PathBuf,
    diagnostics: Arc<Mutex<Option<crate::diagnostics::Diagnostics>>>,
    /// Taking these senders closes admission across every clone before shutdown.
    sender: Mutex<Option<Lanes>>,
    /// Admitted foreground jobs not yet taken by the worker. The background
    /// progress handler reads it to decide whether to interrupt.
    foreground_waiting: Arc<AtomicUsize>,
    active_job: ActiveJob,
    activity_updates: watch::Sender<DbWorkerActivity>,
    slow_limit: Arc<Mutex<SlowJobLimit>>,
    /// Committed-change signals for background maintenance requesters.
    signals: Arc<crate::maintenance::Signals>,
    /// Live runtime-pin leases of this owner instance (#450).
    pin_leases: Arc<crate::runtime_pin::Leases>,
    checkpoint_attempts: Arc<AtomicUsize>,
    #[cfg(test)]
    background_steps: StepLog,
    #[cfg(test)]
    job_rows: RowLog,
    #[cfg(test)]
    thread_size_queued: Mutex<Option<oneshot::Sender<()>>>,
    #[cfg(test)]
    inspection_progress_probe: Mutex<Option<InspectionProgressProbe>>,
    join: Mutex<Option<thread::JoinHandle<Result<(), StorageError>>>>,
    shutdown_result: Mutex<Option<Result<(), String>>>,
    shutdown_done: Notify,
}

/// Weak storage capability used by the producer reaper to publish joined retirement.
#[derive(Clone)]
pub(crate) struct GcRetirementWake {
    shared: std::sync::Weak<Shared>,
}
impl GcRetirementWake {
    pub(crate) async fn notify(
        &self,
        id: crate::compaction::WriterJobId,
    ) -> Result<(), StorageError> {
        let shared = self.shared.upgrade().ok_or(StorageError::Closed)?;
        let sender = shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned")
            .as_ref()
            .map(|lanes| lanes.foreground.clone())
            .ok_or(StorageError::Closed)?;
        let permit = sender
            .reserve_owned()
            .await
            .map_err(|_| StorageError::Closed)?;
        if shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned")
            .is_none()
        {
            return Err(StorageError::Closed);
        }
        permit.send(make_gc_retirement_job(id));
        Ok(())
    }
}
fn make_gc_retirement_job(id: crate::compaction::WriterJobId) -> Command {
    let job: Job = Box::new(move |connection, _, _, writer_gc, _, _| {
        let _ = connection;
        let _ = writer_gc.process_lifecycle_event(id);
        JobOutcome::default()
    });
    Command::Run {
        job,
        queued_at: Instant::now(),
        kind: "gc::joined_retirement",
        lane: Lane::Foreground,
        requester: None,
    }
}

/// Cloneable admission handle; all clones share one connection and shutdown gate.
#[derive(Clone)]
pub struct DbWorker {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for DbWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbWorker").finish_non_exhaustive()
    }
}

/// A request which has been admitted without waiting for a queue slot.
/// Dropping it cancels observation only; the admitted operation still runs.
pub struct DbReply<T> {
    receiver: oneshot::Receiver<Result<T, StorageError>>,
}
impl<T> DbReply<T> {
    pub async fn receive(self) -> Result<T, StorageError> {
        self.receiver.await.map_err(|_| StorageError::Closed)?
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GcCaptureAdmission {
    NoTarget,
    Cancelled,
    Started(crate::compaction::WriterJobId),
}

// A refusal returns both uncalled closures; an accepted job never does.
enum GcCaptureReply<F, L> {
    Busy(F, L),
    Finished(GcCaptureAdmission),
}

#[derive(Debug)]
pub(crate) enum GcCompletionSubmitError {
    NotAdmitted(StorageError),
    AdmittedReplyLost(StorageError),
}

struct DbOpenOptions {
    capacity: usize,
    owner: Option<Arc<dyn Send + Sync>>,
    progress: Option<crate::app::startup_stage::DbProgress>,
    startup_diagnostics: Option<crate::diagnostics::Diagnostics>,
    recovery: StartupRecovery,
    quiet_time_ms: std::num::NonZeroU32,
    #[cfg(any(test, feature = "quiet-test-support"))]
    manual_quiet: bool,
}

impl Default for DbOpenOptions {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_QUEUE_CAPACITY,
            owner: None,
            progress: None,
            startup_diagnostics: None,
            recovery: StartupRecovery::Full,
            quiet_time_ms: crate::config::Recovery::DEFAULT_QUIET_TIME_MS,
            #[cfg(any(test, feature = "quiet-test-support"))]
            manual_quiet: false,
        }
    }
}

impl DbWorker {
    pub(crate) fn wait_wakes(&self) -> crate::control::wait::wakes::Wakes {
        self.shared.wait_wakes.clone()
    }

    pub(crate) fn gc_retirement_wake(&self) -> GcRetirementWake {
        GcRetirementWake {
            shared: Arc::downgrade(&self.shared),
        }
    }

    pub(crate) async fn call_with_gc_capture_cancellable<F, L, Fut>(
        &self,
        stage: crate::compaction::GcStage,
        operation: F,
        launch: L,
        cancel: Option<tokio_util::sync::CancellationToken>,
    ) -> Result<GcCaptureAdmission, StorageError>
    where
        F: FnOnce(
                &mut Connection,
                &crate::compaction::GcStage,
            ) -> Result<crate::compaction::GcCaptureOutcome, StorageError>
            + Send
            + 'static,
        L: FnOnce(
                crate::compaction::WriterJobId,
                crate::compaction::CapturedSummaryInput,
                tokio_util::sync::CancellationToken,
            ) -> Fut
            + Send
            + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let runtime = tokio::runtime::Handle::current();
        let wake = self.gc_retirement_wake();
        let cancel = cancel.unwrap_or_default();
        let (mut operation, mut launch) = (operation, launch);
        let mut delay = Duration::from_secs(1);
        loop {
            let sender = self
                .shared
                .sender
                .lock()
                .expect("DB admission mutex poisoned")
                .as_ref()
                .map(|lanes| lanes.foreground.clone())
                .ok_or(StorageError::Closed)?;
            let (command, reply) = make_gc_capture_job(
                stage.clone(),
                operation,
                launch,
                runtime.clone(),
                wake.clone(),
            );
            if cancel.is_cancelled() {
                return Ok(GcCaptureAdmission::Cancelled);
            }
            let permit = {
                tokio::select! {biased;
                    _=cancel.cancelled()=>return Ok(GcCaptureAdmission::Cancelled),
                    permit=sender.reserve_owned()=>permit.map_err(|_|StorageError::Closed)?,
                }
            };
            {
                let admission = self
                    .shared
                    .sender
                    .lock()
                    .expect("DB admission mutex poisoned");
                if admission.is_none() {
                    return Err(StorageError::Closed);
                }
                if cancel.is_cancelled() {
                    return Ok(GcCaptureAdmission::Cancelled);
                }
                self.shared
                    .foreground_waiting
                    .fetch_add(1, Ordering::AcqRel);
                permit.send(command);
            }
            match reply.receive().await? {
                GcCaptureReply::Finished(result) => return Ok(result),
                GcCaptureReply::Busy(returned_operation, returned_launch) => {
                    operation = returned_operation;
                    launch = returned_launch;
                    crate::model::request_path::wait_backoff(&cancel, delay).await;
                    delay = (delay * 2).min(Duration::from_secs(4));
                }
            }
        }
    }

    pub(crate) async fn cancel_gc_job(
        &self,
        id: crate::compaction::WriterJobId,
    ) -> Result<bool, StorageError> {
        let (tx, rx) = oneshot::channel();
        let job: Job = Box::new(move |_, _, _, coordinator, _, _| {
            let _ = tx.send(Ok(coordinator.cancel_job(id)));
            JobOutcome::default()
        });
        self.admit(
            Lane::Foreground,
            Command::Run {
                job,
                queued_at: Instant::now(),
                kind: "gc::explicit_stop",
                lane: Lane::Foreground,
                requester: None,
            },
        )
        .await?;
        rx.await.map_err(|_| StorageError::Closed)?
    }
    pub(crate) async fn complete_gc_job_cancellable(
        &self,
        id: crate::compaction::WriterJobId,
        pending: &mut Option<Result<crate::compaction::Dispatched, crate::protocol::ApiError>>,
        cancel: Option<&tokio_util::sync::CancellationToken>,
        failure: Option<crate::compaction::GcFailureMemory>,
    ) -> Result<crate::compaction::CompletionDisposition, GcCompletionSubmitError> {
        if pending.is_none() {
            return Err(GcCompletionSubmitError::NotAdmitted(
                StorageError::InvalidInput("GC result already transferred".into()),
            ));
        }
        let sender = self
            .shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned")
            .as_ref()
            .map(|lanes| lanes.foreground.clone())
            .ok_or_else(|| GcCompletionSubmitError::NotAdmitted(StorageError::Closed))?;
        let permit = match cancel {
            Some(token) => {
                tokio::select! {biased;_=token.cancelled()=>return Err(GcCompletionSubmitError::NotAdmitted(StorageError::InvalidInput("GC completion cancelled before admission".into()))),permit=sender.reserve_owned()=>permit.map_err(|_|GcCompletionSubmitError::NotAdmitted(StorageError::Closed))?}
            }
            None => sender
                .reserve_owned()
                .await
                .map_err(|_| GcCompletionSubmitError::NotAdmitted(StorageError::Closed))?,
        };
        let reply;
        {
            let admission = self
                .shared
                .sender
                .lock()
                .expect("DB admission mutex poisoned");
            if admission.is_none() {
                return Err(GcCompletionSubmitError::NotAdmitted(StorageError::Closed));
            }
            if cancel.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
                return Err(GcCompletionSubmitError::NotAdmitted(
                    StorageError::InvalidInput("GC completion cancelled before admission".into()),
                ));
            }
            let result = pending.take().expect("checked");
            let (command, response) = make_gc_completion_job(id, result, failure);
            self.shared
                .foreground_waiting
                .fetch_add(1, Ordering::AcqRel);
            permit.send(command);
            reply = response;
        }
        reply
            .receive()
            .await
            .map_err(GcCompletionSubmitError::AdmittedReplyLost)
    }
    pub(crate) async fn adopt_gc_candidate<T, F>(
        &self,
        id: crate::compaction::WriterJobId,
        guard: tokio::sync::OwnedMutexGuard<()>,
        apply: F,
        publish: impl FnOnce(&Connection, &T) + Send + 'static,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(
                &rusqlite::Transaction<'_>,
                &crate::compaction::Dispatched,
            ) -> Result<(T, crate::compaction::GcStageFact), StorageError>
            + Send
            + 'static,
    {
        let (command, reply) = make_gc_adoption_job(id, guard, apply, publish);
        self.admit(Lane::Foreground, command).await?;
        reply.receive().await
    }

    /// Open only after acquiring the data-directory owner lock.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_with_capacity(path, DEFAULT_QUEUE_CAPACITY).await
    }

    /// Retain the owner lock on the writer thread even if every caller is dropped.
    /// The guard is released only after SQLite has actually closed.
    pub async fn open_owned(
        path: impl AsRef<Path>,
        owner: Arc<dyn Send + Sync>,
    ) -> Result<Self, StorageError> {
        Self::open_internal(
            path,
            DbOpenOptions {
                owner: Some(owner),
                ..DbOpenOptions::default()
            },
        )
        .await
    }

    pub(crate) async fn open_owned_reporting(
        path: impl AsRef<Path>,
        owner: Arc<dyn Send + Sync>,
        progress: crate::app::startup_stage::DbProgress,
        startup_diagnostics: crate::diagnostics::Diagnostics,
        recovery: StartupRecovery,
        quiet_time_ms: std::num::NonZeroU32,
    ) -> Result<Self, StorageError> {
        Self::open_internal(
            path,
            DbOpenOptions {
                owner: Some(owner),
                progress: Some(progress),
                startup_diagnostics: Some(startup_diagnostics),
                recovery,
                quiet_time_ms,
                capacity: DEFAULT_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "quiet-test-support"))]
                manual_quiet: false,
            },
        )
        .await
    }

    /// `capacity` bounds each of the foreground and background lanes.
    pub async fn open_with_capacity(
        path: impl AsRef<Path>,
        capacity: usize,
    ) -> Result<Self, StorageError> {
        Self::open_internal(
            path,
            DbOpenOptions {
                capacity,
                ..DbOpenOptions::default()
            },
        )
        .await
    }

    async fn open_internal(
        path: impl AsRef<Path>,
        options: DbOpenOptions,
    ) -> Result<Self, StorageError> {
        let DbOpenOptions {
            capacity,
            owner,
            progress,
            startup_diagnostics,
            recovery,
            quiet_time_ms,
            #[cfg(any(test, feature = "quiet-test-support"))]
            manual_quiet,
        } = options;
        if capacity == 0 {
            return Err(StorageError::Configuration(
                "queue capacity must be positive".into(),
            ));
        }
        let path = path.as_ref().to_path_buf();
        let stored_path = path.clone();
        let (foreground, foreground_receiver) = mpsc::channel(capacity);
        let (background, background_receiver) = mpsc::channel(capacity);
        let (ready_send, ready_receive) = oneshot::channel();
        let diagnostics = Arc::new(Mutex::new(None));
        let foreground_waiting = Arc::new(AtomicUsize::new(0));
        let no_progress: NoProgress = Arc::new(Mutex::new(HashMap::new()));
        let active_job: ActiveJob = Arc::new(Mutex::new(None));
        let (activity_updates, activity_receiver) = watch::channel(DbWorkerActivity::default());
        drop(activity_receiver);
        let slow_limit = Arc::new(Mutex::new(SlowJobLimit::new()));
        let next_job_id = Arc::new(AtomicU64::new(0));
        let checkpoint_attempts = Arc::new(AtomicUsize::new(0));
        let signals: Arc<crate::maintenance::Signals> = Arc::default();
        #[cfg(test)]
        let background_steps = Arc::new(Mutex::new(Vec::new()));
        #[cfg(test)]
        let job_rows = RowLog::default();
        let diagnostic_clock = DiagnosticClock::default();
        let (cleanup_failure, _) = watch::channel(None);
        #[cfg(test)]
        let injected_sqlite_errors = InjectedSqliteErrors::default();
        let worker = WorkerState {
            quiet_time: Duration::from_millis(quiet_time_ms.get().into()),
            #[cfg(any(test, feature = "quiet-test-support"))]
            manual_quiet,
            #[cfg(test)]
            injected_sqlite_errors: injected_sqlite_errors.clone(),
            cleanup_failure: cleanup_failure.clone(),
            diagnostic_clock: diagnostic_clock.clone(),
            diagnostics: diagnostics.clone(),
            foreground_waiting: foreground_waiting.clone(),
            no_progress,
            active_job: active_job.clone(),
            activity_updates: activity_updates.clone(),
            slow_limit: slow_limit.clone(),
            next_job_id: next_job_id.clone(),
            checkpoint_attempts: checkpoint_attempts.clone(),
            gc_coordinator: crate::compaction::WriterGcCoordinator::default(),
            #[cfg(test)]
            background_steps: background_steps.clone(),
            #[cfg(test)]
            job_rows: job_rows.clone(),
        };
        let join = thread::Builder::new()
            .name("shellboy-db".into())
            .spawn(move || {
                let _owner_guard = owner;
                run_worker(
                    path,
                    foreground_receiver,
                    background_receiver,
                    ready_send,
                    worker,
                    (progress, startup_diagnostics, recovery),
                )
            })
            .map_err(|error| StorageError::Worker(error.to_string()))?;
        let ready = ready_receive
            .await
            .map_err(|_| StorageError::Worker("worker exited during open".into()))?;
        if let Err(error) = ready {
            // Joining never blocks a UI or async worker OS thread.
            let _ = tokio::task::spawn_blocking(move || join.join()).await;
            return Err(error);
        }
        Ok(Self {
            shared: Arc::new(Shared {
                #[cfg(test)]
                injected_sqlite_errors,
                cleanup_failure,
                diagnostic_clock,
                wait_wakes: Default::default(),
                path: stored_path,
                diagnostics,
                sender: Mutex::new(Some(Lanes {
                    foreground,
                    background,
                })),
                foreground_waiting,
                active_job,
                activity_updates,
                slow_limit,
                pin_leases: Arc::new(crate::runtime_pin::Leases::new(signals.clone())),
                signals,
                checkpoint_attempts,
                #[cfg(test)]
                background_steps,
                #[cfg(test)]
                job_rows,
                #[cfg(test)]
                thread_size_queued: Mutex::default(),
                #[cfg(test)]
                inspection_progress_probe: Mutex::default(),
                join: Mutex::new(Some(join)),
                shutdown_result: Mutex::new(None),
                shutdown_done: Notify::new(),
            }),
        })
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn thread_size_queued_probe(&self) -> &Mutex<Option<oneshot::Sender<()>>> {
        &self.shared.thread_size_queued
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn inspection_progress_probe(&self) -> &Mutex<Option<InspectionProgressProbe>> {
        &self.shared.inspection_progress_probe
    }

    /// Observe an inspection connection without interfering with the writer queue.
    pub(crate) fn observe_inspection_with_cancel<T>(
        &self,
        connection: &mut Connection,
        kind: &str,
        queued_at: Instant,
        requester: Option<&'static str>,
        cancel: Option<tokio_util::sync::CancellationToken>,
        operation: impl FnOnce(&mut Connection) -> Result<T, crate::protocol::ApiError>,
    ) -> Result<T, StorageError> {
        let signal = cancel.map(ObservationInterrupt::new);
        if signal
            .as_ref()
            .is_some_and(|signal| signal.cancel.is_cancelled())
        {
            return Err(StorageError::ObservationCancelled);
        }
        let progress = signal
            .clone()
            .map(|signal| Box::new(move || signal.progress()) as Box<dyn Fn() -> bool + Send>);
        self.observe_inspection_progress(
            connection, kind, queued_at, requester, progress, operation,
        )
        .map_err(|error| match signal {
            Some(signal) => signal.classify(error.into()),
            None => error.into(),
        })
    }

    fn observe_inspection_progress<T>(
        &self,
        connection: &mut Connection,
        kind: &str,
        queued_at: Instant,
        requester: Option<&'static str>,
        cancel: Option<Box<dyn Fn() -> bool + Send>>,
        operation: impl FnOnce(&mut Connection) -> T,
    ) -> T {
        let started = self.shared.diagnostic_clock.now();
        let queue = started.saturating_duration_since(queued_at);
        let mut observation = statement_observation::StatementObservation::install(connection);
        let backtrace =
            statement_observation::SlowBacktrace::new(started, Some(observation.shared_counters()));
        let capture = backtrace.clone();
        let counters = observation
            .available()
            .then(|| observation.shared_counters());
        let observer = self.clone();
        let label = kind.to_owned();
        let mut reported = false;
        #[cfg(test)]
        let mut probe = {
            let mut slot = self.inspection_progress_probe().lock().unwrap();
            if slot.as_ref().is_some_and(|probe| probe.kind == kind) {
                slot.take()
            } else {
                None
            }
        };
        let granularity = PROGRESS_GRANULARITY as std::ffi::c_int;
        #[cfg(test)]
        let granularity = if probe.as_ref().is_some_and(|probe| {
            matches!(
                probe.kind,
                "ShellList" | "CompactPreview" | "AttachmentList"
            )
        }) {
            1
        } else {
            granularity
        };
        #[cfg(test)]
        INSPECTION_SNAPSHOT_STARTED.set(false);
        let installed = observation
            .connection()
            .progress_handler(
                granularity,
                Some(move || {
                    let now = observer.shared.diagnostic_clock.now();
                    capture.observe(now);
                    let elapsed = now.saturating_duration_since(started);
                    if !reported && elapsed >= SLOW_JOB_THRESHOLD {
                        reported = true;
                        if let Ok(mut limit) = observer.shared.slow_limit.try_lock()
                            && limit.admit(Instant::now())
                            && let Ok(diagnostics) = observer.shared.diagnostics.try_lock()
                            && let Some(diagnostics) = diagnostics.as_ref()
                        {
                            let snapshot = counters
                                .as_ref()
                                .and_then(|c| c.try_lock().ok().map(|c| c.snapshot()))
                                .filter(|c| c.counter_scope.is_some() || c.rows.is_some());
                            diagnostics.record_db_job_active(
                                &label,
                                "inspection",
                                elapsed,
                                snapshot,
                                capture.symbols(),
                                requester,
                            );
                        }
                    }
                    #[cfg(test)]
                    if INSPECTION_SNAPSHOT_STARTED.get()
                        && let Some(probe) = &mut probe
                        && let Some(entered) = probe.entered.take()
                    {
                        let _ = entered.send(());
                        let _ = probe.release.recv();
                    }
                    let interrupted = cancel.as_ref().is_some_and(|check| check());
                    #[cfg(test)]
                    if interrupted
                        && let Some(ack) = probe.as_mut().and_then(|probe| probe.interrupted.take())
                    {
                        let _ = ack.send(());
                    }
                    interrupted
                }),
            )
            .is_ok();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            operation(observation.connection())
        }));
        #[cfg(test)]
        INSPECTION_SNAPSHOT_STARTED.set(false);
        if installed {
            let _ = observation
                .connection()
                .progress_handler(0, None::<fn() -> bool>);
        }
        let counters = observation
            .available()
            .then(|| observation.counters())
            .filter(|c| c.counter_scope.is_some() || c.rows.is_some());
        drop(observation);
        let run = self
            .shared
            .diagnostic_clock
            .now()
            .saturating_duration_since(started);
        if (queue >= SLOW_JOB_THRESHOLD || run >= SLOW_JOB_THRESHOLD)
            && let Ok(diagnostics) = self.shared.diagnostics.try_lock()
            && let Some(diagnostics) = diagnostics.as_ref()
            && let Ok(mut limit) = self.shared.slow_limit.try_lock()
            && limit.admit(Instant::now())
        {
            diagnostics.record_db_job_with_counters(
                kind,
                queue,
                run,
                counters,
                (
                    Some("inspection"),
                    requester,
                    (run >= SLOW_JOB_THRESHOLD).then_some(self.shared.path.as_path()),
                ),
                backtrace.symbols(),
            );
        }
        match result {
            Ok(value) => value,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    /// Test fixtures only: the writer never fires its quiet deadline on its own,
    /// so idle-checkpoint maintenance writes happen only when a test asks.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(any(test, feature = "quiet-test-support"))]
    #[doc(hidden)]
    pub async fn open_with_manual_quiet(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_internal(
            path,
            DbOpenOptions {
                manual_quiet: true,
                ..DbOpenOptions::default()
            },
        )
        .await
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[allow(
        clippy::disallowed_types,
        reason = "Returns the writer's existing deadline as fixture data"
    )]
    #[cfg(test)]
    async fn quiet_test(&self, fire: bool) -> Option<Instant> {
        let lane = self
            .shared
            .sender
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .foreground
            .clone();
        let (reply, res) = oneshot::channel();
        lane.send(Command::QuietTest { fire, reply }).await.unwrap();
        res.await.unwrap()
    }

    /// Number of idle checkpoint attempts, including partial or failed attempts.
    #[doc(hidden)]
    pub fn checkpoint_attempts(&self) -> usize {
        self.shared.checkpoint_attempts.load(Ordering::SeqCst)
    }

    /// The path used to open this worker, including custom database filenames.
    pub(crate) fn path(&self) -> &Path {
        &self.shared.path
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn advance_diagnostics_clock_for_test(&self) {
        self.shared.diagnostic_clock.advance();
    }

    pub(crate) fn attach_diagnostics(&self, diagnostics: crate::diagnostics::Diagnostics) {
        *self
            .shared
            .diagnostics
            .lock()
            .expect("DB diagnostics mutex poisoned") = Some(diagnostics);
    }

    /// Producers mark committed changes here; the maintenance requester waits on it.
    pub fn signals(&self) -> &Arc<crate::maintenance::Signals> {
        &self.shared.signals
    }
    pub(crate) fn pin_leases(&self) -> &Arc<crate::runtime_pin::Leases> {
        &self.shared.pin_leases
    }

    /// Subscribe to active-job and no-progress snapshots without using the DB queue.
    pub(crate) fn subscribe_activity(&self) -> watch::Receiver<DbWorkerActivity> {
        self.shared.activity_updates.subscribe()
    }

    /// The owner observes the worker without acquiring a request slot or polling.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn inject_sqlite_error_once(&self, job: &'static str, code: i32) {
        assert!(
            self.shared
                .injected_sqlite_errors
                .lock()
                .unwrap()
                .insert(job, code)
                .is_none()
        );
    }

    pub(crate) fn cleanup_failure(&self) -> Option<StorageError> {
        self.shared
            .cleanup_failure
            .borrow()
            .clone()
            .map(StorageError::CleanupRollback)
    }

    pub(crate) async fn observe_cleanup_failure(&self) -> StorageError {
        let mut failure = self.shared.cleanup_failure.subscribe();
        let fact = failure
            .wait_for(Option::is_some)
            .await
            .expect("writer cleanup latch is owned by DbWorker");
        StorageError::CleanupRollback(fact.as_ref().unwrap().clone())
    }

    pub(crate) async fn observe_slow_jobs(&self) {
        let mut activity = self.subscribe_activity();
        loop {
            let active = activity.borrow_and_update().active.clone();
            if let Some(job) = active {
                let deadline = tokio::time::Instant::from_std(job.started + SLOW_JOB_THRESHOLD);
                tokio::select! {
                    biased;
                    changed = activity.changed() => {
                        if changed.is_err() { return; }
                        continue;
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        self.report_active_job_slow(job.id, Instant::now());
                    }
                }
            }
            if activity.changed().await.is_err() {
                return;
            }
        }
    }

    /// Emit one bounded diagnostic when an observed active job crosses the slow threshold.
    pub(crate) fn report_active_job_slow(&self, id: u64, now: Instant) {
        let active = {
            let Ok(mut current) = self.shared.active_job.try_lock() else {
                return;
            };
            let Some(active) = current.as_mut().filter(|active| active.job.id == id) else {
                return;
            };
            let elapsed = now.saturating_duration_since(active.job.started);
            if elapsed < SLOW_JOB_THRESHOLD || active.slow_reported {
                return;
            }
            active.slow_reported = true;
            let counters = active
                .counters
                .as_ref()
                .and_then(|c| c.try_lock().ok().map(|c| c.snapshot()))
                .filter(|c| c.counter_scope.is_some() || c.rows.is_some());
            (
                active.job.kind,
                active.job.lane,
                elapsed,
                counters,
                active.backtrace.clone(),
                active.requester,
            )
        };
        let Ok(mut limit) = self.shared.slow_limit.try_lock() else {
            return;
        };
        if !limit.admit(now) {
            return;
        }
        let Ok(diagnostics) = self.shared.diagnostics.try_lock() else {
            return;
        };
        if let Some(diagnostics) = diagnostics.as_ref() {
            diagnostics.record_db_job_active(
                active.0,
                active.1.as_str(),
                active.2,
                active.3,
                active.4.and_then(|trace| trace.symbols()),
                active.5,
            );
        }
    }

    /// Test-only access to the active worker's sampled VM counter.
    #[cfg(feature = "test-db-observation")]
    #[doc(hidden)]
    pub fn test_active_statement_counters(&self) -> Option<(u64, bool)> {
        let active = self.shared.active_job.lock().ok()?;
        let counters = active.as_ref()?.counters.as_ref()?.lock().ok()?;
        counters
            .counter_scope
            .map(|_| (counters.vm_steps, counters.sample_all_profiles))
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn take_background_steps(&self) -> Vec<(&'static str, u64, bool)> {
        std::mem::take(&mut *self.shared.background_steps.lock().unwrap())
    }

    /// From here on, keep the rows each worker job reads, with the job's kind.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_job_rows(&self) {
        *self.shared.job_rows.lock().unwrap() = Some(Vec::new());
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn take_job_rows(&self) -> Vec<(&'static str, u64)> {
        self.shared.job_rows.lock().unwrap().take().unwrap()
    }

    async fn admit(&self, lane: Lane, mut command: Command) -> Result<(), StorageError> {
        let sender = self
            .shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned")
            .as_ref()
            .map(|lanes| lanes.get(lane).clone())
            .ok_or(StorageError::Closed)?;
        let permit = sender
            .reserve_owned()
            .await
            .map_err(|_| StorageError::Closed)?;
        // A reserved slot is not admission. Admission is the send under this
        // lock, which `shutdown` takes before closing: a send that wins is
        // drained, one that loses is rejected with `Closed` and never runs.
        // The slot (counted by `Sender::capacity`) is released on drop (#195).
        let admission = self
            .shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned");
        if admission.is_none() {
            return Err(StorageError::Closed);
        }
        // Queue time excludes the asynchronous wait for a lane slot.
        if let Command::Run { queued_at, .. } = &mut command {
            *queued_at = self.shared.diagnostic_clock.now();
        }
        if lane == Lane::Foreground {
            // Counted before the worker can take it; the worker decrements.
            self.shared
                .foreground_waiting
                .fetch_add(1, Ordering::AcqRel);
        }
        permit.send(command);
        Ok(())
    }

    /// Foreground lane. Wait asynchronously for bounded admission, then await the
    /// durable result. A cancelled caller does not cancel an admitted transaction.
    pub async fn call<T, F>(&self, operation: F) -> Result<T, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        let (command, reply) = make_job(operation);
        self.admit(Lane::Foreground, command).await?;
        reply.receive().await
    }

    /// Preserve writer ordering for an observation without letting a cancelled
    /// observer start SQL or release admission while its SQL is still running.
    pub(crate) async fn admit_observation<T, F>(
        &self,
        requester: Option<&'static str>,
        cancel: tokio_util::sync::CancellationToken,
        operation: F,
    ) -> Result<impl std::future::Future<Output = Result<T, StorageError>> + use<T, F>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        self.admit_observation_with_progress(requester, "observation", cancel, || false, operation)
            .await
    }

    async fn admit_observation_with_progress<T, F, B>(
        &self,
        requester: Option<&'static str>,
        kind: &'static str,
        cancel: tokio_util::sync::CancellationToken,
        budget: B,
        operation: F,
    ) -> Result<
        impl std::future::Future<Output = Result<T, StorageError>> + use<T, F, B>,
        StorageError,
    >
    where
        T: Send + 'static,
        B: Fn() -> bool + Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        const QUEUED: usize = 0;
        const RUNNING: usize = 1;
        const CANCELLED: usize = 2;
        let phase = Arc::new(AtomicUsize::new(QUEUED));
        let worker = phase.clone();
        let signal = ObservationInterrupt::new(cancel.clone());
        let progress = signal.clone();
        let (mut command, reply) = make_job_with_progress(
            move |db| {
                if worker
                    .compare_exchange(QUEUED, RUNNING, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
                    || signal.cancel.is_cancelled()
                {
                    return Err(StorageError::ObservationCancelled);
                }
                operation(db).map_err(|error| signal.classify(error))
            },
            move || progress.progress() || budget(),
        );
        if let Command::Run {
            requester: slot,
            kind: label,
            ..
        } = &mut command
        {
            *slot = requester;
            *label = kind;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(StorageError::ObservationCancelled),
            result = self.admit(Lane::Foreground, command) => result?,
        }
        Ok(async move {
            let receive = reply.receive();
            tokio::pin!(receive);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    if phase.compare_exchange(QUEUED, CANCELLED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                        Err(StorageError::ObservationCancelled)
                    } else {
                        receive.await
                    }
                }
                result = &mut receive => result,
            }
        })
    }

    /// A foreground writer job with one scoped discovery budget. The job's
    /// existing progress callback remains the sole callback on the connection.
    pub(crate) async fn call_with_read_budget<T, F>(
        &self,
        kind: &'static str,
        cancel: tokio_util::sync::CancellationToken,
        operation: F,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection, &WriterReadBudget) -> Result<T, StorageError> + Send + 'static,
    {
        let budget = Arc::new(WriterReadBudget::default());
        let progress = budget.clone();
        self.admit_observation_with_progress(
            None,
            kind,
            cancel,
            move || progress.progress(),
            move |connection| operation(connection, &budget),
        )
        .await?
        .await
    }

    pub(crate) async fn call_with_requester<T, F>(
        &self,
        requester: Option<&'static str>,
        operation: F,
    ) -> Result<T, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        self.admit_with_requester(requester, operation)
            .await?
            .receive()
            .await
    }

    /// Return the receipt after writer admission, separately from completion.
    pub(crate) async fn admit_with_requester<T, F>(
        &self,
        requester: Option<&'static str>,
        operation: F,
    ) -> Result<DbReply<T>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        let (mut command, reply) = make_job(operation);
        if let Command::Run {
            requester: slot, ..
        } = &mut command
        {
            *slot = requester;
        }
        self.admit(Lane::Foreground, command).await?;
        Ok(reply)
    }

    /// Background lane, reached only through [`BackgroundRequester::unit`]:
    /// work that no request awaits and that can be rolled back and retried
    /// from committed state (storage design #171).
    /// Once [`BACKGROUND_STEP_BUDGET`] is exceeded while a foreground job
    /// waits, SQLite is interrupted, nothing more commits, the open
    /// transaction rolls back and the result is [`Background::Deferred`].
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    async fn call_background<T, F>(&self, operation: F) -> Result<Background<T>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        self.call_background_kind(job_kind::<F>(), operation).await
    }

    async fn call_background_kind<T, F>(
        &self,
        kind: &'static str,
        operation: F,
    ) -> Result<Background<T>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        self.admit_background_kind(kind, operation)
            .await?
            .receive()
            .await
    }

    /// Background admission alone: returns once the job is in the lane (or
    /// rejected), so a later shutdown is guaranteed to drain it.
    async fn admit_background_kind<T, F>(
        &self,
        kind: &'static str,
        operation: F,
    ) -> Result<DbReply<Background<T>>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        let (mut command, reply) = make_background_job(operation);
        if let Command::Run { kind: named, .. } = &mut command {
            // The requester's closure, not the wrapper, names the kind.
            *named = kind;
        }
        self.admit(Lane::Background, command).await?;
        Ok(reply)
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(any(test, feature = "quiet-test-support"))]
    #[doc(hidden)]
    pub fn try_call<T, F>(&self, operation: F) -> Result<DbReply<T>, mpsc::error::TrySendError<()>>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
    {
        let admission = self
            .shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned");
        let sender = &admission
            .as_ref()
            .ok_or(mpsc::error::TrySendError::Closed(()))?
            .foreground;
        let (mut command, reply) = make_job(operation);
        if let Command::Run { queued_at, .. } = &mut command {
            *queued_at = self.shared.diagnostic_clock.now();
        }
        self.shared
            .foreground_waiting
            .fetch_add(1, Ordering::AcqRel);
        sender.try_send(command).map_err(|error| {
            self.shared
                .foreground_waiting
                .fetch_sub(1, Ordering::AcqRel);
            match error {
                mpsc::error::TrySendError::Full(_) => mpsc::error::TrySendError::Full(()),
                mpsc::error::TrySendError::Closed(_) => mpsc::error::TrySendError::Closed(()),
            }
        })?;
        Ok(reply)
    }

    /// Close admission across every clone, drain accepted jobs in both lanes,
    /// close SQLite, and join the writer before the caller releases the
    /// data-directory owner lock. The actual shutdown is spawned so dropping
    /// this future cannot strand it.
    pub async fn shutdown(&self) -> Result<(), StorageError> {
        let lanes = self
            .shared
            .sender
            .lock()
            .expect("DB admission mutex poisoned")
            .take();
        if let Some(lanes) = lanes {
            let shared = self.shared.clone();
            tokio::spawn(async move {
                let _ = lanes.foreground.send(Command::Shutdown).await;
                drop(lanes);
                let join = shared.join.lock().expect("DB join mutex poisoned").take();
                let outcome = match join {
                    Some(join) => match tokio::task::spawn_blocking(move || join.join()).await {
                        Ok(Ok(result)) => result.map_err(|error| error.to_string()),
                        Ok(Err(_)) => Err("database worker panicked".into()),
                        Err(error) => Err(error.to_string()),
                    },
                    None => Err("database writer join handle missing".into()),
                };
                *shared
                    .shutdown_result
                    .lock()
                    .expect("DB result mutex poisoned") = Some(outcome);
                shared.shutdown_done.notify_waiters();
            });
        }
        loop {
            // Register before checking the result to avoid a lost notification.
            let notified = self.shared.shutdown_done.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(result) = self
                .shared
                .shutdown_result
                .lock()
                .expect("DB result mutex poisoned")
                .as_ref()
            {
                return result.clone().map_err(StorageError::Worker);
            }
            notified.await;
        }
    }
}

/// The declared row or batch bound of one background unit. The closure must
/// apply it as `LIMIT` on an indexed path (storage design #171, rule 1).
#[derive(Clone, Copy, Debug)]
pub struct Limit(std::num::NonZeroU32);
impl Limit {
    pub fn get(self) -> i64 {
        i64::from(self.0.get())
    }
    pub fn rows(self) -> usize {
        self.0.get() as usize
    }
}

/// The only way to issue background DB work. Each requester owns exactly one
/// handle; it is not `Clone` and `unit` takes `&mut self`, so a requester has
/// at most one outstanding request (storage design #171, rule 2).
pub struct BackgroundRequester {
    database: DbWorker,
}
impl std::fmt::Debug for BackgroundRequester {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundRequester")
            .finish_non_exhaustive()
    }
}
impl BackgroundRequester {
    pub fn new(database: DbWorker) -> Self {
        Self { database }
    }
    /// Run one declared bounded unit on the background lane.
    pub async fn unit<T, F>(
        &mut self,
        limit: std::num::NonZeroU32,
        operation: F,
    ) -> Result<Background<T>, StorageError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection, Limit) -> Result<T, StorageError> + Send + 'static,
    {
        let limit = Limit(limit);
        self.database
            .call_background_kind(job_kind::<F>(), move |connection| {
                operation(connection, limit)
            })
            .await
    }
}

fn finish_transaction<T>(
    connection: &Connection,
    result: &mut Result<T, StorageError>,
    cleanup: &CleanupLatch,
) {
    if !connection.is_autocommit() {
        if let Err(error) = connection.execute_batch("ROLLBACK") {
            let error = Arc::new(error);
            cleanup.send_replace(Some(error.clone()));
            *result = Err(StorageError::CleanupRollback(error));
        } else if result.is_ok() {
            *result = Err(StorageError::UncommittedTransaction);
        }
    }
}

fn make_gc_capture_job<F, L, Fut>(
    stage: crate::compaction::GcStage,
    operation: F,
    launch: L,
    runtime: tokio::runtime::Handle,
    wake: GcRetirementWake,
) -> (Command, DbReply<GcCaptureReply<F, L>>)
where
    F: FnOnce(
            &mut Connection,
            &crate::compaction::GcStage,
        ) -> Result<crate::compaction::GcCaptureOutcome, StorageError>
        + Send
        + 'static,
    L: FnOnce(
            crate::compaction::WriterJobId,
            crate::compaction::CapturedSummaryInput,
            tokio_util::sync::CancellationToken,
        ) -> Fut
        + Send
        + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(move |db, _, _slow, coordinator, cleanup, _| {
        if !coordinator.can_install_capture() {
            let _ = sender.send(Ok(GcCaptureReply::Busy(operation, launch)));
            return JobOutcome::default();
        }
        let mut result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(db, &stage)))
                .unwrap_or(Err(StorageError::JobPanicked));
        finish_transaction(db, &mut result, cleanup);
        let result = result.and_then(|capture| match capture {
            crate::compaction::GcCaptureOutcome::NoTarget => Ok(GcCaptureAdmission::NoTarget),
            crate::compaction::GcCaptureOutcome::Cancelled => Ok(GcCaptureAdmission::Cancelled),
            crate::compaction::GcCaptureOutcome::Captured(captured) => coordinator
                .install_after_commit(db, *captured, stage, runtime, wake, launch)
                .map(GcCaptureAdmission::Started)
                .map_err(|message| StorageError::InvalidInput(message.into())),
        });
        let _ = sender.send(result.map(GcCaptureReply::Finished));
        JobOutcome::default()
    });
    (
        Command::Run {
            job,
            queued_at: Instant::now(),
            kind: "gc::capture_commit",
            lane: Lane::Foreground,
            requester: None,
        },
        DbReply { receiver },
    )
}
fn make_gc_completion_job(
    id: crate::compaction::WriterJobId,
    result: Result<crate::compaction::Dispatched, crate::protocol::ApiError>,
    failure: Option<crate::compaction::GcFailureMemory>,
) -> (Command, DbReply<crate::compaction::CompletionDisposition>) {
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(move |db, _, _, coordinator, cleanup, _| {
        let write = if result.is_err() && coordinator.failure_write_allowed(id) {
            failure.map(|failure| match db.transaction() {
                Ok(tx) => match crate::compaction::remember_gc_failure_tx(&tx, &failure) {
                    Ok(wrote) => {
                        if wrote {
                            tx.commit().map(|_| ()).map_err(StorageError::from)
                        } else {
                            Ok(())
                        }
                    }
                    Err(error) => Err(error),
                },
                Err(error) => Err(StorageError::from(error)),
            })
        } else {
            None
        };
        let completion = Ok(coordinator.complete_job(id, result));
        let mut result = write.unwrap_or(Ok(())).and(completion);
        finish_transaction(db, &mut result, cleanup);
        let _ = sender.send(result);
        JobOutcome::default()
    });
    (
        Command::Run {
            job,
            queued_at: Instant::now(),
            kind: "gc::compute_completion",
            lane: Lane::Foreground,
            requester: None,
        },
        DbReply { receiver },
    )
}
fn make_gc_adoption_job<T, F>(
    id: crate::compaction::WriterJobId,
    guard: tokio::sync::OwnedMutexGuard<()>,
    apply: F,
    publish: impl FnOnce(&Connection, &T) + Send + 'static,
) -> (Command, DbReply<T>)
where
    T: Send + 'static,
    F: FnOnce(
            &rusqlite::Transaction<'_>,
            &crate::compaction::Dispatched,
        ) -> Result<(T, crate::compaction::GcStageFact), StorageError>
        + Send
        + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(move |db, _, _, coordinator, cleanup, _| {
        let mut result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let value = coordinator.adopt_ready_candidate(db, id, apply)?;
            publish(db, &value);
            Ok(value)
        }))
        .unwrap_or(Err(StorageError::JobPanicked));
        finish_transaction(db, &mut result, cleanup);
        drop(guard);
        let _ = sender.send(result);
        JobOutcome::default()
    });
    (
        Command::Run {
            job,
            queued_at: Instant::now(),
            kind: "gc::strict_adoption",
            lane: Lane::Foreground,
            requester: None,
        },
        DbReply { receiver },
    )
}

fn make_job<T, F>(operation: F) -> (Command, DbReply<T>)
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
{
    make_job_with_progress(operation, || false)
}

fn execute_job_operation<T>(
    connection: &mut Connection,
    _fault: Option<i32>,
    operation: impl FnOnce(&mut Connection) -> Result<T, StorageError>,
) -> Result<T, StorageError> {
    #[cfg(test)]
    if let Some(code) = _fault {
        return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None).into());
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(connection)))
        .unwrap_or(Err(StorageError::JobPanicked))
}

fn make_job_with_progress<T, F>(
    operation: F,
    mut progress: impl FnMut() -> bool + Send + 'static,
) -> (Command, DbReply<T>)
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(
        move |connection: &mut Connection, _, slow_backtrace, _, cleanup, fault| {
            let installed = connection
                .progress_handler(
                    PROGRESS_GRANULARITY as std::ffi::c_int,
                    Some(move || {
                        slow_backtrace.observe(Instant::now());
                        progress()
                    }),
                )
                .is_ok();
            let mut result = execute_job_operation(connection, fault, operation);
            if installed {
                let _ = connection.progress_handler(0, None::<fn() -> bool>);
            }
            finish_transaction(connection, &mut result, cleanup);
            let _ = sender.send(result);
            JobOutcome::default()
        },
    );
    (
        Command::Run {
            job,
            queued_at: Instant::now(),
            kind: job_kind::<F>(),
            lane: Lane::Foreground,
            requester: None,
        },
        DbReply { receiver },
    )
}

#[derive(Default)]
pub(crate) struct WriterReadBudget {
    remaining: AtomicU64,
    hit: AtomicBool,
}

impl WriterReadBudget {
    fn progress(&self) -> bool {
        let remaining = self.remaining.load(Ordering::Relaxed);
        if remaining == 0 {
            return false;
        }
        self.remaining.store(remaining - 1, Ordering::Relaxed);
        if remaining == 1 {
            self.hit.store(true, Ordering::Relaxed);
        }
        remaining == 1
    }

    /// None denotes only the interrupt issued by this scope's own budget.
    pub(crate) fn query<T>(
        &self,
        ticks: u64,
        read: impl FnOnce() -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Option<T>> {
        assert!(ticks > 0);
        self.hit.store(false, Ordering::Relaxed);
        self.remaining.store(ticks, Ordering::Relaxed);
        let result = read();
        self.remaining.store(0, Ordering::Relaxed);
        let exhausted = self.hit.swap(false, Ordering::Relaxed);
        match result {
            Err(rusqlite::Error::SqliteFailure(code, _))
                if exhausted && code.code == rusqlite::ErrorCode::OperationInterrupted =>
            {
                Ok(None)
            }
            other => other.map(Some),
        }
    }
}

/// Budget state shared by the progress handler and commit hook of one job.
#[derive(Default)]
struct StepBudget {
    ticks: AtomicU64,
    hit: AtomicBool,
}

fn make_background_job<T, F>(operation: F) -> (Command, DbReply<Background<T>>)
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, StorageError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let job: Job = Box::new(
        move |connection: &mut Connection,
              waiting: &Arc<AtomicUsize>,
              slow_backtrace,
              _,
              cleanup,
              fault| {
            let budget = Arc::new(StepBudget::default());
            let (handler_budget, hook_budget) = (budget.clone(), budget.clone());
            let waiting = waiting.clone();
            let limit = BACKGROUND_STEP_BUDGET.div_ceil(PROGRESS_GRANULARITY);
            // Sticky: after the hit every later step is interrupted and every
            // later COMMIT (explicit or autocommit) becomes a rollback, even if
            // the closure swallows the interrupt error.
            let installed = connection
                .progress_handler(
                    PROGRESS_GRANULARITY as std::ffi::c_int,
                    Some(move || {
                        slow_backtrace.observe(Instant::now());
                        if handler_budget.hit.load(Ordering::Acquire) {
                            return true;
                        }
                        let ticks = handler_budget.ticks.fetch_add(1, Ordering::AcqRel) + 1;
                        if ticks > limit && waiting.load(Ordering::Acquire) > 0 {
                            handler_budget.hit.store(true, Ordering::Release);
                            return true;
                        }
                        false
                    }),
                )
                .and_then(|()| {
                    connection.commit_hook(Some(move || hook_budget.hit.load(Ordering::Acquire)))
                });
            let mut result = match installed {
                Err(error) => Err(StorageError::from(error)),
                Ok(()) => execute_job_operation(connection, fault, operation),
            };
            // Remove both hooks before the cleanup ROLLBACK so it cannot be interrupted.
            let _ = connection.progress_handler(0, None::<fn() -> bool>);
            let _ = connection.commit_hook(None::<fn() -> bool>);
            finish_transaction(connection, &mut result, cleanup);
            let deferred = cleanup.borrow().is_none() && budget.hit.load(Ordering::Acquire);
            let steps = budget.ticks.load(Ordering::Acquire) * PROGRESS_GRANULARITY;
            let reply = if deferred {
                Ok(Background::Deferred)
            } else {
                result.map(Background::Done)
            };
            let _ = sender.send(reply);
            JobOutcome {
                steps,
                deferred,
                background: true,
            }
        },
    );
    (
        Command::Run {
            job,
            queued_at: Instant::now(),
            kind: job_kind::<F>(),
            lane: Lane::Background,
            requester: None,
        },
        DbReply { receiver },
    )
}

// Closure type names are compiler-provided source identifiers, not captured values.
fn job_kind<F>() -> &'static str {
    let name = std::any::type_name::<F>();
    let name = name.split("::{{closure}}").next().unwrap_or(name);
    name.trim_start_matches("shellboy::")
}

pub(crate) const SLOW_JOB_THRESHOLD: Duration = Duration::from_secs(1);
const SLOW_JOB_WINDOW: Duration = Duration::from_secs(60);
const SLOW_JOBS_PER_WINDOW: u8 = 10;

struct SlowJobLimit {
    window: Instant,
    emitted: u8,
}
impl SlowJobLimit {
    fn new() -> Self {
        Self {
            window: Instant::now(),
            emitted: 0,
        }
    }
    fn admit(&mut self, now: Instant) -> bool {
        if now.duration_since(self.window) >= SLOW_JOB_WINDOW {
            self.window = now;
            self.emitted = 0;
        }
        if self.emitted >= SLOW_JOBS_PER_WINDOW {
            return false;
        }
        self.emitted += 1;
        true
    }
}

struct WorkerState {
    quiet_time: Duration,
    #[cfg(any(test, feature = "quiet-test-support"))]
    manual_quiet: bool,
    #[cfg(test)]
    injected_sqlite_errors: InjectedSqliteErrors,
    cleanup_failure: CleanupLatch,
    diagnostic_clock: DiagnosticClock,
    diagnostics: Arc<Mutex<Option<crate::diagnostics::Diagnostics>>>,
    foreground_waiting: Arc<AtomicUsize>,
    no_progress: NoProgress,
    active_job: ActiveJob,
    activity_updates: watch::Sender<DbWorkerActivity>,
    slow_limit: Arc<Mutex<SlowJobLimit>>,
    next_job_id: Arc<AtomicU64>,
    checkpoint_attempts: Arc<AtomicUsize>,
    gc_coordinator: crate::compaction::WriterGcCoordinator,
    #[cfg(test)]
    background_steps: StepLog,
    #[cfg(test)]
    job_rows: RowLog,
}

/// Two bounded lanes taken in strict alternation when both hold work, so a
/// foreground job waits for at most one background unit and background work
/// still advances under sustained foreground load.
struct LaneReceivers {
    foreground: mpsc::Receiver<Command>,
    background: mpsc::Receiver<Command>,
    foreground_open: bool,
    background_open: bool,
    /// The previous job was foreground, so a waiting background job goes next.
    background_turn: bool,
    /// Blocks only the DB OS thread; uses the time driver but not the I/O driver.
    runtime: tokio::runtime::Runtime,
}

enum WriterWake {
    Command(Command),
    Quiet,
    Closed,
}

impl LaneReceivers {
    fn try_lane(&mut self, lane: Lane) -> Option<Command> {
        let (receiver, open) = match lane {
            Lane::Foreground => (&mut self.foreground, &mut self.foreground_open),
            Lane::Background => (&mut self.background, &mut self.background_open),
        };
        if !*open {
            return None;
        }
        match receiver.try_recv() {
            Ok(command) => Some(command),
            Err(mpsc::error::TryRecvError::Empty) => None,
            Err(mpsc::error::TryRecvError::Disconnected) => {
                *open = false;
                None
            }
        }
    }

    fn next(&mut self, quiet_at: Option<Instant>) -> WriterWake {
        loop {
            let order = if self.background_turn {
                [Lane::Background, Lane::Foreground]
            } else {
                [Lane::Foreground, Lane::Background]
            };
            for lane in order {
                if let Some(command) = self.try_lane(lane) {
                    return WriterWake::Command(command);
                }
            }
            if !self.foreground_open && !self.background_open {
                return WriterWake::Closed;
            }
            let (foreground_open, background_open) = (self.foreground_open, self.background_open);
            let (foreground, background) = (&mut self.foreground, &mut self.background);
            let woke = self.runtime.block_on(async {
                tokio::select! {
                    biased;
                    command = foreground.recv(), if foreground_open => Some((Lane::Foreground, command)),
                    command = background.recv(), if background_open => Some((Lane::Background, command)),
                    () = async {
                        tokio::time::sleep_until(quiet_at.expect("armed quiet deadline").into()).await;
                    }, if quiet_at.is_some() => None,
                }
            });
            match woke {
                Some((_, Some(command))) => return WriterWake::Command(command),
                Some((Lane::Foreground, None)) => self.foreground_open = false,
                Some((Lane::Background, None)) => self.background_open = false,
                None => return WriterWake::Quiet,
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.foreground.is_empty() && self.background.is_empty()
    }

    fn close(&mut self) {
        self.foreground.close();
        self.background.close();
    }
}

fn idle_checkpoint(connection: &Connection, state: &WorkerState) -> bool {
    use crate::diagnostics::IdleCheckpointOutcome;

    #[cfg(test)]
    checkpoint_tests::abort_at("before");
    // PASSIVE never waits on a reader. A partial or failed attempt stays armed.
    let result = connection.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    });
    let mut outcome = match result {
        Ok((0, frames, copied)) if frames >= 0 && frames == copied => {
            IdleCheckpointOutcome::Complete
        }
        Ok(_) => IdleCheckpointOutcome::Incomplete,
        Err(_) => IdleCheckpointOutcome::Error,
    };
    if outcome == IdleCheckpointOutcome::Complete {
        #[cfg(test)]
        checkpoint_tests::abort_at("after");
        if dirty_units::retire(connection).is_err() {
            outcome = IdleCheckpointOutcome::Error;
        } else {
            #[cfg(test)]
            checkpoint_tests::abort_at("after_clear");
        }
    }
    if let Some(diagnostics) = state
        .diagnostics
        .lock()
        .expect("diagnostics mutex")
        .as_ref()
    {
        diagnostics.record_idle_checkpoint(outcome, state.quiet_time.as_millis() as u64);
    }
    state.checkpoint_attempts.fetch_add(1, Ordering::SeqCst);
    outcome == IdleCheckpointOutcome::Complete
}

fn checkpoint_on_quiet(
    connection: &Connection,
    state: &WorkerState,
    deadline: &mut Option<Instant>,
    observed: &mut u64,
) {
    let started = Instant::now();
    let complete = idle_checkpoint(connection, state);
    *observed = connection.total_changes();
    *deadline = (!complete).then_some(started + state.quiet_time);
}

fn run_worker(
    path: PathBuf,
    foreground: mpsc::Receiver<Command>,
    background: mpsc::Receiver<Command>,
    ready: oneshot::Sender<Result<(), StorageError>>,
    mut state: WorkerState,
    startup: (
        Option<crate::app::startup_stage::DbProgress>,
        Option<crate::diagnostics::Diagnostics>,
        StartupRecovery,
    ),
) -> Result<(), StorageError> {
    let (progress, startup_diagnostics, recovery) = startup;
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(StorageError::Worker(error.to_string())));
            return Ok(());
        }
    };
    let mut connection = match open_connection(
        &path,
        progress.as_ref(),
        startup_diagnostics.as_ref(),
        recovery,
    ) {
        Ok(connection) => connection,
        Err(error) => {
            let _ = ready.send(Err(error));
            return Ok(());
        }
    };
    if ready.send(Ok(())).is_err() {
        return Ok(());
    }
    let mut lanes = LaneReceivers {
        foreground,
        background,
        foreground_open: true,
        background_open: true,
        background_turn: false,
        runtime,
    };
    let mut observed_changes = connection.total_changes();
    #[cfg(any(test, feature = "quiet-test-support"))]
    let auto_quiet = !state.manual_quiet;
    #[cfg(not(any(test, feature = "quiet-test-support")))]
    let auto_quiet = true;
    let mut quiet_at = dirty_units::pending(&connection)
        .unwrap_or(true)
        .then(|| Instant::now() + state.quiet_time);
    let mut budget_limit = SlowJobLimit::new();
    let mut no_progress_limit = SlowJobLimit::new();
    loop {
        let command = match lanes.next(quiet_at.filter(|_| auto_quiet)) {
            WriterWake::Command(command) => command,
            WriterWake::Closed => break,
            WriterWake::Quiet => {
                if !lanes.is_empty() {
                    continue;
                }
                checkpoint_on_quiet(&connection, &state, &mut quiet_at, &mut observed_changes);
                continue;
            }
        };
        match command {
            Command::Run {
                job,
                queued_at,
                kind,
                lane,
                requester,
            } => {
                if lane == Lane::Foreground {
                    state.foreground_waiting.fetch_sub(1, Ordering::AcqRel);
                }
                lanes.background_turn = lane == Lane::Foreground;
                let started = Instant::now();
                let measured_start = state.diagnostic_clock.now();
                let queue = measured_start.saturating_duration_since(queued_at);
                let job_id = state.next_job_id.fetch_add(1, Ordering::Relaxed);
                let _activity_guard = ActiveJobGuard::start(
                    job_id,
                    kind,
                    lane,
                    started,
                    state.active_job.clone(),
                    state.no_progress.clone(),
                    state.activity_updates.clone(),
                );
                let mut observation =
                    statement_observation::StatementObservation::install(&mut connection);
                let slow_backtrace = statement_observation::SlowBacktrace::new(
                    started,
                    Some(observation.shared_counters()),
                );
                if let Ok(mut active) = state.active_job.lock()
                    && let Some(active) = active.as_mut().filter(|active| active.job.id == job_id)
                {
                    if observation.available() {
                        active.counters = Some(observation.shared_counters());
                    }
                    active.backtrace = Some(slow_backtrace.clone());
                    active.requester = requester;
                }
                #[cfg(test)]
                let fault = state
                    .injected_sqlite_errors
                    .lock()
                    .unwrap()
                    .remove(requester.unwrap_or(kind));
                #[cfg(not(test))]
                let fault = None;
                let outcome = job(
                    observation.connection(),
                    &state.foreground_waiting,
                    slow_backtrace.clone(),
                    &mut state.gc_coordinator,
                    &state.cleanup_failure,
                    fault,
                );
                if state.cleanup_failure.borrow().is_some() {
                    // Queued jobs must never run on a connection with an unresolved transaction.
                    break;
                }
                let counters = observation
                    .available()
                    .then(|| observation.counters())
                    .filter(|c| c.counter_scope.is_some() || c.rows.is_some());
                drop(observation);
                #[cfg(test)]
                if let Some(log) = state.job_rows.lock().unwrap().as_mut() {
                    let rows = counters.as_ref().and_then(|counters| counters.rows);
                    log.push((kind, rows.expect("the worker counts rows")));
                }
                let run = state
                    .diagnostic_clock
                    .now()
                    .saturating_duration_since(measured_start);
                let diagnostics = state.diagnostics.try_lock().ok();
                let diagnostics = diagnostics.as_ref().and_then(|guard| guard.as_ref());
                let name = || kind.replace("::", ".");
                if (queue >= SLOW_JOB_THRESHOLD || run >= SLOW_JOB_THRESHOLD)
                    && let Some(diagnostics) = diagnostics
                    && let Ok(mut limit) = state.slow_limit.try_lock()
                    && limit.admit(Instant::now())
                {
                    diagnostics.record_db_job_with_counters(
                        &name(),
                        queue,
                        run,
                        counters,
                        (
                            Some(lane.as_str()),
                            requester,
                            (run >= SLOW_JOB_THRESHOLD).then_some(path.as_path()),
                        ),
                        slow_backtrace.symbols(),
                    );
                }
                if outcome.background {
                    #[cfg(test)]
                    state.background_steps.lock().unwrap().push((
                        kind,
                        outcome.steps,
                        outcome.deferred,
                    ));
                    let deferrals = {
                        let mut map = state
                            .no_progress
                            .lock()
                            .expect("DB no-progress mutex poisoned");
                        if outcome.deferred {
                            let count = map.entry(kind).or_insert(0);
                            *count = count.saturating_add(1);
                            *count
                        } else {
                            map.remove(kind);
                            0
                        }
                    };
                    if outcome.deferred
                        && let Some(diagnostics) = diagnostics
                    {
                        if budget_limit.admit(Instant::now()) {
                            diagnostics.record_db_budget(&name(), outcome.steps, queue, run);
                        }
                        if deferrals == NO_PROGRESS_DEFERRALS
                            && no_progress_limit.admit(Instant::now())
                        {
                            diagnostics.record_db_no_progress(&name(), deferrals);
                        }
                    }
                }
            }
            #[cfg(test)]
            Command::QuietTest { fire, reply } => {
                assert!(state.manual_quiet);
                let before = quiet_at;
                if fire && before.is_some() {
                    checkpoint_on_quiet(&connection, &state, &mut quiet_at, &mut observed_changes);
                }
                let _ = reply.send(before);
                continue;
            }
            Command::Shutdown => {
                // Admission is already closed; run every admitted job in both
                // lanes before the final checkpoint and close.
                lanes.close();
                quiet_at = None;
                continue;
            }
        }
        let changes = connection.total_changes();
        if changes != observed_changes {
            observed_changes = changes;
            quiet_at = Some(Instant::now() + state.quiet_time);
        } else if auto_quiet && quiet_at.is_some_and(|deadline| Instant::now() >= deadline) {
            // A ready command wins, but a read backlog cannot defer an expired deadline.
            checkpoint_on_quiet(&connection, &state, &mut quiet_at, &mut observed_changes);
        }
    }
    drop(lanes.foreground);
    drop(lanes.background);
    // Under normal shutdown all accepted commands have completed. Admission is closed, so any producer
    // not yet admitted to a writer command observes Closed and exits; join it here
    // before SQLite closes. Commands admitted before shutdown were drained above.
    if !lanes.runtime.block_on(state.gc_coordinator.shutdown()) {
        return Err(StorageError::Worker(
            "GC producer shutdown did not acknowledge retirement".into(),
        ));
    }
    if let Some(error) = state.cleanup_failure.borrow().clone() {
        return Err(StorageError::CleanupRollback(error));
    }
    // A concurrent reader may keep an older snapshot, preventing truncation.
    // That status does not invalidate committed WAL frames or the writer close.
    // Actual checkpoint/close errors still propagate as storage failures.
    let _busy = connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        row.get::<_, i64>(0)
    })?;
    connection
        .close()
        .map_err(|(_, error)| StorageError::Sqlite(error))
}

pub(crate) fn register_vec() -> Result<(), StorageError> {
    static REGISTERED: OnceLock<i32> = OnceLock::new();
    let status = *REGISTERED.get_or_init(|| {
        // SAFETY: this pinned sqlite-vec function is the SQLite extension entry
        // point ABI. Upstream's Rust binding declares it without arguments; the
        // explicit transmute restores SQLite's documented callback signature.
        // It is statically linked into the same bundled SQLite, never unloaded,
        // and registration occurs once before this worker opens any connection.
        unsafe {
            rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute::<
                *const (),
                unsafe extern "C" fn(
                    *mut rusqlite::ffi::sqlite3,
                    *mut *mut std::ffi::c_char,
                    *const rusqlite::ffi::sqlite3_api_routines,
                ) -> std::ffi::c_int,
            >(
                sqlite_vec::sqlite3_vec_init as *const ()
            )))
        }
    });
    if status != rusqlite::ffi::SQLITE_OK {
        return Err(StorageError::Configuration(format!(
            "sqlite-vec registration returned {status}"
        )));
    }
    Ok(())
}

struct StartupDbTrace<'a> {
    stage: crate::shared::startup::StartupStage,
    start: Instant,
    version: Option<u32>,
    completed_check: Option<crate::startup::CompletedCheck>,
    scoped_verification_failed: bool,
    diagnostics: Option<&'a crate::diagnostics::Diagnostics>,
    progress: Option<&'a crate::app::startup_stage::DbProgress>,
}
impl StartupDbTrace<'_> {
    fn next(
        &mut self,
        stage: crate::shared::startup::StartupStage,
        migration: Option<crate::app::startup_stage::Migration>,
    ) {
        self.record();
        if let Some(progress) = self.progress
            && stage != self.stage
        {
            crate::app::startup_stage::publish(&progress.directory, stage);
        }
        if let Some(publisher) = self.progress.and_then(|p| p.publisher.as_ref()) {
            publisher.stage(stage, migration);
        }
        self.completed_check = None;
        self.stage = stage;
        self.version = migration.map(|ordinal| ordinal.version);
        self.start = Instant::now();
        if let Some(progress) = self.progress.and_then(|progress| progress.watch.as_ref()) {
            progress.send_modify(|state| {
                state.stage = stage;
                state.migration = migration.map(|ordinal| (ordinal.current, ordinal.total));
            });
        }
    }
    fn record(&self) {
        if let Some(diagnostics) = self.diagnostics {
            diagnostics.record_startup_stage_detail(
                self.stage,
                self.start.elapsed(),
                self.version,
                self.completed_check,
            );
        }
    }

    fn quick_check(
        &mut self,
        connection: &mut Connection,
        path: &Path,
    ) -> Result<(), StorageError> {
        use crate::shared::startup::StartupStage;
        self.next(StartupStage::DatabaseQuickCheck, None);
        self.completed_check = startup_activity::check(
            connection,
            path,
            self.progress
                .and_then(|progress| progress.publisher.clone()),
            crate::startup::CheckScope::Quick,
            |connection| check_integrity(connection, false, true),
        )?;
        Ok(())
    }
}
impl Drop for StartupDbTrace<'_> {
    fn drop(&mut self) {
        self.record();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[tokio::test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies sampled observation times and fixed offsets to storage diagnostic or checkpoint fixtures"
)]
async fn startup_stage_database_transitions_remain_readable_before_ready() {
    use crate::app::{OwnerLock, startup_stage};
    use crate::shared::startup::StartupStage::*;
    let directory = tempfile::tempdir().unwrap();
    let _owner = OwnerLock::acquire(directory.path()).unwrap();
    let progress = startup_stage::DbProgress {
        directory: directory.path().to_owned(),
        publisher: None,
        watch: None,
    };
    let mut trace = StartupDbTrace {
        stage: Database,
        start: crate::test_clock::std_now(),
        version: None,
        completed_check: None,
        scoped_verification_failed: false,
        diagnostics: None,
        progress: Some(&progress),
    };
    startup_stage::publish(directory.path(), Database);
    assert_eq!(startup_stage::read(directory.path()).await, Some(Database));
    for stage in [
        DatabasePragmas,
        DatabaseMigration,
        DatabaseValidate,
        DatabaseForeignKeys,
        DatabaseQuickCheck,
    ] {
        trace.next(stage, None);
        assert_eq!(startup_stage::read(directory.path()).await, Some(stage));
        assert!(!directory.path().join("endpoint.json").exists());
    }
}

fn open_connection(
    path: &Path,
    progress: Option<&crate::app::startup_stage::DbProgress>,
    diagnostics: Option<&crate::diagnostics::Diagnostics>,
    recovery: StartupRecovery,
) -> Result<Connection, StorageError> {
    use crate::shared::startup::StartupStage;
    let trace = std::cell::RefCell::new(StartupDbTrace {
        stage: StartupStage::Database,
        start: Instant::now(),
        version: None,
        completed_check: None,
        scoped_verification_failed: false,
        diagnostics,
        progress,
    });
    open_at_startup(path, &trace, recovery).map_err(|error| {
        // Only the owner startup reporting boundary projects storage errors onto the wire.
        if diagnostics.is_none() {
            return error;
        }
        let mut error = error.into_api_error();
        let trace = trace.borrow();
        error.hint = trace
            .scoped_verification_failed
            .then(|| crate::app::INTEGRITY_RECOVERY_HINT.to_owned());
        crate::app::startup_failure(trace.stage, error).into()
    })
}

/// Install the current schema on an empty connection in one bootstrap transaction.
#[doc(hidden)]
pub fn bootstrap_current(connection: &Connection) -> Result<(), StorageError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)?;
    transaction.execute_batch(CURRENT_SCHEMA)?;
    transaction.commit()?;
    Ok(())
}

// READ_ONLY omits SQLite CHECK expressions. Keep them while fencing SQL
// writes and the implicit last-close WAL checkpoint during admission.
fn begin_integrity_preflight(connection: &Connection) -> Result<(), StorageError> {
    connection.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        true,
    )?;
    connection.execute_batch("PRAGMA query_only=ON")?;
    Ok(())
}

fn open_at_startup(
    path: &Path,
    trace: &std::cell::RefCell<StartupDbTrace<'_>>,
    recovery: StartupRecovery,
) -> Result<Connection, StorageError> {
    use crate::app::startup_stage::{ForeignKeys, Unit};
    use crate::shared::startup::StartupStage;
    let publisher = trace.borrow().progress.and_then(|p| p.publisher.clone());
    register_vec()?;
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    trace.borrow_mut().next(StartupStage::DatabasePragmas, None);
    begin_integrity_preflight(&connection)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    let vec_version: String = connection.query_row("SELECT vec_version()", [], |row| row.get(0))?;
    if vec_version != "v0.1.9" {
        return Err(StorageError::Configuration(format!(
            "expected sqlite-vec v0.1.9, found {vec_version}"
        )));
    }
    // Validate before changing persistent journal mode on an unknown database.
    trace
        .borrow_mut()
        .next(StartupStage::DatabaseValidate, None);
    let version = schema_version(&connection)?;
    validate_ledger(&connection, version)?;
    if let Some(publisher) = &publisher {
        let count = if version == 0 {
            0
        } else {
            migrate::pending(version).count()
        };
        publisher.pending_migrations(u32::try_from(count).expect("migration registry fits u32"));
    }
    if recovery != StartupRecovery::Clean && version > 0 {
        let whole = recovery == StartupRecovery::Full || version < SCHEMA_VERSION;
        if whole {
            trace.borrow_mut().quick_check(&mut connection, path)?;
        }
        if version == SCHEMA_VERSION {
            let units = startup_activity::observe(
                &mut connection,
                publisher.clone(),
                Unit::SqliteProgressCallbacks,
                |connection| unit_verify::verify(connection),
            );
            match units {
                Ok(unit_verify::Coverage::NeedsWholeCheck) if !whole => {
                    trace.borrow_mut().quick_check(&mut connection, path)?;
                }
                Ok(_) => {}
                Err(error) => {
                    trace.borrow_mut().scoped_verification_failed = true;
                    return Err(error);
                }
            }
        }
        #[cfg(test)]
        crate::app::startup_crash_tests::crash_at("after_dirty_startup_check");
        #[cfg(test)]
        if version < SCHEMA_VERSION {
            crate::app::startup_crash_tests::crash_at("after_check_before_migration");
        }
    }
    trace.borrow_mut().next(StartupStage::DatabasePragmas, None);
    connection.execute_batch("PRAGMA query_only=OFF")?;
    connection.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        false,
    )?;
    let journal: String = connection.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    if !journal.eq_ignore_ascii_case("wal") {
        return Err(StorageError::Configuration(format!(
            "WAL required, found journal_mode={journal}"
        )));
    }
    connection.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    let synchronous: i64 = connection.query_row("PRAGMA synchronous", [], |row| row.get(0))?;
    let foreign_keys: i64 = connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if synchronous != 2 || foreign_keys != 1 {
        return Err(StorageError::Configuration(format!(
            "FULL/FK required, found synchronous={synchronous}, foreign_keys={foreign_keys}"
        )));
    }
    let fresh = version == 0;
    let migrated = version > 0 && version < SCHEMA_VERSION;
    // Persist before the first migration transaction so a crash cannot bypass
    // the post-migration foreign-key scan on the next startup.
    if migrated {
        trace
            .borrow_mut()
            .next(StartupStage::DatabaseMigration, None);
        migration_integrity::persist(
            &connection,
            migration_integrity::Check::for_migrations(
                migrate::MIGRATIONS,
                version,
                SCHEMA_VERSION,
            ),
        )?;
    }
    let version = if version == 0 {
        trace
            .borrow_mut()
            .next(StartupStage::DatabaseMigration, None);
        startup_activity::observe(
            &mut connection,
            publisher.clone(),
            Unit::SqliteProgressCallbacks,
            |connection| bootstrap_current(connection),
        )?;
        SCHEMA_VERSION
    } else {
        version
    };
    startup_activity::observe(
        &mut connection,
        publisher.clone(),
        Unit::SqliteProgressCallbacks,
        |connection| {
            migrate::run(
                connection,
                version,
                &|current, total| {
                    trace.borrow_mut().next(
                        StartupStage::DatabaseMigration,
                        crate::app::startup_stage::Migration::new(
                            version + current,
                            current,
                            total,
                        ),
                    );
                },
                &|| {
                    trace
                        .borrow_mut()
                        .next(StartupStage::DatabaseValidate, None)
                },
            )
        },
    )?;
    validate_schema(&connection)?;
    let migration_pending = migration_integrity::pending(&connection)?;
    if let Some(publisher) = &publisher {
        publisher.foreign_keys(match migration_pending.as_ref() {
            None | Some(migration_integrity::Check::Skip) => ForeignKeys::None,
            Some(migration_integrity::Check::Tables(_)) => ForeignKeys::Scoped,
            Some(migration_integrity::Check::Full) => ForeignKeys::Full,
        });
    }
    if let Some(scope) = &migration_pending
        && !matches!(scope, migration_integrity::Check::Skip)
    {
        trace
            .borrow_mut()
            .next(StartupStage::DatabaseForeignKeys, None);
        match scope {
            migration_integrity::Check::Full => {
                let completed = startup_activity::check(
                    &mut connection,
                    path,
                    publisher.clone(),
                    crate::startup::CheckScope::ForeignKeysFull,
                    |connection| scope.run(connection),
                )?;
                trace.borrow_mut().completed_check = completed;
            }
            _ => startup_activity::observe(
                &mut connection,
                publisher.clone(),
                Unit::CacheMisses,
                |connection| scope.run(connection),
            )?,
        }
    }
    if fresh && recovery != StartupRecovery::Clean {
        trace.borrow_mut().quick_check(&mut connection, path)?;
    }
    if migration_pending.is_some() {
        migration_integrity::clear(&connection)?;
    }
    Ok(connection)
}

/// Run both integrity checks without starting an owner or creating a database.
pub fn manual_check(
    config: Option<&Path>,
    data_dir: Option<&Path>,
    cwd: &Path,
) -> Result<(), crate::protocol::ApiError> {
    let loaded = crate::config::Config::load_with_overrides(
        config,
        data_dir,
        cwd,
        &crate::config::PathEnvironment::current(),
    )
    .map_err(|error| {
        crate::protocol::ApiError::new(crate::protocol::ErrorCode::ConfigInvalid, error.to_string())
    })?;
    let _lock = crate::app::OwnerLock::acquire(&loaded.data_dir)?;
    register_vec().map_err(crate::app::storage_error)?;
    let connection = Connection::open_with_flags(
        loaded.data_dir.join("shellboy.db"),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| crate::app::storage_error(StorageError::Sqlite(error)))?;
    // SQLite skips CHECK constraints in quick_check on read-only connections.
    begin_integrity_preflight(&connection).map_err(crate::app::storage_error)?;
    manual_integrity(&connection).map_err(crate::app::storage_error)
}

fn manual_integrity(connection: &Connection) -> Result<(), StorageError> {
    let result: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if result != "ok" {
        return Err(StorageError::Schema(format!("integrity_check: {result}")));
    }
    check_integrity(connection, true, false)
}

pub fn check_integrity(
    connection: &Connection,
    foreign_keys: bool,
    quick: bool,
) -> Result<(), StorageError> {
    if foreign_keys && connection.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(StorageError::Schema("foreign key violations".into()));
    }
    if quick {
        let integrity: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        if integrity != "ok" {
            return Err(StorageError::Schema(format!("quick_check: {integrity}")));
        }
    }
    Ok(())
}

fn validate_schema(connection: &Connection) -> Result<i64, StorageError> {
    let version = schema_version(connection)?;
    if version != SCHEMA_VERSION {
        return Err(StorageError::Schema(format!(
            "user_version {version} requires migration to {SCHEMA_VERSION}; open with the current writer first"
        )));
    }
    validate_ledger(connection, version)?;
    Ok(version)
}

fn schema_version(connection: &Connection) -> Result<i64, StorageError> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err(StorageError::Schema(format!(
            "user_version {version}; supported {SCHEMA_VERSION}"
        )));
    }
    if version == 0 {
        let objects: i64 = connection.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        if objects != 0 {
            return Err(StorageError::Schema(
                "unversioned nonempty database; automatic adoption is prohibited".into(),
            ));
        }
    }
    Ok(version)
}

/// Ledger validation is general schema bookkeeping, independent of upgrades.
fn validate_ledger(connection: &Connection, version: i64) -> Result<(), StorageError> {
    if version == 0 {
        return Ok(());
    }
    let ledger = connection
        .prepare("SELECT version,name FROM schema_migration ORDER BY version")
        .map_err(|_| StorageError::Schema("migration ledger missing".into()))?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if ledger
        .iter()
        .map(|(version, name)| (*version, name.as_str()))
        .ne(MIGRATION_NAMES[..version as usize].iter().copied())
    {
        return Err(StorageError::Schema(
            "migration ledger disagrees with user_version".into(),
        ));
    }
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod checkpoint_tests {
    use super::*;
    use crate::test_watchdog::watchdog;

    const POINT: &str = "SHELLBOY_TEST_TIMED_CHECKPOINT_ABORT";
    const DB_PATH: &str = "SHELLBOY_TEST_TIMED_CHECKPOINT_DB";
    const CHILD: &str = "storage::checkpoint_tests::quiet_checkpoint_child";

    pub(super) fn abort_at(point: &str) {
        if std::env::var(POINT).as_deref() == Ok(point) {
            eprintln!("reached timed checkpoint: {point}");
            std::process::abort();
        }
    }

    fn fixture_value(db: &Connection) -> rusqlite::Result<String> {
        db.query_row(
            "SELECT value FROM app_meta WHERE key='quiet-checkpoint-test'",
            [],
            |row| row.get(0),
        )
    }

    #[tokio::test]
    async fn read_only_idle_jobs_do_not_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open_with_manual_quiet(root.path().join("fixture.db"))
            .await
            .unwrap();
        // A new schema ledger row is dirty until the first checkpoint.
        assert!(db.quiet_test(true).await.is_some());
        db.call(|writer| Ok(writer.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))?))
            .await
            .unwrap();
        assert!(db.quiet_test(true).await.is_none());
        assert_eq!(db.checkpoint_attempts(), 1);
        db.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn pinned_snapshot_leaves_quiet_checkpoint_armed_for_retry() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let db = DbWorker::open_with_manual_quiet(&path).await.unwrap();
        db.call(|writer| {
            assert_eq!(
                writer.query_row("PRAGMA wal_autocheckpoint", [], |r| r.get::<_, i64>(0))?,
                1000
            );
            writer.execute(
                "INSERT INTO app_meta VALUES ('quiet-checkpoint-test','old')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        assert_eq!(fixture_value(&reader).unwrap(), "old");
        db.call(|writer| {
            writer.execute(
                "UPDATE app_meta SET value='new' WHERE key='quiet-checkpoint-test'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        assert!(db.quiet_test(true).await.is_some());
        assert!(db.quiet_test(false).await.is_some());
        assert_eq!(db.checkpoint_attempts(), 1);
        reader.close().unwrap();
        assert!(db.quiet_test(true).await.is_some());
        assert!(db.quiet_test(false).await.is_none());
        assert_eq!(db.checkpoint_attempts(), 2);
        let copy = root.path().join("main-only.db");
        std::fs::copy(&path, &copy).unwrap();
        assert_eq!(
            fixture_value(&Connection::open(copy).unwrap()).unwrap(),
            "new"
        );
        db.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn read_after_write_preserves_deadline_and_checkpoint_reports_completion() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let logs = root.path().join("logs");
        let diagnostics =
            crate::diagnostics::Diagnostics::start(logs.clone(), crate::config::Logging::default());
        let db = DbWorker::open_with_manual_quiet(path).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        db.call(|writer| {
            writer.execute(
                "INSERT INTO app_meta VALUES ('quiet-checkpoint-test', 'present')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let wrote = db.quiet_test(false).await.expect("write arms deadline");
        db.call(|writer| Ok(fixture_value(writer)?)).await.unwrap();
        assert_eq!(db.quiet_test(true).await, Some(wrote));
        assert!(db.quiet_test(true).await.is_none());
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let log = std::fs::read_to_string(logs.join("shellboy.log")).unwrap();
        let outcomes: Vec<_> = log
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["event"] == "db_idle_checkpoint")
            .map(|row| row["db_idle_checkpoint"]["outcome"].clone())
            .collect();
        assert_eq!(outcomes, [serde_json::json!("complete")]);
    }

    #[tokio::test]
    async fn quiet_checkpoint_child() {
        let Some(path) = std::env::var_os(DB_PATH) else {
            return;
        };
        let db = DbWorker::open_with_manual_quiet(PathBuf::from(path))
            .await
            .unwrap();
        db.call(|writer| {
            assert_eq!(
                writer.execute(
                    "UPDATE app_meta SET value='new' WHERE key='quiet-checkpoint-test'",
                    []
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
        db.quiet_test(true).await;
        panic!("timed checkpoint did not reach the selected abort point");
    }

    #[tokio::test]
    async fn quiet_checkpoint_abort_edges_preserve_committed_rows_on_unclean_reopen() {
        for (point, on_disk, dirty) in [
            ("before", "old", true),
            ("after", "new", true),
            ("after_clear", "new", false),
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("fixture.db");
            let db = DbWorker::open(&path).await.unwrap();
            db.call(|writer| {
                writer.execute(
                    "INSERT INTO app_meta VALUES ('quiet-checkpoint-test', 'old')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
            db.shutdown().await.unwrap();

            let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", CHILD, "--nocapture"])
                .env(DB_PATH, &path)
                .env(POINT, point)
                .kill_on_drop(true);
            let output = watchdog("process abort at timed checkpoint edge", command.output())
                .await
                .unwrap()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success()
                    && stderr.contains(&format!("reached timed checkpoint: {point}")),
                "{point}: {}\n{stderr}",
                output.status
            );
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                assert_eq!(output.status.signal(), Some(libc::SIGABRT));
            }

            // No writable connection observes the original until the actual
            // unclean reopen. A copy of only the main file distinguishes WAL
            // recovery from checkpoint completion at the two crash edges.
            let copy = root.path().join("main-only.db");
            std::fs::copy(&path, &copy).unwrap();
            let disk = Connection::open(&copy).unwrap();
            assert_eq!(fixture_value(&disk).unwrap(), on_disk, "{point}");
            let wal = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            assert_eq!(dirty_units::pending(&wal).unwrap(), dirty, "{point}");
            drop(wal);
            let db = open_connection(&path, None, None, StartupRecovery::Scoped).unwrap();
            assert_eq!(fixture_value(&db).unwrap(), "new", "{point}");
            assert_eq!(dirty_units::pending(&db).unwrap(), dirty, "{point}");
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod schema_validation_tests {
    use super::*;

    #[test]
    fn current_bootstrap_and_validation_do_not_depend_on_upgrade_module() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        assert_eq!(validate_schema(&db).unwrap(), SCHEMA_VERSION);
        let db = historical_memory(9);
        assert!(
            matches!(validate_schema(&db), Err(StorageError::Schema(message)) if message.contains("current writer"))
        );
        assert_eq!(
            db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            9
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod readback_migration_tests {
    use super::*;

    fn seed_schema14(db: &mut Connection, malformed: bool) {
        build_historical_schema(db, 14);
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('keep','/','','p','m','2026-10-31T00:00:00Z')", []).unwrap();
        if malformed {
            db.pragma_update(None, "ignore_check_constraints", true)
                .unwrap();
        }
        db.execute("INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at) VALUES('receipt','fixture','{}','hash','failed',?1,'2026-10-31T00:00:00Z')", [if malformed { "malformed" } else { "{}" }]).unwrap();
        db.pragma_update(None, "ignore_check_constraints", false)
            .unwrap();
    }

    fn assert_source(db: &Connection, version: i64, receipt: &str) {
        assert_eq!(schema_version(db).unwrap(), version);
        validate_ledger(db, version).unwrap();
        let saved: String = db
            .query_row(
                "SELECT result_ref_json FROM operation_receipt WHERE operation_id='receipt'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(saved, receipt);
        assert!(
            db.prepare("SELECT 1 FROM thread WHERE id='keep'")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }

    #[test]
    fn schema14_index_sql_skips_malformed_optional_receipt() {
        let mut db = Connection::open_in_memory().unwrap();
        seed_schema14(&mut db, true);
        // Exercise the historical partial-index predicate without bypassing owner admission.
        let tx = db.transaction().unwrap();
        tx.execute_batch(include_str!("../migrations/0015_readback_indexes.sql"))
            .unwrap();
        tx.commit().unwrap();
        assert_source(&db, 15, "malformed");
    }

    #[tokio::test]
    async fn schema14_dirty_startup_refuses_before_index_upgrade() {
        crate::test_watchdog::watchdog("schema14 dirty startup refusal", async {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("db");
            seed_schema14(&mut Connection::open(&path).unwrap(), true);
            let error = match DbWorker::open(&path).await {
                Err(error) => error,
                Ok(worker) => {
                    worker.shutdown().await.unwrap();
                    panic!("existing CHECK corruption must reject owner startup");
                }
            };
            assert!(matches!(error, StorageError::Schema(_)));
            let db = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
            assert_source(&db, 14, "malformed");
            assert_eq!(migration_integrity::pending(&db).unwrap(), None);
        })
        .await
        .expect("dirty startup watchdog");
    }

    #[tokio::test]
    async fn schema14_healthy_startup_upgrades_and_preserves_source_rows() {
        crate::test_watchdog::watchdog("schema14 healthy startup upgrade", async {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("db");
            seed_schema14(&mut Connection::open(&path).unwrap(), false);
            DbWorker::open(&path)
                .await
                .unwrap()
                .shutdown()
                .await
                .unwrap();
            let db = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
            assert_source(&db, SCHEMA_VERSION, "{}");
        })
        .await
        .expect("healthy startup watchdog");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod thread_observation_migration_tests {
    #[tokio::test]
    async fn schema15_observation_indexes_preserve_saved_source_identity_and_reopen() {
        crate::test_watchdog::watchdog("schema15 Thread observation upgrade",async {
            let root=tempfile::tempdir().unwrap();let path=root.path().join("db");
            {
                let db=super::schema42_test_fixture::open_schema_snapshot(&path, 15);
                db.execute_batch(r#"INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','now');INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2000','2001');INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('e','child_recovery_wait','{}','t','{"thread_id":"t","run_id":"r","turn_id":"u"}','2000');"#).unwrap();
            }
            for _ in 0..2 {
                let worker=super::DbWorker::open(&path).await.unwrap();
                worker.call(|db| {
                    assert_eq!(db.query_row("SELECT rowid FROM run WHERE id='r'",[],|r|r.get::<_,i64>(0))?,1);
                    assert_eq!(db.query_row("SELECT rowid FROM event WHERE id='e'",[],|r|r.get::<_,i64>(0))?,1);
                    assert_eq!(db.query_row("PRAGMA user_version",[],|r|r.get::<_,i64>(0))?,super::SCHEMA_VERSION);
                    assert_eq!(db.query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('wait_run_state','wait_recovery_thread','thread_answer_latest','receipt_thread_order')",[],|r|r.get::<_,i64>(0))?,4);
                    Ok(())
                }).await.unwrap();worker.shutdown().await.unwrap();
            }
        }).await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod slow_job_tests {
    use super::*;

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies sampled observation times and fixed offsets to storage diagnostic or checkpoint fixtures"
    )]
    fn emission_limit_is_bounded_and_resets() {
        let start = crate::test_clock::std_now();
        let mut limit = SlowJobLimit {
            window: start,
            emitted: 0,
        };
        for _ in 0..SLOW_JOBS_PER_WINDOW {
            assert!(limit.admit(start));
        }
        assert!(!limit.admit(start));
        assert!(!limit.admit(start + SLOW_JOB_WINDOW - Duration::from_nanos(1)));
        assert!(limit.admit(start + SLOW_JOB_WINDOW));
    }

    async fn index_next_delay(
        db: &DbWorker,
        gate: std::sync::mpsc::Receiver<()>,
        started: oneshot::Sender<()>,
    ) -> Result<(), StorageError> {
        let private_text = String::from("private conversation test marker");
        db.call(move |_| {
            assert!(!private_text.is_empty());
            let _ = started.send(());
            gate.recv().unwrap();
            Ok(())
        })
        .await
    }

    fn gc_collect(db: &DbWorker) -> Result<DbReply<()>, mpsc::error::TrySendError<()>> {
        db.try_call(|_| Ok(()))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn active_job_snapshot_can_be_read_while_the_writer_is_busy() {
        crate::test_watchdog::watchdog("active DB job snapshot", async {
            let root = tempfile::tempdir().unwrap();
            let diagnostics = crate::diagnostics::Diagnostics::start(
                root.path().join("logs"),
                crate::config::Logging::default(),
            );
            let emitted = diagnostics.observe_emitted();
            let db = DbWorker::open(root.path().join("db")).await.unwrap();
            db.attach_diagnostics(diagnostics.clone());
            let (started_tx, started_rx) = oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let job_db = db.clone();
            let job = tokio::spawn(async move {
                let private_text = String::from("private conversation test marker");
                job_db
                    .call(move |connection| {
                        assert!(!private_text.is_empty());
                        let value: i64 =
                            connection.query_row("SELECT ?1", [42], |row| row.get(0))?;
                        assert_eq!(value, 42);
                        let _ = started_tx.send(());
                        release_rx.recv().unwrap();
                        Ok::<_, StorageError>(())
                    })
                    .await
            });
            started_rx.await.unwrap();
            let mut activity_rx = db.subscribe_activity();
            let snapshot =
                wait_for_activity(&mut activity_rx, |snapshot| snapshot.active.is_some()).await;
            let active = snapshot.active.as_ref().expect("active job snapshot");
            assert!(active.kind.contains("active_job_snapshot_can_be_read"));
            assert_eq!(active.lane, DbJobLane::Foreground);
            assert!(snapshot.no_progress.is_empty());
            assert!(active.started_at <= SystemTime::now());

            db.report_active_job_slow(active.id, active.started + SLOW_JOB_THRESHOLD);
            release_tx.send(()).unwrap();
            job.await.unwrap().unwrap();
            let completed = wait_for_activity(&mut activity_rx, |activity| {
                activity.active.is_none() && activity.no_progress.is_empty()
            })
            .await;
            assert!(completed.active.is_none());
            assert!(completed.no_progress.is_empty());
            db.shutdown().await.unwrap();
            diagnostics.shutdown().await;

            let records: Vec<_> = emitted.try_iter().collect();
            assert!(
                !serde_json::to_string(&records)
                    .unwrap()
                    .contains("private conversation test marker"),
                "{records:?}"
            );
            let active_logs: Vec<_> = records
                .iter()
                .filter(|row| row["event"] == "db_job_active")
                .collect();
            assert_eq!(active_logs.len(), 1, "{records:?}");
            assert!(
                active_logs[0]["db_job_active"]["kind"]
                    .as_str()
                    .unwrap()
                    .contains("active_job_snapshot_can_be_read")
            );
            assert_eq!(active_logs[0]["db_job_active"]["lane"], "foreground");
            assert_eq!(
                active_logs[0]["db_job_active"]["statement_counters"]["rows"],
                1
            );
            assert_eq!(
                active_logs[0]["db_job_active"]["statement_counters"]["row_scope"],
                "job_cumulative"
            );
            assert!(
                active_logs[0]["db_job_active"]["statement_counters"]["vm_steps"]
                    .as_u64()
                    .is_some_and(|steps| steps > 0),
                "unit-test worker must observe even fast statements: {records:?}"
            );
            assert!(
                active_logs[0]["db_job_active"]["elapsed_ms"]
                    .as_u64()
                    .unwrap()
                    >= 1000
            );
            assert_eq!(
                active_logs[0]["db_job_active"].as_object().unwrap().len(),
                4
            );
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn writer_job_retains_requester_category() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        let clock = db.shared.diagnostic_clock.clone();
        db.call_with_requester(Some("shell"), move |_| {
            clock.advance();
            Ok::<_, StorageError>(())
        })
        .await
        .unwrap();
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        let event = &records[0];
        assert_eq!(event["db_job_slow"]["requester"], "shell");
        assert_eq!(event["db_job_slow"]["lane"], "foreground");
    }

    #[tokio::test]
    async fn failed_rollback_stops_writer_before_next_job() {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        let error = db
            .call(|conn| {
                conn.execute_batch("BEGIN")?;
                conn.authorizer(Some(|context: AuthContext<'_>| {
                    if matches!(
                        context.action,
                        AuthAction::Transaction {
                            operation: TransactionOperation::Rollback
                        }
                    ) {
                        Authorization::Deny
                    } else {
                        Authorization::Allow
                    }
                }))?;
                Err::<(), _>(
                    rusqlite::Error::SqliteFailure(
                        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
                        None,
                    )
                    .into(),
                )
            })
            .await
            .unwrap_err();
        let StorageError::CleanupRollback(reply) = error else {
            panic!("expected cleanup failure: {error}")
        };
        let observed = crate::test_watchdog::watchdog(
            "writer cleanup failure latch",
            db.observe_cleanup_failure(),
        )
        .await
        .unwrap();
        let StorageError::CleanupRollback(observed) = observed else {
            panic!("expected writer cleanup fact")
        };
        assert_eq!(
            StorageError::CleanupRollback(observed).sqlite_primary_code(),
            Some(rusqlite::ffi::SQLITE_AUTH)
        );
        let api = StorageError::CleanupRollback(reply).into_api_error();
        assert_eq!(api.sqlite_primary_code(), Some(rusqlite::ffi::SQLITE_AUTH));
        assert!(matches!(
            db.call(|_| Ok(())).await,
            Err(StorageError::Closed)
        ));
        assert!(db.shutdown().await.is_err());
    }

    #[test]
    fn cleanup_failure_cannot_be_scoped_by_sqlite_code() {
        let code = rusqlite::ffi::SQLITE_FULL;
        let fault = || rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        let scoped = StorageError::Sqlite(fault())
            .into_api_error()
            .scope_storage_operation();
        assert!(!scoped.requires_storage_stop());
        let cleanup = StorageError::CleanupRollback(Arc::new(fault()));
        let cleanup = cleanup.into_api_error().scope_storage_operation();
        assert_eq!(cleanup.sqlite_primary_code(), Some(code));
        assert!(cleanup.requires_storage_stop());
    }

    #[test]
    fn observation_interrupt_preserves_unrelated_sqlite_faults() {
        let cancel = tokio_util::sync::CancellationToken::new();
        let signal = ObservationInterrupt::new(cancel.clone());
        let sql = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        cancel.cancel();
        assert!(matches!(
            signal.classify(sql(rusqlite::ffi::SQLITE_INTERRUPT).into()),
            StorageError::Sqlite(_)
        ));
        assert!(signal.progress());
        for code in [rusqlite::ffi::SQLITE_IOERR, rusqlite::ffi::SQLITE_CORRUPT] {
            let fault = sql(code);
            let api = sqlite_api_error(&fault, "observation fault");
            assert!(
                signal
                    .classify(api.into())
                    .into_api_error()
                    .is_storage_failure()
            );
            assert!(matches!(
                signal.classify(fault.into()),
                StorageError::Sqlite(_)
            ));
        }
        let interrupted = sql(rusqlite::ffi::SQLITE_INTERRUPT);
        assert!(matches!(
            signal.classify(sqlite_api_error(&interrupted, "interrupted").into()),
            StorageError::ObservationCancelled
        ));
        assert!(signal.progress());
        assert!(matches!(
            signal.classify(interrupted.into()),
            StorageError::ObservationCancelled
        ));
    }

    #[tokio::test]
    async fn cancelled_running_observation_interrupts_sql_before_releasing() {
        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        let cancel = tokio_util::sync::CancellationToken::new();
        let (entered, ready) = oneshot::channel();
        let (release, paused) = std::sync::mpsc::channel();
        let interrupted = Arc::new(AtomicBool::new(false));
        let recorded = interrupted.clone();
        let mut read = std::pin::pin!(db.admit_observation(None, cancel.clone(), move |db| {
            let gate = Mutex::new(Some((entered, paused)));
            db.create_scalar_function("test_cancel_gate", 0, rusqlite::functions::FunctionFlags::empty(), move |_| {
                if let Some((entered, paused)) = gate.lock().unwrap().take() {
                    entered.send(()).unwrap();
                    paused.recv().unwrap();
                }
                Ok(0_i64)
            })?;
            let result = db.query_row("WITH RECURSIVE n(x) AS (SELECT test_cancel_gate() UNION ALL SELECT x+1 FROM n WHERE x<1000000) SELECT sum(x) FROM n", [], |r| r.get::<_, i64>(0));
            recorded.store(matches!(&result, Err(rusqlite::Error::SqliteFailure(code, _)) if code.code == rusqlite::ErrorCode::OperationInterrupted), Ordering::Release);
            db.remove_function("test_cancel_gate", 0)?;
            Ok(result?)
        }).await.unwrap());
        crate::test_watchdog::watchdog("writer observation entered SQLite", ready)
            .await
            .unwrap()
            .unwrap();
        cancel.cancel();
        let pending = futures_util::poll!(&mut read).is_pending();
        release.send(()).unwrap();
        assert!(pending, "a running read still owns admission inside SQLite");
        assert!(matches!(
            crate::test_watchdog::watchdog("writer observation acknowledged interruption", read)
                .await
                .unwrap(),
            Err(StorageError::ObservationCancelled)
        ));
        assert!(
            interrupted.load(Ordering::Acquire),
            "SQLite must report interruption before capacity is released"
        );
        db.shutdown().await.unwrap();
    }

    #[tokio::test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies sampled observation times and fixed offsets to storage diagnostic or checkpoint fixtures"
    )]
    async fn inspection_active_event_is_emitted_once() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        let mut connection = Connection::open_in_memory().unwrap();
        let clock = db.shared.diagnostic_clock.clone();
        connection
            .create_scalar_function(
                "test_pause",
                0,
                rusqlite::functions::FunctionFlags::empty(),
                move |_| {
                    clock.advance();
                    Ok(1_i64)
                },
            )
            .unwrap();
        db.observe_inspection_progress(&mut connection, "HistoryList", crate::test_clock::std_now(), Some("shell"), None, |conn| {
            conn.query_row("SELECT test_pause()", [], |r| r.get::<_, i64>(0)).unwrap();
            conn.query_row("WITH RECURSIVE n(x) AS (VALUES(0) UNION ALL SELECT x+1 FROM n WHERE x<10000) SELECT sum(x) FROM n", [], |r| r.get::<_, i64>(0)).unwrap();
            conn.query_row("SELECT test_pause()", [], |r| r.get::<_, i64>(0)).unwrap();
        });
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        let active: Vec<_> = records
            .iter()
            .filter(|row| row["event"] == "db_job_active")
            .collect();
        assert_eq!(active.len(), 1, "{records:?}");
        assert_eq!(active[0]["db_job_active"]["kind"], "HistoryList");
        assert_eq!(active[0]["db_job_active"]["lane"], "inspection");
        assert_eq!(active[0]["db_job_active"]["requester"], "shell");
        let observed = &active[0]["db_job_active"]["statement_counters"];
        assert_eq!(observed["sql_scope"], "overrun_statement");
        assert!(observed["sql"].as_str().unwrap().contains("WITH RECURSIVE"));
        let slow = records
            .iter()
            .find(|row| row["event"] == "db_job_slow")
            .unwrap();
        assert_eq!(
            observed["sql"],
            slow["db_job_slow"]["statement_counters"]["sql"]
        );
        assert!(
            !serde_json::to_string(&records)
                .unwrap()
                .contains("test_pause")
        );
    }

    #[tokio::test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies sampled observation times and fixed offsets to storage diagnostic or checkpoint fixtures"
    )]
    async fn inspection_event_has_counters_and_never_logs_private_values() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        let mut connection = Connection::open_in_memory().unwrap();
        let queued = crate::test_clock::std_now() - SLOW_JOB_THRESHOLD;
        let value: String = db.observe_inspection_progress(
            &mut connection,
            "HistoryRead",
            queued,
            Some("external"),
            None,
            |conn| {
                conn.query_row("SELECT ?1", ["private inspection marker"], |row| row.get(0))
                    .unwrap()
            },
        );
        assert_eq!(value, "private inspection marker");
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        assert!(
            !serde_json::to_string(&records)
                .unwrap()
                .contains("private inspection marker")
        );
        let event = &records[0];
        assert_eq!(event["db_job_slow"]["kind"], "HistoryRead");
        assert_eq!(event["db_job_slow"]["lane"], "inspection");
        assert_eq!(event["db_job_slow"]["requester"], "external");
        assert_eq!(event["db_job_slow"]["statement_counters"]["rows"], 1);
        assert_eq!(
            event["db_job_slow"]["statement_counters"]["row_scope"],
            "job_cumulative"
        );
    }

    #[tokio::test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies sampled observation times and fixed offsets to storage diagnostic or checkpoint fixtures"
    )]
    async fn slow_sql_with_embedded_message_does_not_reach_log() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .create_scalar_function(
                "test_delay",
                0,
                rusqlite::functions::FunctionFlags::empty(),
                |_| Ok("ok"),
            )
            .unwrap();
        let message = "private_message_body_marker";
        let sql = format!("SELECT test_delay() || '{message}'");
        let value = db.observe_inspection_progress(
            &mut connection,
            "HistoryRead",
            crate::test_clock::std_now() - SLOW_JOB_THRESHOLD,
            Some("shell"),
            None,
            |conn| {
                conn.query_row(&sql, [], |row| row.get::<_, String>(0))
                    .unwrap()
            },
        );
        assert!(value.contains(message));
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        assert!(
            !serde_json::to_string(&records).unwrap().contains(message),
            "{records:?}"
        );
        let event = &records[0];
        assert!(
            event["db_job_slow"]["statement_counters"]["sql"]
                .as_str()
                .is_some(),
            "{records:?}"
        );
    }

    #[tokio::test]
    async fn slow_execution_and_queue_are_observed_with_distinct_caller_names() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().join("logs"),
            crate::config::Logging::default(),
        );
        let emitted = diagnostics.observe_emitted();
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.attach_diagnostics(diagnostics.clone());
        db.call(|_| Ok::<_, StorageError>(())).await.unwrap();
        let (start_tx, start_rx) = oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let first_db = db.clone();
        let first =
            tokio::spawn(async move { index_next_delay(&first_db, release_rx, start_tx).await });
        start_rx.await.unwrap();
        let mut activity_rx = db.subscribe_activity();
        let active_snapshot = activity_rx.borrow_and_update().clone();
        let active = active_snapshot
            .active
            .as_ref()
            .expect("dequeued job is visible");
        assert!(active.kind.contains("index_next_delay"), "{}", active.kind);
        assert_eq!(active.lane, DbJobLane::Foreground);
        assert!(active.started_at <= SystemTime::now());
        let queued: Vec<_> = (0..SLOW_JOBS_PER_WINDOW + 2)
            .map(|_| gc_collect(&db).unwrap())
            .collect();
        db.advance_diagnostics_clock_for_test();
        release_tx.send(()).unwrap();
        first.await.unwrap().unwrap();
        for reply in queued {
            reply.receive().await.unwrap();
        }
        db.shutdown().await.unwrap();
        diagnostics.shutdown().await;
        let records: Vec<_> = emitted.try_iter().collect();
        let rows = &records;
        assert_eq!(rows.len(), usize::from(SLOW_JOBS_PER_WINDOW), "{records:?}");
        assert!(
            !serde_json::to_string(&records)
                .unwrap()
                .contains("private conversation test marker")
        );
        assert_eq!(rows[0]["event"], "db_job_slow");
        assert!(
            rows[0]["db_job_slow"]["kind"]
                .as_str()
                .unwrap()
                .contains("index_next_delay"),
            "{records:?}"
        );
        assert!(rows[0]["db_job_slow"]["run_ms"].as_u64().unwrap() >= 1000);
        assert_eq!(rows[0]["db_job_slow"]["lane"], "foreground");
        assert!(
            rows[1]["db_job_slow"]["kind"]
                .as_str()
                .unwrap()
                .contains("gc_collect"),
            "{records:?}"
        );
        assert!(rows[1]["db_job_slow"]["queue_ms"].as_u64().unwrap() >= 1000);
        assert!(
            rows.iter()
                .all(|r| r["db_job_slow"]["statement_counters"]["rows"] == 0)
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod lane_budget_tests {
    use super::*;
    use std::sync::mpsc as sync_mpsc;

    fn synthetic_gc_summary() -> crate::compaction::Dispatched {
        crate::compaction::Dispatched {
            selected: 0..1,
            response: crate::model::ModelResponse {
                raw: serde_json::json!({}),
                output: Vec::new(),
                calls: Vec::new(),
                text: "summary".into(),
                stream_observation: None,
                output_limit: None,
                http_observation: None,
                response_facts: crate::model::http::ResponseFacts::default(),
            },
            size: crate::compaction::AdoptionSize {
                exceeded_output_limit: false,
            },
        }
    }

    #[derive(Clone, Copy)]
    enum TestProducerExit {
        AwaitCancellation,
        ReturnNone,
        Panic,
    }

    fn gc_source() -> crate::compaction::CapturedSummaryInput {
        let attachments = Vec::new();
        let stamp = crate::compaction::CapturedSourceStamp {
            source: crate::compaction::GcSourceFacts {
                ordinal: 0,
                id: "source".into(),
                revision: 1,
                turn: Some("u".into()),
                group_id: None,
                protected: false,
                group_complete: true,
                has_summary_marker: false,
                attachments: attachments.clone(),
            },
            hash: "hash".into(),
            marker_adapter: false,
        };
        let group = crate::compaction::CapturedGroup {
            stamps: vec![stamp],
            text: "Node source revision 1:\n{}\nAttachment references: []".into(),
            projection_weight: 10,
            has_unsummarized: true,
            complete: true,
            tool: false,
        };
        crate::compaction::CapturedSummaryInput {
            thread: "t".into(),
            epoch: 0,
            profile: "fixture".into(),
            model: "fixture".into(),
            thread_summary_max_chars: None,
            effort: None,
            origin_turn: Some("u".into()),
            origin_run: Some("r".into()),
            origin_generation: Some(0),
            groups: vec![group],
            active_turn: false,
            active_user_messages: Vec::new(),
        }
    }

    async fn active_gc_source_fixture(
        exit: TestProducerExit,
    ) -> (
        tempfile::TempDir,
        DbWorker,
        crate::compaction::WriterJobId,
        oneshot::Receiver<()>,
    ) {
        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open_with_capacity(root.path().join("db"), 1)
            .await
            .unwrap();
        db.call(|db|{
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','fixture','fixture','now')",[])?;
            db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now');")?;
            db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_revision,payload_json,payload_bytes,body_hash)VALUES('source','u','message','now',1,'{}',2,'hash')",[])?;
            db.execute("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('t',0,'source')",[])?;
            db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'fixture','fixture',0,'completed','{}','now')", [])?;
            db.execute("INSERT INTO automatic_compaction(attempt_id,turn_id,attempt_started_at,token) VALUES('a','u','now','tok')", [])?;
            Ok(())
        }).await.unwrap();
        let captured = gc_source();
        let stage = crate::compaction::GcStage {
            attempt_id: "a".into(),
            token: "tok".into(),
            thread_id: "t".into(),
            stage: "closed_summary",
        };
        let (tx, rx) = oneshot::channel();
        let (started_tx, started_rx) = oneshot::channel();
        let admission = db
            .call_with_gc_capture_cancellable(
                stage,
                move |_, _| {
                    Ok(crate::compaction::GcCaptureOutcome::Captured(Box::new(
                        captured,
                    )))
                },
                move |id, _, cancel| async move {
                    let _ = started_tx.send(id);
                    match exit {
                        TestProducerExit::AwaitCancellation => {
                            let _ = cancel.cancelled().await;
                            let _ = tx.send(());
                        }
                        TestProducerExit::ReturnNone => {}
                        TestProducerExit::Panic => panic!("synthetic idle GC producer panic"),
                    }
                },
                None,
            )
            .await
            .unwrap();
        let GcCaptureAdmission::Started(job_id) = admission else {
            panic!("fixture producer must be admitted")
        };
        assert_eq!(started_rx.await.unwrap(), job_id);
        (root, db, job_id, rx)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn busy_gc_capture_retries_same_stage_and_adopts_once() {
        use std::{future::Future, task::Poll};
        crate::test_watchdog::watchdog("busy GC capture retry", async {
            let (_root, db, previous, retired) = active_gc_source_fixture(TestProducerExit::AwaitCancellation).await;
            let stage = crate::compaction::GcStage {
                attempt_id: "a".into(), token: "tok".into(), thread_id: "t".into(), stage: "closed_summary",
            };
            let captures = Arc::new(AtomicUsize::new(0));
            let captured = captures.clone();
            let (started, launched) = oneshot::channel();
            let admission = db.call_with_gc_capture_cancellable(
                stage,
                move |_, stage| {
                    assert_eq!(stage.token, "tok");
                    assert_eq!(stage.stage, "closed_summary");
                    captured.fetch_add(1, Ordering::SeqCst);
                    Ok(crate::compaction::GcCaptureOutcome::Captured(Box::new(gc_source())))
                },
                move |id, input, cancel| async move {
                    assert_eq!(input.groups[0].stamps[0].source.id, "source");
                    let _ = started.send(id);
                    cancel.cancelled().await;
                },
                None,
            );
            tokio::pin!(admission);
            // Poll once to enqueue in the empty lane, then fence the writer. The
            // earlier producer is still held, so the capture reply must be busy.
            std::future::poll_fn(|cx| { assert!(admission.as_mut().poll(cx).is_pending()); Poll::Ready(()) }).await;
            db.call(|_| Ok(())).await.unwrap();
            std::future::poll_fn(|cx| { assert!(admission.as_mut().poll(cx).is_pending()); Poll::Ready(()) }).await;
            assert_eq!(captures.load(Ordering::SeqCst), 0);
            assert!(db.cancel_gc_job(previous).await.unwrap());
            retired.await.unwrap();
            let GcCaptureAdmission::Started(id) = admission.await.unwrap() else { panic!("capture must resume") };
            assert_eq!(launched.await.unwrap(), id);
            assert_eq!(captures.load(Ordering::SeqCst), 1);
            let mut response = Some(Ok(synthetic_gc_summary()));
            assert_eq!(db.complete_gc_job_cancellable(id, &mut response, None, None).await.unwrap(), crate::compaction::CompletionDisposition::Accepted);
            let boundary = Arc::new(tokio::sync::Mutex::new(())).lock_owned().await;
            db.adopt_gc_candidate(id, boundary, |_, _| Ok(((), crate::compaction::GcStageFact {
                selection_revision: 0, reasoning_epoch: 0, summary_node_id: "synthetic-summary".into(),
                source_nodes: 1, spilled_groups: 0, drop_all_reasoning: false, captured_reasoning_epoch: 0,
                source_characters: None, summary_characters: None, summary_limit: None, model_requests: None, summary_usage: None,
            })), |_, _| {}).await.unwrap();
            let adopted = db.call(|db| Ok(db.query_row("SELECT closed_summary IS NOT NULL FROM automatic_compaction WHERE attempt_id='a' AND token='tok'", [], |row| row.get::<_, bool>(0))?)).await.unwrap();
            assert!(adopted);
            db.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gc_completion_job_id_isolated_between_writer_slots() {
        let (_root_a, db_a, job_a, cancelled_a) =
            active_gc_source_fixture(TestProducerExit::AwaitCancellation).await;
        let (_root_b, db_b, job_b, cancelled_b) =
            active_gc_source_fixture(TestProducerExit::AwaitCancellation).await;
        assert_ne!(job_a, job_b);
        let mut result = Some(Ok(synthetic_gc_summary()));
        assert_eq!(
            db_b.complete_gc_job_cancellable(job_a, &mut result, None, None)
                .await
                .unwrap(),
            crate::compaction::CompletionDisposition::Stale
        );
        assert!(result.is_none());
        let wake = db_b.gc_retirement_wake();
        wake.notify(job_a).await.unwrap();
        wake.notify(job_a).await.unwrap();
        let mut matching = Some(Ok(synthetic_gc_summary()));
        assert_eq!(
            db_b.complete_gc_job_cancellable(job_b, &mut matching, None, None)
                .await
                .unwrap(),
            crate::compaction::CompletionDisposition::Accepted,
            "late and duplicate wakes for A cannot close B"
        );
        assert!(db_a.cancel_gc_job(job_a).await.unwrap());
        assert!(db_b.cancel_gc_job(job_b).await.unwrap());
        cancelled_a.await.unwrap();
        cancelled_b.await.unwrap();
        db_a.shutdown().await.unwrap();
        db_b.shutdown().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_capture_is_not_misreported_as_no_target_or_admitted() {
        let root = tempfile::tempdir().unwrap();
        let db = DbWorker::open_with_capacity(root.path().join("db"), 1)
            .await
            .unwrap();
        let stage = crate::compaction::GcStage {
            attempt_id: "unused".into(),
            token: "unused".into(),
            thread_id: "t".into(),
            stage: "closed_summary",
        };
        let no_target = db
            .call_with_gc_capture_cancellable(
                stage.clone(),
                |_, _| Ok(crate::compaction::GcCaptureOutcome::NoTarget),
                |_, _, _| async {},
                None,
            )
            .await
            .unwrap();
        assert_eq!(no_target, GcCaptureAdmission::NoTarget);
        let stop = tokio_util::sync::CancellationToken::new();
        stop.cancel();
        let called = Arc::new(AtomicBool::new(false));
        let observed = called.clone();
        let outcome = db
            .call_with_gc_capture_cancellable(
                stage,
                move |_, _| {
                    observed.store(true, Ordering::SeqCst);
                    Ok(crate::compaction::GcCaptureOutcome::NoTarget)
                },
                |_, _, _| async {},
                Some(stop),
            )
            .await
            .unwrap();
        assert_eq!(outcome, GcCaptureAdmission::Cancelled);
        assert!(
            !called.load(Ordering::SeqCst),
            "cancelled token returns before writer reservation/planning"
        );
        db.shutdown().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ordinary_and_background_source_mutations_do_not_cancel_before_final_adoption() {
        for background in [false, true] {
            let (_root, db, job_id, cancelled) =
                active_gc_source_fixture(TestProducerExit::AwaitCancellation).await;
            if background {
                assert!(matches!(
                    db.call_background_kind("gc_witness_fixture", |db| {
                        db.execute(
                            "UPDATE node SET payload_revision=payload_revision+1 WHERE id='source'",
                            [],
                        )
                        .map_err(StorageError::from)?;
                        Ok(1)
                    })
                    .await
                    .unwrap(),
                    Background::Done(1)
                ));
            } else {
                assert_eq!(
                    db.call(|db| Ok(db.execute(
                        "UPDATE node SET payload_revision=payload_revision+1 WHERE id='source'",
                        []
                    )?))
                    .await
                    .unwrap(),
                    1
                );
            }
            let mut pending = Some(Ok(synthetic_gc_summary()));
            assert_eq!(
                db.complete_gc_job_cancellable(job_id, &mut pending, None, None)
                    .await
                    .unwrap(),
                crate::compaction::CompletionDisposition::Accepted
            );
            assert!(pending.is_none());
            let mut duplicate = Some(Ok(synthetic_gc_summary()));
            assert_eq!(
                db.complete_gc_job_cancellable(job_id, &mut duplicate, None, None)
                    .await
                    .unwrap(),
                crate::compaction::CompletionDisposition::Closed
            );
            assert!(duplicate.is_none(), "the completion event is consumed once");
            assert!(db.cancel_gc_job(job_id).await.unwrap());
            cancelled.await.unwrap();
            db.shutdown().await.unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn idle_gc_none_and_panic_exit_retire_slot_without_unrelated_db_jobs() {
        crate::test_watchdog::watchdog("idle GC producer exit retirement", async {
            for exit in [TestProducerExit::ReturnNone, TestProducerExit::Panic] {
                let (_root, db, _job_id, _cancelled) = active_gc_source_fixture(exit).await;
                let stage = crate::compaction::GcStage {
                    attempt_id: "a".into(),
                    token: "tok".into(),
                    thread_id: "t".into(),
                    stage: "closed_summary",
                };
                assert_eq!(
                    db.call_with_gc_capture_cancellable(
                        stage,
                        |_, _| Ok(crate::compaction::GcCaptureOutcome::NoTarget),
                        |_, _, _| async { panic!("NoTarget probe must not launch a producer") },
                        None,
                    )
                    .await
                    .unwrap(),
                    GcCaptureAdmission::NoTarget
                );
                db.shutdown().await.unwrap();
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_joins_writer_owned_gc_after_draining_queued_completion_reply() {
        crate::test_watchdog::watchdog("GC writer shutdown custody", async {
            let root=tempfile::tempdir().unwrap();
            let db=DbWorker::open_with_capacity(root.path().join("db"),1).await.unwrap();
            db.call(|db|{
                db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','fixture','fixture','now')",[])?;
                db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now');
                    INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now');")?;
                db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'fixture','fixture',0,'completed','{}','now')", [])?;
            db.execute("INSERT INTO automatic_compaction(attempt_id,turn_id,attempt_started_at,token) VALUES('a','u','now','tok')", [])?;
                Ok(())
            }).await.unwrap();
            let stage=crate::compaction::GcStage{attempt_id:"a".into(),token:"tok".into(),thread_id:"t".into(),stage:"active_summary"};
            let captured=crate::compaction::CapturedSummaryInput{thread:"t".into(),epoch:0,profile:"fixture".into(),model:"fixture".into(),thread_summary_max_chars:None,effort:None,origin_turn:None,origin_run:None,origin_generation:None,groups:Vec::new(),active_turn:false,active_user_messages:Vec::new()};
            let (producer_ready_tx,producer_ready_rx)=oneshot::channel();
            let (complete_tx,complete_rx)=oneshot::channel();
            let (admitted_tx,admitted_rx)=oneshot::channel();
            let (reply_tx,reply_rx)=oneshot::channel();
            let (release_tx,release_rx)=oneshot::channel();
            let db_for_producer=db.clone();
            let _job=db.call_with_gc_capture_cancellable(stage,move|_,_|Ok(crate::compaction::GcCaptureOutcome::Captured(Box::new(captured))),move|id,_,cancel|async move{
                let _=producer_ready_tx.send(());
                let _=complete_rx.await;
                let (command,reply)=make_gc_completion_job(id,Err(crate::protocol::ApiError::new(crate::protocol::ErrorCode::IoFailed,"synthetic terminal failure")),None);
                if db_for_producer.admit(Lane::Foreground,command).await.is_err(){let _=reply_tx.send(false);return;}
                let _=admitted_tx.send(());
                let observed=reply.receive().await.is_ok();
                let _=reply_tx.send(observed);
                let _=cancel.cancelled().await;
                let _=release_rx.await;
                panic!("synthetic GC producer panic after its completion reply");
            },None).await.unwrap();
            assert!(matches!(_job,GcCaptureAdmission::Started(_)));
            producer_ready_rx.await.unwrap();

            let (blocker_started_tx,blocker_started_rx)=oneshot::channel();
            let (blocker_release_tx,blocker_release_rx)=sync_mpsc::channel();
            let blocker=db.try_call(move|_|{let _=blocker_started_tx.send(());blocker_release_rx.recv().unwrap();Ok(())}).unwrap();
            blocker_started_rx.await.unwrap();
            // Hold a real foreground blocker, then queue completion in the single
            // slot. Shutdown must drain that reply before it can join the producer.
            let _=complete_tx.send(());
            admitted_rx.await.unwrap();
            let shutdown_db=db.clone();
            let shutdown=tokio::spawn(async move{shutdown_db.shutdown().await});
            blocker_release_tx.send(()).unwrap();
            blocker.receive().await.unwrap();
            assert!(reply_rx.await.unwrap(),"admitted completion reply is observed by its producer");
            assert!(!shutdown.is_finished(),"shutdown waits for producer join acknowledgement");
            let _=release_tx.send(());
            shutdown.await.unwrap().unwrap();
        }).await.unwrap();
    }

    /// Far beyond the budget: unbounded without interruption (watchdog-protected).
    const ENDLESS: &str =
        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c) SELECT count(*) FROM c";
    const BUDGET_TICKS: u64 = BACKGROUND_STEP_BUDGET.div_ceil(PROGRESS_GRANULARITY);

    async fn open(root: &tempfile::TempDir) -> DbWorker {
        let db = DbWorker::open(root.path().join("db")).await.unwrap();
        db.call(|db| {
            db.execute_batch("CREATE TEMP TABLE marker(x)")?;
            Ok(())
        })
        .await
        .unwrap();
        db
    }

    /// Writes a marker, waits until the test has admitted foreground work,
    /// then runs an endless query, swallows the interrupt and tries to commit
    /// both inside its transaction and with an autocommit write.
    fn heavy_background(
        db: &DbWorker,
        started: oneshot::Sender<()>,
        go: sync_mpsc::Receiver<()>,
    ) -> tokio::task::JoinHandle<Result<Background<()>, StorageError>> {
        let db = db.clone();
        tokio::spawn(async move {
            db.call_background(move |db| {
                let tx = db.transaction()?;
                tx.execute("INSERT INTO marker VALUES(1)", [])?;
                let _ = started.send(());
                go.recv().unwrap();
                let swallowed = tx.query_row(ENDLESS, [], |r| r.get::<_, i64>(0));
                assert!(swallowed.is_err());
                let _ = tx.commit();
                let _ = db.execute("INSERT INTO marker VALUES(2)", []);
                Ok(())
            })
            .await
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn budget_hit_does_not_hide_a_failed_cleanup_rollback() {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};
        crate::test_watchdog::watchdog("background unit with denied cleanup", async {
            let root = tempfile::tempdir().unwrap();
            let db = open(&root).await;
            let (started_tx, started_rx) = oneshot::channel();
            let (go_tx, go_rx) = sync_mpsc::channel::<()>();
            let background = {
                let db = db.clone();
                tokio::spawn(async move {
                    db.call_background(move |conn| {
                        conn.execute_batch("BEGIN; INSERT INTO marker VALUES(1);")?;
                        conn.authorizer(Some(|context: AuthContext<'_>| {
                            if matches!(
                                context.action,
                                AuthAction::Transaction {
                                    operation: TransactionOperation::Rollback
                                }
                            ) {
                                Authorization::Deny
                            } else {
                                Authorization::Allow
                            }
                        }))?;
                        let _ = started_tx.send(());
                        go_rx.recv().unwrap();
                        // The budget interrupts this read; the unit swallows it.
                        let swallowed = conn.query_row(ENDLESS, [], |r| r.get::<_, i64>(0));
                        assert!(swallowed.is_err());
                        Ok(())
                    })
                    .await
                })
            };
            started_rx.await.unwrap();
            let foreground = db.try_call(|_| Ok(())).unwrap();
            go_tx.send(()).unwrap();
            let result = background.await.unwrap();
            assert!(
                matches!(result, Err(StorageError::CleanupRollback(_))),
                "a failed cleanup must not be reported as a deferral"
            );
            drop(foreground);
            assert!(db.shutdown().await.is_err());
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn foreground_waits_for_at_most_one_background_unit_and_nothing_commits_after_the_hit() {
        crate::test_watchdog::watchdog("foreground behind heavy background", async {
            let root = tempfile::tempdir().unwrap();
            let db = open(&root).await;
            let (started_tx, started_rx) = oneshot::channel();
            let (go_tx, go_rx) = sync_mpsc::channel();
            let background = heavy_background(&db, started_tx, go_rx);
            started_rx.await.unwrap();
            // Admitted (and counted as waiting) before the heavy query starts.
            let foreground = db
                .try_call(|db| {
                    Ok(db.query_row("SELECT count(*) FROM marker", [], |r| r.get::<_, i64>(0))?)
                })
                .unwrap();
            go_tx.send(()).unwrap();
            assert!(matches!(
                background.await.unwrap().unwrap(),
                Background::Deferred
            ));
            assert_eq!(
                foreground.receive().await.unwrap(),
                0,
                "no write survived the hit"
            );
            let steps = db.take_background_steps();
            assert_eq!(steps.len(), 1);
            let (_, counted, deferred) = steps[0];
            assert!(deferred);
            // The whole background unit the foreground job waited behind.
            assert_eq!(counted, (BUDGET_TICKS + 1) * PROGRESS_GRANULARITY);
            assert!(counted <= BACKGROUND_STEP_BUDGET + PROGRESS_GRANULARITY);
            db.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn background_over_budget_runs_to_completion_without_foreground_demand() {
        let root = tempfile::tempdir().unwrap();
        let db = open(&root).await;
        let rows = (BACKGROUND_STEP_BUDGET * 8) as i64;
        let outcome = db
            .call_background(move |db| {
                Ok(db.query_row(
                    "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x<?1) SELECT count(*) FROM c",
                    [rows / 8],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
        assert!(matches!(outcome, Background::Done(n) if n == rows / 8));
        // The worker records a unit after replying; shutdown orders the read.
        db.shutdown().await.unwrap();
        let steps = db.take_background_steps();
        assert!(steps[0].1 > BACKGROUND_STEP_BUDGET, "{steps:?}");
        assert!(!steps[0].2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lanes_alternate_and_shutdown_drains_both() {
        crate::test_watchdog::watchdog("lane alternation", async {
            let root = tempfile::tempdir().unwrap();
            let db = open(&root).await;
            let order = Arc::new(Mutex::new(Vec::new()));
            let (started_tx, started_rx) = oneshot::channel();
            let (go_tx, go_rx) = sync_mpsc::channel::<()>();
            let first = {
                let (db, order) = (db.clone(), order.clone());
                tokio::spawn(async move {
                    db.call_background(move |_| {
                        let _ = started_tx.send(());
                        go_rx.recv().unwrap();
                        order.lock().unwrap().push("b1");
                        Ok(())
                    })
                    .await
                })
            };
            started_rx.await.unwrap();
            let mut waits = Vec::new();
            for name in ["f1", "f2"] {
                let order = order.clone();
                waits.push(tokio::spawn(
                    db.try_call(move |_| {
                        order.lock().unwrap().push(name);
                        Ok(())
                    })
                    .unwrap()
                    .receive(),
                ));
            }
            // Admit b2 strictly before b3 and both before shutdown. Awaiting
            // admission itself, not lane capacity, which already drops when a
            // slot is reserved but not yet sent (#195).
            for name in ["b2", "b3"] {
                let order = order.clone();
                let reply = db
                    .admit_background_kind("test", move |_| {
                        order.lock().unwrap().push(name);
                        Ok(())
                    })
                    .await
                    .unwrap();
                waits.push(tokio::spawn(
                    async move { reply.receive().await.map(|_| ()) },
                ));
            }
            go_tx.send(()).unwrap();
            // Shutdown is requested while jobs are queued; every one still runs.
            db.shutdown().await.unwrap();
            assert!(matches!(
                first.await.unwrap().unwrap(),
                Background::Done(())
            ));
            for wait in waits {
                wait.await.unwrap().unwrap();
            }
            assert_eq!(*order.lock().unwrap(), ["b1", "f1", "b2", "f2", "b3"]);
        })
        .await
        .unwrap();
    }

    async fn stuck_unit(db: &DbWorker, endless: bool) -> Background<()> {
        let (started_tx, started_rx) = oneshot::channel();
        let (go_tx, go_rx) = sync_mpsc::channel();
        let job = {
            let db = db.clone();
            tokio::spawn(async move {
                db.call_background(move |db| {
                    let _ = started_tx.send(());
                    go_rx.recv().unwrap();
                    if endless {
                        db.query_row(ENDLESS, [], |r| r.get::<_, i64>(0))?;
                    }
                    Ok(())
                })
                .await
            })
        };
        started_rx.await.unwrap();
        let foreground = db.try_call(|_| Ok(())).unwrap();
        go_tx.send(()).unwrap();
        foreground.receive().await.unwrap();
        job.await.unwrap().unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn repeated_deferral_is_reported_as_bounded_no_progress_state() {
        crate::test_watchdog::watchdog("no-progress detection", async {
            let root = tempfile::tempdir().unwrap();
            let diagnostics = crate::diagnostics::Diagnostics::start(
                root.path().join("logs"),
                crate::config::Logging::default(),
            );
            let emitted = diagnostics.observe_emitted();
            let db = open(&root).await;
            db.attach_diagnostics(diagnostics.clone());
            let mut activity_rx = db.subscribe_activity();
            let _ = activity_rx.borrow_and_update();
            assert!(matches!(stuck_unit(&db, true).await, Background::Deferred));
            let after_first = wait_for_activity(&mut activity_rx, |activity| {
                activity.active.is_none() && activity.no_progress.is_empty()
            })
            .await;
            assert!(after_first.no_progress.is_empty());
            assert!(matches!(stuck_unit(&db, true).await, Background::Deferred));
            let activity = wait_for_activity(&mut activity_rx, |activity| {
                activity.no_progress.len() == 1 && activity.active.is_none()
            })
            .await;
            assert!(activity.no_progress[0].kind.contains("stuck_unit"));
            assert_eq!(activity.no_progress[0].deferrals, NO_PROGRESS_DEFERRALS);
            // A completed job of the same kind is progress and clears the state.
            assert!(matches!(stuck_unit(&db, false).await, Background::Done(())));
            let cleared = wait_for_activity(&mut activity_rx, |activity| {
                activity.active.is_none() && activity.no_progress.is_empty()
            })
            .await;
            assert!(cleared.no_progress.is_empty());
            db.shutdown().await.unwrap();
            diagnostics.shutdown().await;
            let records: Vec<_> = emitted.try_iter().collect();
            let budget: Vec<_> = records
                .iter()
                .filter(|r| r["event"] == "db_job_budget")
                .collect();
            assert_eq!(budget.len(), 2, "{records:?}");
            assert_eq!(budget[0]["db_job_budget"].as_object().unwrap().len(), 4);
            let no_progress: Vec<_> = records
                .iter()
                .filter(|r| r["event"] == "db_job_no_progress")
                .collect();
            assert_eq!(no_progress.len(), 1, "{records:?}");
            assert_eq!(no_progress[0]["db_job_no_progress"]["deferrals"], 2);
        })
        .await
        .unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod integrity_policy_tests {
    use super::*;

    #[test]
    fn manual_check_detects_index_damage_that_quick_check_does_not() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE witness(id INTEGER PRIMARY KEY, active INTEGER);
            INSERT INTO witness VALUES(1,1),(2,0);
            CREATE INDEX scoped ON witness(active) WHERE active=0;
            PRAGMA writable_schema=ON;
            UPDATE sqlite_schema SET sql='CREATE INDEX scoped ON witness(active) WHERE active=1'
                WHERE name='scoped';
            PRAGMA schema_version=99;
            PRAGMA writable_schema=OFF;",
        )
        .unwrap();
        check_integrity(&db, true, true).unwrap();
        assert!(
            manual_integrity(&db)
                .unwrap_err()
                .to_string()
                .contains("integrity_check:")
        );
    }

    #[test]
    fn reopen_obeys_clean_marker_and_unclean_checks() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db");
        drop(open_connection(&path, None, None, StartupRecovery::Full).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA ignore_check_constraints=ON; INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at)VALUES('corrupt','fixture','{}','hash','failed','malformed','now');").unwrap();
        drop(db);
        assert!(open_connection(&path, None, None, StartupRecovery::Clean).is_ok());
        let diagnostics = crate::diagnostics::Diagnostics::start(
            temp.path().join("logs"),
            crate::config::Logging::default(),
        );
        let error = open_connection(&path, None, Some(&diagnostics), StartupRecovery::Full)
            .unwrap_err()
            .into_api_error();
        assert!(error.message.contains("quick_check"));
        assert_eq!(
            error.details.unwrap()["startup_stage"],
            "database_quick_check"
        );
        assert!(
            error
                .hint
                .unwrap()
                .contains("shellboy --data-dir COPY storage check")
        );
    }

    #[test]
    fn pending_migration_rechecks_foreign_keys_even_after_version_is_current() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("db");
        drop(open_connection(&path, None, None, StartupRecovery::Full).unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF; INSERT INTO app_meta(key,value) VALUES('integrity.migration_pending','1'); INSERT INTO run(id,thread_id,state,created_at) VALUES('orphan','missing','completed','now');").unwrap();
        drop(db);
        assert!(
            open_connection(&path, None, None, crate::app::StartupRecovery::Clean)
                .unwrap_err()
                .to_string()
                .contains("foreign key")
        );
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM app_meta WHERE key='integrity.migration_pending'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }

    #[test]
    fn integrity_policy_respects_selected_checks() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF; CREATE TABLE parent(id INTEGER PRIMARY KEY); CREATE TABLE child(parent_id INTEGER REFERENCES parent(id), n INTEGER CHECK(n > 0)); INSERT INTO child VALUES(99, 1);").unwrap();
        assert!(check_integrity(&db, false, false).is_ok());
        assert!(
            check_integrity(&db, true, false)
                .unwrap_err()
                .to_string()
                .contains("foreign key")
        );
        assert!(check_integrity(&db, false, true).is_ok());
        db.execute_batch("PRAGMA ignore_check_constraints=ON; UPDATE child SET n=0; PRAGMA ignore_check_constraints=OFF;")
            .unwrap();
        assert!(
            check_integrity(&db, false, true)
                .unwrap_err()
                .to_string()
                .contains("quick_check")
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "storage/selection_generation_tests.rs"]
mod selection_generation_migration_tests;
