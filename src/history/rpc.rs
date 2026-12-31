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

/// The observation inside a frame-bounded reply that may carry History marker groups.
fn observation_path(command: &str) -> Option<&'static str> {
    match command {
        "history.window" => Some("/observation"),
        "conversation.observe" => Some("/window/observation"),
        _ => None,
    }
}

pub(crate) fn finish(command: &str, operation: &str, mut result: Value) -> Result<Value, ApiError> {
    // Marker groups are optional: they take only what the ordinary reply leaves,
    // so they never displace a row or make the read exceed the frame.
    let observation = observation_path(command);
    let groups = observation
        .and_then(|path| result.pointer_mut(path))
        .and_then(Value::as_object_mut)
        .and_then(|observation| observation.remove("branches"));
    let mut response = Response::success(operation, result);
    fit_response(command, &mut response)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "History provenance budget failed"))?;
    if let Some(path) = observation {
        // One count of the envelope; the group fitter extends it and the frame
        // check reuses the checked length.
        let mut used = message_budget::encoded_len(&response)?;
        if let Some(Value::Array(groups)) = groups {
            used = message_budget::fit_groups(&mut response, path, "branches", groups, used)?;
        }
        if used > crate::protocol::MAX_FRAME_BYTES {
            return Err(super::window::frame_limit());
        }
    }
    Ok(response.result.expect("success response owns its result"))
}

/// Admit a contiguous whole-row cut against the actual RPC envelope. For a
/// tail read keep the newest suffix; an explicit anchor must remain visible.
pub(crate) fn fit_conversation_display(
    operation: &str,
    reply: &mut shellboy_protocol::history_reply::ConversationObservation,
    rows: Vec<(
        shellboy_protocol::history_reply::HistorySnippet,
        shellboy_protocol::history_reply::SelectedHistoryDisplay,
    )>,
    anchor: Option<usize>,
) -> Result<(), ApiError> {
    // Rows come before the optional marker groups, which `finish` charges
    // against what the rows leave.
    let branches = reply
        .window
        .observation
        .as_mut()
        .map(|observation| std::mem::take(&mut observation.branches));
    fit_display_rows(operation, reply, rows, anchor)?;
    // Only a marker on a returned row is usable: the row cut decides, before
    // the frame admits any group.
    if let Some(mut branches) = branches {
        branches.retain(|group| {
            reply
                .window
                .items
                .iter()
                .any(|row| row.node_id == group.anchor_node_id)
        });
        if let Some(observation) = reply.window.observation.as_mut() {
            observation.branches = branches;
        }
    }
    Ok(())
}

fn fit_display_rows(
    operation: &str,
    reply: &mut shellboy_protocol::history_reply::ConversationObservation,
    mut rows: Vec<(
        shellboy_protocol::history_reply::HistorySnippet,
        shellboy_protocol::history_reply::SelectedHistoryDisplay,
    )>,
    anchor: Option<usize>,
) -> Result<(), ApiError> {
    use shellboy_protocol::history_reply::SelectedDisplayCoverage;
    // Charge the complete response with empty wire arrays, then add whole rows.
    reply.display = Some(Vec::new());
    let mut prefix = vec![0];
    for (row, display) in &mut rows {
        let message = row.provenance.message.as_mut();
        let schema = message.and_then(|message| message.answer_schema.take());
        let row_len = message_budget::encoded_len(row)?;
        if let Some(message) = row.provenance.message.as_mut() {
            message.answer_schema = schema;
        }
        // A new row adds one element to each of the two arrays.
        prefix.push(prefix.last().unwrap() + row_len + message_budget::encoded_len(display)? + 2);
    }
    let envelope = |reply: &shellboy_protocol::history_reply::ConversationObservation| {
        message_budget::encoded_len(&Response::success(operation, reply))
    };
    let limit = crate::protocol::MAX_FRAME_BYTES;
    let count = rows.len();
    reply.display_coverage = Some(SelectedDisplayCoverage::Complete);
    let size = |start: usize, end: usize| (prefix[end] - prefix[start]).saturating_sub(2);
    let (start, end) = if envelope(reply)? + size(0, count) <= limit {
        (0, count)
    } else {
        reply.display_coverage = Some(SelectedDisplayCoverage::FrameLimited);
        let room = limit
            .checked_sub(envelope(reply)?)
            .ok_or_else(super::window::frame_limit)?;
        (0..count)
            .rev()
            .flat_map(|end| {
                let end = end + 1;
                (0..end).map(move |start| (start, end))
            })
            .filter(|&(start, end)| {
                anchor.map_or(end == count, |anchor| start <= anchor && anchor < end)
                    && size(start, end) <= room
            })
            .max_by_key(|&(start, end)| (end - start, end))
            .ok_or_else(super::window::frame_limit)?
    };
    let (items, displays) = rows.into_iter().skip(start).take(end - start).unzip();
    reply.window.items = items;
    reply.display = Some(displays);
    Ok(())
}

/// Also used on the final envelope, including replayed results.
pub(crate) fn fit_response(
    command: &str,
    response: &mut Response<Value>,
) -> Result<(), serde_json::Error> {
    let slots = match command {
        "history.read" => message_budget::Slots::Body,
        "history.list" | "history.window" => message_budget::Slots::Nodes("/items"),
        "conversation.observe" => message_budget::Slots::Nodes("/window/items"),
        _ => return Ok(()),
    };
    message_budget::fit(response, slots)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn conversation_display_admits_largest_encoded_tail() {
        use shellboy_protocol::history_display::{HistoryDisplayPage, HistoryDisplayRange};
        use shellboy_protocol::history_reply::{
            ConversationObservation, SelectedDisplayCoverage, SelectedHistoryDisplay,
        };
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now')", []).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        for ordinal in 0..50 {
            super::super::append_node(
                &tx,
                "t",
                &format!("n{ordinal}"),
                None,
                "assistant_response",
                &json!({"text":"fixture"}),
                "2026-11-01T00:00:00Z",
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let args = serde_json::from_value(
            json!({"thread_id":"t","before":49,"after":0,"excerpt_chars":0}),
        )
        .unwrap();
        let mut window = super::super::window(&db, &args).unwrap();
        window.change_cursor = Some("same-cut-fence".into());
        let display = SelectedHistoryDisplay {
            text: "\u{1}".repeat(64 * 1024),
            projection: HistoryDisplayPage {
                outline: None,
                extent: HistoryDisplayRange {
                    start: 0,
                    end: 65536,
                },
                page: HistoryDisplayRange {
                    start: 0,
                    end: 65536,
                },
                total_chars: 65536,
                reasoning: vec![],
                output_limited: false,
                received_recovery_wait: false,
            },
        };
        let mut observed = ConversationObservation {
            display: None,
            display_coverage: None,
            tail_node_id: Some("n49".into()),
            instance_id: "test-owner".into(),
            read_sequence: 1,
            window,
            live: None,
            painted: None,
        };
        let rows = observed.window.items.clone();
        assert_eq!(rows.len(), 50);
        let paired = std::mem::take(&mut observed.window.items)
            .into_iter()
            .map(|row| (row, display.clone()))
            .collect();
        fit_conversation_display("frame-test", &mut observed, paired, None).unwrap();
        assert_eq!(
            observed.display_coverage,
            Some(SelectedDisplayCoverage::FrameLimited)
        );
        let start = 50 - observed.window.items.len();
        assert!(start > 0 && start < 50);
        assert_eq!(observed.window.items, rows[start..]);
        assert_eq!(
            observed.window.change_cursor.as_deref(),
            Some("same-cut-fence")
        );
        assert_eq!(observed.window.total, 50);
        let size = |cut: &ConversationObservation| {
            message_budget::encoded_len(&Response::success("frame-test", cut)).unwrap()
        };
        assert!(size(&observed) <= crate::protocol::MAX_FRAME_BYTES);
        observed.window.items.insert(0, rows[start - 1].clone());
        observed.display.as_mut().unwrap().insert(0, display);
        assert!(size(&observed) > crate::protocol::MAX_FRAME_BYTES);

        // Fit the same tail plus two short predecessors exactly before charging
        // the existing reply relation. That relation, not the form, cuts a row.
        let mut short = observed.display.as_ref().unwrap()[0].clone();
        short.text.clear();
        observed.display.as_mut().unwrap()[0] = short.clone();
        observed.display.as_mut().unwrap().insert(0, short);
        observed.window.items.insert(0, rows[start - 2].clone());
        observed.window.items.last_mut().unwrap().provenance.message =
            Some(serde_json::from_value(json!({"expect_reply":true})).unwrap());
        observed.display_coverage = Some(SelectedDisplayCoverage::Complete);
        let padding = crate::protocol::MAX_FRAME_BYTES - size(&observed);
        observed.display.as_mut().unwrap()[1].text =
            "\u{1}".repeat(padding / 6) + &"x".repeat(padding % 6);
        let legacy = json!({"expect_reply":false,"reply_to":"existing-question"});
        observed.window.items[1].provenance.message =
            Some(serde_json::from_value(legacy.clone()).unwrap());
        let last = observed.window.items.last_mut().unwrap();
        last.provenance.message.as_mut().unwrap().answer_schema = Some(
            json!({"type":"object","description":"x".repeat(3000)})
                .as_object()
                .unwrap()
                .clone(),
        );
        let paired = std::mem::take(&mut observed.window.items)
            .into_iter()
            .zip(observed.display.take().unwrap())
            .collect();
        fit_conversation_display("frame-test", &mut observed, paired, None).unwrap();
        assert_eq!(
            observed.display_coverage,
            Some(SelectedDisplayCoverage::FrameLimited)
        );
        assert_eq!(observed.window.items[0].node_id, rows[start - 1].node_id);
        let result = finish("conversation.observe", "frame-test", json!(observed)).unwrap();
        let items = result["window"]["items"].as_array().unwrap();
        assert_eq!(items[0]["provenance"]["message"], legacy);
        assert_eq!(
            items.last().unwrap()["provenance"]["message"],
            json!({"expect_reply":true})
        );
    }

    #[test]
    fn marker_groups_take_only_the_envelope_the_rows_leave() {
        let group = |id: &str, excerpt: &str| {
            json!({"anchor_node_id": id, "current": 0,
                "alternatives": [{"thread_id": id, "excerpt": excerpt}]})
        };
        let big = group("big", &"y".repeat(4096));
        let small = group("small", "s");
        let reply = |pad: usize, branches: Option<Value>| {
            let mut value = json!({"thread_id": "t", "revision": 1, "total": 1,
                "items": [{"node_id": "n", "excerpt": "x".repeat(pad)}],
                "observation": {"read_sequence": 1}});
            if let Some(branches) = branches {
                value["observation"]["branches"] = branches;
            }
            value
        };
        let size = |value: &Value| {
            message_budget::encoded_len(&Response::success("frame-test", value)).unwrap()
        };
        // Count the complete candidate envelope: the rows with the small group alone.
        let pad = crate::protocol::MAX_FRAME_BYTES - size(&reply(0, Some(json!([small.clone()]))));
        let candidates = json!([big, small.clone()]);
        let fitted = finish(
            "history.window",
            "frame-test",
            reply(pad, Some(candidates.clone())),
        )
        .unwrap();
        assert_eq!(fitted, reply(pad, Some(json!([small]))));
        assert_eq!(size(&fitted), crate::protocol::MAX_FRAME_BYTES);
        let fitted = finish(
            "history.window",
            "frame-test",
            reply(pad + 1, Some(candidates)),
        )
        .unwrap();
        assert_eq!(fitted, reply(pad + 1, None));
    }

    #[test]
    fn conversation_markers_follow_the_returned_rows() {
        use shellboy_protocol::history_display::{HistoryDisplayPage, HistoryDisplayRange};
        use shellboy_protocol::history_reply::{
            ConversationObservation, SelectedDisplayCoverage, SelectedHistoryDisplay,
        };
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now')", []).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        for ordinal in 0..3 {
            super::super::append_node(
                &tx,
                "t",
                &format!("n{ordinal}"),
                None,
                "assistant_response",
                &json!({"text":"fixture"}),
                "2026-11-01T00:00:00Z",
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let args =
            serde_json::from_value(json!({"thread_id":"t","before":2,"after":0,"excerpt_chars":0}))
                .unwrap();
        let mut window = super::super::window(&db, &args).unwrap();
        let group = |anchor: &str| {
            json!({"anchor_node_id": anchor, "current": 0,
                "alternatives": [{"thread_id": "t", "excerpt": "y".repeat(1536 * 1024)}]})
        };
        // Each 1.5 MiB group fits beside two 3 MiB rows alone; both do not.
        // The first is on a row the cut drops, the second on a returned row.
        let dropped = group("n0");
        let retained = group("n2");
        window.observation = Some(
            serde_json::from_value(json!({
                "read_sequence": 1, "observed_at": "now",
                "pending": {"items": [], "total": 0, "total_exact": true},
                "committed_attempts": [], "ended_turn_ids": [], "activity": {},
                "tools": {"calls": [], "limited_node_ids": [], "notices": []},
                "recovery": [], "usage": [], "received_root_revision": 0,
                "branches": [dropped, retained.clone()]
            }))
            .unwrap(),
        );
        let display = SelectedHistoryDisplay {
            text: "x".repeat(3 * 1024 * 1024),
            projection: HistoryDisplayPage {
                outline: None,
                extent: HistoryDisplayRange {
                    start: 0,
                    end: 3 * 1024 * 1024,
                },
                page: HistoryDisplayRange {
                    start: 0,
                    end: 3 * 1024 * 1024,
                },
                total_chars: 3 * 1024 * 1024,
                reasoning: vec![],
                output_limited: false,
                received_recovery_wait: false,
            },
        };
        let mut observed = ConversationObservation {
            display: None,
            display_coverage: None,
            tail_node_id: Some("n2".into()),
            instance_id: "test-owner".into(),
            read_sequence: 1,
            window,
            live: None,
            painted: None,
        };
        let rows: Vec<_> = std::mem::take(&mut observed.window.items)
            .into_iter()
            .map(|row| (row, display.clone()))
            .collect();
        // The same cut without any group: markers change neither rows nor coverage.
        let mut plain = observed.clone();
        plain.window.observation.as_mut().unwrap().branches.clear();
        fit_conversation_display("frame-test", &mut plain, rows.clone(), None).unwrap();
        fit_conversation_display("frame-test", &mut observed, rows, None).unwrap();
        assert_eq!(
            observed.display_coverage,
            Some(SelectedDisplayCoverage::FrameLimited)
        );
        assert_eq!(observed.display_coverage, plain.display_coverage);
        assert_eq!(observed.window.items, plain.window.items);
        assert_eq!(
            observed
                .window
                .items
                .iter()
                .map(|row| row.node_id.as_str())
                .collect::<Vec<_>>(),
            ["n1", "n2"]
        );
        let fitted = finish(
            "conversation.observe",
            "frame-test",
            serde_json::to_value(&observed).unwrap(),
        )
        .unwrap();
        assert_eq!(fitted["display"].as_array().unwrap().len(), 2);
        assert_eq!(
            fitted["window"]["observation"]["branches"],
            json!([retained])
        );
    }

    #[test]
    fn history_frame_preserves_full_cwd_and_continuation() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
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
        crate::storage::bootstrap_current(&db).unwrap();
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
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','completed','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','completed','now');").unwrap();
        let tx = db.transaction().unwrap();
        let text = "abc\u{754c}def\u{754c}";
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
        let cwd = "/fixture/project";
        db.execute("UPDATE node SET cwd=?1 WHERE turn_id='u'", [cwd])
            .unwrap();
        let mut args: HistoryReadArgs =
            serde_json::from_value(json!({"node_id":"n", "limit_bytes":5})).unwrap();
        let mut result = String::new();
        loop {
            let page = read(&db, &args, "body-test", || unreachable!()).unwrap();
            assert_eq!(page["cwd"].as_str(), Some(cwd));
            let part = page["text"].as_str().unwrap();
            assert!(!part.is_empty());
            assert!(part.len() <= 5);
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
    }
}
