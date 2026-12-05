use super::*;
use crate::app::DataOwner;
use rusqlite::StatementStatus;
use std::path::Path;

async fn open(root: &Path) -> DataOwner {
    DataOwner::start(
        Some(root.join("config.toml")),
        Some(root.join("data")),
        root.into(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn startup_finds_each_interrupted_source_and_only_its_threads() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let owner = open(root.path()).await;
    owner.db.call(|db| {
        let tx = db.transaction()?;
        tx.execute_batch(r#"
            WITH ids(id) AS (VALUES ('live'), ('turn'), ('group'), ('staged'), ('caller'),
                ('thread-wait'), ('run-wait'), ('turn-wait'), ('shell-wait'), ('ignored'), ('deleted'))
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
            SELECT id,'.','','fixture','fixture','before' FROM ids;
            UPDATE thread SET deleted_at='before' WHERE id='deleted';
            INSERT INTO run(id,thread_id,state,created_at) VALUES ('staged-run','staged','live','before');
        "#)?;
        capture_startup_interrupted_context(&tx, "before", &mut Default::default())?;
        tx.execute_batch(r#"
            UPDATE run SET state='stopped' WHERE id='staged-run';
            INSERT INTO run(id,thread_id,state,created_at) VALUES
                ('live-run','live','stopping','before'), ('turn-run','turn','stopped','before'),
                ('group-run','group','stopped','before'), ('wait-run','run-wait','stopped','before'),
                ('wait-turn-run','turn-wait','stopped','before'), ('wait-shell-run','shell-wait','stopped','before'),
                ('deleted-run','deleted','live','before');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES
                ('open-turn','turn','turn-run','waiting','before'), ('group-turn','group','group-run','stopped','before'),
                ('wait-turn','turn-wait','wait-turn-run','stopped','before'), ('shell-turn','shell-wait','wait-shell-run','stopped','before');
            INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)
                VALUES ('conversation','group','group-attempt','group-turn',0,0,'fixture','fixture',0,'completed','{}','before');
            INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)
                VALUES ('pending-group','group-attempt','group-turn','running','before');
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                VALUES ('wait-shell','wait-shell-run','shell-turn','wait-shell','stopped','.','{}','UTF-8','UTF-8','closed','before');
            INSERT INTO app_meta(key,value) VALUES
                ('wait.pending.caller','{"operation_id":"caller","caller":{"thread_id":"caller"},"conditions":[{"thread_ids":["ignored"]}]}'),
                ('wait.pending.external','{"operation_id":"external","caller":null,"conditions":[{"thread_ids":["thread-wait","missing","deleted"]},{"run_id":"wait-run"},{"turn_id":"wait-turn"},{"execution_id":"wait-shell"}]}'),
                ('wait.pending/ignored','{"caller":{"thread_id":"ignored"}}');
        "#)?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
    let owner = open(root.path()).await;
    owner.db.call(|db| {
        let mut stmt = db.prepare("SELECT p.thread_id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE n.kind='interruption_context' ORDER BY p.thread_id")?;
        let actual = stmt.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(actual, ["caller", "group", "live", "run-wait", "shell-wait", "staged", "thread-wait", "turn", "turn-wait"]);
        assert!(staged_capture_threads(db)?.is_empty());
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn idle_history_does_not_increase_interruption_discovery_work() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let owner = open(root.path()).await;
    owner.db.call(|db| {
        fn steps(db: &Connection, sql: &str) -> rusqlite::Result<i32> {
            let mut stmt = db.prepare(sql)?;
            assert!(stmt.query([])?.next()?.is_none());
            assert_eq!(stmt.get_status(StatementStatus::FullscanStep), 0, "{sql}");
            Ok(stmt.get_status(StatementStatus::VmStep))
        }
        let queries = [THREADS_WITH_INTERRUPTED_WORK, STAGED_CAPTURE_THREADS];
        let baseline = queries.map(|sql| steps(db, sql).unwrap());
        db.execute_batch(r#"
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<4096)
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
            SELECT 'idle-'||i,'.','','fixture','fixture','before' FROM n;
            INSERT INTO run(id,thread_id,state,created_at)
                SELECT 'run-'||id,id,'stopped','before' FROM thread;
            INSERT INTO turn(id,thread_id,run_id,state,created_at)
                SELECT 'turn-'||id,id,'run-'||id,'stopped','before' FROM thread;
            INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)
                SELECT 'e-'||id,'context_changed','{}',id,'{"kind":"ordinary_context"}','before' FROM thread;
            INSERT INTO app_meta(key,value) SELECT 'unrelated.'||id,'not a wait' FROM thread;
            ANALYZE;
        "#)?;
        let loaded = queries.map(|sql| steps(db, sql).unwrap());
        // ANALYZE can change fixed plan overhead, but no idle row may be scanned.
        for (before, after) in baseline.into_iter().zip(loaded) {
            assert!(after <= before + 32, "discovery steps grew from {before} to {after}");
        }
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
    let owner = open(root.path()).await;
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM node WHERE kind='interruption_context'",
                    [],
                    |row| row.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    owner.shutdown().await.unwrap();
}
