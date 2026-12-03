use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};

pub(crate) fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
pub(crate) fn item(
    id: &str,
    parent: Option<&str>,
    state: &str,
    point: Option<(i64, &str, &str)>,
    tip: &str,
    nodes: i64,
) -> Value {
    json!({
        "thread_id": id,
        "title": format!("title {id}"),
        "parent_thread_id": parent,
        "state": state,
        "running": false,
        "pruned_originals": false,
        "divergence": point.map(|(ordinal, node, request)| json!({
            "node_id": node, "ordinal": ordinal, "parent_continues": true,
            "request": {"node_id": node, "text": request, "truncated": false}})),
        "tip": {"node_id": format!("tip-{id}"), "at": "2026-11-05T01:30:00Z",
                "last_request": {"node_id": "u", "text": tip, "truncated": false}},
        "size": {"path_nodes": nodes, "nodes_after_divergence": point.map(|_| 3), "bytes": null},
    })
}
pub(crate) fn page(items: Vec<Value>, next: Option<&str>) -> Value {
    json!({"items": items, "next_cursor": next, "family_truncated": false, "ancestors_truncated": false})
}
/// Root with two divergence points; the first holds two branches, one with a child.
pub(crate) fn sample() -> Value {
    page(
        vec![
            item("r", None, "current", None, "make CI pass", 38),
            item(
                "a",
                Some("r"),
                "branch",
                Some((3, "n3", "fix the tests")),
                "try with mocks",
                21,
            ),
            item(
                "b",
                Some("r"),
                "branch",
                Some((3, "n3", "fix the tests")),
                "split the module",
                24,
            ),
            item(
                "c",
                Some("r"),
                "branch",
                Some((9, "n9", "update the README")),
                "add English",
                12,
            ),
            item(
                "a1",
                Some("a"),
                "branch",
                Some((15, "n15", "try with mocks")),
                "use a fake clock",
                25,
            ),
        ],
        None,
    )
}
