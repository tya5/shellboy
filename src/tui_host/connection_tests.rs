use crate::{
    config::{Config, Connection},
    tui_terminal::Native,
};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use shellboy_tui::{host::Host, ui::UiState};

fn enter(ui: &mut UiState<Native>, line: &str) {
    ui.insert(line, false);
    ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
}

#[tokio::test]
async fn existing_ui_reads_adopted_connection_defaults_and_thresholds() {
    let mut config = Config::parse("default_connection='old'\ndefault_model='synthetic'\n[connections.old]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let clients = config.live_connections.clients(&config);
    let mut ui = UiState::<Native>::new(&config, std::env::temp_dir());
    config.connections.clear();
    config.connections.insert(
        "new".into(),
        Connection {
            base_url: "http://127.0.0.1:2/v1".into(),
            default_effort: Some("high".into()),
            auto_at_tokens: Some(100),
            ..Default::default()
        }
        .into(),
    );
    config.default_connection = Some("new".into());
    clients.adopt(&config);
    enter(&mut ui, "/models");
    assert_eq!(ui.view().connection.as_deref(), Some("new"));
    assert_eq!(ui.view().effort.as_deref(), Some("high"));
    ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    enter(&mut ui, "/model new chosen");
    assert_eq!(ui.view().model.as_deref(), Some("chosen"));
    assert_eq!(Native::context_threshold(&config, Some("new"), None), 100);
    config
        .connections
        .get_mut("new")
        .unwrap()
        .http_mut()
        .unwrap()
        .auto_at_tokens = Some(1000);
    clients.adopt(&config);
    assert_eq!(Native::context_threshold(&config, Some("new"), None), 1000);
    config.connections.remove("new");
    clients.adopt(&config);
    assert!(Native::configured_connection(&config, Some("new")).is_none());
    assert_ne!(Native::context_threshold(&config, Some("new"), None), 1000);
}
