use shellboy::protocol::ApiError;
use shellboy::shared::content_filter::ContentFilterFacts;
use shellboy::{
    app::DataOwner,
    control::Control,
    ipc::{Invocation, LocalServer},
    protocol::Command,
};
use shellboy_tui::input_recall::RecalledPrompt;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::mpsc;

async fn recalled(
    incoming: &mut mpsc::UnboundedReceiver<UiUpdate<ApiError, ContentFilterFacts>>,
    expected_id: u64,
) -> Result<Option<RecalledPrompt>, String> {
    crate::test_watchdog::watchdog("tests/input_history_backend.rs: recalled", async {
        loop {
            match incoming.recv().await.expect("frontend updates closed") {
                UiUpdate::RecalledInput {
                    thread_id,
                    generation,
                    request_id,
                    result,
                } => {
                    assert_eq!(request_id, expected_id);
                    assert_eq!(thread_id, "saved");
                    assert_eq!(generation, 7);
                    return result;
                }
                UiUpdate::LoadFailed { message, .. } => {
                    panic!("input recall must not fail the history viewport: {message}");
                }
                _ => {}
            }
        }
    })
    .await
    .expect("recall reply")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persisted_recall_uses_db_worker_and_errors_do_not_fail_viewport_loading() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "[limits]\ndraft_bytes=16\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.db.call(|db| {
        let tx=db.transaction()?;
        tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('saved','/','/AGENTS.md','fixture','fixture','now')",[])?;
        shellboy::history::append_node(&tx,"saved","old",None,"user",&serde_json::json!({"role":"user","content":[{"type":"input_text","text":"日本語\nlast\n"}]}),"now")?;
        shellboy::history::append_node(&tx,"saved","answer",None,"assistant_response",&serde_json::json!({"text":"not recalled"}),"now")?;
        shellboy::history::append_node(&tx,"saved","large",None,"user",&serde_json::json!({"text":"oversized input must be retained without truncation"}),"now")?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc_send, mut rpc_receive) = mpsc::channel::<Invocation>(8);
    let server = LocalServer::bind(&owner, rpc_send).await.unwrap();
    let (owner_send, owner_receive) = mpsc::channel(8);
    tokio::spawn(control.clone().serve(owner_receive));
    let hold_recalls = Arc::new(AtomicBool::new(false));
    let hold = hold_recalls.clone();
    let (admitted, mut admissions) = mpsc::unbounded_channel();
    let forward = owner_send.clone();
    let relay = tokio::spawn(async move {
        while let Some(call) = rpc_receive.recv().await {
            if hold.load(Ordering::Relaxed)
                && matches!(call.request.command, Command::HistoryRecall(_))
            {
                admitted.send(call).expect("observe admitted recall");
            } else {
                forward.send(call).await.expect("forward owner request");
            }
        }
    });
    let (send, receive) = mpsc::channel(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let (observed, mut incoming_async) = mpsc::unbounded_channel();
    let update_relay = tokio::task::spawn_blocking(move || {
        while let Ok(update) = incoming.recv() {
            if observed.send(update).is_err() {
                break;
            }
        }
    });
    let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
        owner,
        control,
        server,
        root.path().into(),
        receive,
        updates,
    )
    .await;
    let request =
        |request_id, before_ordinal, before_node_id: Option<&str>| UiAction::RecallInput {
            thread_id: "saved".into(),
            generation: 7,
            request_id,
            before_ordinal,
            older: true,
            before_node_id: before_node_id.map(str::to_owned),
        };
    send.send(request(1, Some(2), Some("large"))).await.unwrap();
    assert_eq!(
        recalled(&mut incoming_async, 1)
            .await
            .unwrap()
            .map(|prompt| (prompt.ordinal, prompt.node_id, prompt.text)),
        Some((0, "old".into(), "日本語\nlast\n".into()))
    );
    send.send(request(2, None, None)).await.unwrap();
    assert!(
        recalled(&mut incoming_async, 2)
            .await
            .unwrap_err()
            .contains("no text was truncated")
    );
    send.send(request(3, Some(2), Some("displaced")))
        .await
        .unwrap();
    assert!(
        recalled(&mut incoming_async, 3)
            .await
            .unwrap_err()
            .contains("path changed")
    );
    send.send(request(4, Some(0), Some("old"))).await.unwrap();
    assert!(recalled(&mut incoming_async, 4).await.unwrap().is_none());
    // Each observed HistoryRecall has already acquired a frontend read slot.
    // Retain its exact IPC reply sender so that worker cannot finish the read.
    // Submit one recall at a time until the frontend itself refuses admission.
    hold_recalls.store(true, Ordering::Relaxed);
    let held = crate::test_watchdog::watchdog("frontend recall admission refusal", async {
        let mut held = Vec::new();
        for id in 5.. {
            send.send(request(id, Some(2), Some("large")))
                .await
                .unwrap();
            tokio::select! {
                call = admissions.recv() => {
                    held.push((id, call.expect("recall reached the owner transport")));
                }
                result = recalled(&mut incoming_async, id) => {
                    assert!(result.is_err(), "the next exact recall must be refused");
                    assert!(!held.is_empty(), "refusal must follow admitted recalls");
                    break;
                }
            }
        }
        held
    })
    .await
    .expect("frontend recall admission refusal");
    for (id, call) in held {
        owner_send
            .send(call)
            .await
            .expect("release admitted recall");
        let prompt = recalled(&mut incoming_async, id).await.unwrap().unwrap();
        assert_eq!(prompt.node_id, "old");
    }
    send.send(UiAction::Quit).await.unwrap();
    crate::test_watchdog::watchdog("tests/input_history_backend.rs: persisted_recall_uses_db_worker_and_errors_do_not_fail_viewport_loading", bridge)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    attached.shutdown().await;
    relay.await.unwrap();
    assert!(
        admissions.recv().await.is_none(),
        "the refused recall must not reach the owner transport"
    );
    update_relay.await.unwrap();
    while let Ok(update) = incoming_async.try_recv() {
        assert!(!matches!(update, UiUpdate::LoadFailed { .. }));
    }
}
