use crate::tui_attached_fixture::{finish_bridge, fixture_with_language, run_attached_fixture};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use shellboy_tui::text_width::UnicodeWidthStr;
use shellboy_tui::ui::UiState;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::{action_channel, ui_update::UiUpdate};

fn screen(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            let mut text = String::new();
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            text
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persisted_canonical_output_flows_through_frontend_into_human_and_internal_details() {
    let (root, owner, control, server) = fixture_with_language("ja").await;
    // This is the actual durable assistant_response shape produced by the
    // runtime, rather than the legacy `items` envelope in the first unit fixture.
    let body = serde_json::json!({"group_id":null,"reasoning_epoch":0,"output":[{
        "type":"message","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":"実際の保存形式の本文 e\u{301} 🦀"}]}]});
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            crate::history::append_node(
                &tx,
                "thread",
                "persisted-answer",
                None,
                "assistant_response",
                &body,
                "2026-10-25T00:00:00Z",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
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
    for action in ui.select_thread("thread".into()) {
        send.try_send(action).unwrap();
    }
    crate::test_watchdog::watchdog("attached canonical answer", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
                let selected = matches!(&update, UiUpdate::CurrentView { thread_id, .. } if thread_id == "thread");
                ui.apply(update);
                if selected && ui.view().nodes().iter().any(|node| node.node_id == "persisted-answer") {
                    return;
                }
                for action in ui.take_deferred_actions() {
                    send.try_send(action).unwrap();
                }
            }
        }
    }).await.unwrap();
    assert!(
        ui.view().nodes()[0]
            .presentation
            .fields
            .iter()
            .any(|field| field.key == "/output")
    );
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    ui.event(key(KeyCode::F(6)));
    ui.event(key(KeyCode::Enter));
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal
        .draw(|frame| shellboy_tui::ui::draw(frame, &mut ui))
        .unwrap();
    let human = screen(&terminal);
    assert!(human.contains("本文: 実際の保存形式"), "{human}");
    for redundant in [
        "呼出し群ID: null",
        "reasoning_epoch",
        "返却結果（件数）",
        "content（件数）",
        "項目 1 › 項目 1",
    ] {
        assert!(!human.contains(redundant), "{redundant}: {human}");
    }
    ui.event(key(KeyCode::Char('v')));
    terminal
        .draw(|frame| shellboy_tui::ui::draw(frame, &mut ui))
        .unwrap();
    let internal = screen(&terminal);
    assert!(internal.contains("呼出し群ID: null"));
    assert!(internal.contains("reasoning_epoch: 0"));
    let mut copied_zero = false;
    for _ in 0..20 {
        copied_zero |= ui
            .event(key(KeyCode::Char('c')))
            .iter()
            .any(|action| matches!(action,UiAction::CopyText{text,..} if text=="0"));
        ui.event(key(KeyCode::Down));
    }
    assert!(
        copied_zero,
        "internal values remain copyable without a display approximation"
    );
    assert!(ui.event(key(KeyCode::Char('o'))).iter().any(
        |action| matches!(action,UiAction::LoadOriginal{node_id,..} if node_id=="persisted-answer")
    ));
    assert!(
        ui.view().draft.text.is_empty(),
        "detail keys cannot leak into the composer"
    );
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn native_display_header_keeps_typed_title_omission_and_default_contract() {
    use crate::protocol::{Command, ThreadGetArgs};
    use shellboy_protocol::thread_reply::ThreadDetails;
    let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    owner.db.call(|db| {
        db.execute("UPDATE thread SET title='' WHERE id='thread'", [])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES('oversize-title','user','now',?1)",
            [serde_json::json!({"role":"user","content":"exact title", "padding":"x".repeat(128*1024)}).to_string()])?;
        db.execute("INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES('thread',0,'oversize-title')", [])?;
        Ok(())
    }).await.unwrap();
    let path = &owner.loaded.data_dir;
    let bounded = crate::tui_host::selected_owner(&control)
        .thread_header("thread")
        .await
        .unwrap();
    assert_eq!(
        shellboy_tui::display_header::project(
            bounded.clone(),
            shellboy_protocol::startup::UiLanguage::En
        )
        .title,
        "Untitled (original text is outside the captured range)"
    );
    assert_eq!(
        bounded.display_coverage.unwrap().title,
        Some(shellboy_protocol::thread_reply::ThreadTitleFallback::Limited)
    );
    let mismatch = crate::tui_host::SelectedOwner::new(path, "different-instance")
        .thread_header("thread")
        .await;
    assert!(
        matches!(mismatch, Err(error) if error.code == crate::protocol::ErrorCode::ProtocolMismatch)
    );
    let ordinary: ThreadDetails = crate::tui_host::selected_owner(&control)
        .call(Command::ThreadGet(ThreadGetArgs {
            include_execution: false,
            thread_id: Some("thread".into()),
            display: false,
        }))
        .await
        .unwrap();
    assert_eq!(ordinary.title, "exact title");
    assert!(ordinary.display_coverage.is_none());
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
