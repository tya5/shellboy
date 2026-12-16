use super::*;
use crate::protocol::{RunStopTarget, WaitArgs, WaitCondition};

#[tokio::test]
async fn recovery_wait_without_live_driver_can_be_stopped() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.store.database.call(|db| {
        db.execute_batch(concat!(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('recovery-thread','/','/AGENTS.md','','','now');",
            "INSERT INTO run(id,thread_id,state,created_at) VALUES('recovery-run','recovery-thread','live','now');",
            "INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('recovery-turn','recovery-thread','recovery-run','recovery_wait','now');",
        ))?;
        Ok(())
    }).await.unwrap();
    let slot = control
        .live
        .register_live_run_driver(&control.store.database, "recovery-thread", &control.stop)
        .await
        .unwrap()
        .unwrap();
    control.retire_driver("recovery-thread".into(), slot).await;
    assert!(
        !control
            .live
            .test_drivers()
            .lock()
            .await
            .contains_key("recovery-thread")
    );
    let request = |id, command| {
        Request::new(
            format!("{}:recovery-{id}", owner.operation_epoch.current()),
            command,
        )
    };
    let stop = control
        .request(request(
            "stop",
            Command::RunStop(RunStopTarget::exact("recovery-run".into())),
        ))
        .await;
    assert!(stop.ok, "{stop:?}");
    let ended = control
        .request(request(
            "ended",
            Command::Wait(WaitArgs {
                conditions: vec![WaitCondition::RunEnded {
                    run_id: "recovery-run".into(),
                }],
                settlement_cursor: None,
                timeout_ms: 0,
            }),
        ))
        .await;
    assert!(ended.ok, "{ended:?}");
    let saved = ended.result.unwrap();
    assert_eq!(saved["status"], "satisfied", "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], "stopped",
        "{saved}"
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
