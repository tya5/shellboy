//! A test-only foreground gate, released explicitly (or on panic), not by time.
use crate::storage::DbWorker;
use crate::tui_attached_fixture::{finish_bridge, fixture_with_language, run_attached_fixture};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use shellboy_tui::ui::UiState;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::ReceiptStatus;
use shellboy_tui::ui_update::UiUpdate;
#[allow(
    clippy::disallowed_types,
    reason = "Supplies UI frame times; database stall and release are separately synchronized"
)]
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

struct ForegroundGate {
    release: Option<mpsc::Sender<()>>,
    job: Option<tokio::task::JoinHandle<()>>,
}
impl Drop for ForegroundGate {
    fn drop(&mut self) {
        self.release.take();
    }
}
impl ForegroundGate {
    async fn start(db: DbWorker) -> Self {
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, held) = mpsc::channel();
        let job = tokio::spawn(async move {
            db.call(move |_| {
                let _ = started.send(());
                let _ = held.recv();
                Ok(())
            })
            .await
            .unwrap();
        });
        ready.await.unwrap();
        Self {
            release: Some(release),
            job: Some(job),
        }
    }
    async fn finish(mut self) {
        self.release.take();
        self.job.take().unwrap().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Supplies UI frame times; database stall and release are separately synchronized"
)]
async fn foreground_db_stall_keeps_submission_and_input_responsive() {
    for language in ["en", "ja"] {
        let (root, owner, control, server) = fixture_with_language(language).await;
        let gate = ForegroundGate::start(owner.db.clone()).await;
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
        let (updates, incoming) = mpsc::sync_channel(128);
        let mut ui =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        ui.apply(UiUpdate::Initialize {
            cwd: root.path().into(),
        });
        let _ = ui.select_thread("thread".into());
        crate::tui_attached_fixture::install_empty_history(&mut ui);
        ui.insert("frozen request", false);
        let revision = ui.view().draft.revision;
        let action = ui
            .event(Event::Key(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::NONE,
            )))
            .remove(0);
        assert!(matches!(action, UiAction::Send { .. }));
        assert!(ui.view().draft.text.is_empty());
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        sender.try_send(action).unwrap();
        // Acknowledgement bypasses the occupied DB.
        crate::test_watchdog::watchdog("foreground DB stall updates", async {
            let mut operation = false;
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            while !operation {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    operation |= matches!(&update, UiUpdate::SendOperation { .. });
                    assert!(!matches!(&update, UiUpdate::SavedMessage { .. }));
                    ui.apply(update);
                }
            }
        })
        .await
        .unwrap();
        assert!(!gate.job.as_ref().unwrap().is_finished());
        ui.insert("next draft", false);
        let next = ui.view().draft.clone();
        let display_now = Instant::now();
        ui.animation_tick(display_now + Duration::from_secs(227));
        assert_eq!(ui.view().draft, next);
        assert_eq!(ui.view().pending[&revision].snapshot.text, "frozen request");
        assert_eq!(
            ui.view().pending[&revision].status,
            ReceiptStatus::Accepting
        );
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| shellboy_tui::ui::draw(frame, &mut ui))
            .unwrap();
        let screen = screen_text(&terminal);
        assert!(screen.contains("next draft"), "{screen}");
        assert!(
            screen.contains(if language == "en" {
                "Accepting input"
            } else {
                "送信受付中"
            }),
            "{screen}"
        );
        assert!(!gate.job.as_ref().unwrap().is_finished());
        gate.finish().await;
        crate::test_watchdog::watchdog("foreground DB stall updates", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    let saved = matches!(&update, UiUpdate::SavedMessage { .. });
                    ui.apply(update);
                    if saved {
                        return;
                    }
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(
            ui.view().draft,
            next,
            "late saved projection preserves newer input"
        );
        assert!(!ui.view().pending.contains_key(&revision));
        sender.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}

fn screen_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    use shellboy_tui::text_width::UnicodeWidthStr;
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            let symbol = buffer[(x, y)].symbol();
            text.push_str(symbol);
            x += symbol.width().max(1) as u16;
        }
        text.push('\n');
    }
    text
}
