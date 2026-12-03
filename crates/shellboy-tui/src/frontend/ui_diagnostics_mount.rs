use shellboy_protocol::startup::UiLanguage;
use shellboy_tui::i18n;
use shellboy_tui::ui_diagnostics::*;
use shellboy_tui::ui_update::UiUpdate;

#[test]
fn frontend_copy_and_settings_diagnostics_render_in_the_selected_language() {
    use ratatui::{Terminal, backend::TestBackend};
    use shellboy_tui::text_width::{self, UnicodeWidthStr};
    use shellboy_tui::ui::{UiState, draw};
    for policy in [Some(1), Some(2), None] {
        text_width::set_terminal_width(policy);
        for width in [80, 120] {
            for language in [UiLanguage::En, UiLanguage::Ja] {
                for message in [
                    copied(language, CopyScope::Body, 1, true),
                    settings_changed(language, "CONNECTION_ID_42", "MODEL_ID_42"),
                ] {
                    let mut config = crate::config::Config::default();
                    config.ui.language = language;
                    let mut ui = UiState::<crate::tui_terminal::Native>::new(
                        &config,
                        std::path::PathBuf::new(),
                    );
                    let copy = message.starts_with("OSC52");
                    ui.apply(UiUpdate::Status {
                        thread_id: None,
                        text: message,
                    });
                    let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
                    terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
                    let buffer = terminal.backend().buffer();
                    let mut shown = String::new();
                    for y in 0..30 {
                        let mut x = 0;
                        while x < width {
                            let symbol = buffer[(x, y)].symbol();
                            shown.push_str(symbol);
                            x += symbol.width().max(1) as u16;
                        }
                        shown.push('\n');
                    }
                    if copy {
                        assert!(
                            shown.contains(i18n::local!(
                                language,
                                "完了未確認",
                                "completion unconfirmed"
                            )),
                            "{width} {language:?}: {shown}"
                        );
                    } else {
                        assert!(shown.contains("CONNECTION_ID_42"));
                        assert!(shown.contains("MODEL_ID_42"));
                    }
                }
            }
        }
    }
    text_width::clear_terminal_width();
}
