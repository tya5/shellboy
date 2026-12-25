//! #767: whether a Run is kept is read when the staged capture is consumed, from the
//! final state, so a Turn that enters `recovery_wait` after the capture is not recorded
//! as stopped.
use super::*;
use crate::app::DataOwner;

const SEED: &str = r#"INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','.','','fixture','fixture','old');
    INSERT INTO run(id,thread_id,state,created_at) VALUES('kept-run','t','live','old');
    INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('kept-turn','t','kept-run','running','old');
    INSERT INTO node(id,turn_id,kind,created_at,payload_json) VALUES('kept-message','kept-turn','user','old','{}');
    INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,path_admission)
        VALUES('kept-receipt','kept-receipt','null','t','kept-message','kept-run','kept-turn','accepted','old','admitted');"#;

/// The driver's failure commits the wait after the capture and before the drain.
const ENTER_WAIT: &str = "UPDATE turn SET state='recovery_wait',recovery_reason_json='{\"code\":\"provider_error\"}' WHERE id='kept-turn'";

fn states(db: &Connection) -> (String, String, String) {
    db.query_row(
        "SELECT r.state,u.state,c.state FROM run r JOIN turn u ON u.run_id=r.id JOIN receipt c ON c.run_id=r.id WHERE r.id='kept-run'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .unwrap()
}

/// Saved interruption events and nodes that name the Run, and staged captures left.
fn recorded(db: &Connection) -> (i64, i64, i64) {
    db.query_row(
        "SELECT (SELECT count(*) FROM event WHERE kind='context_changed' AND instr(payload_ref_json,'kept-run')>0),
                (SELECT count(*) FROM node WHERE kind IN ('interruption_context','interruption_details') AND instr(payload_json,'kept-run')>0),
                (SELECT count(*) FROM event WHERE json_extract(payload_ref_json,'$.kind')='interruption_capture_header')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .unwrap()
}

#[test]
fn a_wait_entered_after_the_shutdown_capture_is_kept_and_not_recorded_as_stopped() {
    for enters_wait in [true, false] {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(SEED).unwrap();
        let tx = db.transaction().unwrap();
        capture_interrupted_context(&tx, "capture", "app_shutdown", "shutdown").unwrap();
        if enters_wait {
            tx.execute(ENTER_WAIT, []).unwrap();
        }
        consume_staged_captures(&tx, "t", "drained").unwrap();
        crate::control::state::finish_drained_shutdown(&tx).unwrap();
        if enters_wait {
            assert_eq!(
                states(&tx),
                ("live".into(), "recovery_wait".into(), "accepted".into())
            );
            assert_eq!(recorded(&tx), (0, 0, 0), "nothing else ended: no event");
        } else {
            assert_eq!(states(&tx).0, "stopped");
            let (events, nodes, staged) = recorded(&tx);
            assert_eq!((events, staged), (1, 0), "the stopped Run is recorded");
            assert!(nodes > 0);
        }
    }
}

#[tokio::test]
async fn a_crash_after_staging_keeps_a_wait_entered_after_the_capture() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let open = || {
        DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path().into(),
        )
    };
    let owner = open().await.unwrap();
    owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            tx.execute_batch(SEED)?;
            capture_interrupted_context(&tx, "capture", "app_shutdown", "shutdown")?;
            tx.execute(ENTER_WAIT, [])?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    // The owner dies here: no drain, no consumption. Startup finds the staged capture.
    owner.shutdown().await.unwrap();
    let owner = open().await.unwrap();
    owner
        .db
        .call(|db| {
            assert_eq!(
                states(db),
                ("live".into(), "recovery_wait".into(), "accepted".into())
            );
            assert_eq!(recorded(db), (0, 0, 0));
            Ok(())
        })
        .await
        .unwrap();
    owner.shutdown().await.unwrap();
}
