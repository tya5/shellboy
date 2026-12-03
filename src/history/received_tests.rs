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
