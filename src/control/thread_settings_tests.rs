use super::EngineEvent;
use crate::protocol::{Command, Request, ThreadSetArgs};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn settings_effects_follow_commit_and_do_not_resume_recovery() {
    let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let cwd = root.path().join("next");
    std::fs::create_dir(&cwd).unwrap();
    let mut events = control.subscribe();
    let settings = |title: Option<&str>, model: Option<&str>, cwd: Option<String>| ThreadSetArgs {
        thread_id: Some("thread".into()),
        title: title.map(str::to_owned),
        model: model.map(str::to_owned),
        cwd,
        ..Default::default()
    };
    for args in [
        settings(Some("renamed"), None, None),
        settings(None, Some("next-model"), Some(cwd.to_string_lossy().into())),
    ] {
        let request = Request::new(
            control.store.operation_epoch.mint(),
            Command::ThreadSet(Box::new(args.clone())),
        );
        let response = control.request(request.clone()).await;
        assert!(response.ok, "{response:?}");
        assert!(
            matches!(events.try_recv(), Ok(EngineEvent::Changed {thread_id, recovery: false}) if thread_id == "thread")
        );
        assert!(control.request(request).await.ok);
        assert!(
            events.try_recv().is_err(),
            "receipt replay must not re-publish effects"
        );
    }
    // Existing no-op revision behavior remains a commit and notification.
    assert!(
        control
            .request(Request::new(
                control.store.operation_epoch.mint(),
                Command::ThreadSet(Box::new(settings(Some("renamed"), None, None)))
            ))
            .await
            .ok
    );
    assert!(matches!(events.try_recv(), Ok(EngineEvent::Changed { .. })));
    // Domain rejection cannot publish settings or Changed.
    let mut invalid = settings(None, None, None);
    invalid.connection = Some("missing".into());
    assert!(
        !control
            .request(Request::new(
                control.store.operation_epoch.mint(),
                Command::ThreadSet(Box::new(invalid))
            ))
            .await
            .ok
    );
    assert!(events.try_recv().is_err());
    control.store.database.call(|db| {
        assert_eq!(db.query_row("SELECT revision FROM thread WHERE id='thread'", [], |r|r.get::<_,i64>(0))?, 3, "same-value settings retain the existing revision increment; replay/rejection do not");
        assert_eq!(db.query_row("SELECT count(*) FROM run", [], |r|r.get::<_,i64>(0))?, 2);
        assert_eq!(db.query_row("SELECT count(*) FROM turn", [], |r|r.get::<_,i64>(0))?, 2);
        assert_eq!(db.query_row("SELECT state FROM turn WHERE id='target-run'", [], |r|r.get::<_,String>(0))?, "recovery_wait");
        assert_eq!(db.query_row("SELECT state FROM turn WHERE id='independent-run'", [], |r|r.get::<_,String>(0))?, "running");
        assert_eq!(db.query_row("SELECT count(*) FROM model_attempt", [], |r|r.get::<_,i64>(0))?, 0);
        db.execute_batch("CREATE TRIGGER reject_settings BEFORE UPDATE ON thread BEGIN SELECT RAISE(ABORT,'fixture settings failure'); END;")?;
        Ok(())
    }).await.unwrap();
    // Real SQLite failure rolls back and cannot return a notification effect.
    // Call the Store boundary directly: Control's fatal-save policy is tested
    // elsewhere and deliberately stops runs, unlike a settings notification.
    let failed = control
        .store
        .execute(
            Request::new(
                control.store.operation_epoch.mint(),
                Command::ThreadSet(Box::new(settings(Some("must not persist"), None, None))),
            ),
            None,
        )
        .await;
    assert_eq!(
        failed.unwrap_err().code,
        crate::protocol::ErrorCode::SaveFailed
    );
    assert!(events.try_recv().is_err());
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT title FROM thread WHERE id='thread'", [], |r| r
                    .get::<_, String>(
                    0
                ))?,
                "renamed"
            );
            assert_eq!(
                db.query_row("SELECT revision FROM thread WHERE id='thread'", [], |r| r
                    .get::<_, i64>(
                    0
                ))?,
                3,
                "failed settings must roll back the revision too"
            );
            db.execute_batch("DROP TRIGGER reject_settings")?;
            Ok(())
        })
        .await
        .unwrap();
    drop(server);
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
