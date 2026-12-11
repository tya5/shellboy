use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

async fn clean_restart_recovery_steps(history: i64) -> u64 {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    owner.db.call(move |db| {
        db.execute_batch("CREATE TEMP TABLE fixture_ids(id TEXT PRIMARY KEY); BEGIN;")?;
        db.execute("INSERT INTO fixture_ids WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1) SELECT 'fixture-'||i FROM n", [history])?;
        db.execute_batch(r"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT id,'.','AGENTS.md','local','mock','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO run(id,thread_id,state,created_at,ended_at)
                SELECT id,id,'completed','2025-01-01T00:00:00Z','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)
                SELECT id,id,id,'completed','2025-01-01T00:00:00Z','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO node(id,turn_id,kind,created_at,payload_json)
                SELECT id,id,'user_message','2025-01-01T00:00:00Z','{}' FROM fixture_ids;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,path_admission)
                SELECT id,id,'{}',id,id,id,id,'applied','2025-01-01T00:00:00Z','admitted' FROM fixture_ids;
            INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)
                SELECT id,'context_changed','{}',id,'{}','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO schedule(id,thread_id,kind,enabled,cwd,command)
                SELECT id,id,'service',0,'.','never launched' FROM fixture_ids;
            INSERT INTO shell_execution(id,schedule_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,ended_at)
                SELECT id,id,id,'exited','.','{}','utf-8','utf-8','closed','2025-01-01T00:00:00Z','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO attachment_delivery(node_id,thread_id,target_run_id,status,operation_id,origin_json,created_at)
                SELECT id,id,id,'applied',id,'{}','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at,ended_at)
                SELECT id,id,'conversation',id,0,0,'local','mock',0,'completed','{}','2025-01-01T00:00:00Z','2025-01-01T00:00:00Z' FROM fixture_ids;
            INSERT INTO app_meta(key,value) SELECT 'compact.result.'||id,'{}' FROM fixture_ids;
            COMMIT; DROP TABLE fixture_ids;
        ")?;
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();

    // Open the closed fixture under the owner lock and observe the same SQLite
    // transaction startup executes. Measure VM work, including index walks;
    // output row counts alone would miss a scan that returns no matches.
    let lock = OwnerLock::acquire(&data).unwrap();
    assert!(
        lock.begin_session().unwrap(),
        "owner must have shut down cleanly"
    );
    let mut db = rusqlite::Connection::open(data.join("shellboy.db")).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON")
        .unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM receipt WHERE state='applied'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        history
    );
    let steps = Arc::new(AtomicU64::new(0));
    let observed = steps.clone();
    db.progress_handler(
        1,
        Some(move || {
            observed.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )
    .unwrap();
    let (report, _) = settle_interrupted_work(
        &mut db,
        "2025-01-02T00:00:00Z",
        true,
        |_, _| panic!("completed history is not a capture candidate"),
        || {},
    )
    .unwrap();
    db.progress_handler(0, None::<fn() -> bool>).unwrap();
    assert_eq!(report.repaired_groups, 0);
    assert!(report.failures.is_empty());
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM receipt WHERE state='applied'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        history
    );
    steps.load(Ordering::Relaxed)
}

#[tokio::test]
async fn clean_interrupted_work_does_not_walk_completed_history() {
    let small = clean_restart_recovery_steps(1).await;
    let large = clean_restart_recovery_steps(12_000).await;
    assert!(small > 0);
    // Leave room for constant overhead; walking even one of the growing sets fails.
    assert!(
        large <= small + 100,
        "interrupted_work SQLite steps: small={small}, large={large}"
    );
    eprintln!("interrupted_work SQLite steps: small={small}, large={large}");
}
