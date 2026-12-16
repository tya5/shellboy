use super::display_source::{received_body as body, received_preview_visible as preview_visible};
use serde_json::{Value, json};
use shellboy_protocol::{command_args::HistoryReceivedArgs, history_reply::HistoryReceivedPage};

fn fixture() -> rusqlite::Connection {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE thread(id TEXT,title TEXT,deleted_at TEXT);
      CREATE TABLE turn(id TEXT,thread_id TEXT,state TEXT,created_at TEXT DEFAULT 'now');
      CREATE INDEX turns_by_thread ON turn(thread_id,created_at);
      CREATE TABLE node(id TEXT,turn_id TEXT,created_at TEXT,kind TEXT,payload_json TEXT,deleted_reason TEXT);
      CREATE TABLE receipt(turn_id TEXT,target_thread_id TEXT,message_node_id TEXT,created_at TEXT,state TEXT NOT NULL DEFAULT 'applied');
      CREATE INDEX node_turn ON node(turn_id,id);
      CREATE INDEX receipt_target ON receipt(target_thread_id,state,created_at);
      INSERT INTO thread VALUES('thread','UNRELATED THREAD TITLE',NULL);
      INSERT INTO turn(id,thread_id,state) VALUES('turn-a','thread','recovery_wait'),('turn-b','thread','completed'),('turn-stop','thread','stopped'),('turn-unknown','thread','unknown');").unwrap();
    db
}

fn record(db: &rusqlite::Connection, id: &str, turn: &str, kind: &str, payload: Value) {
    db.execute(
        "INSERT INTO node VALUES(?1,?2,'2026-01-02T03:04:05Z',?3,?4,NULL)",
        rusqlite::params![id, turn, kind, payload.to_string()],
    )
    .unwrap();
}

fn request(db: &rusqlite::Connection, id: &str, turn: &str, text: &str, at: &str) {
    record(
        db,
        id,
        turn,
        "user",
        json!({"content":[{"type":"input_text","text":text}]}),
    );
    db.execute(
        "INSERT INTO receipt(turn_id,target_thread_id,message_node_id,created_at) VALUES(?1,'thread',?2,?3)",
        rusqlite::params![turn, id, at],
    )
    .unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn requests_bind_same_turn_and_classification_does_not_claim_missing_success() {
    let db = fixture();
    request(&db, "request-a", "turn-a", "first request", "2026-01-01");
    request(
        &db,
        "request-a-later",
        "turn-a",
        "later input",
        "2026-01-02",
    );
    request(&db, "request-b", "turn-b", "second request", "2026-01-03");
    record(
        &db,
        "a",
        "turn-a",
        "incomplete_response",
        json!({"partial_text":"received a"}),
    );
    record(
        &db,
        "b",
        "turn-b",
        "incomplete_response",
        json!({"partial_text":"received b"}),
    );
    record(
        &db,
        "stopped",
        "turn-stop",
        "incomplete_response",
        json!({}),
    );
    record(
        &db,
        "unknown",
        "turn-unknown",
        "incomplete_response",
        json!({}),
    );
    record(
        &db,
        "difference",
        "turn-b",
        "model_stream_observation",
        json!({}),
    );
    let rows = page(&db, None).unwrap().items;
    assert_eq!(rows.len(), 5);
    let a = rows.iter().find(|row| row.node_id == "a").unwrap();
    let b = rows.iter().find(|row| row.node_id == "b").unwrap();
    assert_eq!(a.request.as_deref(), Some("first request"));
    assert_eq!(b.request.as_deref(), Some("second request"));
    assert_eq!(
        (&*a.kind, &*a.state, a.excerpt.as_deref()),
        ("incomplete_response", "recovery_wait", Some("received a"))
    );
    assert_eq!((&*b.kind, &*b.state), ("incomplete_response", "completed"));
    let stopped = rows.iter().find(|row| row.node_id == "stopped").unwrap();
    assert_eq!(
        (&*stopped.kind, &*stopped.state),
        ("incomplete_response", "stopped")
    );
    assert!(stopped.request.is_none() && stopped.excerpt.is_none());
    let unknown = rows.iter().find(|row| row.node_id == "unknown").unwrap();
    assert_eq!(
        (&*unknown.kind, &*unknown.state),
        ("incomplete_response", "unknown")
    );
    let difference = rows.iter().find(|row| row.node_id == "difference").unwrap();
    assert_eq!(
        (&*difference.kind, &*difference.state),
        ("model_stream_observation", "completed")
    );
    assert!(
        difference.excerpt.is_none(),
        "empty records remain reachable"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn sql_bounds_projection_and_pages_without_materializing_full_body() {
    let db = fixture();
    let long = "依頼".repeat(50000);
    request(&db, "request", "turn-a", &long, "now");
    for i in 0..35 {
        record(
            &db,
            &format!("record-{i}"),
            "turn-a",
            "incomplete_response",
            json!({"partial_text":long}),
        );
    }
    let first = page(&db, None).unwrap();
    let second = page(&db, first.next_cursor.clone()).unwrap();
    assert_eq!(first.items.len(), 32);
    assert_eq!(second.items.len(), 3);
    assert!(second.next_cursor.is_none());
    let ids = first
        .items
        .iter()
        .chain(&second.items)
        .map(|row| &row.node_id)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), 35);
    assert!(
        first
            .items
            .iter()
            .chain(&second.items)
            .all(|row| row.request_limited
                && row.excerpt_limited
                && row.request.is_none()
                && row.excerpt.is_none())
    );
    db.execute("UPDATE thread SET deleted_at='now'", [])
        .unwrap();
    assert!(page(&db, None).is_err());
}

fn page(
    db: &rusqlite::Connection,
    cursor: Option<String>,
) -> Result<HistoryReceivedPage, crate::storage::StorageError> {
    crate::history::received::read(
        db,
        &HistoryReceivedArgs {
            thread_id: "thread".into(),
            cursor,
        },
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn capped_receipt_prefix_keeps_proven_request_and_marks_only_unresolved_turn() {
    let db = fixture();
    // Insertion and chronological order differ. The oldest receipt also
    // lives in another state range; the later candidate must not win.
    request(&db, "later-a", "turn-a", "not the earliest", "03");
    for i in 0..129 {
        db.execute(
            "INSERT INTO receipt(target_thread_id,message_node_id,created_at) VALUES('thread',?1,'02')",
            [format!("other-{i}")],
        )
        .unwrap();
    }
    request(&db, "request-a", "turn-a", "short request", "01");
    db.execute(
        "UPDATE receipt SET state='held' WHERE message_node_id='request-a'",
        [],
    )
    .unwrap();
    request(&db, "request-b", "turn-b", "outside the prefix", "04");
    for (node, turn) in [("response-a", "turn-a"), ("response-b", "turn-b")] {
        record(
            &db,
            node,
            turn,
            "incomplete_response",
            json!({"partial_text":"saved"}),
        );
    }
    let first = page(&db, None).unwrap();
    assert_eq!(first.items.len(), 2);
    let a = first
        .items
        .iter()
        .find(|row| row.node_id == "response-a")
        .unwrap();
    let b = first
        .items
        .iter()
        .find(|row| row.node_id == "response-b")
        .unwrap();
    assert_eq!(a.request.as_deref(), Some("short request"));
    assert!(!a.request_limited);
    assert_eq!(b.excerpt.as_deref(), Some("saved"));
    assert!(b.request_limited);
    assert!(b.request.is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn empty_coverage_has_a_continuation_before_the_first_match() {
    let db = fixture();
    for i in 0..205 {
        record(
            &db,
            &format!("input-{i:03}"),
            "turn-unknown",
            "user",
            json!({}),
        );
    }
    record(
        &db,
        "received",
        "turn-unknown",
        "incomplete_response",
        json!({"partial_text":"saved"}),
    );
    let first = page(&db, None).unwrap();
    assert!(first.items.is_empty());
    assert!(first.next_cursor.is_some());
    let second = page(&db, first.next_cursor).unwrap();
    assert_eq!(second.items[0].node_id, "received");
    assert_eq!(second.items[0].excerpt.as_deref(), Some("saved"));
    assert!(second.next_cursor.is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn paid_channels_choose_one_source_and_never_show_tool_or_encrypted_metadata() {
    let payload = json!({"partial_reasoning":"考え","partial_text":"回答","raw_response":{"output":[{"type":"message","content":[{"type":"output_text","text":"回答"}]},{"type":"function_call","arguments":"PRIVATE_TOOL"},{"type":"reasoning","encrypted_content":"PRIVATE_OPAQUE","summary":[{"type":"summary_text","text":"考え"}]}]}});
    assert_eq!(body(&payload), ("考え\n回答".into(), vec![(0, 2)]));
    let mut fallback = payload;
    fallback
        .as_object_mut()
        .unwrap()
        .remove("partial_reasoning");
    fallback.as_object_mut().unwrap().remove("partial_text");
    assert_eq!(body(&fallback), ("考え\n回答".into(), vec![(0, 2)]));
    let mut differing = json!({"raw_response":{"output":[{"type":"message","content":[{"type":"output_text","text":"最終"}]}]},"completed_items":{"0":{"type":"message","content":[{"type":"output_text","text":"途中"}]}}});
    assert_eq!(body(&differing).0, "最終");
    differing["classification"] = json!("stream_difference");
    assert_eq!(body(&differing).0, "途中");
    assert!(!preview_visible(
        "model_stream_observation",
        &json!({"differences":[{"field":"metadata"}]}),
        "same final answer"
    ));
    assert!(!preview_visible(
        "model_stream_observation",
        &json!({"differences":[{"field":"arguments"}]}),
        ""
    ));
    assert!(preview_visible(
        "model_stream_observation",
        &json!({"partial_text":"paid differing text","raw_response":{"output":[]}}),
        "paid differing text"
    ));
    assert!(!preview_visible("incomplete_response", &json!({}), ""));
    assert!(preview_visible(
        "model_stream_observation",
        &json!({"partial_text":"paid delta","raw_response":{"output":[]},"differences":[{"field":"metadata"}],"delta_differences":["text"]}),
        "paid delta"
    ));

    assert_eq!(body(&json!({"completed_items":{"10":{"type":"message","content":[{"type":"refusal","refusal":"後"}]},"2":{"type":"message","content":[{"type":"output_text","text":"先"}]}}})).0,"先\n後");
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn empty_receipts_and_structural_differences_do_not_invent_or_duplicate_body() {
    let message = json!({"type":"message","content":[{"type":"output_text","text":"same answer"}]});
    let mut payload = json!({"partial_text":"same answer","completed_items":{"0":message},"raw_response":{"output":[message]},"differences":[{"field":"content"},{"field":"call_id"},{"field":"arguments"}],"delta_differences":[]});
    assert!(!preview_visible(
        "model_stream_observation",
        &payload,
        &body(&payload).0
    ));
    payload["partial_text"] = json!("different paid answer");
    assert!(preview_visible(
        "model_stream_observation",
        &payload,
        &body(&payload).0
    ));
    payload["partial_text"] = json!("");
    assert!(!preview_visible(
        "model_stream_observation",
        &payload,
        &body(&payload).0
    ));
    let empty = json!({"partial_text":"","partial_reasoning":"","completed_items":{},"classification":"http_500"});
    assert!(body(&empty).0.is_empty());
    assert!(!preview_visible(
        "incomplete_response",
        &empty,
        &body(&empty).0
    ));
    let reason = json!({"partial_reasoning":"paid reasoning","partial_text":"same answer","raw_response":{"output":[message,{"type":"reasoning","summary":[{"type":"summary_text","text":"final reasoning"}]}]}});
    assert!(preview_visible(
        "model_stream_observation",
        &reason,
        &body(&reason).0
    ));
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn done_only_prose_and_reasoning_are_compared_to_final_channels() {
    let message = |text| json!({"type":"message","content":[{"type":"output_text","text":text}]});
    let reasoning =
        |text| json!({"type":"reasoning","summary":[{"type":"summary_text","text":text}]});
    let mut payload = json!({"classification":"stream_difference","partial_text":"","partial_reasoning":"","completed_items":{"0":message("done answer"),"1":reasoning("done reasoning")},"raw_response":{"output":[message("final answer"),reasoning("final reasoning")]}});
    assert_eq!(body(&payload).0, "done reasoning\ndone answer");
    assert!(preview_visible(
        "model_stream_observation",
        &payload,
        &body(&payload).0
    ));
    payload["raw_response"]["output"] =
        json!([message("done answer"), reasoning("final reasoning")]);
    assert!(
        preview_visible("model_stream_observation", &payload, &body(&payload).0),
        "reasoning-only difference remains visible"
    );
    payload["raw_response"]["output"] =
        json!([message("done answer"), reasoning("done reasoning")]);
    assert!(!preview_visible(
        "model_stream_observation",
        &payload,
        &body(&payload).0
    ));
}
