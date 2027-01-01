//! Per-Thread model/tool loop. A long wait keeps its IPC slot for the whole wait.
mod adoption;
mod context_tail;
pub(super) mod delegated;
use crate::compaction::boundary::WaitCancellation;
pub(crate) use context_tail::minimum_budget as context_tail_minimum_budget;
mod notification_admission;
mod overflow;
pub(super) mod proactive;
mod replacement;
mod request;
mod retry;
pub(super) mod shell_output;
mod tools;
mod trim;
mod trim_observation;
use super::wait::wakes::Key;
use adoption::adopt_response;
use model::request_path::{
    AttemptKind, Execution, PreparedInput, RequestCaller, RequestScope, execute_request,
};
use overflow::OverflowBudget;
pub(crate) use request::{
    AGENT_PREAMBLE, CORE_PREAMBLE, ContextLine, context_item, last_saved_context, leading_items,
    same_context,
};
use request::{Instructions, model_client, prepare_attempt, stream_observer};
use tools::run_tool_group;

use super::message_delivery::{PreparedTurnInput, driving_notice_sql, recovery_notice_sql};
use super::state::{now, recover_turn_with_outputs, save_received_failure};
use super::*;
use crate::{
    history,
    model::{self, http::HttpModelClient},
    shell::ShellCompletion,
};
use futures_util::FutureExt;
use rusqlite::{OptionalExtension, params};

#[derive(Clone)]
struct Snapshot {
    clients: Arc<model::http::ClientSnapshot>,
    thread: String,
    run: String,
    turn: String,
    generation: i64,
    human_retry: bool,
    selection: i64,
    profile_revision: i64,
    agent_wake: Option<String>,
    profile: String,
    model: String,
    cache_comparison_response_id: Option<String>,
    cache_diagnostics_enabled: bool,
    /// Measured bytes of this attempt's request body (#186), set at preparation.
    input_bytes: Option<crate::shared::wire_bytes::InputBytes>,
    effort: Option<String>,
    /// The Thread's own output limit; `None` keeps the connection value.
    max_tokens: Option<u64>,
    epoch: i64,
    cwd: PathBuf,
    agents: PathBuf,
    /// A model Turn's selected History; `None` for an agent, which gets `agent_input`.
    input: Option<super::replay::ReplayLease>,
    agent_input: Option<Arc<AgentTurnInput>>,
    receipts: Vec<String>,
    events: Arc<Vec<String>>,
    selected_input: PreparedTurnInput,
}
/// An agent Turn's own input, and the last selected node its live text follows.
struct AgentTurnInput {
    granted: super::replay::AgentInput,
    selected_tail: Option<String>,
}
impl AgentTurnInput {
    /// The `input` of the grant: the Turn's own input, then what this attempt
    /// tells the agent about its attachments.
    fn published(&self, attachments: &crate::attachments::PreparedAttachments) -> Vec<Value> {
        let mut input = self.granted.items.clone();
        let status = attachments.status_parts();
        if !status.is_empty() {
            input.push(json!({"role":"developer","content":status}));
        }
        input
    }
    /// What the attempt's manifest says about `published`. The attachment status
    /// is read at send time and not saved, so only its presence is recorded.
    fn manifest(&self, attachments: &crate::attachments::PreparedAttachments) -> Value {
        json!({"nodes":self.granted.witness(),"attachment_status":!attachments.status_parts().is_empty()})
    }
}
#[derive(Clone)]
struct RecoveryTarget {
    thread: String,
    run: String,
    turn: String,
    generation: i64,
    profile: String,
    model: String,
    wake: bool,
    agent: bool,
    selected_input: PreparedTurnInput,
}

impl From<&Snapshot> for RecoveryTarget {
    fn from(snapshot: &Snapshot) -> Self {
        Self {
            thread: snapshot.thread.clone(),
            run: snapshot.run.clone(),
            turn: snapshot.turn.clone(),
            generation: snapshot.generation,
            profile: snapshot.profile.clone(),
            model: snapshot.model.clone(),
            wake: snapshot.agent_wake.is_some(),
            agent: snapshot.clients.agent(&snapshot.profile).is_some(),
            selected_input: snapshot.selected_input.clone(),
        }
    }
}

#[derive(Clone)]
struct ChosenWake {
    target: RecoveryTarget,
    token: String,
    definition: model::http::AgentGeneration,
    settings: super::agent_handlers::AgentTurnSettings,
}

impl ChosenWake {
    fn from_snapshot(snapshot: &Snapshot) -> Option<Self> {
        Some(Self {
            token: snapshot.agent_wake.clone()?,
            target: snapshot.into(),
            definition: snapshot
                .clients
                .agent(&snapshot.profile)
                .expect("wake has an agent definition")
                .clone(),
            settings: super::agent_handlers::AgentTurnSettings {
                cwd: snapshot.cwd.clone(),
                model: snapshot.model.clone(),
                effort: snapshot.effort.clone(),
            },
        })
    }
}

enum Next {
    Ready(Box<Snapshot>),
    ReplaceAgentSession(
        super::agent_handlers::AgentTurnView,
        Option<super::notification::Setting>,
    ),
    UnconfirmedAgentCleanup,
    Idle,
    Gone,
    Recheck,
    Drain,
    Done,
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidState, message)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
async fn admit_attempt(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    attempt: &str,
    attachments: Arc<crate::attachments::PreparedAttachments>,
    input: u64,
    history: u64,
) -> Result<bool, ApiError> {
    let digest = control
        .store
        .clients
        .get(&snapshot.profile)
        .ok()
        .and_then(|c| c.extra_digest());
    admit_attempt_with_digest(
        control,
        snapshot,
        attempt,
        attachments,
        input,
        history,
        digest,
    )
    .await
    .map(|result| matches!(result, AttemptAdmission::Admitted))
}

enum AttemptAdmission {
    Admitted,
    NotAdmitted,
    NoticeOnlySettled,
}

#[allow(clippy::too_many_arguments)]
async fn admit_attempt_with_digest(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    attempt: &str,
    attempt_attachments: Arc<crate::attachments::PreparedAttachments>,
    input_characters: u64,
    history_characters: u64,
    extra_digest: Option<String>,
) -> Result<AttemptAdmission, ApiError> {
    let current = snapshot.clone();
    let attempt_id = attempt.to_owned();
    let reply_clock = control.change_clock.clone();
    let result = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let mut row = current.attempt_admission();
            let admitted = current.admit_attempt_tx(
                &tx,
                &mut row,
                &attempt_attachments,
                input_characters,
                history_characters,
                extra_digest,
            )?;
            if !admitted {
                return Ok(false);
            }
            model::request_path::admit_attempt(&tx, &attempt_id, row)?;
            current.link_attempt_tx(&tx, &attempt_id, &attempt_attachments)?;
            let notices = attempt_attachments.sent_suffix.len() as u64;
            let position = history::next_reply_position(&tx, &current.thread, notices)?;
            tx.commit()?;
            reply_clock.reserve_positioned_reply(
                &current.thread,
                &current.run,
                &current.turn,
                &attempt_id,
                id(),
                Some((position, notices)),
            );
            reply_clock.record_committed([current.thread.as_str()], |id| {
                super::db::committed_summary(db, id)
            });
            Ok(true)
        })
        .await
        .map_err(storage_error);
    match result {
        Ok(true) => {
            control.notify_thread_changed(&snapshot.thread, false);
            Ok(AttemptAdmission::Admitted)
        }
        Ok(false) => Ok(AttemptAdmission::NotAdmitted),
        Err(error) if error.code == ErrorCode::OperationConflict => Err(error),
        Err(error) => {
            fail_turn(control, snapshot, error).await?;
            Ok(AttemptAdmission::NoticeOnlySettled)
        }
    }
}

pub(super) async fn drive(
    control: Arc<Control>,
    thread: String,
    slot: DriverSlot,
) -> Result<(), ApiError> {
    let result = drive_inner(control.clone(), thread.clone(), slot.clone()).await;
    if result.is_err() || slot.stop.is_cancelled() {
        control.live.cancel_join_proactive_job(&thread, &slot).await;
    }
    result
}

async fn drive_inner(
    control: Arc<Control>,
    thread: String,
    slot: DriverSlot,
) -> Result<(), ApiError> {
    // Keep the Run pin immutable; agent preparation can use the current definition.
    let clients = control.store.clients.snapshot();
    let boundary = control.boundary(&thread).await;
    let mut overflow = OverflowBudget::default();
    let mut retry_budget = retry::RetryBudget::default();
    let mut instructions = Instructions::default();
    // Keep the chosen wake across preparation rechecks, but never pin its input lease.
    let mut wake: Option<ChosenWake> = None;
    loop {
        if slot.stop.is_cancelled() {
            drain_and_stop(&control, &slot.run_id, &thread).await;
            return Ok(());
        }
        let _ = slot.nudge.notified().now_or_never();
        let boundary_guard = tokio::select! {biased;_=slot.stop.cancelled()=>{drain_and_stop(&control,&slot.run_id,&thread).await;return Ok(());},guard=boundary.lock()=>guard};
        let completed_job = {
            let join_notified = slot.proactive_join_done.clone().notified_owned();
            tokio::pin!(join_notified);
            join_notified.as_mut().enable();
            let mut job = slot.proactive_job.lock().await;
            if matches!(*job, proactive::ThreadJob::Joining) {
                drop(job);
                drop(boundary_guard);
                tokio::select! {
                    _ = slot.stop.cancelled() => { drain_and_stop(&control, &slot.run_id, &thread).await; return Ok(()); },
                    _ = join_notified => {}
                }
                continue;
            }
            job.take_finished()
        };
        if let Some(mut job) = completed_job {
            let joined = job.join().await;
            match joined {
                Ok(Ok(proactive::ProactiveOutcome::Finished { path_changed: true })) => {
                    instructions.clear();
                    drop(boundary_guard);
                    continue;
                }
                Ok(Ok(_)) => {}
                Ok(Err(error)) => return Err(error),
                Err(_) => return Err(invalid("background proactive compaction task panicked")),
            }
        }
        if slot.stop.is_cancelled() {
            drain_and_stop(&control, &slot.run_id, &thread).await;
            return Ok(());
        }
        super::turn_interrupt::acknowledge(&control, &thread, &slot.run_id).await?;
        let profile = preparation_profile(&control, &thread).await?;
        let current = control.store.clients.snapshot();
        let preparation_clients = if profile.as_deref().is_some_and(|profile| {
            clients.agent(profile).is_some() && current.agent(profile).is_some()
        }) {
            current
        } else {
            clients.clone()
        };
        let prepared = next_with_clients(
            &control,
            &thread,
            &slot.run_id,
            preparation_clients,
            profile,
            wake.as_ref(),
        )
        .await;
        let snapshot = match prepared {
            Err(error) if wake.is_some() => {
                refuse_wake(&control, &mut wake, error, &slot, boundary_guard).await?;
                continue;
            }
            Err(error) => return Err(error),
            Ok(Next::Recheck) => continue,
            Ok(Next::Gone) => {
                wake = None;
                continue;
            }
            Ok(Next::ReplaceAgentSession(_, _) | Next::UnconfirmedAgentCleanup) => {
                unreachable!("replacement handled by next")
            }
            Ok(Next::Drain) => {
                drop(boundary_guard);
                control.live.cancel_join_proactive_job(&thread, &slot).await;
                drain_and_stop(&control, &slot.run_id, &thread).await;
                return Ok(());
            }
            Ok(Next::Done) => return Ok(()),
            Ok(Next::Idle) => {
                instructions.clear();
                drop(boundary_guard);
                tokio::select! {_=slot.stop.cancelled()=>{},_=slot.nudge.notified()=>{}};
                continue;
            }
            Ok(Next::Ready(snapshot)) => snapshot,
        };
        if wake.is_none() {
            wake = ChosenWake::from_snapshot(&snapshot);
        }
        let turn_binding = snapshot.bind_input(&control, &slot).await?;
        if turn_binding.cancel.is_cancelled() {
            continue;
        }
        let mut boundary_guard = boundary_guard;
        let mut request_slot = slot.clone();
        request_slot.stop = turn_binding.cancel.clone();
        overflow.observe(&snapshot.turn, snapshot.generation);
        retry_budget.observe(&snapshot.turn, snapshot.generation);
        if let Err(error) = control.gc.require_capacity().await {
            if wake.is_some() {
                drop(snapshot);
                refuse_wake(&control, &mut wake, error, &slot, boundary_guard).await?;
                continue;
            }
            fail_turn(&control, &snapshot, error).await?;
            continue;
        }
        if let Some(generation) = snapshot.clients.agent(&snapshot.profile).cloned() {
            let snapshot = if wake.is_some() {
                #[cfg(test)]
                control
                    .pause_agent_preparation(
                        &thread,
                        super::agent_handlers::FinishCutAt::BeforeInstructions,
                    )
                    .await;
                let observed = instructions.observe(&control, &snapshot).await;
                #[cfg(test)]
                control
                    .pause_agent_preparation(
                        &thread,
                        super::agent_handlers::FinishCutAt::AfterInstructions,
                    )
                    .await;
                match observed {
                    Ok(true) => continue, // Reload the saved observation with this same wake.
                    Ok(false) => snapshot,
                    Err(error) => {
                        drop(snapshot);
                        refuse_wake(&control, &mut wake, error, &slot, boundary_guard).await?;
                        continue;
                    }
                }
            } else {
                let Some(snapshot) = instructions
                    .refresh(&control, snapshot, &request_slot)
                    .await?
                else {
                    continue;
                };
                snapshot
            };
            if turn_binding.cancel.is_cancelled() {
                continue;
            }
            match delegated::drive(
                &control,
                &snapshot,
                &turn_binding.cancel,
                generation,
                instructions.body(),
            )
            .await
            {
                delegated::DriveOutcome::Granted => wake = None,
                delegated::DriveOutcome::Again => {}
                delegated::DriveOutcome::Failed(error) => return Err(error),
                delegated::DriveOutcome::Refused(refusal) => {
                    if wake.is_some() {
                        drop(snapshot);
                        refuse_wake(
                            &control,
                            &mut wake,
                            refusal.into_error(),
                            &slot,
                            boundary_guard,
                        )
                        .await?;
                    } else {
                        use delegated::Refusal::*;
                        match refusal {
                            Grant(error) => {
                                fail_turn(&control, &snapshot, error).await?;
                            }
                            HandlerExited(error) => {
                                recover(&control, &snapshot, error, None).await?;
                            }
                            LaneClosed(error) | Admission(error) => return Err(error),
                        }
                    }
                }
            }
            continue;
        }
        // Safe request boundary: tool groups are complete and no request is in
        // flight. A reported input over the threshold compacts here, one step
        // after the large request; the new snapshot is then read again.
        let snapshot = snapshot;
        let join_notified = slot.proactive_join_done.clone().notified_owned();
        tokio::pin!(join_notified);
        join_notified.as_mut().enable();
        let mut jobs = slot.proactive_job.lock().await;
        if matches!(*jobs, proactive::ThreadJob::Joining) {
            drop(jobs);
            drop(boundary_guard);
            tokio::select! {
                _ = slot.stop.cancelled() => { drain_and_stop(&control, &slot.run_id, &thread).await; return Ok(()); },
                _ = turn_binding.cancel.cancelled() => continue,
                _ = join_notified => {}
            }
            continue;
        }
        if matches!(*jobs, proactive::ThreadJob::Idle)
            && let Some(plan) = proactive::preflight(&control, &snapshot).await?
        {
            drop(boundary_guard);
            let job = proactive::spawn_background(
                control.clone(),
                *snapshot.clone(),
                slot.clone(),
                boundary.clone(),
                slot.stop.clone(),
                plan,
            );
            *jobs = proactive::ThreadJob::Retained(job);
            if let proactive::ThreadJob::Retained(job) = &mut *jobs {
                job.wait_started().await?;
            }
            drop(jobs);
            boundary_guard = tokio::select! {biased;
                _=slot.stop.cancelled()=>{drain_and_stop(&control,&slot.run_id,&thread).await;return Ok(());},
                _=turn_binding.cancel.cancelled()=>continue,
                guard=boundary.lock()=>guard,
            };
        } else {
            drop(jobs);
        }
        let refreshed = instructions
            .refresh(&control, snapshot, &request_slot)
            .await;
        if turn_binding.cancel.is_cancelled() {
            continue;
        }
        let Some(snapshot) = refreshed? else {
            continue;
        };
        let rate_client = match model_client(&control, &snapshot) {
            Ok(client) => client,
            Err(error) => {
                fail_turn(&control, &snapshot, error).await?;
                continue;
            }
        };
        let Some(connection) = clients.connections.get(&snapshot.profile) else {
            fail_turn(
                &control,
                &snapshot,
                invalid("Model connection not configured"),
            )
            .await?;
            continue;
        };
        let mut caller = ConversationCaller {
            control: &control,
            slot: &request_slot,
            client: &rate_client,
            snapshot: *snapshot,
            instruction: instructions.body(),
            output_limit: None,
            context_tail: None,
            replacement: None,
            replacement_input: None,
            context_start_gate: turn_binding.start_gate.clone(),
            boundary: crate::compaction::boundary::Boundary::new(&boundary, boundary_guard),
        };
        let mut partial_attempts = Vec::new();
        let mut result = execute_request(
            RequestScope {
                database: &control.store.database,
                client: &rate_client,
                connection,
                kind: AttemptKind::Conversation,
                run: Some(&slot.run_id),
                adapt_after_transient: connection.auto_trim_on_disconnect,
                human_retry: caller.snapshot.human_retry,
            },
            &mut caller,
            &mut retry_budget,
            &turn_binding.cancel,
            &mut partial_attempts,
        )
        .await;
        use replacement::ReplacementExecution;
        let mut replacement_result = ReplacementExecution::NotAdmitted;
        if let Ok(Execution::Finished {
            attempt,
            outcome,
            context,
            rejected_input: Some(input),
            ..
        }) = &result
            && let Err(failure) = outcome.as_ref()
            && !turn_binding.cancel.is_cancelled()
            && context.manifest.iter().any(|entry| entry.state == "ready")
            && let Some(cut) = replacement::Cut::for_request(&caller.snapshot, &rate_client, input)
            && let Some(baseline) = replacement::Baseline::read(
                &control,
                &caller.snapshot.thread,
                turn_binding.cancel.clone(),
            )
            .await?
            && let Some(candidates) = baseline.candidates(
                &cut,
                input,
                context,
                &caller.snapshot,
                caller.context_tail.as_ref().is_some_and(Option::is_some),
            )
        {
            caller.release_pins();
            caller.replacement_input = Some(context.clone());
            caller.replacement = Some(replacement::Replacement::new(
                candidates,
                attempt,
                &failure.error,
            ));
            let replaced = execute_request(
                RequestScope {
                    database: &control.store.database,
                    client: &rate_client,
                    connection,
                    kind: AttemptKind::Conversation,
                    run: Some(&slot.run_id),
                    adapt_after_transient: false,
                    human_retry: caller.snapshot.human_retry,
                },
                &mut caller,
                &mut retry::RetryBudget::default(),
                &turn_binding.cancel,
                &mut partial_attempts,
            )
            .await;
            replacement_result = match replaced {
                Ok(finished @ Execution::Finished { .. }) => {
                    ReplacementExecution::Finished(finished)
                }
                Ok(Execution::RunCeilingReached) => continue,
                Ok(_) => ReplacementExecution::NotAdmitted,
                Err(error) if error.code == ErrorCode::OperationConflict => {
                    ReplacementExecution::NotAdmitted
                }
                Err(error) => return Err(error),
            };
        }
        caller.release_pins();
        let replacement_finished = match replacement_result {
            ReplacementExecution::Finished(finished) => {
                result = Ok(finished);
                true
            }
            ReplacementExecution::NotAdmitted => false,
        };
        let output_limit = caller.output_limit;
        let snapshot = caller.snapshot;
        let mut request_boundary = caller.boundary;
        let (attempt, outcome, prepared, adaptation, decision) = match result {
            Ok(Execution::Finished {
                attempt,
                outcome,
                context,
                failure_decision,
                ..
            }) => (attempt, *outcome, Some(context), false, failure_decision),
            Ok(Execution::AdaptationSuggested {
                attempt,
                failure,
                decision,
            }) => (attempt, Err(*failure), None, true, Some(decision)),
            Ok(Execution::InputChanged | Execution::Fenced | Execution::RunCeilingReached) => {
                continue;
            }
            Ok(Execution::BudgetExhausted) => {
                fail_turn(
                    &control,
                    &snapshot,
                    ApiError::new(ErrorCode::IoFailed, "Model retry budget exhausted"),
                )
                .await?;
                continue;
            }
            Err(error) if error.code == ErrorCode::OperationConflict => continue,
            Err(error) => {
                if slot.stop.is_cancelled() {
                    drain_and_stop(&control, &slot.run_id, &thread).await;
                }
                return Err(error);
            }
        };
        #[cfg(test)]
        if outcome.is_ok() {
            let barrier = control.received_reply_barrier.lock().unwrap().take();
            if let Some((received, release)) = barrier {
                let _ = received.send(());
                let _ = release.await;
            }
        }
        if turn_binding.cancel.is_cancelled() || slot.stop.is_cancelled() {
            match (outcome, &output_limit) {
                (Ok(_), _) | (Err(_), Some(_)) => {
                    let current = snapshot.clone();
                    let saved = attempt.clone();
                    let clock = control.change_clock.clone();
                    let end_limit = output_limit.clone();
                    control
                        .store
                        .database
                        .call(move |db| {
                            let tx = db.transaction()?;
                            let rejected = reject_adoption(&tx, &current, &saved)?;
                            let kept = if rejected {
                                clock.keep_commentary(
                                    &tx,
                                    &current.thread,
                                    Some(&saved),
                                    Some(&current.run),
                                    Some(&current.turn),
                                )?
                            } else {
                                None
                            };
                            tx.commit()?;
                            if let Some(kept) = kept {
                                clock.publish_terminal(
                                    db,
                                    [current.thread.as_str()],
                                    None,
                                    None,
                                    vec![],
                                    None,
                                    &[kept],
                                    None,
                                    end_limit,
                                    &[],
                                );
                            }
                            Ok(())
                        })
                        .await
                        .map_err(storage_error)?;
                }
                (Err(failure), None) if !slot.stop.is_cancelled() => {
                    let body = model::request_path::interrupted_failure_body(&attempt, &failure);
                    record_interrupted_outcome(&control, &snapshot, &body).await?;
                }
                (Err(_), None) => {}
            }
            if slot.stop.is_cancelled() {
                drain_and_stop(&control, &slot.run_id, &thread).await;
                return Ok(());
            }
            control.changed(&thread);
            continue;
        }
        let response = match (outcome, output_limit) {
            (Ok(value), _) => {
                retry_budget.clear_usage_limit_retry_bypass();
                if let Some(observation) = &value.stream_observation {
                    // Fixed, bounded classifications only. Adoption owns the received audit data.
                    for difference in &observation.differences {
                        control.diagnostics.record_model_stream_difference(
                            crate::diagnostics::DiagnosticIds {
                                attempt_id: None,
                                thread_id: Some(snapshot.thread.clone()),
                                run_id: Some(snapshot.run.clone()),
                                turn_id: Some(snapshot.turn.clone()),
                                execution_id: None,
                            },
                            &attempt,
                            difference,
                        );
                    }
                    for field in &observation.delta_differences {
                        control.diagnostics.record_model_stream_delta_difference(
                            crate::diagnostics::DiagnosticIds {
                                attempt_id: None,
                                thread_id: Some(snapshot.thread.clone()),
                                run_id: Some(snapshot.run.clone()),
                                turn_id: Some(snapshot.turn.clone()),
                                execution_id: None,
                            },
                            &attempt,
                            *field,
                        );
                    }
                }
                value
            }
            (Err(failure), Some(limit)) => model::ModelResponse::truncated(failure, limit),
            (Err(failure), None) => {
                control.diagnostics.record_model_failure(
                    crate::diagnostics::DiagnosticIds {
                        attempt_id: None,
                        thread_id: Some(snapshot.thread.clone()),
                        run_id: Some(snapshot.run.clone()),
                        turn_id: Some(snapshot.turn.clone()),
                        execution_id: None,
                    },
                    &attempt,
                    &failure.error,
                );
                if replacement_finished {
                    // The reason is this attempt's own model error (#752).
                    let mut details = json!(failure.error);
                    details["attempt_id"] = json!(attempt);
                    recover_with_observation(
                        &control,
                        &snapshot,
                        ApiError::new(ErrorCode::IoFailed, failure.error.message.clone())
                            .details(details),
                        Some(attempt),
                        None,
                        partial_attempts,
                        None,
                    )
                    .await?;
                    continue;
                }
                {
                    retry::retry_or_recover(
                        &control,
                        &snapshot,
                        &request_slot,
                        attempt,
                        failure,
                        adaptation,
                        decision.expect("non-cancelled failure has an executor decision"),
                        &mut retry_budget,
                        &mut overflow,
                        &mut request_boundary,
                        partial_attempts,
                    )
                    .await?;
                }
                drop(request_boundary);
                continue;
            }
        };
        let prepared = prepared.expect("successful response has a committed attempt context");
        let _boundary_guard = request_boundary.into_guard();
        let group = if response.calls.is_empty() {
            None
        } else {
            Some(id())
        };
        let may_execute = adopt_response(
            &control,
            &snapshot,
            &attempt,
            &response,
            prepared.clone(),
            group.clone(),
            partial_attempts,
        )
        .await?;
        if !may_execute {
            continue;
        }
        retry_budget.succeeded();
        overflow.succeeded();
        drop(prepared);
        let Some(group) = group else {
            continue;
        };
        run_tool_group(&control, &snapshot, &slot, &group, response.calls).await?;
    }
}

struct ConversationCaller<'a, 'b> {
    control: &'a Arc<Control>,
    slot: &'a DriverSlot,
    client: &'a HttpModelClient,
    snapshot: Snapshot,
    instruction: Option<&'a crate::instructions::CapturedHead>,
    output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
    context_tail: Option<Option<Value>>,
    replacement: Option<replacement::Replacement>,
    replacement_input: Option<Arc<crate::attachments::PreparedAttachments>>,
    context_start_gate: Arc<Mutex<bool>>,
    boundary: crate::compaction::boundary::Boundary<'b>,
}

impl RequestCaller for ConversationCaller<'_, '_> {
    type Context = Arc<crate::attachments::PreparedAttachments>;

    fn replacement_only(&self) -> bool {
        self.replacement.is_some()
    }

    fn reply_clock(&self) -> Option<Arc<super::ChangeClock>> {
        Some(self.control.change_clock.clone())
    }

    fn pause<'a, T: Send + 'a>(
        &'a mut self,
        cancel: &'a CancellationToken,
        wait: impl Future<Output = T> + Send + 'a,
    ) -> futures_util::future::BoxFuture<'a, Option<T>> {
        Box::pin(async move {
            self.boundary
                .pause(cancel, WaitCancellation::Interruptible, wait)
                .await
                .ok()
        })
    }
    fn release_pins(&mut self) {
        self.snapshot.input.take();
    }

    async fn prepare(
        &mut self,
        waited: bool,
    ) -> Result<Option<PreparedInput<Self::Context>>, ApiError> {
        if waited || self.snapshot.input.is_none() {
            let Next::Ready(refreshed) = next_with_clients(
                self.control,
                &self.snapshot.thread,
                &self.slot.run_id,
                self.snapshot.clients.clone(),
                Some(self.snapshot.profile.clone()),
                None,
            )
            .await?
            else {
                return Ok(None);
            };
            let binding = refreshed.bind_input(self.control, self.slot).await?;
            if binding.cancel.is_cancelled() {
                return Ok(None);
            }
            if refreshed.turn != self.snapshot.turn
                || refreshed.generation != self.snapshot.generation
                || refreshed.selection != self.snapshot.selection
                || refreshed.profile_revision != self.snapshot.profile_revision
            {
                return Ok(None);
            }
            self.snapshot = *refreshed;
        }
        if self.context_tail.is_none() {
            let cancel = &self.slot.stop;
            let result = self
                .boundary
                .pause(
                    cancel,
                    WaitCancellation::Owned,
                    context_tail::collect(
                        self.control,
                        &self.snapshot,
                        cancel,
                        self.context_start_gate.clone(),
                    ),
                )
                .await;
            let Ok(tail) = result else {
                return Ok(None);
            };
            self.context_tail = Some(tail?);
        }
        let replacement_input = self.replacement_input.take();
        if self.replacement.is_some() && replacement_input.is_none() {
            return Ok(None);
        }
        prepare_attempt(
            self.control,
            &mut self.snapshot,
            self.slot,
            self.instruction,
            self.client,
            self.context_tail.as_ref().and_then(Option::as_ref),
            self.replacement.as_ref().zip(replacement_input.as_deref()),
        )
        .await
    }

    fn unsuccessful_attempt_committed(
        &mut self,
        _attempt: &str,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
    ) {
        if let Some(limit) = output_limit {
            self.output_limit = Some(limit);
        }
    }

    fn attempt_changed(&self) {
        publish_attempt_change(self.control, &self.snapshot.thread);
    }

    async fn observe<'a>(
        &'a mut self,
        attempt: &'a str,
    ) -> Option<model::request_path::Observer<'a>> {
        self.attempt_changed();
        Some(
            stream_observer(
                self.control,
                &self.snapshot.thread,
                attempt,
                self.snapshot
                    .input
                    .as_ref()
                    .and_then(super::replay::ReplayLease::selected_tail),
            )
            .await,
        )
    }
}

/// Announce an admitted attempt or a fresh reply reservation to History
/// readers. Attempt projection can change without changing Run/Turn
/// membership, so the Thread change preserves its active summary.
pub(super) fn publish_attempt_change(control: &Control, thread: &str) {
    control.change_clock.record_active_preserving_notice(thread);
    control.notify_thread_changed(thread, false);
}

#[derive(Debug, PartialEq, Eq)]
enum RecoveryDisposition {
    Stale,
    Parked,
    AgentWakeFailed,
    NoticeOnlyFailed,
}

async fn fail_turn(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    error: ApiError,
) -> Result<(), ApiError> {
    let disposition = recover(control, snapshot, error.clone(), None).await?;
    if disposition == RecoveryDisposition::NoticeOnlyFailed && !error.is_storage_failure() {
        Ok(())
    } else {
        Err(error)
    }
}

/// A retry of the same Turn reuses its durable snapshot, including the explicit
/// observation that AGENTS.md was absent. New Turns alone re-observe the file.
async fn turn_instructions(
    control: &Control,
    snapshot: &Snapshot,
) -> Result<Option<crate::instructions::CapturedHead>, ApiError> {
    use crate::instructions::CapturedHead;
    let turn = snapshot.turn.clone();
    let saved = control.store.database.call(move |db| Ok(db.query_row(
        "SELECT s.body,s.content_hash,s.observed_size FROM turn t JOIN instruction_snapshot s ON s.id=t.instruction_snapshot_id WHERE t.id=?1",
        [turn], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<i64>>(2)?))
    ).optional()?)).await.map_err(storage_error)?;
    if let Some((body, hash, size)) = saved {
        return CapturedHead::decode(body, &hash, size.is_some()).map(Some);
    }
    let thread = snapshot.thread.clone();
    let launch = control.launch.clone();
    let (global, components, project_enabled) = control
        .store
        .database
        .call(move |db| {
            Ok((
                super::layers::capture_globals(db, &launch.layers)?,
                super::layers::scoped_layers(db, Some(&thread))?,
                db.query_row(
                    "SELECT agents_enabled FROM thread WHERE id=?1",
                    [&thread],
                    |r| r.get(0),
                )?,
            ))
        })
        .await
        .map_err(storage_error)?;
    let (head, warnings) = control
        .store
        .instructions
        .prepare_head(
            snapshot.cwd.clone(),
            snapshot.agents.clone(),
            project_enabled,
            global,
            components,
            request::CORE_PREAMBLE,
        )
        .await?;
    let (body, hash) = head.encode();
    let turn = snapshot.turn.clone();
    let path = snapshot.agents.to_string_lossy().into_owned();
    let size = head.local.as_ref().map(|text| text.len() as i64);
    control.store.database.call(move|db| {
        let tx=db.transaction()?;
        let (thread,run):(String,String)=tx.query_row("SELECT thread_id,run_id FROM turn WHERE id=?1",[&turn],|r|Ok((r.get(0)?,r.get(1)?)))?;
        let previous:Option<(String,String,String)>=tx.query_row("SELECT s.source_path,s.content_hash,s.id FROM turn t JOIN instruction_snapshot s ON s.id=t.instruction_snapshot_id WHERE t.thread_id=?1 AND t.id<>?2 ORDER BY t.created_at DESC,t.rowid DESC LIMIT 1",params![thread,turn],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let snapshot_id=match previous {
            Some((previous_path, previous_hash, snapshot_id)) if previous_path == path && previous_hash == hash => snapshot_id,
            previous=>{
                let before = match previous {
                    Some((path, _, id)) => crate::instructions::saved_file_facts(&tx, &id, path)?,
                    None => None,
                };
                let after = head.file_facts(path.clone());
                let had_files = before.as_ref().is_some_and(|facts| facts.any_present());
                let has_files = after.any_present();
                if (had_files || has_files) && before.as_ref() != Some(&after) {
                    use super::notification::{Fact,Observation};
                    let observation=if !has_files {Observation::Removed} else if !had_files {Observation::FirstSeen} else {Observation::Updated};
                    super::context::record_fact(&tx,&thread,"instructions_observed",json!({"kind":"shellboy","run_id":run}),json!({"before":before,"after":after}),&now(),Fact::InstructionsObserved{observation})?;
                }
                let snapshot_id = id();
                tx.execute("INSERT INTO instruction_snapshot(id,source_path,content_hash,body,observed_size,created_at) VALUES(?1,?2,?3,?4,?5,?6)",params![snapshot_id,path,hash,body,size,now()])?;
                snapshot_id
            }
        };
        tx.execute("UPDATE turn SET instruction_snapshot_id=?2 WHERE id=?1",params![turn,snapshot_id])?;
        let warnings = (!warnings.is_empty()).then(|| json!(warnings).to_string());
        tx.execute("UPDATE run SET instruction_warnings_json=?2 WHERE id=?1", params![run,warnings])?;
        tx.commit()?;
        Ok(Some(head))
    }).await.map_err(storage_error)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
async fn next(control: &Arc<Control>, thread: &str, run_id: &str) -> Result<Next, ApiError> {
    next_with_clients(
        control,
        thread,
        run_id,
        control.store.clients.snapshot(),
        preparation_profile(control, thread).await?,
        None,
    )
    .await
}

async fn preparation_profile(control: &Control, thread: &str) -> Result<Option<String>, ApiError> {
    let thread = thread.to_owned();
    control
        .store
        .database
        .call(move |db| {
            Ok(db
                .query_row(
                    "SELECT profile_id FROM thread WHERE id=?1",
                    [&thread],
                    |r| r.get(0),
                )
                .optional()?)
        })
        .await
        .map_err(storage_error)
}

async fn refuse_wake(
    control: &Arc<Control>,
    wake: &mut Option<ChosenWake>,
    error: ApiError,
    slot: &DriverSlot,
    guard: tokio::sync::MutexGuard<'_, ()>,
) -> Result<(), ApiError> {
    if error.is_storage_failure() {
        return Err(error);
    }
    let chosen = wake.as_ref().expect("only a chosen wake can be refused");
    if slot.stop.is_cancelled()
        || slot.turn.lock().await.as_ref().is_some_and(|binding| {
            binding.turn == chosen.target.turn && binding.cancel.is_cancelled()
        })
    {
        return Ok(());
    }
    if control.shell.starts_closed() {
        drop(guard);
        slot.stop.cancelled().await;
        return Ok(());
    }
    recover_target(
        control,
        chosen.target.clone(),
        error,
        None,
        None,
        Vec::new(),
        None,
    )
    .await?;
    *wake = None;
    Ok(())
}

async fn next_with_clients(
    control: &Arc<Control>,
    thread: &str,
    run_id: &str,
    clients: Arc<model::http::ClientSnapshot>,
    observed_profile: Option<String>,
    held_wake: Option<&ChosenWake>,
) -> Result<Next, ApiError> {
    let thread_id = thread.to_owned();
    let run_target = run_id.to_owned();
    let thread = thread_id.clone();
    let run_id = run_target.clone();
    let index = control.index.clone();
    let replay = control.replay.clone();
    let mut config = (*control.store.config).clone();
    let shutting_down = control.shell.start_gate();
    let wakes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let committed_wakes = wakes.clone();
    let clock = control.change_clock.clone();
    let wait_wakes = control.waits.keyed.clone();
    // An agent's reported background work keeps the Run live like an owned shell (#713).
    let agent_profile = observed_profile
        .as_deref()
        .is_some_and(|profile| clients.agent(profile).is_some());
    config.connections = clients.connections.clone();
    let wake_chosen = held_wake.is_some();
    enum Choice {
        Fresh(super::agent_handlers::AgentInputDecision),
        Held(ChosenWake),
    }
    let choice = if let Some(held) = held_wake {
        Choice::Held(held.clone())
    } else {
        Choice::Fresh(
            control
                .prepare_agent_input(
                    &thread_id,
                    &run_target,
                    agent_profile.then_some(clients.as_ref()),
                )
                .await?,
        )
    };
    let ended_work = match &choice {
        Choice::Fresh(decision) => &decision.ended_work[..],
        Choice::Held(_) => &[],
    };
    let ended_settings = ended_work
        .iter()
        .map(|work| work.setting())
        .collect::<Vec<_>>();
    let live_clients = control.store.clients.snapshot();
    #[cfg(test)]
    let fail_replacement_input = if ended_settings.is_empty() {
        false
    } else {
        let mut fault = control.agent_handlers.replacement_input_fault.lock().await;
        fault.as_deref() == Some(&thread_id) && fault.take().is_some()
    };
    #[cfg(test)]
    let fail_held_preparation = wake_chosen
        && control
            .pause_agent_preparation(
                &thread_id,
                super::agent_handlers::FinishCutAt::HeldPreparationStorage,
            )
            .await;
    let result = control.store.database.call(move|db|{
        let tx=db.transaction()?;
        #[cfg(test)]
        if fail_held_preparation {
            return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None).into());
        }
        let status:Option<(String,Option<String>)>=tx.query_row("SELECT state,stop_reason FROM run WHERE thread_id=?1 AND id=?2",params![thread,run_id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        match status.as_ref().map(|(state, reason)| (state.as_str(), reason.as_deref())) {
            Some(("stopping", _)) if matches!(choice, Choice::Held(_)) => return Ok((Next::Drain, choice)),
            Some(("stopping", Some(super::state::MODEL_REQUEST_CEILING_REACHED))) => return Ok((Next::Drain, choice)),
            Some(("live", _)) => {},
            _ => return Ok((Next::Done, choice)),
        }
        let mut turn = super::agent_handlers::open_agent_decision_turn(&tx, &run_id)?;
        let profile: Option<String> = tx.query_row("SELECT profile_id FROM thread WHERE id=?1", [&thread], |r| r.get(0)).optional()?;
        match &choice {
            Choice::Fresh(fresh) if turn != fresh.open_turn || profile != observed_profile => return Ok((Next::Recheck, choice)),
            Choice::Held(held) => {
                let generation: Option<i64> = tx.query_row("SELECT generation FROM turn WHERE id=?1", [&held.target.turn], |r| r.get(0)).optional()?;
                if turn.as_deref() != Some(&held.target.turn) || generation != Some(held.target.generation) { return Ok((Next::Gone, choice)); }
                if profile.as_deref() != Some(&held.target.profile) || !live_clients.agent(&held.target.profile).is_some_and(|agent| agent.same_generation(&held.definition)) {
                    return Err(ApiError::new(ErrorCode::OperationConflict, "Agent wake connection is no longer current").into());
                }
            }
            Choice::Fresh(_) => {}
        }
        let mut keys = Vec::new();
        let mut committed = Vec::new();
        let mut execution = super::thread_execution::Effects::default();
        let mut named = super::named_requests::Batch::default();
        let run=run_id;
        let interrupted:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn WHERE run_id=?1 AND state IN ('preparing','running','waiting','recovery_wait') AND interrupt_requested_at IS NOT NULL)",[&run],|r|r.get(0))?;
        if interrupted {
            // A failed earlier driver can leave an adopted group unfinished.
            // Acknowledgement cannot pass it: wait for progress/stop rather
            // than filling the shared DB lane with an unbounded recheck loop.
            let blocked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN tool_group g ON g.turn_id=u.id WHERE u.run_id=?1 AND u.state IN ('preparing','running','waiting','recovery_wait') AND u.interrupt_requested_at IS NOT NULL AND g.state<>'completed')",[&run],|r|r.get(0))?;
            return Ok((if blocked {Next::Idle} else {Next::Recheck}, choice));
        }
        let had_turn = turn.is_some();
        let recovering:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn WHERE run_id=?1 AND state='recovery_wait')",[&run],|r|r.get(0))?;
        if recovering{return Ok((Next::Done, choice));}
        super::reply::deleted_senders_before_admission_tx(&tx, &thread, &now(), &mut keys, &mut committed, &mut named)?;
        let before_selection = history::selection_revision(&tx, &thread, history::ThreadScope::Live)?;
        let mut outputs = super::outputs::Batch::default();
        let attachment_count = super::attachment_delivery::apply_pending_with_outputs(&tx,&thread,Some(super::message_delivery::AdmittingRun { run: &run, turn: turn.as_deref() }),&now(),&mut outputs).map_err(crate::storage::StorageError::from)?;
        let attachment_blocked=super::attachment_delivery::has_pending_tx(&tx,&thread).map_err(crate::storage::StorageError::from)?;
        // A foreign shell group can still be running. Do not let a later human
        // receipt overtake its accepted addition. Roll back partial adoption;
        // the originating group's completion nudges this driver again.
        if attachment_blocked { return Ok((Next::Idle, choice)); }
        let driving: bool = tx.query_row(concat!("SELECT EXISTS(SELECT 1 FROM event e JOIN delivery d ON d.event_id=e.id WHERE d.recipient_id=?1 AND d.state='pending' AND ", driving_notice_sql!(), ")"),[&run],|r|r.get(0))?;
        // Messages held while an agent Turn was open start the next Turn, ahead of
        // background idling and Revisit; deliveries then join that Turn (#725).
        if turn.is_none() && !shutting_down.load(std::sync::atomic::Ordering::SeqCst) {
            turn=super::revisit::release_tx(&tx,&thread,&run,&now(),super::revisit::AGENT_TURN)?;
            if turn.is_some() { keys.push(Key::CallerInput(thread.clone())); }
        }
        if turn.is_none()&&(driving||attachment_count>0){
            turn=Some(super::state::create_turn_tx(&tx,&thread,&run,&now(),&now(),None)?);
        }
        if turn.is_none() {
            let owned:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM shell_execution WHERE owner_run_id=?1 AND state IN ('starting','running','stopping'))",[&run],|r|r.get(0))?;
            if owned || matches!(&choice, Choice::Fresh(fresh) if fresh.background) {return Ok((Next::Idle, choice));}
            // During shutdown, waiting Revisit messages are handed off at the next start.
            if shutting_down.load(std::sync::atomic::Ordering::SeqCst) && super::revisit::has_pending(&tx,&thread)? { return Ok((Next::Done, choice)); }
            turn=super::revisit::release_tx(&tx,&thread,&run,&now(),super::revisit::RUN_COMPLETION)?;
            if turn.is_some() { keys.push(Key::CallerInput(thread.clone())); }
            if turn.is_none() && !shutting_down.load(std::sync::atomic::Ordering::SeqCst)
                && super::reply::complete_tx(&tx,&thread,&run,&now())?.is_some() {
                turn=Some(super::state::create_turn_tx(&tx,&thread,&run,&now(),&now(),None)?);
            }
            if turn.is_none() {
                // Shutdown order: the gate closes at freeze, then the interrupted context is captured,
                // then `begin_shutdown` cancels the stop token, whose drain saves `stopped` with
                // `app_shutdown`. The shutdown itself ends the handler or shell that kept this Run
                // live, and that exit must not complete it, nor drain it before the capture (#759):
                // wait for the token (or a nudge, which asks again and gets this answer).
                if shutting_down.load(std::sync::atomic::Ordering::SeqCst) { return Ok((Next::Idle, choice)); }
                let revision = history::selection_revision(&tx, &thread, history::ThreadScope::Live)?;
                super::message_delivery::append_admitted_tx(&tx,&thread,revision as u64,Some(super::message_delivery::AdmittingRun { run: &run, turn: None }),&[],&now())?;
                let at = now();
                super::state::complete_idle_run(&tx, &run)?;
                let reply_wakes = super::reply::terminal_tx(&tx, &run, &at, &mut keys, (&mut committed, &mut execution))?;
                let history_mutation = super::change_clock::HistoryMutation::since(&tx, &thread, before_selection);
                tx.commit()?;
                wakes.lock().unwrap().extend(reply_wakes);
                clock.publish_terminal_with_outputs(db, std::iter::once(thread.as_str()).chain(committed.iter().map(String::as_str)), Some(super::change_clock::SelectedPathMutation::saved(&thread, history_mutation)), Some(&named), std::iter::once(thread.as_str()).chain(execution.iter()).collect(), None, &[], None, None, &[], Some(&outputs), &[]);
                keys.extend([super::wait::wakes::Key::Run(run), super::wait::wakes::Key::ThreadSettled(thread)]);
                wait_wakes.publish(keys);
                return Ok((Next::Done, choice));
            }
        }
        let turn=turn.expect("an active or Revisit Turn was established");
        if agent_profile && matches!(&choice, Choice::Fresh(fresh) if !fresh.cleanup_confirmed) { return Ok((Next::UnconfirmedAgentCleanup, choice)); }
        let wake_settings = if let Choice::Held(held) = &choice {
            Some((held.token.clone(), held.settings.clone()))
        } else if let Choice::Fresh(fresh) = &choice && let Some(view) = &fresh.view {
            use super::notification::Setting;
            let (profile, cwd, saved_session): (String, String, Option<String>) = tx.query_row(
                "SELECT profile_id,cwd,backend_session FROM thread WHERE id=?1", [&thread], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if view.slot.connection() != profile {
                return Ok((Next::ReplaceAgentSession(view.clone(), Some(Setting::Connection)), choice));
            }
            if had_turn && view.wake_turn.as_deref() == Some(&turn) {
                Some((view.token.clone(), view.settings.clone()))
            } else {
                if view.settings.cwd != std::path::Path::new(&cwd) {
                    return Ok((Next::ReplaceAgentSession(view.clone(), Some(Setting::Cwd)), choice));
                }
                let saved_session = saved_session.as_deref().and_then(|raw| {
                    clients.agent(&profile).and_then(|agent| {
                        crate::config::AgentSession::recover(raw, &profile, &agent.definition)
                    })
                });
                if view.session_id != saved_session {
                    return Ok((Next::ReplaceAgentSession(view.clone(), None), choice));
                }
                None
            }
        } else { None };
        for setting in ended_settings {
            super::context::record_ended_agent_work(&tx, &thread, setting, &now())?;
        }
        index.record_context_observations_tx(&tx,&thread,&now()).map_err(crate::storage::StorageError::from)?;
        // Context-only observations have no delivery until an actual Turn is
        // already runnable: settings never wake background/recovery waits.
        tx.execute("INSERT OR IGNORE INTO delivery(event_id,recipient_id,state) SELECT e.id,?2,'pending' FROM event e WHERE e.target_thread_id=?1 AND e.kind='context_changed' AND e.id NOT GLOB 'reply-admission-?*' AND e.target_run_id IS NULL AND json_extract(e.payload_ref_json,'$.kind') IS NOT 'interruption_capture_row' AND json_extract(e.payload_ref_json,'$.kind') IS NOT 'interruption_capture_header' AND (json_extract(e.payload_ref_json,'$.kind') IS NOT 'agents_reference' OR json_extract(e.payload_ref_json,'$.change.excluded_turn_id') IS NOT ?3) AND NOT EXISTS(SELECT 1 FROM delivery d WHERE d.event_id=e.id AND d.state='processed')",params![thread,run,turn])?;
        // An autonomous wake does not prompt the agent. Leave live offers pending
        // so they start a prompted Turn after the wake, without claiming a duty here.
        let prompted = wake_settings.is_none();
        if prompted {
            super::reply::offer_unadmitted_outcomes_tx(&tx,&thread,&run)?;
        }
        let events:Vec<(String,String)>=tx.prepare("SELECT e.id,json_object('event_id',e.id,'kind',e.kind,'payload',json(e.payload_ref_json)) FROM event e JOIN delivery d ON d.event_id=e.id WHERE d.recipient_id=?1 AND d.state='pending' AND (?3 OR e.kind<>'reply_outcome') AND NOT (e.kind='context_changed' AND e.id GLOB 'reply-admission-?*') AND json_extract(e.payload_ref_json,'$.kind') IS NOT 'interruption_capture_row' AND json_extract(e.payload_ref_json,'$.kind') IS NOT 'interruption_capture_header' AND (json_extract(e.payload_ref_json,'$.kind') IS NOT 'agents_reference' OR json_extract(e.payload_ref_json,'$.change.excluded_turn_id') IS NOT ?2) AND (e.kind<>'context_changed' OR NOT EXISTS(SELECT 1 FROM delivery done WHERE done.event_id=e.id AND done.state='processed')) ORDER BY e.created_at,e.id")?.query_map(params![run,turn,prompted],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<Result<_,_>>()?;
        let mut snapshot=tx.query_row("SELECT u.generation,t.selection_revision,t.profile_revision,t.profile_id,t.model_id,t.effort,t.reasoning_epoch,t.cwd,COALESCE((SELECT s.source_path FROM instruction_snapshot s WHERE s.id=u.instruction_snapshot_id),t.agents_path),t.max_tokens,u.recovery_reason_json FROM turn u JOIN thread t ON t.id=u.thread_id WHERE u.id=?1",[&turn],|r|Ok(Snapshot{clients:clients.clone(),thread:thread.clone(),run:run.clone(),turn:turn.clone(),generation:r.get(0)?,human_retry:super::usage_limit_retry::is_human_retry(r.get::<_, Option<String>>(10)?.as_deref(), r.get(0)?),selection:r.get(1)?,profile_revision:r.get(2)?,agent_wake:None,profile:r.get(3)?,model:r.get(4)?,effort:r.get(5)?,max_tokens:r.get::<_,Option<i64>>(9)?.map(|v|v as u64),epoch:r.get(6)?,cwd:PathBuf::from(r.get::<_,String>(7)?),agents:PathBuf::from(r.get::<_,String>(8)?),cache_comparison_response_id:None,cache_diagnostics_enabled:false,input_bytes:None,input:None,agent_input:None,receipts:vec![],events:Arc::default(),selected_input:PreparedTurnInput::default()}))?;
        if let Some((token, settings)) = wake_settings {
            snapshot.agent_wake = Some(token);
            snapshot.cwd = settings.cwd;
            snapshot.model = settings.model;
            snapshot.effort = settings.effort;
        }
        if config.connections.get(&snapshot.profile).is_some_and(|c| c.prompt_cache_diagnostics) {
            snapshot.cache_comparison_response_id = model::cache_diagnostics::last_response_id(&tx, &thread)?;
        }
        let (receipts, plan)=super::message_delivery::plan_turn_input(&tx,&thread,&turn,&now())?;
        snapshot.receipts=receipts;
        super::message_delivery::append_admission_plan_tx(&tx,&thread,snapshot.selection as u64,Some(super::message_delivery::AdmittingRun { run: &run, turn: Some(&turn) }),&plan,&now())?;
        for (event,payload)in &events {
            let admission = notification_admission::admit_notification_tx(&tx,&thread,&run,&turn,event,payload,&now())?;
            if let notification_admission::AdmissionOutcome::Inserted(event) | notification_admission::AdmissionOutcome::SameAdmission(event) = admission {
                super::reply::admit_tx(&tx, &thread, Some(super::message_delivery::AdmittingRun { run: &run, turn: Some(&turn) }), super::reply::AdmissionEvidence::LinkedNotification(event), &now())?;
            }
        }
        let offered = events.iter().map(|(id, _)| id.as_str()).collect();
        (snapshot.selected_input, snapshot.events) = super::message_delivery::select_turn_input(
            &tx, &thread, &run, &turn, &offered, snapshot.clients.agent(&snapshot.profile).is_some(),
        )?;
        #[cfg(test)]
        if fail_replacement_input {
            return Err(invalid("Injected replacement input failure").into());
        }
        // #183: after the delivered events, so a change notice and the new
        // context line arrive together. Only once the Turn's AGENTS reference
        // is fixed by its instruction snapshot; requests always follow that.
        let instructions_fixed:bool=tx.query_row("SELECT instruction_snapshot_id IS NOT NULL FROM turn WHERE id=?1",[&turn],|r|r.get(0))?;
        if instructions_fixed { snapshot.ensure_context_tx(&tx,&now())?; }
        snapshot.selection=history::selection_revision(&tx, &thread, history::ThreadScope::Any)?;
        let history_mutation = super::change_clock::HistoryMutation::between(before_selection, snapshot.selection);
        if snapshot.clients.agent(&snapshot.profile).is_some() {
            // The agent keeps its own context: read only what this Turn grants (#810).
            snapshot.agent_input=Some(Arc::new(AgentTurnInput {
                granted: super::replay::AgentInput::load(&tx,&thread,&snapshot.selected_input.nodes,snapshot.epoch)?,
                selected_tail: tx.query_row("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal DESC LIMIT 1",[&thread],|r|r.get(0)).optional()?,
            }));
            tx.commit()?;
        } else {
            snapshot.input=Some(replay.load_and_commit(tx,&thread)?);
        }
        clock.publish_terminal_with_outputs(db, std::iter::once(thread.as_str()).chain(committed.iter().map(String::as_str)), Some(super::change_clock::SelectedPathMutation::saved(&thread, history_mutation)), Some(&named), (!had_turn).then_some(thread.as_str()).into_iter().chain(execution.iter()).collect(), None, &[], None, None, &[], Some(&outputs), &[]);
        wait_wakes.publish(keys);Ok((Next::Ready(Box::new(snapshot)), choice))
    }).await.map_err(storage_error);
    let result = match result {
        Ok((Next::ReplaceAgentSession(view, setting), _)) => control
            .replace_agent_session(view, setting)
            .await
            .map(|()| Next::Recheck),
        Ok((Next::UnconfirmedAgentCleanup, _)) => Err(super::agent_handlers::unconfirmed_cleanup()),
        Ok((next, choice)) => {
            if let (Next::Ready(_), Choice::Fresh(decision)) = (&next, choice) {
                control
                    .acknowledge_ended_agent_work(decision.ended_work)
                    .await;
            }
            Ok(next)
        }
        Err(error) => Err(error),
    };
    if matches!(result, Ok(Next::Done | Next::Ready(_))) {
        let wakes = std::mem::take(&mut *committed_wakes.lock().unwrap());
        for thread in wakes {
            control.notify_thread_changed(&thread, false);
            control.kick_quiet(thread).await;
        }
        // The commit may have created a Turn and applied queued input: announce it now,
        // not at the later admit_attempt (compaction and the rate gate can delay that).
        control.notify_thread_changed(&thread_id, false);
    }
    if let Err(error) = &result
        && !wake_chosen
        && !error.is_storage_failure()
        && error.code != ErrorCode::OperationConflict
    {
        recover_preparation(control, thread_id, run_target, error.clone()).await?;
    }
    result
}

/// Preparation can fail before a Snapshot exists. Preserve the failed source,
/// and make that attempt explicit rather than re-kicking the same live Run.
async fn recover_preparation(
    control: &Arc<Control>,
    thread: String,
    run: String,
    error: ApiError,
) -> Result<(), ApiError> {
    let target_thread = thread.clone();
    let target_run = run.clone();
    let clock = control.change_clock.clone();
    let wait_wakes = control.waits.keyed.clone();
    let auto_retry = control.store.config.recovery.auto_retry_usage_limit;
    let (target, notices) = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        let live: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM run WHERE id=?1 AND thread_id=?2 AND state='live')",params![run,thread],|row|row.get(0))?;
        if !live { return Ok((None, Vec::new())); }
        let recovering: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM turn WHERE run_id=?1 AND state='recovery_wait')",[&run],|row|row.get(0))?;
        if recovering { return Ok((None, Vec::new())); }
        let active: Option<(String,i64)> = tx.query_row("SELECT id,generation FROM turn WHERE run_id=?1 AND state IN ('preparing','running','waiting')",[&run],|row|Ok((row.get(0)?,row.get(1)?))).optional()?;
        let (turn,generation) = match active {
            Some(target) => target,
            None => {
                let turn = super::state::create_turn_tx(&tx,&thread,&run,&now(),&now(),None)?;
                (turn,0)
            }
        };
        let mut outputs = super::outputs::Batch::default();
        let mut notices = super::reply::RecoveryNotices { auto_retry, ..Default::default() };
        let recovered = recover_turn_with_outputs(&tx,&thread,&run,&turn,generation,&error,(&mut outputs,&mut notices))?;
        tx.commit()?;
        if recovered {
            clock.publish_terminal_with_outputs(db, std::iter::once(thread.as_str()).chain(notices.changed.iter().map(String::as_str)), None, None, std::iter::once(thread.as_str()).chain(notices.execution.iter()).collect(), Some(&thread), &[], None, None, &[], Some(&outputs), &[]);
            wait_wakes.publish(Key::recovery(thread, run, turn.clone()));
        }
        Ok((recovered.then_some(turn), notices.wake))
    }).await.map_err(storage_error)?;
    wake_recovery_askers(control, notices).await;
    if let Some(turn) = target {
        control
            .diagnostics
            .record_preparation_failure(crate::diagnostics::DiagnosticIds {
                attempt_id: None,
                thread_id: Some(target_thread.clone()),
                run_id: Some(target_run.clone()),
                turn_id: Some(turn),
                execution_id: None,
            });
        control.notify_committed_recovery(&target_thread);
    }
    // Keep the original typed failure as the one driver error. The recovery
    // reason is persisted above; the caller must not silently report success.
    Ok(())
}

fn fail_recovery_notice_tx(
    tx: &rusqlite::Transaction<'_>,
    target: &RecoveryTarget,
    notices: &std::collections::BTreeSet<String>,
    error: &ApiError,
) -> Result<bool, crate::storage::StorageError> {
    let eligible: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id
         WHERE u.id=?1 AND r.id=?2 AND r.state='live' AND u.interrupt_requested_at IS NULL)",
        params![target.turn, target.run],
        |r| r.get(0),
    )?;
    if !eligible
        || notices.is_empty()
        || !super::state::fail_turn_tx(tx, &target.turn, target.generation, error)?
    {
        return Ok(false);
    }
    for event in notices {
        super::message_delivery::settle_notification_tx(tx, event, &target.run, None)?;
    }
    Ok(true)
}

async fn wake_recovery_askers(control: &Arc<Control>, askers: Vec<String>) {
    for thread in askers {
        control.notify_thread_changed(&thread, false);
        control.kick_quiet(thread).await;
    }
}

fn save_partial_attempts(
    tx: &rusqlite::Transaction<'_>,
    turn: &str,
    generation: i64,
    attempts: &[String],
) -> Result<(), crate::storage::StorageError> {
    for attempt in attempts {
        let body: String = tx.query_row(
            "SELECT error_json FROM model_attempt WHERE id=?1 AND turn_id=?2 AND generation=?3",
            params![attempt, turn, generation],
            |row| row.get(0),
        )?;
        let body = serde_json::from_str(&body)
            .map_err(|e| crate::storage::StorageError::Schema(e.to_string()))?;
        save_received_failure(tx, turn, &body)?;
    }
    Ok(())
}

fn reject_adoption(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &Snapshot,
    attempt: &str,
) -> rusqlite::Result<bool> {
    Ok(tx.execute("UPDATE model_attempt SET input_manifest_json=json_set(input_manifest_json,'$.adoption',json_object('outcome','not_adopted','reason','turn_fenced')) WHERE id=?1 AND turn_id=?2 AND generation=?3 AND (state IN ('completed','cancelled') OR (state='incomplete' AND json_extract(error_json,'$.error.kind')='output_limit')) AND json_type(input_manifest_json,'$.adoption') IS NULL",params![attempt,snapshot.turn,snapshot.generation])? == 1)
}

fn save_interrupted_outcome(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &Snapshot,
    body: &Value,
) -> Result<bool, crate::storage::StorageError> {
    // Interrupt owns a single generation increment; this audit is for that exact successor only.
    let interrupted: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM turn WHERE id=?1 AND generation=?2+1 AND interrupt_requested_at IS NOT NULL)", params![snapshot.turn,snapshot.generation], |row| row.get(0))?;
    if interrupted {
        save_received_failure(tx, &snapshot.turn, body)?;
    }
    Ok(interrupted)
}

async fn record_interrupted_outcome(
    control: &Control,
    snapshot: &Snapshot,
    body: &Value,
) -> Result<(), ApiError> {
    let snapshot = snapshot.clone();
    let body = body.clone();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            save_interrupted_outcome(&tx, &snapshot, &body)?;
            tx.commit()?;
            Ok(())
        })
        .await
        .map_err(storage_error)
}

fn live_outcome_generation(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &Snapshot,
) -> rusqlite::Result<bool> {
    tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id WHERE u.id=?1 AND u.generation=?2 AND u.state IN ('preparing','running','waiting') AND r.state='live')", params![snapshot.turn,snapshot.generation], |row| row.get(0))
}

async fn recover(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    error: ApiError,
    attempt: Option<String>,
) -> Result<RecoveryDisposition, ApiError> {
    recover_with_observation(control, snapshot, error, attempt, None, Vec::new(), None).await
}
struct AgentFailureReport {
    reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
    usage: Option<crate::usage::StandardUsage>,
    reason: Option<shellboy_protocol::agent::AgentFailureReason>,
}

async fn recover_with_observation(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    error: ApiError,
    attempt: Option<String>,
    observation: Option<trim_observation::DriverTrimObservation>,
    partial_attempts: Vec<String>,
    agent_report: Option<AgentFailureReport>,
) -> Result<RecoveryDisposition, ApiError> {
    recover_target(
        control,
        snapshot.into(),
        error,
        attempt,
        observation,
        partial_attempts,
        agent_report,
    )
    .await
}

async fn recover_target(
    control: &Arc<Control>,
    snapshot: RecoveryTarget,
    error: ApiError,
    attempt: Option<String>,
    observation: Option<trim_observation::DriverTrimObservation>,
    partial_attempts: Vec<String>,
    agent_report: Option<AgentFailureReport>,
) -> Result<RecoveryDisposition, ApiError> {
    let error = crate::config_setup::enrich(
        &control.store.config,
        Some(&snapshot.profile),
        Some(&snapshot.model),
        error,
    );
    // An attempt failure was already classified at the typed ModelError boundary.
    if attempt.is_none() {
        control.diagnostics.record(
            crate::diagnostics::DiagnosticEvent::ModelFailure,
            crate::diagnostics::DiagnosticIds {
                attempt_id: None,
                thread_id: Some(snapshot.thread.clone()),
                run_id: Some(snapshot.run.clone()),
                turn_id: Some(snapshot.turn.clone()),
                execution_id: None,
            },
        );
    }
    let thread_id = snapshot.thread.clone();
    // A Turn opened for an agent's own cycle has no person's input to keep for
    // a retry: it settles failed instead of entering recovery (#713).
    let wait_wakes = control.waits.keyed.clone();
    let reply_clock = control.change_clock.clone();
    let auto_retry_usage_limit = control.store.config.recovery.auto_retry_usage_limit;
    let (disposition, notices) = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let protected = super::message_delivery::protected_turn_input(&tx, &snapshot.thread, &snapshot.run, &snapshot.turn)?;
            let mut recovery_events = std::collections::BTreeSet::new();
            let mut other_driving = false;
            for event in snapshot.selected_input.events.iter().cloned().chain(
                super::message_delivery::attempt_events(&tx, &snapshot.run, &snapshot.turn)?
            ) {
                if event.recovery {
                    recovery_events.insert(event.id);
                } else {
                    other_driving |= event.driving;
                }
            }
            let wake = snapshot.wake && !protected;
            let mut error = error;
            let notice_failure = !protected && !wake && !other_driving
                && fail_recovery_notice_tx(&tx, &snapshot, &recovery_events, &error)?;
            // A wake Turn settles failed below and never parks, so it is never promised a resume.
            super::usage_limit_retry::set_hint(
                &tx,
                &snapshot.turn,
                auto_retry_usage_limit && !wake && !notice_failure,
                &mut error,
            )?;
            let mut outputs = super::outputs::Batch::default();
            let mut notices = super::reply::RecoveryNotices { auto_retry: auto_retry_usage_limit, ..Default::default() };
            let recovered = if notice_failure {
                true
            } else if wake {
                super::state::fail_turn_tx(&tx, &snapshot.turn, snapshot.generation, &error)?
            } else {
                recover_turn_with_outputs(
                    &tx,
                    &snapshot.thread,
                    &snapshot.run,
                    &snapshot.turn,
                    snapshot.generation,
                    &error,
                    (&mut outputs,&mut notices),
                )?
            };
            if !recovered {
                return Ok((RecoveryDisposition::Stale, Vec::new()));
            }
            save_partial_attempts(&tx, &snapshot.turn, snapshot.generation, &partial_attempts)?;
            let mut settled_delegated = None;
            if let Some(attempt) = &attempt {
                if snapshot.agent {
                    let body = json!({"kind":"agent_interrupted","error":error});
                    model::request_path::settle_incomplete_delegated_attempt(&tx, attempt, (&snapshot.turn, snapshot.generation), body, agent_report.as_ref().and_then(|report| report.usage), &now())?;
                    model::request_path::save_reported_selection(&tx, attempt, agent_report.as_ref().and_then(|report| report.reported_selection.as_ref()))?;
                    settled_delegated = Some(attempt);
                }
                if let Some(observation) = &observation {
                    observation.persist_trim(&tx, attempt)?;
                }
                let saved: String = tx.query_row("SELECT error_json FROM model_attempt WHERE id=?1 AND turn_id=?2 AND generation=?3", params![attempt,snapshot.turn,snapshot.generation], |r|r.get(0))?;
                let body = serde_json::from_str(&saved).map_err(|e| crate::storage::StorageError::Schema(e.to_string()))?;
                save_received_failure(&tx, &snapshot.turn, &body)?;
            }
            let kept = reply_clock.keep_commentary(&tx, &snapshot.thread, None, Some(&snapshot.run), Some(&snapshot.turn))?;
            if let Some(attempt) = settled_delegated {
                reply_clock.commit_terminal_attempt(tx, &snapshot.thread, attempt)?;
            } else {
                tx.commit()?;
            }
            let kept: Vec<_> = kept.into_iter().collect();
            reply_clock.publish_terminal_with_outputs(db, std::iter::once(snapshot.thread.as_str()).chain(notices.changed.iter().map(String::as_str)), None, None, std::iter::once(snapshot.thread.as_str()).chain(notices.execution.iter()).collect(), (!notice_failure).then_some(snapshot.thread.as_str()), &kept,
                settled_delegated.map(|attempt| (attempt.as_str(), agent_report.and_then(|report| report.reason))), None, &[], Some(&outputs), &[]);
            wait_wakes.publish(Key::recovery(snapshot.thread, snapshot.run, snapshot.turn));
            Ok((if notice_failure { RecoveryDisposition::NoticeOnlyFailed } else if wake { RecoveryDisposition::AgentWakeFailed } else { RecoveryDisposition::Parked }, notices.wake))
        })
        .await
        .map_err(storage_error)?;
    wake_recovery_askers(control, notices).await;
    if matches!(
        disposition,
        RecoveryDisposition::Parked | RecoveryDisposition::AgentWakeFailed
    ) {
        control.notify_committed_recovery(&thread_id);
    } else {
        // Local observers may be waiting for work to settle even when this report is stale.
        control.notify_thread_changed(&thread_id, false);
    }

    Ok(disposition)
}
pub(super) async fn stop_without_driver(control: &Arc<Control>, run_id: &str) -> bool {
    match try_stop_without_driver(control, run_id).await {
        Ok(()) => true,
        Err(error) => {
            control.record_stop_settlement_failure(run_id, error).await;
            false
        }
    }
}

async fn try_stop_without_driver(control: &Arc<Control>, run_id: &str) -> Result<(), StorageError> {
    loop {
        let run = run_id.to_owned();
        let target: Option<(String, String)> = control
            .store
            .database
            .call(move |db| {
                Ok(db
                    .query_row("SELECT thread_id,state FROM run WHERE id=?1", [run], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?)
            })
            .await?;
        let Some((thread, state)) = target else {
            return Ok(());
        };
        if state != "stopping" {
            return Ok(());
        }

        // Prejoin an already-inactive exact Run before taking its Thread boundary.
        // The ownership state is checked again below at the actual boundary cut.
        control
            .live
            .cancel_join_inactive_proactive_job_for_run(&thread, run_id)
            .await;
        let boundary = control.boundary(&thread).await;
        let boundary_guard = boundary.lock().await;
        let state_run = run_id.to_owned();
        let still_stopping = control
            .store
            .database
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM run WHERE id=?1 AND state='stopping')",
                    [state_run],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .await?;
        if !still_stopping {
            drop(boundary_guard);
            return Ok(());
        }

        match control
            .live
            .stopped_run_boundary_state(&thread, run_id)
            .await
        {
            super::live::StoppedRunBoundary::MatchingDriverActive => {
                // The current Driver owns this Run's stop; let it enter its own drain.
                drop(boundary_guard);
                return Ok(());
            }
            super::live::StoppedRunBoundary::InactiveJobNeedsJoin => {
                // Boundary-dependent work must reacquire before its slot can be joined.
                drop(boundary_guard);
                control
                    .live
                    .cancel_join_inactive_proactive_job_for_run(&thread, run_id)
                    .await;
                continue;
            }
            super::live::StoppedRunBoundary::NoMatchingDriver
            | super::live::StoppedRunBoundary::InactiveRunClear => {
                try_drain_and_stop(control, run_id, None, None, None).await?;
                return Ok(());
            }
        }
    }
}

async fn drain_and_stop(control: &Arc<Control>, run_id: &str, thread: &str) {
    if let Err(error) = try_drain_and_stop(control, run_id, Some(thread), None, None).await {
        control.record_stop_settlement_failure(run_id, error).await;
    }
}

/// Freeze this Run, drain its shells, then record terminal state only after
/// every owned shell has released its live handle.
async fn try_drain_and_stop(
    control: &Arc<Control>,
    run_id: &str,
    current_thread: Option<&str>,
    report: Option<super::state::CancelledAgentAttempt>,
    background_slot: Option<&super::agent_handlers::Slot>,
) -> Result<(), StorageError> {
    let run_id = run_id.to_owned();
    let reported_cancellation = report.is_some();
    let stop = control.stop.clone();
    let reply_clock = control.change_clock.clone();
    let owned = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            // An owner stop keeps a Run waiting for recovery (#767).
            if !reported_cancellation
                && stop.is_cancelled()
                && super::state::is_kept_run(&tx, &run_id)?
            {
                return Ok(Vec::new());
            }
            let owned: Vec<(String, String)> = tx
                .prepare("SELECT id,thread_id FROM run WHERE id=?1")?
                .query_map([run_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut commentary = Vec::new();
            let mut outputs = super::outputs::Batch::default();
            let mut retired = Vec::new();
            for (run, thread) in &owned {
                if super::state::admit_run_stop_tx(
                    &tx,
                    run,
                    super::state::RunStopAdmission::DriverDrain,
                    &mut outputs,
                )? {
                    retired.push(thread.as_str());
                }
                commentary.extend(reply_clock.keep_commentary(
                    &tx,
                    thread,
                    None,
                    Some(run),
                    None,
                )?);
            }
            tx.commit()?;
            reply_clock.publish_terminal_with_outputs(
                db,
                owned.iter().map(|(_, thread)| thread.as_str()),
                None,
                None,
                vec![],
                None,
                &commentary,
                None,
                None,
                &retired,
                Some(&outputs),
                &[],
            );
            Ok(owned)
        })
        .await?;
    if owned.is_empty() {
        if reported_cancellation {
            return Err(ApiError::new(
                ErrorCode::OperationConflict,
                "Run no longer owns the delegated cancellation",
            )
            .into());
        }
        return Ok(());
    }
    let runs: std::collections::HashSet<String> =
        owned.iter().map(|(run, _)| run.clone()).collect();
    control.live.cancel_owned(&runs, current_thread).await;
    loop {
        let notified = control.changed.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !control.live.has_owned(&runs, current_thread).await {
            break;
        }
        notified.await;
    }
    // Stopping a Run stops its shells; an agent's reported background work ends
    // the same way. It is decided after the drain, so a cancelled Turn's report
    // is settled, and done before the terminal state is recorded, so a reader
    // that sees the Run end never meets its slot (#713).
    for (_, thread) in &owned {
        let reported = background_slot.zip(report.as_ref().map(|report| report.attempt.as_str()));
        control.stop_agent_background(thread, reported).await;
    }
    let stopping_for_shutdown = control.stop.is_cancelled();
    let clock = control.change_clock.clone();
    let wait_wakes = control.waits.keyed.clone();
    let wakes = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let mut keys = Vec::new();
            let mut committed = super::state::stop_drained_runs_with_report(
                &tx,
                &owned,
                stopping_for_shutdown,
                &mut keys,
                report.as_ref(),
            )?;
            let settled = committed.clone();
            let mut execution = super::thread_execution::Effects::default();
            let mut wakes = Vec::new();
            for (run, _) in &owned {
                wakes.extend(super::reply::terminal_tx(
                    &tx,
                    run,
                    &now(),
                    &mut keys,
                    (&mut committed, &mut execution),
                )?);
            }
            tx.commit()?;
            clock.record_lifecycle_commit(
                db,
                committed.iter().map(String::as_str),
                settled.iter().map(String::as_str).chain(execution.iter()),
                None,
            );
            wait_wakes.publish(keys);
            Ok(wakes)
        })
        .await?;
    for thread in wakes {
        control.notify_thread_changed(&thread, false);
        control.kick_quiet(thread).await;
    }
    Ok(())
}

pub(super) fn published_commentary(text: &str) -> Value {
    json!({"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":text}]})
}

pub(super) fn adopted_reply_payload(text: &str, epoch: i64) -> Value {
    json!({"output":[published_commentary(text)],"reasoning_epoch":epoch,"canonical_output":true})
}

fn publish_saved_tail(
    clock: &super::ChangeClock,
    db: &rusqlite::Connection,
    thread: &str,
    node: &str,
    append: Option<history::SelectedAppend>,
    saved_reply: Option<super::change_clock::SavedReplyEnd<'_>>,
    execution_changed: bool,
) {
    clock.record_with_history(
        [thread],
        |id| super::db::committed_summary(db, id),
        None,
        Some(super::change_clock::SelectedPathMutation::saved(
            thread,
            super::change_clock::HistoryMutation::rewritten(db, thread),
        )),
        saved_reply,
        |display| append.as_ref()?.image(db, thread, node, display),
        execution_changed.then_some((db, thread)),
    );
}

async fn save_tool_result(
    control: &Control,
    snapshot: &Snapshot,
    group: &str,
    call: &str,
    mut result: Value,
) -> Result<(), ApiError> {
    let thread = snapshot.thread.clone();
    let snapshot = snapshot.clone();
    let group = group.to_owned();
    let call = call.to_owned();
    let index = control.index.clone();
    let clock = control.change_clock.clone();
    control.store.database.call(move|db|{let tx=db.transaction()?;let node=id();
        if let Some(execution) = result.get("execution_id").and_then(Value::as_str) {
            let (command,cwd,thread,run,turn):(Option<String>,String,String,String,String) = tx.query_row(
                "SELECT json_extract(s.shell_json,'$.command'),s.cwd,r.thread_id,s.owner_run_id,s.turn_id FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE s.id=?1 AND s.owner_run_id=?2 AND s.turn_id=?3 AND EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=?4 AND c.call_id=?5 AND c.operation_id=s.id)",
                params![execution,snapshot.run,snapshot.turn,group,call], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
            )?;
            if let Some(command) = command { result["command"] = json!(command); }
            result["cwd"] = json!(cwd);
            result["thread_id"] = json!(thread);
            result["run_id"] = json!(run);
            result["turn_id"] = json!(turn);
        }
        let append = history::append_node_with_cut(&tx,&snapshot.thread,&node,Some(&snapshot.turn),"tool_result",&json!({"item":{"type":"function_call_output","call_id":call,"output":result.to_string()},"group_id":group}),&now())?;
        tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES(?1,?2,?3,?4)",params![group,call,node,result.get("status").and_then(Value::as_str).unwrap_or("completed")])?;
        index.authorize_new_tx(&tx,std::slice::from_ref(&node)).map_err(crate::storage::StorageError::from)?;
        super::state::complete_tool_call(&tx, &group, &call)?;
        if matches!(result.get("status").and_then(Value::as_str),Some("exited"|"failed"|"stopped"))
            && let Some(execution)=result.get("execution_id").and_then(Value::as_str)
        {
            tx.execute("UPDATE delivery SET state='processed' WHERE event_id=?1 AND recipient_id=?2",params![format!("shell-ended-{execution}"),snapshot.run])?;
        }
        tx.commit()?;
        publish_saved_tail(&clock, db, &snapshot.thread, &node, Some(append), None, false);
        Ok(())}).await.map_err(storage_error)?;
    // Shell collection can notify before this canonical result exists. Publish
    // its own committed history change even when the next HTTP sends no bytes.
    control.notify_thread_changed(&thread, false);
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[derive(Default)]
pub(super) struct ShellReservationCommitted(
    std::sync::Mutex<std::collections::HashMap<String, tokio::sync::oneshot::Sender<String>>>,
);

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl Control {
    pub(super) fn observe_shell_reservation_committed(
        &self,
        thread: String,
    ) -> tokio::sync::oneshot::Receiver<String> {
        let (send, receive) = tokio::sync::oneshot::channel();
        assert!(
            self.shell_reservation_committed
                .0
                .lock()
                .unwrap()
                .insert(thread, send)
                .is_none()
        );
        receive
    }
}

async fn run_shell(
    control: Arc<Control>,
    snapshot: &Snapshot,
    slot: &DriverSlot,
    group: &str,
    call_id: &str,
    args: ShellToolArgs,
) -> Result<(Value, bool), ApiError> {
    let turn_binding = slot.bind_turn(&control, &snapshot.turn).await?;
    if turn_binding.cancel.is_cancelled() && !slot.stop.is_cancelled() {
        return Ok((
            json!({"status":"cancelled","executed":false,"reason":"human_turn_interrupted","message":"A human interrupted this Turn before this call started"}),
            true,
        ));
    }
    if control.shell.starts_closed() {
        return Ok((
            json!({"status":"cancelled","reason":"owner_shutdown_before_spawn"}),
            true,
        ));
    }
    control.gc.require_capacity().await?;
    let execution = id();
    let current = snapshot.clone();
    let execution_id = execution.clone();
    let group = group.to_owned();
    let call_id = call_id.to_owned();
    let shell_config = json!({"command":args.command,"description":args.description,"kind":control.store.config.shell.kind});
    let args_copy = args.clone();
    let ready=control.store.database.call(move|db|{let tx=db.transaction()?;
        let live:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id WHERE u.id=?1 AND u.run_id=?2 AND u.generation=?3 AND u.interrupt_requested_at IS NULL AND u.state IN ('preparing','running','waiting') AND r.state='live')",params![current.turn,current.run,current.generation],|r|r.get(0))?;if !live{return Ok(false);}
        tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,owner_thread_id)VALUES(?1,?2,?3,?1,'starting',?4,?5,?6,?7,?8,?9,?10)",params![execution_id,current.run,current.turn,current.cwd.to_string_lossy(),shell_config.to_string(),args_copy.input_encoding,args_copy.output_encoding,if args_copy.stdin_open{"open"}else{"closed"},now(),current.thread])?;
        super::state::start_tool_call(&tx, &group, &call_id, &execution_id)?;
        tx.commit()?;Ok(true)}).await.map_err(storage_error)?;
    #[cfg(test)]
    if ready
        && let Some(observer) = control
            .shell_reservation_committed
            .0
            .lock()
            .unwrap()
            .remove(&snapshot.thread)
    {
        let _ = observer.send(execution.clone());
    }
    if !ready {
        slot.bind_turn(&control, &snapshot.turn).await?;
    }
    if !ready || slot.stop.is_cancelled() {
        if turn_binding.cancel.is_cancelled() && !slot.stop.is_cancelled() {
            return Ok((
                json!({"status":"cancelled","executed":false,"reason":"human_turn_interrupted","message":"A human interrupted this Turn before this call started"}),
                true,
            ));
        }
        return Err(invalid("Run stopped before shell spawn"));
    }
    if control.shell.starts_closed() {
        return cancel_unstarted_shell(&control, &execution).await;
    }
    let origin = control
        .issue_execution_origin(&snapshot.thread, &snapshot.run, &snapshot.turn, &execution)
        .await;
    let mut env = shell_output::cli_environment(&control, &origin.thread_id);
    for (name, value) in [
        ("SHELLBOY_INSTANCE_ID", origin.instance_id.clone()),
        ("SHELLBOY_RUN_ID", origin.run_id.clone()),
        ("SHELLBOY_TURN_ID", origin.turn_id.clone()),
        ("SHELLBOY_EXECUTION_ID", origin.execution_id.clone()),
        ("SHELLBOY_ORIGIN_TOKEN", origin.token.clone()),
    ] {
        env.insert(name.into(), value);
    }
    let (stop, _) = match control.shell_start_intent(&execution, false).await {
        Ok(intent) => intent,
        Err(error) => {
            control.retire_execution_origin(&origin.token).await;
            return Err(error);
        }
    };
    if control.shell.starts_closed() {
        control.retire_execution_origin(&origin.token).await;
        return cancel_unstarted_shell(&control, &execution).await;
    }
    if stop || slot.stop.is_cancelled() {
        control.retire_execution_origin(&origin.token).await;
        return Ok((
            json!({"status":"stopped","execution_id":execution,"reason":"stopped_before_spawn"}),
            true,
        ));
    }
    let spawned = match control
        .shell
        .spawn_guarded(
            execution.clone(),
            snapshot.cwd.clone(),
            args.clone(),
            env,
            turn_binding.start_gate.clone(),
            None,
        )
        .await
    {
        Ok(value) => value,
        Err(error) => {
            use crate::shell::SpawnRefusal;
            if matches!(error, SpawnRefusal::Interrupted) {
                control.retire_execution_origin(&origin.token).await;
                let execution_copy = execution.clone();
                let wait_wakes = control.waits.keyed.clone();
                control
                    .store
                    .database
                    .call(move |db| {
                        if super::state::cancel_shell_spawn(db, &execution_copy, &now())? != 0 {
                            wait_wakes.publish(Key::shell_terminal(execution_copy));
                        }
                        Ok(())
                    })
                    .await
                    .map_err(storage_error)?;
                return Ok((
                    json!({"status":"cancelled","executed":false,"execution_id":execution,"reason":"human_turn_interrupted","message":"A human interrupted this Turn before native process creation"}),
                    true,
                ));
            }
            if matches!(error, SpawnRefusal::Shutdown) {
                control.retire_execution_origin(&origin.token).await;
                return cancel_unstarted_shell(&control, &execution).await;
            }
            let error = ApiError::from(error);
            let execution = execution.clone();
            let saved_error = error.clone();
            control.retire_execution_origin(&origin.token).await;
            let wait_wakes = control.waits.keyed.clone();
            control
                .store
                .database
                .call(move |db| {
                    if super::state::fail_shell_spawn(db, &execution, &now(), &saved_error)? != 0 {
                        wait_wakes.publish(Key::shell_terminal(execution));
                    }
                    Ok(())
                })
                .await
                .map_err(storage_error)?;
            return Err(error);
        }
    };
    let handle = spawned.handle.clone();
    let (done_receive, release) = shell_output::install_shell(
        &control,
        shell_output::ShellOwner::Run {
            thread: snapshot.thread.clone(),
            run: snapshot.run.clone(),
            turn: snapshot.turn.clone(),
        },
        Some((slot, origin.token, args.background)),
        &execution,
        spawned,
    )
    .await?;
    let mut done_receive = done_receive.expect("Run shell has a completion observer");
    if args.background {
        return Ok((
            json!({"status":"running","execution_id":execution,"background":true}),
            false,
        ));
    }
    let Some(mut release) = release else {
        if slot.stop.is_cancelled() {
            return Ok((
                json!({"status":"stopping","execution_id":execution,"reason":"run_stopped"}),
                true,
            ));
        }
        if turn_binding.cancel.is_cancelled() {
            return Ok((
                json!({"status":"running","execution_id":execution,"reason":"human_turn_interrupted","cancel_remaining_calls":true}),
                true,
            ));
        }
        return Ok((
            json!({"status":"running","execution_id":execution,"background":true}),
            false,
        ));
    };
    let released = |reason| {
        Ok((
            json!({"status":"running","execution_id":execution,"reason":reason,"cancel_remaining_calls":true}),
            true,
        ))
    };
    let result = async {
            if turn_binding.cancel.is_cancelled() && !slot.stop.is_cancelled() { return released("human_turn_interrupted"); }
            tokio::select! {
                result=&mut done_receive=>{slot.foreground.clear();let completion=result.map_err(|_|invalid("Shell collector exited"))??;let stop_calls=completion.exit_code!=Some(0)||completion.state!=ShellState::Exited||!completion.output_complete;let result=shell_result(&control,&execution,completion).await?;let stop_calls=stop_calls||result.get("wait_release_outcome").is_some_and(|value|!value.is_null());Ok((result,stop_calls))},
                _=slot.stop.cancelled()=>{handle.stop();Ok((json!({"status":"stopping","execution_id":execution,"reason":"run_stopped"}),true))},
                _=turn_binding.cancel.cancelled()=>{if slot.stop.is_cancelled(){handle.stop();return Ok((json!({"status":"stopping","execution_id":execution,"reason":"run_stopped"}),true));}released("human_turn_interrupted")},
                reason=release.recv()=> match reason {
                    Some(ForegroundRelease::Background) => released("shell_backgrounded"),
                    None => Err(invalid("Foreground release channel closed")),
                },
            }
    }.await;
    slot.foreground.clear();
    let current = snapshot.clone();
    let retired_execution = execution.clone();
    let clock = control.change_clock.clone();
    let resumed = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        let retired = super::foreground_hold::retire(&tx, &retired_execution)?;
        let resumed = tx.execute("UPDATE turn SET state='running' WHERE id=?1 AND generation=?2 AND state='waiting' AND EXISTS(SELECT 1 FROM run WHERE id=?3 AND state='live')", params![current.turn,current.generation,current.run])?;
        if retired.is_some() { super::foreground_hold::commit(tx, super::foreground_hold::Transition::Retire)?; } else { tx.commit()?; }
        if let Some(thread) = &retired {
            clock.record_committed_hold(db, thread);
        } else if resumed > 0 {
            clock.record_committed([current.thread.as_str()], |id| super::db::committed_summary(db, id));
        }
        Ok(resumed > 0 || retired.is_some())
    }).await.map_err(storage_error)?;
    if resumed {
        control.notify_thread_changed(&snapshot.thread, false);
    }
    result
}

async fn cancel_unstarted_shell(
    control: &Control,
    execution: &str,
) -> Result<(Value, bool), ApiError> {
    let id = execution.to_owned();
    let wait_wakes = control.waits.keyed.clone();
    control
        .store
        .database
        .call(move |db| {
            if super::state::cancel_shell_spawn(db, &id, &now())? != 0 {
                wait_wakes.publish(Key::shell_terminal(id));
            }
            Ok(())
        })
        .await
        .map_err(storage_error)?;
    Ok((
        json!({"status":"cancelled","execution_id":execution,"reason":"owner_shutdown_before_spawn"}),
        true,
    ))
}

async fn shell_result(
    control: &Control,
    execution: &str,
    completion: ShellCompletion,
) -> Result<Value, ApiError> {
    let reader = super::output::ShellOutputReader::new(
        control.store.database.clone(),
        control.store.instance_id.clone(),
    );
    #[cfg(test)]
    {
        *reader.excerpt_pin_committed.lock().unwrap() =
            control.excerpt_pin_committed.lock().unwrap().take();
    }
    let excerpt = reader
        .excerpt(
            execution,
            control.store.config.limits.tool_excerpt_bytes as usize,
        )
        .await?;
    let execution_id = execution.to_owned();
    let (wait_release,started_at,ended_at):(Option<String>,String,Option<String>)=control.store.database.call(move|db|Ok(db.query_row("SELECT json_extract(shell_json,'$.wait_release_outcome'),started_at,ended_at FROM shell_execution WHERE id=?1",[execution_id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?)).await.map_err(storage_error)?;
    let mut result = json!({"status":completion.state,"execution_id":completion.execution_id,"exit_code":completion.exit_code,"forced":completion.forced,"exit_signal":completion.exit_signal,"group_cleanup_confirmed":completion.group_cleanup_confirmed,"reason":completion.reason,"output_complete":completion.output_complete,"output":excerpt.text,"wait_release_outcome":wait_release,"started_at":started_at,"ended_at":ended_at,"elapsed_ms":completion.elapsed_ms});
    if let Some(command) = excerpt.read_command {
        result["output_read"] = json!(command);
    }
    Ok(result)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) mod preparation_tests;

async fn spill_and_summarize(
    compactor: &crate::compaction::Compactor,
    thread: &str,
    cancel: CancellationToken,
    boundary: Option<&mut crate::compaction::boundary::Boundary<'_>>,
    request_run: Option<String>,
) -> Result<crate::compaction::CompactResult, ApiError> {
    let spill = compactor
        .spill_cancellable(thread, true, cancel.clone())
        .await?;
    let summary = compactor
        .summarize_guarded(thread, true, cancel, boundary, request_run)
        .await?;
    Ok(if summary.no_target && !spill.no_target {
        spill
    } else {
        summary
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod overflow_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod messages_context_limit_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod recovery_notification_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod revisit_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod agent_hold_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod awaiting_own_ask_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod delegated_replay_tests;
