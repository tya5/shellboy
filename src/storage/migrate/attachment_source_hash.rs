//! One-time conversion from successful send evidence to immutable source slots.
use super::*;
use rusqlite::{Transaction, params};
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn backfill(tx: &Transaction<'_>) -> Result<(), StorageError> {
    let mut query = tx.prepare(
        "SELECT s.attachment_id,s.content_hash FROM attachment_send s
         JOIN model_attempt m ON m.id=s.attempt_id
         WHERE s.state='sent' AND s.content_hash IS NOT NULL
           AND m.state='completed'
           AND json_extract(m.input_manifest_json,'$.adoption.outcome')='adopted'
         ORDER BY m.started_at,m.rowid,s.ordinal",
    )?;
    let mut hashes = HashMap::<String, String>::new();
    for row in query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (id, hash) = row?;
        hashes.entry(id).or_insert(hash);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn attachment_source_hash_uses_first_adopted_send_and_keeps_unobserved_slots() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE node(id,payload_json,payload_bytes,body_hash,payload_revision,deleted_reason);
             CREATE TABLE attachment_ref(id,source_node_id);
             CREATE TABLE attachment_send(attachment_id,attempt_id,state,content_hash,ordinal);
             CREATE TABLE model_attempt(id,thread_id,state,started_at,input_manifest_json);
             CREATE TABLE attachment_selection(thread_id,attachment_id,state,reason);
             CREATE TABLE thread_path(thread_id,node_id);
             INSERT INTO attachment_ref VALUES ('a','source'),('b','source');
             INSERT INTO model_attempt VALUES
               ('unadopted','thread','completed','0','{}'),
               ('first','thread','completed','1','{"adoption":{"outcome":"adopted"}}'),
               ('second','thread','completed','2','{"adoption":{"outcome":"adopted"}}');
             INSERT INTO attachment_send VALUES
               ('a','unadopted','sent','wrong',0),('a','first','sent','original',0),('a','second','sent','later',0);"#,
        ).unwrap();
        let raw = json!({"content":[{"type":"attachment_ref","attachment_id":"a"},{"type":"attachment_ref","attachment_id":"b"}]}).to_string();
        db.execute("INSERT INTO node VALUES('source',?1,0,NULL,0,NULL)", [&raw]).unwrap();
        let tx = db.transaction().unwrap();
        backfill(&tx).unwrap();
        let (body, count, hash, revision): (String, usize, String, i64) = tx.query_row(
            "SELECT payload_json,payload_bytes,body_hash,payload_revision FROM node",
            [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).unwrap();
        let body_json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body_json["content"][0]["content_hash"], "original");
        assert!(body_json["content"][1].get("content_hash").is_none());
        assert_eq!((count, hash, revision), (body.len(), crate::digest::sha256_hex(body.as_bytes()), 1));
    }
}
