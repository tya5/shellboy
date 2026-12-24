use rusqlite::{Connection, OptionalExtension};
use shellboy_protocol::event_reply::ThreadExecution;

/// Limits the encoded image. An over-budget image is unavailable, not an idle or
/// incomplete replacement.
const MAX_IMAGE_BYTES: usize = 8 * 1024;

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

pub(super) fn project(db: &Connection, thread: &str) -> rusqlite::Result<Option<ThreadExecution>> {
    let row = db
        .query_row(
            "SELECT r.id,u.id,u.state='recovery_wait',
                CASE WHEN u.state='recovery_wait' THEN octet_length(u.recovery_reason_json) END,
                CASE WHEN u.state='recovery_wait' AND octet_length(u.recovery_reason_json)<=?2
                     THEN u.recovery_reason_json END
         FROM thread t
         LEFT JOIN run r INDEXED BY one_live_run
           ON r.thread_id=t.id AND r.state IN ('live','stopping')
         LEFT JOIN turn u INDEXED BY one_open_turn
           ON u.thread_id=t.id AND u.run_id=r.id
           AND u.state IN ('preparing','running','waiting','recovery_wait')
         WHERE t.id=?1 AND t.deleted_at IS NULL",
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
    use super::image_reason;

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
