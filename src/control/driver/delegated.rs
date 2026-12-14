//! The ordinary Thread driver owns the granted attempt and its settlement.
use super::*;
use crate::model::http::AgentGeneration;
use shellboy_protocol::agent::{
    AgentFailureReason, AttemptUsage, Outcome, PolicyDecision, ReportedSelection, Update,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};
use tokio::sync::oneshot;

// Charge the open step and its replay identities, not the Turn.
const MAX_HELD_BYTES: usize = 1024 * 1024;
const REPLAY_ENTRY_BYTES: usize = 2 * (64 + std::mem::size_of::<String>());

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
    },
}

fn stopped(message: &str, stop: AgentStop) -> ApiError {
    invalid(message).details(json!({ "agent_stop": stop }))
}

#[derive(Clone)]
pub(in crate::control) enum TurnCall {
    Grant(String),
    Append(String, Update),
    Finish(
        String,
        Outcome,
        Option<String>,
        Option<AttemptUsage>,
        Option<AgentFailureReason>,
        Option<ReportedSelection>,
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
            TurnCall::Finish(operation, outcome, session, usage, reason, selection, fresh)
                if self.finish
                    == finish_digest(
                        &operation, outcome, &session, usage, reason, &selection, fresh,
                    ) =>
            {
                Ok(self.result.clone())
            }
            TurnCall::Append(_, _) => Ok(json!({"kind":"cancelled"})),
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
    session: &Option<String>,
    usage: Option<AttemptUsage>,
    reason: Option<AgentFailureReason>,
    selection: &Option<ReportedSelection>,
    fresh: bool,
) -> String {
    let bytes = match (reason, selection, fresh) {
        (_, _, true) => {
            serde_json::to_vec(&(operation, outcome, session, usage, reason, selection, fresh))
        }
        (_, Some(selection), false) => {
            serde_json::to_vec(&(operation, outcome, session, usage, reason, selection))
        }
        (Some(reason), None, false) => {
            serde_json::to_vec(&(operation, outcome, session, usage, reason))
        }
        (None, None, false) => serde_json::to_vec(&(operation, outcome, session, usage)),
    };
    crate::digest::sha256_hex(bytes.expect("serializable agent finish"))
}

fn reported_failure(reason: Option<AgentFailureReason>) -> ApiError {
    let message = match reason {
        Some(AgentFailureReason::NotSignedIn) => "The agent is not signed in.",
        Some(AgentFailureReason::SelectionRefused) => {
            "The agent did not accept the selected model or effort."
        }
        Some(AgentFailureReason::SavedSessionLoadFailed) => {
            "The agent could not load the saved session. No new session was started."
        }
        Some(AgentFailureReason::AgentExited) => "The agent exited before finishing the Turn.",
        Some(AgentFailureReason::Refused) => "The agent refused the request.",
        None => "Agent reported an unsuccessful Turn",
    };
    let error = invalid(message);
    match reason {
        Some(reason) => error.details(json!({"agent_failure_reason":reason})),
        None => error,
    }
}

fn digest(value: &Update) -> String {
    crate::digest::sha256_hex(serde_json::to_vec(value).expect("serializable agent update"))
}

#[derive(Default)]
struct Output {
    items: Vec<Value>,
    tool_results: Vec<adoption::DelegatedToolResult>,
    tool_approvals: BTreeMap<String, PolicyDecision>,
    appends: HashMap<String, String>,
    held_bytes: usize,
    text_chars: u64,
}
impl Output {
    fn has_tools(&self) -> bool {
        self.items
            .iter()
            .any(|item| item["type"] == "function_call")
    }

    fn tools_complete(&self) -> bool {
        self.has_tools()
            && self
                .items
                .iter()
                .filter(|item| item["type"] == "function_call")
                .count()
                == self.tool_results.len()
    }

    async fn settle(
        &mut self,
        control: &Control,
        snapshot: &Snapshot,
        attempt: &str,
        positioned: bool,
        notices: &[Value],
    ) -> Result<bool, ApiError> {
        let output = std::mem::take(self);
        adoption::settle_delegated_step(
            control,
            snapshot,
            attempt,
            adoption::DelegatedStep {
                items: output.items,
                results: output.tool_results,
                approvals: output.tool_approvals,
                appends: output.appends,
                positioned,
                notices: notices.to_vec(),
            },
        )
        .await
    }

    /// `Err` ends the Turn: the attempt would hold more than its memory bound.
    fn append(
        &mut self,
        operation: String,
        update: Update,
        live: Option<&change_clock::LiveTextGuard<'_>>,
    ) -> Result<Reply, ApiError> {
        let operation = crate::digest::sha256_hex(operation);
        let body = digest(&update);
        if let Some(previous) = self.appends.get(&operation) {
            return Ok(if previous == &body {
                Ok(json!({"kind":"accepted"}))
            } else {
                Err(conflict("Agent append changed on replay"))
            });
        }
        let held = serde_json::to_vec(&update)
            .expect("serializable agent update")
            .len()
            + REPLAY_ENTRY_BYTES;
        if self.held_bytes.saturating_add(held) > MAX_HELD_BYTES {
            return Err(stopped(
                "Agent output exceeded the open step memory limit",
                AgentStop::OutputLimit {
                    limit_bytes: MAX_HELD_BYTES,
                },
            ));
        }
        Ok(self.accept(operation, body, held, update, live))
    }

    fn accept(
        &mut self,
        operation: String,
        body: String,
        held: usize,
        update: Update,
        live: Option<&change_clock::LiveTextGuard<'_>>,
    ) -> Reply {
        let invalid_update =
            || ApiError::new(ErrorCode::InvalidArgument, "Invalid agent tool update");
        match update {
            Update::Text { delta } => {
                if let Some(live) = live {
                    live.received(std::time::Instant::now());
                    live.record(self.text_chars, &delta, false);
                }
                self.text_chars += delta.chars().count() as u64;
                if let Some(text) = self
                    .items
                    .last_mut()
                    .and_then(|item| item.pointer_mut("/content/0/text"))
                {
                    let mut combined = text.take().as_str().expect("text item").to_owned();
                    combined.push_str(&delta);
                    *text = Value::String(combined);
                } else {
                    self.items.push(json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":delta}]}));
                }
            }
            Update::ToolCall {
                call_id,
                name,
                arguments,
            } => {
                if call_id.is_empty()
                    || name.is_empty()
                    || self.items.iter().any(|item| item["call_id"] == call_id)
                    || serde_json::from_str::<Value>(&arguments).is_err()
                {
                    return Err(invalid_update());
                }
                self.items.push(json!({"type":"function_call","call_id":call_id,"name":name,"arguments":arguments}));
            }
            Update::ToolApproval { call_id, decision } => {
                if !self.items.iter().any(|item| item["call_id"] == call_id)
                    || self.tool_approvals.contains_key(&call_id)
                    || self
                        .tool_results
                        .iter()
                        .any(|result| result.call_id == call_id)
                {
                    return Err(invalid_update());
                }
                self.tool_approvals.insert(call_id, decision);
            }
            Update::ToolResult { call_id, output } => {
                if !self.items.iter().any(|item| item["call_id"] == call_id)
                    || self
                        .tool_results
                        .iter()
                        .any(|result| result.call_id == call_id)
                {
                    return Err(invalid_update());
                }
                self.tool_results
                    .push(adoption::DelegatedToolResult { call_id, output });
            }
        }
        self.held_bytes += held;
        self.appends.insert(operation, body);
        Ok(json!({"kind":"accepted"}))
    }
}

pub(in crate::control) async fn replay_settled_append(
    control: &Control,
    attempt: &str,
    call: &TurnCall,
) -> Result<Option<Value>, ApiError> {
    let TurnCall::Append(operation, update) = call else {
        return Ok(None);
    };
    let Some(previous) =
        saved_append(control, attempt, crate::digest::sha256_hex(operation)).await?
    else {
        return Ok(None);
    };
    if previous != digest(update) {
        return Err(conflict("Agent append changed on replay"));
    }
    Ok(Some(json!({"kind":"accepted"})))
}

pub(in crate::control) async fn saved_append(
    control: &Control,
    attempt: &str,
    operation: String,
) -> Result<Option<String>, ApiError> {
    let attempt = attempt.to_owned();
    crate::control::db::read_only(&control.store.database, "AgentSettledAppend", move |db| {
        Ok(db.query_row("SELECT fact.value FROM output_item o JOIN node n ON n.id=o.node_id JOIN json_each(n.payload_json,'$.agent_step_appends') fact WHERE o.attempt_id=?1 AND fact.key=?2 LIMIT 1", params![attempt,operation], |r| r.get(0)).optional()?)
    }).await
}

async fn reserve_next_text(
    control: &Control,
    snapshot: &Snapshot,
    attempt: &str,
) -> Result<bool, ApiError> {
    let snapshot = snapshot.clone();
    let attempt = attempt.to_owned();
    let clock = control.change_clock.clone();
    control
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
        .map_err(storage_error)
}

pub(super) async fn drive(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    cancel: &CancellationToken,
    generation: AgentGeneration,
    instructions: Option<&crate::instructions::CapturedHead>,
) -> Result<(), ApiError> {
    let attempt = id();
    let connection = &snapshot.profile;
    let slot = super::super::agent_handlers::Slot::turn(connection, &snapshot.thread);
    let (send, mut receive) = mpsc::channel(8);
    let terminal = Arc::new(OnceLock::new());
    let prepared = match control
        .attachments
        .prepare_at_revision(&snapshot.thread, cancel.clone(), false, snapshot.selection)
        .await
    {
        Ok(prepared) => Arc::new(prepared),
        Err(error) if error.code == ErrorCode::OperationConflict || cancel.is_cancelled() => {
            return Ok(());
        }
        Err(error) => return fail_turn(control, snapshot, error).await,
    };
    let loaded = {
        let thread = snapshot.thread.clone();
        let turn = snapshot.turn.clone();
        crate::control::db::read_only(&control.store.database, "AgentTurnGrant", move |db| {
            let session = db.query_row("SELECT backend_session FROM thread WHERE id=?1", [&thread], |r| r.get::<_, Option<String>>(0))?;
            // The delegated adoption receipt also predates persisted session bindings.
            let had_continuity = session.is_some() || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM model_attempt WHERE thread_id=?1 AND kind='conversation' AND state='completed' AND json_type(input_manifest_json,'$.agent_finish')='object')",
                [&thread], |r| r.get::<_, bool>(0),
            )?;
            let mut query = db.prepare("SELECT n.payload_json FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.turn_id=?2 AND n.kind IN ('user','event','attachment') ORDER BY p.ordinal")?;
            let mut rows = query.query(params![thread, turn])?;
            let mut input = Vec::new();
            let mut bytes = 0usize;
            while let Some(row) = rows.next()? {
                let raw = row.get_ref(0)?.as_str().map_err(|_| invalid("Agent input is not text"))?;
                // Bound assembly before parsing or growing the input vector.
                bytes = bytes.saturating_add((raw.len() + 1).max(std::mem::size_of::<Value>()));
                if bytes > crate::protocol::MAX_FRAME_BYTES {
                    return Err(ApiError::new(ErrorCode::InputLimit, "Agent Turn input exceeds the assembly limit").into());
                }
                input.push(serde_json::from_str::<Value>(raw).map_err(|_| invalid("Agent input is not JSON"))?);
            }
            let mut steps = db.prepare("SELECT n.id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.turn_id=?2 AND json_type(n.payload_json,'$.agent_step_appends')='object' ORDER BY p.ordinal")?;
            let mut rows = steps.query(params![thread, turn])?;
            let mut settled = Vec::new();
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                bytes = bytes.saturating_add(id.len() + 3);
                if bytes > crate::protocol::MAX_FRAME_BYTES {
                    return Err(ApiError::new(ErrorCode::InputLimit,"Agent Turn grant exceeds the assembly limit").into());
                }
                settled.push(id);
            }
            // A prior attempt in this Turn could have opened a replacement backend
            // session that had not yet been bound. Never hand out the older Thread reference.
            let retried: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM model_attempt WHERE turn_id=?1 AND kind='conversation')", [&turn], |row| row.get(0))?;
            Ok((if retried { None } else { session }, had_continuity, input, settled))
        }).await
    };
    let (session, had_continuity, input, settled) = match loaded {
        Ok(input) => input,
        Err(error) => return fail_turn(control, snapshot, error).await,
    };
    let session = session.and_then(|raw| {
        crate::config::AgentSession::recover(&raw, connection, &generation.definition)
    });
    let attachments = prepared.placements.iter().map(|part| json!({"source_node_id":part.source_node_id,"source_element_index":part.source_element_index,"content":part.content})).collect::<Vec<_>>();
    let grant = json!({"kind":"turn","attempt_id":attempt,"thread_id":snapshot.thread,"run_id":snapshot.run,"turn_id":snapshot.turn,"cwd":snapshot.cwd,"backend_session":session,"instructions":instructions,"input":input,"attachments":attachments,"model":snapshot.model,"effort":snapshot.effort,"max_tokens":snapshot.max_tokens,"settled_steps":{"count":settled.len(),"ids":settled}});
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
        commands: send,
        cancel: cancel.clone(),
        terminal: terminal.clone(),
    };
    let mut completion = match control
        .publish_agent_turn(&slot, generation.clone(), lane)
        .await
    {
        Ok(completion) => completion,
        Err(error) => return fail_turn(control, snapshot, error).await,
    };
    let outcome = async {
        let cancellation = || json!({"kind":"cancelled","attempt_id":attempt});
        let mut output = Output::default();
        let mut live = None;
        let mut interrupted = false;
        let mut settled_here = false;
        let mut next_text = false;
        loop {
            let (request, reply) = tokio::select! { biased;
                _ = async { let _ = completion.wait_for(Option::is_some).await; } => {
                    if interrupted || cancel.is_cancelled() {
                        return if crate::control::agent_handlers::confirm_cleanup(completion).await { Ok(()) } else { fail_turn(control, snapshot, invalid("Agent cleanup not confirmed")).await };
                    }
                    let status = completion.borrow().clone();
                    let error = stopped("Agent handler stopped before finishing the Turn", AgentStop::HandlerExited {
                        exit_code: status.as_ref().and_then(|status| status.exit_code),
                        exit_signal: status.as_ref().and_then(|status| status.exit_signal),
                    });
                    return recover(control, snapshot, error, live.is_some().then(|| attempt.clone())).await;
                },
                _ = cancel.cancelled(), if !interrupted => {
                    if live.is_none() { return Ok(()); }
                    interrupted = true;
                    control.waits.keyed.publish([super::super::agent_handlers::wake(&slot)]);
                    continue;
                },
                request = receive.recv() => request.ok_or_else(|| invalid("Agent Turn lane retired"))?,
            };
            let result = match request {
                TurnCall::Grant(pull) => {
                    if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if live.is_some() {
                        Ok(grant.clone())
                    } else {
                        let _config = control.config_write.lock().await;
                        if let Err(error) = control.require_agent_generation(connection, &generation) {
                            let _ = reply.send(Err(error.clone()));
                            return fail_turn(control, snapshot, error).await;
                        }
                        let bytes = match grant_frame_bytes(&pull, &grant) {
                            Ok(bytes) => bytes,
                            Err(error) => {
                                let result = fail_turn(control, snapshot, error.clone()).await;
                                let _ = reply.send(Err(error));
                                return result;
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
                            Ok(true) => {}
                            Ok(false) => {
                                let _ = reply.send(Ok(cancellation()));
                                return Ok(());
                            }
                            Err(error) => {
                                let _ = reply.send(Err(error.clone()));
                                return Err(error);
                            }
                        }
                        let boundary = snapshot
                            .input
                            .as_ref()
                            .and_then(|lease| lease.selected_tail());
                        live = Some(
                            control
                                .admit_live_stream(&snapshot.thread, &attempt, boundary)
                                .await,
                        );
                        admitted_grant.store(true, std::sync::atomic::Ordering::Release);
                        Ok(grant.clone())
                    }
                }
                TurnCall::Append(operation, update) => {
                    let operation_hash = crate::digest::sha256_hex(&operation);
                    let body = digest(&update);
                    let replay = if let Some(previous) = output.appends.get(&operation_hash) {
                        Some(previous.clone())
                    } else if settled_here {
                        saved_append(control, &attempt, operation_hash).await?
                    } else { None };
                    if let Some(previous) = replay {
                        if previous == body { Ok(json!({"kind":"accepted"})) }
                        else { Err(conflict("Agent append changed on replay")) }
                    } else if cancel.is_cancelled() {
                        Ok(cancellation())
                    } else if live.is_some() {
                        if matches!(update, Update::ToolCall { .. }) && !output.items.is_empty() && !output.has_tools() {
                            let mut next = Output::default();
                            match next.append(operation, update, None) {
                                Ok(result) => {
                                    if result.is_ok() {
                                        let notices = if settled_here { &[][..] } else { &prepared.sent_suffix };
                                        if !output.settle(control, snapshot, &attempt, true, notices).await? { let _ = reply.send(Ok(cancellation())); return Ok(()); }
                                        settled_here = true;
                                        next_text = true;
                                        output = next;
                                    }
                                    let _ = reply.send(result);
                                    continue;
                                }
                                Err(limit) => {
                                    let _ = reply.send(Err(limit.clone()));
                                    return recover(control, snapshot, limit, Some(attempt.clone())).await;
                                }
                            }
                        }
                        if matches!(update, Update::Text { .. }) && !output.has_tools() && next_text {
                            if !reserve_next_text(control, snapshot, &attempt).await? { let _ = reply.send(Ok(cancellation())); return Ok(()); }
                            live = Some(control.admit_live_stream(&snapshot.thread, &attempt, None).await);
                            next_text = false;
                        }
                        let paint = (!output.has_tools()).then(|| live.as_ref().unwrap());
                        match output.append(operation, update, paint) {
                            Ok(result) => {
                                if result.is_ok() && output.tools_complete() {
                                    let notices = if settled_here { &[][..] } else { &prepared.sent_suffix };
                                    if !output.settle(control, snapshot, &attempt, false, notices).await? { let _ = reply.send(Ok(cancellation())); return Ok(()); }
                                    settled_here = true;
                                    next_text = true;
                                }
                                result
                            }
                            Err(limit) => {
                                let _ = reply.send(Err(limit.clone()));
                                return recover(control, snapshot, limit, Some(attempt.clone())).await;
                            }
                        }
                    } else {
                        Err(conflict("Agent Turn is not admitted"))
                    }
                }
                TurnCall::Finish(operation, outcome, session, usage, reason, selection, fresh) => {
                    if live.is_none() {
                        Err(conflict("Agent Turn is not admitted"))
                    } else if cancel.is_cancelled() {
                        if outcome != Outcome::Cancelled {
                            Ok(cancellation())
                        } else {
                            let report = || state::CancelledAgentAttempt {
                                attempt: attempt.clone(), turn: snapshot.turn.clone(),
                                generation: snapshot.generation, usage: usage.map(Into::into), reported_selection: selection.clone(),
                            };
                            match super::super::turn_interrupt::acknowledge_with_report(control, &snapshot.thread, &snapshot.run, Some(report())).await? {
                                super::super::turn_interrupt::CancellationSettlement::Interrupted => (),
                                super::super::turn_interrupt::CancellationSettlement::RunStopping => {
                                    try_drain_and_stop(control, &snapshot.run, Some(&snapshot.thread), Some(report())).await.map_err(storage_error)?;
                                }
                                super::super::turn_interrupt::CancellationSettlement::NotOwned => {
                                    return Err(conflict("No ordinary cancellation owns this attempt"));
                                }
                            }
                            let _ = terminal.set(Arc::new(Terminal {
                                finish: finish_digest(&operation, outcome, &session, usage, reason, &selection, fresh),
                                result: cancellation(),
                            }));
                            let _ = reply.send(Ok(cancellation()));
                            return Ok(());
                        }
                    } else if outcome != Outcome::Completed {
                        let error = reported_failure(reason);
                        recover_with_observation(control, snapshot, error, Some(attempt.clone()), None, Vec::new(), Some(AgentFailureReport { usage: usage.map(Into::into), reason, reported_selection: selection.clone() })).await?;
                        let result = json!({"kind":"reported"});
                        let _ = terminal.set(Arc::new(Terminal {
                            finish: finish_digest(&operation, outcome, &session, usage, reason, &selection, fresh),
                            result: result.clone(),
                        }));
                        let _ = reply.send(Ok(result));
                        return Ok(());
                    } else {
                        let _config = control.config_write.lock().await;
                        control.require_agent_generation(connection, &generation)?;
                        if output.has_tools() {
                            let error = invalid("Agent finished with an open tool step");
                            let _ = reply.send(Err(error.clone()));
                            return recover(control, snapshot, error, Some(attempt.clone())).await;
                        }
                        if !output.items.is_empty() {
                            let notices = if settled_here { &[][..] } else { &prepared.sent_suffix };
                            if !output.settle(control, snapshot, &attempt, true, notices).await? { let _ = reply.send(Ok(cancellation())); return Ok(()); }
                        }
                        let mut raw = json!({"id":attempt,"status":"completed","output":[]});
                        if let Some(usage) = usage {
                            raw["usage"] = crate::usage::StandardUsage::from(usage).to_value();
                        }
                        let finish = adoption::DelegatedFinish {
                            operation: operation.clone(),
                            reported_selection: selection.clone(),
                            session_started_fresh: fresh,
                            had_continuity,
                            backend_session: session.clone().map(|reference| crate::config::AgentSession::bind(connection, &generation.definition, reference)),
                        };
                        match adoption::finish_delegated_steps(control, snapshot, &attempt, finish, raw, prepared.clone()).await
                        {
                            Ok(true) => {
                                let result = json!({"kind":"reported"});
                                let _ = terminal.set(Arc::new(Terminal {
                                    finish: finish_digest(&operation, outcome, &session, usage, reason, &selection, fresh),
                                        result: result.clone(),
                                }));
                                let _ = reply.send(Ok(result));
                                return Ok(());
                            }
                            Ok(false) => Ok(cancellation()),
                            Err(error) => Err(error),
                        }
                    }
                }
            };
            let _ = reply.send(result);
        }
    }.await;
    control.retire_agent_turn(&slot, &attempt).await;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    // The open step holds streamed deltas, not the completed steps.
    #[test]
    fn delegated_open_step_is_bounded_by_held_bytes() {
        let clock = change_clock::ChangeClock::new(crate::control::wait::wakes::Wakes::default());
        let live = clock.reserve_live("thread", "attempt");
        let mut output = Output::default();
        let accepted = |reply: Result<Reply, ApiError>| reply.unwrap().unwrap()["kind"].clone();
        for index in 0..1_000 {
            let update = Update::Text {
                delta: "token ".into(),
            };
            assert_eq!(
                accepted(output.append(format!("text-{index}"), update, Some(&live))),
                "accepted"
            );
        }
        let call = Update::ToolCall {
            call_id: "read".into(),
            name: "Read".into(),
            arguments: "{}".into(),
        };
        assert_eq!(
            accepted(output.append("call".into(), call, Some(&live))),
            "accepted"
        );
        let image = Update::ToolResult {
            call_id: "read".into(),
            output: "x".repeat(MAX_HELD_BYTES),
        };
        let stop = output
            .append("result".into(), image, Some(&live))
            .unwrap_err();
        assert_eq!(
            stop.details.unwrap()["agent_stop"],
            json!({"kind":"output_limit","limit_bytes":MAX_HELD_BYTES})
        );
    }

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
}
