//! Persistent state changes, executed on the existing caller DB job/transaction.
//! Terminal updates preserve settled audit data and classify zero-row outcomes.
use crate::{
    protocol::{ApiError, AttemptState, ErrorCode, RunState, TurnState},
    storage::StorageError,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
mod interrupted_tools;
pub(crate) use interrupted_tools::{RepairReport, repair_interrupted_tool_groups};

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Create the Turn and its existing context observation in the caller's
/// transaction. Admission predicates and wake/recovery policy stay with callers.
pub(super) fn create_turn_tx(
    tx: &rusqlite::Connection,
    thread: &str,
    run: &str,
    created_at: &str,
    started_at: &str,
    input_operation_id: Option<&str>,
    opening_notice: Option<&str>,
) -> rusqlite::Result<String> {
    let turn = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES(?1,?2,?3,'preparing',?4)",
        params![turn, thread, run, created_at],
    )?;
    super::context::turn_started(
        tx,
        thread,
        run,
        &turn,
        started_at,
        input_operation_id,
        opening_notice,
    )?;
    Ok(turn)
}

/// Resume one observed recovery Turn and only its held recovery input.
/// Authorization, context actor and wake policy remain at each admission caller.
pub(super) fn resume_recovery_turn_tx(
    tx: &rusqlite::Transaction<'_>,
    thread: &str,
    run: &str,
    turn: &str,
    generation: i64,
    at: &str,
) -> Result<bool, StorageError> {
    resume_recovery_turn_with_retry_tx(tx, (thread, run, turn, generation), false, at)
}

pub(super) fn resume_recovery_turn_with_retry_tx(
    tx: &rusqlite::Transaction<'_>,
    (thread, run, turn, generation): (&str, &str, &str, i64),
    human_retry: bool,
    at: &str,
) -> Result<bool, StorageError> {
    use super::usage_limit_retry as usage;
    let reason: Option<Option<String>> = tx
        .query_row(
            "SELECT recovery_reason_json FROM turn WHERE id=?1 AND thread_id=?2 AND run_id=?3
         AND generation=?4 AND state='recovery_wait'
         AND EXISTS(SELECT 1 FROM run r WHERE r.id=turn.run_id AND r.state='live')",
            params![turn, thread, run, generation],
            |row| row.get(0),
        )
        .optional()?;
    let Some(reason) = reason else {
        return Ok(false);
    };
    let mut parsed: Option<Value> = reason
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok());
    let consumed_now = parsed.as_mut().is_some_and(|reason| {
        let Some(reset) = usage::reset(reason) else {
            return false;
        };
        usage::mark_consumed(reason, reset.timestamp());
        // The reset is consumed whatever the setting, so the saved hint stops promising it.
        if let Some(hint) = usage::hint(reason, true) {
            reason["hint"] = hint.into();
        }
        true
    });
    super::message_delivery::recover_on_resume_tx(
        tx,
        thread,
        run,
        turn,
        json!({"kind":"shellboy"}),
        at,
    )?;
    let remaining: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM receipt INDEXED BY receipt_target WHERE target_thread_id=?1 AND state='held' AND turn_id=?2 AND run_id=?3 AND hold_reason='recovery_wait')", params![thread,turn,run], |r| r.get(0))?;
    // One admission drains one bounded unit and commits its reset with the transition.
    let (state, reason) =
        if remaining || super::message_delivery::interrupted_remaining(tx, thread)? {
            (
                "recovery_wait",
                if consumed_now {
                    parsed.map(|value| value.to_string())
                } else {
                    reason
                },
            )
        } else {
            (
                "preparing",
                usage::admitted_metadata(
                    parsed.as_ref().and_then(usage::consumed),
                    human_retry.then(|| generation + 1),
                ),
            )
        };
    let changed = tx.execute(
        "UPDATE turn SET state=?2,generation=generation+1,recovery_reason_json=?3
         WHERE id=?1 AND generation=?4 AND state='recovery_wait'",
        params![turn, state, reason, generation],
    )?;
    if changed == 1 {
        tx.execute("DELETE FROM turn_foreground_hold WHERE turn_id=?1", [turn])?;
    }
    // The caller rolls back the receipt batch if the transition writes no row.
    Ok(changed == 1)
}

/// A DB transition result, not a second in-memory attempt state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttemptTransition {
    Applied,
    AlreadyApplied,
    Obsolete,
}

pub(super) fn adopt_attempt(
    db: &Connection,
    attempt: &str,
) -> Result<AttemptTransition, StorageError> {
    let adopted: Option<String> = db.query_row(
        "UPDATE model_attempt SET input_manifest_json=json_set(input_manifest_json,'$.adoption',json_object('outcome','adopted'))
         WHERE id=?1 AND kind='conversation' AND (state='completed' OR (state='incomplete' AND json_extract(error_json,'$.error.kind')='output_limit')) AND json_type(input_manifest_json,'$.adoption') IS NULL
         AND EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id
                    WHERE u.id=model_attempt.turn_id AND u.generation=model_attempt.generation
                    AND u.state='running' AND r.state='live') RETURNING state",
        [attempt], |row| row.get(0),
    ).optional()?;
    if adopted.as_deref() == Some("completed") {
        let evidence:(String,String,String,Option<String>,Option<i64>)=db.query_row(
            "SELECT t.thread_id,a.profile_id,a.model_id,CASE WHEN json_type(a.input_manifest_json,'$.compaction_report_token') IS NULL THEN NULL WHEN json_type(a.input_manifest_json,'$.compaction_report_token')='object' THEN json_extract(a.input_manifest_json,'$.compaction_report_token') ELSE 'invalid-type' END, json_extract(a.usage_json,'$.input_tokens') FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE a.id=?1",
            [attempt],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        crate::compaction::a_state::complete_report_tx(
            db,
            &evidence.0,
            &evidence.1,
            &evidence.2,
            attempt,
            evidence
                .3
                .as_deref()
                .map(|json| {
                    serde_json::from_str::<crate::compaction::a_state::Token>(json)
                        .map_err(|e| crate::storage::StorageError::Schema(e.to_string()))
                })
                .transpose()?,
            evidence.4.and_then(|input| u64::try_from(input).ok()),
        )?;
    }
    if adopted.is_some() {
        return Ok(AttemptTransition::Applied);
    }
    let row = db.query_row("SELECT a.state,a.generation,u.generation,u.state,r.state FROM model_attempt a JOIN turn u ON u.id=a.turn_id JOIN run r ON r.id=u.run_id WHERE a.id=?1", [attempt], |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?))).optional()?;
    let Some((state, generation, current, turn, run)) = row else {
        return Err(ApiError::new(
            ErrorCode::TargetUnavailable,
            "Model attempt is no longer available",
        )
        .into());
    };
    let state: AttemptState = serde_json::from_value(Value::String(state))
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Unknown saved model attempt state"))?;
    if generation != current || run != "live" {
        return Ok(AttemptTransition::Obsolete);
    }
    if state == AttemptState::Completed {
        return Ok(AttemptTransition::AlreadyApplied);
    }
    if turn != "running"
        || matches!(
            state,
            AttemptState::Failed | AttemptState::Incomplete | AttemptState::Cancelled
        )
    {
        return Ok(AttemptTransition::Obsolete);
    }
    Err(if state == AttemptState::Inflight {
        ApiError::new(
            ErrorCode::OperationConflict,
            "Model attempt was not changed at its expected boundary",
        )
    } else {
        ApiError::new(
            ErrorCode::InvalidState,
            "Model attempt predecessor does not permit this transition",
        )
    }
    .into())
}
pub(super) struct CancelledAgentAttempt {
    pub reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
    pub attempt: String,
    pub turn: String,
    pub generation: i64,
    pub usage: Option<crate::usage::StandardUsage>,
}

impl CancelledAgentAttempt {
    pub(super) fn settle(
        &self,
        tx: &rusqlite::Transaction<'_>,
        run: &str,
        at: &str,
    ) -> Result<(), StorageError> {
        let changed = tx.execute("UPDATE model_attempt SET state='cancelled',ended_at=?5,usage_json=COALESCE(?6,usage_json) WHERE id=?1 AND turn_id=?2 AND generation=?3 AND state='inflight' AND json_extract(input_manifest_json,'$.backend_kind')='agent' AND EXISTS(SELECT 1 FROM turn WHERE id=?2 AND run_id=?4)", params![self.attempt,self.turn,self.generation,run,at,self.usage.map(|usage| usage.to_value().to_string())])?;
        if changed != 1 {
            return Err(ApiError::new(
                ErrorCode::OperationConflict,
                "Delegated cancellation no longer owns the attempt",
            )
            .into());
        }
        crate::model::request_path::save_reported_selection(
            tx,
            &self.attempt,
            self.reported_selection.as_ref(),
        )?;
        Ok(())
    }
}

pub(super) fn cancel_run_attempts(
    db: &Connection,
    run: &str,
    at: &str,
) -> Result<usize, StorageError> {
    Ok(db.execute("UPDATE model_attempt SET state='cancelled',ended_at=?2 WHERE turn_id IN (SELECT id FROM turn WHERE run_id=?1) AND state IN ('preparing','inflight')",params![run,at])?)
}
pub(crate) fn interrupt_previous_attempts(
    db: &Connection,
    at: &str,
) -> Result<usize, StorageError> {
    Ok(db.execute("UPDATE model_attempt SET state='incomplete',ended_at=?1,error_json=?2 WHERE state IN ('preparing','inflight')",params![at,r#"{"kind":"interrupted","message":"Previous instance ended; server-side results may be uncertain"}"#])?)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn recover_turn_tx(
    tx: &rusqlite::Transaction<'_>,
    thread: &str,
    run: &str,
    turn: &str,
    generation: i64,
    error: &ApiError,
) -> Result<bool, StorageError> {
    recover_turn_with_outputs(
        tx,
        thread,
        run,
        turn,
        generation,
        error,
        (&mut Default::default(), &mut Default::default()),
    )
}

/// The reason a Turn saves when it enters `recovery_wait`: the failure, when it happened, and the
/// usage-limit reset the Turn already consumed (`retained_reset`).
pub(super) fn recovery_reason(error: &ApiError, retained_reset: Option<i64>) -> Value {
    let mut reason = error.clone();
    let mut details = match reason.details.take() {
        None => serde_json::Map::new(),
        Some(Value::Object(details)) => details,
        Some(original) => serde_json::Map::from_iter([("original_details".into(), original)]),
    };
    details.insert("last_failure_at".into(), Value::String(now()));
    reason.details = Some(Value::Object(details));
    let mut reason = serde_json::to_value(&reason).expect("recovery reason serializes");
    if let Some(at) = retained_reset {
        super::usage_limit_retry::mark_consumed(&mut reason, at);
    }
    reason
}

pub(super) fn recover_turn_with_outputs(
    tx: &rusqlite::Transaction<'_>,
    thread: &str,
    run: &str,
    turn: &str,
    generation: i64,
    error: &ApiError,
    effects: (
        &mut super::outputs::Batch,
        &mut super::reply::RecoveryNotices,
    ),
) -> Result<bool, crate::storage::StorageError> {
    let (outputs, notices) = effects;
    let reason = recovery_reason(error, super::usage_limit_retry::retained_reset(tx, turn)?);
    let changed=tx.execute("UPDATE turn SET state='recovery_wait',recovery_reason_json=?2 WHERE id=?1 AND generation=?3 AND state IN ('preparing','running','waiting') AND interrupt_requested_at IS NULL AND EXISTS(SELECT 1 FROM run r WHERE r.id=turn.run_id AND r.state='live')",params![turn,reason.to_string(),generation])?;
    if changed > 0 {
        let mut stmt = tx.prepare("UPDATE attachment_delivery SET status='held' WHERE thread_id=?1 AND status='accepted' RETURNING node_id")?;
        let nodes = stmt.query_map([thread], |row| row.get::<_, String>(0))?;
        for node in nodes {
            outputs.source(tx, thread, &node?)?;
        }
        super::revisit::hand_off_tx(tx, Some(thread), "recovery_wait", Some((run, turn)), &now())?;
        record_recovery_event(
            tx,
            run,
            &format!("recovery-{turn}-{generation}"),
            "recovery_wait",
            json!({"thread_id":thread,"run_id":run,"turn_id":turn,"generation":generation,"state":"recovery_wait","error":reason}),
        )?;
        notices.record(tx, thread, run, turn, generation, &reason)?;
    }
    Ok(changed > 0)
}

/// A notice-only failure releases the unadmitted offer or settles its linked delivery.
pub(super) fn fail_recovery_notice_tx(
    tx: &rusqlite::Transaction<'_>,
    run: &str,
    turn: &str,
    generation: i64,
    error: &ApiError,
) -> Result<bool, StorageError> {
    let opening: Option<String> = tx
        .query_row(
            "SELECT json_extract(e.payload_ref_json,'$.change.opening_notice_event_id')
         FROM event e JOIN turn u ON u.id=e.id JOIN run r ON r.id=u.run_id
         WHERE e.id=?1 AND r.id=?2 AND r.state='live' AND u.interrupt_requested_at IS NULL
         AND NOT EXISTS(SELECT 1 FROM receipt a WHERE a.run_id=?2 AND a.turn_id=?1)
         AND NOT EXISTS(SELECT 1 FROM node n JOIN event other ON other.id=n.notification_event_id
                        WHERE n.turn_id=?1 AND other.kind<>'context_changed')
         AND json_extract(e.payload_ref_json,'$.change.attachment_admitted') IS NOT 1",
            params![turn, run],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    let Some(opening) = opening else {
        return Ok(false);
    };
    if !fail_turn_tx(tx, turn, generation, error)? {
        return Ok(false);
    }
    let mut stmt = tx.prepare("SELECT e.id FROM node n JOIN event e ON e.id=n.notification_event_id WHERE n.turn_id=?1 AND e.kind='context_changed' AND json_extract(e.payload_ref_json,'$.kind')='reply_recovery_wait'")?;
    let mut admitted_opening = false;
    for event in stmt.query_map([turn], |r| r.get::<_, String>(0))? {
        let event = event?;
        admitted_opening |= event == opening;
        super::message_delivery::settle_notification_tx(tx, &event, run, None)?;
    }
    if !admitted_opening {
        tx.execute(
            "DELETE FROM delivery WHERE event_id=?1 AND recipient_id=?2 AND state='pending'",
            params![opening, run],
        )?;
    }
    Ok(true)
}

/// Settle an open Turn as failed with its reason, without recovery. Used for a
/// Turn that holds no person's input to retry (an agent's own cycle, #713).
pub(super) fn fail_turn_tx(
    tx: &rusqlite::Transaction<'_>,
    turn: &str,
    generation: i64,
    error: &ApiError,
) -> Result<bool, crate::storage::StorageError> {
    let reason = serde_json::to_value(error).expect("failure reason serializes");
    let changed = tx.execute(
        "UPDATE turn SET state='failed',ended_at=?3,recovery_reason_json=?4 WHERE id=?1 AND generation=?2 AND state IN ('preparing','running','waiting')",
        params![turn, generation, now(), reason.to_string()],
    )?;
    Ok(changed > 0)
}

pub(super) fn record_recovery_event(
    tx: &rusqlite::Transaction<'_>,
    child_run: &str,
    event_id: &str,
    kind: &str,
    payload: Value,
) -> Result<(), crate::storage::StorageError> {
    if kind == "recovery_wait"
        && let Some(thread) = payload.get("thread_id").and_then(Value::as_str)
    {
        tx.execute("INSERT OR IGNORE INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at) VALUES(?1,'recovery_wait',?2,?3,?4,?5)",params![event_id,json!({"run_id":child_run}).to_string(),thread,payload.to_string(),now()])?;
    }
    Ok(())
}

/// next() has checked that no Turn, pending input, or owned live work remains
/// in this same transaction; preserve its normal completion notification.
pub(super) fn complete_idle_run(
    tx: &rusqlite::Transaction<'_>,
    run: &str,
) -> Result<(), StorageError> {
    let changed = tx.execute(
        "UPDATE run SET state='completed',ended_at=?2 WHERE id=?1 AND state='live'",
        params![run, now()],
    )?;
    if changed == 0 {
        let saved: Option<String> = tx
            .query_row("SELECT state FROM run WHERE id=?1", [run], |r| r.get(0))
            .optional()?;
        let saved = saved
            .ok_or_else(|| ApiError::new(ErrorCode::TargetUnavailable, "Run no longer exists"))?;
        let saved: RunState = serde_json::from_value(Value::String(saved))
            .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Unknown saved Run state"))?;
        return if saved == RunState::Live {
            Err(ApiError::new(
                ErrorCode::OperationConflict,
                "Run did not complete at its expected boundary",
            )
            .into())
        } else {
            Ok(()) // Settled completion or obsolete stopping/terminal ownership.
        };
    }

    Ok(())
}

/// A normal completed response with no calls is saved in this transaction.
/// New accepted input keeps this Turn open for the following request.
pub(super) fn complete_answer_turn(
    tx: &rusqlite::Transaction<'_>,
    turn: &str,
    node: &str,
) -> Result<bool, StorageError> {
    let pending: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM receipt WHERE turn_id=?1 AND state='accepted')",
        [&turn],
        |r| r.get(0),
    )?;
    if !pending {
        let changed = tx.execute(
            "UPDATE turn SET state='completed',answer_node_id=?2,ended_at=?3 WHERE id=?1 AND state='running' AND EXISTS(SELECT 1 FROM run r WHERE r.id=turn.run_id AND r.state='live')",
            params![turn, node, now()],
        )?;
        if changed == 0 {
            let saved = tx.query_row("SELECT u.state,u.answer_node_id,r.state FROM turn u JOIN run r ON r.id=u.run_id WHERE u.id=?1",[turn],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?))).optional()?.ok_or_else(|| ApiError::new(ErrorCode::TargetUnavailable,"Turn no longer exists"))?;
            let state: TurnState = serde_json::from_value(Value::String(saved.0))
                .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Unknown saved Turn state"))?;
            let owner: RunState = serde_json::from_value(Value::String(saved.2))
                .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Unknown saved Run state"))?;
            if state == TurnState::Completed {
                return if saved.1.as_deref() == Some(node) {
                    Ok(false)
                } else {
                    Err(ApiError::new(
                        ErrorCode::OperationConflict,
                        "Turn already has a different answer",
                    )
                    .into())
                };
            }
            if matches!(state, TurnState::Stopped | TurnState::Failed) || owner != RunState::Live {
                return Ok(false); // Obsolete completion cannot revive a settled Turn.
            }
            let code = if state == TurnState::Running {
                ErrorCode::OperationConflict
            } else {
                ErrorCode::InvalidState
            };
            return Err(
                ApiError::new(code, "Turn did not complete at its expected boundary").into(),
            );
        }
        return Ok(true);
    }
    Ok(false)
}

pub(crate) const MODEL_REQUEST_CEILING_REACHED: &str = "model_request_ceiling_reached";

pub(crate) enum RunStopAdmission<'a> {
    Explicit {
        at: &'a str,
    },
    /// Ownership has already been frozen, and every live handle has drained.
    DriverDrain,
    ModelRequestCeilingReached,
}

/// Fence in-flight results before releasing this transaction to the drain.
pub(crate) fn admit_run_stop_tx(
    tx: &rusqlite::Transaction<'_>,
    run: &str,
    admission: RunStopAdmission<'_>,
    outputs: &mut super::outputs::Batch,
) -> Result<bool, StorageError> {
    let (reason, hold_at) = match admission {
        RunStopAdmission::Explicit { at } => (Some("explicit_stop"), Some(at)),
        // Drain preserves a prior explicit reason; accepted receipts are settled
        // at the terminal boundary, not by a second explicit admission.
        RunStopAdmission::ModelRequestCeilingReached => (Some(MODEL_REQUEST_CEILING_REACHED), None),
        RunStopAdmission::DriverDrain => (None, None),
    };
    tx.execute("UPDATE run SET state='stopping',stop_reason=COALESCE(?2,stop_reason) WHERE id=?1 AND state='live'",params![run,reason])?;
    tx.execute("UPDATE turn SET generation=generation+1 WHERE run_id=?1 AND state IN ('preparing','running','waiting','recovery_wait')",[run])?;
    let retired = tx.execute("DELETE FROM turn_foreground_hold WHERE turn_id IN (SELECT id FROM turn WHERE run_id=?1 AND state IN ('preparing','running','waiting','recovery_wait'))", [run])?;
    super::attachment_delivery::hold_run_with_outputs(tx, run, outputs)?;
    if let Some(at) = hold_at {
        let (state, reason) = super::reply::returned_deleted_ask!("'held'", "'stopping'");
        tx.execute(&format!("UPDATE receipt SET state={state},hold_reason={reason},updated_at=?2 WHERE run_id=?1 AND state='accepted'"),params![run,at])?;
    }
    Ok(retired != 0)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn stop_drained_runs(
    tx: &rusqlite::Transaction<'_>,
    owned: &[(String, String)],
    stopping_for_shutdown: bool,
    keys: &mut Vec<super::wait::wakes::Key>,
) -> Result<(), StorageError> {
    stop_drained_runs_with_report(tx, owned, stopping_for_shutdown, keys, None).map(drop)
}

pub(super) fn stop_drained_runs_with_report(
    tx: &rusqlite::Transaction<'_>,
    owned: &[(String, String)],
    stopping_for_shutdown: bool,
    keys: &mut Vec<super::wait::wakes::Key>,
    report: Option<&CancelledAgentAttempt>,
) -> Result<Vec<String>, StorageError> {
    stop_drained_runs_inner(tx, owned, stopping_for_shutdown, None, keys, report)
}

/// Exact Run stop settlement; unlike startup/owner shutdown this repairs only
/// the Thread whose Run is being stopped.
pub(super) fn stop_drained_run_tx(
    tx: &rusqlite::Transaction<'_>,
    run: &str,
    thread: &str,
    keys: &mut Vec<super::wait::wakes::Key>,
) -> Result<(), StorageError> {
    stop_drained_runs_inner(
        tx,
        &[(run.to_owned(), thread.to_owned())],
        false,
        Some(thread),
        keys,
        None,
    )
    .map(drop)
}

fn stop_drained_runs_inner(
    tx: &rusqlite::Transaction<'_>,
    owned: &[(String, String)],
    stopping_for_shutdown: bool,
    repair_thread: Option<&str>,
    keys: &mut Vec<super::wait::wakes::Key>,
    report: Option<&CancelledAgentAttempt>,
) -> Result<Vec<String>, StorageError> {
    use super::wait::wakes::Key;
    let mut changed = Vec::new();
    for (run, thread) in owned {
        // The same held input a send to this stopping Run would have produced.
        super::revisit::hand_off_tx(
            tx,
            Some(thread),
            if stopping_for_shutdown {
                "previous_instance_interrupted"
            } else {
                "stopping"
            },
            None,
            &now(),
        )?;
        let mut statement = tx.prepare("UPDATE turn SET state='stopped',ended_at=?2 WHERE run_id=?1 AND state IN ('preparing','running','waiting','recovery_wait') RETURNING id")?;
        let mut changed_state = false;
        for id in statement.query_map(params![run, now()], |row| row.get(0))? {
            changed_state = true;
            keys.push(Key::Turn(id?));
        }
        if let Some(report) = report {
            report.settle(tx, run, &now())?;
        }
        cancel_run_attempts(tx, run, &now())?;
        let mut statement = tx.prepare("UPDATE shell_execution SET state='stopped',output_complete=0,ended_at=?2,end_reason='run_stopped_before_spawn_or_collection' WHERE owner_run_id=?1 AND state IN ('starting','running','stopping') RETURNING id")?;
        for id in statement.query_map(params![run, now()], |row| row.get(0))? {
            keys.extend(Key::shell_terminal(id?));
        }
        if tx.execute("UPDATE run SET state='stopped',stop_settlement_failure=NULL,ended_at=?2,stop_reason=COALESCE(stop_reason,?3) WHERE id=?1 AND state IN ('live','stopping')",params![run,now(),if stopping_for_shutdown {Some("app_shutdown")} else {None}])? != 0 {
            changed_state = true;
            keys.extend([Key::Run(run.clone()), Key::ThreadSettled(thread.clone())]);
        }
        if changed_state {
            changed.push(thread.clone());
        }
        let (state, reason) = super::reply::returned_deleted_ask!("'held'", "'stopped'");
        if tx.execute(&format!("UPDATE receipt SET state={state},hold_reason={reason},updated_at=?2 WHERE run_id=?1 AND state='accepted'"),params![run,now()])? != 0 {
            keys.push(Key::CallerInput(thread.clone()));
        }
    }
    if let Some(thread) = repair_thread {
        super::message_delivery::repair_terminal_thread_tx(tx, thread, &now())?;
    } else {
        super::message_delivery::repair_terminal_tx(tx, &now())?;
    }
    Ok(changed)
}

/// The Runs an owner boundary keeps as they are (#767): live, with the open Turn waiting
/// in `recovery_wait` and no interrupt asked. Nothing of such a Turn is under way, so
/// keeping it replays nothing; only the person's choice (Retry or Stop) stays. Every
/// step that settles or records an owner boundary reads this one set, as a JSON array
/// of Run IDs, in the transaction that uses it.
pub(super) fn kept_runs(db: &rusqlite::Connection) -> rusqlite::Result<String> {
    db.query_row(
        "SELECT json_group_array(u.run_id) FROM turn u INDEXED BY one_open_turn CROSS JOIN run r ON r.id=u.run_id
         WHERE u.state IN ('preparing','running','waiting','recovery_wait')
           AND u.state='recovery_wait' AND r.state='live' AND u.interrupt_requested_at IS NULL",
        [],
        |row| row.get(0),
    )
}

/// Whether `run` is in `kept_runs`.
pub(super) fn is_kept_run(db: &rusqlite::Connection, run: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM json_each(?1) WHERE value=?2)",
        params![kept_runs(db)?, run],
        |row| row.get(0),
    )
}

/// Startup has saved the interrupted context; no previous work is replayed.
pub(crate) fn interrupt_previous_work(
    tx: &rusqlite::Transaction<'_>,
    now: &str,
    timings: &mut crate::diagnostics::RecoveryTimings,
) -> Result<RepairReport, StorageError> {
    use crate::diagnostics::RecoveryStage;
    let settlement_started = std::time::Instant::now();
    super::foreground_hold::clear_previous_owner(tx)?;
    let preserved = kept_runs(tx)?;
    tx.execute(
        "DELETE FROM app_meta WHERE key >= 'compact.automatic_active.' AND key < 'compact.automatic_active/'",
        [],
    )?;
    tx.execute("UPDATE turn INDEXED BY one_open_turn SET state='stopped',ended_at=?1,recovery_reason_json=?2 WHERE state IN ('preparing','running','waiting','recovery_wait') AND run_id NOT IN (SELECT value FROM json_each(?3))",rusqlite::params![now,r#"{"reason":"previous_instance_interrupted","result_uncertain":true}"#,preserved])?;
    #[cfg(unix)]
    let settle = "UPDATE shell_execution INDEXED BY shell_active_owner SET state='failed',ended_at=?1,end_reason='previous_instance_interrupted_os_state_unverified',output_complete=0,shell_json=json_set(shell_json,'$.recovery',json('{\"os_state\":\"unverified\",\"result_uncertain\":true}')) WHERE state IN ('starting','running','stopping') RETURNING id,schedule_id";
    #[cfg(not(unix))]
    let settle = "UPDATE shell_execution INDEXED BY shell_active_owner SET state='stopped',ended_at=?1,end_reason='previous_instance_interrupted',output_complete=0 WHERE state IN ('starting','running','stopping') RETURNING id,schedule_id";
    let scheduled = tx
        .prepare(settle)?
        .query_map([now], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .filter_map(|row| match row {
            Ok((id, Some(_))) => Some(Ok(id)),
            Ok((_, None)) => None,
            Err(err) => Some(Err(err)),
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in scheduled {
        super::schedule::retire_oneshot(tx, &id)?;
    }
    tx.execute(
        "UPDATE schedule INDEXED BY service_recovery_enabled SET next_at=unixepoch(?1) WHERE kind='service' AND enabled=1",
        [now],
    )?;
    timings.add(RecoveryStage::Settlement, settlement_started.elapsed());
    let report = timings.measure(RecoveryStage::ToolRepair, || {
        repair_interrupted_tool_groups(tx, now)
    })?;
    let settlement_started = std::time::Instant::now();
    tx.execute("UPDATE run INDEXED BY one_live_run SET state='stopped',stop_settlement_failure=NULL,ended_at=?1,stop_reason=COALESCE(stop_reason,'previous_instance_interrupted') WHERE state IN ('live','stopping') AND id NOT IN (SELECT value FROM json_each(?2))",params![now,preserved])?;
    interrupt_previous_attempts(tx, now)?;
    tx.execute("UPDATE attachment_delivery INDEXED BY attachment_delivery_recovery SET status='held' WHERE status='accepted' AND (target_run_id IS NOT NULL OR json_extract(origin_json,'$.kind')='shell')",[])?;
    // A kept Run's receipts stay accepted for its retry; unassigned ones are held.
    let (state, reason) =
        super::reply::returned_deleted_ask!("'held'", "'previous_instance_interrupted'");
    tx.execute(&format!("UPDATE receipt INDEXED BY receipt_recovery_pending SET state={state},hold_reason={reason},updated_at=?1 WHERE state IN ('accepted','held') AND state='accepted' AND (run_id IS NULL OR run_id NOT IN (SELECT value FROM json_each(?2)))"),params![now,preserved])?;
    super::revisit::hand_off_tx(tx, None, "previous_instance_interrupted", None, now)?;
    timings.add(RecoveryStage::Settlement, settlement_started.elapsed());
    timings.measure(RecoveryStage::DeliveryRepair, || {
        super::message_delivery::repair_terminal_tx(tx, now)
    })?;
    Ok(report)
}

/// Final fallback after all Control workers and accepted requests have drained.
/// Individual run stops above have already handled attempts/shells/receipts.
pub(super) fn finish_drained_shutdown(tx: &rusqlite::Transaction<'_>) -> Result<(), StorageError> {
    super::foreground_hold::clear_previous_owner(tx)?;
    let preserved = kept_runs(tx)?;
    tx.execute("UPDATE attachment_delivery SET status='held' WHERE status='accepted' AND (target_run_id IS NOT NULL OR json_extract(origin_json,'$.kind')='shell')",[])?;
    tx.execute("UPDATE run SET state='stopped',stop_settlement_failure=NULL,ended_at=?1,stop_reason=COALESCE(stop_reason,'app_shutdown') WHERE state IN ('live','stopping') AND id NOT IN (SELECT value FROM json_each(?2))",params![now(),preserved])?;
    tx.execute("UPDATE turn SET state='stopped',ended_at=?1 WHERE state IN ('preparing','running','waiting','recovery_wait') AND run_id NOT IN (SELECT value FROM json_each(?2))",params![now(),preserved])?;
    super::message_delivery::repair_terminal_tx(tx, &now())?;
    Ok(())
}

pub(super) fn complete_tool_call(
    db: &Connection,
    group: &str,
    call: &str,
) -> Result<usize, StorageError> {
    let changed=db.execute("UPDATE tool_call SET state='completed' WHERE group_id=?1 AND call_id=?2 AND state IN ('pending','running')",params![group,call])?;
    if changed == 0 {
        return Err(tool_transition_error(db, group, call)?.into());
    }
    Ok(changed)
}
pub(super) fn start_tool_call(
    db: &Connection,
    group: &str,
    call_id: &str,
    execution_id: &str,
) -> Result<usize, StorageError> {
    let changed=db.execute("UPDATE tool_call SET state='running',operation_id=?3 WHERE group_id=?1 AND call_id=?2 AND state='pending'",params![group,call_id,execution_id])?;
    if changed == 0 {
        return Err(tool_transition_error(db, group, call_id)?.into());
    }
    Ok(changed)
}
fn tool_transition_error(
    db: &Connection,
    group: &str,
    call: &str,
) -> Result<ApiError, StorageError> {
    let state: Option<String> = db
        .query_row(
            "SELECT state FROM tool_call WHERE group_id=?1 AND call_id=?2",
            params![group, call],
            |r| r.get(0),
        )
        .optional()?;
    let code = match state.as_deref() {
        None => ErrorCode::TargetUnavailable,
        Some("pending" | "running" | "completed") => ErrorCode::OperationConflict,
        _ => ErrorCode::InvalidState,
    };
    Ok(ApiError::new(
        code,
        "Tool call is not at its expected transition boundary",
    ))
}
pub(super) fn fail_shell_spawn(
    db: &Connection,
    execution: &str,
    at: &str,
    error: &ApiError,
) -> Result<usize, StorageError> {
    finish_shell_spawn(
        db,
        execution,
        at,
        "failed",
        crate::shell::spawn_failure_reason(error),
    )
}
pub(super) fn cancel_shell_spawn(
    db: &Connection,
    execution: &str,
    at: &str,
) -> Result<usize, StorageError> {
    finish_shell_spawn(db, execution, at, "stopped", "stopped_before_spawn")
}
fn finish_shell_spawn(
    db: &Connection,
    execution: &str,
    at: &str,
    state: &str,
    reason: &str,
) -> Result<usize, StorageError> {
    // A saved stop intent can still be stopping when OS spawn fails. Settle
    // that admitted execution, but never overwrite an already terminal result.
    let changed=db.execute("UPDATE shell_execution SET state=?3,end_reason=CASE WHEN end_reason='owner_shutdown' THEN end_reason ELSE ?4 END,output_complete=0,ended_at=?2 WHERE id=?1 AND state IN ('starting','stopping')",params![execution,at,state,reason])?;
    if changed == 0 {
        let state: Option<String> = db
            .query_row(
                "SELECT state FROM shell_execution WHERE id=?1",
                [execution],
                |r| r.get(0),
            )
            .optional()?;
        return match state.as_deref() {
            Some("exited" | "failed" | "stopped") => Ok(0),
            Some("starting" | "running" | "stopping") => Err(ApiError::new(
                ErrorCode::OperationConflict,
                "Shell spawn result is no longer current",
            )
            .into()),
            None => Err(ApiError::new(
                ErrorCode::TargetUnavailable,
                "Shell execution no longer exists",
            )
            .into()),
            _ => Err(ApiError::new(ErrorCode::InvalidState, "Unknown saved shell state").into()),
        };
    }
    Ok(changed)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::request_path::{fail_attempt, incomplete_attempt};
    use serde_json::json;

    fn fixture(state: &str) -> Connection {
        crate::control::test_support::terminal_attempt_fixture("attempt", state)
    }
    fn saved(db: &Connection) -> (String, String, String) {
        db.query_row(
            "SELECT state,error_json,ended_at FROM model_attempt WHERE id='attempt'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }
    #[test]
    fn late_completion_cannot_rewrite_a_saved_answer_or_end_time() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
             INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','now');
             INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','running','now');
             INSERT INTO node(id,turn_id,kind,created_at) VALUES('answer','u','assistant_response','now');",
        ).unwrap();
        let tx = db.transaction().unwrap();
        let (run, turn, answer) = ("r", "u", "answer");
        for run_state in ["completed", "stopped", "failed", "stopping"] {
            for turn_state in ["completed", "stopped", "failed"] {
                tx.execute(
                    "UPDATE run SET state=?1,ended_at='original-run'",
                    [run_state],
                )
                .unwrap();
                tx.execute(
                    "UPDATE turn SET state=?1,ended_at='original-turn',answer_node_id=?2",
                    params![turn_state, answer],
                )
                .unwrap();
                complete_idle_run(&tx, run).unwrap();
                complete_answer_turn(&tx, turn, answer).unwrap();
                assert_eq!(
                    tx.query_row("SELECT state,ended_at FROM run", [], |r| Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?
                    )))
                    .unwrap(),
                    (run_state.into(), "original-run".into())
                );
                assert_eq!(
                    tx.query_row("SELECT state,ended_at FROM turn", [], |r| Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?
                    )))
                    .unwrap(),
                    (turn_state.into(), "original-turn".into())
                );
            }
        }
        tx.execute("UPDATE run SET state='completed'", []).unwrap();
        tx.execute("UPDATE turn SET state='completed'", []).unwrap();
        assert_eq!(
            complete_answer_turn(&tx, turn, "different-answer")
                .unwrap_err()
                .into_api_error()
                .code,
            ErrorCode::OperationConflict
        );
        assert_eq!(
            tx.query_row("SELECT answer_node_id FROM turn", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            answer
        );
        assert_eq!(
            complete_idle_run(&tx, "missing")
                .unwrap_err()
                .into_api_error()
                .code,
            ErrorCode::TargetUnavailable
        );
        assert_eq!(
            complete_answer_turn(&tx, "missing", answer)
                .unwrap_err()
                .into_api_error()
                .code,
            ErrorCode::TargetUnavailable
        );
    }

    #[test]
    fn executor_preserves_provider_body_without_writing_compaction_facts() {
        for current in [None, Some("owned")] {
            let db = fixture("inflight");
            db.execute_batch(
                "CREATE TABLE automatic_compaction(attempt_id TEXT PRIMARY KEY,token TEXT)",
            )
            .unwrap();
            if let Some(token) = current {
                db.execute(
                    "INSERT INTO automatic_compaction VALUES('attempt',?1)",
                    [token],
                )
                .unwrap();
            }
            let forged = json!({"error":{"kind":"provider","message":"failed"},"automatic_trim_attempt":{"token":"forged","discard":{"reason":"profile_changed"}}});
            assert_eq!(
                fail_attempt(&db, "attempt", &forged, "now").unwrap(),
                AttemptTransition::Applied
            );
            let body: Value = serde_json::from_str(&saved(&db).1).unwrap();
            assert_eq!(body, forged);
            let token: Option<String> = db
                .query_row(
                    "SELECT token FROM automatic_compaction WHERE attempt_id='attempt'",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .unwrap();
            assert_eq!(token.as_deref(), current);
        }
    }
    #[test]
    fn terminal_usage_is_normalized_atomically() {
        let usage = json!({"input_tokens":123,"input_tokens_details":{"cached_tokens":0,"extra":"x".repeat(128*1024)},"output_tokens":4,"output_tokens_details":{"reasoning_tokens":-1},"total_tokens":127,"attribution":"x".repeat(128*1024)});
        let canonical = json!({"input_tokens":123,"input_tokens_details":{"cached_tokens":0},"output_tokens":4,"total_tokens":127});
        for operation in [fail_attempt, incomplete_attempt] {
            let mut db = fixture("inflight");
            let body = json!({"id":"response","usage":usage,"raw_response":{"usage":usage,"output":[{"usage":"user content"}]},"error":{"kind":"fixture"}});
            // Transaction rollback must discard both terminal state and usage.
            {
                let tx = db.transaction().unwrap();
                assert_eq!(
                    operation(&tx, "attempt", &body, "new").unwrap(),
                    AttemptTransition::Applied
                );
            }
            let read = |db: &Connection| {
                db.query_row(
                    "SELECT state,usage_json,error_json FROM model_attempt WHERE id='attempt'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .unwrap()
            };
            assert_eq!(read(&db).0, "inflight");
            assert_eq!(read(&db).1.as_deref(), Some("{}"));
            assert_eq!(
                operation(&db, "attempt", &body, "new").unwrap(),
                AttemptTransition::Applied
            );
            let saved = read(&db);
            assert_eq!(
                serde_json::from_str::<Value>(saved.1.as_deref().unwrap()).unwrap(),
                canonical
            );
            if saved.0 != "completed" {
                let error: Value = serde_json::from_str(&saved.2).unwrap();
                assert_eq!(error["raw_response"]["usage"], canonical);
                assert_eq!(
                    error["raw_response"]["output"],
                    body["raw_response"]["output"]
                );
                assert_eq!(error["error"], body["error"]);
            }
        }
    }
    #[test]
    fn adoption_transition_respects_predecessor_and_generation() {
        for (state, expected) in [
            ("completed", AttemptTransition::Applied),
            ("failed", AttemptTransition::Obsolete),
            ("incomplete", AttemptTransition::Obsolete),
            ("cancelled", AttemptTransition::Obsolete),
        ] {
            let db = fixture(state);
            let before = saved(&db);
            assert_eq!(adopt_attempt(&db, "attempt").unwrap(), expected);
            if expected != AttemptTransition::Applied {
                assert_eq!(saved(&db), before);
            }
        }
        let db = fixture("completed");
        db.execute("UPDATE turn SET generation=generation+1", [])
            .unwrap();
        let before = saved(&db);
        assert_eq!(
            adopt_attempt(&db, "attempt").unwrap(),
            AttemptTransition::Obsolete
        );
        assert_eq!(saved(&db), before);
    }
    #[test]
    fn spawn_failure_settles_stopping_but_never_rewrites_terminal_shell_facts() {
        for (state, changed) in [
            ("starting", 1),
            ("stopping", 1),
            ("exited", 0),
            ("failed", 0),
            ("stopped", 0),
        ] {
            let db = fixture("inflight");
            db.execute_batch("CREATE TABLE shell_execution(id TEXT PRIMARY KEY,state TEXT,end_reason TEXT,output_complete INTEGER,ended_at TEXT);").unwrap();
            db.execute(
                "INSERT INTO shell_execution VALUES('shell',?1,'original',1,'original')",
                [state],
            )
            .unwrap();
            let error = ApiError::new(ErrorCode::IoFailed, "fixture");
            assert_eq!(
                fail_shell_spawn(&db, "shell", "late", &error).unwrap(),
                changed
            );
            let row = db
                .query_row(
                    "SELECT state,end_reason,output_complete,ended_at FROM shell_execution",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    },
                )
                .unwrap();
            if changed == 1 {
                assert_eq!(
                    row,
                    ("failed".into(), "spawn_failed".into(), 0, "late".into())
                );
            } else {
                assert_eq!(row, (state.into(), "original".into(), 1, "original".into()));
            }
        }
    }
    #[test]
    fn tool_transition_missing_unknown_and_duplicate_are_not_storage_failures() {
        for (state, code) in [
            ("completed", ErrorCode::OperationConflict),
            ("unknown", ErrorCode::InvalidState),
        ] {
            let db = fixture("inflight");
            db.execute_batch(
                "CREATE TABLE tool_call(group_id TEXT,call_id TEXT,state TEXT,operation_id TEXT);",
            )
            .unwrap();
            db.execute(
                "INSERT INTO tool_call VALUES('group','call',?1,'original')",
                [state],
            )
            .unwrap();
            assert_eq!(
                start_tool_call(&db, "group", "call", "new")
                    .unwrap_err()
                    .into_api_error()
                    .code,
                code
            );
            assert_eq!(
                complete_tool_call(&db, "group", "call")
                    .unwrap_err()
                    .into_api_error()
                    .code,
                code
            );
            assert_eq!(
                start_tool_call(&db, "group", "missing", "new")
                    .unwrap_err()
                    .into_api_error()
                    .code,
                ErrorCode::TargetUnavailable
            );
            assert_eq!(
                db.query_row("SELECT state,operation_id FROM tool_call", [], |r| Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?
                )))
                .unwrap(),
                (state.into(), "original".into())
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod exit_reason_tests {
    use super::*;
    #[test]
    fn startup_removes_only_automatic_compaction_witnesses() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO app_meta(key,value) VALUES('compact.automatic_active.thread','{}'),('compact.automaticXactive.thread','unrelated');").unwrap();
        let tx = db.transaction().unwrap();
        interrupt_previous_work(&tx, "now", &mut Default::default()).unwrap();
        assert_eq!(
            tx.query_row(
                "SELECT count(*) FROM app_meta WHERE key='compact.automatic_active.thread'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            tx.query_row(
                "SELECT value FROM app_meta WHERE key='compact.automaticXactive.thread'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "unrelated"
        );
    }
    /// #768/#767: startup holds an unassigned accepted receipt as before; the receipt of a
    /// kept Run (its Turn waits in recovery) stays accepted; a running Turn's Run is stopped.
    #[test]
    fn startup_holds_accepted_receipts_except_those_of_a_kept_run() {
        for turn_state in ["recovery_wait", "running"] {
            let mut db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch(r#"INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/','p','m','old');
                INSERT INTO run(id,thread_id,state,created_at) VALUES('kept','t','live','old');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,recovery_reason_json) VALUES('parked','t','kept','recovery_wait','old','{"code":"provider_error"}');
                INSERT INTO node(id,turn_id,kind,created_at,payload_json) VALUES('assigned','parked','user','old','{}'),('unassigned',NULL,'user','old','{}');
                INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,path_admission) VALUES('assigned','assigned','null','t','assigned','kept','parked','accepted','old','admitted'),('unassigned','unassigned','null','t','unassigned',NULL,NULL,'accepted','old','unadmitted');"#).unwrap();
            db.execute("UPDATE turn SET state=?1", [turn_state])
                .unwrap();
            let tx = db.transaction().unwrap();
            interrupt_previous_work(&tx, "now", &mut Default::default()).unwrap();
            let state = |id: &str| {
                tx.query_row(
                    "SELECT state,hold_reason FROM receipt WHERE id=?1",
                    [id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
                )
                .unwrap()
            };
            assert_eq!(
                state("unassigned"),
                ("held".into(), Some("previous_instance_interrupted".into())),
                "{turn_state}"
            );
            if turn_state == "recovery_wait" {
                assert_eq!(state("assigned"), ("accepted".into(), None));
            } else {
                assert_eq!(
                    state("assigned").0,
                    "applied",
                    "the stopped Run's admitted input"
                );
            }
        }
    }
    #[test]
    fn startup_and_both_shutdown_paths_preserve_explicit_stop() {
        for boundary in ["startup", "drained", "fallback"] {
            let mut db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/','p','m','old'); INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('u','/','/','p','m','old'); INSERT INTO run(id,thread_id,state,created_at,stop_reason) VALUES('explicit','t','stopping','old','explicit_stop'); INSERT INTO run(id,thread_id,state,created_at) VALUES('unclassified','u','live','old');").unwrap();
            let tx = db.transaction().unwrap();
            match boundary {
                "startup" => {
                    interrupt_previous_work(&tx, "now", &mut Default::default()).unwrap();
                }
                "drained" => stop_drained_runs(
                    &tx,
                    &[
                        ("explicit".into(), "t".into()),
                        ("unclassified".into(), "u".into()),
                    ],
                    true,
                    &mut Vec::new(),
                )
                .unwrap(),
                _ => finish_drained_shutdown(&tx).unwrap(),
            }
            assert_eq!(
                tx.query_row("SELECT stop_reason FROM run WHERE id='explicit'", [], |r| r
                    .get::<_, String>(0))
                    .unwrap(),
                "explicit_stop",
                "{boundary}"
            );
            assert_eq!(
                tx.query_row(
                    "SELECT stop_reason FROM run WHERE id='unclassified'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
                if boundary == "startup" {
                    "previous_instance_interrupted"
                } else {
                    "app_shutdown"
                },
                "{boundary}"
            );
            tx.commit().unwrap();
        }
    }
}

// Audit-only received responses are retained through their live Turn, outside
// thread_path/model replay. Share the same atomic insert/root revision boundary
// for explicit recovery and automatic partial-response retries.
pub(crate) fn save_received_failure(
    db: &rusqlite::Connection,
    turn: &str,
    body: &Value,
) -> Result<(), crate::storage::StorageError> {
    let body = body.to_string();
    db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'incomplete_response',?3,?4,?5)",params![uuid::Uuid::new_v4().to_string(),turn,now(),body,body.len() as i64])?;
    if db.execute(
        "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
        [],
    )? != 1
    {
        return Err(crate::storage::StorageError::Schema(
            "root revision metadata missing".into(),
        ));
    }
    Ok(())
}
