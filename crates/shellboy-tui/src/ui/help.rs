use crate::client_operation::ClientOperation;
use crate::config::Config;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
pub(super) use shellboy_tui::help_page::{Page, footer};
use shellboy_tui::ui_action::UiAction;

pub(super) fn guide(config: &Config) -> Page {
    let ui = &config.ui;
    let cache = &config.cache;
    Page::guide(
        ui.language,
        &ui.send_key,
        &ui.newline_keys,
        shellboy_tui::key_matches::unbound(
            KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL),
            &ui.send_key,
            &ui.newline_keys,
        ),
        &super::operations::catalogue_label(
            crate::shared::operations::OperationId::ThreadGet,
            ui.language,
        ),
        [
            cache.body_bytes,
            cache.layout_bytes,
            cache.history_bytes,
            cache.attachment_base64_bytes,
        ],
    )
}

impl super::UiState {
    pub(super) fn show_help(&mut self, page: Page) -> Vec<UiAction<ClientOperation>> {
        self.help_cache.clear();
        self.invalidate_popup_paint();
        self.help_above_popups = false;
        self.help_page = page;
        self.help_scroll = 0;
        self.help_visible = true;
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::startup::UiLanguage;
    use crate::ui::text_width::UnicodeWidthStr;
    use crate::ui::{UiState, draw};
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};

    fn japanese_config() -> Config {
        let mut config = Config::default();
        config.ui.language = UiLanguage::Ja;
        config
    }
    fn key(ui: &mut UiState, code: KeyCode) {
        assert!(
            ui.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
                .is_empty()
        );
    }
    fn screen(ui: &mut UiState, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, ui)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < width {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn guide_keys_follow_measured_width_in_both_languages() {
        use crate::ui::text_width;
        for policy in [Some(1), Some(2), None] {
            text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let mut config = Config::default();
                config.ui.language = language;
                for width in [80, 120] {
                    let page = guide(&config);
                    let lines = page.lines(width);
                    let text = lines
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n");
                    let (chain, arrows) = if policy == Some(1) {
                        ("o → c", "↑↓")
                    } else {
                        ("o > c", "^v")
                    };
                    assert!(text.contains("preview"), "{policy:?} {language:?}: {text}");
                    assert!(text.contains("backfill"), "{policy:?} {language:?}: {text}");
                    for line in lines.iter().map(ToString::to_string).filter(|line| {
                        line.contains("preview") || (line.contains("⌕") && line.contains("/index"))
                    }) {
                        assert!(
                            line.width() <= usize::from(width),
                            "{policy:?} {language:?}: {line}"
                        );
                    }
                    assert!(text.contains(chain), "{policy:?} {language:?}: {text}");
                    assert!(text.contains(arrows), "{policy:?} {language:?}: {text}");
                    assert!(footer(language).contains(arrows));
                    // Guide rows are wrapped by the popup reader, not Page::lines.
                    let mut ui = UiState::new(&config, std::env::temp_dir());
                    key(&mut ui, KeyCode::F(1));
                    let shown = screen(&mut ui, width, 24);
                    assert!(shown.contains(arrows), "{policy:?} {language:?}: {shown}");
                    for row in shown.lines() {
                        assert!(
                            row.width() <= usize::from(width),
                            "{policy:?} {language:?} {width}: {row}"
                        );
                    }
                }
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn help_renders_in_both_languages_at_standard_widths() {
        fn show(ui: &mut UiState) {
            let config = ui.config.clone();
            ui.show_help(guide(&config));
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &[
                    "Common actions",
                    "/ask --thread ID --text TEXT",
                    "F6 / Ctrl+C",
                    "F8",
                    "Conversation",
                ],
                UiLanguage::Ja => &[
                    "よく使う操作",
                    "/ask --thread ID --text TEXT",
                    "F6 / Ctrl+C",
                    "F8",
                ],
            }
        }
        super::super::i18n::verify_screen(show, expected);
    }
    #[test]
    fn first_page_uses_current_bindings_and_help_scrolling_preserves_the_draft() {
        let mut config = japanese_config();
        config.ui.send_key = "Ctrl+Enter".into();
        config.ui.newline_keys = vec!["Enter".into()];
        let mut ui = UiState::new(&config, std::env::temp_dir());
        ui.insert("保持する下書き", false);
        let draft = ui.view().draft.clone();
        let anchor = ui.view().navigation.anchor.clone();
        key(&mut ui, KeyCode::F(1));
        let first = screen(&mut ui, 80, 24);
        let details = super::super::operations::catalogue_label(
            crate::shared::operations::OperationId::ThreadGet,
            config.ui.language,
        );
        assert!(first.contains(&details), "{details}: {first}");
        assert!(first.contains("Ctrl+Enter"), "configured send key: {first}");
        for _ in 0..30 {
            key(&mut ui, KeyCode::PageDown);
            screen(&mut ui, 80, 24);
        }
        let end = screen(&mut ui, 80, 24);
        assert!(end.contains("Esc"));
        key(&mut ui, KeyCode::Enter);
        assert!(!ui.help_visible);
        assert_eq!(ui.view().draft, draft);
        assert_eq!(ui.view().navigation.anchor, anchor);
        key(&mut ui, KeyCode::F(1));
        assert!(ui.help_visible);
        for (width, height) in [(32, 12), (8, 5)] {
            assert!(screen(&mut ui, width, height).contains("Esc"));
        }
    }
    #[test]
    fn large_help_windows_show_the_final_sentence_after_paging_and_resizing() {
        let mut ui = UiState::new(&japanese_config(), std::env::temp_dir());
        key(&mut ui, KeyCode::F(1));
        let visible =
            |ch: &char| !ch.is_whitespace() && !matches!(ch, '|' | '-' | '#' | '│' | '─' | '█');
        // The page's own last line at a narrow width is a suffix of its final sentence.
        let last = ui
            .help_page
            .lines(16)
            .iter()
            .map(ToString::to_string)
            .rfind(|line| line.chars().any(|ch| visible(&ch)))
            .unwrap()
            .chars()
            .filter(visible)
            .collect::<String>();
        for (width, height) in [(80, 24), (120, 40), (180, 65), (80, 24)] {
            screen(&mut ui, width, height);
            for _ in 0..30 {
                key(&mut ui, KeyCode::PageDown);
                screen(&mut ui, width, height);
            }
            let text = screen(&mut ui, width, height);
            // Ignore frame/scrollbar cells between the sentence's wrapped rows.
            let compact = text.chars().filter(visible).collect::<String>();
            assert!(
                compact.contains(&last),
                "{width}x{height}: {last} in {text}"
            );
            assert!(text.contains("Esc"));
        }
    }
    #[test]
    fn information_readouts_have_their_own_titles_and_return_to_the_operation_guide() {
        let mut ui = UiState::new(&japanese_config(), std::env::temp_dir());
        for (command, title) in [("/model", "モデル設定"), ("/cwd", "作業フォルダー")] {
            assert!(ui.slash(command).is_empty());
            let text = screen(&mut ui, 80, 24);
            assert!(
                text.contains(title) && !text.contains("よく使う操作"),
                "{text}"
            );
            key(&mut ui, KeyCode::Esc);
        }
        key(&mut ui, KeyCode::F(1));
        assert!(screen(&mut ui, 80, 24).contains("よく使う操作"));
    }
}
