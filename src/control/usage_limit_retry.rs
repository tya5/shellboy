//! Project the owner's next reset from parked Turns; admission stays in run.retry.
use chrono::{DateTime, Datelike, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

const HUMAN_GENERATION: &str = "human_retry_generation";
const CONSUMED: &str = "consumed_usage_limit_reset";

pub(super) fn reset(reason: &Value) -> Option<DateTime<Utc>> {
    let limit = &reason["details"]["usage_limit"];
    if limit["kind"].as_str()? != "usage_limit_reached" {
        return None;
    }
    let at = DateTime::from_timestamp(limit["resets_at"].as_i64()?, 0)?;
    (at.year() <= 9999 && at.timestamp() > 0).then_some(at)
}

const RESUMES_HINT: &str =
    "An eligible wait retries once at the reported reset. To change the selection, use /model.";
const MANUAL_HINT: &str = "Wait until the reported reset or select another connection/model with /model. No automatic switch or resume.";

/// What the saved reason tells a person about a resume, or `None` when it holds no usage-limit
/// fact. The one place that decides it, for an HTTP failure and an agent handler's alike (#737):
/// it promises a resume exactly when the scheduler (`parked`) will pick the Turn up from this
/// reason, `eligible_reset`, and the setting that `drive` honours is on. Whoever writes a reason
/// that leaves a Turn in `recovery_wait` calls it on that reason; a Turn that settles failed
/// never parks and passes `auto_retry: false`.
pub(super) fn hint(reason: &Value, auto_retry: bool) -> Option<&'static str> {
    reason["details"]["usage_limit"].is_object().then(|| {
        if auto_retry && eligible_reset(reason).is_some() {
            RESUMES_HINT
        } else {
            MANUAL_HINT
        }
    })
}

/// Sets the hint on the error that is about to be saved as the reason of `turn`.
pub(super) fn set_hint(
    db: &Connection,
    turn: &str,
    auto_retry: bool,
    error: &mut crate::protocol::ApiError,
) -> rusqlite::Result<()> {
    let reason = super::state::recovery_reason(error, retained_reset(db, turn)?);
    if let Some(hint) = hint(&reason, auto_retry) {
        error.hint = Some(hint.into());
    }
    Ok(())
}

pub(super) fn consumed(reason: &Value) -> Option<i64> {
    reason[CONSUMED].as_i64()
}

pub(super) fn admitted_metadata(
    reset: Option<i64>,
    human_generation: Option<i64>,
) -> Option<String> {
    let mut metadata = serde_json::Map::new();
    if let Some(at) = reset {
        metadata.insert(CONSUMED.into(), at.into());
    }
    if let Some(generation) = human_generation {
        metadata.insert(HUMAN_GENERATION.into(), generation.into());
    }
    (!metadata.is_empty()).then(|| Value::Object(metadata).to_string())
}

pub(super) fn is_human_retry(raw: Option<&str>, generation: i64) -> bool {
    raw.and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .is_some_and(|value| value[HUMAN_GENERATION].as_i64() == Some(generation))
}

pub(super) fn end_human_retry(
    db: &Connection,
    turn: &str,
    generation: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE turn SET recovery_reason_json=NULLIF(json_remove(recovery_reason_json,?3),'{}') WHERE id=?1 AND generation=?2",
        rusqlite::params![turn, generation, format!("$.{HUMAN_GENERATION}")],
    )?;
    Ok(())
}

pub(crate) fn is_retry_metadata_only(value: &Value) -> bool {
    value.as_object().is_some_and(|object| {
        !object.is_empty()
            && object
                .keys()
                .all(|key| matches!(key.as_str(), CONSUMED | HUMAN_GENERATION))
    })
}

pub(super) fn mark_consumed(reason: &mut Value, at: i64) {
    reason[CONSUMED] = consumed(reason).map_or(at, |old| old.max(at)).into();
}

pub(super) fn eligible_reset(reason: &Value) -> Option<DateTime<Utc>> {
    let at = reset(reason)?;
    if let Some(previous) = consumed(reason) {
        let failed =
            DateTime::parse_from_rfc3339(reason["details"]["last_failure_at"].as_str()?).ok()?;
        if at.timestamp() <= previous || at <= failed {
            return None;
        }
    }
    Some(at)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub thread: String,
    pub run: String,
    pub turn: String,
    pub generation: i64,
    pub at: DateTime<Utc>,
}

/// The kept waits (`state::kept_runs`) whose saved usage-limit reset is still eligible.
fn parked(db: &Connection, mut visit: impl FnMut(Candidate)) -> rusqlite::Result<()> {
    let mut rows = db.prepare(
        "SELECT u.thread_id,u.run_id,u.id,u.generation,u.recovery_reason_json
         FROM turn u INDEXED BY one_open_turn CROSS JOIN run r ON r.id=u.run_id
         WHERE u.state IN ('preparing','running','waiting','recovery_wait')
           AND u.state='recovery_wait' AND r.state='live' AND u.interrupt_requested_at IS NULL
           AND u.recovery_reason_json IS NOT NULL",
    )?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let reason: String = row.get(4)?;
        if let Some(at) = serde_json::from_str(&reason)
            .ok()
            .as_ref()
            .and_then(eligible_reset)
        {
            visit(Candidate {
                thread: row.get(0)?,
                run: row.get(1)?,
                turn: row.get(2)?,
                generation: row.get(3)?,
                at,
            });
        }
    }
    Ok(())
}

pub(super) fn next(db: &Connection) -> rusqlite::Result<Option<Candidate>> {
    let mut next: Option<Candidate> = None;
    parked(db, |candidate| {
        if next
            .as_ref()
            .is_none_or(|old| (&candidate.at, &candidate.run) < (&old.at, &old.run))
        {
            next = Some(candidate);
        }
    })?;
    Ok(next)
}

pub(super) fn retained_reset(db: &Connection, turn: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT json_extract(recovery_reason_json,'$.consumed_usage_limit_reset') FROM turn WHERE id=?1",
        [turn], |r| r.get(0),
    ).optional().map(Option::flatten)
}

pub(super) fn public_reason(reason: Option<String>) -> Option<String> {
    reason.filter(|text| {
        !serde_json::from_str::<Value>(text).is_ok_and(|value| is_retry_metadata_only(&value))
    })
}

pub(super) enum Step {
    Waiting(Option<DateTime<Utc>>),
    Admitted(String, [super::wait::wakes::Key; 3]),
}

fn step(
    tx: &rusqlite::Transaction<'_>,
    now: DateTime<Utc>,
    effects: &mut super::db::MutationResult,
) -> Result<Step, crate::storage::StorageError> {
    // Select and recheck the saved reason, generation and Run/Turn states at
    // the admission cut. A deadline is a wake-up hint, not retry authority.
    let Some(candidate) = next(tx)? else {
        return Ok(Step::Waiting(None));
    };
    if candidate.at > now {
        return Ok(Step::Waiting(Some(candidate.at)));
    }
    super::db::resume_run_tx(
        tx,
        (
            &candidate.thread,
            &candidate.run,
            &candidate.turn,
            candidate.generation,
        ),
        serde_json::json!({"kind":"owner"}),
        &now.to_rfc3339(),
        effects,
    )?;
    Ok(Step::Admitted(
        candidate.thread.clone(),
        super::wait::wakes::Key::recovery(candidate.thread, candidate.run, candidate.turn),
    ))
}

pub(super) async fn drive(
    owner: &std::sync::Arc<super::Control>,
    now: impl FnOnce() -> DateTime<Utc> + Send + 'static,
) -> Result<Step, crate::storage::StorageError> {
    if !owner.store.config.recovery.auto_retry_usage_limit {
        return Ok(Step::Waiting(None));
    }
    let stop = owner.stop.clone();
    let wakes = owner.waits.keyed.clone();
    let clock = owner.change_clock.clone();
    let (result, effects) = owner
        .store
        .database
        .call(move |db| {
            if stop.is_cancelled() {
                return Ok((Step::Waiting(None), None));
            }
            let tx = db.transaction()?;
            let mut effects = super::db::MutationResult::default();
            let result = step(&tx, now(), &mut effects)?;
            tx.commit()?;
            if let Step::Admitted(thread, keys) = &result {
                clock.record_lifecycle_commit(
                    db,
                    effects.changed_threads.iter().map(String::as_str),
                    std::iter::once(thread.as_str()).chain(effects.execution_threads.iter()),
                    Some(&effects.named_requests),
                );
                wakes.publish(
                    keys.iter()
                        .cloned()
                        .chain(std::mem::take(&mut effects.wait_keys))
                        .chain([super::wait::wakes::Key::CallerInput(thread.clone())]),
                );
            }
            Ok((result, Some(effects)))
        })
        .await?;
    if matches!(result, Step::Admitted(..)) {
        owner.apply_effects(effects).await;
    }
    Ok(result)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `drive` honouring the setting itself is proven by the owner test
    /// `owner_usage_limit_evaluation_respects_opt_out_after_reset`.
    #[test]
    fn a_saved_reset_promises_a_resume_only_with_the_setting_on() {
        let fact = crate::model::usage_limit::reported(
            2_000_000_000,
            DateTime::from_timestamp(1_999_996_400, 0).unwrap(),
        )
        .unwrap();
        let reason = json!({"details":{"usage_limit":crate::model::usage_limit::details(&fact)}});
        assert_eq!(hint(&reason, true), Some(RESUMES_HINT));
        assert_eq!(hint(&reason, false), Some(MANUAL_HINT));
        assert_eq!(hint(&json!({"details":{}}), true), None);
    }
}
