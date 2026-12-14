//! One-time conversion from successful send evidence to immutable source slots.
use super::*;
use rusqlite::{Transaction, params};
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn backfill(tx: &Transaction<'_>) -> Result<(), StorageError> {
    let hashes: HashMap<String, String> = tx
        .prepare(
            "SELECT s.attachment_id,s.content_hash FROM attachment_send s
             JOIN model_attempt m ON m.id=s.attempt_id
             WHERE s.state='sent' AND s.content_hash IS NOT NULL
               AND m.state='completed'
               AND json_extract(m.input_manifest_json,'$.adoption.outcome')='adopted'
             ORDER BY m.started_at DESC,m.rowid DESC,s.ordinal DESC",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute_batch(
        "UPDATE attachment_selection AS selection SET reason='context_replacement_reported'
         FROM attachment_send AS send JOIN model_attempt AS attempt ON attempt.id=send.attempt_id
         WHERE selection.thread_id=attempt.thread_id AND selection.attachment_id=send.attachment_id
           AND selection.state='excluded' AND selection.reason='context_replacement' AND send.state='excluded'
           AND json_extract(attempt.input_manifest_json,'$.adoption.outcome')='adopted'
           AND NOT EXISTS(SELECT 1 FROM attachment_ref a JOIN thread_path p ON p.node_id=a.source_node_id
                          WHERE a.id=selection.attachment_id AND p.thread_id=selection.thread_id)",
    )?;
    let mut sources = tx.prepare(
        "SELECT DISTINCT n.id,n.payload_json FROM attachment_ref a JOIN node n ON n.id=a.source_node_id
         WHERE n.payload_json IS NOT NULL AND n.deleted_reason IS NULL",
    )?;
    let mut rows = sources.query([])?;
    let mut update = tx.prepare(
        "UPDATE node SET payload_json=?2,payload_bytes=?3,body_hash=?4,payload_revision=payload_revision+1 WHERE id=?1",
    )?;
    while let Some(row) = rows.next()? {
        let node: String = row.get(0)?;
        let raw: String = row.get(1)?;
        let mut payload: Value =
            serde_json::from_str(&raw).map_err(|error| StorageError::Schema(error.to_string()))?;
        let mut changed = false;
        for part in payload["content"].as_array_mut().into_iter().flatten() {
            if part["type"] == "attachment_ref"
                && part.get("content_hash").is_none()
                && let Some(hash) = part["attachment_id"].as_str().and_then(|id| hashes.get(id))
            {
                part["content_hash"] = Value::String(hash.clone());
                changed = true;
            }
        }
        if changed {
            let payload = payload.to_string();
            update.execute(params![
                node,
                payload,
                payload.len() as i64,
                crate::digest::sha256_hex(payload.as_bytes())
            ])?;
        }
    }
    Ok(())
}
