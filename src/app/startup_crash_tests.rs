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

async fn abort_owner(root: &Path, point: &str) {
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .kill_on_drop(true)
        .args([
            "--exact",
            "app::startup_crash_tests::startup_crash_child",
            "--nocapture",
        ])
        .env(ROOT, root)
        .env(POINT, point);
    let output = crate::test_watchdog::watchdog("startup safety failpoint", command.output())
        .await
        .unwrap()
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
    abort_owner(root.path(), "vacuum_in_progress").await;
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
    abort_owner(root.path(), "vacuum_after_dirty_check").await;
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
        abort_owner(root.path(), point).await;
        let db =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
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
        let db =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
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
