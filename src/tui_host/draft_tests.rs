use crate::{
    client_operation::ClientOperation, config::Config, protocol::Command, tui_terminal::Native,
};
use shellboy_protocol::draft::ViewAnchor;
use shellboy_tui::{ui::UiState, ui_action::UiAction, ui_update::UiUpdate};

#[tokio::test]
async fn fresh_ui_restores_owner_draft_and_reading_anchor() {
    use crate::protocol::{DraftGetArgs, DraftSaveArgs, DraftState, ThreadGetArgs};
    let (root, owner, control, server) = crate::frontend::control_tests::fixture().await;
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
            known_view: None,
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
        let details = serde_json::from_value(
            read(Command::ThreadGet(ThreadGetArgs {
                thread_id: Some(thread.into()),
                display: false,
            }))
            .await
            .unwrap()
            .result
            .unwrap(),
        )
        .unwrap();
        ui.apply(UiUpdate::Thread {
            generation: *generation,
            details,
            draft: state.draft,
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
        let actions = ui.select_thread(thread.into());
        assert!(
            matches!(actions.last(), Some(UiAction::SelectThread { known_view: Some((loaded, false)), .. }) if loaded == anchor)
        );
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
