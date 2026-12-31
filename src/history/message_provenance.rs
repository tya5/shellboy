//! Fail-closed saved-fact validation; emission additionally requires response budgeting.
use crate::protocol::MessageAccepted;
use serde::Deserialize;
use serde_json::Value;
use shellboy_protocol::history_reply::{MessageProvenance, MessageReplyAction};

// Match the existing saved outcome ceiling, before allocating/parsing receipt JSON.
pub(super) const MAX_RECEIPT_BYTES: usize = 8 * 1024 * 1024;

pub(super) const REVERSE_LOOKUP: &str = "SELECT id,message_node_id FROM receipt INDEXED BY receipt_reply_node_lookup WHERE target_thread_id=?1 AND (CASE WHEN json_valid(result_json) THEN CASE WHEN json_type(result_json,'$.reply.node_id')='text' THEN json_extract(result_json,'$.reply.node_id') END END)=?2 LIMIT 2";

fn id(value: &str, source: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 256 && value != source
}

fn saved_acceptance(raw: &str, body: &str, thread: &str) -> Option<(MessageAccepted, Value)> {
    if raw.len() > MAX_RECEIPT_BYTES {
        return None;
    }
    let mut parser = serde_json::Deserializer::from_str(raw);
    // Keep serde_json's default depth limit enabled for legacy/corrupt receipts.
    let value = Value::deserialize(&mut parser).ok()?;
    parser.end().ok()?;
    let accepted: MessageAccepted = serde_json::from_value(value.clone()).ok()?;
    accepted.validate().ok()?;
    if accepted.message_id != body || accepted.thread_id != thread {
        return None;
    }
    Some((accepted, value))
}

fn saved_relation(raw: &str, body: &str, thread: &str) -> Option<MessageProvenance> {
    let (accepted, value) = saved_acceptance(raw, body, thread)?;
    let reply_to = if let Some(reply_to) = value.get("reply_to") {
        let target = reply_to.as_str()?;
        if accepted.expect_reply || value.get("reply").is_some() || !id(target, body) {
            return None;
        }
        Some(target.into())
    } else {
        if !accepted.expect_reply && value.get("reply").is_some() {
            return None;
        }
        None
    };
    Some(MessageProvenance {
        expect_reply: accepted.expect_reply,
        reply_to,
        reply_action: None,
        answer_schema: if accepted.expect_reply {
            value
                .get("answer_schema")
                .and_then(Value::as_object)
                .cloned()
        } else {
            None
        },
    })
}

/// Check the byte length in SQLite before returning any owned result string.
pub(super) fn bounded_receipt(
    db: &rusqlite::Connection,
    receipt: &str,
) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    db.query_row("SELECT CASE WHEN length(CAST(result_json AS BLOB))<=?2 THEN result_json END FROM receipt WHERE id=?1", rusqlite::params![receipt, MAX_RECEIPT_BYTES as i64], |row|row.get(0)).optional().map(Option::flatten)
}

/// Count identities first: an oversized candidate still makes two receipts ambiguous.
pub(super) fn unique_reverse(
    db: &rusqlite::Connection,
    thread: &str,
    node: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    let mut statement = db.prepare(REVERSE_LOOKUP)?;
    let mut rows = statement.query([thread, node])?;
    let Some(first) = rows.next()? else {
        return Ok(None);
    };
    // Inspect borrowed SQLite bytes before allocating identity strings.
    let receipt = match first.get_ref(0)? {
        rusqlite::types::ValueRef::Text(bytes) if bytes.len() <= 256 => {
            match std::str::from_utf8(bytes) {
                Ok(id) if !id.trim().is_empty() => id.to_owned(),
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    let body: Option<String> = match first.get_ref(1)? {
        rusqlite::types::ValueRef::Text(bytes) if bytes.len() <= 256 => {
            std::str::from_utf8(bytes).ok().map(str::to_owned)
        }
        _ => None,
    };
    if rows.next()?.is_some() {
        return Ok(None);
    }
    drop(rows);
    drop(statement);
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(bounded_receipt(db, &receipt)?.map(|raw| (body, raw)))
}

fn is_human_question(accepted: &MessageAccepted, saved: &Value) -> bool {
    accepted.to_human
        && accepted.expect_reply
        && saved["ask_name"] == "human"
        && saved.get("reply_to").is_none()
}

pub(super) fn human_question(
    db: &rusqlite::Connection,
    raw: &str,
    node: &str,
    thread: &str,
) -> rusqlite::Result<Option<MessageProvenance>> {
    let result = (|| {
        let (accepted, saved) = saved_acceptance(raw, node, thread)?;
        is_human_question(&accepted, &saved).then(|| {
            let mut message = MessageProvenance {
                expect_reply: true,
                reply_to: None,
                reply_action: None,
                answer_schema: saved
                    .get("answer_schema")
                    .and_then(Value::as_object)
                    .cloned(),
            };
            super::message_budget::limit_schema(&mut message);
            message
        })
    })();
    if result.is_some() && !super::human_question_readable(db, node)? {
        return Ok(None);
    }
    Ok(result)
}

fn unique_direct(db: &rusqlite::Connection, node: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT count(*)=1 FROM (SELECT 1 FROM receipt INDEXED BY receipt_message_node WHERE message_node_id=?1 LIMIT 2)", [node], |r| r.get(0))
}

fn turn_in_thread(db: &rusqlite::Connection, node: &str, thread: &str) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM node n JOIN turn t ON t.id=n.turn_id WHERE n.id=?1 AND t.thread_id=?2)", [node, thread], |r| r.get(0))
}

// A nonhuman or exported row keeps the original Thread-scoped direct proof.
// A human answer must also count wrong-Thread evidence before reading JSON.
fn direct_receipt(
    db: &rusqlite::Connection,
    node: &str,
    thread: &str,
    human: bool,
) -> rusqlite::Result<Option<Option<String>>> {
    use rusqlite::OptionalExtension;
    if !human {
        return db.query_row(
            "SELECT CASE WHEN length(CAST(id AS BLOB))<=256 THEN id END FROM receipt WHERE message_node_id=?1 AND target_thread_id=?2",
            [node, thread], |row| row.get(0),
        ).optional();
    }
    let mut direct = db.prepare_cached(
        "SELECT CASE WHEN target_thread_id=?2 AND typeof(id)='text' AND length(CAST(id AS BLOB))<=256 THEN CAST(id AS BLOB) END
         FROM receipt INDEXED BY receipt_message_node WHERE message_node_id=?1 LIMIT 2",
    )?;
    let mut rows = direct.query([node, thread])?;
    let Some(first) = rows.next()? else {
        return Ok(None);
    };
    let receipt = match first.get_ref(0)? {
        rusqlite::types::ValueRef::Blob(bytes) => {
            std::str::from_utf8(bytes).ok().map(str::to_owned)
        }
        _ => None,
    };
    Ok(Some(if rows.next()?.is_some() {
        None
    } else {
        receipt
    }))
}

fn direct_relation(
    db: &rusqlite::Connection,
    node: &str,
    thread: &str,
    human: bool,
) -> rusqlite::Result<Option<Option<MessageProvenance>>> {
    Ok(match direct_receipt(db, node, thread, human)? {
        Some(Some(receipt)) => {
            Some(bounded_receipt(db, &receipt)?.and_then(|raw| saved_relation(&raw, node, thread)))
        }
        Some(None) => Some(None),
        None => None,
    })
}

/// Relate only receipts proved by durable node identity and its creation Thread.
pub(super) fn project(
    db: &rusqlite::Connection,
    node: &str,
    thread: &str,
    include_human: bool,
) -> rusqlite::Result<Option<MessageProvenance>> {
    // Count two candidates before reading their JSON; corrupt/oversized rows remain ambiguous.
    let mut statement = db.prepare(REVERSE_LOOKUP)?;
    let mut rows = statement.query([thread, node])?;
    let first = rows.next()?.is_some();
    let ambiguous = first && rows.next()?.is_some();
    drop(rows);
    drop(statement);
    if ambiguous {
        return Ok(None);
    }
    let Some((request, raw)) = unique_reverse(db, thread, node)? else {
        if first {
            return Ok(None);
        }
        let own_relation = direct_relation(db, node, thread, false)?.flatten();
        if !forward_in_context(db, own_relation.as_ref(), thread)? {
            return Ok(None);
        }
        return Ok(own_relation);
    };
    if !id(&request, node) {
        return Ok(None);
    }
    let Some((original, value)) = saved_acceptance(&raw, &request, thread) else {
        return Ok(None);
    };
    if !original.expect_reply
        || value.get("reply_to").is_some()
        || value.pointer("/reply/state").and_then(Value::as_str) != Some("replied")
        || value.pointer("/reply/node_id").and_then(Value::as_str) != Some(node)
    {
        return Ok(None);
    }
    let valid_sender = value
        .get("reply")
        .and_then(|r| r.get("by"))
        .and_then(|by| {
            serde_json::from_value::<shellboy_protocol::sender::MessageSender>(by.clone()).ok()
        })
        .is_some();
    if !valid_sender {
        return Ok(None);
    }
    let human = include_human && is_human_question(&original, &value);
    let reply_action = if human {
        if !unique_direct(db, &request)? || !super::human_question_readable(db, &request)? {
            return Ok(None);
        }
        value
            .get("answer_schema")
            .filter(|schema| schema.is_object())
            .and_then(|_| value.pointer("/reply/action").and_then(Value::as_str))
            .and_then(MessageReplyAction::parse)
    } else {
        if !turn_in_thread(db, &request, thread)? {
            return Ok(None);
        }
        None
    };
    if let Some(own) = direct_relation(db, node, thread, human)? {
        let Some(mut own) = own else { return Ok(None) };
        if own.expect_reply || own.reply_to.as_deref() != Some(request.as_str()) {
            return Ok(None);
        }
        own.reply_action = reply_action;
        return Ok(Some(own));
    }
    Ok(Some(MessageProvenance {
        expect_reply: false,
        reply_to: Some(request),
        reply_action,
        answer_schema: None,
    }))
}

fn forward_in_context(
    db: &rusqlite::Connection,
    relation: Option<&MessageProvenance>,
    thread: &str,
) -> rusqlite::Result<bool> {
    match relation.and_then(|relation| relation.reply_to.as_deref()) {
        Some(question) => turn_in_thread(db, question, thread),
        None => Ok(true),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_plan_scope_before_and_after_reverse_index_on_bounded_distribution() {
        for full_schema in [false, true] {
            let db = rusqlite::Connection::open_in_memory().unwrap();
            if full_schema {
                crate::storage::bootstrap_current(&db).unwrap();
                db.execute_batch("PRAGMA foreign_keys=OFF; DROP INDEX node_notification_event; ALTER TABLE node DROP COLUMN notification_event_id; ALTER TABLE event DROP COLUMN semantic_json; DROP INDEX receipt_reply_node_lookup; DROP INDEX IF EXISTS attachment_page_order; DELETE FROM schema_migration WHERE version>=41; PRAGMA user_version=40;").unwrap();
            } else {
                db.execute_batch("CREATE TABLE schema_migration(version INTEGER PRIMARY KEY,name TEXT); CREATE TABLE receipt(id TEXT PRIMARY KEY,target_thread_id TEXT,message_node_id TEXT,result_json TEXT); CREATE INDEX receipt_reply_pending ON receipt(target_thread_id) WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask');").unwrap();
            }
            for i in 0..512 {
                let thread = if i < 256 { "t" } else { "other" };
                let state = if i % 128 == 0 { "pending" } else { "replied" };
                let raw =
                    serde_json::json!({"reply":{"state":state,"node_id":format!("reply{i}")}})
                        .to_string();
                db.execute(
                if full_schema {"INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES(?1,?1,'{}',?2,?3,'accepted','now',?4)"} else {"INSERT INTO receipt VALUES(?1,?2,?3,?4)"},
                rusqlite::params![format!("r{i}"), thread, format!("body{i}"), raw],
            )
            .unwrap();
            }
            let measure = |query: &str| {
                let mut stmt = db.prepare(query).unwrap();
                stmt.query_map([], |r| r.get::<_, i64>(0))
                    .unwrap()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .unwrap()
            };
            let query = "SELECT rowid FROM receipt WHERE target_thread_id='t' AND json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask')";
            let before = measure(query);
            db.execute_batch(include_str!(
                "../../migrations/0041_receipt_reply_node_lookup.sql"
            ))
            .unwrap();
            let after = measure(query);
            assert_eq!(before, after);
        }
    }
    #[test]
    fn acceptance_conflicts_and_depth_are_fail_closed() {
        let accepted = serde_json::json!({"message_id":"body","thread_id":"thread","delivery_status":"accepted","assignment":"pending","expect_reply":true,"reply":{"state":"pending"}});
        assert!(saved_relation(&accepted.to_string(), "body", "thread").is_some());
        let mut conflicting = accepted.clone();
        conflicting["reply_to"] = serde_json::json!("another-body");
        assert!(saved_relation(&conflicting.to_string(), "body", "thread").is_none());
        assert!(saved_relation(&accepted.to_string(), "foreign", "thread").is_none());
        assert!(saved_relation(&accepted.to_string(), "body", "foreign").is_none());
        assert!(
            saved_relation(
                &format!("{}0{}", "[".repeat(129), "]".repeat(129)),
                "body",
                "thread"
            )
            .is_none()
        );
    }
    #[test]
    fn nonhuman_reverse_relation_ignores_a_direct_receipt_in_another_thread() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE schema_migration(version INTEGER PRIMARY KEY,name TEXT);
            CREATE TABLE receipt(id TEXT PRIMARY KEY,target_thread_id TEXT,message_node_id TEXT,result_json TEXT);
            CREATE INDEX receipt_message_node ON receipt(message_node_id);
            CREATE TABLE node(id TEXT PRIMARY KEY, turn_id TEXT);
            CREATE TABLE turn(id TEXT PRIMARY KEY, thread_id TEXT);
            INSERT INTO turn VALUES('turn','thread');
            INSERT INTO node VALUES('question','turn');
            INSERT INTO receipt VALUES('wrong-thread','other','answer','{}');").unwrap();
        db.execute_batch(include_str!(
            "../../migrations/0041_receipt_reply_node_lookup.sql"
        ))
        .unwrap();
        let saved = serde_json::json!({"message_id":"question","thread_id":"thread","delivery_status":"accepted","assignment":"pending","expect_reply":true,"reply":{"state":"replied","node_id":"answer","by":{"kind":"human"}}});
        db.execute(
            "INSERT INTO receipt VALUES('ask','thread','question',?1)",
            [saved.to_string()],
        )
        .unwrap();
        for history in [true, false] {
            let relation = project(&db, "answer", "thread", history).unwrap().unwrap();
            assert_eq!(relation.reply_to.as_deref(), Some("question"));
            assert!(relation.reply_action.is_none());
        }
    }
    #[test]
    fn oversized_second_reverse_candidate_remains_ambiguous() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE schema_migration(version INTEGER PRIMARY KEY,name TEXT); CREATE TABLE receipt(id TEXT PRIMARY KEY,target_thread_id TEXT,message_node_id TEXT,result_json TEXT);").unwrap();
        db.execute_batch(include_str!(
            "../../migrations/0041_receipt_reply_node_lookup.sql"
        ))
        .unwrap();
        db.execute(
            "INSERT INTO receipt VALUES('one','t','request',?1)",
            [r#"{"reply":{"node_id":"reply"}}"#],
        )
        .unwrap();
        assert!(unique_reverse(&db, "t", "reply").unwrap().is_some());
        let large=serde_json::json!({"reply":{"node_id":"reply"},"padding":"x".repeat(MAX_RECEIPT_BYTES)}).to_string();
        db.execute(
            "INSERT INTO receipt VALUES('two','t','request',?1)",
            [large],
        )
        .unwrap();
        assert!(unique_reverse(&db, "t", "reply").unwrap().is_none());
    }
    #[test]
    fn sqlite_materialization_is_byte_bounded_and_reverse_search_uses_both_keys() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE schema_migration(version INTEGER PRIMARY KEY,name TEXT); CREATE TABLE receipt(id TEXT PRIMARY KEY,target_thread_id TEXT,message_node_id TEXT,result_json TEXT);").unwrap();
        db.execute("INSERT INTO receipt VALUES('bad','t','b','{broken')", [])
            .unwrap();
        db.execute_batch(include_str!(
            "../../migrations/0041_receipt_reply_node_lookup.sql"
        ))
        .unwrap();
        db.execute(
            "INSERT INTO receipt VALUES('large','t','b',?1)",
            ["x".repeat(MAX_RECEIPT_BYTES + 1)],
        )
        .unwrap();
        assert!(bounded_receipt(&db, "large").unwrap().is_none());
    }
}
