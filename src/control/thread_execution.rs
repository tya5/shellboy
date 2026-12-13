use rusqlite::{Connection, OptionalExtension};
use shellboy_protocol::event_reply::ThreadExecution;

/// Limits both the materialized saved diagnostic and the encoded image. An
/// over-budget image is unavailable, not an idle or incomplete replacement.
const MAX_IMAGE_BYTES: usize = 8 * 1024;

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
            (thread, MAX_IMAGE_BYTES as i64),
            |row| {
                Ok((
                    ThreadExecution {
                        thread_id: thread.into(),
                        run_id: row.get(0)?,
                        turn_id: row.get(1)?,
                        recovering: row.get::<_, Option<bool>>(2)?.unwrap_or(false),
                        recovery_reason: super::usage_limit_retry::public_reason(row.get(4)?),
                    },
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(|(image, bytes)| {
        if bytes.is_some_and(|n| n > MAX_IMAGE_BYTES as i64) {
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
