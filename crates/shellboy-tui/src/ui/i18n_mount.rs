pub(crate) use crate::i18n::{Message, local};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) use crate::i18n::assert_invariant_ui_symbols;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui::test_host::{Facts, TestHost};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_protocol::startup::UiLanguage;

/// Register a synthetic UI-only screen and its essential translated phrases.
/// Stage B screens reuse the same sizes, terminal policies and border checks.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn verify_screen<H: crate::host::Host<Config = Facts>>(
    configure: fn(&mut super::UiState<H>),
    expected: fn(UiLanguage) -> &'static [&'static str],
) {
    verify_screen_with(configure, expected, |_, _| {});
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn verify_screen_with<H: crate::host::Host<Config = Facts>>(
    configure: fn(&mut super::UiState<H>),
    expected: fn(UiLanguage) -> &'static [&'static str],
    inspect: fn(UiLanguage, &str),
) {
    use crate::ui::text_width::UnicodeWidthStr;
    use ratatui::{Terminal, backend::TestBackend};
    for observed in [Some(1), Some(2), None] {
        crate::ui::text_width::set_terminal_width(observed);
        for width in [80, 120] {
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let config = Facts {
                    language,
                    ..Default::default()
                };
                let mut ui = super::UiState::new(&config, std::path::PathBuf::new());
                configure(&mut ui);
                let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
                terminal.draw(|frame| super::draw(frame, &mut ui)).unwrap();
                let buffer = terminal.backend().buffer();
                assert_invariant_ui_symbols(buffer, observed);
                if let Some(bounds) = ui.aux_popup_paint.get() {
                    let bounds = bounds.outer;
                    for y in bounds.y + 1..bounds.bottom() - 1 {
                        assert_eq!(
                            buffer[(bounds.x, y)].symbol(),
                            crate::ui::text_width::glyphs::vertical(),
                            "left border at {y}"
                        );
                        assert_eq!(
                            buffer[(bounds.right() - 1, y)].symbol(),
                            crate::ui::text_width::glyphs::vertical(),
                            "right border at {y}"
                        );
                    }
                }
                let mut screen = String::new();
                for y in 0..30 {
                    let mut x = 0;
                    while x < width {
                        let value = buffer[(x, y)].symbol();
                        screen.push_str(value);
                        x += value.width().max(1) as u16;
                    }
                    screen.push('\n');
                }
                inspect(language, &screen);
                for phrase in expected(language) {
                    assert!(
                        screen.contains(phrase),
                        "terminal={observed:?} width={width} missing {phrase:?}: {screen}"
                    );
                }
            }
        }
    }
    crate::ui::text_width::clear_terminal_width();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod rendering_tests {
    use super::*;
    use crate::ui::{Confirmation, UiState};

    #[test]
    fn force_quit_is_complete_in_both_languages_and_widths() {
        fn configure(ui: &mut UiState<TestHost>) {
            ui.set_confirmation(Confirmation::ForceQuit);
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Confirm force quit", "Saving and cleanup", "Y Force quit"],
                UiLanguage::Ja => &["強制終了の確認", "保存や回収", "Y 強制終了"],
            }
        }
        super::verify_screen(configure, expected);
    }

    #[test]
    fn representative_help_and_operations_screens_share_the_width_checks() {
        fn show_help(ui: &mut UiState<TestHost>) {
            let config = ui.config.clone();
            ui.show_help(super::super::help::guide::<TestHost>(
                &config,
                &config.newline_keys,
            ));
        }
        fn show_operations(ui: &mut UiState<TestHost>) {
            ui.open_operations(None);
        }
        fn help_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Common actions", "F1 Back"],
                UiLanguage::Ja => &["よく使う操作", "F1 戻る"],
            }
        }
        fn operations_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Actions", "Enter"],
                UiLanguage::Ja => &["CLIと同じ操作", "Esc"],
            }
        }
        super::verify_screen(show_help, help_expected);
        super::verify_screen(show_operations, operations_expected);
    }
}
