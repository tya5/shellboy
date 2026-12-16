use crate::protocol::{Command, ThreadGetArgs, ThreadSetArgs};
use crate::tui_attached_fixture::{finish_bridge, fixture, run_attached_fixture, unbound_fixture};
use shellboy_protocol::thread_reply::ThreadDetails;
use shellboy_tui::ui::UiState;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn external_settings_notify_after_commit_and_refresh_metadata_without_resuming_recovery() {
    let (root, owner, control) = unbound_fixture("en").await;
    let (rpc, mut incoming_rpc) = tokio::sync::mpsc::channel::<crate::ipc::Invocation>(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = tokio::sync::mpsc::channel(16);
    tokio::spawn(control.clone().serve(requests));
    let (watching, baseline_consumed) = tokio::sync::oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut watching = Some(watching);
        while let Some(invocation) = incoming_rpc.recv().await {
            // A cursor-bearing continuation fences the saved-event baseline.
            if matches!(&invocation.request.command, Command::EventsWait(args)
                if args.change_cursor.is_some() && args.thread_ids.is_empty())
                && let Some(watching) = watching.take()
            {
                watching
                    .send(())
                    .expect("fixture awaits the saved-event baseline");
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let cwd = root.path().join("next");
    std::fs::create_dir(&cwd).unwrap();
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let data_dir = owner.loaded.data_dir.clone();
    let instance = control.store.instance_id.clone();
    let native = crate::tui_host::SelectedOwner::new(&data_dir, &instance);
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
    crate::test_watchdog::receive_until(
        "attached settings client initialized",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| {
            let initialized = matches!(update, UiUpdate::Initialize { .. });
            ui.apply(update);
            initialized.then_some(())
        },
    )
    .await;
    crate::test_watchdog::watchdog("attached settings event baseline", baseline_consumed)
        .await
        .unwrap()
        .unwrap();
    for action in ui.select_thread("thread".into()) {
        sender.try_send(action).unwrap();
    }
    let generation = ui.view().generation;
    crate::test_watchdog::receive_until(
        "selected Thread loaded before external settings writes",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| {
            let ready = matches!(&update,
                UiUpdate::SelectedHeader { generation: observed, details, .. }
                if *observed == generation && details.thread_id == "thread");
            ui.apply(update);
            for action in ui.take_deferred_actions() {
                sender.try_send(action).unwrap();
            }
            ready.then_some(())
        },
    )
    .await;
    ui.insert("keep the current draft", false);
    let draft_revision = ui.view().draft.revision;
    let settings = |title: Option<&str>, model: Option<&str>, cwd: Option<String>| ThreadSetArgs {
        thread_id: Some("thread".into()),
        title: title.map(str::to_owned),
        model: model.map(str::to_owned),
        cwd,
        ..Default::default()
    };
    // Exercise both the title-only fast path and full settings path through
    // external requests, never the frontend's local ThreadSet success shortcut.
    for args in [
        settings(Some("renamed"), None, None),
        settings(None, Some("next-model"), Some(cwd.to_string_lossy().into())),
    ] {
        let changed: ThreadDetails = crate::tui_host::compose_call(
            &native,
            Command::ThreadSet(Box::new(args)),
            Some(control.store.operation_epoch.mint()),
        )
        .await
        .unwrap();
        let details: ThreadDetails = native
            .call(Command::ThreadGet(ThreadGetArgs {
                include_execution: false,
                thread_id: Some("thread".into()),
                display: false,
            }))
            .await
            .unwrap();
        assert_eq!(details.thread_id, "thread");
        assert_eq!(details.title, changed.title);
        assert_eq!(details.model, changed.model);
        assert_eq!(details.cwd, changed.cwd);
        crate::test_watchdog::receive_until(
            "external settings refresh for the selected Thread generation",
            &incoming,
            crate::test_watchdog::WATCHDOG,
            |update| {
                let found = matches!(&update,
                    UiUpdate::SelectedHeader {generation: observed_generation, details: observed,..}
                    if *observed_generation == generation
                    && observed.thread_id == details.thread_id
                    && observed.title == details.title
                    && observed.model == details.model
                    && observed.cwd == details.cwd);
                ui.apply(update);
                for action in ui.take_deferred_actions() {
                    sender.try_send(action).unwrap();
                }
                found.then_some(())
            },
        )
        .await;
        assert_eq!(ui.view().draft.text, "keep the current draft");
        assert_eq!(ui.view().draft.revision, draft_revision);
    }
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
    crate::test_watchdog::watchdog("settings IPC relay closed", relay)
        .await
        .unwrap()
        .unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsaved_agents_round_trip_adopts_origin_draft_and_next_send_uses_same_thread() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    for switch_away in [false, true] {
        let (root, owner, control, server) = fixture().await;
        std::fs::write(root.path().join("role.md"), "SELECTED_DRAFT_ROLE").unwrap();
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
        // Process startup before issuing a draft-bound selection.
        crate::test_watchdog::receive_until(
            "draft Initialize",
            &incoming,
            std::time::Duration::from_secs(5),
            |update| {
                let initialized = matches!(update, UiUpdate::Initialize { .. });
                ui.apply(update);
                initialized.then_some(())
            },
        )
        .await;
        let origin = ui.view().draft.draft_id.clone();
        sender
            .try_send(UiAction::ActivateDraft {
                draft_id: origin.clone(),
            })
            .unwrap();
        ui.insert("/agents role.md", false);
        for action in ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))) {
            sender.try_send(action).unwrap();
        }
        ui.insert("kept while reference is selected", false);
        assert!(
            ui.event(Event::Key(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::NONE
            )))
            .is_empty(),
            "normal send cannot race unsaved Thread creation"
        );
        let selected = crate::test_watchdog::receive_until(
            "origin-draft AgentsSelected",
            &incoming,
            std::time::Duration::from_secs(5),
            |update| {
                if matches!(update, UiUpdate::AgentsSelected { .. }) {
                    Some(update)
                } else {
                    ui.apply(update);
                    None
                }
            },
        )
        .await;
        let thread = match &selected {
            UiUpdate::AgentsSelected {
                draft_id,
                result: Ok(thread),
                ..
            } => {
                assert_eq!(draft_id, &origin);
                thread.clone()
            }
            other => panic!("{other:?}"),
        };
        if switch_away {
            for action in ui.new_chat() {
                sender.try_send(action).unwrap();
            }
            ui.insert("unrelated draft", false);
        }
        ui.apply(selected);
        for action in ui.take_deferred_actions() {
            sender.try_send(action).unwrap();
        }
        if switch_away {
            assert!(ui.view().thread_id.is_none());
            assert_eq!(ui.view().draft.text, "unrelated draft");
            for action in ui.select_thread(format!("draft:{origin}")) {
                sender.try_send(action).unwrap();
            }
        }
        assert_eq!(ui.view().thread_id.as_deref(), Some(thread.as_str()));
        crate::test_watchdog::receive_until(
            "saved agents header",
            &incoming,
            crate::test_watchdog::WATCHDOG,
            |update| {
                ui.apply(update);
                assert!(sender.try_send_batch(ui.take_deferred_actions()).is_empty());
                (ui.view().draft_history_ready()
                    && ui.view().agents_path == root.path().join("role.md").to_str().unwrap())
                .then_some(())
            },
        )
        .await;
        assert_eq!(ui.view().draft.text, "kept while reference is selected");
        let send = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert!(
            send.iter()
                .any(|a| matches!(a,UiAction::Send{thread_id:Some(id),..} if id==&thread))
        );
        for action in send {
            sender.try_send(action).unwrap();
        }
        // The durable receipt is the fact; the UI may coalesce or hold it, so
        // re-check the database after each delivered update. The watchdog only
        // reports a stall.
        let target = thread.clone();
        loop {
            let probe = target.clone();
            let saved = control.store.database.call(move|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE r.target_thread_id=?1 AND n.payload_json LIKE '%kept while reference%')",[probe],|r|r.get::<_,bool>(0))?)).await.unwrap();
            if saved {
                break;
            }
            crate::test_watchdog::receive_until(
                "same-Thread durable receipt",
                &incoming,
                crate::test_watchdog::WATCHDOG,
                |update| {
                    ui.apply(update);
                    Some(())
                },
            )
            .await;
        }
        let count: i64 = control
            .store
            .database
            .call(|db| Ok(db.query_row("SELECT count(*) FROM thread", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(
            count, 3,
            "first send must reuse the selected Thread, not create a default one"
        );
        sender.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}
