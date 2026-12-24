//! #757: an attempt that settles several delegated steps has one tool group
//! per step, each naming its call's node. A summary range or a Fork between
//! two such groups splits neither of them.
use crate::{history, protocol::ThreadForkArgs};
use rusqlite::{Connection, params};
use serde_json::json;

/// Two delegated steps of attempt `a`, as `settle_delegated_step` saves them:
/// step `s1` + result `r1` (group `g1`), then `s2` + `r2` (group `g2`).
fn two_steps_of_one_attempt() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','','/','','p','m','now');
        INSERT INTO run(id,thread_id,state,created_at)VALUES('run','t','completed','now');
        INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','run','completed','now');
        INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation','t','a','u',0,0,'p','m',0,'completed','{}','now');").unwrap();
    for (ordinal, (step, result, group, call)) in
        [("s1", "r1", "g1", "c1"), ("s2", "r2", "g2", "c2")]
            .into_iter()
            .enumerate()
    {
        let item = json!({"type":"function_call","call_id":call,"name":"Read","arguments":"{}"});
        history::append_node(
            &tx,
            "t",
            step,
            Some("u"),
            "assistant_response",
            &json!({"output":[item],"reasoning_epoch":0,"group_id":group,"delegated_step":true}),
            "now",
        )
        .unwrap();
        tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES('a',?1,'function_call','completed',?2,?3)", params![ordinal as i64, item.to_string(), step]).unwrap();
        tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at,call_owner_node_id)VALUES(?1,'a','u','completed','now',?2)", [group, step]).unwrap();
        tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES(?1,?2,0,'Read','{}','completed')", [group, call]).unwrap();
        history::append_node(&tx, "t", result, Some("u"), "tool_result", &json!({"item":{"type":"function_call_output","call_id":call,"output":"done"},"group_id":group}), "now").unwrap();
        tx.execute(
            "INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES(?1,?2,?3,'completed')",
            [group, call, result],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    db
}

#[test]
fn a_range_or_fork_between_two_delegated_groups_of_one_attempt_splits_neither() {
    let mut db = two_steps_of_one_attempt();
    let tx = db.transaction().unwrap();
    let at = |node: &str| -> i64 {
        tx.query_row(
            "SELECT ordinal FROM thread_path WHERE thread_id='t' AND node_id=?1",
            [node],
            |row| row.get(0),
        )
        .unwrap()
    };
    let (s1, r1, s2, r2) = (at("s1"), at("r1"), at("s2"), at("r2"));
    let splits =
        |start, end| super::gc_capture::native_tool_span_splits(&tx, "t", start, end).unwrap();
    assert!(!splits(s1, r1 + 1), "the first group alone");
    assert!(!splits(s2, r2 + 1), "the second group alone");
    assert!(splits(s1, r1), "a call without its result still splits");
    assert!(
        splits(r1, s2 + 1),
        "a range ending on the second call still splits"
    );
    let fork = |node: &str, child: &str| {
        history::fork_thread(
            &tx,
            &ThreadForkArgs {
                agents: None,
                thread_id: "t".into(),
                node_id: node.into(),
                cwd: None,
            },
            child,
            "now",
        )
    };
    fork("r1", "after-first").unwrap();
    assert!(fork("s2", "inside-second").is_err());
    fork("r2", "after-both").unwrap();
}
