//! Independent operation admission and per-Thread drivers on one async runtime.
mod agent_handlers;
mod change_clock;
pub(crate) mod thread_execution;
pub(crate) use change_clock::{ChangeClock, Mark as ChangeMark};
mod compact;
mod config_ops;
mod context_command;
mod credential_ops;
mod foreground;
pub(crate) mod foreground_hold;
mod handler_stderr;
pub(crate) mod interruption;
mod layers;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) use layers::scoped_layers;
mod file_transfer;
mod live;
mod live_admission;
mod memory;
pub(crate) mod message_delivery;
pub(crate) mod named_requests;
mod notification;
pub(crate) mod outputs;
mod owner_shutdown;
pub(crate) mod pending_messages;
mod request_admission;
mod runtime;
mod schedule;
#[doc(hidden)]
pub use file_transfer::{FILE_READ_CHILD_ARG, run_file_read_child};
pub(crate) mod service_endpoint;
pub(crate) mod submission_retention;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod thread_settings_tests;
mod turn_interrupt;
pub(crate) mod usage_limit_retry;
pub use foreground::ForegroundRelease;

fn background_refusal(reason: &'static str) -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "Execution is not an active foreground shell",
    )
    .details(json!({"reason":reason}))
}
use foreground::ForegroundSlot;
use live::LiveRegistry;
use runtime::{RuntimeOperation, encode_result};
pub mod attachment_delivery;
mod attachment_input;
pub(crate) mod context;
pub mod db;
mod driver;
pub(crate) use driver::context_tail_minimum_budget;
/// Request assembly parts shared with `shellboy thread request` (#137).
pub(crate) mod request_parts {
    pub(crate) use super::attachment_input::{has_attachment_ref, strip_local};
    pub(crate) use super::driver::{
        CORE_PREAMBLE, ContextLine, context_item, last_saved_context, leading_items, same_context,
    };
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod compaction_test_fixture;
pub mod output;
pub(crate) mod receipt;
#[doc(hidden)]
pub use receipt::EpochPressureFixture;
pub use receipt::{OperationEpoch, mint_operation_id};
pub mod replay;
pub(crate) mod reply;
pub(crate) mod revisit;
pub(crate) mod state;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod test_support;
mod thread_size;
pub(crate) mod wait;

use crate::{
    app::{DataOwner, storage_error},
    ipc::Invocation,
    protocol::*,
    shell::{ShellHandle, ShellSupervisor},
    storage::StorageError,
};
use db::{MutationResult, Store};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tokio::sync::{Mutex, Notify, broadcast, mpsc};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Changed {
        thread_id: String,
        /// Committed transition fact for frontend attention; never a saved state.
        recovery: bool,
    },
    Notice {
        thread_id: String,
        foreground_release: Option<(String, ForegroundRelease)>,
        cancelled_calls: usize,
    },
    Error {
        thread_id: String,
        error: ApiError,
    },
}
#[derive(Clone)]
struct DriverSlot {
    id: String,
    run_id: String,
    stop: CancellationToken,
    nudge: Arc<Notify>,
    foreground: Arc<ForegroundSlot>,
    turn: Arc<Mutex<Option<turn_interrupt::TurnBinding>>>,
    driver_active: Arc<AtomicBool>,
    proactive_job: Arc<Mutex<driver::proactive::ThreadJob>>,
    proactive_join_done: Arc<Notify>,
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl Default for DriverSlot {
    fn default() -> Self {
        Self {
            id: String::new(),
            run_id: String::new(),
            stop: CancellationToken::new(),
            nudge: Arc::new(Notify::new()),
            foreground: Arc::new(ForegroundSlot::default()),
            turn: Arc::new(Mutex::new(None)),
            driver_active: Arc::new(AtomicBool::new(true)),
            proactive_job: Arc::default(),
            proactive_join_done: Arc::new(Notify::new()),
        }
    }
}
#[derive(Clone)]
struct LiveShell {
    run_id: Option<String>,
    handle: ShellHandle,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
struct AutomaticFault {
    stage: &'static str,
    kind: u8,
    reached: Arc<AtomicBool>,
    checkpoint_reached: Arc<AtomicBool>,
    release_checkpoint: Arc<tokio::sync::Notify>,
}

struct PreparedDraftSend {
    operation_id: String,
    args: ThreadCreateArgs,
    thread_id: Option<String>,
    content: crate::attachments::DraftContent,
    files: Vec<crate::attachments::PlannedAttachment>,
    options: db::DraftSendOptions,
}

enum DraftSendPreparation {
    Replay(Value),
    Ready(Box<PreparedDraftSend>),
}

struct IssuedOrigin {
    origin: Origin,
    owner: Option<agent_handlers::OriginOwner>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl From<Origin> for IssuedOrigin {
    fn from(origin: Origin) -> Self {
        Self {
            origin,
            owner: None,
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
struct EventsWaitAdmission {
    resume: Option<tokio::sync::oneshot::Receiver<()>>,
    args: EventsWaitArgs,
    admitted: tokio::sync::oneshot::Sender<()>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type HeaderBarrier = (
    String,
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
enum ScheduleRefresh {
    NextDeadline(chrono::DateTime<chrono::Utc>),
    NoDeadline,
    ScopedFailure { sqlite_primary_code: Option<i32> },
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type ScheduleRefreshSender = mpsc::UnboundedSender<ScheduleRefresh>;

pub struct Control {
    #[cfg(test)]
    pub(crate) header_barrier: std::sync::Mutex<Option<HeaderBarrier>>,
    #[cfg(all(test, unix))]
    file_read_probe: std::sync::Mutex<Option<file_transfer::ReaderProbe>>,
    #[cfg(test)]
    memory_samples: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    automatic_fault: std::sync::Mutex<Option<AutomaticFault>>,
    #[cfg(test)]
    received_reply_barrier: std::sync::Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    #[cfg(test)]
    events_wait_admission: std::sync::Mutex<Option<EventsWaitAdmission>>,
    #[cfg(test)]
    shell_reservation_committed: driver::ShellReservationCommitted,
    #[cfg(test)]
    excerpt_pin_committed: output::ExcerptPinCommitted,
    #[cfg(test)]
    schedule_stop_committed: schedule::StopCommitted,
    #[cfg(test)]
    observation_admitted: std::sync::Mutex<Option<(String, tokio::sync::oneshot::Sender<()>)>>,
    #[cfg(test)]
    interrupt_settlement_barrier: std::sync::Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
    pub store: Store,
    pub attachments: Arc<crate::attachments::AttachmentService>,
    pub index: Arc<crate::index::IndexService>,
    pub gc: Arc<crate::gc::GcService>,
    #[cfg(test)]
    schedule_refreshes: std::sync::Mutex<Option<ScheduleRefreshSender>>,
    maintenance: tokio::sync::OnceCell<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    index_workers: tokio::sync::OnceCell<Mutex<Option<crate::index::IndexWorkers>>>,
    shutdown_context: tokio::sync::OnceCell<Result<(), ApiError>>,
    owner_shutdown: std::sync::OnceLock<CancellationToken>,
    compactor: crate::compaction::Compactor,
    compact_tasks: Mutex<HashMap<String, compact::QueueTask>>,
    boundaries: Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>,
    shell: ShellSupervisor,
    agent_handlers: agent_handlers::AgentHandlers,
    replay: replay::ReplayCache,
    data_dir: PathBuf,
    endpoint: Arc<std::sync::RwLock<Option<crate::app::Endpoint>>>,
    live: Arc<LiveRegistry>,
    ipc_admission: Arc<crate::ipc::IpcAdmission>,
    launch: Arc<crate::app::launch::LaunchInputs>,
    origins: Mutex<HashMap<String, IssuedOrigin>>,
    events: broadcast::Sender<EngineEvent>,
    changed: Arc<Notify>,
    change_clock: Arc<change_clock::ChangeClock>,
    /// Wakes only `events.wait` calls that asked for text; everything else sleeps through deltas.
    stop: CancellationToken,
    diagnostics: crate::diagnostics::Diagnostics,
    storage_failure: OnceLock<Option<i32>>,
    storage_owner: std::sync::Weak<crate::app::OwnerLock>,
    admission: Arc<request_admission::RequestAdmission>,
    waits: wait::WaitRegistry,
    #[cfg(test)]
    summary_observers: compact::SummaryObservers,
    runtime_operations: Mutex<HashMap<String, RuntimeOperation>>,
    /// One `config.set` at a time; held until its file work has truly ended.
    config_write: Arc<Mutex<()>>,
    definition_id_key: crate::config_edit::DefinitionIdKey,
}
/// Trigger- and deadline-driven maintenance requester (storage design #171).
/// It runs only the kinds producers marked, and repeats a kind only after a
/// new mark or a data-derived deadline, never on a periodic timer.
async fn maintenance_loop(
    control: std::sync::Weak<Control>,
    gc: Arc<crate::gc::GcService>,
    signals: Arc<crate::maintenance::Signals>,
    stop: CancellationToken,
) {
    use crate::{diagnostics::DiagnosticEvent, maintenance::Work};
    let mut schedule_due = None;
    let mut usage_due = None;
    let mut refresh_usage_due = true;
    let mut refresh_schedule_due = false;
    let mut deadlines: HashMap<u32, tokio::time::Instant> = HashMap::new();
    let mut reply_cursor = None;
    let mut reply_active = false;
    let mut reply_rescan = false;
    let mut reply_requester = None;

    loop {
        if stop.is_cancelled() {
            return;
        }
        if refresh_usage_due || usage_due.is_some_and(|at| at <= chrono::Utc::now()) {
            let Some(owner) = control.upgrade() else {
                return;
            };
            refresh_usage_due = false;
            match usage_limit_retry::drive(&owner, chrono::Utc::now).await {
                Ok(usage_limit_retry::Step::Waiting(next)) => usage_due = next,
                Ok(usage_limit_retry::Step::Admitted(thread, _)) => {
                    owner.changed(&thread);
                    owner.kick_quiet(thread).await;
                    usage_due = Some(chrono::Utc::now());
                }
                Err(error) if error.is_operation_scoped() => {
                    usage_due = None;
                    owner.diagnostics.record_storage_error(
                        DiagnosticEvent::UsageRetryStorageFailed,
                        error.sqlite_primary_code(),
                    );
                }
                Err(error) => {
                    owner.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
            }
        }
        if refresh_schedule_due {
            let Some(owner) = control.upgrade() else {
                return;
            };
            let deadline = if owner
                .endpoint
                .read()
                .is_ok_and(|endpoint| endpoint.is_some())
            {
                schedule::next_deadline(&owner).await
            } else {
                Ok(None)
            };
            #[cfg(test)]
            let refresh = match &deadline {
                Ok(Some(next)) => ScheduleRefresh::NextDeadline(*next),
                Ok(None) => ScheduleRefresh::NoDeadline,
                Err(error) => ScheduleRefresh::ScopedFailure {
                    sqlite_primary_code: error.sqlite_primary_code(),
                },
            };
            match deadline {
                Ok(next) => schedule_due = next,
                Err(error) if error.is_operation_scoped() => {
                    schedule_due = None;
                    owner.diagnostics.record_storage_error(
                        DiagnosticEvent::ScheduleRefreshFailed,
                        error.sqlite_primary_code(),
                    );
                }
                Err(error) => {
                    owner.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
            }
            #[cfg(test)]
            if let Some(updates) = owner.schedule_refreshes.lock().unwrap().as_ref() {
                let _ = updates.send(refresh);
            }
            refresh_schedule_due = false;
        }
        if schedule_due.is_some_and(|at| at <= chrono::Utc::now()) {
            let Some(owner) = control.upgrade() else {
                return;
            };
            match schedule::dispatch(&owner).await {
                Ok(next) => schedule_due = next,
                Err(schedule::DispatchError::Reservation(error)) if error.is_operation_scoped() => {
                    schedule_due = None;
                    owner.diagnostics.record_storage_error(
                        DiagnosticEvent::ScheduleReservationFailed,
                        error.sqlite_primary_code(),
                    );
                }
                Err(schedule::DispatchError::Reservation(error)) => {
                    owner.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
                Err(schedule::DispatchError::Settlement(error)) => {
                    owner.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
            }
        }
        let now = tokio::time::Instant::now();
        let due: Vec<u32> = deadlines
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(k, _)| *k)
            .collect();
        for kind in due {
            deadlines.remove(&kind);
            if let Some(work) = Work::ALL.iter().find(|w| **w as u32 == kind) {
                signals.mark(*work);
            }
        }
        if stop.is_cancelled() {
            return;
        }
        let set = signals.take();
        if set.contains(Work::UsageLimitRetry) {
            refresh_usage_due = true;
        }
        if set.contains(Work::Schedule) {
            refresh_schedule_due = true;
        }
        if set.contains(Work::ReplyOutcomes) {
            if reply_active {
                reply_rescan = true;
            } else {
                reply_active = true;
            }
        }
        if !set.is_empty() || reply_active {
            let Some(strong) = control.upgrade() else {
                return;
            };
            if reply_active {
                let requester = reply_requester.get_or_insert_with(|| {
                    crate::storage::BackgroundRequester::new(strong.store.database.clone())
                });
                let after = reply_cursor.clone();
                let clock = strong.change_clock.clone();
                let wait_wakes = strong.waits.keyed.clone();
                match requester
                    .unit(std::num::NonZeroU32::new(128).unwrap(), move |db, _| {
                        let tx = db.transaction()?;
                        let mut batch =
                            reply::terminal_batch_tx(&tx, after, &chrono::Utc::now().to_rfc3339())?;
                        tx.commit()?;
                        clock.record_lifecycle_commit(
                            db,
                            batch.committed.iter().map(String::as_str),
                            batch.execution.iter(),
                            None,
                        );
                        wait_wakes.publish(std::mem::take(&mut batch.keys));
                        Ok(batch)
                    })
                    .await
                {
                    Ok(crate::storage::Background::Done(batch)) => {
                        debug_assert!(batch.examined <= 128);
                        reply_cursor = batch.cursor;
                        if reply_cursor.is_none() {
                            reply_active = reply_rescan;
                            reply_rescan = false;
                        }
                        for thread in batch.wakes {
                            strong.notify_thread_changed(&thread, false);
                            strong.kick_quiet(thread).await;
                        }
                    }
                    Ok(crate::storage::Background::Deferred) => {}
                    Err(error) if error.is_operation_scoped() => {
                        reply_active = false;
                        reply_rescan = false;
                        strong.diagnostics.record_storage_error(
                            DiagnosticEvent::ReplySweepStorageFailed,
                            error.sqlite_primary_code(),
                        );
                    }
                    Err(error) => {
                        strong.fail_storage(error.sqlite_primary_code()).await;
                        return;
                    }
                }
            }
            if set.contains(Work::Receipts) {
                match strong.store.collect_receipts().await {
                    Ok(pass) => {
                        if pass.deferred {
                            signals.mark(Work::Receipts);
                        } else if let Some(due) = pass.due_julian {
                            deadlines.insert(
                                Work::Receipts as u32,
                                tokio::time::Instant::now() + crate::maintenance::until_julian(due),
                            );
                        }
                    }
                    Err(error) if error.is_scopable_sqlite() => {
                        deadlines.remove(&(Work::Receipts as u32));
                        strong.diagnostics.record_storage_error(
                            DiagnosticEvent::ReceiptSweepStorageFailed,
                            error.sqlite_primary_code(),
                        );
                    }
                    Err(error) if error.is_storage_failure() => {
                        strong.fail_storage(error.sqlite_primary_code()).await;
                        return;
                    }
                    Err(_) => {}
                }
            }
            drop(strong);
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => return,
                result = gc.maintain(set, chrono::Utc::now()) => result,
            };
            let Some(owner) = control.upgrade() else {
                return;
            };
            let pass = match result {
                Ok(pass) => pass,
                Err(error) => {
                    owner.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
            };
            for code in pass.scoped_failures {
                owner
                    .diagnostics
                    .record_storage_error(DiagnosticEvent::ProactiveGcStorageFailed, code);
            }
            for thread in pass.report.reply_wake_threads {
                owner.notify_thread_changed(&thread, false);
                owner.kick_quiet(thread).await;
            }
            signals.restore(pass.report.deferred_kinds);
            for (work, due) in pass.deadline_updates {
                if let Some(due) = due {
                    deadlines.insert(
                        work as u32,
                        tokio::time::Instant::now() + crate::maintenance::until(due),
                    );
                } else {
                    deadlines.remove(&(work as u32));
                }
            }
            continue;
        }
        let timed_wake = schedule_due.into_iter().chain(usage_due).min().map(|at| {
            tokio::time::Instant::now()
                + crate::maintenance::until(at).min(std::time::Duration::from_secs(60))
        });
        let next = deadlines.values().copied().chain(timed_wake).min();
        tokio::select! {
            biased;
            _=stop.cancelled()=>return,
            _=signals.changed()=>{},
            _=async{match next{Some(at)=>tokio::time::sleep_until(at).await,None=>std::future::pending().await}}=>{},
        }
    }
}

impl Control {
    pub fn new(owner: &DataOwner, startup_cwd: PathBuf) -> Arc<Self> {
        let config = Arc::new(owner.loaded.config.clone());
        let (events, _) = broadcast::channel(256);
        let mut store = Store::new(
            owner.db.clone(),
            config.clone(),
            startup_cwd,
            owner.instance_id.clone(),
        );
        store.operation_epoch = owner.operation_epoch.clone();
        store.usage_diagnostics = Some(owner.diagnostics.clone());
        store.index.set_diagnostics(owner.diagnostics.clone());
        let index = store.index.clone();
        let owner_lifetime = CancellationToken::new();
        let compactor = crate::compaction::Compactor::with_clients(
            owner.db.clone(),
            config.clone(),
            store.clients.clone(),
            index.replacement_admission(),
        )
        .with_owner_instance(owner.instance_id.clone(), owner_lifetime.clone())
        .with_reply_clock(store.change_clock.clone());
        let attachments = Arc::new(crate::attachments::AttachmentService::new(
            owner.db.clone(),
            &config,
            owner.loaded.data_dir.clone(),
            owner.instance_id.clone(),
        ));
        let gc = Arc::new(crate::gc::GcService::new(
            owner.db.clone(),
            config.clone(),
            owner.loaded.data_dir.clone(),
            attachments.clone(),
        ));
        let waits = wait::WaitRegistry::new(store.database.wait_wakes());
        let change_clock = store.change_clock.clone();
        index.set_change_clock(change_clock.clone());
        gc.set_change_clock(change_clock.clone());
        let changed = Arc::new(Notify::new());
        Arc::new(Self {
            #[cfg(all(test, unix))]
            file_read_probe: std::sync::Mutex::new(None),
            #[cfg(test)]
            memory_samples: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            header_barrier: std::sync::Mutex::new(None),
            #[cfg(test)]
            automatic_fault: std::sync::Mutex::new(None),
            #[cfg(test)]
            received_reply_barrier: std::sync::Mutex::new(None),
            #[cfg(test)]
            events_wait_admission: std::sync::Mutex::new(None),
            #[cfg(test)]
            shell_reservation_committed: Default::default(),
            #[cfg(test)]
            excerpt_pin_committed: Default::default(),
            #[cfg(test)]
            schedule_stop_committed: Default::default(),
            #[cfg(test)]
            observation_admitted: std::sync::Mutex::new(None),
            #[cfg(test)]
            interrupt_settlement_barrier: std::sync::Mutex::new(None),
            store,
            attachments,
            gc,
            #[cfg(test)]
            schedule_refreshes: std::sync::Mutex::new(None),
            maintenance: tokio::sync::OnceCell::new(),
            index,
            index_workers: tokio::sync::OnceCell::new(),
            shutdown_context: tokio::sync::OnceCell::new(),
            owner_shutdown: std::sync::OnceLock::new(),
            compactor,
            boundaries: Mutex::new(HashMap::new()),
            compact_tasks: Mutex::new(HashMap::new()),
            shell: ShellSupervisor::with_ipc(&config, owner.ipc_admission.clone()),
            agent_handlers: agent_handlers::AgentHandlers::default(),
            replay: replay::ReplayCache::new(config.cache.history_bytes),
            data_dir: owner.loaded.data_dir.clone(),
            endpoint: owner.endpoint.clone(),
            live: Arc::new(LiveRegistry::default()),
            ipc_admission: owner.ipc_admission.clone(),
            launch: owner.launch.clone(),
            origins: Mutex::new(HashMap::new()),
            events,
            changed: changed.clone(),
            change_clock,
            stop: owner_lifetime,
            diagnostics: owner.diagnostics.clone(),
            storage_failure: OnceLock::new(),
            storage_owner: Arc::downgrade(&owner.width_cache_guard()),
            admission: request_admission::RequestAdmission::new(changed),
            waits,
            #[cfg(test)]
            summary_observers: compact::SummaryObservers::default(),
            runtime_operations: Mutex::new(HashMap::new()),
            config_write: Arc::new(Mutex::new(())),
            definition_id_key: crate::config_edit::DefinitionIdKey::new(),
        })
    }
    fn admit_request(
        self: &Arc<Self>,
        command: &Command,
    ) -> Result<request_admission::RequestGuard, ApiError> {
        self.admit(command.changes_context()).map_err(|error| {
            if matches!(command, Command::Status(_) | Command::StorageStatus(_)) {
                self.with_storage_failure_status(error)
            } else {
                error
            }
        })
    }
    fn admit(&self, changes_context: bool) -> Result<request_admission::RequestGuard, ApiError> {
        self.admission.admit(&self.stop, changes_context)
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn keep_maintenance_signals_for_test(&self) {
        assert!(self.maintenance.set(Mutex::new(None)).is_ok());
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn observe_events_wait_admission(
        &self,
        args: EventsWaitArgs,
    ) -> tokio::sync::oneshot::Receiver<()> {
        let (admitted, receiver) = tokio::sync::oneshot::channel();
        assert!(
            self.events_wait_admission
                .lock()
                .unwrap()
                .replace(EventsWaitAdmission {
                    args,
                    admitted,
                    resume: None,
                })
                .is_none()
        );
        receiver
    }

    /// The admission probe belongs to one request. A wait that ends before it
    /// registers (refusal, early page, caller or owner cancellation) closes the
    /// probe instead of leaving its observer waiting for an edge that is gone.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn close_events_wait_admission(&self, args: Option<&EventsWaitArgs>) {
        let Some(args) = args else { return };
        let mut registered = self.events_wait_admission.lock().unwrap();
        if registered.as_ref().is_some_and(|probe| &probe.args == args) {
            registered.take();
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn probed_events_wait(command: &Command) -> Option<EventsWaitArgs> {
        match command {
            Command::EventsWait(args) => Some(args.clone()),
            _ => None,
        }
    }

    pub async fn start(self: &Arc<Self>) -> Result<(), ApiError> {
        if self.stop.is_cancelled() {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Owner is shutting down",
            ));
        }
        self.index_workers
            .get_or_try_init(|| async { Ok::<_, ApiError>(Mutex::new(Some(self.index.start()?))) })
            .await?;
        self.maintenance
            .get_or_init(|| async {
                let gc = self.gc.clone();
                let attachments = self.attachments.clone();
                let stop = self.stop.clone();
                let control = Arc::downgrade(self);
                let signals = self.store.database.signals().clone();
                let database = self.store.database.clone();
                // Re-discover durable history jobs left by a prior owner before
                // maintenance starts; in-memory marks do not survive restart.
                signals.mark_all(&crate::maintenance::Work::DELETION);
                Mutex::new(Some(tokio::spawn(async move {
                    if let Err(error) = attachments.restart_cleanup().await
                        && error.is_storage_failure()
                    {
                        let Some(owner) = control.upgrade() else {
                            return;
                        };
                        if error.is_scopable_sqlite() {
                            // Temporary removal tolerates NotFound, and managed unlinks are
                            // preceded by a committed `deleting` marker.
                            owner.diagnostics.record_storage_error(
                                crate::diagnostics::DiagnosticEvent::AttachmentRestartCleanupFailed,
                                error.sqlite_primary_code(),
                            );
                        } else {
                            owner.fail_storage(error.sqlite_primary_code()).await;
                            return;
                        }
                    }
                    tokio::select! {
                        _ = maintenance_loop(control.clone(), gc, signals, stop) => {},
                        error = database.observe_cleanup_failure() => {
                            if let Some(control) = control.upgrade() {
                                control.fail_storage(error.sqlite_primary_code()).await;
                            }
                        },
                        _ = database.observe_slow_jobs() => {},
                    }
                })))
            })
            .await;
        Ok(())
    }
    /// Read-only accounting of retained conversion buffers and in-flight pins.
    pub fn replay_cache_stats(&self) -> replay::ReplayStats {
        self.replay.stats()
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn fixture_live_text<'a>(
        &'a self,
        thread: &'a str,
    ) -> change_clock::LiveTextGuard<'a> {
        // Reserve the synthetic attempt with the normal bounded live clock.
        self.change_clock.live_text_guard(thread, "fixture-attempt")
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn expire_saved_event_cursor_for_test(&self) {
        for i in 0..=change_clock::MAX_CHANGE_THREADS {
            self.change_clock.record(&format!("fixture-gap-{i}"));
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn receipt_ready_for_test(&self) -> &Notify {
        &self.changed
    }
    fn publish_event(&self, event: EngineEvent) {
        let _ = self.events.send(event);
    }
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }
    fn changed(&self, thread_id: &str) {
        self.change_clock.record_change(thread_id, false);
        self.notify_thread_changed(thread_id, false);
    }
    fn notify_committed_recovery(&self, thread_id: &str) {
        if self.store.config.recovery.auto_retry_usage_limit {
            self.store
                .database
                .signals()
                .mark(crate::maintenance::Work::UsageLimitRetry);
        }
        self.notify_thread_changed(thread_id, true);
    }
    fn notify_thread_changed(&self, thread_id: &str, recovery: bool) {
        self.publish_event(EngineEvent::Changed {
            thread_id: thread_id.into(),
            recovery,
        });
        self.changed.notify_waiters();
    }
    /// One unsaved model delta: memory only, no DB, never waits for a reader.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn stream_delta(
        &self,
        thread: &str,
        attempt: &str,
        text: &str,
        reasoning: bool,
        stream_char_offset: usize,
    ) {
        self.change_clock
            .record_text(thread, attempt, stream_char_offset as u64, text, reasoning);
    }

    /// This task never waits for a model or owned shell to finish. Individual
    /// requests may await DB/network-independent observations without occupying it.
    pub async fn serve(self: Arc<Self>, mut requests: mpsc::Receiver<Invocation>) {
        self.store
            .database
            .signals()
            .mark(crate::maintenance::Work::Schedule);
        while let Some(invocation) = requests.recv().await {
            let control = self.clone();
            tokio::spawn(async move {
                // Capture the admission field explicitly: disjoint closure capture
                // must not drop it with the transport/dispatcher iteration.
                let (wait_admission, admission) =
                    if matches!(invocation.request.command, Command::Wait(_)) {
                        (Some(invocation.admission), None)
                    } else {
                        (None, Some(invocation.admission))
                    };
                #[cfg(test)]
                let probed_wait = Self::probed_events_wait(&invocation.request.command);
                let _guard = match control.admit_request(&invocation.request.command) {
                    Ok(guard) => guard,
                    Err(error) => {
                        #[cfg(test)]
                        control.close_events_wait_admission(probed_wait.as_ref());
                        let _ = invocation
                            .reply
                            .send(Response::failure(invocation.request.operation_id, error));
                        return;
                    }
                };
                #[cfg(test)]
                let header_barrier = if let Command::ThreadGet(args) = &invocation.request.command
                    && args.display
                {
                    let mut barrier = control.header_barrier.lock().unwrap();
                    if barrier
                        .as_ref()
                        .is_some_and(|(thread, _, _)| args.thread_id.as_ref() == Some(thread))
                    {
                        barrier.take()
                    } else {
                        None
                    }
                } else {
                    None
                };
                let (reply, effects) = control
                    .evaluate_with_admission(
                        invocation.request,
                        invocation.disconnected,
                        wait_admission,
                    )
                    .await;
                #[cfg(test)]
                control.close_events_wait_admission(probed_wait.as_ref());
                #[cfg(test)]
                if let Some((_, arrived, release)) = header_barrier {
                    let _ = arrived.send(());
                    let _ = release.await;
                }
                let shutdown = effects
                    .as_ref()
                    .is_some_and(|effects| effects.owner_shutdown);
                if shutdown {
                    control.freeze_owner_admission();
                }
                let _ = invocation.reply.send(reply);
                if shutdown {
                    drop(_guard);
                    drop(admission);
                }
                // A self-stop receipt is handed to the transport before killing
                // its caller. The finite grace also handles disconnected clients.
                control.apply_effects(effects).await;
            });
        }
    }
    pub async fn request(self: &Arc<Self>, request: Request) -> Response<Value> {
        self.request_cancellable(request, CancellationToken::new())
            .await
    }
    /// Cancel a caller's observation (not its target or accepted mutations).
    /// The owned worker keeps admission and durable result finalization alive.
    pub async fn request_cancellable(
        self: &Arc<Self>,
        request: Request,
        disconnected: CancellationToken,
    ) -> Response<Value> {
        // Direct callers do not pass through the IPC envelope gate. Reject
        // before admission and before receipt-free response sizing can mask it.
        if let Err(mut error) = crate::protocol::validate_operation_id_length(&request.operation_id)
        {
            error.details.as_mut().expect("operation ID limit details")["request_may_have_been_applied"] =
                Value::Bool(false);
            return Response::failure(String::new(), error);
        }
        let control = self.clone();
        let operation = request.operation_id.clone();
        let usage_context = crate::usage_totals::read_context();
        tokio::spawn(
            crate::usage_totals::READ_CONTEXT.scope(usage_context, async move {
                #[cfg(test)]
                let probed_wait = Self::probed_events_wait(&request.command);
                let _guard = match control.admit_request(&request.command) {
                    Ok(guard) => guard,
                    Err(error) => {
                        #[cfg(test)]
                        control.close_events_wait_admission(probed_wait.as_ref());
                        return Response::failure(request.operation_id, error);
                    }
                };
                let (reply, effects) = control.evaluate(request, disconnected).await;
                #[cfg(test)]
                control.close_events_wait_admission(probed_wait.as_ref());
                if effects
                    .as_ref()
                    .is_some_and(|effects| effects.owner_shutdown)
                {
                    control.freeze_owner_admission();
                    drop(_guard);
                }
                control.apply_effects(effects).await;
                reply
            }),
        )
        .await
        .unwrap_or_else(|_| {
            Response::failure(
                operation,
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Operation worker failed; inspect its receipt before retrying",
                ),
            )
        })
    }
    pub async fn send_new_thread(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        text: String,
    ) -> Result<Value, ApiError> {
        let control = self.clone();
        tokio::spawn(async move {
            let _guard = control.admit(true)?;
            control
                .send_new_thread_inner(operation_id, args, text)
                .await
        })
        .await
        .map_err(|_| {
            ApiError::new(
                ErrorCode::InvalidState,
                "Send worker failed; inspect its operation receipt",
            )
        })?
    }
    async fn send_new_thread_inner(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        text: String,
    ) -> Result<Value, ApiError> {
        if self.stop.is_cancelled() {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Owner is shutting down",
            ));
        }
        match self.store.send_new_thread(operation_id, args, text).await {
            Ok(effects) => {
                let result = effects.result.clone();
                self.apply_effects(Some(effects)).await;
                Ok(result)
            }
            Err(error) => {
                if error.requires_storage_stop() {
                    self.fail_storage(error.sqlite_primary_code()).await;
                }
                Err(error)
            }
        }
    }
    pub async fn edit_request(
        self: &Arc<Self>,
        operation_id: String,
        thread: String,
        node: String,
        text: String,
        files: Vec<crate::attachments::AttachmentInput>,
    ) -> Result<Value, ApiError> {
        self.edit_request_with_settings(
            operation_id,
            thread,
            node,
            text,
            files,
            ThreadCreateArgs {
                agents: None,
                connection: None,
                model: None,
                effort: None,
                cwd: None,
                parent_thread_id: None,
            },
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn edit_request_with_settings(
        self: &Arc<Self>,
        operation_id: String,
        thread: String,
        node: String,
        text: String,
        files: Vec<crate::attachments::AttachmentInput>,
        args: ThreadCreateArgs,
    ) -> Result<Value, ApiError> {
        let content = crate::attachments::DraftContent::appended(text, files.len());
        self.edit_ordered_request(
            operation_id,
            thread,
            node,
            content,
            files.into_iter().map(Into::into).collect(),
            args,
            db::DraftSendOptions::default(),
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn edit_ordered_request(
        self: &Arc<Self>,
        operation_id: String,
        thread: String,
        node: String,
        content: crate::attachments::DraftContent,
        files: Vec<crate::attachments::DraftFile>,
        args: ThreadCreateArgs,
        options: db::DraftSendOptions,
    ) -> Result<Value, ApiError> {
        content.validate(files.len())?;

        let control = self.clone();
        let outcome=tokio::spawn(async move{
            let _guard=control.admit(true)?;
            let references:Vec<Value>=files.iter().map(crate::attachments::DraftFile::identity).collect();
            let mut intent=json!({"kind":"edit_request","thread_id":thread,"node_id":node,"text":content.text,"files":references,"args":args,"deliver":options.deliver,"selection_revision":options.expected_selection_revision,"expected_source_message":options.expected_source_message,"submission":options.submission});
            content.fingerprint_positions(&mut intent);
            let reservation=control.store.reserve_internal(operation_id.clone(),intent).await?;
            let admission = match reservation {
                db::RuntimeReservation::Saved(result) => return result,
                db::RuntimeReservation::Pending => return Err(ApiError::new(ErrorCode::InvalidState,"This edit was accepted but its result is uncertain; inspect its operation receipt")),
                db::RuntimeReservation::New(token) => { control.changed.notify_waiters(); token }
            };
            let outcome=async{
                if let Some(submission)=&options.submission {
                    control.store.prepare_draft_submission(&operation_id,Some(&thread),submission,Some(admission)).await?;
                }
                let check=thread.clone();
                let active=control.store.database.call(move|db|{use rusqlite::OptionalExtension;db.query_row("SELECT id FROM run WHERE thread_id=?1 AND state IN ('live','stopping')",[check],|r|r.get::<_,String>(0)).optional().map_err(Into::into)}).await.map_err(|error| storage_error(error).scope_storage_operation())?;
                if let Some(run)=active{return Err(ApiError::new(ErrorCode::InvalidState,"A Run is active; stop it or wait until it finishes before editing").details(json!({"run_id":run})));}
                let files=control.attachments.resolve_draft_files(Some(&thread),files).await?;
                let target=thread.clone();let inherited_cwd=control.store.database.call(move|db|{use rusqlite::OptionalExtension;Ok(db.query_row("SELECT cwd FROM thread WHERE id=?1 AND deleted_at IS NULL",[target],|r|r.get::<_,String>(0)).optional()?)}).await.map_err(|error| storage_error(error).scope_storage_operation())?.ok_or_else(||ApiError::new(ErrorCode::ThreadNotFound,"Edited Thread was not found or was deleted"))?;
                let base=PathBuf::from(inherited_cwd);let cwd=args.cwd.as_ref().map(PathBuf::from).map(|path|if path.is_absolute(){path}else{base.join(path)}).unwrap_or(base);
                let file_limit=control.store.config.limits.attachment_file_bytes;let request_limit=control.store.config.limits.attachment_request_bytes;
                let deadline=tokio::time::Instant::now()+std::time::Duration::from_millis(control.store.config.io.file_prepare_timeout_ms);
                let files=control.attachments.workers.execute(deadline,control.stop.child_token(),move||{
                    let mut planned=Vec::new();let mut total=0u64;
                    for file in files{let path=if file.path.is_absolute(){file.path}else{cwd.join(file.path)};if path.to_str().is_none(){return Err(ApiError::new(ErrorCode::InvalidArgument,"Attachment path must be Unicode"));}let file=crate::attachments::PlannedAttachment::observe_file(path,file.kind,file_limit,false)?;total=total.saturating_add(file.observed_bytes.unwrap_or(0));planned.push(file);}
                    if total>request_limit{return Err(ApiError::new(ErrorCode::InputLimit,"Edited draft protected attachments exceed the request limit"));}Ok(planned)
                }).await?;
                if control.stop.is_cancelled(){return Err(ApiError::new(ErrorCode::InvalidState,"Edit cancelled by shutdown; draft retained"));}
                let boundary=control.boundary(&thread).await;
                let _boundary=tokio::select!{biased;_=control.stop.cancelled()=>return Err(ApiError::new(ErrorCode::InvalidState,"Edit cancelled by shutdown")),guard=boundary.lock()=>guard};
                let effects=control.store.accept_ordered_edit(operation_id.clone(),thread,node,content,files,args,options).await?;
                let value=effects.result.clone();control.apply_effects(Some(effects)).await;Ok(value)
            }.await;
            if let Err(error) = control.store.finalize_internal(operation_id, outcome.clone()).await {
                if error.is_storage_failure() {
                    control.fail_storage(error.sqlite_primary_code()).await;
                }
                return Err(error);
            }
            outcome
        }).await.map_err(|_|ApiError::new(ErrorCode::InvalidState,"Edit worker failed; inspect its receipt"))?;
        if let Err(error) = &outcome
            && error.requires_storage_stop()
        {
            self.fail_storage(error.sqlite_primary_code()).await;
        }
        outcome
    }
    async fn recovery_rewind(
        self: &Arc<Self>,
        request: Request,
        origin: Option<Origin>,
        thread: String,
    ) -> Result<MutationResult, ApiError> {
        if let Some(saved) = self.store.replay(&request, &origin).await? {
            return Ok(saved);
        }
        let boundary = self.boundary(&thread).await;
        let _boundary = boundary.lock().await;
        let compact_tasks = self.compact_tasks.lock().await;
        if compact_tasks.contains_key(&thread) {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Thread has retained compaction ownership; recovery rewind was not applied",
            ));
        }
        let run = match &request.command {
            Command::ThreadRewind(args) => args.recovery_run_id.clone().unwrap(),
            _ => unreachable!(),
        };
        let thread_for_runs = thread.clone();
        let thread_runs = self
            .store
            .database
            .call(move |db| {
                let mut statement = db.prepare("SELECT id FROM run WHERE thread_id=?1")?;
                let rows = statement.query_map([thread_for_runs], |row| row.get::<_, String>(0))?;
                Ok(rows.collect::<rusqlite::Result<std::collections::HashSet<_>>>()?)
            })
            .await
            .map_err(storage_error)?;
        let Some(_owners) = self
            .live
            .recovery_rewind_owner_guard(&thread, &run, &thread_runs)
            .await
        else {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Thread has live or retained Run/shell ownership; recovery rewind was not applied",
            ));
        };
        let result = self.store.execute(request, origin).await;
        drop(_owners);
        drop(compact_tasks);
        drop(_boundary);
        result
    }

    async fn boundary(&self, thread: &str) -> Arc<Mutex<()>> {
        let mut boundaries = self.boundaries.lock().await;
        boundaries.retain(|_, value| value.strong_count() > 0);
        if let Some(boundary) = boundaries.get(thread).and_then(std::sync::Weak::upgrade) {
            return boundary;
        }
        let boundary = Arc::new(Mutex::new(()));
        boundaries.insert(thread.into(), Arc::downgrade(&boundary));
        boundary
    }
    pub async fn send_draft(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        thread_id: Option<String>,
        text: String,
        files: Vec<crate::attachments::AttachmentInput>,
    ) -> Result<Value, ApiError> {
        let content = crate::attachments::DraftContent::appended(text, files.len());
        self.send_ordered_draft(
            operation_id,
            args,
            thread_id,
            content,
            files.into_iter().map(Into::into).collect(),
            db::DraftSendOptions::default(),
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn send_ordered_draft(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        thread_id: Option<String>,
        content: crate::attachments::DraftContent,
        files: Vec<crate::attachments::DraftFile>,
        options: db::DraftSendOptions,
    ) -> Result<Value, ApiError> {
        content.validate(files.len())?;

        let control = self.clone();
        tokio::spawn(async move {
            let _guard = control.admit(true)?;
            control
                .send_draft_inner(operation_id, args, thread_id, content, files, options)
                .await
        })
        .await
        .map_err(|_| {
            ApiError::new(
                ErrorCode::InvalidState,
                "Send worker failed; inspect its operation receipt",
            )
        })?
    }
    #[allow(clippy::too_many_arguments)]
    async fn send_draft_inner(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        thread_id: Option<String>,
        content: crate::attachments::DraftContent,
        files: Vec<crate::attachments::DraftFile>,
        options: db::DraftSendOptions,
    ) -> Result<Value, ApiError> {
        let prepared = self
            .prepare_draft_send(operation_id, args, thread_id, content, files, options)
            .await?;
        self.accept_draft_send(prepared).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_draft_send(
        self: &Arc<Self>,
        operation_id: String,
        args: ThreadCreateArgs,
        thread_id: Option<String>,
        content: crate::attachments::DraftContent,
        files: Vec<crate::attachments::DraftFile>,
        mut options: db::DraftSendOptions,
    ) -> Result<DraftSendPreparation, ApiError> {
        if self.stop.is_cancelled() {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Owner is shutting down",
            ));
        }
        let fingerprint =
            db::draft_send_fingerprint(&args, thread_id.as_deref(), &content, &files, &options)?;
        if let Some(saved) = self
            .store
            .replay_draft_send(&operation_id, &fingerprint)
            .await?
        {
            return Ok(DraftSendPreparation::Replay(saved.result));
        }
        crate::protocol::validate_new_delivery(options.deliver)?;
        options.request_fingerprint = Some(fingerprint);
        self.start().await?;
        if let Some(submission) = &options.submission {
            self.store
                .prepare_draft_submission(&operation_id, thread_id.as_deref(), submission, None)
                .await?;
        }
        // After the replay check: a retried submit replays rather than re-resolving.
        let files = self
            .attachments
            .resolve_draft_files(thread_id.as_deref(), files)
            .await?;
        let files = if let Some(thread) = &thread_id {
            let (plan, basis) = self
                .attachments
                .plan_draft_add(thread, files, self.stop.child_token())
                .await?;
            if options.external_send.is_some() && options.expected_selection_revision.is_none() {
                options.registration_basis = Some(basis);
            } else {
                options
                    .expected_selection_revision
                    .get_or_insert(plan.selection_revision);
            }
            plan.files
        } else {
            let cwd = args
                .cwd
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(|| self.store.startup_cwd.clone());
            let cwd = if cwd.is_absolute() {
                cwd
            } else {
                self.store.startup_cwd.join(cwd)
            };
            let file_limit = self.store.config.limits.attachment_file_bytes;
            let request_limit = self.store.config.limits.attachment_request_bytes;
            let deadline = tokio::time::Instant::now()
                + std::time::Duration::from_millis(self.store.config.io.file_prepare_timeout_ms);
            self.attachments.workers.execute(deadline,self.stop.child_token(),move||{
                let mut planned=Vec::new();let mut total=0u64;
                for file in files {
                    let path=if file.path.is_absolute(){file.path}else{cwd.join(file.path)};
                    if path.to_str().is_none(){return Err(ApiError::new(ErrorCode::InvalidArgument,"Attachment path must be valid Unicode"));}
                    let file=crate::attachments::PlannedAttachment::observe_file(path,file.kind,file_limit,false)?;
                    total=total.saturating_add(file.observed_bytes.unwrap_or(0));
                    planned.push(file);
                }
                if total>request_limit{return Err(ApiError::new(ErrorCode::InputLimit,"Protected draft attachments exceed the request raw-byte limit; reduce or split them"));}
                Ok(planned)
            }).await?
        };
        Ok(DraftSendPreparation::Ready(Box::new(PreparedDraftSend {
            operation_id,
            args,
            thread_id,
            content,
            files,
            options,
        })))
    }

    async fn accept_draft_send(
        self: &Arc<Self>,
        prepared: DraftSendPreparation,
    ) -> Result<Value, ApiError> {
        let PreparedDraftSend {
            operation_id,
            args,
            thread_id,
            content,
            files,
            options,
        } = match prepared {
            DraftSendPreparation::Replay(saved) => return Ok(saved),
            DraftSendPreparation::Ready(prepared) => *prepared,
        };
        match self
            .store
            .send_draft_content(operation_id, args, thread_id, content, files, options)
            .await
        {
            Ok(effects) => {
                let result = effects.result.clone();
                self.apply_effects(Some(effects)).await;
                Ok(result)
            }
            Err(error) => {
                if error.requires_storage_stop() {
                    self.fail_storage(error.sqlite_primary_code()).await;
                }
                Err(error)
            }
        }
    }

    async fn submit_native_draft(
        self: &Arc<Self>,
        operation_id: String,
        args: crate::protocol::DraftSubmitArgs,
    ) -> Result<Value, ApiError> {
        let expected_selection_revision = args
            .expected_thread_revision
            .map(i64::try_from)
            .transpose()
            .map_err(|_| {
                ApiError::new(
                    ErrorCode::InvalidArgument,
                    "Selected revision is out of range",
                )
            })?;
        let draft = args.draft;
        crate::draft::validate_positions(&draft, self.store.config.limits.draft_bytes)?;
        let edit = draft.edit.clone();
        let (content, files) = crate::draft::submission_input(&draft)?;
        let submission = db::DraftSubmission {
            draft_id: db::DraftSubmission::id_for_operation(&operation_id),
            source_draft_id: draft.draft_id.clone(),
            revision: draft.revision,
            snapshot: serde_json::to_value(draft).map_err(|_| {
                ApiError::new(ErrorCode::InvalidArgument, "Draft cannot be encoded")
            })?,
        };
        let options = db::DraftSendOptions {
            external_send: args.external_send,
            deliver: args.deliver,
            submission: Some(submission),
            expected_selection_revision,
            expected_source_message: args.expected_source_message,
            request_fingerprint: None,
            registration_basis: None,
        };
        if let Some(edit) = edit {
            self.edit_ordered_request(
                operation_id,
                edit.thread_id,
                edit.node_id,
                content,
                files,
                args.create,
                options,
            )
            .await
        } else {
            self.send_draft_inner(
                operation_id,
                args.create,
                args.thread_id,
                content,
                files,
                options,
            )
            .await
        }
    }

    async fn issue_execution_origin(
        &self,
        thread_id: &str,
        run_id: &str,
        turn_id: &str,
        execution_id: &str,
    ) -> Origin {
        self.issue_owned_execution_origin(thread_id, run_id, turn_id, execution_id, None)
            .await
    }

    async fn issue_owned_execution_origin(
        &self,
        thread_id: &str,
        run_id: &str,
        turn_id: &str,
        execution_id: &str,
        owner: Option<agent_handlers::OriginOwner>,
    ) -> Origin {
        let origin = Origin {
            instance_id: self.store.instance_id.clone(),
            thread_id: thread_id.into(),
            run_id: run_id.into(),
            turn_id: turn_id.into(),
            execution_id: execution_id.into(),
            token: uuid::Uuid::new_v4().to_string(),
        };
        self.origins.lock().await.insert(
            origin.token.clone(),
            IssuedOrigin {
                origin: origin.clone(),
                owner,
            },
        );
        origin
    }

    async fn retire_execution_origin(&self, token: &str) {
        self.origins.lock().await.remove(token);
    }

    /// Each refusal names its own cause in the message and `details.reason` (#720).
    async fn validate_origin(
        &self,
        origin: &Option<Origin>,
        read_only: bool,
    ) -> Result<Option<Origin>, ApiError> {
        let Some(origin) = origin else {
            return Ok(None);
        };
        let refused = |reason: &str, message: &str| {
            ApiError::new(ErrorCode::InvalidArgument, message).details(json!({"reason":reason}))
        };
        if origin.instance_id != self.store.instance_id {
            return Err(refused(
                "other_instance",
                "Origin was issued by another owner instance",
            ));
        }
        let slot = {
            let issued = self.origins.lock().await;
            let Some(entry) = issued.get(&origin.token).filter(|entry| {
                entry
                    .owner
                    .as_ref()
                    .is_none_or(|owner| owner.is_current(self))
            }) else {
                return Err(refused(
                    "revoked",
                    "Origin was revoked: its shell or agent process has ended",
                ));
            };
            if entry.origin.thread_id != origin.thread_id {
                return Err(refused(
                    "other_thread",
                    "Origin was issued to another Thread",
                ));
            }
            if entry.origin != *origin {
                return Err(refused(
                    "mismatch",
                    "Origin does not match the execution it was issued to",
                ));
            }
            entry.owner.as_ref().map(agent_handlers::OriginOwner::slot)
        };
        let Some(slot) = slot else {
            return Ok(Some(origin.clone()));
        };
        // An agent process origin belongs to the Thread's slot and lives with
        // its process (#713, #720). During a Turn, calls act as the slot's live
        // claim in whatever Run of the Thread it belongs to; between Turns only
        // reads are admitted, with the launch tuple.
        if let Some([run, turn]) = self.agent_live_claim(&slot).await {
            let mut current = origin.clone();
            current.run_id = run;
            current.turn_id = turn;
            return Ok(Some(current));
        }
        if !read_only {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "No agent Turn is live for this process origin",
            )
            .hint("Only read commands are admitted between Turns; act during a Turn of this Thread")
            .details(json!({"reason":"between_turns"})));
        }
        Ok(Some(origin.clone()))
    }
    async fn evaluate(
        self: &Arc<Self>,
        request: Request,
        disconnected: CancellationToken,
    ) -> (Response<Value>, Option<MutationResult>) {
        Box::pin(self.evaluate_with_admission(request, disconnected, None)).await
    }

    async fn evaluate_with_admission(
        self: &Arc<Self>,
        request: Request,
        disconnected: CancellationToken,
        wait_admission: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> (Response<Value>, Option<MutationResult>) {
        let operation = request.operation_id.clone();
        let receipt_free = !request.command.requires_receipt();
        let read_only = request.command.is_read_only();
        let command_name = request.command.name();
        let mut registered = None;
        let result = async {
            request.validate()?;
            if let Command::OwnerShutdown(args) = &request.command {
                if self.owner_shutdown.get().is_none() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidState,
                        "shutdown is only available for serve owners",
                    ));
                }
                if args.instance_id != self.store.instance_id {
                    return Err(ApiError::new(
                        ErrorCode::ProtocolMismatch,
                        "Shutdown targets a different owner instance",
                    ));
                }
            }
            let origin = self
                .validate_origin(&request.origin, request.command.is_read_only())
                .await?;
            if !matches!(&request.command, Command::Status(a) if a.memory) {
                self.start().await?;
            }
            if self.stop.is_cancelled() {
                return Err(ApiError::new(
                    ErrorCode::InvalidState,
                    "Owner is shutting down",
                ));
            }
            let disconnected = if receipt_free
                && read_only
                && matches!(
                    request.command.route(),
                    CommandRoute::Database | CommandRoute::StatusProjection
                ) {
                use std::collections::hash_map::Entry;
                let cancel = disconnected.child_token();
                let (sender, receive) = tokio::sync::watch::channel(None);
                match self
                    .runtime_operations
                    .lock()
                    .await
                    .entry(operation.clone())
                {
                    Entry::Occupied(_) => {
                        return Err(ApiError::new(
                            ErrorCode::OperationConflict,
                            "Operation ID is already in use",
                        ));
                    }
                    Entry::Vacant(entry) => {
                        entry.insert(RuntimeOperation {
                            fingerprint: json!({"command":request.command,"caller":origin}),
                            deferred_shell_stop: None,
                            receive,
                            observation_cancel: runtime::ObservationCancel::Active(cancel.clone()),
                        });
                    }
                }
                registered = Some(sender);
                #[cfg(test)]
                {
                    let mut probe = self.observation_admitted.lock().unwrap();
                    if probe.as_ref().is_some_and(|(id, _)| id == &operation)
                        && let Some((_, admitted)) = probe.take()
                    {
                        let _ = admitted.send(());
                    }
                }
                cancel
            } else {
                disconnected
            };
            match request.command.route() {
                CommandRoute::Runtime => {
                    let result = if receipt_free {
                        self.runtime_observation(request, origin, disconnected)
                            .await
                    } else {
                        self.runtime_request(request, origin, disconnected, wait_admission)
                            .await
                    };
                    result.map(|result| MutationResult {
                        result,
                        ..MutationResult::default()
                    })
                }
                CommandRoute::Database | CommandRoute::StatusProjection => match &request.command {
                    Command::DraftImage(args) => {
                        if origin.is_some() {
                            return Err(ApiError::new(
                                ErrorCode::InvalidArgument,
                                "Draft image staging requires a native client",
                            ));
                        }
                        if !request.command.requires_receipt() {
                            return MutationResult::value(
                                self.attachments
                                    .draft_image(args.clone(), self.stop.clone())
                                    .await?,
                            );
                        }
                        let intent = serde_json::to_value(&request.command)
                            .expect("serializable draft image command");
                        let id = &request.operation_id;
                        match self.store.reserve_internal(id.clone(), intent).await? {
                            db::RuntimeReservation::Saved(outcome) => {
                                outcome.map(|result| MutationResult {
                                    result,
                                    ..Default::default()
                                })
                            }
                            db::RuntimeReservation::Pending => Err(ApiError::new(
                                ErrorCode::InvalidState,
                                "Image commit is pending; inspect its operation receipt",
                            )),
                            db::RuntimeReservation::New(_) => {
                                let result = self
                                    .attachments
                                    .draft_image(args.clone(), self.stop.clone())
                                    .await
                                    .and_then(MutationResult::value);
                                self.store
                                    .finalize_internal(
                                        id.clone(),
                                        result
                                            .as_ref()
                                            .map(|result| result.result.clone())
                                            .map_err(Clone::clone),
                                    )
                                    .await?;
                                result
                            }
                        }
                    }
                    Command::DraftSave(args) => {
                        let mut images = self.attachments.lock_draft_images().await;
                        if let Some(saved) = self.store.replay(&request, &origin).await? {
                            return Ok(saved);
                        }
                        let draft = args.draft.clone();
                        let result = self.store.execute(request, origin).await?;
                        images.hand_off(&draft);
                        self.store
                            .database
                            .signals()
                            .mark(crate::maintenance::Work::Managed);
                        Ok(result)
                    }
                    Command::DraftSubmit(args) => {
                        if origin.is_some() {
                            return Err(ApiError::new(
                                ErrorCode::InvalidArgument,
                                "Draft submission requires a native client",
                            ));
                        }
                        let mut images = self.attachments.lock_draft_images().await;
                        // Keep the compose preparation future out of shared request dispatch.
                        let result = Box::pin(self.submit_native_draft(
                            request.operation_id.clone(),
                            args.as_ref().clone(),
                        ))
                        .await?;
                        images.hand_off(&args.draft);
                        Ok(MutationResult {
                            result,
                            ..Default::default()
                        })
                    }
                    Command::AttachmentAdd(args) => {
                        if let Some(saved) = self.store.replay(&request, &origin).await? {
                            return Ok(saved);
                        }
                        let thread = args
                            .thread_id
                            .clone()
                            .or_else(|| origin.as_ref().map(|o| o.thread_id.clone()))
                            .ok_or_else(|| {
                                ApiError::new(
                                    ErrorCode::InvalidArgument,
                                    "Target Thread is required",
                                )
                            })?;
                        let plan = self
                            .attachments
                            .plan_explicit_add(
                                &thread,
                                args.paths
                                    .iter()
                                    .map(|path| crate::attachments::AttachmentInput {
                                        path: PathBuf::from(path),
                                        kind: args.kind,
                                    })
                                    .collect(),
                                self.stop.child_token(),
                            )
                            .await?;
                        self.store.execute_with_plan(request, origin, plan).await
                    }
                    Command::ThreadRewind(args) if args.recovery_run_id.is_some() => {
                        let thread = args.thread_id.clone().ok_or_else(|| {
                            ApiError::new(
                                ErrorCode::InvalidArgument,
                                "recovery rewind requires an explicit Thread ID",
                            )
                        })?;
                        self.recovery_rewind(request, origin, thread).await
                    }
                    Command::MessageGet(args) => {
                        self.message_with_hold(args.clone(), disconnected).await
                    }
                    Command::ShellList(_) => {
                        let mut result = self
                            .store
                            .execute_cancellable(request, origin, disconnected.clone())
                            .await?;
                        if let Some(items) = result.result["items"].as_array_mut() {
                            self.project_shell_waits(items.iter_mut(), disconnected)
                                .await?;
                        }
                        Ok(result)
                    }
                    Command::ConversationObserve(args) => {
                        self.store
                            .observe_conversation(
                                args.clone(),
                                &request.operation_id,
                                origin.is_some(),
                                disconnected,
                            )
                            .await
                    }
                    Command::HistoryWindow(args)
                        if args.include_observation || args.include_placement =>
                    {
                        self.store
                            .observe_history_window(
                                args.clone(),
                                &request.operation_id,
                                origin.is_some(),
                                disconnected,
                            )
                            .await
                    }
                    Command::HistoryExport(args) => {
                        let thread = args.thread_id.clone();
                        let mut result = self
                            .store
                            .execute_cancellable(request, origin, disconnected)
                            .await?;
                        result.result["change_position"] =
                            self.change_clock.thread_position(&thread).into();
                        Ok(result)
                    }
                    Command::Status(args)
                        if !args.memory
                            && origin.is_none()
                            && args.thread_id.is_none()
                            && args.run_id.is_none() =>
                    {
                        let mut effects = self
                            .store
                            .execute_cancellable(request, origin, disconnected.clone())
                            .await?;
                        effects.result["data_dir"] = json!(self.data_dir.to_string_lossy());
                        if let Some(source) = &self.store.config.source {
                            effects.result["config_path"] = json!(source.path.to_string_lossy());
                        }
                        effects.result["ipc_admission"] = json!(self.ipc_admission.snapshot());
                        if !self.launch.layers.is_empty() || !self.launch.docs.is_empty() {
                            effects.result["launch_inputs"] =
                                json!(crate::status::LaunchInputStatus {
                                    instruction_count: self.launch.layers.len(),
                                    docs_sources: self
                                        .launch
                                        .docs
                                        .iter()
                                        .cloned()
                                        .map(|row| crate::docs::registry::entry(row, true))
                                        .collect(),
                                });
                        }
                        if let Some(notices) = self.config_move_notices(disconnected).await {
                            for (field, notice) in notices {
                                if let Some(notice) = notice {
                                    effects.result[field] = json!(notice);
                                }
                            }
                        }
                        Ok(effects)
                    }
                    _ => {
                        self.store
                            .execute_cancellable(request, origin, disconnected)
                            .await
                    }
                },
            }
        }
        .await;
        if registered.is_some() {
            self.runtime_operations.lock().await.remove(&operation);
            self.changed.notify_waiters();
        }
        // Receipt-free results still obey the exact response-envelope bound,
        // including operation ID and recovery hints, before reaching transport.
        let result = if receipt_free {
            let result = result.map_err(|error: ApiError| {
                if read_only
                    && error.hint.is_none()
                    && matches!(error.code, ErrorCode::IoFailed | ErrorCode::InvalidState)
                {
                    let cost = if command_name == "history.search" {
                        " Repeating semantic search may incur another query embedding charge."
                    } else { "" };
                    error.hint(format!("This observation did not create an operation receipt. Check the reported cause, then repeat shellboy {} for fresh state.{cost}", command_name.replace('.', " ")))
                } else { error }
            });
            let projected = result
                .as_ref()
                .map(|effects| effects.result.clone())
                .map_err(Clone::clone);
            match receipt::encode(&operation, &projected) {
                Ok(_) => result,
                Err(error) => Err(error),
            }
        } else {
            result
        };
        match result {
            Ok(effects) => {
                let mut response = Response::success(operation, effects.result.clone());
                if crate::history::rpc::fit_response(command_name, &mut response).is_err() {
                    return (
                        Response::failure(
                            response.operation_id,
                            ApiError::new(
                                ErrorCode::InvalidState,
                                "History provenance response budget failed",
                            ),
                        ),
                        None,
                    );
                }
                (response, Some(effects))
            }
            Err(error) => {
                if error.requires_storage_stop() && !(read_only && error.is_scopable_sqlite()) {
                    self.fail_storage(error.sqlite_primary_code()).await;
                }
                (Response::failure(operation, error), None)
            }
        }
    }
    async fn apply_effects(self: &Arc<Self>, effects: Option<MutationResult>) {
        let Some(effects) = effects else {
            return;
        };
        if effects.owner_shutdown {
            if let Some(stop) = self.owner_shutdown.get() {
                stop.cancel();
            }
            return;
        }
        self.index.wake();
        for thread in effects.deleted_threads {
            self.live
                .cancel_join_proactive_job_for_deleted_thread(&thread)
                .await;
            self.retire_agent_thread(&thread).await;
        }
        if let Some((connection, thread, revision)) = effects.departed_agent_slot {
            self.retire_agent_connection_slot(&connection, &thread, revision)
                .await;
        }
        for thread in effects.changed_threads {
            self.notify_thread_changed(&thread, false);
        }
        for thread in effects.compact_threads {
            self.queue_compact(thread).await;
        }
        if !effects.stop_runs.is_empty() {
            self.reply_grace().await;
            for run_id in effects.stop_runs {
                self.stop_run(&run_id).await;
            }
        }
        for thread in effects.quiet_wake_threads {
            self.notify_thread_changed(&thread, false);
            self.kick_quiet(thread).await;
        }
    }

    async fn stop_run(self: &Arc<Self>, run_id: &str) {
        let run = run_id.to_owned();
        let thread = self
            .store
            .database
            .call(move |db| {
                Ok(
                    db.query_row("SELECT thread_id FROM run WHERE id=?1", [run], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .await;
        let thread = match thread {
            Ok(thread) => thread,
            Err(error) => {
                self.record_stop_settlement_failure(run_id, error).await;
                return;
            }
        };
        if let Some(task) = self.compact_tasks.lock().await.get(&thread) {
            task.token.cancel();
        }
        let active = self.live.cancel_run(&thread, run_id).await;
        if !active {
            if !driver::stop_without_driver(self, run_id).await {
                return;
            }
            self.store.database.signals().run_ended(run_id);
        }
        self.notify_thread_changed(&thread, false);
    }

    async fn record_stop_settlement_failure(&self, run_id: &str, error: StorageError) {
        let reason = match error {
            StorageError::Operation(error) if !error.is_storage_failure() => {
                RunStopSettlementFailure::Invariant
            }
            _ => RunStopSettlementFailure::Storage,
        };
        let run = run_id.to_owned();
        // The failing transaction has rolled back. A narrow write may still
        // succeed, but it must not annotate a Run that has already settled.
        match self.store.database.call(move |db| {
            let tx = db.transaction()?;
            let thread = tx.query_row(
                "UPDATE run SET stop_settlement_failure=?2 WHERE id=?1 AND state='stopping' RETURNING thread_id",
                rusqlite::params![run, reason.as_str()], |row| row.get::<_, String>(0),
            ).optional()?;
            tx.commit()?;
            Ok(thread)
        }).await {
            Ok(Some(thread)) => self.changed(&thread),
            Ok(None) => {},
            Err(error) => self.fail_storage(error.sqlite_primary_code()).await,
        }
    }

    fn with_storage_failure_status(&self, error: ApiError) -> ApiError {
        if let Some(Some(code)) = self.storage_failure.get() {
            error.details(json!({"sqlite_primary_code": code}))
        } else {
            error
        }
    }

    pub(crate) async fn fail_storage(&self, sqlite_primary_code: Option<i32>) {
        let sqlite_primary_code = match self.store.database.cleanup_failure() {
            Some(error) => error.sqlite_primary_code(),
            None => sqlite_primary_code,
        };
        if self.storage_failure.set(sqlite_primary_code).is_err() {
            return;
        }
        self.diagnostics
            .record_database_failure(sqlite_primary_code);
        self.begin_shutdown();
        self.index.cancel();
        if crate::storage::is_corruption(sqlite_primary_code)
            && let Some(owner) = self.storage_owner.upgrade()
            && let Err(error) = owner.persist_recovery_marker(true).await
        {
            eprintln!("Could not persist required storage verification: {error}");
        }
        // A read observer may disappear after recognizing the failure. Retain
        // shell-stop work independently; orderly shutdown later joins collectors
        // and index workers before closing the DB.
        let live = self.live.clone();
        let stop = tokio::spawn(async move {
            live.stop_shells().await;
        });
        let _ = stop.await;
    }
    pub async fn background(
        self: &Arc<Self>,
        thread_id: &str,
        target: Option<(&str, &str)>,
    ) -> Result<Value, ApiError> {
        let _admission = self.admit(true)?;
        let (run, delivery) = self
            .live
            .background_target(thread_id, target)
            .await
            .ok_or_else(|| background_refusal("not_foreground"))?;
        let execution = delivery.execution.clone();
        let thread = thread_id.to_owned();
        let clock = self.change_clock.clone();
        let saved = self
            .store
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                let requested = foreground_hold::release(&tx, &thread, &run, &execution)?;
                if requested == Some(true) {
                    foreground_hold::commit(tx, foreground_hold::Transition::Release)?;
                    clock.publish_background_release(db, &thread, &execution);
                } else {
                    tx.commit()?;
                }
                Ok(requested)
            })
            .await
            .map_err(storage_error)?;
        let requested = saved.ok_or_else(|| background_refusal("not_foreground"))?;
        if requested {
            delivery.signal();
        }
        Ok(json!(crate::protocol::ShellBackgroundResult {
            execution_id: delivery.execution,
            requested
        }))
    }

    fn kick_quiet(
        self: &Arc<Self>,
        thread_id: String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>> {
        let control = self.clone();
        Box::pin(async move {
            if control.stop.is_cancelled() {
                return;
            }
            let slot = match control
                .live
                .register_live_run_driver(&control.store.database, &thread_id, &control.stop)
                .await
            {
                Ok(Some(slot)) => slot,
                Ok(None) => return,
                Err(error) => {
                    control.fail_storage(error.sqlite_primary_code()).await;
                    return;
                }
            };
            tokio::spawn(async move {
                if let Err(error) =
                    driver::drive(control.clone(), thread_id.clone(), slot.clone()).await
                {
                    if error.is_storage_failure() {
                        control.fail_storage(error.sqlite_primary_code()).await;
                    }
                    control.publish_event(EngineEvent::Error {
                        thread_id: thread_id.clone(),
                        error,
                    });
                }
                control.retire_driver(thread_id, slot).await;
            });
        })
    }
    async fn retire_driver(self: &Arc<Self>, thread_id: String, slot: DriverSlot) {
        self.live
            .remove_driver_if_current(&thread_id, &slot.id)
            .await;
        // A stop may have found this slot after drive already chose its exit.
        // Retire first: later stop handlers then own the absent-driver path.
        if driver::stop_without_driver(self, &slot.run_id).await {
            self.notify_thread_changed(&thread_id, false);
        }
        // A finished Run can release receipts (submitted-draft copies and its
        // operation receipts) and the raw output of its shells to retention.
        // This is also the next natural trigger after a failed receipt pass.
        let signals = self.store.database.signals();
        signals.mark_all(&[
            crate::maintenance::Work::Drafts,
            crate::maintenance::Work::Receipts,
            crate::maintenance::Work::Raw,
        ]);
        signals.run_ended(&slot.run_id);
        // An accepted send/retry can race the previous driver's final
        // observation and map removal. Recheck after releasing its slot.
        if !self.stop.is_cancelled() {
            let thread = thread_id.clone();
            let pending=self.store.database.call(move|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM turn t JOIN run r ON r.id=t.run_id WHERE t.thread_id=?1 AND r.state='live' AND (t.state IN ('preparing','running','waiting') OR (t.state='recovery_wait' AND t.interrupt_requested_at IS NOT NULL)))",[thread],|row|row.get::<_,bool>(0))?)).await;
            match pending {
                Ok(true) => self.kick_quiet(thread_id).await,
                Err(error) => self.fail_storage(error.sqlite_primary_code()).await,
                _ => {}
            }
        }
    }

    /// Close admission immediately while the adapter preserves its drafts and
    /// drains already accepted work. This method never waits for a lock or I/O.
    pub fn begin_shutdown(&self) {
        self.shell.close_start_admission();
        self.admission.close();
        self.stop.cancel();
        self.live.try_stop_shells();
        self.changed.notify_waiters();
    }
    /// Capture before cancellation releases waits or terminalizes owned Runs.
    /// A failed snapshot must still cancel/drain; shutdown propagates this result.
    pub async fn prepare_shutdown(&self) -> Result<(), ApiError> {
        self.freeze_owner_admission();
        let result = self
            .shutdown_context
            .get_or_init(|| async {
                // Unlike waits and long reads, these admitted workers can still
                // create Runs or sources after file preparation. Let them reach
                // their saved outcome before taking the pre-cancellation view.
                self.admission.wait_context_zero().await;
                let preserve_usage_waits = self.store.config.recovery.auto_retry_usage_limit;
                self.store
                    .database
                    .call(move |db| {
                        let tx = db.transaction()?;
                        interruption::capture_interrupted_context(
                            &tx,
                            &chrono::Utc::now().to_rfc3339(),
                            "app_shutdown",
                            "shutdown",
                            preserve_usage_waits,
                        )?;
                        schedule::prepare_owner_shutdown(&tx)?;
                        tx.commit()?;
                        Ok(())
                    })
                    .await
                    .map_err(storage_error)
            })
            .await
            .clone();
        if let Err(error) = &result
            && error.is_storage_failure()
        {
            self.fail_storage(error.sqlite_primary_code()).await;
        }
        self.begin_shutdown();
        result
    }
    /// Owner lifecycle handle for final native cleanup before forced exit.
    pub fn shell_shutdown_handle(&self) -> crate::shell::ShellSupervisor {
        self.shell.clone()
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn close_tool_start_admission(&self) {
        self.shell.close_start_admission();
    }
    async fn work_is_drained(&self) -> bool {
        // End each guard's scope before acquiring the next ownership map.
        let live_empty = self.live.is_empty().await;
        let operations_empty = self.runtime_operations.lock().await.is_empty();
        let compactions_empty = self.compact_tasks.lock().await.is_empty();
        live_empty && operations_empty && compactions_empty && self.admission.is_idle()
    }

    pub async fn shutdown(self: &Arc<Self>) -> Result<(), ApiError> {
        let context_result = self.prepare_shutdown().await;
        if let Some(worker) = self.maintenance.get()
            && let Some(worker) = worker.lock().await.take()
        {
            let _ = worker.await;
        }

        if let Some(workers) = self.index_workers.get()
            && let Some(workers) = workers.lock().await.take()
        {
            workers.shutdown().await;
        }
        let agent_cleanup = self.agent_handlers.shutdown(self).await;
        self.live.stop_shells().await;
        self.live.cancel_join_proactive_jobs().await;
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.work_is_drained().await {
                break;
            }
            notified.await;
        }
        self.attachments.clear_draft_images().await;
        // An admitted startup may have published workers while shutdown first
        // inspected its OnceCell. Drain any such late publication as well.
        if let Some(worker) = self.maintenance.get()
            && let Some(worker) = worker.lock().await.take()
        {
            let _ = worker.await;
        }
        if let Some(workers) = self.index_workers.get()
            && let Some(workers) = workers.lock().await.take()
        {
            workers.shutdown().await;
        }
        tokio::try_join!(
            self.attachments.wait_idle(),
            self.store.instructions.wait_idle(),
            self.gc.wait_idle(),
            self.index.wait_idle()
        )?;
        let capture_threads = self
            .store
            .database
            .call(|db| Ok(interruption::staged_capture_threads(db)?))
            .await
            .map_err(storage_error)?;
        for thread in capture_threads {
            let boundary = self.boundary(&thread).await;
            let _guard = boundary.lock().await;
            let target = thread.clone();
            self.store
                .database
                .call(move |db| {
                    let tx = db.transaction()?;
                    interruption::consume_staged_captures(
                        &tx,
                        &target,
                        &chrono::Utc::now().to_rfc3339(),
                    )?;
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(storage_error)?;
        }
        // Owner releases the lock only after this and DbWorker::shutdown.
        let preserve_usage_waits = self.store.config.recovery.auto_retry_usage_limit;
        let clock = self.change_clock.clone();
        self.store
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                state::finish_drained_shutdown(&tx, preserve_usage_waits)?;
                tx.commit()?;
                clock.invalidate_coverage();
                Ok(())
            })
            .await
            .map_err(storage_error)?;
        context_result.and(agent_cleanup)?;
        if self.storage_failure.get().is_some() {
            return Err(self.with_storage_failure_status(ApiError::new(
                ErrorCode::SaveFailed,
                "A persistence failure stopped execution; shutdown completed with unsaved source data",
            )));
        }
        Ok(())
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod recovery_stop_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod failure_tests {
    use super::*;
    use rusqlite::params;
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn replaying_scoped_edit_preflight_failure_keeps_owner_running() {
        let root = tempfile::tempdir().unwrap();
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        let operation = owner.operation_epoch.mint();
        async fn edit(control: &Arc<Control>, id: String) -> Result<Value, ApiError> {
            control
                .edit_request(
                    id,
                    "target".into(),
                    "source".into(),
                    "edit".into(),
                    Vec::new(),
                )
                .await
        }
        let busy = rusqlite::ffi::SQLITE_BUSY;
        owner
            .db
            .inject_sqlite_error_once("control::Control::edit_ordered_request", busy);
        let first = edit(&control, operation.clone()).await.unwrap_err();
        assert_eq!(first.code, ErrorCode::SaveFailed);
        assert_eq!(first.sqlite_primary_code(), Some(busy));
        control.shutdown().await.unwrap();
        drop(control);
        owner.shutdown().await.unwrap();

        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        let replay = edit(&control, operation).await.unwrap_err();
        assert_eq!(replay.code, first.code);
        assert_eq!(replay.message, first.message);
        let fresh = edit(&control, owner.operation_epoch.mint())
            .await
            .unwrap_err();
        assert_eq!(fresh.code, ErrorCode::ThreadNotFound);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn sqlite_full_registering_a_live_run_driver_stops_the_owner() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let owner = DataOwner::start(None, Some(data.clone()), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| {
            db.execute_batch(concat!(
                "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');",
                "INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','now');",
                "INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','running','now');",
            ))?;
            Ok(())
        }).await.unwrap();
        let full = rusqlite::ffi::SQLITE_FULL;
        owner.db.inject_sqlite_error_once(
            "control::live::LiveRegistry::register_live_run_driver",
            full,
        );
        // The Turn is committed live; without a driver nothing would settle it.
        control.kick_quiet("t".into()).await;
        assert_eq!(control.storage_failure.get(), Some(&Some(full)));
        assert_eq!(
            control.shutdown().await.unwrap_err().code,
            ErrorCode::SaveFailed
        );
        owner.shutdown().await.unwrap();

        let owner = DataOwner::start(None, Some(data), root.path().into())
            .await
            .unwrap();
        let states = owner
            .db
            .call(|db| {
                Ok(db.query_row(
                    "SELECT t.state,r.state FROM turn t JOIN run r ON r.id=t.run_id WHERE t.id='u'",
                    [],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(states, ("stopped".into(), "stopped".into()));
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn failed_receipt_collection_runs_again_when_the_next_run_ends() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let emitted = owner.diagnostics.observe_emitted();
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| {
            db.execute_batch(concat!(
                "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');",
                "INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','now');",
                "INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,created_at) VALUES('old:expired','old','null','hash','completed','2000-01-01');",
            ))?;
            Ok(())
        }).await.unwrap();
        let expired = || {
            owner.db.call(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM operation_receipt WHERE operation_id='old:expired')",
                    [],
                    |row| row.get::<_, bool>(0),
                )?)
            })
        };
        let full = rusqlite::ffi::SQLITE_FULL;
        owner
            .db
            .inject_sqlite_error_once("control::db::Store::collect_receipts", full);
        // Startup marks every kind once, so the first receipt pass hits the fault.
        control.start().await.unwrap();
        let failure = crate::test_watchdog::watchdog(
            "scoped receipt collection failure",
            tokio::task::spawn_blocking(move || {
                emitted
                    .iter()
                    .find(|record| record["event"] == "receipt_sweep_storage_failed")
            }),
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        assert_eq!(failure["sqlite_primary_code"], full);
        assert!(control.storage_failure.get().is_none());
        assert!(expired().await.unwrap());

        let slot = control
            .live
            .register_live_run_driver(&control.store.database, "t", &control.stop)
            .await
            .unwrap()
            .unwrap();
        owner
            .db
            .call(|db| {
                db.execute("UPDATE run SET state='stopped' WHERE id='r'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        control.retire_driver("t".into(), slot).await;
        crate::test_watchdog::watchdog("receipts collected after the Run ended", async {
            while expired().await.unwrap() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn sqlite_full_schedule_refresh_and_foreground_rpc_are_scoped() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let data = root.path().join("data");
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        *owner.endpoint.write().unwrap() = Some(crate::app::Endpoint {
            protocol_version: crate::protocol::PROTOCOL_VERSION,
            owner_version: None,
            instance_id: owner.instance_id.clone(),
            transport: "unix".into(),
            address: "unused".into(),
        });
        let due = chrono::Utc::now().timestamp() + 86_400;
        let cwd = root.path().to_string_lossy().into_owned();
        owner.db.call(move |db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t',?1,'','p','m','now')", [&cwd])?;
            db.execute("INSERT INTO schedule(id,thread_id,once_at,next_at,enabled,cwd,command) VALUES('s','t',?1,?1,1,?2,'true')", params![due,cwd])?;
            Ok(())
        }).await.unwrap();
        let (updates, mut refreshes) = mpsc::unbounded_channel();
        *control.schedule_refreshes.lock().unwrap() = Some(updates);
        let full = rusqlite::ffi::SQLITE_FULL;
        owner
            .db
            .inject_sqlite_error_once("control::schedule::next_deadline", full);
        control.start().await.unwrap();
        let first = crate::test_watchdog::watchdog("failed schedule refresh", refreshes.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            first,
            ScheduleRefresh::ScopedFailure {
                sqlite_primary_code: Some(full),
            }
        );

        let create = || {
            Request::new(
                owner.operation_epoch.mint(),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            )
        };
        // The admitted foreground mutation identifies itself as external.
        owner.db.inject_sqlite_error_once("external", full);
        let failure = control.request(create()).await.error.unwrap();
        assert_eq!(failure.code, ErrorCode::SaveFailed);
        assert_eq!(failure.sqlite_primary_code(), Some(full));
        let succeeded = control.request(create()).await;
        assert!(succeeded.ok, "{:?}", succeeded.error);

        for (job, code) in [
            ("control::db::Store::replay", rusqlite::ffi::SQLITE_BUSY),
            (
                "attachments::AttachmentService::plan_registration",
                rusqlite::ffi::SQLITE_LOCKED,
            ),
        ] {
            owner.db.inject_sqlite_error_once(job, code);
            let reply = control
                .request(Request::new(
                    owner.operation_epoch.mint(),
                    Command::AttachmentAdd(crate::protocol::AttachmentAddArgs {
                        thread_id: Some("t".into()),
                        paths: vec!["not-read".into()],
                        kind: crate::protocol::AttachmentKind::File,
                    }),
                ))
                .await;
            assert_eq!(
                reply.error.unwrap().sqlite_primary_code(),
                Some(code),
                "{job}"
            );
        }

        // Same producer signal as the normal schedule owner, after a new trigger.
        owner.db.signals().mark(crate::maintenance::Work::Schedule);
        let next =
            crate::test_watchdog::watchdog("schedule refreshed on next mark", refreshes.recv())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(
            next,
            ScheduleRefresh::NextDeadline(chrono::DateTime::from_timestamp(due, 0).unwrap())
        );
        owner
            .db
            .inject_sqlite_error_once("shell_start_intent", full);
        owner
            .db
            .call(|db| {
                db.execute("UPDATE schedule SET once_at=1,next_at=1 WHERE id='s'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        schedule::dispatch(&control).await.unwrap();
        let occurrence = owner
            .db
            .call(|db| {
                Ok(db.query_row(
                    "SELECT count(*),state FROM shell_execution WHERE detached_thread_id='t'",
                    [],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(occurrence, (1, "failed".into()));
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        let log = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
        assert!(
            log.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|entry| entry["event"] == "schedule_refresh_failed"
                    && entry["sqlite_primary_code"] == full)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn shutdown_closes_admission_but_finishes_file_preparation_before_capture() {
        for save_failure in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
            let owner = DataOwner::start(
                Some(config),
                Some(root.path().join("data")),
                root.path().into(),
            )
            .await
            .unwrap();
            let control = Control::new(&owner, root.path().into());
            if save_failure {
                owner.db.call(|db| {db.execute_batch("CREATE TRIGGER reject_send BEFORE INSERT ON thread BEGIN SELECT RAISE(ABORT,'fixture mutation save failure'); END;")?;Ok(())}).await.unwrap();
            }
            // Occupy every real finite file worker, with an acknowledged barrier
            // rather than a scheduling delay. The normal send must wait here.
            let mut occupied = Vec::new();
            let mut releases = Vec::new();
            for _ in 0..control.attachments.workers.available() {
                let workers = control.attachments.workers.clone();
                let (started, ready) = tokio::sync::oneshot::channel();
                let (release, held) = std::sync::mpsc::channel();
                occupied.push(tokio::spawn(async move {
                    let deadline = crate::test_watchdog::deadline::Deadline::new(
                        "fixture holds the file worker",
                    );
                    workers
                        .execute(deadline.at().into(), CancellationToken::new(), move || {
                            started.send(()).unwrap();
                            held.recv().unwrap();
                            Ok(())
                        })
                        .await
                }));
                ready.await.unwrap();
                releases.push(release);
            }
            let sending = control.clone();
            let send = tokio::spawn(async move {
                sending
                    .send_draft(
                        format!("{}:barrier-send", sending.store.operation_epoch.current()),
                        ThreadCreateArgs {
                            agents: None,
                            connection: None,
                            model: None,
                            effort: None,
                            cwd: None,
                            parent_thread_id: None,
                        },
                        None,
                        "accepted before close".into(),
                        vec![],
                    )
                    .await
            });
            crate::test_watchdog::watchdog(
                "shutdown closes admission but finishes file preparation before capture",
                async {
                    while control.admission.context_count() != 1 {
                        tokio::task::yield_now().await;
                    }
                },
            )
            .await
            .unwrap();
            let preparing = control.clone();
            let prepare = tokio::spawn(async move { preparing.prepare_shutdown().await });
            crate::test_watchdog::watchdog(
                "shutdown closes admission but finishes file preparation before capture",
                async {
                    while !control.admission.closed_for_test() {
                        tokio::task::yield_now().await;
                    }
                },
            )
            .await
            .unwrap();
            assert!(!control.stop.is_cancelled());
            assert!(!prepare.is_finished());
            let rejected = control
                .request(Request::new(
                    format!("{}:late", control.store.operation_epoch.current()),
                    Command::ThreadCreate(ThreadCreateArgs {
                        agents: None,
                        connection: None,
                        model: None,
                        effort: None,
                        cwd: None,
                        parent_thread_id: None,
                    }),
                ))
                .await;
            assert_eq!(rejected.error.unwrap().code, ErrorCode::InvalidState);
            owner
                .db
                .call(|db| {
                    assert_eq!(
                        db.query_row(
                            "SELECT COUNT(*) FROM node WHERE kind='interruption_context'",
                            [],
                            |r| r.get::<_, i64>(0)
                        )?,
                        0
                    );
                    Ok(())
                })
                .await
                .unwrap();
            for release in releases {
                release.send(()).unwrap();
            }
            for task in occupied {
                task.await.unwrap().unwrap();
            }
            let sent = send.await.unwrap();
            prepare.await.unwrap().unwrap();
            if !save_failure {
                owner.db.call(|db| {
                    assert!(db.query_row("SELECT EXISTS(SELECT 1 FROM event WHERE kind='context_changed' AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header')",[],|r|r.get::<_,bool>(0))?);
                    assert_eq!(db.query_row("SELECT count(*) FROM node WHERE kind='interruption_context'",[],|r|r.get::<_,i64>(0))?,0,
                        "pre-cancel capture is durable staging only; no selected history changes before the Run drains");
                    Ok(())
                }).await.unwrap();
            }
            let shutdown = crate::test_watchdog::watchdog(
                "shutdown closes admission but finishes file preparation before capture",
                control.shutdown(),
            )
            .await
            .unwrap();
            if save_failure {
                assert_eq!(sent.unwrap_err().code, ErrorCode::SaveFailed);
                assert_eq!(shutdown.unwrap_err().code, ErrorCode::SaveFailed);
            } else {
                let accepted = sent.unwrap();
                shutdown.unwrap();
                let thread = accepted["thread_id"].as_str().unwrap().to_owned();
                owner.db.call(move |db| {
                    let snapshot:String=db.query_row("SELECT payload_ref_json FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.change.reason')='app_shutdown'",[&thread],|r|r.get(0))?;
                    assert!(snapshot.contains("app_shutdown"));
                    let snapshot:serde_json::Value=serde_json::from_str(&snapshot).unwrap();
                    let snapshot_node=snapshot["snapshot_node_id"].as_str().unwrap();
                    assert_eq!(db.query_row("SELECT kind FROM node WHERE id=?1",[snapshot_node],|r|r.get::<_,String>(0))?,"interruption_context");
                    assert_eq!(db.query_row("SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.kind') LIKE 'interruption_capture_%'",[&thread],|r|r.get::<_,i64>(0))?,0,
                        "the exact original public event is published and its staged rows are consumed");
                    assert_eq!(db.query_row("SELECT COUNT(*) FROM receipt WHERE target_thread_id=?1",[thread],|r|r.get::<_,i64>(0))?,1);
                    assert_eq!(db.query_row("SELECT COUNT(*) FROM run WHERE state IN ('live','stopping')",[],|r|r.get::<_,i64>(0))?,0);
                    Ok(())
                }).await.unwrap();
            }
            assert_eq!(control.admission.context_count(), 0);
            assert_eq!(control.admission.active_count(), 0);
            owner.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn startup_consumes_the_same_durable_capture_after_shutdown_adoption_fails() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let data = root.path().join("data");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        let accepted = control
            .send_draft(
                format!(
                    "{}:capture-recovery",
                    control.store.operation_epoch.current()
                ),
                ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    model: None,
                    effort: None,
                    cwd: None,
                    parent_thread_id: None,
                },
                None,
                "durable pre-cancel source".into(),
                vec![],
            )
            .await
            .unwrap();
        let thread = accepted["thread_id"].as_str().unwrap().to_owned();
        control.prepare_shutdown().await.unwrap();
        let (capture_id,final_event_id,snapshot_node):(String,String,String)=owner.db.call({
            let thread=thread.clone();
            move |db| db.query_row(
                "SELECT json_extract(payload_ref_json,'$.capture_id'),json_extract(payload_ref_json,'$.final_event_id'),json_extract(payload_ref_json,'$.final_payload.snapshot_node_id') FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header'",
                [thread],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
            ).map_err(Into::into)
        }).await.unwrap();
        owner.db.call(|db| {
            db.execute_batch("CREATE TRIGGER reject_capture_adoption BEFORE INSERT ON node WHEN NEW.kind='interruption_context' BEGIN SELECT RAISE(ABORT,'fixture interruption adoption failure'); END;")?;
            Ok(())
        }).await.unwrap();
        assert!(
            control.shutdown().await.is_err(),
            "failed adoption must leave the committed capture retryable"
        );
        owner.db.call({
            let thread=thread.clone();
            let capture_id=capture_id.clone();
            let snapshot_node=snapshot_node.clone();
            move |db| {
                assert!(db.query_row("SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.capture_id')=?2",params![thread,capture_id],|row|row.get::<_,i64>(0))?>1);
                assert_eq!(db.query_row("SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header'",[&thread],|row|row.get::<_,i64>(0))?,1);
                assert_eq!(db.query_row("SELECT count(*) FROM node WHERE id=?1",[snapshot_node],|row|row.get::<_,i64>(0))?,0);
                db.execute_batch("DROP TRIGGER reject_capture_adoption")?;
                Ok(())
            }
        }).await.unwrap();
        drop(control);
        owner.shutdown().await.unwrap();

        let recovered = DataOwner::start(Some(config), Some(data), root.path().into())
            .await
            .unwrap();
        recovered.db.call({
            let thread=thread.clone();
            let capture_id=capture_id.clone();
            let final_event_id=final_event_id.clone();
            let snapshot_node=snapshot_node.clone();
            move |db| {
                assert_eq!(db.query_row("SELECT count(*) FROM event WHERE target_thread_id=?1 AND id=?2 AND kind='context_changed'",params![thread,final_event_id],|row|row.get::<_,i64>(0))?,1);
                assert_eq!(db.query_row("SELECT count(*) FROM node WHERE id=?1 AND kind='interruption_context'",[snapshot_node],|row|row.get::<_,i64>(0))?,1);
                assert_eq!(db.query_row("SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.capture_id')=?2",params![thread,capture_id],|row|row.get::<_,i64>(0))?,0);
                Ok(())
            }
        }).await.unwrap();
        recovered.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn forced_shutdown_can_interrupt_pre_capture_admission_drain() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let guard = control.admit(true).unwrap();
        let preparing = control.clone();
        let prepare = tokio::spawn(async move { preparing.prepare_shutdown().await });
        crate::test_watchdog::watchdog(
            "forced shutdown can interrupt pre capture admission drain",
            async {
                while !control.admission.closed_for_test() {
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
        assert!(!prepare.is_finished());
        // The UI's Force branch drops the graceful pipeline. Cancellation must
        // release the OnceCell initializer, without waiting for this guard.
        prepare.abort();
        assert!(prepare.await.unwrap_err().is_cancelled());
        control.begin_shutdown();
        assert!(control.stop.is_cancelled());
        assert_eq!(control.admission.context_count(), 1);
        drop(guard);
        crate::test_watchdog::watchdog(
            "forced shutdown can interrupt pre capture admission drain",
            control.shutdown(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(control.admission.active_count(), 0);
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn authenticated_model_catalog_uses_origin_thread_unless_connection_overrides_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    assert_eq!(stream.read(&mut byte).await.unwrap(), 1);
                    head.push(byte[0]);
                }
                requests.push(String::from_utf8(head).unwrap());
                let body = r#"{"data":[{"id":"selected-model"}]}"#;
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            requests
        });
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, format!("default_connection=\"first\"\ndefault_model=\"unchanged\"\n[connections.first]\nbase_url=\"http://{address}/first/v1\"\n[connections.second]\nbase_url=\"http://{address}/second/v1\"\n")).unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let req = |command| {
            Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                command,
            )
        };
        let created = control
            .request(req(Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: Some("second".into()),
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            })))
            .await;
        let origin = Origin {
            instance_id: control.store.instance_id.clone(),
            thread_id: created.result.unwrap()["thread_id"]
                .as_str()
                .unwrap()
                .into(),
            run_id: "issued-run".into(),
            turn_id: "issued-turn".into(),
            execution_id: "issued-shell".into(),
            token: uuid::Uuid::new_v4().to_string(),
        };
        control
            .origins
            .lock()
            .await
            .insert(origin.token.clone(), origin.clone().into());
        for (connection, expected) in [(None, "second"), (Some("first".to_owned()), "first")] {
            let mut request = req(Command::ModelList(ModelListArgs {
                connection,
                thread_id: None,
            }));
            request.origin = Some(origin.clone());
            let response = control.request(request).await;
            assert!(response.ok, "{:?}", response.error);
            assert_eq!(response.result.unwrap()["connection"], expected);
        }
        let requests = crate::test_watchdog::watchdog(
            "authenticated model catalog uses origin thread unless connection overrides it",
            server,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(requests[0].starts_with("GET /second/v1/models HTTP/1.1"));
        assert!(requests[1].starts_with("GET /first/v1/models HTTP/1.1"));
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_failure_observer_still_stops_a_shell_after_the_map_unlocks() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let args: ShellToolArgs =
            serde_json::from_value(json!({"command":"cat","stdin_open":true})).unwrap();
        let mut shell = control
            .shell
            .spawn(
                "failure-observer-shell".into(),
                root.path().into(),
                args,
                BTreeMap::new(),
            )
            .await
            .unwrap();
        control.live.test_shells().lock().await.insert(
            "failure-observer-shell".into(),
            LiveShell {
                run_id: Some("fixture-run-without-driver".into()),
                handle: shell.handle.clone(),
            },
        );
        // Model a recovery-wait background shell: no driver remains to stop it.
        // Hold the map so begin_shutdown's synchronous try_lock cannot stop it.
        let held = control.live.test_shells().lock().await;
        let failure_control = control.clone();
        let failure = tokio::spawn(async move {
            failure_control.fail_storage(None).await;
        });
        crate::test_watchdog::watchdog(
            "cancelled failure observer still stops a shell after the map unlocks",
            async {
                while control.storage_failure.get().is_none() {
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
        failure.abort();
        let _ = failure.await;
        drop(held);
        let completion = crate::test_watchdog::watchdog(
            "cancelled failure observer still stops a shell after the map unlocks",
            async {
                loop {
                    if let Some(done) = shell.completion.borrow().clone() {
                        break done;
                    }
                    shell.completion.changed().await.unwrap();
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(completion.state, ShellState::Stopped);
        control.live.test_shells().lock().await.clear();
        assert_eq!(
            control.shutdown().await.unwrap_err().code,
            ErrorCode::SaveFailed
        );
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn sender_model_requires_owner_issued_origin_and_label_never_authenticates() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| { db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('target','/','/a','fixture','synthetic','0'),('sender','/','/a','fixture','synthetic','0'); INSERT INTO run(id,thread_id,state,created_at)VALUES('target-run','target','live','0'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('target-turn','target','target-run','recovery_wait','0');")?; Ok(()) }).await.unwrap();
        let origin = control
            .issue_execution_origin("sender", "sender-run", "sender-turn", "sender-shell")
            .await;
        let mut wrong_scope = origin.clone();
        wrong_scope.execution_id = "other-execution".into();
        assert_eq!(
            control
                .validate_origin(&Some(wrong_scope), true)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        let command = Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: false,
            thread_id: Some("target".into()),
            text: "synthetic sender".into(),
            deliver: Deliver::Next,
            sender_label: Some("human owner".into()),
        });
        let mut forged = Request::new(
            format!("{}:forged", owner.operation_epoch.current()),
            command.clone(),
        );
        let mut bad = origin.clone();
        bad.token = "not-issued".into();
        forged.origin = Some(bad);
        let denied = control.request(forged).await;
        assert!(!denied.ok);
        assert!(
            !serde_json::to_string(&denied)
                .unwrap()
                .contains("not-issued")
        );
        let mut valid = Request::new(
            format!("{}:valid", owner.operation_epoch.current()),
            command,
        );
        valid.origin = Some(origin.clone());
        let accepted = control.request(valid).await;
        assert!(accepted.ok, "{:?}", accepted.error);
        let accepted = accepted.result.unwrap();
        assert_eq!(accepted["delivery_status"], "held");
        let detail = control
            .request(Request::new(
                "sender-observe",
                Command::MessageGet(MessageTarget {
                    source_thread_id: None,
                    message_id: accepted["message_id"].as_str().unwrap().into(),
                }),
            ))
            .await;
        control.retire_execution_origin(&origin.token).await;
        assert_eq!(
            control
                .validate_origin(&Some(origin.clone()), true)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidArgument
        );
        let detail = detail.result.unwrap();
        assert_eq!(detail["sender"]["kind"], "model");
        assert_eq!(detail["sender"]["thread_id"], "sender");
        assert_eq!(detail["sender"]["label"], "human owner");
        assert!(!detail.to_string().contains(&origin.token));
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod ipc_admission_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod model_fixture;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod shell_lifecycle_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod response_owner_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod progress_tests;

impl Control {
    pub(crate) fn diagnostics(&self) -> &crate::diagnostics::Diagnostics {
        &self.diagnostics
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod message_provenance_tests;
