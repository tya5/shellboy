//! The real dispatcher must retain work admission after its observer disappears.
use super::*;
use tokio::sync::{Semaphore, oneshot};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_ipc_waiters_leave_status_and_run_stop_available() {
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
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/tmp','/tmp/AGENTS.md','fixture','fixture','2026-01-01T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at) VALUES('run','thread','live','2026-01-01T00:00:00Z');")?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, mut incoming) = mpsc::channel::<Invocation>(32);
    let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
    let (dispatch, receive) = mpsc::channel(32);
    let dispatcher = tokio::spawn(control.clone().serve(receive));
    let retry_id = format!("{}:retry", owner.operation_epoch.current());
    let expected = retry_id.clone();
    let (retried, admitted_retry) = oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut retried = Some(retried);
        while let Some(call) = incoming.recv().await {
            if call.request.operation_id == expected
                && let Some(retried) = retried.take()
            {
                retried.send(()).unwrap();
            }
            if dispatch.send(call).await.is_err() {
                break;
            }
        }
    });
    let mut clients = Vec::new();
    for number in 0..32 {
        let data = owner.loaded.data_dir.clone();
        let operation = format!("{}:wait-{number}", owner.operation_epoch.current());
        clients.push(tokio::spawn(async move {
            crate::ipc::call(
                &data,
                Command::Wait(WaitArgs {
                    settlement_cursor: None,
                    conditions: vec![WaitCondition::RunEnded {
                        run_id: "run".into(),
                    }],
                    timeout_ms: 600000,
                }),
                Some(operation),
                None,
            )
            .await
        }));
    }
    crate::test_watchdog::watchdog(
        "src/control/ipc_admission_tests.rs: real_ipc_waiters_leave_status_and_run_stop_available",
        async {
            loop {
                let count = owner
                    .db
                    .call(|db| {
                        Ok(db.query_row(
                            "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                            crate::storage::key_range("wait.pending"),
                            |r| r.get::<_, i64>(0),
                        )?)
                    })
                    .await
                    .unwrap();
                if count == 32 {
                    break;
                }
                assert!(
                    clients.iter().all(|client| !client.is_finished()),
                    "a wait returned before all 32 parked"
                );
                tokio::task::yield_now().await;
            }
        },
    )
    .await
    .unwrap();
    let (entered, ready) = oneshot::channel();
    let (release, paused) = std::sync::mpsc::channel();
    let writer = owner
        .db
        .try_call(move |_| {
            entered.send(()).unwrap();
            paused.recv().unwrap();
            Ok(())
        })
        .unwrap();
    ready.await.unwrap();
    let history_id = format!("{}:placed-history", owner.operation_epoch.current());
    let (registered, admission) = oneshot::channel();
    *control.observation_admitted.lock().unwrap() = Some((history_id.clone(), registered));
    let history_read = tokio::spawn({
        let data = owner.loaded.data_dir.clone();
        let id = history_id.clone();
        async move {
            crate::ipc::call(
                &data,
                Command::ConversationObserve(
                    serde_json::from_value(json!({"thread_id":"thread","before":1,"after":0}))
                        .unwrap(),
                ),
                Some(id),
                None,
            )
            .await
            .unwrap()
        }
    });
    crate::test_watchdog::watchdog("native History admitted behind the writer", admission)
        .await
        .unwrap()
        .unwrap();
    let cancel = |operation_id| {
        crate::ipc::call(
            &owner.loaded.data_dir,
            Command::OperationCancel(crate::protocol::OperationTarget { operation_id }),
            None,
            None,
        )
    };
    assert!(cancel(history_id).await.unwrap().ok);
    assert!(
        !crate::test_watchdog::watchdog(
            "cancelled native History returns before writer release",
            history_read
        )
        .await
        .unwrap()
        .unwrap()
        .ok
    );
    let retry = tokio::spawn({
        let data = owner.loaded.data_dir.clone();
        async move {
            crate::ipc::Client::published(data)
                .call_cli_wait(
                    WaitArgs {
                        conditions: vec![WaitCondition::RunEnded {
                            run_id: "run".into(),
                        }],
                        timeout_ms: 600000,
                        settlement_cursor: None,
                    },
                    Some(retry_id),
                    None,
                )
                .await
                .unwrap()
        }
    });
    crate::test_watchdog::watchdog("native Wait refused before admission", async {
        loop {
            let status = crate::ipc::call(
                &owner.loaded.data_dir,
                Command::Status(StatusArgs::default()),
                None,
                None,
            )
            .await
            .unwrap();
            if status.result.unwrap()["ipc_admission"]["wait"]["refused"]
                .as_u64()
                .unwrap()
                > 0
            {
                break;
            }
            assert!(!retry.is_finished());
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        cancel(format!("{}:wait-0", owner.operation_epoch.current()))
            .await
            .unwrap()
            .ok
    );
    let cancelled_client = clients.remove(0);
    crate::test_watchdog::watchdog(
        "native retry reaches dispatch under its original ID with writer held",
        admitted_retry,
    )
    .await
    .unwrap()
    .unwrap();
    let history = crate::test_watchdog::watchdog(
        "bounded History while saved waits and the writer are held",
        crate::ipc::call(
            &owner.loaded.data_dir,
            Command::HistoryWindow(
                serde_json::from_value(json!({"thread_id":"thread","before":1,"after":0})).unwrap(),
            ),
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(history.ok, "{history:?}");
    let status = crate::test_watchdog::watchdog(
        "src/control/ipc_admission_tests.rs: real_ipc_waiters_leave_status_and_run_stop_available",
        crate::ipc::call(
            &owner.loaded.data_dir,
            Command::Status(StatusArgs::default()),
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(status.ok, "{status:?}");
    release.send(()).unwrap();
    writer.receive().await.unwrap();
    let cancelled =
        crate::test_watchdog::watchdog("Wait result follows durable settlement", cancelled_client)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    let receipt = crate::ipc::call(
        &owner.loaded.data_dir,
        Command::OperationGet(crate::protocol::OperationTarget {
            operation_id: cancelled.operation_id.clone(),
        }),
        None,
        None,
    )
    .await
    .unwrap()
    .result
    .unwrap();
    assert_eq!(cancelled.result.as_ref().unwrap()["status"], "cancelled");
    assert_eq!(receipt["outcome"]["result"], cancelled.result.unwrap());

    let mutation = crate::test_watchdog::watchdog(
        "src/control/ipc_admission_tests.rs: ordinary mutation with 32 parked waits",
        crate::ipc::call(
            &owner.loaded.data_dir,
            Command::ThreadTag(crate::protocol::ThreadTagArgs {
                thread_ids: vec!["thread".into()],
                add: vec!["admission-witness".into()],
                remove: Vec::new(),
            }),
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(mutation.ok, "{mutation:?}");
    let stale = crate::ipc::call_selected_operation(
        &owner.loaded.data_dir,
        &owner.instance_id,
        Command::RunStop(crate::protocol::RunStopTarget::Thread {
            thread_id: "thread".into(),
            expected_turn: Some(crate::protocol::ExpectedTurn {
                turn_id: "missing".into(),
                generation: 0,
            }),
        }),
        None,
    )
    .await
    .unwrap()
    .error
    .expect("obsolete Turn must refuse the stop");
    assert_eq!(stale.code, ErrorCode::OperationConflict);
    let details = stale.details.unwrap();
    assert_eq!(details["reason"], "expected_turn_changed");
    assert_eq!(details["request_may_have_been_applied"], false);
    let stopped = crate::test_watchdog::watchdog(
        "src/control/ipc_admission_tests.rs: real_ipc_waiters_leave_status_and_run_stop_available",
        crate::ipc::call(
            &owner.loaded.data_dir,
            Command::RunStop(crate::protocol::RunStopTarget::Thread {
                thread_id: "thread".into(),
                expected_turn: None,
            }),
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(stopped.ok, "{stopped:?}");
    assert_eq!(stopped.result.unwrap()["run_id"], "run");
    for client in clients {
        assert!(
            crate::test_watchdog::watchdog("src/control/ipc_admission_tests.rs: real_ipc_waiters_leave_status_and_run_stop_available", client)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .ok
        );
    }
    let retried = crate::test_watchdog::watchdog("retried Wait observes its settled Run", retry)
        .await
        .unwrap()
        .unwrap();
    let result = retried.result.unwrap();
    assert_eq!(result["status"], "satisfied");
    assert!(result["admission_refusals"].as_u64().unwrap() > 0);
    let state = owner
        .db
        .call(|db| {
            Ok(
                db.query_row("SELECT state FROM run WHERE id='run'", [], |row| {
                    row.get::<_, String>(0)
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(state, "stopped");
    server.shutdown().await.unwrap();
    relay.await.unwrap();
    dispatcher.await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn disconnected_ipc_mutations_retain_all_32_permits_until_evaluation_completes() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(
        &config,
        r#"default_connection="fixture"
default_model="fixture"
[connections.fixture]
base_url="http://127.0.0.1:1/v1"
"#,
    )
    .unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().to_path_buf(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().to_path_buf());
    let (entered, ready) = oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let gate = owner
        .db
        .try_call(move |_| {
            let _ = entered.send(());
            blocked.recv().unwrap();
            Ok(())
        })
        .unwrap();
    ready.await.unwrap();
    let slots = Arc::new(Semaphore::new(32));
    let (send, receive) = mpsc::channel(32);
    let dispatcher = tokio::spawn(control.clone().serve(receive));
    for number in 0..32 {
        let (reply, observer) = oneshot::channel();
        drop(observer);
        let disconnected = CancellationToken::new();
        disconnected.cancel();
        send.send(Invocation {
            request: Request::new(
                format!("{}:{number}", owner.operation_epoch.current()),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            ),
            reply,
            disconnected,
            admission: slots.clone().acquire_owned().await.unwrap(),
        })
        .await
        .unwrap();
    }
    drop(send);
    dispatcher.await.unwrap();
    crate::test_watchdog::watchdog("src/control/ipc_admission_tests.rs: disconnected_ipc_mutations_retain_all_32_permits_until_evaluation_completes", async {
        while control.admission.active_count() != 32 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(slots.available_permits(), 0);
    let next = slots.clone().acquire_owned();
    tokio::pin!(next);
    assert!(
        futures_util::poll!(&mut next).is_pending(),
        "a disconnected accepted mutation still owns its slot"
    );
    release.send(()).unwrap();
    gate.receive().await.unwrap();
    let permit = crate::test_watchdog::watchdog("src/control/ipc_admission_tests.rs: disconnected_ipc_mutations_retain_all_32_permits_until_evaluation_completes", next)
        .await
        .unwrap()
        .unwrap();
    drop(permit);
    control.shutdown().await.unwrap();
    owner
        .db
        .call(|connection| {
            let count: i64 =
                connection.query_row("SELECT COUNT(*) FROM thread", [], |row| row.get(0))?;
            assert_eq!(
                count, 32,
                "disconnection must not cancel accepted mutations"
            );
            Ok(())
        })
        .await
        .unwrap();
    owner.shutdown().await.unwrap();
}

// This fixture needs private admission facts, not a sleep or a public test hook.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_a_send_observer_does_not_lose_commit_effects_or_race_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config,"default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let response = control
        .request(Request::new(
            format!("{}:create", control.store.operation_epoch.current()),
            Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
        ))
        .await;
    assert!(response.ok, "{:?}", response.error);
    let thread = response.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (entered, ready) = oneshot::channel();
    let (release, gate) = std::sync::mpsc::channel();
    let db = control.store.database.clone();
    let blocker = tokio::spawn(async move {
        db.call(move |_| {
            entered.send(()).unwrap();
            crate::test_watchdog::blocking_recv("release cancelled-observer DB barrier", &gate)
                .unwrap();
            Ok(())
        })
        .await
        .unwrap()
    });
    ready.await.unwrap();
    let operation = format!(
        "{}:{}",
        control.store.operation_epoch.current(),
        uuid::Uuid::new_v4()
    );
    let op = operation.clone();
    let sender = control.clone();
    let observer = tokio::spawn(async move {
        sender
            .request(Request::new(
                op,
                Command::MessageSend(crate::protocol::MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: crate::protocol::Deliver::Next,
                    thread_id: Some(thread),
                    text: "accepted despite observer cancellation".into(),
                }),
            ))
            .await
    });
    crate::test_watchdog::watchdog(
        "owned worker admitted before observation is cancelled",
        async {
            while control.admission.active_count() == 0 {
                tokio::task::yield_now().await;
            }
        },
    )
    .await
    .unwrap();
    observer.abort();
    let stopping = control.clone();
    let shutdown = tokio::spawn(async move { stopping.shutdown().await });
    crate::test_watchdog::watchdog("shutdown closes admission before blocked commit", async {
        while !control.admission.closed_for_test() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        !shutdown.is_finished(),
        "DB barrier must keep actual shutdown pending"
    );
    release.send(()).unwrap();
    crate::test_watchdog::watchdog("DB barrier completes", blocker)
        .await
        .unwrap()
        .unwrap();
    crate::test_watchdog::watchdog("cancelled observer shutdown completes", shutdown)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let result = control
        .store
        .database
        .call(move |db| {
            Ok((
                db.query_row(
                    "SELECT count(*) FROM operation_receipt WHERE operation_id=?1",
                    [operation],
                    |r| r.get::<_, i64>(0),
                )?,
                db.query_row(
                    "SELECT count(*) FROM run WHERE state IN ('live','stopping')",
                    [],
                    |r| r.get::<_, i64>(0),
                )?,
                db.query_row(
                    "SELECT count(*) FROM turn WHERE state IN ('preparing','running','waiting')",
                    [],
                    |r| r.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(result, (1, 0, 0));
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn fatal_listener_failure_drains_real_headless_request() {
    use crate::{ipc::TestServer, owner_session::Prepared, protocol::ThreadCreateArgs};
    crate::test_watchdog::watchdog("headless listener failure drains admitted request", async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(
            &config,
            r#"default_connection="fixture"
default_model="fixture"
[connections.fixture]
base_url="http://127.0.0.1:1/v1"
"#,
        )
        .unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.start().await.unwrap();
        let fixture = TestServer::for_instance(&owner.instance_id);
        let mut failure = fixture.server.failures();
        let (blocked, blocked_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel::<()>();
        let writer = owner
            .db
            .try_call(move |_| {
                let _ = blocked.send(());
                let _ = release_rx.blocking_recv();
                Ok(())
            })
            .unwrap();
        blocked_rx.await.unwrap();
        let client = fixture
            .connect_command(
                1,
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            )
            .await;
        let TestServer {
            server,
            incoming,
            input,
            root: _transport_root,
            ..
        } = fixture;
        let (records, mut output) = mpsc::unbounded_channel();
        let headless = tokio::spawn(crate::serve::run_prepared(
            Prepared {
                owner,
                control: control.clone(),
                server,
                requests: incoming,
                cwd: root.path().into(),
            },
            std::future::pending(),
            move |record| records.send(record.clone()).is_ok(),
        ));
        assert_eq!(output.recv().await.unwrap()["event"], "ready");
        while control.admission.context_count() != 1 {
            tokio::task::yield_now().await;
        }
        input
            .send(Err(std::io::ErrorKind::PermissionDenied.into()))
            .await
            .unwrap();
        let listener_error = failure
            .wait_for(Option::is_some)
            .await
            .unwrap()
            .clone()
            .unwrap();
        while !control.admission.closed_for_test() {
            tokio::task::yield_now().await;
        }
        assert!(
            !client.is_finished(),
            "reply must still be outstanding during headless stop"
        );
        release.send(()).unwrap();
        writer.receive().await.unwrap();
        let reply = client.await.unwrap().unwrap();
        assert!(reply.ok, "{reply:?}");
        assert!(reply.result.unwrap()["thread_id"].is_string());
        let stopped = output.recv().await.unwrap();
        assert_eq!(stopped["event"], "stopped");
        assert_eq!(
            stopped["error"],
            serde_json::to_value(listener_error).unwrap()
        );
        assert!(!headless.await.unwrap().unwrap());
    })
    .await
    .unwrap();
}

// Witness for the attached-preview relay hang: a probed EventsWait that ends
// before it registers must close its probe, through both dispatch paths.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn events_wait_probe_closes_when_the_wait_ends_unregistered() {
    let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let wait = |change_cursor: Option<String>| EventsWaitArgs {
        execution_thread_id: None,
        change_cursor,
        thread_ids: vec!["thread".into()],
        timeout_ms: 30_000,
        include_text: true,
        include_reasoning_activity: false,
        include_output: false,
        include_calls: false,
        history_display: true,
        named_request_recipient: None,
        named_request_fence: None,
        history_thread_ids: vec!["thread".into()],
        outputs_thread_ids: Vec::new(),
    };
    // IPC dispatcher: a cursor-less wait returns its baseline page unregistered.
    let probe = control.observe_events_wait_admission(wait(None));
    let page = crate::ipc::call(
        &owner.loaded.data_dir,
        Command::EventsWait(wait(None)),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(page.ok, "{page:?}");
    let cursor = page.result.unwrap()["change_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    crate::test_watchdog::watchdog("baseline page closes its probe", probe)
        .await
        .unwrap()
        .unwrap_err();
    // A caller that left before evaluation: the biased observation select
    // cancels the wait before it registers (a client replacing its poll).
    let probe = control.observe_events_wait_admission(wait(Some(cursor.clone())));
    let left = tokio_util::sync::CancellationToken::new();
    left.cancel();
    let cancelled = control
        .request_cancellable(
            Request::new(
                owner.operation_epoch.mint(),
                Command::EventsWait(wait(Some(cursor.clone()))),
            ),
            left,
        )
        .await;
    assert!(!cancelled.ok, "{cancelled:?}");
    crate::test_watchdog::watchdog("cancelled wait closes its probe", probe)
        .await
        .unwrap()
        .unwrap_err();
    // Direct path: the closing owner refuses the wait before it registers.
    control.shutdown().await.unwrap();
    let probe = control.observe_events_wait_admission(wait(Some(cursor.clone())));
    let refused = control
        .request(Request::new(
            owner.operation_epoch.mint(),
            Command::EventsWait(wait(Some(cursor))),
        ))
        .await;
    assert!(!refused.ok, "{refused:?}");
    crate::test_watchdog::watchdog("refused wait closes its probe", probe)
        .await
        .unwrap()
        .unwrap_err();
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
