//! Proactive threshold compaction and measured retry policy (#125, #153).
//! Uses ordinary safe boundaries, recording partial spill adoption separately.
use super::*;
use futures_util::FutureExt;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod fault_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod spill_route_tests {
    use super::{SpillRoute, spill_route};

    #[test]
    fn off_skips_a_routing_and_all_automatic_spill_stages() {
        for a in [None, Some(0), Some(50), Some(100)] {
            assert_eq!(spill_route(false, a, 50), SpillRoute::SummaryWithoutSpill);
        }
    }

    #[test]
    fn on_preserves_existing_a_threshold_split() {
        assert_eq!(spill_route(true, Some(50), 50), SpillRoute::SpillOnly);
        assert_eq!(
            spill_route(true, Some(51), 50),
            SpillRoute::SpillThenSummary
        );
    }
}

pub(super) const REASON: &str = "proactive_threshold";

#[derive(Clone, Debug)]
pub(super) struct ProactivePlan {
    attempt_id: String,
    input_tokens: u64,
    threshold: u64,
    target_percent: u64,
    target_tokens: u64,
    a_input_tokens: Option<u64>,
    sampled_profile: String,
    sampled_revision: i64,
    spill_effective: bool,
}

/// Decide eligibility before allocating or publishing a background task.
pub(super) async fn preflight(
    control: &Arc<Control>,
    snapshot: &Snapshot,
) -> Result<Option<ProactivePlan>, ApiError> {
    let thread = snapshot.thread.clone();
    let config = control.store.config.clone();
    let (settings, usage, spill, a_input_tokens, attempt_consumed) = control
        .store
        .database
        .call(move |db| {
            let settings: (Option<i64>, Option<i64>, String, Option<bool>, i64) = db.query_row(
                "SELECT auto_compact_at,auto_compact_target_percent,profile_id,spill_override,revision FROM thread WHERE id=?1",
                [&thread],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, crate::storage::decode_spill_override(r.get_ref(3)?, 3)?, r.get(4)?)),
            )?;
            let (usage, _) = crate::compaction::context_usage::prepare_context_usage(
                crate::compaction::context_usage::read_preflight_usage(db, &thread)?,
            );
            let attempt_consumed = match usage["last_successful_attempt"]["attempt_id"].as_str() {
                Some(attempt_id) => db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM automatic_compaction WHERE attempt_id=?1)",
                    [attempt_id],
                    |row| row.get::<_, bool>(0),
                )?,
                None => true,
            };
            let connection_spill = config
                .current()
                .connections
                .get(&settings.2)
                .and_then(|connection| connection.spill);
            let spill = crate::config::SpillPolicy::resolve(settings.3, connection_spill);
            let a_input_tokens = if spill.effective {
                let state = crate::compaction::a_state::read(db, &thread)?;
                Some(match crate::compaction::a_state::reading(state.as_ref()) {
                    crate::compaction::a_state::Reading::LegacyAbsent
                    | crate::compaction::a_state::Reading::AwaitingFirst => 0,
                    crate::compaction::a_state::Reading::Known(tokens) => tokens,
                })
            } else {
                None
            };
            Ok((settings, usage, spill, a_input_tokens, attempt_consumed))
        })
        .await
        .map_err(storage_error)?;
    let connection = snapshot.clients.connections.get(&snapshot.profile);
    let threshold = crate::config::auto_at_tokens_for(
        settings
            .0
            .map(|value| {
                u64::try_from(value).map_err(|_| {
                    ApiError::new(ErrorCode::InvalidState, "Invalid automatic threshold")
                })
            })
            .transpose()?,
        connection,
    );
    let target_percent = crate::config::SummarySettings::resolve(
        settings
            .1
            .map(|value| {
                u64::try_from(value).map_err(|_| {
                    ApiError::new(ErrorCode::InvalidState, "Invalid automatic percentage")
                })
            })
            .transpose()?,
        None,
        connection,
        None,
    )
    .target_percent;
    let report = &usage["last_successful_attempt"];
    let (Some(input_tokens), Some(attempt_id)) = (
        report["input_tokens"].as_u64(),
        report["attempt_id"].as_str(),
    ) else {
        return Ok(None);
    };
    if attempt_consumed
        || threshold == 0
        || input_tokens < threshold
        || report["next_request_pending"] == true
    {
        return Ok(None);
    }
    Ok(Some(ProactivePlan {
        attempt_id: attempt_id.to_owned(),
        input_tokens,
        threshold,
        target_percent,
        target_tokens: ((threshold as u128 * target_percent as u128) / 100) as u64,
        a_input_tokens,
        sampled_profile: settings.2,
        sampled_revision: settings.4,
        spill_effective: spill.effective,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::control) enum ProactiveOutcome {
    NotStarted,
    Finished { path_changed: bool },
}

pub(in crate::control) struct BackgroundJob {
    cancel: tokio_util::sync::CancellationToken,
    started: Option<tokio::sync::oneshot::Receiver<()>>,
    task: tokio::task::JoinHandle<Result<ProactiveOutcome, ApiError>>,
}
impl BackgroundJob {
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(in crate::control) fn test_started(
        cancel: tokio_util::sync::CancellationToken,
        task: tokio::task::JoinHandle<Result<ProactiveOutcome, ApiError>>,
    ) -> Self {
        Self {
            cancel,
            started: None,
            task,
        }
    }

    pub(in crate::control) fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub(in crate::control) fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(super) async fn wait_started(&mut self) -> Result<(), ApiError> {
        self.started
            .take()
            .expect("background launch acknowledgement consumed once")
            .await
            .map_err(|_| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "background compaction task panicked before launch",
                )
            })
    }

    pub(in crate::control) async fn join(
        &mut self,
    ) -> Result<Result<ProactiveOutcome, ApiError>, tokio::task::JoinError> {
        (&mut self.task).await
    }
}

/// The per-Thread DriverSlot's one record of its automatic-compaction job.
/// `Joining`: a canceller took the handle and awaits it outside the slot lock;
/// it alone returns the slot to `Idle`, then wakes `proactive_join_done`.
#[derive(Default)]
pub(in crate::control) enum ThreadJob {
    #[default]
    Idle,
    Retained(BackgroundJob),
    Completed(BackgroundJob),
    Joining,
}
impl ThreadJob {
    pub(in crate::control) fn retained(&self) -> Option<&BackgroundJob> {
        match self {
            Self::Retained(job) | Self::Completed(job) => Some(job),
            _ => None,
        }
    }

    /// Take a retained handle and publish that the caller owns its join.
    pub(in crate::control) fn claim_join(&mut self) -> Option<BackgroundJob> {
        match std::mem::take(self) {
            Self::Retained(job) | Self::Completed(job) => {
                *self = Self::Joining;
                Some(job)
            }
            other => {
                *self = other;
                None
            }
        }
    }

    /// Publish completion without stealing a claimed join.
    pub(in crate::control) fn complete(&mut self) {
        if matches!(self, Self::Retained(_)) {
            let Self::Retained(job) = std::mem::take(self) else {
                unreachable!()
            };
            *self = Self::Completed(job);
        }
    }

    /// Completion is published only after the producer no longer needs the slot.
    pub(in crate::control) fn take_finished(&mut self) -> Option<BackgroundJob> {
        if !matches!(self, Self::Completed(_))
            && !self.retained().is_some_and(BackgroundJob::is_finished)
        {
            return None;
        }
        match std::mem::take(self) {
            Self::Retained(job) | Self::Completed(job) => Some(job),
            _ => None,
        }
    }
}

fn terminal_attempt_outcome(
    result: &Result<crate::compaction::CompactResult, ApiError>,
    no_target: bool,
) -> &'static str {
    match result {
        Ok(_) if no_target => "no_target",
        Ok(_) => "adopted",
        Err(error) => crate::compaction::discard::terminal_attempt_status(
            crate::compaction::discard::cause(error),
        ),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod terminal_projection_tests {
    use super::terminal_attempt_outcome;
    use crate::compaction::discard::{
        self, CompactionOutcomeFact, CompactionPhase, Outcome, RejectionReason,
    };
    use crate::protocol::{ApiError, ErrorCode};

    fn rejected(reason: RejectionReason, message: &str) -> ApiError {
        let mut error = ApiError::new(ErrorCode::InvalidState, message);
        error.compaction_cause = Some(Box::new(Outcome::Rejected { reason }));
        error
    }

    #[test]
    fn captured_run_stopped_stays_failed_if_owner_token_cancels_before_terminal_projection() {
        let error = rejected(RejectionReason::RunStopped, "DB witness first");
        let captured = discard::cause(&error);
        let fact = CompactionOutcomeFact {
            phase: CompactionPhase::ClosedSummary,
            elapsed_ms: 1,
            outcome: captured,
        };
        let owner_stop = tokio_util::sync::CancellationToken::new();
        owner_stop.cancel();

        assert!(owner_stop.is_cancelled());
        assert_eq!(terminal_attempt_outcome(&Err(error), false), "failed");
        assert_eq!(
            fact.outcome,
            Outcome::Rejected {
                reason: RejectionReason::RunStopped
            }
        );
    }

    #[test]
    fn captured_cancelled_cause_projects_cancelled() {
        let error = rejected(RejectionReason::Cancelled, "owner token first");
        assert_eq!(terminal_attempt_outcome(&Err(error), false), "cancelled");
    }

    #[test]
    fn profile_and_storage_causes_project_failed() {
        let profile = rejected(RejectionReason::ProfileChanged, "profile changed");
        assert_eq!(terminal_attempt_outcome(&Err(profile), false), "failed");
        let storage = ApiError::new(ErrorCode::SaveFailed, "storage failed");
        assert_eq!(terminal_attempt_outcome(&Err(storage), false), "failed");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpillRoute {
    SpillOnly,
    SpillThenSummary,
    SummaryWithoutSpill,
}

fn spill_route(effective: bool, a_input_tokens: Option<u64>, target: u64) -> SpillRoute {
    if !effective {
        SpillRoute::SummaryWithoutSpill
    } else if a_input_tokens.is_some_and(|a| a <= target) {
        SpillRoute::SpillOnly
    } else {
        SpillRoute::SpillThenSummary
    }
}

/// Kept as a caller handle; no durable progress/marks policy lives here.
/// One automatic attempt's identity for the #226 recoverable record.
struct Automatic {
    attempt: String,
    token: String,
    thread: String,
    turn: String,
}

impl Automatic {
    async fn observed<T>(
        &self,
        control: &Arc<Control>,
        phase: &str,
        operation: impl std::future::Future<Output = Result<T, ApiError>>,
    ) -> Result<T, ApiError> {
        use crate::compaction::discard::{CompactionOutcomeFact, CompactionPhase};
        let started = std::time::Instant::now();
        let result = operation.await;
        if let Err(error) = &result {
            let fact = CompactionOutcomeFact {
                outcome: crate::compaction::discard::cause(error),
                phase: CompactionPhase::from_stage(phase).expect("closed stage name"),
                elapsed_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
            };
            let body = serde_json::to_string(&fact).expect("bounded fact");
            let (attempt, token) = (self.attempt.clone(), self.token.clone());
            let saved = control
                .store
                .database
                .call(move |db| {
                    Ok(db.execute(
                        crate::compaction::discard::SAVE_SQL,
                        params![attempt, token, body],
                    )? == 1)
                })
                .await;
            // A second recording failure must not mask the original fatal store error.
            let saved = match saved {
                Ok(saved) => saved,
                Err(_) if error.is_storage_failure() => return result,
                Err(error) => return Err(storage_error(error)),
            };
            if saved {
                control.diagnostics.record_compaction_outcome(
                    crate::diagnostics::DiagnosticIds {
                        attempt_id: Some(self.attempt.clone()),
                        thread_id: Some(self.thread.clone()),
                        turn_id: Some(self.turn.clone()),
                        ..Default::default()
                    },
                    fact,
                );
            }
        }
        result
    }

    fn stage(&self, stage: &'static str) -> crate::compaction::AutomaticStage {
        crate::compaction::AutomaticStage {
            attempt_id: self.attempt.clone(),
            token: self.token.clone(),
            stage,
        }
    }
}

// The owner scope carries the existing Run, boundary, and attempt lifetimes together.
struct SummaryStageOwner<'owner, 'boundary> {
    control: &'owner Arc<Control>,
    compactor: &'owner crate::compaction::Compactor,
    thread: &'owner str,
    boundary: &'owner mut crate::compaction::boundary::Boundary<'boundary>,
    automatic: &'owner Automatic,
    run_stop: tokio_util::sync::CancellationToken,
}

enum SummaryStageMode {
    Closed,
    Active { spill_after_no_target: bool },
}

#[derive(Debug)]
struct SummaryStageOutcome {
    summary: Result<crate::compaction::CompactResult, ApiError>,
    committed_active_spill: Option<crate::compaction::CompactResult>,
}

// Preserve the existing closed-summary-first route; active spill is a consequence
// of a true closed NoTarget, and its committed fact returns with the stage result.
async fn summary_stage(
    owner: SummaryStageOwner<'_, '_>,
    mode: SummaryStageMode,
    slot: &DriverSlot,
) -> SummaryStageOutcome {
    let SummaryStageOwner {
        control,
        compactor,
        thread,
        boundary,
        automatic,
        run_stop,
    } = owner;
    let thread_boundary = control.boundary(thread).await;
    let admission_wait = tokio_util::sync::CancellationToken::new();
    let closed_stage = "closed_summary";
    let closed = match boundary
        .pause(
            &admission_wait,
            WaitCancellation::Interruptible,
            automatic.observed(
                control,
                closed_stage,
                compactor.run_gc_summary(
                    automatic.stage(closed_stage),
                    false,
                    automatic.turn.clone(),
                    slot.run_id.clone(),
                    thread_boundary.clone(),
                    run_stop.clone(),
                ),
            ),
        )
        .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => {
            return SummaryStageOutcome {
                summary: Err(error),
                committed_active_spill: None,
            };
        }
        Err(_) => {
            return SummaryStageOutcome {
                summary: Err(invalid("GC boundary reacquisition cancelled")),
                committed_active_spill: None,
            };
        }
    };
    let mut committed_active_spill = None;
    let (_stage, summary) = match mode {
        SummaryStageMode::Active {
            spill_after_no_target,
        } if closed.no_target => {
            if spill_after_no_target {
                let active_spill = "active_spill";
                let spilled = match automatic
                    .observed(
                        control,
                        active_spill,
                        compactor.spill_staged_cancellable(
                            thread,
                            true,
                            u64::MAX,
                            run_stop.clone(),
                            Some(automatic.stage(active_spill)),
                        ),
                    )
                    .await
                {
                    Ok(spilled) => spilled,
                    Err(error) => {
                        return SummaryStageOutcome {
                            summary: Err(error),
                            committed_active_spill: None,
                        };
                    }
                };
                if !spilled.no_target {
                    committed_active_spill = Some(spilled);
                }
                #[cfg(test)]
                if committed_active_spill.is_some()
                    && let Err(error) = fault_tests::checkpoint(control, slot, active_spill).await
                {
                    return SummaryStageOutcome {
                        summary: Err(error),
                        committed_active_spill,
                    };
                }
            }
            let active_stage = "active_summary";
            let result = match boundary
                .pause(
                    &admission_wait,
                    WaitCancellation::Interruptible,
                    automatic.observed(
                        control,
                        active_stage,
                        compactor.run_gc_summary(
                            automatic.stage(active_stage),
                            true,
                            automatic.turn.clone(),
                            slot.run_id.clone(),
                            thread_boundary,
                            run_stop,
                        ),
                    ),
                )
                .await
            {
                Ok(Ok(result)) => result,
                Ok(Err(error)) => {
                    return SummaryStageOutcome {
                        summary: Err(error),
                        committed_active_spill,
                    };
                }
                Err(_) => {
                    return SummaryStageOutcome {
                        summary: Err(invalid("GC boundary reacquisition cancelled")),
                        committed_active_spill,
                    };
                }
            };
            (active_stage, result)
        }
        _ => (closed_stage, closed),
    };
    #[cfg(test)]
    if !summary.no_target
        && let Err(error) = fault_tests::checkpoint(control, slot, _stage).await
    {
        return SummaryStageOutcome {
            summary: Err(error),
            committed_active_spill,
        };
    }
    SummaryStageOutcome {
        summary: Ok(summary),
        committed_active_spill,
    }
}

pub(super) async fn maybe_compact_with_run_stop(
    control: &Arc<Control>,
    snapshot: &mut Snapshot,
    slot: &DriverSlot,
    boundary: &mut crate::compaction::boundary::Boundary<'_>,
    run_stop: tokio_util::sync::CancellationToken,
    plan: ProactivePlan,
) -> Result<ProactiveOutcome, ApiError> {
    let ProactivePlan {
        attempt_id: attempt,
        input_tokens: input,
        threshold,
        target_percent: percent,
        target_tokens: target,
        a_input_tokens: a,
        sampled_profile,
        sampled_revision,
        spill_effective,
    } = plan;
    let compactor = control.compactor.pinned(snapshot.clients.clone());
    let automatic = Automatic {
        attempt,
        token: uuid::Uuid::new_v4().to_string(),
        thread: snapshot.thread.clone(),
        turn: snapshot.turn.clone(),
    };
    let (id, token, thread) = (
        automatic.attempt.clone(),
        automatic.token.clone(),
        snapshot.thread.clone(),
    );
    let trigger = json!({"auto_at_tokens":threshold,"target_percent":percent,"target_tokens":target,"input_tokens":input,"a_input_tokens":a,"run_id":snapshot.run});
    // The TUI activity indicator (#165) reads this witness while the attempt runs.
    let active_key = crate::compaction::CompactionKeys::new(&snapshot.thread).automatic_active();
    let witness = json!({"run_id": snapshot.run, "turn_id": snapshot.turn,
        "input_tokens": input, "threshold": threshold,
        "started_at": chrono::Utc::now().to_rfc3339()})
    .to_string();
    let (saved_key, saved_witness) = (active_key.clone(), witness.clone());
    let ids = crate::diagnostics::DiagnosticIds {
        thread_id: Some(snapshot.thread.clone()),
        run_id: Some(snapshot.run.clone()),
        turn_id: Some(snapshot.turn.clone()),
        ..Default::default()
    };
    let guard_thread = thread.clone();
    let can_run=control.store.database.call(move |db| {
        let tx=db.transaction()?;
        let current: Option<(String, i64)> = tx.query_row("SELECT profile_id,revision FROM thread WHERE id=?1",[&guard_thread],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
        if current != Some((sampled_profile, sampled_revision)) { return Ok(false); }
        if ! crate::compaction::attempt_begin_tx(
            &tx,
            &id,
            &token,
            REASON,
            if spill_effective {
                crate::compaction::ABoundaryObservation::Observe
            } else {
                crate::compaction::ABoundaryObservation::Unobserved
            },
            &trigger,
        )? { return Ok(false); }
        tx.execute("INSERT INTO app_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![saved_key, saved_witness])?;
        // Retire old target/guard metadata, never the historical attempt record.
        for key in [crate::compaction::CompactionKeys::new(&thread).automatic_target(),crate::compaction::CompactionKeys::new(&thread).automatic_guard(),crate::compaction::CompactionKeys::new(&thread).automatic_status()] {tx.execute("DELETE FROM app_meta WHERE key=?1",[key])?;}
        tx.commit()?;Ok(true)
    }).await.map_err(storage_error)?;
    if !can_run {
        return Ok(ProactiveOutcome::NotStarted);
    }
    control.diagnostics.record(
        crate::diagnostics::DiagnosticEvent::AutomaticCompactionStarted,
        ids.clone(),
    );
    control.changed(&snapshot.thread);
    snapshot.input.take();
    // The spill committed before this attempt's summary stage, if any. The
    // terminal record aggregates it with the summary (compact list reads it).
    let mut committed_spill: Option<crate::compaction::CompactResult> = None;
    let result: Result<crate::compaction::CompactResult, ApiError> = async {
        let route = spill_route(spill_effective, a, target);
        if route == SpillRoute::SpillOnly {
            let spilled = automatic
                .observed(
                    control,
                    "closed_spill",
                    compactor.spill_staged_cancellable(
                        &snapshot.thread,
                        false,
                        u64::MAX,
                        slot.stop.clone(),
                        Some(automatic.stage("closed_spill")),
                    ),
                )
                .await?;
            #[cfg(test)]
            if !spilled.no_target {
                // Keep the fault hook at every real postcommit stage boundary;
                // closed-spill-only attempts do not pass through summary_stage.
                fault_tests::checkpoint(control, slot, "closed_spill").await?;
            }
            return Ok(spilled);
        }
        // With spill disabled, keep the same summary/adoption path but skip
        // both automatic spill stages and the #A range-selection read.
        let active = slot
            .turn
            .lock()
            .await
            .as_ref()
            .is_some_and(|turn| turn.turn == snapshot.turn);
        if route == SpillRoute::SpillThenSummary {
            // Commit an eligible closed spill first. Do not spill active work
            // until the shared closed-summary planner confirms NoTarget.
            let spilled = automatic
                .observed(
                    control,
                    "closed_spill",
                    compactor.spill_staged_cancellable(
                        &snapshot.thread,
                        false,
                        u64::MAX,
                        slot.stop.clone(),
                        Some(automatic.stage("closed_spill")),
                    ),
                )
                .await?;
            #[cfg(test)]
            if !spilled.no_target {
                fault_tests::checkpoint(control, slot, "closed_spill").await?;
            }
            if !spilled.no_target {
                committed_spill = Some(spilled);
            }
        }
        let mode = if active {
            SummaryStageMode::Active {
                spill_after_no_target: route == SpillRoute::SpillThenSummary,
            }
        } else {
            SummaryStageMode::Closed
        };
        let outcome = summary_stage(
            SummaryStageOwner {
                control,
                compactor: &compactor,
                thread: &snapshot.thread,
                boundary,
                automatic: &automatic,
                run_stop: run_stop.clone(),
            },
            mode,
            slot,
        )
        .await;
        if outcome.committed_active_spill.is_some() {
            committed_spill = outcome.committed_active_spill;
        }
        outcome.summary
    }
    .await;
    // A retiring owner must not remove a newer owner's witness.
    let cleanup = control
        .store
        .database
        .call(move |db| {
            db.execute(
                "DELETE FROM app_meta WHERE key=?1 AND value=?2",
                params![active_key, witness],
            )?;
            Ok(())
        })
        .await
        .map_err(storage_error);
    control.diagnostics.record(
        crate::diagnostics::DiagnosticEvent::AutomaticCompactionFinished,
        ids,
    );
    control.changed(&snapshot.thread);
    cleanup?;
    let result = match result {
        Ok(compacted) => compactor
            .proactive_history_characters(&snapshot.thread)
            .await
            .map(|_| compacted),
        Err(error) => Err(error),
    };
    let path_changed = committed_spill
        .as_ref()
        .is_some_and(|spill| !spill.no_target)
        || result.as_ref().is_ok_and(|summary| !summary.no_target);
    // Aggregate of every stage this attempt adopted: the committed spill plus
    // the summary. A spill committed before a failed summary stays adopted.
    let summary = match (&result, committed_spill) {
        (Ok(result), spill) => {
            let mut summary = result.clone();
            if let Some(spill) = spill {
                summary.spilled_groups += spill.spilled_groups;
                summary.source_nodes += spill.source_nodes;
                summary.original_node_ids.extend(spill.original_node_ids);
                summary.no_target = summary.no_target && spill.no_target;
            }
            Some(json!(summary))
        }
        (Err(error), Some(spill)) => {
            let mut summary = json!(spill);
            summary["summary_rejected"] = json!(true);
            if let Some(details) = error.details.as_ref().and_then(Value::as_object) {
                for field in [
                    "summary_usage",
                    "source_characters",
                    "summary_characters",
                    "summary_limit",
                    "model_requests",
                ] {
                    if let Some(value) = details.get(field) {
                        summary[field] = value.clone();
                    }
                }
            }
            Some(summary)
        }
        (Err(error), None) => {
            let mut summary = serde_json::Map::new();
            summary.insert("summary_rejected".into(), json!(true));
            if let Some(details) = error.details.as_ref().and_then(Value::as_object) {
                for field in [
                    "summary_usage",
                    "source_characters",
                    "summary_characters",
                    "summary_limit",
                    "model_requests",
                ] {
                    if let Some(value) = details.get(field) {
                        summary.insert(field.into(), value.clone());
                    }
                }
            }
            (summary.len() > 1).then_some(Value::Object(summary))
        }
    };
    let no_target = summary
        .as_ref()
        .is_some_and(|summary| summary["no_target"] == true);
    let outcome = terminal_attempt_outcome(&result, no_target);
    let summary = summary.or_else(|| {
        result
            .as_ref()
            .err()
            .and_then(|error| error.details.clone())
    });
    let mut terminal = json!({"metrics":summary});
    if let Err(error) = &result {
        terminal["error"] = serde_json::to_value(error)
            .map_err(|error| ApiError::new(ErrorCode::SaveFailed, error.to_string()))?;
    }
    let (attempt, token) = (automatic.attempt.clone(), automatic.token.clone());
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            crate::compaction::attempt_finish_tx(&tx, &attempt, &token, outcome, Some(&terminal))?;
            tx.commit()?;
            Ok(())
        })
        .await
        .map_err(storage_error)?;
    control.changed(&snapshot.thread);
    // The truthful terminal record is saved first. A storage failure is then
    // still a driver storage failure (fail_storage, owner shutdown; Control
    // "アプリ保存障害"), never a recorded failure followed by the next request.
    if let Err(error) = result
        && (slot.stop.is_cancelled() || error.is_storage_failure())
    {
        return Err(error);
    }
    Ok(ProactiveOutcome::Finished { path_changed })
}
pub(super) fn spawn_background(
    control: Arc<Control>,
    mut snapshot: Snapshot,
    slot: DriverSlot,
    boundary: Arc<tokio::sync::Mutex<()>>,
    cancel: tokio_util::sync::CancellationToken,
    plan: ProactivePlan,
) -> BackgroundJob {
    let task_cancel = cancel.clone();
    let (started_tx, started) = tokio::sync::oneshot::channel();
    let thread = snapshot.thread.clone();
    let control_for_cleanup = control.clone();
    let task = tokio::spawn(async move {
        let result = std::panic::AssertUnwindSafe(async {
            let guard = tokio::select! {
                biased;
                _ = task_cancel.cancelled() => None,
                guard = boundary.lock() => Some(guard),
            };
            let _ = started_tx.send(());
            let Some(guard) = guard else {
                return Ok(ProactiveOutcome::NotStarted);
            };
            let mut boundary_owner = crate::compaction::boundary::Boundary::new(&boundary, guard);
            let result = maybe_compact_with_run_stop(
                &control,
                &mut snapshot,
                &slot,
                &mut boundary_owner,
                task_cancel,
                plan,
            )
            .await;
            drop(boundary_owner.into_guard());
            result
        })
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(invalid("background proactive compaction task panicked")));
        if let Err(error) = &result
            && error.is_storage_failure()
        {
            control.fail_storage(error.sqlite_primary_code()).await;
        }
        control_for_cleanup
            .live
            .complete_background(&thread, &slot.proactive_job)
            .await;
        slot.nudge.notify_one();
        control_for_cleanup.changed(&thread);
        result
    });

    BackgroundJob {
        cancel,
        started: Some(started),
        task,
    }
}
