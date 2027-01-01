//! The ordinary Thread driver owns the granted attempt and its settlement.
use super::*;
use crate::model::http::AgentGeneration;
use shellboy_protocol::agent::{
    AgentFailureReason, AgentStartCause, AgentStartExit, AgentStartStep, AgentStopReason,
    AttemptUsage, ContextOccupancy, Outcome, PolicyDecision, ReportedSelection, SessionUpdate,
    Update,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::OnceLock,
};
use tokio::sync::oneshot;

// Charge only what is open: the text and the calls without a saved pair (#757).
const MAX_HELD_BYTES: usize = 1024 * 1024;

/// Why Core ended a delegated Turn itself, saved with its recovery reason.
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum AgentStop {
    OutputLimit {
        limit_bytes: usize,
    },
    HandlerExited {
        exit_code: Option<i32>,
        exit_signal: Option<i32>,
        /// The handler's last stderr bytes (#733); absent when it wrote none.
        #[serde(skip_serializing_if = "Option::is_none")]
        stderr_tail: Option<String>,
        /// Older stderr was dropped to keep the tail inside its bound.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        stderr_truncated: bool,
    },
}

fn stopped(message: &str, stop: AgentStop) -> ApiError {
    invalid(message).details(json!({ "agent_stop": stop }))
}

#[derive(Clone)]
pub(in crate::control) enum TurnCall {
    Grant(String),
    Append(Update),
    Finish(
        String,
        Outcome,
        Option<AttemptUsage>,
        Option<AgentFailureReason>,
        Option<ReportedSelection>,
        Option<ContextOccupancy>,
        bool,
    ),
}

type Reply = Result<Value, ApiError>;
type Request = (TurnCall, oneshot::Sender<Reply>);

pub(in crate::control) struct TurnLane {
    pub(in crate::control) attempt: String,
    pub(in crate::control) scope: [String; 3],
    pub(in crate::control) admitted: Arc<std::sync::atomic::AtomicBool>,
    pub(in crate::control) pull: Option<String>,
    pub(in crate::control) finished_with_background: bool,
    pub(in crate::control) commands: mpsc::Sender<Request>,
    pub(in crate::control) cancel: CancellationToken,
    pub(in crate::control) terminal: Arc<OnceLock<Arc<Terminal>>>,
}

pub(in crate::control) struct Terminal {
    finish: String,
    result: Value,
}
impl Terminal {
    pub(in crate::control) fn reply(&self, call: TurnCall) -> Reply {
        match call {
            TurnCall::Finish(operation, outcome, usage, reason, selection, context, pending)
                if self.finish
                    == finish_digest(
                        &operation, outcome, usage, &reason, &selection, context, pending,
                    ) =>
            {
                Ok(self.result.clone())
            }
            TurnCall::Append(_) => Ok(json!({"kind":"cancelled"})),
            _ => Err(conflict("Agent finish changed on replay")),
        }
    }
}

pub(in crate::control) async fn call(sender: &mpsc::Sender<Request>, call: TurnCall) -> Reply {
    let (reply, result) = oneshot::channel();
    sender
        .send((call, reply))
        .await
        .map_err(|_| conflict("Agent Turn has retired"))?;
    result
        .await
        .map_err(|_| conflict("Agent Turn has retired"))?
}

fn grant_frame_bytes(pull: &str, grant: &Value) -> Result<usize, ApiError> {
    crate::protocol::encode_frame(&Response::success(pull, grant)).map(|encoded| encoded.len())
}

fn conflict(message: &str) -> ApiError {
    ApiError::new(ErrorCode::OperationConflict, message)
}
fn finish_digest(
    operation: &str,
    outcome: Outcome,
    usage: Option<AttemptUsage>,
    reason: &Option<AgentFailureReason>,
    selection: &Option<ReportedSelection>,
    context: Option<ContextOccupancy>,
    pending: bool,
) -> String {
    let bytes = serde_json::to_vec(&(
        operation, outcome, usage, reason, selection, context, pending,
    ));
    crate::digest::sha256_hex(bytes.expect("serializable agent finish"))
}

/// The message names what the agent's live session offered, up to this many bytes of
/// listing; the saved reason keeps every option within the protocol bounds.
const SELECTION_LIST_BYTES: usize = 600;

fn selection_refused_message(
    field: shellboy_protocol::agent::SelectionField,
    accepted: &[shellboy_protocol::agent::AgentOption],
) -> String {
    use shellboy_protocol::agent::SelectionField;
    let what = match field {
        SelectionField::Model => "model",
        SelectionField::Effort => "effort",
    };
    let mut message = format!("The agent did not accept the selected {what}.");
    if accepted.is_empty() {
        return message;
    }
    message.push_str(" It accepts: ");
    let mut listed = 0;
    let mut bytes = 0;
    for option in accepted {
        let item = match &option.name {
            Some(name) => format!("{} ({name})", option.value),
            None => option.value.clone(),
        };
        if listed > 0 && bytes + item.len() > SELECTION_LIST_BYTES {
            break;
        }
        if listed > 0 {
            message.push_str(", ");
            bytes += 2;
        }
        message.push_str(&item);
        bytes += item.len();
        listed += 1;
    }
    let more = accepted.len() - listed;
    if more > 0 {
        message.push_str(&format!(" and {more} more"));
    }
    message.push('.');
    message
}

fn start_failure_message(step: AgentStartStep, cause: AgentStartCause) -> String {
    let action = match step {
        AgentStartStep::Program => "start the agent program",
        AgentStartStep::Handshake => "complete the agent handshake",
        AgentStartStep::NewSession => "open a new agent session",
        AgentStartStep::LoadSession => "load the saved agent session",
        AgentStartStep::Option => "set an agent option",
        AgentStartStep::Prompt => "send the prompt to the agent",
    };
    let why = match cause {
        AgentStartCause::OsError { code: Some(code) } => format!("OS error {code}"),
        AgentStartCause::OsError { code: None } => "an OS error".into(),
        AgentStartCause::Exited(AgentStartExit::Code { code }) => {
            format!("the agent exited with code {code}")
        }
        AgentStartCause::Exited(AgentStartExit::Signal { signal }) => {
            format!("the agent ended on signal {signal}")
        }
        AgentStartCause::Exited(AgentStartExit::Unknown {}) => "the agent exited".into(),
        AgentStartCause::Closed => "the connection to the agent closed".into(),
        AgentStartCause::AgentError { code } => format!("the agent returned error code {code}"),
        AgentStartCause::InvalidReply => "the agent sent an invalid reply".into(),
        AgentStartCause::UnsupportedVersion => {
            "the agent uses an unsupported protocol version".into()
        }
        AgentStartCause::InvalidSetup => "the agent command or working directory is invalid".into(),
    };
    let session = if step == AgentStartStep::LoadSession {
        " No new session was started."
    } else {
        ""
    };
    format!("Could not {action}: {why}.{session} The message was not given to the agent.")
}

pub(super) fn reported_failure(
    reason: Option<AgentFailureReason>,
    now: chrono::DateTime<chrono::Utc>,
) -> ApiError {
    // A reported reset arms the owner's retry only when it is still ahead (#737); a
    // passed or unknown one is said in the message and leaves the Turn for a person.
    use crate::model::usage_limit::{Reported, classify_reported};
    let reported = match &reason {
        Some(AgentFailureReason::UsageLimit { resets_at }) => {
            Some(classify_reported(*resets_at, now))
        }
        _ => None,
    };
    let message: String = match &reason {
        Some(AgentFailureReason::NotSignedIn) => "The agent is not signed in.".into(),
        Some(AgentFailureReason::SelectionRefused { field, accepted }) => {
            selection_refused_message(*field, accepted)
        }
        Some(AgentFailureReason::SessionResumeFailed) => {
            "The agent could not load the saved session. No new session was started.".into()
        }
        Some(AgentFailureReason::StartFailed { step, cause }) => start_failure_message(*step, *cause),
        Some(AgentFailureReason::AgentExited) => {
            "The agent exited before finishing the Turn.".into()
        }
        Some(AgentFailureReason::Refused) => "The agent refused the request.".into(),
        Some(AgentFailureReason::InputUnsupported) => {
            "The agent cannot accept this Turn's input.".into()
        }
        Some(AgentFailureReason::AgentStopped { stop_reason }) => match *stop_reason {
            AgentStopReason::MaxTokens => "The agent stopped at its output token limit.",
            AgentStopReason::MaxTurnRequests => {
                "The agent stopped at its limit of requests for one Turn."
            }
            AgentStopReason::Refusal => "The agent refused to continue the Turn.",
        }
        .into(),
        Some(AgentFailureReason::AgentError { code }) => {
            format!("The agent returned an error (code {code}).")
        }
        Some(AgentFailureReason::UsageLimit { .. }) => match reported {
            Some(Reported::Ahead(fact)) => format!(
                "The agent's usage limit was reached; it resets at {}.",
                fact.reset_time()
            ),
            Some(Reported::Passed(at)) => format!(
                "The agent's usage limit was reached; the reset it reported ({}) is not in the future, so a retry can work now.",
                at.to_rfc3339()
            ),
            _ => "The agent's usage limit was reached; its reset time is not known, so Core does not resume the Turn by itself.".into(),
        },
        None => "Agent reported an unsuccessful Turn".into(),
    };
    let error = invalid(&message);
    match &reason {
        Some(reason) => {
            let mut details = json!({"agent_failure_reason":reason});
            if let Some(Reported::Ahead(fact)) = reported {
                details["usage_limit"] = crate::model::usage_limit::details(&fact);
            }
            error.details(details)
        }
        None => error,
    }
}

enum StepInput {
    Append(Update),
    Finish,
}

enum StepAdvance {
    Append {
        update: Update,
        held: usize,
        close_text: bool,
    },
    Finish {
        close_text: bool,
        /// A call is still open: after its text is saved the attempt
        /// recovers (#730), and the exit save writes the call (#757).
        open_call: bool,
    },
}

enum StepRefusal {
    Invalid(ApiError),
    Recover(ApiError),
    Storage(ApiError),
}

/// A call without a saved pair. Its result, once it arrived, waits here only
/// behind open text (#757).
struct OpenCall {
    call_id: String,
    item: Value,
    approval: Option<PolicyDecision>,
    result: Option<String>,
    bytes: usize,
    /// Names the call in the live list while it runs (#820).
    live_id: String,
}

impl OpenCall {
    /// The call as its own step: with its result, or, when none arrived, with
    /// Core's typed result, as a native interrupted call has.
    fn step(
        &self,
        attachments: Option<Arc<crate::attachments::PreparedAttachments>>,
    ) -> adoption::DelegatedStep {
        let (status, output) = match &self.result {
            Some(output) => ("completed", output.clone()),
            None => (
                "interrupted",
                json!({"status":"interrupted","result_uncertain":true,"output_complete":false})
                    .to_string(),
            ),
        };
        adoption::DelegatedStep {
            items: vec![self.item.clone()],
            results: vec![adoption::DelegatedToolResult {
                call_id: self.call_id.clone(),
                output,
                status,
            }],
            approvals: self
                .approval
                .map(|decision| BTreeMap::from([(self.call_id.clone(), decision)]))
                .unwrap_or_default(),
            positioned: false,
            attachments,
        }
    }
}

/// What the attempt holds in memory: the open text and the calls without a
/// saved pair: open calls in call order, then calls with a result in the order
/// their results arrived. Only these count toward the bound (#757).
#[derive(Default)]
struct Output {
    text: Option<Value>,
    text_bytes: usize,
    text_chars: u64,
    calls: Vec<OpenCall>,
    held_bytes: usize,
}
impl Output {
    fn call(&self, call_id: &str) -> Option<&OpenCall> {
        self.calls.iter().find(|call| call.call_id == call_id)
    }

    fn waiting_bytes(&self) -> usize {
        self.calls
            .iter()
            .filter(|call| call.result.is_some())
            .map(|call| call.bytes)
            .sum()
    }

    fn plan(&self, input: StepInput) -> Result<StepAdvance, StepRefusal> {
        let StepInput::Append(update) = input else {
            return Ok(StepAdvance::Finish {
                close_text: self.text.is_some(),
                open_call: self.calls.iter().any(|call| call.result.is_none()),
            });
        };
        // A call is open until its pair is saved; a result or an approval for
        // an ID that is not open (unknown, answered or saved) is refused.
        let unanswered =
            |call_id: &str| self.call(call_id).is_some_and(|call| call.result.is_none());
        let valid = match &update {
            Update::Session { .. } | Update::Input { .. } => {
                unreachable!("session observations and mid-turn input bypass output")
            }
            Update::Text { .. } => true,
            Update::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                !call_id.is_empty()
                    && !name.is_empty()
                    && self.call(call_id).is_none()
                    && serde_json::from_str::<Value>(arguments).is_ok()
            }
            Update::ToolApproval { call_id, .. } => {
                unanswered(call_id)
                    && self
                        .call(call_id)
                        .is_some_and(|call| call.approval.is_none())
            }
            Update::ToolResult { call_id, .. } => unanswered(call_id),
        };
        if !valid {
            return Err(StepRefusal::Invalid(ApiError::new(
                ErrorCode::InvalidArgument,
                "Invalid agent tool update",
            )));
        }
        let held = serde_json::to_vec(&update)
            .expect("serializable agent update")
            .len();
        // A call closes open text, which saves the text and the pairs waiting
        // behind it; only their bytes leave memory.
        let close_text = self.text.is_some() && matches!(update, Update::ToolCall { .. });
        let released = if close_text {
            self.text_bytes + self.waiting_bytes()
        } else {
            0
        };
        if (self.held_bytes - released).saturating_add(held) > MAX_HELD_BYTES {
            return Err(StepRefusal::Recover(stopped(
                "Agent output exceeded the open step memory limit",
                AgentStop::OutputLimit {
                    limit_bytes: MAX_HELD_BYTES,
                },
            )));
        }
        Ok(StepAdvance::Append {
            update,
            held,
            close_text,
        })
    }

    fn advance(
        &mut self,
        held: usize,
        update: Update,
        live: Option<&change_clock::LiveTextGuard<'_>>,
    ) {
        match update {
            Update::Session { .. } | Update::Input { .. } => {
                unreachable!("session observations and mid-turn input bypass output")
            }
            Update::Text { delta } => {
                if let Some(live) = live {
                    live.received(std::time::Instant::now());
                    live.record(self.text_chars, &delta, false);
                }
                self.text_chars += delta.chars().count() as u64;
                self.text_bytes += held;
                if let Some(Value::String(text)) = self
                    .text
                    .as_mut()
                    .and_then(|item| item.pointer_mut("/content/0/text"))
                {
                    text.push_str(&delta);
                } else {
                    self.text = Some(
                        json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":delta}]}),
                    );
                }
            }
            Update::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                let item = json!({"type":"function_call","call_id":call_id,"name":name,"arguments":arguments});
                self.calls.push(OpenCall {
                    call_id,
                    item,
                    approval: None,
                    result: None,
                    bytes: held,
                    live_id: id(),
                });
            }
            Update::ToolApproval { call_id, decision } => {
                let call = self
                    .calls
                    .iter_mut()
                    .find(|call| call.call_id == call_id)
                    .expect("validated approval names an open call");
                call.approval = Some(decision);
                call.bytes += held;
            }
            Update::ToolResult { call_id, output } => {
                // The call moves behind the others, so pairs that wait behind
                // text are saved in the order their results arrived (#757).
                let index = self
                    .calls
                    .iter()
                    .position(|call| call.call_id == call_id)
                    .expect("validated result names an open call");
                let mut call = self.calls.remove(index);
                call.result = Some(output);
                call.bytes += held;
                self.calls.push(call);
            }
        }
        self.held_bytes += held;
    }

    /// The open text as its own step; its bytes leave memory.
    fn take_text(&mut self) -> Option<Value> {
        let text = self.text.take()?;
        self.held_bytes -= self.text_bytes;
        self.text_bytes = 0;
        self.text_chars = 0;
        Some(text)
    }

    /// The first call whose result arrived. It stays held until its save
    /// commits, so an exit still sees its real result.
    fn first_pair(&self) -> Option<&OpenCall> {
        self.calls.iter().find(|call| call.result.is_some())
    }

    /// The pair's save committed; it leaves memory.
    fn saved_pair(&mut self, call_id: &str) {
        if let Some(index) = self.calls.iter().position(|call| call.call_id == call_id) {
            self.held_bytes -= self.calls.remove(index).bytes;
        }
    }
}

enum Closed {
    /// The attempt no longer owns the Turn.
    Lost,
    /// The text step's node, when text was open.
    Saved { text: Option<String> },
}

enum TextPosition {
    Reserved,
    NeedsReservation,
}

struct Steps<'a> {
    control: &'a Control,
    snapshot: &'a Snapshot,
    attempt: &'a str,
    output: Output,
    text_position: TextPosition,
    live: change_clock::LiveTextGuard<'a>,
    /// The calls without a result, for clients that ask what runs now (#820).
    live_calls: change_clock::OpenCallsGuard<'a>,
    attachments: Option<Arc<crate::attachments::PreparedAttachments>>,
    /// The text Finish closed: the Turn's answer, even when pairs that waited
    /// behind it are saved after it (#757).
    answer: Option<String>,
}

impl Steps<'_> {
    /// Save one step. None: the attempt no longer owns the Turn.
    async fn settle(
        &mut self,
        step: adoption::DelegatedStep,
    ) -> Result<Option<String>, StepRefusal> {
        let saved =
            adoption::settle_delegated_step(self.control, self.snapshot, self.attempt, step)
                .await
                .map_err(StepRefusal::Storage)?;
        if saved.is_some() {
            self.attachments = None;
            self.text_position = TextPosition::NeedsReservation;
        }
        Ok(saved)
    }

    /// Save the open text as its own step.
    async fn save_text(&mut self) -> Result<Closed, StepRefusal> {
        let Some(text) = self.output.take_text() else {
            return Ok(Closed::Saved { text: None });
        };
        let step = adoption::DelegatedStep {
            items: vec![text],
            results: Vec::new(),
            approvals: BTreeMap::new(),
            positioned: true,
            attachments: self.attachments.clone(),
        };
        Ok(match self.settle(step).await? {
            Some(node) => Closed::Saved { text: Some(node) },
            None => Closed::Lost,
        })
    }

    /// Save the open text, then the pairs that waited behind it. A pair never
    /// takes a painted reply, so the text goes first.
    async fn close_text(&mut self) -> Result<Closed, StepRefusal> {
        let closed = self.save_text().await?;
        if matches!(closed, Closed::Saved { .. }) && !self.save_pairs().await? {
            return Ok(Closed::Lost);
        }
        Ok(closed)
    }

    /// Save each call whose result arrived as its own step, in arrival order.
    async fn save_pairs(&mut self) -> Result<bool, StepRefusal> {
        while let Some(call) = self.output.first_pair() {
            let (step, call_id) = (call.step(self.attachments.clone()), call.call_id.clone());
            if self.settle(step).await?.is_none() {
                return Ok(false);
            }
            self.output.saved_pair(&call_id);
        }
        Ok(true)
    }

    /// Before the lane settles, save what it still holds (#757), in one
    /// transaction: painted text no step saved, kept as commentary with its
    /// reply ended as the fences do, then each pair with its real result, then
    /// each open call with Core's typed result. The settlement tells the
    /// attempt's reason. If the save fails the settlement runs without it.
    async fn leave(&mut self) {
        self.live_calls.clear();
        let (waiting, open): (Vec<_>, Vec<_>) = std::mem::take(&mut self.output.calls)
            .into_iter()
            .partition(|call| call.result.is_some());
        self.output.held_bytes = self.output.text_bytes;
        if waiting.is_empty() && open.is_empty() {
            return;
        }
        let attachments = self.attachments.clone();
        let steps = waiting
            .iter()
            .chain(&open)
            .enumerate()
            .map(|(index, call)| {
                call.step(if index == 0 {
                    attachments.clone()
                } else {
                    None
                })
            })
            .collect();
        // The settlement that follows is the guarantee; this save adds facts.
        if let Ok(true) =
            adoption::save_left_calls(self.control, self.snapshot, self.attempt, steps).await
        {
            self.attachments = None;
        }
    }

    async fn apply(&mut self, input: StepInput) -> Result<bool, StepRefusal> {
        // Before open text closes: its save is no part of a call's time.
        let received_at = chrono::Utc::now();
        match self.output.plan(input)? {
            StepAdvance::Finish {
                close_text,
                open_call,
            } => {
                // The text Finish closes is a step, saved before any pair;
                // results that waited behind it go in the exit save.
                if close_text {
                    match self.save_text().await? {
                        Closed::Lost => return Ok(false),
                        Closed::Saved { text } => self.answer = text,
                    }
                }
                if open_call {
                    return Err(StepRefusal::Recover(invalid(
                        "Agent finished with an open tool call",
                    )));
                }
                Ok(true)
            }
            StepAdvance::Append {
                update,
                held,
                close_text,
            } => {
                if close_text && matches!(self.close_text().await?, Closed::Lost) {
                    return Ok(false);
                }
                // Text is live text, also while a call is open (#757).
                let paint_text = matches!(update, Update::Text { .. });
                if paint_text && matches!(self.text_position, TextPosition::NeedsReservation) {
                    if !reserve_next_text(self.control, self.snapshot, self.attempt)
                        .await
                        .map_err(StepRefusal::Storage)?
                    {
                        return Ok(false);
                    }
                    self.live = self
                        .control
                        .admit_live_stream(&self.snapshot.thread, self.attempt, None)
                        .await;
                    self.text_position = TextPosition::Reserved;
                }
                let called = matches!(update, Update::ToolCall { .. });
                let ended = match &update {
                    Update::ToolResult { call_id, .. } => {
                        self.output.call(call_id).map(|call| call.live_id.clone())
                    }
                    _ => None,
                };
                self.output
                    .advance(held, update, paint_text.then_some(&self.live));
                if called && let Some(call) = self.output.calls.last() {
                    self.live_calls
                        .enter(&call.live_id, &call.item, received_at);
                }
                if let Some(id) = &ended {
                    self.live_calls.leave(id);
                }
                // A result is saved with its call at once, unless open text is
                // still streaming: it then waits for that text to close.
                if ended.is_some() && self.output.text.is_none() {
                    self.save_pairs().await
                } else {
                    Ok(true)
                }
            }
        }
    }
}

/// Join assigned mid-turn messages to the path at once (#730, #757): open text
/// closes first, with the pairs that waited behind it. An open call does not
/// hold them; its pair is saved where its result arrives. False: the attempt
/// no longer owns the Turn.
async fn join_mid_turn_input(
    steps: &mut Steps<'_>,
    joining: &mut VecDeque<(String, String)>,
) -> Result<bool, StepRefusal> {
    while let Some((receipt, node)) = joining.front() {
        if matches!(steps.close_text().await?, Closed::Lost) {
            return Ok(false);
        }
        match adoption::admit_mid_turn_input(steps.control, steps.snapshot, receipt, node)
            .await
            .map_err(StepRefusal::Storage)?
        {
            None => return Ok(false),
            // The ack admitted only joinable input, and nothing earlier in send
            // order changes during a live attempt: a block here is a broken
            // invariant, kept visible in recovery rather than retried per delta.
            Some(false) => {
                return Err(StepRefusal::Recover(invalid(
                    "Joined mid-turn input lost its path admission",
                )));
            }
            Some(true) => {
                joining.pop_front();
            }
        }
    }
    Ok(true)
}

async fn reserve_next_text(
    control: &Control,
    snapshot: &Snapshot,
    attempt: &str,
) -> Result<bool, ApiError> {
    let thread = snapshot.thread.clone();
    let snapshot = snapshot.clone();
    let attempt = attempt.to_owned();
    let clock = control.change_clock.clone();
    let reserved = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            if !live_outcome_generation(&tx, &snapshot)? {
                return Ok(false);
            }
            let position = history::next_reply_position(&tx, &snapshot.thread, 0)?;
            tx.commit()?;
            clock.reserve_positioned_reply(
                &snapshot.thread,
                &snapshot.run,
                &snapshot.turn,
                &attempt,
                id(),
                Some((position, 0)),
            );
            Ok(true)
        })
        .await
        .map_err(storage_error)?;
    if reserved {
        // Readers take the reply's position from History placement; announce
        // it as a native attempt admission does (#670).
        super::publish_attempt_change(control, &thread);
    }
    Ok(reserved)
}

/// How an admitted lane settles, deferred until it has saved what it holds.
type Settle<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), LaneFailure>> + Send + 'a>>;

fn settle_now<'a>(result: Result<(), LaneFailure>) -> Settle<'a> {
    Box::pin(std::future::ready(result))
}

#[derive(serde::Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum SessionMode {
    Continue { id: String },
    Fresh,
    Handoff,
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum SessionCause {
    IdentityChanged,
    NoSaved,
    NotFound,
}

struct SessionGrant {
    saved: Option<String>,
    mode: SessionMode,
    handoff_line: Option<String>,
}

impl SessionGrant {
    fn new(
        saved: Option<String>,
        history: bool,
        thread: &str,
        connection: &str,
        generation: &AgentGeneration,
    ) -> Self {
        let mode = match saved.as_deref() {
            Some(raw) => {
                match crate::config::AgentSession::recover(raw, connection, &generation.definition)
                {
                    Some(id) => SessionMode::Continue { id },
                    None => SessionMode::Handoff,
                }
            }
            None if history => SessionMode::Handoff,
            None => SessionMode::Fresh,
        };
        let handoff_line = (history || matches!(mode, SessionMode::Handoff)).then(|| {
            format!("Read earlier History with `shellboy history window --thread {thread}`, including any compaction summary there. Page History as needed.")
        });
        Self {
            saved,
            mode,
            handoff_line,
        }
    }

    fn notice(&self, update: &SessionUpdate) -> Result<Option<Value>, ApiError> {
        use shellboy_protocol::agent::ResumeUnavailable;
        let (start, cause) = match (&self.mode, update) {
            (SessionMode::Continue { id }, SessionUpdate::Loaded { id: loaded })
                if id == loaded =>
            {
                return Ok(None);
            }
            (SessionMode::Fresh, SessionUpdate::Fresh { .. }) => ("fresh", SessionCause::NoSaved),
            (SessionMode::Handoff, SessionUpdate::Handoff { cause: None, .. }) => (
                "handoff",
                if self.saved.is_some() {
                    SessionCause::IdentityChanged
                } else {
                    SessionCause::NoSaved
                },
            ),
            (
                SessionMode::Continue { id },
                SessionUpdate::Handoff {
                    id: new,
                    cause: Some(ResumeUnavailable::NotFound),
                },
            ) if id != new => ("handoff", SessionCause::NotFound),
            _ => return Err(conflict("Agent session update does not match the grant")),
        };
        Ok(Some(
            json!({"kind":"agent_session_started_fresh","start":start,"cause":cause}),
        ))
    }
}

pub(super) enum DriveOutcome {
    Granted,
    Again,
    Refused(Refusal),
    Failed(ApiError),
}
pub(super) enum Refusal {
    Grant(ApiError),
    HandlerExited(ApiError),
    LaneClosed(ApiError),
    Admission(ApiError),
}
impl Refusal {
    pub(super) fn into_error(self) -> ApiError {
        match self {
            Self::Grant(error)
            | Self::HandlerExited(error)
            | Self::LaneClosed(error)
            | Self::Admission(error) => error,
        }
    }
}
enum LaneFailure {
    Refused(Refusal),
    Failed(ApiError),
}
impl From<ApiError> for LaneFailure {
    fn from(error: ApiError) -> Self {
        Self::Failed(error)
    }
}
fn settle_granted<'a>(
    settle: impl std::future::Future<Output = Result<RecoveryDisposition, ApiError>> + Send + 'a,
) -> Settle<'a> {
    Box::pin(async move { settle.await.map(|_| ()).map_err(Into::into) })
}

/// Whether the path holds History from before this Turn: another Turn's node, a
/// summary, or an imported node. The search ends at the first of these; before it
/// can only be files attached before the first Turn, their spill nodes and this
/// Turn's own nodes (#810).
const PRIOR_HISTORY: &str = "SELECT EXISTS(SELECT 1 FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND (n.turn_id<>?2 OR n.kind='summary' OR n.import_origin_json IS NOT NULL))";

/// This Turn's settled steps in path order, from the Turn's nodes and never
/// from a walk of the path (#810).
const SETTLED_STEPS: &str = "SELECT n.id FROM node n INDEXED BY node_turn CROSS JOIN thread_path p ON p.thread_id=?1 AND p.node_id=n.id WHERE n.turn_id=?2 AND json_extract(n.payload_json,'$.delegated_step')=1 ORDER BY p.ordinal";

/// The grant's `attachments`, with each manifest bound to its entry.
pub(super) fn grant_attachments(
    prepared: &mut crate::attachments::PreparedAttachments,
) -> Vec<Value> {
    prepared.placements_with_manifest_mut().enumerate().map(|(index, (part, manifest))| {
        manifest.api_item_index = Some(index);
        manifest.api_content_index = Some(0);
        json!({"source_node_id":part.source_node_id,"source_element_index":part.source_element_index,"content":part.content})
    }).collect()
}

pub(super) async fn drive(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    cancel: &CancellationToken,
    generation: AgentGeneration,
    instructions: Option<&crate::instructions::CapturedHead>,
) -> DriveOutcome {
    let attempt = id();
    let connection = &snapshot.profile;
    let slot = super::super::agent_handlers::Slot::turn(connection, &snapshot.thread);
    let (send, mut receive) = mpsc::channel(8);
    let terminal = Arc::new(OnceLock::new());
    let mut prepared = match control
        .attachments
        .prepare_at_revision(&snapshot.thread, cancel.clone(), false, snapshot.selection)
        .await
    {
        Ok(mut prepared) => {
            let detached = prepared
                .placements
                .iter()
                .filter(|placement| placement.detached)
                .flat_map(|placement| placement.content.iter().cloned())
                .collect::<Vec<_>>();
            prepared.sent_suffix = [detached, prepared.status_parts()]
                .into_iter()
                .filter(|content| !content.is_empty())
                .map(|content| json!({"role":"developer","content":content}))
                .collect();
            prepared
        }
        Err(error)
            if !error.is_storage_failure()
                && (error.code == ErrorCode::OperationConflict || cancel.is_cancelled()) =>
        {
            return DriveOutcome::Again;
        }
        Err(error) => return DriveOutcome::Refused(Refusal::Grant(error)),
    };
    if snapshot.selected_input.bytes > crate::protocol::MAX_FRAME_BYTES {
        return DriveOutcome::Refused(Refusal::Grant(ApiError::new(
            ErrorCode::InputLimit,
            "Agent Turn input exceeds the assembly limit",
        )));
    }
    let loaded = {
        let thread = snapshot.thread.clone();
        let turn = snapshot.turn.clone();
        let mut bytes = snapshot.selected_input.bytes;
        crate::control::db::read_only(&control.store.database, "AgentTurnGrant", move |db| {
            let session = db.query_row(
                "SELECT backend_session FROM thread WHERE id=?1",
                [&thread],
                |r| r.get::<_, Option<String>>(0),
            )?;
            // The delegated adoption receipt also predates persisted session bindings.
            let history: bool =
                db.query_row(PRIOR_HISTORY, params![thread, turn], |row| row.get(0))?;
            let mut steps = db.prepare(SETTLED_STEPS)?;
            let mut rows = steps.query(params![thread, turn])?;
            let mut settled = Vec::new();
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                bytes = bytes.saturating_add(id.len() + 3);
                if bytes > crate::protocol::MAX_FRAME_BYTES {
                    return Err(ApiError::new(
                        ErrorCode::InputLimit,
                        "Agent Turn grant exceeds the assembly limit",
                    )
                    .into());
                }
                settled.push(id);
            }
            Ok((session, history, settled))
        })
        .await
    };
    let (session, history, input, settled) = match loaded.and_then(|(session, history, settled)| {
        let input = snapshot
            .agent_input
            .as_ref()
            .map(|input| input.published(&prepared))
            .ok_or_else(|| invalid("Agent Turn was prepared without its input"))?;
        Ok((session, history, input, settled))
    }) {
        Ok(loaded) => loaded,
        Err(error) => return DriveOutcome::Refused(Refusal::Grant(error)),
    };
    let session = SessionGrant::new(session, history, &snapshot.thread, connection, &generation);
    let instructions = match super::request::agent_instructions(
        &snapshot.agents,
        instructions,
        session.handoff_line.as_deref(),
    ) {
        Ok(text) => text,
        Err(error) => return DriveOutcome::Refused(Refusal::Grant(error)),
    };
    let attachments = grant_attachments(&mut prepared);
    let prepared = Arc::new(prepared);
    let admitted_grant = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let lane = TurnLane {
        attempt: attempt.clone(),
        scope: [
            snapshot.thread.clone(),
            snapshot.run.clone(),
            snapshot.turn.clone(),
        ],
        admitted: admitted_grant.clone(),
        pull: None,
        finished_with_background: false,
        commands: send,
        cancel: cancel.clone(),
        terminal: terminal.clone(),
    };
    let settings = super::super::agent_handlers::AgentTurnSettings {
        cwd: snapshot.cwd.clone(),
        model: snapshot.model.clone(),
        effort: snapshot.effort.clone(),
    };
    let published = match control
        .publish_agent_turn(
            &slot,
            snapshot.profile_revision,
            generation.clone(),
            lane,
            settings,
            snapshot.agent_wake.as_deref(),
        )
        .await
    {
        Ok(published) => published,
        Err(error) => return DriveOutcome::Refused(Refusal::Grant(error)),
    };
    let (mut completion, mut stderr) = (published.completion, published.stderr);
    let trigger = if snapshot.agent_wake.is_some() {
        "agent"
    } else {
        "input"
    };
    let grant = json!({"kind":"turn","trigger":trigger,"attempt_id":attempt,"thread_id":snapshot.thread,"run_id":snapshot.run,"turn_id":snapshot.turn,"cwd":snapshot.cwd,"session":session.mode,"instructions":instructions,"input":input,"attachments":attachments,"model":snapshot.model,"effort":snapshot.effort,"max_tokens":snapshot.max_tokens,"settled_steps":{"count":settled.len(),"ids":settled}});
    // The native session this Turn runs on; the finish stores its occupancy pair only there (#745).
    let mut session_id = match &session.mode {
        SessionMode::Continue { id } => Some(id.clone()),
        SessionMode::Fresh | SessionMode::Handoff => None,
    };
    let outcome = async {
        let cancellation = || json!({"kind":"cancelled","attempt_id":attempt});
        let mut steps = None;
        let mut interrupted = false;
        let mut session_reported = false;
        // Held messages this lane joined to the Turn (#730), and those still
        // waiting for a step boundary to reach the path.
        let mut mid_turn: Vec<String> = Vec::new();
        let mut joining: VecDeque<(String, String)> = VecDeque::new();
        // Every way out of an admitted lane breaks with its settlement, so the
        // lane saves what it holds first, in this one place (#757).
        let settle: Settle<'_> = loop {
            let (request, reply) = tokio::select! { biased;
                _ = async { let _ = completion.wait_for(Option::is_some).await; } => {
                    if interrupted || cancel.is_cancelled() {
                        let admitted = steps.is_some();
                        break Box::pin(async move { if crate::control::agent_handlers::confirm_cleanup(completion).await { Ok(()) }
                            else if !admitted { Err(LaneFailure::Refused(Refusal::Grant(invalid("Agent cleanup not confirmed")))) }
                            else { fail_turn(control, snapshot, invalid("Agent cleanup not confirmed")).await.map_err(Into::into) } });
                    }
                    let status = completion.borrow().clone();
                    let tail = super::super::handler_stderr::finished(&mut stderr).await.filter(|tail| !tail.text.is_empty());
                    let error = stopped("Agent handler stopped before finishing the Turn", AgentStop::HandlerExited {
                        exit_code: status.as_ref().and_then(|status| status.exit_code),
                        exit_signal: status.as_ref().and_then(|status| status.exit_signal),
                        stderr_truncated: tail.as_ref().is_some_and(|tail| tail.truncated),
                        stderr_tail: tail.map(|tail| tail.text),
                    });
                    if steps.is_none() {
                        break settle_now(Err(LaneFailure::Refused(Refusal::HandlerExited(error))));
                    }
                    break settle_granted(recover(control, snapshot, error, Some(attempt.clone())));
                },
                _ = cancel.cancelled(), if !interrupted => {
                    if steps.is_none() { break settle_now(Ok(())); }
                    interrupted = true;
                    control.waits.keyed.publish([super::super::agent_handlers::wake(&slot)]);
                    continue;
                },
                request = receive.recv() => match request {
                    Some(request) => request,
                    // An admitted attempt still settles (#757).
                    None if steps.is_some() => break settle_granted(recover(control, snapshot, invalid("Agent Turn lane retired"), Some(attempt.clone()))),
                    None => break settle_now(Err(LaneFailure::Refused(Refusal::LaneClosed(invalid("Agent Turn lane retired"))))),
                },
            };
            let result = match request {
                TurnCall::Grant(pull) => {
                    if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if steps.is_some() {
                        Ok(grant.clone())
                    } else {
                        #[cfg(test)]
                        control.pause_before_first_agent_grant(&snapshot.thread).await;
                        let _config = control.config_write.lock().await;
                        if let Err(error) = control.require_agent_generation(connection, &generation) {
                            let _ = reply.send(Err(error.clone()));
                            return Err(LaneFailure::Refused(Refusal::Grant(error)));
                        }
                        let bytes = match grant_frame_bytes(&pull, &grant) {
                            Ok(bytes) => bytes,
                            Err(error) => {
                                let _ = reply.send(Err(error.clone()));
                                return Err(LaneFailure::Refused(Refusal::Grant(error)));
                            }
                        };
                        let admitted = admit_attempt_with_digest(
                            control,
                            snapshot,
                            &attempt,
                            prepared.clone(),
                            bytes as u64,
                            0,
                            None,
                        )
                        .await;
                        match admitted {
                            Ok(AttemptAdmission::Admitted) => {}
                            Ok(AttemptAdmission::NotAdmitted | AttemptAdmission::NoticeOnlySettled) => {
                                let _ = reply.send(Ok(cancellation()));
                                return Ok(());
                            }
                            Err(error) => {
                                let _ = reply.send(Err(error.clone()));
                                return Err(LaneFailure::Refused(Refusal::Admission(error)));
                            }
                        }
                        let boundary = snapshot
                            .agent_input
                            .as_ref()
                            .and_then(|input| input.selected_tail.as_deref());
                        steps = Some(Steps {
                            control, snapshot, attempt: &attempt,
                            output: Output::default(), text_position: TextPosition::Reserved,
                            answer: None,
                            live: control.admit_live_stream(&snapshot.thread, &attempt, boundary).await,
                            live_calls: control.change_clock.open_calls(&snapshot.thread, &attempt),
                            attachments: Some(prepared.clone()),
                        });
                        admitted_grant.store(true, std::sync::atomic::Ordering::Release);
                        // An attempt wait reads the admission: publish its wake (#730).
                        control.waits.keyed.publish([super::super::agent_handlers::wake(&slot)]);
                        Ok(grant.clone())
                    }
                }
                TurnCall::Append(Update::Session { session: update, capabilities }) => {
                    if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if steps.is_none() || session_reported {
                        Err(conflict("Agent Turn is not accepting a session update"))
                    } else {
                        match session.notice(&update) {
                            Err(error) => Err(error),
                            Ok(notice) => {
                                let _config = control.config_write.lock().await;
                                match control.require_agent_generation(connection, &generation) {
                                    Err(error) => Err(error),
                                    Ok(()) => {
                                        let write = notice.map(|notice| {
                                            let binding = crate::config::AgentSession::bind(connection, &generation.definition, update.id().to_owned());
                                            (binding, notice)
                                        });
                                        match adoption::append_agent_session(control, snapshot, &attempt, session.saved.clone(), write).await {
                                            Ok(true) => {
                                                session_reported = true;
                                                session_id = Some(update.id().to_owned());
                                                control.record_agent_session(&slot, &attempt, update.id(), capabilities).await;
                                                Ok(json!({"kind":"accepted"}))
                                            }
                                            Ok(false) => Ok(cancellation()),
                                            Err(error) => { let _ = reply.send(Err(error.clone())); break settle_now(Err(error.into())); }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                TurnCall::Append(Update::Input { message_ids }) => {
                    if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if let Some(steps) = &mut steps {
                        // A repeated ack of messages this lane already joined is accepted again.
                        let known = message_ids.iter().take_while(|id| mid_turn.contains(id)).count();
                        let fresh = message_ids[known..].to_vec();
                        if message_ids.is_empty() || fresh.iter().any(|id| mid_turn.contains(id)) {
                            Err(ApiError::new(ErrorCode::InvalidArgument, "Mid-turn input must be the earliest held messages, in send order"))
                        } else if fresh.is_empty() {
                            Ok(json!({"kind":"accepted"}))
                        } else if !control.agent_session_mid_turn_input(&slot).await {
                            Err(conflict("This agent session did not declare mid-turn input"))
                        } else {
                            match adoption::assign_mid_turn_input(control, snapshot, fresh.clone()).await {
                                Ok(Some(assigned)) => {
                                    mid_turn.extend(fresh);
                                    joining.extend(assigned);
                                    match join_mid_turn_input(steps, &mut joining).await {
                                        Ok(true) => Ok(json!({"kind":"accepted"})),
                                        Ok(false) => { let _ = reply.send(Ok(cancellation())); break settle_now(Ok(())); }
                                        Err(StepRefusal::Invalid(error)) => Err(error),
                                        Err(StepRefusal::Recover(error)) => {
                                            let _ = reply.send(Err(error.clone()));
                                            break settle_granted(recover(control, snapshot, error, Some(attempt.clone())));
                                        }
                                        Err(StepRefusal::Storage(error)) => break settle_now(Err(error.into())),
                                    }
                                }
                                Ok(None) => { let _ = reply.send(Ok(cancellation())); break settle_now(Ok(())); }
                                Err(error) => Err(error),
                            }
                        }
                    } else {
                        Err(conflict("Agent Turn is not admitted"))
                    }
                }
                TurnCall::Append(update) => {
                    if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if let Some(steps) = &mut steps {
                        let applied = match steps.apply(StepInput::Append(update)).await {
                            Ok(true) if !joining.is_empty() => join_mid_turn_input(steps, &mut joining).await,
                            other => other,
                        };
                        match applied {
                            Ok(true) => Ok(json!({"kind":"accepted"})),
                            Ok(false) => { let _ = reply.send(Ok(cancellation())); break settle_now(Ok(())); }
                            Err(StepRefusal::Invalid(error)) => Err(error),
                            Err(StepRefusal::Recover(error)) => {
                                let _ = reply.send(Err(error.clone()));
                                break settle_granted(recover(control, snapshot, error, Some(attempt.clone())));
                            }
                            Err(StepRefusal::Storage(error)) => break settle_now(Err(error.into())),
                        }
                    } else {
                        Err(conflict("Agent Turn is not admitted"))
                    }
                }
                TurnCall::Finish(operation, outcome, usage, reason, selection, context, pending) => {
                    let Some(steps) = &mut steps else {
                        let _ = reply.send(Err(conflict("Agent Turn is not admitted")));
                        continue;
                    };
                    let background = control.agent_background_revision(&slot, &attempt).await.map(|revision| (revision, pending));
                    let fingerprint = finish_digest(&operation, outcome, usage, &reason, &selection, context, pending);
                    if let (Some(context), Some(id)) = (context, &session_id)
                        && let Err(error) = adoption::save_agent_context(control, snapshot, connection, &generation.definition, id, context).await
                    {
                        break settle_now(Err(error.into()));
                    }
                    if cancel.is_cancelled() {
                        if outcome != Outcome::Cancelled {
                            Ok(cancellation())
                        } else {
                            let (attempt, terminal) = (attempt.clone(), terminal.clone());
                            let slot_ref = &slot;
                            break Box::pin(async move {
                                let cancelled = json!({"kind":"cancelled","attempt_id":attempt});
                                let report = || state::CancelledAgentAttempt {
                                    attempt: attempt.clone(), turn: snapshot.turn.clone(),
                                    generation: snapshot.generation, usage: usage.map(Into::into), reported_selection: selection.clone(),
                                };
                                let background = match super::super::turn_interrupt::acknowledge_with_report(control, &snapshot.thread, &snapshot.run, Some(report())).await? {
                                    super::super::turn_interrupt::CancellationSettlement::Interrupted => background,
                                    super::super::turn_interrupt::CancellationSettlement::RunStopping => {
                                        try_drain_and_stop(control, &snapshot.run, Some(&snapshot.thread), Some(report()), pending.then_some(slot_ref)).await.map_err(storage_error)?;
                                        None
                                    }
                                    super::super::turn_interrupt::CancellationSettlement::NotOwned => {
                                        return Err(conflict("No ordinary cancellation owns this attempt").into());
                                    }
                                };
                                control.publish_agent_finish(slot_ref, &attempt, (background, selection.as_ref()), &terminal, Terminal { finish: fingerprint, result: cancelled.clone() }).await;
                                let _ = reply.send(Ok(cancelled));
                                Ok(())
                            });
                        }
                    } else if outcome != Outcome::Completed {
                        let (attempt, terminal) = (attempt.clone(), terminal.clone());
                        let slot_ref = &slot;
                        break Box::pin(async move {
                            let error = reported_failure(reason.clone(), chrono::Utc::now());
                            if recover_with_observation(control, snapshot, error, Some(attempt.clone()), None, Vec::new(), Some(AgentFailureReport { usage: usage.map(Into::into), reason: reason.clone(), reported_selection: selection.clone() })).await? == RecoveryDisposition::Stale {
                                let _ = reply.send(Ok(json!({"kind":"cancelled","attempt_id":attempt})));
                                return Ok(());
                            }
                            let result = json!({"kind":"reported"});
                            control.publish_agent_finish(slot_ref, &attempt, (background, selection.as_ref()), &terminal, Terminal { finish: fingerprint, result: result.clone() }).await;
                            let _ = reply.send(Ok(result));
                            Ok(())
                        });
                    } else {
                        let _config = control.config_write.lock().await;
                        // An obsolete completion is not accepted, and the
                        // admitted attempt still settles (#757).
                        if let Err(error) = control.require_agent_generation(connection, &generation) {
                            let _ = reply.send(Err(error.clone()));
                            break settle_granted(recover(control, snapshot, error, Some(attempt.clone())));
                        }
                        // A finish with a call open recovers (#730); the lane saves
                        // that call first (#757).
                        match steps.apply(StepInput::Finish).await {
                            Ok(true) => {}
                            Ok(false) => { let _ = reply.send(Ok(cancellation())); break settle_now(Ok(())); }
                            Err(StepRefusal::Invalid(_)) => unreachable!(),
                            Err(StepRefusal::Recover(error)) => {
                                let _ = reply.send(Err(error.clone()));
                                break settle_granted(recover(control, snapshot, error, Some(attempt.clone())));
                            }
                            Err(StepRefusal::Storage(error)) => break settle_now(Err(error.into())),
                        }
                        steps.leave().await;
                        let mut raw = json!({"id":attempt,"status":"completed","output":[]});
                        if let Some(usage) = usage {
                            raw["usage"] = crate::usage::StandardUsage::from(usage).to_value();
                        }
                        let finish = adoption::DelegatedFinish {
                            operation: operation.clone(),
                            reported_selection: selection.clone(),
                        };
                        match adoption::finish_delegated_steps(control, snapshot, &attempt, finish, raw, steps.attachments.clone(), steps.answer.clone()).await
                        {
                            Ok(true) => {
                                let result = json!({"kind":"reported"});
                                control.publish_agent_finish(&slot, &attempt, (background, selection.as_ref()), &terminal, Terminal { finish: fingerprint, result: result.clone() }).await;
                                let _ = reply.send(Ok(result));
                                break settle_now(Ok(()));
                            }
                            Ok(false) => Ok(cancellation()),
                            Err(error) => Err(error),
                        }
                    }
                }
            };
            let _ = reply.send(result);
        };
        if let Some(steps) = &mut steps {
            steps.leave().await;
        }
        settle.await
    }.await;
    control
        .retire_agent_turn(&slot, &attempt, &snapshot.run)
        .await;
    let admitted = admitted_grant.load(std::sync::atomic::Ordering::Acquire);
    match outcome {
        Ok(()) if admitted => DriveOutcome::Granted,
        Ok(()) => DriveOutcome::Again,
        Err(LaneFailure::Refused(refusal)) => DriveOutcome::Refused(refusal),
        Err(LaneFailure::Failed(error)) => DriveOutcome::Failed(error),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_budget_is_the_native_response_with_the_actual_pull_id() {
        let pull = "pull\"\n";
        let grant = |len| json!({"kind":"turn","input":[{"text":"a".repeat(len)}]});
        let overhead = grant_frame_bytes(pull, &grant(0)).unwrap();
        let remaining = crate::protocol::MAX_FRAME_BYTES - overhead;
        let full = grant(remaining);
        assert_eq!(
            grant_frame_bytes(pull, &full).unwrap(),
            crate::protocol::MAX_FRAME_BYTES
        );
        assert_eq!(
            grant_frame_bytes("longer-id!!", &full).unwrap_err().code,
            ErrorCode::InputLimit
        );
        assert_eq!(
            grant_frame_bytes(pull, &grant(remaining + 1))
                .unwrap_err()
                .code,
            ErrorCode::InputLimit
        );
    }

    #[test]
    fn settled_steps_are_this_turns_in_path_order() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','0');
             INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','0');
             INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('old','t','r','completed','0'),('now','t','r','completed','1');",
        )
        .unwrap();
        let tx = db.transaction().unwrap();
        for (id, turn) in [("earlier", "old"), ("z-first", "now"), ("a-second", "now")] {
            let step = json!({"output":[],"delegated_step":true});
            crate::history::append_node(&tx, "t", id, Some(turn), "assistant_response", &step, "0")
                .unwrap();
        }
        tx.commit().unwrap();
        let steps = db
            .prepare(SETTLED_STEPS)
            .unwrap()
            .query_map(["t", "now"], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<String>, _>>()
            .unwrap();
        assert_eq!(steps, ["z-first", "a-second"]);
    }

    /// Only an ahead reset is saved as a fact the owner can arm; which reset is
    /// ahead is decided in `usage_limit::tests::a_reported_reset_is_ahead_passed_or_unknown`.
    #[test]
    fn an_unknown_or_passed_agent_reset_saves_no_usage_limit_fact() {
        let at = chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap();
        for resets_at in [
            None,
            Some(at.timestamp() - 1),
            Some(at.timestamp()),
            Some(0),
            Some(i64::MAX),
        ] {
            let error = reported_failure(Some(AgentFailureReason::UsageLimit { resets_at }), at);
            assert!(
                error.details.unwrap().get("usage_limit").is_none(),
                "{resets_at:?}"
            );
        }
    }

    #[test]
    fn a_refused_selection_names_what_fits_and_saves_every_option() {
        use shellboy_protocol::agent::{AgentOption, SelectionField};
        let option = |n: usize, name: Option<&str>| AgentOption {
            value: format!("model-{n:03}"),
            name: name.map(str::to_owned),
        };
        let reason = |accepted| AgentFailureReason::SelectionRefused {
            field: SelectionField::Model,
            accepted,
        };
        let now = chrono::Utc::now();

        let named = reported_failure(
            Some(reason(vec![option(1, Some("Opus 5.6")), option(2, None)])),
            now,
        );
        assert!(
            named
                .message
                .ends_with("It accepts: model-001 (Opus 5.6), model-002.")
        );

        let accepted: Vec<_> = (0..128).map(|n| option(n, Some("A name"))).collect();
        let many = reported_failure(Some(reason(accepted.clone())), now);
        assert!(many.message.len() < 800, "{}", many.message);
        let listed = many.message.matches("model-").count();
        assert!(listed > 1 && listed < 128);
        assert!(
            many.message
                .ends_with(&format!(" and {} more.", 128 - listed))
        );
        // The message is bounded; the typed data is complete.
        let saved = &many.details.unwrap()["agent_failure_reason"]["selection_refused"];
        assert_eq!(saved["field"], "model");
        assert_eq!(saved["accepted"].as_array().unwrap().len(), 128);

        // No list from the session says no more than the refusal.
        let none = reported_failure(Some(reason(Vec::new())), now);
        assert_eq!(none.message, "The agent did not accept the selected model.");

        // Events carry the reason without the options.
        assert_eq!(
            reason(accepted).event_form(),
            AgentFailureReason::SelectionRefused {
                field: SelectionField::Model,
                accepted: Vec::new(),
            }
        );
    }

    const REPLY_SLOT_CHILD: &str = "control::driver::delegated::tests::reply_slot_child";

    /// A delegated handler that checks the History placement contract and the
    /// input state between its own steps (#670).
    #[test]
    fn reply_slot_child() {
        use shellboy_protocol::agent::{AppendArgs, FinishArgs, HandlerKey, Outcome, WaitArgs};
        use shellboy_protocol::history_reply::{HistoryWindowResult, LiveReplyPlacement};
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: "fixture".into(),
            token,
        };
        let data = std::path::PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        let diagnostic = data.join("reply-slot-child-panic.txt");
        std::panic::set_hook(Box::new(move |failure| {
            let _ = std::fs::write(&diagnostic, failure.to_string());
        }));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let invoke = |command| crate::ipc::call(&data, command, None, None);
                for prompt in 0..2 {
                    let first = invoke(Command::AgentTurnWait(WaitArgs { input: false,
                        handler: key.clone(),
                        attempt_id: None,
                    }))
                    .await
                    .unwrap();
                    let grant = first.result.unwrap_or_else(|| panic!("{:?}", first.error));
                    assert_eq!(grant["kind"], "turn");
                    let thread = grant["thread_id"].as_str().unwrap().to_owned();
                    let attempt = grant["attempt_id"].as_str().unwrap().to_owned();
                    // Every read must satisfy protocol.md: the live position
                    // belongs to this window's revision.
                    let live = |step: &'static str| {
                        let thread = thread.clone();
                        async move {
                            let args = serde_json::from_value(
                                json!({"thread_id": thread, "include_placement": true}),
                            )
                            .unwrap();
                            let read = invoke(Command::HistoryWindow(args)).await.unwrap();
                            let read: HistoryWindowResult = serde_json::from_value(
                                read.result
                                    .unwrap_or_else(|| panic!("{step}: {:?}", read.error)),
                            )
                            .unwrap();
                            let live: Option<LiveReplyPlacement> = read.placement.unwrap().live;
                            if let Some(live) = &live {
                                assert_eq!(
                                    live.position.revision, read.window.revision,
                                    "{step}: live reply position is not at the window revision"
                                );
                            }
                            live.map(|live| live.reply_id)
                        }
                    };
                    let input_state = || {
                        let thread = thread.clone();
                        async move {
                            let got = invoke(Command::ThreadGet(
                                serde_json::from_value(json!({"thread_id": thread})).unwrap(),
                            ))
                            .await
                            .unwrap();
                            let got = got.result.unwrap_or_else(|| panic!("{:?}", got.error));
                            got.pointer("/last_input/state")
                                .or_else(|| got.pointer("/thread/last_input/state"))
                                .and_then(Value::as_str)
                                .unwrap_or_else(|| panic!("no last_input: {got}"))
                                .to_owned()
                        }
                    };
                    let append = |update| {
                        let attempt = attempt.clone();
                        let key = key.clone();
                        async move {
                            let response = invoke(Command::AgentTurnAppend(AppendArgs {
                                handler: key,
                                attempt_id: attempt,
                                update,
                            }))
                            .await
                            .unwrap();
                            assert!(response.ok, "{:?}", response.error);
                        }
                    };
                    let tool = |call: &'static str| async move {
                        append(Update::ToolCall {
                            call_id: call.into(),
                            name: "fixture".into(),
                            arguments: "{}".into(),
                        })
                        .await;
                        append(Update::ToolResult {
                            call_id: call.into(),
                            output: "done".into(),
                        })
                        .await;
                    };
                    let granted = live("grant").await;
                    assert!(granted.is_some(), "the grant reserves a reply");
                    assert_eq!(input_state().await, "accepted");
                    if prompt == 0 {
                        tool("first").await;
                        assert_eq!(live("first tool step").await, None);
                        assert_eq!(input_state().await, "applied");
                        tool("second").await;
                        assert_eq!(live("second tool step").await, None);
                        // A reader waiting on events learns of the fresh reply
                        // from a Thread change, as for a native attempt.
                        let events = |cursor: Option<String>| {
                            let thread = thread.clone();
                            async move {
                                let args = serde_json::from_value(json!({"change_cursor": cursor, "thread_ids": [thread], "include_text": true, "timeout_ms": 0})).unwrap();
                                let got = invoke(Command::EventsWait(args)).await.unwrap();
                                got.result.unwrap_or_else(|| panic!("{:?}", got.error))
                            }
                        };
                        let cursor = events(None).await["change_cursor"]
                            .as_str()
                            .unwrap()
                            .to_owned();
                        append(Update::Text {
                            delta: "after tools".into(),
                        })
                        .await;
                        let reserved = events(Some(cursor)).await;
                        assert!(
                            reserved["changes"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|change| change["thread_id"] == thread.as_str()),
                            "the text reservation publishes a Thread change: {reserved}"
                        );
                        let streamed = reserved["live_text"][0]["reply_id"]
                            .as_str()
                            .map(str::to_owned);
                        let fresh = live("text after tools").await;
                        assert!(fresh.is_some() && fresh != granted, "fresh reply ID");
                        assert_eq!(fresh, streamed, "placement names the streamed reply");
                    } else {
                        append(Update::Text {
                            delta: "text first".into(),
                        })
                        .await;
                        assert_eq!(live("painted text").await, granted);
                        assert_eq!(input_state().await, "accepted");
                        tool("after-text").await;
                        assert_eq!(live("tool after text").await, None);
                        assert_eq!(input_state().await, "applied");
                    }
                    let finished = invoke(Command::AgentTurnFinish(FinishArgs {
                        background_pending: false,
                        reported_selection: None, context: None,
                        failure_reason: None,
                        handler: key.clone(),
                        attempt_id: attempt.clone(),
                        outcome: Outcome::Completed,
                        usage: None,
                    }))
                    .await
                    .unwrap();
                    assert_eq!(
                        finished
                            .result
                            .unwrap_or_else(|| panic!("{:?}", finished.error))["kind"],
                        "reported"
                    );
                    live("finished").await;
                }
            });
    }

    #[tokio::test]
    async fn delegated_tool_first_turn_ends_the_unused_reply_slot() {
        use crate::protocol::{MessageSendArgs, WaitCondition};
        crate::test_watchdog::watchdog("delegated reply slot", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [
                std::env::current_exe().unwrap().into_os_string().into_string().unwrap(),
                "--exact".into(),
                REPLY_SLOT_CHILD.into(),
            ];
            std::fs::write(&config, format!("default_connection='fixture'\n[connections.fixture]\nkind='agent'\nhandler.command={}\n", serde_json::to_string(&argv).unwrap())).unwrap();
            let owner = crate::app::DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let invoke = |command| crate::ipc::call(&data, command, None, None);
            let created = invoke(Command::ThreadCreate(crate::protocol::ThreadCreateArgs { agents: None, connection: None, cwd: None, model: None, effort: None, parent_thread_id: None })).await.unwrap();
            let thread = created.result.unwrap_or_else(|| panic!("{:?}", created.error))["thread_id"].as_str().unwrap().to_owned();
            for text in ["tool first", "text first"] {
                let sent = invoke(Command::MessageSend(MessageSendArgs { max_model_requests: None, resume_recovery: false, human: true, sender_label: None, deliver: crate::protocol::Deliver::Next, thread_id: Some(thread.clone()), text: text.into() })).await.unwrap();
                let sent = sent.result.unwrap_or_else(|| panic!("{:?}", sent.error));
                let run = sent["run_id"].as_str().unwrap().to_owned();
                let waited = invoke(Command::Wait(crate::protocol::WaitArgs { conditions: vec![WaitCondition::RunEnded { run_id: run }], timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS, settlement_cursor: None })).await.unwrap();
                let waited = waited.result.unwrap_or_else(|| panic!("{:?}", waited.error));
                assert_eq!(waited["snapshot"]["conditions"][0]["state"], "completed", "{text}: {waited} {}", std::fs::read_to_string(data.join("reply-slot-child-panic.txt")).unwrap_or_default());
            }
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }).await.unwrap();
    }
}
