use super::*;
use crate::attachments::PlannedAttachment;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub(in crate::control) async fn fixture(
    url: &str,
) -> (tempfile::TempDir, DataOwner, Arc<Control>, MessageAccepted) {
    fixture_with_config(url, "").await
}

pub(super) async fn fixture_with_config(
    url: &str,
    extra: &str,
) -> (tempfile::TempDir, DataOwner, Arc<Control>, MessageAccepted) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    std::fs::write(&path,format!("default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url={url:?}\n{extra}")).unwrap();
    let owner = DataOwner::start(
        Some(path),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let thread = control
        .store
        .execute(
            Request::new(
                format!("{}:create", owner.operation_epoch.current()),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let accepted = control
        .store
        .execute(
            Request::new(
                format!("{}:send", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(thread),
                    text: "original instruction".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    (
        root,
        owner,
        control,
        serde_json::from_value(accepted).unwrap(),
    )
}
pub(super) async fn ready(control: &Arc<Control>, accepted: &MessageAccepted) -> Box<Snapshot> {
    match next(
        control,
        &accepted.thread_id,
        accepted.run_id.as_deref().unwrap(),
    )
    .await
    .unwrap()
    {
        Next::Ready(snapshot) => snapshot,
        _ => panic!("fixture expected runnable snapshot"),
    }
}
#[tokio::test]
async fn attempt_admission_uses_the_prepared_selection() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:9/v1").await;
    let mut snapshot = ready(&control, &accepted).await;
    snapshot.model = "confirmed-model".into();
    snapshot.effort = Some("confirmed-effort".into());
    let admission = snapshot.attempt_admission();
    assert_eq!(
        (admission.model.as_str(), admission.effort.as_deref()),
        ("confirmed-model", Some("confirmed-effort")),
    );
    close(control, owner).await;
}

async fn add_human_attachment(
    control: &Arc<Control>,
    accepted: &MessageAccepted,
    path: PathBuf,
) -> Value {
    control
        .store
        .send_draft(
            format!("{}:{}", control.store.operation_epoch.current(), id()),
            ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            },
            Some(accepted.thread_id.clone()),
            "late instruction with attachment".into(),
            vec![PlannedAttachment::observe_file(path, AttachmentKind::File, 1024, true).unwrap()],
            None,
        )
        .await
        .unwrap()
        .result
}
pub(super) async fn close(control: Arc<Control>, owner: DataOwner) {
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn outstanding_now_receipt_applies_at_the_normal_driver_boundary() {
    use crate::protocol::{Deliver, WaitArgs, WaitCondition};
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let request = Request::new(
        format!("{}:legacy-now", owner.operation_epoch.current()),
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: false,
            sender_label: None,
            deliver: Deliver::Now,
            thread_id: Some(accepted.thread_id.clone()),
            text: "outstanding legacy input".into(),
        }),
    );
    let original = crate::control::db::legacy_now_fixture(&control.store, &request).await;
    let message = original["message_id"].as_str().unwrap();
    assert_eq!(original["deliver"], "now");
    let condition = WaitCondition::MessageDelivered {
        message_id: message.into(),
    };
    let inspect = || {
        super::super::wait::observe(
            control.clone(),
            "legacy-now-observation".into(),
            WaitArgs {
                conditions: vec![condition.clone()],
                timeout_ms: 0,
                settlement_cursor: None,
            },
            None,
            CancellationToken::new(),
        )
    };
    assert_eq!(inspect().await.unwrap()["status"], "timeout");
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    assert!(
        admit_attempt(
            &control,
            &snapshot,
            "legacy-boundary",
            prepared.clone(),
            0,
            0
        )
        .await
        .unwrap()
    );
    assert_eq!(inspect().await.unwrap()["status"], "timeout");
    let response = model::ModelResponse::completed(json!({
        "id":"legacy-response", "status":"completed", "output":[
            {"type":"message", "role":"assistant", "content":[{"type":"output_text", "text":"applied"}]}
        ]
    }), true).unwrap();
    model::request_path::persist_received_attempt(
        &control.store.database,
        "legacy-boundary",
        model::request_path::AttemptKind::Conversation,
        false,
        &Ok(response.clone()),
    )
    .await
    .unwrap();
    control.change_clock.reserve_reply(
        &snapshot.thread,
        &snapshot.run,
        &snapshot.turn,
        "legacy-boundary",
        id(),
    );
    assert!(
        adopt_response(
            &control,
            &snapshot,
            "legacy-boundary",
            &response,
            prepared,
            None,
            Vec::new()
        )
        .await
        .unwrap()
    );
    assert_eq!(inspect().await.unwrap()["matched"], json!([condition]));
    let replay = control.store.execute(request.clone(), None).await.unwrap();
    assert_eq!(replay.result, original);
    assert!(replay.quiet_wake_threads.is_empty());
    let mut changed = request;
    let Command::MessageSend(args) = &mut changed.command else {
        unreachable!()
    };
    args.deliver = Deliver::Next;
    assert_eq!(
        control.store.execute(changed, None).await.unwrap_err().code,
        ErrorCode::OperationConflict
    );
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn human_acceptance_between_next_and_prepare_refreshes_source_before_http() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (root, owner, control, accepted) =
        fixture(&format!("http://{}/v1", listener.local_addr().unwrap())).await;
    let snapshot = ready(&control, &accepted).await;
    let path = root.path().join("evidence.txt");
    std::fs::write(&path, b"file fixture").unwrap();
    // Exact ordering of the production boundary: no timer or scheduling race.
    let late = add_human_attachment(&control, &accepted, path).await;
    assert_eq!(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::OperationConflict
    );
    let refreshed = ready(&control, &accepted).await;
    let mut prepared = control
        .attachments
        .prepare_at_revision(
            &accepted.thread_id,
            CancellationToken::new(),
            false,
            refreshed.selection,
        )
        .await
        .unwrap();
    let mut input = Vec::new();
    super::super::attachment_input::bind(
        refreshed.input.as_ref().unwrap(),
        &mut prepared,
        &mut input,
        &mut Vec::new(),
        None,
    )
    .unwrap();
    let manifest = prepared.manifest.clone();
    let attempt = id();
    assert!(
        admit_attempt(&control, &refreshed, &attempt, Arc::new(prepared), 0, 0)
            .await
            .unwrap()
    );
    let request = model::response_request("fixture", input, None, false);
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let body = loop {
            let n = stream.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(at) = bytes.windows(4).position(|p| p == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&bytes[..at]);
                let length: usize = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= at + 4 + length {
                    break serde_json::from_slice::<Value>(&bytes[at + 4..at + 4 + length])
                        .unwrap();
                }
            }
        };
        let response = json!({"id":"fixture","status":"completed","output":[]}).to_string();
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
        body
    });
    let client = HttpModelClient::new(control.store.config.connections["fixture"].clone()).unwrap();
    crate::test_watchdog::watchdog("src/control/driver/preparation_tests.rs: human_acceptance_between_next_and_prepare_refreshes_source_before_http",
        client.response(request, CancellationToken::new(), None),
    )
    .await
    .unwrap()
    .unwrap();
    let sent = server.await.unwrap();
    let messages = sent["input"].as_array().unwrap();
    let first = messages
        .iter()
        .position(|item| item["content"].to_string().contains("original instruction"))
        .unwrap();
    let second = messages
        .iter()
        .position(|item| {
            item["content"]
                .to_string()
                .contains("late instruction with attachment")
        })
        .unwrap();
    assert!(first < second);
    assert_eq!(manifest.len(), 1);
    let source = late["message_id"].as_str().unwrap().to_owned();
    assert_eq!(manifest[0].source_node_id, source);
    assert_eq!(manifest[0].api_item_index, Some(second));
    assert_eq!(manifest[0].source_element_index, 1);
    assert!(
        !messages[first]["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|part| part["type"] == "input_file")
    );
    assert_eq!(
        messages
            .iter()
            .flat_map(|item| item["content"].as_array().into_iter().flatten())
            .filter(|part| part["type"] == "input_file")
            .count(),
        1
    );
    assert!(
        messages[second]["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|part| part["type"] == "input_file")
    );
    control
        .store
        .database
        .call(move |db| {
            let saved: String = db.query_row(
                "SELECT input_manifest_json FROM model_attempt WHERE id=?1",
                [attempt],
                |r| r.get(0),
            )?;
            assert_eq!(
                serde_json::from_str::<Value>(&saved).unwrap()["attachments"][0]["source_node_id"],
                source
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM receipt WHERE state='accepted'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                2,
                "accepted user data is preserved until completion"
            );
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "running"
            );
            Ok(())
        })
        .await
        .unwrap();
    drop(snapshot);
    drop(refreshed);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn permanent_adoption_error_is_typed_recovers_and_leaves_no_partial_attempt() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let path = root.path().join("evidence.txt");
    std::fs::write(&path, b"file fixture").unwrap();
    add_human_attachment(&control, &accepted, path).await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = control
        .attachments
        .prepare_at_revision(
            &accepted.thread_id,
            CancellationToken::new(),
            false,
            snapshot.selection,
        )
        .await
        .unwrap();
    // Intentionally skip binding: this permanent contract violation used to
    // be flattened to false and cause the driver to repeat preparation.
    assert_eq!(
        admit_attempt(
            &control,
            &snapshot,
            "invalid-unbound",
            Arc::new(prepared),
            0,
            0
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InvalidState
    );
    assert!(matches!(
        next(
            &control,
            &accepted.thread_id,
            accepted.run_id.as_deref().unwrap()
        )
        .await
        .unwrap(),
        Next::Done
    ));
    control
        .store
        .database
        .call(|db| {
            let (turn, generation): (String, i64) =
                db.query_row("SELECT id,generation FROM turn", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            super::recovery_notification_tests::assert_reason_and_event(db, &turn, generation);
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "recovery_wait"
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM receipt WHERE state='accepted'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                2
            );
            Ok(())
        })
        .await
        .unwrap();
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn client_initialization_failure_recovers_once_instead_of_rekicking_preparation() {
    let (root, mut owner, old_control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    drop(old_control);
    // A fresh synthetic owner registry is needed: Control clones share its live registry.
    owner.loaded.config.live_connections = Default::default();
    // Loaded production config is validated; inject a constructor failure
    // without changing a credential, process-global env, or live owner.
    owner
        .loaded
        .config
        .connections
        .get_mut("fixture")
        .unwrap()
        .base_url = "invalid fixture URL".into();
    let control = Control::new(&owner, root.path().into());
    let slot = DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(tokio::sync::Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    assert_eq!(
        crate::test_watchdog::watchdog("src/control/driver/preparation_tests.rs: client_initialization_failure_recovers_once_instead_of_rekicking_preparation",
            drive(control.clone(), accepted.thread_id.clone(), slot.clone())
        )
        .await
        .unwrap()
        .unwrap_err()
        .code,
        ErrorCode::ConfigInvalid
    );
    for _ in 0..3 {
        crate::test_watchdog::watchdog("src/control/driver/preparation_tests.rs: client_initialization_failure_recovers_once_instead_of_rekicking_preparation",
            drive(control.clone(), accepted.thread_id.clone(), slot.clone()),
        )
        .await
        .unwrap()
        .unwrap();
    }
    control
        .store
        .database
        .call(|db| {
            let (turn, generation): (String, i64) =
                db.query_row("SELECT id,generation FROM turn", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            super::recovery_notification_tests::assert_reason_and_event(db, &turn, generation);
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "recovery_wait"
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM instruction_snapshot", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn held_source_is_deferred_but_malformed_or_unexplained_source_still_fails() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let path = root.path().join("held.txt");
    std::fs::write(&path, b"file fixture").unwrap();
    let late = add_human_attachment(&control, &accepted, path).await;
    let source = late["message_id"].as_str().unwrap().to_owned();
    let original=control.store.database.call({let source=source.clone();move|db|{
        db.execute("UPDATE receipt SET state='held',hold_reason='fixture' WHERE message_node_id=?1",[&source])?;
        Ok(db.query_row("SELECT payload_json FROM node WHERE id=?1",[source],|r|r.get::<_,String>(0))?)
    }}).await.unwrap();
    let prepared = control
        .attachments
        .prepare(&accepted.thread_id, CancellationToken::new(), false)
        .await
        .unwrap();
    assert!(
        prepared.manifest.is_empty(),
        "held source must not move to current request"
    );
    control
        .store
        .database
        .call({
            let source = source.clone();
            let original = original.clone();
            move |db| {
                let mut payload: Value = serde_json::from_str(&original).unwrap();
                let part = payload["content"][1].clone();
                payload["content"].as_array_mut().unwrap().push(part);
                db.execute(
                    "UPDATE node SET payload_json=?2 WHERE id=?1",
                    params![source, payload.to_string()],
                )?;
                Ok(())
            }
        })
        .await
        .unwrap();
    let error = control
        .attachments
        .prepare(&accepted.thread_id, CancellationToken::new(), false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidState);
    assert!(
        error
            .message
            .contains("exactly one ordered source reference")
    );
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE node SET payload_json=?2 WHERE id=?1",
                params![source, original],
            )?;
            db.execute(
                "UPDATE receipt SET state='applied' WHERE message_node_id=?1",
                [&source],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let error = control
        .attachments
        .prepare(&accepted.thread_id, CancellationToken::new(), false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidState);
    assert!(error.message.contains("outside the selected path"));
    drop(snapshot);
    drop(prepared);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn adoption_selection_conflict_rolls_back_without_entering_recovery() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let path = root.path().join("cas.txt");
    std::fs::write(&path, b"file fixture").unwrap();
    add_human_attachment(&control, &accepted, path).await;
    let mut snapshot = ready(&control, &accepted).await;
    let mut prepared = control
        .attachments
        .prepare_at_revision(
            &accepted.thread_id,
            CancellationToken::new(),
            false,
            snapshot.selection,
        )
        .await
        .unwrap();
    let mut input = Vec::new();
    super::super::attachment_input::bind(
        snapshot.input.as_ref().unwrap(),
        &mut prepared,
        &mut input,
        &mut Vec::new(),
        None,
    )
    .unwrap();
    let thread = accepted.thread_id.clone();
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE thread SET selection_revision=selection_revision+1 WHERE id=?1",
                [thread],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    snapshot.selection += 1;
    assert_eq!(
        admit_attempt(
            &control,
            &snapshot,
            "cas-conflict",
            Arc::new(prepared),
            0,
            0
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::OperationConflict
    );
    assert!(matches!(
        next(
            &control,
            &accepted.thread_id,
            accepted.run_id.as_deref().unwrap()
        )
        .await
        .unwrap(),
        Next::Ready(_)
    ));
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "preparing"
            );
            Ok(())
        })
        .await
        .unwrap();
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn completed_attempt_cannot_adopt_its_tool_group_a_second_time() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let cancelled = control
        .store
        .execute(
            Request::new(
                format!("{}:cancelled-input", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "cancel this before admission".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result["message_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cancelled = crate::protocol::WaitCondition::MessageDelivered {
        message_id: cancelled,
    };
    let parked = control.observe_wait_park("parked-before-cancellation");
    let cancellation_wait = tokio::spawn(super::super::wait::observe(
        control.clone(),
        "parked-before-cancellation".into(),
        crate::protocol::WaitArgs {
            conditions: vec![cancelled.clone()],
            timeout_ms: 30_000,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    ));
    crate::test_watchdog::watchdog("delivery wait parks before cancellation", parked)
        .await
        .unwrap()
        .unwrap();
    let crate::protocol::WaitCondition::MessageDelivered { message_id } = &cancelled else {
        unreachable!()
    };
    let cancellation = control
        .request(Request::new(
            format!("{}:cancel-input", owner.operation_epoch.current()),
            Command::MessageCancel(crate::protocol::MessageCancelArgs {
                message_ids: vec![message_id.clone()],
            }),
        ))
        .await
        .result
        .unwrap();
    assert_eq!(cancellation["items"][0]["outcome"], "cancelled");
    let cancelled_result = crate::test_watchdog::watchdog(
        "cancellation commit wakes exact delivery wait",
        cancellation_wait,
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!(cancelled_result["status"], "unavailable");
    assert_eq!(cancelled_result["matched"], json!([]));
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    assert!(
        admit_attempt(
            &control,
            &snapshot,
            "deduplicated-attempt",
            prepared.clone(),
            0,
            0
        )
        .await
        .unwrap()
    );
    let generating = control
        .request(Request::new(
            format!("{}:generating-hold", owner.operation_epoch.current()),
            Command::MessageGet(crate::protocol::MessageTarget {
                source_thread_id: None,
                message_id: accepted.message_id.clone(),
            }),
        ))
        .await
        .result
        .unwrap();
    assert_eq!(generating["held_by"], json!({"kind":"response_generation"}));
    let condition = crate::protocol::WaitCondition::MessageDelivered {
        message_id: accepted.message_id.clone(),
    };
    let pending = super::super::wait::observe(
        control.clone(),
        "before-application".into(),
        crate::protocol::WaitArgs {
            conditions: vec![condition.clone()],
            timeout_ms: 0,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(pending["status"], "timeout");
    assert_eq!(pending["matched"], json!([]));
    let parked = control.observe_wait_park("parked-before-application");
    let observer = tokio::spawn(super::super::wait::observe(
        control.clone(),
        "parked-before-application".into(),
        crate::protocol::WaitArgs {
            conditions: vec![condition.clone()],
            timeout_ms: 30_000,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    ));
    crate::test_watchdog::watchdog("message application wait registered", parked)
        .await
        .unwrap()
        .unwrap();
    let later = control
        .store
        .execute(
            Request::new(
                format!("{}:later-input", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "not included in the admitted attempt".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let later_id = later["message_id"].as_str().unwrap().to_owned();
    let disconnect = CancellationToken::new();
    let parked = control.observe_wait_park("parked-for-later-input");
    let unrelated = tokio::spawn(super::super::wait::observe(
        control.clone(),
        "parked-for-later-input".into(),
        crate::protocol::WaitArgs {
            conditions: vec![crate::protocol::WaitCondition::MessageDelivered {
                message_id: later_id.clone(),
            }],
            timeout_ms: 30_000,
            settlement_cursor: None,
        },
        None,
        disconnect.clone(),
    ));
    crate::test_watchdog::watchdog("later message wait initially parked", parked)
        .await
        .unwrap()
        .unwrap();
    let response = model::ModelResponse::completed(json!({"id":"response","status":"completed","output":[{"type":"function_call","name":"shell","call_id":"call","arguments":"{\"command\":\"printf unused\"}"}]}),true).unwrap();
    model::request_path::persist_received_attempt(
        &control.store.database,
        "deduplicated-attempt",
        model::request_path::AttemptKind::Conversation,
        false,
        &Ok(response.clone()),
    )
    .await
    .unwrap();
    control.change_clock.reserve_reply(
        &snapshot.thread,
        &snapshot.run,
        &snapshot.turn,
        "deduplicated-attempt",
        id(),
    );
    let reparked = control.observe_wait_park("parked-for-later-input");
    assert!(
        adopt_response(
            &control,
            &snapshot,
            "deduplicated-attempt",
            &response,
            prepared.clone(),
            Some("first-group".into()),
            Vec::new(),
        )
        .await
        .unwrap()
    );
    let observed = crate::test_watchdog::watchdog(
        "message application commit wakes the registered wait",
        observer,
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!(observed["matched"], json!([condition]));
    crate::test_watchdog::watchdog(
        "unrelated adoption wakes but does not satisfy later message wait",
        reparked,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!unrelated.is_finished());
    disconnect.cancel();
    let unrelated =
        crate::test_watchdog::watchdog("later message observer ends on disconnect", unrelated)
            .await
            .unwrap()
            .unwrap();
    if let Ok(result) = unrelated {
        assert_eq!(result["matched"], json!([]));
    }
    let cancelled_only = super::super::wait::observe(
        control.clone(),
        "cancelled-delivery".into(),
        crate::protocol::WaitArgs {
            conditions: vec![cancelled.clone()],
            timeout_ms: 0,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(cancelled_only["status"], "unavailable");
    assert_eq!(cancelled_only["matched"], json!([]));
    let mixed = super::super::wait::observe(
        control.clone(),
        "mixed-application".into(),
        crate::protocol::WaitArgs {
            conditions: vec![cancelled, condition.clone()],
            timeout_ms: 0,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(mixed["status"], "satisfied");
    assert_eq!(mixed["matched"], json!([condition]));
    let applied = super::super::wait::observe(
        control.clone(),
        "after-application".into(),
        crate::protocol::WaitArgs {
            conditions: vec![condition.clone()],
            timeout_ms: 0,
            settlement_cursor: None,
        },
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(applied["status"], "satisfied");
    assert_eq!(applied["matched"], json!([condition]));
    assert!(
        !adopt_response(
            &control,
            &snapshot,
            "deduplicated-attempt",
            &response,
            prepared.clone(),
            Some("duplicate-group".into()),
            Vec::new(),
        )
        .await
        .unwrap()
    );
    control
        .store
        .database
        .call(|db| {
            for query in [
                "SELECT count(*) FROM node WHERE kind='assistant_response'",
                "SELECT count(*) FROM output_item",
                "SELECT count(*) FROM tool_group",
                "SELECT count(*) FROM receipt WHERE state='applied'",
            ] {
                assert_eq!(db.query_row(query, [], |r| r.get::<_, i64>(0))?, 1);
            }
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "running"
            );
            Ok(())
        })
        .await
        .unwrap();
    drop(prepared);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn obsolete_recovery_leaves_history_unchanged_and_keeps_attempt_audit() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    assert!(
        admit_attempt(
            &control,
            &snapshot,
            "late-cancelled",
            prepared.clone(),
            0,
            0
        )
        .await
        .unwrap()
    );
    let before = control
        .store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            tx.execute("UPDATE run SET state='stopped'", [])?;
            tx.execute(
                "UPDATE turn SET state='stopped',generation=generation+1",
                [],
            )?;
            let revision = tx.query_row(
                "SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'",
                [],
                |r| r.get::<_, i64>(0),
            )?;
            let path = tx
                .prepare("SELECT node_id FROM thread_path ORDER BY ordinal")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            tx.commit()?;
            Ok((revision, path))
        })
        .await
        .unwrap();
    let mut failure: model::http::AttemptFailure =
        model::ModelError::new("late", "late failure").into();
    failure.partial_text = "saved partial".into();
    failure.raw_response = Some(json!({"fixture":"raw bytes represented as JSON"}));
    model::request_path::persist_received_attempt(
        &control.store.database,
        "late-cancelled",
        model::request_path::AttemptKind::Conversation,
        true,
        &Err(failure.clone()),
    )
    .await
    .unwrap();
    recover(
        &control,
        &snapshot,
        ApiError::new(ErrorCode::IoFailed, "late failure"),
        Some("late-cancelled".into()),
    )
    .await
    .unwrap();
    control
        .store
        .database
        .call(move |db| {
            let saved = db.query_row(
                "SELECT state,ended_at,error_json FROM model_attempt WHERE id='late-cancelled'",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )?;
            assert_eq!(saved.0, "cancelled");
            assert!(!saved.1.is_empty());
            let audit: Value = serde_json::from_str(&saved.2.unwrap()).unwrap();
            assert_eq!(audit["partial_text"], "saved partial");
            assert_eq!(
                audit["raw_response"],
                json!({"fixture":"raw bytes represented as JSON"})
            );
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "stopped"
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM node WHERE kind='incomplete_response'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                before.0
            );
            let path = db
                .prepare("SELECT node_id FROM thread_path ORDER BY ordinal")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(path, before.1);
            Ok(())
        })
        .await
        .unwrap();
    drop(prepared);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn saved_tool_result_notifies_its_selected_history_only_after_commit() {
    for rollback in [false, true] {
        let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let prepared = Arc::new(
            control
                .attachments
                .prepare_at_revision(
                    &accepted.thread_id,
                    CancellationToken::new(),
                    false,
                    snapshot.selection,
                )
                .await
                .unwrap(),
        );
        assert!(
            admit_attempt(
                &control,
                &snapshot,
                "result-attempt",
                prepared.clone(),
                0,
                0
            )
            .await
            .unwrap()
        );
        let response = model::ModelResponse::completed(
            json!({
                "id":"result-response", "status":"completed", "output":[{
                    "type":"function_call", "name":"shell", "call_id":"result-call",
                    "arguments":"{\"command\":\"unused synthetic call\"}",
                }],
            }),
            true,
        )
        .unwrap();
        model::request_path::persist_received_attempt(
            &control.store.database,
            "result-attempt",
            model::request_path::AttemptKind::Conversation,
            false,
            &Ok(response.clone()),
        )
        .await
        .unwrap();
        control.change_clock.reserve_reply(
            &snapshot.thread,
            &snapshot.run,
            &snapshot.turn,
            "result-attempt",
            id(),
        );
        assert!(
            adopt_response(
                &control,
                &snapshot,
                "result-attempt",
                &response,
                prepared,
                Some("result-group".into()),
                Vec::new(),
            )
            .await
            .unwrap()
        );
        if rollback {
            control.store.database.call(|db| {
                db.execute_batch("CREATE TRIGGER reject_result BEFORE INSERT ON tool_result BEGIN SELECT RAISE(ABORT,'fixture result rollback'); END;")?;
                Ok(())
            }).await.unwrap();
        }
        // The adopted call's notification has already happened. Only the saved
        // result can make this subscription observe another history change.
        let mut subscription = control.subscribe();
        let result = save_tool_result(
            &control,
            &snapshot,
            "result-group",
            "result-call",
            json!({"status":"completed","text":"COMMITTED_TOOL_RESULT"}),
        )
        .await;
        if rollback {
            assert!(result.is_err());
            assert!(matches!(
                subscription.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ));
        } else {
            result.unwrap();
            assert!(
                matches!(subscription.try_recv(), Ok(EngineEvent::Changed {thread_id,recovery:false}) if thread_id==accepted.thread_id)
            );
            assert!(matches!(
                subscription.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ));
        }
        let thread = accepted.thread_id.clone();
        control.store.database.call(move |db| {
            let payloads = db.prepare("SELECT n.payload_json FROM tool_result r JOIN node n ON n.id=r.node_id JOIN thread_path p ON p.node_id=n.id WHERE p.thread_id=?1 AND r.group_id='result-group' AND r.call_id='result-call'")?
                .query_map([thread], |row| row.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(payloads.len(), usize::from(!rollback));
            assert_eq!(db.query_row("SELECT COUNT(*) FROM node WHERE kind='tool_result'",[],|row|row.get::<_,i64>(0))?, i64::from(!rollback));
            if !rollback { assert!(payloads[0].contains("COMMITTED_TOOL_RESULT")); }
            assert_eq!(db.query_row("SELECT state FROM tool_call WHERE group_id='result-group' AND call_id='result-call'",[],|row|row.get::<_,String>(0))?, if rollback {"pending"} else {"completed"});
            assert_eq!(db.query_row("SELECT COUNT(*) FROM model_attempt",[],|row|row.get::<_,i64>(0))?,1);
            if rollback { db.execute_batch("DROP TRIGGER reject_result")?; }
            Ok(())
        }).await.unwrap();
        drop(snapshot);
        drop(subscription);
        close(control, owner).await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn already_admitted_tool_calls_cannot_create_an_execution_or_spawn_again() {
    for saved in ["running", "completed"] {
        let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let prepared = Arc::new(
            control
                .attachments
                .prepare_at_revision(
                    &accepted.thread_id,
                    CancellationToken::new(),
                    false,
                    snapshot.selection,
                )
                .await
                .unwrap(),
        );
        assert!(
            admit_attempt(&control, &snapshot, "tool-attempt", prepared.clone(), 0, 0)
                .await
                .unwrap()
        );
        let response=model::ModelResponse::completed(json!({"id":"response","status":"completed","output":[{"type":"function_call","name":"shell","call_id":"call","arguments":"{\"command\":\"printf unused\"}"}]}),true).unwrap();
        model::request_path::persist_received_attempt(
            &control.store.database,
            "tool-attempt",
            model::request_path::AttemptKind::Conversation,
            false,
            &Ok(response.clone()),
        )
        .await
        .unwrap();
        control.change_clock.reserve_reply(
            &snapshot.thread,
            &snapshot.run,
            &snapshot.turn,
            "tool-attempt",
            id(),
        );
        assert!(
            adopt_response(
                &control,
                &snapshot,
                "tool-attempt",
                &response,
                prepared.clone(),
                Some("group".into()),
                Vec::new(),
            )
            .await
            .unwrap()
        );
        if saved == "completed" {
            save_tool_result(
                &control,
                &snapshot,
                "group",
                "call",
                json!({"status":"completed","original_result":"ORIGINAL_RESULT"}),
            )
            .await
            .unwrap();
        }
        let state = saved.to_owned();
        control
            .store
            .database
            .call(move |db| {
                db.execute(
                    "UPDATE tool_call SET state=?1,operation_id='original-operation'",
                    [state],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let marker = root.path().join("must-not-spawn");
        let args: ShellToolArgs=serde_json::from_value(json!({"command":format!("printf duplicate > '{}'",marker.display()),"background":true})).unwrap();
        let slot = DriverSlot {
            id: id(),
            run_id: accepted.run_id.clone().unwrap(),
            stop: CancellationToken::new(),
            nudge: Arc::new(Notify::new()),
            foreground: Arc::new(ForegroundSlot::default()),
            turn: Arc::new(tokio::sync::Mutex::new(None)),

            driver_active: Arc::new(AtomicBool::new(true)),
            proactive_job: Arc::default(),
            proactive_join_done: Arc::new(tokio::sync::Notify::new()),
        };
        assert_eq!(
            run_shell(
                control.clone(),
                &snapshot,
                &slot,
                "group",
                "call",
                args.clone()
            )
            .await
            .unwrap_err()
            .code,
            ErrorCode::OperationConflict
        );
        assert_eq!(
            run_tool_group(
                &control,
                &snapshot,
                &slot,
                "group",
                vec![model::ToolCall {
                    call_id: "call".into(),
                    item_id: None,
                    args: Ok(args),
                    unknown_arguments: Vec::new(),
                }]
            )
            .await
            .unwrap_err()
            .code,
            ErrorCode::OperationConflict
        );
        assert!(!marker.exists());
        assert!(
            control.storage_failure.get().is_none(),
            "an existing completed result must not become a storage failure"
        );
        let expected_state = saved.to_owned();
        control
            .store
            .database
            .call(move |db| {
                assert_eq!(db.query_row("SELECT state FROM tool_call WHERE group_id='group' AND call_id='call'",[],|r|r.get::<_,String>(0))?,expected_state);
                assert_eq!(db.query_row("SELECT state FROM tool_group WHERE id='group'",[],|r|r.get::<_,String>(0))?,"running");
                let results: Vec<String> = db.prepare("SELECT n.payload_json FROM tool_result r JOIN node n ON n.id=r.node_id WHERE r.group_id='group' AND r.call_id='call'")?.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?;
                assert_eq!(results.len(),usize::from(expected_state == "completed"));
                assert!(results.iter().all(|result| result.contains("ORIGINAL_RESULT")));
                assert_eq!(db.query_row("SELECT COUNT(*) FROM node WHERE kind='tool_result'",[],|r|r.get::<_,i64>(0))?,results.len() as i64);
                assert_eq!(
                    db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                        .get::<_, i64>(0))?,
                    0,
                    "admission INSERT is rolled back before OS spawn"
                );
                assert_eq!(
                    db.query_row("SELECT operation_id FROM tool_call", [], |r| r
                        .get::<_, String>(0))?,
                    "original-operation"
                );
                Ok(())
            })
            .await
            .unwrap();
        drop(prepared);
        drop(snapshot);
        close(control, owner).await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn suppressed_turn_start_is_a_conflict_and_keeps_the_saved_request_ready() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    control.store.database.call(|db| {db.execute_batch("CREATE TRIGGER suppress_turn_start BEFORE UPDATE OF state ON turn WHEN NEW.state='running' BEGIN SELECT RAISE(IGNORE); END;")?;Ok(())}).await.unwrap();
    assert_eq!(
        admit_attempt(&control, &snapshot, "unadmitted", prepared.clone(), 0, 0)
            .await
            .unwrap_err()
            .code,
        ErrorCode::OperationConflict
    );
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT state FROM turn", [], |r| r.get::<_, String>(0))?,
                "preparing"
            );
            assert_eq!(
                db.query_row("SELECT state FROM receipt", [], |r| r.get::<_, String>(0))?,
                "accepted"
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        next(
            &control,
            &accepted.thread_id,
            accepted.run_id.as_deref().unwrap()
        )
        .await
        .unwrap(),
        Next::Ready(_)
    ));
    drop(prepared);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(unix, windows))]
#[tokio::test]
async fn interrupted_reserved_call_finishes_its_pair_without_native_creation() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let slot = DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    let binding = slot.bind_turn(&control, &snapshot.turn).await.unwrap();
    let mut gate = binding.start_gate.lock().await;
    let turn = snapshot.turn.clone();
    control.store.database.call(move|db|{
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'gate-attempt',?1,0,0,'fixture','fixture',0,'completed','{}','now')",[&turn])?;
        db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('gate-group','gate-attempt',?1,'running','now')",[turn])?;
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('gate-group','gate-call',0,'shell','{}','pending')",[])?;Ok(())
    }).await.unwrap();
    let reserved = control.observe_shell_reservation_committed(snapshot.thread.clone());
    let task_control = control.clone();
    let task_slot = slot.clone();
    let task = tokio::spawn(async move {
        let args:ShellToolArgs=serde_json::from_value(json!({"command":if cfg!(windows){"[IO.File]::WriteAllText('must-not-exist','forbidden')"}else{"printf forbidden > must-not-exist"}})).unwrap();
        run_tool_group(
            &task_control,
            &snapshot,
            &task_slot,
            "gate-group",
            vec![model::ToolCall {
                call_id: "gate-call".into(),
                item_id: None,
                args: Ok(args),
                unknown_arguments: Vec::new(),
            }],
        )
        .await
    });
    crate::test_watchdog::watchdog("shell reservation committed", reserved)
        .await
        .unwrap()
        .unwrap();
    // Deterministic synthetic interrupt commit while native creation is fenced.
    let turn = accepted.turn_id.unwrap();
    control.store.database.call(move|db|{db.execute("UPDATE turn SET interrupt_requested_at='fixture',generation=generation+1 WHERE id=?1",[turn])?;Ok(())}).await.unwrap();
    *gate = true;
    binding.cancel.cancel();
    drop(gate);
    crate::test_watchdog::watchdog("src/control/driver/preparation_tests.rs: interrupted_reserved_call_finishes_its_pair_without_native_creation", task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    control.store.database.call(|db|{
        assert_eq!(db.query_row("SELECT state,end_reason FROM shell_execution",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?,("stopped".into(),"stopped_before_spawn".into()));
        assert_eq!(db.query_row("SELECT state FROM tool_group WHERE id='gate-group'",[],|r|r.get::<_,String>(0))?,"completed");
        let body:String=db.query_row("SELECT n.payload_json FROM tool_result r JOIN node n ON n.id=r.node_id WHERE r.group_id='gate-group'",[],|r|r.get(0))?;
        let body:Value=serde_json::from_str(&body).unwrap();
        let result:Value=serde_json::from_str(body["item"]["output"].as_str().unwrap()).unwrap();
        assert_eq!(result["executed"],false);assert_eq!(result["reason"],"human_turn_interrupted");
        Ok(())
    }).await.unwrap();
    assert!(control.origins.lock().await.is_empty());
    assert!(!root.path().join("must-not-exist").exists());
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn interrupted_unfinished_group_waits_for_pairs_instead_of_rechecking() {
    for state in ["running", "recovery_wait"] {
        let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let saved_turn = snapshot.turn.clone();
        control.store.database.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'orphan-attempt',?1,0,0,'fixture','fixture',0,'completed','{}','now')", [&saved_turn])?;
            tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('orphan-group','orphan-attempt',?1,'running','now')", [&saved_turn])?;
            tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('orphan-group','orphan-call',0,'shell','{}','running')", [])?;
            tx.execute("UPDATE turn SET state=?2 WHERE id=?1", params![saved_turn,state])?;
            tx.commit()?; Ok(())
        }).await.unwrap();
        let result = super::super::turn_interrupt::admit_locked(
            &control,
            &snapshot.thread,
            &snapshot.turn,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result["requested"], true);
        super::super::turn_interrupt::acknowledge(&control, &snapshot.thread, &snapshot.run)
            .await
            .unwrap();
        assert!(
            matches!(
                next(&control, &snapshot.thread, &snapshot.run)
                    .await
                    .unwrap(),
                Next::Idle
            ),
            "an unfinished group must wait for a nudge or stop, including recovery_wait"
        );
        let saved_turn = snapshot.turn.clone();
        control
            .store
            .database
            .call(move |db| {
                assert_eq!(
                    db.query_row("SELECT state FROM turn WHERE id=?1", [saved_turn], |r| {
                        r.get::<_, String>(0)
                    })?,
                    state
                );
                assert_eq!(
                    db.query_row(
                        "SELECT state FROM tool_group WHERE id='orphan-group'",
                        [],
                        |r| r.get::<_, String>(0)
                    )?,
                    "running"
                );
                assert_eq!(
                    db.query_row("SELECT COUNT(*) FROM tool_result", [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
                assert_eq!(
                    db.query_row("SELECT COUNT(*) FROM model_attempt", [], |r| r
                        .get::<_, i64>(0))?,
                    1
                );
                Ok(())
            })
            .await
            .unwrap();
        // Existing full Run stop must remain selectable while that pair is
        // unresolved. Do not invent a successful tool result to unblock it.
        let slot = DriverSlot {
            id: id(),
            run_id: snapshot.run.clone(),
            stop: CancellationToken::new(),
            nudge: Arc::new(Notify::new()),
            foreground: Arc::new(ForegroundSlot::default()),
            turn: Arc::new(Mutex::new(None)),

            driver_active: Arc::new(AtomicBool::new(true)),
            proactive_job: Arc::default(),
            proactive_join_done: Arc::new(tokio::sync::Notify::new()),
        };
        let stop = slot.stop.clone();
        let running = tokio::spawn(drive(control.clone(), snapshot.thread.clone(), slot));
        stop.cancel();
        crate::test_watchdog::watchdog("src/control/driver/preparation_tests.rs: interrupted_unfinished_group_waits_for_pairs_instead_of_rechecking", running)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let saved_run = snapshot.run.clone();
        control
            .store
            .database
            .call(move |db| {
                assert_eq!(
                    db.query_row("SELECT state FROM run WHERE id=?1", [saved_run], |r| r
                        .get::<_, String>(
                        0
                    ))?,
                    "stopped"
                );
                assert_eq!(
                    db.query_row("SELECT COUNT(*) FROM model_attempt", [], |r| r
                        .get::<_, i64>(0))?,
                    1
                );
                Ok(())
            })
            .await
            .unwrap();
        drop(snapshot);
        close(control, owner).await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(unix)]
#[tokio::test]
async fn a_run_shell_refused_for_descriptor_headroom_is_a_typed_tool_error_and_saved_failed() {
    use crate::shell::descriptor_budget::{DescriptorUse, IPC_RESERVE, SPAWN_ADD};
    crate::test_watchdog::watchdog("descriptor refusal", async {
        let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let turn = snapshot.turn.clone();
        control.store.database.call(move |db| {
            db.execute("UPDATE turn SET state='running' WHERE id=?1", [&turn])?;
            db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'refusal-attempt',?1,0,0,'fixture','fixture',0,'completed','{}','now')", [&turn])?;
            db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('refusal-group','refusal-attempt',?1,'running','now')", [turn])?;
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('refusal-group','refusal-call',0,'shell','{}','pending')", [])?;
            Ok(())
        }).await.unwrap();
        let slot = control.live.register_or_nudge_driver(
            &snapshot.thread, snapshot.run.clone(), &control.stop,
        ).await.unwrap();
        let limit = 1024;
        control.shell.set_descriptor_fixture(Some(DescriptorUse {
            open: limit - SPAWN_ADD - IPC_RESERVE + 1,
            limit,
        }));
        let marker = root.path().join("must-not-spawn");
        let args = serde_json::from_value(json!({"command":format!("printf refused > '{}'",marker.display())})).unwrap();
        let error = run_shell(control.clone(), &snapshot, &slot, "refusal-group", "refusal-call", args)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert_eq!(error.details.as_ref().unwrap()["reason"], "descriptor_budget");
        assert!(!marker.exists());
        let saved = control.store.database.call(|db| {
            Ok(db.query_row("SELECT state,end_reason FROM shell_execution", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?)
        }).await.unwrap();
        assert_eq!(saved, ("failed".into(), "descriptor_budget".into()));
        control
            .live
            .remove_driver_if_current(&snapshot.thread, &slot.id)
            .await;
        drop(slot);
        drop(snapshot);
        close(control, owner).await;
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(unix)]
#[tokio::test]
async fn a_reported_running_shell_can_be_backgrounded_immediately() {
    crate::test_watchdog::watchdog("running shell foreground publication", async {
        for (wire, mixed) in [(false, false), (true, false), (false, true)] {
        let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let turn = snapshot.turn.clone();
        control.store.database.call(move |db| {
            // The fixture publishes an adopted tool group without a model dispatch.
            db.execute("UPDATE turn SET state='running' WHERE id=?1", [&turn])?;
            db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'publication-attempt',?1,0,0,'fixture','fixture',0,'completed','{}','now')", [&turn])?;
            db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('publication-group','publication-attempt',?1,'running','now')", [turn])?;
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('publication-group','publication-call',0,'shell','{}','pending')", [])?;
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('publication-group','other-call',1,'shell','{}','pending')", [])?;
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('publication-group','replacement-call',2,'shell','{}','pending')", [])?;
            Ok(())
            }).await.unwrap();
        let slot = control.live.register_or_nudge_driver(
            &snapshot.thread, snapshot.run.clone(), &control.stop,
        ).await.unwrap();
        let other_args = serde_json::from_value(json!({"command":"cat","stdin_open":true,"background":true})).unwrap();
        let (other, _) = run_shell(control.clone(), &snapshot, &slot, "publication-group", "other-call", other_args).await.unwrap();
        assert_eq!(other["status"], "running");
        // Poll the real driver only at explicit steps. The DB can commit its
        // running row while the driver's response future has not resumed.
        let args = serde_json::from_value(json!({"command":"cat","stdin_open":true})).unwrap();
        let shell = run_shell(control.clone(), &snapshot, &slot,
            "publication-group", "publication-call", args);
        tokio::pin!(shell);
        let commits = control.waits.keyed.subscribe([Key::Changed(Some(snapshot.thread.clone()))]);
        let committed = async {
            loop {
                commits.notify.notified().await;
                let running = control.store.database.call(|db| {
                    use rusqlite::OptionalExtension;
                    Ok(db.query_row("SELECT s.id FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id JOIN turn_foreground_hold h ON h.turn_id=s.turn_id AND h.execution_id=s.id WHERE s.state='running' AND c.group_id='publication-group' AND c.call_id='publication-call'", [], |row| row.get::<_, String>(0)).optional()?)
                }).await.unwrap();
                if let Some(id) = running { break id; }
            }
        };
        let execution = tokio::select! {
            result = &mut shell => panic!("foreground shell resolved before Background: {result:?}"),
            id = committed => id,
        };
        assert_ne!(other["execution_id"], execution);
        let send = |suffix: &str, deliver| Request::new(format!("{}:{suffix}", owner.operation_epoch.current()),
            Command::MessageSend(MessageSendArgs { max_model_requests: None, resume_recovery: false,
                human: false, sender_label: None, deliver, thread_id: Some(snapshot.thread.clone()), text: "fresh queued input".into() }));
        let earlier = control.request(send("earlier", crate::protocol::Deliver::Next)).await.result.unwrap();
        let named = control.store.execute(Request::new(
            format!("{}:named-between-inputs", owner.operation_epoch.current()),
            Command::MessageAsk(crate::protocol::MessageAskArgs {
                answer_schema: None,
                to: Some("human".into()), human: false, sender_label: None,
                deliver: crate::protocol::Deliver::Next, thread_id: None,
                text: "synthetic decision".into(),
            }),
        ), Some(crate::protocol::Origin {
            instance_id: owner.instance_id.clone(), thread_id: snapshot.thread.clone(),
            run_id: snapshot.run.clone(), turn_id: snapshot.turn.clone(), execution_id: execution.clone(),
            token: String::new(),
        })).await.unwrap().result;
        assert_ne!(earlier["message_id"], named["message_id"]);
        let pending = control.request(send("pending", crate::protocol::Deliver::Next)).await.result.unwrap();
        let revisit = control.request(send("revisit", crate::protocol::Deliver::Complete)).await.result.unwrap();
        let get = |value: &Value| Request::new(format!("{}:hold", owner.operation_epoch.current()),
            Command::MessageGet(crate::protocol::MessageTarget { source_thread_id: None, message_id: value["message_id"].as_str().unwrap().into() }));
        let message_get = get(&pending);
        let detail = control.request(message_get.clone()).await.result.unwrap();
        assert_eq!(detail["held_by"], json!({"kind":"foreground_shell","execution_id":execution}));
        let detail = control.request(get(&revisit)).await.result.unwrap();
        assert_eq!(detail["held_by"], json!({"kind":"run_completion"}));
        {
            let busy = control.live.test_drivers().lock().await;
            let detail = control.request(message_get.clone()).await.result.unwrap();
            assert_eq!(detail["held_by"], json!({"kind":"foreground_shell","execution_id":execution}));
            drop(busy);
        }
        let events = |cursor, thread_id| Request::new("observe-placement",
            Command::EventsWait(crate::protocol::EventsWaitArgs { execution_thread_id: None,
                change_cursor: cursor,
                thread_ids: vec![thread_id],
                timeout_ms: 0,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                    history_thread_ids: Vec::new(), outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
            }));
        let cursor = control.request(events(None, snapshot.thread.clone())).await.result.unwrap()["change_cursor"].as_str().unwrap().to_owned();
        let history_wait = |timeout_ms| crate::protocol::EventsWaitArgs {
            change_cursor: Some(cursor.clone()),
            thread_ids: vec![snapshot.thread.clone()],
            timeout_ms,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            history_thread_ids: vec![snapshot.thread.clone()], outputs_thread_ids: Vec::new(),
            execution_thread_id: None,
            named_request_recipient: None,
            named_request_fence: None,
            history_display: true,
        };
        let wait = history_wait(60_000);
        let (admitted, ready) = tokio::sync::oneshot::channel();
        let (deliver, resume) = tokio::sync::oneshot::channel();
        assert!(control.events_wait_admission.lock().unwrap().replace(
            crate::control::EventsWaitAdmission { args: wait.clone(), admitted, resume: Some(resume) },
        ).is_none());
        let mut offer = tokio::spawn({
            let control = control.clone();
            async move { control.request(Request::new("observe-hold-offer", Command::EventsWait(wait))).await.result.unwrap() }
        });
        tokio::select! {
            result = ready => result.unwrap(),
            result = &mut offer => panic!("scoped wait returned before Background: {result:?}"),
        }
        let tui = SelectedHoldWitness::attach(&owner, &control, root.path(), &snapshot.thread, wire).await;
        let mut reads = Vec::new();
        for (id, pinned) in [("queued-before-release", false), ("pinned-before-release", true)] {
            let (ready, paused) = tokio::sync::oneshot::channel();
            let (resume, release) = std::sync::mpsc::channel();
            control.store.history_read_boundaries.lock().unwrap().push(super::super::db::HistoryReadBoundary {
                operation_id: id.into(), ready, resume: release,
            });
            let request = Request::new(id, Command::HistoryWindow(serde_json::from_value(json!({
                "thread_id": snapshot.thread, "before": 0, "after": 0, "items": false, "include_observation": true, "include_placement": pinned
            })).unwrap()));
            let control = control.clone();
            let read = tokio::spawn(async move { control.request(request).await.result.unwrap() });
            paused.await.unwrap();
            reads.push((resume, read));
        }
        if mixed {
            let changed = control.request(Request::new(format!("{}:mixed-title", owner.operation_epoch.current()), Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                thread_id: Some(snapshot.thread.clone()), title: Some("Mixed pending and ordinary facts".into()), ..Default::default()
            })))).await;
            assert!(changed.ok, "{:?}", changed.error);
        }
        let accepted = if wire {
            let request = Request::new(format!("{}:background", owner.operation_epoch.current()), Command::ShellBackground(crate::protocol::ExecutionTarget { execution_id: execution.clone() }));
            let response = control.request(request.clone()).await;
            let repeated = control.request(Request::new(format!("{}:fresh-background", owner.operation_epoch.current()), Command::ShellBackground(crate::protocol::ExecutionTarget {execution_id: execution.clone()}))).await;
            assert_eq!(repeated.result.unwrap(), json!({"execution_id":execution,"requested":false}));
            response.result.ok_or_else(|| response.error.unwrap())
        } else {
            control.background(&snapshot.thread, None).await
        };
        if let Ok(ack) = &accepted { assert_eq!(ack, &json!({"execution_id":execution,"requested":true})); }
        let first_admitted = accepted.is_ok();
        if !first_admitted {
            // Reap the deliberately exposed old boundary before reporting red.
            assert!(futures_util::poll!(shell.as_mut()).is_pending());
            control.background(&snapshot.thread, None).await.unwrap();
        }
        deliver.send(()).unwrap();
        let offered = offer.await.unwrap();
        let hold = &offered["changes"][0]["pending_hold"];
        assert_eq!(hold["coverage"], if mixed { "lost" } else { "complete" }, "{offered}");
        let (resume, read) = reads.remove(0);
        resume.send(()).unwrap();
        let window = read.await.unwrap();
        let (resume, read) = reads.remove(0);
        resume.send(()).unwrap();
        let pre = read.await.unwrap();
        let prior = pre["observation"]["pending"]["items"].as_array().unwrap();
        assert!(prior.iter().any(|item| item["message_id"] == pending["message_id"] && item["held_by"] == json!({"kind":"foreground_shell","execution_id":execution})));
        if !mixed { assert!(pre["observation"]["read_sequence"].as_u64().unwrap() < hold["read_sequence"].as_u64().unwrap()); }
        if mixed { assert!(offered["changes"][0]["thread_facts_seq"].is_u64(), "{offered}"); }
        tui.check_release(wire, mixed).await;
        let accepted_items = window["observation"]["pending"]["items"].as_array().unwrap();
        if !mixed { assert_eq!(hold["items"], Value::Array(accepted_items.iter().map(|item| json!({
            "message_id": item["message_id"], "held_by": item["held_by"]
        })).collect())); }
        let pending_id = &pending["message_id"];
        assert!(accepted_items.iter().any(|item| item["message_id"] == *pending_id && item["held_by"].is_null()));
        let repeat = control.request(Request::new("observe-no-replay", Command::EventsWait(crate::protocol::EventsWaitArgs {
            change_cursor: Some(offered["change_cursor"].as_str().unwrap().into()), ..history_wait(0)
        }))).await.result.unwrap();
        assert!(repeat["changes"].as_array().unwrap().iter().all(|change| change.get("pending_hold").is_none()));
        if first_admitted {
            let unrelated = control.request(events(Some(cursor.clone()), "other-thread".into())).await.result.unwrap();
            assert!(unrelated.get("shell_placement_changes").is_none());
            let hint = control.request(events(Some(cursor.clone()), snapshot.thread.clone())).await.result.unwrap();
            assert_eq!(hint["status"], "changed");
            let placements = hint["shell_placement_changes"].as_array().unwrap();
            assert_eq!(placements.len(), 1);
            assert_eq!(placements[0]["thread_id"], snapshot.thread);
            assert_eq!(placements[0]["execution_id"], execution);
            let fact = control.request(Request::new("read-placement", Command::ShellGet(crate::protocol::ExecutionTarget { execution_id: execution.clone() }))).await.result.unwrap();
            assert_eq!(fact["state"], "running");
            assert_eq!(fact["foreground"], false);
        }
        let (result, halt) = shell.await.unwrap();
        let detail = control.request(message_get).await.result.unwrap();
        assert!(detail.get("held_by").is_none());
        assert!(halt);
        assert_eq!(result, json!({"status":"running","execution_id":execution,"reason":"shell_backgrounded","cancel_remaining_calls":true}));
        save_tool_result(&control, &snapshot, "publication-group", "publication-call", result).await.unwrap();
        let mut replacement_cursor = control.request(events(None, snapshot.thread.clone())).await.result.unwrap()["change_cursor"].as_str().unwrap().to_owned();
        let replacement = run_shell(control.clone(), &snapshot, &slot, "publication-group", "replacement-call", serde_json::from_value(json!({"command":"cat","stdin_open":true})).unwrap());
        tokio::pin!(replacement);
        let first_wait = crate::protocol::EventsWaitArgs { change_cursor: Some(replacement_cursor.clone()), ..history_wait(30000) };
        let ready = control.observe_events_wait_admission(first_wait.clone());
        let mut observe = tokio::spawn({
            let control = control.clone();
            async move { control.request(Request::new("observe-replacement-bind", Command::EventsWait(first_wait))).await.result.unwrap() }
        });
        ready.await.unwrap();
        loop {
            let page = tokio::select! {
                page = &mut observe => page.unwrap(),
                result = &mut replacement => panic!("replacement ended before bind observation: {result:?}"),
            };
            replacement_cursor = page["change_cursor"].as_str().unwrap().to_owned();
            if page["changes"].as_array().unwrap().iter().any(|change| change["thread_id"] == snapshot.thread && change.get("pending_hold").is_some()) {
                break;
            }
            assert_eq!(page["status"], "changed", "{page}");
            // Enroll the next page before polling the call again.
            let wait = crate::protocol::EventsWaitArgs { change_cursor: Some(replacement_cursor.clone()), ..history_wait(30000) };
            let ready = control.observe_events_wait_admission(wait.clone());
            observe = tokio::spawn({
                let control = control.clone();
                async move { control.request(Request::new("observe-replacement-bind", Command::EventsWait(wait))).await.result.unwrap() }
            });
            ready.await.unwrap();
        };
        let page = control.request(Request::new("replacement-identity", Command::ShellList(serde_json::from_value(json!({"thread_id":snapshot.thread,"state":"running"})).unwrap()))).await.result.unwrap();
        let replacement_id = page["items"].as_array().unwrap().iter().find(|row| row["foreground"] == true).expect("committed bind identifies the replacement")["execution_id"].as_str().unwrap().to_owned();
        assert_ne!(replacement_id, execution);
        let stale = control.request(Request::new(format!("{}:stale-exact", owner.operation_epoch.current()), Command::ShellBackground(crate::protocol::ExecutionTarget { execution_id: execution.clone() }))).await;
        assert_eq!(stale.error.unwrap().details.unwrap()["reason"], "not_foreground");
        let replacement_fact = control.request(Request::new("replacement-still-foreground", Command::ShellGet(crate::protocol::ExecutionTarget { execution_id: replacement_id }))).await.result.unwrap();
        assert_eq!(replacement_fact["foreground"], true);
        control.background(&snapshot.thread, None).await.unwrap();
        replacement.await.unwrap();
        control.store.database.call(move |db| {
            let (body, shell): (String, String) = db.query_row("SELECT json_extract(n.payload_json,'$.item.output'),s.state FROM tool_result r JOIN node n ON n.id=r.node_id JOIN shell_execution s ON s.id=?1 WHERE r.group_id='publication-group' AND r.call_id='publication-call'", [&execution], |row| Ok((row.get(0)?,row.get(1)?)))?;
            let saved: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(saved["reason"], "shell_backgrounded");
            assert_eq!(saved["status"], "running");
            assert_eq!(saved["cancel_remaining_calls"], true);
            assert_eq!(shell, "running");
            Ok(())
        }).await.unwrap();
        control.live.remove_driver_if_current(&snapshot.thread, &slot.id).await;
        close(control, owner).await;
        assert!(first_admitted, "running was published before foreground admission: {accepted:?}");
        }
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn successful_attempt_admission_notifies_after_preparing_browser_read_without_headers() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let target = snapshot.turn.clone();
    let before: String = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row("SELECT state FROM turn WHERE id=?1", [target], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(
        before, "preparing",
        "fixed first browser-read boundary before admission"
    );
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let mut events = control.subscribe();
    assert!(
        admit_attempt(
            &control,
            &snapshot,
            "notified-admission",
            prepared.clone(),
            0,
            0
        )
        .await
        .unwrap()
    );
    let target = snapshot.turn.clone();
    let after:(String,String)=control.store.database.call(move|db|Ok(db.query_row("SELECT u.state,a.state FROM turn u JOIN model_attempt a ON a.turn_id=u.id WHERE u.id=?1",[target],|r|Ok((r.get(0)?,r.get(1)?)))?)).await.unwrap();
    assert_eq!(after, ("running".into(), "inflight".into()));
    // No HTTP is started, so headers, model failure, periodic refresh or a later
    // user event cannot repair a missing committed-state notification.
    let mut changed = 0;
    while let Ok(event) = events.try_recv() {
        if matches!(event,EngineEvent::Changed {thread_id,..} if thread_id==accepted.thread_id) {
            changed += 1;
        }
    }
    assert_eq!(
        changed, 1,
        "admission completion must notify observers that already consumed preparing"
    );
    let mut stale = (*snapshot).clone();
    stale.selection += 1;
    assert!(
        !admit_attempt(&control, &stale, "rejected-admission", prepared, 0, 0)
            .await
            .unwrap()
    );
    assert!(
        events.try_recv().is_err(),
        "uncommitted/rejected admission must not mint a change"
    );
    drop(stale);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn stop_accepted_after_driver_exit_choice_is_settled_at_retirement() {
    crate::test_watchdog::watchdog("stop/driver retirement ownership handoff", async {
        let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let snapshot = ready(&control, &accepted).await;
        let prepared = Arc::new(control.attachments.prepare_at_revision(
            &accepted.thread_id, CancellationToken::new(), false, snapshot.selection,
        ).await.unwrap());
        assert!(admit_attempt(&control, &snapshot, "held-no-http", prepared, 0, 0).await.unwrap());
        let run = accepted.run_id.as_ref().unwrap();
        let slot = control.live.register_or_nudge_driver(
            &accepted.thread_id, run.clone(), &control.stop,
        ).await.unwrap();
        // The driver's outcome is already chosen, but its owned slot still exists.
        let stopped = control.store.execute(Request::new(
            format!("{}:stop", owner.operation_epoch.current()), Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone())),
        ), None).await.unwrap();
        assert_eq!(stopped.stop_runs, vec![run.clone()]);
        assert!(matches!(next(&control, &accepted.thread_id, run).await.unwrap(), Next::Done));
        control.stop_run(run).await;
        assert!(slot.stop.is_cancelled());
        let target = run.clone();
        let before: (String,String) = control.store.database.call(move |db| Ok(db.query_row(
            "SELECT r.state,a.state FROM run r JOIN turn u ON u.run_id=r.id JOIN model_attempt a ON a.turn_id=u.id WHERE r.id=?1",
            [target], |r| Ok((r.get(0)?,r.get(1)?)),
        )?)).await.unwrap();
        assert_eq!(before, ("stopping".into(), "inflight".into()));
        control.retire_driver(accepted.thread_id.clone(), slot).await;
        let target = run.clone();
        control.store.database.call(move |db| {
            let state:String = db.query_row("SELECT state FROM run WHERE id=?1", [&target], |r|r.get(0))?;
            assert_eq!(state, "stopped", "retired driver must not abandon its accepted stop");
            let state:String=db.query_row("SELECT state FROM turn WHERE run_id=?1", [&target], |r|r.get(0))?;
            assert_eq!(state,"stopped");
            assert_eq!(db.query_row("SELECT COUNT(*) FROM model_attempt WHERE state='inflight'", [], |r|r.get::<_,i64>(0))?,0);
            Ok(())
        }).await.unwrap();
        drop(snapshot);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn stopping_keeps_queued_input_held_with_the_recorded_reason() {
    for explicit in [true, false] {
        let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let run = accepted.run_id.unwrap();
        if explicit {
            control
                .store
                .execute(
                    Request::new(
                        format!("{}:stop", owner.operation_epoch.current()),
                        Command::RunStop(crate::protocol::RunStopTarget::exact(run)),
                    ),
                    None,
                )
                .await
                .unwrap();
        } else {
            try_drain_and_stop(&control, &run, None, None, None)
                .await
                .unwrap();
        }
        control
            .store
            .database
            .call(move |db| {
                let (receipt, reason): (String, String) =
                    db.query_row("SELECT state,hold_reason FROM receipt", [], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?;
                assert_eq!(receipt, "held");
                assert_eq!(
                    reason,
                    if explicit {
                        "stopping"
                    } else {
                        "terminal_before_path_admission"
                    }
                );
                Ok(())
            })
            .await
            .unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn concurrent_stop_completion_does_not_start_model_work() {
    crate::test_watchdog::watchdog("serialized absent-driver stop handoff", async {
        let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
        let run = accepted.run_id.as_ref().unwrap();
        control.store.execute(Request::new(format!("{}:stop",owner.operation_epoch.current()),
            Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone()))), None).await.unwrap();
        let (one,two)=tokio::join!(try_stop_without_driver(&control,run),try_stop_without_driver(&control,run));
        one.unwrap();two.unwrap();
        let target=run.clone();
        let observed:(String,String,i64)=control.store.database.call(move|db| Ok(db.query_row(
            "SELECT r.state,u.state,(SELECT COUNT(*) FROM model_attempt) FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1",
            [target],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?)).await.unwrap();
        assert_eq!(observed,("stopped".into(),"stopped".into(),0));
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

/// #186: the admitted attempt records the measured bytes of exactly the body
/// sent, by source, and `usage get --attempt` reads them back.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn admitted_attempt_records_the_exact_sent_body_bytes_by_source() {
    use crate::shared::wire_bytes::Category;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (root, owner, control, accepted) =
        fixture(&format!("http://{}/v1", listener.local_addr().unwrap())).await;
    let path = root.path().join("evidence.txt");
    std::fs::write(&path, b"file fixture").unwrap();
    add_human_attachment(&control, &accepted, path).await;
    let mut snapshot = ready(&control, &accepted).await;
    let mut prepared = control
        .attachments
        .prepare_at_revision(
            &accepted.thread_id,
            CancellationToken::new(),
            false,
            snapshot.selection,
        )
        .await
        .unwrap();
    let instructions = crate::instructions::CapturedHead {
        local: Some("Working instructions 日本語".into()),
        ..Default::default()
    };
    let (mut request, tags) =
        super::request::prepare_request(&snapshot, Some(&instructions), &mut prepared, None, None)
            .unwrap();
    model::configure_shell_description(&mut request, control.store.config.shell.describe_calls);
    let client = HttpModelClient::new(control.store.config.connections["fixture"].clone()).unwrap();
    snapshot.input_bytes = client
        .input_bytes(request.clone(), &tags, Some(&accepted.thread_id))
        .unwrap();
    let measured = snapshot.input_bytes.clone().unwrap();
    for category in [
        Category::System,
        Category::Instructions,
        Category::User,
        Category::Attachment,
        Category::Notice,
        Category::Other,
    ] {
        assert!(measured.get(category) > 0, "{category:?}");
    }
    let attempt = id();
    assert!(
        admit_attempt(&control, &snapshot, &attempt, Arc::new(prepared), 0, 0)
            .await
            .unwrap()
    );
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let length = loop {
            let n = stream.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(at) = bytes.windows(4).position(|p| p == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&bytes[..at]);
                let length: usize = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= at + 4 + length {
                    assert_eq!(bytes.len(), at + 4 + length);
                    break length;
                }
            }
        };
        let response = json!({"id":"fixture","status":"completed","output":[]}).to_string();
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
        length
    });
    crate::test_watchdog::watchdog(
        "src/control/driver/preparation_tests.rs: admitted_attempt_records_the_exact_sent_body_bytes_by_source",
        client.response_observed(
            client.prepare_response(request, Some(&accepted.thread_id)),
            CancellationToken::new(),
            None,
            model::http::UsageLimitAdmission::RespectSaved,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let sent = server.await.unwrap();
    assert_eq!(measured.total, sent as u64);
    let saved = control
        .store
        .database
        .call(move |db| Ok(crate::usage_totals::read_attempt(db, &attempt).unwrap()))
        .await
        .unwrap();
    assert_eq!(saved["input_bytes"], measured.to_value());
    assert_eq!(saved["input_bytes"]["total"], sent);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn cancelled_reply_notice_reaches_next_admission_without_changing_current_path() {
    let (_root, owner, control, first) = fixture("http://127.0.0.1:9/v1").await;
    let accepted: MessageAccepted = serde_json::from_value(
        control
            .store
            .execute(
                Request::new(
                    format!("{}:expected", owner.operation_epoch.current()),
                    Command::MessageAsk(crate::protocol::MessageAskArgs {
                        answer_schema: None,
                        to: None,
                        human: false,
                        sender_label: None,

                        deliver: crate::protocol::Deliver::Next,
                        thread_id: Some(first.thread_id.clone()),
                        text: "synthetic reply duty".into(),
                    }),
                ),
                None,
            )
            .await
            .unwrap()
            .result,
    )
    .unwrap();
    let admitted = ready(&control, &accepted).await;
    let result = control
        .store
        .execute(
            Request::new(
                format!("{}:cancel-duty", owner.operation_epoch.current()),
                Command::MessageCancel(crate::protocol::MessageCancelArgs {
                    message_ids: vec![accepted.message_id.clone()],
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(result["items"][0]["outcome"], "reply_cancelled");
    let thread = accepted.thread_id.clone();
    let event = format!("reply-cancelled-{}", accepted.message_id);
    let before = event.clone();
    let selection = admitted.selection;
    control
        .store
        .database
        .call(move |db| {
            assert_eq!(
                history::selection_revision(db, &thread, history::ThreadScope::Any)?,
                selection
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM delivery WHERE event_id=?1",
                    [before],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    let delivered = ready(&control, &accepted).await;
    assert!(delivered.events.contains(&event));
    // Repeated preparation reuses the same model-visible event node.
    ready(&control, &accepted).await;
    let node = format!("event-{event}");
    control
        .store
        .database
        .call(move |db| {
            let body: String =
                db.query_row("SELECT payload_json FROM node WHERE id=?1", [&node], |r| {
                    r.get(0)
                })?;
            assert!(body.contains("reply_cancelled"));
            assert!(body.contains(&accepted.message_id));
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM thread_path WHERE node_id=?1",
                    [node],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(unix)]
#[tokio::test]
async fn unknown_arguments_are_ignored_with_a_warning_and_other_calls_continue() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let slot = DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    let turn = snapshot.turn.clone();
    control.store.database.call(move |db| {
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'policy-attempt',?1,0,0,'fixture','fixture',0,'completed','{}','now')", [&turn])?;
        db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('policy-group','policy-attempt',?1,'running','now')", [&turn])?;
        for (i, name) in ["bad", "combined", "duplicate", "encoding", "unknown", "valid"].iter().enumerate() {
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('policy-group',?1,?2,'shell','{}','pending')", params![name,i as i64])?;
        }
        Ok(())
    }).await.unwrap();
    let marker = root.path().join("ran");
    let command = format!("printf yes > '{}'", marker.display());
    let duplicate_marker = root.path().join("duplicate-ran");
    let duplicate_command = format!("printf bad > '{}'", duplicate_marker.display());
    let duplicate_args = format!(
        r#"{{"command":"true","command":{}}}"#,
        json!(duplicate_command)
    );
    let response = model::ModelResponse::completed(json!({"status":"completed","output":[
        {"type":"function_call","name":"shell","call_id":"bad","arguments":"{\"command\":1}"},
        {"type":"function_call","name":"shell","call_id":"combined","arguments":"{\"command\":1,\"timeout\":2}"},
        {"type":"function_call","name":"shell","call_id":"duplicate","arguments":duplicate_args},
        {"type":"function_call","name":"shell","call_id":"encoding","arguments":json!({"command":"true","timeout":2,"input_encoding":"unsupported-encoding","initial_stdin":"x"}).to_string()},
        {"type":"function_call","name":"shell","call_id":"unknown","arguments":json!({"command":"true","timeout":2}).to_string()},
        {"type":"function_call","name":"shell","call_id":"valid","arguments":json!({"command":command}).to_string()}
    ]}),true).unwrap();
    run_tool_group(&control, &snapshot, &slot, "policy-group", response.calls)
        .await
        .unwrap();
    assert!(
        marker.exists(),
        "valid call did not run in warning-only mode"
    );
    assert!(
        !duplicate_marker.exists(),
        "duplicate call ran in warning-only mode"
    );
    let rows = control.store.database.call(|db| {
        let mut q = db.prepare("SELECT r.call_id, r.status, n.payload_json FROM tool_result r JOIN node n ON n.id=r.node_id WHERE r.group_id='policy-group' ORDER BY r.call_id")?;
        let rows = q.query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }).await.unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].1, "error");
    assert!(rows[0].2.contains("command"));
    assert_eq!(rows[1].1, "error");
    assert!(rows[1].2.contains("command"));
    assert!(rows[1].2.contains("timeout"));
    assert_eq!(rows[2].1, "error");
    assert!(rows[2].2.contains("Duplicate shell parameter command"));
    assert_eq!(rows[3].1, "error");
    for field in ["timeout", "input_encoding", "initial_stdin"] {
        assert!(rows[3].2.contains(field), "missing {field}: {}", rows[3].2);
    }
    assert!(rows[4].2.contains("timeout"));
    assert_ne!(rows[4].1, "error");
    assert!(rows[4].2.contains("Ignored unknown"));
    assert_ne!(rows[5].1, "error");
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_active_run_keeps_its_request_settings_after_reload() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let pinned = snapshot.clients.clone();
    let original = model_client(&control, &snapshot).unwrap();
    let mut changed = (*control.store.config).clone();
    changed.connections.get_mut("fixture").unwrap().base_url = "http://127.0.0.1:2/v1".into();
    changed
        .connections
        .get_mut("fixture")
        .unwrap()
        .extra_body
        .insert("synthetic_generation".into(), json!("new"));
    control.store.clients.adopt(&changed);
    let Next::Ready(refreshed) =
        next_with_clients(&control, &snapshot.thread, &snapshot.run, pinned.clone())
            .await
            .unwrap()
    else {
        panic!("expected preparing Run")
    };
    let body = json!({"model":"synthetic","input":[],"tools":[]});
    assert_eq!(
        original.wire_request(body.clone(), None).unwrap().0,
        model_client(&control, &refreshed)
            .unwrap()
            .wire_request(body.clone(), None)
            .unwrap()
            .0
    );
    assert_eq!(
        control
            .store
            .clients
            .get("fixture")
            .unwrap()
            .wire_request(body, None)
            .unwrap()
            .0["synthetic_generation"],
        "new"
    );
    close(control, owner).await;
    drop(root);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn extra_instructions_raw_json_and_saved_raw_snapshot_never_become_internal_bundles() {
    // Every lookalike body is decided directly in `instructions::extra_tests::
    // raw_json_and_a_saved_raw_snapshot_never_become_internal_bundles`; this joint
    // runs the saved-bundle lookalike through the driver, replay and inspection.
    let body = "shellboy-saved-instruction-bundle-v1\n{\"extra\":[],\"local\":\"literal prefix\"}";
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1").await;
    let snapshot = ready(&control, &accepted).await;
    std::fs::write(&snapshot.agents, body).unwrap();
    let fresh = turn_instructions(&control, &snapshot)
        .await
        .unwrap()
        .unwrap();
    let items =
        super::request::leading_items(&snapshot.agents, Some(&fresh), fresh.preamble.as_deref())
            .unwrap();
    assert_eq!(items.len(), 2);
    assert!(
        items[1]["content"][0]["text"]
            .as_str()
            .unwrap()
            .ends_with(body)
    );
    // Reopen the saved snapshot through the exact driver read boundary, after file changes.
    std::fs::write(&snapshot.agents, "changed on disk").unwrap();
    let replay = turn_instructions(&control, &snapshot)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fresh, replay);
    let details = control
        .store
        .database
        .call({
            let target = snapshot.thread.clone();
            move |db| Ok(super::super::db::thread_details(db, &target))
        })
        .await
        .unwrap()
        .unwrap();
    assert!(details.instruction_sources.is_none());
    // Standalone request inspection uses the same persisted kind, not body JSON fields.
    let inspection = crate::request_inspect::execute(
        crate::request_inspect::RequestOptions {
            thread_id: snapshot.thread.clone(),
            attempt_id: None,
            compare_attempt_id: None,
            body: true,
        },
        Some(root.path().join("config.toml")),
        Some(root.path().join("data")),
        root.path(),
    )
    .await;
    assert_eq!(inspection["ok"], true, "{inspection}");
    close(control, owner).await;
}

async fn enter_synthetic_recovery_wait(
    control: &Arc<Control>,
    accepted: &MessageAccepted,
    snapshot: &Snapshot,
) -> String {
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let attempt = id();
    assert!(
        admit_attempt(control, snapshot, &attempt, prepared, 0, 0)
            .await
            .unwrap()
    );
    let thread = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let turn = accepted.turn_id.clone().unwrap();
    let saved_attempt = attempt.clone();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            assert_eq!(
                model::request_path::fail_attempt(
                    &tx,
                    &saved_attempt,
                    &json!({"kind":"network","message":"synthetic pre-response failure"}),
                    "synthetic-failure",
                )?,
                super::super::state::AttemptTransition::Applied,
            );
            assert!(super::super::state::recover_turn_tx(
                &tx,
                &thread,
                &run,
                &turn,
                0,
                &ApiError::new(ErrorCode::IoFailed, "synthetic recovery boundary"),
            )?);
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    attempt
}

async fn seed_completed_outgoing_attachment(
    control: &Arc<Control>,
    root: &std::path::Path,
    accepted: &MessageAccepted,
    attempt: &str,
) -> (String, String, String, String) {
    let destination = control
        .store
        .execute(
            Request::new(
                format!(
                    "{}:attachment-destination",
                    control.store.operation_epoch.current()
                ),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let node = id();
    let attachment = id();
    let group = id();
    let call = "settlement-attachment-call".to_owned();
    let execution = id();
    let operation = format!(
        "{}:outgoing-attachment-{}",
        control.store.operation_epoch.current(),
        id()
    );
    let origin = json!({
        "kind":"shell","thread_id":accepted.thread_id,"run_id":accepted.run_id,
        "turn_id":accepted.turn_id,"execution_id":execution
    })
    .to_string();
    let run = accepted.run_id.clone().unwrap();
    let turn = accepted.turn_id.clone().unwrap();
    let attempt = attempt.to_owned();
    let target = destination.clone();
    let path = root
        .join("synthetic-outgoing.txt")
        .to_string_lossy()
        .into_owned();
    let source = node.clone();
    let saved_node = node.clone();
    let saved_operation = operation.clone();
    let saved_origin = origin.clone();
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        crate::history::append_node(
            &tx, &target, &saved_node, None, "event",
            &json!({"kind":"synthetic_outgoing_attachment","content":"OUTGOING_ATTACHMENT_BODY"}),
            "synthetic-outgoing",
        )?;
        tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES(?1,?2,?3,'completed','synthetic-group')",rusqlite::params![group,attempt,turn])?;
        tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES(?1,?2,0,'shell','{}','completed',?3)",rusqlite::params![group,call,execution])?;
        tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES(?1,?2,?3,'completed')",rusqlite::params![group,call,source])?;
        tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,ended_at,output_complete,end_reason)VALUES(?1,?2,?3,?1,'exited','/','{}','UTF-8','UTF-8','closed','synthetic-start','synthetic-end',1,'exited')",rusqlite::params![execution,run,turn])?;
        tx.execute("INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at)VALUES(?1,?2,?3,'file','external','synthetic-attachment')",rusqlite::params![attachment,source,path])?;
        tx.execute("INSERT INTO attachment_selection(thread_id,attachment_id,state,selected_at,selected_order,protected)VALUES(?1,?2,'active','synthetic-selection',0,1)",rusqlite::params![target,attachment])?;
        tx.execute("INSERT INTO attachment_delivery(node_id,thread_id,status,operation_id,origin_json,created_at,target_run_id)VALUES(?1,?2,'accepted',?3,?4,'synthetic-delivery',NULL)",rusqlite::params![source,target,saved_operation,saved_origin])?;
        assert_eq!(tx.query_row("SELECT status FROM attachment_delivery WHERE operation_id=?1", [&saved_operation], |r|r.get::<_,String>(0))?, "accepted");
        assert!(
            !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM tool_group_recovery_candidate WHERE group_id=?1)",
                [&group],
                |r| r.get::<_, bool>(0)
            )?
        );
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    (destination, node, operation, origin)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_rewind_stops_exact_waiting_run_and_preserves_held_input_body_and_receipt() {
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let _snapshot = ready(&control, &accepted).await;
    let thread = accepted.thread_id.clone();
    let turn = accepted.turn_id.clone().unwrap();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            crate::history::append_node(
                &tx,
                &thread,
                "recovery-tail",
                Some(&turn),
                "assistant_response",
                &json!({"role":"assistant","content":"tail"}),
                "synthetic-tail",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let accepted_input = control
        .store
        .execute(
            Request::new(
                format!("{}:admitted-input", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: true,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "ADMITTED_NOT_APPLIED_SENTINEL".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let admitted_id = accepted_input["message_id"].as_str().unwrap().to_owned();
    let snapshot = match next(
        &control,
        &accepted.thread_id,
        accepted.run_id.as_deref().unwrap(),
    )
    .await
    .unwrap()
    {
        Next::Ready(snapshot) => snapshot,
        _ => panic!("human input should keep the synthetic Run ready"),
    };
    let receipt_id = admitted_id.clone();
    let admitted_before = control.store.database.call(move |db| Ok(db.query_row(
        "SELECT state,path_admission,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1",
        [&receipt_id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?,r.get::<_,Option<String>>(4)?))
    )?)).await.unwrap();
    assert_eq!(admitted_before.0, "accepted");
    assert_eq!(admitted_before.1, "admitted");
    let admitted_payload_id = admitted_id.clone();
    let admitted_body_before: String = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT payload_json FROM node WHERE id=?1",
                [&admitted_payload_id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    let failed_attempt = enter_synthetic_recovery_wait(&control, &accepted, &snapshot).await;
    let finish_id = failed_attempt.clone();
    let finish_before = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT state,error_json,ended_at FROM model_attempt WHERE id=?1",
                [&finish_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )?)
        })
        .await
        .unwrap();
    let held = control
        .store
        .execute(
            Request::new(
                format!("{}:held", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "RECOVERY_INPUT_SENTINEL".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let held_id = held["message_id"].as_str().unwrap().to_owned();
    let detail = control
        .request(Request::new(
            format!("{}:recovery-hold", owner.operation_epoch.current()),
            Command::MessageGet(crate::protocol::MessageTarget {
                source_thread_id: None,
                message_id: held_id.clone(),
            }),
        ))
        .await
        .result
        .unwrap();
    assert_eq!(detail["held_by"], json!({"kind":"recovery_wait"}));
    let before_held = {
        let id = held_id.clone();
        control.store.database.call(move |db| Ok((
            db.query_row("SELECT payload_json FROM node WHERE id=?1", [&id], |r| r.get::<_,String>(0))?,
            db.query_row("SELECT state,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1", [&id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?)))?,
        ))).await.unwrap()
    };
    let (destination, outgoing_node, outgoing_operation, outgoing_origin) =
        seed_completed_outgoing_attachment(&control, root.path(), &accepted, &failed_attempt).await;
    let outgoing_body_id = outgoing_node.clone();
    let outgoing_body_before = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT payload_json FROM node WHERE id=?1",
                [&outgoing_body_id],
                |row| row.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    let response = control
        .request(Request::new(
            format!("{}:atomic-rewind", owner.operation_epoch.current()),
            Command::ThreadRewind(crate::protocol::ThreadRewindArgs {
                thread_id: Some(accepted.thread_id.clone()),
                node_id: accepted.message_id.clone(),
                exclude_node: false,
                dry_run: false,
                recovery_run_id: accepted.run_id.clone(),
            }),
        ))
        .await;
    assert!(response.ok, "{response:?}");
    let branch = response.result.as_ref().unwrap()["branch_thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let thread = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let tail = branch.clone();
    let before_body = before_held.0;
    let before_receipt = before_held.1;
    let original_message = accepted.message_id.clone();
    let original_turn = accepted.turn_id.clone().unwrap();
    let finish_after_id = failed_attempt.clone();
    let pending_message = held_id.clone();
    let admitted_after_id = admitted_id.clone();
    let admitted_body_expected = admitted_body_before.clone();
    let admitted_receipt_expected = admitted_before.clone();
    let outgoing_operation_after = outgoing_operation.clone();
    let outgoing_origin_expected = outgoing_origin.clone();
    let outgoing_node_expected = outgoing_node.clone();
    let outgoing_destination = destination.clone();
    let outgoing_body_expected = outgoing_body_before.clone();
    control.store.database.call(move |db| {
        let state: (String, String, i64) = db.query_row("SELECT r.state,u.state,u.generation FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1", [&run], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        assert_eq!(state, ("stopped".into(), "stopped".into(), 1));
        let path: Vec<String> = db.prepare("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal")?.query_map([&thread], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        assert_eq!(path, [original_message]);
        let body: String = db.query_row("SELECT payload_json FROM node WHERE id=?1", [&held_id], |r| r.get(0))?;
        let receipt: (String, Option<String>, Option<String>, Option<String>) = db.query_row("SELECT state,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1", [&held_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        assert_eq!(receipt.2.as_deref(), Some(original_turn.as_str()));
        assert_eq!((body, receipt), (before_body, before_receipt));
        let admitted_body: String = db.query_row("SELECT payload_json FROM node WHERE id=?1", [&admitted_after_id], |r|r.get(0))?;
        let admitted_receipt: (String,String,Option<String>,Option<String>,Option<String>,Option<String>) = db.query_row(
            "SELECT state,path_admission,hold_reason,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1",
            [&admitted_after_id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))
        )?;
        assert_eq!(admitted_receipt.0, "applied");
        assert_eq!(admitted_receipt.1, "admitted");
        assert_eq!(admitted_receipt.2.as_deref(), Some("terminal_after_path_admission"));
        assert_eq!(admitted_receipt.3.as_deref(), Some(run.as_str()));
        assert_eq!(admitted_receipt.4.as_deref(), Some(original_turn.as_str()));
        assert_eq!(admitted_receipt.5, admitted_receipt_expected.4);
        assert_eq!(admitted_body, admitted_body_expected);
        assert_eq!(db.query_row("SELECT count(*) FROM thread_path WHERE thread_id=?1 AND node_id=?2", [&tail,&admitted_after_id], |r|r.get::<_,i64>(0))?, 1);
        let delivery: (String,String,String) = db.query_row("SELECT status,thread_id,origin_json FROM attachment_delivery WHERE operation_id=?1", [&outgoing_operation_after], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        assert_eq!(delivery, ("held".into(), outgoing_destination, outgoing_origin_expected));
        let outgoing_body_after: String = db.query_row("SELECT payload_json FROM node WHERE id=?1", [&outgoing_node_expected], |r|r.get(0))?;
        assert_eq!(outgoing_body_after, outgoing_body_expected);
        let finish_after = db.query_row("SELECT state,error_json,ended_at FROM model_attempt WHERE id=?1", [&finish_after_id], |r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?)))?;
        assert_eq!(finish_after, finish_before, "original failed attempt FINISH is immutable");
        assert_eq!(db.query_row("SELECT count(*) FROM thread_path WHERE thread_id=?1 AND node_id='recovery-tail'", [&tail], |r| r.get::<_,i64>(0))?, 1);
        Ok(())
    }).await.unwrap();
    let replacement = control
        .store
        .execute(
            Request::new(
                format!("{}:after-rewind", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: true,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "AFTER_REWIND_SENTINEL".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let replacement_run = replacement["run_id"].as_str().unwrap().to_owned();
    let replacement_message = replacement["message_id"].as_str().unwrap().to_owned();
    assert_ne!(replacement_run, accepted.run_id.as_deref().unwrap());
    assert!(matches!(
        next(&control, &accepted.thread_id, &replacement_run)
            .await
            .unwrap(),
        Next::Ready(_)
    ));
    let thread = accepted.thread_id.clone();
    let original_message = accepted.message_id.clone();
    control
        .store
        .database
        .call(move |db| {
            let path: Vec<String> = db
                .prepare("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal")?
                .query_map([&thread], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let original_at = path
                .iter()
                .position(|node| node == &original_message)
                .unwrap();
            let pending_at = path
                .iter()
                .position(|node| node == &pending_message)
                .unwrap();
            let replacement_at = path
                .iter()
                .position(|node| node == &replacement_message)
                .unwrap();
            assert!(
                original_at < pending_at && pending_at < replacement_at,
                "{path:?}"
            );
            assert!(
                !path.iter().any(|node| node == "recovery-tail"),
                "old tail survived rewind: {path:?}"
            );
            let live_runs: i64 = db.query_row(
                "SELECT count(*) FROM run WHERE thread_id=?1 AND state='live'",
                [&thread],
                |r| r.get(0),
            )?;
            assert_eq!(live_runs, 1, "one replacement Run only");
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_rewind_refuses_retained_driver_without_cancelling_or_mutating() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let _snapshot = ready(&control, &accepted).await;
    let failed_attempt = enter_synthetic_recovery_wait(&control, &accepted, &_snapshot).await;
    let thread = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let slot = control
        .live
        .register_or_nudge_driver(&thread, run.clone(), &control.stop)
        .await
        .unwrap();
    let response = control
        .request(Request::new(
            format!("{}:refused-rewind", owner.operation_epoch.current()),
            Command::ThreadRewind(crate::protocol::ThreadRewindArgs {
                thread_id: Some(thread.clone()),
                node_id: accepted.message_id.clone(),
                exclude_node: false,
                dry_run: false,
                recovery_run_id: Some(run.clone()),
            }),
        ))
        .await;
    assert!(!response.ok);
    assert!(
        !slot.stop.is_cancelled(),
        "refusal must not cancel retained owner"
    );
    let attempt = failed_attempt.clone();
    let state: (String, String, i64, String) = control.store.database.call(move |db| Ok(db.query_row(
        "SELECT r.state,u.state,u.generation,(SELECT state FROM model_attempt WHERE id=?2) FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1", rusqlite::params![run,attempt], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    )?)).await.unwrap();
    assert_eq!(
        state,
        ("live".into(), "recovery_wait".into(), 0, "failed".into())
    );
    assert!(
        control
            .live
            .remove_driver_if_current(&thread, &slot.id)
            .await
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_rewind_group_boundary_failure_rolls_back_stop_path_branch_and_receipt() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let _snapshot = ready(&control, &accepted).await;
    let turn = accepted.turn_id.clone().unwrap();
    let thread = accepted.thread_id.clone();
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        crate::history::append_node(&tx, &thread, "synthetic-call", Some(&turn), "assistant_response",
            &json!({"item":{"type":"function_call","call_id":"atomic-call","name":"shell","arguments":"{}"}}), "call")?;
        crate::history::append_node(&tx, &thread, "synthetic-result", Some(&turn), "tool_result",
            &json!({"item":{"type":"function_call_output","call_id":"atomic-call","output":"done"}}), "result")?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let snapshot = ready(&control, &accepted).await;
    let failed_attempt = enter_synthetic_recovery_wait(&control, &accepted, &snapshot).await;
    let held = control
        .store
        .execute(
            Request::new(
                format!("{}:rollback-held", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(accepted.thread_id.clone()),
                    text: "ROLLBACK_BODY_SENTINEL".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let held_id = held["message_id"].as_str().unwrap().to_owned();
    let held_before_id = held_id.clone();
    let held_before = control
        .store
        .database
        .call(move |db| {
            Ok((
                db.query_row(
                    "SELECT payload_json FROM node WHERE id=?1",
                    [&held_before_id],
                    |r| r.get::<_, String>(0),
                )?,
                db.query_row(
                    "SELECT state,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1",
                    [&held_before_id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                        ))
                    },
                )?,
            ))
        })
        .await
        .unwrap();
    let (_destination, _outgoing_node, outgoing_operation, _outgoing_origin) =
        seed_completed_outgoing_attachment(&control, _root.path(), &accepted, &failed_attempt)
            .await;
    let outgoing_operation_before = outgoing_operation.clone();
    let outgoing_before = control.store.database.call(move |db| Ok(db.query_row(
        "SELECT status,thread_id,origin_json,(SELECT payload_json FROM node WHERE id=attachment_delivery.node_id) FROM attachment_delivery WHERE operation_id=?1",
        [&outgoing_operation_before], |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))
    )?)).await.unwrap();
    assert_eq!(outgoing_before.0, "accepted");
    let before_path = accepted.thread_id.clone();
    let before_run = accepted.run_id.clone().unwrap();
    let before = control.store.database.call(move |db| {
        let path: Vec<String> = db.prepare("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal")?.query_map([&before_path], |r|r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let state: (String,String,i64) = db.query_row("SELECT r.state,u.state,u.generation FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1", [&before_run], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let branches: i64 = db.query_row("SELECT count(*) FROM thread WHERE parent_thread_id=?1 AND branch_kind='rewind'", [&before_path], |r|r.get(0))?;
        let finish: (String,Option<String>,Option<String>) = db.query_row("SELECT state,error_json,ended_at FROM model_attempt WHERE turn_id=(SELECT id FROM turn WHERE run_id=?1)", [&before_run], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok((path,state,branches,finish))
    }).await.unwrap();
    let response = control
        .request(Request::new(
            format!("{}:rollback-rewind", owner.operation_epoch.current()),
            Command::ThreadRewind(crate::protocol::ThreadRewindArgs {
                thread_id: Some(accepted.thread_id.clone()),
                node_id: "synthetic-call".into(),
                exclude_node: false,
                dry_run: false,
                recovery_run_id: accepted.run_id.clone(),
            }),
        ))
        .await;
    assert!(!response.ok, "cutting an incomplete tool group must refuse");
    let error = response.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::InvalidState);
    assert_eq!(
        error.message,
        "fork would split tool calls from their complete results"
    );
    let after_thread = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let after = control.store.database.call(move |db| {
        let path: Vec<String> = db.prepare("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal")?.query_map([&after_thread], |r|r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let state: (String,String,i64) = db.query_row("SELECT r.state,u.state,u.generation FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1", [&run], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let branches: i64 = db.query_row("SELECT count(*) FROM thread WHERE parent_thread_id=?1 AND branch_kind='rewind'", [&after_thread], |r|r.get(0))?;
        let finish: (String,Option<String>,Option<String>) = db.query_row("SELECT state,error_json,ended_at FROM model_attempt WHERE turn_id=(SELECT id FROM turn WHERE run_id=?1)", [&run], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let attachment: (String,String,String,String) = db.query_row("SELECT status,thread_id,origin_json,(SELECT payload_json FROM node WHERE id=attachment_delivery.node_id) FROM attachment_delivery WHERE operation_id=?1", [&outgoing_operation], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        assert_eq!(attachment,outgoing_before);
        let body: String = db.query_row("SELECT payload_json FROM node WHERE id=?1", [&held_id], |r|r.get(0))?;
        let receipt: (String,Option<String>,Option<String>,Option<String>) = db.query_row("SELECT state,run_id,turn_id,result_json FROM receipt WHERE message_node_id=?1", [&held_id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        assert_eq!((body,receipt),held_before);
        Ok((path,state,branches,finish))
    }).await.unwrap();
    assert_eq!(
        after, before,
        "all writes before canonical group validation must roll back"
    );
    drop(snapshot);
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_rewind_terminal_reply_creates_run_after_path_rewrite() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let _initial = ready(&control, &accepted).await;
    let thread = accepted.thread_id.clone();
    let turn = accepted.turn_id.clone().unwrap();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            crate::history::append_node(
                &tx,
                &thread,
                "reply-rewind-tail",
                Some(&turn),
                "assistant_response",
                &json!({"role":"assistant","content":"tail"}),
                "tail",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let snapshot = ready(&control, &accepted).await;
    let _failed_attempt = enter_synthetic_recovery_wait(&control, &accepted, &snapshot).await;
    let origin = crate::protocol::Origin {
        instance_id: owner.instance_id.clone(),
        thread_id: accepted.thread_id.clone(),
        run_id: accepted.run_id.clone().unwrap(),
        turn_id: accepted.turn_id.clone().unwrap(),
        execution_id: "synthetic-reply-sender".into(),
        token: "synthetic-token".into(),
    };
    let sender = crate::protocol::sender::recorded(Some(&origin), None, false);
    let sender_json = serde_json::to_string(&sender).unwrap();
    let reply_node = id();
    let reply_id = reply_node.clone();
    let source_thread = accepted.thread_id.clone();
    let source_turn = accepted.turn_id.clone().unwrap();
    let old_run = accepted.run_id.clone().unwrap();
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        crate::history::append_node(&tx, &source_thread, &reply_node, Some(&source_turn), "user",
            &json!({"role":"user","content":[{"type":"input_text","text":"pending model reply duty"}]}), "reply")?;
        tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,path_admission,created_at,result_json)VALUES(?1,?1,?2,?3,?1,?4,?5,'applied','admitted','synthetic-reply',?6)",rusqlite::params![reply_node,sender_json,source_thread,old_run,source_turn,json!({"expect_reply":true,"to_human":false,"reply":{"state":"pending"}}).to_string()])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();

    // Run the saved writer transaction without applying wakes so no driver/provider starts.
    let effects = control
        .store
        .execute(
            Request::new(
                format!("{}:reply-order-rewind", owner.operation_epoch.current()),
                Command::ThreadRewind(crate::protocol::ThreadRewindArgs {
                    thread_id: Some(accepted.thread_id.clone()),
                    node_id: accepted.message_id.clone(),
                    exclude_node: false,
                    dry_run: false,
                    recovery_run_id: accepted.run_id.clone(),
                }),
            ),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        effects.quiet_wake_threads.as_slice(),
        std::slice::from_ref(&accepted.thread_id)
    );
    let thread = accepted.thread_id.clone();
    let old_run = accepted.run_id.clone().unwrap();
    let reply_node_after = reply_id.clone();
    let (new_run, path, receipt, event) = control.store.database.call(move |db| {
        let new_run: String = db.query_row("SELECT id FROM run WHERE thread_id=?1 AND state='live'", [&thread], |r|r.get(0))?;
        let path: Vec<String> = db.prepare("SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal")?.query_map([&thread], |r|r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let old_state: String = db.query_row("SELECT state FROM run WHERE id=?1", [&old_run], |r|r.get(0))?;
        assert_eq!(old_state, "stopped");
        let receipt = crate::control::db::message_details(db, &reply_node_after).unwrap();
        // The notice is untargeted until admitted; its delivery wakes the new Run.
        let event: (String,Option<String>,String) = db.query_row("SELECT e.kind,d.recipient_id,e.payload_ref_json FROM event e JOIN delivery d ON d.event_id=e.id WHERE e.id=?1 AND e.target_run_id IS NULL AND d.state='pending'", [format!("reply-outcome-{reply_node_after}")], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok((new_run,path,receipt,event))
    }).await.unwrap();
    assert_eq!(
        path.as_slice(),
        std::slice::from_ref(&accepted.message_id),
        "new Run is created only after canonical rewind"
    );
    assert_eq!(
        receipt.delivery_status,
        crate::protocol::DeliveryStatus::Applied
    );
    assert_eq!(
        receipt.run_id.as_deref(),
        Some(accepted.run_id.as_deref().unwrap())
    );
    assert_eq!(
        receipt.turn_id.as_deref(),
        Some(accepted.turn_id.as_deref().unwrap())
    );
    assert_eq!(receipt.sender, sender);
    assert_eq!(
        receipt
            .reply
            .as_ref()
            .and_then(|reply| reply["state"].as_str()),
        Some("ignored")
    );
    assert_eq!(event.0, "reply_outcome");
    assert_eq!(event.1.as_deref(), Some(new_run.as_str()));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&event.2).unwrap()["message_id"],
        reply_id
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn stopped_http_reply_returning_late_publishes_one_keyed_retirement() {
    use crate::protocol::{EventsWaitArgs, PaintedReply};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (_root, owner, control, accepted) =
        fixture(&format!("http://{}/v1", listener.local_addr().unwrap())).await;
    let thread = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let (received, at_barrier) = tokio::sync::oneshot::channel();
    let (release, resume) = tokio::sync::oneshot::channel();
    *control.received_reply_barrier.lock().unwrap() = Some((received, resume));
    let (painted, finish_response) = tokio::sync::oneshot::channel();
    let events = |cursor, timeout_ms| {
        Request::new(
            format!("{}:{}", owner.operation_epoch.current(), id()),
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: cursor,
                thread_ids: vec![thread.clone()],
                timeout_ms,
                include_text: true,
                include_reasoning_activity: false,
                include_output: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
        )
    };
    let server = async {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line.to_ascii_lowercase());
        }
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .unwrap()
            .trim()
            .parse::<usize>()
            .unwrap();
        stream.read_exact(&mut vec![0; length]).await.unwrap();
        let response = json!({"id":"late","status":"completed","output":[{"type":"message","id":"late-item","role":"assistant","status":"completed","content":[{"type":"output_text","text":"not selected"}]}]});
        let sse = |event: Value| {
            format!(
                "event: {}\r\ndata: {event}\r\n\r\n",
                event["type"].as_str().unwrap()
            )
        };
        let delta = sse(
            json!({"type":"response.output_text.delta","item_id":"late-item","content_index":0,"delta":"not selected"}),
        );
        let terminal = sse(
            json!({"type":"response.output_item.done","output_index":0,"item":response["output"][0]}),
        ) + &sse(json!({"type":"response.completed","response":response}));
        stream.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{delta}", delta.len() + terminal.len()).as_bytes()).await.unwrap();
        finish_response.await.unwrap();
        stream
            .get_mut()
            .write_all(terminal.as_bytes())
            .await
            .unwrap();
    };
    let (attempt, key, cursor) = crate::test_watchdog::watchdog(
        "src/control/driver/preparation_tests.rs: stopped_http_reply_returning_late_publishes_one_keyed_retirement",
        async {
            let baseline = control.request(events(None, 0)).await.result.unwrap();
            let mut cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
            control.kick_quiet(thread.clone()).await;
            let observe = async {
                loop {
                    let live = control.request(events(Some(cursor), crate::test_watchdog::WATCHDOG.as_millis() as u64)).await.result.unwrap();
                    cursor = live["change_cursor"].as_str().unwrap().to_owned();
                    if let Some(frame) = live["live_text"].as_array().unwrap().iter().find(|frame| {
                        frame["deltas"].as_array().unwrap().iter().any(|delta| delta["text"] == "not selected")
                    }) {
                        painted.send(()).unwrap();
                        break (frame["attempt_id"].as_str().unwrap().to_owned(), frame["reply_id"].as_str().unwrap().to_owned(), cursor);
                    }
                }
            };
            let ((), (attempt, key, cursor)) = tokio::join!(server, observe);
            at_barrier.await.unwrap();
            control.request(Request::new(
                format!("{}:{}", owner.operation_epoch.current(), id()),
                Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone())),
            )).await.result.unwrap();
            release.send(()).unwrap();
            let settled = super::super::wait::observe(control.clone(), id(), crate::protocol::WaitArgs {
                conditions: vec![crate::protocol::WaitCondition::RunEnded { run_id: run }],
                timeout_ms: 10_000, settlement_cursor: None,
            }, None, CancellationToken::new()).await.unwrap();
            assert_eq!(settled["status"], "satisfied");
            (attempt, key, cursor)
        },
    ).await.unwrap();
    let terminal = control
        .request(events(Some(cursor), 0))
        .await
        .result
        .unwrap();
    let ends = terminal["attempt_ends"].as_array().unwrap();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["attempt_id"], attempt);
    assert_eq!(ends[0]["reply_id"], key);
    assert_eq!(ends[0]["outcome"], "not_adopted");
    let cut = control
        .request(Request::new(
            format!("{}:{}", owner.operation_epoch.current(), id()),
            Command::ConversationObserve(crate::protocol::ConversationObserveArgs {
                display: None,
                thread_id: thread.clone(),
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 49,
                after: 0,
                observe_node_ids: Vec::new(),
                painted: Some(PaintedReply {
                    instance_id: owner.instance_id.clone(),
                    thread_id: thread,
                    reply_id: key.clone(),
                    start: 0,
                    end: "not selected".len() as u64,
                    sha256: crate::digest::sha256_hex(b"not selected"),
                }),
            }),
        ))
        .await
        .result
        .unwrap();
    assert_eq!(cut["painted"]["state"], "saved");
    assert_eq!(cut["painted"]["window_matches"], true);
    let replies: Vec<_> = cut["window"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "assistant_response")
        .collect();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["node_id"], key);
    let window = control
        .request(Request::new(
            format!("{}:{}", owner.operation_epoch.current(), id()),
            Command::HistoryWindow(
                serde_json::from_value(json!({
                    "thread_id": accepted.thread_id, "include_placement": true, "items": true,
                    "terminal_reply_id": key,
                }))
                .unwrap(),
            ),
        ))
        .await
        .result
        .unwrap();
    let placement = &window["placement"]["terminal"];
    assert_eq!(placement["reply_id"], key);
    assert_eq!(placement["state"], "saved");
    assert_eq!(
        placement["position"]["ordinal"],
        replies[0]["selection"]["ordinal"]
    );
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn received_attempt_is_not_adopted_after_interrupt_and_run_carries_next_turn() {
    received_attempt_fence(false).await;
    received_attempt_fence(true).await;
}

async fn received_attempt_fence(truncated: bool) {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &snapshot.thread,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let attempt = "received-before-interrupt";
    assert!(
        admit_attempt(&control, &snapshot, attempt, prepared.clone(), 0, 0)
            .await
            .unwrap()
    );
    let response = if truncated {
        let raw =
            json!({"id":"received","status":"incomplete","usage":{"input_tokens":17},"output":[]});
        control
            .store
            .database
            .call(move |db| {
                model::request_path::incomplete_attempt(
                    db,
                    attempt,
                    &json!({"error":{"kind":"output_limit"},"raw_response":raw}),
                    &now(),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        model::ModelResponse::truncated(
            model::http::AttemptFailure::from(model::ModelError::new("output_limit", "fixture")),
            shellboy_protocol::history_reply::AttemptOutputLimit {
                stop: true,
                sent_max_tokens: Some(1234),
                source: Some(shellboy_protocol::history_reply::OutputLimitSource::ThreadOverride),
                connection: "fixture".into(),
            },
        )
    } else {
        let response = model::ModelResponse::completed(json!({"id":"received","status":"completed","usage":{"input_tokens":17},"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"not selected"}]}]}), false).unwrap();
        model::request_path::persist_received_attempt(
            &control.store.database,
            attempt,
            model::request_path::AttemptKind::Conversation,
            false,
            &Ok(response.clone()),
        )
        .await
        .unwrap();
        response
    };
    let queued = control
        .store
        .execute(
            Request::new(
                format!("{}:queued", owner.operation_epoch.current()),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(snapshot.thread.clone()),
                    text: "carry into successor".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap();
    let queued = queued.result["message_id"].as_str().unwrap().to_owned();
    let interruption = super::super::turn_interrupt::admit_locked(
        &control,
        &snapshot.thread,
        &snapshot.turn,
        None,
    )
    .await
    .unwrap();
    assert_eq!(interruption["requested"], true);
    assert!(
        !adopt_response(
            &control,
            &snapshot,
            attempt,
            &response,
            prepared,
            None,
            Vec::new()
        )
        .await
        .unwrap()
    );
    super::super::turn_interrupt::acknowledge(&control, &snapshot.thread, &snapshot.run)
        .await
        .unwrap();
    let (old_turn, run, thread) = (
        snapshot.turn.clone(),
        snapshot.run.clone(),
        snapshot.thread.clone(),
    );
    control.store.database.call(move |db| {
        let result = db.query_row("SELECT state,json_extract(input_manifest_json,'$.adoption.outcome'),json_extract(input_manifest_json,'$.adoption.reason'),ended_at FROM model_attempt WHERE id=?1",[attempt],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
        assert_eq!((&*result.0,&*result.1,&*result.2),(if truncated { "incomplete" } else { "completed" },"not_adopted","turn_fenced"));
        assert_eq!(db.query_row("SELECT response_id,json_extract(usage_json,'$.input_tokens') FROM model_attempt WHERE id=?1", [attempt], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?, ("received".into(),17));
        assert!(!result.3.is_empty());
        assert_eq!(db.query_row("SELECT count(*) FROM node WHERE turn_id=?1 AND kind IN ('assistant_response','incomplete_response')",[&old_turn],|r|r.get::<_,i64>(0))?,0);
        let receipt = crate::control::db::message_details(db, &queued)?;
        assert_eq!(receipt.delivery_status, crate::protocol::DeliveryStatus::Applied);
        assert_eq!(receipt.run_id.as_deref(), Some(run.as_str()));
        assert_eq!(receipt.turn_id.as_deref(), Some(old_turn.as_str()));
        assert_eq!(receipt.context.hold_reason.as_deref(), Some("carried_after_turn_interruption"));
        let window = crate::history::window(db, &serde_json::from_value(serde_json::json!({
            "thread_id": thread, "node_id": queued, "before": 0, "after": 0
        })).unwrap())?;
        assert_eq!(window.items[0].node_id, queued);
        Ok(())
    }).await.unwrap();
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn extra_instruction_warning_survives_snapshot_replay() {
    use crate::protocol::{LayerArgs, StatusArgs};
    use shellboy_protocol::thread_reply::InstructionWarningReason;
    let (root, owner, control, accepted) = fixture("http://127.0.0.1:1").await;
    let missing = root.path().join("missing.md");
    let good = root.path().join("good.md");
    std::fs::write(&good, "valid common instructions").unwrap();
    for (order, path) in [&missing, &good].into_iter().enumerate() {
        let response = control
            .request(Request::new(
                format!(
                    "{}:layer-warning-{order}",
                    control.store.operation_epoch.current()
                ),
                Command::LayerAdd(LayerArgs {
                    thread_id: None,
                    owner: None,
                    id: Some(format!("warning-{order}")),
                    file: Some(path.to_str().unwrap().into()),
                    text: None,
                    order: Some(order as i64),
                    registration_id: None,
                    enabled: None,
                }),
            ))
            .await;
        assert!(response.ok, "{:?}", response.error);
    }

    let snapshot = ready(&control, &accepted).await;
    let prompt = turn_instructions(&control, &snapshot)
        .await
        .unwrap()
        .unwrap();
    let project_items = |head: &crate::instructions::CapturedHead| {
        super::request::leading_items(&snapshot.agents, Some(head), head.preamble.as_deref())
            .unwrap()
    };
    std::fs::write(&missing, "made available after preparation").unwrap();
    let replay = turn_instructions(&control, &snapshot)
        .await
        .unwrap()
        .unwrap();
    for head in [&prompt, &replay] {
        let items = project_items(head);
        let contains = |marker: &str| {
            items.iter().any(|item| {
                item["role"] == "developer"
                    && item["content"][0]["text"]
                        .as_str()
                        .is_some_and(|text| text.contains(marker))
            })
        };
        assert!(contains("valid common instructions"));
        assert!(!contains("made available after preparation"));
    }
    let thread_id = snapshot.thread.clone();
    let run_id = snapshot.run.clone();
    let instance = owner.instance_id.clone();
    let epoch = control.store.operation_epoch.current();
    let (thread, status) = control
        .store
        .database
        .call(move |db| {
            let thread = super::super::db::thread_details(db, &thread_id).unwrap();
            let status = crate::status::snapshot(
                db,
                &StatusArgs {
                    run_id: Some(run_id.clone()),
                    all: true,
                    ..StatusArgs::default()
                },
                &instance,
                &epoch,
            )
            .unwrap();
            Ok((thread, status))
        })
        .await
        .unwrap();
    let run = status
        .page
        .items
        .iter()
        .find(|item| item.kind == "run")
        .unwrap();
    assert_eq!(run.instruction_warning_count, Some(1));
    let warning = thread
        .instruction_warnings
        .iter()
        .find(|warning| warning.path == missing)
        .expect("missing source warning");
    assert_eq!(warning.reason, InstructionWarningReason::NotFound);
    assert!(thread.recovery_reason.is_none());
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn selected_reply_keeps_reserved_id_across_producer_close_and_adoption() {
    selected_reply_adoption_cut(false, false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn selected_reply_output_limit_keeps_the_reserved_id() {
    selected_reply_adoption_cut(true, false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn selected_reply_proof_ceiling_preserves_saved_membership() {
    selected_reply_adoption_cut(false, true).await;
}

async fn selected_reply_adoption_cut(limited: bool, large: bool) {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let attempt = id();
    assert!(
        admit_attempt(&control, &snapshot, &attempt, prepared.clone(), 0, 0)
            .await
            .unwrap()
    );
    let reply_id = id();
    control.change_clock.reserve_reply(
        &snapshot.thread,
        &snapshot.run,
        &snapshot.turn,
        &attempt,
        reply_id.clone(),
    );
    let observe = |node_id: Option<String>, painted: &[u8]| {
        control.store.observe_conversation(
            crate::protocol::ConversationObserveArgs {
                display: None,
                thread_id: snapshot.thread.clone(),
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id,
                expect_node_id: None,
                before: 0,
                after: 0,
                painted: Some(crate::protocol::PaintedReply {
                    instance_id: control.store.instance_id.clone(),
                    thread_id: snapshot.thread.clone(),
                    reply_id: reply_id.clone(),
                    start: 0,
                    end: 7,
                    sha256: crate::digest::sha256_hex(painted),
                }),
            },
            "reply-cut-witness",
            false,
            tokio_util::sync::CancellationToken::new(),
        )
    };
    let producer = control
        .admit_live_stream(&snapshot.thread, &attempt, None)
        .await;
    assert!(producer.record(0, "visi", false));
    assert!(producer.record(0, "private", true));
    assert!(producer.record(4, "ble", false));
    drop(producer);
    let before = observe(Some(reply_id.clone()), b"visible")
        .await
        .unwrap()
        .result;
    assert_eq!(before["live"]["reply_id"], reply_id);
    assert_eq!(before["live"]["text"], "visible");
    assert_eq!(before["painted"]["state"], "live");
    let suffix = if large {
        "a".repeat(crate::protocol::MAX_BODY_BYTES as usize)
    } else {
        " answer".into()
    };
    let mut raw = json!({"id":"response","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"vi"},{"type":"output_text","text":"si"}]},{"type":"function_call","name":"shell","call_id":"call-proof","arguments":"{\"command\":\"echo proof\"}"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":format!("ble{suffix}")}]}]});
    if large {
        raw["output"][0]["content"] =
            json!([{"type":"output_text","text":format!("visible{suffix}")}]);
    }
    let response = if limited {
        raw["status"] = json!("incomplete");
        let mut failure =
            model::http::AttemptFailure::from(model::ModelError::new("output_limit", "fixture"));
        failure.raw_response = Some(raw.clone());
        let saved = attempt.clone();
        control
            .store
            .database
            .call(move |db| {
                model::request_path::incomplete_attempt(
                    db,
                    &saved,
                    &json!({"error":{"kind":"output_limit"},"raw_response":raw}),
                    &now(),
                )?;
                Ok(())
            })
            .await
            .unwrap();
        model::ModelResponse::truncated(
            failure,
            shellboy_protocol::history_reply::AttemptOutputLimit {
                stop: true,
                sent_max_tokens: Some(32),
                source: None,
                connection: "fixture".into(),
            },
        )
    } else {
        let response = model::ModelResponse::completed(raw, true).unwrap();
        model::request_path::persist_received_attempt(
            &control.store.database,
            &attempt,
            model::request_path::AttemptKind::Conversation,
            false,
            &Ok(response.clone()),
        )
        .await
        .unwrap();
        response
    };
    assert_eq!(
        observe(None, b"visible").await.unwrap().result["painted"]["state"],
        "live"
    );
    control.store.database.call(|db| {
        db.execute_batch("CREATE TEMP TRIGGER reject_reply_cut_fixture BEFORE INSERT ON node WHEN NEW.kind='assistant_response' BEGIN SELECT RAISE(ABORT,'fixture'); END")?;
        Ok(())
    }).await.unwrap();
    assert!(
        adopt_response(
            &control,
            &snapshot,
            &attempt,
            &response,
            prepared.clone(),
            None,
            Vec::new()
        )
        .await
        .is_err()
    );
    let after_rollback = observe(None, b"visible").await.unwrap().result;
    assert_eq!(after_rollback["live"]["text"], "visible");
    assert_eq!(after_rollback["painted"]["state"], "live");
    control
        .store
        .database
        .call(|db| {
            db.execute_batch("DROP TRIGGER reject_reply_cut_fixture")?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        adopt_response(
            &control,
            &snapshot,
            &attempt,
            &response,
            prepared.clone(),
            None,
            Vec::new()
        )
        .await
        .unwrap()
    );
    let saved = observe(Some(reply_id.clone()), b"visible")
        .await
        .unwrap()
        .result;
    assert!(saved.get("live").is_none());
    assert_eq!(saved["window"]["items"][0]["node_id"], reply_id);
    assert_eq!(saved["painted"]["state"], "saved");
    assert_eq!(saved["painted"]["window_matches"], !large);
    assert!(saved["read_sequence"].as_u64().unwrap() > before["read_sequence"].as_u64().unwrap());
    assert!(
        !adopt_response(
            &control,
            &snapshot,
            &attempt,
            &response,
            prepared,
            None,
            Vec::new()
        )
        .await
        .unwrap()
    );
    let earlier_id = before["window"]["items"][0]["node_id"].as_str().unwrap();
    let outside = observe(Some(earlier_id.to_owned()), b"changed")
        .await
        .unwrap()
        .result;
    assert_eq!(outside["window"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(outside["window"]["items"][0]["node_id"], earlier_id);
    assert_eq!(outside["painted"]["state"], "saved");
    assert_eq!(outside["painted"]["window_matches"], false);
    assert_eq!(outside["window"]["total"], saved["window"]["total"]);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn selected_reply_replacement_fences_late_adoption() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &accepted.thread_id,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let a = id();
    assert!(
        admit_attempt(&control, &snapshot, &a, prepared.clone(), 0, 0)
            .await
            .unwrap()
    );
    let old_reply = id();
    control.change_clock.reserve_reply(
        &snapshot.thread,
        &snapshot.run,
        &snapshot.turn,
        &a,
        old_reply.clone(),
    );
    let producer = control.admit_live_stream(&snapshot.thread, &a, None).await;
    assert!(producer.record(0, "obsolete", false));
    let response = model::ModelResponse::completed(json!({"id":"old-response","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"obsolete"}]}]}), true).unwrap();
    model::request_path::persist_received_attempt(
        &control.store.database,
        &a,
        model::request_path::AttemptKind::Conversation,
        false,
        &Ok(response.clone()),
    )
    .await
    .unwrap();
    let b = id();
    assert!(
        admit_attempt(&control, &snapshot, &b, prepared.clone(), 0, 0)
            .await
            .unwrap()
    );
    let successor = id();
    let clock = control.change_clock.clone();
    let (thread, run, turn) = (
        snapshot.thread.clone(),
        snapshot.run.clone(),
        snapshot.turn.clone(),
    );
    let next_id = successor.clone();
    let (entered, held) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let replacement = control
        .store
        .database
        .try_call(move |_| {
            let _ = entered.send(());
            if wait.recv().is_ok() {
                clock.reserve_reply(&thread, &run, &turn, &b, next_id);
                assert!(
                    clock
                        .live_text_guard(&thread, &b)
                        .record(0, "successor", false)
                );
            }
            Ok(())
        })
        .unwrap();
    crate::test_watchdog::watchdog("replacement holds the writer", held)
        .await
        .unwrap()
        .unwrap();
    let admission = control.store.admit_conversation(
        crate::protocol::ConversationObserveArgs {
            display: None,
            thread_id: snapshot.thread.clone(),
            observe_node_ids: Vec::new(),
            ordinal: None,
            node_id: None,
            expect_node_id: None,
            before: 0,
            after: 0,
            painted: Some(crate::protocol::PaintedReply {
                instance_id: control.store.instance_id.clone(),
                thread_id: snapshot.thread.clone(),
                reply_id: old_reply.clone(),
                start: 0,
                end: 8,
                sha256: crate::digest::sha256_hex(b"obsolete"),
            }),
        },
        "reply-replacement-witness",
        false,
        tokio_util::sync::CancellationToken::new(),
    );
    let admitted =
        crate::test_watchdog::watchdog("selected cut admitted behind replacement", admission)
            .await
            .unwrap()
            .unwrap();
    tokio::pin!(admitted);
    assert!(futures_util::poll!(admitted.as_mut()).is_pending());
    release.send(()).unwrap();
    let observed = crate::test_watchdog::watchdog("selected cut after replacement", admitted)
        .await
        .unwrap()
        .unwrap()
        .result;
    replacement.receive().await.unwrap();
    assert!(!producer.record(8, "late", false));
    drop(producer);
    assert!(
        !adopt_response(
            &control,
            &snapshot,
            &a,
            &response,
            prepared,
            None,
            Vec::new()
        )
        .await
        .unwrap()
    );
    assert_eq!(observed["painted"]["state"], "not_kept");
    assert_eq!(observed["live"]["reply_id"], successor);
    assert_eq!(observed["live"]["text"], "successor");
    let absent = control
        .store
        .execute(
            Request::new(
                format!("{}:rejected-reply-history", owner.operation_epoch.current()),
                Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                    include_placement: false,
                    outstanding_operation_ids: Vec::new(),
                    terminal_reply_id: None,
                    thread_id: snapshot.thread.clone(),
                    node_id: Some(old_reply),
                    ordinal: None,
                    expect_node_id: None,
                    before: 0,
                    after: 0,
                    include_observation: false,
                    observe_node_ids: vec![],
                    items: false,
                    excerpt_chars: 0,
                }),
            ),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(absent.code, ErrorCode::CursorExpired);
    drop(snapshot);
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn selected_reply_stop_saves_the_painted_reply_without_a_live_successor() {
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let snapshot = ready(&control, &accepted).await;
    let prepared = Arc::new(
        control
            .attachments
            .prepare_at_revision(
                &snapshot.thread,
                CancellationToken::new(),
                false,
                snapshot.selection,
            )
            .await
            .unwrap(),
    );
    let attempt = id();
    assert!(
        admit_attempt(&control, &snapshot, &attempt, prepared, 0, 0)
            .await
            .unwrap()
    );
    let reply_id = id();
    control.change_clock.reserve_reply(
        &snapshot.thread,
        &snapshot.run,
        &snapshot.turn,
        &attempt,
        reply_id.clone(),
    );
    let producer = control
        .admit_live_stream(&snapshot.thread, &attempt, None)
        .await;
    assert!(producer.record(0, "live", false));
    let observe = || {
        control.store.observe_conversation(
        serde_json::from_value(json!({"thread_id":snapshot.thread,"display":{},"before":0,"after":0,"painted":{
            "instance_id":control.store.instance_id,"thread_id":snapshot.thread,"reply_id":reply_id,
            "start":0,"end":4,"sha256":crate::digest::sha256_hex(b"live")
        }})).unwrap(), "reply-stop-witness", false, tokio_util::sync::CancellationToken::new())
    };
    assert_eq!(observe().await.unwrap().result["painted"]["state"], "live");
    control
        .store
        .execute(
            Request::new(
                format!("{}:reply-stop", owner.operation_epoch.current()),
                Command::RunStop(crate::protocol::RunStopTarget::exact(snapshot.run.clone())),
            ),
            None,
        )
        .await
        .unwrap();
    assert!(!producer.record(4, "late", false));
    drop(producer);
    let after = observe().await.unwrap().result;
    assert!(after.get("live").is_none());
    assert_eq!(after["painted"]["state"], "saved");
    assert_eq!(after["painted"]["window_matches"], true);
    assert_eq!(after["tail_node_id"], reply_id);
    drop(snapshot);
    close(control, owner).await;
}

#[cfg(unix)]
type HoldUiUpdate =
    shellboy_tui::ui_update::UiUpdate<ApiError, crate::shared::content_filter::ContentFilterFacts>;

#[cfg(unix)]
struct SelectedHoldWitness {
    ui: shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
    actions: shellboy_tui::action_channel::ActionSender<crate::client_operation::ClientOperation>,
    updates: tokio::sync::mpsc::Receiver<
        shellboy_tui::ui_update::UiUpdate<
            ApiError,
            crate::shared::content_filter::ContentFilterFacts,
        >,
    >,
    waits: tokio::sync::mpsc::Receiver<crate::ipc::Invocation>,
    dispatch: tokio::sync::mpsc::Sender<crate::ipc::Invocation>,
    reads: Arc<std::sync::Mutex<Vec<&'static str>>>,
    delayed: Option<crate::ipc::Invocation>,
    late: Option<HoldUiUpdate>,
    client: tokio::task::JoinHandle<Result<(), ApiError>>,
    server: crate::ipc::LocalServer,
}

#[cfg(unix)]
impl SelectedHoldWitness {
    async fn attach(
        owner: &DataOwner,
        control: &Arc<Control>,
        cwd: &std::path::Path,
        thread: &str,
        covered: bool,
    ) -> Self {
        use crate::ipc::{Invocation, LocalServer};
        use shellboy_tui::ui_update::UiUpdate;
        use tokio::sync::mpsc;
        let (rpc, mut calls) = mpsc::channel::<Invocation>(16);
        let server = LocalServer::bind(owner, rpc).await.unwrap();
        let (dispatch, requests) = mpsc::channel(16);
        tokio::spawn(control.clone().serve(requests));
        let (report, waits) = mpsc::channel(4);
        let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
        tokio::spawn({
            let dispatch = dispatch.clone();
            let reads = reads.clone();
            let thread = thread.to_owned();
            async move {
                while let Some(call) = calls.recv().await {
                    match &call.request.command {
                        Command::EventsWait(args)
                            if args.change_cursor.is_some()
                                && args.history_thread_ids.contains(&thread) =>
                        {
                            if report.send(call).await.is_err() {
                                break;
                            }
                            continue;
                        }
                        Command::HistoryPendingCohort(_) => {
                            reads.lock().unwrap().push("pending-only")
                        }
                        Command::HistoryWindow(_)
                        | Command::ConversationObserve(_)
                        | Command::ThreadGet(_)
                        | Command::MessageGet(_)
                        | Command::HistoryReceived(_) => {
                            reads.lock().unwrap().push(call.request.command.name())
                        }
                        _ => {}
                    }
                    if dispatch.send(call).await.is_err() {
                        break;
                    }
                }
            }
        });
        let welcome = crate::ipc::probe_selected(&owner.loaded.data_dir)
            .await
            .unwrap()
            .unwrap();
        let loaded = crate::config::LoadedConfig {
            config_path: owner.loaded.config_path.clone(),
            data_dir: owner.loaded.data_dir.clone(),
            config: owner.loaded.config.clone(),
        };
        let (actions, receive) = shellboy_tui::action_channel::channel(16);
        let (updates, source) = std::sync::mpsc::sync_channel(128);
        let (forward, incoming) = mpsc::channel(128);
        tokio::task::spawn_blocking(move || {
            while let Ok(update) = source.recv() {
                if forward.blocking_send(update).is_err() {
                    break;
                }
            }
        });
        let client = tokio::spawn(crate::tui_client::run_attached(
            loaded,
            welcome,
            cwd.into(),
            receive,
            updates,
        ));
        let mut witness = Self {
            ui: shellboy_tui::ui::UiState::new(control.store.config.as_ref(), cwd.into()),
            actions,
            updates: incoming,
            waits,
            dispatch,
            reads,
            delayed: None,
            late: None,
            client,
            server,
        };
        for action in witness.ui.select_thread(thread.into()) {
            witness.actions.try_send(action).unwrap();
        }
        loop {
            let update = witness.updates.recv().await.unwrap();
            let selected =
                matches!(&update, UiUpdate::CurrentView {thread_id, ..} if thread_id == thread);
            witness.ui.apply(update);
            if selected {
                break;
            }
        }
        let first = witness.waits.recv().await.unwrap();
        witness.open_queue();
        let screen = witness.screen();
        assert!(
            screen.contains("fresh queued input")
                && screen.contains("Waiting for foreground shell"),
            "{screen}"
        );
        // Let a real selected window finish its saved read, but leave the
        // earlier WAL result in flight to the renderer during Background.
        witness
            .actions
            .try_send(shellboy_tui::ui_action::UiAction::LoadHistory {
                thread_id: thread.into(),
                generation: witness.ui.view().generation,
                before_cursor: None,
            })
            .unwrap();
        loop {
            let update = witness.updates.recv().await.unwrap();
            if matches!(&update, UiUpdate::History {thread_id, ..} if thread_id == thread) {
                witness.late = Some(update);
                break;
            }
            witness.ui.apply(update);
        }
        witness.reads.lock().unwrap().clear();
        if covered {
            let Command::EventsWait(args) = &first.request.command else {
                unreachable!()
            };
            let admitted = control.observe_events_wait_admission(args.clone());
            witness.dispatch.send(first).await.unwrap();
            admitted.await.unwrap();
        } else {
            // A real wait with a pre-release cursor, but no admitted recipient
            // at commit, gets loss rather than a retained cohort image.
            witness.delayed = Some(first);
        }
        witness
    }

    fn open_queue(&mut self) {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        for code in "/queue".chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
            for action in self
                .ui
                .event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
            {
                self.actions.try_send(action).unwrap();
            }
        }
    }

    fn screen(&mut self) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        terminal
            .draw(|frame| shellboy_tui::ui::draw(frame, &mut self.ui))
            .unwrap();
        let buffer = terminal.backend().buffer();
        buffer
            .content
            .chunks(120)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    async fn check_release(mut self, covered: bool, mixed: bool) {
        if let Some(wait) = self.delayed.take() {
            self.dispatch.send(wait).await.unwrap();
        }
        let mut painted = false;
        while self.delayed.is_none() || !painted {
            tokio::select! {
                update = self.updates.recv(), if !painted => {
                    self.ui.apply(update.unwrap());
                    let screen = self.screen();
                    painted = screen.contains("fresh queued input") && !screen.contains("Waiting for foreground shell");
                }
                wait = self.waits.recv(), if self.delayed.is_none() => self.delayed = Some(wait.unwrap()),
            }
        }
        let screen = self.screen();
        assert!(
            screen.contains("fresh queued input")
                && !screen.contains("Waiting for foreground shell"),
            "{screen}"
        );
        let reads = self.reads.lock().unwrap().clone();
        if mixed {
            assert_eq!(
                reads.iter().filter(|read| **read == "pending-only").count(),
                1,
                "{reads:?}"
            );
        } else {
            assert_eq!(
                &*reads,
                if covered {
                    &[][..]
                } else {
                    &["pending-only"][..]
                }
            );
        }
        self.ui.apply(self.late.take().unwrap());
        let screen = self.screen();
        assert!(
            screen.contains("fresh queued input")
                && !screen.contains("Waiting for foreground shell"),
            "late History repainted the hold: {screen}"
        );
        self.actions
            .try_send(shellboy_tui::ui_action::UiAction::Quit)
            .unwrap();
        (&mut self.client).await.unwrap().unwrap();
        self.server.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn mid_turn_assignment_is_the_message_cancel_cutoff() {
    use crate::protocol::{Deliver, MessageAskArgs, MessageCancelArgs, RunStopTarget};
    let handler = serde_json::to_string(&[std::env::current_exe().unwrap()]).unwrap();
    let config = format!("[connections.agent]\nkind='agent'\nhandler.command={handler}\n");
    let (_root, owner, control, _) = fixture_with_config("http://127.0.0.1:1/v1", &config).await;
    let thread = control
        .store
        .execute(
            Request::new(
                owner.operation_epoch.mint(),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: Some("agent".into()),
                    cwd: None,
                    model: Some("fixture".into()),
                    effort: None,
                    parent_thread_id: None,
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let send = |text: &str| {
        Request::new(
            owner.operation_epoch.mint(),
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread.clone()),
                text: text.into(),
            }),
        )
    };
    let initial = control.store.execute(send("initial"), None).await.unwrap();
    let accepted = serde_json::from_value(initial.result).unwrap();
    let snapshot = ready(&control, &accepted).await;
    let cancel = |message: String| {
        Request::new(
            owner.operation_epoch.mint(),
            Command::MessageCancel(MessageCancelArgs {
                message_ids: vec![message],
            }),
        )
    };
    let outcome = |result: Value| result["items"][0]["outcome"].as_str().unwrap().to_owned();

    let ordinary = control
        .store
        .execute(send("cancelled before assignment"), None)
        .await
        .unwrap()
        .result;
    // This one is held by the open agent Turn. Cancellation before assignment wins.
    assert_eq!(ordinary["delivery_status"], "held");
    let message = ordinary["message_id"].as_str().unwrap().to_owned();
    assert_eq!(
        outcome(
            control
                .store
                .execute(cancel(message.clone()), None)
                .await
                .unwrap()
                .result
        ),
        "cancelled"
    );
    assert!(
        adoption::assign_mid_turn_input(&control, &snapshot, vec![message])
            .await
            .is_err()
    );

    // Once assignment wins, cancellation cannot withdraw the input. A pending
    // reply duty can still be cancelled, and admission retains the message.
    let ask = control
        .store
        .execute(
            Request::new(
                owner.operation_epoch.mint(),
                Command::MessageAsk(MessageAskArgs {
                    answer_schema: None,
                    human: false,
                    sender_label: None,
                    thread_id: Some(thread.clone()),
                    to: None,
                    deliver: Deliver::Next,
                    text: "assigned question".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let question = ask["message_id"].as_str().unwrap().to_owned();
    let held = control
        .store
        .execute(send("assigned message"), None)
        .await
        .unwrap()
        .result;
    let message = held["message_id"].as_str().unwrap().to_owned();
    let assigned = adoption::assign_mid_turn_input(
        &control,
        &snapshot,
        vec![question.clone(), message.clone()],
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        outcome(
            control
                .store
                .execute(cancel(question), None)
                .await
                .unwrap()
                .result
        ),
        "reply_cancelled"
    );
    assert_eq!(
        outcome(
            control
                .store
                .execute(cancel(message.clone()), None)
                .await
                .unwrap()
                .result
        ),
        "already_admitted"
    );
    assert!(
        adoption::admit_mid_turn_input(&control, &snapshot, &assigned[1].0, &assigned[0].1)
            .await
            .is_err()
    );
    for (receipt, node) in assigned {
        assert_eq!(
            adoption::admit_mid_turn_input(&control, &snapshot, &receipt, &node)
                .await
                .unwrap(),
            Some(true)
        );
    }
    assert_eq!(
        outcome(
            control
                .store
                .execute(cancel(message), None)
                .await
                .unwrap()
                .result
        ),
        "already_admitted"
    );

    let held = control
        .store
        .execute(send("returned by stop"), None)
        .await
        .unwrap()
        .result;
    let message = held["message_id"].as_str().unwrap().to_owned();
    adoption::assign_mid_turn_input(&control, &snapshot, vec![message.clone()])
        .await
        .unwrap()
        .unwrap();
    let stop = control
        .store
        .execute(
            Request::new(
                owner.operation_epoch.mint(),
                Command::RunStop(RunStopTarget::exact(snapshot.run.clone())),
            ),
            None,
        )
        .await
        .unwrap();
    control.apply_effects(Some(stop)).await;
    assert_eq!(
        outcome(
            control
                .store
                .execute(cancel(message), None)
                .await
                .unwrap()
                .result
        ),
        "cancelled"
    );
    close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn delayed_stop_does_not_cancel_later_compaction_or_context_edit() {
    use crate::protocol::{
        ContextEditAction, ContextEditArgs, OperationTarget, RunStopTarget, ThreadTarget,
    };
    let (_root, owner, control, accepted) = fixture("http://127.0.0.1:1/v1").await;
    let thread = accepted.thread_id;
    let run = accepted.run_id.unwrap();
    let stop = || {
        Request::new(
            owner.operation_epoch.mint(),
            Command::RunStop(RunStopTarget::exact(run.clone())),
        )
    };
    let compact = || {
        Request::new(
            owner.operation_epoch.mint(),
            Command::Compact(ThreadTarget {
                thread_id: Some(thread.clone()),
            }),
        )
    };
    let read = |operation: String| {
        Request::new(
            owner.operation_epoch.mint(),
            Command::OperationGet(OperationTarget {
                operation_id: operation,
            }),
        )
    };
    let boundary = control.boundary(&thread).await;
    let hold = boundary.lock().await;
    let old = compact();
    let old_id = old.operation_id.clone();
    let old_settled = control
        .summary_observers
        .settlement_committed(old_id.clone());
    let old = control.store.execute(old, None).await.unwrap();
    let mut changes = control.subscribe();
    control.apply_effects(Some(old)).await;
    let running =
        async |operation: String, changes: &mut tokio::sync::broadcast::Receiver<EngineEvent>| {
            loop {
                let result = control
                    .store
                    .execute(read(operation.clone()), None)
                    .await
                    .unwrap()
                    .result;
                if result["downstream"]["state"] == "running" {
                    break;
                }
                changes.recv().await.unwrap();
            }
        };
    crate::test_watchdog::watchdog("old batch starts", running(old_id, &mut changes))
        .await
        .unwrap();
    let queued = compact();
    let covered = queued.operation_id.clone();
    control.store.execute(queued, None).await.unwrap();

    let mut changed = control
        .waits
        .keyed
        .observe_publication(Key::Changed(Some(thread.clone())));
    let first = control.store.execute(stop(), None).await.unwrap();
    let late = control.store.execute(stop(), None).await.unwrap();
    assert_eq!(late.result["state"], "stopping");
    assert!(changed.try_recv().is_ok());
    let result = control
        .store
        .execute(read(covered), None)
        .await
        .unwrap()
        .result;
    assert_eq!(
        result["downstream"]["outcome"]["error"]["message"],
        "Queued compaction cancelled by stop"
    );

    // This compact would have coalesced with the covered operation. Its
    // admission is after both Stops, but before the first effect drains R1.
    let between = compact();
    let between_id = between.operation_id.clone();
    let between_settled = control
        .summary_observers
        .settlement_committed(between_id.clone());
    let between_effect = control.store.execute(between, None).await.unwrap();
    drop(hold);
    control.apply_effects(Some(first)).await;
    crate::test_watchdog::watchdog("old batch settles", old_settled)
        .await
        .unwrap()
        .unwrap();
    let status = control
        .store
        .execute(
            Request::new(
                owner.operation_epoch.mint(),
                Command::RunGet(crate::protocol::RunTarget {
                    run_id: run.clone(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(status["state"], "stopped");
    control.apply_effects(Some(between_effect)).await;
    crate::test_watchdog::watchdog("intervening compaction settles", between_settled)
        .await
        .unwrap()
        .unwrap();
    let hold = boundary.lock().await;
    let edit_id = owner.operation_epoch.mint();
    let edit = control
        .store
        .execute(
            Request::new(
                edit_id.clone(),
                Command::ContextEdit(ContextEditArgs {
                    max_chars: None,
                    thread_id: Some(thread.clone()),
                    action: ContextEditAction::Spill,
                    from_node_id: Some(accepted.message_id.clone()),
                    to_node_id: Some(accepted.message_id),
                }),
            ),
            None,
        )
        .await
        .unwrap();
    let after = compact();
    let after_id = after.operation_id.clone();
    let after_effect = control.store.execute(after, None).await.unwrap();
    let later = [edit_id.clone(), after_id].map(|operation| {
        let receiver = control
            .summary_observers
            .settlement_committed(operation.clone());
        (operation, receiver)
    });
    let ended = control.store.execute(stop(), None).await.unwrap();
    assert_eq!(ended.result["state"], "stopped");

    control.apply_effects(Some(edit)).await;
    control.apply_effects(Some(after_effect)).await;
    crate::test_watchdog::watchdog("later batch starts", running(edit_id, &mut changes))
        .await
        .unwrap();
    control.apply_effects(Some(late)).await;
    drop(hold);
    for (operation, receiver) in [(between_id, None)]
        .into_iter()
        .chain(later.map(|(id, receiver)| (id, Some(receiver))))
    {
        if let Some(receiver) = receiver {
            crate::test_watchdog::watchdog("later operation settles", receiver)
                .await
                .unwrap()
                .unwrap();
        }
        let result = control
            .store
            .execute(read(operation), None)
            .await
            .unwrap()
            .result;
        let downstream = &result["downstream"];
        assert!(
            matches!(downstream["state"].as_str(), Some("completed" | "failed")),
            "{downstream}"
        );
        assert_ne!(
            downstream["outcome"]["error"]["message"], "Queued compaction cancelled by stop",
            "old Run was stopped before this operation: {downstream}"
        );
    }
    close(control, owner).await;
}

mod reply_duty_witnesses;
