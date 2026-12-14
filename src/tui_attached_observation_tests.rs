use crate::tui_terminal::Native;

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
        let mut ui =
            shellboy_tui::ui::UiState::<Native>::new(&control.store.config, root.path().into());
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
                    if matches!(invocation.request.command, Command::ConversationObserve(_))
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
        let mut selected_scope = None;
        for action in ui.select_thread("thread".into()) {
            if let UiAction::SelectThread {
                generation: selected,
                reply_scope,
                ..
            } = &action
            {
                selected_scope = Some((*selected, reply_scope.clone()));
            }
            sender.try_send(action).unwrap();
        }
        let (generation, reply_scope) = selected_scope.unwrap();

        async fn await_refresh(
            incoming: &mut mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
            ui: &mut shellboy_tui::ui::UiState<Native>,
            generation: u64,
            operation: Option<&str>,
        ) -> (
            Option<u64>,
            Vec<shellboy_tui::queue_model::SubmittedMessage>,
        ) {
            while let Some(update) = incoming.recv().await {
                let selected = match &update {
                    UiUpdate::CurrentView {
                        generation: selected,
                        history,
                        ..
                    } if *selected == generation => {
                        let UiUpdate::History {
                            pending,
                            selection_revision,
                            ..
                        } = history.as_ref()
                        else {
                            panic!("expected selected History");
                        };
                        operation
                            .is_none_or(|id| {
                                pending.submitted.iter().any(|item| item.operation_id == id)
                            })
                            .then(|| (Some(*selection_revision), pending.submitted.clone()))
                    }
                    UiUpdate::SelectedPending {
                        generation: selected,
                        pending,
                        ..
                    } if *selected == generation
                        && operation.is_some_and(|id| {
                            pending.submitted.iter().any(|item| item.operation_id == id)
                        }) =>
                    {
                        Some((None, pending.submitted.clone()))
                    }
                    _ => None,
                };
                ui.apply(update);
                if let Some(selected) = selected {
                    return selected;
                }
            }
            panic!("bridge exited before projecting {operation:?}");
        }
        let (selection_revision, initial) =
            await_refresh(&mut incoming, &mut ui, generation, None).await;
        assert!(initial.is_empty());
        let selection_revision = selection_revision.expect("initial selected History revision");
        let send = |draft: &str, revision, selection_revision| {
            sender
                .try_send(UiAction::Send {
                    generation,
                    selection_revision,
                    snapshot: None,
                    reply_scope: reply_scope.clone(),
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
        let mut committed = Vec::new();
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
            let (_, submitted) =
                await_refresh(&mut incoming, &mut ui, generation, Some(&operation)).await;
            committed.push(shellboy_tui::queue_model::SubmittedMessage {
                operation_id: operation,
                source_draft_id: draft.into(),
                revision,
                message_id: message,
            });
            // Concurrent bounded reads may repeat evidence for a committed
            // operation. They must never retire the held, uncommitted send.
            assert!(submitted.iter().all(|item| committed.contains(item)));
            assert_eq!(
                submitted
                    .iter()
                    .filter(|item| Some(*item) == committed.last())
                    .count(),
                1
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
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    if let UiUpdate::ScopedManagement { context, update } = update
                        && let UiUpdate::StructuredManagement { fields, .. } = *update
                    {
                        assert_eq!(context.epoch, 1);
                        return fields;
                    }
                }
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
            include_execution: false,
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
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
            reply_scope: Default::default(),
        })
        .unwrap();
        crate::test_watchdog::watchdog("selected Thread details", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    if let UiUpdate::SelectedHeader {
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
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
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
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

mod pinned_tool {
    use crate::tui_attached_fixture::{finish_bridge, fixture, run_attached_fixture};
    use shellboy_protocol::draft::ViewAnchor;
    use shellboy_tui::{ui_action::UiAction, ui_update::UiUpdate};
    async fn seed_pinned_tool_history(control: &std::sync::Arc<crate::control::Control>) {
        control.store.database.call(|db|{
        let tx=db.transaction()?;
        tx.execute_batch("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'a','target-run',0,0,'fixture','fixture-model',0,'completed','{}','2026-11-24T00:00:00Z'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','target-run','completed','2026-11-24T00:00:00Z'); INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','call',0,'shell','{\"command\":\"tail -f /dev/null\"}','completed','execution'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('execution','target-run','target-run','shell-operation','running','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:00Z');")?;
        crate::history::append_node(&tx,"thread","call-node",Some("target-run"),"assistant_response",&serde_json::json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"call","arguments":"{\"command\":\"tail -f /dev/null\"}"}]}),"2026-11-24T00:00:00Z")?;
        for i in 0..50 {crate::history::append_node(&tx,"thread",&format!("speech-{i}"),Some("target-run"),"assistant_response",&serde_json::json!({"text":format!("saved answer {i}")}),"2026-11-24T00:00:00Z")?;}
        tx.commit()?;Ok(())
    }).await.unwrap();
    }

    fn request_pinned_tool_navigation(
        ui: &mut shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
    ) -> Vec<UiAction<crate::client_operation::ClientOperation>> {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        let first = ui
            .view()
            .nodes()
            .first()
            .expect("initial history body completed");
        let anchor = ViewAnchor {
            node_id: Some(first.node_id.clone()),
            char_offset: first.base_char_offset,
        };
        assert!(ui.view().first_ordinal > 0);
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = anchor;
        // Use the actual navigation owner: it registers scroll.request/view_revision
        // before dispatch. A handcrafted LoadHistoryWindow lacks that read fence.
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::PageUp,
            KeyModifiers::NONE,
        )));
        assert_eq!(
            actions
                .iter()
                .filter(|a| matches!(a, UiAction::LoadHistoryWindow { .. }))
                .count(),
            1
        );
        actions
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn changed_refreshes_a_pinned_tool_outside_the_latest_fifty_nodes_without_reloading_its_body()
     {
        use crate::protocol::Command;
        use shellboy_tui::ui::UiState;
        let (root, owner, control, server) = fixture().await;
        seed_pinned_tool_history(&control).await;
        let mut ui =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
        let (updates, incoming) = std::sync::mpsc::sync_channel(128);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        for action in ui.select_thread("thread".into()) {
            sender.try_send(action).unwrap();
        }
        let mut initial_history_reads = 0;
        crate::test_watchdog::watchdog(
        "changed refreshes a pinned tool outside the latest fifty nodes without reloading its body",
        async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    initial_history_reads += usize::from(
                        matches!(&update,UiUpdate::History{thread_id,..} if thread_id=="thread"),
                    );
                    ui.apply(update);
                    for action in ui.take_deferred_actions() {
                        sender.try_send(action).unwrap();
                    }
                }
                if initial_history_reads > 0
                    && ui.view().total_nodes == 51
                    && !ui.view().navigation.is_loading()
                {
                    break;
                }
            }
        },
    )
    .await
    .unwrap();
        for action in request_pinned_tool_navigation(&mut ui) {
            sender.try_send(action).unwrap();
        }
        let mut required_window_reads = 0;
        crate::test_watchdog::watchdog("changed refreshes a pinned tool outside the latest fifty nodes without reloading its body", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
                required_window_reads+=usize::from(matches!(&update,UiUpdate::HistoryWindow{nodes,..} if nodes.iter().any(|n|n.node_id=="call-node")));
                ui.apply(update);
                for action in ui.take_deferred_actions() {
                    sender.try_send(action).unwrap();
                }
            }
            if ui
                .view()
                .nodes()
                .iter()
                .any(|node| node.node_id == "call-node")
            {
                break;
            }
        }
    })
    .await
    .unwrap();
        assert!(
            required_window_reads > 0,
            "the requested source window must complete, not just a metadata notification"
        );
        // Pin only after the required history read has actually supplied the node.
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("call-node".into()),
            char_offset: 0,
        };
        let original = ui
            .view()
            .nodes()
            .iter()
            .find(|node| node.node_id == "call-node")
            .unwrap()
            .clone();
        assert_eq!(
            original.presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .current_state
                .as_deref(),
            Some("running_current")
        );
        control
            .store
            .database
            .call(|db| {
                db.execute(
                    "UPDATE shell_execution SET state='exited',exit_code=0 WHERE id='execution'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        // A real RunStop completion emits canonical Changed. No history reload
        // is requested after it; the already-exited shell remains terminal.
        let response = control
            .request(crate::protocol::Request::new(
                control.store.operation_epoch.mint(),
                Command::RunStop(shellboy_protocol::execution::RunStopTarget::exact(
                    "target-run".into(),
                )),
            ))
            .await;
        assert!(response.ok, "{response:?}");
        crate::test_watchdog::watchdog(
        "changed refreshes a pinned tool outside the latest fifty nodes without reloading its body",
        async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    ui.apply(update);
                    for action in ui.take_deferred_actions() {
                        sender.try_send(action).unwrap();
                    }
                }
                if ui
                    .view()
                    .nodes()
                    .iter()
                    .find(|node| node.node_id == "call-node")
                    .unwrap()
                    .presentation
                    .blocks[0]
                    .tool
                    .as_ref()
                    .unwrap()
                    .current_state
                    .as_deref()
                    == Some("exited")
                {
                    break;
                }
            }
        },
    )
    .await
    .unwrap();
        let refreshed = ui
            .view()
            .nodes()
            .iter()
            .find(|node| node.node_id == "call-node")
            .unwrap();
        assert_eq!(refreshed.text, original.text);
        assert_eq!(refreshed.base_char_offset, original.base_char_offset);
        assert_eq!(
            ui.view().navigation.anchor.node_id.as_deref(),
            Some("call-node")
        );
        sender.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pinned_history_navigation_keeps_a_required_window_after_a_newer_read() {
        use shellboy_tui::ui::UiState;
        let (root, owner, control, server) = fixture().await;
        seed_pinned_tool_history(&control).await;
        let mut legacy =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        let mut navigated =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        let _ = legacy.select_thread("thread".into());
        let _ = navigated.select_thread("thread".into());
        let generation = legacy.view().generation;
        let (send, receive) = shellboy_tui::action_channel::channel(8);
        let (updates, incoming) = std::sync::mpsc::sync_channel(128);
        let bridge = tokio::spawn(run_attached_fixture(
            control,
            receive,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        let load = || UiAction::LoadHistory {
            thread_id: "thread".into(),
            generation,
            before_cursor: None,
        };
        let read = |action, window| {
            send.try_send(action).unwrap();
            let incoming = &incoming;
            async move {
                crate::test_watchdog::watchdog("attached pinned History read", async {
                    let deadline =
                        crate::test_watchdog::deadline::Deadline::new("attached UI update");
                    loop {
                        let first =
                            tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
                        for update in std::iter::once(first).chain(incoming.try_iter()) {
                            match &update {
                                UiUpdate::HistoryWindow {
                                    generation: actual, ..
                                } if window && *actual == generation => return update,
                                UiUpdate::History {
                                    generation: actual, ..
                                } if !window && *actual == generation => return update,
                                UiUpdate::LoadFailed {
                                    generation: actual,
                                    message,
                                    ..
                                } if *actual == generation => panic!("{message}"),
                                _ => {}
                            }
                        }
                    }
                })
                .await
                .unwrap()
            }
        };
        let initial = read(load(), false).await;
        legacy.apply(initial.clone());
        navigated.apply(initial);
        assert_eq!(legacy.view().total_nodes, 51);
        assert_eq!(legacy.view().first_ordinal, 1);
        assert!(
            !legacy
                .view()
                .nodes()
                .iter()
                .any(|n| n.node_id == "call-node")
        );
        legacy.view_mut().navigation.select_reading();
        legacy.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("call-node".into()),
            char_offset: 0,
        };

        let unsolicited = read(
            UiAction::LoadHistoryWindow {
                thread_id: "thread".into(),
                generation,
                view_revision: legacy.view().navigation.view_revision,
                ordinal: 0,
                char_offset: 0,
                from_end: false,
                selection_revision: legacy.view().selection_revision,
            },
            true,
        )
        .await;
        let required = read(
            request_pinned_tool_navigation(&mut navigated)
                .into_iter()
                .find(|a| matches!(a, UiAction::LoadHistoryWindow { .. }))
                .unwrap(),
            true,
        )
        .await;
        assert!(
            matches!(&required, UiUpdate::HistoryWindow { nodes, .. } if nodes.iter().any(|n| n.node_id == "call-node"))
        );
        // Deliver the newer read before either of the older replies reaches the UI.
        let newer = read(load(), false).await;
        let newer_sequence = match &newer {
            UiUpdate::History { read_revision, .. } => *read_revision,
            _ => unreachable!(),
        };
        assert!(
            matches!(&required,UiUpdate::HistoryWindow{read_revision,..} if *read_revision<newer_sequence)
        );
        legacy.apply(newer.clone());
        navigated.apply(newer);
        legacy.apply(unsolicited);
        navigated.apply(required);
        assert!(
            !legacy
                .view()
                .nodes()
                .iter()
                .any(|n| n.node_id == "call-node"),
            "unregistered stale reply is correctly rejected"
        );
        assert!(
            navigated
                .view()
                .nodes()
                .iter()
                .any(|n| n.node_id == "call-node"),
            "registered navigation remains required despite newer queue facts"
        );
        assert_eq!(
            navigated.view().delivery_read_revision,
            newer_sequence,
            "queue facts cannot regress"
        );
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_detail_composes_saved_owner_facts_over_ipc() {
    use crate::tui_attached_fixture::unbound_fixture;
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{ApiError, Command, ErrorCode, Response},
    };
    use shellboy_tui::watch::{BrowserMode, WatchReader, WatchState};
    let (root, owner, control) = unbound_fixture("en").await;
    control.start().await.unwrap();
    control.store.database.call(|db| {
        db.execute_batch(r#"
            UPDATE thread SET parent_thread_id='independent' WHERE id='thread';
            UPDATE thread SET deleted_at='2026-11-24T00:00:03Z' WHERE id='independent';
            INSERT INTO node(id,kind,created_at,payload_json) VALUES
                ('watch-answer','message','2026-11-24T00:00:01Z','{"content":[{"type":"output_text","text":"visible saved answer"}]}'),
                ('watch-pending','user','2026-11-24T00:00:02Z','{}');
            UPDATE node SET turn_id='target-run', payload_bytes=octet_length(payload_json) WHERE id='watch-answer';
            UPDATE turn SET answer_node_id='watch-answer' WHERE id='target-run';
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)
                VALUES('watch-receipt','watch-op','{"kind":"external_cli","label":"human"}','thread','watch-pending','accepted','2026-11-24T00:00:02Z');
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                VALUES('watch-shell','target-run','target-run','watch-shell-op','stopping','/','{"command":"echo watch"}','UTF-8','UTF-8','closed','2026-11-24T00:00:01Z');
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<127)
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
            SELECT 'watch-extra-'||i,'target-run','target-run','watch-extra-op-'||i,'stopping','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:02Z' FROM n;
        "#)?;
        Ok(())
    }).await.unwrap();
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Copy, Clone)]
    enum Refusal {
        None,
        Pending,
        Turn,
        Detail,
    }
    let refusal = std::sync::Arc::new(AtomicUsize::new(Refusal::None as usize));
    let mode = refusal.clone();
    let (send, mut incoming) = tokio::sync::mpsc::channel::<Invocation>(8);
    let (dispatch, receive) = tokio::sync::mpsc::channel(8);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let (ready, baseline) = tokio::sync::oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut ready = Some(ready);
        while let Some(invocation) = incoming.recv().await {
            if matches!(&invocation.request.command, Command::EventsWait(args)
                if args.change_cursor.is_some() && args.thread_ids.is_empty())
                && let Some(ready) = ready.take()
            {
                let _ = ready.send(());
            }
            let mode = mode.load(Ordering::Relaxed);
            let refuse = match &invocation.request.command {
                Command::MessagePending(_) => mode == Refusal::Pending as usize,
                Command::TurnList(_) => mode == Refusal::Turn as usize,
                Command::ThreadList(args) if mode == Refusal::Detail as usize => {
                    args.include_activity
                        && args
                            .thread_ids
                            .as_ref()
                            .is_some_and(|ids| ids == &["missing-detail", "thread"])
                }
                _ => false,
            };
            if refuse {
                let _ = invocation.reply.send(Response::failure(
                    invocation.request.operation_id,
                    ApiError::new(ErrorCode::InvalidState, "fixture refusal"),
                ));
            } else if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let (send, actions) = shellboy_tui::action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        actions,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    crate::test_watchdog::watchdog("Watch saved-feed baseline", baseline)
        .await
        .unwrap()
        .unwrap();
    let observe = |generation, need_details: bool| {
        send.try_send(UiAction::ObserveBrowser {
            generation,
            filter: String::new(),
            selected: Some("thread".into()),
            visible: true,
            mode: BrowserMode::Watch,
            descendant_root: None,
            detail_ids: if need_details {
                vec!["thread".into()]
            } else {
                vec!["missing-detail".into(), "thread".into()]
            },
            detail_parent_ids: vec!["independent".into()],
        })
        .unwrap();
        let incoming = &incoming;
        async move {
            crate::test_watchdog::watchdog("attached Watch observation", async {
                let mut patch = None;
                let mut detail = None;
                let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
                loop {
                    let first = tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
                    for update in std::iter::once(first).chain(incoming.try_iter()) {
                        match update {
                            UiUpdate::BrowserPatch { patch: value }
                                if value.generation == generation =>
                            {
                                patch = Some(value)
                            }
                            UiUpdate::WatchDetails {
                                generation: actual,
                                details,
                                missing_ids,
                                ..
                            } if actual == generation => {
                                assert!(need_details, "refused read fabricated Watch details");
                                detail = Some((details, missing_ids));
                            }
                            UiUpdate::BrowserPatchFailed {
                                generation: actual,
                                error,
                            } if actual == generation => panic!("{error}"),
                            _ => {}
                        }
                    }
                    if (!need_details || detail.is_some())
                        && let Some(patch) = patch
                    {
                        return (patch, detail);
                    }
                }
            })
            .await
            .unwrap()
        }
    };
    let (_, details) = observe(1, true).await;
    let (details, _) = details.unwrap();
    assert_eq!(details.len(), 1);
    let facts = details[0].facts();
    assert_eq!(facts.parent_title.as_deref(), Some("Deleted parent"));
    assert_eq!(facts.answer_id.as_deref(), Some("watch-answer"));
    assert_eq!(
        facts.answer_preview.as_deref(),
        Some("visible saved answer")
    );
    assert_eq!(facts.pending_messages, Some((1, true)));
    let work = facts.work.as_ref().unwrap();
    assert_eq!(work.shells, 128);
    assert_eq!(work.rows.len(), 1);
    assert_eq!(work.rows[0].state, "stopping");
    assert!(work.rows[0].label.contains("echo watch"));
    assert!(facts.refused_readers.is_empty());
    assert!(!facts.shell_selection_limited);

    refusal.store(Refusal::Pending as usize, Ordering::Relaxed);
    control.store.database.call(|db| {
        db.execute_batch(r#"
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
            VALUES ('watch-extra-128','target-run','target-run','watch-extra-op-128','stopping','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:02Z');
        "#)?;
        Ok(())
    }).await.unwrap();
    let (patch, details) = observe(2, true).await;
    assert_eq!(
        patch
            .rows
            .iter()
            .map(|row| row.thread_id.as_str())
            .collect::<Vec<_>>(),
        ["thread"]
    );
    let (details, missing_ids) = details.unwrap();
    let facts = details[0].facts();
    assert!(missing_ids.is_empty());
    assert_eq!(facts.pending_messages, None);
    assert_eq!(facts.refused_readers, [WatchReader::Pending]);
    assert_eq!(facts.parent_title.as_deref(), Some("Deleted parent"));
    assert_eq!(
        facts.answer_preview.as_deref(),
        Some("visible saved answer")
    );
    assert!(facts.shell_selection_limited);
    let work = facts.work.as_ref().unwrap();
    assert_eq!(work.shells, 128);
    assert!(work.rows.is_empty());
    refusal.store(Refusal::Turn as usize, Ordering::Relaxed);
    let (patch, details) = observe(3, true).await;
    assert_eq!(patch.rows[0].thread_id, "thread");
    let (details, _) = details.unwrap();
    let facts = details[0].facts();
    assert_eq!(facts.refused_readers, [WatchReader::Turn]);
    assert_eq!(facts.pending_messages, Some((1, true)));
    assert!(facts.answer_id.is_none() && facts.answer_preview.is_none());

    control.store.database.call(|db| {
        db.execute_batch("UPDATE run SET state='completed' WHERE id='target-run'; UPDATE turn SET state='completed' WHERE id='target-run';")?;
        Ok(())
    }).await.unwrap();
    refusal.store(Refusal::Detail as usize, Ordering::Relaxed);
    let (patch, details) = observe(4, false).await;
    assert!(details.is_none());
    assert!(patch.rows.iter().any(|row| row.thread_id == "thread"
        && row.activity == shellboy_protocol::activity::ActivityPhase::Completed));
    let mut watch = WatchState::default();
    watch.open(patch.generation, patch.watch_summaries);
    assert!(watch.row("thread").is_some());
    assert!(watch.mark_opened("thread").is_none());
    assert!(watch.seen_completions().is_empty());
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
    relay.await.unwrap();
    serving.await.unwrap();
}

mod current_view {
    use super::*;
    use crate::{app::DataOwner, control::Control};
    use serde_json::json;
    use shellboy_tui::{action_channel, history_node::UiNode};
    use std::sync::{Arc, mpsc};
    type Update = UiUpdate<ApiError, ContentFilterFacts>;
    type Actions = action_channel::ActionSender<crate::client_operation::ClientOperation>;

    async fn served(
        root: &tempfile::TempDir,
    ) -> (DataOwner, Arc<Control>, crate::ipc::LocalServer) {
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, dispatcher) = tokio::sync::mpsc::channel(16);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        tokio::spawn(control.clone().serve(dispatcher));
        control.start().await.unwrap();
        (owner, control, server)
    }

    fn select(send: &Actions, generation: u64) {
        send.try_send(UiAction::SelectThread {
            thread_id: "t".into(),
            generation,
            view_revision: 0,
            known_view: None,
            reply_scope: Default::default(),
        })
        .unwrap();
    }

    async fn refresh(
        send: &Actions,
        incoming: &mpsc::Receiver<Update>,
        generation: u64,
        revision: u64,
        nodes: Vec<UiNode>,
    ) -> Update {
        send.try_send(UiAction::RefreshTools {
            thread_id: "t".into(),
            generation,
            revision,
            view_revision: 3,
            anchor: None,
            nodes,
        })
        .unwrap();
        crate::test_watchdog::watchdog("attached CurrentView refresh", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match &update {
                        UiUpdate::CurrentView {
                            generation: seen,
                            tool_facts: Some(scope),
                            ..
                        } if *seen == generation && scope.revision == revision => return update,
                        UiUpdate::LoadFailed {
                            generation: seen,
                            message,
                            ..
                        } if *seen == generation => panic!("{message}"),
                        _ => {}
                    }
                }
            }
        })
        .await
        .unwrap()
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn source_kind_filters_match_existing_recovery_and_usage_projections() {
        const ADOPTED: &str = "00000000-0000-4000-8000-00000000000a";
        const FAILED: &str = "00000000-0000-4000-8000-0000000000ff";
        let root = tempfile::tempdir().unwrap();
        let (owner, control, server) = served(&root).await;
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','saved','/','','p','m','2026-01-01T00:00:00Z');
                INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:03Z');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:03Z');
                INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('resume','context_changed','{}','t','{\"kind\":\"recovery_resumed\",\"change\":{\"run_id\":\"r\",\"turn_id\":\"u\"}}','2026-01-01T00:00:02Z');")?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at,ended_at)VALUES('conversation','t',?1,'u',0,0,'p','m',0,'completed','{}','{\"input_tokens_details\":{\"cached_tokens\":17}}','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z')",[ADOPTED])?;
            let failure=json!({"error":crate::model::ModelError::new("provider","saved failure")}).to_string();
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at,ended_at)VALUES('conversation','t',?1,'u',0,0,'p','m',0,'failed','{}',?2,'2026-01-01T00:00:00Z','2026-01-01T00:00:01Z')",rusqlite::params![FAILED,failure])?;
            for (ordinal,id,kind,payload) in [
                (0,"actual-event","event",json!({"event_id":"resume"})),
                (1,"spoof-assistant","assistant_response",json!({"event_id":"resume","text":"paid assistant response"})),
                (2,"plain-assistant","assistant",json!({"text":"existing assistant kind"})),
            ] {
                crate::history::append_node(&tx,"t",id,Some("u"),kind,&payload,"2026-01-01T00:00:02Z")?;
                if kind!="event" {
                    tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES(?1,?2,'message','completed','{}',?3)",rusqlite::params![ADOPTED,ordinal,id])?;
                }
            }
            tx.commit()?;Ok(())
        }).await.unwrap();
        let language = control.store.config.ui.language;
        let (send, actions) = action_channel::channel(8);
        let (updates, incoming) = mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control,
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        select(&send, 1);
        let UiUpdate::CurrentView { history, .. } = refresh(&send, &incoming, 1, 7, vec![]).await
        else {
            unreachable!()
        };
        let UiUpdate::History { nodes, .. } = *history else {
            panic!("selected history")
        };
        // Page projection follows the owner's configured UI language.
        let resumed = match language {
            shellboy_protocol::startup::UiLanguage::Ja => "復旧再開",
            shellboy_protocol::startup::UiLanguage::En => "Resume",
        };
        let event = nodes
            .iter()
            .find(|node| node.node_id == "actual-event")
            .unwrap();
        assert!(
            event.presentation.title.starts_with(resumed),
            "{}",
            event.presentation.title
        );
        for id in ["spoof-assistant", "plain-assistant"] {
            let node = nodes.iter().find(|node| node.node_id == id).unwrap();
            assert!(!node.presentation.title.starts_with(resumed));
            assert!(
                !node
                    .presentation
                    .fields
                    .iter()
                    .any(|field| field.key.starts_with("/saved_model_failures/"))
            );
            assert!(
                node.presentation
                    .fields
                    .iter()
                    .any(|field| field.key == "/ui_model_attempt/cached_tokens"
                        && field.value == "17"),
                "both existing assistant projector kinds retain exact adopted usage"
            );
        }
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }

    fn shellboy_fixture_input(
        tx: &rusqlite::Transaction<'_>,
        id: &str,
        admitted: bool,
    ) -> Result<(), crate::storage::StorageError> {
        let at = "2026-01-01T00:00:01Z";
        let payload = json!({"role":"user","content":[{"type":"input_text","text":id}]});
        if admitted {
            crate::history::append_node(tx, "t", id, Some("u"), "user", &payload, at)?;
        } else {
            tx.execute(
                "INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'user',?2,?3)",
                rusqlite::params![id, at, payload.to_string()],
            )?;
        }
        tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,path_admission)VALUES(?1,?1,'{\"kind\":\"external_cli\",\"label\":\"human\"}','t',?1,'r','u',?2,?4,?3)",rusqlite::params![id,if admitted {"applied"}else{"held"},if admitted {"admitted"}else{"unadmitted"},at])?;
        Ok(())
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pending_automatic_title_does_not_claim_selected_path_admission() {
        let root = tempfile::tempdir().unwrap();
        let (owner, control, server) = served(&root).await;
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','','/','','p','m','2026-01-01T00:00:00Z');
                INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');")?;
            shellboy_fixture_input(&tx,"saved pending title",false)?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let database = owner.db.clone();
        let (send, actions) = action_channel::channel(8);
        let (updates, incoming) = mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control,
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        select(&send, 1);
        let history = |observed: Update| {
            let UiUpdate::CurrentView { history, .. } = observed else {
                unreachable!()
            };
            let UiUpdate::History {
                nodes,
                pending,
                read_revision,
                ..
            } = *history
            else {
                panic!("selected history")
            };
            (nodes, pending, read_revision)
        };
        let (nodes, pending, before_sequence) =
            history(refresh(&send, &incoming, 1, 7, vec![]).await);
        assert!(nodes.is_empty());
        assert_eq!(pending.items[0].message_id, "saved pending title");
        database.call(|db| {
            let tx=db.transaction()?;
            assert_eq!(crate::history::append_existing_nodes(&tx,"t",0,&["saved pending title".into()],"2026-01-01T00:00:02Z")?,1);
            tx.execute("UPDATE receipt SET state='applied',path_admission='admitted' WHERE message_node_id='saved pending title'",[])?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let (nodes, pending, after_sequence) =
            history(refresh(&send, &incoming, 1, 8, vec![]).await);
        assert!(
            nodes
                .iter()
                .any(|node| node.role == "user" && node.text.contains("saved pending title"))
        );
        assert_eq!(pending.total, 0);
        assert!(after_sequence > before_sequence);
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }

    use crate::tui_host::selected_owner;
    use crate::tui_terminal::Native;
    use shellboy_tui::host::Host;
    use shellboy_tui::ui_update::ReceiptStatus;
    use tokio_util::sync::CancellationToken;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn current_page_pairs_queue_and_paused_facts_while_activity_arrives_independently() {
        let root = tempfile::tempdir().unwrap();
        let (owner, control, server) = served(&root).await;
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','before','/','','p','m','2026-01-01T00:00:00Z');
                INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
                INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed',json_object('adoption',json_object('outcome','adopted')),'{\"input_tokens\":140,\"output_tokens\":20,\"input_tokens_details\":{\"cached_tokens\":120}}','2026-01-01T00:00:00Z');
                INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','2026-01-01T00:00:00Z');
                INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g','call',0,'shell','{\"command\":\"printf saved\"}','completed');")?;
            shellboy_fixture_input(&tx,"input",true)?;
            let call=json!({"group_id":"g","item":{"type":"function_call","call_id":"call","name":"shell","arguments":"{\"command\":\"printf saved\"}"}});
            crate::history::append_node(&tx,"t","call-source",Some("u"),"assistant_response",&call,"2026-01-01T00:00:01Z")?;
            let result=json!({"group_id":"g","item":{"type":"function_call_output","call_id":"call","output":json!({"status":"exited","exit_code":0,"output":"saved successful output"}).to_string()}});
            crate::history::append_node(&tx,"t","result-source",Some("u"),"tool_result",&result,"2026-01-01T00:00:01Z")?;
            tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','call','result-source','exited')",[])?;
            shellboy_fixture_input(&tx,"queued",false)?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        use shellboy_protocol::input_source::InputSource;
        use shellboy_tui::{
            presentation::{BlockKind, NodePresentation, ToolPresentation},
            selection::ToolObservation,
        };
        let scope = ToolObservation {
            revision: 7,
            view_revision: 3,
            anchor: None,
            nodes: vec![UiNode {
                node_id: "call-source".into(),
                presentation: NodePresentation {
                    blocks: vec![shellboy_tui::presentation::PresentationBlock {
                        kind: BlockKind::ToolCall,
                        tool: Some(ToolPresentation {
                            call_id: "call".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            }],
        };
        assert_eq!(
            Native::read_receipt_states(selected_owner(&control), &["queued".into()])
                .await
                .unwrap(),
            [("queued".into(), ReceiptStatus::Held)]
        );
        let (send, actions) = action_channel::channel(8);
        let (updates, incoming) = mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control,
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        select(&send, 1);
        send.try_send(UiAction::RefreshTools {
            thread_id: "t".into(),
            generation: 1,
            revision: scope.revision,
            view_revision: scope.view_revision,
            anchor: None,
            nodes: scope.nodes,
        })
        .unwrap();
        let mut completed = false;
        let mut current = None;
        let (history, scope) = crate::test_watchdog::receive_until(
            "selected History and independent activity",
            &incoming,
            crate::test_watchdog::WATCHDOG,
            |update| {
                match update {
                    UiUpdate::CurrentView {
                        generation: 1,
                        history,
                        tool_facts: Some(scope),
                        ..
                    } if scope.revision == 7 => current = Some((history, scope)),
                    UiUpdate::Activity {
                        generation: 1,
                        snapshot,
                        ..
                    } => {
                        completed |=
                            snapshot.phase == shellboy_protocol::activity::ActivityPhase::Completed;
                    }
                    _ => {}
                }
                if completed { current.take() } else { None }
            },
        )
        .await;
        let UiUpdate::History {
            nodes,
            pending,
            read_revision,
            ..
        } = *history
        else {
            panic!("selected history")
        };
        assert_eq!(pending.total, 1);
        assert_eq!(pending.items[0].message_id, "queued");
        assert!(read_revision > 0);
        assert!(
            nodes
                .iter()
                .all(|node| node.presentation.read_revision == read_revision)
        );
        let input = nodes.iter().find(|node| node.node_id == "input").unwrap();
        assert_eq!(
            input.presentation.input_source,
            InputSource::Unknown,
            "explicit CLI label does not confer human-band authority"
        );
        assert_eq!((scope.revision, scope.view_revision), (7, 3));
        assert_eq!(scope.nodes[0].presentation.read_revision, read_revision);
        assert_eq!(
            scope.nodes[0].presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .group_id
                .as_deref(),
            Some("g")
        );
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attached_footer_receives_persisted_index_pause_and_clear() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n[embedding]\nconnection='fixture'\nmodel='synthetic'\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let family = crate::digest::sha256_hex(
            b"fixture\0http://127.0.0.1:9/v1\0synthetic\0unicode-paragraph-v1",
        );
        let key = format!("index.pause.{family}");
        let saved_key = key.clone();
        owner.db.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','','/','','p','m','2026-01-01T00:00:00Z')", [])?;
            tx.execute("INSERT INTO app_meta(key,value) VALUES(?1,?2)", rusqlite::params![saved_key, r#"{"kind":"transport","message":"private provider text"}"#])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, mut calls) = tokio::sync::mpsc::channel::<crate::ipc::Invocation>(16);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let (dispatch, dispatcher) = tokio::sync::mpsc::channel(16);
        let dispatcher = tokio::spawn(control.clone().serve(dispatcher));
        let counters = std::sync::Arc::new([
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        ]);
        let observed = counters.clone();
        let relay = tokio::spawn(async move {
            use crate::protocol::Command;
            use std::sync::atomic::Ordering::Relaxed;
            while let Some(invocation) = calls.recv().await {
                match &invocation.request.command {
                    Command::IndexStatus(_) => {
                        observed[0].fetch_add(1, Relaxed);
                    }
                    Command::ConversationObserve(_) | Command::HistoryRead(_) => {
                        observed[1].fetch_add(1, Relaxed);
                    }
                    _ => {}
                }
                if dispatch.send(invocation).await.is_err() {
                    break;
                }
            }
        });
        control.start().await.unwrap();
        let native = selected_owner(&control);
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let error = Native::read_activity(native, &control.store.config, "t", cancelled)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, crate::protocol::ErrorCode::InvalidState);
        // Prove the owner read does not require the writer, without holding a
        // database worker while the attached client is trying to start.
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let pending = owner
            .db
            .try_call(move |_| {
                let _ = entered.send(());
                let _ = blocked.recv();
                Ok(())
            })
            .unwrap();
        crate::test_watchdog::watchdog("initial activity writer held", ready)
            .await
            .unwrap()
            .unwrap();
        let initial = crate::test_watchdog::watchdog(
            "initial activity while writer is held",
            Native::read_activity(native, &control.store.config, "t", CancellationToken::new()),
        )
        .await;
        drop(release);
        pending.receive().await.unwrap();
        let paused = Some(crate::index::PauseReason::Transport);
        initial.unwrap().unwrap();

        let retry = crate::protocol::Request::new(
            owner.operation_epoch.mint(),
            crate::protocol::Command::IndexRetry(Default::default()),
        );
        let (send, actions) = action_channel::channel(8);
        let (updates, incoming) = mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        async fn index_pause(
            incoming: &mpsc::Receiver<Update>,
            expected: Option<crate::index::PauseReason>,
        ) {
            crate::test_watchdog::receive_until(
                "attached index footer state",
                incoming,
                crate::test_watchdog::WATCHDOG,
                |update| match update {
                    UiUpdate::IndexPause { pause } if pause == expected => Some(()),
                    _ => None,
                },
            )
            .await;
        }
        use std::sync::atomic::Ordering::Relaxed;
        index_pause(&incoming, paused).await;
        assert_eq!(counters[0].load(Relaxed), 1);
        select(&send, 1);
        refresh(&send, &incoming, 1, 1, vec![]).await;
        assert_eq!(
            counters[0].load(Relaxed),
            1,
            "selected refresh is not an index mark"
        );
        let history = counters[1].load(Relaxed);
        let cleared = control.request(retry).await;
        assert!(cleared.ok, "{cleared:?}");
        index_pause(&incoming, None).await;
        assert_eq!(counters[0].load(Relaxed), 2);
        assert_eq!(
            counters[1].load(Relaxed),
            history,
            "index clear must not reopen selected History"
        );
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
        relay.await.unwrap();
        dispatcher.await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ordinary_history_and_receipts_do_not_require_writer_admission() {
        let root = tempfile::tempdir().unwrap();
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','paired saved name','/','','p','m','2026-01-01T00:00:00Z')",[])?;
            tx.execute_batch("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z'); INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z');")?;
            tx.execute_batch("INSERT INTO thread(id,parent_thread_id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t-child','t','unowned descendant','/','','p','m','2026-01-01T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r-child','t-child','live','2026-01-01T00:00:00Z');")?;
            shellboy_fixture_input(&tx,"held-paired",false)?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, dispatcher) = tokio::sync::mpsc::channel(16);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(dispatcher));
        // The first native request initializes Control via the writer. Hold
        // the writer only after readiness, as the embedded launcher does.
        control.start().await.unwrap();
        let database = owner.db.clone();
        let (send, actions) = action_channel::channel(8);
        let (updates, incoming) = mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        select(&send, 3);
        refresh(&send, &incoming, 3, 7, vec![]).await;
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let pending = database
            .try_call(move |_| {
                let _ = entered.send(());
                let _ = blocked.recv();
                Ok(())
            })
            .unwrap();
        crate::test_watchdog::watchdog("E readonly observation", ready)
            .await
            .unwrap()
            .unwrap();
        let window = crate::test_watchdog::watchdog(
            "ordinary HistoryWindow while writer held",
            selected_owner(&control).call::<shellboy_protocol::history_reply::HistoryWindow>(
                crate::protocol::Command::HistoryWindow(crate::protocol::HistoryWindowArgs {
                    include_placement: false,
                    outstanding_operation_ids: Vec::new(),
                    terminal_reply_id: None,
                    thread_id: "t".into(),
                    before: 1,
                    after: 0,
                    ordinal: None,
                    node_id: None,
                    expect_node_id: None,
                    include_observation: true,
                    observe_node_ids: vec![],
                    items: false,
                    excerpt_chars: 0,
                }),
            ),
        )
        .await;
        let receipts = crate::test_watchdog::watchdog(
            "receipt read while writer held",
            Native::read_receipt_states(selected_owner(&control), &["held-paired".into()]),
        )
        .await;
        drop(release);
        pending.receive().await.unwrap();
        assert_eq!(
            receipts.unwrap().unwrap(),
            [("held-paired".into(), ReceiptStatus::Held)]
        );
        let observation = window.unwrap().unwrap().observation.unwrap();
        assert_eq!(observation.pending.items[0].message_id, "held-paired");
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
        dispatcher.await.unwrap();
    }
}
