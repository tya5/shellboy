//! Bounded projection of a History notification: through its canonical event link, or for the
//! agent session start from the node's own closed payload (notification-producer-predicates.md).
use crate::protocol::{
    MAX_NOTIFICATION_SNAPSHOT_BYTES, MAX_OPAQUE_TOKEN_BYTES, MAX_TURN_STARTED_SNAPSHOT_BYTES,
    NotificationDescriptor,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

pub(super) fn descriptor(
    db: &Connection,
    node: &str,
) -> rusqlite::Result<Option<NotificationDescriptor>> {
    let source: Option<(bool, Option<String>)> = db
        .query_row(
            "SELECT n.notification_event_id IS NOT NULL,
                CASE WHEN n.notification_event_id IS NULL
                     THEN CASE WHEN n.import_origin_json IS NULL AND n.payload_bytes BETWEEN 1 AND ?2
                               THEN n.payload_json END
                     WHEN octet_length(e.semantic_json)<=?2 THEN e.semantic_json
                     WHEN e.kind='context_changed' AND octet_length(e.semantic_json)<=?3
                     THEN CASE WHEN json_valid(e.semantic_json)
                               THEN CASE WHEN json_extract(e.semantic_json,'$.kind')='turn_started'
                                         THEN e.semantic_json END END END
         FROM node n JOIN turn t ON t.id=n.turn_id
         LEFT JOIN event e ON e.id=n.notification_event_id AND e.target_thread_id=t.thread_id
         WHERE n.id=?1 AND n.kind='event'",
            rusqlite::params![
                node,
                MAX_NOTIFICATION_SNAPSHOT_BYTES as i64,
                MAX_TURN_STARTED_SNAPSHOT_BYTES as i64
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match source {
        Some((true, Some(snapshot))) => decode(&snapshot),
        Some((false, Some(payload))) => decode_session_start(&payload),
        _ => None,
    })
}

/// A descriptor this module projected, read back from the encoded response.
pub(super) fn is_projected(raw: &str) -> bool {
    decode(raw).or_else(|| decode_session_start(raw)).is_some()
}

/// The one kind whose payload is itself the closed fact. The saved `cause` must be a known one
/// but is not published; the typed decode refuses any other field or value.
fn decode_session_start(raw: &str) -> Option<NotificationDescriptor> {
    let mut value = crate::unique_json::parse(raw.as_bytes()).ok()?;
    let fields = value.as_object_mut()?;
    if fields.get("kind")?.as_str()? != "agent_session_started_fresh"
        || fields.values().any(Value::is_null)
    {
        return None;
    }
    if let Some(cause) = fields.remove("cause")
        && !matches!(
            cause.as_str()?,
            "not_found" | "identity_changed" | "no_saved"
        )
    {
        return None;
    }
    serde_json::from_value(value).ok()
}

pub(crate) fn decode(raw: &str) -> Option<NotificationDescriptor> {
    if raw.len() > MAX_TURN_STARTED_SNAPSHOT_BYTES {
        return None;
    }
    let value = crate::unique_json::parse(raw.as_bytes()).ok()?;
    let fields = value.as_object()?;
    let kind = fields.get("kind")?.as_str()?;
    let projected_turn_start = kind == "turn_started" && fields.contains_key("input_operation_id");
    if raw.len() > MAX_NOTIFICATION_SNAPSHOT_BYTES && !projected_turn_start {
        return None;
    }
    let allowed: &[&str] = match kind {
        "turn_started" => &["kind", "input_operation_id"],
        "recovery_resumed" => &["kind"],
        "reply_recovery_wait" => &["kind", "thread_id"],
        "instructions_observed" => &["kind", "observation"],
        "thread_settings_changed" => &["kind", "changed_fields", "agent_background_ended"],
        "shell_ended" => &["kind", "execution_id", "state", "exit_code"],
        _ => return None,
    };
    if fields.keys().any(|key| !allowed.contains(&key.as_str()))
        || fields.values().any(Value::is_null)
    {
        return None;
    }
    match kind {
        "turn_started" if projected_turn_start => {
            let id = fields.get("input_operation_id")?.as_str()?;
            if id.is_empty() || id.len() > MAX_OPAQUE_TOKEN_BYTES {
                return None;
            }
        }
        "reply_recovery_wait" => {
            let id = fields.get("thread_id")?.as_str()?;
            if id.trim().is_empty() || id.len() > MAX_OPAQUE_TOKEN_BYTES {
                return None;
            }
        }
        "instructions_observed" => {
            if !matches!(
                fields.get("observation")?.as_str()?,
                "first_seen" | "updated" | "removed"
            ) {
                return None;
            }
        }
        "thread_settings_changed" => {
            if fields
                .get("agent_background_ended")
                .is_some_and(|value| value != &Value::Bool(true))
            {
                return None;
            }
            let entries = fields.get("changed_fields")?.as_array()?;
            if entries.is_empty() || entries.len() > 4 {
                return None;
            }
            let mut seen = std::collections::HashSet::with_capacity(4);
            for entry in entries {
                let field = entry.as_str()?;
                if !matches!(field, "cwd" | "connection" | "model" | "effort")
                    || !seen.insert(field)
                {
                    return None;
                }
            }
        }
        "shell_ended" => {
            let id = fields.get("execution_id")?.as_str()?;
            if id.trim().is_empty() || id.len() > 256 {
                return None;
            }
            if !matches!(
                fields.get("state")?.as_str()?,
                "exited" | "failed" | "stopped"
            ) {
                return None;
            }
            if let Some(code) = fields.get("exit_code") {
                i32::try_from(code.as_i64()?).ok()?;
            }
        }
        _ => {}
    }
    serde_json::from_value(value).ok()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_snapshot_byte_limit_is_exact_before_parse() {
        let base = r#"{"kind":"turn_started"}"#;
        for bytes in [2047, 2048, 2049] {
            let raw = format!("{base}{}", " ".repeat(bytes - base.len()));
            assert_eq!(decode(&raw).is_some(), bytes <= 2048);
        }
        for count in [127, 128, 129] {
            let raw=serde_json::json!({"kind":"shell_ended","execution_id":"\u{e9}".repeat(count),"state":"exited"}).to_string();
            assert_eq!(decode(&raw).is_some(), count <= 128);
        }
    }
    #[test]
    fn recovery_wait_descriptor_requires_only_a_bounded_thread_id() {
        for raw in [
            r#"{"kind":"reply_recovery_wait"}"#,
            r#"{"kind":"reply_recovery_wait","thread_id":null}"#,
            r#"{"kind":"reply_recovery_wait","thread_id":42}"#,
            r#"{"kind":"reply_recovery_wait","thread_id":""}"#,
            r#"{"kind":"reply_recovery_wait","thread_id":" "}"#,
            r#"{"kind":"reply_recovery_wait","thread_id":"asked","run_id":"run"}"#,
        ] {
            assert!(decode(raw).is_none());
        }
        for len in [MAX_OPAQUE_TOKEN_BYTES, MAX_OPAQUE_TOKEN_BYTES + 1] {
            let thread_id = "a".repeat(len);
            let raw =
                serde_json::json!({"kind":"reply_recovery_wait","thread_id":thread_id}).to_string();
            assert_eq!(
                decode(&raw),
                (len == MAX_OPAQUE_TOKEN_BYTES)
                    .then_some(NotificationDescriptor::ReplyRecoveryWait { thread_id })
            );
        }
    }
    #[test]
    fn dto_deserialization_is_not_the_strict_admission_boundary() {
        for raw in [
            r#"{"kind":"shell_ended","execution_id":"e","state":"exited","exit_code":null}"#,
            r#"{"kind":"shell_ended","execution_id":" ","state":"exited"}"#,
            r#"{"kind":"thread_settings_changed","changed_fields":["cwd","cwd"]}"#,
        ] {
            assert!(serde_json::from_str::<crate::protocol::NotificationDescriptor>(raw).is_ok());
            assert!(decode(raw).is_none());
        }
    }
    #[test]
    fn actual_schema_upgrade_converges_and_marker_fk_preserves_event() {
        let schema = include_str!("../../tests/fixtures/storage-current-schema42.sql");
        let predecessor = schema
            .split("ALTER TABLE event ADD COLUMN semantic_json TEXT;")
            .next()
            .unwrap();
        let fresh = Connection::open_in_memory().unwrap();
        fresh.execute_batch(schema).unwrap();
        let upgraded = Connection::open_in_memory().unwrap();
        upgraded.execute_batch(predecessor).unwrap();
        upgraded
            .execute_batch(include_str!(
                "../../migrations/0042_notification_semantic_descriptor.sql"
            ))
            .unwrap();
        let objects = |db: &Connection| {
            db.prepare("SELECT type,name,sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type,name").unwrap().query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        assert_eq!(objects(&fresh), objects(&upgraded));
        // The reader knows the current schema only.
        let current = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&current).unwrap();
        current.execute_batch("PRAGMA foreign_keys=ON; INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('creator','/synthetic','/synthetic','p','m','now'); INSERT INTO run(id,thread_id,state,created_at) VALUES('r','creator','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('t','creator','r','completed','now'); INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,semantic_json,created_at) VALUES('e','context_changed','{}','creator','{}','{\"kind\":\"turn_started\"}','now'); INSERT INTO node(id,turn_id,kind,created_at,payload_json,notification_event_id) VALUES('n','t','event','now','{}','e'); INSERT INTO delivery(event_id,recipient_id,state) VALUES('e','r','pending');").unwrap();
        let original = descriptor(&current, "n").unwrap().unwrap();
        current.execute("DELETE FROM delivery", []).unwrap();
        assert_eq!(descriptor(&current, "n").unwrap(), Some(original));
        assert!(
            current
                .execute("DELETE FROM event WHERE id='e'", [])
                .is_err()
        );
        assert_eq!(
            current
                .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            0
        );
    }
    #[test]
    fn duplicate_keys_fail_before_value_normalization_at_every_depth() {
        for raw in [
            r#"{"kind":"future","kind":"turn_started"}"#,
            r#"{"kind":"future","k\u0069nd":"turn_started"}"#,
            r#"{"kind":"shell_ended","execution_id":"secret","execution_id":"public","state":"exited"}"#,
        ] {
            assert!(decode(raw).is_none());
        }
        for raw in [
            r#"{"nested":{"key":1,"key":2}}"#,
            r#"[{"nested":{"key":1,"key":2}}]"#,
        ] {
            assert!(crate::unique_json::parse(raw.as_bytes()).is_err());
        }
        assert!(decode(r#"{"kind":"turn_started"} {}"#).is_none());
        assert!(decode(r#"{"kind":"turn_started"}"#).is_some());
    }
    #[test]
    fn strict_snapshot_rejects_unknown_null_and_secret_fields() {
        for raw in [
            r#"{"kind":"turn_started","secret":"sentinel"}"#,
            r#"{"kind":"future"}"#,
            // Admitted from the node's own payload only, never from a linked snapshot.
            r#"{"kind":"agent_session_started_fresh"}"#,
            r#"{"kind":"instructions_observed","observation":null}"#,
            r#"{"kind":"thread_settings_changed","changed_fields":["cwd","cwd"]}"#,
        ] {
            assert!(decode(raw).is_none());
        }
        assert!(decode(r#"{"kind":"turn_started"}"#).is_some());
    }
    #[test]
    fn historical_snapshot_survives_delivery_absence_and_rejects_foreign_creator() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE node(id TEXT,kind TEXT,turn_id TEXT,notification_event_id TEXT,payload_json TEXT,payload_bytes INTEGER,import_origin_json TEXT); CREATE TABLE turn(id TEXT,thread_id TEXT); CREATE TABLE event(id TEXT,target_thread_id TEXT,semantic_json TEXT,kind TEXT); INSERT INTO turn VALUES('t','creator'); INSERT INTO event VALUES('e','creator','{\"kind\":\"turn_started\"}','context_changed'); INSERT INTO node(id,kind,turn_id,notification_event_id) VALUES('n','event','t','e');").unwrap();
        assert!(descriptor(&db, "n").unwrap().is_some());
        db.execute("UPDATE turn SET thread_id='foreign'", [])
            .unwrap();
        assert!(descriptor(&db, "n").unwrap().is_none());
        db.execute("UPDATE node SET notification_event_id=NULL", [])
            .unwrap();
        assert!(descriptor(&db, "n").unwrap().is_none());
    }
}
