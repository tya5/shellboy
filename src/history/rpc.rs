//! Public history result assembly over the caller's existing DB snapshot.
use super::{list::list_nodes_for_operation, message_budget, read_node, window};
use crate::protocol::{
    ApiError, ErrorCode, HistoryListArgs, HistoryReadArgs, HistoryWindowArgs, Response,
};
use rusqlite::Connection;
use serde_json::Value;

pub(crate) fn read(
    db: &Connection,
    args: &HistoryReadArgs,
    operation: &str,
    next_sequence: impl FnOnce() -> u64,
) -> Result<Value, ApiError> {
    if let Some(ids) = &args.node_ids {
        return finish(
            "history.read",
            operation,
            serialize(observe_nodes(db, ids, args.excerpt_chars, next_sequence())?)?,
        );
    }
    let (body, parts) = read_node(db, args, operation)?;
    let mut value = serde_json::to_value(body)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "history body is not serializable"))?;
    if let (Some(parts), Some(object)) = (parts, value.as_object_mut()) {
        object.insert("parts".into(), parts);
    }
    finish("history.read", operation, value)
}

fn observe_nodes(
    db: &Connection,
    ids: &[String],
    excerpt_chars: Option<u32>,
    read_sequence: u64,
) -> Result<crate::protocol::HistoryNodeSelection, ApiError> {
    use crate::protocol::{
        HistoryNodeAvailability as State, HistoryNodeObservation, HistoryNodeSelection,
    };
    use rusqlite::OptionalExtension;
    let mut items = Vec::with_capacity(ids.len());
    let mut source_left = 4 * super::items::NODE_SOURCE_BYTES as i64;
    let mut query = db.prepare(
        "SELECT payload_revision,deleted_reason IS NOT NULL OR payload_json IS NULL,payload_bytes FROM node WHERE id=?1",
    ).map_err(super::sql_error)?;
    for id in ids {
        let saved: Option<(i64, bool, i64)> = query
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()
            .map_err(super::sql_error)?;
        let availability = match saved {
            None | Some((_, true, _)) => State::Tombstoned,
            Some((_, false, _)) => {
                if super::reachability::searchable(db, id).map_err(super::sql_error)? {
                    State::Available
                } else if super::reachability::released_by_prune(db, id)
                    .map_err(super::sql_error)?
                {
                    State::Tombstoned
                } else {
                    State::ThreadDeleted
                }
            }
        };
        let (mut excerpt, mut excerpt_truncated) = (None, None);
        if let (State::Available, Some(chars), Some((_, _, bytes))) =
            (availability, excerpt_chars, saved)
        {
            excerpt_truncated = Some(true);
            if bytes > 0
                && bytes <= source_left
                && let Some((body, _)) = window::load_admitted_payload(db, id, bytes)?
            {
                source_left -= bytes;
                let (text, _, truncated) = super::list::project_excerpt(Some(&body), None, chars);
                excerpt = Some(text);
                excerpt_truncated = Some(truncated);
            }
        }
        items.push(HistoryNodeObservation {
            node_id: id.clone(),
            availability,
            source_revision: saved.map(|(revision, _, _)| revision),
            excerpt,
            excerpt_truncated,
            tools: Vec::new(),
            tools_truncated: false,
            notice: None,
        });
    }
    for chunk in ids.chunks(super::window_facts::tools::MAX_NODES) {
        let facts = super::window_facts::tools::read_nodes_tx(db, chunk)
            .map_err(crate::storage::StorageError::into_api_error)?
            .into_window();
        let rows = &mut items[..];
        for call in facts.calls {
            if let Some(row) = rows.iter_mut().find(|row| row.node_id == call.node_id) {
                if row.tools.len() < 16 {
                    row.tools.push(call);
                } else {
                    row.tools_truncated = true;
                }
            }
        }
        for row in rows.iter_mut() {
            row.tools_truncated |= facts.limited_node_ids.contains(&row.node_id);
        }
        for notice in facts.notices {
            if let Some(row) = rows.iter_mut().find(|row| row.node_id == notice.node_id) {
                row.notice = Some(notice);
            }
        }
    }
    Ok(HistoryNodeSelection {
        read_sequence,
        observed_at: chrono::Utc::now().to_rfc3339(),
        items,
    })
}

pub(crate) fn list(
    db: &Connection,
    args: &HistoryListArgs,
    operation: &str,
) -> Result<Value, ApiError> {
    finish(
        "history.list",
        operation,
        serialize(list_nodes_for_operation(db, args, operation)?)?,
    )
}

pub(crate) fn selected_window(
    db: &Connection,
    args: &HistoryWindowArgs,
    operation: &str,
) -> Result<Value, ApiError> {
    finish("history.window", operation, serialize(window(db, args)?)?)
}

fn serialize(result: impl serde::Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(result).map_err(|_| {
        ApiError::new(
            ErrorCode::InvalidState,
            "History result serialization failed",
        )
    })
}

pub(crate) fn finish(command: &str, operation: &str, result: Value) -> Result<Value, ApiError> {
    let mut response = Response::success(operation, result);
    fit_response(command, &mut response)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "History provenance budget failed"))?;
    if matches!(command, "history.window" | "conversation.observe")
        && message_budget::encoded_len(&response)? > crate::protocol::MAX_FRAME_BYTES
    {
        return Err(super::window::frame_limit());
    }
    Ok(response.result.expect("success response owns its result"))
}

/// Also used on the final envelope, including replayed results.
pub(crate) fn fit_response(
    command: &str,
    response: &mut Response<Value>,
) -> Result<(), serde_json::Error> {
    let slots = match command {
        "history.read" => message_budget::Slots::Body,
        "history.list" | "history.window" => message_budget::Slots::Nodes,
        _ => return Ok(()),
    };
    message_budget::fit(response, slots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_frame_preserves_full_cwd_and_continuation() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','completed','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','completed','now');").unwrap();
        let tx = db.transaction().unwrap();
        for i in 0..9 {
            super::super::append_node(
                &tx,
                "t",
                &format!("n{i}"),
                Some("u"),
                "assistant_response",
                &json!({"text": "body"}),
                "2026-11-01T00:00:00Z",
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let window_args = serde_json::from_value(
            json!({"thread_id":"t", "before":8, "after":0, "excerpt_chars":0}),
        )
        .unwrap();
        let mut template = selected_window(&db, &window_args, "frame-test").unwrap();
        let mut repetitions = 1;
        let cwd = loop {
            let cwd = format!("/{}", "\u{0001}".repeat(repetitions));
            for item in template["items"].as_array_mut().unwrap() {
                item["cwd"] = json!(cwd);
            }
            if !message_budget::fits_complete("frame-test", &template).unwrap() {
                break cwd;
            }
            repetitions *= 2;
        };
        db.execute("UPDATE node SET cwd=?1 WHERE turn_id='u'", [&cwd])
            .unwrap();
        let mut args: HistoryListArgs =
            serde_json::from_value(json!({"thread_id":"t", "limit":9, "excerpt_chars":0})).unwrap();
        let mut ids = Vec::new();
        loop {
            let page = list(&db, &args, "frame-test").unwrap();
            assert!(message_budget::fits_complete("frame-test", &page).unwrap());
            let items = page["items"].as_array().unwrap();
            assert!(!items.is_empty());
            for row in items {
                assert_eq!(row["cwd"].as_str(), Some(cwd.as_str()));
                ids.push(row["node_id"].as_str().unwrap().to_owned());
            }
            args.cursor = page
                .get("next_cursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            assert!(ids.len() <= 9);
            if args.cursor.is_none() {
                break;
            }
        }
        assert_eq!(ids, (0..9).map(|i| format!("n{i}")).collect::<Vec<_>>());
        let mut args: HistoryWindowArgs = serde_json::from_value(
            json!({"thread_id":"t", "before":8, "after":0, "excerpt_chars":0}),
        )
        .unwrap();
        assert_eq!(
            selected_window(&db, &args, "frame-test").unwrap_err().code,
            ErrorCode::InputLimit
        );
        args.before = 0;
        let window = selected_window(&db, &args, "frame-test").unwrap();
        assert!(message_budget::fits_complete("frame-test", &window).unwrap());
        assert_eq!(window["items"][0]["cwd"].as_str(), Some(cwd.as_str()));
    }

    #[test]
    fn terminal_history_list_row_uses_the_cursorless_frame() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','completed','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','completed','now');").unwrap();
        let tx = db.transaction().unwrap();
        super::super::append_node(
            &tx,
            "t",
            "n",
            Some("u"),
            "user",
            &json!({"text":"node"}),
            "2026-11-01T00:00:00Z",
        )
        .unwrap();
        tx.commit().unwrap();
        let args =
            serde_json::from_value(json!({"thread_id":"t","limit":1,"excerpt_chars":0})).unwrap();
        db.execute("UPDATE node SET cwd='/' WHERE id='n'", [])
            .unwrap();
        let baseline = list(&db, &args, "list-test").unwrap();
        assert!(baseline.get("next_cursor").is_none());
        let fixed =
            message_budget::encoded_len(&Response::success("list-test", &baseline)).unwrap();
        let cwd = format!("/{}", "x".repeat(crate::protocol::MAX_FRAME_BYTES - fixed));
        db.execute("UPDATE node SET cwd=?1 WHERE turn_id='u'", [&cwd])
            .unwrap();
        let page = list(&db, &args, "list-test").unwrap();
        assert!(message_budget::fits_complete("list-test", &page).unwrap());
        assert!(page.get("next_cursor").is_none());
        assert_eq!(page["items"][0]["cwd"].as_str(), Some(cwd.as_str()));
    }

    #[test]
    fn history_body_keeps_cwd_and_pages_the_admitted_text() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','completed','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','completed','now');").unwrap();
        let tx = db.transaction().unwrap();
        let text = "abc\u{754c}".repeat(4096);
        super::super::append_node(
            &tx,
            "t",
            "n",
            Some("u"),
            "user",
            &json!({"text":text}),
            "2026-11-01T00:00:00Z",
        )
        .unwrap();
        tx.commit().unwrap();
        let mut args: HistoryReadArgs =
            serde_json::from_value(json!({"node_id":"n", "limit_bytes":65536})).unwrap();
        let first = read(&db, &args, "body-test", || unreachable!()).unwrap();
        assert_eq!(first["text"], text);
        let baseline =
            message_budget::encoded_len(&Response::success("body-test", &first)).unwrap();
        let cwd = format!(
            "/{}",
            "x".repeat(crate::protocol::MAX_FRAME_BYTES - baseline + 100)
        );
        db.execute("UPDATE node SET cwd=?1 WHERE turn_id='u'", [&cwd])
            .unwrap();
        let mut result = String::new();
        loop {
            let page = read(&db, &args, "body-test", || unreachable!()).unwrap();
            assert!(message_budget::fits_complete("body-test", &page).unwrap());
            assert_eq!(page["cwd"].as_str(), Some(cwd.as_str()));
            let part = page["text"].as_str().unwrap();
            assert!(!part.is_empty());
            result.push_str(part);
            assert!(text.starts_with(&result));
            args.cursor = page
                .get("next_cursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if args.cursor.is_none() {
                break;
            }
        }
        assert_eq!(result, text);
        db.execute(
            "UPDATE node SET cwd=?1 WHERE turn_id='u'",
            ["x".repeat(crate::protocol::MAX_FRAME_BYTES)],
        )
        .unwrap();
        assert_eq!(
            read(&db, &args, "body-test", || unreachable!())
                .unwrap_err()
                .code,
            ErrorCode::InputLimit
        );
    }
}
