//! Owner-local handler children and the connection-check part of the pull lane.
use super::notification::Setting;
use super::*;
use crate::{
    model::http::{AgentGeneration, ClientSnapshot},
    shell::{ShellCompletion, ShellExecution, ShellHandle, SpawnRefusal},
};
use driver::delegated::{Terminal, TurnCall, TurnLane};
use shellboy_protocol::agent::{
    CheckFinishArgs, CheckReport, CheckStage, HandlerKey, LaunchFailure, ProcessIssueArgs,
    ProcessRetireArgs,
};
use std::collections::VecDeque;
use tokio::sync::watch;

// One handler child per (connection, Thread): its exit ends only that Thread's
// Turn. A connection check runs on the connection's own check slot, which never
// claims a Turn.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Slot {
    connection: String,
    thread: Option<String>,
}

impl Slot {
    pub(super) fn connection(&self) -> &str {
        &self.connection
    }

    pub(super) fn turn(connection: &str, thread: &str) -> Self {
        Self {
            connection: connection.into(),
            thread: Some(thread.into()),
        }
    }

    fn check(connection: &str) -> Self {
        Self {
            connection: connection.into(),
            thread: None,
        }
    }
}

#[derive(Default)]
struct Entries {
    slots: HashMap<Slot, Handler>,
    capabilities: HashMap<String, Slot>,
}

impl Entries {
    fn install(&mut self, handler: Handler) {
        let slot = handler.slot.clone();
        assert!(!self.slots.contains_key(&slot));
        assert!(!self.capabilities.contains_key(&handler.token));
        self.capabilities
            .insert(handler.token.clone(), slot.clone());
        self.slots.insert(slot, handler);
    }

    fn remove(&mut self, slot: &Slot) -> Option<Handler> {
        let handler = self.slots.remove(slot)?;
        self.capabilities.remove(&handler.token);
        Some(handler)
    }

    fn get_mut(&mut self, slot: &Slot) -> Option<&mut Handler> {
        self.slots.get_mut(slot)
    }
}

impl std::ops::Deref for Entries {
    type Target = HashMap<Slot, Handler>;

    fn deref(&self) -> &Self::Target {
        &self.slots
    }
}

#[derive(Default)]
pub(super) struct AgentHandlers {
    entries: Mutex<Entries>,
    // A retired handler leaves `entries` at once; only the next use of its
    // slot waits for its cleanup, outside the entries lock.
    retiring: Arc<Mutex<HashMap<Slot, Retirement>>>,
    checks: Mutex<HashMap<String, Check>>,
    #[cfg(test)]
    pull_cut: Mutex<Option<PullCut>>,
    #[cfg(test)]
    departure_cut: Mutex<Option<DepartureCut>>,
    #[cfg(test)]
    pub(super) replacement_input_fault: Mutex<Option<String>>,
    #[cfg(test)]
    finish_cut: Mutex<Option<FinishCut>>,
    #[cfg(test)]
    publication_cut: Mutex<Option<FinishCut>>,
    #[cfg(test)]
    first_grant_cut: Mutex<Option<FinishCut>>,
    #[cfg(test)]
    check_waiting: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl AgentHandlers {
    pub(super) async fn fixture_publication_cut(
        &self,
        thread: &str,
        at: FinishCutAt,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        Self::fixture_cut(&self.publication_cut, thread, at).await
    }

    pub(super) async fn fixture_finish_cut(
        &self,
        thread: &str,
        at: FinishCutAt,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        Self::fixture_cut(&self.finish_cut, thread, at).await
    }

    async fn fixture_cut(
        cut: &Mutex<Option<FinishCut>>,
        thread: &str,
        at: FinishCutAt,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (reached, observe) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        assert!(
            cut.lock()
                .await
                .replace(FinishCut {
                    thread: thread.into(),
                    at,
                    reached,
                    resume,
                })
                .is_none()
        );
        (observe, release)
    }

    pub(super) async fn fixture_exit(&self, slot: &Slot) {
        let completion = {
            let entries = self.entries.lock().await;
            let opener = &entries[slot];
            opener.handle.stop();
            opener.completion.clone()
        };
        assert!(confirm_cleanup(completion).await);
    }

    pub(super) async fn fixture_handler(&self, slot: &Slot) -> Option<HandlerKey> {
        self.entries
            .lock()
            .await
            .slots
            .get(slot)
            .map(|entry| HandlerKey {
                connection: slot.connection().to_owned(),
                token: entry.token.clone(),
            })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FinishCutAt {
    Sampled,
    Settled,
    Published,
    BeforeInstructions,
    AfterInstructions,
    HeldPreparationStorage,
    Swept,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
struct FinishCut {
    thread: String,
    at: FinishCutAt,
    reached: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
struct PullCut {
    operation: String,
    #[allow(
        clippy::disallowed_types,
        reason = "Transmits or checks the reservation deadline on the controlled Tokio clock"
    )]
    reserved: Option<tokio::sync::oneshot::Sender<tokio::time::Instant>>,
    #[allow(
        clippy::disallowed_types,
        reason = "Transmits or checks the reservation deadline on the controlled Tokio clock"
    )]
    resume: Option<tokio::sync::oneshot::Receiver<tokio::time::Instant>>,
    repeated: Option<tokio::sync::oneshot::Sender<()>>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
struct DepartureCut {
    arrived: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
    applied: tokio::sync::oneshot::Sender<()>,
}

#[derive(Clone)]
pub(super) struct AgentTurnSettings {
    pub(super) cwd: std::path::PathBuf,
    pub(super) model: String,
    pub(super) effort: Option<String>,
}

pub(super) struct AgentInputDecision {
    pub open_turn: Option<String>,
    pub view: Option<AgentTurnView>,
    pub cleanup_confirmed: bool,
    pub background: bool,
    pub ended_work: Vec<EndedAgentWork>,
}

pub(super) fn open_agent_decision_turn(
    db: &rusqlite::Connection,
    run: &str,
) -> Result<Option<String>, crate::storage::StorageError> {
    Ok(db
        .query_row(
            "SELECT id FROM turn WHERE run_id=?1 AND state IN ('preparing','running','waiting')",
            [run],
            |r| r.get(0),
        )
        .optional()?)
}

#[derive(Clone)]
pub(super) struct AgentTurnView {
    pub(super) slot: Slot,
    pub(super) token: String,
    pub(super) session_id: Option<String>,
    pub(super) wake_turn: Option<String>,
    pub(super) settings: AgentTurnSettings,
}

pub(super) struct PublishedAgentTurn {
    pub(super) completion: watch::Receiver<Option<ShellCompletion>>,
    pub(super) stderr: super::handler_stderr::TailReceiver,
}

#[derive(Clone)]
struct Retirement {
    completion: watch::Receiver<Option<ShellCompletion>>,
    untold: Option<Setting>,
}

pub(super) struct EndedAgentWork {
    slot: Slot,
    retirement: Retirement,
}

impl EndedAgentWork {
    pub(super) fn setting(&self) -> Setting {
        self.retirement
            .untold
            .expect("only untold work is carried forward")
    }
}

struct Handler {
    slot: Slot,
    generation: AgentGeneration,
    token: String,
    handle: ShellHandle,
    completion: watch::Receiver<Option<ShellCompletion>>,
    // The handler's stderr tail, published after its exit (#733).
    stderr: super::handler_stderr::TailReceiver,
    profile_revision: Option<i64>,
    settings: Option<AgentTurnSettings>,
    session_id: Option<String>,
    invalidated: bool,
    connection_departed: bool,
    turns: Vec<TurnLane>,
    retired: RetiredTurns,
    processes: HashMap<String, AgentProcess>,
    // The agent's last report of background work that can start a cycle of
    // its own (#713). While true, the Thread's live Run stays live.
    background: bool,
    background_revision: u64,
    // The Turn opened by `agent.turn.start`; its grant carries `trigger: agent`.
    wake_turn: Option<String>,
    // What the handshake of the process that opened this slot's session
    // declared, from its session report (#721). None: no session opened.
    capabilities: Option<shellboy_protocol::agent::SessionCapabilities>,
}

impl Handler {
    /// Whether the slot's session can be resumed after its handler retires (#721).
    fn resumable(&self) -> bool {
        self.capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.load_session)
    }

    fn needs_replacement(&self, generation: &AgentGeneration) -> bool {
        self.invalidated
            || !self.generation.same_generation(generation)
            || self.completion.borrow().is_some()
            || self.completion.has_changed().is_err()
    }
}

struct AgentProcess {
    attempt: String,
    origin: Origin,
}

// A process origin belongs to the Thread's slot, not to one attempt (#713),
// and lives as long as the process or the slot, not the Turn (#720).
// Validation attributes a call to the slot's live claim in any Run of the
// Thread; with no live claim it admits only reads.
pub(super) struct OriginOwner {
    slot: Slot,
    connection: String,
    generation: AgentGeneration,
    completion: watch::Receiver<Option<ShellCompletion>>,
}

impl OriginOwner {
    pub(super) fn slot(&self) -> Slot {
        self.slot.clone()
    }

    pub(super) fn is_current(&self, control: &Control) -> bool {
        self.completion.borrow().is_none()
            && self.completion.has_changed().is_ok()
            && control
                .require_agent_generation(&self.connection, &self.generation)
                .is_ok()
    }
}

// Ordinary operation admission retains pull identities beyond this replay window.
const TURN_REPLAY_LIMIT: usize = 256;

#[derive(Default)]
struct RetiredTurns {
    recent: VecDeque<RetiredTurn>,
}

struct RetiredTurn {
    pull_digest: String,
    attempt: String,
    cancelled: bool,
    terminal: Option<Arc<Terminal>>,
}

impl RetiredTurn {
    fn observation(&self) -> Value {
        let kind = if self.cancelled {
            "cancelled"
        } else {
            "retired"
        };
        json!({"kind":kind,"attempt_id":self.attempt})
    }
}

impl RetiredTurns {
    fn insert(&mut self, lane: TurnLane) {
        let Some(pull) = lane.pull else { return };
        if self.recent.len() == TURN_REPLAY_LIMIT {
            self.recent.pop_front();
        }
        self.recent.push_back(RetiredTurn {
            pull_digest: crate::digest::sha256_hex(pull),
            attempt: lane.attempt,
            cancelled: lane.cancel.is_cancelled(),
            terminal: lane.terminal.get().cloned(),
        });
    }

    fn exact(&self, attempt: &str) -> Option<&RetiredTurn> {
        self.recent.iter().find(|turn| turn.attempt == attempt)
    }

    fn pull(&self, pull: &str) -> Option<Value> {
        let digest = crate::digest::sha256_hex(pull);
        self.recent
            .iter()
            .find(|turn| turn.pull_digest == digest)
            .map(RetiredTurn::observation)
    }
}

struct Check {
    id: String,
    connection: String,
    stage: CheckStage,
    handler_token: String,
    deadline: tokio::time::Instant,
    pull: Option<String>,
    finish: Option<(String, CheckReport)>,
    result: watch::Sender<Option<Value>>,
}

impl Check {
    // This transition runs under the same lock as retirement, after the pull
    // receipt is reserved. No await separates eligibility from grant publication.
    fn grant(&mut self, pull: &str, now: tokio::time::Instant) -> Option<Value> {
        if now >= self.deadline || self.pull.is_some() || self.result.borrow().is_some() {
            return None;
        }
        self.pull = Some(pull.to_owned());
        Some(check_grant(self))
    }

    fn retirement(&self, status: Option<&ShellCompletion>) -> Value {
        if self.stage == CheckStage::Handshake
            && let Some(status) = status
            && (status.exit_code.is_some() || status.exit_signal.is_some())
        {
            return launch_failure(LaunchFailure::Exited {
                code: status.exit_code,
                signal: status.exit_signal,
            });
        }
        let disposition = if self.stage == CheckStage::Reply && self.pull.is_some() {
            "uncertain"
        } else {
            "unavailable"
        };
        json!({"stage":self.stage,"disposition":disposition})
    }
}

async fn read_check(mut result: watch::Receiver<Option<Value>>) -> Result<Value, ApiError> {
    let result = result
        .wait_for(Option::is_some)
        .await
        .map_err(|_| failure("Agent connection check settlement is pending"))?;
    Ok(result.as_ref().unwrap().clone())
}

fn launch_failure(reason: LaunchFailure) -> Value {
    json!({"stage":CheckStage::Handshake,"disposition":"unavailable","launchable":false,"protocol_supported":false,"auth":"unknown","capabilities":shellboy_protocol::agent::Capabilities::default(),"launch_failure":reason})
}

const REPLY_CHECK_PROMPT: &str = "Reply with OK.";

fn failure(message: &'static str) -> ApiError {
    ApiError::new(ErrorCode::InvalidState, message)
}

/// The Thread's messages held for its agent's next Turn, in send order and
/// projected as the grant projects input, bounded by one frame (#730).
async fn held_turn_input(control: &Control, thread: &str) -> Result<Vec<Value>, ApiError> {
    let thread = thread.to_owned();
    crate::control::db::read_only(&control.store.database, "AgentHeldInput", move |db| {
        let epoch: i64 = db.query_row(
            "SELECT reasoning_epoch FROM thread WHERE id=?1",
            [&thread],
            |row| row.get(0),
        )?;
        // Only input the native admission would join now; the rest waits (#730).
        let joinable = crate::control::message_delivery::joinable_agent_input(
            db,
            &thread,
            &crate::control::state::now(),
            crate::protocol::MAX_LIST_LIMIT as usize,
        )?;
        let mut messages = Vec::new();
        let mut bytes = 0usize;
        for (_, node) in joinable {
            let input = crate::control::replay::project_message_node(db, &thread, &node, epoch)?;
            let message = json!({"message_id":node,"input":input});
            bytes = bytes.saturating_add(message.to_string().len());
            // Later messages wait for the next wait; order is never skipped.
            if bytes > crate::protocol::MAX_FRAME_BYTES / 2 && !messages.is_empty() {
                break;
            }
            messages.push(message);
        }
        Ok(messages)
    })
    .await
}

fn unresolved_retirement(slot: &Slot, retired: &Slot, retirement: &Retirement) -> bool {
    (retired == slot || (slot.thread.is_some() && retired.thread == slot.thread))
        && classify_cleanup(&retirement.completion) != Cleanup::Clear
}

fn publish_on_handler(
    handler: &mut Handler,
    lane: TurnLane,
    settings: AgentTurnSettings,
    waits: &wait::wakes::Wakes,
) -> Result<PublishedAgentTurn, ApiError> {
    if handler.turns.len() >= 256 {
        return Err(failure("Agent handler work limit reached"));
    }
    handler.settings.get_or_insert(settings);
    handler.turns.push(lane);
    waits.publish([wake(&handler.slot)]);
    Ok(PublishedAgentTurn {
        completion: handler.completion.clone(),
        stderr: handler.stderr.clone(),
    })
}

pub(super) fn wake(slot: &Slot) -> wait::wakes::Key {
    wait::wakes::Key::AgentHandler(slot.connection.clone(), slot.thread.clone())
}

pub(super) fn unconfirmed_cleanup() -> ApiError {
    failure("Prior agent handler cleanup was not confirmed. Restart Core before trying again.")
}

#[derive(PartialEq, Eq)]
enum Cleanup {
    Clear,
    Pending,
    Unconfirmed,
}

fn classify_cleanup(completion: &watch::Receiver<Option<ShellCompletion>>) -> Cleanup {
    let closed = completion.has_changed().is_err();
    match completion.borrow().as_ref() {
        Some(status) if status.group_cleanup_confirmed => Cleanup::Clear,
        Some(_) => Cleanup::Unconfirmed,
        None if closed => Cleanup::Unconfirmed,
        None => Cleanup::Pending,
    }
}

pub(super) async fn confirm_cleanup(
    mut completion: watch::Receiver<Option<ShellCompletion>>,
) -> bool {
    if classify_cleanup(&completion) == Cleanup::Pending {
        let _ = completion.wait_for(Option::is_some).await;
    }
    classify_cleanup(&completion) == Cleanup::Clear
}

impl AgentHandlers {
    pub(super) async fn shutdown(&self, control: &Control) -> Result<(), ApiError> {
        let (entries, retiring) = {
            let mut entries = self.entries.lock().await;
            let mut retiring = self.retiring.lock().await;
            (
                std::mem::take(&mut *entries),
                std::mem::take(&mut *retiring),
            )
        };
        for handler in entries.values() {
            handler.handle.stop();
        }
        let mut clean = true;
        for handler in entries.slots.into_values() {
            clean &= confirm_cleanup(handler.completion.clone()).await;
            control.retire_handler_processes(handler).await;
        }
        for retirement in retiring.into_values() {
            clean &= confirm_cleanup(retirement.completion).await;
        }
        if !clean {
            return Err(failure("Agent handler cleanup was not confirmed"));
        }
        Ok(())
    }
}

impl Control {
    pub(super) fn require_agent_generation(
        &self,
        connection: &str,
        expected: &AgentGeneration,
    ) -> Result<(), ApiError> {
        if self
            .store
            .clients
            .snapshot()
            .agent(connection)
            .is_some_and(|current| current.same_generation(expected))
        {
            return Ok(());
        }
        Err(ApiError::new(
            ErrorCode::OperationConflict,
            "Agent connection definition is no longer current",
        ))
    }

    // Store only a non-secret admission marker in the ordinary receipt budget.
    async fn admit_agent_identity(&self, id: &str, fact: Value) -> Result<(), ApiError> {
        match self.store.reserve_internal(id.to_owned(), fact).await? {
            db::RuntimeReservation::New(_) => {
                self.store
                    .finalize_internal(id.to_owned(), Ok(json!({"kind":"agent_identity_admitted"})))
                    .await
            }
            db::RuntimeReservation::Saved(Err(error)) => Err(error),
            _ => Err(super::receipt::expired_error()),
        }
    }

    async fn reclaim_agent_checks(
        &self,
        checks: &mut HashMap<String, Check>,
    ) -> Result<(), ApiError> {
        let epoch = self.store.operation_epoch.current();
        let old = checks
            .iter()
            .filter(|(id, check)| {
                check.result.borrow().is_some()
                    && !id
                        .split_once(':')
                        .is_some_and(|(prefix, _)| prefix == epoch)
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in old {
            if !self.store.has_operation_identity(&id).await? {
                checks.remove(&id);
            }
        }
        Ok(())
    }

    async fn ensure_agent_handler<'a>(
        &self,
        entries: &'a mut Entries,
        slot: &Slot,
        generation: AgentGeneration,
        profile_revision: Option<i64>,
    ) -> Result<&'a mut Handler, SpawnRefusal> {
        let connection = slot.connection.as_str();
        if self.shell.starts_closed() {
            return Err(failure("Owner is shutting down").into());
        }
        self.require_agent_generation(connection, &generation)?;
        if !entries.contains_key(slot) {
            self.require_agent_generation(connection, &generation)?;
            // Capabilities are declared by the check handler's report.
            if slot.thread.is_none() {
                generation.set_capabilities(None);
            }
            let mut env = driver::shell_output::cli_environment(self, "");
            let token = uuid::Uuid::new_v4().to_string();
            // The slot's own IPC bound exists before its child can connect and
            // ends when the child does, not when the slot is reused (#738).
            let admission = self.ipc_admission.reserve_handler(&token);
            env.insert("SHELLBOY_AGENT_HANDLER_TOKEN".into(), token.clone());
            env.insert("SHELLBOY_AGENT_CONNECTION".into(), connection.into());
            let ShellExecution {
                handle,
                events,
                completion,
            } = self
                .shell
                .spawn_handler(
                    uuid::Uuid::new_v4().to_string(),
                    self.store.startup_cwd.clone(),
                    generation.definition.command(),
                    env,
                )
                .await?;
            // Check output is typed IPC only. Drain native pipes without
            // publishing a competing Shell or History record; keep only the
            // bounded stderr tail for the failure of a Turn this exit ends (#733).
            let stderr = super::handler_stderr::collect(events);
            let diagnostics = self.diagnostics.clone();
            let mut exited = completion.clone();
            let retiring = self.agent_handlers.retiring.clone();
            let exit_slot = slot.clone();
            let live = self.live.clone();
            tokio::spawn(async move {
                let status = exited
                    .wait_for(Option::is_some)
                    .await
                    .ok()
                    .and_then(|status| status.clone());
                drop(admission);
                if let Some(status) = status {
                    if status.group_cleanup_confirmed {
                        let mut retiring = retiring.lock().await;
                        if retiring.get(&exit_slot).is_some_and(|prior| {
                            prior.untold.is_none() && prior.completion.same_channel(&exited)
                        }) {
                            retiring.remove(&exit_slot);
                        }
                    }
                    // A Run kept live for this handler's background work ends now.
                    if let Some(thread) = &exit_slot.thread {
                        live.nudge_driver(thread).await;
                    }
                    diagnostics.record_agent_handler_exit(
                        crate::diagnostics::DiagnosticIds {
                            attempt_id: None,
                            thread_id: exit_slot.thread,
                            run_id: None,
                            turn_id: None,
                            execution_id: None,
                        },
                        &exit_slot.connection,
                        status.exit_code,
                        status.exit_signal,
                        status.forced,
                    );
                }
            });
            entries.install(Handler {
                slot: slot.clone(),
                generation,
                token,
                handle,
                completion,
                stderr,
                profile_revision,
                settings: None,
                session_id: None,
                invalidated: false,
                connection_departed: false,
                turns: Vec::new(),
                retired: RetiredTurns::default(),
                processes: HashMap::new(),
                background: false,
                background_revision: 0,
                wake_turn: None,
                capabilities: None,
            });
        }
        Ok(entries.get_mut(slot).expect("handler installed"))
    }

    pub(super) async fn replay_agent_check(
        &self,
        requester: &str,
        identity: &Value,
    ) -> Result<Option<Value>, ApiError> {
        let checks = self.agent_handlers.checks.lock().await;
        match self
            .store
            .lookup_internal(requester, identity.clone())
            .await?
        {
            Some(db::RuntimeReservation::Saved(outcome)) => outcome.map(Some),
            Some(db::RuntimeReservation::Pending) => {
                let result = checks
                    .get(requester)
                    .ok_or_else(|| failure("Agent check settlement is pending"))?
                    .result
                    .subscribe();
                drop(checks);
                read_check(result).await.map(Some)
            }
            _ => Ok(None),
        }
    }

    fn unsettled_check<'a>(checks: &'a HashMap<String, Check>, token: &str) -> Option<&'a Check> {
        checks
            .values()
            .find(|check| check.handler_token == token && check.result.borrow().is_none())
    }

    // Called under the check lock. The receipt is visible before a waiter can
    // observe a terminal diagnostic, whether reported or retired.
    async fn settle_agent_check(
        &self,
        id: &str,
        check: &Check,
        disposition: Value,
        publish: impl FnOnce() + Send,
    ) -> Result<(), ApiError> {
        if check.result.borrow().is_some() {
            return Ok(());
        }
        self.store
            .settle_pending_internal(id.to_owned(), Ok(disposition.clone()))
            .await?;
        publish();
        check.result.send_replace(Some(disposition));
        Ok(())
    }

    pub(super) async fn check_agent_connection(
        self: &Arc<Self>,
        connection: &str,
        generation: AgentGeneration,
        requester: String,
        stage: CheckStage,
        identity: Value,
    ) -> Result<Value, ApiError> {
        let slot = Slot::check(connection);
        let (mut entries, mut checks) = loop {
            let mut entries = self.lock_agent_slot(&slot, &generation).await?;
            let checks = self.agent_handlers.checks.lock().await;
            if let Some(prior) = entries
                .get(&slot)
                .filter(|prior| prior.needs_replacement(&generation))
            {
                if let Some(check) = Self::unsettled_check(&checks, &prior.token) {
                    let result = check.result.subscribe();
                    drop(checks);
                    drop(entries);
                    #[cfg(test)]
                    if let Some(waiting) = self.agent_handlers.check_waiting.lock().await.take() {
                        let _ = waiting.send(());
                    }
                    let _ = read_check(result).await;
                    continue;
                }
                let prior = self
                    .stop_agent_slot(&mut entries, &slot, None)
                    .await
                    .expect("checked slot");
                drop(checks);
                drop(entries);
                self.retire_handler_processes(prior).await;
                continue;
            }
            break (entries, checks);
        };
        self.reclaim_agent_checks(&mut checks).await?;
        match self
            .store
            .reserve_internal(requester.clone(), identity)
            .await?
        {
            db::RuntimeReservation::Saved(outcome) => return outcome,
            db::RuntimeReservation::Pending => {
                let result = checks
                    .get(&requester)
                    .ok_or_else(|| failure("Agent check settlement is pending"))?
                    .result
                    .subscribe();
                drop(checks);
                drop(entries);
                return read_check(result).await;
            }
            db::RuntimeReservation::New(_) => (),
        }
        let started = async {
            for (id, check) in checks.iter().filter(|(_, check)| {
                check.connection == connection && check.result.borrow().is_none()
            }) {
                let current = entries.get(&slot).filter(|handler| {
                    handler.token == check.handler_token
                        && handler.generation.same_generation(&generation)
                });
                let completion = current.and_then(|handler| handler.completion.borrow().clone());
                if completion.is_some()
                    || current.is_none()
                    || check.deadline <= tokio::time::Instant::now()
                {
                    self.settle_agent_check(
                        id,
                        check,
                        check.retirement(completion.as_ref()),
                        || (),
                    )
                    .await?;
                } else {
                    return Err(failure("A connection check is already pending"));
                }
            }
            match self
                .ensure_agent_handler(&mut entries, &slot, generation, None)
                .await
            {
                Ok(handler) => Ok(Ok(handler.completion.clone())),
                Err(SpawnRefusal::HandlerLaunch(reason)) if stage == CheckStage::Handshake => {
                    Ok(Err(launch_failure(reason)))
                }
                Err(error) => Err(error.into()),
            }
        }
        .await;
        let mut completion = match started {
            Ok(Ok(completion)) => completion,
            Ok(Err(disposition)) => {
                self.store
                    .settle_pending_internal(requester, Ok(disposition.clone()))
                    .await?;
                return Ok(disposition);
            }
            Err(error) => {
                self.store
                    .settle_pending_internal(requester, Err(error.clone()))
                    .await?;
                return Err(error);
            }
        };
        let deadline = tokio::time::Instant::now()
            + std::time::Duration::from_millis(crate::protocol::DEFAULT_WAIT_TIMEOUT_MS);
        let (result, receive) = watch::channel(None);
        let mut terminal = result.subscribe();
        checks.insert(
            requester.clone(),
            Check {
                id: uuid::Uuid::new_v4().to_string(),
                connection: connection.into(),
                stage,
                handler_token: entries[&slot].token.clone(),
                deadline,
                pull: None,
                finish: None,
                result,
            },
        );
        let control = self.clone();
        let check_slot = slot.clone();
        tokio::spawn(async move {
            let status = tokio::select! {
                biased;
                () = async { let _ = terminal.wait_for(Option::is_some).await; } => {
                    control.retire_stale_check_slot(&check_slot).await;
                    return;
                },
                status = async { completion.wait_for(Option::is_some).await.ok().and_then(|status| status.clone()) } => status,
                _ = tokio::time::sleep_until(deadline) => None,
            };
            let mut checks = control.agent_handlers.checks.lock().await;
            if let Some(check) = checks.get(&requester)
                && control
                    .settle_agent_check(&requester, check, check.retirement(status.as_ref()), || ())
                    .await
                    .is_err()
            {
                // Close waiters without publishing a second, non-durable outcome.
                checks.remove(&requester);
            }
            drop(checks);
            control.retire_stale_check_slot(&check_slot).await;
        });
        drop(checks);
        drop(entries);
        self.waits.keyed.publish([wake(&slot)]);
        read_check(receive).await
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) async fn pause_before_first_agent_grant(&self, thread: &str) {
        let cut = self
            .agent_handlers
            .first_grant_cut
            .lock()
            .await
            .take_if(|cut| cut.thread == thread);
        if let Some(cut) = cut {
            let _ = cut.reached.send(());
            let _ = cut.resume.await;
        }
    }

    pub(super) async fn prepare_agent_input(
        &self,
        thread: &str,
        run: &str,
        agent_clients: Option<&ClientSnapshot>,
    ) -> Result<AgentInputDecision, ApiError> {
        let agent = agent_clients.is_some();
        loop {
            let run = run.to_owned();
            let open_turn = self
                .store
                .database
                .call(move |db| open_agent_decision_turn(db, &run))
                .await
                .map_err(storage_error)?;
            let entries = if agent {
                Some(self.agent_handlers.entries.lock().await)
            } else {
                None
            };
            let retiring = self.agent_handlers.retiring.lock().await;
            let mut cleanup_confirmed = true;
            let mut view = None;
            let mut background = false;
            for handler in entries
                .iter()
                .flat_map(|entries| entries.values())
                .filter(|handler| handler.slot.thread.as_deref() == Some(thread))
            {
                match classify_cleanup(&handler.completion) {
                    Cleanup::Clear => continue,
                    Cleanup::Unconfirmed => {
                        cleanup_confirmed = false;
                        continue;
                    }
                    Cleanup::Pending => {}
                }
                if handler.invalidated
                    || !agent_clients
                        .and_then(|clients| clients.agent(&handler.slot.connection))
                        .is_some_and(|current| current.same_generation(&handler.generation))
                {
                    continue;
                }
                background |= handler.background;
                if let Some(settings) = &handler.settings {
                    view = Some(AgentTurnView {
                        slot: handler.slot.clone(),
                        token: handler.token.clone(),
                        session_id: handler.session_id.clone(),
                        wake_turn: handler.wake_turn.clone(),
                        settings: settings.clone(),
                    });
                }
            }
            let mut ended_work = Vec::new();
            let mut waiting = None;
            for (slot, retirement) in retiring
                .iter()
                .filter(|(slot, _)| slot.thread.as_deref() == Some(thread))
            {
                match classify_cleanup(&retirement.completion) {
                    Cleanup::Clear => {
                        if retirement.untold.is_some() {
                            ended_work.push(EndedAgentWork {
                                slot: slot.clone(),
                                retirement: retirement.clone(),
                            });
                        }
                    }
                    Cleanup::Pending if agent => {
                        waiting = Some(retirement.completion.clone());
                    }
                    _ if agent => cleanup_confirmed = false,
                    _ => {}
                }
            }
            drop(retiring);
            drop(entries);
            if cleanup_confirmed && let Some(completion) = waiting {
                // Take the entire decision again after a wait, including the open Turn ID.
                let _ = confirm_cleanup(completion).await;
                continue;
            }
            return Ok(AgentInputDecision {
                open_turn,
                view,
                cleanup_confirmed,
                background,
                ended_work,
            });
        }
    }

    pub(super) async fn acknowledge_ended_agent_work(&self, work: Vec<EndedAgentWork>) {
        let mut retiring = self.agent_handlers.retiring.lock().await;
        for EndedAgentWork { slot, retirement } in work {
            if retiring
                .get(&slot)
                .is_some_and(|prior| prior.completion.same_channel(&retirement.completion))
            {
                retiring.remove(&slot);
            }
        }
    }

    pub(super) async fn replace_agent_session(
        &self,
        view: AgentTurnView,
        setting: Option<Setting>,
    ) -> Result<(), ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let Some(handler) = entries
            .get(&view.slot)
            .filter(|handler| handler.token == view.token)
        else {
            return Ok(());
        };
        let pending = handler.background && handler.completion.borrow().is_none();
        let handler = self
            .stop_agent_slot(&mut entries, &view.slot, setting.filter(|_| pending))
            .await
            .expect("checked slot");
        drop(entries);
        self.retire_handler_processes(handler).await;
        Ok(())
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) async fn pause_agent_preparation(&self, thread: &str, at: FinishCutAt) -> bool {
        let cut = self
            .agent_handlers
            .publication_cut
            .lock()
            .await
            .take_if(|cut| cut.thread == thread && cut.at == at);
        if let Some(cut) = cut {
            let _ = cut.reached.send(());
            let _ = cut.resume.await;
            return true;
        }
        false
    }

    pub(super) async fn publish_agent_turn(
        &self,
        slot: &Slot,
        profile_revision: i64,
        generation: AgentGeneration,
        lane: TurnLane,
        settings: AgentTurnSettings,
        expected_wake: Option<&str>,
    ) -> Result<PublishedAgentTurn, ApiError> {
        #[cfg(test)]
        self.pause_agent_preparation(&lane.scope[0], FinishCutAt::Published)
            .await;
        if let Some(token) = expected_wake {
            let mut entries = self.agent_handlers.entries.lock().await;
            let thread = lane.scope[0].clone();
            let connection = slot.connection.clone();
            let current = self.store.database.call(move |db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND profile_id=?2 AND profile_revision=?3 AND deleted_at IS NULL)",
                rusqlite::params![thread,connection,profile_revision], |r| r.get::<_, bool>(0),
            )?)).await.map_err(storage_error)?;
            self.require_agent_generation(&slot.connection, &generation)?;
            if self
                .agent_handlers
                .retiring
                .lock()
                .await
                .iter()
                .any(|(retired, retirement)| unresolved_retirement(slot, retired, retirement))
            {
                return Err(unconfirmed_cleanup());
            }
            let handler = entries
                .get_mut(slot)
                .filter(|handler| {
                    current
                        && handler.token == token
                        && !handler.needs_replacement(&generation)
                        && handler
                            .profile_revision
                            .is_none_or(|revision| revision <= profile_revision)
                })
                .ok_or_else(|| {
                    failure("The agent handler that opened this Turn is no longer available")
                })?;
            if self.shell.starts_closed() {
                return Err(failure("Owner is shutting down"));
            }
            return publish_on_handler(handler, lane, settings, &self.waits.keyed);
        }
        let mut entries = loop {
            let mut entries = self.lock_agent_slot(slot, &generation).await?;
            if entries
                .get(slot)
                .and_then(|prior| prior.profile_revision)
                .is_some_and(|revision| revision > profile_revision)
            {
                return Err(ApiError::new(
                    ErrorCode::OperationConflict,
                    "Agent Thread settings are no longer current",
                ));
            }
            if let Some(prior) = entries
                .get(slot)
                .filter(|prior| prior.needs_replacement(&generation))
            {
                if !prior.turns.is_empty()
                    && prior.completion.borrow().is_none()
                    && prior.completion.has_changed().is_ok()
                {
                    return Err(failure("Prior agent handler still owns a Turn"));
                }
                let prior = self
                    .stop_agent_slot(&mut entries, slot, None)
                    .await
                    .expect("checked slot");
                drop(entries);
                self.retire_handler_processes(prior).await;
                continue;
            }
            break entries;
        };
        let handler = self
            .ensure_agent_handler(&mut entries, slot, generation, Some(profile_revision))
            .await?;
        publish_on_handler(handler, lane, settings, &self.waits.keyed)
    }

    // Entries serializes removal and publication of the cleanup marker.
    async fn stop_agent_slot(
        &self,
        entries: &mut Entries,
        slot: &Slot,
        untold: Option<Setting>,
    ) -> Option<Handler> {
        let handler = entries.remove(slot)?;
        let mut retiring = self.agent_handlers.retiring.lock().await;
        let confirmed = handler
            .completion
            .borrow()
            .as_ref()
            .is_some_and(|status| status.group_cleanup_confirmed);
        if untold.is_some() || !confirmed {
            retiring.insert(
                slot.clone(),
                Retirement {
                    completion: handler.completion.clone(),
                    untold,
                },
            );
        }
        handler.handle.stop();
        Some(handler)
    }

    async fn retire_slot(&self, entries: &mut Entries, slot: &Slot, untold: Option<Setting>) {
        if let Some(handler) = self.stop_agent_slot(entries, slot, untold).await {
            debug_assert!(handler.processes.is_empty());
        }
    }

    async fn lock_agent_slot(
        &self,
        slot: &Slot,
        generation: &AgentGeneration,
    ) -> Result<tokio::sync::MutexGuard<'_, Entries>, ApiError> {
        loop {
            let entries = self.agent_handlers.entries.lock().await;
            self.require_agent_generation(&slot.connection, generation)?;
            let retired = self.agent_handlers.retiring.lock().await.iter().find_map(
                |(retired, retirement)| {
                    unresolved_retirement(slot, retired, retirement)
                        .then(|| (retired.clone(), retirement.completion.clone()))
                },
            );
            let Some((retired, completion)) = retired else {
                return Ok(entries);
            };
            drop(entries);
            if !confirm_cleanup(completion.clone()).await {
                return Err(unconfirmed_cleanup());
            }
            let mut retiring = self.agent_handlers.retiring.lock().await;
            if retiring.get(&retired).is_some_and(|prior| {
                prior.untold.is_none() && prior.completion.same_channel(&completion)
            }) {
                retiring.remove(&retired);
            }
        }
    }

    /// A deleted Thread's handlers end with it.
    pub(super) async fn retire_agent_thread(&self, thread: &str) {
        let mut entries = self.agent_handlers.entries.lock().await;
        self.agent_handlers
            .retiring
            .lock()
            .await
            .retain(|slot, retirement| {
                if slot.thread.as_deref() != Some(thread) {
                    return true;
                }
                retirement.untold = None;
                !retirement
                    .completion
                    .borrow()
                    .as_ref()
                    .is_some_and(|status| status.group_cleanup_confirmed)
            });
        let slots = entries
            .keys()
            .filter(|slot| slot.thread.as_deref() == Some(thread))
            .cloned()
            .collect::<Vec<_>>();
        let mut origins = self.origins.lock().await;
        for slot in slots {
            if let Some(handler) = entries.get_mut(&slot) {
                for process in handler.processes.drain().map(|(_, process)| process) {
                    origins.remove(&process.origin.token);
                }
            }
            self.retire_slot(&mut entries, &slot, None).await;
        }
    }

    pub(super) async fn retire_agent_connection_slot(
        &self,
        connection: &str,
        thread: &str,
        revision: i64,
    ) {
        #[cfg(test)]
        let cut = self.agent_handlers.departure_cut.lock().await.take();
        #[cfg(test)]
        let applied = if let Some(cut) = cut {
            let _ = cut.arrived.send(());
            let _ = cut.release.await;
            Some(cut.applied)
        } else {
            None
        };
        let mut entries = self.agent_handlers.entries.lock().await;
        let slot = Slot::turn(connection, thread);
        if entries.get(&slot).is_some_and(|handler| {
            handler
                .profile_revision
                .is_some_and(|prior| prior < revision)
        }) {
            let handler = entries.get_mut(&slot).expect("checked slot");
            handler.connection_departed = true;
            self.invalidate_turn_slot(&mut entries, &slot).await;
        }
        #[cfg(test)]
        if let Some(applied) = applied {
            let _ = applied.send(());
        }
    }

    async fn invalidate_turn_slot(&self, entries: &mut Entries, slot: &Slot) {
        if let Some(handler) = entries.get_mut(slot) {
            handler.invalidated = true;
            if handler.turns.is_empty() {
                // Only background work can hold origins with no Turn open; a
                // connection change ends it and the Run it kept live (#713).
                let background = handler.background;
                self.drain_origins(handler).await;
                let untold = (handler.connection_departed
                    && background
                    && handler.completion.borrow().is_none())
                .then_some(Setting::Connection);
                self.retire_slot(entries, slot, untold).await;
                if background && let Some(thread) = &slot.thread {
                    self.live.nudge_driver(thread).await;
                }
            }
        }
    }

    async fn retire_stale_check_slot(&self, slot: &Slot) {
        let mut entries = self.agent_handlers.entries.lock().await;
        let Some(handler) = entries.get(slot).filter(|handler| {
            self.require_agent_generation(&slot.connection, &handler.generation)
                .is_err()
        }) else {
            return;
        };
        let checks = self.agent_handlers.checks.lock().await;
        if Self::unsettled_check(&checks, &handler.token).is_none() {
            self.retire_slot(&mut entries, slot, None).await;
        }
    }

    pub(super) async fn retire_stale_agent_generations(&self, changed: &[String]) {
        let mut entries = self.agent_handlers.entries.lock().await;
        let stale = entries
            .iter()
            .filter(|(slot, handler)| {
                slot.thread.is_some()
                    && changed.contains(&slot.connection)
                    && self
                        .require_agent_generation(&slot.connection, &handler.generation)
                        .is_err()
            })
            .map(|(slot, _)| slot.clone())
            .collect::<Vec<_>>();
        for slot in stale {
            self.invalidate_turn_slot(&mut entries, &slot).await;
        }
        drop(entries);
        for connection in changed {
            self.retire_stale_check_slot(&Slot::check(connection)).await;
        }
    }

    async fn retire_handler_processes(&self, handler: Handler) {
        for process in handler.processes.into_values() {
            self.retire_execution_origin(&process.origin.token).await;
        }
    }

    // The exit report names the launch and exact handler, not the attempt.
    fn launch_identity(handler: &HandlerKey) -> Value {
        json!({"kind":"agent_launch","connection":handler.connection,"handler":crate::digest::sha256_hex(&handler.token)})
    }

    pub(super) async fn issue_agent_process(
        &self,
        args: ProcessIssueArgs,
    ) -> Result<Value, ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let handler = exact_handler(&mut entries, &args.handler)?;
        self.require_agent_generation(&args.handler.connection, &handler.generation)?;
        let lane = handler.turns.iter().find(|lane| {
            lane.attempt == args.attempt_id
                && lane.admitted.load(std::sync::atomic::Ordering::Acquire)
                && !lane.cancel.is_cancelled()
                && lane.terminal.get().is_none()
                && !lane.commands.is_closed()
        });
        if let Some(process) = handler.processes.get(&args.launch_id)
            && lane.is_some()
            && process.attempt == args.attempt_id
        {
            return runtime::encode_result(
                &process.origin,
                ErrorCode::IoFailed,
                "Cannot encode process origin",
            );
        }
        let preflight = lane
            .is_none()
            .then(|| failure("A live claimed Turn is required to launch an agent process"));
        match self
            .store
            .reserve_internal_with_preflight(
                args.launch_id.clone(),
                Self::launch_identity(&args.handler),
                preflight,
            )
            .await?
        {
            db::RuntimeReservation::New(_) => {
                self.store
                    .finalize_internal(
                        args.launch_id.clone(),
                        Ok(json!({"kind":"agent_identity_admitted"})),
                    )
                    .await?
            }
            db::RuntimeReservation::Saved(Err(error)) => return Err(error),
            _ => {
                return Err(ApiError::new(
                    ErrorCode::OperationConflict,
                    "Agent process launch identity is no longer available",
                ));
            }
        }
        let lane = lane
            .ok_or_else(|| failure("A live claimed Turn is required to launch an agent process"))?;
        let [thread, run, turn] = &lane.scope;
        let origin = self
            .issue_owned_execution_origin(
                thread,
                run,
                turn,
                &uuid::Uuid::new_v4().to_string(),
                Some(OriginOwner {
                    slot: handler.slot.clone(),
                    connection: args.handler.connection,
                    generation: handler.generation.clone(),
                    completion: handler.completion.clone(),
                }),
            )
            .await;
        let result =
            runtime::encode_result(&origin, ErrorCode::IoFailed, "Cannot encode process origin");
        handler.processes.insert(
            args.launch_id,
            AgentProcess {
                attempt: args.attempt_id,
                origin,
            },
        );
        result
    }

    pub(super) async fn retire_agent_process(
        &self,
        args: ProcessRetireArgs,
    ) -> Result<Value, ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let handler = exact_handler(&mut entries, &args.handler)?;
        if let Some(process) = handler.processes.remove(&args.launch_id) {
            self.retire_execution_origin(&process.origin.token).await;
            // The exited process took its background work with it.
            if handler.processes.is_empty() {
                handler.background_revision += 1;
                let changed = std::mem::take(&mut handler.background);
                if changed && let Some(thread) = handler.slot.thread.clone() {
                    drop(entries);
                    self.live.nudge_driver(&thread).await;
                }
            }
        } else {
            // The ordinary receipt budget owns late acknowledgment after the live origin is gone.
            match self
                .store
                .lookup_internal(&args.launch_id, Self::launch_identity(&args.handler))
                .await?
            {
                Some(db::RuntimeReservation::Saved(Ok(result)))
                    if result == json!({"kind":"agent_identity_admitted"}) => {}
                Some(db::RuntimeReservation::Saved(Err(error))) => return Err(error),
                Some(_) => return Err(failure("Agent launch admission was not confirmed")),
                None => {
                    self.store
                        .operation_epoch
                        .validate_new(&args.launch_id, "Agent launch identity has expired")?;
                    return Err(failure(
                        "Agent process execution was not issued to this handler",
                    ));
                }
            }
        }
        Ok(json!({"kind":"retired"}))
    }

    pub(super) async fn retire_agent_turn(&self, slot: &Slot, attempt: &str, run: &str) {
        // Pending work is kept only for a Run that is still live: a Run stop
        // that cancelled this Turn ends the work with the Run (#713).
        let target = run.to_owned();
        let run_live = db::read_only(&self.store.database, "AgentTurnRun", move |db| {
            Ok(db
                .query_row(
                    "SELECT state='live' FROM run WHERE id=?1",
                    [target],
                    |row| row.get::<_, bool>(0),
                )
                .optional()?
                .unwrap_or(false))
        })
        .await
        .unwrap_or(false);
        let mut entries = self.agent_handlers.entries.lock().await;
        if let Some(handler) = entries.get_mut(slot)
            && let Some(index) = handler
                .turns
                .iter()
                .position(|turn| turn.attempt == attempt)
        {
            let lane = handler.turns.remove(index);
            if handler.wake_turn.as_deref() == Some(lane.scope[2].as_str()) {
                handler.wake_turn = None;
            }
            let finished_with_background = lane.finished_with_background;
            handler.retired.insert(lane);
            let superseded = handler.invalidated
                || self
                    .require_agent_generation(&slot.connection, &handler.generation)
                    .is_err();
            // Pending background work keeps the process, its origins and the
            // live Run, like a model Thread's own background shell (#713).
            if handler.background && !superseded && run_live {
                return;
            }
            let ended_work = std::mem::take(&mut handler.background);
            // A resumable session survives its handler; otherwise the idle
            // handler keeps the live session until deletion, a connection
            // change or owner shutdown. The process origin lives with the
            // process, not the Turn (#720): it ends only with the slot here.
            if (handler.resumable() || superseded || ended_work) && handler.turns.is_empty() {
                let untold = (handler.connection_departed
                    && finished_with_background
                    && handler.completion.borrow().is_none())
                .then_some(Setting::Connection);
                self.drain_origins(handler).await;
                self.retire_slot(&mut entries, slot, untold).await;
            }
        }
    }

    /// The Run and Turn of the slot's current live claim, if any.
    pub(super) async fn agent_live_claim(&self, slot: &Slot) -> Option<[String; 2]> {
        let entries = self.agent_handlers.entries.lock().await;
        entries.get(slot)?.turns.iter().find_map(|turn| {
            (turn.pull.is_some()
                && turn.admitted.load(std::sync::atomic::Ordering::Acquire)
                && !turn.cancel.is_cancelled()
                && turn.terminal.get().is_none()
                && !turn.commands.is_closed())
            .then(|| [turn.scope[1].clone(), turn.scope[2].clone()])
        })
    }

    /// Remember the session and capabilities this slot reported and Core accepted.
    pub(super) async fn record_agent_session(
        &self,
        slot: &Slot,
        attempt: &str,
        session_id: &str,
        capabilities: shellboy_protocol::agent::SessionCapabilities,
    ) {
        let mut entries = self.agent_handlers.entries.lock().await;
        if let Some(handler) = entries.get_mut(slot)
            && handler.turns.iter().any(|turn| turn.attempt == attempt)
        {
            handler.session_id = Some(session_id.to_owned());
            handler.capabilities = Some(capabilities);
            drop(entries);
            // A parked attempt wait reads these facts: every change to state a
            // wait reads publishes its wake (#730).
            self.waits.keyed.publish([wake(slot)]);
        }
    }

    /// Whether the slot's session declared that its running prompt can take
    /// more input (#730). Only the session's own report counts, never a check.
    pub(super) async fn agent_session_mid_turn_input(&self, slot: &Slot) -> bool {
        let entries = self.agent_handlers.entries.lock().await;
        entries
            .get(slot)
            .and_then(|handler| handler.capabilities.as_ref())
            .is_some_and(|capabilities| capabilities.mid_turn_input)
    }

    async fn drain_origins(&self, handler: &mut Handler) {
        let mut origins = self.origins.lock().await;
        for (_, process) in handler.processes.drain() {
            origins.remove(&process.origin.token);
        }
    }

    /// Whether this Thread's agent reported background work that keeps its Run live.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    async fn agent_background_pending(&self, thread: &str) -> bool {
        let entries = self.agent_handlers.entries.lock().await;
        entries.values().any(|handler| {
            handler.slot.thread.as_deref() == Some(thread)
                && handler.background
                && !handler.invalidated
                && classify_cleanup(&handler.completion) == Cleanup::Pending
                && self
                    .require_agent_generation(&handler.slot.connection, &handler.generation)
                    .is_ok()
        })
    }

    /// After a Run stop has drained, end the agent's background work with it,
    /// as a Run stop ends that Run's shells. Pending work is never kept for a
    /// stopped Run (#713).
    pub(super) async fn stop_agent_background(
        &self,
        thread: &str,
        reported: Option<(&Slot, &str)>,
    ) {
        let mut entries = self.agent_handlers.entries.lock().await;
        let slots = entries
            .iter()
            .filter(|(slot, handler)| {
                slot.thread.as_deref() == Some(thread)
                    && (handler.background
                        || reported.is_some_and(|(exact, attempt)| {
                            *slot == exact
                                && handler.turns.iter().any(|lane| lane.attempt == attempt)
                        }))
            })
            .map(|(slot, _)| slot.clone())
            .collect::<Vec<_>>();
        for slot in slots {
            if let Some(handler) = entries.get_mut(&slot) {
                self.drain_origins(handler).await;
            }
            self.retire_slot(&mut entries, &slot, None).await;
        }
        #[cfg(test)]
        {
            drop(entries);
            self.pause_finish_cut(thread, FinishCutAt::Swept).await;
        }
    }

    pub(super) async fn agent_background_revision(
        &self,
        slot: &Slot,
        attempt: &str,
    ) -> Option<u64> {
        let revision = {
            let entries = self.agent_handlers.entries.lock().await;
            self.finish_handler(&entries, slot, attempt)?
                .background_revision
        };
        #[cfg(test)]
        if let Some(thread) = &slot.thread {
            self.pause_finish_cut(thread, FinishCutAt::Sampled).await;
        }
        Some(revision)
    }

    fn finish_handler<'a>(
        &self,
        entries: &'a Entries,
        slot: &Slot,
        attempt: &str,
    ) -> Option<&'a Handler> {
        entries.get(slot).filter(|handler| {
            (!handler.invalidated || handler.connection_departed)
                && classify_cleanup(&handler.completion) == Cleanup::Pending
                && self
                    .require_agent_generation(&slot.connection, &handler.generation)
                    .is_ok()
                && handler
                    .turns
                    .iter()
                    .any(|lane| lane.attempt == attempt && lane.terminal.get().is_none())
        })
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    async fn pause_finish_cut(&self, thread: &str, at: FinishCutAt) {
        let cut = {
            let mut installed = self.agent_handlers.finish_cut.lock().await;
            if installed
                .as_ref()
                .is_none_or(|cut| cut.at != at || cut.thread != thread)
            {
                return;
            }
            installed.take().unwrap()
        };
        let _ = cut.reached.send(());
        let _ = cut.resume.await;
    }

    pub(super) async fn publish_agent_finish(
        &self,
        slot: &Slot,
        attempt: &str,
        observation: (
            Option<(u64, bool)>,
            Option<&shellboy_protocol::agent::ReportedSelection>,
        ),
        terminal: &std::sync::OnceLock<Arc<Terminal>>,
        answer: Terminal,
    ) {
        #[cfg(test)]
        if let Some(thread) = &slot.thread {
            self.pause_finish_cut(thread, FinishCutAt::Settled).await;
        }
        let mut entries = self.agent_handlers.entries.lock().await;
        let (background, selection) = observation;
        if let Some((revision, pending)) = background
            && self.finish_handler(&entries, slot, attempt).is_some()
        {
            let handler = entries.get_mut(slot).expect("matching finish handler");
            if handler.background_revision == revision {
                handler.background = pending;
            }
            // For a connection departure, only this Turn's finish can say the
            // old process was still carrying work at the replacement boundary.
            handler
                .turns
                .iter_mut()
                .find(|lane| lane.attempt == attempt)
                .expect("matching finish lane")
                .finished_with_background = pending;
        }
        if let Some(selection) = selection
            && self.finish_handler(&entries, slot, attempt).is_some()
            && let Some(settings) = entries
                .get_mut(slot)
                .and_then(|handler| handler.settings.as_mut())
        {
            if let Some(model) = &selection.model {
                settings.model.clone_from(model);
            }
            if selection.effort.is_some() {
                settings.effort.clone_from(&selection.effort);
            }
        }
        // The lane already earned its answer even if its handler left during settlement.
        let _ = terminal.set(Arc::new(answer));
        #[cfg(test)]
        if let Some(thread) = &slot.thread {
            drop(entries);
            self.pause_finish_cut(thread, FinishCutAt::Published).await;
        }
    }

    pub(super) async fn report_agent_background(
        &self,
        key: HandlerKey,
        pending: bool,
    ) -> Result<Value, ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let handler = exact_handler(&mut entries, &key)?;
        self.require_agent_generation(&key.connection, &handler.generation)?;
        let Some(thread) = handler.slot.thread.clone() else {
            return Err(failure("A check handler has no Thread work"));
        };
        // The sweep takes this same mutex after the Run enters stopping. A report
        // admitted before that transition is visible to the sweep; later ones cannot plant work.
        let target = thread.clone();
        let state: Option<String> =
            self.store
                .database
                .call(move |db| {
                    Ok(db.query_row(
                "SELECT state FROM run WHERE thread_id=?1 AND state IN ('live','stopping')",
                [&target], |row| row.get(0),
            ).optional()?)
                })
                .await
                .map_err(storage_error)?;
        if state.as_deref() == Some("stopping") || pending && state.is_none() {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Agent background work requires a live Run",
            ));
        }
        handler.background_revision += 1;
        let changed = handler.background != pending;
        handler.background = pending;
        if changed && !pending && handler.turns.is_empty() {
            // Nothing is pending and no Turn is open: the Run ends as at a Turn
            // end, and the origin ends only if the slot retires (#720).
            if handler.resumable() {
                self.drain_origins(handler).await;
                let slot = handler.slot.clone();
                self.retire_slot(&mut entries, &slot, None).await;
            }
        }
        drop(entries);
        if changed {
            self.live.nudge_driver(&thread).await;
        }
        Ok(json!({"kind":"recorded","pending":pending}))
    }

    pub(super) async fn start_agent_turn(
        self: &Arc<Self>,
        key: HandlerKey,
        operation: String,
    ) -> Result<Value, ApiError> {
        let identity =
            json!({"kind":"agent_turn_start","handler":crate::digest::sha256_hex(&key.token)});
        let mut entries = self.agent_handlers.entries.lock().await;
        let handler = exact_handler(&mut entries, &key)?;
        self.require_agent_generation(&key.connection, &handler.generation)?;
        let Some(thread) = handler.slot.thread.clone() else {
            return Err(failure("A check handler has no Thread work"));
        };
        match self
            .store
            .reserve_internal(operation.clone(), identity)
            .await?
        {
            db::RuntimeReservation::New(_) => {}
            db::RuntimeReservation::Saved(saved) => return saved,
            db::RuntimeReservation::Pending => {
                return Err(ApiError::new(
                    ErrorCode::OperationConflict,
                    "This agent Turn start is still being admitted",
                ));
            }
        }
        // A published lane owns the native cycle, even before its first pull. A lane
        // whose finish already settled is only waiting to be retired.
        let result = if handler
            .turns
            .iter()
            .any(|turn| turn.terminal.get().is_none() && !turn.commands.is_closed())
        {
            Ok(json!({"kind":"refused","reason":"turn_active"}))
        } else if handler.invalidated || self.shell.starts_closed() {
            Ok(json!({"kind":"refused","reason":"stopping"}))
        } else {
            let target = thread.clone();
            self.store
                .database
                .call(move |db| {
                    let tx = db.transaction()?;
                    let run: Option<(String, String)> = tx
                        .query_row(
                            "SELECT id,state FROM run WHERE thread_id=?1 AND state IN ('live','stopping')",
                            [&target],
                            |row| Ok((row.get(0)?, row.get(1)?)),
                        )
                        .optional()?;
                    let refused = |reason| Ok(json!({"kind":"refused","reason":reason}));
                    let Some((run, state)) = run else {
                        return refused("no_live_run");
                    };
                    if state != "live" {
                        return refused("stopping");
                    }
                    let active: Option<String> = tx
                        .query_row(
                            "SELECT state FROM turn WHERE run_id=?1 AND state IN ('preparing','running','waiting','recovery_wait')",
                            [&run],
                            |row| row.get(0),
                        )
                        .optional()?;
                    match active.as_deref() {
                        Some("recovery_wait") => return refused("recovery_wait"),
                        Some(_) => return refused("turn_active"),
                        None => {}
                    }
                    // Pending deliveries open their own Turn at the driver's next decision.
                    let pending: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM delivery WHERE recipient_id=?1 AND state='pending')",
                        [&run],
                        |row| row.get(0),
                    )?;
                    if pending {
                        return refused("turn_active");
                    }
                    let now = state::now();
                    let turn = state::create_turn_tx(&tx, &target, &run, &now, &now, None)?;
                    tx.commit()?;
                    Ok(json!({"kind":"started","run_id":run,"turn_id":turn}))
                })
                .await
                .map_err(storage_error)
        };
        if let Ok(started) = &result
            && let Some(turn) = started["turn_id"].as_str()
        {
            handler.wake_turn = Some(turn.to_owned());
        }
        drop(entries);
        self.store
            .finalize_internal(operation, result.clone())
            .await?;
        if result
            .as_ref()
            .is_ok_and(|started| started["kind"] == "started")
        {
            self.kick_quiet(thread).await;
        }
        result
    }

    pub(super) async fn update_agent_turn(
        &self,
        key: HandlerKey,
        attempt: &str,
        call: TurnCall,
    ) -> Result<Value, ApiError> {
        let (sender, terminal) = {
            let mut entries = self.agent_handlers.entries.lock().await;
            let handler = exact_handler(&mut entries, &key)?;
            self.require_agent_generation(&key.connection, &handler.generation)?;
            if let Some(retired) = handler.retired.exact(attempt) {
                let terminal = retired.terminal.clone();
                drop(entries);
                return terminal.as_ref().map_or_else(
                    || Err(failure("Agent Turn retired without a finish receipt")),
                    |finished| finished.reply(call),
                );
            }
            let turn = handler
                .turns
                .iter()
                .find(|turn| turn.attempt == attempt && turn.pull.is_some())
                .ok_or_else(|| failure("Agent Turn was not granted to this handler"))?;
            if let Some(finished) = turn.terminal.get().cloned() {
                drop(entries);
                return finished.reply(call);
            }
            (turn.commands.clone(), turn.terminal.clone())
        };
        let result = driver::delegated::call(&sender, call.clone()).await;
        if result.is_err()
            && let Some(finished) = terminal.get()
        {
            return finished.reply(call);
        }
        result
    }

    pub(super) async fn wait_agent_handler(
        &self,
        key: HandlerKey,
        pull: String,
        attempt: Option<&str>,
        input: bool,
    ) -> Result<Value, ApiError> {
        #[cfg(test)]
        if let Some(cut) = self.agent_handlers.pull_cut.lock().await.as_mut()
            && cut.operation == pull
            && cut.reserved.is_none()
            && let Some(repeated) = cut.repeated.take()
        {
            let _ = repeated.send(());
        }
        let slot = exact_handler(&mut *self.agent_handlers.entries.lock().await, &key)?
            .slot
            .clone();
        let subscription = self.waits.keyed.subscribe([wake(&slot)]);
        let deadline = tokio::time::Instant::now()
            + std::time::Duration::from_millis(crate::protocol::DEFAULT_WAIT_TIMEOUT_MS);
        loop {
            let mut entries = self.agent_handlers.entries.lock().await;
            let handler = exact_handler(&mut entries, &key)?;
            // An already-issued Check keeps its generation until it settles.
            if handler.slot.thread.is_some() {
                self.require_agent_generation(&key.connection, &handler.generation)?;
            }
            let mut completion = handler.completion.clone();
            if let Some(attempt) = attempt {
                if let Some(retired) = handler.retired.exact(attempt) {
                    return Ok(retired.observation());
                }
                // Asked for, and declared by this session (#730). The session's
                // report can arrive while this wait is parked: its wake makes the
                // loop read the capability again.
                let mid_turn_input = input
                    && handler
                        .capabilities
                        .as_ref()
                        .is_some_and(|capabilities| capabilities.mid_turn_input);
                let turn = handler
                    .turns
                    .iter()
                    .find(|turn| turn.attempt == attempt && turn.pull.is_some())
                    .ok_or_else(|| failure("Agent Turn was not granted to this handler"))?;
                let cancel = turn.cancel.clone();
                let sender = turn.commands.clone();
                let thread = turn.scope[0].clone();
                let admitted = turn.admitted.load(std::sync::atomic::Ordering::Acquire);
                drop(entries);
                // A session that can steer sees the Thread's held messages in
                // send order; nothing is claimed until its ack joins them (#730).
                if mid_turn_input && admitted && !cancel.is_cancelled() {
                    let messages = held_turn_input(self, &thread).await?;
                    if !messages.is_empty() {
                        return Ok(
                            json!({"kind":"input","attempt_id":attempt,"messages":messages}),
                        );
                    }
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Ok(json!({"kind":"cancelled","attempt_id":attempt})),
                    _ = sender.closed() => return Ok(json!({"kind":"retired","attempt_id":attempt})),
                    _ = tokio::time::sleep_until(deadline) => return Ok(json!({"kind":"timeout","attempt_id":attempt})),
                    _ = subscription.notify.notified(), if input => continue,
                }
            }
            if let Some(replay) = handler.retired.pull(&pull) {
                return Ok(replay);
            }
            if let Some(turn) = handler
                .turns
                .iter()
                .find(|turn| turn.pull.as_deref() == Some(&pull))
            {
                if turn.cancel.is_cancelled()
                    || turn.commands.is_closed()
                    || turn.terminal.get().is_some()
                {
                    let kind = if turn.cancel.is_cancelled() {
                        "cancelled"
                    } else {
                        "retired"
                    };
                    return Ok(json!({"kind":kind,"attempt_id":turn.attempt}));
                }
                let sender = turn.commands.clone();
                drop(entries);
                return driver::delegated::call(&sender, TurnCall::Grant(pull)).await;
            }
            let identity =
                || json!({"kind":"agent_pull","handler":crate::digest::sha256_hex(&key.token)});
            {
                let mut checks = self.agent_handlers.checks.lock().await;
                self.reclaim_agent_checks(&mut checks).await?;
                let digest = crate::digest::sha256_hex(&pull);
                let owned = |check: &Check| {
                    check.connection == key.connection && check.handler_token == key.token
                };
                if let Some((id, check)) = checks
                    .iter()
                    .find(|(_, check)| owned(check) && check.pull.as_ref() == Some(&digest))
                {
                    if check.deadline <= tokio::time::Instant::now() {
                        self.settle_agent_check(id, check, check.retirement(None), || ())
                            .await?;
                    }
                    if let Some(result) = check.result.borrow().as_ref() {
                        return Ok(
                            json!({"kind":"check_retired","check_id":check.id,"result":result}),
                        );
                    }
                    return Ok(check_grant(check));
                }
                if let Some((id, check)) = checks.iter_mut().find(|(_, check)| {
                    owned(check) && check.pull.is_none() && check.result.borrow().is_none()
                }) {
                    match self
                        .store
                        .reserve_internal(pull.clone(), identity())
                        .await?
                    {
                        db::RuntimeReservation::New(_) => (),
                        saved => return replay_unbound_pull(saved),
                    }
                    #[cfg(test)]
                    let clock = {
                        let mut cut = self.agent_handlers.pull_cut.lock().await;
                        cut.as_mut()
                            .filter(|cut| cut.operation == pull)
                            .and_then(|cut| {
                                let reserved = cut.reserved.take()?;
                                let _ = reserved.send(check.deadline);
                                cut.resume.take()
                            })
                    };
                    #[cfg(test)]
                    let now = match clock {
                        Some(clock) => clock.await.expect("pull admission clock released"),
                        None => tokio::time::Instant::now(),
                    };
                    #[cfg(not(test))]
                    let now = tokio::time::Instant::now();
                    if let Some(grant) = check.grant(&digest, now) {
                        self.store
                            .finalize_internal(pull, Ok(json!({"kind":"agent_identity_admitted"})))
                            .await?;
                        return Ok(grant);
                    }
                    self.settle_agent_check(id, check, check.retirement(None), || ())
                        .await?;
                    let timeout = json!({"kind":"timeout"});
                    self.store
                        .finalize_internal(pull, Ok(timeout.clone()))
                        .await?;
                    return Ok(timeout);
                }
            }
            if let Some(saved) = self.store.lookup_internal(&pull, identity()).await? {
                return replay_unbound_pull(saved);
            }
            if let Some(turn) = handler.turns.iter_mut().find(|turn| {
                turn.pull.is_none() && !turn.cancel.is_cancelled() && !turn.commands.is_closed()
            }) {
                self.admit_agent_identity(&pull, identity()).await?;
                turn.pull = Some(pull.clone());
                let sender = turn.commands.clone();
                drop(entries);
                return driver::delegated::call(&sender, TurnCall::Grant(pull)).await;
            }
            self.store
                .operation_epoch
                .validate_new(&pull, "Agent pull identity has expired")?;
            // A check handler with no unsettled check ends at its next pull,
            // after any replay of its own earlier pulls was answered above.
            if handler.slot.thread.is_none() {
                let unsettled = self
                    .agent_handlers
                    .checks
                    .lock()
                    .await
                    .values()
                    .any(|check| {
                        check.connection == key.connection
                            && check.handler_token == key.token
                            && check.result.borrow().is_none()
                    });
                if !unsettled {
                    let slot = handler.slot.clone();
                    self.retire_slot(&mut entries, &slot, None).await;
                    return Ok(json!({"kind":"cancelled"}));
                }
            }
            drop(entries);
            tokio::select! {
                _ = subscription.notify.notified() => {},
                _ = completion.wait_for(Option::is_some) => return Ok(json!({"kind":"cancelled"})),
                _ = tokio::time::sleep_until(deadline) => return Ok(json!({"kind":"timeout"})),
            }
        }
    }

    pub(super) async fn finish_agent_check(
        &self,
        args: CheckFinishArgs,
        operation: String,
    ) -> Result<Value, ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let mut checks = self.agent_handlers.checks.lock().await;
        self.reclaim_agent_checks(&mut checks).await?;
        let (requester, check) = checks
            .iter_mut()
            .find(|(_, check)| {
                check.id == args.check_id
                    && check.connection == args.handler.connection
                    && check.handler_token == args.handler.token
                    && check.pull.is_some()
            })
            .ok_or_else(|| failure("Agent check was not granted to this handler"))?;
        let operation = crate::digest::sha256_hex(operation);
        if check.stage != args.report.stage()
            || check
                .finish
                .as_ref()
                .is_some_and(|(id, report)| *id != operation || *report != args.report)
        {
            return Err(ApiError::new(
                ErrorCode::OperationConflict,
                "Agent check result changed on replay",
            ));
        }
        if check.finish.is_some() {
            return Ok(json!({"kind":"reported"}));
        }
        if check.deadline <= tokio::time::Instant::now() {
            self.settle_agent_check(requester, check, check.retirement(None), || ())
                .await?;
        }
        if check.result.borrow().is_some() {
            return Err(failure("Agent check is retired"));
        }
        let handler = exact_handler(&mut entries, &args.handler)?;
        let mut result = runtime::encode_result(
            &args.report,
            ErrorCode::IoFailed,
            "Cannot encode agent check report",
        )?;
        result["disposition"] = json!("reported");
        self.settle_agent_check(requester, check, result, || {
            if let CheckReport::Handshake {
                launchable,
                protocol_supported,
                capabilities,
                ..
            } = &args.report
            {
                handler.generation.set_capabilities(
                    (*launchable && *protocol_supported).then(|| capabilities.clone()),
                );
            }
        })
        .await?;
        check.finish = Some((operation, args.report));
        Ok(json!({"kind":"reported"}))
    }
}

fn replay_unbound_pull(saved: db::RuntimeReservation) -> Result<Value, ApiError> {
    match saved {
        db::RuntimeReservation::Saved(Ok(result)) if result["kind"] == "timeout" => Ok(result),
        db::RuntimeReservation::Saved(Err(error)) => Err(error),
        _ => Err(super::receipt::expired_error()),
    }
}

fn check_grant(check: &Check) -> Value {
    let mut grant = json!({"kind":"check","check_id":check.id,"stage":check.stage});
    if check.stage == CheckStage::Reply {
        grant["prompt"] = json!(REPLY_CHECK_PROMPT);
    }
    grant
}

fn exact_handler<'a>(
    entries: &'a mut Entries,
    key: &HandlerKey,
) -> Result<&'a mut Handler, ApiError> {
    let slot = entries
        .capabilities
        .get(&key.token)
        .filter(|slot| slot.connection == key.connection)
        .ok_or_else(|| failure("Agent handler is not current"))?;
    let handler = entries
        .slots
        .get_mut(slot)
        .expect("indexed handler installed");
    if handler.completion.borrow().is_some() || handler.completion.has_changed().is_err() {
        return Err(failure("Agent handler is not current"));
    }
    Ok(handler)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Transmits or checks the reservation deadline on the controlled Tokio clock"
    )]
    fn reply_check_grant_and_retirement_use_the_same_deadline() {
        let reserved_at = crate::test_clock::tokio_now();
        let deadline = reserved_at + std::time::Duration::from_secs(1);
        let check = || Check {
            id: "check".into(),
            connection: "fixture".into(),
            stage: CheckStage::Reply,
            handler_token: "handler".into(),
            deadline,
            pull: None,
            finish: None,
            result: watch::channel(None).0,
        };
        let mut late = check();
        assert!(late.grant("reserved-pull", deadline).is_none());
        assert!(late.pull.is_none());
        assert_eq!(late.retirement(None)["disposition"], "unavailable");
        let mut admitted = check();
        assert_eq!(
            admitted.grant("reserved-pull", reserved_at).unwrap()["stage"],
            "reply"
        );
        assert!(admitted.grant("second-pull", deadline).is_none());
        assert_eq!(admitted.retirement(None)["disposition"], "uncertain");
    }

    #[test]
    fn retired_pull_expires_without_becoming_a_fresh_pull() {
        let mut retired = RetiredTurns::default();
        for number in 0..=TURN_REPLAY_LIMIT {
            let (commands, mut inbox) = tokio::sync::mpsc::channel(1);
            retired.insert(TurnLane {
                attempt: format!("attempt-{number}"),
                scope: Default::default(),
                admitted: Default::default(),
                pull: Some(format!("pull-{number}")),
                finished_with_background: false,
                commands,
                cancel: CancellationToken::new(),
                terminal: Arc::new(std::sync::OnceLock::new()),
            });
            assert!(matches!(
                inbox.try_recv(),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
            ));
        }
        assert!(retired.pull("pull-0").is_none());
        assert_eq!(
            retired.pull("pull-1").unwrap(),
            json!({"kind":"retired","attempt_id":"attempt-1"})
        );
        assert!(retired.pull("new").is_none());
    }

    use shellboy_protocol::agent::{AuthState, Capabilities, WaitArgs};

    const CHILD: &str = "control::agent_handlers::tests::check_child";

    #[test]
    fn check_child() {
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: std::env::var("SHELLBOY_AGENT_CONNECTION").unwrap(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let first = crate::ipc::call(
                    &data,
                    Command::AgentTurnWait(WaitArgs {
                        input: false,
                        handler: key.clone(),
                        attempt_id: None,
                    }),
                    None,
                    None,
                )
                .await
                .unwrap()
                .result
                .unwrap();
                assert_eq!(first["kind"], "check");
                if let Ok(address) = std::fs::read_to_string(data.join("check-rendezvous")) {
                    use std::io::{Read, Write};
                    let mut gate = std::net::TcpStream::connect(address).unwrap();
                    gate.write_all(b"g").unwrap();
                    gate.read_exact(&mut [0]).unwrap();
                }
                let report = match first["stage"].as_str() {
                    Some("reply") => {
                        assert_eq!(first["prompt"], REPLY_CHECK_PROMPT);
                        CheckReport::Reply {
                            received_reply: true,
                        }
                    }
                    Some("handshake") => {
                        assert!(first.get("prompt").is_none());
                        CheckReport::Handshake {
                            launchable: true,
                            protocol_supported: true,
                            auth: AuthState::Unknown,
                            auth_label: None,
                            launch_failure: None,
                            capabilities: Capabilities {
                                model_options: true,
                                models: vec![
                                    shellboy_protocol::agent::AgentOption {
                                        value: "fixture/fast".into(),
                                        name: Some("Fixture Fast".into()),
                                    },
                                    shellboy_protocol::agent::AgentOption {
                                        value: "fixture/careful".into(),
                                        name: None,
                                    },
                                ],
                                ..Default::default()
                            },
                        }
                    }
                    _ => panic!("unknown check stage"),
                };
                let args = CheckFinishArgs {
                    handler: key,
                    check_id: first["check_id"].as_str().unwrap().into(),
                    report,
                };
                let submit = |args, operation| {
                    crate::ipc::call(&data, Command::AgentCheckFinish(args), operation, None)
                };
                let first = submit(args.clone(), None).await.unwrap();
                assert_eq!(first.result.unwrap()["kind"], "reported");
                assert_eq!(
                    submit(args, Some(first.operation_id))
                        .await
                        .unwrap()
                        .result
                        .unwrap()["kind"],
                    "reported"
                );
            });
    }

    async fn saved_session(
        owner: &DataOwner,
        thread: &str,
        connection: &str,
    ) -> (Option<String>, Vec<Value>) {
        let definition = owner.loaded.config.connections[connection]
            .agent
            .clone()
            .unwrap();
        let connection = connection.to_owned();
        let thread = thread.to_owned();
        owner.db.call(move |db| {
            let raw: Option<String> = db.query_row("SELECT backend_session FROM thread WHERE id=?1", [&thread], |row| row.get(0))?;
            let session = raw.map(|raw| crate::config::AgentSession::recover(&raw, &connection, &definition).expect("current saved session identity"));
            let mut query = db.prepare("SELECT n.payload_json FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.kind='event' AND json_extract(n.payload_json,'$.kind')='agent_session_started_fresh' ORDER BY p.ordinal")?;
            let notices = query.query_map([thread], |row| row.get::<_, String>(0))?.map(|raw| {
                let notice: Value = serde_json::from_str(&raw?).unwrap();
                Ok(json!([notice["start"], notice["cause"]]))
            }).collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((session, notices))
        }).await.unwrap()
    }

    #[test]
    fn turn_child() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, SessionUpdate, Update};
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let diagnostic = data.join("turn-child-panic.txt");
        std::panic::set_hook(Box::new(move |failure| {
            let _ = std::fs::write(&diagnostic, failure.to_string());
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let invoke = |command, operation| crate::ipc::call(&data, command, operation, None);
                let wait = Command::AgentTurnWait(WaitArgs {
                    input: false,
                    handler: key.clone(),
                    attempt_id: None,
                });
                let mut ask_run = None;
                for prompt in 0..5 {
                    let first = invoke(wait.clone(), None).await.unwrap();
                    let grant = first.result.unwrap_or_else(|| panic!("{:?}", first.error));
                    assert_eq!(grant["kind"], "turn");
                    let input = grant["input"].as_array().unwrap();
                    let texts = input
                        .iter()
                        .filter_map(|item| item.pointer("/content/0/text").and_then(Value::as_str));
                    let update_session = |session| {
                        invoke(
                            Command::AgentTurnAppend(AppendArgs {
                                handler: key.clone(),
                                attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                                update: Update::Session {
                                    session,
                                    capabilities: shellboy_protocol::agent::SessionCapabilities {
                                        load_session: false,
                                        mid_turn_input: false,
                                    },
                                },
                            }),
                            None,
                        )
                    };
                    match prompt {
                        0 => {
                            assert!(texts.clone().any(|text| text == "fixture input"));
                            let attachments = grant["attachments"].as_array().unwrap();
                            assert_eq!(attachments.len(), 1);
                            assert!(
                                attachments[0]["content"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .any(|part| {
                                        part["type"] == "input_image"
                                            && part["image_url"].as_str().is_some_and(|url| {
                                                url.starts_with("data:image/png;base64,")
                                            })
                                    }),
                                "{attachments:?}"
                            );
                            assert_eq!(grant["session"], json!({"mode":"fresh"}));
                            assert_eq!(
                                grant["instructions"].as_str().unwrap().split("\n\n").next(),
                                Some(crate::control::request_parts::AGENT_PREAMBLE)
                            );
                            assert_eq!(grant["model"], "fixture/careful");
                            let edited = invoke(
                                Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                                    thread_id: grant["thread_id"].as_str().map(str::to_owned),
                                    title: Some("unrelated title edit".into()),
                                    ..Default::default()
                                })),
                                None,
                            )
                            .await
                            .unwrap();
                            assert!(edited.ok, "{:?}", edited.error);
                            let opened = update_session(SessionUpdate::Fresh {
                                id: "fixture-session".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(opened.result.unwrap()["kind"], "accepted");
                        }
                        1 => {
                            assert!(texts.clone().any(|text| text.contains("fixture ask")));
                            assert_eq!(
                                grant["session"],
                                json!({"mode":"continue", "id":"fixture-session"})
                            );
                            let loaded = update_session(SessionUpdate::Loaded {
                                id: "fixture-session".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(loaded.result.unwrap()["kind"], "accepted");
                            ask_run = Some(grant["run_id"].clone());
                        }
                        2 => {
                            assert_eq!(Some(&grant["run_id"]), ask_run.as_ref());
                            let reminder = texts
                                .filter_map(|text| text.strip_prefix("Shellboy event v1: "))
                                .filter_map(|record| serde_json::from_str::<Value>(record).ok())
                                .find(|record| record["kind"] == "reply_reminder")
                                .expect("ordinary Ask reminder");
                            let message_id =
                                reminder["message_ids"][0].as_str().unwrap().to_owned();
                            let reply = invoke(
                                Command::MessageGet(crate::protocol::MessageTarget {
                                    message_id,
                                    source_thread_id: None,
                                }),
                                None,
                            )
                            .await
                            .unwrap();
                            assert_eq!(
                                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))["reply"]
                                    ["state"],
                                "pending"
                            );
                        }
                        3 => {
                            assert!(texts.clone().any(|text| text == "quiet cancellation"));
                            let turn_id = grant["turn_id"].as_str().unwrap().to_owned();
                            let observe = |attempt_id| {
                                Command::AgentTurnWait(WaitArgs {
                                    input: false,
                                    handler: key.clone(),
                                    attempt_id: Some(attempt_id),
                                })
                            };
                            let unknown = invoke(observe(uuid::Uuid::new_v4().to_string()), None)
                                .await
                                .unwrap();
                            assert_eq!(unknown.error.unwrap().code, ErrorCode::InvalidState);
                            let attempt = grant["attempt_id"].as_str().unwrap().to_owned();
                            let (observed, interrupted) = tokio::join!(
                                invoke(observe(attempt), None),
                                invoke(
                                    Command::TurnInterrupt(crate::protocol::TurnTarget { turn_id }),
                                    None
                                ),
                            );
                            let observed = observed.unwrap();
                            let cancelled =
                                json!({"kind":"cancelled","attempt_id":grant["attempt_id"]});
                            assert_eq!(
                                observed
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", observed.error)),
                                cancelled
                            );
                            assert_eq!(interrupted.unwrap().result.unwrap()["requested"], true);
                            let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                            let late = invoke(
                                Command::AgentTurnAppend(AppendArgs {
                                    handler: key.clone(),
                                    attempt_id: attempt_id.clone(),
                                    update: Update::Text {
                                        delta: "must not be adopted".into(),
                                    },
                                }),
                                None,
                            )
                            .await
                            .unwrap();
                            assert_eq!(late.result.unwrap(), cancelled);
                            let late_session = update_session(SessionUpdate::Handoff {
                                id: "must-not-save".into(),
                                cause: Some(shellboy_protocol::agent::ResumeUnavailable::NotFound),
                            })
                            .await
                            .unwrap();
                            assert_eq!(late_session.result.unwrap(), cancelled);
                            let finish = |outcome| {
                                Command::AgentTurnFinish(FinishArgs {
                                    background_pending: false,
                                    reported_selection: None,
                                    context: None,
                                    failure_reason: None,
                                    handler: key.clone(),
                                    attempt_id: attempt_id.clone(),
                                    outcome,
                                    usage: None,
                                })
                            };
                            let late = invoke(finish(Outcome::Completed), None).await.unwrap();
                            assert_eq!(late.result.unwrap(), cancelled);
                            let settle = finish(Outcome::Cancelled);
                            let settled = invoke(settle.clone(), None).await.unwrap();
                            assert_eq!(settled.result.unwrap(), cancelled);
                            assert_eq!(
                                invoke(settle, Some(settled.operation_id))
                                    .await
                                    .unwrap()
                                    .result
                                    .unwrap(),
                                cancelled
                            );
                            continue;
                        }
                        _ => {
                            assert!(texts.clone().any(|text| text == "fixture crash"));
                            assert_eq!(
                                grant["session"],
                                json!({"mode":"continue","id":"fixture-session"})
                            );
                            let line = grant["instructions"].as_str().unwrap();
                            assert!(line.ends_with("Page History as needed."));
                            assert!(line.contains(&format!(
                                "shellboy history window --thread {}",
                                grant["thread_id"].as_str().unwrap()
                            )));
                            let replacement = SessionUpdate::Handoff {
                                id: "replacement".into(),
                                cause: Some(shellboy_protocol::agent::ResumeUnavailable::NotFound),
                            };
                            let opened = update_session(replacement.clone()).await.unwrap();
                            assert_eq!(opened.result.unwrap()["kind"], "accepted");
                            assert_eq!(
                                update_session(replacement)
                                    .await
                                    .unwrap()
                                    .error
                                    .unwrap()
                                    .code,
                                ErrorCode::OperationConflict
                            );
                            let response = invoke(
                                Command::AgentTurnAppend(AppendArgs {
                                    handler: key.clone(),
                                    attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                                    update: Update::Text {
                                        delta: "preview before crash".into(),
                                    },
                                }),
                                None,
                            )
                            .await
                            .unwrap();
                            assert_eq!(response.result.unwrap()["kind"], "accepted");
                            std::process::exit(17);
                        }
                    }
                    assert_eq!(
                        invoke(wait.clone(), Some(first.operation_id.clone()))
                            .await
                            .unwrap()
                            .result
                            .unwrap(),
                        grant
                    );
                    let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                    let append = |update| {
                        Command::AgentTurnAppend(AppendArgs {
                            handler: key.clone(),
                            attempt_id: attempt_id.clone(),
                            update,
                        })
                    };
                    let text = append(Update::Text {
                        delta: "delegated answer".into(),
                    });
                    let acknowledged = invoke(text, None).await.unwrap();
                    assert_eq!(acknowledged.result.unwrap()["kind"], "accepted");
                    use shellboy_protocol::agent::PolicyDecision;
                    let approval = |call_id: &str, decision| Update::ToolApproval {
                        call_id: call_id.into(),
                        decision,
                    };
                    let refused =
                        invoke(append(approval("external", PolicyDecision::Allowed)), None)
                            .await
                            .unwrap();
                    assert_eq!(refused.error.unwrap().code, ErrorCode::InvalidArgument);
                    for (call_id, decision, output) in [
                        ("external", PolicyDecision::Allowed, "delegated tool result"),
                        (
                            "denied",
                            PolicyDecision::Denied,
                            "not executed by handler policy",
                        ),
                    ] {
                        let call = Update::ToolCall {
                            call_id: call_id.into(),
                            name: "fixture".into(),
                            arguments: "{}".into(),
                        };
                        assert!(invoke(append(call), None).await.unwrap().ok);
                        let approved = append(approval(call_id, decision));
                        let receipt = invoke(approved.clone(), None).await.unwrap();
                        assert_eq!(receipt.result.unwrap()["kind"], "accepted");
                        assert_eq!(
                            invoke(approved, None).await.unwrap().error.unwrap().code,
                            ErrorCode::InvalidArgument
                        );
                        assert!(
                            invoke(
                                append(Update::ToolResult {
                                    call_id: call_id.into(),
                                    output: output.into()
                                }),
                                None
                            )
                            .await
                            .unwrap()
                            .ok
                        );
                    }
                    let finish = Command::AgentTurnFinish(FinishArgs {
                        background_pending: false,
                        context: (prompt == 0).then_some(
                            shellboy_protocol::agent::ContextOccupancy {
                                used: 4321,
                                size: 200_000,
                            },
                        ),
                        reported_selection: (prompt == 0).then(|| {
                            shellboy_protocol::agent::ReportedSelection {
                                model: Some("fixture/substitute".into()),
                                model_name: Some("Fixture Substitute".into()),
                                effort: Some("different".into()),
                            }
                        }),
                        failure_reason: None,
                        handler: key.clone(),
                        attempt_id,
                        outcome: Outcome::Completed,
                        usage: (prompt == 0).then_some(shellboy_protocol::agent::AttemptUsage {
                            input_tokens: Some(11),
                            cached_tokens: Some(0),
                            output_tokens: Some(3),
                            ..Default::default()
                        }),
                    });
                    let response = invoke(finish.clone(), None).await.unwrap();
                    assert_eq!(
                        response
                            .result
                            .unwrap_or_else(|| panic!("{:?}", response.error))["kind"],
                        "reported"
                    );
                    if prompt == 0 {
                        let Command::AgentTurnFinish(original) = &finish else {
                            unreachable!()
                        };
                        let mut changed_usage = original.clone();
                        assert_eq!(changed_usage.usage.as_ref().unwrap().cached_tokens, Some(0));
                        changed_usage.usage.as_mut().unwrap().cached_tokens = None;
                        let mut changed_selection = original.clone();
                        changed_selection
                            .reported_selection
                            .as_mut()
                            .unwrap()
                            .effort = None;
                        for (field, changed) in
                            [("usage", changed_usage), ("selection", changed_selection)]
                        {
                            let replay = invoke(
                                Command::AgentTurnFinish(changed),
                                Some(response.operation_id.clone()),
                            )
                            .await
                            .unwrap();
                            assert_eq!(
                                replay.error.unwrap().code,
                                ErrorCode::OperationConflict,
                                "changed {field}"
                            );
                        }
                    }
                    assert_eq!(
                        invoke(finish, Some(response.operation_id))
                            .await
                            .unwrap()
                            .result
                            .unwrap()["kind"],
                        "reported"
                    );
                    let retired = invoke(wait.clone(), Some(first.operation_id))
                        .await
                        .unwrap();
                    assert_eq!(
                        retired.result.unwrap(),
                        json!({"kind":"retired","attempt_id":grant["attempt_id"]})
                    );
                }
            });
    }

    /// #725 handler: scripted by the newest user text of each grant.
    #[test]
    fn grant_settle_child() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, SessionUpdate, Update};
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let diagnostic = data.join("grant-settle-child-panic.txt");
        std::panic::set_hook(Box::new(move |failure| {
            let _ = std::fs::write(&diagnostic, failure.to_string());
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let invoke = |command| crate::ipc::call(&data, command, None, None);
                loop {
                    let pulled = invoke(Command::AgentTurnWait(WaitArgs {
                        input: false,
                        handler: key.clone(),
                        attempt_id: None,
                    }))
                    .await
                    .unwrap();
                    let grant = pulled
                        .result
                        .unwrap_or_else(|| panic!("{:?}", pulled.error));
                    assert_eq!(grant["kind"], "turn");
                    let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                    let input = grant["input"].as_array().unwrap();
                    // Every granted item is model input; History notices are not (#725).
                    assert!(
                        input
                            .iter()
                            .all(|item| item.get("role").is_some() || item.get("type").is_some()),
                        "{input:?}"
                    );
                    let text = input
                        .iter()
                        .rev()
                        .filter(|item| item["role"] == "user")
                        .find_map(|item| item.pointer("/content/0/text").and_then(Value::as_str))
                        // A Turn that carries interrupted input may grant no user text.
                        .unwrap_or_default()
                        .to_owned();
                    if text.starts_with("inspect:") {
                        std::fs::write(data.join("inspected-grant.json"), grant.to_string())
                            .unwrap();
                    }
                    let append = |update| {
                        invoke(Command::AgentTurnAppend(AppendArgs {
                            handler: key.clone(),
                            attempt_id: attempt_id.clone(),
                            update,
                        }))
                    };
                    let session = match &grant["session"]["mode"] {
                        mode if mode == "continue" => SessionUpdate::Loaded {
                            id: grant["session"]["id"].as_str().unwrap().into(),
                        },
                        mode if mode == "fresh" => SessionUpdate::Fresh {
                            id: "settle-session".into(),
                        },
                        mode if mode == "handoff" && text.starts_with("inspect:") => {
                            SessionUpdate::Handoff {
                                id: "settle-session".into(),
                                cause: None,
                            }
                        }
                        mode => panic!("unexpected session mode {mode}"),
                    };
                    let report = || async {
                        let opened = append(Update::Session {
                            session: session.clone(),
                            capabilities: shellboy_protocol::agent::SessionCapabilities {
                                load_session: true,
                                // #730 scenarios: only a "steer" session declares mid-turn input.
                                mid_turn_input: text.starts_with("steer"),
                            },
                        })
                        .await
                        .unwrap();
                        assert_eq!(
                            opened
                                .result
                                .unwrap_or_else(|| panic!("{:?}", opened.error))["kind"],
                            "accepted"
                        );
                    };
                    // One scenario reports its session only after its input wait is parked.
                    let report_late = text == "steer: report after the wait is parked";
                    if !report_late {
                        report().await;
                    }
                    let mut background_pending = false;
                    let send_held = |body: &'static str| {
                        let thread = grant["thread_id"].as_str().map(str::to_owned);
                        async move {
                            let sent =
                                invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                                    max_model_requests: None,
                                    resume_recovery: false,
                                    human: true,
                                    sender_label: None,
                                    deliver: crate::protocol::Deliver::Next,
                                    thread_id: thread,
                                    text: body.into(),
                                }))
                                .await
                                .unwrap();
                            let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
                            assert_eq!(sent["delivery_status"], "held", "{sent}");
                            sent["message_id"].as_str().unwrap().to_owned()
                        }
                    };
                    let wait_input = || async {
                        let waited = invoke(Command::AgentTurnWait(WaitArgs {
                            input: true,
                            handler: key.clone(),
                            attempt_id: Some(attempt_id.clone()),
                        }))
                        .await
                        .unwrap();
                        waited
                            .result
                            .unwrap_or_else(|| panic!("{:?}", waited.error))
                    };
                    let ack = |message_ids: Vec<String>| append(Update::Input { message_ids });
                    let mut answer = true;
                    // A Finish Core refuses and recovers instead (#757).
                    let mut finish_refused = false;
                    let mut failure_reason = None;
                    // The test releases this once the wait below is parked at Core.
                    let parked = |name: &'static str| {
                        let (data, wait) = (
                            data.clone(),
                            invoke(Command::AgentTurnWait(WaitArgs {
                                input: text != "steer: no input when the wait does not ask",
                                handler: key.clone(),
                                attempt_id: Some(attempt_id.clone()),
                            })),
                        );
                        async move {
                            std::fs::write(data.join("parked"), name).unwrap();
                            wait.await.unwrap().result.unwrap()
                        }
                    };
                    let finish_when_released = async || {
                        crate::test_watchdog::wait_for_condition(
                            "the test releases the finish",
                            async || std::fs::exists(data.join("release")).unwrap().then_some(()),
                        )
                        .await
                        .unwrap();
                        let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                            background_pending: false,
                            reported_selection: None,
                            context: None,
                            failure_reason: None,
                            handler: key.clone(),
                            attempt_id: attempt_id.clone(),
                            outcome: Outcome::Completed,
                            usage: None,
                        }))
                        .await
                        .unwrap();
                        assert_eq!(finished.result.unwrap()["kind"], "reported");
                    };
                    let outcome = match text.as_str() {
                        // #730: a parked wait that does not ask for input never gets it,
                        // and a session without the capability never gets it either.
                        "steer: no input when the wait does not ask"
                        | "plain: no input without the capability" => {
                            send_held("held while the wait is parked").await;
                            let (waited, ()) =
                                tokio::join!(parked("no-input"), finish_when_released());
                            assert_eq!(waited["kind"], "retired", "{waited}");
                            continue;
                        }
                        // #730: the wait is parked before the session report, and a message is
                        // held before the report too; storing the report wakes the wait.
                        "steer: report after the wait is parked" => {
                            let (waited, ()) = tokio::join!(parked("before-report"), async {
                                crate::test_watchdog::wait_for_condition(
                                    "the test releases the report",
                                    async || {
                                        std::fs::exists(data.join("report")).unwrap().then_some(())
                                    },
                                )
                                .await
                                .unwrap();
                                report().await;
                            });
                            assert_eq!(waited["kind"], "input", "{waited}");
                            let id = waited["messages"][0]["message_id"]
                                .as_str()
                                .unwrap()
                                .to_owned();
                            let joined = ack(vec![id]).await.unwrap();
                            assert_eq!(
                                joined
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", joined.error))["kind"],
                                "accepted"
                            );
                            Outcome::Completed
                        }
                        // #730: the wait is parked first; the held send wakes it (the real order).
                        "steer: input after the wait is parked" => {
                            let first = append(Update::Text {
                                delta: "before the join".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(first.result.unwrap()["kind"], "accepted");
                            let waited = parked("input").await;
                            assert_eq!(waited["kind"], "input", "{waited}");
                            let id = waited["messages"][0]["message_id"]
                                .as_str()
                                .unwrap()
                                .to_owned();
                            let joined = ack(vec![id]).await.unwrap();
                            assert_eq!(
                                joined
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", joined.error))["kind"],
                                "accepted"
                            );
                            Outcome::Completed
                        }
                        // #730, #757: acked while a call is open, it joins at once; the
                        // pair is saved after it, where its result arrives.
                        "steer: join after the tool results" => {
                            let call = append(Update::ToolCall {
                                call_id: "settles".into(),
                                name: "fixture".into(),
                                arguments: "{}".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(call.result.unwrap()["kind"], "accepted");
                            let held = send_held("joined after the tool results").await;
                            assert_eq!(wait_input().await["kind"], "input");
                            let joined = ack(vec![held]).await.unwrap();
                            assert_eq!(joined.result.unwrap()["kind"], "accepted");
                            let result = append(Update::ToolResult {
                                call_id: "settles".into(),
                                output: "done".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(
                                result
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", result.error))["kind"],
                                "accepted"
                            );
                            answer = false;
                            Outcome::Completed
                        }
                        // #757: overlapping calls. The inner result is saved with its
                        // call at once; the outer result waits behind open text, which
                        // Finish closes as the answer before that pair is saved.
                        "overlap: pairs save where their results arrive" => {
                            let accepted = |applied: crate::protocol::Response<Value>| {
                                assert_eq!(
                                    applied
                                        .result
                                        .unwrap_or_else(|| panic!("{:?}", applied.error))["kind"],
                                    "accepted"
                                );
                            };
                            let refused = |applied: crate::protocol::Response<Value>| {
                                assert_eq!(
                                    applied.error.unwrap().code,
                                    crate::protocol::ErrorCode::InvalidArgument
                                );
                            };
                            let call = |id: &str| Update::ToolCall {
                                call_id: id.into(),
                                name: "fixture".into(),
                                arguments: "{}".into(),
                            };
                            accepted(append(call("outer")).await.unwrap());
                            // Four MiB of finished inner pairs while the outer call stays
                            // open: only what is open counts toward the 1 MiB bound.
                            for index in 0..32 {
                                let id = format!("bulk-{index}");
                                accepted(append(call(&id)).await.unwrap());
                                accepted(
                                    append(Update::ToolResult {
                                        call_id: id,
                                        output: "x".repeat(128 * 1024),
                                    })
                                    .await
                                    .unwrap(),
                                );
                            }
                            for update in [
                                call("inner"),
                                Update::ToolResult {
                                    call_id: "inner".into(),
                                    output: "inner done".into(),
                                },
                                Update::Text {
                                    delta: "while outer runs".into(),
                                },
                                Update::ToolResult {
                                    call_id: "outer".into(),
                                    output: "outer done".into(),
                                },
                                Update::Text {
                                    delta: ", then done".into(),
                                },
                            ] {
                                accepted(append(update).await.unwrap());
                            }
                            // A result for a saved or an unknown ID, and a call whose ID is
                            // still held, are refused.
                            refused(
                                append(Update::ToolResult {
                                    call_id: "inner".into(),
                                    output: "again".into(),
                                })
                                .await
                                .unwrap(),
                            );
                            refused(
                                append(Update::ToolResult {
                                    call_id: "unknown".into(),
                                    output: "late".into(),
                                })
                                .await
                                .unwrap(),
                            );
                            refused(append(call("outer")).await.unwrap());
                            answer = false;
                            Outcome::Completed
                        }
                        // #820: what a client that asks reads while calls run.
                        "calls: the live list" => {
                            let thread = grant["thread_id"].as_str().unwrap().to_owned();
                            let wait = |thread: String, after: Option<String>, calls: bool| {
                                invoke(Command::EventsWait(crate::protocol::EventsWaitArgs {
                                    execution_thread_id: None,
                                    change_cursor: after,
                                    thread_ids: vec![thread],
                                    timeout_ms: 0,
                                    include_text: !calls,
                                    include_reasoning_activity: false,
                                    include_output: false,
                                    include_calls: calls,
                                    history_thread_ids: Vec::new(),
                                    outputs_thread_ids: Vec::new(),
                                    history_display: false,
                                    named_request_recipient: None,
                                    named_request_fence: None,
                                }))
                            };
                            let read = |after: Option<&Value>| {
                                let after = after
                                    .map(|page| page["change_cursor"].as_str().unwrap().to_owned());
                                let waited = wait(thread.clone(), after, true);
                                async move { waited.await.unwrap().result.unwrap() }
                            };
                            let accepted = async |update: Update| {
                                let applied = append(update).await.unwrap();
                                assert!(applied.ok, "{:?}", applied.error);
                            };
                            let names = |page: &Value| -> Vec<String> {
                                let rows = page["open_calls"].as_array().unwrap();
                                assert!(rows.iter().all(|row| {
                                    row["thread_id"] == thread.as_str()
                                        && row["attempt_id"] == attempt_id.as_str()
                                        && row.get("omitted").is_none()
                                }));
                                rows.iter()
                                    .flat_map(|row| row["calls"].as_array().unwrap())
                                    .map(|call| call["name"].as_str().unwrap().to_owned())
                                    .collect()
                            };
                            let call = |id: &str, arguments: &str| Update::ToolCall {
                                call_id: id.into(),
                                name: id.into(),
                                arguments: arguments.into(),
                            };
                            let result = |id: &str| Update::ToolResult {
                                call_id: id.into(),
                                output: "done".into(),
                            };
                            let before = read(None).await;
                            assert_eq!(before["open_calls"], json!([]));
                            accepted(call(
                                "Outer",
                                r#"{"command":"sleep 600","description":"Wait"}"#,
                            ))
                            .await;
                            let one = read(Some(&before)).await;
                            assert_eq!(
                                (&one["status"], &one["changes"]),
                                (&json!("text"), &json!([]))
                            );
                            assert_eq!(names(&one), ["Outer"]);
                            let outer = one["open_calls"][0]["calls"][0].clone();
                            assert_eq!(
                                outer["display"],
                                json!({"description":"Wait","argument_excerpt":"sleep 600"})
                            );
                            let cursor = before["change_cursor"].as_str().map(str::to_owned);
                            let text_only = wait(thread.clone(), cursor, false).await.unwrap();
                            let text_only = text_only.result.unwrap();
                            assert_eq!(text_only["status"], "timeout");
                            assert!(text_only.get("open_calls").is_none());
                            accepted(call("Inner", "{}")).await;
                            // A second client starts from the full list.
                            let joined = read(None).await;
                            assert_eq!(names(&joined), ["Outer", "Inner"]);
                            assert_eq!(joined["open_calls"][0]["calls"][0], outer);
                            accepted(result("Inner")).await;
                            let left = read(Some(&joined)).await;
                            assert_eq!(names(&left), ["Outer"]);
                            accepted(Update::Text {
                                delta: "while it runs".into(),
                            })
                            .await;
                            let painted = read(Some(&left)).await;
                            assert_eq!(names(&painted), ["Outer"]);
                            // Open text delays the save, not the end of the call.
                            accepted(result("Outer")).await;
                            let ended = read(Some(&painted)).await;
                            assert_eq!(
                                (&ended["status"], &ended["changes"], &ended["open_calls"]),
                                (&json!("text"), &json!([]), &json!([]))
                            );
                            answer = false;
                            Outcome::Completed
                        }
                        // #757 (c): the lane ends with the outer call still open, an
                        // inner pair saved and two real results waiting behind painted
                        // text, in reverse start order; each way out saves the waiting
                        // pairs in arrival order, then the open call.
                        "leave: exit with a call open"
                        | "leave: exit with a failing save"
                        | "leave: failure with a call open"
                        | "leave: finish with a call open"
                        | "leave: generation change at finish"
                        | "leave: interrupt with a call open"
                        | "leave: stop with a call open"
                        | "leave: limit with a call open" => {
                            for update in [
                                Update::ToolCall {
                                    call_id: "outer".into(),
                                    name: "fixture".into(),
                                    arguments: "{\"task\":\"read\"}".into(),
                                },
                                Update::ToolCall {
                                    call_id: "inner".into(),
                                    name: "fixture".into(),
                                    arguments: "{}".into(),
                                },
                                Update::ToolCall {
                                    call_id: "ahead".into(),
                                    name: "fixture".into(),
                                    arguments: "{}".into(),
                                },
                                Update::ToolCall {
                                    call_id: "behind".into(),
                                    name: "fixture".into(),
                                    arguments: "{}".into(),
                                },
                                Update::ToolResult {
                                    call_id: "inner".into(),
                                    output: "inner done".into(),
                                },
                                Update::Text {
                                    delta: "painted while outer runs".into(),
                                },
                                Update::ToolResult {
                                    call_id: "behind".into(),
                                    output: "behind done".into(),
                                },
                                Update::ToolResult {
                                    call_id: "ahead".into(),
                                    output: "ahead done".into(),
                                },
                            ] {
                                let applied = append(update).await.unwrap();
                                assert_eq!(
                                    applied
                                        .result
                                        .unwrap_or_else(|| panic!("{:?}", applied.error))["kind"],
                                    "accepted"
                                );
                            }
                            answer = false;
                            finish_refused = true;
                            match text.as_str() {
                                "leave: exit with a call open"
                                | "leave: exit with a failing save" => std::process::exit(0),
                                "leave: finish with a call open" => Outcome::Completed,
                                "leave: failure with a call open" => {
                                    finish_refused = false;
                                    failure_reason = Some(
                                        shellboy_protocol::agent::AgentFailureReason::NotSignedIn,
                                    );
                                    Outcome::Failed
                                }
                                "leave: generation change at finish" => {
                                    use std::io::{Read, Write};
                                    let address =
                                        std::fs::read_to_string(data.join("leave-rendezvous"))
                                            .unwrap();
                                    let mut gate = std::net::TcpStream::connect(address).unwrap();
                                    gate.write_all(b"g").unwrap();
                                    gate.read_exact(&mut [0]).unwrap();
                                    Outcome::Completed
                                }
                                "leave: limit with a call open" => {
                                    let over = append(Update::Text {
                                        delta: "x".repeat(1024 * 1024),
                                    })
                                    .await
                                    .unwrap();
                                    assert!(over.error.is_some(), "{:?}", over.result);
                                    Outcome::Completed
                                }
                                _ => {
                                    std::fs::write(
                                        data.join("leave-ready"),
                                        grant["turn_id"].as_str().unwrap(),
                                    )
                                    .unwrap();
                                    loop {
                                        let waited = wait_input().await;
                                        match waited["kind"].as_str() {
                                            Some("cancelled") => break Outcome::Cancelled,
                                            Some("retired") => std::process::exit(0),
                                            _ => continue,
                                        }
                                    }
                                }
                            }
                        }
                        // #730 crash row 4: the handler dies after the ack, before the path.
                        "steer then exit after the ack" => {
                            let call = append(Update::ToolCall {
                                call_id: "open".into(),
                                name: "fixture".into(),
                                arguments: "{}".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(call.result.unwrap()["kind"], "accepted");
                            let held = send_held("acked before the handler died").await;
                            assert_eq!(wait_input().await["kind"], "input");
                            let joined = ack(vec![held]).await.unwrap();
                            assert_eq!(joined.result.unwrap()["kind"], "accepted");
                            std::process::exit(0);
                        }
                        // The retry grant carries it once.
                        "acked before the handler died" => {
                            let granted = grant["input"].to_string();
                            assert_eq!(
                                granted.matches("acked before the handler died").count(),
                                1,
                                "{granted}"
                            );
                            Outcome::Completed
                        }
                        // #730: two messages join the running Turn between its steps.
                        "steer: join two messages between steps" => {
                            let first = append(Update::Text {
                                delta: "first step".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(first.result.unwrap()["kind"], "accepted");
                            let one = send_held("joined one").await;
                            let two = send_held("joined two").await;
                            // Input is observed on a claimed attempt only.
                            let unclaimed = invoke(Command::AgentTurnWait(WaitArgs {
                                input: true,
                                handler: key.clone(),
                                attempt_id: None,
                            }))
                            .await
                            .unwrap_err();
                            assert_eq!(unclaimed.code, crate::protocol::ErrorCode::InvalidArgument);
                            let input = wait_input().await;
                            assert_eq!(input["kind"], "input", "{input}");
                            let listed = input["messages"].as_array().unwrap();
                            assert_eq!(
                                listed
                                    .iter()
                                    .map(|m| m["message_id"].as_str().unwrap())
                                    .collect::<Vec<_>>(),
                                [one.as_str(), two.as_str()]
                            );
                            assert!(
                                listed[0]["input"].to_string().contains("joined one"),
                                "{input}"
                            );
                            // Not a send-order prefix: refused, nothing joins.
                            let skipped = ack(vec![two.clone()]).await.unwrap();
                            assert_eq!(
                                skipped.error.unwrap().code,
                                crate::protocol::ErrorCode::InvalidArgument
                            );
                            let joined = ack(vec![one.clone(), two.clone()]).await.unwrap();
                            assert_eq!(
                                joined
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", joined.error))["kind"],
                                "accepted"
                            );
                            // A lost reply is repeated safely.
                            let repeated = ack(vec![one]).await.unwrap();
                            assert_eq!(repeated.result.unwrap()["kind"], "accepted");
                            Outcome::Completed
                        }
                        // #730: a session that did not declare the capability keeps today's hold.
                        "plain: a mid-turn ack is refused" => {
                            let held = send_held("held for the next Turn").await;
                            let refused = ack(vec![held]).await.unwrap();
                            assert_eq!(
                                refused.error.unwrap().code,
                                crate::protocol::ErrorCode::OperationConflict
                            );
                            Outcome::Completed
                        }
                        // #730 crash row 2: the agent saw it, the handler dies before the ack.
                        "steer then exit before the ack" => {
                            send_held("seen by the dead process").await;
                            assert_eq!(wait_input().await["kind"], "input");
                            std::process::exit(0);
                        }
                        // #730 rows 7 and 11: acked while a call is open; the message
                        // joins the path at once (#757).
                        "steer during a tool step" => {
                            let call = append(Update::ToolCall {
                                call_id: "open".into(),
                                name: "fixture".into(),
                                arguments: "{}".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(call.result.unwrap()["kind"], "accepted");
                            let held = send_held("acked during the tool step").await;
                            assert_eq!(wait_input().await["kind"], "input");
                            let joined = ack(vec![held]).await.unwrap();
                            assert_eq!(
                                joined
                                    .result
                                    .unwrap_or_else(|| panic!("{:?}", joined.error))["kind"],
                                "accepted"
                            );
                            std::fs::write(
                                data.join("steer-acked"),
                                grant["turn_id"].as_str().unwrap(),
                            )
                            .unwrap();
                            loop {
                                let waited = wait_input().await;
                                match waited["kind"].as_str() {
                                    Some("cancelled") => break Outcome::Cancelled,
                                    Some("retired") => std::process::exit(0),
                                    _ => continue,
                                }
                            }
                        }
                        "retry: finish without output" | "retry: finish with a call" => {
                            answer = false;
                            let first = grant["settled_steps"]["count"] == 0;
                            let call = if first {
                                Some("first-attempt")
                            } else if text == "retry: finish with a call" {
                                Some("retry-attempt")
                            } else {
                                None
                            };
                            if let Some(id) = call {
                                for update in [
                                    Update::ToolCall {
                                        call_id: id.into(),
                                        name: "fixture".into(),
                                        arguments: "{}".into(),
                                    },
                                    Update::ToolResult {
                                        call_id: id.into(),
                                        output: "done".into(),
                                    },
                                ] {
                                    let response = append(update).await.unwrap();
                                    assert_eq!(response.result.unwrap()["kind"], "accepted");
                                }
                            }
                            if first {
                                Outcome::Failed
                            } else {
                                Outcome::Completed
                            }
                        }
                        "fail after a fresh session" if grant["session"]["mode"] == "fresh" => {
                            Outcome::Failed
                        }
                        // services#99: a message arrives during the Turn, which then fails.
                        "fail with a message waiting" if grant["session"]["mode"] == "fresh" => {
                            let sent =
                                invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                                    max_model_requests: None,
                                    resume_recovery: false,
                                    human: true,
                                    sender_label: None,
                                    deliver: crate::protocol::Deliver::Next,
                                    thread_id: grant["thread_id"].as_str().map(str::to_owned),
                                    text: "waiting behind the failure".into(),
                                }))
                                .await
                                .unwrap();
                            let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
                            assert_eq!(sent["delivery_status"], "held", "{sent}");
                            Outcome::Failed
                        }
                        // The retry carries the held message; another arrives while it runs.
                        "waiting behind the failure" => {
                            let sent =
                                invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                                    max_model_requests: None,
                                    resume_recovery: false,
                                    human: true,
                                    sender_label: None,
                                    deliver: crate::protocol::Deliver::Next,
                                    thread_id: grant["thread_id"].as_str().map(str::to_owned),
                                    text: "arrived during the retry".into(),
                                }))
                                .await
                                .unwrap();
                            let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
                            assert_eq!(sent["delivery_status"], "held", "{sent}");
                            Outcome::Completed
                        }
                        // The Turn ends with background work still pending (#713).
                        "finish with background pending" => {
                            let sent =
                                invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                                    max_model_requests: None,
                                    resume_recovery: false,
                                    human: true,
                                    sender_label: None,
                                    deliver: crate::protocol::Deliver::Next,
                                    thread_id: grant["thread_id"].as_str().map(str::to_owned),
                                    text: "arrived before the background ended".into(),
                                }))
                                .await
                                .unwrap();
                            let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
                            assert_eq!(sent["delivery_status"], "held", "{sent}");
                            background_pending = true;
                            Outcome::Completed
                        }
                        "arrived during the retry" => {
                            // A fresh Turn: the answered input is not granted again.
                            let granted = grant["input"].to_string();
                            assert!(!granted.contains("waiting behind the failure"), "{granted}");
                            assert!(
                                !granted.contains("fail with a message waiting"),
                                "{granted}"
                            );
                            Outcome::Completed
                        }
                        _ => Outcome::Completed,
                    };
                    if outcome == Outcome::Completed && answer {
                        let answered = append(Update::Text {
                            delta: format!("answer to {text}"),
                        })
                        .await
                        .unwrap();
                        assert_eq!(answered.result.unwrap()["kind"], "accepted");
                    }
                    let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                        background_pending,
                        reported_selection: None,
                        context: None,
                        failure_reason,
                        handler: key.clone(),
                        attempt_id,
                        outcome,
                        usage: None,
                    }))
                    .await
                    .unwrap();
                    if finish_refused && outcome == Outcome::Completed {
                        assert!(finished.error.is_some(), "{:?}", finished.result);
                        // The lane has settled; after a connection change no
                        // further grant comes to this handler.
                        std::process::exit(0);
                    }
                    assert_eq!(
                        finished
                            .result
                            .unwrap_or_else(|| panic!("{:?}", finished.error))["kind"],
                        if outcome == Outcome::Cancelled {
                            "cancelled"
                        } else {
                            "reported"
                        }
                    );
                }
            });
    }

    async fn grant_settle_owner(
        root: &std::path::Path,
    ) -> (
        DataOwner,
        Arc<Control>,
        crate::ipc::LocalServer,
        tokio::task::JoinHandle<()>,
        PathBuf,
        String,
    ) {
        let config = root.join("config.toml");
        let data = root.join("data");
        let argv = [
            std::env::current_exe()
                .unwrap()
                .into_os_string()
                .into_string()
                .unwrap(),
            "--exact".into(),
            "control::agent_handlers::tests::grant_settle_child".into(),
        ];
        std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.into());
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        let created = crate::ipc::call(
            &data,
            Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        let thread = created
            .result
            .unwrap_or_else(|| panic!("{:?}", created.error))["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        (owner, control, server, dispatch, data, thread)
    }

    async fn grant_settle_send(data: &std::path::Path, thread: &str, text: &str) -> Value {
        let sent = crate::ipc::call(
            data,
            Command::MessageSend(crate::protocol::MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: true,
                sender_label: None,
                deliver: crate::protocol::Deliver::Next,
                thread_id: Some(thread.into()),
                text: text.into(),
            }),
            None,
            None,
        )
        .await
        .unwrap();
        sent.result.unwrap_or_else(|| panic!("{:?}", sent.error))
    }

    async fn grant_settle_run_end(data: &std::path::Path, run: &str) -> Value {
        let waited = crate::ipc::call(
            data,
            Command::Wait(crate::protocol::WaitArgs {
                conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run.into() }],
                timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                settlement_cursor: None,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        let waited = waited
            .result
            .unwrap_or_else(|| panic!("{:?}", waited.error));
        assert!(
            !std::fs::exists(data.join("grant-settle-child-panic.txt")).unwrap(),
            "{}",
            std::fs::read_to_string(data.join("grant-settle-child-panic.txt")).unwrap_or_default()
        );
        waited
    }

    #[tokio::test]
    async fn a_retried_delegated_turn_is_not_granted_its_session_notice() {
        crate::test_watchdog::watchdog("retried delegated Turn", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "fail after a fresh session").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "recovery_wait"
            );
            // The fresh session's History notice now belongs to this Turn.
            assert_eq!(
                saved_session(&owner, &thread, "fixture").await.1,
                vec![json!(["fresh", "no_saved"])]
            );
            let retried = crate::ipc::call(
                &data,
                Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.clone())),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(retried.ok, "{:?}", retried.error);
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let turn = crate::ipc::call(
                &data,
                Command::TurnGet(crate::protocol::TurnTarget {
                    turn_id: sent["turn_id"].as_str().unwrap().into(),
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert_eq!(
                turn.result.unwrap_or_else(|| panic!("{:?}", turn.error))["state"],
                "completed"
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// What `thread request --attempt` shows for the attempt the handler was granted.
    async fn inspect_grant(root: &std::path::Path, data: &std::path::Path) -> (Value, Value) {
        let grant: Value =
            serde_json::from_slice(&std::fs::read(data.join("inspected-grant.json")).unwrap())
                .unwrap();
        let shown = crate::request_inspect::execute(
            crate::request_inspect::RequestOptions {
                thread_id: grant["thread_id"].as_str().unwrap().into(),
                attempt_id: Some(grant["attempt_id"].as_str().unwrap().into()),
                compare_attempt_id: None,
                body: true,
            },
            Some(root.join("config.toml")),
            Some(data.into()),
            root,
        )
        .await;
        (grant, shown)
    }

    /// #810: imported History above the model resend limit neither stops an agent
    /// Turn nor reaches it, and the attempt shows exactly what the handler received.
    #[tokio::test]
    async fn an_agent_turn_runs_beside_history_above_the_resend_limit() {
        crate::test_watchdog::watchdog("agent Turn on a long path", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let seeded = thread.clone();
            owner
                .db
                .call(move |db| {
                    let text = "x".repeat(crate::model::MAX_RESPONSE_BYTES / 8);
                    let tx = db.transaction()?;
                    for node in 0..9 {
                        crate::history::append_node(&tx, &seeded, &format!("earlier-{node}"), None, "assistant_response", &json!({"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}],"reasoning_epoch":0}), "now")?;
                    }
                    tx.execute("UPDATE node SET import_origin_json='[]' WHERE id GLOB 'earlier-*'", [])?;
                    tx.commit()?;
                    Ok(())
                })
                .await
                .unwrap();
            let sent = grant_settle_send(&data, &thread, "inspect: after a long history").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "satisfied");
            let (grant, shown) = inspect_grant(root.path(), &data).await;
            // The agent is told where the imported History is.
            assert_eq!(grant["session"], json!({"mode":"handoff"}));
            assert!(grant["instructions"].as_str().unwrap().contains(&format!("--thread {thread}")));
            // Beside Core's own event lines, the agent is given this Send and nothing else.
            let is_event = |item: &&Value| {
                item["role"] == "developer"
                    && item["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Shellboy event v1: "))
            };
            let given = grant["input"].as_array().unwrap().iter().filter(|item| !is_event(item)).collect::<Vec<_>>();
            assert_eq!(given, [&json!({"role":"user","content":[{"type":"input_text","text":"inspect: after a long history"}]})]);
            assert_eq!(shown["ok"], true, "{shown}");
            assert_eq!(shown["result"]["form"], "agent_input");
            assert_eq!(shown["result"]["body"], json!({"input":grant["input"]}));

            let message = sent["message_id"].as_str().unwrap().to_owned();
            owner
                .db
                .call(move |db| {
                    db.execute("UPDATE node SET payload_revision=payload_revision+1 WHERE id=?1", [message])?;
                    Ok(())
                })
                .await
                .unwrap();
            let (_, changed) = inspect_grant(root.path(), &data).await;
            assert_eq!(changed["error"]["details"]["reason"], "agent_input_mismatch");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// #810: the attachment status in a grant is not saved, so the attempt lists it
    /// as unknown and shows no body instead of an input that lacks it.
    #[tokio::test]
    async fn an_agent_attempt_reports_the_attachment_status_it_cannot_show() {
        crate::test_watchdog::watchdog("agent grant with an attachment", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let file = root.path().join("idle.txt");
            std::fs::write(&file, b"synthetic attachment").unwrap();
            let added = crate::ipc::call(
                &data,
                Command::AttachmentAdd(crate::protocol::AttachmentAddArgs {
                    thread_id: Some(thread.clone()),
                    paths: vec![file.to_str().unwrap().into()],
                    kind: crate::protocol::AttachmentKind::File,
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(added.result.is_some(), "{:?}", added.error);
            let sent = grant_settle_send(&data, &thread, "inspect: read the file").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let (grant, shown) = inspect_grant(root.path(), &data).await;
            // A file attached to an idle Thread is not earlier History.
            assert_eq!(grant["session"], json!({"mode":"fresh"}));
            assert_eq!(shown["ok"], true, "{shown}");
            let (granted, items) = (
                grant["input"].as_array().unwrap(),
                shown["result"]["items"].as_array().unwrap(),
            );
            let status = granted.len() - 1;
            assert!(
                items[..status]
                    .iter()
                    .all(|item| item.get("unknown").is_none()),
                "{shown}"
            );
            assert!(items[status]["unknown"].is_string(), "{shown}");
            assert!(shown["result"].get("body").is_none());
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_services_99_sequence_completes() {
        crate::test_watchdog::watchdog("services#99 sequence", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "fail with a message waiting").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "recovery_wait");
            let retried = crate::ipc::call(
                &data,
                Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.clone())),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(retried.ok, "{:?}", retried.error);
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "satisfied");
            let open = owner.db.call(move |db| {
                Ok(db.query_row(
                    "SELECT (SELECT count(*) FROM turn WHERE run_id=?1 AND state<>'completed'),(SELECT count(*) FROM receipt WHERE target_thread_id=?2 AND state IN ('accepted','held'))",
                    rusqlite::params![run, thread],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )?)
            }).await.unwrap();
            assert_eq!(open, (0, 0), "every Turn settled and no input was stranded");
            let turns = owner.db.call({
                let run = sent["run_id"].as_str().unwrap().to_owned();
                move |db| Ok(db.query_row("SELECT count(*) FROM turn WHERE run_id=?1", [run], |r| r.get::<_, i64>(0))?)
            }).await.unwrap();
            assert_eq!(turns, 2, "the message sent during the retry started one next Turn");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn held_input_starts_the_next_turn_while_agent_background_is_pending() {
        crate::test_watchdog::watchdog("held input with agent background", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "finish with background pending").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            // The second Turn reports no background work, so the Run can end.
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let turns = owner
                .db
                .call(move |db| {
                    let mut query =
                        db.prepare("SELECT state FROM turn WHERE run_id=?1 ORDER BY rowid")?;
                    let rows = query
                        .query_map([run], |r| r.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(rows)
                })
                .await
                .unwrap();
            assert_eq!(turns, vec!["completed".to_owned(), "completed".to_owned()]);
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// (state, hold_reason, turn, path_admission, delivery reason, on the path) of one message.
    async fn mid_turn_receipt(
        owner: &DataOwner,
        thread: &str,
        text: &str,
    ) -> (
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        bool,
    ) {
        let (thread, text) = (thread.to_owned(), text.to_owned());
        owner.db.call(move |db| {
            Ok(db.query_row(
                "SELECT r.state,r.hold_reason,r.turn_id,r.path_admission,json_extract(r.result_json,'$.delivery_context.reason'),EXISTS(SELECT 1 FROM thread_path p WHERE p.thread_id=r.target_thread_id AND p.node_id=r.message_node_id) FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE r.target_thread_id=?1 AND json_extract(n.payload_json,'$.content[0].text')=?2",
                rusqlite::params![thread, text],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )?)
        }).await.unwrap()
    }

    #[tokio::test]
    async fn mid_turn_input_joins_the_running_agent_turn_between_its_steps() {
        crate::test_watchdog::watchdog("mid-turn input joins the agent Turn", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "steer: join two messages between steps").await;
            let (run, turn) = (sent["run_id"].as_str().unwrap().to_owned(), sent["turn_id"].as_str().unwrap().to_owned());
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "satisfied");
            for text in ["joined one", "joined two"] {
                let (state, hold, joined_turn, admission, reason, on_path) = mid_turn_receipt(&owner, &thread, text).await;
                assert_eq!((state.as_str(), hold, joined_turn.as_deref(), admission.as_str(), reason.as_deref(), on_path),
                    ("applied", None, Some(turn.as_str()), "admitted", Some("mid_turn_input"), true), "{text}");
            }
            // Inside the one Turn, between the agent's steps; a reload reads this order.
            let path = owner.db.call({
                let thread = thread.clone();
                move |db| {
                    let mut query = db.prepare("SELECT n.kind,n.turn_id,COALESCE(json_extract(n.payload_json,'$.content[0].text'),json_extract(n.payload_json,'$.output[0].content[0].text')) FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.kind IN ('user','assistant_response') ORDER BY p.ordinal")?;
                    let rows = query.query_map([thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(rows)
                }
            }).await.unwrap();
            let text = |kind: &str, body: &str| (kind.to_owned(), Some(turn.clone()), Some(body.to_owned()));
            assert_eq!(path, vec![
                text("user", "steer: join two messages between steps"),
                text("assistant_response", "first step"),
                text("user", "joined one"),
                text("user", "joined two"),
                text("assistant_response", "answer to steer: join two messages between steps"),
            ]);
            let turns = owner.db.call(move |db| Ok(db.query_row("SELECT count(*) FROM turn WHERE run_id=?1", [run], |r| r.get::<_, i64>(0))?)).await.unwrap();
            assert_eq!(turns, 1, "the messages joined the running Turn instead of starting one");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn mid_turn_ack_is_refused_without_the_session_capability() {
        crate::test_watchdog::watchdog("mid-turn ack without the capability", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "plain: a mid-turn ack is refused").await;
            let (run, turn) = (
                sent["run_id"].as_str().unwrap().to_owned(),
                sent["turn_id"].as_str().unwrap().to_owned(),
            );
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            // Today's behaviour: the held message starts the next Turn.
            let (state, _, next_turn, _, reason, on_path) =
                mid_turn_receipt(&owner, &thread, "held for the next Turn").await;
            assert_eq!(
                (state.as_str(), reason.as_deref(), on_path),
                ("applied", Some("agent_turn"), true)
            );
            assert_ne!(next_turn.as_deref(), Some(turn.as_str()));
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_handler_that_dies_after_the_steer_leaves_the_message_held_on_its_turn() {
        crate::test_watchdog::watchdog("mid-turn crash row 2", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "steer then exit before the ack").await;
            let (run, turn) = (
                sent["run_id"].as_str().unwrap().to_owned(),
                sent["turn_id"].as_str().unwrap().to_owned(),
            );
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "recovery_wait"
            );
            // Visible on the parked Turn and sent again on resume: a duplicate, never a loss.
            let (state, hold, held_turn, admission, _, on_path) =
                mid_turn_receipt(&owner, &thread, "seen by the dead process").await;
            assert_eq!(
                (
                    state.as_str(),
                    hold.as_deref(),
                    held_turn.as_deref(),
                    admission.as_str(),
                    on_path
                ),
                (
                    "held",
                    Some("recovery_wait"),
                    Some(turn.as_str()),
                    "unadmitted",
                    false
                )
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// Wait until the handler's attempt wait is parked at Core (its subscription exists).
    async fn handler_wait_parked(control: &Control, data: &std::path::Path, thread: &str) {
        let parked = data.join("parked");
        crate::test_watchdog::wait_for_condition(
            "the handler starts its attempt wait",
            async || std::fs::exists(&parked).unwrap().then_some(()),
        )
        .await
        .unwrap();
        let key = wait::wakes::Key::AgentHandler("fixture".into(), Some(thread.into()));
        crate::test_watchdog::wait_for_condition("the attempt wait is parked", async || {
            control.waits.keyed.has_subscriber(&key).then_some(())
        })
        .await
        .unwrap();
    }

    async fn no_input_for_a_parked_wait(prompt: &str) {
        let root = tempfile::tempdir().unwrap();
        let (owner, control, server, dispatch, data, thread) =
            grant_settle_owner(root.path()).await;
        let sent = grant_settle_send(&data, &thread, prompt).await;
        let run = sent["run_id"].as_str().unwrap().to_owned();
        handler_wait_parked(&control, &data, &thread).await;
        // A held message exists and the wait is parked; it must not be offered.
        std::fs::write(data.join("release"), "").unwrap();
        assert_eq!(
            grant_settle_run_end(&data, &run).await["status"],
            "satisfied"
        );
        let (state, _, _, _, reason, _) =
            mid_turn_receipt(&owner, &thread, "held while the wait is parked").await;
        assert_eq!(
            (state.as_str(), reason.as_deref()),
            ("applied", Some("agent_turn")),
            "it started the next Turn"
        );
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_wait_without_input_never_offers_held_messages() {
        crate::test_watchdog::watchdog(
            "input:false",
            no_input_for_a_parked_wait("steer: no input when the wait does not ask"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_session_without_mid_turn_input_is_never_offered_held_messages() {
        crate::test_watchdog::watchdog(
            "no capability",
            no_input_for_a_parked_wait("plain: no input without the capability"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn human_question_relation_is_saved_readable_and_live() {
        crate::test_watchdog::watchdog("human question and answer in History", async {
            use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, SessionCapabilities, SessionUpdate, Update};
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().to_str().unwrap().to_owned(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let open = async || {
                let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into()).await.unwrap();
                let control = Control::new(&owner, root.path().into());
                let (rpc, receive) = tokio::sync::mpsc::channel(8);
                let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
                let dispatch = tokio::spawn(control.clone().serve(receive));
                control.start().await.unwrap();
                (owner, control, server, dispatch)
            };
            let close = async |owner: DataOwner, control: Arc<Control>, server: crate::ipc::LocalServer, dispatch: tokio::task::JoinHandle<()>| {
                server.shutdown().await.unwrap();
                dispatch.await.unwrap();
                control.shutdown().await.unwrap();
                owner.shutdown().await.unwrap();
            };
            let invoke = async |command: Command, origin: Option<Origin>| {
                let result = crate::ipc::call(&data, command, None, origin).await.unwrap();
                result.result.unwrap_or_else(|| panic!("{:?}", result.error))
            };
            let (owner, control, server, dispatch) = open().await;
            let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            }), None).await["thread_id"].as_str().unwrap().to_owned();
            let slot = Slot::turn("fixture", &thread);
            let begin = async |prompt: &str| {
                let publication = control.waits.keyed.subscribe([wake(&slot)]);
                let sent = grant_settle_send(&data, &thread, prompt).await;
                publication.notify.notified().await;
                let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
                let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None }), None).await;
                assert_eq!(grant["run_id"], sent["run_id"]);
                assert_eq!(grant["kind"], "turn");
                (key, grant["attempt_id"].as_str().unwrap().to_owned(), sent["run_id"].as_str().unwrap().to_owned(), grant["session"].clone())
            };
            let finish = async |key: HandlerKey, attempt_id: String, run: &str| {
                assert_eq!(invoke(Command::AgentTurnFinish(FinishArgs { handler: key, attempt_id, outcome: Outcome::Completed,
                    failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: false }), None).await["kind"], "reported");
                assert_eq!(grant_settle_run_end(&data, run).await["status"], "satisfied");
            };
            let report = async |handler: HandlerKey, attempt_id: String, session: SessionUpdate| {
                assert_eq!(invoke(Command::AgentTurnAppend(AppendArgs {handler, attempt_id,
                    update: Update::Session { session, capabilities: SessionCapabilities { load_session: true, mid_turn_input: true } },
                }), None).await["kind"], "accepted");
            };
            let (key, attempt, run, _) = begin("Ask three questions").await;
            report(key.clone(), attempt.clone(), SessionUpdate::Fresh { id: "questions-session".into() }).await;
            let origin: Origin = serde_json::from_value(invoke(Command::AgentProcessIssue(ProcessIssueArgs {
                handler: key.clone(), attempt_id: attempt.clone(), launch_id: owner.operation_epoch.mint(),
            }), None).await).unwrap();
            let schema = json!({"type":"object","title":"Choice","properties":{"choice":{"type":"string","oneOf":[{"const":"review","title":"Review"}]}},"required":["choice"]});
            let wire = |name: &str, args: Value| serde_json::from_value::<Command>(json!({"command":name,"args":args})).unwrap();
            let read = async |node: &str| {
                invoke(wire("history.read", json!({"node_id":node})), None).await
            };
            let relation = |row: &Value| row["provenance"].get("message").cloned();
            let mut questions = Vec::new();
            for action in [Some("accept"), Some("decline"), None] {
                let mut args = json!({"to":"human","text":"Choose what to review"});
                let mut expected = json!({"expect_reply":true});
                if action.is_some() {
                    args["answer_schema"] = schema.clone();
                    expected["answer_schema"] = schema.clone();
                }
                let saved = invoke(wire("message.ask", args), Some(origin.clone())).await;
                let id = saved["message_id"].as_str().unwrap().to_owned();
                let body = read(&id).await;
                assert_eq!(body["provenance"]["origin_thread_id"], thread);
                assert!(body["provenance"].get("turn_id").is_none_or(Value::is_null));
                assert_eq!(relation(&body), Some(expected.clone()));
                questions.push((id, action, expected));
            }
            finish(key, attempt, &run).await;

            // Prepare a later Turn so the questions are already selected before
            // the handler acknowledges each human reply separately.
            let (key, attempt, run, session) = begin("Listen for the human answers").await;
            assert_eq!(session["mode"], "continue");
            report(key.clone(), attempt.clone(), SessionUpdate::Loaded { id: session["id"].as_str().unwrap().to_owned() }).await;
            let window = async |id: &str| {
                let value = invoke(wire("history.window", json!({"thread_id":thread,"node_id":id,"before":0,"after":0})), None).await;
                assert_eq!(value["items"][0]["node_id"], id);
                value["items"][0].clone()
            };
            let mut expected_rows = Vec::new();
            for (question, action, expected) in questions {
                assert_eq!(relation(&window(&question).await), Some(expected.clone()));
                let args = match action {
                    Some("accept") => json!({"message_id":question,"action":"accept","answer":{"choice":"review"}}),
                    Some("decline") => json!({"message_id":question,"action":"decline"}),
                    None => json!({"message_id":question,"text":"Review the notes"}),
                    _ => unreachable!(),
                };
                let answer = invoke(wire("message.reply", args), None).await;
                let node = answer["message_id"].as_str().unwrap().to_owned();
                let mut expected_answer = json!({"expect_reply":false,"reply_to":question});
                if let Some(action) = action {
                    expected_answer["reply_action"] = json!(action);
                }
                let offered = invoke(Command::AgentTurnWait(WaitArgs { input: true, handler: key.clone(), attempt_id: Some(attempt.clone()) }), None).await;
                assert_eq!(offered["kind"], "input", "{offered}");
                assert_eq!(offered["messages"][0]["message_id"], node);
                let wait = |cursor: Option<Value>| -> crate::protocol::EventsWaitArgs {
                    serde_json::from_value(json!({"thread_ids":[thread],"history_thread_ids":[thread],"change_cursor":cursor,
                        "timeout_ms":if cursor.is_some() { crate::protocol::DEFAULT_WAIT_TIMEOUT_MS } else { 0 }})).unwrap()
                };
                let cursor = invoke(Command::EventsWait(wait(None)), None).await["change_cursor"].clone();
                let args = wait(Some(cursor));
                let (admitted, ready) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                assert!(control.events_wait_admission.lock().unwrap().replace(crate::control::EventsWaitAdmission {
                    args: args.clone(), admitted, resume: Some(resume),
                }).is_none());
                let observer = tokio::spawn({
                    let data = data.clone();
                    async move { crate::ipc::call(&data, Command::EventsWait(args), None, None).await.unwrap().result.unwrap() }
                });
                ready.await.unwrap();
                // Keep this registered observer through the assignment notice as
                // well as the selected append; neither publication is injected.
                assert_eq!(invoke(Command::AgentTurnAppend(AppendArgs {handler: key.clone(), attempt_id: attempt.clone(),
                    update: Update::Input { message_ids: vec![node.clone()] },
                }), None).await["kind"], "accepted");
                release.send(()).unwrap();
                let event = observer.await.unwrap();
                let live = event["changes"].as_array().unwrap().iter().find_map(|change| {
                    let row = &change["history"]["row"];
                    (row["node_id"] == node).then_some(row)
                }).unwrap_or_else(|| panic!("exact live answer {node} missing: {event}"));
                assert_eq!(relation(live), Some(expected_answer.clone()));
                expected_rows.extend([(question, expected), (node, expected_answer)]);
            }
            finish(key, attempt, &run).await;
            let history = async || {
                let list = invoke(wire("history.list", json!({"thread_id":thread})), None).await;
                for (node, expected) in &expected_rows {
                    let row = list["items"].as_array().unwrap().iter().find(|row| row["node_id"] == *node).unwrap();
                    assert_eq!(relation(row).as_ref(), Some(expected));
                    assert_eq!(relation(&read(node).await).as_ref(), Some(expected));
                    assert_eq!(relation(&window(node).await).as_ref(), Some(expected));
                }
            };
            let export = async || {
                let page = invoke(wire("history.export", json!({"thread_id":thread})), None).await;
                let node = &expected_rows[1].0;
                let record = page["items"].as_array().unwrap().iter().find(|row| row["node"]["id"] == *node).unwrap();
                assert_eq!(relation(&record["node"]), None, "pre-#813 export omitted this relation");
            };
            history().await;
            export().await;
            close(owner, control, server, dispatch).await;
            let (owner, control, server, dispatch) = open().await;
            history().await;

            // Damage only the answer receipt in a rolled-back fixture transaction.
            // The reverse evidence is still intact, but may not replace it.
            let other = invoke(wire("thread.create", json!({})), None).await["thread_id"].as_str().unwrap().to_owned();
            let answer = expected_rows[1].0.clone();
            let question = expected_rows[0].0.clone();
            let saved = read(&answer).await;
            owner.db.call(move |db| {
                let tx = db.transaction()?;
                assert_eq!(tx.execute("UPDATE receipt SET target_thread_id=?1 WHERE message_node_id=?2", [&other, &answer])?, 1);
                let args = serde_json::from_value(json!({"node_id":answer})).unwrap();
                let body = crate::history::read_node_body(&tx, &args).unwrap();
                assert_eq!(body.node_id, answer);
                assert_eq!(body.text, saved["text"].as_str().unwrap());
                assert!(body.provenance.message.is_none());

                // Reuse these bodies to exercise legacy evidence shapes. An
                // exact reverse link can coexist with a receipt in another Thread.
                tx.execute("UPDATE node SET turn_id=(SELECT turn_id FROM node WHERE id=?1) WHERE id=?2", [&answer, &question])?;
                tx.execute("UPDATE receipt SET result_json=json_remove(result_json,'$.ask_name','$.to_human') WHERE message_node_id=?1", [&question])?;
                let reverse = legacy_answer_surfaces(&tx, &thread, &answer);
                tx.execute("UPDATE receipt SET target_thread_id=?1 WHERE message_node_id=?2", [&thread, &answer])?;
                let in_thread = legacy_answer_surfaces(&tx, &thread, &answer);
                tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) SELECT 'fixture-duplicate','fixture-duplicate',sender_json,?1,message_node_id,state,created_at,result_json FROM receipt WHERE message_node_id=?2", [&other, &answer])?;
                let extra = legacy_answer_surfaces(&tx, &thread, &answer);
                let facts = |rows: Value| rows.as_array().unwrap().iter().map(|row| {
                    row.pointer("/provenance/message").or_else(|| row.pointer("/node/provenance/message")).unwrap().clone()
                }).collect::<Vec<_>>();
                assert_eq!(facts(reverse), facts(in_thread.clone()));
                assert_eq!(facts(extra), facts(in_thread.clone()));
                assert!(facts(in_thread).iter().all(|relation| relation["reply_to"] == question));
                Ok(())
            }).await.unwrap();
            close(owner, control, server, dispatch).await;
        }).await.unwrap();
    }

    fn legacy_answer_surfaces(db: &rusqlite::Connection, thread: &str, answer: &str) -> Value {
        let args = |value| serde_json::from_value::<Command>(value).unwrap();
        let Command::HistoryRead(read) =
            args(json!({"command":"history.read","args":{"node_id":answer}}))
        else {
            unreachable!()
        };
        let Command::HistoryList(list) =
            args(json!({"command":"history.list","args":{"thread_id":thread}}))
        else {
            unreachable!()
        };
        let Command::HistoryWindow(window) = args(
            json!({"command":"history.window","args":{"thread_id":thread,"node_id":answer,"before":0,"after":0}}),
        ) else {
            unreachable!()
        };
        let Command::HistoryExport(export) =
            args(json!({"command":"history.export","args":{"thread_id":thread}}))
        else {
            unreachable!()
        };
        let pick = |page: Value, path: &str| {
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row.pointer(path).and_then(Value::as_str) == Some(answer))
                .unwrap()
                .clone()
        };
        json!([
            crate::history::rpc::read(db, &read, "fixture", || 0).unwrap(),
            pick(
                crate::history::rpc::list(db, &list, "fixture").unwrap(),
                "/node_id"
            ),
            pick(
                crate::history::rpc::selected_window(db, &window, "fixture").unwrap(),
                "/node_id"
            ),
            pick(
                serde_json::to_value(
                    crate::history::export::read(db, &export, "fixture", "fixture").unwrap()
                )
                .unwrap(),
                "/node/id"
            ),
        ])
    }

    #[tokio::test]
    async fn a_held_send_wakes_the_parked_wait_and_live_equals_reload() {
        crate::test_watchdog::watchdog("parked wait, then join", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let invoke = async |command| {
                let response = crate::ipc::call(&data, command, None, None).await.unwrap();
                response
                    .result
                    .unwrap_or_else(|| panic!("{:?}", response.error))
            };
            let sent =
                grant_settle_send(&data, &thread, "steer: input after the wait is parked").await;
            let (run, turn) = (
                sent["run_id"].as_str().unwrap().to_owned(),
                sent["turn_id"].as_str().unwrap().to_owned(),
            );
            handler_wait_parked(&control, &data, &thread).await;
            let observe = |change_cursor, timeout_ms| {
                Command::EventsWait(crate::protocol::EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor,
                    thread_ids: vec![thread.clone()],
                    timeout_ms,
                    include_text: false,
                    include_reasoning_activity: false,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: vec![thread.clone()],
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                })
            };
            let mut cursor = invoke(observe(None, 0)).await["change_cursor"]
                .as_str()
                .unwrap()
                .to_owned();
            // The held send itself wakes the parked wait: the publication reaches its subscriber.
            let woken = control
                .waits
                .keyed
                .observe_publication(wait::wakes::Key::AgentHandler(
                    "fixture".into(),
                    Some(thread.clone()),
                ));
            let message =
                grant_settle_send(&data, &thread, "joined while the wait was parked").await;
            assert_eq!(message["delivery_status"], "held");
            assert!(
                !woken.await.unwrap().is_empty(),
                "the parked wait was not woken by the send"
            );
            let node = message["message_id"].as_str().unwrap().to_owned();
            // The committed frame that carries the joined row, as live readers receive it.
            let live = loop {
                let changed = invoke(observe(
                    Some(cursor.clone()),
                    crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                ))
                .await;
                assert_eq!(changed["status"], "changed", "{changed}");
                if let Some(row) =
                    changed["changes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find_map(|change| {
                            (change["thread_id"] == *thread
                                && change["history"]["row"]["node_id"] == *node)
                                .then(|| change["history"]["row"].clone())
                        })
                {
                    break row;
                }
                cursor = changed["change_cursor"].as_str().unwrap().to_owned();
            };
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let reload = invoke(Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                include_placement: false,
                outstanding_operation_ids: Vec::new(),
                terminal_reply_id: None,
                include_observation: false,
                observe_node_ids: Vec::new(),
                thread_id: thread.clone(),
                items: true,
                ordinal: None,
                node_id: Some(node.clone()),
                expect_node_id: None,
                before: 0,
                after: 0,
                excerpt_chars: crate::protocol::MAX_HISTORY_EXCERPT_CHARS,
            }))
            .await;
            let reloaded = reload["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["node_id"] == *node)
                .unwrap();
            assert_eq!(&live, reloaded, "live and reload differ for the joined row");
            let (state, _, joined_turn, _, reason, on_path) =
                mid_turn_receipt(&owner, &thread, "joined while the wait was parked").await;
            assert_eq!(
                (
                    state.as_str(),
                    joined_turn.as_deref(),
                    reason.as_deref(),
                    on_path
                ),
                ("applied", Some(turn.as_str()), Some("mid_turn_input"), true)
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_session_report_after_the_wait_started_wakes_it_for_held_input() {
        crate::test_watchdog::watchdog("session report after the parked wait", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent =
                grant_settle_send(&data, &thread, "steer: report after the wait is parked").await;
            let (run, turn) = (
                sent["run_id"].as_str().unwrap().to_owned(),
                sent["turn_id"].as_str().unwrap().to_owned(),
            );
            handler_wait_parked(&control, &data, &thread).await;
            // Held while the session has not reported mid_turn_input yet: not offered.
            let message = grant_settle_send(&data, &thread, "held before the session report").await;
            assert_eq!(message["delivery_status"], "held");
            // Storing the report is a change the parked wait reads: it wakes the wait,
            // which offers the message at once instead of after its long-poll timeout.
            let woken = control
                .waits
                .keyed
                .observe_publication(wait::wakes::Key::AgentHandler(
                    "fixture".into(),
                    Some(thread.clone()),
                ));
            std::fs::write(data.join("report"), "").unwrap();
            assert!(
                !woken.await.unwrap().is_empty(),
                "the session report did not wake the parked wait"
            );
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let (state, _, joined_turn, _, reason, on_path) =
                mid_turn_receipt(&owner, &thread, "held before the session report").await;
            assert_eq!(
                (
                    state.as_str(),
                    joined_turn.as_deref(),
                    reason.as_deref(),
                    on_path
                ),
                ("applied", Some(turn.as_str()), Some("mid_turn_input"), true)
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_message_acked_while_a_call_is_open_joins_before_its_pair() {
        crate::test_watchdog::watchdog("join after tool results", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) = grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "steer: join after the tool results").await;
            let (run, turn) = (sent["run_id"].as_str().unwrap().to_owned(), sent["turn_id"].as_str().unwrap().to_owned());
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "satisfied");
            let (state, _, joined_turn, _, reason, on_path) = mid_turn_receipt(&owner, &thread, "joined after the tool results").await;
            assert_eq!((state.as_str(), joined_turn.as_deref(), reason.as_deref(), on_path), ("applied", Some(turn.as_str()), Some("mid_turn_input"), true));
            // The message, then the call and its result; the Turn completed with no further text.
            let (tail, completed) = owner.db.call({
                let thread = thread.clone();
                move |db| {
                    let mut rows = db.prepare("SELECT n.kind,COALESCE(json_extract(n.payload_json,'$.content[0].text'),json_extract(n.payload_json,'$.output[0].call_id'),json_extract(n.payload_json,'$.item.call_id')),(SELECT state FROM turn WHERE id=n.turn_id) FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 ORDER BY p.ordinal DESC LIMIT 3")?;
                    let tail = rows.query_map([thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                    let completed = tail[0].2.clone();
                    Ok((tail.into_iter().rev().map(|(kind, fact, _)| (kind, fact)).collect::<Vec<_>>(), completed))
                }
            }).await.unwrap();
            let fact = |kind: &str, fact: &str| (kind.to_owned(), Some(fact.to_owned()));
            assert_eq!(tail, [fact("user", "joined after the tool results"), fact("assistant_response", "settles"), fact("tool_result", "settles")]);
            assert_eq!(completed, "completed");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    async fn retried_delegated_end_node(text: &str, expected_call: Option<&str>) {
        crate::test_watchdog::watchdog("retried delegated end node", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, text).await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            let turn = sent["turn_id"].as_str().unwrap().to_owned();
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "recovery_wait"
            );
            let retried = crate::ipc::call(
                &data,
                Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.clone())),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(retried.ok, "{:?}", retried.error);
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let detail = crate::ipc::call(
                &data,
                Command::TurnGet(crate::protocol::TurnTarget { turn_id: turn }),
                None,
                None,
            )
            .await
            .unwrap()
            .result
            .unwrap();
            assert_eq!(detail["state"], "completed");
            let steps = owner
                .db
                .call(move |db| {
                    let mut rows = db.prepare(
                        "SELECT n.id,json_extract(n.payload_json,'$.output[0].call_id')
                     FROM thread_path p JOIN node n ON n.id=p.node_id
                     WHERE p.thread_id=?1 AND json_extract(n.payload_json,'$.delegated_step')=1
                     ORDER BY p.ordinal",
                    )?;
                    Ok(rows
                        .query_map([thread], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?)
                })
                .await
                .unwrap();
            let mut expected_path = vec!["first-attempt"];
            expected_path.extend(expected_call);
            assert_eq!(
                steps
                    .iter()
                    .map(|(_, call)| call.as_str())
                    .collect::<Vec<_>>(),
                expected_path
            );
            assert_eq!(
                detail["end_message_node_id"].as_str(),
                expected_call.map(|_| steps[1].0.as_str())
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn delegated_end_node_is_absent_for_an_empty_retry() {
        retried_delegated_end_node("retry: finish without output", None).await;
    }

    #[tokio::test]
    async fn delegated_end_node_uses_the_retrys_own_call() {
        retried_delegated_end_node("retry: finish with a call", Some("retry-attempt")).await;
    }

    #[tokio::test]
    async fn delegated_end_node_uses_finish_text_before_a_later_pair() {
        crate::test_watchdog::watchdog("overlapping delegated calls", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) = grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "overlap: pairs save where their results arrive").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(grant_settle_run_end(&data, &run).await["status"], "satisfied");
            let path = owner.db.call({
                let thread = thread.clone();
                move |db| {
                    let mut rows = db.prepare("SELECT n.id,n.kind,COALESCE(json_extract(n.payload_json,'$.output[0].content[0].text'),json_extract(n.payload_json,'$.output[0].call_id'),json_extract(n.payload_json,'$.item.call_id')),(SELECT count(*) FROM tool_group g WHERE g.call_owner_node_id=n.id) FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.kind IN ('assistant_response','tool_result') ORDER BY p.ordinal")?;
                    Ok(rows.query_map([&thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
                }
            }).await.unwrap();
            let shape = path.iter().map(|(_, kind, fact, groups)| (kind.as_str(), fact.as_deref(), *groups)).collect::<Vec<_>>();
            // Result order; each call with its result and its own group; the text before the pair that waited behind it.
            assert_eq!(shape.len(), 64 + 5);
            let shape = &shape[64..];
            assert_eq!(shape, [
                ("assistant_response", Some("inner"), 1),
                ("tool_result", Some("inner"), 0),
                ("assistant_response", Some("while outer runs, then done"), 0),
                ("assistant_response", Some("outer"), 1),
                ("tool_result", Some("outer"), 0),
            ]);
            let detail = crate::ipc::call(&data, Command::TurnGet(crate::protocol::TurnTarget {
                turn_id: sent["turn_id"].as_str().unwrap().into(),
            }), None, None).await.unwrap().result.unwrap();
            assert_eq!(detail["state"], "completed");
            assert_eq!(detail["end_message_node_id"].as_str(), Some(path[64 + 2].0.as_str()), "the text Finish closed is the answer");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn a_client_that_asks_sees_the_calls_an_agent_runs_now() {
        crate::test_watchdog::watchdog("live list of open calls", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "calls: the live list").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// The painted text and each saved call on the path, in path order; a call
    /// with its result's status and output.
    async fn left_calls(owner: &DataOwner, thread: &str) -> Vec<(String, String, String)> {
        let thread = thread.to_owned();
        owner.db.call(move |db| {
            let mut rows = db.prepare("SELECT CASE WHEN n.payload_json LIKE '%painted while outer runs%' THEN 'text' ELSE c.call_id END,COALESCE(r.status,''),COALESCE(json_extract(n.payload_json,'$.item.output'),'') FROM thread_path p JOIN node n ON n.id=p.node_id LEFT JOIN tool_result r ON r.node_id=n.id LEFT JOIN tool_call c ON c.group_id=r.group_id AND c.call_id=r.call_id WHERE p.thread_id=?1 AND (r.node_id IS NOT NULL OR n.payload_json LIKE '%painted while outer runs%') ORDER BY p.ordinal")?;
            Ok(rows.query_map([&thread], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
        }).await.unwrap()
    }

    #[tokio::test]
    async fn every_way_out_of_a_lane_saves_its_open_call() {
        for scenario in [
            "leave: exit with a call open",
            "leave: finish with a call open",
            "leave: limit with a call open",
            "leave: interrupt with a call open",
            "leave: stop with a call open",
            "leave: generation change at finish",
            "leave: failure with a call open",
            "leave: exit with a failing save",
        ] {
            crate::test_watchdog::watchdog(scenario, async {
                let root = tempfile::tempdir().unwrap();
                let (owner, control, server, dispatch, data, thread) =
                    grant_settle_owner(root.path()).await;
                let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                    .await
                    .unwrap();
                std::fs::write(
                    data.join("leave-rendezvous"),
                    listener.local_addr().unwrap().to_string(),
                )
                .unwrap();
                if scenario == "leave: exit with a failing save" {
                    // The exit transaction fails at its interrupted row.
                    owner.db.call(|db| Ok(db.execute_batch("CREATE TRIGGER exit_save_fails BEFORE INSERT ON tool_result WHEN NEW.status='interrupted' BEGIN SELECT RAISE(ABORT,'exit save fails'); END")?)).await.unwrap();
                }
                let events = |change_cursor| {
                    Command::EventsWait(crate::protocol::EventsWaitArgs {
                        execution_thread_id: None,
                        change_cursor,
                        thread_ids: vec![thread.clone()],
                        timeout_ms: 0,
                        include_text: true,
                        include_reasoning_activity: false,
                        include_output: false,
                        include_calls: true,
                        history_thread_ids: Vec::new(),
                        outputs_thread_ids: Vec::new(),
                        history_display: false,
                        named_request_recipient: None,
                        named_request_fence: None,
                    })
                };
                let baseline = crate::ipc::call(&data, events(None), None, None).await.unwrap();
                let baseline = baseline.result.unwrap()["change_cursor"].as_str().unwrap().to_owned();
                let sent = grant_settle_send(&data, &thread, scenario).await;
                let run = sent["run_id"].as_str().unwrap().to_owned();
                if scenario == "leave: generation change at finish" {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let (mut gate, _) = listener.accept().await.unwrap();
                    assert_eq!(gate.read_u8().await.unwrap(), b'g');
                    // A new definition of the running connection, adopted before Finish.
                    let config = root.path().join("config.toml");
                    let changed = std::fs::read_to_string(&config).unwrap().replace(
                        "grant_settle_child\"]",
                        "grant_settle_child\",\"--nocapture\"]",
                    );
                    std::fs::write(&config, changed).unwrap();
                    let get = crate::ipc::call(
                        &data,
                        Command::ConfigGet(crate::protocol::ConfigGetArgs {}),
                        None,
                        None,
                    )
                    .await
                    .unwrap();
                    let hash = get.result.unwrap()["file"]["content_hash"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    let adopted = crate::ipc::call(
                        &data,
                        Command::ConfigAdopt(crate::protocol::ConfigAdoptArgs {
                            expected_hash: hash,
                        }),
                        None,
                        None,
                    )
                    .await
                    .unwrap();
                    assert!(adopted.ok, "{:?}", adopted.error);
                    gate.write_all(b"x").await.unwrap();
                }
                if let "leave: interrupt with a call open" | "leave: stop with a call open" = scenario {
                    let turn = crate::test_watchdog::wait_for_condition(
                        "the lane holds its open call",
                        async || std::fs::read_to_string(data.join("leave-ready")).ok(),
                    )
                    .await
                    .unwrap();
                    let running = crate::ipc::call(&data, events(None), None, None).await.unwrap();
                    let running = running.result.unwrap();
                    assert_eq!(running["open_calls"][0]["calls"].as_array().unwrap().len(), 1);
                    let command = if scenario == "leave: stop with a call open" {
                        Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone()))
                    } else {
                        Command::TurnInterrupt(crate::protocol::TurnTarget { turn_id: turn })
                    };
                    let stopped = crate::ipc::call(&data, command, None, None).await.unwrap();
                    assert!(stopped.ok, "{:?}", stopped.error);
                }
                let end = grant_settle_run_end(&data, &run).await;
                // Text, pairs, settlement: the inner pair saved before the text keeps
                // its place; the painted text comes next; then the pair that waited
                // behind it with its real result, then the open call with Core's
                // typed result.
                let typed =
                    json!({"status":"interrupted","result_uncertain":true,"output_complete":false})
                        .to_string();
                let saved = |call: &str, status: &str, output: &str| {
                    (call.to_owned(), status.to_owned(), output.to_owned())
                };
                let mut expected = vec![
                    saved("inner", "completed", "inner done"),
                    saved("text", "", ""),
                    saved("behind", "completed", "behind done"),
                    saved("ahead", "completed", "ahead done"),
                    saved("outer", "interrupted", &typed),
                ];
                if scenario == "leave: exit with a failing save" {
                    // Nothing of the failed exit transaction shows; the text is kept
                    // by the settlement, which still runs.
                    expected.truncate(2);
                }
                assert_eq!(left_calls(&owner, &thread).await, expected, "{scenario}: {end}");
                // Each reply ends once; the reason the agent reported is told once,
                // by the settlement, last.
                let page = crate::ipc::call(&data, events(Some(baseline)), None, None).await.unwrap();
                let page = page.result.unwrap();
                // Every way out, a failed exit save too, ends the live list (#820).
                assert_eq!(page["open_calls"], json!([]), "{scenario}");
                let ends = page["attempt_ends"].as_array().unwrap();
                let painted = {
                    let thread = thread.clone();
                    owner.db.call(move |db| Ok(db.query_row("SELECT n.id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.payload_json LIKE '%painted while outer runs%'", [thread], |r| r.get::<_, String>(0))?)).await.unwrap()
                };
                let replies = ends.iter().filter_map(|end| end["reply_id"].as_str()).collect::<Vec<_>>();
                assert_eq!(replies.iter().filter(|reply| **reply == painted).count(), 1, "{scenario}: {ends:?}");
                assert_eq!(replies.iter().collect::<std::collections::BTreeSet<_>>().len(), replies.len(), "{scenario}: {ends:?}");
                let told = ends.iter().filter(|end| end.get("agent_failure_reason").is_some()).collect::<Vec<_>>();
                if scenario == "leave: failure with a call open" {
                    assert_eq!(told.len(), 1, "{ends:?}");
                    assert_eq!(told[0]["agent_failure_reason"], "not_signed_in", "{ends:?}");
                    assert_eq!(told[0], ends.last().unwrap(), "{ends:?}");
                } else {
                    assert!(told.is_empty(), "{scenario}: {ends:?}");
                }
                if let "leave: generation change at finish"
                | "leave: failure with a call open"
                | "leave: exit with a failing save" = scenario
                {
                    // The obsolete completion is not accepted; the attempt settles,
                    // and no second grant is given.
                    assert_eq!(end["status"], "recovery_wait", "{end}");
                    let turn = sent["turn_id"].as_str().unwrap().to_owned();
                    let attempts: i64 = owner
                        .db
                        .call(move |db| {
                            Ok(db.query_row(
                                "SELECT count(*) FROM model_attempt WHERE turn_id=?1",
                                [turn],
                                |r| r.get(0),
                            )?)
                        })
                        .await
                        .unwrap();
                    assert_eq!(attempts, 1);
                }
                server.shutdown().await.unwrap();
                dispatch.await.unwrap();
                control.shutdown().await.unwrap();
                owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
        }
    }

    #[tokio::test]
    async fn a_handler_that_dies_after_the_ack_gets_the_message_once_on_retry() {
        crate::test_watchdog::watchdog("mid-turn crash row 4", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "steer then exit after the ack").await;
            let (run, turn) = (
                sent["run_id"].as_str().unwrap().to_owned(),
                sent["turn_id"].as_str().unwrap().to_owned(),
            );
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "recovery_wait"
            );
            let retried = crate::ipc::call(
                &data,
                Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.clone())),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(retried.ok, "{:?}", retried.error);
            // The retry grant carried it exactly once (asserted by the handler).
            assert_eq!(
                grant_settle_run_end(&data, &run).await["status"],
                "satisfied"
            );
            let (state, _, joined_turn, _, _, on_path) =
                mid_turn_receipt(&owner, &thread, "acked before the handler died").await;
            assert_eq!(
                (state.as_str(), joined_turn.as_deref(), on_path),
                ("applied", Some(turn.as_str()), true)
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    async fn acked_during_a_tool_step(
        owner: &DataOwner,
        data: &std::path::Path,
        thread: &str,
    ) -> String {
        let acked = data.join("steer-acked");
        let turn = crate::test_watchdog::wait_for_condition(
            "the handler acked during its tool step",
            async || std::fs::read_to_string(&acked).ok(),
        )
        .await
        .unwrap();
        // Joined to the running Turn at once, although its call is still open (#757).
        let (state, hold, joined_turn, admission, reason, on_path) =
            mid_turn_receipt(owner, thread, "acked during the tool step").await;
        assert_eq!(
            (
                state.as_str(),
                hold,
                joined_turn.as_deref(),
                admission.as_str(),
                reason.as_deref(),
                on_path
            ),
            (
                "applied",
                None,
                Some(turn.as_str()),
                "admitted",
                Some("mid_turn_input"),
                true
            )
        );
        turn
    }

    #[tokio::test]
    async fn owner_loss_with_a_call_open_keeps_the_joined_message() {
        crate::test_watchdog::watchdog("mid-turn crash row 7", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            grant_settle_send(&data, &thread, "steer during a tool step").await;
            acked_during_a_tool_step(&owner, &data, &thread).await;
            // The owner goes away here, the call still open: the message already
            // joined its Turn and stays there.
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            let (state, hold, _, admission, _, on_path) =
                mid_turn_receipt(&owner, &thread, "acked during the tool step").await;
            assert_eq!(
                (state.as_str(), hold.as_deref(), admission.as_str(), on_path),
                ("applied", None, "admitted", true)
            );
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn an_interrupt_with_a_call_open_keeps_the_joined_message() {
        crate::test_watchdog::watchdog("mid-turn row 11", async {
            let root = tempfile::tempdir().unwrap();
            let (owner, control, server, dispatch, data, thread) =
                grant_settle_owner(root.path()).await;
            let sent = grant_settle_send(&data, &thread, "steer during a tool step").await;
            let run = sent["run_id"].as_str().unwrap().to_owned();
            let turn = acked_during_a_tool_step(&owner, &data, &thread).await;
            let interrupted = crate::ipc::call(
                &data,
                Command::TurnInterrupt(crate::protocol::TurnTarget {
                    turn_id: turn.clone(),
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(interrupted.ok, "{:?}", interrupted.error);
            grant_settle_run_end(&data, &run).await;
            let (state, hold, _, _, _, on_path) =
                mid_turn_receipt(&owner, &thread, "acked during the tool step").await;
            // It joined the interrupted Turn before the interrupt; nothing carries it.
            assert_eq!(
                (state.as_str(), hold.as_deref(), on_path),
                ("applied", None, true)
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn native_handler_adopts_an_ordinary_turn() {
        crate::test_watchdog::watchdog("native delegated Turn", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(), "--exact".into(), "control::agent_handlers::tests::turn_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = |command| crate::ipc::call(&data, command, None, None);
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None })).await.unwrap();
            let thread = created.result.unwrap_or_else(|| panic!("{:?}", created.error))["thread_id"].as_str().unwrap().to_owned();
            let model = invoke(Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs { thread_id: Some(thread.clone()), model: Some("fixture/careful".into()), ..Default::default() }))).await.unwrap();
            assert_eq!(model.result.unwrap_or_else(|| panic!("{:?}", model.error))["model"], "fixture/careful");
            let path = root.path().join("fixture.png");
            std::fs::write(&path, b"\x89PNG\r\n\x1a\nFixture").unwrap();
            let accepted = control.send_draft(owner.operation_epoch.mint(), crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            }, Some(thread.clone()), "fixture input".into(), vec![crate::attachments::AttachmentInput { path, kind: crate::protocol::AttachmentKind::Image }]).await.unwrap();
            let run = accepted["run_id"].as_str().unwrap().to_owned();
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run.clone() }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
            assert!(waited.ok, "{:?}", waited.error);
            // #745: the first Turn's finish stored the agent's own pair with its session; Core's
            // summary threshold is not shown for an agent.
            let occupancy = async |thread: &str| {
                let read = invoke(Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false, thread_id: Some(thread.into()), display: false })).await.unwrap();
                read.result.unwrap_or_else(|| panic!("{:?}", read.error))
            };
            let read = occupancy(&thread).await;
            assert_eq!(read["agent_context"], json!({"used":4321,"size":200000}));
            assert!(read.get("effective_auto_compact_at").is_none());
            let page = invoke(Command::Status(crate::protocol::StatusArgs {
                thread_id: Some(thread.clone()), all: true, ..Default::default()
            })).await.unwrap().result.unwrap();
            let attempt = page["items"].as_array().unwrap().iter().find(|row| row["kind"] == "attempt" && row["run_id"] == run).unwrap();
            assert_eq!(attempt["attempt_model"], "fixture/careful");
            assert_eq!(attempt["reported_selection"], json!({"model":"fixture/substitute", "model_name":"Fixture Substitute", "effort":"different"}));
            // #763: thread.get carries the last ended attempt's report.
            assert_eq!(occupancy(&thread).await["last_reported_selection"], json!({"model":"fixture/substitute", "model_name":"Fixture Substitute", "effort":"different"}));
            let totals = invoke(Command::UsageGet(crate::protocol::UsageGetArgs {
                run_id: Some(run), ..Default::default()
            })).await.unwrap();
            let totals = totals.result.unwrap_or_else(|| panic!("{:?}", totals.error));
            assert_eq!(totals["model_attempts"]["completed"]["input_tokens"]["known_sum"], 11);
            assert_eq!(totals["model_attempts"]["completed"]["cached_tokens"]["known_sum"], 0);
            assert!(totals["model_attempts"]["completed"]["reasoning_tokens"]["known_sum"].is_null());
            let asked = invoke(Command::MessageAsk(crate::protocol::MessageAskArgs { human: true, sender_label: None, thread_id: Some(thread.clone()), to: None, deliver: crate::protocol::Deliver::Next, answer_schema: None, text: "fixture ask".into() })).await.unwrap();
            let asked = asked.result.unwrap_or_else(|| panic!("{:?}", asked.error));
            let message_id = asked["message_id"].as_str().unwrap().to_owned();
            let ask_run = asked["run_id"].as_str().unwrap().to_owned();
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: ask_run.clone() }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
            assert!(waited.ok, "{:?}", waited.error);
            let page = invoke(Command::Status(crate::protocol::StatusArgs {
                thread_id: Some(thread.clone()), all: true, ..Default::default()
            })).await.unwrap().result.unwrap();
            let attempt = page["items"].as_array().unwrap().iter().find(|row| row["kind"] == "attempt" && row["run_id"] == ask_run).unwrap();
            assert!(attempt.get("reported_selection").is_none());
            // A newer ended attempt without a report never shows the older one.
            assert!(occupancy(&thread).await.get("last_reported_selection").is_none());
            // A finish without a pair keeps the stored one of the same session.
            assert_eq!(occupancy(&thread).await["agent_context"], json!({"used":4321,"size":200000}));
            let quiet = invoke(Command::MessageSend(crate::protocol::MessageSendArgs { max_model_requests: None, resume_recovery: false, human: true, sender_label: None, deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: "quiet cancellation".into() })).await.unwrap();
            let quiet = quiet.result.unwrap_or_else(|| panic!("{:?}", quiet.error));
            let quiet_run = quiet["run_id"].as_str().unwrap().to_owned();
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: quiet_run.clone() }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
            assert!(waited.ok, "{:?}", waited.error);
            let quiet_turn = quiet["turn_id"].as_str().unwrap().to_owned();
            let quiet_detail = invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: quiet_turn })).await.unwrap();
            let quiet_detail = quiet_detail.result.unwrap_or_else(|| panic!("{:?}", quiet_detail.error));
            assert_eq!(quiet_detail["state"], "stopped");
            assert!(quiet_detail["end_message_node_id"].is_null());
            assert!(quiet_detail["recovery_hint"].is_null());
            let crash = invoke(Command::MessageSend(crate::protocol::MessageSendArgs { max_model_requests: None, resume_recovery: false, human: true, sender_label: None, deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: "fixture crash".into() })).await.unwrap();
            let crash = crash.result.unwrap_or_else(|| panic!("{:?}", crash.error));
            let crash_run = crash["run_id"].as_str().unwrap().to_owned();
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: crash_run.clone() }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
            assert_eq!(waited.result.unwrap_or_else(|| panic!("{:?}", waited.error))["status"], "recovery_wait");
            let crash_detail = invoke(Command::RunGet(crate::protocol::RunTarget { run_id: crash_run })).await.unwrap();
            let crash_detail = crash_detail.result.unwrap_or_else(|| panic!("{:?}", crash_detail.error));
            let crash_turn = invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: crash_detail["turn_id"].as_str().unwrap().into() })).await.unwrap();
            let crash_turn = crash_turn.result.unwrap_or_else(|| panic!("{:?}", crash_turn.error));
            assert_eq!(crash_turn["state"], "recovery_wait");
            assert!(crash_turn["end_message_node_id"].is_null());
            assert!(crash_turn["recovery_hint"].is_string());
            let session = saved_session(&owner, &thread, "fixture").await;
            assert_eq!(session, (Some("replacement".into()), vec![json!(["fresh","no_saved"]), json!(["handoff","not_found"])]));
            // The replacement session reported no pair, and the old one is not carried over.
            assert!(occupancy(&thread).await.get("agent_context").is_none());
            let completion = control.agent_handlers.entries.lock().await[&Slot::turn("fixture", &thread)].completion.clone();
            let mut completion = completion;
            assert!(confirm_cleanup(completion.clone()).await);
            assert_eq!(completion.wait_for(Option::is_some).await.unwrap().as_ref().unwrap().exit_code, Some(17), "{}", std::fs::read_to_string(data.join("turn-child-panic.txt")).unwrap_or_default());
            let settled = invoke(Command::MessageGet(crate::protocol::MessageTarget { message_id: message_id.clone(), source_thread_id: None })).await.unwrap();
            assert_eq!(settled.result.unwrap_or_else(|| panic!("{:?}", settled.error))["reply"]["state"], "ignored");
            use shellboy_protocol::{agent::PolicyDecision, history_reply::HistoryItem};
            let history = invoke(Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                include_placement: false,
                outstanding_operation_ids: Vec::new(),
                terminal_reply_id: None,
                include_observation: false, observe_node_ids: Vec::new(), thread_id: thread,
                items: true, ordinal: Some(0), node_id: None, expect_node_id: None,
                before: 0, after: 40, excerpt_chars: 32,
            })).await.unwrap();
            let history = history.result.unwrap_or_else(|| panic!("{:?}", history.error));
            let items = history["items"].as_array().unwrap().iter().flat_map(|node| {
                node["items"].as_array().into_iter().flatten().map(|item| {
                    serde_json::from_value::<HistoryItem>(item.clone()).unwrap()
                })
            }).collect::<Vec<_>>();
            assert!(items.iter().any(|item| matches!(item, HistoryItem::Text { text, .. } if text == "delegated answer")));
            let approvals = items.into_iter().filter_map(|item| match item {
                HistoryItem::ToolResult { descriptor, policy_decision: Some(decision), execution_ids, .. } => {
                    assert!(execution_ids.is_empty());
                    Some((descriptor.call_id.unwrap(), decision))
                }
                _ => None,
            }).collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(approvals, std::collections::BTreeMap::from([
                ("external".into(), PolicyDecision::Allowed), ("denied".into(), PolicyDecision::Denied),
            ]));
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[test]
    fn full_class_turn_child() {
        use shellboy_protocol::agent::{
            AppendArgs, FinishArgs, Outcome, SessionCapabilities, SessionUpdate, Update,
        };
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let diagnostic = data.join("full-class-child-panic.txt");
        std::panic::set_hook(Box::new(move |failure| {
            let _ = std::fs::write(&diagnostic, failure.to_string());
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let invoke = |command| crate::ipc::call(&data, command, None, None);
                let pulled = invoke(Command::AgentTurnWait(WaitArgs {
                    input: false,
                    handler: key.clone(),
                    attempt_id: None,
                }))
                .await
                .unwrap();
                let grant = pulled
                    .result
                    .unwrap_or_else(|| panic!("{:?}", pulled.error));
                assert_eq!(grant["kind"], "turn");
                let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                // The attempt's observer stays open for the whole Turn.
                let observer = {
                    let (data, command) = (
                        data.clone(),
                        Command::AgentTurnWait(WaitArgs {
                            input: false,
                            handler: key.clone(),
                            attempt_id: Some(attempt_id.clone()),
                        }),
                    );
                    tokio::spawn(async move { crate::ipc::call(&data, command, None, None).await })
                };
                let append = |update| {
                    invoke(Command::AgentTurnAppend(AppendArgs {
                        handler: key.clone(),
                        attempt_id: attempt_id.clone(),
                        update,
                    }))
                };
                let session = append(Update::Session {
                    session: SessionUpdate::Fresh {
                        id: "full-class".into(),
                    },
                    capabilities: SessionCapabilities {
                        load_session: false,
                        mid_turn_input: false,
                    },
                })
                .await
                .unwrap();
                assert!(session.ok, "{:?}", session.error);
                let epoch = pulled.operation_id.split_once(':').unwrap().0;
                let launch_id = format!("{epoch}:{}", uuid::Uuid::new_v4());
                let issued = invoke(Command::AgentProcessIssue(ProcessIssueArgs {
                    handler: key.clone(),
                    attempt_id: attempt_id.clone(),
                    launch_id: launch_id.clone(),
                }))
                .await
                .unwrap();
                assert!(issued.ok, "{:?}", issued.error);
                let retired = invoke(Command::AgentProcessRetire(ProcessRetireArgs {
                    handler: key.clone(),
                    launch_id,
                }))
                .await
                .unwrap();
                assert!(retired.ok, "{:?}", retired.error);
                let text = append(Update::Text {
                    delta: "answer under full client classes".into(),
                })
                .await
                .unwrap();
                assert!(text.ok, "{:?}", text.error);
                let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                    background_pending: false,
                    reported_selection: None,
                    context: None,
                    failure_reason: None,
                    handler: key.clone(),
                    attempt_id,
                    outcome: Outcome::Completed,
                    usage: None,
                }))
                .await
                .unwrap();
                assert!(finished.ok, "{:?}", finished.error);
                let observed = observer.await.unwrap().unwrap();
                assert_eq!(
                    observed
                        .result
                        .unwrap_or_else(|| panic!("{:?}", observed.error))["kind"],
                    "retired"
                );
            });
    }

    /// #738: clients that hold every ordinary and wait permit cannot end an agent Turn.
    #[tokio::test]
    async fn handler_turn_completes_while_clients_hold_the_ordinary_and_wait_classes() {
        const HELD_RUN: &str = "held-by-a-client";
        crate::test_watchdog::watchdog("handler Turn under full client classes", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [
                std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(),
                "control::agent_handlers::tests::full_class_turn_child".into(),
            ];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, mut receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let (forward, forwarded) = tokio::sync::mpsc::channel(8);
            let dispatch = tokio::spawn(control.clone().serve(forwarded));
            // Admitted client requests that Control has not answered yet: until
            // released, each keeps its permit, as a slow read or a parked wait does.
            let held_request = |command: &Command| match command {
                Command::ConfigGet(_) => true,
                Command::Wait(args) => matches!(args.conditions.as_slice(),
                    [crate::protocol::WaitCondition::RunEnded { run_id }] if run_id == HELD_RUN),
                _ => false,
            };
            let (held_count, mut held_seen) = watch::channel(0usize);
            let (release, mut released) = watch::channel(false);
            let gate = tokio::spawn(async move {
                let mut held = Vec::new();
                loop {
                    let invocation = tokio::select! {
                        biased;
                        _ = released.wait_for(|released| *released), if !*released.borrow() => {
                            held.clear();
                            continue;
                        }
                        invocation = receive.recv() => match invocation {
                            Some(invocation) => invocation,
                            None => break,
                        },
                    };
                    if !*released.borrow() && held_request(&invocation.request.command) {
                        held.push(invocation);
                        held_count.send_replace(held.len());
                    } else if forward.send(invocation).await.is_err() {
                        break;
                    }
                }
            });
            control.start().await.unwrap();
            let invoke = |command| crate::ipc::call(&data, command, None, None);
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None })).await.unwrap();
            let thread = created.result.unwrap_or_else(|| panic!("{:?}", created.error))["thread_id"].as_str().unwrap().to_owned();
            let held_wait = || Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: HELD_RUN.into() }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None });
            let limits = owner.ipc_admission.snapshot();
            let holders: Vec<_> = (0..limits.ordinary.limit).map(|_| Command::ConfigGet(crate::protocol::ConfigGetArgs {}))
                .chain((0..limits.wait.limit).map(|_| held_wait()))
                .map(|command| {
                    let data = data.clone();
                    tokio::spawn(async move { crate::ipc::call(&data, command, None, None).await })
                }).collect();
            let total = limits.ordinary.limit + limits.wait.limit;
            held_seen.wait_for(|held| *held == total).await.unwrap();
            for command in [Command::ConfigGet(crate::protocol::ConfigGetArgs {}), held_wait()] {
                let refused = invoke(command).await.unwrap();
                assert_eq!(refused.error.unwrap().details.unwrap()["phase"], "admission");
            }
            let slot = Slot::turn("fixture", &thread);
            let published = control.waits.keyed.subscribe([wake(&slot)]);
            let sent = invoke(Command::MessageSend(crate::protocol::MessageSendArgs { max_model_requests: None, resume_recovery: false, human: true, sender_label: None, deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: "answer while clients hold their classes".into() })).await.unwrap();
            let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
            let run = sent["run_id"].as_str().unwrap().to_owned();
            let turn = sent["turn_id"].as_str().unwrap().to_owned();
            published.notify.notified().await;
            // The child exits after its Turn's Finish is acknowledged, or on a refusal.
            let mut completion = control.agent_handlers.entries.lock().await[&slot].completion.clone();
            completion.wait_for(Option::is_some).await.unwrap();
            let status = invoke(Command::Status(crate::protocol::StatusArgs::default())).await.unwrap();
            let admission = &status.result.unwrap_or_else(|| panic!("{:?}", status.error))["ipc_admission"];
            assert_eq!(admission["handler"]["refused"], 0);
            // The client classes stayed full for the whole Turn.
            assert!(admission["ordinary"]["refused"].as_u64().unwrap() >= 1);
            assert_eq!(held_seen.borrow().to_owned(), total);
            release.send_replace(true);
            for holder in holders {
                assert!(!holder.await.unwrap().unwrap().ok);
            }
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
            assert!(waited.ok, "{:?}", waited.error);
            let detail = invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: turn })).await.unwrap();
            let detail = detail.result.unwrap_or_else(|| panic!("{:?}", detail.error));
            assert_eq!(detail["state"], "completed", "{}", std::fs::read_to_string(data.join("full-class-child-panic.txt")).unwrap_or_default());
            server.shutdown().await.unwrap();
            gate.await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    /// #738: an attempt observer's permit ends with its connection, so a
    /// handler that cuts and reopens observers never exhausts its own bound.
    #[tokio::test]
    async fn dropped_attempt_observers_return_their_handler_permits() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, Update};
        crate::test_watchdog::watchdog("dropped attempt observers", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let slot = Slot::turn("fixture", &thread);
            let published = control.waits.keyed.subscribe([wake(&slot)]);
            invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.clone()), text: "observe and cut".into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            })).await;
            published.notify.notified().await;
            let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
            let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
            let bound = crate::ipc::HANDLER_WORK;
            let permits = owner.ipc_admission.handler_slot(&key.token).unwrap();
            for _ in 0..3 {
                // Observers take the whole bound; the next one is refused.
                let calls = (0..=bound).map(|_| {
                    let (data, command) = (data.clone(), Command::AgentTurnWait(WaitArgs {
                        input: false, handler: key.clone(), attempt_id: Some(attempt_id.clone()),
                    }));
                    tokio::spawn(async move { crate::ipc::call(&data, command, None, None).await })
                }).collect::<Vec<_>>();
                let (first, _, parked) = futures_util::future::select_all(calls).await;
                assert_eq!(first.unwrap().unwrap().error.unwrap().details.unwrap()["phase"], "admission");
                // Cut every parked observer; each permit returns with its connection.
                for observer in parked {
                    observer.abort();
                }
                drop(permits.acquire_many(bound as u32).await.unwrap());
            }
            let appended = invoke(Command::AgentTurnAppend(AppendArgs {
                handler: key.clone(), attempt_id: attempt_id.clone(), update: Update::Text { delta: "after cut observers".into() },
            })).await;
            assert_eq!(appended["kind"], "accepted");
            let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id, outcome: Outcome::Completed,
                failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: false,
            })).await;
            assert_eq!(finished["kind"], "reported");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[test]
    fn exit_before_session_child() {
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let pulled = crate::ipc::call(
                    &data,
                    Command::AgentTurnWait(WaitArgs {
                        input: false,
                        handler: key,
                        attempt_id: None,
                    }),
                    None,
                    None,
                )
                .await
                .unwrap();
                assert!(pulled.ok, "{:?}", pulled.error);
            });
        std::process::exit(3);
    }

    /// #738: a handler that exits gives back its connections and descriptors
    /// at once, without its slot being used again.
    #[tokio::test]
    async fn an_exited_handler_returns_its_admission_share() {
        crate::test_watchdog::watchdog("exited handler admission share", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::exit_before_session_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let base = owner.ipc_admission.snapshot().max_connections;
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let run = invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread), text: "exit before the session".into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            })).await["run_id"].as_str().unwrap().to_owned();
            let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await;
            assert_eq!(waited["status"], "recovery_wait");
            owner.ipc_admission.live_slots().wait_for(|live| *live == 0).await.unwrap();
            assert_eq!(owner.ipc_admission.snapshot().max_connections, base);
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn restart_owner_child() {
        let Some(root) = std::env::var_os("SHELLBOY_RESTART_FIXTURE_ROOT").map(PathBuf::from)
        else {
            return;
        };
        let owner = DataOwner::start(
            Some(root.join("config.toml")),
            Some(root.join("data")),
            root.clone(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root);
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let _server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        let _ready = crate::child_ready::announce("fixture owner ready").await;
        std::future::pending::<()>().await;
    }

    #[tokio::test]
    async fn restart_handler_child() {
        use shellboy_protocol::agent::{AppendArgs, SessionUpdate, Update};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let grant = crate::ipc::call(
            &data,
            Command::AgentTurnWait(WaitArgs {
                input: false,
                handler: key.clone(),
                attempt_id: None,
            }),
            None,
            None,
        )
        .await
        .unwrap()
        .result
        .unwrap();
        assert_eq!(grant["session"], json!({"mode":"fresh"}));
        let binding = Command::AgentTurnAppend(AppendArgs {
            handler: key.clone(),
            attempt_id: grant["attempt_id"].as_str().unwrap().into(),
            update: Update::Session {
                session: SessionUpdate::Fresh {
                    id: "survives-restart".into(),
                },
                capabilities: shellboy_protocol::agent::SessionCapabilities {
                    load_session: false,
                    mid_turn_input: false,
                },
            },
        });
        assert_eq!(
            crate::ipc::call(&data, binding, None, None)
                .await
                .unwrap()
                .result
                .unwrap()["kind"],
            "accepted"
        );
        let append = AppendArgs {
            handler: key,
            attempt_id: grant["attempt_id"].as_str().unwrap().into(),
            update: Update::Text {
                delta: "unsaved preview".into(),
            },
        };
        let response =
            crate::ipc::call(&data, Command::AgentTurnAppend(append.clone()), None, None)
                .await
                .unwrap();
        assert_eq!(response.result.unwrap()["kind"], "accepted");
        let rendezvous =
            std::fs::read_to_string(data.parent().unwrap().join("rendezvous")).unwrap();
        let mut socket = tokio::net::TcpStream::connect(rendezvous).await.unwrap();
        socket.write_all(format!("{}\n", json!({"append":append,"operation_id":response.operation_id,"turn_id":grant["turn_id"]})).as_bytes()).await.unwrap();
        // Stay alive until either containment kills this process or the harness closes.
        let mut byte = [0];
        assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn native_owner_death_recovers_the_inflight_agent_turn_on_restart() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
        crate::test_watchdog::watchdog("abrupt owner restart with a granted agent Turn", async {
            let readiness = crate::child_ready::Readiness::bind().await;
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let exe = std::env::current_exe().unwrap();
            let argv = [exe.as_os_str().to_str().unwrap(), "--exact", "control::agent_handlers::tests::restart_handler_child"];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let rendezvous = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            std::fs::write(root.path().join("rendezvous"), rendezvous.local_addr().unwrap().to_string()).unwrap();
            let mut child = tokio::process::Command::new(exe)
                .args(["--exact", "control::agent_handlers::tests::restart_owner_child", "--nocapture"])
                .env("SHELLBOY_RESTART_FIXTURE_ROOT", root.path())
                .env(crate::child_ready::PORT_ENV, readiness.port())
                .stdout(std::process::Stdio::null()).kill_on_drop(true).spawn().unwrap();
            readiness.frame("fixture owner ready").await;
            let invoke = |command, operation| crate::ipc::call(&data, command, operation, None);
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None }), None).await.unwrap();
            let thread = created.result.unwrap_or_else(|| panic!("{:?}", created.error))["thread_id"].as_str().unwrap().to_owned();
            let sent = invoke(Command::MessageSend(crate::protocol::MessageSendArgs { max_model_requests: None, resume_recovery: false, human: true, sender_label: None, deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: "interrupted input".into() }), None).await.unwrap();
            let run = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error))["run_id"].as_str().unwrap().to_owned();
            let (socket, _) = rendezvous.accept().await.unwrap();
            let mut witness = BufReader::new(socket);
            let mut line = String::new();
            assert_ne!(witness.read_line(&mut line).await.unwrap(), 0);
            let report: Value = serde_json::from_str(&line).unwrap();
            let append: shellboy_protocol::agent::AppendArgs = serde_json::from_value(report["append"].clone()).unwrap();
            let turn = report["turn_id"].as_str().unwrap().to_owned();
            let attempt = append.attempt_id.clone();
            // Do not send the owner an orderly shutdown signal or close the handler socket.
            child.kill().await.unwrap();
            assert!(!child.wait().await.unwrap().success());
            // Abrupt process death can reset the witness socket on Windows.
            match witness.read(&mut [0]).await {
                Ok(0) => {},
                #[cfg(windows)]
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {},
                result => panic!("owned handler did not close its witness socket: {result:?}"),
            }
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            assert_eq!(saved_session(&owner, &thread, "fixture").await, (Some("survives-restart".into()), vec![json!(["fresh","no_saved"])]));
            let status = owner.db.call(move |db| {
                Ok(db.query_row("SELECT r.stop_reason,u.state,u.answer_node_id IS NULL,u.recovery_reason_json,a.state,t.backend_session IS NULL FROM run r JOIN turn u ON u.run_id=r.id JOIN thread t ON t.id=u.thread_id JOIN model_attempt a ON a.turn_id=u.id WHERE r.id=?1 AND u.id=?2 AND a.id=?3 AND t.id=?4", rusqlite::params![run,turn,attempt,thread], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,bool>(5)?)))?)
            }).await.unwrap();
            assert_eq!((&*status.0, &*status.1, status.2, &*status.4, status.5), ("previous_instance_interrupted", "stopped", true, "incomplete", false));
            assert_eq!(serde_json::from_str::<Value>(&status.3).unwrap()["result_uncertain"], true);
            let exact = invoke(Command::AgentTurnAppend(append.clone()), Some(report["operation_id"].as_str().unwrap().into())).await;
            assert!(!exact.is_ok_and(|reply| reply.ok));
            let stale = invoke(Command::AgentTurnAppend(append), None).await.unwrap();
            assert_eq!(stale.error.unwrap().code, ErrorCode::InvalidState);
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // Holds its granted Turn open until the harness releases it; "crash" exits.
    #[test]
    fn isolated_turn_child() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, SessionUpdate, Update};
        use std::io::{BufRead, Read, Write};
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: std::env::var("SHELLBOY_AGENT_CONNECTION").unwrap(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let rendezvous =
            std::fs::read_to_string(data.parent().unwrap().join("rendezvous")).unwrap();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let invoke = |command| crate::ipc::call(&data, command, None, None);
                let mut socket = std::net::TcpStream::connect(rendezvous.trim()).unwrap();
                loop {
                    let reply = invoke(Command::AgentTurnWait(WaitArgs {
                        input: false,
                        handler: key.clone(),
                        attempt_id: None,
                    }))
                    .await
                    .unwrap();
                    let Some(grant) = reply.result else {
                        assert_eq!(reply.error.unwrap().code, ErrorCode::InvalidState);
                        break;
                    };
                    assert_eq!(grant["kind"], "turn");
                    let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                    let text = grant["input"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .rev()
                        .filter(|item| item["role"] == "user")
                        .find_map(|item| item.pointer("/content/0/text").and_then(Value::as_str))
                        .unwrap()
                        .to_owned();
                    if text == "ambiguous session open" {
                        assert_eq!(
                            grant["session"],
                            json!({"mode":"continue","id":"finish C later"})
                        );
                        let reported = invoke(Command::AgentTurnFinish(FinishArgs {
                            background_pending: false,
                            handler: key.clone(),
                            attempt_id,
                            outcome: Outcome::Failed,
                            failure_reason: Some(
                                shellboy_protocol::agent::AgentFailureReason::SessionResumeFailed,
                            ),
                            usage: None,
                            reported_selection: None,
                            context: None,
                        }))
                        .await
                        .unwrap();
                        assert_eq!(reported.result.unwrap()["kind"], "reported");
                        break;
                    }
                    let session = match text.as_str() {
                        "finish C" => {
                            assert_eq!(grant["session"], json!({"mode":"fresh"}));
                            Some(SessionUpdate::Fresh {
                                id: "before-switch".into(),
                            })
                        }
                        "finish C again" | "finish C later" => {
                            assert_eq!(grant["session"], json!({"mode":"handoff"}));
                            // Core renders the text (#715): preamble, then layers, then the handoff line.
                            let rendered = grant["instructions"].as_str().unwrap();
                            assert_eq!(
                                rendered.split("\n\n").next(),
                                Some(crate::control::request_parts::AGENT_PREAMBLE)
                            );
                            assert!(rendered.ends_with("Page History as needed."));
                            // Hand the exact granted text to the harness, which checks History against it.
                            std::fs::write(
                                data.parent().unwrap().join("granted-head.json"),
                                grant["instructions"].to_string(),
                            )
                            .unwrap();
                            assert!(
                                !grant["input"]
                                    .to_string()
                                    .contains("shellboy history window --thread")
                            );
                            Some(SessionUpdate::Handoff {
                                id: text.clone(),
                                cause: None,
                            })
                        }
                        _ => None,
                    };
                    if let Some(session) = session {
                        let response = invoke(Command::AgentTurnAppend(AppendArgs {
                            handler: key.clone(),
                            attempt_id: attempt_id.clone(),
                            update: Update::Session {
                                session,
                                capabilities: shellboy_protocol::agent::SessionCapabilities {
                                    load_session: false,
                                    mid_turn_input: false,
                                },
                            },
                        }))
                        .await
                        .unwrap();
                        assert_eq!(response.result.unwrap()["kind"], "accepted");
                    }
                    if text != "finish B" {
                        let append = |update| {
                            invoke(Command::AgentTurnAppend(AppendArgs {
                                handler: key.clone(),
                                attempt_id: attempt_id.clone(),
                                update,
                            }))
                        };
                        let appended = append(Update::Text {
                            delta: format!("working on {text}"),
                        })
                        .await
                        .unwrap();
                        assert_eq!(appended.result.unwrap()["kind"], "accepted");
                        if text == "stop after tools" {
                            let refused = append(Update::ToolCall {
                                call_id: "bad".into(),
                                name: "Read".into(),
                                arguments: "{".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(refused.error.unwrap().code, ErrorCode::InvalidArgument);
                            let appended = append(Update::Text {
                                delta: " without a split".into(),
                            })
                            .await
                            .unwrap();
                            assert_eq!(appended.result.unwrap()["kind"], "accepted");
                        }
                    }
                    writeln!(socket, "{text}").unwrap();
                    if text == "stop after tools" {
                        for cycle in 0..4 {
                            let call_id = format!("fixture-step-{cycle}");
                            let call = invoke(Command::AgentTurnAppend(AppendArgs {
                                handler: key.clone(),
                                attempt_id: attempt_id.clone(),
                                update: Update::ToolCall {
                                    call_id: call_id.clone(),
                                    name: "Read".into(),
                                    arguments: "{}".into(),
                                },
                            }))
                            .await
                            .unwrap();
                            assert_eq!(call.result.unwrap()["kind"], "accepted");
                            socket.write_all(b"r").unwrap();
                            let mut release = [0];
                            socket.read_exact(&mut release).unwrap();
                            let result = invoke(Command::AgentTurnAppend(AppendArgs {
                                handler: key.clone(),
                                attempt_id: attempt_id.clone(),
                                update: Update::ToolResult {
                                    call_id,
                                    output: "x".repeat(300_000),
                                },
                            }))
                            .await
                            .unwrap();
                            assert_eq!(result.result.unwrap()["kind"], "accepted");
                            // Hold the next call until the observer consumes this step's change.
                            socket.read_exact(&mut release).unwrap();
                        }
                    }
                    let mut release = [0];
                    socket.read_exact(&mut release).unwrap();
                    if text == "crash" {
                        std::process::exit(17);
                    }
                    if text == "stop after tools" {
                        let stopped = invoke(Command::AgentTurnWait(WaitArgs {
                            input: false,
                            handler: key.clone(),
                            attempt_id: Some(attempt_id.clone()),
                        }))
                        .await
                        .unwrap();
                        assert_eq!(stopped.result.unwrap()["kind"], "cancelled");
                    }
                    let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                        background_pending: false,
                        handler: key.clone(),
                        attempt_id,
                        outcome: if text == "stop after tools" {
                            Outcome::Cancelled
                        } else {
                            Outcome::Completed
                        },
                        usage: None,
                        failure_reason: None,
                        reported_selection: None,
                        context: None,
                    }))
                    .await
                    .unwrap();
                    assert_eq!(
                        finished.result.unwrap()["kind"],
                        if text == "stop after tools" {
                            "cancelled"
                        } else {
                            "reported"
                        }
                    );
                    if !matches!(
                        text.as_str(),
                        "finish B" | "finish C again" | "finish C later"
                    ) {
                        let _ = std::io::BufReader::new(socket).lines().next();
                        break;
                    }
                }
            });
    }

    #[tokio::test]
    async fn one_thread_handler_exit_ends_only_that_threads_turn() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        crate::test_watchdog::watchdog("per-Thread agent handler isolation", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::isolated_turn_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={0}\n[connections.alternate]\nkind='agent'\nhandler.command={0}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let rendezvous = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            std::fs::write(root.path().join("rendezvous"), rendezvous.local_addr().unwrap().to_string()).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let emitted = owner.diagnostics.observe_emitted();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let mut turns = std::collections::BTreeMap::new();
            for text in ["crash", "finish B", "finish C", "stop after tools"] {
                let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                    agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
                })).await["thread_id"].as_str().unwrap().to_owned();
                let sent = if matches!(text, "crash" | "finish B" | "stop after tools") {
                    let path = root.path().join(format!("{text}.png"));
                    std::fs::write(&path, b"\x89PNG\r\n\x1a\nfixture").unwrap();
                    control.send_draft(owner.operation_epoch.mint(), crate::protocol::ThreadCreateArgs {
                        agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
                    }, Some(thread.clone()), text.into(), vec![crate::attachments::AttachmentInput { path, kind: crate::protocol::AttachmentKind::Image }]).await.unwrap()
                } else {
                    invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                        max_model_requests: None, resume_recovery: false, human: true, sender_label: None,
                        deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: text.into(),
                    })).await
                };
                turns.insert(text.to_owned(), (sent["run_id"].as_str().unwrap().to_owned(), sent["turn_id"].as_str().unwrap().to_owned(), thread));
            }
            // Each child reaches its own public grant before the harness proceeds.
            let mut held = std::collections::BTreeMap::new();
            for _ in 0..4 {
                let (socket, _) = rendezvous.accept().await.unwrap();
                let mut socket = BufReader::new(socket);
                let mut line = String::new();
                socket.read_line(&mut line).await.unwrap();
                held.insert(line.trim().to_owned(), socket);
            }
            let (arrived, at_departure) = tokio::sync::oneshot::channel();
            let (release, let_departure_apply) = tokio::sync::oneshot::channel();
            let (applied, departure_applied) = tokio::sync::oneshot::channel();
            *control.agent_handlers.departure_cut.lock().await = Some(DepartureCut { arrived, release: let_departure_apply, applied });
            let switch = |connection: &str| Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                thread_id: Some(turns["finish C"].2.clone()), connection: Some(connection.into()), ..Default::default()
            }));
            assert_eq!(saved_session(&owner, &turns["finish C"].2, "fixture").await.0.as_deref(), Some("before-switch"));
            assert_eq!(invoke(switch("alternate")).await["connection"], "alternate");
            assert_eq!(saved_session(&owner, &turns["finish C"].2, "alternate").await.0, None);
            at_departure.await.unwrap();
            assert_eq!(invoke(switch("fixture")).await["connection"], "fixture");
            let wait_run = async |run_id: &str| invoke(Command::Wait(crate::protocol::WaitArgs {
                conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run_id.into() }],
                timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None,
            })).await["status"].clone();
            let turn = async |turn_id: &str| invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: turn_id.into() })).await;
            held.get_mut("crash").unwrap().get_mut().write_all(b"x").await.unwrap();
            let (crash_run, crash_turn, _) = &turns["crash"];
            assert_eq!(wait_run(crash_run).await, "recovery_wait");
            let crashed = turn(crash_turn).await;
            assert_eq!(crashed["state"], "recovery_wait");
            assert_eq!(saved_session(&owner, &turns["crash"].2, "fixture").await, (None, vec![]));
            assert_eq!(crashed["context"]["recovery_reason"]["details"]["agent_stop"], json!({"kind":"handler_exited","exit_code":17,"exit_signal":null}));
            for text in ["finish B", "finish C"] {
                held.get_mut(text).unwrap().get_mut().write_all(b"x").await.unwrap();
                let (run, turn_id, _) = &turns[text];
                assert_eq!(wait_run(run).await, "satisfied");
                assert_eq!(turn(turn_id).await["state"], "completed");
            }
            let send = async |parent: &str, text: &str| invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                max_model_requests: None, resume_recovery: false, human: true, sender_label: None,
                deliver: crate::protocol::Deliver::Next, thread_id: Some(turns[parent].2.clone()), text: text.into(),
            })).await;
            let read_grant = async |child: &mut BufReader<tokio::net::TcpStream>, expected: &str| {
                let mut line = String::new();
                child.read_line(&mut line).await.unwrap();
                assert_eq!(line.trim(), expected);
            };
            let fresh = send("finish C", "finish C again").await;
            let (socket, _) = rendezvous.accept().await.unwrap();
            let mut fresh_child = BufReader::new(socket);
            read_grant(&mut fresh_child, "finish C again").await;
            match held.get_mut("finish C").unwrap().read(&mut [0]).await {
                Ok(0) => {},
                #[cfg(windows)]
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {},
                result => panic!("departed child did not close its socket: {result:?}"),
            }
            release.send(()).unwrap();
            departure_applied.await.unwrap();
            fresh_child.get_mut().write_all(b"x").await.unwrap();
            assert_eq!(wait_run(fresh["run_id"].as_str().unwrap()).await, "satisfied");
            assert_eq!(turn(fresh["turn_id"].as_str().unwrap()).await["state"], "completed");
            let handoff_turn = fresh["turn_id"].as_str().unwrap().to_owned();
            let handoff_history = owner.db.call(move |db| {
                let mut rows = db.prepare("SELECT n.kind,n.payload_json,n.notification_event_id IS NOT NULL FROM thread_path p
                    JOIN node n ON n.id=p.node_id JOIN turn u ON u.id=n.turn_id AND u.thread_id=p.thread_id
                    WHERE u.id=?1 ORDER BY p.ordinal")?;
                let history = rows.query_map([handoff_turn], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, bool>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(history)
            }).await.unwrap();
            // The head the child was actually granted, as text: no History row (user, event, notification, response) may carry it.
            let granted_head: Value = serde_json::from_str(&std::fs::read_to_string(root.path().join("granted-head.json")).unwrap()).unwrap();
            fn head_strings(value: &Value, out: &mut Vec<String>) {
                match value {
                    Value::String(text) => out.extend(text.lines().map(str::trim).filter(|line| line.chars().count() >= 24).map(str::to_owned)),
                    Value::Array(items) => items.iter().for_each(|item| head_strings(item, out)),
                    Value::Object(map) => map.values().for_each(|item| head_strings(item, out)),
                    _ => {}
                }
            }
            let mut head_lines = vec![];
            head_strings(&granted_head, &mut head_lines);
            assert!(!head_lines.is_empty(), "granted head carried no text: {granted_head}");
            let head_text = granted_head.to_string();
            // Ordinary notifications remain in the selected path; check their payloads too.
            for (_, payload, _) in &handoff_history {
                assert!(!payload.contains("shellboy history window --thread"));
                assert!(!payload.contains(&head_text), "History row carries the granted head: {payload}");
                for line in &head_lines {
                    assert!(!payload.contains(line.as_str()), "History row carries a head line {line:?}: {payload}");
                }
            }
            let content = handoff_history.iter().filter(|(_, _, notification)| !notification).collect::<Vec<_>>();
            assert_eq!(content.iter().map(|(kind, _, _)| kind.as_str()).collect::<Vec<_>>(), ["user", "event", "assistant_response"], "{handoff_history:?}");
            assert_eq!(serde_json::from_str::<Value>(&content[0].1).unwrap()["content"][0]["text"], "finish C again", "{:?}", content[0]);
            assert_eq!(serde_json::from_str::<Value>(&content[1].1).unwrap(), json!({"kind":"agent_session_started_fresh","start":"handoff","cause":"no_saved"}));
            assert!(content[2].1.contains("working on finish C again"));
            let thread = &turns["finish C"].2;
            assert_eq!(saved_session(&owner, thread, "fixture").await, (Some("finish C again".into()), vec![json!(["fresh","no_saved"]), json!(["handoff","no_saved"])]));
            let named = invoke(Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                thread_id: thread.clone(), ordinal: None, before: 199, after: 0, node_id: None, expect_node_id: None,
                excerpt_chars: 32, items: true, include_placement: false, include_observation: false,
                observe_node_ids: vec![], outstanding_operation_ids: vec![], terminal_reply_id: None,
            })).await;
            assert_eq!(named["items"].as_array().unwrap().iter().filter(|row| row.pointer("/provenance/notification/kind") == Some(&json!("agent_session_started_fresh")))
                .map(|row| (row["provenance"]["notification"]["start"].as_str().unwrap(), &row["items"])).collect::<Vec<_>>(), [("fresh", &json!([])), ("handoff", &json!([]))], "{named}");
            invoke(Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                thread_id: Some(thread.clone()), agent_session_reset: true, ..Default::default()
            }))).await;
            assert_eq!(saved_session(&owner, thread, "fixture").await.0, None);
            // The reset advances the settings fence, so the next Turn retires the old handler as a connection change does.
            let later = send("finish C", "finish C later").await;
            let (socket, _) = rendezvous.accept().await.unwrap();
            let mut later_child = BufReader::new(socket);
            read_grant(&mut later_child, "finish C later").await;
            match fresh_child.read(&mut [0]).await {
                Ok(0) => {},
                #[cfg(windows)]
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {},
                result => panic!("handler before the reset did not close its socket: {result:?}"),
            }
            later_child.get_mut().write_all(b"x").await.unwrap();
            assert_eq!(wait_run(later["run_id"].as_str().unwrap()).await, "satisfied");
            for (parent, text, child) in [
                ("finish B", "finish B later", held.get_mut("finish B").unwrap()),
            ] {
                let later = send(parent, text).await;
                read_grant(child, text).await;
                child.get_mut().write_all(b"x").await.unwrap();
                assert_eq!(wait_run(later["run_id"].as_str().unwrap()).await, "satisfied");
            }
            let ambiguous = send("finish C", "ambiguous session open").await;
            assert_eq!(wait_run(ambiguous["run_id"].as_str().unwrap()).await, "recovery_wait");
            let failed = turn(ambiguous["turn_id"].as_str().unwrap()).await;
            assert_eq!(failed["context"]["recovery_reason"]["details"]["agent_failure_reason"], "session_resume_failed");
            assert_eq!(saved_session(&owner, &turns["finish C"].2, "fixture").await, (Some("finish C later".into()), vec![json!(["fresh","no_saved"]), json!(["handoff","no_saved"]), json!(["handoff","no_saved"])]));
            let (run, turn_id, thread) = &turns["stop after tools"];
            let step_ids = async || {
                let history = invoke(Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                    include_placement: false, outstanding_operation_ids: Vec::new(), terminal_reply_id: None,
                    include_observation: false, observe_node_ids: Vec::new(), thread_id: thread.clone(),
                    items: true, ordinal: Some(0), node_id: None, expect_node_id: None, before: 0, after: 40, excerpt_chars: 32,
                })).await;
                history["items"].as_array().unwrap().iter().flat_map(|node| node["items"].as_array().into_iter().flatten()).filter_map(|item| {
                    match serde_json::from_value::<shellboy_protocol::history_reply::HistoryItem>(item.clone()).unwrap() {
                        shellboy_protocol::history_reply::HistoryItem::ToolResult { descriptor, .. } => descriptor.call_id,
                        _ => None,
                    }
                }).collect::<Vec<_>>()
            };
            let socket = held.get_mut("stop after tools").unwrap();
            let observe = |change_cursor, timeout_ms| Command::EventsWait(crate::protocol::EventsWaitArgs {
                execution_thread_id: None, change_cursor, thread_ids: vec![thread.clone()], timeout_ms,
                include_text: false, include_reasoning_activity: false, include_output: false, include_calls: false,
                history_thread_ids: vec![thread.clone()], outputs_thread_ids: Vec::new(), history_display: false, named_request_recipient: None, named_request_fence: None,
            });
            let mut expected = Vec::new();
            for cycle in 0..4 {
                assert_eq!(socket.read_u8().await.unwrap(), b'r');
                let baseline = invoke(observe(None, 0)).await;
                let cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
                socket.get_mut().write_all(b"x").await.unwrap();
                let mut changed = invoke(observe(Some(cursor), crate::protocol::DEFAULT_WAIT_TIMEOUT_MS)).await;
                while !changed["changes"].as_array().unwrap().iter().any(|change| change["thread_id"] == *thread && change["history_revision"].is_u64()) {
                    assert_eq!(changed["status"], "changed", "{changed}");
                    let cursor = changed["change_cursor"].as_str().unwrap().to_owned();
                    changed = invoke(observe(Some(cursor), crate::protocol::DEFAULT_WAIT_TIMEOUT_MS)).await;
                }
                expected.push(format!("fixture-step-{cycle}"));
                assert_eq!(step_ids().await, expected);
                socket.get_mut().write_all(b"x").await.unwrap();
            }
            let completed = step_ids().await;
            assert_eq!(completed, (0..4).map(|cycle| format!("fixture-step-{cycle}")).collect::<Vec<_>>());
            held.get_mut("stop after tools").unwrap().get_mut().write_all(b"x").await.unwrap();
            invoke(Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone()))).await;
            assert_eq!(wait_run(run).await, "satisfied");
            assert_eq!(turn(turn_id).await["state"], "stopped");
            assert_eq!(step_ids().await, completed);
            let observation = invoke(Command::ConversationObserve(crate::protocol::ConversationObserveArgs {
                display: None, thread_id: thread.clone(), ordinal: Some(0), node_id: None,
                expect_node_id: None, before: 0, after: 40, observe_node_ids: Vec::new(), painted: None,
            })).await;
            let observation: shellboy_protocol::history_reply::ConversationObservation = serde_json::from_value(observation).unwrap();
            let links = observation.window.observation.unwrap().tools.calls;
            let first = links.iter().find(|call| call.call_id == "fixture-step-0" && call.result_node_id.as_ref() == Some(&call.node_id)).unwrap();
            let call_owner = first.call_node_id.as_deref().unwrap();
            assert!(first.execution_id.is_none());
            assert!(links.iter().any(|call| call.call_id == "fixture-step-0" && call.node_id == call_owner));
            let mut archive = None;
            let export = async |thread: &str, bytes: &std::sync::Mutex<Vec<u8>>| {
                shellboy_protocol::thread_export::stream(thread.into(), crate::control::state::now, crate::protocol::PROTOCOL_VERSION,
                    |command| async { Ok::<_, std::convert::Infallible>(invoke(command).await) },
                    |line: Vec<u8>| { bytes.lock().unwrap().extend(line); std::future::ready(Ok::<_, std::convert::Infallible>(())) },
                ).await.unwrap();
            };
            for subject in ["crash", "finish B", "stop after tools"] {
                let committed = subject != "crash";
                let (_, _, subject_thread) = &turns[subject];
                let reloaded = invoke(Command::AttachmentReload(crate::protocol::AttachmentReloadArgs { thread_id: subject_thread.clone() })).await;
                assert_eq!(reloaded["attachments"][0]["first_inclusion"], !committed, "{subject}: {reloaded}");
                let bytes = std::sync::Mutex::new(Vec::new());
                export(subject_thread, &bytes).await;
                let document = String::from_utf8(bytes.into_inner().unwrap()).unwrap();
                let attachment = &reloaded["attachments"][0];
                let attachment_id = format!("id={}", attachment["attachment_id"].as_str().unwrap());
                let source = format!("source={}", attachment["source_node_id"].as_str().unwrap());
                let notices = document.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).filter(|record| {
                    if record["type"] != "node" || record["node"]["provenance"]["kind"] != "event" { return false; }
                    let Some(payload) = record["node"]["payload_json"].as_str() else { return false; };
                    let payload: Value = serde_json::from_str(payload).unwrap();
                    payload["role"] == "developer" && payload["content"].as_array().is_some_and(|parts| parts.iter().any(|part| {
                        part["type"] == "input_text" && part["text"].as_str().is_some_and(|text| {
                            let mut fields = text.split_whitespace();
                            fields.any(|field| field == attachment_id) && fields.any(|field| field == source)
                        })
                    }))
                }).count();
                assert_eq!(notices, usize::from(committed), "{subject}");
                if subject == "stop after tools" {
                    assert!(document.contains("working on stop after tools without a split"));
                    archive = Some(document);
                }
            }
            let document = archive.unwrap();
            let imported = async || invoke(Command::ThreadImport(crate::protocol::ThreadImportArgs { document: document.clone() })).await["thread_id"].as_str().unwrap().to_owned();
            let first_import = imported().await;
            let second_import = imported().await;
            assert_ne!(first_import, second_import);
            assert_ne!(&first_import, thread);
            assert_ne!(&second_import, thread);
            drop(held);
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            let exits = emitted.try_iter()
                .filter(|entry| entry["event"] == "agent_handler_exited" && entry["agent_handler_exit"]["exit_code"] == 17)
                .count();
            assert_eq!(exits, 1);
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[test]
    fn idle_pull_child() {
        if std::env::var_os("SHELLBOY_AGENT_HANDLER_TOKEN").is_some() {
            loop {
                std::thread::park();
            }
        }
    }

    #[tokio::test]
    async fn native_pull_keeps_competing_work_and_reuses_handler_across_epoch_roll() {
        use shellboy_protocol::agent::{FinishArgs, Outcome};
        crate::test_watchdog::watchdog("native delegated Turn retirement", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();

            let invoke = async |command, operation| {
                let reply = crate::ipc::call(&data, command, operation, None).await.unwrap();
                (reply.result.unwrap_or_else(|| panic!("{:?}", reply.error)), reply.operation_id)
            };
            let create = async || invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            }), None).await.0["thread_id"].as_str().unwrap().to_owned();
            let quiet_thread = create().await;
            let competing_thread = create().await;
            let send = async |thread: &str, text: &str| invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.into()), text: text.into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            }), None).await.0["run_id"].as_str().unwrap().to_owned();
            let wait_run = async |run_id| {
                let (result, _) = invoke(Command::Wait(crate::protocol::WaitArgs {
                    conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id }],
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None,
                }), None).await;
                assert_eq!(result["status"], "satisfied");
            };

            let events = |thread: &str, cursor: Option<&Value>| Command::EventsWait(crate::protocol::EventsWaitArgs { execution_thread_id: None,
                change_cursor: cursor.map(|value| value.as_str().unwrap().into()), thread_ids: vec![thread.into()],
                include_text: true, include_reasoning_activity: false, include_output: false, include_calls: false,
                    history_thread_ids: Vec::new(), outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                timeout_ms: 0,
            });
            let observe = |thread: &str, ordinal| Command::ConversationObserve(crate::protocol::ConversationObserveArgs {
                display: None,
                thread_id: thread.into(), ordinal, node_id: None, expect_node_id: None,
                before: 8, after: 0, observe_node_ids: Vec::new(), painted: None,
            });
            let window = |ordinal, include_placement, outstanding_operation_ids| Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                thread_id: quiet_thread.clone(), ordinal, node_id: None, expect_node_id: None,
                before: if ordinal == Some(0) { 0 } else { 99 }, after: 0, include_placement, outstanding_operation_ids, terminal_reply_id: None, include_observation: true,
                observe_node_ids: Vec::new(), items: true, excerpt_chars: 0,
            });
            // Each Thread's Turns go to that Thread's own handler child.
            let subscribe = |thread: &str| control.waits.keyed.subscribe([wake(&Slot::turn("fixture", thread))]);
            let key_of = async |slot: Slot| HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let publication = subscribe(&quiet_thread);
            let quiet_run = send(&quiet_thread, "quiet turn").await;
            publication.notify.notified().await;
            let handler = key_of(Slot::turn("fixture", &quiet_thread)).await;
            let pull = |handler: &HandlerKey, attempt_id| Command::AgentTurnWait(WaitArgs { input: false, handler: handler.clone(), attempt_id });
            let (quiet, quiet_pull) = invoke(pull(&handler, None), None).await;
            assert_eq!(quiet["run_id"], quiet_run);
            let quiet_attempt = quiet["attempt_id"].as_str().unwrap().to_owned();
            // Cut delivery at the owner response boundary. The handler gets neither
            // the qualified launch ID nor the origin, so it cannot spawn or report exit.
            {
                let lost_issue = Command::AgentProcessIssue(ProcessIssueArgs {
                    handler: handler.clone(), attempt_id: quiet_attempt.clone(), launch_id: owner.operation_epoch.mint(),
                });
                let (lost, _) = control.evaluate(crate::protocol::Request::new(owner.operation_epoch.mint(), lost_issue), CancellationToken::new()).await;
                assert!(lost.ok, "{:?}", lost.error);
            }
            let (quiet_cut, _) = invoke(events(&quiet_thread, None), None).await;
            let retired_key = quiet_cut["live_text"][0]["reply_id"].as_str().unwrap();
            assert_eq!(quiet_cut["live_text"][0]["attempt_id"], quiet_attempt);
            let publication = subscribe(&competing_thread);
            let competing_run = send(&competing_thread, "already queued").await;
            publication.notify.notified().await;
            let competing = key_of(Slot::turn("fixture", &competing_thread)).await;
            assert_ne!(competing.token, handler.token);
            let interrupted = invoke(Command::TurnInterrupt(crate::protocol::TurnTarget {
                turn_id: quiet["turn_id"].as_str().unwrap().into(),
            }), None).await.0;
            assert_eq!(interrupted["requested"], true);
            let (ended, _) = invoke(events(&quiet_thread, Some(&quiet_cut["change_cursor"])), None).await;
            assert!(ended["attempt_ends"].as_array().unwrap().iter().any(|row| {
                row["reply_id"] == retired_key && row["outcome"] == "not_adopted"
            }));
            let (after_abort, _) = invoke(observe(&quiet_thread, None), None).await;
            assert!(after_abort.get("live").is_none());
            assert!(after_abort["window"]["items"].as_array().unwrap().iter().all(|row| row["node_id"] != retired_key));
            let cancelled = json!({"kind":"cancelled","attempt_id":quiet_attempt});
            assert_eq!(invoke(pull(&handler, Some(quiet_attempt)), None).await.0, cancelled);
            assert_eq!(invoke(pull(&handler, None), Some(quiet_pull.clone())).await.0, cancelled);
            let finish = |handler: &HandlerKey, grant: &Value, outcome| Command::AgentTurnFinish(FinishArgs { background_pending: false,
                reported_selection: None, context: None,
                failure_reason: None,
                handler: handler.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                outcome,
                usage: (outcome == Outcome::Cancelled).then_some(shellboy_protocol::agent::AttemptUsage {
                    input_tokens: Some(4), output_tokens: Some(0), ..Default::default()
                }),
            });
            let (first, operation) = invoke(finish(&handler, &quiet, Outcome::Cancelled), None).await;
            assert_eq!(first, cancelled);
            let (attempt, _) = invoke(Command::UsageGet(crate::protocol::UsageGetArgs {
                attempt_id: Some(quiet["attempt_id"].as_str().unwrap().into()), ..Default::default()
            }), None).await;
            assert_eq!(attempt["state"], "cancelled");
            assert_eq!(attempt["usage"]["input_tokens"], 4);
            assert_eq!(attempt["usage"]["output_tokens"], 0);
            assert!(attempt["usage"].get("total_tokens").is_none());
            wait_run(quiet_run).await;
            assert_eq!(invoke(finish(&handler, &quiet, Outcome::Cancelled), Some(operation)).await.0, cancelled);
            let (grant, _) = invoke(pull(&competing, None), None).await;
            assert_eq!(grant["kind"], "turn");
            assert_eq!(grant["thread_id"], competing_thread);
            assert_eq!(grant["run_id"], competing_run);
            let endpoint = crate::ipc::ReadEndpoint::select(&data).await.unwrap();
            let relay = async |command, id: String| {
                let bytes = serde_json::to_vec(&crate::protocol::Request::new(id, command)).unwrap();
                crate::ipc::relay_line(Ok(&endpoint), &bytes).await
            };
            let independent_run = send(&quiet_thread, "independent across epoch roll").await;
            let (independent, _) = invoke(pull(&handler, None), None).await;
            assert_eq!(independent["run_id"], independent_run);
            let old_epoch = owner.operation_epoch.current();
            let stale_pull = owner.operation_epoch.mint();
            let nonce = uuid::Uuid::new_v4().to_string();
            let mut issue = ProcessIssueArgs { handler: competing.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), launch_id: format!("{old_epoch}:{nonce}") };
            owner.operation_epoch.roll();
            let stale = relay(pull(&handler, None), stale_pull.clone()).await;
            assert_eq!(stale.operation_id, stale_pull);
            let error = stale.error.unwrap();
            assert_eq!(error.code, ErrorCode::OperationExpired);
            assert_eq!(error.details.unwrap()["reason"], "operation_epoch_stale");
            let stale = relay(Command::AgentProcessIssue(issue.clone()), "stale-launch".into()).await;
            let error = stale.error.unwrap();
            assert_eq!(error.code, ErrorCode::OperationExpired);
            assert_eq!(error.details.unwrap()["reason"], "operation_epoch_stale");
            issue.launch_id = nonce.clone();
            let response = relay(Command::AgentProcessIssue(issue.clone()), "fresh-launch".into()).await;
            assert!(response.ok, "{:?}", response.error);
            let value = response.result.unwrap();
            assert_eq!(value["launch_id"], format!("{}:{nonce}", owner.operation_epoch.current()));
            issue.launch_id = value["launch_id"].as_str().unwrap().into();
            let origin: Origin = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(origin.thread_id, competing_thread);
            assert_eq!(origin.run_id, competing_run);
            assert_eq!(origin.turn_id, grant["turn_id"]);
            assert_ne!(origin.execution_id, issue.launch_id);
            assert_eq!(relay(Command::AgentProcessIssue(issue.clone()), response.operation_id).await.result.unwrap(), value);
            let (reserved, _) = invoke(events(&quiet_thread, None), None).await;
            let key = reserved["live_text"][0]["reply_id"].as_str().unwrap();
            assert_ne!(key, retired_key);
            let position = reserved["live_text"][0]["position"]["ordinal"].as_u64().unwrap();
            let (queued, queued_operation) = invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(quiet_thread.clone()), text: "queued until completion".into(),
                deliver: crate::protocol::Deliver::Complete, sender_label: None, max_model_requests: None, resume_recovery: false,
            }), None).await;
            let (held, _) = invoke(observe(&quiet_thread, None), None).await;
            assert!(held["window"]["items"].as_array().unwrap().iter().all(|row| row["node_id"] != queued["message_id"]));
            let (opted_out, _) = invoke(window(None, false, vec![]), None).await;
            assert!(opted_out.get("placement").is_none());
            let queued_id = queued_operation.clone();
            let (outstanding, _) = invoke(window(Some(0), true, vec![queued_id.clone()]), None).await;
            assert_eq!(outstanding["placement"]["outstanding_inputs"], serde_json::json!([{"client_operation_id": queued_id, "position": null}]));
            let over_limit = vec![queued_id.clone(); shellboy_protocol::history_reply::OWN_SEND_CAPACITY + 1];
            let refusal = crate::ipc::call(&data, window(Some(0), true, over_limit), None, None).await.unwrap_err();
            assert_eq!(refusal.code, crate::protocol::ErrorCode::InputLimit);
            let (cut, _) = invoke(window(None, true, vec![]), None).await;
            assert_eq!(cut["placement"]["live"]["reply_id"], key);
            assert_eq!(cut["placement"]["live"]["position"]["revision"], cut["revision"]);
            assert_eq!(cut["placement"]["live"]["position"]["ordinal"], position);
            assert!(cut["items"].as_array().unwrap().iter().any(|row| {
                row["items"].as_array().is_some_and(|items| items.iter().any(|item| item["kind"] == "text" && item["text"] == "independent across epoch roll"))
            }));
            let append = Command::AgentTurnAppend(shellboy_protocol::agent::AppendArgs {
                handler: handler.clone(), attempt_id: independent["attempt_id"].as_str().unwrap().into(),
                update: shellboy_protocol::agent::Update::Text { delta: "still working".into() },
            });
            assert_eq!(relay(append, "independent-append".into()).await.result.unwrap()["kind"], "accepted");
            let (stream, _) = invoke(events(&quiet_thread, Some(&reserved["change_cursor"])), None).await;
            let live = &stream["live_text"][0];
            assert_eq!(live["reply_id"], key);
            assert_eq!(live["position"]["ordinal"], position);
            assert_eq!(live["deltas"][0]["text"], "still working");
            assert_eq!(relay(finish(&handler, &independent, Outcome::Completed), "independent-finish".into()).await.result.unwrap()["kind"], "reported");
            let (ended, _) = invoke(events(&quiet_thread, Some(&stream["change_cursor"])), None).await;
            assert!(ended["attempt_ends"].as_array().unwrap().iter().any(|row| {
                row["reply_id"] == key && row["outcome"] == "adopted"
            }));
            let (saved, _) = invoke(observe(&quiet_thread, Some(position)), None).await;
            assert!(saved["window"]["items"].as_array().unwrap().iter().any(|row| {
                row["node_id"] == key && row["selection"]["ordinal"] == position
            }));
            let Command::HistoryWindow(mut saved_args) = window(Some(0), true, vec![]) else { unreachable!() };
            saved_args.terminal_reply_id = Some(key.into());
            let (detached_saved, _) = invoke(Command::HistoryWindow(saved_args), None).await;
            assert_eq!(detached_saved["placement"]["terminal"], serde_json::json!({
                "reply_id": key, "state": "saved", "position": {"revision": detached_saved["revision"], "ordinal": position},
            }));
            assert!(detached_saved["items"].as_array().unwrap().iter().all(|row| row["node_id"] != key));
            let (saved_cut, _) = invoke(window(Some(position), true, vec![]), None).await;
            assert!(saved_cut["placement"].get("live").is_none());
            assert!(saved_cut["items"].as_array().unwrap().iter().any(|row| {
                row["node_id"] == key && row["selection"]["ordinal"] == position
                    && row["items"].as_array().is_some_and(|items| items.iter().any(|item| item["kind"] == "text" && item["text"] == "still working"))
            }));
            let (applied, _) = invoke(pull(&handler, None), None).await;
            assert_eq!(applied["thread_id"], quiet_thread);
            let (placed_cut, _) = invoke(window(None, true, vec![]), None).await;
            let (detached, _) = invoke(window(Some(0), true, vec![queued_id.clone()]), None).await;
            assert_eq!(detached["items"].as_array().unwrap().len(), 1);
            assert_ne!(detached["items"][0]["node_id"], queued["message_id"]);
            let exact = &detached["placement"]["outstanding_inputs"][0];
            assert_eq!(exact["client_operation_id"], queued_id);
            assert_eq!(exact["position"]["node_id"], queued["message_id"]);
            let row = placed_cut["items"].as_array().unwrap().iter().find(|row| row["node_id"] == queued["message_id"]).unwrap();
            assert_eq!(exact["position"]["ordinal"], row["selection"]["ordinal"]);
            assert_eq!(row["provenance"]["client_operation_id"], queued_operation);
            assert!(exact["position"]["ordinal"].as_u64().is_some_and(|ordinal| ordinal > position));
            assert_eq!(invoke(finish(&handler, &applied, Outcome::Completed), None).await.0["kind"], "reported");
            wait_run(applied["run_id"].as_str().unwrap().into()).await;
            assert_eq!(invoke(finish(&competing, &grant, Outcome::Completed), None).await.0["kind"], "reported");
            wait_run(competing_run).await;
            assert_eq!(invoke(pull(&handler, None), Some(quiet_pull.clone())).await.0, cancelled);
            let ask = async |text: &str| {
                let (asked, _) = invoke(Command::MessageAsk(crate::protocol::MessageAskArgs {
                    human: true, sender_label: None, thread_id: Some(competing_thread.clone()),
                    to: None, deliver: crate::protocol::Deliver::Next, answer_schema: None, text: text.into(),
                }), None).await;
                let (grant, _) = invoke(pull(&competing, None), None).await;
                assert_eq!(grant["run_id"], asked["run_id"]);
                assert_eq!(invoke(finish(&competing, &grant, Outcome::Completed), None).await.0["kind"], "reported");
                let (reminder, _) = invoke(pull(&competing, None), None).await;
                assert_eq!(reminder["run_id"], asked["run_id"]);
                (asked["message_id"].as_str().unwrap().to_owned(), reminder)
            };
            let reply = |message_id: String| Command::MessageReply(crate::protocol::MessageReplyArgs::Text {
                message_id, text: "reply from the attempt".into(), sender_label: None,
            });
            let duty = |message_id: String| Command::MessageGet(crate::protocol::MessageTarget {
                message_id, source_thread_id: None,
            });
            let (message, reminder) = ask("reply with the live process").await;
            assert_eq!(invoke(duty(message.clone()), None).await.0["reply"]["state"], "pending");
            owner.operation_epoch.roll();
            // The predecessor's Thread can issue again before its old launch is reported exited.
            let live_issue = ProcessIssueArgs {
                handler: competing.clone(), attempt_id: reminder["attempt_id"].as_str().unwrap().into(), launch_id: owner.operation_epoch.mint(),
            };
            let (live, _) = invoke(Command::AgentProcessIssue(live_issue.clone()), None).await;
            let live: Origin = serde_json::from_value(live).unwrap();
            assert_eq!(live.thread_id, competing_thread);
            let stopped_run = send(&quiet_thread, "stop with counters").await;
            let (stopped, _) = invoke(pull(&handler, None), None).await;
            assert_eq!(stopped["run_id"], stopped_run);
            let cancelled_issue = ProcessIssueArgs { handler: handler.clone(), attempt_id: stopped["attempt_id"].as_str().unwrap().into(), launch_id: owner.operation_epoch.mint() };
            let (stopped_origin, _) = invoke(Command::AgentProcessIssue(cancelled_issue.clone()), None).await;
            let stopped_origin: Origin = serde_json::from_value(stopped_origin).unwrap();
            assert_eq!(stopped_origin.thread_id, quiet_thread);
            assert_eq!(stopped_origin.run_id, stopped_run);
            let stale = crate::ipc::call(&data, Command::AgentProcessIssue(issue.clone()), None, None).await.unwrap();
            assert_eq!(stale.error.unwrap().code, ErrorCode::OperationConflict);
            let exit = Command::AgentProcessRetire(ProcessRetireArgs { handler: competing.clone(), launch_id: issue.launch_id.clone() });
            let exited = relay(exit.clone(), "settled-launch-exit".into()).await;
            assert!(exited.ok, "{:?}", exited.error);
            assert_eq!(exited.result.unwrap()["kind"], "retired");
            // The exited process's origin is revoked with it (#720).
            let refused = crate::ipc::call(&data, reply(message.clone()), None, Some(origin)).await.unwrap();
            assert_eq!(refused.error.unwrap().details.unwrap()["reason"], "revoked");
            let not_a_launch = Command::AgentProcessRetire(ProcessRetireArgs { handler: handler.clone(), launch_id: quiet_pull });
            let refused = relay(not_a_launch, "pull-is-not-launch".into()).await;
            assert_eq!(refused.error.unwrap().code, ErrorCode::OperationConflict);
            let response = crate::ipc::call(&data, reply(message.clone()), None, Some(live.clone())).await.unwrap();
            assert!(response.ok, "{:?}", response.error);
            let receipt = invoke(Command::OperationGet(crate::protocol::OperationTarget { operation_id: response.operation_id }), None).await.0;
            assert_eq!(receipt["outcome"]["result"], response.result.unwrap());
            assert_eq!(invoke(duty(message.clone()), None).await.0["reply"]["state"], "replied");
            let retire = Command::AgentProcessRetire(ProcessRetireArgs { handler: competing.clone(), launch_id: live_issue.launch_id.clone() });
            let endpoint = crate::ipc::ReadEndpoint::select(&data).await.unwrap();
            let bytes = serde_json::to_vec(&crate::protocol::Request::new("retire-launch", retire.clone())).unwrap();
            let retired = crate::ipc::relay_line(Ok(&endpoint), &bytes).await;
            let op = retired.operation_id;
            let mut retired = retired.result.unwrap();
            assert_eq!(retired.as_object_mut().unwrap().remove("launch_id").unwrap(), live_issue.launch_id);
            assert_eq!(retired["kind"], "retired");
            assert_eq!(invoke(retire, Some(op)).await.0, retired);
            let refused = crate::ipc::call(&data, reply(message), None, Some(live)).await.unwrap();
            assert_eq!(refused.error.unwrap().code, ErrorCode::InvalidArgument);
            assert_eq!(invoke(finish(&competing, &reminder, Outcome::Completed), None).await.0["kind"], "reported");
            wait_run(reminder["run_id"].as_str().unwrap().into()).await;
            let interrupted = invoke(Command::TurnInterrupt(crate::protocol::TurnTarget {
                turn_id: stopped["turn_id"].as_str().unwrap().into(),
            }), None).await.0;
            assert_eq!(interrupted["requested"], true);
            // Exercise the committed stop cut before cancel_run can signal the driver.
            let run = stopped_run.clone();
            owner.db.call(move |db| {
                let tx = db.transaction()?;
                super::super::state::admit_run_stop_tx(&tx, &run, super::super::state::RunStopAdmission::Explicit { at: &super::super::state::now() }, &mut Default::default())?;
                tx.commit()?;
                Ok(())
            }).await.unwrap();
            let stop = control.live.test_drivers().lock().await[&quiet_thread].stop.clone();
            assert!(!stop.is_cancelled());
            let id = stopped["attempt_id"].as_str().unwrap().to_owned();
            let (cancelled, _) = invoke(pull(&handler, Some(id.clone())), None).await;
            assert_eq!(cancelled["kind"], "cancelled");
            // A cancelled claim gives the origin no Turn to act in (#720).
            let tag = Command::ThreadTag(crate::protocol::ThreadTagArgs { thread_ids: Vec::new(), add: vec!["stopped".into()], remove: Vec::new() });
            let refused = crate::ipc::call(&data, tag, None, Some(stopped_origin)).await.unwrap();
            assert_eq!(refused.error.unwrap().details.unwrap()["reason"], "between_turns");
            let stale = crate::ipc::call(&data, Command::AgentProcessIssue(cancelled_issue), None, None).await.unwrap();
            assert_eq!(stale.error.unwrap().code, ErrorCode::OperationConflict);
            let finish_stopped = finish(&handler, &stopped, Outcome::Cancelled);
            let (first, finish_id) = invoke(finish_stopped.clone(), None).await;
            assert_eq!(first, cancelled);
            let usage = || Command::UsageGet(crate::protocol::UsageGetArgs {
                attempt_id: Some(id.clone().into()), ..Default::default()
            });
            let (attempt, _) = invoke(usage(), None).await;
            assert_eq!(attempt["state"], "cancelled");
            assert_eq!(attempt["usage"]["input_tokens"], 4);
            assert_eq!(attempt["usage"]["output_tokens"], 0);
            wait_run(stopped_run).await;
            assert_eq!(invoke(finish_stopped, Some(finish_id)).await.0, first);
            assert_eq!(invoke(usage(), None).await.0, attempt);

            let operation = control.store.operation_epoch.mint();
            let (reserved, at_reservation) = tokio::sync::oneshot::channel();
            let (release, resume) = tokio::sync::oneshot::channel();
            let (repeated, at_repeat) = tokio::sync::oneshot::channel();
            *control.agent_handlers.pull_cut.lock().await = Some(PullCut {
                operation: operation.clone(), reserved: Some(reserved), resume: Some(resume), repeated: Some(repeated),
            });
            let requester = control.store.operation_epoch.mint();
            // A connection check runs on the connection's check slot, not a Thread's handler.
            let publication = control.waits.keyed.subscribe([wake(&Slot::check("fixture"))]);
            let probe = crate::ipc::call(&data, Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                connection: Some("fixture".into()), try_reply: true, ..Default::default()
            }), Some(requester.clone()), None);
            let pull_at_deadline = async {
                publication.notify.notified().await;
                let checker = key_of(Slot::check("fixture")).await;
                assert!(checker.token != handler.token && checker.token != competing.token);
                let publication = subscribe(&competing_thread);
                let successor = send(&competing_thread, "report failure with counters").await;
                publication.notify.notified().await;
                let original = invoke(pull(&checker, None), Some(operation.clone()));
                let repeat_during_admission = async {
                    let deadline = at_reservation.await.unwrap();
                    let exact = invoke(pull(&checker, None), Some(operation));
                    let resume = async {
                        at_repeat.await.unwrap();
                        release.send(deadline).unwrap();
                    };
                    tokio::join!(exact, resume).0
                };
                let ((timeout, _), (exact, _)) = tokio::join!(original, repeat_during_admission);
                assert_eq!(timeout["kind"], "timeout");
                assert_eq!(exact, timeout);
                successor
            };
            let (probe, failed_run) = tokio::join!(probe, pull_at_deadline);
            assert_eq!(probe.unwrap().result.unwrap()["disposition"], "unavailable");
            let (failed, _) = invoke(pull(&competing, None), None).await;
            assert_eq!(failed["run_id"], failed_run);
            let attempt_id = failed["attempt_id"].as_str().unwrap().to_owned();
            let (preview, _) = invoke(Command::AgentTurnAppend(shellboy_protocol::agent::AppendArgs {
                handler: competing.clone(), attempt_id: attempt_id.clone(),
                update: shellboy_protocol::agent::Update::Text { delta: "not an adopted answer".into() },
            }), None).await;
            assert_eq!(preview["kind"], "accepted");
            let failure = Command::AgentTurnFinish(FinishArgs { background_pending: false,
                reported_selection: None, context: None,
                failure_reason: Some(shellboy_protocol::agent::AgentFailureReason::NotSignedIn),
                handler: competing.clone(), attempt_id: attempt_id.clone(), outcome: Outcome::Failed,
                usage: Some(shellboy_protocol::agent::AttemptUsage {
                    input_tokens: Some(7), output_tokens: Some(0), ..Default::default()
                }),
            });
            let events = |thread: &str, change_cursor| Command::EventsWait(crate::protocol::EventsWaitArgs {
                change_cursor, thread_ids: vec![thread.into()],
                timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                include_text: true, include_reasoning_activity: false, include_output: false, include_calls: false,
                    history_thread_ids: Vec::new(), outputs_thread_ids: Vec::new(),
                    execution_thread_id: None,
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
            });
            let (baseline, _) = invoke(events(&competing_thread, None), None).await;
            let mut unsupported = serde_json::to_value(crate::protocol::Request::new(
                owner.operation_epoch.mint(), failure.clone(),
            )).unwrap();
            unsupported["args"]["failure_reason"] = json!("unrecognized");
            let unsupported = serde_json::to_vec(&unsupported).unwrap();
            let response = crate::ipc::relay_line(Ok(&endpoint), &unsupported).await;
            assert_eq!(response.error.unwrap().code, ErrorCode::InvalidArgument);
            let (reported, operation) = invoke(failure.clone(), None).await;
            assert_eq!(reported["kind"], "reported");
            assert_eq!(invoke(failure.clone(), Some(operation.clone())).await.0, reported);
            let mut changed = failure;
            if let Command::AgentTurnFinish(args) = &mut changed {
                args.failure_reason = Some(shellboy_protocol::agent::AgentFailureReason::Refused);
            }
            let conflict = crate::ipc::call(&data, changed, Some(operation), None).await.unwrap().error.unwrap();
            assert_eq!(conflict.code, ErrorCode::OperationConflict);
            let (page, _) = invoke(events(&competing_thread, Some(baseline["change_cursor"].as_str().unwrap().into())), None).await;
            assert!(page["attempt_ends"].as_array().unwrap().iter().any(|event| {
                event["attempt_id"] == attempt_id && event["agent_failure_reason"] == "not_signed_in"
            }));
            let cli = <crate::cli::Cli as clap::Parser>::try_parse_from([
                "shellboy", "run", "get", "--run", &failed_run,
            ]).unwrap();
            let run_get = cli.into_command(root.path()).await.unwrap().unwrap();
            let (run, _) = invoke(run_get, None).await;
            let (detail, _) = invoke(Command::TurnGet(crate::protocol::TurnTarget {
                turn_id: failed["turn_id"].as_str().unwrap().into()
            }), None).await;
            assert_eq!(detail["state"], "recovery_wait");
            assert!(detail["end_message_node_id"].is_null());
            for value in [run, detail] {
                let reason = &value["context"]["recovery_reason"];
                assert_eq!(reason["details"]["agent_failure_reason"], "not_signed_in");
                assert!(reason["message"].as_str().is_some_and(|message| !message.trim().is_empty()));
            }
            let (attempt, _) = invoke(Command::UsageGet(crate::protocol::UsageGetArgs {
                attempt_id: Some(attempt_id.into()), ..Default::default()
            }), None).await;
            assert_eq!(attempt["state"], "incomplete");
            assert_eq!(attempt["usage"]["input_tokens"], 7);
            assert_eq!(attempt["usage"]["output_tokens"], 0);
            assert!(attempt["usage"].get("total_tokens").is_none());

            let unclassified_thread = create().await;
            let (baseline, _) = invoke(events(&unclassified_thread, None), None).await;
            let publication = subscribe(&unclassified_thread);
            let unclassified_run = send(&unclassified_thread, "report an unclassified failure").await;
            publication.notify.notified().await;
            let unclassified_handler = key_of(Slot::turn("fixture", &unclassified_thread)).await;
            let (unclassified, _) = invoke(pull(&unclassified_handler, None), None).await;
            assert_eq!(unclassified["run_id"], unclassified_run);
            assert_eq!(invoke(finish(&unclassified_handler, &unclassified, Outcome::Failed), None).await.0["kind"], "reported");
            let (page, _) = invoke(events(&unclassified_thread, Some(baseline["change_cursor"].as_str().unwrap().into())), None).await;
            let ends = page["attempt_ends"].as_array().unwrap();
            let end = ends.iter().find(|event| event["attempt_id"] == unclassified["attempt_id"]).unwrap();
            assert_eq!(end["outcome"], "not_adopted");
            assert!(end.get("agent_failure_reason").is_none());
            let (detail, _) = invoke(Command::TurnGet(crate::protocol::TurnTarget {
                turn_id: unclassified["turn_id"].as_str().unwrap().into(),
            }), None).await;
            assert_eq!(detail["state"], "recovery_wait");
            let reason = &detail["context"]["recovery_reason"];
            assert!(reason["details"].get("agent_failure_reason").is_none());
            assert!(reason["message"].as_str().is_some_and(|message| !message.trim().is_empty()));
            let generic_message = reason["message"].as_str().unwrap().to_owned();

            // #726: each typed reason reaches the attempt end, Turn recovery and
            // `thread get` as that same typed value, each with its own message.
            use shellboy_protocol::agent::{AgentFailureReason, AgentStartCause, AgentStartStep, AgentStopReason};
            let mut messages = std::collections::BTreeSet::new();
            // #737: a reset ahead of Core's clock arms the saved fact; none arms nothing.
            let reset = chrono::Utc::now().timestamp() + 3600;
            for (typed, wire) in [
                (AgentFailureReason::StartFailed { step: AgentStartStep::LoadSession, cause: AgentStartCause::AgentError { code: -32000 } }, json!({"start_failed":{"step":"load_session","cause":{"agent_error":{"code":-32000}}}})),
                (AgentFailureReason::InputUnsupported, json!("input_unsupported")),
                (AgentFailureReason::AgentStopped { stop_reason: AgentStopReason::MaxTokens }, json!({"agent_stopped":{"stop_reason":"max_tokens"}})),
                (AgentFailureReason::AgentStopped { stop_reason: AgentStopReason::MaxTurnRequests }, json!({"agent_stopped":{"stop_reason":"max_turn_requests"}})),
                (AgentFailureReason::AgentStopped { stop_reason: AgentStopReason::Refusal }, json!({"agent_stopped":{"stop_reason":"refusal"}})),
                (AgentFailureReason::AgentError { code: -32603 }, json!({"agent_error":{"code":-32603}})),
                (AgentFailureReason::UsageLimit { resets_at: Some(reset) }, json!({"usage_limit":{"resets_at":reset}})),
                (AgentFailureReason::UsageLimit { resets_at: None }, json!({"usage_limit":{}})),
            ] {
                let thread = create().await;
                let (baseline, _) = invoke(events(&thread, None), None).await;
                let publication = subscribe(&thread);
                let run = send(&thread, "report a typed failure").await;
                publication.notify.notified().await;
                let handler = key_of(Slot::turn("fixture", &thread)).await;
                let (grant, _) = invoke(pull(&handler, None), None).await;
                assert_eq!(grant["run_id"], run);
                let mut typed_finish = finish(&handler, &grant, Outcome::Failed);
                if let Command::AgentTurnFinish(args) = &mut typed_finish {
                    args.failure_reason = Some(typed);
                }
                assert_eq!(invoke(typed_finish, None).await.0["kind"], "reported");
                let (page, _) = invoke(events(&thread, Some(baseline["change_cursor"].as_str().unwrap().into())), None).await;
                assert!(page["attempt_ends"].as_array().unwrap().iter().any(|event| {
                    event["attempt_id"] == grant["attempt_id"] && event["agent_failure_reason"] == wire
                }));
                let (detail, _) = invoke(Command::TurnGet(crate::protocol::TurnTarget {
                    turn_id: grant["turn_id"].as_str().unwrap().into(),
                }), None).await;
                assert_eq!(detail["state"], "recovery_wait");
                let reason = &detail["context"]["recovery_reason"];
                assert_eq!(reason["details"]["agent_failure_reason"], wire);
                match wire["usage_limit"]["resets_at"].as_i64() {
                    Some(at) => {
                        assert_eq!(reason["details"]["usage_limit"]["kind"], "usage_limit_reached");
                        assert_eq!(reason["details"]["usage_limit"]["resets_at"], at);
                        assert!(reason["hint"].as_str().is_some_and(|hint| hint.contains("retries once")));
                    }
                    None => assert!(reason["details"].get("usage_limit").is_none()),
                }
                let (thread_read, _) = invoke(Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    include_execution: false, thread_id: Some(thread.clone()), display: false,
                }), None).await;
                let saved: Value = serde_json::from_str(thread_read["recovery_reason"].as_str().unwrap()).unwrap();
                assert_eq!(saved["details"]["agent_failure_reason"], wire);
                assert_eq!(saved["message"], reason["message"]);
                assert!(messages.insert(reason["message"].as_str().unwrap().to_owned()));
            }
            // #739: a refused selection carries what the live session offered. The Turn
            // keeps all of it; events and the execution image carry the reason without
            // the list, so even 128 options of the largest size leave both readable.
            let options: Vec<_> = (0..128).map(|n| shellboy_protocol::agent::AgentOption {
                value: format!("{n:03}-{}", "v".repeat(252)),
                name: (n > 0).then(|| "N".repeat(256)),
            }).collect();
            let thread = create().await;
            let (baseline, _) = invoke(events(&thread, None), None).await;
            let publication = subscribe(&thread);
            let run = send(&thread, "report a refused selection").await;
            publication.notify.notified().await;
            let handler = key_of(Slot::turn("fixture", &thread)).await;
            let (grant, _) = invoke(pull(&handler, None), None).await;
            assert_eq!(grant["run_id"], run);
            let mut refused = finish(&handler, &grant, Outcome::Failed);
            if let Command::AgentTurnFinish(args) = &mut refused {
                args.failure_reason = Some(AgentFailureReason::SelectionRefused {
                    field: shellboy_protocol::agent::SelectionField::Model,
                    accepted: options.clone(),
                });
            }
            assert_eq!(invoke(refused, None).await.0["kind"], "reported");
            let (page, _) = invoke(events(&thread, Some(baseline["change_cursor"].as_str().unwrap().into())), None).await;
            let end = page["attempt_ends"].as_array().unwrap().iter()
                .find(|event| event["attempt_id"] == grant["attempt_id"]).unwrap();
            assert_eq!(end["agent_failure_reason"], json!({"selection_refused":{"field":"model"}}));
            let (detail, _) = invoke(Command::TurnGet(crate::protocol::TurnTarget {
                turn_id: grant["turn_id"].as_str().unwrap().into(),
            }), None).await;
            let reason = &detail["context"]["recovery_reason"];
            let saved = &reason["details"]["agent_failure_reason"]["selection_refused"];
            assert_eq!(saved["field"], "model");
            assert_eq!(saved["accepted"], serde_json::to_value(&options).unwrap());
            let message = reason["message"].as_str().unwrap();
            assert!(message.starts_with("The agent did not accept the selected model. It accepts: 000-"));
            assert!(message.ends_with(" more."));
            let (execution, _) = invoke(Command::ThreadGet(crate::protocol::ThreadGetArgs {
                include_execution: true, thread_id: Some(thread.clone()), display: false,
            }), None).await;
            assert_eq!(execution["execution"]["recovering"], true);
            let image: Value = serde_json::from_str(execution["execution"]["recovery_reason"].as_str().unwrap()).unwrap();
            assert_eq!(image["message"], reason["message"]);
            assert_eq!(image["details"]["agent_failure_reason"], json!({"selection_refused":{"field":"model"}}));
            assert!(!messages.contains(generic_message.as_str()));

            // #745: the agent's occupancy pair goes with the session it was reported for. A
            // Turn whose session was reset or replaced meanwhile writes nothing on the new state.
            use shellboy_protocol::agent::{ContextOccupancy, SessionCapabilities, SessionUpdate, Update};
            let pair = ContextOccupancy { used: 900, size: 1000 };
            let fixture_definition = owner.loaded.config.connections["fixture"].agent.clone().unwrap();
            let replacement = crate::config::AgentSession::bind("fixture", &fixture_definition, "session-b".into()).encode();
            for scenario in ["kept", "reset", "replaced"] {
                let thread = create().await;
                let publication = subscribe(&thread);
                let run = send(&thread, "report an occupancy pair").await;
                publication.notify.notified().await;
                let handler = key_of(Slot::turn("fixture", &thread)).await;
                let (grant, _) = invoke(pull(&handler, None), None).await;
                assert_eq!(grant["run_id"], run);
                let (opened, _) = invoke(Command::AgentTurnAppend(shellboy_protocol::agent::AppendArgs {
                    handler: handler.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                    update: Update::Session {
                        session: SessionUpdate::Fresh { id: "session-a".into() },
                        capabilities: SessionCapabilities { load_session: false, mid_turn_input: false },
                    },
                }), None).await;
                assert_eq!(opened["kind"], "accepted", "{scenario}");
                match scenario {
                    "reset" => {
                        let reset = invoke(Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                            thread_id: Some(thread.clone()), agent_session_reset: true, ..Default::default()
                        })), None).await.0;
                        assert_eq!(reset["thread_id"], thread.as_str());
                    }
                    "replaced" => {
                        let (id, raw) = (thread.clone(), replacement.clone());
                        owner.db.call(move |db| Ok(db.execute("UPDATE thread SET backend_session=?2 WHERE id=?1", rusqlite::params![id, raw])?)).await.unwrap();
                    }
                    _ => {}
                }
                let mut occupied = finish(&handler, &grant, Outcome::Failed);
                if let Command::AgentTurnFinish(args) = &mut occupied {
                    args.context = Some(pair);
                }
                assert_eq!(invoke(occupied, None).await.0["kind"], "reported", "{scenario}");
                let read = invoke(Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false, thread_id: Some(thread.clone()), display: false }), None).await.0;
                let id = thread.clone();
                let raw: Option<String> = owner.db.call(move |db| Ok(db.query_row("SELECT backend_session FROM thread WHERE id=?1", [id], |row| row.get(0))?)).await.unwrap();
                match scenario {
                    "kept" => assert_eq!(read["agent_context"], json!({"used":900,"size":1000})),
                    "reset" => {
                        assert!(read.get("agent_context").is_none());
                        assert_eq!(raw, None, "a reset session stays reset");
                    }
                    _ => {
                        assert!(read.get("agent_context").is_none());
                        assert_eq!(raw.as_deref(), Some(replacement.as_str()), "a replaced session keeps its own envelope");
                    }
                }
            }
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // #713: reported background work keeps the Run live; the agent's own cycle
    // opens a Turn in that Run; Stop, process exit and a "none pending" report end it.
    #[tokio::test]
    async fn agent_wake_refusal_after_switch_preserves_direct_input_for_retry() {
        assert_direct_retry_after_agent_wake_failure(Some(FinishCutAt::Published)).await;
        assert_direct_retry_after_agent_wake_failure(Some(FinishCutAt::AfterInstructions)).await;
    }

    #[tokio::test]
    async fn published_unpulled_wake_exit_preserves_direct_input_for_retry() {
        assert_direct_retry_after_agent_wake_failure(None).await;
    }

    async fn assert_direct_retry_after_agent_wake_failure(phase: Option<FinishCutAt>) {
        use shellboy_protocol::agent::{FinishArgs, Outcome, TurnStartArgs};
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        crate::test_watchdog::watchdog("direct Retry after agent wake failure", async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n[connections.direct]\nbase_url='http://{}/v1'\n", serde_json::to_string(&argv).unwrap(), listener.local_addr().unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = async |command: Command| {
                let reply = if command.name().starts_with("agent.") {
                    let endpoint = crate::ipc::ReadEndpoint::select(&data).await.unwrap();
                    let line = serde_json::to_vec(&crate::protocol::Request::new(uuid::Uuid::new_v4().to_string(), command)).unwrap();
                    crate::ipc::relay_line(Ok(&endpoint), &line).await
                } else {
                    crate::ipc::call(&data, command, None, None).await.unwrap()
                };
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await;
            let thread = created["thread_id"].as_str().unwrap();
            let send = |text: &str| Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.into()), text: text.into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            });
            let slot = Slot::turn("fixture", thread);
            let publication = control.waits.keyed.subscribe([wake(&slot)]);
            invoke(send("start agent background work")).await;
            publication.notify.notified().await;
            let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let initial = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
            let finish = invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: initial["attempt_id"].as_str().unwrap().into(), outcome: Outcome::Completed,
                failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: true,
            })).await;
            assert_eq!(finish["kind"], "reported");
            let publication = control.waits.keyed.subscribe([wake(&slot)]);
            let cut = if let Some(at) = phase {
                let (reached, at_cut) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                *control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: thread.into(), at, reached, resume,
                });
                Some((at_cut, release))
            } else { None };
            let wake_turn = invoke(Command::AgentTurnStart(TurnStartArgs { handler: key })).await;
            assert_eq!(wake_turn["kind"], "started");
            let release = if let Some((at_cut, release)) = cut {
                at_cut.await.unwrap();
                Some(release)
            } else {
                publication.notify.notified().await;
                None
            };
            invoke(Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                thread_id: Some(thread.into()), connection: Some("direct".into()), model: Some("synthetic".into()), ..Default::default()
            }))).await;
            let text = "direct input sent after the settings switch";
            let accepted = invoke(send(text)).await;
            assert_eq!(accepted["delivery_status"], "accepted");
            assert_eq!(accepted["turn_id"], wake_turn["turn_id"]);
            if let Some(release) = release {
                release.send(()).unwrap();
            } else {
                let entries = control.agent_handlers.entries.lock().await;
                let handler = &entries[&slot];
                let lane = handler.turns.iter().find(|lane| wake_turn["turn_id"] == lane.scope[2]).unwrap();
                assert!(lane.pull.is_none());
                handler.handle.stop();
            }
            let run = initial["run_id"].as_str().unwrap();
            assert_eq!(grant_settle_run_end(&data, run).await["status"], "recovery_wait");
            assert!(futures_util::FutureExt::now_or_never(listener.accept()).is_none(), "the refused wake must not reach the model");
            invoke(Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.into()))).await;
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut length = None;
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" { break; }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            stream.read_exact(&mut body).await.unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            let matches = request["input"].as_array().unwrap().iter().filter(|item| item["role"] == "user"
                && item["content"].as_array().unwrap().iter().any(|part| part["text"].as_str().is_some_and(|input| input.contains(text)))).count();
            assert_eq!(matches, 1, "{request}");
            let event = json!({"type":"response.completed","response":{"id":"direct-fixture","status":"completed","output":[]}});
            let response = format!("event: response.completed\ndata: {event}\n\n");
            stream.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes()).await.unwrap();
            assert_eq!(grant_settle_run_end(&data, run).await["status"], "satisfied");
            assert_eq!(invoke(Command::RunGet(crate::protocol::RunTarget { run_id: run.into() })).await["state"], "completed");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    use shellboy_protocol::{
        agent::{BackgroundReportArgs, FinishArgs, Outcome, TurnStartArgs},
        notification::NotificationDescriptor,
    };

    struct WakeFixture<'a> {
        root: &'a tempfile::TempDir,
        config: &'a std::path::Path,
        data: &'a std::path::Path,
        argv: &'a [String],
        owner: &'a DataOwner,
        control: &'a Control,
    }

    impl WakeFixture<'_> {
        async fn invoke(&self, command: Command, operation: Option<String>) -> (Value, String) {
            let reply = if command.name().starts_with("agent.") {
                let endpoint = crate::ipc::ReadEndpoint::select(self.data).await.unwrap();
                let id = operation.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let line = serde_json::to_vec(&crate::protocol::Request::new(id, command)).unwrap();
                crate::ipc::relay_line(Ok(&endpoint), &line).await
            } else {
                crate::ipc::call(self.data, command, operation, None)
                    .await
                    .unwrap()
            };
            (
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error)),
                reply.operation_id,
            )
        }

        async fn send(&self, thread: &str, text: &str) -> (HandlerKey, Value) {
            let publication = self.subscribe(thread);
            let (sent, _) = self
                .invoke(
                    Command::MessageSend(crate::protocol::MessageSendArgs {
                        human: true,
                        thread_id: Some(thread.into()),
                        text: text.into(),
                        deliver: crate::protocol::Deliver::Next,
                        sender_label: None,
                        max_model_requests: None,
                        resume_recovery: false,
                    }),
                    None,
                )
                .await;
            publication.notify.notified().await;
            let key = self.key_of(thread).await;
            let (grant, _) = self
                .invoke(
                    Command::AgentTurnWait(WaitArgs {
                        input: false,
                        handler: key.clone(),
                        attempt_id: None,
                    }),
                    None,
                )
                .await;
            assert_eq!(grant["run_id"], sent["run_id"]);
            (key, grant)
        }

        async fn issue(&self, key: &HandlerKey, grant: &Value) -> (Origin, String) {
            let launch = self.owner.operation_epoch.mint();
            let (origin, _) = self
                .invoke(
                    Command::AgentProcessIssue(ProcessIssueArgs {
                        handler: key.clone(),
                        attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                        launch_id: launch.clone(),
                    }),
                    None,
                )
                .await;
            (serde_json::from_value::<Origin>(origin).unwrap(), launch)
        }

        async fn run_ended(&self, run: &Value) {
            let (result, _) = self
                .invoke(
                    Command::Wait(crate::protocol::WaitArgs {
                        conditions: vec![crate::protocol::WaitCondition::RunEnded {
                            run_id: run.as_str().unwrap().into(),
                        }],
                        timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                        settlement_cursor: None,
                    }),
                    None,
                )
                .await;
            assert_eq!(result["status"], "satisfied");
        }

        async fn pause(
            &self,
            thread: &str,
            at: FinishCutAt,
        ) -> (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ) {
            self.control
                .agent_handlers
                .fixture_finish_cut(thread, at)
                .await
        }

        async fn send_finish(
            &self,
            command: Command,
            operation: String,
        ) -> crate::protocol::Response<Value> {
            let endpoint = crate::ipc::ReadEndpoint::select(self.data).await.unwrap();
            let line =
                serde_json::to_vec(&crate::protocol::Request::new(operation, command)).unwrap();
            crate::ipc::relay_line(Ok(&endpoint), &line).await
        }

        async fn history_window(&self, thread: &str) -> Value {
            let (history, _) = self
                .invoke(
                    Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                        thread_id: thread.into(),
                        ordinal: Some(0),
                        before: 0,
                        after: 50,
                        node_id: None,
                        expect_node_id: None,
                        excerpt_chars: 32,
                        items: false,
                        include_placement: false,
                        include_observation: false,
                        observe_node_ids: vec![],
                        outstanding_operation_ids: vec![],
                        terminal_reply_id: None,
                    }),
                    None,
                )
                .await;
            history
        }

        async fn notice_count(&self, thread: &str) -> usize {
            let history = self.history_window(thread).await;
            history["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|node| {
                    let fact = node.pointer("/provenance/notification")?;
                    Some(serde_json::from_value::<NotificationDescriptor>(fact.clone()).unwrap())
                })
                .filter(|fact| {
                    matches!(
                        fact,
                        NotificationDescriptor::ThreadSettingsChanged {
                            agent_background_ended: Some(true),
                            ..
                        }
                    )
                })
                .count()
        }

        fn grant_notice_count(grant: &Value) -> usize {
            grant["input"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|item| {
                    let text = item.pointer("/content/0/text")?.as_str()?;
                    let event = text.strip_prefix("Shellboy event v1: ")?;
                    serde_json::from_str::<Value>(event).ok()
                })
                .filter(|event| {
                    event["payload"]["kind"] == "thread_settings"
                        && event["payload"]["change"]["agent_background_ended"] == true
                })
                .count()
        }

        async fn create(&self) -> String {
            self.invoke(
                Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
                None,
            )
            .await
            .0["thread_id"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        fn subscribe(&self, thread: &str) -> crate::control::wait::wakes::Subscription {
            self.control
                .waits
                .keyed
                .subscribe([wake(&Slot::turn("fixture", thread))])
        }
        async fn key_of(&self, thread: &str) -> HandlerKey {
            HandlerKey {
                connection: "fixture".into(),
                token: self.control.agent_handlers.entries.lock().await
                    [&Slot::turn("fixture", thread)]
                    .token
                    .clone(),
            }
        }
        async fn pull(&self, key: &HandlerKey) -> Value {
            self.invoke(
                Command::AgentTurnWait(WaitArgs {
                    input: false,
                    handler: key.clone(),
                    attempt_id: None,
                }),
                None,
            )
            .await
            .0
        }
        async fn finish(&self, key: &HandlerKey, grant: &Value, background_pending: bool) -> Value {
            self.invoke(Self::finish_command(key, grant, background_pending), None)
                .await
                .0
        }
        fn start(key: &HandlerKey) -> Command {
            Command::AgentTurnStart(TurnStartArgs {
                handler: key.clone(),
            })
        }
        fn report(key: &HandlerKey, pending: bool) -> Command {
            Command::AgentBackgroundReport(BackgroundReportArgs {
                handler: key.clone(),
                pending,
            })
        }
        fn finish_command(key: &HandlerKey, grant: &Value, background_pending: bool) -> Command {
            Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(),
                attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                outcome: Outcome::Completed,
                failure_reason: None,
                usage: None,
                reported_selection: None,
                context: None,
                background_pending,
            })
        }
        async fn run_state(&self, run: &Value) -> Value {
            self.invoke(
                Command::RunGet(crate::protocol::RunTarget {
                    run_id: run.as_str().unwrap().into(),
                }),
                None,
            )
            .await
            .0["state"]
                .clone()
        }
        fn new_cwd(&self) -> String {
            let new_cwd = self.root.path().join("new-cwd");
            std::fs::create_dir(&new_cwd).unwrap();
            std::fs::canonicalize(new_cwd)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        }
    }

    async fn with_wake_fixture(
        name: &'static str,
        scenario: impl AsyncFnOnce(&WakeFixture<'_>) -> WakeShutdown,
    ) {
        crate::test_watchdog::watchdog(name, async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={0}\n[connections.alternate]\nkind='agent'\nhandler.command={0}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let fixture = WakeFixture { root: &root, config: &config, data: &data, argv: &argv, owner: &owner, control: &control };
            let shutdown = scenario(&fixture).await;
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            match shutdown {
                WakeShutdown::Clean => { control.shutdown().await.unwrap(); }
                WakeShutdown::StorageFailure => {
                    let error = control.shutdown().await.unwrap_err();
                    assert_eq!(error.code, ErrorCode::SaveFailed);
                    assert_eq!(error.details.unwrap()["sqlite_primary_code"], rusqlite::ffi::SQLITE_FULL);
                }
            }
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    enum WakeShutdown {
        Clean,
        StorageFailure,
    }

    #[tokio::test]
    async fn agent_started_turn_without_pending_work() {
        with_wake_fixture(
            "agent-started Turn: without_pending_work",
            async |fixture| {
                // Nothing pending at the end of a Turn: the Run completes as today, and a
                // later cycle finds no live Run to join.
                let plain = fixture.create().await;
                let (key, grant) = fixture.send(&plain, "plain turn").await;
                assert_eq!(grant["trigger"], "input");
                assert_eq!(
                    fixture.finish(&key, &grant, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&grant["run_id"]).await;
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
                assert_eq!(
                    fixture.invoke(WakeFixture::start(&key), None).await.0,
                    json!({"kind":"refused","reason":"no_live_run"})
                );
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_finish_replay() {
        with_wake_fixture("agent-started Turn: finish_replay", async |fixture| {
            // Replay cannot change the published decision, even while the lane is active.
            let thread = fixture.create().await;
            let (key, grant) = fixture.send(&thread, "replay a Finish").await;
            let (cut, resume) = fixture.pause(&thread, FinishCutAt::Published).await;
            let operation = uuid::Uuid::new_v4().to_string();
            let original = WakeFixture::finish_command(&key, &grant, true);
            let (answer, ()) = tokio::join!(
                fixture.send_finish(original.clone(), operation.clone()),
                async {
                    cut.await.unwrap();
                    assert!(fixture.control.agent_background_pending(&thread).await);
                    assert_eq!(
                        fixture
                            .send_finish(original.clone(), operation.clone())
                            .await
                            .result
                            .unwrap()["kind"],
                        "reported"
                    );
                    let changed = fixture
                        .send_finish(
                            WakeFixture::finish_command(&key, &grant, false),
                            operation.clone(),
                        )
                        .await;
                    assert_eq!(changed.error.unwrap().code, ErrorCode::OperationConflict);
                    assert!(fixture.control.agent_background_pending(&thread).await);
                    fixture.invoke(WakeFixture::report(&key, false), None).await;
                    assert_eq!(
                        fixture
                            .send_finish(original.clone(), operation.clone())
                            .await
                            .result
                            .unwrap()["kind"],
                        "reported"
                    );
                    resume.send(()).unwrap();
                }
            );
            assert_eq!(answer.result.unwrap()["kind"], "reported");
            fixture.run_ended(&grant["run_id"]).await;
            assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
            WakeShutdown::Clean
        })
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_newer_false_report() {
        with_wake_fixture("agent-started Turn: newer_false_report", async |fixture| {
            let thread = fixture.create().await;
            let (key, grant) = fixture.send(&thread, "newer background fact").await;
            let (settled, release) = fixture.pause(&thread, FinishCutAt::Settled).await;
            let (answer, ()) = tokio::join!(fixture.finish(&key, &grant, true), async {
                settled.await.unwrap();
                fixture.invoke(WakeFixture::report(&key, false), None).await;
                release.send(()).unwrap();
            });
            assert_eq!(answer["kind"], "reported");
            fixture.run_ended(&grant["run_id"]).await;
            assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
            WakeShutdown::Clean
        })
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_late_launch_retirement() {
        with_wake_fixture(
            "agent-started Turn: late_launch_retirement",
            async |fixture| {
                let thread = fixture.create().await;
                let (key, grant) = fixture.send(&thread, "newer background fact").await;
                let (sampled, continue_finish) = fixture.pause(&thread, FinishCutAt::Sampled).await;
                let (answer, ()) = tokio::join!(fixture.finish(&key, &grant, true), async {
                    sampled.await.unwrap();
                    let (_, launch_id) = fixture.issue(&key, &grant).await;
                    let (settled, release) = fixture.pause(&thread, FinishCutAt::Settled).await;
                    continue_finish.send(()).unwrap();
                    settled.await.unwrap();
                    fixture
                        .invoke(
                            Command::AgentProcessRetire(ProcessRetireArgs {
                                handler: key.clone(),
                                launch_id,
                            }),
                            None,
                        )
                        .await;
                    release.send(()).unwrap();
                });
                assert_eq!(answer["kind"], "reported");
                fixture.run_ended(&grant["run_id"]).await;
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_provisional_cancel_replay() {
        with_wake_fixture(
            "agent-started Turn: provisional_cancel_replay",
            async |fixture| {
                // A refusal can leave the lane open. Its exact repeat must not undo
                // an independent report, even without a tracked native process.
                let thread = fixture.create().await;
                let (key, grant) = fixture
                    .send(&thread, "repeat a provisional cancellation")
                    .await;
                fixture
                    .invoke(
                        Command::TurnInterrupt(crate::protocol::TurnTarget {
                            turn_id: grant["turn_id"].as_str().unwrap().into(),
                        }),
                        None,
                    )
                    .await;
                let operation = uuid::Uuid::new_v4().to_string();
                let original = WakeFixture::finish_command(&key, &grant, false);
                assert_eq!(
                    fixture
                        .send_finish(original.clone(), operation.clone())
                        .await
                        .result
                        .unwrap()["kind"],
                    "cancelled"
                );
                fixture.invoke(WakeFixture::report(&key, true), None).await;
                assert_eq!(
                    fixture
                        .send_finish(original, operation)
                        .await
                        .result
                        .unwrap()["kind"],
                    "cancelled"
                );
                let cancel = Command::AgentTurnFinish(FinishArgs {
                    handler: key.clone(),
                    attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                    outcome: Outcome::Cancelled,
                    failure_reason: None,
                    usage: None,
                    reported_selection: None,
                    context: None,
                    background_pending: false,
                });
                let (cut, resume) = fixture.pause(&thread, FinishCutAt::Sampled).await;
                let (answer, ()) = tokio::join!(
                    fixture.send_finish(cancel, uuid::Uuid::new_v4().to_string()),
                    async {
                        cut.await.unwrap();
                        assert!(fixture.control.agent_background_pending(&thread).await);
                        fixture.invoke(WakeFixture::report(&key, true), None).await;
                        resume.send(()).unwrap();
                    }
                );
                assert_eq!(answer.result.unwrap()["kind"], "cancelled");
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "live");
                fixture.invoke(WakeFixture::report(&key, false), None).await;
                fixture.run_ended(&grant["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_finish_with_open_call() {
        with_wake_fixture(
            "agent-started Turn: finish_with_open_call",
            async |fixture| {
                // An open call makes Completed refuse, even though recovery settles it.
                let thread = fixture.create().await;
                let (key, grant) = fixture
                    .send(&thread, "refuse a Finish with an open call")
                    .await;
                fixture
                    .invoke(
                        Command::AgentTurnAppend(shellboy_protocol::agent::AppendArgs {
                            handler: key.clone(),
                            attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                            update: shellboy_protocol::agent::Update::ToolCall {
                                call_id: "open".into(),
                                name: "fixture".into(),
                                arguments: "{}".into(),
                            },
                        }),
                        None,
                    )
                    .await;
                let refused = fixture
                    .send_finish(
                        WakeFixture::finish_command(&key, &grant, true),
                        uuid::Uuid::new_v4().to_string(),
                    )
                    .await;
                assert!(refused.error.is_some());
                assert!(!fixture.control.agent_background_pending(&thread).await);
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_report_after_stop_sweep() {
        with_wake_fixture(
            "agent-started Turn: report_after_stop_sweep",
            async |fixture| {
                // A false retained slot cannot report new work once the stop swept it.
                let thread = fixture.create().await;
                let (key, grant) = fixture
                    .send(&thread, "stop a Turn with no pending report")
                    .await;
                fixture
                    .invoke(
                        Command::RunStop(crate::protocol::RunStopTarget::exact(
                            grant["run_id"].as_str().unwrap().into(),
                        )),
                        None,
                    )
                    .await;
                let (swept, release) = fixture.pause(&thread, FinishCutAt::Swept).await;
                let cancel = Command::AgentTurnFinish(FinishArgs {
                    handler: key.clone(),
                    attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                    outcome: Outcome::Cancelled,
                    failure_reason: None,
                    usage: None,
                    reported_selection: None,
                    context: None,
                    background_pending: false,
                });
                let (answer, ()) = tokio::join!(
                    fixture.send_finish(cancel, uuid::Uuid::new_v4().to_string()),
                    async {
                        swept.await.unwrap();
                        let response = crate::ipc::call(
                            fixture.data,
                            WakeFixture::report(&key, true),
                            None,
                            None,
                        )
                        .await
                        .unwrap();
                        assert_eq!(response.error.unwrap().code, ErrorCode::InvalidState);
                        release.send(()).unwrap();
                    }
                );
                assert_eq!(answer.result.unwrap()["kind"], "cancelled");
                fixture.run_ended(&grant["run_id"]).await;
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "stopped");
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_keeps_run_and_replies_through_wake() {
        with_wake_fixture(
            "agent-started Turn: keeps_run_and_replies_through_wake",
            async |fixture| {
                // Pending work keeps the Run live; the wake opens a Turn in the same Run,
                // and the launch origin still replies across it.
                let woken = fixture.create().await;
                let publication = fixture.subscribe(&woken);
                let (asked, _) = fixture
                    .invoke(
                        Command::MessageAsk(crate::protocol::MessageAskArgs {
                            human: true,
                            sender_label: None,
                            thread_id: Some(woken.clone()),
                            to: None,
                            deliver: crate::protocol::Deliver::Next,
                            answer_schema: None,
                            text: "answer after the background job".into(),
                        }),
                        None,
                    )
                    .await;
                let message = asked["message_id"].as_str().unwrap().to_owned();
                publication.notify.notified().await;
                let key = fixture.key_of(&woken).await;
                let prompted = fixture.pull(&key).await;
                assert_eq!(prompted["run_id"], asked["run_id"]);
                assert_eq!(prompted["trigger"], "input");
                let (origin, _) = fixture.issue(&key, &prompted).await;
                let (finished, _) = fixture
                    .invoke(
                        Command::AgentTurnFinish(FinishArgs {
                            handler: key.clone(),
                            attempt_id: prompted["attempt_id"].as_str().unwrap().into(),
                            outcome: Outcome::Completed,
                            failure_reason: None,
                            usage: None,
                            context: None,
                            background_pending: true,
                            reported_selection: Some(shellboy_protocol::agent::ReportedSelection {
                                model: Some("confirmed-model".into()),
                                model_name: None,
                                effort: Some("confirmed-effort".into()),
                            }),
                        }),
                        None,
                    )
                    .await;
                assert_eq!(finished["kind"], "reported");
                fixture
                    .invoke(
                        Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                            thread_id: Some(woken.clone()),
                            model: Some("next-model".into()),
                            effort: Some("next-effort".into()),
                            ..Default::default()
                        })),
                        None,
                    )
                    .await;
                let publication = fixture.subscribe(&woken);
                let (started, start_operation) =
                    fixture.invoke(WakeFixture::start(&key), None).await;
                assert_eq!(started["kind"], "started");
                assert_eq!(started["run_id"], asked["run_id"]);
                assert_ne!(started["turn_id"], prompted["turn_id"]);
                // A lost reply is recovered from the receipt; no second Turn.
                assert_eq!(
                    fixture
                        .invoke(WakeFixture::start(&key), Some(start_operation))
                        .await
                        .0,
                    started
                );
                publication.notify.notified().await;
                assert!(
                    fixture.key_of(&woken).await.token == key.token,
                    "a settings change replaced the handler that opened the wake Turn"
                );
                let wake_grant = fixture.pull(&key).await;
                assert_eq!(wake_grant["model"], "confirmed-model");
                assert_eq!(wake_grant["effort"], "confirmed-effort");
                assert_eq!(wake_grant["cwd"], prompted["cwd"]);

                assert_eq!(wake_grant["trigger"], "agent");
                assert_eq!(wake_grant["turn_id"], started["turn_id"]);
                assert_eq!(wake_grant["run_id"], asked["run_id"]);
                assert_eq!(
                    fixture.invoke(WakeFixture::start(&key), None).await.0,
                    json!({"kind":"refused","reason":"turn_active"})
                );
                let replied = crate::ipc::call(
                    fixture.data,
                    Command::MessageReply(crate::protocol::MessageReplyArgs::Text {
                        message_id: message.clone(),
                        text: "done after the wake".into(),
                        sender_label: None,
                    }),
                    None,
                    Some(origin.clone()),
                )
                .await
                .unwrap();
                assert!(replied.ok, "{:?}", replied.error);
                let (duty, _) = fixture
                    .invoke(
                        Command::MessageGet(crate::protocol::MessageTarget {
                            message_id: message,
                            source_thread_id: None,
                        }),
                        None,
                    )
                    .await;
                assert_eq!(duty["reply"]["state"], "replied");
                assert_eq!(
                    fixture.finish(&key, &wake_grant, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&asked["run_id"]).await;
                assert_eq!(fixture.run_state(&asked["run_id"]).await, "completed");

                let (next_key, next_grant) = fixture
                    .send(&woken, "first prompted Turn after settings")
                    .await;
                assert_eq!(
                    next_key.token, key.token,
                    "model-only change must keep the handler"
                );
                assert_eq!(next_grant["trigger"], "input");
                assert_eq!(next_grant["model"], "next-model");
                assert_eq!(next_grant["effort"], "next-effort");
                assert_eq!(
                    fixture.finish(&next_key, &next_grant, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&next_grant["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_exit_before_wake_preparation() {
        with_wake_fixture(
            "agent-started Turn: exit_before_wake_preparation",
            async |fixture| {
                let exited = fixture.create().await;
                let (key, prompted) = fixture.send(&exited, "background work before exit").await;
                assert_eq!(
                    fixture.finish(&key, &prompted, true).await["kind"],
                    "reported"
                );
                let boundary = fixture.control.boundary(&exited).await;
                let hold = boundary.lock().await;
                let (started, _) = fixture.invoke(WakeFixture::start(&key), None).await;
                assert_eq!(started["kind"], "started");
                let mut completion = {
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    let handler = &entries[&Slot::turn("fixture", &exited)];
                    handler.handle.stop();
                    handler.completion.clone()
                };
                completion.wait_for(Option::is_some).await.unwrap();
                let publication = fixture.subscribe(&exited);
                drop(hold);
                loop {
                    publication.notify.notified().await;
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    if entries
                        .get(&Slot::turn("fixture", &exited))
                        .is_some_and(|handler| {
                            handler.token != key.token && !handler.turns.is_empty()
                        })
                    {
                        break;
                    }
                }
                let replacement = fixture.key_of(&exited).await;
                let grant = fixture.pull(&replacement).await;
                assert_eq!(grant["trigger"], "input");
                assert_eq!(grant["turn_id"], started["turn_id"]);
                assert_eq!(
                    fixture.finish(&replacement, &grant, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&grant["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_exit_after_input_cut() {
        with_wake_fixture(
            "agent-started Turn: exit_after_input_cut",
            async |fixture| {
                // An exit after the input cut does not change the wake's kind.
                // The message held before the exit opens the next prompted Turn.
                let lost_opener = fixture.create().await;
                let (key, original) = fixture
                    .send(&lost_opener, "background before late handler exit")
                    .await;
                assert_eq!(
                    fixture.finish(&key, &original, true).await["kind"],
                    "reported"
                );
                let (reached, at_cut) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                *fixture.control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: lost_opener.clone(),
                    at: FinishCutAt::Published,
                    reached,
                    resume,
                });
                let (started, _) = fixture.invoke(WakeFixture::start(&key), None).await;
                at_cut.await.unwrap();
                let (held, _) = fixture
                    .invoke(
                        Command::MessageSend(crate::protocol::MessageSendArgs {
                            human: true,
                            thread_id: Some(lost_opener.clone()),
                            text: "already held at exit".into(),
                            deliver: crate::protocol::Deliver::Next,
                            sender_label: None,
                            max_model_requests: None,
                            resume_recovery: false,
                        }),
                        None,
                    )
                    .await;
                assert_eq!(held["delivery_status"], "held", "{held}");
                let completion = {
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    let handler = &entries[&Slot::turn("fixture", &lost_opener)];
                    handler.handle.stop();
                    handler.completion.clone()
                };
                assert!(confirm_cleanup(completion).await);
                let publication = fixture.subscribe(&lost_opener);
                release.send(()).unwrap();
                loop {
                    publication.notify.notified().await;
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    if entries
                        .get(&Slot::turn("fixture", &lost_opener))
                        .is_some_and(|handler| {
                            handler.token != key.token && !handler.turns.is_empty()
                        })
                    {
                        break;
                    }
                }
                let successor = fixture.key_of(&lost_opener).await;
                let grant = fixture.pull(&successor).await;
                let (failed, _) = fixture
                    .invoke(
                        Command::TurnGet(crate::protocol::TurnTarget {
                            turn_id: started["turn_id"].as_str().unwrap().into(),
                        }),
                        None,
                    )
                    .await;
                assert_eq!(failed["state"], "failed");
                assert_eq!(grant["trigger"], "input");
                assert_eq!(grant["run_id"], original["run_id"]);
                assert_ne!(grant["turn_id"], started["turn_id"]);
                assert!(grant["input"].as_array().unwrap().iter().any(|item| {
                    item["role"] == "user"
                        && item
                            .pointer("/content/0/text")
                            .and_then(Value::as_str)
                            .is_some_and(|text| text.contains("already held at exit"))
                }));
                assert_eq!(
                    fixture.finish(&successor, &grant, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&grant["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_instruction_capture_failure() {
        with_wake_fixture(
            "agent-started Turn: instruction_capture_failure",
            async |fixture| {
                let thread = fixture.create().await;
                let (key, original) = fixture
                    .send(
                        &thread,
                        "open the session before a wake preparation failure",
                    )
                    .await;
                assert_eq!(
                    fixture.finish(&key, &original, true).await["kind"],
                    "reported"
                );
                let stage = FinishCutAt::BeforeInstructions;
                let (reached, at_cut) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                *fixture.control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: thread.clone(),
                    at: stage,
                    reached,
                    resume,
                });
                let (started, _) = fixture.invoke(WakeFixture::start(&key), None).await;
                assert_eq!(started["kind"], "started");
                at_cut.await.unwrap();
                let text = "held while wake preparation stops";
                let (held, _) = fixture
                    .invoke(
                        Command::MessageSend(crate::protocol::MessageSendArgs {
                            human: true,
                            thread_id: Some(thread.clone()),
                            text: text.into(),
                            deliver: crate::protocol::Deliver::Next,
                            sender_label: None,
                            max_model_requests: None,
                            resume_recovery: false,
                        }),
                        None,
                    )
                    .await;
                assert_eq!(held["delivery_status"], "held");
                let publication = fixture.subscribe(&thread);
                let agents = fixture.root.path().join("AGENTS.md");
                std::fs::create_dir(&agents).unwrap();
                let (reached, captured) = tokio::sync::oneshot::channel();
                let (repair, resume) = tokio::sync::oneshot::channel();
                *fixture.control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: thread.clone(),
                    at: FinishCutAt::AfterInstructions,
                    reached,
                    resume,
                });
                release.send(()).unwrap();
                captured.await.unwrap();
                std::fs::remove_dir(&agents).unwrap();
                repair.send(()).unwrap();
                loop {
                    publication.notify.notified().await;
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    if entries
                        .get(&Slot::turn("fixture", &thread))
                        .is_some_and(|handler| !handler.turns.is_empty())
                    {
                        break;
                    }
                }
                let successor = fixture.key_of(&thread).await;
                let granted = fixture.pull(&successor).await;
                let (failed, _) = fixture
                    .invoke(
                        Command::TurnGet(crate::protocol::TurnTarget {
                            turn_id: started["turn_id"].as_str().unwrap().into(),
                        }),
                        None,
                    )
                    .await;
                assert_eq!(failed["state"], "failed");
                assert_eq!(granted["trigger"], "input");
                assert_eq!(granted["run_id"], original["run_id"]);
                assert_ne!(granted["turn_id"], started["turn_id"]);
                assert!(granted["input"].as_array().unwrap().iter().any(|item| {
                    item["role"] == "user"
                        && item
                            .pointer("/content/0/text")
                            .and_then(Value::as_str)
                            .is_some_and(|input| input.contains(text))
                }));
                assert_eq!(
                    fixture.finish(&successor, &granted, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&granted["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_exit_after_instruction_capture() {
        with_wake_fixture(
            "agent-started Turn: exit_after_instruction_capture",
            async |fixture| {
                let thread = fixture.create().await;
                let (key, original) = fixture
                    .send(
                        &thread,
                        "open the session before a wake preparation failure",
                    )
                    .await;
                assert_eq!(
                    fixture.finish(&key, &original, true).await["kind"],
                    "reported"
                );
                let stage = FinishCutAt::AfterInstructions;
                let (reached, at_cut) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                *fixture.control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: thread.clone(),
                    at: stage,
                    reached,
                    resume,
                });
                let (started, _) = fixture.invoke(WakeFixture::start(&key), None).await;
                assert_eq!(started["kind"], "started");
                at_cut.await.unwrap();
                let text = "held while wake preparation stops";
                let (held, _) = fixture
                    .invoke(
                        Command::MessageSend(crate::protocol::MessageSendArgs {
                            human: true,
                            thread_id: Some(thread.clone()),
                            text: text.into(),
                            deliver: crate::protocol::Deliver::Next,
                            sender_label: None,
                            max_model_requests: None,
                            resume_recovery: false,
                        }),
                        None,
                    )
                    .await;
                assert_eq!(held["delivery_status"], "held");
                let publication = fixture.subscribe(&thread);
                let completion = {
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    let opener = &entries[&Slot::turn("fixture", &thread)];
                    opener.handle.stop();
                    opener.completion.clone()
                };
                assert!(confirm_cleanup(completion).await);
                release.send(()).unwrap();
                loop {
                    publication.notify.notified().await;
                    let entries = fixture.control.agent_handlers.entries.lock().await;
                    if entries
                        .get(&Slot::turn("fixture", &thread))
                        .is_some_and(|handler| !handler.turns.is_empty())
                    {
                        break;
                    }
                }
                let successor = fixture.key_of(&thread).await;
                let granted = fixture.pull(&successor).await;
                let (failed, _) = fixture
                    .invoke(
                        Command::TurnGet(crate::protocol::TurnTarget {
                            turn_id: started["turn_id"].as_str().unwrap().into(),
                        }),
                        None,
                    )
                    .await;
                assert_eq!(failed["state"], "failed");
                assert_eq!(granted["trigger"], "input");
                assert_eq!(granted["run_id"], original["run_id"]);
                assert_ne!(granted["turn_id"], started["turn_id"]);
                assert!(granted["input"].as_array().unwrap().iter().any(|item| {
                    item["role"] == "user"
                        && item
                            .pointer("/content/0/text")
                            .and_then(Value::as_str)
                            .is_some_and(|input| input.contains(text))
                }));
                assert_eq!(
                    fixture.finish(&successor, &granted, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&granted["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_first_pull_generation_revoked() {
        with_wake_fixture("agent-started Turn: first_pull_generation_revoked", async |fixture| {
            let thread = fixture.create().await;
            let (key, original) = fixture.send(&thread, "background before first-pull refusal").await;
            assert_eq!(fixture.finish(&key, &original, true).await["kind"], "reported");
            let publication = fixture.subscribe(&thread);
            assert_eq!(fixture.invoke(WakeFixture::start(&key), None).await.0["kind"], "started");
            publication.notify.notified().await;
            let text = "held before generation revocation";
            let (held, _) = fixture.invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.clone()), text: text.into(),
                deliver: crate::protocol::Deliver::Next, sender_label: None, max_model_requests: None,
                resume_recovery: false,
            }), None).await;
            assert_eq!(held["delivery_status"], "held");
            let (reached, at_cut) = tokio::sync::oneshot::channel();
            let (release, resume) = tokio::sync::oneshot::channel();
            *fixture.control.agent_handlers.first_grant_cut.lock().await = Some(FinishCut {
                thread: thread.clone(), at: FinishCutAt::Published, reached, resume,
            });
            let endpoint = crate::ipc::ReadEndpoint::select(fixture.data).await.unwrap();
            let line = serde_json::to_vec(&crate::protocol::Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None }),
            )).unwrap();
            let (refused, ()) = tokio::join!(crate::ipc::relay_line(Ok(&endpoint), &line), async {
                // The pull has crossed the handler's generation check.
                at_cut.await.unwrap();
                let changed = [fixture.argv, &["--nocapture".into()]].concat();
                std::fs::write(fixture.config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n[connections.alternate]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&changed).unwrap(), serde_json::to_string(fixture.argv).unwrap())).unwrap();
                let (config, _) = fixture.invoke(Command::ConfigGet(crate::protocol::ConfigGetArgs {}), None).await;
                assert_eq!(config["field_state"]["connections.fixture.handler.command"]["applies_at"], "next Turn");
                let expected_hash = config["file"]["content_hash"].as_str().unwrap().to_owned();
                fixture.invoke(Command::ConfigAdopt(crate::protocol::ConfigAdoptArgs { expected_hash }), None).await;
                release.send(()).unwrap();
            });
            assert_eq!(refused.error.unwrap().code, ErrorCode::OperationConflict);
            loop {
                publication.notify.notified().await;
                let entries = fixture.control.agent_handlers.entries.lock().await;
                if entries.get(&Slot::turn("fixture", &thread)).is_some_and(|handler| handler.token != key.token && !handler.turns.is_empty()) { break; }
            }
            let replacement = fixture.key_of(&thread).await;
            let grant = fixture.pull(&replacement).await;
            assert_eq!(grant["trigger"], "input");
            assert_eq!(grant["run_id"], original["run_id"]);
            assert!(grant["input"].as_array().unwrap().iter().any(|item| item["role"] == "user"
                && item.pointer("/content/0/text").and_then(Value::as_str).is_some_and(|input| input.contains(text))));
            assert_eq!(fixture.finish(&replacement, &grant, false).await["kind"], "reported");
            fixture.run_ended(&grant["run_id"]).await;
            WakeShutdown::Clean
        }).await;
    }

    #[tokio::test]
    async fn agent_started_turn_cwd_replacement_notice_retry() {
        with_wake_fixture(
            "agent-started Turn: cwd_replacement_notice_retry",
            async |fixture| {
                let new_cwd = fixture.new_cwd();
                // The wake consumes the original cwd notice in the old session. The
                // replacement Turn gets one settings notice for the work it ended.
                let moved = fixture.create().await;
                let (key, original) = fixture
                    .send(&moved, "background work before cwd change")
                    .await;
                let generation = fixture
                    .control
                    .store
                    .clients
                    .snapshot()
                    .agent("fixture")
                    .unwrap()
                    .clone();
                generation.set_capabilities(Some(shellboy_protocol::agent::Capabilities {
                    cwd_change: true,
                    ..Default::default()
                }));
                assert_eq!(
                    fixture.finish(&key, &original, true).await["kind"],
                    "reported"
                );
                fixture
                    .invoke(
                        Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                            thread_id: Some(moved.clone()),
                            cwd: Some(new_cwd.clone()),
                            ..Default::default()
                        })),
                        None,
                    )
                    .await;
                let publication = fixture.subscribe(&moved);
                assert_eq!(
                    fixture.invoke(WakeFixture::start(&key), None).await.0["kind"],
                    "started"
                );
                publication.notify.notified().await;
                let follow_up = fixture.pull(&key).await;
                assert_eq!(follow_up["trigger"], "agent");
                assert_eq!(follow_up["cwd"], original["cwd"]);
                assert_eq!(
                    fixture.finish(&key, &follow_up, true).await["kind"],
                    "reported"
                );
                *fixture
                    .control
                    .agent_handlers
                    .replacement_input_fault
                    .lock()
                    .await = Some(moved.clone());
                let (sent, _) = fixture
                    .invoke(
                        Command::MessageSend(crate::protocol::MessageSendArgs {
                            human: true,
                            thread_id: Some(moved.clone()),
                            text: "prompt in the new cwd".into(),
                            deliver: crate::protocol::Deliver::Next,
                            sender_label: None,
                            max_model_requests: None,
                            resume_recovery: false,
                        }),
                        None,
                    )
                    .await;
                let run = sent["run_id"].as_str().unwrap();
                assert_eq!(
                    grant_settle_run_end(fixture.data, run).await["status"],
                    "recovery_wait"
                );
                assert_eq!(fixture.notice_count(&moved).await, 0);
                let publication = fixture.subscribe(&moved);
                fixture
                    .invoke(
                        Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.to_owned())),
                        None,
                    )
                    .await;
                publication.notify.notified().await;
                let replacement = fixture.key_of(&moved).await;
                let prompted = fixture.pull(&replacement).await;
                assert_ne!(replacement.token, key.token);
                assert_eq!(prompted["trigger"], "input");
                assert_eq!(prompted["cwd"], new_cwd);
                assert_eq!(WakeFixture::grant_notice_count(&prompted), 1);
                assert_eq!(
                    fixture.notice_count(&moved).await,
                    1,
                    "Retry admits the untold fact once"
                );
                assert_eq!(
                    fixture.finish(&replacement, &prompted, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&prompted["run_id"]).await;
                let (key, later) = fixture.send(&moved, "one more Turn after retry").await;
                assert_eq!(WakeFixture::grant_notice_count(&later), 0);
                assert_eq!(fixture.notice_count(&moved).await, 1);
                assert_eq!(
                    fixture.finish(&key, &later, false).await["kind"],
                    "reported"
                );
                fixture.run_ended(&later["run_id"]).await;
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_retirement_cleanup_unconfirmed() {
        with_wake_fixture(
            "agent-started Turn: retirement_cleanup_unconfirmed",
            async |fixture| {
                let new_cwd = fixture.new_cwd();
                // Loss of the completion report cannot establish that cleanup happened.
                let fenced = fixture.create().await;
                let (_, original) = fixture
                    .send(&fenced, "background work before unconfirmed cleanup")
                    .await;
                assert_eq!(
                    fixture
                        .finish(&fixture.key_of(&fenced).await, &original, true)
                        .await["kind"],
                    "reported"
                );
                // This owner no longer inherits capabilities from the cwd notice test.
                let generation = fixture
                    .control
                    .store
                    .clients
                    .snapshot()
                    .agent("fixture")
                    .unwrap()
                    .clone();
                generation.set_capabilities(Some(shellboy_protocol::agent::Capabilities {
                    cwd_change: true,
                    ..Default::default()
                }));
                fixture
                    .invoke(
                        Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                            thread_id: Some(fenced.clone()),
                            cwd: Some(new_cwd.clone()),
                            ..Default::default()
                        })),
                        None,
                    )
                    .await;
                let slot = Slot::turn("fixture", &fenced);
                let view = fixture
                    .control
                    .prepare_agent_input(
                        &fenced,
                        original["run_id"].as_str().unwrap(),
                        Some(&fixture.control.store.clients.snapshot()),
                    )
                    .await
                    .unwrap()
                    .view
                    .unwrap();
                let (lost, missing) = watch::channel(None);
                let actual_completion = {
                    let mut entries = fixture.control.agent_handlers.entries.lock().await;
                    std::mem::replace(&mut entries.get_mut(&slot).unwrap().completion, missing)
                };
                // Create the retirement before closing its report channel; the
                // separate idle-exit witness covers the still-in-entries case.
                fixture
                    .control
                    .replace_agent_session(view, Some(Setting::Cwd))
                    .await
                    .unwrap();
                drop(lost);
                let (sent, _) = fixture
                    .invoke(
                        Command::MessageSend(crate::protocol::MessageSendArgs {
                            human: true,
                            thread_id: Some(fenced.clone()),
                            text: "refused by retirement cleanup".into(),
                            deliver: crate::protocol::Deliver::Next,
                            sender_label: None,
                            max_model_requests: None,
                            resume_recovery: false,
                        }),
                        None,
                    )
                    .await;
                let run = sent["run_id"].as_str().unwrap();
                for retry in [false, true] {
                    if retry {
                        fixture
                            .invoke(
                                Command::RunRetry(crate::protocol::RunRetryArgs::exact(
                                    run.to_owned(),
                                )),
                                None,
                            )
                            .await;
                    }
                    let waited = grant_settle_run_end(fixture.data, run).await;
                    assert_eq!(waited["status"], "recovery_wait");
                    assert_eq!(fixture.notice_count(&fenced).await, 0);
                    let history = fixture.history_window(&fenced).await;
                    assert!(
                        !history["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|node| node["kind"] == "user"
                                && node["excerpt"] == "refused by retirement cleanup")
                    );
                }
                assert!(confirm_cleanup(actual_completion).await);
                // Only tear down the injected marker after proving it never cleared on Retry.
                fixture
                    .control
                    .agent_handlers
                    .retiring
                    .lock()
                    .await
                    .remove(&slot);
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_idle_exit_cleanup_unconfirmed() {
        with_wake_fixture("agent-started Turn: idle_exit_cleanup_unconfirmed", async |fixture| {
            // An exited idle handler remains in entries. A terminal report that
            // cannot prove cleanup must fence input, not only the next spawn.
            let thread = fixture.create().await;
            let (_, original) = fixture.send(&thread, "first input before idle exit").await;
            assert_eq!(fixture.finish(&fixture.key_of(&thread).await, &original, false).await["kind"], "reported");
            fixture.run_ended(&original["run_id"]).await;
            let slot = Slot::turn("fixture", &thread);
            let mut completion = {
                let entries = fixture.control.agent_handlers.entries.lock().await;
                let handler = &entries[&slot];
                handler.handle.stop();
                handler.completion.clone()
            };
            let mut terminal = completion.wait_for(Option::is_some).await.unwrap().clone().unwrap();
            terminal.group_cleanup_confirmed = false;
            let (_report, unconfirmed) = watch::channel(Some(terminal));
            fixture.control.agent_handlers.entries.lock().await.get_mut(&slot).unwrap().completion = unconfirmed;
            let (sent, _) = fixture.invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.clone()), text: "refused by idle exit cleanup".into(),
                deliver: crate::protocol::Deliver::Next, sender_label: None, max_model_requests: None,
                resume_recovery: false,
            }), None).await;
            assert_eq!(grant_settle_run_end(fixture.data, sent["run_id"].as_str().unwrap()).await["status"], "recovery_wait");
            let history = fixture.history_window(&thread).await;
            assert!(!history["items"].as_array().unwrap().iter().any(|node| node["kind"] == "user" && node["excerpt"] == "refused by idle exit cleanup"));
            // Restore the fixture's actual completion for normal teardown.
            fixture.control.agent_handlers.entries.lock().await.get_mut(&slot).unwrap().completion = completion;
            WakeShutdown::Clean
        }).await;
    }

    async fn agent_started_turn_departure(name: &'static str, pending_at_finish: bool) {
        with_wake_fixture(name, async move |fixture| {
            let departing = fixture.create().await;
            let (key, active) = fixture
                .send(&departing, "switch while a Turn is active")
                .await;
            assert_eq!(
                fixture
                    .invoke(WakeFixture::report(&key, true), None)
                    .await
                    .0["pending"],
                true
            );
            let (arrived, at_cut) = tokio::sync::oneshot::channel();
            let (release, go) = tokio::sync::oneshot::channel();
            let (applied, settled) = tokio::sync::oneshot::channel();
            *fixture.control.agent_handlers.departure_cut.lock().await = Some(DepartureCut {
                arrived,
                release: go,
                applied,
            });
            fixture
                .invoke(
                    Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                        thread_id: Some(departing.clone()),
                        connection: Some("alternate".into()),
                        ..Default::default()
                    })),
                    None,
                )
                .await;
            at_cut.await.unwrap();
            release.send(()).unwrap();
            settled.await.unwrap();
            assert_eq!(
                fixture.finish(&key, &active, pending_at_finish).await["kind"],
                "reported"
            );
            fixture.run_ended(&active["run_id"]).await;
            let slot = Slot::turn("alternate", &departing);
            let publication = fixture.control.waits.keyed.subscribe([wake(&slot)]);
            fixture
                .invoke(
                    Command::MessageSend(crate::protocol::MessageSendArgs {
                        human: true,
                        thread_id: Some(departing.clone()),
                        text: "prompt on the new connection".into(),
                        deliver: crate::protocol::Deliver::Next,
                        sender_label: None,
                        max_model_requests: None,
                        resume_recovery: false,
                    }),
                    None,
                )
                .await;
            publication.notify.notified().await;
            let replacement = HandlerKey {
                connection: "alternate".into(),
                token: fixture.control.agent_handlers.entries.lock().await[&slot]
                    .token
                    .clone(),
            };
            let prompted = fixture.pull(&replacement).await;
            assert_eq!(
                WakeFixture::grant_notice_count(&prompted),
                usize::from(pending_at_finish)
            );
            assert_eq!(
                fixture.notice_count(&departing).await,
                usize::from(pending_at_finish)
            );
            assert_eq!(
                fixture.finish(&replacement, &prompted, false).await["kind"],
                "reported"
            );
            fixture.run_ended(&prompted["run_id"]).await;
            WakeShutdown::Clean
        })
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_departure_with_no_pending_at_finish() {
        agent_started_turn_departure(
            "agent-started Turn: departure_with_no_pending_at_finish",
            false,
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_departure_with_pending_at_finish() {
        agent_started_turn_departure("agent-started Turn: departure_with_pending_at_finish", true)
            .await;
    }

    #[tokio::test]
    async fn agent_started_turn_stop_while_pending() {
        with_wake_fixture("agent-started Turn: stop_while_pending", async |fixture| {
            // Stop while pending ends the Run and retires the slot with its work.
            let stopped = fixture.create().await;
            let (key, grant) = fixture.send(&stopped, "start a job, then stop").await;
            let (origin, _) = fixture.issue(&key, &grant).await;
            assert_eq!(fixture.finish(&key, &grant, true).await["kind"], "reported");
            assert_eq!(fixture.run_state(&grant["run_id"]).await, "live");
            fixture
                .invoke(
                    Command::RunStop(crate::protocol::RunStopTarget::exact(
                        grant["run_id"].as_str().unwrap().to_owned(),
                    )),
                    None,
                )
                .await;
            fixture.run_ended(&grant["run_id"]).await;
            assert_eq!(fixture.run_state(&grant["run_id"]).await, "stopped");
            assert!(
                !fixture
                    .control
                    .agent_handlers
                    .entries
                    .lock()
                    .await
                    .contains_key(&Slot::turn("fixture", &stopped))
            );
            let refused = crate::ipc::call(fixture.data, WakeFixture::start(&key), None, None)
                .await
                .unwrap();
            assert!(refused.error.is_some());
            let refused = crate::ipc::call(
                fixture.data,
                Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    include_execution: false,
                    thread_id: Some(stopped.clone()),
                    display: false,
                }),
                None,
                Some(origin),
            )
            .await
            .unwrap();
            assert_eq!(refused.error.unwrap().code, ErrorCode::InvalidArgument);
            WakeShutdown::Clean
        })
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_process_retirement_while_pending() {
        with_wake_fixture(
            "agent-started Turn: process_retirement_while_pending",
            async |fixture| {
                // The native process exits while its work is pending: the Run completes.
                let exited = fixture.create().await;
                let (key, grant) = fixture.send(&exited, "start a job, then exit").await;
                let (_, launch) = fixture.issue(&key, &grant).await;
                assert_eq!(fixture.finish(&key, &grant, true).await["kind"], "reported");
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "live");
                let (retired, _) = fixture
                    .invoke(
                        Command::AgentProcessRetire(ProcessRetireArgs {
                            handler: key.clone(),
                            launch_id: launch,
                        }),
                        None,
                    )
                    .await;
                assert_eq!(retired["kind"], "retired");
                fixture.run_ended(&grant["run_id"]).await;
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_pending_set_becomes_empty() {
        with_wake_fixture(
            "agent-started Turn: pending_set_becomes_empty",
            async |fixture| {
                // The pending set empties with no Turn open and no cycle follows.
                let reported = fixture.create().await;
                let (key, grant) = fixture
                    .send(&reported, "start a job that ends quietly")
                    .await;
                assert_eq!(fixture.finish(&key, &grant, true).await["kind"], "reported");
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "live");
                assert_eq!(
                    fixture
                        .invoke(WakeFixture::report(&key, false), None)
                        .await
                        .0,
                    json!({"kind":"recorded","pending":false})
                );
                fixture.run_ended(&grant["run_id"]).await;
                assert_eq!(fixture.run_state(&grant["run_id"]).await, "completed");
                WakeShutdown::Clean
            },
        )
        .await;
    }

    #[tokio::test]
    async fn agent_started_turn_wake_preparation_storage_failure() {
        with_wake_fixture(
            "agent-started Turn: wake_preparation_storage_failure",
            async |fixture| {
                let thread = fixture.create().await;
                let (key, original) = fixture
                    .send(&thread, "background before a storage failure")
                    .await;
                assert_eq!(
                    fixture.finish(&key, &original, true).await["kind"],
                    "reported"
                );
                let (reached, at_cut) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                *fixture.control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                    thread: thread.clone(),
                    at: FinishCutAt::HeldPreparationStorage,
                    reached,
                    resume,
                });
                let (started, _) = fixture.invoke(WakeFixture::start(&key), None).await;
                at_cut.await.unwrap();
                let (interrupted, _) = fixture
                    .invoke(
                        Command::TurnInterrupt(crate::protocol::TurnTarget {
                            turn_id: started["turn_id"].as_str().unwrap().into(),
                        }),
                        None,
                    )
                    .await;
                assert_eq!(interrupted["requested"], true);
                release.send(()).unwrap();
                fixture.control.stop.cancelled().await;
                WakeShutdown::StorageFailure
            },
        )
        .await;
    }

    // #713 review rows: Stop during a prompted or wake Turn, a person's send
    // first, handler exit, connection change, interrupt and failure of a wake
    // Turn, slot-claim attribution, and owner restart while work is pending.
    #[tokio::test]
    async fn native_agent_background_ends_with_stop_exit_change_failure_and_restart() {
        use shellboy_protocol::agent::{BackgroundReportArgs, FinishArgs, Outcome, TurnStartArgs};
        crate::test_watchdog::watchdog("agent-started Turn end rows", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let call = async |command, origin| crate::ipc::call(&data, command, None, origin).await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let create = async || invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let slot = |thread: &str| Slot::turn("fixture", thread);
            let message = |thread: &str, text: &str| Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.into()), text: text.into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            });
            let pull = async |key: &HandlerKey, attempt_id: Option<&Value>| invoke(Command::AgentTurnWait(WaitArgs { input: false,
                handler: key.clone(), attempt_id: attempt_id.map(|id| id.as_str().unwrap().to_owned()),
            })).await;
            // Send, pull the published Turn, and launch the native process for it.
            let begin = async |thread: &str| {
                let publication = control.waits.keyed.subscribe([wake(&slot(thread))]);
                let sent = invoke(message(thread, "start a background job")).await;
                publication.notify.notified().await;
                let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot(thread)].token.clone() };
                let grant = pull(&key, None).await;
                assert_eq!(grant["run_id"], sent["run_id"]);
                let origin = invoke(Command::AgentProcessIssue(ProcessIssueArgs {
                    handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), launch_id: owner.operation_epoch.mint(),
                })).await;
                (key, grant, serde_json::from_value::<Origin>(origin).unwrap())
            };
            let finish = async |key: &HandlerKey, grant: &Value, outcome, background_pending| invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), outcome,
                failure_reason: None, usage: None, reported_selection: None, context: None, background_pending,
            })).await;
            let start = async |key: &HandlerKey| invoke(Command::AgentTurnStart(TurnStartArgs { handler: key.clone() })).await;
            // Pending work, then the agent's own cycle: the wake grant.
            let wake_turn = async |key: &HandlerKey, grant: &Value| {
                assert_eq!(finish(key, grant, Outcome::Completed, true).await["kind"], "reported");
                assert_eq!(start(key).await["kind"], "started");
                let woken = pull(key, None).await;
                assert_eq!(woken["trigger"], "agent");
                assert_eq!(woken["run_id"], grant["run_id"]);
                woken
            };
            let run_ended = async |run: &Value| {
                let result = invoke(Command::Wait(crate::protocol::WaitArgs {
                    conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run.as_str().unwrap().into() }],
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None,
                })).await;
                assert_eq!(result["status"], "satisfied");
                invoke(Command::RunGet(crate::protocol::RunTarget { run_id: run.as_str().unwrap().into() })).await["state"].clone()
            };
            let turn_state = async |turn: &Value| invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: turn.as_str().unwrap().into() })).await["state"].clone();
            let thread_get = |thread: &str| Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false, thread_id: Some(thread.into()), display: false });
            let has_slot = async |thread: &str| control.agent_handlers.entries.lock().await.contains_key(&slot(thread));

            // a) Stop during the prompted Turn whose cancelled finish reports pending work.
            let thread = create().await;
            let (key, grant, origin) = begin(&thread).await;
            invoke(Command::RunStop(crate::protocol::RunStopTarget::exact(grant["run_id"].as_str().unwrap().to_owned()))).await;
            assert_eq!(pull(&key, Some(&grant["attempt_id"])).await["kind"], "cancelled");
            assert_eq!(finish(&key, &grant, Outcome::Cancelled, true).await["kind"], "cancelled");
            assert_eq!(run_ended(&grant["run_id"]).await, "stopped");
            assert!(!has_slot(&thread).await, "the work ends with the stopped Run");
            assert_eq!(call(thread_get(&thread), Some(origin)).await.error.unwrap().code, ErrorCode::InvalidArgument);

            // b) Stop during a wake Turn: its cancellation settles first, then the slot retires.
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            let woken = wake_turn(&key, &grant).await;
            invoke(Command::RunStop(crate::protocol::RunStopTarget::exact(grant["run_id"].as_str().unwrap().to_owned()))).await;
            assert_eq!(pull(&key, Some(&woken["attempt_id"])).await["kind"], "cancelled");
            assert_eq!(finish(&key, &woken, Outcome::Cancelled, false).await["kind"], "cancelled");
            assert_eq!(run_ended(&grant["run_id"]).await, "stopped");
            assert_eq!(turn_state(&woken["turn_id"]).await, "stopped");
            assert!(!has_slot(&thread).await);

            // c) A person's send commits first while work is pending: the prompted Turn wins.
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            assert_eq!(finish(&key, &grant, Outcome::Completed, true).await["kind"], "reported");
            let sent = invoke(message(&thread, "person first")).await;
            assert_eq!(sent["run_id"], grant["run_id"]);
            assert_eq!(start(&key).await, json!({"kind":"refused","reason":"turn_active"}));
            let prompted = pull(&key, None).await;
            assert_eq!(prompted["trigger"], "input");
            assert_eq!(prompted["turn_id"], sent["turn_id"]);
            assert_eq!(finish(&key, &prompted, Outcome::Completed, false).await["kind"], "reported");
            assert_eq!(run_ended(&grant["run_id"]).await, "completed");

            // d) Handler exit while pending: the Run completes.
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            assert_eq!(finish(&key, &grant, Outcome::Completed, true).await["kind"], "reported");
            control.agent_handlers.entries.lock().await[&slot(&thread)].handle.stop();
            assert_eq!(run_ended(&grant["run_id"]).await, "completed");
            // Connection change while pending: the slot retires and the Run completes.
            let thread = create().await;
            let (key, grant, origin) = begin(&thread).await;
            assert_eq!(finish(&key, &grant, Outcome::Completed, true).await["kind"], "reported");
            control.retire_agent_connection_slot("fixture", &thread, i64::MAX).await;
            assert_eq!(run_ended(&grant["run_id"]).await, "completed");
            assert!(!has_slot(&thread).await);
            assert_eq!(call(thread_get(&thread), Some(origin)).await.error.unwrap().code, ErrorCode::InvalidArgument);

            // e) Interrupt of a wake Turn keeps the Run and the origin; between
            // Turns the origin reads but cannot act. Calls in a wake Turn are
            // attributed to that Turn.
            let thread = create().await;
            let (key, grant, origin) = begin(&thread).await;
            let woken = wake_turn(&key, &grant).await;
            let attributed = control.validate_origin(&Some(origin.clone()), false).await.unwrap().unwrap();
            assert_eq!(attributed.turn_id, woken["turn_id"]);
            assert_eq!(attributed.run_id, grant["run_id"]);
            assert_eq!(invoke(Command::TurnInterrupt(crate::protocol::TurnTarget { turn_id: woken["turn_id"].as_str().unwrap().into() })).await["requested"], true);
            assert_eq!(pull(&key, Some(&woken["attempt_id"])).await["kind"], "cancelled");
            assert_eq!(finish(&key, &woken, Outcome::Cancelled, true).await["kind"], "cancelled");
            assert_eq!(turn_state(&woken["turn_id"]).await, "stopped");
            let read = call(thread_get(&thread), Some(origin.clone())).await;
            assert!(read.ok, "{:?}", read.error);
            let act = call(message(&thread, "not between Turns"), Some(origin)).await;
            assert_eq!(act.error.unwrap().code, ErrorCode::InvalidState);
            assert_eq!(invoke(Command::AgentBackgroundReport(BackgroundReportArgs { handler: key.clone(), pending: false })).await["kind"], "recorded");
            assert_eq!(run_ended(&grant["run_id"]).await, "completed");

            // f) A failed wake Turn settles failed; it never waits for recovery.
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            let woken = wake_turn(&key, &grant).await;
            assert_eq!(finish(&key, &woken, Outcome::Failed, false).await["kind"], "reported");
            assert_eq!(run_ended(&grant["run_id"]).await, "completed");
            assert_eq!(turn_state(&woken["turn_id"]).await, "failed");
            // A wake Turn that hits a limit with a future reset still settles failed, never
            // parks, so its reason promises no resume (#737).
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            let woken = wake_turn(&key, &grant).await;
            assert_eq!(invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: woken["attempt_id"].as_str().unwrap().into(), outcome: Outcome::Failed,
                failure_reason: Some(shellboy_protocol::agent::AgentFailureReason::UsageLimit { resets_at: Some(chrono::Utc::now().timestamp() + 3600) }),
                usage: None, reported_selection: None, context: None, background_pending: false,
            })).await["kind"], "reported");
            assert_eq!(turn_state(&woken["turn_id"]).await, "failed");
            let turn = woken["turn_id"].as_str().unwrap().to_owned();
            let saved: String = owner.db.call(move |db| Ok(db.query_row("SELECT recovery_reason_json FROM turn WHERE id=?1", [turn], |row| row.get(0))?)).await.unwrap();
            let saved: Value = serde_json::from_str(&saved).unwrap();
            assert_eq!(saved["details"]["usage_limit"]["kind"], "usage_limit_reached");
            let hint = saved["hint"].as_str().unwrap();
            assert!(hint.starts_with("Wait until the reported reset") && !hint.contains("retries once"), "{hint}");

            // g) Owner restart while work is pending: handlers end with the owner,
            // and the live Run is stopped by the ordinary owner-stop drain.
            let thread = create().await;
            let (key, grant, _) = begin(&thread).await;
            assert_eq!(finish(&key, &grant, Outcome::Completed, true).await["kind"], "reported");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
            let restarted = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let run = grant["run_id"].as_str().unwrap().to_owned();
            let state: String = restarted.db.call(move |db| Ok(db.query_row("SELECT state FROM run WHERE id=?1", [run], |row| row.get(0))?)).await.unwrap();
            assert_eq!(state, "stopped");
            restarted.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // #759: once shutdown has closed the start gate, the end of the handler that kept a Run
    // live must not complete it, nor drain it before the capture: the Run stays live until
    // `begin_shutdown` cancels the stop token, and its drain stops the wake Turn.
    // Part d) of the test above pins the other side: an exit before the gate closes completes
    // the Run.
    #[tokio::test]
    async fn native_agent_background_that_ends_after_the_start_gate_closed_waits_for_the_stop_token()
     {
        use shellboy_protocol::agent::{FinishArgs, Outcome, TurnStartArgs};
        crate::test_watchdog::watchdog("agent background exit after the start gate closed", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let slot = Slot::turn("fixture", &thread);
            let publication = control.waits.keyed.subscribe([wake(&slot)]);
            let sent = invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.clone()), text: "start a background job".into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            })).await;
            publication.notify.notified().await;
            let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
            assert_eq!(grant["run_id"], sent["run_id"]);
            let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), outcome: Outcome::Completed,
                failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: true,
            })).await;
            assert_eq!(finished["kind"], "reported");
            let (reached, at_cut) = tokio::sync::oneshot::channel();
            let (release, resume) = tokio::sync::oneshot::channel();
            *control.agent_handlers.publication_cut.lock().await = Some(FinishCut {
                thread: thread.clone(), at: FinishCutAt::Published, reached, resume,
            });
            let started = invoke(Command::AgentTurnStart(TurnStartArgs { handler: key })).await;
            assert_eq!(started["kind"], "started");
            at_cut.await.unwrap();
            // The real order: the gate closes at freeze, the handler ends with the shutdown, and
            // only later does `begin_shutdown` cancel the stop token.
            control.shell.close_start_admission();
            let mut exited = control.agent_handlers.entries.lock().await[&slot].completion.clone();
            control.agent_handlers.entries.lock().await[&slot].handle.stop();
            exited.wait_for(Option::is_some).await.unwrap();
            let turn_id = started["turn_id"].as_str().unwrap().to_owned();
            release.send(()).unwrap();
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.begin_shutdown();
            control.shutdown().await.unwrap();
            let state: String = owner.db.call(move |db| Ok(db.query_row("SELECT state FROM turn WHERE id=?1", [turn_id], |row| row.get(0))?)).await.unwrap();
            assert_eq!(state, "stopped", "shutdown must settle the wake, not a pre-grant failure");
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // #768: a Turn parked at the agent's usage limit is kept over a clean owner
    // stop. Its retry grant holds the person's message once and no interruption
    // event, and the message stays accepted while the retry runs.
    #[tokio::test]
    async fn a_kept_agent_turns_retry_grant_holds_its_message_once_and_no_restart_event() {
        use shellboy_protocol::agent::{AgentFailureReason, FinishArgs, Outcome};
        crate::test_watchdog::watchdog("kept agent Turn over an owner restart", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let open = async || {
                let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into()).await.unwrap();
                let control = Control::new(&owner, root.path().into());
                let (rpc, receive) = tokio::sync::mpsc::channel(8);
                let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
                let dispatch = tokio::spawn(control.clone().serve(receive));
                (owner, control, server, dispatch)
            };
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let finish = async |key: &HandlerKey, grant: &Value, outcome, failure_reason| invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), outcome,
                failure_reason, usage: None, reported_selection: None, context: None, background_pending: false,
            })).await;

            let (owner, control, server, dispatch) = open().await;
            control.start().await.unwrap();
            let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let slot = Slot::turn("fixture", &thread);
            let publication = control.waits.keyed.subscribe([wake(&slot)]);
            let sent = invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.clone()), text: "KEPT_AGENT_PROMPT".into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            })).await;
            publication.notify.notified().await;
            let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
            assert_eq!(grant["turn_id"], sent["turn_id"]);
            let limit = AgentFailureReason::UsageLimit { resets_at: Some(chrono::Utc::now().timestamp() + 3600) };
            assert_eq!(finish(&key, &grant, Outcome::Failed, Some(limit)).await["kind"], "reported");
            let turn = sent["turn_id"].as_str().unwrap().to_owned();
            assert_eq!(invoke(Command::TurnGet(crate::protocol::TurnTarget { turn_id: turn.clone() })).await["state"], "recovery_wait");

            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            drop(control);
            owner.db.call(move |db| {
                let overdue = chrono::Utc::now().timestamp() - 3600;
                assert_eq!(db.execute("UPDATE turn SET recovery_reason_json=json_set(recovery_reason_json,'$.details.usage_limit.resets_at',?1) WHERE id=?2 AND state='recovery_wait'", rusqlite::params![overdue, turn])?, 1, "the clean stop keeps the parked Turn");
                Ok(())
            }).await.unwrap();
            owner.shutdown().await.unwrap();

            let (owner, control, server, dispatch) = open().await;
            let publication = control.waits.keyed.subscribe([wake(&slot)]);
            control.start().await.unwrap();
            publication.notify.notified().await;
            let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot].token.clone() };
            let retry = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
            assert_eq!(retry["turn_id"], sent["turn_id"]);
            let input = retry["input"].to_string();
            assert_eq!(input.matches("KEPT_AGENT_PROMPT").count(), 1, "{input}");
            for reason in ["previous_instance_interrupted", "app_shutdown"] {
                assert!(!input.contains(reason), "{input}");
            }
            let message = sent["message_id"].as_str().unwrap().to_owned();
            let receipt: String = owner.db.call(move |db| Ok(db.query_row("SELECT state FROM receipt WHERE message_node_id=?1", [message], |row| row.get(0))?)).await.unwrap();
            assert_eq!(receipt, "accepted");
            assert_eq!(finish(&key, &retry, Outcome::Completed, None).await["kind"], "reported");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // #720: the process origin lives with the process and the slot, not the
    // Turn. A retained session's next Turn, in a new Run, acts with it; between
    // Turns it only reads; a process exit or slot retirement revokes it, and
    // each refusal names its own cause.
    #[tokio::test]
    async fn native_agent_process_origin_lives_with_the_process_not_the_turn() {
        use shellboy_protocol::agent::{FinishArgs, Outcome};
        crate::test_watchdog::watchdog("agent process origin lifetime", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let call = async |command, origin| crate::ipc::call(&data, command, None, origin).await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let create = async || invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
            })).await["thread_id"].as_str().unwrap().to_owned();
            let slot = |thread: &str| Slot::turn("fixture", thread);
            let message = |thread: &str, text: &str| Command::MessageSend(crate::protocol::MessageSendArgs {
                human: true, thread_id: Some(thread.into()), text: text.into(), deliver: crate::protocol::Deliver::Next,
                sender_label: None, max_model_requests: None, resume_recovery: false,
            });
            let thread_get = |thread: &str| Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false, thread_id: Some(thread.into()), display: false });
            let has_slot = async |thread: &str| control.agent_handlers.entries.lock().await.contains_key(&slot(thread));
            // A write that names no Thread acts on the calling Thread.
            let tag = |tag: &str| Command::ThreadTag(crate::protocol::ThreadTagArgs { thread_ids: Vec::new(), add: vec![tag.into()], remove: Vec::new() });
            // Send and pull the published Turn on the Thread's one handler.
            let prompt = async |thread: &str, text: &str| {
                let publication = control.waits.keyed.subscribe([wake(&slot(thread))]);
                let sent = invoke(message(thread, text)).await;
                publication.notify.notified().await;
                let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot(thread)].token.clone() };
                let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
                assert_eq!(grant["turn_id"], sent["turn_id"]);
                (key, grant)
            };
            let launch = async |key: &HandlerKey, grant: &Value| {
                let launch_id = owner.operation_epoch.mint();
                let origin = invoke(Command::AgentProcessIssue(ProcessIssueArgs {
                    handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), launch_id: launch_id.clone(),
                })).await;
                (launch_id, serde_json::from_value::<Origin>(origin).unwrap())
            };
            let finish = async |key: &HandlerKey, grant: &Value| invoke(Command::AgentTurnFinish(FinishArgs {
                handler: key.clone(), attempt_id: grant["attempt_id"].as_str().unwrap().into(), outcome: Outcome::Completed,
                failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: false,
            })).await;
            let run_completed = async |run: &Value| {
                let result = invoke(Command::Wait(crate::protocol::WaitArgs {
                    conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run.as_str().unwrap().into() }],
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None,
                })).await;
                assert_eq!(result["status"], "satisfied");
                assert_eq!(invoke(Command::RunGet(crate::protocol::RunTarget { run_id: run.as_str().unwrap().into() })).await["state"], "completed");
            };
            let refusal = |reply: crate::protocol::Response<Value>| {
                let error = reply.error.expect("refused");
                (error.code, error.details.unwrap()["reason"].as_str().unwrap().to_owned(), error.message)
            };

            // The first Turn launches the process; its Run completes and the
            // non-resumable session stays with the Thread.
            let thread = create().await;
            let (key, first) = prompt(&thread, "first prompt").await;
            let (launch_id, origin) = launch(&key, &first).await;
            assert_eq!(finish(&key, &first).await["kind"], "reported");
            run_completed(&first["run_id"]).await;
            assert!(has_slot(&thread).await, "the idle session is retained");

            // Between Turns: reads pass, writes are refused with their own reason.
            let read = call(thread_get(&thread), Some(origin.clone())).await;
            assert!(read.ok, "{:?}", read.error);
            let between = refusal(call(tag("between-turns"), Some(origin.clone())).await);
            assert_eq!((between.0, between.1.as_str()), (ErrorCode::InvalidState, "between_turns"));

            // The second Turn, in a new Run, acts with the launch origin and is
            // attributed to that Run and Turn.
            let (key, second) = prompt(&thread, "second prompt").await;
            assert_ne!(second["run_id"], first["run_id"]);
            let attributed = control.validate_origin(&Some(origin.clone()), false).await.unwrap().unwrap();
            assert_eq!(attributed.run_id, second["run_id"]);
            assert_eq!(attributed.turn_id, second["turn_id"]);
            let tagged = call(tag("second-turn"), Some(origin.clone())).await;
            assert!(tagged.ok, "{:?}", tagged.error);

            // Other causes keep their own reasons.
            let mut other_instance = origin.clone();
            other_instance.instance_id = "another-owner".into();
            let other_instance = refusal(call(thread_get(&thread), Some(other_instance)).await);
            let mut other_thread = origin.clone();
            other_thread.thread_id = create().await;
            let other_thread = refusal(call(thread_get(&thread), Some(other_thread)).await);
            assert_eq!((other_instance.0, other_instance.1.as_str()), (ErrorCode::InvalidArgument, "other_instance"));
            assert_eq!((other_thread.0, other_thread.1.as_str()), (ErrorCode::InvalidArgument, "other_thread"));

            // A process exit report revokes it.
            assert_eq!(finish(&key, &second).await["kind"], "reported");
            assert_eq!(invoke(Command::AgentProcessRetire(ProcessRetireArgs { handler: key.clone(), launch_id })).await["kind"], "retired");
            let revoked = refusal(call(thread_get(&thread), Some(origin)).await);
            assert_eq!((revoked.0, revoked.1.as_str()), (ErrorCode::InvalidArgument, "revoked"));
            let messages = [&between.2, &other_instance.2, &other_thread.2, &revoked.2];
            for (index, message) in messages.iter().enumerate() {
                assert!(messages[index + 1..].iter().all(|other| other != message), "{messages:?}");
            }

            // Slot retirement revokes a retained session's origin.
            let thread = create().await;
            let (key, grant) = prompt(&thread, "retired slot").await;
            let (_, origin) = launch(&key, &grant).await;
            assert_eq!(finish(&key, &grant).await["kind"], "reported");
            run_completed(&grant["run_id"]).await;
            assert!(call(thread_get(&thread), Some(origin.clone())).await.ok);
            control.retire_agent_connection_slot("fixture", &thread, i64::MAX).await;
            assert!(!has_slot(&thread).await);
            let revoked = refusal(call(thread_get(&thread), Some(origin)).await);
            assert_eq!((revoked.0, revoked.1.as_str()), (ErrorCode::InvalidArgument, "revoked"));

            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    // #721: with no connection test since the owner started, the slot's own
    // session report carries its process's handshake, and the idle-slot
    // retirement at Turn end follows it.
    #[tokio::test]
    async fn native_agent_slot_retires_by_its_own_handshake_without_a_connection_test() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, Outcome, SessionUpdate, Update};
        crate::test_watchdog::watchdog("agent handshake capabilities on the slot", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(), "control::agent_handlers::tests::idle_pull_child".into()];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let call = async |command, origin| crate::ipc::call(&data, command, None, origin).await.unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let slot = |thread: &str| Slot::turn("fixture", thread);
            let has_slot = async |thread: &str| control.agent_handlers.entries.lock().await.contains_key(&slot(thread));
            // One prompted Turn whose new process reports `loadSession` from its handshake.
            let turn = async |resume: bool| {
                let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                    agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None,
                })).await["thread_id"].as_str().unwrap().to_owned();
                let publication = control.waits.keyed.subscribe([wake(&slot(&thread))]);
                invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
                    human: true, thread_id: Some(thread.clone()), text: "prompt".into(), deliver: crate::protocol::Deliver::Next,
                    sender_label: None, max_model_requests: None, resume_recovery: false,
                })).await;
                publication.notify.notified().await;
                let key = HandlerKey { connection: "fixture".into(), token: control.agent_handlers.entries.lock().await[&slot(&thread)].token.clone() };
                let grant = invoke(Command::AgentTurnWait(WaitArgs { input: false, handler: key.clone(), attempt_id: None })).await;
                let attempt_id = grant["attempt_id"].as_str().unwrap().to_owned();
                let origin = invoke(Command::AgentProcessIssue(ProcessIssueArgs {
                    handler: key.clone(), attempt_id: attempt_id.clone(), launch_id: owner.operation_epoch.mint(),
                })).await;
                let origin = serde_json::from_value::<Origin>(origin).unwrap();
                assert_eq!(invoke(Command::AgentTurnAppend(AppendArgs {
                    handler: key.clone(), attempt_id: attempt_id.clone(),
                    update: Update::Session {
                        session: SessionUpdate::Fresh { id: format!("session-{resume}") },
                        capabilities: shellboy_protocol::agent::SessionCapabilities { load_session: resume, mid_turn_input: false },
                    },
                })).await["kind"], "accepted");
                assert_eq!(invoke(Command::AgentTurnFinish(FinishArgs {
                    handler: key, attempt_id, outcome: Outcome::Completed,
                    failure_reason: None, usage: None, reported_selection: None, context: None, background_pending: false,
                })).await["kind"], "reported");
                let ended = invoke(Command::Wait(crate::protocol::WaitArgs {
                    conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: grant["run_id"].as_str().unwrap().into() }],
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None,
                })).await;
                assert_eq!(ended["status"], "satisfied");
                (thread, origin)
            };
            let thread_get = |thread: &str| Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false, thread_id: Some(thread.into()), display: false });
            // No connection test ran: the connection's check facts are unknown.
            assert!(control.store.clients.snapshot().agent("fixture").unwrap().capabilities().is_none());

            // A resumable session does not keep its idle slot or process origin.
            let (resumable, origin) = turn(true).await;
            assert!(!has_slot(&resumable).await, "a resumable agent's idle slot retires");
            let refused = call(thread_get(&resumable), Some(origin)).await.error.unwrap();
            assert_eq!(refused.details.unwrap()["reason"], "revoked");

            // A session that cannot be resumed keeps its slot and origin.
            let (retained, origin) = turn(false).await;
            assert!(has_slot(&retained).await, "a non-resumable live session is kept");
            assert!(call(thread_get(&retained), Some(origin)).await.ok);

            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[test]
    fn exit_before_check_child() {
        if std::env::var_os("SHELLBOY_AGENT_HANDLER_TOKEN").is_some() {
            eprintln!("fixture stderr must not appear in the report");
            std::process::exit(17);
        }
    }

    // A handler that runs `script` under `sh` and exits: the Turn it ends saves
    // the handler's exit with the bounded stderr tail (#733).
    #[cfg(unix)]
    async fn handler_exit_details(script: &str) -> Value {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let data = root.path().join("data");
        let argv = ["/bin/sh", "-c", script];
        std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        let invoke = async |command| {
            let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
            reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
        };
        let thread = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }))
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let sent = invoke(Command::MessageSend(crate::protocol::MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: true,
            sender_label: None,
            deliver: crate::protocol::Deliver::Next,
            thread_id: Some(thread),
            text: "crash".into(),
        }))
        .await;
        let waited = invoke(Command::Wait(crate::protocol::WaitArgs {
            conditions: vec![crate::protocol::WaitCondition::RunEnded {
                run_id: sent["run_id"].as_str().unwrap().into(),
            }],
            timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
            settlement_cursor: None,
        }))
        .await;
        assert_eq!(waited["status"], "recovery_wait");
        let turn = invoke(Command::TurnGet(crate::protocol::TurnTarget {
            turn_id: sent["turn_id"].as_str().unwrap().into(),
        }))
        .await;
        let details = turn["context"]["recovery_reason"]["details"]["agent_stop"].clone();
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        details
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn handler_exit_keeps_its_stderr_with_the_turn_failure() {
        crate::test_watchdog::watchdog("handler exit stderr", async {
            assert_eq!(
                handler_exit_details("echo 'usage limit reached' >&2; echo 'try again at 5pm' >&2; exit 1").await,
                json!({"kind":"handler_exited","exit_code":1,"exit_signal":null,"stderr_tail":"usage limit reached\ntry again at 5pm"})
            );
        }).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn handler_exit_without_stderr_records_only_the_status() {
        crate::test_watchdog::watchdog("handler exit without stderr", async {
            assert_eq!(
                handler_exit_details("echo only stdout; exit 3").await,
                json!({"kind":"handler_exited","exit_code":3,"exit_signal":null})
            );
        })
        .await
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn handler_exit_keeps_only_the_bounded_end_of_large_stderr() {
        crate::test_watchdog::watchdog("handler exit large stderr", async {
            let details = handler_exit_details(
                "i=0; while [ $i -lt 3000 ]; do echo \"line $i\" >&2; i=$((i+1)); done; exit 1",
            )
            .await;
            assert_eq!(details["stderr_truncated"], true);
            let tail = details["stderr_tail"].as_str().unwrap();
            assert!(tail.len() <= super::super::handler_stderr::TAIL_BYTES);
            assert!(tail.ends_with("line 2999"));
            // Whole lines only: the cut never leaves a partial first line.
            assert!(
                tail.lines()
                    .all(|line| line.starts_with("line ") && line[5..].parse::<u32>().is_ok())
            );
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn native_check_reports_typed_launch_failures_without_argv_or_stderr() {
        crate::test_watchdog::watchdog("typed agent launch failures over native IPC", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let missing = root.path().join("missing.exe");
            let denied = root.path().join("denied.exe");
            std::fs::write(&denied, "not an executable").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
            let missing_path = format!("shellboy-missing-agent-{}", uuid::Uuid::new_v4());
            let test_exe = std::env::current_exe().unwrap();
            let cases = [
                (
                    "missing",
                    vec![missing.to_str().unwrap(), "private argv fixture"],
                    LaunchFailure::NotFound,
                ),
                (
                    "missing_path",
                    vec![&missing_path, "private argv fixture"],
                    LaunchFailure::NotFound,
                ),
                (
                    "denied",
                    vec![denied.to_str().unwrap(), "private argv fixture"],
                    LaunchFailure::NotExecutable,
                ),
                (
                    "exited",
                    vec![
                        test_exe.to_str().unwrap(),
                        "--exact",
                        "control::agent_handlers::tests::exit_before_check_child",
                        "--nocapture",
                    ],
                    LaunchFailure::Exited {
                        code: Some(17),
                        signal: None,
                    },
                ),
            ];
            let config_body: String = cases
                .iter()
                .map(|(name, argv, _)| {
                    format!(
                        "[connections.{name}]\nkind='agent'\nhandler.command={}\n",
                        serde_json::to_string(argv).unwrap()
                    )
                })
                .collect();
            std::fs::write(&config, config_body).unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
                .await
                .unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            for (name, _, expected) in cases {
                let check = || {
                    Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                        connection: Some(name.into()),
                        ..Default::default()
                    })
                };
                let reply = crate::ipc::call(&data, check(), None, None).await.unwrap();
                let report = reply.result.unwrap_or_else(|| panic!("{:?}", reply.error));
                assert_eq!(report["stage"], "handshake");
                assert_eq!(report["launchable"], false);
                assert_eq!(
                    serde_json::from_value::<LaunchFailure>(report["launch_failure"].clone())
                        .unwrap(),
                    expected
                );
                assert!(!report.to_string().contains("private argv fixture"));
                assert!(!report.to_string().contains("fixture stderr"));
                control.store.operation_epoch.roll();
                let replay = crate::ipc::call(&data, check(), Some(reply.operation_id), None)
                    .await
                    .unwrap();
                assert_eq!(replay.result.unwrap(), report);
            }
            let reply_check = || {
                Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                    connection: Some("missing".into()),
                    try_reply: true,
                    ..Default::default()
                })
            };
            let refusal = crate::ipc::call(&data, reply_check(), None, None)
                .await
                .unwrap();
            let expected = refusal.error.unwrap();
            assert_eq!(expected.code, ErrorCode::IoFailed);
            assert_eq!(
                expected.details.as_ref().unwrap()["launch_failure"],
                json!(LaunchFailure::NotFound)
            );
            control.store.operation_epoch.roll();
            let replay = crate::ipc::call(&data, reply_check(), Some(refusal.operation_id), None)
                .await
                .unwrap();
            assert_eq!(
                serde_json::to_value(replay.error.unwrap()).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn check_settlement_precedes_generation_replacement() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::test_watchdog::watchdog("Check settlement across a config generation", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let mut argv = vec![std::env::current_exe().unwrap().into_os_string().into_string().unwrap(), "--exact".into(), CHILD.into()];
            let write_config = |argv: &[String]| std::fs::write(&config, format!(
                "default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(argv).unwrap()
            )).unwrap();
            write_config(&argv);
            let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            std::fs::write(data.join("check-rendezvous"), listener.local_addr().unwrap().to_string()).unwrap();
            let invoke = async |command| {
                let reply = crate::ipc::call(&data, command, None, None).await.unwrap();
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let check = || Command::ConnectionTest(crate::protocol::ConnectionTestArgs { connection: Some("fixture".into()), ..Default::default() });
            let predecessor = tokio::spawn({
                let data = data.clone();
                let command = check();
                async move { crate::ipc::call(&data, command, None, None).await.unwrap() }
            });
            let (mut first_gate, _) = listener.accept().await.unwrap();
            assert_eq!(first_gate.read_u8().await.unwrap(), b'g');
            argv.push("--nocapture".into());
            write_config(&argv);
            let hash = invoke(Command::ConfigGet(crate::protocol::ConfigGetArgs {})).await["file"]["content_hash"].as_str().unwrap().to_owned();
            invoke(Command::ConfigAdopt(crate::protocol::ConfigAdoptArgs { expected_hash: hash })).await;
            let (waiting, at_settlement) = tokio::sync::oneshot::channel();
            *control.agent_handlers.check_waiting.lock().await = Some(waiting);
            let successor = tokio::spawn({
                let data = data.clone();
                let command = check();
                async move { crate::ipc::call(&data, command, None, None).await.unwrap() }
            });
            at_settlement.await.unwrap();
            first_gate.write_all(b"x").await.unwrap();
            let first = predecessor.await.unwrap().result.unwrap();
            assert_eq!(first["disposition"], "reported", "{first}");
            let (mut second_gate, _) = listener.accept().await.unwrap();
            assert_eq!(second_gate.read_u8().await.unwrap(), b'g');
            second_gate.write_all(b"x").await.unwrap();
            let second = successor.await.unwrap().result.unwrap();
            assert_eq!(second["disposition"], "reported", "{second}");
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn explicit_check_launches_and_next_use_replaces_reaped_handler() {
        crate::test_watchdog::watchdog("agent check over native IPC", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [
                std::env::current_exe()
                    .unwrap()
                    .into_os_string()
                    .into_string()
                    .unwrap(),
                "--exact".into(),
                CHILD.into(),
            ];
            std::fs::write(
                &config,
                format!(
                    "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n[connections.model]\nbase_url='http://127.0.0.1:1/v1'\napi_key_env='PATH'\n",
                    serde_json::to_string(&argv).unwrap()
                ),
            )
            .unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
                .await
                .unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            let invoke = |command| crate::ipc::call(&data, command, None, None);
            let read_hash = || async {
                invoke(Command::ConfigGet(crate::protocol::ConfigGetArgs {})).await.unwrap().result.unwrap()
                    ["file"]["content_hash"].as_str().unwrap().to_owned()
            };
            let observed = read_hash().await;
            let stored = invoke(Command::CredentialsSet(crate::protocol::CredentialsSetArgs {
                connection: "model".into(), value: "fixture-key-only".into(),
            })).await.unwrap();
            assert!(stored.ok);
            let config_path = root.path().join("config.toml");
            let original = std::fs::read_to_string(&config_path).unwrap();
            let (without_model, _) = original.split_once("[connections.model]").unwrap();
            std::fs::write(&config_path, without_model).unwrap();
            let current = read_hash().await;
            assert_ne!(observed, current);
            let guarded_clear = |expected_hash| Command::CredentialsClear(crate::protocol::CredentialsClearArgs {
                connection: "model".into(), expected_hash: Some(expected_hash),
            });
            for command in [false, true].map(|try_reply| Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                connection: Some("fixture".into()), expected_hash: Some(observed.clone()), try_reply, ..Default::default()
            })).into_iter().chain([guarded_clear(observed)]) {
                let response = invoke(command).await.unwrap();
                let error = response.error.unwrap();
                assert_eq!(error.code, ErrorCode::OperationConflict);
                let details = error.details.unwrap();
                assert_eq!(details["reason"], "expected_hash_changed");
                assert_eq!(details["current"], current);
                assert_eq!(details["request_may_have_been_applied"], false);
            }
            let absent = invoke(Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                connection: Some("model".into()), expected_hash: Some(current.clone()), ..Default::default()
            })).await.unwrap().error.unwrap();
            assert_eq!(absent.code, ErrorCode::InvalidArgument);
            let cleared = invoke(guarded_clear(current)).await.unwrap().result.unwrap();
            assert_eq!(cleared["cleared"], true);
            assert_eq!(cleared["key_source"], "none");
            std::fs::write(&config_path, original).unwrap();
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None })).await.unwrap();
            let created = created.result.unwrap_or_else(|| panic!("{:?}", created.error));
            let thread = created["thread_id"].as_str().unwrap().to_owned();
            let other_cwd = root.path().join("other");
            std::fs::create_dir(&other_cwd).unwrap();
            let other_cwd = other_cwd.to_string_lossy().into_owned();
            let set = |connection: &str, model: Option<&str>, cwd: &str, title: &str| invoke(Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                thread_id: Some(thread.clone()), connection: Some(connection.into()), model: model.map(str::to_owned), cwd: Some(cwd.into()), title: Some(title.into()), ..Default::default()
            })));
            let refuse = |response: crate::protocol::Response<Value>, code, reason: &str| {
                let error = response.error.unwrap();
                assert_eq!(error.code, code);
                let details = error.details.unwrap();
                assert_eq!(details["reason"], reason);
                assert_eq!(details["capability"], "cwd_change");
                assert_eq!(details["connection"], "fixture");
            };
            refuse(set("fixture", None, &other_cwd, "must not save").await.unwrap(), ErrorCode::InvalidState, "agent_capabilities_unknown");
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            let catalog = || invoke(Command::ModelList(crate::protocol::ModelListArgs { thread_id: None, connection: Some("fixture".into()) }));
            assert_eq!(catalog().await.unwrap().result.unwrap()["models"], json!([]));
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            let fixture_config = |argv: &[String]| {
                format!(
                    "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n[connections.model]\nbase_url='http://127.0.0.1:1/v1'\n",
                    serde_json::to_string(argv).unwrap()
                )
            };
            let mut previous = None;
            for index in 0..3 {
                let prior_generation = control
                    .store
                    .clients
                    .snapshot()
                    .agent("fixture")
                    .unwrap()
                    .clone();
                match index {
                    1 => {
                        control.store.clients.adopt(&control.store.config);
                        assert!(
                            control
                                .store
                                .clients
                                .snapshot()
                                .agent("fixture")
                                .unwrap()
                                .same_generation(&prior_generation)
                        );
                    }
                    2 => {
                        let replacement = argv
                            .iter()
                            .cloned()
                            .chain(["--nocapture".into()])
                            .collect::<Vec<_>>();
                        let mut changed = (*control.store.config).clone();
                        changed.connections =
                            crate::config::Config::parse(&fixture_config(&replacement))
                                .unwrap()
                                .connections;
                        control.store.clients.adopt(&changed);
                        assert!(
                            !control
                                .store
                                .clients
                                .snapshot()
                                .agent("fixture")
                                .unwrap()
                                .same_generation(&prior_generation)
                        );
                    }
                    _ => {}
                }
                if index == 2 {
                    refuse(set("fixture", None, created["cwd"].as_str().unwrap(), "must not save").await.unwrap(), ErrorCode::InvalidState, "agent_capabilities_unknown");
                }
                if index == 2 {
                    assert_eq!(catalog().await.unwrap().result.unwrap()["models"], json!([]));
                }
                let hash = read_hash().await;
                let check = |try_reply| Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                    connection: Some("fixture".into()), expected_hash: Some(hash.clone()), try_reply, ..Default::default()
                });
                let reply = crate::ipc::call(&data, check(index == 1), None, None).await.unwrap();
                let operation = reply.operation_id;
                let report = reply.result.unwrap_or_else(|| panic!("{:?}", reply.error));
                assert_eq!(report["disposition"], "reported");
                if index == 1 {
                    assert_eq!(report["stage"], "reply");
                    assert_eq!(report["received_reply"], true);
                    assert!(report.get("auth").is_none());
                } else {
                    assert_eq!(report["stage"], "handshake");
                    assert_eq!(report["auth"], "unknown");
                    assert_eq!(report["capabilities"]["cwd_change"], false);
                }
                if index != 1 {
                    let listed = catalog().await.unwrap().result.unwrap();
                    assert_eq!(listed["api"], "agent");
                    assert_eq!(listed["models"], json!(["fixture/fast", "fixture/careful"]));
                    assert_eq!(listed["names"], json!({"fixture/fast": "Fixture Fast"}));
                }
                if index == 0 {
                    refuse(set("fixture", None, &other_cwd, "must not save").await.unwrap(), ErrorCode::InvalidArgument, "agent_capability_unsupported");
                    let switched = set("model", Some("synthetic"), &other_cwd, "model settings").await.unwrap();
                    let switched = switched.result.unwrap_or_else(|| panic!("{:?}", switched.error));
                    assert_eq!(switched["connection"], "model");
                    assert_eq!(switched["model"], "synthetic");
                    assert_eq!(switched["cwd"], other_cwd);
                    refuse(set("fixture", None, created["cwd"].as_str().unwrap(), "must not save").await.unwrap(), ErrorCode::InvalidArgument, "agent_capability_unsupported");
                }
                let (token, completion) = {
                    let entries = control.agent_handlers.entries.lock().await;
                    let handler = &entries[&Slot::check("fixture")];
                    (handler.token.clone(), handler.completion.clone())
                };
                assert_ne!(previous.as_ref(), Some(&token));
                if let Some(old_token) = previous.replace(token) {
                    let old = crate::ipc::call(
                        &data,
                        Command::AgentTurnWait(WaitArgs { input: false,
                            handler: HandlerKey {
                                connection: "fixture".into(),
                                token: old_token,
                            },
                            attempt_id: None,
                        }),
                        None,
                        None,
                    )
                    .await
                    .unwrap();
                    assert_eq!(old.error.unwrap().code, ErrorCode::InvalidState);
                }
                assert!(confirm_cleanup(completion).await);
                if index == 2 {
                    let mut changed = (*control.store.config).clone();
                    changed.connections = crate::config::Config::parse("default_connection='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap().connections;
                    control.store.clients.adopt(&changed);
                    assert!(control.store.clients.snapshot().agent("fixture").is_none());
                }
                control.store.operation_epoch.roll();
                let replay = crate::ipc::call(&data, check(index == 1), Some(operation.clone()), None).await.unwrap();
                assert_eq!(replay.result.unwrap(), report);
                if index == 2 {
                    for changed in [
                        crate::protocol::ConnectionTestArgs { connection: Some("fixture".into()), post_model: Some("must-not-send".into()), ..Default::default() },
                        crate::protocol::ConnectionTestArgs { base_url: Some("http://127.0.0.1:1/v1".into()), api_key: Some("candidate-secret-fixture".into()), ..Default::default() },
                    ] {
                        let refused = crate::ipc::call(&data, Command::ConnectionTest(changed), Some(operation.clone()), None).await.unwrap();
                        assert_eq!(refused.error.unwrap().code, ErrorCode::OperationConflict);
                    }
                    let mut removed = (*control.store.config).clone();
                    removed.connections.remove("fixture");
                    control.store.clients.adopt(&removed);
                    assert_eq!(crate::ipc::call(&data, check(false), Some(operation.clone()), None).await.unwrap().result.unwrap(), report);
                }
                let changed = crate::ipc::call(&data, check(index != 1), Some(operation), None).await.unwrap();
                assert_eq!(changed.error.unwrap().code, ErrorCode::OperationConflict);

            }
            let saved = owner.db.call(move |db| {
                Ok(db.query_row("SELECT profile_id,cwd,title FROM thread WHERE id=?1", [&thread], |r| Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?,r.get::<_, String>(2)?)))?)
            }).await.unwrap();
            assert_eq!(saved, ("model".into(), other_cwd, "model settings".into()));
            let count = owner
                .db
                .call(|db| {
                    Ok(db.query_row("SELECT count(*) FROM turn", [], |row| row.get::<_, i64>(0))?)
                })
                .await
                .unwrap();
            assert_eq!(count, 0);
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }
}
