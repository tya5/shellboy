//! Dedicated attachment provenance is adopted only between complete tool groups.
use crate::protocol::{ApiError, ErrorCode};
use rusqlite::{Transaction, params};

// Held inputs keep their original Run assignment. Explicit retry resumes the
// same live Run; a new Run must neither inherit nor wait on an old held source.
const ELIGIBLE_PENDING: &str = "d.status IN ('accepted','held') AND ((d.status='accepted' AND d.target_run_id IS NULL) OR EXISTS(SELECT 1 FROM run r WHERE r.id=d.target_run_id AND r.thread_id=d.thread_id AND r.state='live')) AND NOT EXISTS(SELECT 1 FROM run origin_run WHERE d.status='held' AND json_extract(d.origin_json,'$.kind')='shell' AND origin_run.id=json_extract(d.origin_json,'$.run_id') AND origin_run.state NOT IN ('live','stopping') AND NOT EXISTS(SELECT 1 FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id JOIN tool_group g ON g.id=c.group_id WHERE s.id=json_extract(d.origin_json,'$.execution_id') AND g.state='completed'))";

/// Freeze both destinations and operations produced by a stopping Run.
pub fn hold_run_tx(tx: &Transaction<'_>, run: &str) -> Result<(), ApiError> {
    hold_run_with_outputs(tx, run, &mut Default::default())
}

pub(super) fn hold_run_with_outputs(
    tx: &Transaction<'_>,
    run: &str,
    outputs: &mut super::outputs::Batch,
) -> Result<(), ApiError> {
    let mut stmt = tx.prepare("UPDATE attachment_delivery SET status='held' WHERE status='accepted' AND (target_run_id=?1 OR (json_extract(origin_json,'$.kind')='shell' AND json_extract(origin_json,'$.run_id')=?1)) RETURNING thread_id,node_id").map_err(sql)?;
    let mut rows = stmt.query([run]).map_err(sql)?;
    while let Some(row) = rows.next().map_err(sql)? {
        let thread: String = row.get(0).map_err(sql)?;
        let node: String = row.get(1).map_err(sql)?;
        outputs.source(tx, &thread, &node).map_err(sql)?;
    }
    Ok(())
}

// Match the authenticated execution and its owner, rather than trusting only
// a group-like identifier in origin JSON.
const INTERRUPTED_GROUP_DELIVERY: &str = "d.status IN ('accepted','held') AND json_extract(d.origin_json,'$.kind')='shell' AND EXISTS(SELECT 1 FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id WHERE c.group_id=?1 AND s.id=json_extract(d.origin_json,'$.execution_id') AND s.owner_run_id=json_extract(d.origin_json,'$.run_id'))";

/// A repaired group must not make previously unadopted side effects eligible.
/// Source nodes/files and already-applied deliveries remain unchanged.
pub(crate) fn cancel_interrupted_group_tx(
    tx: &Transaction<'_>,
    group: &str,
    at: &str,
) -> Result<usize, ApiError> {
    tx.execute(
        &format!("UPDATE thread SET revision=revision+1,selection_revision=selection_revision+1,updated_at=?2 WHERE id IN (SELECT d.thread_id FROM attachment_delivery d WHERE {INTERRUPTED_GROUP_DELIVERY})"),
        params![group, at],
    ).map_err(sql)?;
    let changed = tx.execute(
        &format!("UPDATE attachment_delivery AS d SET status='cancelled' WHERE {INTERRUPTED_GROUP_DELIVERY}"),
        [group],
    ).map_err(sql)?;
    if changed > 0 {
        tx.execute(
            "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
            [],
        )
        .map_err(sql)?;
    }
    Ok(changed)
}

pub fn has_pending_tx(tx: &Transaction<'_>, thread: &str) -> Result<bool, ApiError> {
    tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM attachment_delivery d WHERE d.thread_id=?1 AND {ELIGIBLE_PENDING})"),[thread],|r|r.get(0)).map_err(sql)
}

/// Append immutable accepted attachment source nodes to this Thread's selected
/// path. The caller serializes this with Turn/model admission in its transaction.
#[allow(dead_code)] // Fixtures and immediate registration can discard these effects.
pub fn apply_pending_tx(tx: &Transaction<'_>, thread: &str, now: &str) -> Result<usize, ApiError> {
    apply_pending_with_outputs(tx, thread, None, now, &mut Default::default())
}

pub(super) fn apply_pending_with_outputs(
    tx: &Transaction<'_>,
    thread: &str,
    source: Option<super::message_delivery::AdmittingRun<'_>>,
    now: &str,
    outputs: &mut super::outputs::Batch,
) -> Result<usize, ApiError> {
    let blocked:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM run r LEFT JOIN turn u ON u.run_id=r.id WHERE r.thread_id=?1 AND (r.state='stopping' OR (r.state='live' AND u.state='recovery_wait'))) OR EXISTS(SELECT 1 FROM model_attempt a JOIN turn u ON u.id=a.turn_id WHERE u.thread_id=?1 AND a.state IN ('preparing','inflight')) OR EXISTS(SELECT 1 FROM tool_group g JOIN turn u ON u.id=g.turn_id WHERE u.thread_id=?1 AND g.state<>'completed' AND u.state IN ('preparing','running','waiting'))",[thread],|r|r.get(0)).map_err(sql)?;
    if blocked {
        return Ok(0);
    }
    let nodes:Vec<String>=tx.prepare(&format!("SELECT d.node_id FROM attachment_delivery d WHERE d.thread_id=?1 AND {ELIGIBLE_PENDING} ORDER BY d.rowid")).map_err(sql)?.query_map([thread],|r|r.get(0)).map_err(sql)?.collect::<rusqlite::Result<_>>().map_err(sql)?;
    let mut boundary_nodes = Vec::new();
    let mut selected_attachments = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for node in nodes {
        // A shell can target another Thread. Its source group must be complete
        // too, even when the destination Thread is currently idle.
        let origin_pending:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM attachment_delivery d WHERE d.node_id=?1 AND d.thread_id=?2 AND json_extract(d.origin_json,'$.kind')='shell' AND NOT EXISTS(SELECT 1 FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id JOIN tool_group g ON g.id=c.group_id WHERE s.id=json_extract(d.origin_json,'$.execution_id') AND s.owner_run_id=json_extract(d.origin_json,'$.run_id') AND g.state='completed'))",params![node,thread],|r|r.get(0)).map_err(sql)?;
        if origin_pending {
            break;
        }
        let valid_source: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM node WHERE id=?1 AND deleted_reason IS NULL AND payload_json IS NOT NULL)",
                [&node],
                |row| row.get(0),
            )
            .map_err(sql)?;
        if !valid_source {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Pending attachment provenance is missing",
            ));
        }
        // Collect the eligible prefix, but append it once so staged human duties
        // can be merged before any message/attachment node becomes selected.
        let earlier:Vec<String>=tx.prepare(concat!("SELECT r.message_node_id FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE r.target_thread_id=?1 AND r.state='accepted' AND (?3 OR (json_extract(r.result_json,'$.expect_reply') IS NOT 1 AND json_extract(r.result_json,'$.reply_to') IS NULL)) AND ", super::reply::excludes_deleted_asker!(), " AND n.rowid<(SELECT rowid FROM node WHERE id=?2) AND NOT EXISTS(SELECT 1 FROM thread_path p WHERE p.thread_id=?1 AND p.node_id=n.id) ORDER BY n.rowid")).map_err(sql)?.query_map(params![thread,node,source.is_some()],|r|r.get(0)).map_err(sql)?.collect::<rusqlite::Result<_>>().map_err(sql)?;
        for message in earlier {
            if seen.insert(message.clone()) {
                boundary_nodes.push(message);
            }
        }
        if seen.insert(node.clone()) {
            boundary_nodes.push(node.clone());
        }
        selected_attachments.push(node);
    }
    if selected_attachments.is_empty() {
        return Ok(0);
    }
    let revision: i64 = tx
        .query_row(
            "SELECT selection_revision FROM thread WHERE id=?1 AND deleted_at IS NULL",
            [thread],
            |r| r.get(0),
        )
        .map_err(sql)?;
    let plan = super::message_delivery::plan_admission_tx(tx, thread, &boundary_nodes, now)
        .map_err(sql)?;
    super::message_delivery::append_admission_plan_tx(
        tx,
        thread,
        revision as u64,
        source,
        &plan,
        now,
    )
    .map_err(crate::app::storage_error)?;
    let mut applied = 0;
    for node in &selected_attachments {
        if !plan.admitted_callers.contains(node) {
            continue;
        }
        let changed = tx.execute(
            "UPDATE attachment_delivery SET status='applied' WHERE node_id=?1 AND thread_id=?2 AND status IN ('accepted','held')",
            params![node, thread],
        ).map_err(sql)?;
        if changed > 0 {
            outputs.source(tx, thread, node).map_err(sql)?;
            applied += changed;
        }
    }
    Ok(applied)
}
fn sql(error: rusqlite::Error) -> ApiError {
    crate::storage::save_error(error.to_string())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod interruption_tests {
    use super::*;

    #[test]
    fn idle_attachment_does_not_admit_a_waiting_request() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
              VALUES('t','/','','p','m','0');
            INSERT INTO node(id,kind,created_at,payload_json)
              VALUES('ask','user','1','{}'),('attachment','user','2','{}');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json)
              VALUES('ask','ask','{"kind":"human"}','t','ask','accepted','unadmitted','1','{"expect_reply":true,"reply":{"state":"pending"}}');
            INSERT INTO attachment_delivery(node_id,thread_id,status,operation_id,origin_json,created_at)
              VALUES('attachment','t','accepted','attach','{"kind":"human"}','2');
        "#).unwrap();
        let tx = db.transaction().unwrap();
        assert_eq!(apply_pending_tx(&tx, "t", "3").unwrap(), 1);
        let mut select = tx
            .prepare("SELECT node_id FROM thread_path WHERE thread_id='t' ORDER BY ordinal")
            .unwrap();
        let path = select
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(path, ["attachment"]);
        let ask = tx.query_row(
            "SELECT state, path_admission,json_extract(result_json,'$.reply.owner_run_id') FROM receipt WHERE id='ask'",
            [], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,Option<String>>(2)?))
        ).unwrap();
        assert_eq!(ask, ("accepted".into(), "unadmitted".into(), None));
    }

    #[test]
    fn repair_cancels_only_unadopted_authenticated_group_sources_atomically() {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/','p','m','before');
            INSERT INTO run(id,thread_id,state,created_at,ended_at,stop_reason) VALUES('r','t','stopped','before','before',NULL);
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','stopped','before');
            INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed','{}','before');
            INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('g','a','u','running','before');
            INSERT INTO tool_call VALUES('g','c',0,'shell','{}','completed','s');
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at) VALUES('s','r','u','s','stopped','/','{}','UTF-8','UTF-8','closed','before');
        "#).unwrap();
        for (id, status, origin) in [
            (
                "accepted",
                "accepted",
                r#"{"kind":"shell","execution_id":"s","run_id":"r"}"#,
            ),
            (
                "held",
                "held",
                r#"{"kind":"shell","execution_id":"s","run_id":"r"}"#,
            ),
            (
                "applied",
                "applied",
                r#"{"kind":"shell","execution_id":"s","run_id":"r"}"#,
            ),
            ("external", "accepted", r#"{"kind":"external"}"#),
            (
                "foreign",
                "held",
                r#"{"kind":"shell","execution_id":"s","run_id":"other"}"#,
            ),
        ] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'attachment_source','before','{}')",[id]).unwrap();
            db.execute("INSERT INTO attachment_delivery(node_id,thread_id,status,operation_id,origin_json,created_at) VALUES(?1,'t',?2,?1,?3,'before')",params![id,status,origin]).unwrap();
        }
        {
            let tx = db.transaction().unwrap();
            assert_eq!(cancel_interrupted_group_tx(&tx, "g", "after").unwrap(), 2);
            // Transaction failure must preserve original eligibility and revision.
            tx.rollback().unwrap();
        }
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM attachment_delivery WHERE status='cancelled'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT selection_revision FROM thread WHERE id='t'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        let tx = db.transaction().unwrap();
        assert_eq!(cancel_interrupted_group_tx(&tx, "g", "after").unwrap(), 2);
        assert_eq!(cancel_interrupted_group_tx(&tx, "g", "again").unwrap(), 0);
        assert_eq!(
            tx.query_row(
                "SELECT selection_revision FROM thread WHERE id='t'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            tx.query_row(
                "SELECT value FROM app_meta WHERE key='root_revision'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "1"
        );
        assert_eq!(
            tx.query_row(
                "SELECT status FROM attachment_delivery WHERE node_id='applied'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            "applied"
        );
        assert_eq!(tx.query_row("SELECT count(*) FROM attachment_delivery WHERE node_id IN ('external','foreign') AND status IN ('accepted','held')",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(
            tx.query_row(
                "SELECT count(*) FROM node WHERE payload_json='{}'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            5
        );
        tx.commit().unwrap();
    }
}
