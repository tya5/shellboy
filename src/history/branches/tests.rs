use super::*;
use rusqlite::params;
use serde_json::json;

fn read_branches(db: &Connection, id: &str, args: &ThreadBranchesArgs) -> Result<Value, ApiError> {
    let tx = db.unchecked_transaction().unwrap();
    branches(&tx, id, args, "branches")
}

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    db
}
fn thread(db: &Connection, id: &str, parent: Option<&str>, title: &str) {
    db.execute(
        "INSERT INTO thread(id,parent_thread_id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,?2,?3,'/','','p','m','2026-11-01T00:00:00Z')",
        params![id, parent, title],
    )
    .unwrap();
}
fn node(db: &Connection, id: &str, kind: &str, at: &str, text: &str) {
    let payload = json!({"role": if kind == "user" {"user"} else {"assistant"},
        "content":[{"type": if kind == "user" {"input_text"} else {"output_text"}, "text": text}]});
    db.execute(
        "INSERT OR IGNORE INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,?3,?4,?5)",
        params![id, kind, at, payload.to_string(), payload.to_string().len() as i64],
    )
    .unwrap();
}
/// Nodes named `u:*` are user requests, everything else is an answer.
fn path(db: &Connection, thread: &str, nodes: &[&str]) {
    for (ordinal, id) in nodes.iter().enumerate() {
        let kind = if id.starts_with("u:") {
            "user"
        } else {
            "assistant"
        };
        node(
            db,
            id,
            kind,
            &format!("2026-11-01T00:{ordinal:02}:00Z"),
            &format!("text of {id}"),
        );
        db.execute(
            "INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES(?1,?2,?3)",
            params![thread, ordinal as i64, id],
        )
        .unwrap();
    }
    // The path writer settles the divergence relation in the same change.
    crate::history::divergence::settle(db, thread).unwrap();
}
fn path_extend(db: &Connection, thread: &str, id: &str) {
    node(
        db,
        id,
        "user",
        "2026-11-01T09:00:00Z",
        &format!("text of {id}"),
    );
    db.execute(
        "INSERT INTO thread_path(thread_id,ordinal,node_id)SELECT ?1,COALESCE(MAX(ordinal)+1,0),?2 FROM thread_path WHERE thread_id=?1",
        params![thread, id],
    )
    .unwrap();
}
fn args(limit: u32, cursor: Option<String>) -> ThreadBranchesArgs {
    ThreadBranchesArgs {
        thread_id: None,
        limit,
        cursor,
        revision: None,
        range: None,
    }
}
fn read(db: &Connection, id: &str) -> Value {
    read_branches(db, id, &args(50, None)).unwrap()
}
fn find<'a>(value: &'a Value, id: &str) -> &'a Value {
    value["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["thread_id"] == id)
        .unwrap_or_else(|| panic!("{id} missing from {value}"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn fork_child_diverges_at_the_last_shared_node_and_parent_continues() {
    let db = db();
    thread(&db, "root", None, "Root");
    thread(&db, "child", Some("root"), "");
    path(&db, "root", &["u:1", "a:1", "u:2", "a:2", "u:3", "a:3"]);
    path(
        &db,
        "child",
        &["u:1", "a:1", "u:2", "a:2", "u:x", "a:x", "u:y"],
    );
    let value = read(&db, "root");
    assert_eq!(value["root_thread_id"], "root");
    let root = find(&value, "root");
    assert_eq!(root["state"], "current");
    assert!(root["divergence"].is_null());
    assert_eq!(root["size"]["path_nodes"], 6);
    assert_eq!(root["size"]["bytes"], Value::Null);
    assert_eq!(root["tip"]["last_request"]["text"], "text of u:3");
    let child = find(&value, "child");
    assert_eq!(child["state"], "branch");
    assert_eq!(child["parent_thread_id"], "root");
    assert_eq!(child["divergence"]["node_id"], "a:2");
    assert_eq!(child["divergence"]["ordinal"], 3);
    assert_eq!(child["divergence"]["parent_continues"], true);
    assert_eq!(child["divergence"]["request"]["text"], "text of u:2");
    assert_eq!(child["size"]["nodes_after_divergence"], 3);
    assert_eq!(child["tip"]["last_request"]["node_id"], "u:y");
    assert!(child["title"].is_null());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn rewound_parent_is_a_prefix_so_the_child_extends_it() {
    let db = db();
    thread(&db, "t", None, "T");
    thread(&db, "cut", Some("t"), "T");
    path(&db, "t", &["u:1", "a:1"]);
    path(&db, "cut", &["u:1", "a:1", "u:2", "a:2"]);
    let value = read(&db, "t");
    let cut = find(&value, "cut");
    assert_eq!(cut["divergence"]["node_id"], "a:1");
    assert_eq!(cut["divergence"]["parent_continues"], false);
    assert_eq!(cut["size"]["nodes_after_divergence"], 2);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn nested_forks_and_ancestors_are_found_from_any_member() {
    let db = db();
    thread(&db, "r", None, "R");
    thread(&db, "c", Some("r"), "C");
    thread(&db, "g", Some("c"), "G");
    thread(&db, "s", Some("r"), "S");
    path(&db, "r", &["u:1", "a:1", "u:2", "a:2"]);
    path(&db, "c", &["u:1", "a:1", "u:c", "a:c", "u:c2", "a:c2"]);
    path(&db, "g", &["u:1", "a:1", "u:c", "a:c", "u:g", "a:g"]);
    path(&db, "s", &["u:1", "a:1", "u:2", "a:2", "u:s"]);
    let from_grandchild = read(&db, "g");
    assert_eq!(from_grandchild["root_thread_id"], "r");
    assert_eq!(from_grandchild["family_threads"], 4);
    assert_eq!(find(&from_grandchild, "g")["state"], "current");
    assert_eq!(find(&from_grandchild, "c")["state"], "ancestor");
    assert_eq!(find(&from_grandchild, "r")["state"], "ancestor");
    assert_eq!(find(&from_grandchild, "s")["state"], "branch");
    assert_eq!(find(&from_grandchild, "g")["depth"], 2);
    assert_eq!(find(&from_grandchild, "g")["divergence"]["node_id"], "a:c");
    assert_eq!(find(&from_grandchild, "c")["divergence"]["node_id"], "a:1");
    assert_eq!(find(&from_grandchild, "s")["divergence"]["node_id"], "a:2");
    // The chain comes first, so a parent always precedes its children.
    let order: Vec<&str> = from_grandchild["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["thread_id"].as_str().unwrap())
        .collect();
    assert_eq!(&order[..3], ["r", "c", "g"]);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn branch_kind_is_reported_only_from_persisted_creation_facts() {
    let db = db();
    thread(&db, "root", None, "Root");
    thread(&db, "fork", Some("root"), "Fork");
    thread(&db, "rewind", Some("root"), "Rewind");
    thread(&db, "legacy", Some("root"), "Legacy");
    db.execute("UPDATE thread SET branch_kind='fork' WHERE id='fork'", [])
        .unwrap();
    db.execute(
        "UPDATE thread SET branch_kind='rewind' WHERE id='rewind'",
        [],
    )
    .unwrap();
    let value = read(&db, "root");
    assert_eq!(find(&value, "root")["branch_kind"], "unknown");
    assert_eq!(find(&value, "root")["parent_thread_id"], Value::Null);
    assert_eq!(find(&value, "fork")["branch_kind"], "fork");
    assert_eq!(find(&value, "rewind")["branch_kind"], "rewind");
    assert_eq!(find(&value, "legacy")["branch_kind"], "unknown");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn deleted_parent_roots_its_own_family_and_deleted_children_are_skipped() {
    let db = db();
    thread(&db, "gone", None, "Gone");
    thread(&db, "orphan", Some("gone"), "Orphan");
    thread(&db, "kid", Some("orphan"), "Kid");
    thread(&db, "dead", Some("orphan"), "Dead");
    path(&db, "orphan", &["u:1", "a:1"]);
    path(&db, "kid", &["u:1", "a:1", "u:k"]);
    path(&db, "dead", &["u:1", "a:1", "u:d"]);
    db.execute(
        "UPDATE thread SET deleted_at='x' WHERE id IN ('gone','dead')",
        [],
    )
    .unwrap();
    // The deletion writer forgets their divergence rows in the same change.
    for gone in ["gone", "dead"] {
        crate::history::divergence::forget(&db, gone).unwrap();
    }
    let value = read(&db, "kid");
    assert_eq!(value["root_thread_id"], "orphan");
    assert_eq!(value["root_parent_unavailable"], true);
    assert_eq!(value["family_threads"], 2);
    let orphan = find(&value, "orphan");
    assert!(orphan["parent_thread_id"].is_null());
    assert!(orphan["divergence"].is_null());
    assert!(
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["thread_id"] != "dead")
    );
    assert_eq!(
        read_branches(&db, "gone", &args(50, None))
            .unwrap_err()
            .code,
        ErrorCode::ThreadNotFound
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn paths_with_no_shared_node_report_why_there_is_no_divergence() {
    let db = db();
    thread(&db, "p", None, "P");
    thread(&db, "c", Some("p"), "C");
    path(&db, "p", &["u:1", "a:1"]);
    path(&db, "c", &["u:9", "a:9"]);
    let value = read(&db, "p");
    let c = find(&value, "c");
    assert!(c["divergence"].is_null());
    assert_eq!(c["divergence_unknown"], "no_shared_prefix");
    assert_eq!(c["size"]["path_nodes"], 2);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn state_flags_show_running_and_pruned_originals() {
    let db = db();
    thread(&db, "p", None, "P");
    thread(&db, "c", Some("p"), "C");
    path(&db, "p", &["u:1", "a:1"]);
    path(&db, "c", &["u:1", "a:1", "u:2"]);
    db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('r','c','live','2026-11-01T00:00:00Z')", []).unwrap();
    db.execute("INSERT INTO replacement(id,output_node_id,input_key,format_version,prompt_version,state,created_at)VALUES('rep','a:1','k','1','1','pruned','2026-11-01T00:00:00Z')", []).unwrap();
    db.execute(
        "INSERT INTO thread_replacement(thread_id,replacement_id,pruned)VALUES('p','rep',1)",
        [],
    )
    .unwrap();
    let value = read(&db, "p");
    assert_eq!(find(&value, "c")["running"], true);
    assert_eq!(find(&value, "p")["running"], false);
    assert_eq!(find(&value, "p")["pruned_originals"], true);
    assert_eq!(find(&value, "c")["pruned_originals"], false);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn excerpts_are_single_line_bounded_and_skip_oversized_or_collected_payloads() {
    let db = db();
    thread(&db, "t", None, "T");
    path(&db, "t", &["u:1", "a:1"]);
    let long = format!("line one\nline two {}", "x".repeat(400));
    node(&db, "u:long", "user", "2026-11-01T01:00:00Z", &long);
    db.execute(
        "INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('t',2,'u:long')",
        [],
    )
    .unwrap();
    let value = read(&db, "t");
    let request = &find(&value, "t")["tip"]["last_request"];
    let text = request["text"].as_str().unwrap();
    assert!(text.starts_with("line one line two xxx"));
    assert_eq!(text.chars().count(), EXCERPT_CHARS);
    assert_eq!(request["truncated"], true);
    db.execute("UPDATE node SET payload_json=NULL WHERE id='u:long'", [])
        .unwrap();
    let value = read(&db, "t");
    let request = &find(&value, "t")["tip"]["last_request"];
    assert_eq!(request["node_id"], "u:long");
    assert!(request["text"].is_null());
    db.execute(
        "UPDATE node SET payload_json='{}',payload_bytes=?1 WHERE id='u:long'",
        [PAYLOAD_BYTES + 1],
    )
    .unwrap();
    assert!(find(&read(&db, "t"), "t")["tip"]["last_request"]["text"].is_null());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn last_request_search_stops_after_the_scan_bound() {
    let db = db();
    thread(&db, "t", None, "T");
    let mut nodes = vec!["u:first".to_owned()];
    nodes.extend((0..SCAN_ROWS + 5).map(|i| format!("a:{i}")));
    let refs: Vec<&str> = nodes.iter().map(String::as_str).collect();
    path(&db, "t", &refs);
    let value = read(&db, "t");
    assert!(find(&value, "t")["tip"]["last_request"].is_null());
    assert_eq!(find(&value, "t")["size"]["path_nodes"], SCAN_ROWS + 6);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn pages_are_bounded_stable_and_expire_when_the_tree_changes() {
    let db = db();
    thread(&db, "r", None, "R");
    path(&db, "r", &["u:1", "a:1"]);
    for i in 0..5 {
        let id = format!("c{i}");
        thread(&db, &id, Some("r"), &id);
        path(&db, &id, &["u:1", "a:1", &format!("u:{id}")]);
    }
    let first = read_branches(&db, "r", &args(2, None)).unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    assert_eq!(first["family_threads"], 6);
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let second = read_branches(&db, "r", &args(2, Some(cursor.clone()))).unwrap();
    let third = read_branches(
        &db,
        "r",
        &args(2, second["next_cursor"].as_str().map(str::to_owned)),
    )
    .unwrap();
    assert!(third["next_cursor"].is_null());
    let all: Vec<&str> = [&first, &second, &third]
        .iter()
        .flat_map(|page| page["items"].as_array().unwrap())
        .map(|i| i["thread_id"].as_str().unwrap())
        .collect();
    assert_eq!(all, ["r", "c0", "c1", "c2", "c3", "c4"]);
    // A different Thread cannot reuse the cursor, and a changed tree expires it.
    assert_eq!(
        read_branches(&db, "c0", &args(2, Some(cursor.clone())))
            .unwrap_err()
            .code,
        ErrorCode::CursorExpired
    );
    // An append in any Thread bumps root_revision but does not change the tree.
    db.execute(
        "UPDATE app_meta SET value='1' WHERE key='root_revision'",
        [],
    )
    .unwrap();
    path_extend(&db, "c4", "u:later");
    assert!(read_branches(&db, "r", &args(2, Some(cursor.clone()))).is_ok());
    // A created Thread changes the tree and expires the cursor.
    thread(&db, "c5", Some("r"), "c5");
    assert_eq!(
        read_branches(&db, "r", &args(2, Some(cursor)))
            .unwrap_err()
            .code,
        ErrorCode::CursorExpired
    );
    assert_eq!(
        read_branches(&db, "r", &args(0, None)).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        read_branches(&db, "r", &args(MAX_LIST_LIMIT + 1, None))
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn a_wide_family_is_capped_but_keeps_the_requested_thread_and_its_ancestors() {
    let db = db();
    thread(&db, "r", None, "R");
    path(&db, "r", &["u:1"]);
    for i in 0..FAMILY_LIMIT + 20 {
        let id = format!("c{i:04}");
        thread(&db, &id, Some("r"), "");
    }
    // The last (in id order) child is beyond the cap yet must stay listed.
    thread(&db, "zz", Some("r"), "");
    thread(&db, "zz-child", Some("zz"), "");
    let value = read(&db, "zz-child");
    assert_eq!(value["family_truncated"], true);
    assert_eq!(value["family_threads"], FAMILY_LIMIT);
    let ids: Vec<&str> = value["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["thread_id"].as_str().unwrap())
        .collect();
    assert_eq!(&ids[..3], ["r", "zz", "zz-child"]);
    assert_eq!(value["limits"]["family_threads"], FAMILY_LIMIT);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn a_deep_chain_stops_following_ancestors_at_the_bound() {
    let db = db();
    let mut parent: Option<String> = None;
    for i in 0..ANCESTOR_LIMIT + 8 {
        let id = format!("d{i:03}");
        thread(&db, &id, parent.as_deref(), "");
        parent = Some(id);
    }
    let deepest = parent.unwrap();
    let value = read(&db, &deepest);
    assert_eq!(value["ancestors_truncated"], true);
    assert_eq!(value["family_threads"], ANCESTOR_LIMIT + 1);
    assert_eq!(find(&value, &deepest)["state"], "current");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn cyclic_parents_terminate() {
    let db = db();
    db.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    thread(&db, "a", Some("b"), "A");
    thread(&db, "b", Some("a"), "B");
    let value = read(&db, "a");
    assert!(value["family_threads"].as_u64().unwrap() <= 2);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn markers_group_alternatives_per_divergence_point_and_follow_the_viewed_lineage() {
    let db = db();
    thread(&db, "r", None, "R");
    thread(&db, "c", Some("r"), "C");
    thread(&db, "d", Some("r"), "D");
    path(&db, "r", &["u:1", "a:1", "u:2", "a:2"]);
    path(&db, "c", &["u:1", "a:1", "u:c", "a:c"]);
    path(&db, "d", &["u:1", "a:1", "u:d", "a:d"]);
    let nodes = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let on_r = markers(&db, "r", &nodes(&["u:1", "a:1", "u:2"])).unwrap();
    assert_eq!(on_r.len(), 1);
    assert_eq!(on_r[0].anchor_node_id, "a:1");
    assert_eq!(on_r[0].alternatives.len(), 3);
    let followed = &on_r[0].alternatives[on_r[0].current];
    assert_eq!(followed.thread_id, "r");
    assert_eq!(followed.excerpt.as_deref(), Some("text of u:2"));
    let on_c = markers(&db, "c", &nodes(&["u:1", "a:1", "u:c"])).unwrap();
    assert_eq!(on_c[0].alternatives[on_c[0].current].thread_id, "c");
    // Only anchors on the loaded page get a marker.
    assert!(markers(&db, "c", &nodes(&["u:c"])).unwrap().is_empty());
    // A Thread with no relatives reads nothing further.
    thread(&db, "lonely", None, "L");
    path(&db, "lonely", &["u:1", "a:1"]);
    assert!(markers(&db, "lonely", &nodes(&["a:1"])).unwrap().is_empty());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn a_rewound_thread_shows_itself_ending_at_the_point_and_the_cut_part() {
    let db = db();
    thread(&db, "t", None, "T");
    thread(&db, "cut", Some("t"), "T");
    path(&db, "t", &["u:1", "a:1"]);
    path(&db, "cut", &["u:1", "a:1", "u:2", "a:2"]);
    let marks = markers(&db, "t", &["a:1".to_string()]).unwrap();
    assert_eq!(marks.len(), 1);
    let ids: Vec<&str> = marks[0]
        .alternatives
        .iter()
        .map(|a| a.thread_id.as_str())
        .collect();
    // The Thread that ends here sorts before the part that continues.
    assert_eq!(ids, ["t", "cut"]);
    assert_eq!(marks[0].current, 0);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn divergence_marks_the_last_shared_node_while_the_parent_continues() {
    let db = db();
    thread(&db, "p", None, "P");
    thread(&db, "c", Some("p"), "C");
    path(&db, "p", &["shared-start", "shared-end", "parent"]);
    path(&db, "c", &["shared-start", "shared-end", "child"]);
    let value = read(&db, "p");
    assert_eq!(find(&value, "c")["divergence"]["ordinal"], 1);
    assert_eq!(find(&value, "c")["divergence"]["parent_continues"], true);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn the_followed_alternative_shows_the_viewed_threads_own_last_request() {
    let db = db();
    thread(&db, "p", None, "P");
    thread(&db, "s", Some("p"), "S");
    thread(&db, "t", Some("p"), "T");
    path(&db, "p", &["u:1", "a:1", "u:2", "a:2", "u:p-late"]);
    path(&db, "s", &["u:1", "a:1", "u:s", "a:s"]);
    path(&db, "t", &["u:1", "a:1", "u:2", "a:2", "u:t-own"]);
    let marks = markers(&db, "t", &["a:1".to_string(), "a:2".to_string()]).unwrap();
    let first = marks.iter().find(|m| m.anchor_node_id == "a:1").unwrap();
    // At a:1 P and S diverge; T follows P's shared prefix, so P is the followed alternative.
    let followed = &first.alternatives[first.current];
    assert_eq!(followed.thread_id, "p");
    assert_eq!(followed.excerpt.as_deref(), Some("text of u:t-own"));
    let other = first
        .alternatives
        .iter()
        .find(|a| a.thread_id == "s")
        .unwrap();
    assert_eq!(other.excerpt.as_deref(), Some("text of u:s"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn markers_ignore_points_that_are_not_on_the_page() {
    let db = db();
    thread(&db, "r", None, "R");
    thread(&db, "c", Some("r"), "C");
    path(&db, "r", &["u:1", "a:1", "u:2"]);
    path(&db, "c", &["u:1", "a:1", "u:c"]);
    // Markers project identity and excerpt only; no Run or family item is read.
    db.execute_batch("DROP TABLE run").unwrap();
    assert!(markers(&db, "r", &["u:2".to_string()]).unwrap().is_empty());
    assert_eq!(markers(&db, "r", &["a:1".to_string()]).unwrap().len(), 1);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn one_marker_per_anchor_comes_from_the_nearest_lineage_owner() {
    let db = db();
    thread(&db, "p", None, "P");
    thread(&db, "v", Some("p"), "V");
    thread(&db, "w", Some("v"), "W");
    path(&db, "p", &["u:1", "a:1", "u:p"]);
    path(&db, "v", &["u:1", "a:1", "u:v"]);
    path(&db, "w", &["u:1", "a:1", "u:w"]);
    // At a:1 V has an inherited group (P and V) and a direct one (V and W);
    // the presentation keeps one marker per anchor, the nearest owner's.
    let marks = markers(&db, "v", &["a:1".to_string()]).unwrap();
    assert_eq!(marks.len(), 1);
    let ids: Vec<&str> = marks[0]
        .alternatives
        .iter()
        .map(|a| a.thread_id.as_str())
        .collect();
    assert_eq!(ids, ["v", "w"]);
    assert_eq!(marks[0].alternatives[marks[0].current].thread_id, "v");
    // The parent's view of the same anchor is its own group.
    let on_p = markers(&db, "p", &["a:1".to_string()]).unwrap();
    assert_eq!(on_p.len(), 1);
    assert!(on_p[0].alternatives.iter().all(|a| a.thread_id != "w"));
    // When the nearest group does not fit the inline bound the anchor has no
    // marker; the inherited group is not shown in its place.
    for i in 0..INLINE_MARKER_THREADS {
        let id = format!("x{i}");
        thread(&db, &id, Some("v"), "X");
        let tip = format!("u:{id}");
        path(&db, &id, &["u:1", "a:1", tip.as_str()]);
    }
    assert!(markers(&db, "v", &["a:1".to_string()]).unwrap().is_empty());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn nearer_lineage_group_wins_over_a_farther_off_lineage_fork() {
    let db = db();
    thread(&db, "root", None, "Root");
    thread(&db, "near", Some("root"), "Near");
    thread(&db, "view", Some("near"), "View");
    thread(&db, "side", Some("root"), "Side");
    path(&db, "root", &["u:1", "a:1", "u:shared", "a:root"]);
    path(&db, "near", &["u:1", "a:1", "u:shared", "a:near"]);
    path(&db, "view", &["u:1", "a:1", "u:view"]);
    path(&db, "side", &["u:1", "a:1", "u:side"]);

    // The former family walk found Near's group through View on the chain,
    // then overwrote it with Root's group through the off-chain Side fork.
    let root_marks = markers(&db, "root", &["a:1".into()]).unwrap();
    let [root_mark] = root_marks.as_slice() else {
        panic!("expected Root's group at a:1: {root_marks:?}");
    };
    assert_eq!(
        root_mark
            .alternatives
            .iter()
            .map(|a| a.thread_id.as_str())
            .collect::<Vec<_>>(),
        ["root", "side"]
    );
    let marks = markers(&db, "view", &["a:1".into()]).unwrap();
    let [mark] = marks.as_slice() else {
        panic!("expected one group at a:1: {marks:?}");
    };
    assert_eq!(mark.anchor_node_id, "a:1");
    assert_eq!(
        mark.alternatives
            .iter()
            .map(|a| a.thread_id.as_str())
            .collect::<Vec<_>>(),
        ["near", "view"]
    );
    assert_eq!(mark.alternatives[mark.current].thread_id, "view");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn mark_range_uses_the_exact_encoded_reply_budget() {
    use crate::protocol::{MAX_FRAME_BYTES, Response};

    let db = db();
    thread(&db, "root", None, "Root");
    thread(&db, "first", Some("root"), "First");
    thread(&db, "second", Some("root"), "Second");
    let (_, _, _, revision) = live_thread(&db, "root").unwrap().unwrap();
    let operation = "reply:\"";
    let reply = |anchor: &str| {
        json!({"status":"current", "thread_id":"root", "revision":revision, "marks":[
            {"ordinal":0,"node_id":"a","alternatives_count":1,"role":"child"},
            {"ordinal":1,"node_id":anchor,"alternatives_count":1,"role":"child"}
        ]})
    };
    let base = serde_json::to_vec(&Response::success(operation, reply("")))
        .unwrap()
        .len();
    let room = MAX_FRAME_BYTES - base;
    let anchor = "\u{0001}".repeat(room / 6) + &"x".repeat(room % 6);
    // Seed the saved divergence rows, independent of how paths were imported.
    db.execute(
        "INSERT INTO thread_divergence(thread_id,parent_thread_id,node_id,ordinal)
         VALUES('first','root','a',0),('second','root',?1,1)",
        [&anchor],
    )
    .unwrap();
    let range = BranchMarkRange {
        first_ordinal: 0,
        last_ordinal: 1,
    };
    let result = page_marks(&db, "root", revision, &range, operation).unwrap();
    assert_eq!(result, reply(&anchor));
    assert_eq!(
        serde_json::to_vec(&Response::success(operation, result))
            .unwrap()
            .len(),
        MAX_FRAME_BYTES
    );
    assert_eq!(
        page_marks(&db, "root", revision, &range, "reply:\"x")
            .unwrap_err()
            .code,
        ErrorCode::InputLimit
    );
}
