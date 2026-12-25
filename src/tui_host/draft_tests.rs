use crate::{
    client_operation::ClientOperation, config::Config, protocol::Command, tui_terminal::Native,
};
use shellboy_protocol::draft::ViewAnchor;
use shellboy_tui::{ui::UiState, ui_action::UiAction, ui_update::UiUpdate};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn fresh_ui_restores_owner_draft_and_reading_anchor() {
    use crate::protocol::{DraftGetArgs, DraftSaveArgs, DraftState};
    let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            for (thread, node) in [("thread", "older-node"), ("independent", "recent-node")] {
                crate::history::append_node(
                    &tx,
                    thread,
                    node,
                    None,
                    "user",
                    &serde_json::json!({"role":"user","content":"saved reading node"}),
                    "2026-01-01T00:00:00Z",
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();

    async fn load(
        ui: &mut UiState<Native>,
        data_dir: &std::path::Path,
        thread: &str,
        actions: &[UiAction<ClientOperation>],
    ) {
        let Some(UiAction::SelectThread {
            generation,
            view_revision,
            known_view: false,
            ..
        }) = actions.last()
        else {
            panic!("{thread}: expected owner restore");
        };
        let read = |command| crate::ipc::call(data_dir, command, None, None);
        let state: DraftState = serde_json::from_value(
            read(Command::DraftGet(DraftGetArgs {
                thread_id: Some(thread.into()),
                operation_id: None,
            }))
            .await
            .unwrap()
            .result
            .unwrap(),
        )
        .unwrap();
        ui.apply(UiUpdate::SelectedDraft {
            generation: *generation,
            thread_id: thread.into(),
            draft: state.draft.map(Box::new),
        });
        if let Some(view) = state.view {
            ui.apply(UiUpdate::ViewState {
                thread_id: thread.into(),
                generation: *generation,
                view_revision: *view_revision,
                anchor: view.anchor,
                follow: view.follow_tail,
            });
        }
    }

    let data_dir = &owner.loaded.data_dir;
    let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
    let older_text = "older ".repeat(29 * 1024);
    let recent_text = "newer ".repeat(29 * 1024);
    let older = ViewAnchor {
        node_id: Some("older-node".into()),
        char_offset: 4,
    };
    let recent = ViewAnchor {
        node_id: Some("recent-node".into()),
        char_offset: 5,
    };
    for (thread, text, anchor) in [
        ("thread", &older_text, &older),
        ("independent", &recent_text, &recent),
    ] {
        let actions = ui.select_thread(thread.into());
        load(&mut ui, data_dir, thread, &actions).await;
        ui.insert(text, false);
        let draft = ui.view().draft.clone();
        let saved = crate::ipc::call(
            data_dir,
            Command::DraftSave(DraftSaveArgs {
                thread_id: thread.into(),
                draft: Box::new(draft.clone()),
                expected_source_message: None,
                expected_thread_revision: None,
                anchor: anchor.clone(),
                follow_tail: false,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(saved.ok, "{:?}", saved.error);
        let saved: crate::protocol::DraftSaveResult =
            serde_json::from_value(saved.result.unwrap()).unwrap();
        assert!(saved.accepted);
        assert_eq!(saved.anchor_refusal, None);
    }
    for (thread, text, anchor) in [
        ("thread", &older_text, &older),
        ("independent", &recent_text, &recent),
    ] {
        let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
        let actions = ui.select_thread(thread.into());
        assert!(ui.view().draft.text.is_empty());
        load(&mut ui, data_dir, thread, &actions).await;
        assert_eq!(&ui.view().draft.text, text);
        assert!(!ui.view().navigation.follow());
        assert_eq!(&ui.view().navigation.anchor, anchor);
        // The held view keeps its position; the saved one is not restored over it.
        let actions = ui.select_thread(thread.into());
        assert!(matches!(
            actions.last(),
            Some(UiAction::SelectThread {
                known_view: true,
                ..
            })
        ));
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnected_paste_reports_one_refusal_and_one_settlement_per_action() {
    use crate::{
        protocol::{ApiError, ErrorCode},
        tui_attached_fixture::fixture,
    };
    struct Offline;
    impl crate::frontend::ClipboardBackend for Offline {
        fn capture(
            &self,
            _: u64,
            _: tokio_util::sync::CancellationToken,
        ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::ClipboardPixels>
        {
            Box::pin(async {
                Err(ApiError::new(
                    ErrorCode::AppNotRunning,
                    "capture fixture disconnected",
                ))
            })
        }
        fn copy(
            &self,
            _: String,
            _: crate::config::CopyBackend,
            _: usize,
            _: u64,
            _: tokio_util::sync::CancellationToken,
        ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::CopyOutcome>
        {
            unreachable!("copy not requested")
        }
    }
    let (root, owner, control, server) = fixture().await;
    let (send, receive) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_attached_fixture::run_injected_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(Offline),
        std::sync::Arc::new(tokio::sync::Semaphore::new(
            shellboy_tui::action_channel::COMMAND_CAPACITY,
        )),
    ));
    let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
    let draft_id = ui.view().draft.draft_id.clone();
    fn paste(ui: &mut UiState<Native>) -> UiAction<ClientOperation> {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        ui.insert("/image", false);
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )))
        .into_iter()
        .find(|action| matches!(action, UiAction::SubmittedCommand { action, .. } if matches!(**action, UiAction::PasteImage { .. })))
        .expect("submitted paste action")
    }
    let UiAction::SubmittedCommand { action: first, .. } = paste(&mut ui) else {
        unreachable!();
    };
    let refused = paste(&mut ui);
    let UiAction::SubmittedCommand { submission, .. } = &refused else {
        unreachable!();
    };
    let revision = submission.revision;
    let (relay, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let relay_task = tokio::task::spawn_blocking(move || {
        for update in incoming {
            if relay.send(update).is_err() {
                break;
            }
        }
    });
    send.try_send(*first).unwrap();
    crate::test_watchdog::watchdog("clipboard disconnect and refusal", async {
        loop {
            let update = observed.recv().await.unwrap();
            if let UiUpdate::ClipboardPasteSettled {
                draft_id: settled_id,
                attachment,
                ..
            } = update
            {
                assert_eq!(settled_id, draft_id);
                assert!(attachment.is_none());
                break;
            }
        }
        send.try_send(refused).unwrap();
        let mut failures = 0;
        loop {
            let update = observed.recv().await.unwrap();
            if let UiUpdate::CommandOutcome {
                submission,
                result: Err(error),
            } = &update
            {
                assert_eq!(submission.draft_id, draft_id);
                assert_eq!(submission.revision, revision);
                assert_eq!(error.code, ErrorCode::IoFailed);
                failures += 1;
            }
            if let UiUpdate::ClipboardPasteSettled {
                draft_id: settled_id,
                attachment,
                ..
            } = update
            {
                assert_eq!(settled_id, draft_id);
                assert!(attachment.is_none());
                break;
            }
        }
        assert_eq!(failures, 1);
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    bridge.await.unwrap().unwrap();
    relay_task.await.unwrap();
    assert!(
        !std::iter::from_fn(|| observed.try_recv().ok()).any(|update| matches!(
            update,
            UiUpdate::CommandOutcome { .. } | UiUpdate::ClipboardPasteSettled { .. }
        ))
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn draft_list_pages_preserve_archive_scope_and_order() {
    use crate::protocol::{DraftListArgs, DraftListKind, DraftListPage, DraftRecord, ErrorCode};
    use rusqlite::params;
    use serde_json::json;
    let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    owner.db.call(|db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('other','/fixture','','fixture','fixture','now')", [])?;
        for (id, thread) in [("a", Some("thread")), ("b", None), ("c", Some("other"))] {
            db.execute("INSERT INTO draft VALUES(?1,?2,1,?3,'archived','same')", params![id, thread, json!({"text":"é".repeat(200)}).to_string()])?;
        }
        Ok(())
    }).await.unwrap();
    let request = DraftListArgs {
        thread_id: Some("thread".into()),
        kind: DraftListKind::Restorable,
        limit: 1,
        cursor: None,
    };
    let native = crate::tui_host::selected_owner(&control);
    let list = |args| {
        crate::tui_host::compose_call::<DraftListPage>(&native, Command::DraftList(args), None)
    };
    let first = list(request.clone()).await.unwrap();
    assert_eq!(first.limit, 1);
    assert_eq!(first.filters.thread_id.as_deref(), Some("thread"));
    assert_eq!(first.filters.kind, DraftListKind::Restorable);
    assert!(
        matches!(first.items.as_slice(), [DraftRecord::Unconfirmed { draft_id, excerpt }] if draft_id == "b" && excerpt == &"é".repeat(80))
    );
    let continuation = DraftListArgs {
        cursor: first.next_cursor.clone(),
        ..request.clone()
    };
    assert!(continuation.cursor.is_some());
    let second = list(continuation.clone()).await.unwrap();
    assert!(
        matches!(second.items.as_slice(), [DraftRecord::Unconfirmed { draft_id, .. }] if draft_id == "a")
    );
    assert!(second.next_cursor.is_none());
    assert_eq!(
        list(DraftListArgs {
            thread_id: Some("other".into()),
            ..continuation.clone()
        })
        .await
        .unwrap_err()
        .code,
        ErrorCode::CursorExpired
    );
    assert_eq!(
        list(DraftListArgs {
            kind: DraftListKind::Submitted,
            ..continuation
        })
        .await
        .unwrap_err()
        .code,
        ErrorCode::CursorExpired
    );
    for limit in [0, 201] {
        assert_eq!(
            list(DraftListArgs {
                limit,
                ..request.clone()
            })
            .await
            .unwrap_err()
            .code,
            ErrorCode::InvalidArgument
        );
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
