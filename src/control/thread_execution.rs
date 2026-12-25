use rusqlite::{Connection, OptionalExtension};
use shellboy_protocol::event_reply::ThreadExecution;

/// Limits the encoded image. An over-budget image is unavailable, not an idle or
/// incomplete replacement.
const MAX_IMAGE_BYTES: usize = 8 * 1024 + MAX_REPORTED_SELECTION_BYTES;

/// The encoded `last_reported_selection` member at its largest: three strings of
/// at most 256 bytes without control characters (`AgentOption::fits`), each byte
/// at most twice its size when escaped, plus the member and field names.
const MAX_REPORTED_SELECTION_BYTES: usize = 3 * 2 * 256 + 128;

/// The saved reason is read whole up to this size before the image cut below. The
/// largest saved reason is an agent's refused selection: 128 accepted options of two
/// 256-byte strings, each byte at most twice its size when escaped, plus the message.
const MAX_SAVED_REASON_BYTES: usize = 160 * 1024;

/// The image says that the Thread is recovering and why in the Core's own words; it does
/// not carry the agent's option list. The cut is the one attempt-end events use.
fn image_reason(saved: String) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&saved) else {
        return saved;
    };
    let Some(reason) = value.pointer_mut("/details/agent_failure_reason") else {
        return saved;
    };
    let Ok(typed) =
        serde_json::from_value::<shellboy_protocol::agent::AgentFailureReason>(reason.clone())
    else {
        return saved;
    };
    *reason = serde_json::to_value(typed.event_form()).expect("serializable failure reason");
    value.to_string()
}

/// One row: the open Run and Turn, the saved recovery reason, and the newest ended
/// conversation attempt's report. That attempt is one reverse seek: a running
/// attempt has not reported yet, so the seek passes over it.
fn image_sql() -> String {
    format!(
        "SELECT r.id,u.id,u.state='recovery_wait',
                CASE WHEN u.state='recovery_wait' THEN octet_length(u.recovery_reason_json) END,
                CASE WHEN u.state='recovery_wait' AND octet_length(u.recovery_reason_json)<=?2
                     THEN u.recovery_reason_json END,
                (SELECT {reported} FROM model_attempt a INDEXED BY attempts_by_thread_kind
                  WHERE a.thread_id=t.id AND a.kind='conversation'
                    AND a.state NOT IN ('preparing','inflight')
                  ORDER BY a.started_at DESC,a.rowid DESC LIMIT 1)
         FROM thread t
         LEFT JOIN run r INDEXED BY one_live_run
           ON r.thread_id=t.id AND r.state IN ('live','stopping')
         LEFT JOIN turn u INDEXED BY one_open_turn
           ON u.thread_id=t.id AND u.run_id=r.id
           AND u.state IN ('preparing','running','waiting','recovery_wait')
         WHERE t.id=?1 AND t.deleted_at IS NULL",
        reported = crate::model::request_path::REPORTED_SELECTION_OF_A
    )
}

pub(super) fn project(db: &Connection, thread: &str) -> rusqlite::Result<Option<ThreadExecution>> {
    let row = db
        .query_row(
            &image_sql(),
            (thread, MAX_SAVED_REASON_BYTES as i64),
            |row| {
                Ok((
                    ThreadExecution {
                        thread_id: thread.into(),
                        run_id: row.get(0)?,
                        turn_id: row.get(1)?,
                        recovering: row.get::<_, Option<bool>>(2)?.unwrap_or(false),
                        recovery_reason: super::usage_limit_retry::public_reason(row.get(4)?)
                            .map(image_reason),
                        last_reported_selection: row
                            .get::<_, Option<String>>(5)?
                            .map(|saved| {
                                serde_json::from_str(&saved).map_err(|error| {
                                    rusqlite::Error::FromSqlConversionFailure(
                                        5,
                                        rusqlite::types::Type::Text,
                                        Box::new(error),
                                    )
                                })
                            })
                            .transpose()?,
                    },
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(|(image, bytes)| {
        if bytes.is_some_and(|n| n > MAX_SAVED_REASON_BYTES as i64) {
            return None;
        }
        (serde_json::to_vec(&image).ok()?.len() <= MAX_IMAGE_BYTES).then_some(image)
    }))
}

/// Identity changes saved by the transaction, separate from observer wake routing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Effects(Vec<String>);

impl Effects {
    pub(crate) fn record(&mut self, thread: String) {
        self.0.push(thread);
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

impl From<String> for Effects {
    fn from(thread: String) -> Self {
        Self(vec![thread])
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::{image_reason, image_sql, project};

    /// #763: the newest ended conversation attempt decides, with no fallback to an
    /// older report; a running attempt or a summary attempt does not count.
    #[test]
    fn the_last_reported_selection_is_the_newest_ended_attempts_report() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/','p','m','0');
             INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','stopped','0');
             INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','stopped','0');",
        )
        .unwrap();
        let attempt = |id: &str, kind: &str, state: &str, at: &str, model: Option<&str>| {
            let manifest = model.map_or(
                serde_json::json!({}),
                |model| serde_json::json!({"reported_selection": {"model": model}}),
            );
            db.execute(
                "INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES(?1,'t',?2,'u',0,0,'p','m',0,?3,?4,?5)",
                rusqlite::params![kind, id, state, manifest.to_string(), at],
            )
            .unwrap();
        };
        let last = || {
            project(&db, "t")
                .unwrap()
                .unwrap()
                .last_reported_selection
                .and_then(|selection| selection.model)
        };
        assert_eq!(last(), None);
        attempt("x", "conversation", "completed", "1", Some("X"));
        attempt("y", "conversation", "failed", "2", Some("Y"));
        assert_eq!(last().as_deref(), Some("Y"));
        attempt("running", "conversation", "inflight", "3", None);
        attempt("summary", "summary", "completed", "4", None);
        assert_eq!(last().as_deref(), Some("Y"));
        db.execute(
            "UPDATE model_attempt SET state='cancelled' WHERE id='running'",
            [],
        )
        .unwrap();
        assert_eq!(last(), None);
        // The seek is one index probe, never a sort of the Thread's attempts.
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {}", image_sql()))
            .unwrap()
            .query_map(("t", 0), |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert!(
            plan.iter().all(|step| !step.contains("TEMP B-TREE")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_reason_saved_before_the_object_form_stays_readable_in_the_image() {
        // A Turn saved by an earlier Core holds the plain string; it is not an
        // `AgentFailureReason` any more, so the image carries it as saved.
        let saved = r#"{"code":"invalid_state","details":{"agent_failure_reason":"selection_refused"},"message":"The agent did not accept the selected model or effort."}"#;
        assert_eq!(image_reason(saved.into()), saved);
        // The current form loses only its option list.
        let current = r#"{"details":{"agent_failure_reason":{"selection_refused":{"field":"model","accepted":[{"value":"a"}]}}},"message":"m"}"#;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&image_reason(current.into())).unwrap(),
            serde_json::json!({"details":{"agent_failure_reason":{"selection_refused":{"field":"model"}}},"message":"m"})
        );
    }
}
