use rusqlite::Connection;
use shellboy::storage::{DbWorker, StorageError};

#[tokio::test]
async fn hot_query_upgrade_preserves_saved_title_through_reopen() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("upgrade.sqlite");
    let db = crate::schema42_fixture::open_schema_snapshot(&path, 9);
    db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('saved','preserve','/','/AGENTS.md','p','m','now')", []).unwrap();

    db.close().unwrap();
    for _ in 0..2 {
        let worker = DbWorker::open_with_manual_quiet(&path).await.unwrap();
        worker
            .call(|db| {
                assert_eq!(
                    db.query_row("SELECT title FROM thread WHERE id='saved'", [], |r| r
                        .get::<_, String>(0))?,
                    "preserve"
                );
                assert_eq!(
                    db.query_row(
                        "SELECT name FROM schema_migration WHERE version=10",
                        [],
                        |r| r.get::<_, String>(0)
                    )?,
                    "0010_hot_query_indexes"
                );
                Ok(())
            })
            .await
            .unwrap();
        worker.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn hot_query_index_failure_rolls_back_indexes_and_version_together() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rollback.sqlite");
    let db = crate::schema42_fixture::open_schema_snapshot(&path, 9);

    db.execute("CREATE TABLE run_thread_created(blocker INTEGER)", [])
        .unwrap();
    db.close().unwrap();
    assert!(matches!(
        DbWorker::open_with_manual_quiet(&path).await,
        Err(StorageError::Sqlite(_))
    ));
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        9
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM schema_migration WHERE version=10",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(db.query_row("SELECT COUNT(*) FROM sqlite_schema WHERE type='index' AND name IN ('shell_active_owner','shell_terminal_time')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    db.execute("DROP TABLE run_thread_created", []).unwrap();
    db.close().unwrap();
    let worker = DbWorker::open_with_manual_quiet(&path).await.unwrap();
    worker.shutdown().await.unwrap();
}

#[tokio::test]
async fn thread_parent_migration_rolls_back_then_reopens_with_saved_child() {
    crate::test_watchdog::watchdog("parent index rollback and reopen", async {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("parent-upgrade.sqlite");
    let db = crate::schema42_fixture::open_schema_snapshot(&path, 16);
    db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('parent','saved parent','/','','p','m','now')", []).unwrap();
    db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at,parent_thread_id)VALUES('child','saved child','/','','p','m','now','parent')", []).unwrap();

    db.execute_batch("CREATE TRIGGER reject_parent_ledger BEFORE INSERT ON schema_migration WHEN NEW.version=17
        BEGIN SELECT RAISE(ABORT,'injected ledger failure after index creation'); END;").unwrap();
    db.close().unwrap();
    assert!(matches!(
        DbWorker::open_with_manual_quiet(&path).await,
        Err(StorageError::Sqlite(_))
    ));
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        16
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='thread_parent'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM schema_migration WHERE version=17",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT title FROM thread WHERE id='child' AND parent_thread_id='parent'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "saved child"
    );
    db.execute_batch("DROP TRIGGER reject_parent_ledger")
        .unwrap();
    db.close().unwrap();
    for _ in 0..2 {
        let upgraded = DbWorker::open_with_manual_quiet(&path).await.unwrap();
        upgraded.call(|db| {
            assert_eq!(db.query_row("SELECT name FROM schema_migration WHERE version=17", [], |r|r.get::<_,String>(0))?,"0017_thread_parent");
            let children=db.prepare("SELECT id FROM thread WHERE parent_thread_id=?1 ORDER BY id")?.query_map(["parent"],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(children,["child"]);
            Ok(())
        }).await.unwrap();
        upgraded.shutdown().await.unwrap();
    }
    }).await.expect("parent index migration watchdog");
}

// #133: per-compaction summary usage records join the logical-history byte
// accounting through the existing partial index; the upgrade preserves data.
#[tokio::test]
async fn summary_usage_accounting_migration_preserves_saved_usage() {
    crate::test_watchdog::watchdog("summary usage accounting migration", async {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("summary-usage-upgrade.sqlite");
        let db = crate::schema42_fixture::open_schema_snapshot(&path, 17);
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now')", []).unwrap();

        let unknown = serde_json::json!({"known_sum":null,"unknown_count":1,"overflow":false});
        let record = serde_json::json!({"id":"x","thread_id":"t","profile_id":"p","model_id":"m","started_at":"2026-10-31T00:00:00Z","updated_at":"2026-10-31T00:00:01Z","requests":1,"input_tokens":{"known_sum":7,"unknown_count":0,"overflow":false},"cached_tokens":unknown,"cache_creation_tokens":unknown,"output_tokens":unknown});
        db.execute("INSERT INTO app_meta(key,value) VALUES('summary.usage.t.x',?1)", [record.to_string()]).unwrap();
        db.close().unwrap();
        let upgraded = DbWorker::open_with_manual_quiet(&path).await.unwrap();
        upgraded
            .call(|db| {
                assert_eq!(db.query_row("SELECT name FROM schema_migration WHERE version=18", [], |r| r.get::<_, String>(0))?, "0018_summary_usage_metadata");
                let saved = db.query_row("SELECT thread_id,turn_id,json_extract(usage_json,'$.input_tokens') FROM model_attempt WHERE kind='summary'", [], |r| Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?,r.get::<_, i64>(2)?)))?;
                assert_eq!(saved, ("t".into(),None,7));
                assert_eq!(db.query_row("SELECT count(*) FROM app_meta WHERE key='summary.usage.t.x'", [], |r|r.get::<_,i64>(0))?,0);
                Ok(())
            })
            .await
            .unwrap();
        upgraded.shutdown().await.unwrap();
    })
    .await
    .expect("summary usage migration watchdog");
}
