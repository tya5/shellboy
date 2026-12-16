use super::*;
use rusqlite::Connection;

const POINT: &str = "SHELLBOY_TEST_STARTUP_CRASH_POINT";
const ROOT: &str = "SHELLBOY_TEST_STARTUP_CRASH_ROOT";

pub(crate) fn crash_selected(point: &str) -> bool {
    std::env::var(POINT).as_deref() == Ok(point)
}

pub(crate) fn crash_at(point: &str) {
    if crash_selected(point) {
        eprintln!("{point}");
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
        !output.status.success() && stderr.lines().any(|line| line == point),
        "child did not abort at {point}: {}\n{stderr}",
        output.status
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn startup_crash_child() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    if std::env::var(POINT).is_ok_and(|point| point.starts_with("vacuum_")) {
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
    if std::env::var(POINT).is_ok_and(|point| point.starts_with("corruption_marker_")) {
        let control = crate::control::Control::new(&owner, owner.loaded.data_dir.clone());
        control
            .fail_storage(Some(rusqlite::ffi::SQLITE_CORRUPT))
            .await;
    } else if crash_selected("failed_core_shutdown") {
        let control = crate::control::Control::new(&owner, owner.loaded.data_dir.clone());
        let native = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR_WRITE),
            None,
        );
        let error = crate::storage::sqlite_api_error(&native, "injected SQLite write fault");
        control.fail_storage(error.sqlite_primary_code()).await;
        let status = control
            .request(crate::protocol::Request::new(
                "failed-core-status",
                crate::protocol::Command::Status(Default::default()),
            ))
            .await;
        assert_eq!(
            status.error.unwrap().details.unwrap()["sqlite_primary_code"],
            rusqlite::ffi::SQLITE_IOERR
        );
        let error = crate::owner_session::close(owner, Some(control), None)
            .await
            .unwrap_err();
        assert_eq!(error.code, crate::protocol::ErrorCode::SaveFailed);
        assert_eq!(
            error.details.unwrap()["sqlite_primary_code"],
            rusqlite::ffi::SQLITE_IOERR
        );
        crash_at("failed_core_shutdown");
    } else {
        owner.shutdown().await.unwrap();
    }
    panic!("startup missed the crash point");
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let data = root.path().join("data");
    let _lock = OwnerLock::acquire(&data).unwrap();
    let db = Connection::open(data.join("shellboy.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
        .unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    root
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn ordinary_unclean_start_skips_whole_check_but_detects_a_marked_check_violation() {
    for marked in [false, true] {
        let root = fixture();
        let data = root.path().join("data");
        let lock = OwnerLock::acquire(&data).unwrap();
        lock.finish_session().unwrap();
        drop(lock);
        abort_owner(root.path(), "owner_begin_synced").await;
        let db = Connection::open(data.join("shellboy.db")).unwrap();
        db.execute_batch("PRAGMA ignore_check_constraints=ON;
            INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at)
            VALUES('corrupt','fixture','{}','hash','failed','malformed','now');").unwrap();
        if !marked {
            db.execute("DELETE FROM recovery_dirty_unit", []).unwrap();
        }
        drop(db);
        let result = DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(data.clone()),
            root.path().into(),
        )
        .await;
        if marked {
            let Err(error) = result else {
                panic!("marked CHECK violation was admitted")
            };
            assert!(
                error
                    .message
                    .contains("dirty-unit verification: CHECK constraint violation")
            );
            assert!(error.hint.unwrap().contains("storage check"));
        } else {
            result.unwrap().shutdown().await.unwrap();
            let logs = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
            assert!(!logs.contains("database_quick_check"));
            assert!(
                crate::storage::manual_check(
                    Some(&root.path().join("config.toml")),
                    Some(&data),
                    root.path()
                )
                .is_err()
            );
        }
    }
}

#[tokio::test]
async fn dropped_table_mark_requires_whole_check_before_admission() {
    for damaged in [false, true] {
        let root = fixture();
        let data = root.path().join("data");
        let lock = OwnerLock::acquire(&data).unwrap();
        lock.finish_session().unwrap();
        drop(lock);
        abort_owner(root.path(), "owner_begin_synced").await;
        let db = Connection::open(data.join("shellboy.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE future_retired_table(value TEXT);
            INSERT INTO recovery_dirty_unit VALUES('bucket','future_retired_table',0,'');
            DROP TABLE future_retired_table;",
        )
        .unwrap();
        if damaged {
            // This table represents damage outside the marked scopes. Only
            // the full-scan fallback can see it.
            db.execute_batch(
                "CREATE TABLE unmarked_witness(value INTEGER CHECK(value>0));
                PRAGMA ignore_check_constraints=ON; INSERT INTO unmarked_witness VALUES(0);",
            )
            .unwrap();
        }
        drop(db);
        let result = DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(data.clone()),
            root.path().into(),
        )
        .await;
        if damaged {
            let Err(error) = result else {
                panic!("whole check failed to refuse unmarked damage")
            };
            assert!(error.message.contains("quick_check"));
        } else {
            result.unwrap().shutdown().await.unwrap();
            let logs = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
            assert!(logs.contains("database_quick_check"));
        }
    }
}

#[tokio::test]
async fn marker_write_abort_edges_only_allow_scoped_after_verification() {
    use super::lock_holder::Mode;
    for (point, expected) in [
        ("owner_begin_truncated", StartupRecovery::Full),
        ("owner_begin_written", StartupRecovery::Full),
        ("owner_begin_synced", StartupRecovery::Full),
        ("corruption_marker_truncated", StartupRecovery::Full),
        ("corruption_marker_written", StartupRecovery::Full),
        ("corruption_marker_synced", StartupRecovery::Full),
        ("verified_marker_truncated", StartupRecovery::Full),
        ("verified_marker_written", StartupRecovery::Scoped),
        ("verified_marker_synced", StartupRecovery::Scoped),
        ("clean_marker_truncated", StartupRecovery::Full),
        ("clean_marker_written", StartupRecovery::Clean),
        ("clean_marker_synced", StartupRecovery::Clean),
    ] {
        let root = fixture();
        abort_owner(root.path(), point).await;
        let lock = OwnerLock::acquire(&root.path().join("data")).unwrap();
        assert_eq!(
            lock.begin_session(Mode::Serve).unwrap(),
            expected,
            "{point}"
        );
    }
}

#[tokio::test]
async fn failed_core_shutdown_does_not_clear_the_next_startup_check() {
    let root = fixture();
    let data = root.path().join("data");
    let marker = data.join("owner.lock");
    let lock = OwnerLock::acquire(&data).unwrap();
    lock.finish_session().unwrap();
    drop(lock);

    abort_owner(root.path(), "failed_core_shutdown").await;
    let record = std::fs::read_to_string(marker).unwrap();
    assert_ne!(record, "shellboy-owner-clean-v1\n");
    abort_owner(root.path(), "after_dirty_startup_check").await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn a_later_sqlite_code_does_not_replace_the_uncoded_stop_cause() {
    let root = fixture();
    let owner = DataOwner::start(
        Some(root.path().join("config.toml")),
        Some(root.path().join("data")),
        root.path().to_path_buf(),
    )
    .await
    .unwrap();
    let control = crate::control::Control::new(&owner, owner.loaded.data_dir.clone());
    control.fail_storage(None).await;
    control
        .fail_storage(Some(rusqlite::ffi::SQLITE_IOERR))
        .await;
    let status = control
        .request(crate::protocol::Request::new(
            "uncoded-stop-status",
            crate::protocol::Command::Status(Default::default()),
        ))
        .await;
    let refusal = status.error.unwrap();
    assert!(
        refusal
            .details
            .and_then(|d| d.get("sqlite_primary_code").cloned())
            .is_none()
    );
    let error = crate::owner_session::close(owner, Some(control), None)
        .await
        .unwrap_err();
    assert_eq!(error.code, crate::protocol::ErrorCode::SaveFailed);
    assert!(
        error
            .details
            .and_then(|d| d.get("sqlite_primary_code").cloned())
            .is_none()
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn interrupted_vacuum_invalidates_clean_marker_and_forces_check() {
    let root = fixture();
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
    abort_owner(root.path(), "after_dirty_startup_check").await;
}

#[tokio::test]
async fn vacuum_persistence_edges_keep_full_startup_verification() {
    for point in [
        "vacuum_initial_checkpoint",
        "vacuum_rewrite_committed",
        "vacuum_rewrite_checkpointed",
        "vacuum_units_retired",
        "vacuum_retirement_checkpointed",
        "vacuum_closed",
    ] {
        let root = fixture();
        let data = root.path().join("data");
        Connection::open(data.join("shellboy.db"))
            .unwrap()
            .execute(
                "INSERT INTO node(rowid,id,kind,created_at) VALUES(512,'bucket','user','now')",
                [],
            )
            .unwrap();
        let lock = OwnerLock::acquire(&data).unwrap();
        lock.finish_session().unwrap();
        drop(lock);
        abort_owner(root.path(), point).await;
        let lock = OwnerLock::acquire(&data).unwrap();
        assert_eq!(
            lock.begin_session(super::lock_holder::Mode::Serve).unwrap(),
            StartupRecovery::Full,
            "{point}"
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn crash_after_dirty_vacuum_check_does_not_clear_startup_check() {
    let root = fixture();
    abort_owner(root.path(), "vacuum_after_dirty_check").await;
    abort_owner(root.path(), "after_dirty_startup_check").await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
        crate::storage::copy_schema_snapshot(&path, 69);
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
        abort_owner(root.path(), "after_check_before_migration").await;
        let owner = DataOwner::start(Some(config), Some(data), root.path().into())
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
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
