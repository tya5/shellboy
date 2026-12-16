use super::*;
use crate::app::OwnerLock;
use migration_integrity::{Check, pending, persist};

fn orphan(db: &Connection) {
    db.execute_batch("PRAGMA foreign_keys=OFF; INSERT INTO run(id,thread_id,state,created_at) VALUES('orphan','missing','completed','now');").unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn run_rebuild_upgrade_requires_full_scan_and_preserves_pending_on_corruption() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    build_historical_schema(&mut db, 26);
    orphan(&db);
    drop(db);
    assert!(open_connection(&path, None, None, crate::app::StartupRecovery::Clean).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(pending(&db).unwrap(), Some(Check::Full));
    assert!(Check::Full.run(&db).is_err());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn real_upgrade_without_metadata_checks_full_and_keeps_pending_on_failure() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    build_historical_schema(&mut db, 23); // Migration24 has no impact metadata.
    orphan(&db);
    drop(db);
    assert!(open_connection(&path, None, None, crate::app::StartupRecovery::Clean).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(pending(&db).unwrap(), Some(Check::Full));
    // Migration 39 now rejects the orphan before commit, leaving version 38.
    assert_eq!(schema_version(&db).unwrap(), 38);
    assert!(Check::Full.run(&db).is_err());
    assert_eq!(
        db.query_row("SELECT thread_id FROM run WHERE id='orphan'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "missing"
    );
    db.execute("DELETE FROM run WHERE id='orphan'", []).unwrap();
    drop(db);
    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    assert_eq!(schema_version(&db).unwrap(), SCHEMA_VERSION);
    assert_eq!(pending(&db).unwrap(), None);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn scoped_pending_survives_current_version_reopen_and_checks_only_its_tables() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    db.execute_batch("CREATE TABLE fk_parent(id INTEGER PRIMARY KEY); CREATE TABLE fk_child(parent_id REFERENCES fk_parent(id));").unwrap();
    orphan(&db);
    persist(&db, Check::Tables(["fk_child".into()].into())).unwrap();
    drop(db);
    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    assert_eq!(pending(&db).unwrap(), None);
    db.execute_batch("PRAGMA foreign_keys=OFF; INSERT INTO fk_child VALUES(123);")
        .unwrap();
    persist(&db, Check::Tables(["fk_child".into()].into())).unwrap();
    drop(db);
    assert!(open_connection(&path, None, None, crate::app::StartupRecovery::Clean).is_err());
    let db = Connection::open(&path).unwrap();
    assert!(matches!(pending(&db).unwrap(), Some(Check::Tables(_))));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn interrupted_upgrade_and_later_integrity_error_both_keep_pending() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    build_historical_schema(&mut db, 26);
    db.execute_batch("CREATE TABLE jobs_running_recovery(id INTEGER);")
        .unwrap();
    drop(db);
    assert!(open_connection(&path, None, None, crate::app::StartupRecovery::Clean).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(pending(&db).unwrap(), Some(Check::Full));
    assert_eq!(schema_version(&db).unwrap(), 26);
    db.execute_batch("DROP TABLE jobs_running_recovery;")
        .unwrap();
    drop(db);
    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    assert_eq!(pending(&db).unwrap(), None);
    persist(&db, Check::Skip).unwrap();
    db.execute_batch("PRAGMA ignore_check_constraints=ON; INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at)VALUES('corrupt','fixture','{}','hash','failed','malformed','now');").unwrap();
    drop(db);
    assert!(open_connection(&path, None, None, crate::app::StartupRecovery::Full).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(pending(&db).unwrap(), Some(Check::Skip));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn artifact_scheme_migration_backfills_latest_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    let version = MIGRATION_NAMES
        .iter()
        .find(|(_, name)| *name == "0069_instruction_snapshot_turns")
        .unwrap()
        .0;
    build_historical_schema(&mut db, version as usize);
    db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
        INSERT INTO artifact(id,thread_id,created_at,updated_at) VALUES ('a','t','now','now'),('b','t','now','now'),('c','t','now','now'),('nul-before','t','now','now'),('nul-after','t','now','now');
        INSERT INTO artifact_version(artifact_id,version,uri,title,created_at) VALUES
        ('a',1,'shellboy-app:/old','Old','now'),('a',2,'FiLe:///latest','Latest','now'),
        ('b',1,'/path:with-colon','Path','now'),('c',1,'SHELLBOY-APP:/app','App','now'),
        ('nul-before',1,'shellboy-app'||char(0)||':/bad','Opaque','now'),
        ('nul-after',1,'shellboy-app:/ok'||char(0),'App','now');").unwrap();
    drop(db);
    let mut db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    assert_eq!(schema_version(&db).unwrap(), SCHEMA_VERSION);
    let tx = db.transaction().unwrap();
    for (scheme, expected) in [
        ("file", vec!["a"]),
        ("shellboy-app", vec!["c", "nul-after"]),
    ] {
        let result = crate::artifacts::list(
            &tx,
            &crate::protocol::ArtifactListArgs {
                thread_id: None,
                scheme: Some(scheme.into()),
                limit: 32,
                cursor: None,
            },
        )
        .unwrap();
        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.artifact_id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(result.next_cursor.is_none());
    }
}

fn seed_quick_check_work(db: &Connection) {
    db.execute_batch(
        "CREATE TABLE startup_fixture(n INTEGER PRIMARY KEY, payload BLOB CHECK(length(payload)=900));
         WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<12000)
         INSERT INTO startup_fixture SELECT x, zeroblob(900) FROM n;",
    )
    .unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn dirty_existing_startup_logs_a_check_baseline_for_the_next_start() {
    use crate::{app::startup_stage, diagnostics::Diagnostics, startup::CheckScope};
    let root = tempfile::tempdir().unwrap();
    let directory = root.path();
    let path = directory.join("shellboy.db");
    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    seed_quick_check_work(&db);
    db.close().unwrap();
    let diagnostics = Diagnostics::start(directory.join("logs"), crate::config::Logging::default());
    let emitted = diagnostics.observe_emitted();
    let lock = OwnerLock::acquire(directory).unwrap();
    let publisher = || {
        startup_stage::Publisher::new(lock.clone(), directory.into(), uuid::Uuid::new_v4(), false)
    };
    let progress = startup_stage::DbProgress {
        directory: directory.into(),
        publisher: Some(publisher()),
        watch: None,
    };
    open_connection(
        &path,
        Some(&progress),
        Some(&diagnostics),
        crate::app::StartupRecovery::Full,
    )
    .unwrap()
    .close()
    .unwrap();
    let records: Vec<_> = emitted.try_iter().collect();
    diagnostics.shutdown().await;

    let mut checks = records
        .into_iter()
        .filter_map(|value| {
            let stage = &value["startup_stage"];
            (stage["stage"] == "database_quick_check").then(|| stage.clone())
        })
        .peekable();
    assert!(checks.peek().is_some());
    let selected = publisher();
    if let Some(identity) = crate::startup::database_identity(&path) {
        let sample = selected
            .history()
            .check(CheckScope::Quick, identity)
            .unwrap();
        assert!(sample.activity > 0 && sample.page_count > 0);
        assert!(checks.any(|stage| {
            stage["completed_check"]["activity"] == sample.activity
                && stage["completed_check"]["scan_elapsed_ms"] == sample.scan_elapsed_ms
                && stage["elapsed_ms"]
                    .as_u64()
                    .is_some_and(|elapsed| elapsed >= sample.scan_elapsed_ms)
        }));
    } else {
        assert!(checks.all(|stage| stage.get("completed_check").is_none()));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn dirty_old_database_is_refused_before_migration_writes() {
    use crate::{app::startup_stage, shared::startup::StartupStage};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("db");
    let mut db = Connection::open(&path).unwrap();
    build_historical_schema(&mut db, 69);
    db.execute_batch("CREATE TABLE startup_fixture(n INTEGER PRIMARY KEY, payload BLOB CHECK(length(payload)=900));").unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    db.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        true,
    )
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    db.execute_batch(
        "PRAGMA ignore_check_constraints=ON; INSERT INTO startup_fixture VALUES(1, zeroblob(1))",
    )
    .unwrap();
    db.close().unwrap();
    let wal = root.path().join("db-wal");
    let wal_before = std::fs::read(&wal).unwrap();
    assert!(wal_before.len() > 32);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let lock = OwnerLock::acquire(root.path()).unwrap();
    let progress = startup_stage::DbProgress {
        directory: root.path().into(),
        publisher: Some(startup_stage::Publisher::new(
            lock,
            root.path().into(),
            uuid::Uuid::new_v4(),
            false,
        )),
        watch: None,
    };
    let error = open_connection(
        &path,
        Some(&progress),
        None,
        crate::app::StartupRecovery::Full,
    )
    .unwrap_err();
    let snapshot = startup_stage::read_progress(root.path()).await.unwrap();
    assert_eq!(snapshot.stage, StartupStage::DatabaseQuickCheck);
    assert!(matches!(error, StorageError::Schema(_)));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read(wal).unwrap(), wal_before);
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(schema_version(&db).unwrap(), 69);
    assert_eq!(pending(&db).unwrap(), None);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn startup_plan_reports_numbered_work_and_effective_fk_scope() {
    use crate::app::startup_stage::{self, ForeignKeys};
    for (version, intent, expected) in [
        (0, None, ForeignKeys::None),
        (69, None, ForeignKeys::Scoped),
        (SCHEMA_VERSION, Some(Check::Full), ForeignKeys::Full),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("db");
        if version != 0 {
            if let Some(intent) = intent {
                let db =
                    open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
                persist(&db, intent).unwrap();
            } else {
                let mut db = Connection::open(&path).unwrap();
                build_historical_schema(&mut db, version as usize);
            }
        }
        let lock = OwnerLock::acquire(root.path()).unwrap();
        let progress = startup_stage::DbProgress {
            directory: root.path().into(),
            publisher: Some(startup_stage::Publisher::new(
                lock,
                root.path().into(),
                uuid::Uuid::new_v4(),
                true,
            )),
            watch: None,
        };
        open_connection(
            &path,
            Some(&progress),
            None,
            crate::app::StartupRecovery::Clean,
        )
        .unwrap()
        .close()
        .unwrap();
        let plan = startup_stage::read_progress(root.path())
            .await
            .unwrap()
            .plan
            .unwrap();
        assert_eq!(
            plan.pending_migrations,
            Some(if version == 0 {
                0
            } else {
                (SCHEMA_VERSION - version) as u32
            })
        );
        assert_eq!(plan.foreign_keys, Some(expected));
        assert!(!plan.quick_check_required);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn foreground_hold_upgrade_does_not_validate_unrelated_legacy_orphan() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("db");
    copy_schema_snapshot(&path, 69);
    let db = Connection::open(&path).unwrap();
    orphan(&db);
    drop(db);

    let db = open_connection(&path, None, None, crate::app::StartupRecovery::Clean).unwrap();
    assert_eq!(schema_version(&db).unwrap(), SCHEMA_VERSION);
    assert_eq!(pending(&db).unwrap(), None);
    assert_eq!(
        db.query_row("SELECT thread_id FROM run WHERE id='orphan'", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap(),
        "missing",
    );
}
