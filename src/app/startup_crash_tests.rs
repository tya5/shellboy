use super::*;
use rusqlite::Connection;

const POINT: &str = "SHELLBOY_TEST_STARTUP_CRASH_POINT";
const ROOT: &str = "SHELLBOY_TEST_STARTUP_CRASH_ROOT";

pub(crate) fn crash_selected(point: &str) -> bool {
    std::env::var(POINT).as_deref() == Ok(point)
}

pub(crate) fn crash_at(point: &str) {
    if crash_selected(point) {
        eprintln!("reached startup crash point {point}");
        std::process::abort();
    }
}

fn abort_owner(root: &Path, point: &str) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "app::startup_crash_tests::startup_crash_child",
            "--nocapture",
        ])
        .env(ROOT, root)
        .env(POINT, point)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success()
            && stderr.contains(&format!("reached startup crash point {point}\n")),
        "child did not abort at {point}: {}\n{stderr}",
        output.status
    );
}

#[tokio::test]
async fn startup_crash_child() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    if crash_selected("vacuum_in_progress") || crash_selected("vacuum_after_dirty_check") {
        crate::storage::vacuum(
            Some(&root.join("config.toml")),
            Some(&root.join("data")),
            &root,
            false,
        )
        .unwrap();
        panic!("VACUUM missed its crash point");
    }
    let owner = DataOwner::start(
        Some(root.join("config.toml")),
        Some(root.join("data")),
        root,
    )
    .await
    .unwrap();
    owner.shutdown().await.unwrap();
    panic!("startup missed the crash point");
}

fn fixture(sql: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let data = root.path().join("data");
    let _lock = OwnerLock::acquire(&data).unwrap();
    let db = Connection::open(data.join("shellboy.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
        .unwrap();
    db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
    db.execute_batch(sql).unwrap();
    root
}

fn observe(root: &Path) -> (String, String, String, String, String, i64, i64) {
    let db = Connection::open(root.join("data/shellboy.db")).unwrap();
    db.query_row(
        "SELECT
      (SELECT state FROM run WHERE id='r'), (SELECT state FROM turn WHERE id='u'),
      (SELECT state FROM model_attempt WHERE id='a'), (SELECT state FROM tool_group WHERE id='g'),
      (SELECT state FROM receipt WHERE id='m'),
      (SELECT count(*) FROM app_meta WHERE key='compact.pending.t'),
      (SELECT count(*) FROM node WHERE kind='interruption_context')",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        },
    )
    .unwrap()
}

#[tokio::test]
async fn crash_at_each_recovery_step_reopens_and_settles_exactly_once() {
    const SQL: &str = "
        INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/','p','m','old');
        INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','old');
        INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','running','old');
        INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)
          VALUES('a','u','conversation','t',0,0,'p','m',0,'inflight','{}','old');
        INSERT INTO tool_group VALUES('g','a','u','running','old');
        INSERT INTO node(id,kind,created_at,payload_json) VALUES('m','message','old','{}');
        INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at) VALUES('m','m','{}','t','m','accepted','old');
        INSERT INTO app_meta VALUES('compact.pending.t','[\"compact-op\"]');";
    for point in [
        "after_discovery",
        "after_capture",
        "after_turns",
        "after_shells",
        "after_schedules",
        "after_tool_repair",
        "after_runs",
        "after_attempts",
        "after_attachments",
        "after_receipts",
        "after_revisit",
        "after_delivery_repair",
        "after_capture_publication",
        "after_compaction",
        "after_waits",
        "before_recovery_commit",
        "after_recovery_commit",
    ] {
        let root = fixture(SQL);
        let before = observe(root.path());
        abort_owner(root.path(), point);
        let after_abort = observe(root.path());
        let settled = (
            "stopped".into(),
            "stopped".into(),
            "incomplete".into(),
            "completed".into(),
            "held".into(),
            0,
            1,
        );
        if point == "after_recovery_commit" {
            assert_eq!(after_abort, settled);
        } else {
            assert_eq!(after_abort, before, "uncommitted work escaped at {point}");
        }
        for _ in 0..2 {
            let owner = DataOwner::start(
                Some(root.path().join("config.toml")),
                Some(root.path().join("data")),
                root.path().into(),
            )
            .await
            .unwrap();
            assert_eq!(observe(root.path()), settled, "{point}");
            owner.shutdown().await.unwrap();
        }
    }
}

#[tokio::test]
async fn interrupted_vacuum_invalidates_clean_marker_and_forces_check() {
    let root = fixture("");
    let config = root.path().join("config.toml");
    let data = root.path().join("data");
    let lock = OwnerLock::acquire(&data).unwrap();
    lock.finish_session().unwrap();
    drop(lock);
    let marker = data.join("owner.lock");
    let clean = std::fs::read(&marker).unwrap();
    crate::storage::vacuum(Some(&config), Some(&data), root.path(), true).unwrap();
    assert_eq!(std::fs::read(&marker).unwrap(), clean);
    abort_owner(root.path(), "vacuum_in_progress");
    assert_ne!(std::fs::read(&marker).unwrap(), clean);
    let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    owner.shutdown().await.unwrap();
    let logs = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
    assert!(logs.lines().any(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row["event"] == "startup_stage" && row["startup_stage"]["stage"] == "database_quick_check"
    }));
}

#[tokio::test]
async fn crash_after_dirty_vacuum_check_does_not_clear_startup_check() {
    let root = fixture("");
    abort_owner(root.path(), "vacuum_after_dirty_check");
    let data = root.path().join("data");
    let owner = DataOwner::start(
        Some(root.path().join("config.toml")),
        Some(data.clone()),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.shutdown().await.unwrap();
    let logs = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
    assert!(logs.lines().any(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row["startup_stage"]["stage"] == "database_quick_check"
    }));
}

#[tokio::test]
async fn crash_before_or_inside_migration_checks_old_database_again() {
    for (point, pending) in [
        ("after_check_before_migration", false),
        ("inside_migration_before_commit", true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let data = root.path().join("data");
        let path = data.join("shellboy.db");
        std::fs::write(&config, "").unwrap();
        let lock = OwnerLock::acquire(&data).unwrap();
        let mut db = Connection::open(&path).unwrap();
        crate::storage::build_historical_schema(&mut db, 69);
        drop(db);
        drop(lock);
        abort_owner(root.path(), point);
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            69
        );
        assert_eq!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key='integrity.migration_pending')",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap(),
            pending
        );
        drop(db);
        let log = data.join("logs/shellboy.log");
        match std::fs::remove_file(&log) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("cannot isolate restart diagnostics: {error}"),
        }
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        let logs = std::fs::read_to_string(log).unwrap();
        let stages: Vec<_> = logs
            .lines()
            .filter_map(|line| {
                let row: serde_json::Value = serde_json::from_str(line).unwrap();
                row["startup_stage"]["stage"].as_str().map(str::to_owned)
            })
            .collect();
        let migration = stages
            .iter()
            .position(|stage| stage == "database_migration")
            .unwrap();
        assert!(
            stages[..migration]
                .iter()
                .any(|stage| stage == "database_quick_check")
        );
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            crate::storage::SCHEMA_VERSION
        );
        assert!(
            !db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key='integrity.migration_pending')",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
    }
}
