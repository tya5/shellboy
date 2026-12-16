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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(unix)]
#[test]
fn native_slash_path_refuses_non_utf8_resolution_but_accepts_absolute_input() {
    use shellboy_tui::host::Host;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let cwd = std::env::temp_dir().join(OsString::from_vec(b"bad-\xff".to_vec()));
    assert!(Native::slash_path("relative", &cwd).is_err());
    let absolute = std::env::temp_dir().join("representable-target");
    let input = absolute.to_str().unwrap();
    assert_eq!(
        Native::slash_path(input, &cwd),
        Ok((absolute.clone(), input.into()))
    );
}
