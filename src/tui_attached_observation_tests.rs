use crate::tui_attached_fixture::{finish_bridge, fixture, fixture_at, run_attached_fixture};
use crate::{protocol::ApiError, shared::content_filter::ContentFilterFacts};
use shellboy_tui::management_state::ManagementContext;
use shellboy_tui::{ui_action::UiAction, ui_update::UiUpdate};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn normal_refresh_retires_only_the_observed_submission() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{Command, DraftGetArgs, DraftState},
    };
    use std::sync::{Arc, Mutex};
    use tokio::sync::{mpsc, oneshot};

    crate::test_watchdog::watchdog("native bridge settles each admitted send once", async {
        let model = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (root, owner, control) =
            fixture_at("en", &format!("http://{}/v1", model.local_addr().unwrap())).await;
        control.start().await.unwrap();
        let data_dir = owner.loaded.data_dir.clone();
        let gate = Arc::new(Mutex::new(None::<Vec<Invocation>>));
        let (rpc, mut receive) = mpsc::channel::<Invocation>(16);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let (real, dispatch) = mpsc::channel(16);
        let dispatcher = tokio::spawn(control.clone().serve(dispatch));
        let (held, mut submits) = mpsc::channel(2);
        let relay = tokio::spawn({
            let real = real.clone();
            let gate = gate.clone();
            async move {
                while let Some(invocation) = receive.recv().await {
                    if matches!(invocation.request.command, Command::DraftSubmit(_)) {
                        assert!(held.send(invocation).await.is_ok());
                        continue;
                    }
                    if matches!(invocation.request.command, Command::HistoryWindow(_))
                        && let Some(held) = gate.lock().unwrap().as_mut()
                    {
                        held.push(invocation);
                        continue;
                    }
                    if real.send(invocation).await.is_err() {
                        break;
                    }
                }
            }
        });
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(8);
        let (updates, source) = std::sync::mpsc::sync_channel(128);
        let (forward, mut incoming) = mpsc::channel(128);
        let forwarder = tokio::task::spawn_blocking(move || {
            while let Ok(update) = source.recv() {
                if forward.blocking_send(update).is_err() {
                    break;
                }
            }
        });
        let bridge = tokio::spawn(run_attached_fixture(
            control,
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        sender
            .try_send(UiAction::SelectThread {
                thread_id: "thread".into(),
                generation: 7,
                view_revision: 0,
                known_view: None,
            })
            .unwrap();

        async fn await_refresh(
            incoming: &mut mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
            operation: Option<&str>,
        ) -> (u64, Vec<shellboy_tui::queue_model::SubmittedMessage>) {
            while let Some(update) = incoming.recv().await {
                if let UiUpdate::CurrentView {
                    generation: 7,
                    history,
                    ..
                } = update
                {
                    let UiUpdate::History {
                        pending,
                        selection_revision,
                        ..
                    } = *history
                    else {
                        panic!("expected selected History");
                    };
                    if operation.is_none_or(|id| {
                        pending.submitted.iter().any(|item| item.operation_id == id)
                    }) {
                        return (selection_revision, pending.submitted);
                    }
                }
            }
            panic!("bridge exited before projecting {operation:?}");
        }
        let (selection_revision, initial) = await_refresh(&mut incoming, None).await;
        assert!(initial.is_empty());
        let send = |draft: &str, revision, selection_revision| {
            sender
                .try_send(UiAction::Send {
                    generation: 7,
                    selection_revision,
                    snapshot: None,
                    draft_id: draft.into(),
                    revision,
                    thread_id: Some("thread".into()),
                    cwd: root.path().into(),
                    text: draft.into(),
                    attachments: vec![],
                    connection: None,
                    model: None,
                    effort: None,
                })
                .unwrap();
        };
        *gate.lock().unwrap() = Some(Vec::new());
        send("first-draft", 1, selection_revision);
        let mut replies = Vec::new();
        let mut second_request = None;
        let mut parked_model = None;
        for (draft, revision) in [("first-draft", 1), ("second-draft", 2)] {
            let mut invocation = match second_request.take() {
                Some(second) => second,
                None => submits.recv().await.unwrap(),
            };
            let operation = invocation.request.operation_id.clone();
            let (capture, response) = oneshot::channel();
            let client_reply = std::mem::replace(&mut invocation.reply, capture);
            let Command::DraftSubmit(args) = &invocation.request.command else {
                unreachable!()
            };
            let expected = args.expected_thread_revision;
            assert!(real.send(invocation).await.is_ok());
            let saved = response.await.unwrap();
            assert!(
                saved.ok,
                "{draft} with fence {expected:?}: {:?}",
                saved.error
            );
            let message = saved.result.as_ref().unwrap()["message_id"]
                .as_str()
                .unwrap()
                .to_owned();
            // Delay only the client acknowledgement. The real mutation and Changed
            // event drive refresh; a post-send projection cannot satisfy this test.
            replies.push((client_reply, saved));
            if revision == 1 {
                // The real model attempt has entered transport; it cannot mutate the
                // selected path again until the fixture releases its connection.
                parked_model = Some(model.accept().await.unwrap().0);
                // The first write advances the owner fence. Read it publicly while the
                // selected History reply is held, then make the second send outstanding.
                let fresh = crate::ipc::call(
                    &data_dir,
                    Command::DraftGet(DraftGetArgs {
                        thread_id: Some("thread".into()),
                        operation_id: None,
                    }),
                    None,
                    None,
                )
                .await
                .unwrap();
                assert!(fresh.ok, "{:?}", fresh.error);
                let fresh: DraftState = serde_json::from_value(fresh.result.unwrap()).unwrap();
                assert_ne!(fresh.selection_revision, selection_revision);
                send("second-draft", 2, fresh.selection_revision);
                let second = submits.recv().await.unwrap();
                let held = gate.lock().unwrap().take().unwrap();
                for refresh in held {
                    assert!(real.send(refresh).await.is_ok());
                }
                // Keep the second request behind the same owner boundary until that
                // first real UI update proves which record retired.
                second_request = Some(second);
            }
            let (_, submitted) = await_refresh(&mut incoming, Some(&operation)).await;
            assert_eq!(
                submitted,
                vec![shellboy_tui::queue_model::SubmittedMessage {
                    operation_id: operation,
                    source_draft_id: draft.into(),
                    revision,
                    message_id: message,
                }]
            );
        }
        for (reply, saved) in replies {
            assert!(reply.send(saved).is_ok());
        }
        drop(parked_model);
        sender.try_send(UiAction::Quit).unwrap();
        drop(incoming);
        bridge.await.unwrap().unwrap();
        forwarder.await.unwrap();
        drop(real);
        relay.await.unwrap();
        dispatcher.await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f8_usage_shows_the_wire_result_once_and_a_resubmission_reads_again() {
    use crate::protocol::{Command, UsageGetArgs};
    let (root, owner, control, server) = fixture().await;
    owner.db.call(|db|{
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at,ended_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'usage-ui','target-run',0,0,'fixture','fixture-model',0,'completed','{}','{\"input_tokens\":10}','2026-10-30T00:00:00Z','2026-10-30T00:00:00.010Z')",[])?;Ok(())
    }).await.unwrap();
    let (send, receive) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let context = ManagementContext {
        epoch: 1,
        owner_draft: "usage-ui".into(),
        owner_thread: Some("thread".into()),
    };
    let request = UiAction::ManagementIntent {
        context: context.clone(),
        action: Box::new(UiAction::Command(Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }))),
    };
    let expected: serde_json::Value = control
        .request(crate::protocol::Request::new(
            "usage-wire",
            Command::UsageGet(UsageGetArgs {
                thread_id: Some("thread".into()),
                ..Default::default()
            }),
        ))
        .await
        .result
        .unwrap();
    let known = "/model_attempts/completed/input_tokens/known_sum";
    assert_eq!(expected.pointer(known), Some(&serde_json::json!(10)));
    async fn shown(
        incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
    ) -> Vec<shellboy_tui::presentation::PresentationField> {
        crate::test_watchdog::watchdog("usage result", async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    if let UiUpdate::ScopedManagement { context, update } = update
                        && let UiUpdate::StructuredManagement { fields, .. } = *update
                    {
                        assert_eq!(context.epoch, 1);
                        return fields;
                    }
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap()
    }
    let value = |fields: &[shellboy_tui::presentation::PresentationField]| {
        fields
            .iter()
            .find(|field| field.key == known)
            .map(|field| field.value.clone())
    };
    send.try_send(request.clone()).unwrap();
    assert_eq!(value(&shown(&incoming).await).as_deref(), Some("10"));
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE model_attempt SET usage_json='{\"input_tokens\":20}' WHERE id='usage-ui'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    send.try_send(request).unwrap();
    assert_eq!(value(&shown(&incoming).await).as_deref(), Some("20"));
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_usage_trigger_and_scope_follow_existing_owner_request_workers_without_content() {
    use crate::protocol::{Command, RunTarget, TurnTarget, UsageGetArgs};
    let (_root, owner, control, server) = fixture().await;
    let logfile = owner.loaded.data_dir.join("logs").join("shellboy.log");
    owner
        .db
        .call(|db| {
            db.execute(
                "UPDATE thread SET title='PRIVATE_CONTENT_SENTINEL_NEVER_LOG'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let commands = [
        Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            include_children: true,
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            run_id: Some("target-run".into()),
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            turn_id: Some("target-run".into()),
            ..Default::default()
        }),
        Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some("thread".into()),
            display: false,
        }),
        Command::RunGet(RunTarget {
            run_id: "target-run".into(),
        }),
        Command::TurnGet(TurnTarget {
            turn_id: "target-run".into(),
        }),
    ];
    for command in commands {
        let response = crate::usage_totals::with_test_elapsed(
            std::time::Duration::from_millis(100),
            control.request(crate::protocol::Request::new(
                control.store.operation_epoch.mint(),
                command,
            )),
        )
        .await;
        assert!(response.ok, "{response:?}");
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let text = std::fs::read_to_string(logfile).unwrap();
    assert!(!text.contains("PRIVATE_CONTENT_SENTINEL_NEVER_LOG"));
    let entries = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|row| row["event"] == "usage_totals_slow")
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 6, "ThreadGet does not aggregate exact usage");
    assert_eq!(
        entries
            .iter()
            .filter(|row| row["usage_slow"]["trigger"] == "cli")
            .count(),
        6
    );
    for scope in ["turn", "run", "thread", "thread_children"] {
        assert!(
            entries
                .iter()
                .any(|row| row["usage_slow"]["scope"] == scope)
        );
    }
    assert!(
        entries
            .iter()
            .all(|row| row["usage_slow"].as_object().unwrap().len() == 3
                && row["usage_slow"]["elapsed_ms"] == 100)
    );
}

#[tokio::test]
async fn ordinary_thread_selection_and_explicit_usage_return_their_scoped_results() {
    use crate::protocol::{Command, UsageGetArgs};
    let (root, owner, control, server) = fixture().await;
    let (send, receive) = shellboy_tui::action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    for (generation, target) in [(1, "thread"), (2, "independent")] {
        send.try_send(UiAction::SelectThread {
            thread_id: target.into(),
            generation,
            view_revision: 0,
            known_view: None,
        })
        .unwrap();
        crate::test_watchdog::watchdog("selected Thread details", async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    if let UiUpdate::Thread {
                        details,
                        generation: reply,
                        ..
                    } = update
                        && reply == generation
                    {
                        assert_eq!(details.thread_id, target);
                        assert!(!details.agents_path.is_empty());
                        return;
                    }
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
    let context = ManagementContext {
        epoch: 7,
        owner_draft: "selected-usage".into(),
        owner_thread: Some("thread".into()),
    };
    send.try_send(UiAction::ManagementIntent {
        context: context.clone(),
        action: Box::new(UiAction::Command(Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }))),
    })
    .unwrap();
    crate::test_watchdog::watchdog("explicit scoped usage", async {
        loop {
            while let Ok(update) = incoming.try_recv() {
                if let UiUpdate::ScopedManagement {
                    context: scope,
                    update,
                } = update
                    && scope == context
                {
                    assert!(
                        matches!(*update, UiUpdate::StructuredManagement { .. }),
                        "expected structured usage result"
                    );
                    return;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}
