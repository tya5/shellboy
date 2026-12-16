use super::{Native, UiState, submit_slash};
use crate::{
    cli::Cli, client_operation::ClientOperation, config::Config, config_setup::ConfigCommand,
};
use clap::Parser;
use shellboy_tui::ui_action::UiAction;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn config_slash_get_set_dispatch_the_cli_commands() {
    let cwd = std::env::temp_dir();
    for text in [
        "config get",
        "config set --set ui.bell=false",
        r#"config set --expected-hash aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa --set 'default_model=fixture model' --set ui.bell=false --unset 'connections."my.proxy".default_effort'"#,
    ] {
        let words = shlex::split(text).unwrap();
        let cli = Cli::try_parse_from(
            std::iter::once("shellboy").chain(words.iter().map(String::as_str)),
        )
        .unwrap();
        let expected = cli.into_command(&cwd).await.unwrap().unwrap();
        let mut ui = UiState::<Native>::new(&Config::default(), cwd.clone());
        let actions = submit_slash(&mut ui, &format!("/{text}"));
        let [UiAction::Manage(actual)] = actions.as_slice() else {
            panic!("{text} did not dispatch: {}", ui.view().status);
        };
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn config_slash_check_dispatches_existing_client_check() {
    let mut ui = UiState::<Native>::new(&Config::default(), std::env::temp_dir());
    let actions = submit_slash(&mut ui, "/config check");
    assert!(
        matches!(actions.as_slice(), [UiAction::ClientOperation(operation)] if matches!(operation.as_ref(), ClientOperation::Config(ConfigCommand::Check)))
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn config_slash_rejects_invalid_input_without_dispatch() {
    for text in [
        "/config init",
        "/config get --data-dir other-owner",
        "/config check --config other-file",
        "/config set --expected-hash invalid --set ui.bell=false",
        "/config set --expected-hash hash --set ui.bell",
        "/config set --expected-hash hash --set 'ui.bell=false",
    ] {
        let mut ui = UiState::<Native>::new(&Config::default(), std::env::temp_dir());
        assert!(submit_slash(&mut ui, text).is_empty(), "{text}");
        assert_eq!(ui.view().draft.text, text);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn accepted_client_work_keeps_the_localized_screen_warning() {
    for (language, warning) in [
        (
            shellboy_protocol::startup::UiLanguage::En,
            "Accepted work continues",
        ),
        (
            shellboy_protocol::startup::UiLanguage::Ja,
            "閉じても受付済みの処理は続行",
        ),
    ] {
        let mut config = crate::config::Config::default();
        config.ui.language = language;
        let mut ui = shellboy_tui::ui::UiState::<crate::tui_terminal::Native>::new(
            &config,
            std::env::temp_dir(),
        );
        let actions = submit_slash(&mut ui, "/config check");
        assert!(!actions.is_empty());
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
        term.draw(|frame| shellboy_tui::ui::draw(frame, &mut ui))
            .unwrap();
        use shellboy_tui::text_width::UnicodeWidthStr;
        let buffer = term.backend().buffer();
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
        assert!(text.contains(warning), "{text}");
    }
}
