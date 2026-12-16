use crate::{config::Config, tui_terminal::Native};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use shellboy_tui::{ui::UiState, ui_action::UiAction, ui_update::UiUpdate};

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn independent_serve_browser_close_keeps_owner_until_explicit_shutdown() {
    use crate::{protocol::ThreadListArgs, tui_host::SelectedOwner};
    use shellboy_tui::selected_browser::Browser;
    use tokio_util::sync::CancellationToken;
    crate::test_watchdog::watchdog("independent serve browser", async {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("selected-owner");
        let other = root.path().join("other-owner");
        async fn start(data: &std::path::Path, id: &'static str, title: &'static str) -> (
            String,
            tokio::sync::mpsc::UnboundedReceiver<serde_json::Value>,
            tokio::task::JoinHandle<Result<bool, crate::protocol::ApiError>>,
        ) {
            let prepared = crate::owner_session::initialize(
                None, Some(data.to_owned()), CancellationToken::new(),
                tokio::sync::watch::channel(shellboy_protocol::startup::StartupStage::Configuration).0,
            ).await.unwrap().unwrap();
            let instance = prepared.owner.instance_id.clone();
            prepared.owner.db.call(move |db| {
                db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,?2,'/','','p','m','2026-01-01T00:00:00Z')", rusqlite::params![id,title])?;
                Ok(())
            }).await.unwrap();
            let (ready, mut events) = tokio::sync::mpsc::unbounded_channel();
            let serve = tokio::spawn(async move {
                crate::serve::run_prepared(prepared, std::future::pending(), move |event| ready.send(event.clone()).is_ok()).await
            });
            let event = events.recv().await.unwrap();
            assert_eq!(event["event"], "ready");
            assert_eq!(event["instance_id"], instance);
            let reported_data = std::path::Path::new(event["data_dir"].as_str().unwrap());
            assert!(reported_data.is_absolute());
            // Owner startup resolves Windows paths to their verbatim form.
            assert_eq!(reported_data.canonicalize().unwrap(), data.canonicalize().unwrap());
            (instance, events, serve)
        }
        let (instance, mut events, serve) = start(&data, "wire-thread", "Independent owner thread").await;
        let (other_instance, mut other_events, other_serve) = start(&other, "other-thread", "Other owner thread").await;
        assert_ne!(instance, other_instance);
        let wrong_owner = Browser::from_owner(SelectedOwner::new(&data, &other_instance));
        assert_eq!(wrong_owner.list(Default::default(), &CancellationToken::new()).await.unwrap_err().code, shellboy_protocol::states::ErrorCode::ProtocolMismatch);
        let stop = CancellationToken::new();
        let other_stop = CancellationToken::new();
        let other_browser = Browser::from_owner(SelectedOwner::new(&other, &other_instance));
        let page = other_browser.list(Default::default(), &other_stop).await.unwrap();
        assert_eq!(page.items.iter().map(|row| row.thread_id.as_str()).collect::<Vec<_>>(), ["other-thread"]);
        {
            let client = Browser::from_owner(SelectedOwner::new(&data, &instance));
            let page = client.list(ThreadListArgs::default(), &stop).await.unwrap();
            assert_eq!(page.items.iter().map(|row| row.thread_id.as_str()).collect::<Vec<_>>(), ["wire-thread"]);
            let exact = client.list(ThreadListArgs { thread_ids: Some(vec!["other-thread".into(), "wire-thread".into()]), ..Default::default() }, &stop).await.unwrap().items;
            assert_eq!(exact.len(), 1);
            assert_eq!(exact[0].thread_id, "wire-thread");
            let mut ui = UiState::<Native>::new(&Config::default(), data.clone());
            ui.insert("/threads", false);
            let actions = ui.event(key(KeyCode::Enter));
            let generation = actions.iter().find_map(|action| match action {
                UiAction::LoadThreads { generation, .. } => Some(*generation),
                _ => None,
            }).expect("browser requests the initial page");
            ui.apply(UiUpdate::Threads {
                generation, read_sequence: 1, requested_cursor: None, threads: page.items,
                display_times: vec![], next_cursor: page.next_cursor, watch_summaries: vec![], watch_page: None, notice: None,
            });
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 28)).unwrap();
            terminal.draw(|frame| shellboy_tui::ui::draw(frame, &mut ui)).unwrap();
            let screen: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
            assert!(screen.contains("Independent owner thread"), "{screen}");
            ui.event(key(KeyCode::Esc));
            assert_eq!(client.set_archived("wire-thread".into(), true).await.unwrap(), 1);
            assert!(client.list(ThreadListArgs::default(), &stop).await.unwrap().items.is_empty());
            // The other owner's exact ID must not redirect the native mutation.
            assert_eq!(client.set_archived("other-thread".into(), true).await.unwrap_err().code, shellboy_protocol::states::ErrorCode::ThreadNotFound);
            assert_eq!(other_browser.list(ThreadListArgs::default(), &other_stop).await.unwrap().items[0].thread_id, "other-thread");
            assert_eq!(client.set_archived("wire-thread".into(), false).await.unwrap(), 1);
            stop.cancel();
        }
        let again = Browser::from_owner(SelectedOwner::new(&data, &instance)).list(Default::default(), &CancellationToken::new()).await.unwrap();
        assert_eq!(again.items[0].thread_id, "wire-thread");
        assert!(!serve.is_finished());
        assert!(crate::ipc::shutdown_owner(&data, None).await.unwrap().ok);
        let stopped = events.recv().await.unwrap();
        assert_eq!(stopped["event"], "stopped");
        assert_eq!(stopped["instance_id"], instance);
        assert!(serve.await.unwrap().unwrap());
        let other_after = other_browser.list(Default::default(), &other_stop).await.unwrap();
        assert_eq!(other_after.items.iter().map(|row| row.thread_id.as_str()).collect::<Vec<_>>(), ["other-thread"]);
        assert!(!other_serve.is_finished());
        assert!(crate::ipc::shutdown_owner(&other, None).await.unwrap().ok);
        let other_stopped = other_events.recv().await.unwrap();
        assert_eq!(other_stopped["event"], "stopped");
        assert_eq!(other_stopped["instance_id"], other_instance);
        assert!(other_serve.await.unwrap().unwrap());
    }).await.unwrap();
}
