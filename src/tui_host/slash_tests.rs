use crate::{client_operation::ClientOperation, tui_terminal::Native};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use shellboy_tui::{ui::UiState, ui_action::UiAction};

fn submit_slash(ui: &mut UiState<Native>, text: &str) -> Vec<UiAction<ClientOperation>> {
    ui.insert(text, false);
    ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )))
    .into_iter()
    .map(payload)
    .collect()
}

fn payload(action: UiAction<ClientOperation>) -> UiAction<ClientOperation> {
    match action {
        UiAction::SubmittedCommand { action, .. } | UiAction::ManagementIntent { action, .. } => {
            payload(*action)
        }
        action => action,
    }
}

#[path = "ask_slash_tests.rs"]
mod ask;
#[path = "config_slash_tests.rs"]
mod config;
#[path = "scheduled_work_slash_tests.rs"]
mod scheduled_work;
