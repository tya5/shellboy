//! Bounded nonblocking diagnostics: fixed classifications, numeric observations,
//! and sanitized shell parameter names.
//! Request/response bodies and values never enter the writer queue; shell unknown
//! parameter names are bounded and sanitized before admission.
use crate::config::Logging;
use serde::{Deserialize, Serialize};
use shellboy_tui::ui_diagnostics::{UiHistoryReason, UiHistoryTrace};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_tui::ui_update::UiUpdate;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::JoinHandle,
};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticEvent {
    Startup,
    StartupStage,
    Shutdown,
    DatabaseFailure,
    UsageRetryStorageFailed,
    ScheduleRefreshFailed,
    ScheduleReservationFailed,
    ReplySweepStorageFailed,
    ReceiptSweepStorageFailed,
    RunDriverReadFailed,
    CompactionTakeFailed,
    AttachmentRestartCleanupFailed,
    ProactiveGcStorageFailed,
    ModelFailure,
    ModelRateLimited,
    ModelStreamDifference,
    AutomaticCompactionStarted,
    AutomaticCompactionFinished,
    AutomaticCompactionBelowThreshold,
    AutomaticCompactionSkippedNoTarget,
    AutomaticCompactionSkippedNoNewTarget,
    AutomaticCompactionForecastLimited,
    AutomaticCompactionRejectedInvalidState,
    AutomaticCompactionRejectedOther,
    CompactionOutcome,
    /// #182: one resend after a documented thinking-binding rejection, with
    /// the saved reasoning epoch advanced so no stale signed block is sent.
    ThinkingBindingRetry,
    MessageSend,
    ShellFailure,
    ShellUnknownArgumentsIgnored,
    /// An agent handler child exited; its stderr is not retained.
    AgentHandlerExited,
    /// `config.set` replaced the file; records field names, never values.
    ConfigChanged,
    StorageLimit,
    IndexPaused,
    IndexRecoveryFailed,
    UsageTotalsSlow,
    DbJobSlow,
    DbJobActive,
    DbJobBudget,
    DbJobNoProgress,
    DbIdleCheckpoint,
    LineageQuerySlow,
    IndexAutoDiscarded,
    UiHistory,
    UiTerminalWidthOne,
    UiTerminalWidthTwo,
    UiTerminalWidthUnknown,
    UiTerminalWidthMismatch,
}

pub(crate) const USAGE_SLOW_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(100);
#[derive(Debug, Default, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UsageTrigger {
    #[cfg(test)]
    Open,
    #[default]
    Cli,
}
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UsageScope {
    Turn,
    Run,
    Thread,
    ThreadChildren,
}
#[derive(Serialize)]
struct UsageSlowTrace {
    trigger: UsageTrigger,
    scope: UsageScope,
    elapsed_ms: u64,
}
fn slow_usage_trace(
    trigger: UsageTrigger,
    scope: UsageScope,
    elapsed: std::time::Duration,
) -> Option<UsageSlowTrace> {
    (elapsed >= USAGE_SLOW_THRESHOLD).then(|| UsageSlowTrace {
        trigger,
        scope,
        elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
    })
}

fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, Serialize)]
struct DbJobSlowTrace {
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    lane: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requester: Option<&'static str>,
    queue_ms: u64,
    run_ms: u64,
    #[serde(skip)]
    plan_path: Option<std::path::PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    statement_counters: Option<crate::storage::statement_observation::Counters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backtrace_symbols: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
struct DbJobActiveTrace {
    kind: String,
    lane: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    requester: Option<&'static str>,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    statement_counters: Option<crate::storage::statement_observation::Counters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backtrace_symbols: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
struct DbJobBudgetTrace {
    kind: String,
    steps: u64,
    queue_ms: u64,
    run_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
struct DbJobNoProgressTrace {
    kind: String,
    deferrals: u32,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IdleCheckpointOutcome {
    Complete,
    Incomplete,
    Error,
}

/// Fixed DB-worker observations; the variant name is the JSON field name.
#[derive(Debug, Clone, Serialize)]
enum DbJobTrace {
    #[serde(rename = "db_job_slow")]
    Slow(DbJobSlowTrace),
    #[serde(rename = "db_job_active")]
    Active(DbJobActiveTrace),
    #[serde(rename = "db_job_budget")]
    Budget(DbJobBudgetTrace),
    #[serde(rename = "db_job_no_progress")]
    NoProgress(DbJobNoProgressTrace),
    #[serde(rename = "db_idle_checkpoint")]
    IdleCheckpoint {
        outcome: IdleCheckpointOutcome,
        quiet_time_ms: u64,
    },
}

/// Aggregate descendant-query observation, with no descendant or content strings.
#[derive(Debug, Clone, Copy, Serialize)]
struct LineageSlowTrace {
    elapsed_us: u64,
    roots: u8,
    discovered: u16,
    truncated: bool,
}
/// Count of pending automatic index objects discarded by one paused cleanup pass.
#[derive(Debug, Clone, Copy, Serialize)]
struct IndexDiscardTrace {
    discarded: u64,
}
const LINEAGE_SLOW_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(50);

/// Saturating structural counts; never contains provider or source content.
#[derive(Debug, Clone, Copy, Serialize)]
struct AutomaticCompactionCounts {
    invalid_state_rejections: u32,
    other_rejections: u32,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct DiagnosticIds {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_id: Option<String>,
}
/// Frontend milestones, not durable message/Run states.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageSendStage {
    Queued,
    Processing,
    Saved,
    Failed,
}
#[derive(Debug, Clone, Serialize)]
pub struct MessageSendTrace {
    pub stage: MessageSendStage,
    pub draft_id: String,
    pub revision: u64,
    pub operation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}
/// Fixed structural reasons only; no source/tool text enters diagnostics.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolRepairReason {
    UnknownGroupState,
    UnknownCallState,
    MissingCallSource,
    ExecutionTurnMismatch,
    AmbiguousCallSource,
    CursorMismatch,
    CaptureCursorMismatch,
    OrdinalOverflow,
}
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ToolRepairFailure {
    pub thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    pub reason: ToolRepairReason,
}

/// Fixed shutdown observations on the existing best-effort diagnostic queue.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShutdownScope {
    Signal,
    Frontend,
    Owner,
}
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShutdownStage {
    SignalTerm,
    SignalHup,
    #[cfg(unix)]
    SignalInterrupt,
    ConsoleClose,
    ConsoleLogoff,
    ConsoleShutdown,
    TerminalLost,
    SignalForce,
    SignalDeadline,
    DraftEnqueue,
    AcceptedSends,
    DraftSave,
    ControlTasks,
    ReadWorkers,
    Images,
    Workers,
    Database,
    Endpoint,
    Diagnostics,
}
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShutdownBoundary {
    Begin,
    End,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct ShutdownTrace {
    scope: ShutdownScope,
    stage: ShutdownStage,
    boundary: ShutdownBoundary,
    elapsed_ms: u64,
}
macro_rules! recovery_stages {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, Serialize, Deserialize)]
        pub(crate) enum RecoveryStage {
            $(#[serde(rename = $name)] $variant),+
        }

        impl RecoveryStage {
            const ALL: &'static [Self] = &[$(Self::$variant),+];
        }
    };
}

recovery_stages! {
    Discovery => "interrupted_work_discovery",
    Capture => "interrupted_work_capture",
    Settlement => "interrupted_work_settlement",
    ToolRepair => "interrupted_work_tool_repair",
    DeliveryRepair => "interrupted_work_delivery_repair",
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum StartupStageName {
    Stage(crate::shared::startup::StartupStage),
    Recovery(RecoveryStage),
}

#[derive(Default)]
pub(crate) struct RecoveryTimings([std::time::Duration; RecoveryStage::ALL.len()]);

impl RecoveryTimings {
    pub(crate) fn measure<T>(&mut self, stage: RecoveryStage, work: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let result = work();
        self.add(stage, start.elapsed());
        result
    }

    pub(crate) fn add(&mut self, stage: RecoveryStage, elapsed: std::time::Duration) {
        self.0[stage as usize] += elapsed;
    }

    pub(crate) fn record(self, diagnostics: &Diagnostics) {
        for &stage in RecoveryStage::ALL {
            diagnostics.record_startup_stage_named(
                StartupStageName::Recovery(stage),
                self.0[stage as usize],
                None,
                None,
                None,
                None,
            );
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct StartupStageTrace {
    stage: StartupStageName,
    pub elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration_version: Option<u32>,
    pub app_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    boot_identity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    uptime_estimate_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<uuid::Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_check: Option<crate::startup::CompletedCheck>,
}

#[derive(Serialize)]
struct Entry {
    at: String,
    event: DiagnosticEvent,
    ids: DiagnosticIds,
    dropped: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<ModelFailureDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_difference: Option<ModelFailureDetails>,
    #[serde(skip_serializing_if = "Option::is_none")]
    send: Option<MessageSendTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shutdown: Option<ShutdownTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_repair: Option<ToolRepairFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_slow: Option<UsageSlowTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui_history: Option<UiHistoryTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lineage_slow: Option<LineageSlowTrace>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    db_job: Option<DbJobTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    index_discard: Option<IndexDiscardTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    automatic_compaction_counts: Option<AutomaticCompactionCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compaction_outcome: Option<crate::compaction::discard::CompactionOutcomeFact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_stage: Option<StartupStageTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shell_unknown_parameter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    config_fields: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rate_limit: Option<RateLimitTrace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sqlite_primary_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_handler_exit: Option<AgentHandlerExitTrace>,
}
#[derive(Clone, Serialize)]
struct AgentHandlerExitTrace {
    connection: String,
    exit_code: Option<i32>,
    exit_signal: Option<i32>,
    forced: bool,
}
#[derive(Clone, Serialize)]
struct RateLimitTrace {
    connection: String,
    status: u16,
    retry_after_present: bool,
    retry_after_ms: Option<u64>,
    applied_wait_ms: Option<u64>,
}
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ModelFailureReason {
    Preparation,
    Recovery,
    StreamDifference,
    StreamDeltaDifference,
    Protocol,
    Transport,
    Provider,
    Http,
    Incomplete,
    InputLimit,
    UnsupportedItem,
    Cancelled,
    ConsumerClosed,
    Configuration,
    Timeout,
    Unknown,
}
#[derive(Serialize)]
struct ModelFailureDetails {
    reason: ModelFailureReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    attempt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_index: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<crate::model::OutputMismatchField>,
}
impl ModelFailureDetails {
    fn stage(reason: ModelFailureReason) -> Self {
        Self {
            reason,
            attempt_id: None,
            output_index: None,
            field: None,
        }
    }
    fn attempt(attempt_id: &str, error: &crate::model::ModelError) -> Self {
        // This is an exact allowlist, never a message/provider-code substring check.
        let reason = match error.kind.as_str() {
            "protocol" => ModelFailureReason::Protocol,
            "transport" => ModelFailureReason::Transport,
            "provider" => ModelFailureReason::Provider,
            "http" => ModelFailureReason::Http,
            "incomplete" => ModelFailureReason::Incomplete,
            "input_limit" => ModelFailureReason::InputLimit,
            "unsupported_item" => ModelFailureReason::UnsupportedItem,
            "cancelled" => ModelFailureReason::Cancelled,
            "consumer_closed" => ModelFailureReason::ConsumerClosed,
            "config_missing"
            | "config_missing_credentials"
            | "config_invalid"
            | "dimension_mismatch" => ModelFailureReason::Configuration,
            "timeout" => ModelFailureReason::Timeout,
            _ => ModelFailureReason::Unknown,
        };
        Self {
            reason,
            attempt_id: Some(sanitize_id(attempt_id)),
            output_index: None,
            field: None,
        }
    }
}
#[cfg_attr(test, derive(Serialize))]
struct Record {
    event: DiagnosticEvent,
    ids: DiagnosticIds,
    #[cfg_attr(test, serde(skip_serializing_if = "Option::is_none"))]
    failure: Option<ModelFailureDetails>,
    stream_difference: Option<ModelFailureDetails>,
    send: Option<MessageSendTrace>,
    shutdown: Option<ShutdownTrace>,
    tool_repair: Option<ToolRepairFailure>,
    usage_slow: Option<UsageSlowTrace>,
    ui_history: Option<UiHistoryTrace>,
    lineage_slow: Option<LineageSlowTrace>,
    #[cfg_attr(test, serde(flatten))]
    db_job: Option<DbJobTrace>,
    index_discard: Option<IndexDiscardTrace>,
    automatic_compaction_counts: Option<AutomaticCompactionCounts>,
    compaction_outcome: Option<crate::compaction::discard::CompactionOutcomeFact>,
    #[cfg_attr(test, serde(skip_serializing_if = "Option::is_none"))]
    startup_stage: Option<StartupStageTrace>,
    shell_unknown_parameter: Option<String>,
    config_fields: Option<Vec<String>>,
    rate_limit: Option<RateLimitTrace>,
    sqlite_primary_code: Option<i32>,
    agent_handler_exit: Option<AgentHandlerExitTrace>,
}
struct Health {
    failed: AtomicBool,
    dropped: AtomicU64,
}
struct Shared {
    #[cfg(test)]
    emitted: Mutex<Option<mpsc::Sender<serde_json::Value>>>,
    sender: Mutex<Option<SyncSender<Record>>>,
    join: Mutex<Option<JoinHandle<()>>>,
    health: Arc<Health>,
}
#[derive(Clone)]
pub struct Diagnostics {
    shared: Arc<Shared>,
    startup_instance: Option<uuid::Uuid>,
}
impl Diagnostics {
    pub(crate) fn disabled() -> Self {
        Self {
            startup_instance: None,
            shared: Arc::new(Shared {
                #[cfg(test)]
                emitted: Mutex::new(None),
                sender: Mutex::new(None),
                join: Mutex::new(None),
                health: Arc::new(Health {
                    failed: AtomicBool::new(false),
                    dropped: AtomicU64::new(0),
                }),
            }),
        }
    }
    /// Starts a dedicated writer; no file open, metadata, or write on the caller.
    pub fn start(directory: PathBuf, settings: Logging) -> Self {
        Self::start_writer(directory, settings, None)
    }

    pub(crate) fn start_owned(
        directory: PathBuf,
        settings: Logging,
        owner_lock: Arc<crate::app::OwnerLock>,
    ) -> Self {
        Self::start_writer(directory, settings, Some(owner_lock))
    }

    fn start_writer(
        directory: PathBuf,
        settings: Logging,
        owner_lock: Option<Arc<crate::app::OwnerLock>>,
    ) -> Self {
        let health = Arc::new(Health {
            failed: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
        });
        let (sender, receiver) = mpsc::sync_channel(256);
        let worker_health = health.clone();
        let join = std::thread::Builder::new()
            .name("shellboy-diagnostics".into())
            .spawn(move || {
                // Hold exclusion through the final flush, even if shutdown stops waiting.
                let _owner_lock = owner_lock;
                let mut writer: Option<File> = None;
                let mut bytes = 0u64;
                while let Ok(Record {
                    event,
                    ids,
                    failure,
                    stream_difference,
                    send,
                    shutdown,
                    tool_repair,
                    usage_slow,
                    ui_history,
                    lineage_slow,
                    mut db_job,
                    index_discard,
                    automatic_compaction_counts,
                    compaction_outcome,
                    startup_stage,
                    shell_unknown_parameter,
                    config_fields,
                    rate_limit,
                    sqlite_primary_code,
                    agent_handler_exit,
                }) = receiver.recv()
                {
                    if let Some(DbJobTrace::Slow(trace)) = db_job.as_mut()
                        && let Some(path) = trace.plan_path.as_deref()
                        && let Some(counters) = trace.statement_counters.as_mut()
                    {
                        crate::storage::statement_observation::add_readonly_plan(path, counters);
                    }
                    let dropped = worker_health.dropped.swap(0, Ordering::AcqRel);
                    let entry = Entry {
                        at: chrono::Utc::now().to_rfc3339(),
                        event,
                        ids,
                        dropped,
                        failure,
                        stream_difference,
                        send,
                        shutdown,
                        tool_repair,
                        usage_slow,
                        ui_history,
                        lineage_slow,
                        db_job,
                        index_discard,
                        automatic_compaction_counts,
                        compaction_outcome,
                        startup_stage,
                        shell_unknown_parameter,
                        config_fields,
                        rate_limit,
                        sqlite_primary_code,
                        agent_handler_exit,
                    };
                    let mut line = match serde_json::to_vec(&entry) {
                        Ok(value) => value,
                        Err(_) => {
                            worker_health.failed.store(true, Ordering::Release);
                            continue;
                        }
                    };
                    line.push(b'\n');
                    if line.len() as u64 > settings.file_bytes {
                        worker_health.failed.store(true, Ordering::Release);
                        worker_health
                            .dropped
                            .fetch_add(1 + dropped, Ordering::Relaxed);
                        continue;
                    }
                    let result = (|| -> std::io::Result<()> {
                        if writer.is_none() {
                            std::fs::create_dir_all(&directory)?;
                            let file = OpenOptions::new()
                                .create(true)
                                .append(true)
                                .open(directory.join("shellboy.log"))?;
                            bytes = file.metadata()?.len();
                            writer = Some(file);
                        }
                        if bytes + line.len() as u64 > settings.file_bytes {
                            drop(writer.take());
                            rotate(&directory, settings.files)?;
                            writer = Some(
                                OpenOptions::new()
                                    .create(true)
                                    .truncate(true)
                                    .write(true)
                                    .open(directory.join("shellboy.log"))?,
                            );
                            bytes = 0;
                        }
                        writer.as_mut().expect("writer opened").write_all(&line)?;
                        bytes += line.len() as u64;
                        Ok(())
                    })();
                    if result.is_err() {
                        writer.take();
                        worker_health.failed.store(true, Ordering::Release);
                        worker_health
                            .dropped
                            .fetch_add(1 + dropped, Ordering::Relaxed);
                    }
                }
                if let Some(mut writer) = writer
                    && writer.flush().is_err()
                {
                    worker_health.failed.store(true, Ordering::Release);
                }
            })
            .ok();
        if join.is_none() {
            health.failed.store(true, Ordering::Release);
        }
        Self {
            startup_instance: None,
            shared: Arc::new(Shared {
                #[cfg(test)]
                emitted: Mutex::new(None),
                sender: Mutex::new(Some(sender)),
                join: Mutex::new(join),
                health,
            }),
        }
    }
    /// Finite try_send only. This method is safe to call on the UI main thread.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_automatic_compaction(
        &self,
        event: DiagnosticEvent,
        ids: DiagnosticIds,
        invalid_state_rejections: u32,
        other_rejections: u32,
    ) {
        self.enqueue_record(Record {
            event,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            compaction_outcome: None,
            automatic_compaction_counts: Some(AutomaticCompactionCounts {
                invalid_state_rejections,
                other_rejections,
            }),
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// Log only a bounded parameter name, never its value.
    pub(crate) fn record_compaction_outcome(
        &self,
        ids: DiagnosticIds,
        fact: crate::compaction::discard::CompactionOutcomeFact,
    ) {
        self.enqueue_record(Record {
            event: DiagnosticEvent::CompactionOutcome,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            compaction_outcome: Some(fact),
            automatic_compaction_counts: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// Log only a bounded parameter name, never its value.
    pub(crate) fn record_shell_unknown_parameter(
        &self,
        event: DiagnosticEvent,
        ids: DiagnosticIds,
        name: &str,
    ) {
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(64)
            .collect();
        self.enqueue_record(Record {
            event,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: Some(name),
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    pub(crate) fn record_agent_handler_exit(
        &self,
        ids: DiagnosticIds,
        connection: &str,
        exit_code: Option<i32>,
        exit_signal: Option<i32>,
        forced: bool,
    ) {
        self.enqueue_record(Record {
            event: DiagnosticEvent::AgentHandlerExited,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: Some(AgentHandlerExitTrace {
                connection: connection.into(),
                exit_code,
                exit_signal,
                forced,
            }),
        });
    }
    /// Who replaced the configuration file and which fields changed; never a value.
    pub(crate) fn record_config_change(&self, ids: DiagnosticIds, fields: Vec<String>) {
        const MAX_FIELDS: usize = 64;
        const MAX_NAME_CHARS: usize = 256;
        let fields = fields
            .into_iter()
            .take(MAX_FIELDS)
            .map(|name| name.chars().take(MAX_NAME_CHARS).collect())
            .collect();
        self.enqueue_record(Record {
            event: DiagnosticEvent::ConfigChanged,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: Some(fields),
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    pub(crate) fn record_rate_limit(
        &self,
        connection: &str,
        facts: crate::model::http::ResponseFacts,
    ) {
        self.enqueue_record(Record {
            event: DiagnosticEvent::ModelRateLimited,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: Some(RateLimitTrace {
                connection: sanitize_id(connection),
                status: 429,
                retry_after_present: facts.retry_after_present,
                retry_after_ms: facts
                    .retry_after
                    .map(|d| d.as_millis().min(u64::MAX as u128) as u64),
                applied_wait_ms: None,
            }),
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    pub(crate) fn record_database_failure(&self, sqlite_primary_code: Option<i32>) {
        self.record_storage_error(DiagnosticEvent::DatabaseFailure, sqlite_primary_code);
    }
    pub(crate) fn record_storage_error(
        &self,
        event: DiagnosticEvent,
        sqlite_primary_code: Option<i32>,
    ) {
        self.enqueue_record(Record {
            event,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code,
            agent_handler_exit: None,
        });
    }
    pub fn record(&self, event: DiagnosticEvent, ids: DiagnosticIds) {
        let failure = matches!(event, DiagnosticEvent::ModelFailure)
            .then(|| ModelFailureDetails::stage(ModelFailureReason::Recovery));
        self.enqueue(event, ids, failure, None);
    }
    /// Preserve fixed failure facts before model errors become public recovery errors.
    /// No error text, provider code, endpoint, or response body is queued.
    pub fn record_model_failure(
        &self,
        ids: DiagnosticIds,
        attempt_id: &str,
        error: &crate::model::ModelError,
    ) {
        self.enqueue(
            DiagnosticEvent::ModelFailure,
            ids,
            Some(ModelFailureDetails::attempt(attempt_id, error)),
            None,
        );
    }
    /// A difference is an observation, not a failed or rejected final response.
    /// Only the fixed field category is logged; neither received value is copied.
    pub fn record_model_stream_difference(
        &self,
        ids: DiagnosticIds,
        attempt_id: &str,
        difference: &crate::model::OutputMismatch,
    ) {
        self.enqueue(
            DiagnosticEvent::ModelStreamDifference,
            ids,
            None,
            Some(ModelFailureDetails {
                reason: ModelFailureReason::StreamDifference,
                attempt_id: Some(sanitize_id(attempt_id)),
                output_index: Some(difference.output_index),
                field: Some(difference.field),
            }),
        );
    }
    /// Response-wide delta columns have no authoritative output-item index.
    pub fn record_model_stream_delta_difference(
        &self,
        ids: DiagnosticIds,
        attempt_id: &str,
        field: crate::model::OutputMismatchField,
    ) {
        self.enqueue(
            DiagnosticEvent::ModelStreamDifference,
            ids,
            None,
            Some(ModelFailureDetails {
                reason: ModelFailureReason::StreamDeltaDifference,
                attempt_id: Some(sanitize_id(attempt_id)),
                output_index: None,
                field: Some(field),
            }),
        );
    }
    pub(crate) fn record_preparation_failure(&self, ids: DiagnosticIds) {
        self.enqueue(
            DiagnosticEvent::ModelFailure,
            ids,
            Some(ModelFailureDetails::stage(ModelFailureReason::Preparation)),
            None,
        );
    }
    /// Nonblocking, fixed-stage diagnostics. Never accepts message or error text.
    pub fn record_message_send(&self, ids: DiagnosticIds, mut send: MessageSendTrace) {
        send.draft_id = sanitize_id(&send.draft_id);
        send.operation_id = sanitize_id(&send.operation_id);
        send.message_id = send.message_id.as_deref().map(sanitize_id);
        self.enqueue_with_details(
            DiagnosticEvent::MessageSend,
            ids,
            None,
            None,
            Some(send),
            None,
        );
    }
    pub(crate) fn record_terminal_width(&self, width: Option<u8>) {
        let event = match width {
            Some(1) => DiagnosticEvent::UiTerminalWidthOne,
            Some(2) => DiagnosticEvent::UiTerminalWidthTwo,
            _ => DiagnosticEvent::UiTerminalWidthUnknown,
        };
        self.record(event, DiagnosticIds::default());
        if width == Some(2) {
            self.record(
                DiagnosticEvent::UiTerminalWidthMismatch,
                DiagnosticIds::default(),
            );
        }
    }

    /// Nonblocking observation only: no I/O, DB access or content formatting.
    pub fn record_ui_history(&self, trace: UiHistoryTrace, thread_id: Option<String>) {
        if trace.after_nodes >= trace.before_nodes
            && trace.follow_before == trace.follow_after
            && !matches!(trace.reason, UiHistoryReason::StaleWindow)
            && trace.evicted_bodies == 0
        {
            return;
        }
        self.enqueue_record(Record {
            event: DiagnosticEvent::UiHistory,
            ids: DiagnosticIds {
                thread_id,
                ..Default::default()
            },
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: Some(trace),
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    pub(crate) fn record_tool_repair_failure(&self, mut failure: ToolRepairFailure) {
        failure.thread_id = sanitize_id(&failure.thread_id);
        failure.group_id = failure.group_id.as_deref().map(sanitize_id);
        self.enqueue_record(Record {
            event: DiagnosticEvent::DatabaseFailure,
            ids: DiagnosticIds {
                thread_id: Some(failure.thread_id.clone()),
                ..Default::default()
            },
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: Some(failure),
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// No fast-path diagnostic at any level; only fixed non-content fields enter the writer.
    pub(crate) fn record_usage_aggregation(
        &self,
        trigger: UsageTrigger,
        scope: UsageScope,
        elapsed: std::time::Duration,
    ) {
        let Some(usage_slow) = slow_usage_trace(trigger, scope, elapsed) else {
            return;
        };
        self.enqueue_record(Record {
            event: DiagnosticEvent::UsageTotalsSlow,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: Some(usage_slow),
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_db_job(
        &self,
        kind: &str,
        queue: std::time::Duration,
        run: std::time::Duration,
    ) {
        self.record_db_job_with_counters(kind, queue, run, None, (None, None, None), None);
    }
    pub(crate) fn record_db_job_with_counters(
        &self,
        kind: &str,
        queue: std::time::Duration,
        run: std::time::Duration,
        statement_counters: Option<crate::storage::statement_observation::Counters>,
        attribution: (Option<&str>, Option<&'static str>, Option<&std::path::Path>),
        backtrace_symbols: Option<Vec<String>>,
    ) {
        let (lane, requester, plan_path) = attribution;
        if queue < std::time::Duration::from_secs(1) && run < std::time::Duration::from_secs(1) {
            return;
        }
        self.enqueue_record(Record {
            event: DiagnosticEvent::DbJobSlow,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: Some(DbJobTrace::Slow(DbJobSlowTrace {
                kind: kind.chars().take(160).collect(),
                lane: lane.map(str::to_owned),
                requester,
                queue_ms: u64::try_from(queue.as_millis()).unwrap_or(u64::MAX),
                run_ms: u64::try_from(run.as_millis()).unwrap_or(u64::MAX),
                plan_path: plan_path.map(std::path::Path::to_owned),
                statement_counters,
                backtrace_symbols,
            })),
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// An active DB job crossed the display threshold. Fixed fields only;
    /// the worker-side shared limit and best-effort diagnostics queue bound it.
    pub(crate) fn record_db_job_active(
        &self,
        kind: &str,
        lane: &str,
        elapsed: std::time::Duration,
        statement_counters: Option<crate::storage::statement_observation::Counters>,
        backtrace_symbols: Option<Vec<String>>,
        requester: Option<&'static str>,
    ) {
        self.enqueue_record(Record {
            event: DiagnosticEvent::DbJobActive,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: Some(DbJobTrace::Active(DbJobActiveTrace {
                kind: kind.chars().take(160).collect(),
                lane: lane.into(),
                requester,
                elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
                statement_counters,
                backtrace_symbols,
            })),
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }

    /// A background job was interrupted at its step budget while foreground
    /// work waited. Fixed fields only; the caller rate-limits emission.
    pub(crate) fn record_db_budget(
        &self,
        kind: &str,
        steps: u64,
        queue: std::time::Duration,
        run: std::time::Duration,
    ) {
        self.record_db_trace(
            DiagnosticEvent::DbJobBudget,
            DbJobTrace::Budget(DbJobBudgetTrace {
                kind: kind.chars().take(160).collect(),
                steps,
                queue_ms: millis(queue),
                run_ms: millis(run),
            }),
        );
    }
    /// A background kind was deferred repeatedly without a completed job.
    pub(crate) fn record_db_no_progress(&self, kind: &str, deferrals: u32) {
        self.record_db_trace(
            DiagnosticEvent::DbJobNoProgress,
            DbJobTrace::NoProgress(DbJobNoProgressTrace {
                kind: kind.chars().take(160).collect(),
                deferrals,
            }),
        );
    }
    pub(crate) fn record_idle_checkpoint(
        &self,
        outcome: IdleCheckpointOutcome,
        quiet_time_ms: u64,
    ) {
        self.record_db_trace(
            DiagnosticEvent::DbIdleCheckpoint,
            DbJobTrace::IdleCheckpoint {
                outcome,
                quiet_time_ms,
            },
        );
    }
    fn record_db_trace(&self, event: DiagnosticEvent, trace: DbJobTrace) {
        self.enqueue_record(Record {
            event,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: Some(trace),
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    pub(crate) fn with_startup_instance(mut self, instance: uuid::Uuid) -> Self {
        self.startup_instance = Some(instance);
        self
    }
    pub(crate) fn record_startup_stage(
        &self,
        stage: crate::shared::startup::StartupStage,
        elapsed: std::time::Duration,
        migration_version: Option<u32>,
    ) {
        self.record_startup_stage_detail(stage, elapsed, migration_version, None);
    }

    pub(crate) fn record_startup_stage_detail(
        &self,
        stage: crate::shared::startup::StartupStage,
        elapsed: std::time::Duration,
        migration_version: Option<u32>,
        completed_check: Option<crate::startup::CompletedCheck>,
    ) {
        self.record_startup_stage_named(
            StartupStageName::Stage(stage),
            elapsed,
            migration_version,
            None,
            None,
            completed_check,
        );
    }

    pub(crate) fn record_startup_owner_lock(
        &self,
        elapsed: std::time::Duration,
        boot_identity: Option<String>,
        uptime_estimate_seconds: Option<u64>,
    ) {
        self.record_startup_stage_named(
            StartupStageName::Stage(crate::shared::startup::StartupStage::OwnerLock),
            elapsed,
            None,
            boot_identity,
            uptime_estimate_seconds,
            None,
        );
    }

    fn record_startup_stage_named(
        &self,
        stage: StartupStageName,
        elapsed: std::time::Duration,
        migration_version: Option<u32>,
        boot_identity: Option<String>,
        uptime_estimate_seconds: Option<u64>,
        completed_check: Option<crate::startup::CompletedCheck>,
    ) {
        self.enqueue_record(Record {
            event: DiagnosticEvent::StartupStage,
            ids: DiagnosticIds::default(),
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
            startup_stage: Some(StartupStageTrace {
                stage,
                elapsed_ms: millis(elapsed),
                migration_version,
                boot_identity,
                uptime_estimate_seconds,
                app_version: env!("CARGO_PKG_VERSION"),
                instance_id: self.startup_instance,
                completed_check,
            }),
        });
    }
    /// One aggregate observation after the query; fast queries emit nothing at any level.
    pub(crate) fn record_lineage_query(
        &self,
        ids: DiagnosticIds,
        elapsed: std::time::Duration,
        roots: usize,
        discovered: usize,
        truncated: bool,
    ) {
        if elapsed < LINEAGE_SLOW_THRESHOLD {
            return;
        }
        self.enqueue_record(Record {
            event: DiagnosticEvent::LineageQuerySlow,
            ids,
            failure: None,
            stream_difference: None,
            send: None,
            shutdown: None,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            db_job: None,
            lineage_slow: Some(LineageSlowTrace {
                elapsed_us: u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX),
                roots: roots.min(2) as u8,
                discovered: discovered.min(514) as u16,
                truncated,
            }),
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// Caller supplies monotonic elapsed time; writer latency is not included.
    pub(crate) fn record_shutdown(
        &self,
        scope: ShutdownScope,
        stage: ShutdownStage,
        boundary: ShutdownBoundary,
        elapsed_ms: u64,
    ) {
        self.enqueue_with_details(
            DiagnosticEvent::Shutdown,
            DiagnosticIds::default(),
            None,
            None,
            None,
            Some(ShutdownTrace {
                scope,
                stage,
                boundary,
                elapsed_ms,
            }),
        );
    }
    fn enqueue(
        &self,
        event: DiagnosticEvent,
        ids: DiagnosticIds,
        failure: Option<ModelFailureDetails>,
        stream_difference: Option<ModelFailureDetails>,
    ) {
        self.enqueue_with_details(event, ids, failure, stream_difference, None, None);
    }
    fn enqueue_with_details(
        &self,
        event: DiagnosticEvent,
        ids: DiagnosticIds,
        failure: Option<ModelFailureDetails>,
        stream_difference: Option<ModelFailureDetails>,
        send: Option<MessageSendTrace>,
        shutdown: Option<ShutdownTrace>,
    ) {
        self.enqueue_record(Record {
            event,
            ids,
            failure,
            stream_difference,
            send,
            shutdown,
            tool_repair: None,
            usage_slow: None,
            ui_history: None,
            lineage_slow: None,
            db_job: None,
            index_discard: None,
            automatic_compaction_counts: None,
            compaction_outcome: None,
            startup_stage: None,
            shell_unknown_parameter: None,
            config_fields: None,
            rate_limit: None,
            sqlite_primary_code: None,
            agent_handler_exit: None,
        });
    }
    /// Observe structured emissions before the lossy queue, not file delivery.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn observe_emitted(&self) -> mpsc::Receiver<serde_json::Value> {
        let (sender, receiver) = mpsc::channel();
        assert!(
            self.shared
                .emitted
                .lock()
                .unwrap()
                .replace(sender)
                .is_none()
        );
        receiver
    }

    fn enqueue_record(&self, mut record: Record) {
        // IDs come from owned records, but keep even accidental callers bounded.
        for id in [
            &mut record.ids.attempt_id,
            &mut record.ids.thread_id,
            &mut record.ids.run_id,
            &mut record.ids.turn_id,
            &mut record.ids.execution_id,
        ]
        .into_iter()
        .flatten()
        {
            *id = sanitize_id(id);
        }
        #[cfg(test)]
        if let Some(observer) = self.shared.emitted.lock().unwrap().as_ref() {
            let _ = observer.send(serde_json::to_value(&record).unwrap());
        }
        let Ok(sender) = self.shared.sender.try_lock() else {
            self.shared.health.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if sender
            .as_ref()
            .is_none_or(|sender| sender.try_send(record).is_err())
        {
            self.shared.health.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn has_failed(&self) -> bool {
        self.shared.health.failed.load(Ordering::Acquire)
    }
    pub fn pending_dropped(&self) -> u64 {
        self.shared.health.dropped.load(Ordering::Relaxed)
    }
    /// Call during orderly shutdown from an async task, with an outer deadline.
    pub async fn shutdown(&self) {
        self.shared
            .sender
            .lock()
            .expect("diagnostic sender poisoned")
            .take();
        let join = self
            .shared
            .join
            .lock()
            .expect("diagnostic join poisoned")
            .take();
        if let Some(join) = join {
            let health = self.shared.health.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if join.join().is_err() {
                    health.failed.store(true, Ordering::Release);
                }
            })
            .await;
        }
    }
}
fn rotate(directory: &Path, files: usize) -> std::io::Result<()> {
    if files <= 1 {
        match std::fs::remove_file(directory.join("shellboy.log")) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        };
        return Ok(());
    }
    let oldest = directory.join(format!("shellboy.log.{}", files - 1));
    if oldest.exists() {
        std::fs::remove_file(oldest)?;
    }
    for index in (1..files - 1).rev() {
        let path = directory.join(format!("shellboy.log.{index}"));
        if path.exists() {
            std::fs::rename(path, directory.join(format!("shellboy.log.{}", index + 1)))?;
        }
    }
    let current = directory.join("shellboy.log");
    if current.exists() {
        std::fs::rename(current, directory.join("shellboy.log.1"))?;
    }
    Ok(())
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_:.".contains(*c))
        .take(128)
        .collect()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod writer_lock_tests {
    use super::*;

    #[tokio::test]
    async fn rotated_log_writer_holds_owner_lock_until_joined() {
        let root = tempfile::tempdir().unwrap();
        let owner_lock = crate::app::OwnerLock::acquire(root.path()).unwrap();
        let diagnostics = Diagnostics::start_owned(
            root.path().join("logs"),
            Logging::default(),
            owner_lock.clone(),
        );
        drop(owner_lock);
        assert!(crate::app::OwnerLock::acquire(root.path()).is_err());
        diagnostics.shutdown().await;
        assert!(crate::app::OwnerLock::acquire(root.path()).is_ok());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod ui_history_tests {
    use super::*;
    use shellboy_tui::history_node::UiNode;

    #[tokio::test]
    async fn history_observations_are_fixed_bounded_and_nonblocking() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        {
            let _busy = diagnostics.shared.sender.lock().unwrap();
            // Silent refreshes do not even contend for diagnostic admission.
            diagnostics.record_ui_history(UiHistoryTrace::default(), None);
            assert_eq!(diagnostics.pending_dropped(), 0);
            diagnostics.record_ui_history(
                UiHistoryTrace {
                    reason: UiHistoryReason::StaleWindow,
                    ..Default::default()
                },
                None,
            );
            assert_eq!(diagnostics.pending_dropped(), 1);
        }
        for reason in [
            UiHistoryReason::WindowApplied,
            UiHistoryReason::StaleWindow,
            UiHistoryReason::UserFollow,
            UiHistoryReason::BodyEviction,
        ] {
            diagnostics.record_ui_history(
                UiHistoryTrace {
                    reason,
                    generation: 7,
                    view_revision: 8,
                    read_revision: 9,
                    before_nodes: 50,
                    after_nodes: 49,
                    evicted_bodies: 1,
                    follow_before: true,
                    follow_after: false,
                },
                Some(format!("thread-{}\n\u{1b}", "x".repeat(1000))),
            );
        }
        diagnostics.record(DiagnosticEvent::Startup, DiagnosticIds::default());
        diagnostics.shutdown().await;
        assert!(!diagnostics.has_failed());
        let log = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let entries = log
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 5);
        for (entry, reason) in entries.iter().zip([
            "window_applied",
            "stale_window",
            "user_follow",
            "body_eviction",
        ]) {
            assert_eq!(entry["event"], "ui_history");
            assert_eq!(entry["ui_history"]["reason"], reason);
            assert_eq!(entry["ui_history"]["generation"], 7);
            assert_eq!(entry["ui_history"]["view_revision"], 8);
            assert_eq!(entry["ui_history"]["read_revision"], 9);
            assert_eq!(entry["ui_history"]["before_nodes"], 50);
            assert_eq!(entry["ui_history"]["after_nodes"], 49);
            assert_eq!(entry["ui_history"]["evicted_bodies"], 1);
            assert_eq!(entry["ui_history"]["follow_before"], true);
            assert_eq!(entry["ui_history"]["follow_after"], false);
            assert_eq!(entry["ui_history"].as_object().unwrap().len(), 9);
            let id = entry["ids"]["thread_id"].as_str().unwrap();
            assert_eq!(id.len(), 128);
            assert!(
                id.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
            );
            assert_eq!(entry.as_object().unwrap().len(), 5);
        }
        assert_eq!(entries[0]["dropped"], 1);
        assert!(entries[4].get("ui_history").is_none());
    }

    #[tokio::test]
    async fn ordinary_ui_refreshes_are_silent_but_history_transitions_are_logged() {
        use crate::{config::Config, shared::draft::ViewAnchor, tui_terminal::Native};
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        use shellboy_tui::ui::UiState;
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().join("logs"), Logging::default());
        let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
        ui.set_diagnostics(diagnostics.clone());
        ui.view_mut().thread_id = Some("fixture-thread".into());
        let node = UiNode {
            node_id: "visible".into(),
            text: "visible body\n".repeat(100),
            total_chars: 1300,
            ..Default::default()
        };
        let history = |read, nodes: Vec<UiNode>| {
            let total_nodes = nodes.len() as u64;
            UiUpdate::History {
                thread_id: "fixture-thread".into(),
                generation: 0,
                nodes,
                pending: Default::default(),
                read_revision: read,
                before_cursor: None,
                append: false,
                first_ordinal: 0,
                selection_revision: 1,
                total_nodes,
            }
        };
        for read in 1..=100 {
            ui.apply(history(read * 2, vec![node.clone()]));
            ui.apply(UiUpdate::HistoryWindow {
                thread_id: "fixture-thread".into(),
                generation: 0,
                view_revision: 0,
                compose_ticket: None,
                nodes: vec![node.clone()],
                pending: Default::default(),
                read_revision: read * 2 + 1,
                first_ordinal: 0,
                selection_revision: 1,
                total_nodes: 1,
                anchor: ViewAnchor {
                    node_id: Some("visible".into()),
                    char_offset: 0,
                },
            });
        }
        let mut second = node.clone();
        second.node_id = "second".into();
        ui.apply(history(300, vec![node.clone(), second])); // growth is also quiet
        ui.apply(history(301, vec![node.clone()])); // one real node-count reduction
        ui.apply(history(300, vec![node])); // a stale response is rejected
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::PageUp,
            KeyModifiers::NONE,
        )));
        diagnostics.record_ui_history(
            UiHistoryTrace {
                reason: UiHistoryReason::BodyEviction,
                evicted_bodies: 1,
                ..Default::default()
            },
            None,
        );
        diagnostics.shutdown().await;
        let log = std::fs::read_to_string(root.path().join("logs/shellboy.log")).unwrap();
        let entries = log
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            entries.len(),
            4,
            "ordinary refreshes must not occupy the log: {entries:?}"
        );
        assert_eq!(entries[0]["ui_history"]["reason"], "window_applied");
        assert_eq!(entries[0]["ui_history"]["before_nodes"], 2);
        assert_eq!(entries[0]["ui_history"]["after_nodes"], 1);
        assert_eq!(entries[1]["ui_history"]["reason"], "stale_window");
        assert_eq!(entries[2]["ui_history"]["reason"], "user_follow");
        assert_eq!(entries[3]["ui_history"]["reason"], "body_eviction");
        assert_eq!(diagnostics.pending_dropped(), 0);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tool_repair_tests {
    use super::*;
    #[tokio::test]
    async fn skipped_tool_repair_records_only_bounded_ids_and_fixed_reason() {
        let root = tempfile::tempdir().unwrap();
        let logs = root.path().join("logs");
        let diagnostics = Diagnostics::start(
            logs.clone(),
            Logging {
                file_bytes: 8192,
                files: 2,
            },
        );
        diagnostics.record_tool_repair_failure(ToolRepairFailure {
            thread_id: "t".repeat(1000),
            group_id: Some("g".repeat(1000)),
            reason: ToolRepairReason::MissingCallSource,
        });
        diagnostics.shutdown().await;
        assert!(!diagnostics.has_failed());
        let paths = std::fs::read_dir(logs)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 1);
        let body = std::fs::read_to_string(&paths[0]).unwrap();
        let entry: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
        assert_eq!(entry["tool_repair"]["reason"], "missing_call_source");
        assert!(entry["tool_repair"]["thread_id"].as_str().unwrap().len() <= 128);
        assert!(entry["tool_repair"]["group_id"].as_str().unwrap().len() <= 128);
        assert!(entry.get("body").is_none());
        assert!(entry.get("message").is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod usage_slow_tests {
    use super::*;
    #[tokio::test]
    async fn only_at_least_100ms_aggregations_reach_the_existing_log() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        for duration in [
            std::time::Duration::ZERO,
            std::time::Duration::from_micros(99_999),
        ] {
            assert!(slow_usage_trace(UsageTrigger::Open, UsageScope::Thread, duration).is_none());
            diagnostics.record_usage_aggregation(UsageTrigger::Open, UsageScope::Thread, duration);
        }
        diagnostics.record_usage_aggregation(
            UsageTrigger::Open,
            UsageScope::Thread,
            std::time::Duration::from_millis(100),
        );
        diagnostics.record_usage_aggregation(
            UsageTrigger::Cli,
            UsageScope::Turn,
            std::time::Duration::from_millis(101),
        );
        diagnostics.shutdown().await;
        let text = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let rows = text
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["event"], "usage_totals_slow");
        assert_eq!(rows[0]["usage_slow"]["elapsed_ms"], 100);
        assert_eq!(rows[1]["usage_slow"]["elapsed_ms"], 101);
        assert_eq!(rows[0]["usage_slow"].as_object().unwrap().len(), 3);
        assert!(
            rows.iter()
                .all(|row| row["ids"].as_object().unwrap().is_empty())
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod lineage_slow_tests {
    use super::*;

    #[tokio::test]
    async fn only_slow_aggregate_queries_reach_the_existing_writer_with_fixed_bounded_fields() {
        crate::test_watchdog::watchdog("bounded slow lineage diagnostics and writer shutdown", async {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        for elapsed in [
            std::time::Duration::ZERO,
            std::time::Duration::from_millis(49),
            std::time::Duration::from_micros(49_999),
        ] {
            diagnostics.record_lineage_query(
                DiagnosticIds::default(),
                elapsed,
                usize::MAX,
                usize::MAX,
                true,
            );
        }
        diagnostics.record_lineage_query(
            DiagnosticIds {
                thread_id: Some("00000000-0000-4000-8000-000000000001".into()),
                ..Default::default()
            },
            std::time::Duration::from_millis(50),
            1,
            257,
            false,
        );
        diagnostics.record_lineage_query(
            DiagnosticIds::default(),
            std::time::Duration::MAX,
            usize::MAX,
            usize::MAX,
            true,
        );
        diagnostics.record(DiagnosticEvent::Startup, DiagnosticIds::default());
        diagnostics.shutdown().await;
        let content = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let rows = content
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 3, "all sub-threshold calls must emit no event");
        assert_eq!(rows[0]["event"], "lineage_query_slow");
        assert_eq!(
            rows[0]["lineage_slow"],
            serde_json::json!({"elapsed_us":50000,"roots":1,"discovered":257,"truncated":false})
        );
        assert_eq!(
            rows[1]["lineage_slow"],
            serde_json::json!({"elapsed_us":u64::MAX,"roots":2,"discovered":514,"truncated":true})
        );
        for row in &rows[..2] {
            let fields = row.as_object().unwrap();
            assert_eq!(
                fields
                    .keys()
                    .map(String::as_str)
                    .collect::<std::collections::BTreeSet<_>>(),
                std::collections::BTreeSet::from(["at", "event", "ids", "dropped", "lineage_slow"])
            );
            assert!(
                row["lineage_slow"]
                    .as_object()
                    .unwrap()
                    .values()
                    .all(|value| value.is_number() || value.is_boolean())
            );
        }
        assert_eq!(
            rows[0]["ids"]["thread_id"],
            "00000000-0000-4000-8000-000000000001"
        );
        assert!(
            rows[2].get("lineage_slow").is_none(),
            "existing events must not gain null payload fields"
        );
        assert!(!diagnostics.has_failed());
        }).await.expect("lineage diagnostic watchdog");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod startup_stage_tests {
    use super::*;

    #[tokio::test]
    async fn recovery_timings_are_attributed_to_the_measured_stages() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        let mut timings = RecoveryTimings::default();
        timings.add(RecoveryStage::Capture, std::time::Duration::from_millis(17));
        timings.add(RecoveryStage::Capture, std::time::Duration::from_millis(6));
        timings.add(
            RecoveryStage::ToolRepair,
            std::time::Duration::from_millis(41),
        );
        timings.record(&diagnostics);
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let rows: Vec<serde_json::Value> = body
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        for (stage, elapsed_ms) in [
            ("interrupted_work_capture", 23),
            ("interrupted_work_tool_repair", 41),
        ] {
            let row = rows
                .iter()
                .find(|row| {
                    row["event"] == "startup_stage" && row["startup_stage"]["stage"] == stage
                })
                .unwrap_or_else(|| panic!("missing startup stage {stage}"));
            assert_eq!(row["startup_stage"]["elapsed_ms"], elapsed_ms);
        }
    }

    #[tokio::test]
    async fn startup_trace_records_migration_timing_without_ids() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        diagnostics.record_startup_stage(
            crate::shared::startup::StartupStage::DatabaseMigration,
            std::time::Duration::from_millis(123),
            Some(22),
        );
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let row: serde_json::Value = serde_json::from_str(body.lines().next().unwrap()).unwrap();
        assert_eq!(row["event"], "startup_stage");
        assert_eq!(row["startup_stage"]["stage"], "database_migration");
        assert_eq!(row["startup_stage"]["elapsed_ms"], 123);
        assert_eq!(row["startup_stage"]["migration_version"], 22);
        assert_eq!(
            row["startup_stage"]["app_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(row["ids"].as_object().unwrap().len(), 0);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod db_job_slow_tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn slow_plan_is_written_without_path_or_values() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("private-db-name");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE thread(id TEXT PRIMARY KEY, deleted_at TEXT)")
            .unwrap();
        let diagnostics = Diagnostics::start(root.path().join("logs"), Logging::default());
        let mut counters = crate::storage::statement_observation::Counters::default();
        counters.fingerprint = Some("thread.deleted_at_by_id");
        diagnostics.record_db_job_with_counters(
            "thread.wait",
            Duration::ZERO,
            Duration::from_secs(2),
            Some(counters),
            (Some("foreground"), Some("shell"), Some(&path)),
            None,
        );
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("logs/shellboy.log")).unwrap();
        let event: serde_json::Value = serde_json::from_str(body.lines().next().unwrap()).unwrap();
        assert_eq!(
            event["db_job_slow"]["statement_counters"]["plan"][0],
            "search"
        );
        assert_eq!(
            event["db_job_slow"]["statement_counters"]["fingerprint"],
            "thread.deleted_at_by_id"
        );
        assert!(!body.contains("private-db-name"));
        assert!(!body.contains("SELECT"));
    }

    #[tokio::test]
    async fn only_slow_jobs_emit_fixed_bounded_fields() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        diagnostics.record_db_job(
            "test.fast",
            Duration::from_millis(999),
            Duration::from_millis(999),
        );
        diagnostics.record_db_job(
            "gc.collect",
            Duration::from_secs(1),
            Duration::from_millis(5),
        );
        diagnostics.record_db_job("index.next_delay", Duration::ZERO, Duration::from_secs(2));
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let rows: Vec<serde_json::Value> = body
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["event"], "db_job_slow");
        assert_eq!(
            rows[0]["db_job_slow"],
            serde_json::json!({"kind":"gc.collect","queue_ms":1000,"run_ms":5})
        );
        assert_eq!(
            rows[1]["db_job_slow"],
            serde_json::json!({"kind":"index.next_delay","queue_ms":0,"run_ms":2000})
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod automatic_compaction_tests {
    use super::*;

    #[tokio::test]
    async fn compaction_outcome_log_has_only_closed_content_free_fact() {
        use crate::compaction::discard::{
            CompactionOutcomeFact, CompactionPhase, FailureOrigin, FailureReason, Outcome,
            RejectionReason,
        };
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        diagnostics.record_compaction_outcome(
            DiagnosticIds::default(),
            CompactionOutcomeFact {
                outcome: Outcome::Rejected {
                    reason: RejectionReason::RunStarted,
                },
                phase: CompactionPhase::ClosedSummary,
                elapsed_ms: 17,
            },
        );
        diagnostics.record_compaction_outcome(
            DiagnosticIds::default(),
            CompactionOutcomeFact {
                outcome: Outcome::Failed {
                    reason: FailureReason::ProviderError,
                    origin: FailureOrigin::ProviderResponse,
                    http_status: Some(429),
                    provider_status: None,
                    provider_status_source: None,
                    final_group_count: None,
                    final_source_nodes: None,
                },
                phase: CompactionPhase::ClosedSummary,
                elapsed_ms: 18,
            },
        );
        diagnostics.shutdown().await;
        let text = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let outcomes: Vec<_> = text
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["event"] == "compaction_outcome")
            .collect();
        let outcome = |kind| {
            outcomes
                .iter()
                .map(|row| &row["compaction_outcome"]["outcome"])
                .find(|outcome| outcome["kind"] == kind)
                .expect("intended compaction outcome")
        };
        assert_eq!(outcome("rejected")["reason"], "run_started");
        let failed = outcome("failed");
        assert_eq!(failed["reason"], "provider_error");
        assert_eq!(failed["origin"], "provider_response");
        assert_eq!(failed["http_status"], 429);
        assert!(failed.get("provider_code").is_none());
        assert!(failed.get("message").is_none());
    }
    #[tokio::test]
    async fn skip_and_rejection_diagnostics_have_only_fixed_bounded_counts() {
        crate::test_watchdog::watchdog("automatic compaction diagnostics", async {
            let root = tempfile::tempdir().unwrap();
            let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
            let ids = DiagnosticIds {
                thread_id: Some("synthetic-thread".into()),
                ..Default::default()
            };
            diagnostics.record(
                DiagnosticEvent::AutomaticCompactionBelowThreshold,
                ids.clone(),
            );
            diagnostics.record_automatic_compaction(
                DiagnosticEvent::AutomaticCompactionSkippedNoTarget,
                ids.clone(),
                0,
                0,
            );
            diagnostics.record_automatic_compaction(
                DiagnosticEvent::AutomaticCompactionRejectedInvalidState,
                ids.clone(),
                1,
                0,
            );
            diagnostics.record_automatic_compaction(
                DiagnosticEvent::AutomaticCompactionRejectedOther,
                ids,
                1,
                u32::MAX,
            );
            diagnostics.record(DiagnosticEvent::Startup, DiagnosticIds::default());
            diagnostics.shutdown().await;
            let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
            let rows = body
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), 5);
            assert_eq!(rows[0]["event"], "automatic_compaction_below_threshold");
            assert!(rows[0].get("automatic_compaction_counts").is_none());
            assert_eq!(rows[1]["event"], "automatic_compaction_skipped_no_target");
            assert_eq!(
                rows[2]["event"],
                "automatic_compaction_rejected_invalid_state"
            );
            assert_eq!(rows[3]["event"], "automatic_compaction_rejected_other");
            assert_eq!(
                rows[3]["automatic_compaction_counts"],
                serde_json::json!({"invalid_state_rejections":1,"other_rejections":u32::MAX})
            );
            assert!(rows[4].get("automatic_compaction_counts").is_none());
            assert!(!body.contains("synthetic private prompt"));
            assert!(!body.contains("synthetic provider response"));
            assert!(!diagnostics.has_failed());
        })
        .await
        .unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod shell_unknown_parameter_tests {
    use super::*;

    #[tokio::test]
    async fn records_only_the_bounded_parameter_name() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        diagnostics.record_shell_unknown_parameter(
            DiagnosticEvent::ShellUnknownArgumentsIgnored,
            DiagnosticIds::default(),
            "timeout",
        );
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let rows: Vec<serde_json::Value> = body
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows[0]["shell_unknown_parameter"], "timeout");
        assert!(rows.iter().all(|row| row.get("value").is_none()));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod rate_limit_tests {
    use super::*;
    #[tokio::test]
    async fn event_contains_only_allowlisted_rate_metadata() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = Diagnostics::start(root.path().into(), Logging::default());
        diagnostics.record_rate_limit(
            "fixture",
            crate::model::http::ResponseFacts {
                status: Some(429),
                retry_after_present: true,
                retry_after: Some(std::time::Duration::from_secs(2)),
                ..Default::default()
            },
        );
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let lines: Vec<_> = body.lines().collect();
        assert_eq!(lines.len(), 1);
        let event: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(event["event"], "model_rate_limited");
        assert_eq!(event["rate_limit"]["connection"], "fixture");
        assert_eq!(event["rate_limit"]["status"], 429);
        assert_eq!(event["rate_limit"]["retry_after_ms"], 2000);
        assert!(event["rate_limit"]["applied_wait_ms"].is_null());
        assert!(event.get("body").is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate as shellboy;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../tests/support/streamed_diagnostics.rs"]
mod streamed;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod streamed_emission_tests {
    use super::streamed;
    use serde_json::json;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn streamed_owner_emits_typed_observation_or_one_correlated_failure() {
        for malformed_final in [false, true] {
            let (rows, thread, turn, attempt) = streamed::streamed_fixture(
                malformed_final,
                |owner| owner.diagnostics.observe_emitted(),
                |emitted| emitted.try_iter().collect::<Vec<_>>(),
            )
            .await;
            assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE_"));
            let failures = rows
                .iter()
                .filter(|row| row["event"] == "model_failure")
                .collect::<Vec<_>>();
            let observations = rows
                .iter()
                .filter(|row| row["event"] == "model_stream_difference")
                .collect::<Vec<_>>();
            if malformed_final {
                assert!(observations.is_empty());
                assert_eq!(
                    failures.len(),
                    1,
                    "generic recovery must not duplicate the typed failure"
                );
                assert_eq!(failures[0]["ids"]["thread_id"], thread);
                assert_eq!(failures[0]["ids"]["turn_id"], turn);
                assert_eq!(
                    failures[0]["failure"],
                    json!({"reason":"protocol","attempt_id":attempt})
                );
            } else {
                assert!(
                    failures.is_empty(),
                    "valid final differences are not model failures"
                );
                assert_eq!(observations.len(), 3);
                assert_eq!(observations[0]["ids"]["thread_id"], thread);
                assert_eq!(observations[0]["ids"]["turn_id"], turn);
                assert!(observations[0].get("failure").is_none());
                assert_eq!(
                    observations[0]["stream_difference"],
                    json!({"reason":"stream_difference","attempt_id":attempt,"output_index":0,"field":"text"})
                );
                for (row, field) in observations[1..].iter().zip(["text", "reasoning_content"]) {
                    assert!(row.get("failure").is_none());
                    assert_eq!(
                        row["stream_difference"],
                        json!({"reason":"stream_delta_difference","attempt_id":attempt,"field":field})
                    );
                }
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod producer_payload_tests {
    use super::*;
    #[test]
    fn stream_differences_log_only_typed_fields_and_attempt_without_failure_classification() {
        use crate::model::{OutputMismatch, OutputMismatchField};
        let diagnostics = Diagnostics::disabled();
        let emitted = diagnostics.observe_emitted();
        for (index, field) in [
            OutputMismatchField::Text,
            OutputMismatchField::Arguments,
            OutputMismatchField::Metadata,
        ]
        .into_iter()
        .enumerate()
        {
            diagnostics.record_model_stream_difference(
                DiagnosticIds {
                    thread_id: Some("thread-1".into()),
                    run_id: Some("run-1".into()),
                    turn_id: Some("turn-1".into()),
                    ..Default::default()
                },
                &format!("attempt-\n{index}"),
                &OutputMismatch {
                    output_index: index as u64,
                    field,
                },
            );
        }
        let rows: Vec<_> = emitted.try_iter().collect();
        assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE_"));
        assert_eq!(rows.len(), 3);
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(row["event"], "model_stream_difference");
            assert!(row.get("failure").is_none());
            assert_eq!(row["ids"]["thread_id"], "thread-1");
            assert_eq!(row["ids"]["run_id"], "run-1");
            assert_eq!(row["ids"]["turn_id"], "turn-1");
            assert_eq!(
                row["stream_difference"],
                serde_json::json!({"reason":"stream_difference", "attempt_id":format!("attempt-{index}"),"output_index":index,"field":(["text","arguments","metadata"][index])})
            );
        }
    }

    #[test]
    fn unknown_model_categories_and_provider_text_never_become_diagnostic_values() {
        use crate::model::ModelError;
        let diagnostics = Diagnostics::disabled();
        let emitted = diagnostics.observe_emitted();
        for kind in ["transport", "provider", "PRIVATE_UNKNOWN_KIND"] {
            let mut error = ModelError::new(kind, "PRIVATE_MESSAGE".repeat(10000));
            error.provider_code = Some("PRIVATE_PROVIDER_CODE".into());
            diagnostics.record_model_failure(DiagnosticIds::default(), &"a".repeat(512), &error);
        }
        diagnostics.record(DiagnosticEvent::ModelFailure, DiagnosticIds::default());
        let rows: Vec<_> = emitted.try_iter().collect();
        assert!(!serde_json::to_string(&rows).unwrap().contains("PRIVATE_"));
        assert_eq!(rows.len(), 4);
        for (row, reason) in rows
            .iter()
            .take(3)
            .zip(["transport", "provider", "unknown"])
        {
            assert_eq!(
                row["failure"],
                serde_json::json!({"reason":reason,"attempt_id":"a".repeat(128)})
            );
        }
        assert_eq!(rows[3]["failure"], serde_json::json!({"reason":"recovery"}));
    }

    #[test]
    fn message_send_trace_links_milestones_without_logging_message_content() {
        let diagnostics = Diagnostics::disabled();
        let emitted = diagnostics.observe_emitted();
        for stage in [
            MessageSendStage::Queued,
            MessageSendStage::Processing,
            MessageSendStage::Saved,
        ] {
            diagnostics.record_message_send(
                DiagnosticIds {
                    thread_id: Some("thread-1".into()),
                    ..Default::default()
                },
                MessageSendTrace {
                    stage,
                    draft_id: "draft-1".into(),
                    revision: 42,
                    operation_id: "instance:operation-1".into(),
                    message_id: matches!(stage, MessageSendStage::Saved)
                        .then(|| "message-1".into()),
                },
            );
        }
        let records: Vec<_> = emitted.try_iter().collect();
        assert_eq!(records.len(), 3);
        for (record, stage) in records.iter().zip(["queued", "processing", "saved"]) {
            assert_eq!(record["event"], "message_send");
            assert_eq!(record["ids"]["thread_id"], "thread-1");
            assert_eq!(record["send"]["stage"], stage);
            assert_eq!(record["send"]["draft_id"], "draft-1");
            assert_eq!(record["send"]["revision"], 42);
            assert_eq!(record["send"]["operation_id"], "instance:operation-1");
            assert!(record.get("failure").is_none());
            assert!(record.get("body").is_none());
            assert!(record.get("text").is_none());
        }
        assert!(records[0]["send"].get("message_id").is_none());
        assert_eq!(records[2]["send"]["message_id"], "message-1");
    }

    #[test]
    fn rejected_send_trace_is_bounded_and_has_a_fixed_stage() {
        let diagnostics = Diagnostics::disabled();
        let emitted = diagnostics.observe_emitted();
        diagnostics.record_message_send(
            DiagnosticIds::default(),
            MessageSendTrace {
                stage: MessageSendStage::Failed,
                draft_id: format!("draft\n{}", "x".repeat(300)),
                revision: u64::MAX,
                operation_id: "instance:\noperation".into(),
                message_id: Some("message\t1".into()),
            },
        );
        let records: Vec<_> = emitted.try_iter().collect();
        let [record] = records.as_slice() else {
            panic!("expected one failed-send trace, got {}", records.len());
        };
        assert_eq!(record["send"]["stage"], "failed");
        assert_eq!(record["send"]["draft_id"].as_str().unwrap().len(), 128);
        assert_eq!(record["send"]["operation_id"], "instance:operation");
        assert_eq!(record["send"]["message_id"], "message1");
    }
}
