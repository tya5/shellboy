use crate::tui_attached_fixture::{
    finish_bridge, fixture, fixture_with_language, run_attached_fixture,
};
use shellboy_tui::{action_channel, ui_action::UiAction, ui_update::UiUpdate};

// Preserve the current-thread runtime for saved-event burst fixtures.
/// The next UI update; an expired wait names its caller, so a timeout says which wait it was.
#[track_caller]
fn next_on_blocking_worker<T: Send + 'static>(
    receiver: &mut Option<std::sync::mpsc::Receiver<T>>,
    deadline: &crate::test_watchdog::deadline::Deadline,
) -> impl std::future::Future<Output = T> {
    let caller = std::panic::Location::caller();
    let rx = receiver.take().unwrap();
    let deadline = deadline.clone();
    async move {
        let (rx, result) = tokio::task::spawn_blocking(move || {
            let result = deadline.receive(&rx);
            // This thread finishes even when the test watchdog cancelled the wait.
            if let Err(error) = &result {
                eprintln!("waiting for the attached update at {caller}: {error:?}");
            }
            (rx, result)
        })
        .await
        .unwrap();
        *receiver = Some(rx);
        result.unwrap_or_else(|error| {
            panic!("waiting for the attached update at {caller}: {error:?}")
        })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_failed_metadata_refreshes_do_not_mint_observation_notices() {
    let (root, owner, control, server) = fixture_with_language("ja").await;
    let selection_revision = owner
        .db
        .call(|db| {
            crate::control::test_support::seed_failed_history_tool(db)?;
            Ok(
                crate::history::selection_revision(db, "thread", crate::history::ThreadScope::Live)?
                    as u64,
            )
        })
        .await
        .unwrap();
    let (send, receive) = action_channel::channel(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut stamp = None;
    for view_revision in 1..=3 {
        send.try_send(UiAction::LoadHistoryWindow {
            thread_id: "thread".into(),
            generation: 0,
            view_revision,
            ordinal: 0,
            char_offset: 0,
            from_end: false,
            selection_revision,
        })
        .unwrap();
        let nodes = crate::test_watchdog::watchdog("exact failed tool history window", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    if let UiUpdate::HistoryWindow {
                        thread_id,
                        generation: 0,
                        view_revision: observed,
                        nodes,
                        ..
                    } = update
                        && thread_id == "thread"
                        && observed == view_revision
                    {
                        return nodes;
                    }
                }
            }
        })
        .await
        .unwrap();
        let [node] = nodes.as_slice() else {
            panic!("the exact selected tool result must be present")
        };
        assert_eq!(node.node_id, "no-raw-node");
        assert!(node.presentation.blocks.iter().any(|block| {
            block
                .tool
                .as_ref()
                .is_some_and(|tool| tool.requires_attention())
        }));
        assert!(
            !node
                .presentation
                .fields
                .iter()
                .any(|field| field.key.starts_with("/ui_raw_stream_preview"))
        );
        if let Some(previous) = stamp {
            assert_eq!(node.presentation.projection_stamp, Some(previous));
        }
        stamp = node.presentation.projection_stamp;
    }
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_history_targets_are_local_errors_and_do_not_stop_other_runs() {
    let (root, owner, control, server) = fixture_with_language("en").await;
    owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            for ordinal in 0..51 {
                crate::history::append_node(
                    &tx,
                    "thread",
                    &format!("page-{ordinal}"),
                    None,
                    "user",
                    &serde_json::json!({"role":"user","content":[{"type":"input_text","text":"page"}]}),
                    "now",
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let database = owner.db.clone();
    let (send, receive) = action_channel::channel(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    send.try_send(UiAction::LoadHistory {
        thread_id: "thread".into(),
        generation: 7,
        before_cursor: None,
    })
    .unwrap();
    let cursor = crate::test_watchdog::receive_until(
        "initial selected History cursor",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| match update {
            UiUpdate::History {
                thread_id,
                generation: 7,
                append: false,
                before_cursor,
                ..
            } if thread_id == "thread" => {
                Some(before_cursor.expect("initial History has an older page"))
            }
            UiUpdate::LoadFailed {
                generation: 7,
                message,
                ..
            } => panic!("{message}"),
            _ => None,
        },
    )
    .await;
    send.try_send(UiAction::LoadHistory {
        thread_id: "thread".into(),
        generation: 7,
        before_cursor: Some(cursor.clone()),
    })
    .unwrap();
    crate::test_watchdog::receive_until(
        "selected continuation before deletion",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| match update {
            UiUpdate::History {
                thread_id,
                generation: 7,
                append: true,
                ..
            } if thread_id == "thread" => Some(()),
            UiUpdate::LoadFailed {
                generation: 7,
                message,
                ..
            } => panic!("{message}"),
            _ => None,
        },
    )
    .await;
    for (case, target) in ["missing", "thread"].into_iter().enumerate() {
        if target == "thread" {
            database
                .call(|db| {
                    db.execute("UPDATE thread SET deleted_at='now' WHERE id='thread'", [])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        let generation = 10 + case as u64 * 4;
        for (generation, action, view) in [
            (
                generation,
                UiAction::LoadHistory {
                    thread_id: target.into(),
                    generation,
                    before_cursor: None,
                },
                None,
            ),
            (
                generation + 1,
                UiAction::LoadHistory {
                    thread_id: target.into(),
                    generation: generation + 1,
                    before_cursor: Some(cursor.clone()),
                },
                None,
            ),
            (
                generation + 2,
                UiAction::RebaseHistory {
                    thread_id: target.into(),
                    generation: generation + 2,
                    view_revision: 1,
                    anchor: Default::default(),
                },
                Some(1),
            ),
            (
                generation + 3,
                UiAction::LoadHistoryWindow {
                    thread_id: target.into(),
                    generation: generation + 3,
                    view_revision: 2,
                    ordinal: 0,
                    char_offset: 0,
                    from_end: false,
                    selection_revision: 0,
                },
                Some(2),
            ),
        ] {
            send.try_send(action).unwrap();
            crate::test_watchdog::watchdog("missing target through attached History", async {
                let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
                loop {
                    let first =
                        tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                    for update in std::iter::once(first).chain(incoming.try_iter()) {
                        match update {
                            UiUpdate::LoadFailed {
                                thread_id,
                                generation: observed,
                                view_revision,
                                ..
                            } if thread_id == target && observed == generation => {
                                assert_eq!(view_revision, view);
                                return;
                            }
                            UiUpdate::HistoryInvalidated {
                                thread_id,
                                generation: observed,
                                ..
                            } if thread_id == target && observed == generation => {
                                panic!("a missing Thread must not be reported as a stale cursor");
                            }
                            _ => {}
                        }
                    }
                }
            })
            .await
            .unwrap();
        }
    }
    let state = database
        .call(|db| {
            Ok(db.query_row(
                "SELECT state FROM run WHERE id='independent-run'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(state, "live");
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies the UI observation timestamp for the preview scope and instance fence"
)]
async fn native_preview_is_scoped_answer_only_and_instance_fenced() {
    let (_root, owner, control, server) = fixture().await;
    let data_dir = &owner.loaded.data_dir;
    let instance = &control.store.instance_id;
    let selected = control.fixture_live_text("thread");
    let hidden = control.fixture_live_text("independent");
    assert!(hidden.record(0, "hidden answer", false));
    assert!(selected.record(0, "synthetic reasoning", true));
    assert!(selected.record(19, "visible answer", false));
    selected.received(crate::test_clock::std_now());
    let page = shellboy_tui::selected_events::wait_scoped::<crate::tui_terminal::Native>(
        data_dir,
        instance,
        None,
        false,
        Some("thread".into()),
    )
    .await
    .unwrap();
    let attempts = page.live_text.unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].thread_id, "thread");
    assert_eq!(attempts[0].attempt_id, "fixture-attempt");
    assert!(attempts[0].receive_age_ms.is_some());
    assert_eq!(attempts[0].deltas.len(), 1);
    assert_eq!(attempts[0].deltas[0].text, "visible answer");
    let error = shellboy_tui::selected_events::wait_scoped::<crate::tui_terminal::Native>(
        data_dir,
        "wrong-owner",
        None,
        false,
        Some("thread".into()),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, crate::protocol::ErrorCode::ProtocolMismatch);
    drop(selected);
    drop(hidden);
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_reply_recovers_through_native_dispatch_without_another_provider_event() {
    selected_reply_handoff(false, false, false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_scrolled_history_keeps_its_anchor_on_a_covered_append() {
    selected_reply_handoff(true, false, false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_missed_history_offer_recovers_with_one_baseline() {
    selected_reply_handoff(false, true, false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_failed_reply_with_unsaved_attachment_notice_stays_visible() {
    selected_reply_handoff(false, false, true).await;
}

async fn selected_reply_handoff(scrolled: bool, miss_offer: bool, failed_attachment: bool) {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{
            ApiError, Command, Deliver, ErrorCode, MessageSendArgs, Request, Response,
            ThreadCreateArgs, WaitArgs, WaitCondition,
        },
        test_streaming_provider::{provider, sse},
        tui_attached_fixture::fixture_at,
    };
    use ratatui::{Terminal, backend::TestBackend};
    use serde_json::json;
    use shellboy_tui::ui::{UiState, draw};
    let (url, mut model_requests, model_server) = provider().await;
    let (root, owner, control) = fixture_at("en", &url).await;
    let data_dir = owner.loaded.data_dir.clone();
    let text = "continuously visible answer";
    let (rpc, mut calls) = tokio::sync::mpsc::channel::<Invocation>(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = tokio::sync::mpsc::channel(16);
    let serving = tokio::spawn(control.clone().serve(requests));
    let observed_reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reads = observed_reads.clone();
    let observed_previews = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let previews = observed_previews.clone();
    let (armed, mut admissions) = tokio::sync::mpsc::unbounded_channel();
    let probe = control.clone();
    let settled_owner = control.clone();
    let (release_wait, blocked_wait) = tokio::sync::oneshot::channel();
    let (wait_blocked, mut blocked_cursor) = tokio::sync::mpsc::unbounded_channel();
    let relay = tokio::spawn(async move {
        let mut refused = false;
        let mut hold_recovered_wait = false;
        let mut blocked_wait = Some(blocked_wait);
        while let Some(invocation) = calls.recv().await {
            match &invocation.request.command {
                Command::ConversationObserve(args) if args.display.is_none() => {
                    previews.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                Command::ConversationObserve(_) | Command::HistoryRead(_) => {
                    reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                _ => {}
            }
            if hold_recovered_wait
                && let Command::EventsWait(args) = &invocation.request.command
                && args.history_display
                && args.timeout_ms > 0
                && let Some(blocked_wait) = blocked_wait.take()
            {
                wait_blocked.send(args.change_cursor.clone()).unwrap();
                blocked_wait.await.unwrap();
            }
            let admission = match &invocation.request.command {
                Command::EventsWait(args) if args.history_display && args.timeout_ms > 0 => Some((
                    args.change_cursor.clone(),
                    probe.observe_events_wait_admission(args.clone()),
                )),
                _ => None,
            };
            if !refused
                && matches!(&invocation.request.command,
                Command::ConversationObserve(args) if args.painted.is_some())
            {
                refused = true;
                let _ = invocation.reply.send(Response::failure(
                    invocation.request.operation_id,
                    ApiError::new(ErrorCode::InvalidState, "fixture observation refused"),
                ));
            } else {
                hold_recovered_wait |= miss_offer
                    && refused
                    && matches!(
                        &invocation.request.command,
                        Command::ConversationObserve(args) if args.painted.is_some() && args.display.is_some()
                    );
                if dispatch.send(invocation).await.is_err() {
                    break;
                }
            }
            // A wait that ends unregistered (e.g. refused while the owner
            // closes after Quit) closes its probe; only a registered wait arms.
            if let Some((cursor, admission)) = admission
                && admission.await.is_ok()
            {
                let _ = armed.send(cursor);
            }
        }
    });
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let mut terminal = Terminal::new(TestBackend::new(100, 25)).unwrap();
    let (send, actions) = action_channel::channel(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let created = crate::ipc::call(
        &data_dir,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            cwd: None,
            parent_thread_id: None,
            connection: None,
            model: None,
            effort: None,
        }),
        None,
        None,
    )
    .await
    .unwrap();
    let thread = created.result.expect("created Thread")["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    if failed_attachment {
        let file = root.path().join("first-inclusion.txt");
        std::fs::write(&file, "attachment fixture").unwrap();
        let attached = crate::ipc::call(
            &data_dir,
            Command::AttachmentAdd(crate::protocol::AttachmentAddArgs {
                thread_id: Some(thread.clone()),
                paths: vec![file.to_string_lossy().into_owned()],
                kind: crate::protocol::AttachmentKind::File,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(attached.ok, "{attached:?}");
    }
    // Finish setup before the bridge's non-waiting named-pipe probe.
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        actions,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut incoming = Some(incoming);
    let mut selected = None;
    for action in ui.select_thread(thread.clone()) {
        if let UiAction::SelectThread {
            generation,
            reply_scope,
            ..
        } = &action
        {
            selected = Some((*generation, reply_scope.clone()));
        }
        send.try_send(action).unwrap();
    }
    let (generation, selected) = selected.unwrap();
    let pending = || selected.upgrade().unwrap().lock().unwrap().pending();
    let deadline =
        crate::test_watchdog::deadline::Deadline::new("selected reply dispatch recovery");
    crate::test_watchdog::watchdog("selected reply dispatch recovery", async {
        // Finish the canonical selection before publishing the live reply. A
        // candidate cut racing initial History is not proof of first paint.
        loop {
            let update = next_on_blocking_worker(&mut incoming, &deadline).await;
            let selected = matches!(&update, UiUpdate::History { thread_id, generation: g, .. }
                if thread_id == &thread && *g == generation);
            ui.apply(update);
            if selected {
                break;
            }
        }
        let admitted = crate::ipc::call(&data_dir, Command::MessageSend(MessageSendArgs {
            max_model_requests: None, resume_recovery: false, human: false, sender_label: None,
            deliver: Deliver::Next, thread_id: Some(thread.clone()), text: "Show a reply".into(),
        }), None, None).await.unwrap();
        assert!(admitted.ok, "{:?}", admitted.error);
        let provider = model_requests.recv().await.unwrap();
        assert!(provider.body["input"].is_array());
        provider.delta(text);
        let mut reply = None;
        let mut failed = false;
        let recovered_fence = loop {
            let update = next_on_blocking_worker(&mut incoming, &deadline).await;
            let first = match &update {
                UiUpdate::SelectedPreview { cut, .. }
                | UiUpdate::CurrentView { reply: Some(cut), .. } if cut.requested.is_none() =>
                    cut.successor.as_ref().map(|(stamp, _)| stamp.reply_id.clone()),
                _ => None,
            };
            let refusal = matches!(&update, UiUpdate::LoadFailed { message, .. }
                if message.contains("fixture observation refused"));
            let recovered = match &update {
                UiUpdate::CurrentView { reply: Some(cut), .. }
                    if cut.requested.as_ref().is_some_and(|stamp| Some(&stamp.reply_id) == reply.as_ref())
                    && matches!(cut.disposition, Some(shellboy_protocol::history_reply::ReplyDisposition::Live)) =>
                        cut.history_fence.as_ref().map(|(cursor, _)| cursor.clone()),
                _ => None,
            };
            ui.apply(update);
            if first.is_some() || reply.is_some() {
                let frame = terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
                let visible = frame.buffer.content.iter().map(|cell| cell.symbol()).collect::<String>();
                let count = visible.matches(text).count();
                if reply.is_some() {
                    assert_eq!(count, 1);
                } else if count == 1 {
                    reply = first;
                    send.try_send(UiAction::RenderWidth { width: 81 }).unwrap();
                } else {
                    assert_eq!(count, 0);
                }
            }
            if refusal {
                assert!(reply.is_some());
                failed = true;
                assert!(pending(), "native refusal must not cover the selected demand");
                // A tool refresh provides an ordinary observation opportunity without waking reply demand.
                send.try_send(UiAction::RefreshTools { thread_id: thread.clone(), generation,
                    revision: 1, view_revision: 0, anchor: None, nodes: vec![] }).unwrap();
            }
            if failed && let Some(fence) = recovered {
                assert!(!pending(), "accepted recovery must cover the failed demand");
                break fence;
            }
        };
        if miss_offer {
            assert_eq!(blocked_cursor.recv().await.unwrap().as_ref(), Some(&recovered_fence));
        } else {
            while admissions.recv().await.unwrap().as_ref() != Some(&recovered_fence) {}
        }
        let anchor = scrolled.then(|| shellboy_protocol::draft::ViewAnchor {
            node_id: Some(ui.view().nodes().iter().find(|node| Some(&node.node_id) != reply.as_ref()).expect("saved input").node_id.clone()),
            char_offset: 0,
        });
        if let Some(anchor) = &anchor {
            let viewport = &mut ui.view_mut().navigation;
            viewport.select_reading();
            viewport.anchor = anchor.clone();
        }
        let retained = ui.view().nodes().iter().filter(|node| Some(&node.node_id) != reply.as_ref())
            .map(|node| node.node_id.clone()).collect::<Vec<_>>();
        let before = observed_reads.load(std::sync::atomic::Ordering::Relaxed);
        let before_preview = observed_previews.load(std::sync::atomic::Ordering::Relaxed);
        let (header_arrived, mut held_header) = tokio::sync::oneshot::channel();
        let (release_header, header_release) = tokio::sync::oneshot::channel();
        if miss_offer {
            assert!(settled_owner.header_barrier.lock().unwrap().replace((thread.clone(), header_arrived, header_release)).is_none());
        }
        use shellboy_protocol::history_reply::{HistoryReplyTerminalState, HistoryWindowResult};
        let placement = |reply_id: Option<String>| {
            let thread = &thread;
            let data_dir = &data_dir;
            async move {
            let args = serde_json::from_value(json!({
                "thread_id": thread, "include_placement": true,
                "terminal_reply_id": reply_id,
            })).unwrap();
            let response = crate::ipc::call(data_dir, Command::HistoryWindow(args), None, None).await.unwrap();
            assert!(response.ok, "{response:?}");
            serde_json::from_value::<HistoryWindowResult>(response.result.unwrap()).unwrap()
            }
        };
        let mut expected_tail = None;
        if failed_attachment {
            let before = placement(None).await;
            let live = before.placement.unwrap().live.unwrap();
            expected_tail = Some(before.window.total);
            assert_eq!(Some(&live.reply_id), reply.as_ref());
            assert!(live.position.ordinal > before.window.total, "a notice slot precedes the live reply");
            provider.raw(sse(&json!({"type":"response.failed","response":{
                "id":"native-reply", "status":"failed", "error":{"code":"invalid_request_error","message":"fixture failure"}
            }})));
        } else {
        provider.raw(sse(&json!({"type":"response.completed","response":{
            "id":"native-reply", "status":"completed", "output":[{"type":"message", "role":"assistant", "id":"fixture-message",
                "status":"completed", "content":[{"type":"output_text","text":text}]}]
        }})));
        }
        drop(provider);
        if miss_offer {
            let wait = settled_owner.request(Request::new(settled_owner.store.operation_epoch.mint(), Command::Wait(WaitArgs {
                conditions: vec![WaitCondition::ThreadSettled { thread_ids: vec![thread.clone()], states: vec!["completed".into()] }],
                timeout_ms: 30_000,
                settlement_cursor: None,
            }))).await;
            assert!(wait.ok, "{wait:?}");
            assert_eq!(wait.result.unwrap()["matched"].as_array().unwrap().len(), 1);
            release_wait.send(()).unwrap();
            (&mut held_header).await.unwrap();
        }
        // The missed-offer path already witnessed committed settlement above.
        let mut settled = failed_attachment || miss_offer;
        let mut shown = false;
        let mut release_header = Some(release_header);
        while !settled || !shown {
            let update = next_on_blocking_worker(&mut incoming, &deadline).await;
            if let UiUpdate::Activity { thread_id, snapshot, .. } = &update
                && thread_id == &thread
                && snapshot.phase == shellboy_protocol::activity::ActivityPhase::Completed
            {
                settled = true;
            }
            ui.apply(update);
            let saved = !selected.upgrade().unwrap().lock().unwrap().painted()
                && ui.view().nodes().iter().any(|node| {
                    Some(&node.node_id) == reply.as_ref() && node.text == text
                });
            let frame = terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
            let visible = frame.buffer.content.iter().map(|cell| cell.symbol()).collect::<String>();
            if let Some(anchor) = &anchor {
                assert_eq!(&ui.view().navigation.anchor, anchor);
                if ui.view().navigation.unseen() {
                    assert_eq!(ui.view().nodes().iter().map(|node| node.node_id.clone()).collect::<Vec<_>>(), retained);
                    assert!(!saved);
                    shown = true;
                }
            } else {
                assert_eq!(visible.matches(text).count(), 1);
                shown |= saved;
                if miss_offer && shown && let Some(release) = release_header.take() {
                    release.send(()).unwrap();
                }
            }
        }
        if let Some(expected_tail) = expected_tail {
            let saved = placement(reply.clone()).await;
            let terminal = saved.placement.unwrap().terminal.unwrap();
            assert_eq!(Some(&terminal.reply_id), reply.as_ref());
            let HistoryReplyTerminalState::Saved { position: Some(position) } = terminal.state else {
                panic!("the published reply was not saved at a selected position");
            };
            assert_eq!(position.ordinal, expected_tail);
            assert_eq!(ui.view().nodes().iter().map(|node| node.node_id.clone()).collect::<Vec<_>>(),
                retained.into_iter().chain(reply).collect::<Vec<_>>(),
                "the unsaved attachment notice must not leave a visible row or replace the live ID");
            return;
        }
        let frame = terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let visible = frame.buffer.content.iter().map(|cell| cell.symbol()).collect::<String>();
        assert_eq!(visible.matches(text).count(), usize::from(!scrolled));
        assert_eq!(observed_reads.load(std::sync::atomic::Ordering::Relaxed), before + usize::from(miss_offer),
            "only a missed append may trigger a new selected History baseline");
        if !miss_offer {
            assert_eq!(observed_previews.load(std::sync::atomic::Ordering::Relaxed), before_preview,
                "a covered saved reply needs no preview read either");
        }
        if !miss_offer && !scrolled {
            let revision = placement(None).await.window.revision;
            assert_scoped_metadata_preserves_selected_paint(
                &data_dir, &settled_owner, &thread, generation, revision, &mut ui, &mut terminal,
            ).await;
        }
    }).await.unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming.unwrap()).await;
    relay.await.unwrap();
    serving.await.unwrap();
    model_server.abort();
    assert!(model_server.await.unwrap_err().is_cancelled());
}

/// A relay hold: the first invocation its matcher accepts reports its EventsWait
/// cursor (if any) and reaches Control only once released.
type Hold = (
    fn(&crate::protocol::Command) -> bool,
    tokio::sync::oneshot::Sender<Option<String>>,
    tokio::sync::oneshot::Receiver<()>,
);

type AttachedUpdate =
    UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>;

/// An attached client on a created Thread whose IPC passes a relay with armed holds.
struct HeldAttached {
    root: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    thread: String,
    attachment: Option<String>,
    control: std::sync::Arc<crate::control::Control>,
    holds: std::sync::Arc<std::sync::Mutex<Vec<Hold>>>,
    model_requests: tokio::sync::mpsc::Receiver<crate::test_streaming_provider::Provider>,
    model_server: tokio::task::JoinHandle<()>,
    relay: tokio::task::JoinHandle<()>,
    serving: tokio::task::JoinHandle<()>,
    bridge: tokio::task::JoinHandle<Result<(), crate::protocol::ApiError>>,
    send: action_channel::ActionSender<crate::client_operation::ClientOperation>,
    incoming: Option<std::sync::mpsc::Receiver<AttachedUpdate>>,
    ui: shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
}

impl HeldAttached {
    async fn start(attachment: bool) -> Self {
        use crate::{
            ipc::{Invocation, LocalServer},
            protocol::{AttachmentAddArgs, AttachmentKind, Command, ThreadCreateArgs},
            test_streaming_provider::provider,
            tui_attached_fixture::fixture_at,
        };
        let (url, model_requests, model_server) = provider().await;
        let (root, owner, control) = fixture_at("en", &url).await;
        let data_dir = owner.loaded.data_dir.clone();
        let (rpc, mut calls) = tokio::sync::mpsc::channel::<Invocation>(16);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let (dispatch, requests) = tokio::sync::mpsc::channel(16);
        let serving = tokio::spawn(control.clone().serve(requests));
        let holds = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Hold>::new()));
        let armed = holds.clone();
        let relay = tokio::spawn(async move {
            while let Some(invocation) = calls.recv().await {
                let hold = {
                    let mut armed = armed.lock().unwrap();
                    armed
                        .iter()
                        .position(|(matches, ..)| matches(&invocation.request.command))
                        .map(|index| armed.remove(index))
                };
                let Some((_, arrived, release)) = hold else {
                    if dispatch.send(invocation).await.is_err() {
                        break;
                    }
                    continue;
                };
                let cursor = match &invocation.request.command {
                    Command::EventsWait(args) => args.change_cursor.clone(),
                    _ => None,
                };
                let dispatch = dispatch.clone();
                tokio::spawn(async move {
                    let _ = arrived.send(cursor);
                    if release.await.is_ok() {
                        let _ = dispatch.send(invocation).await;
                    }
                });
            }
        });
        let created = crate::ipc::call(
            &data_dir,
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                cwd: None,
                parent_thread_id: None,
                connection: None,
                model: None,
                effort: None,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        let thread = created.result.expect("created Thread")["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let attachment = if attachment {
            let file = root.path().join("selected.txt");
            std::fs::write(&file, "attachment fixture").unwrap();
            let added = crate::ipc::call(
                &data_dir,
                Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some(thread.clone()),
                    paths: vec![file.to_string_lossy().into_owned()],
                    kind: AttachmentKind::File,
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(added.ok, "{added:?}");
            Some(
                added.result.unwrap()[0]["attachment_id"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            )
        } else {
            None
        };
        let ui = shellboy_tui::ui::UiState::<crate::tui_terminal::Native>::new(
            &control.store.config,
            root.path().into(),
        );
        let (send, actions) = action_channel::channel(32);
        let (updates, incoming) = std::sync::mpsc::sync_channel(128);
        // Finish setup before the bridge's non-waiting named-pipe probe.
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        Self {
            root,
            data_dir,
            thread,
            attachment,
            control,
            holds,
            model_requests,
            model_server,
            relay,
            serving,
            bridge,
            send,
            incoming: Some(incoming),
            ui,
        }
    }

    /// Holds the next matching invocation: (arrived with its cursor, release).
    fn hold(
        &self,
        matches: fn(&crate::protocol::Command) -> bool,
    ) -> (
        tokio::sync::oneshot::Receiver<Option<String>>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (arrived, held) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        self.holds
            .lock()
            .unwrap()
            .push((matches, arrived, released));
        (held, release)
    }

    fn select(&mut self) -> (u64, shellboy_tui::ui_update::SelectedReplyScope) {
        let mut selected = None;
        for action in self.ui.select_thread(self.thread.clone()) {
            if let UiAction::SelectThread {
                generation,
                reply_scope,
                ..
            } = &action
            {
                selected = Some((*generation, reply_scope.clone()));
            }
            self.send.try_send(action).unwrap();
        }
        selected.unwrap()
    }

    async fn finish(self) {
        let Self {
            root: _root,
            holds,
            model_server,
            relay,
            serving,
            bridge,
            send,
            incoming,
            ..
        } = self;
        holds.lock().unwrap().clear();
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming.unwrap()).await;
        relay.await.unwrap();
        serving.await.unwrap();
        model_server.abort();
        assert!(model_server.await.unwrap_err().is_cancelled());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_stale_baseline_is_requested_again() {
    rejected_baseline(false).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_baseline_behind_a_painted_preview_is_requested_again() {
    rejected_baseline(true).await;
}

/// #694: a selected History baseline the UI rejects stays due until one is
/// accepted, so a reply sent over IPC still reaches the selected view.
async fn rejected_baseline(preview_first: bool) {
    use crate::protocol::{AttachmentRemoveArgs, Command, Deliver, MessageSendArgs};
    use crate::test_streaming_provider::sse;
    use serde_json::json;
    use shellboy_protocol::event_reply::EventsWaitResult;
    let mut attached = HeldAttached::start(!preview_first).await;
    let thread = attached.thread.clone();
    let data_dir = attached.data_dir.clone();
    let text = "reply after a rejected baseline";
    let held = if preview_first {
        attached.hold(|command| {
            matches!(command, Command::EventsWait(args) if args.history_display && args.timeout_ms > 0)
        })
    } else {
        attached.hold(|command| matches!(command, Command::HistoryWindow(_)))
    };
    let (generation, scope) = attached.select();
    let painted = || scope.upgrade().unwrap().lock().unwrap().painted();
    let deadline = crate::test_watchdog::deadline::Deadline::new("rejected selected baseline");
    crate::test_watchdog::watchdog("rejected selected baseline", async {
        let current_view = |update: &AttachedUpdate| {
            matches!(update, UiUpdate::CurrentView { thread_id, generation: g, .. }
                if thread_id == &thread && *g == generation)
        };
        let (held, release) = held;
        let provider = if preview_first {
            // The selection's baseline is accepted and its scoped wait is held.
            let (mut history, mut baseline) = (false, false);
            while !history || !baseline {
                let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
                history |= matches!(&update, UiUpdate::History { thread_id, generation: g, .. }
                    if thread_id == &thread && *g == generation);
                baseline |= current_view(&update);
                attached.ui.apply(update);
            }
            let cursor = held.await.unwrap();
            let admitted = crate::ipc::call(&data_dir, Command::MessageSend(MessageSendArgs {
                max_model_requests: None, resume_recovery: false, human: false, sender_label: None,
                deliver: Deliver::Next, thread_id: Some(thread.clone()), text: "Show a reply".into(),
            }), None, None).await.unwrap();
            assert!(admitted.ok, "{:?}", admitted.error);
            let provider = attached.model_requests.recv().await.unwrap();
            provider.delta(text);
            // The held wait's page will carry the saved input and this live text.
            let mut after = cursor;
            loop {
                let args = serde_json::from_value(json!({
                    "change_cursor": after, "thread_ids": [thread], "include_text": true,
                    "timeout_ms": 30_000,
                })).unwrap();
                let response = crate::ipc::call(&data_dir, Command::EventsWait(args), None, None).await.unwrap();
                assert!(response.ok, "{response:?}");
                let page: EventsWaitResult = serde_json::from_value(response.result.unwrap()).unwrap();
                if page.live_text.unwrap_or_default().iter().any(|live| {
                    live.deltas.iter().any(|delta| !delta.reasoning && delta.text == text)
                }) {
                    break;
                }
                after = Some(page.change_cursor);
            }
            release.send(()).unwrap();
            // A dropped append recovers the page with a preview and a baseline; both
            // take their ticket before the preview paints, which then precedes the baseline.
            let (mut preview, mut baseline) = (None, None);
            while preview.is_none() || baseline.is_none() {
                let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
                if matches!(&update, UiUpdate::SavedHistoryAppend { thread_id, .. } if thread_id == &thread) {
                    continue;
                }
                if matches!(&update, UiUpdate::SelectedPreview { thread_id, generation: g, .. }
                    if thread_id == &thread && *g == generation)
                {
                    preview = Some(update);
                } else if current_view(&update) {
                    baseline = Some(update);
                } else {
                    attached.ui.apply(update);
                }
            }
            attached.ui.apply(preview.unwrap());
            assert!(painted(), "the preview paints the live reply");
            attached.ui.apply(baseline.unwrap());
            provider
        } else {
            held.await.unwrap();
            // The baseline is read before the selection's History; hold its application.
            let baseline = loop {
                let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
                if current_view(&update) {
                    break update;
                }
                attached.ui.apply(update);
            };
            // A newer selection revision makes the held baseline stale.
            let removed = crate::ipc::call(&data_dir, Command::AttachmentRemove(AttachmentRemoveArgs {
                thread_id: Some(thread.clone()), attachment_id: attached.attachment.clone().unwrap(),
            }), None, None).await.unwrap();
            assert!(removed.ok, "{removed:?}");
            release.send(()).unwrap();
            loop {
                let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
                let history = matches!(&update, UiUpdate::History { thread_id, generation: g, .. }
                    if thread_id == &thread && *g == generation);
                attached.ui.apply(update);
                if history {
                    break;
                }
            }
            attached.ui.apply(baseline);
            let admitted = crate::ipc::call(&data_dir, Command::MessageSend(MessageSendArgs {
                max_model_requests: None, resume_recovery: false, human: false, sender_label: None,
                deliver: Deliver::Next, thread_id: Some(thread.clone()), text: "Show a reply".into(),
            }), None, None).await.unwrap();
            assert!(admitted.ok, "{:?}", admitted.error);
            attached.model_requests.recv().await.unwrap()
        };
        provider.raw(sse(&json!({"type":"response.completed","response":{
            "id":"native-reply", "status":"completed", "output":[{"type":"message", "role":"assistant", "id":"fixture-message",
                "status":"completed", "content":[{"type":"output_text","text":text}]}]
        }})));
        drop(provider);
        loop {
            let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
            attached.ui.apply(update);
            if !painted() && attached.ui.view().nodes().iter().any(|node| node.text == text) {
                break;
            }
        }
    })
    .await
    .unwrap();
    attached.finish().await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attached_saved_header_refreshes_while_the_baseline_is_held() {
    use crate::protocol::{Command, ThreadSetArgs};
    let mut attached = HeldAttached::start(false).await;
    let thread = attached.thread.clone();
    let (baseline_held, release_baseline) = attached.hold(
        |command| matches!(command, Command::ConversationObserve(args) if args.display.is_some()),
    );
    let (header_arrived, header_held) = tokio::sync::oneshot::channel();
    let (release_header, header_release) = tokio::sync::oneshot::channel();
    assert!(
        attached
            .control
            .header_barrier
            .lock()
            .unwrap()
            .replace((thread.clone(), header_arrived, header_release))
            .is_none()
    );
    let (generation, _) = attached.select();
    let deadline = crate::test_watchdog::deadline::Deadline::new("saved header refresh");
    crate::test_watchdog::watchdog("saved header refresh", async {
        baseline_held.await.unwrap();
        header_held.await.unwrap();
        let title = "saved while the baseline is held";
        let changed = crate::ipc::call(
            &attached.data_dir,
            Command::ThreadSet(Box::new(ThreadSetArgs {
                thread_id: Some(thread.clone()),
                title: Some(title.into()),
                ..Default::default()
            })),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(changed.ok, "{changed:?}");
        release_header.send(()).unwrap();
        loop {
            let update = next_on_blocking_worker(&mut attached.incoming, &deadline).await;
            let refreshed = matches!(&update, UiUpdate::SelectedHeader { generation: g, details, .. }
                if *g == generation && details.thread_id == thread && details.title == title);
            attached.ui.apply(update);
            if refreshed {
                break;
            }
        }
        release_baseline.send(()).unwrap();
    })
    .await
    .unwrap();
    attached.finish().await;
}

async fn assert_scoped_metadata_preserves_selected_paint(
    data_dir: &std::path::Path,
    owner: &crate::control::Control,
    thread: &str,
    generation: u64,
    revision: u64,
    ui: &mut shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
    terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
) {
    use crate::protocol::{Command, ThreadSetArgs};
    use shellboy_tui::ui::draw;
    type NativeUpdate =
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>;

    #[derive(Default)]
    struct PaintEffects(std::sync::Mutex<Vec<NativeUpdate>>);
    impl
        shellboy_tui::pending_updates::UpdateTarget<
            crate::protocol::ApiError,
            crate::shared::content_filter::ContentFilterFacts,
        > for PaintEffects
    {
        #[allow(clippy::result_large_err)] // Keep the update on bounded-channel failure.
        fn try_send(
            &self,
            update: NativeUpdate,
        ) -> Result<(), std::sync::mpsc::TrySendError<NativeUpdate>> {
            // A metadata-only page must not ask to replace or append saved paint.
            // Fail at that effect rather than waiting for an append acknowledgement.
            assert!(!matches!(update, UiUpdate::SavedHistoryAppend { .. }));
            self.0.lock().unwrap().push(update);
            Ok(())
        }
    }

    let scoped_poll = |cursor| {
        crate::ipc::call(
            data_dir,
            Command::EventsWait(crate::protocol::EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: cursor,
                thread_ids: vec![thread.to_owned()],
                timeout_ms: 0,
                include_text: true,
                include_reasoning_activity: false,
                include_output: false,
                history_display: true,
                named_request_recipient: None,
                named_request_fence: None,
                history_thread_ids: vec![thread.to_owned()],
                outputs_thread_ids: Vec::new(),
            }),
            None,
            None,
        )
    };
    let baseline = scoped_poll(None).await.unwrap();
    assert!(baseline.ok, "{baseline:?}");
    let selected_cursor = baseline.result.unwrap()["change_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = owner.fixture_live_text("independent");
    assert!(other.record(0, "unrelated live answer", false));
    let published = crate::ipc::call(
        data_dir,
        Command::EventsWait(crate::protocol::EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(selected_cursor.clone()),
            thread_ids: vec!["independent".into()],
            timeout_ms: 0,
            include_text: true,
            include_reasoning_activity: false,
            include_output: false,
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
            history_thread_ids: vec![],
            outputs_thread_ids: Vec::new(),
        }),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(published.ok, "{:?}", published.error);
    let page: shellboy_protocol::event_reply::EventsWaitResult =
        serde_json::from_value(published.result.unwrap()).unwrap();
    assert!(page.live_text.unwrap().iter().any(|live| {
        live.thread_id == "independent"
            && live
                .deltas
                .iter()
                .any(|delta| delta.text == "unrelated live answer")
    }));
    let title = "Independent metadata";
    let changed = crate::ipc::call(
        data_dir,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(thread.to_owned()),
            title: Some(title.into()),
            ..Default::default()
        })),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(changed.ok, "{:?}", changed.error);
    let scoped = scoped_poll(Some(selected_cursor.clone())).await.unwrap();
    assert!(scoped.ok, "{scoped:?}");
    let scoped: shellboy_protocol::event_reply::EventsWaitResult =
        serde_json::from_value(scoped.result.unwrap()).unwrap();
    assert_eq!(
        scoped.status,
        shellboy_protocol::event_reply::EventsWaitStatus::Changed
    );
    assert_ne!(scoped.change_cursor, selected_cursor);
    assert!(
        !scoped.changes.is_empty()
            && scoped
                .changes
                .iter()
                .all(|change| change.thread_id == thread
                    && change.history_revision.is_none()
                    && change.history.is_none()
                    && !change.history_coverage_lost)
    );
    assert!(scoped.live_text.as_ref().is_some_and(Vec::is_empty));
    assert!(scoped.attempt_ends.as_ref().is_some_and(Vec::is_empty));

    let paint = |ui: &shellboy_tui::ui::UiState<crate::tui_terminal::Native>| {
        ui.view()
            .nodes()
            .iter()
            .map(|node| (node.node_id.clone(), node.text.clone()))
            .collect::<Vec<_>>()
    };
    let before = paint(ui);
    let effects = PaintEffects::default();
    let step = shellboy_tui::frontend::apply_selected_event_page::<crate::tui_terminal::Native>(
        &effects,
        thread,
        generation,
        shellboy_protocol::startup::UiLanguage::En,
        100,
        scoped,
        revision,
        tokio_util::sync::CancellationToken::new(),
        shellboy_tui::selected_history::Owner::new(data_dir, &owner.store.instance_id),
        &[],
    )
    .await;
    let mut reads = Vec::new();
    step.request_reads(|request| reads.push(request));
    assert!(
        reads.is_empty(),
        "metadata page requested selected reads: {reads:?}"
    );
    for update in effects.0.into_inner().unwrap() {
        ui.apply(update);
    }
    let after = paint(ui);
    assert_eq!(after, before, "metadata page changed selected paint");
    let frame = terminal.draw(|frame| draw(frame, ui)).unwrap();
    let visible = frame
        .buffer
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(!visible.contains("unrelated live answer"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offwindow_sources_are_bounded_and_unavailable_is_not_an_empty_link_list() {
    use crate::{app::DataOwner, control::Control};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, requests) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(requests));
    owner.db.call(|db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/a','p','m','now')", [])?;
        let call=json!({"text":"[call source](https://example.test/call)"}).to_string();
        let result=json!({"item":{"type":"function_call_output","call_id":"call","output":json!({"status":"exited","exit_code":0,"output":"https://example.test/result"}).to_string()}}).to_string();
        for (id,kind,payload) in [("call","assistant_response",call),("result","tool_result",result),("large","assistant_response",json!({"text":"x".repeat(100_000)}).to_string())] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'now',?3,length(CAST(?3 AS BLOB)))",rusqlite::params![id,kind,payload])?;
        }
        db.execute("INSERT INTO node(id,kind,created_at,deleted_reason)VALUES('deleted','tool_result','now','gc')",[])?;
        Ok(())
    }).await.unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut request = 0;
    let mut links = |node_ids| {
        request += 1;
        attached_links(&send, &incoming, request, node_ids)
    };
    let snapshot = links(vec!["call".into(), "result".into()]).await.unwrap();
    assert_eq!(snapshot.sources.len(), 2);
    let urls = snapshot
        .sources
        .iter()
        .flat_map(|source| &source.links)
        .collect::<Vec<_>>();
    assert!(
        urls.iter()
            .any(|link| link.url == "https://example.test/call")
    );
    assert!(
        urls.iter()
            .any(|link| link.url == "https://example.test/result")
    );
    for ids in [vec![], vec!["call".into(); 3], vec!["x".repeat(257)]] {
        assert_eq!(
            links(ids).await.unwrap_err(),
            "Detail source requires one or two bounded node IDs"
        );
    }
    // Positioned display pages have no whole-payload limit: a large source
    // is available; reclaimed and absent sources are not.
    let large = links(vec!["call".into(), "large".into()]).await.unwrap();
    assert!(large.sources[1].unavailable_reason.is_none());
    for id in ["deleted", "absent"] {
        let snapshot = links(vec!["call".into(), id.into()]).await.unwrap();
        assert_eq!(snapshot.sources[0].node_id, "call");
        assert!(snapshot.sources[0].unavailable_reason.is_none());
        let unavailable = &snapshot.sources[1];
        assert_eq!(unavailable.node_id, id);
        assert!(unavailable.unavailable_reason.is_some());
        assert!(unavailable.fields.is_empty() && unavailable.links.is_empty());
    }
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

async fn attached_links(
    send: &action_channel::ActionSender<crate::client_operation::ClientOperation>,
    incoming: &std::sync::mpsc::Receiver<
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>,
    >,
    request: u64,
    node_ids: Vec<String>,
) -> Result<shellboy_tui::ui_update::DetailSourceSnapshot, String> {
    send.try_send(UiAction::LoadDetailLinks {
        thread_id: "t".into(),
        generation: 1,
        request_id: request,
        node_ids,
    })
    .unwrap();
    crate::test_watchdog::watchdog("attached detail links", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
                if let UiUpdate::DetailLinks {
                    thread_id,
                    generation: 1,
                    request_id,
                    result,
                } = update
                    && thread_id == "t"
                    && request_id == request
                {
                    return result;
                }
            }
        }
    })
    .await
    .unwrap()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn native_gap_retires_the_old_browser_page_and_reloads_one_bounded_page() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{Command, DEFAULT_LIST_LIMIT},
        tui_attached_fixture::unbound_fixture,
    };
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_tui::ui::UiState;
    use tokio::sync::{mpsc, oneshot};
    let (root, owner, control) = unbound_fixture("en").await;
    let (rpc, mut calls) = mpsc::channel::<Invocation>(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = mpsc::channel(16);
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    let (ready, baseline) = oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut ready = Some(ready);
        while let Some(invocation) = calls.recv().await {
            if matches!(&invocation.request.command, Command::EventsWait(args)
                if args.change_cursor.is_some() && args.thread_ids.is_empty())
                && let Some(ready) = ready.take()
            {
                ready.send(()).unwrap();
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let data = owner.db.clone();
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let (send, receive) = action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut incoming = Some(incoming);
    crate::test_watchdog::watchdog("native saved event gap through TUI", async {
        baseline.await.unwrap();
        ui.insert("/threads", false);
        for action in ui.event(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))) {
            send.try_send(action).unwrap();
        }
        assert!(ui.threads_visible());
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = next_on_blocking_worker(&mut incoming, &deadline).await;
            for update in std::iter::once(first).chain(incoming.as_ref().unwrap().try_iter()) {
                ui.apply(update);
            }
            for action in ui.take_deferred_actions() {
                send.try_send(action).unwrap();
            }
            if !ui.threads().is_empty() {
                break;
            }
        }
        let generation = ui.list_generation();

        data.call(|db| {
            for i in 0..=DEFAULT_LIST_LIMIT {
                db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES (?1,'gap fixture','/','','p','m','2026-01-01T00:00:00Z')", [format!("reload-{i:03}")])?;
            }
            Ok(())
        }).await.unwrap();
        // Expire the saved cursor explicitly after the write burst.
        control.expire_saved_event_cursor_for_test();
        let mut requested = 0;
        let mut resyncs = 0;
        let mut pages = 0;
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = next_on_blocking_worker(&mut incoming, &deadline).await;
            for update in std::iter::once(first).chain(incoming.as_ref().unwrap().try_iter()) {
                match &update {
                    UiUpdate::BrowserResync { generation: retired, .. } => {
                        assert_eq!(*retired, generation);
                        resyncs += 1;
                    }
                    UiUpdate::Threads { generation: next, requested_cursor, threads, next_cursor, .. } => {
                        assert_ne!(*next, generation);
                        assert!(requested_cursor.is_none());
                        assert_eq!(threads.len(), DEFAULT_LIST_LIMIT as usize);
                        assert!(next_cursor.is_some());
                        pages += 1;
                    }
                    _ => {}
                }
                ui.apply(update);
            }
            for action in ui.take_deferred_actions() {
                if let UiAction::LoadThreads { generation: next, cursor, .. } = &action {
                    assert_ne!(*next, generation);
                    assert!(cursor.is_none());
                    requested += 1;
                }
                send.try_send(action).unwrap();
            }
            if pages > 0 { break; }
        }
        assert_eq!((resyncs, requested, pages), (1, 1, 1));
        assert!(ui.threads().iter().any(|row| row.title == "gap fixture"));
        assert!(ui.threads_next_cursor().is_some());
    }).await.unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming.unwrap()).await;
    relay.await.unwrap();
    dispatcher.await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_browser_separates_list_preview_from_scoped_watch_details() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::Command,
        tui_attached_fixture::unbound_fixture,
    };
    use shellboy_tui::watch::BrowserMode;
    use tokio::sync::{mpsc, oneshot};
    let (root, owner, control) = unbound_fixture("en").await;
    let (rpc, mut calls) = mpsc::channel::<Invocation>(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = mpsc::channel(16);
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    let (ready, baseline) = oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut ready = Some(ready);
        while let Some(invocation) = calls.recv().await {
            if matches!(&invocation.request.command, Command::EventsWait(args)
                if args.change_cursor.is_some() && args.thread_ids.is_empty())
                && let Some(ready) = ready.take()
            {
                let _ = ready.send(());
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    owner
        .db
        .call(|db| {
            let db = db.transaction()?;
            db.execute(
                "UPDATE thread SET parent_thread_id='independent',title='' WHERE id='thread'",
                [],
            )?;
            crate::history::append_node(
                &db,
                "thread",
                "readable-question",
                None,
                "user",
                &serde_json::json!({"role":"user","content":"First readable question"}),
                "2026-11-24T00:00:00Z",
            )?;
            db.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    // Start the owner before the first scoped observation.
    control.start().await.unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let observe = |generation, mode, selected: &str, visible| {
        let watch = mode == BrowserMode::Watch;
        send.try_send(UiAction::ObserveBrowser {
            generation,
            filter: String::new(),
            selected: Some(selected.into()),
            visible,
            mode,
            descendant_root: watch.then(|| "independent".into()),
            detail_ids: if watch {
                vec!["thread".into(), "independent".into(), "missing".into()]
            } else {
                vec![]
            },
            detail_parent_ids: if watch {
                vec!["independent".into()]
            } else {
                vec![]
            },
        })
        .unwrap();
    };
    let mut phase = (0, false, false);
    crate::test_watchdog::watchdog("native list preview and scoped Watch", async {
        baseline.await.unwrap();
        for (generation, id) in [(1, "thread"), (2, "missing")] {
            phase = (generation, false, false);
            observe(generation, BrowserMode::List, id, true);
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            'list: loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match update {
                        UiUpdate::BrowserPatch { patch } if patch.generation == generation => {
                            assert!(patch.watch_summaries.is_empty());
                            let (thread, excerpt) = patch.excerpt.unwrap();
                            assert_eq!(thread, id);
                            if id == "thread" {
                                assert_eq!(patch.rows[0].title, "First readable question");
                                assert!(excerpt.unwrap().contains("First readable question"));
                            } else {
                                assert!(patch.rows.is_empty());
                                assert_eq!(patch.missing_ids, [id]);
                                assert!(excerpt.is_err());
                            }
                            break 'list;
                        }
                        UiUpdate::BrowserPatchFailed {
                            generation: reply,
                            error,
                        } if reply == generation => panic!("{error}"),
                        _ => {}
                    }
                }
            }
        }
        for generation in [3, 4] {
            if generation == 4 {
                observe(3, BrowserMode::Watch, "thread", false);
            }
            phase = (generation, false, false);
            observe(generation, BrowserMode::Watch, "thread", true);
            let (mut saw_patch, mut saw_details) = (false, false);
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            while !saw_patch || !saw_details {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match update {
                        UiUpdate::BrowserPatch { patch } if patch.generation == generation => {
                            assert!(patch.excerpt.is_none());
                            assert_eq!(patch.rows.len(), 1);
                            assert_eq!(patch.rows[0].thread_id, "thread");
                            saw_patch = true;
                            phase.1 = true;
                        }
                        UiUpdate::WatchDetails {
                            generation: reply,
                            details,
                            missing_ids,
                            ..
                        } if reply == generation => {
                            assert_eq!(details.len(), 1);
                            let facts = details[0].facts();
                            assert_eq!(facts.thread_id, "thread");
                            assert_eq!(facts.parent_title.as_deref(), Some("independent"));
                            assert_eq!(missing_ids, ["independent", "missing"]);
                            saw_details = true;
                            phase.2 = true;
                        }
                        UiUpdate::BrowserPatchFailed {
                            generation: reply,
                            error,
                        } if reply == generation => panic!("{error}"),
                        _ => {}
                    }
                }
            }
        }
    })
    .await
    .unwrap_or_else(|error| panic!("Browser observation phase {phase:?}: {error}"));
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
    relay.await.unwrap();
    dispatcher.await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_page_pairs_pending_with_one_observation_and_continues_before_it() {
    let (root, owner, control, server) = fixture().await;
    use serde_json::json;
    owner.db.call(|db| {
        let tx = db.transaction()?;
        for ordinal in 0..51 {
            crate::history::append_node(
                &tx, "thread", &format!("source-{ordinal}"), None, "user",
                &json!({"role":"user","content":[{"type":"input_text","text":format!("body-{ordinal}")}]}), "now",
            )?;
        }
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json)VALUES('pending','user','2026-11-24T00:00:01Z',?1)", [json!({"role":"user","content":[{"type":"input_text","text":"waiting"}]}).to_string()])?;
        tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,updated_at,path_admission)VALUES('receipt','operation','{\"kind\":\"external_cli\",\"label\":\"human\"}','thread','pending','target-run','target-run','held','2026-11-24T00:00:01Z','2026-11-24T00:00:01Z','unadmitted')", [])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let history = |before_cursor, generation| {
        send.try_send(UiAction::LoadHistory {
            thread_id: "thread".into(),
            generation,
            before_cursor,
        })
        .unwrap();
        let incoming = &incoming;
        async move {
            crate::test_watchdog::watchdog("paired History and pending facts", async {
                let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
                loop {
                    let first = tokio::task::block_in_place(|| deadline.receive(incoming)).unwrap();
                    for update in std::iter::once(first).chain(incoming.try_iter()) {
                        if let UiUpdate::LoadFailed {
                            thread_id,
                            generation: g,
                            message,
                            ..
                        } = &update
                            && thread_id == "thread"
                            && *g == generation
                        {
                            panic!("History read failed: {message}");
                        }
                        if let UiUpdate::History {
                            thread_id,
                            generation: g,
                            nodes,
                            pending,
                            read_revision,
                            before_cursor,
                            first_ordinal,
                            total_nodes,
                            append,
                            ..
                        } = update
                            && thread_id == "thread"
                            && g == generation
                        {
                            return (
                                nodes,
                                pending,
                                read_revision,
                                before_cursor,
                                first_ordinal,
                                total_nodes,
                                append,
                            );
                        }
                    }
                }
            })
            .await
            .unwrap()
        }
    };
    let (nodes, pending, revision, cursor, first, total, append) = history(None, 1).await;
    assert_eq!((first, total, append), (1, 51, false));
    assert_eq!(nodes.len(), 50);
    assert_eq!(nodes.first().unwrap().node_id, "source-1");
    assert_eq!(nodes.last().unwrap().node_id, "source-50");
    assert_eq!(pending.total, 1);
    assert_eq!(pending.items[0].message_id, "pending");
    assert!(revision > 0);
    assert!(
        nodes
            .iter()
            .all(|node| node.presentation.read_revision == revision)
    );
    let (older, _, later, cursor, first, _, append) = history(cursor, 1).await;
    assert_eq!((first, append, cursor), (0, true, None));
    assert_eq!(
        older
            .iter()
            .map(|node| node.node_id.as_str())
            .collect::<Vec<_>>(),
        ["source-0"]
    );
    assert!(later > revision, "the owner orders each observation");
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

fn hydration_rows() -> Vec<(&'static str, &'static str, serde_json::Value)> {
    vec![
        (
            "text",
            "user",
            serde_json::json!({"role":"user","content":[{"type":"input_text","text":"synthetic source"}]}),
        ),
        (
            "tool",
            "tool_result",
            serde_json::json!({"item":{"type":"function_call_output","call_id":"synthetic-call","output":serde_json::json!({"status":"cancelled","executed":false,"reason":"human_turn_interrupted","message":"Not executed"}).to_string()}}),
        ),
        (
            "tool_finished",
            "tool_result",
            serde_json::json!({"item":{"type":"function_call_output","call_id":"finished-call","output":serde_json::json!({"status":"exited","exit_code":0,"output":"synthetic tool output"}).to_string()}}),
        ),
        ("empty", "event", serde_json::json!({"text":""})),
    ]
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn node_hydration_and_enriched_pages_share_the_existing_serialized_read_sequence() {
    let (root, owner, control, server) = fixture().await;
    owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            for (id, kind, payload) in hydration_rows() {
                crate::history::append_node(
                    &tx,
                    "thread",
                    id,
                    None,
                    kind,
                    &payload,
                    "2026-11-24T00:00:00Z",
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    crate::test_watchdog::watchdog("attached History and hydration sequence", async {
        let mut sequence = 0;
        for (generation, node_id) in [
            (1, None),
            (2, Some("tool_finished")),
            (3, Some("empty")),
            (4, None),
        ] {
            let thread_id = "thread".into();
            send.try_send(match node_id {
                Some(node_id) => UiAction::LoadNodeWindow {
                    thread_id,
                    generation,
                    node_id: node_id.into(),
                    char_offset: 0,
                    view_revision: 0,
                },
                None => UiAction::LoadHistory {
                    thread_id,
                    generation,
                    before_cursor: None,
                },
            })
            .unwrap();
            let deadline =
                crate::test_watchdog::deadline::Deadline::new("attached History observation");
            let next = 'observation: loop {
                let update = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                {
                    match update {
                        UiUpdate::History {
                            generation: actual,
                            nodes,
                            read_revision,
                            ..
                        } if actual == generation => {
                            assert!(node_id.is_none());
                            assert_eq!(nodes.len(), 4);
                            for node in nodes {
                                assert_eq!(node.presentation.read_revision, read_revision);
                                assert!(!node.presentation.body_evicted);
                            }
                            break 'observation read_revision;
                        }
                        UiUpdate::NodeWindow {
                            generation: actual,
                            node,
                            ..
                        } if actual == generation => {
                            assert_eq!(Some(node.node_id.as_str()), node_id);
                            assert!(!node.presentation.body_evicted);
                            if node_id == Some("empty") {
                                assert_eq!(node.total_chars, 0);
                            }
                            break 'observation node.presentation.read_revision;
                        }
                        UiUpdate::LoadFailed {
                            generation: actual,
                            message,
                            ..
                        } if actual == generation => panic!("{message}"),
                        _ => {}
                    }
                }
            };
            assert!(next > sequence);
            sequence = next;
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detail_current_execution_and_availability_follow_saved_source_identity() {
    use crate::{app::DataOwner, control::Control};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "[ui]\nlanguage=\"en\"\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, requests) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(requests));
    // This is a live observation, not startup recovery of the synthetic shell.
    control.start().await.unwrap();
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','2026-11-24T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','2026-11-24T00:00:00Z'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','2026-11-24T00:00:00Z');")?;
        for group in ["g","other"] {
            let attempt=format!("attempt-{group}");
            let node=format!("call-{group}");
            db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),?1,'u',0,0,'p','m',0,'completed','{}','2026-11-24T00:00:00Z')",[&attempt])?;
            db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES(?1,?2,'u','completed','2026-11-24T00:00:00Z')",rusqlite::params![group,attempt])?;
            db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES(?1,'u','assistant_response','2026-11-24T00:00:00Z',?2)",rusqlite::params![node,json!({"group_id":group,"text":"[source](https://example.test/source)","output":[{"type":"function_call","call_id":"same","name":"shell","arguments":"{}"}]}).to_string()])?;
            db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES(?1,'same',0,'shell','{}','completed')",[group])?;
        }
        db.execute_batch("INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES('t',0,'call-g'),('t',1,'call-other');")?;
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('other',?1,1,'shell','{}','completed')",["x".repeat(200_000)])?;
        db.execute_batch("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('exec','r','u','exec','running','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:00Z'); UPDATE tool_call SET operation_id='exec' WHERE group_id='g'; INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('exec',0,'stdout',0,X'616263','2026-11-24T00:00:00Z');")?;
        Ok(())
    }).await.unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    let db = owner.db.clone();
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut request = 0;
    let mut links = |node_ids| {
        request += 1;
        attached_links(&send, &incoming, request, node_ids)
    };
    let first = links(vec!["call-g".into(), "call-other".into()])
        .await
        .unwrap();
    let get = |source: &shellboy_tui::ui_update::DetailSourceFacts, key: &str| {
        source
            .fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
    };
    assert_eq!(
        first.sources[0].kind,
        shellboy_tui::presentation::PresentationKind::Assistant
    );
    let bounded_id = first.sources[1]
        .fields
        .iter()
        .find(|field| field.key == "/current_tools/1/call_id")
        .unwrap();
    assert!(bounded_id.value_omitted && bounded_id.value.is_empty());
    assert!(bounded_id.display.as_deref().unwrap().contains("limit"));
    assert_eq!(
        get(&first.sources[0], "/current_tools/0/state").as_deref(),
        Some("running")
    );
    assert_eq!(
        get(&first.sources[0], "/current_tools/0/output_available").as_deref(),
        Some("true")
    );
    assert_eq!(
        get(&first.sources[1], "/current_tools/0/execution_id").as_deref(),
        Some("Not retrieved")
    );
    db.call(|db| {
        db.execute_batch("UPDATE shell_execution SET state='exited',exit_code=7,output_complete=1,retention_generation=1 WHERE id='exec'; DELETE FROM output_chunk WHERE execution_id='exec'; UPDATE node SET deleted_reason='gc',payload_json=NULL WHERE id='call-other';")?; Ok(())
    }).await.unwrap();
    let second = links(vec!["call-g".into(), "call-other".into()])
        .await
        .unwrap();
    assert!(second.read_revision > first.read_revision);
    assert_eq!(
        get(&second.sources[0], "/current_tools/0/state").as_deref(),
        Some("exited")
    );
    assert_eq!(
        get(&second.sources[0], "/current_tools/0/exit_code").as_deref(),
        Some("7")
    );
    assert_eq!(
        get(&second.sources[0], "/current_tools/0/output_available").as_deref(),
        Some("false")
    );
    assert_eq!(
        get(&second.sources[0], "/current_tools/0/retention_generation").as_deref(),
        Some("1")
    );
    assert!(second.sources[1].unavailable_reason.is_some());
    assert!(second.sources[1].links.is_empty());
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

async fn received_reply<T>(
    rx: &std::sync::mpsc::Receiver<
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>,
    >,
    mut select: impl FnMut(
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>,
    ) -> Result<Option<T>, String>,
) -> T {
    crate::test_watchdog::watchdog("attached Received update", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(rx)).unwrap();
            for update in std::iter::once(first).chain(rx.try_iter()) {
                if let Some(value) = select(update).unwrap() {
                    return value;
                }
            }
        }
    })
    .await
    .unwrap()
}

async fn received_notice(
    send: &shellboy_tui::action_channel::ActionSender<crate::client_operation::ClientOperation>,
    rx: &std::sync::mpsc::Receiver<
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>,
    >,
    generation: u64,
) -> Vec<(String, shellboy_tui::history_node::UiNode)> {
    send.try_send(UiAction::LoadHistory {
        thread_id: "t".into(),
        generation,
        before_cursor: None,
    })
    .unwrap();
    received_reply(rx, |update| match update {
        UiUpdate::IncompleteResponses {
            thread_id,
            generation: actual,
            nodes,
            ..
        } if thread_id == "t" && actual == generation => Ok(Some(nodes)),
        UiUpdate::LoadFailed {
            generation: actual,
            message,
            ..
        } if actual == generation => Err(message),
        _ => Ok(None),
    })
    .await
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attention_follows_the_source_turn_and_survives_reopen_without_rewriting_audit() {
    use crate::control::Control;

    use serde_json::json;
    use shellboy_tui::presentation::PresentationKind;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let data = root.path().join("data");
    let owner =
        crate::app::DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
            .await
            .unwrap();
    let payload = json!({"attempt_id":"a","partial_text":"paid answer","partial_reasoning":"paid reasoning","error":{"kind":"transport","message":"fixture"}}).to_string();
    let saved = payload.clone();
    owner.db.call(move |db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','fixture','fixture','fixture','fixture','2026-11-24T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','2026-11-24T00:00:00Z'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','recovery_wait','2026-11-24T00:00:00Z'); INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('anchor','u','user_message','2026-11-24T00:00:00Z','{}',2); INSERT INTO thread_path(thread_id,node_id,ordinal)VALUES('t','anchor',0); UPDATE thread SET cursor_node_id='anchor' WHERE id='t';")?;
        db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('audit','u','incomplete_response','2026-11-24T00:00:00Z',?1,length(?1))", [&saved])?;
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'fixture','fixture',0,'incomplete','{}',?1,'2026-11-24T00:00:00Z')", [&saved])?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, receive) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(receive));
    control.start().await.unwrap();
    let (send, actions) = action_channel::channel(8);
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        actions,
        tx,
        root.path().into(),
        owner,
        server,
    ));
    for (step, (state, attention)) in [
        ("recovery_wait", true),
        ("running", false),
        ("recovery_wait", true),
        ("stopped", false),
        ("completed", false),
    ]
    .into_iter()
    .enumerate()
    {
        let generation = step as u64 + 1;
        let state = state.to_owned();
        control
            .store
            .database
            .call(move |db| {
                db.execute("UPDATE turn SET state=?1 WHERE id='u'", [state])?;
                Ok(())
            })
            .await
            .unwrap();
        let nodes = received_notice(&send, &rx, generation).await;
        assert_eq!(nodes.len(), 1);
        let preview = &nodes[0].1;
        assert_eq!(preview.text, "paid reasoning\npaid answer");
        assert_eq!(preview.node_id, "audit");
        assert_eq!(preview.presentation.requires_attention(), attention);
        assert_eq!(
            preview.presentation.kind,
            if attention {
                PresentationKind::Interrupted
            } else {
                PresentationKind::Event
            }
        );
        assert!(
            preview
                .presentation
                .fields
                .iter()
                .any(|field| field.key == "/source_node_id" && field.value == "audit")
        );
        send.try_send(UiAction::LoadNodeWindow {
            thread_id: "t".into(),
            generation,
            node_id: "audit".into(),
            char_offset: 0,
            view_revision: 0,
        })
        .unwrap();
        let window = received_reply(&rx, |update| match update {
            UiUpdate::NodeWindow {
                generation: actual,
                node,
                ..
            } if actual == generation => Ok(Some(node)),
            UiUpdate::LoadFailed {
                generation: actual,
                message,
                ..
            } if actual == generation => Err(message),
            _ => Ok(None),
        })
        .await;
        assert_eq!(
            window.presentation.requires_attention(),
            attention,
            "F6/body window must use source Turn state too"
        );
    }
    // The observed response is complete; leave no unrelated live Run for
    // shutdown interruption capture to append to this synthetic path.
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE run SET state='completed' WHERE id='r'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &rx).await;
    let owner = crate::app::DataOwner::start(Some(config), Some(data), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, receive) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(receive));
    let (send, actions) = action_channel::channel(8);
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let database = owner.db.clone();
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        actions,
        tx,
        root.path().into(),
        owner,
        server,
    ));
    let nodes = received_notice(&send, &rx, 6).await;
    assert_eq!(nodes.len(), 1);
    assert!(!nodes[0].1.presentation.requires_attention());
    let original = database
        .call(|db| {
            Ok((
                db.query_row(
                    "SELECT payload_json FROM node WHERE id='audit'",
                    [],
                    |row| row.get::<_, String>(0),
                )?,
                db.query_row(
                    "SELECT error_json FROM model_attempt WHERE id='a'",
                    [],
                    |row| row.get::<_, String>(0),
                )?,
                db.query_row(
                    "SELECT count(*) FROM thread_path WHERE thread_id='t'",
                    [],
                    |row| row.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(original, (payload.clone(), payload, 1));
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &rx).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saved_previews_survive_reopen_and_all_old_sources_are_paged_without_replay() {
    use crate::{control::Control, protocol::ErrorCode};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = crate::app::DataOwner::start(
        Some(config.clone()),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.db.call(|db|{
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','fixture','fixture','fixture','fixture','2026-01-01T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','2026-01-01T00:00:00Z');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','failed','2026-01-01T00:00:00Z');")?;
        db.execute_batch("INSERT INTO node(id,turn_id,kind,payload_json,payload_bytes,created_at)VALUES('anchor','u','user_message','{}',2,'2026-01-01T00:00:00Z'); INSERT INTO thread_path(thread_id,node_id,ordinal)VALUES('t','anchor',0);")?;
        for i in 0..35 {
            let kind=if i==34{"model_stream_observation"}else{"incomplete_response"};
            let body=json!({"partial_text":format!("有料本文{i}"),"partial_reasoning":"理由","attempt_id":format!("a{i}"),"raw_response":{"output":[]}}).to_string();
            db.execute("INSERT INTO node(id,turn_id,kind,payload_json,payload_bytes,created_at)VALUES(?1,'u',?2,?3,length(?3),'2026-01-01T00:00:00Z')",rusqlite::params![format!("n{i}"),kind,body])?;
        }
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
    let owner = crate::app::DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, receive) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(receive));
    control.start().await.unwrap();
    let database = owner.db.clone();
    let history = crate::history::History::new(database.clone());
    let (send, actions) = action_channel::channel(8);
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        actions,
        tx,
        root.path().into(),
        owner,
        server,
    ));
    let list_page = |cursor| {
        send.try_send(UiAction::LoadReceived {
            thread_id: "t".into(),
            cursor,
        })
        .unwrap();
        let rx = &rx;
        async move {
            received_reply(rx, |update| match update {
                UiUpdate::ReceivedList { title, fields } => Ok(Some(Ok((title, fields)))),
                UiUpdate::Status { text, .. } => Ok(Some(Err(text))),
                _ => Ok(None),
            })
            .await
        }
    };
    let nodes = received_notice(&send, &rx, 1).await;
    assert_eq!(
        nodes
            .iter()
            .map(|(_, n)| n.node_id.as_str())
            .collect::<Vec<_>>(),
        ["n33", "n34"]
    );
    assert_eq!(nodes[0].1.text, "理由\n有料本文33");
    assert_eq!(nodes[0].1.reasoning_ranges, [(0, 2)]);
    assert!(
        nodes[0]
            .1
            .presentation
            .title
            .contains("Interrupted response")
    );
    assert!(
        nodes[1]
            .1
            .presentation
            .title
            .contains("final response confirmed")
    );
    let (title, first) = list_page(None).await.unwrap();
    assert!(title.contains("32+ records"));
    assert_eq!(
        first
            .iter()
            .filter(|f| f.key.starts_with("/received/source/"))
            .count(),
        32
    );
    let cursor = first
        .iter()
        .find_map(|field| field.key.strip_prefix("/received/cursor/"))
        .unwrap();
    let (_, second) = list_page(Some(cursor.to_owned())).await.unwrap();
    let sources = first
        .iter()
        .chain(&second)
        .filter(|field| field.key.starts_with("/received/source/"))
        .map(|field| field.value.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(sources.len(), 35);
    assert!(sources.contains("n0"));
    assert!(list_page(Some("invalid".into())).await.is_err());
    let raw = history
        .read(crate::protocol::HistoryReadArgs {
            excerpt_chars: None,
            node_ids: None,
            display: None,
            end_message_only: false,
            parts: false,
            node_id: "n0".into(),
            limit_bytes: 65536,
            cursor: None,
            encoding: "UTF-8".into(),
        })
        .await
        .unwrap();
    assert!(raw.text.contains("有料本文0"));
    assert!(raw.text.contains("attempt_id"));
    let count = database
        .call(|db| {
            Ok(db.query_row("SELECT count(*) FROM thread_path", [], |r| {
                r.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(count, 1);
    // A later successful Turn must not move an older paid preview behind
    // the new answer, and an HTTP failure with no body adds no preview.
    database.call(|db| {
        db.execute_batch(r#"INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('later','t','r','completed','2026-01-01T00:01:00Z');
            INSERT INTO node(id,turn_id,kind,payload_json,payload_bytes,created_at)VALUES('answer','later','assistant_response','{}',2,'2026-01-01T00:01:00Z');
            INSERT INTO thread_path(thread_id,node_id,ordinal)VALUES('t','answer',1);
            INSERT INTO node(id,turn_id,kind,payload_json,payload_bytes,created_at)VALUES('empty','u','incomplete_response','{"partial_text":"","partial_reasoning":"","completed_items":{}}',62,'2026-01-01T00:01:01Z');"#)?;
        Ok(())
    }).await.unwrap();
    let nodes = received_notice(&send, &rx, 2).await;
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].0, "anchor");
    assert_eq!(nodes[0].1.node_id, "n34");
    let (title, latest) = list_page(None).await.unwrap();
    assert!(title.contains("32+ records"));
    let empty = latest.iter().find(|field| field.value == "empty").unwrap();
    assert_eq!(empty.displayed(), "No request text");
    send.try_send(UiAction::LoadHistoryWindow {
        thread_id: "t".into(),
        generation: 3,
        view_revision: 1,
        ordinal: 0,
        char_offset: 0,
        from_end: false,
        selection_revision: 99,
    })
    .unwrap();
    received_reply(&rx, |update| match update {
        UiUpdate::HistoryInvalidated {
            generation: 3,
            view_revision: Some(1),
            ..
        } => Ok(Some(())),
        UiUpdate::IncompleteResponses { generation: 3, .. } => {
            Err("stale Received projection".into())
        }
        UiUpdate::LoadFailed {
            generation: 3,
            message,
            ..
        } => Err(message),
        _ => Ok(None),
    })
    .await;
    database
        .call(|db| {
            db.execute(
                "UPDATE app_meta SET value='-1' WHERE key='root_revision'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    send.try_send(UiAction::LoadHistory {
        thread_id: "t".into(),
        generation: 4,
        before_cursor: None,
    })
    .unwrap();
    received_reply(&rx, |update| match update {
        UiUpdate::LoadFailed { generation: 4, .. } => Ok(Some(())),
        UiUpdate::IncompleteResponses { generation: 4, .. } => {
            Err("corrupt Received projection".into())
        }
        _ => Ok(None),
    })
    .await;
    send.try_send(UiAction::Quit).unwrap();
    let result = crate::test_watchdog::watchdog(
        "Received storage failure reaches attached shutdown",
        bridge,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::SaveFailed);
}
