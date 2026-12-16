use shellboy_protocol::startup::UiLanguage;

struct Bindings {
    language: UiLanguage,
    send_key: String,
    newline_keys: Vec<String>,
}

impl Default for Bindings {
    fn default() -> Self {
        Self {
            language: UiLanguage::En,
            send_key: "Enter".into(),
            newline_keys: vec!["Ctrl+J".into(), "Shift+Enter".into()],
        }
    }
}

use crate::{
    key_hints::{Cache, Context, detail_footer_for},
    key_vocabulary::{Action, readonly_key},
};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_width::UnicodeWidthStr;
    #[test]
    fn hint_glyphs_follow_width_without_changing_bindings() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        use shellboy_protocol::startup::UiLanguage;
        let cache = Cache::default();
        let mut bindings = Bindings::default();
        let raw = "custom | · →";
        bindings.send_key = raw.into();
        for (policy, arrows, separator) in [
            (Some(1), "↑↓", " · "),
            (Some(2), "^v", " | "),
            (None, "^v", " | "),
        ] {
            text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                bindings.language = language;
                assert_eq!(
                    Action::Move.binding(
                        bindings.language,
                        &bindings.send_key,
                        &bindings.newline_keys
                    ),
                    "^v"
                );
                assert_eq!(Action::Move.spec().0, "^v");
                let hint = cache
                    .text(
                        Context::Completion,
                        120,
                        bindings.language,
                        &bindings.send_key,
                        &bindings.newline_keys,
                    )
                    .to_string();
                assert!(
                    hint.contains(arrows) && hint.contains(separator),
                    "{policy:?} {language:?}: {hint}"
                );
                assert!(hint.width() <= 120);
                let typing = cache
                    .text(
                        Context::Typing,
                        120,
                        bindings.language,
                        &bindings.send_key,
                        &bindings.newline_keys,
                    )
                    .to_string();
                assert!(typing.contains(raw), "{typing}");
                for footer_language in [UiLanguage::En, UiLanguage::Ja] {
                    let footer = detail_footer_for(Context::Fields, footer_language);
                    assert!(
                        footer.contains(arrows) && footer.contains(separator),
                        "{policy:?}: {footer}"
                    );
                }
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn paired_text_keeps_every_original_binding_and_japanese_short_label() {
        let cases = [
            (Action::Help, "F1", "操作ガイド"),
            (Action::Commands, "/", "コマンド"),
            (Action::History, "Tab", "履歴"),
            (Action::Threads, "Ctrl+T", "会話"),
            (Action::Send, "", "送信"),
            (Action::Newline, "", "改行"),
            (Action::Interrupt, "Esc", "中断"),
            (Action::Stop, "Ctrl+C", "停止"),
            (Action::Toggle, "Enter/Space", "開閉"),
            (Action::Original, "o", "原文"),
            (Action::Copy, "c", "コピー"),
            (Action::Code, "b", "コードをコピー"),
            (Action::CopyBody, "0", "本文全体"),
            (Action::Back, "Esc", "戻る"),
            (Action::SelectionBack, "F2/Esc", "戻る"),
            (Action::LongCopy, "会話の履歴で c", "長い回答のコピー"),
            (Action::Move, "^v", "選択"),
            (Action::NextPage, "n", "次page"),
            (Action::FirstPage, "p", "先頭再取得"),
            (Action::Fields, "v", "要点/内部項目"),
            (Action::Operations, "a", "操作"),
            (Action::Choose, "Enter", "選択"),
            (Action::Complete, "Tab", "補完"),
            (Action::NextField, "Tab", "次の項目"),
            (Action::Display, "Enter", "表示"),
            (Action::Execute, "Enter", "実行"),
            (Action::Submit, "Enter", "送信"),
            (Action::Refresh, "r", "再取得"),
            (Action::Rewind, "r", "巻き戻し"),
            (Action::Undo, "Alt+U", "元に戻す"),
        ];
        for (action, binding, label) in cases {
            assert_eq!(action.spec(), (binding, label), "{action:?}");
        }
        let mut bindings = Bindings::default();
        assert_eq!(
            Action::LongCopy.binding(
                bindings.language,
                &bindings.send_key,
                &bindings.newline_keys
            ),
            "History c"
        );
        bindings.language = shellboy_protocol::startup::UiLanguage::Ja;
        assert_eq!(
            Action::LongCopy.binding(
                bindings.language,
                &bindings.send_key,
                &bindings.newline_keys
            ),
            "会話の履歴で c"
        );
    }
    #[test]
    fn every_width_keeps_whole_actions_and_help_last() {
        for context in [
            Context::Empty,
            Context::Typing,
            Context::Running,
            Context::History,
            Context::HistoryRequest,
            Context::EmptyUndo,
            Context::Selection,
            Context::Original { next: true },
            Context::Popup,
            Context::Form(crate::key_hints::EnterVerb::Display),
            Context::Form(crate::key_hints::EnterVerb::Execute),
            Context::Form(crate::key_hints::EnterVerb::Send),
        ] {
            let cache = Cache::default();
            for width in 0..180 {
                let bindings = Bindings::default();
                let text = cache.text(
                    context,
                    width,
                    bindings.language,
                    &bindings.send_key,
                    &bindings.newline_keys,
                );
                assert!(text.width() <= usize::from(width));
                if width >= 2 {
                    assert!(text.ends_with("F1"), "{text}");
                }
                assert!(!text.contains('.'));
            }
        }
    }
    #[test]
    fn language_changes_invalidate_the_hint_cache() {
        let cache = Cache::default();
        let mut bindings = Bindings::default();
        assert!(
            cache
                .text(
                    Context::Typing,
                    120,
                    bindings.language,
                    &bindings.send_key,
                    &bindings.newline_keys
                )
                .contains("Send")
        );
        bindings.language = shellboy_protocol::startup::UiLanguage::Ja;
        assert!(
            cache
                .text(
                    Context::Typing,
                    120,
                    bindings.language,
                    &bindings.send_key,
                    &bindings.newline_keys
                )
                .contains("送信")
        );
        assert!(
            detail_footer_for(Context::Details, shellboy_protocol::startup::UiLanguage::En)
                .contains("Back")
        );
    }
    #[test]
    fn binding_changes_invalidate_but_clock_repaints_reuse_the_string() {
        let cache = Cache::default();
        let mut bindings = Bindings {
            language: shellboy_protocol::startup::UiLanguage::Ja,
            ..Default::default()
        };
        let pointer = cache
            .text(
                Context::Typing,
                120,
                bindings.language,
                &bindings.send_key,
                &bindings.newline_keys,
            )
            .as_ptr();
        assert_eq!(
            pointer,
            cache
                .text(
                    Context::Typing,
                    120,
                    bindings.language,
                    &bindings.send_key,
                    &bindings.newline_keys
                )
                .as_ptr()
        );
        bindings.send_key = "Ctrl+Enter".into();
        bindings.newline_keys = vec!["Enter".into()];
        let text = cache.text(
            Context::Typing,
            120,
            bindings.language,
            &bindings.send_key,
            &bindings.newline_keys,
        );
        assert!(text.contains("Ctrl+Enter 送信"));
        assert!(text.contains("Enter 改行"));
    }
    #[test]
    fn form_cache_tracks_catalogue_verb_and_never_uses_the_composer_send_binding() {
        use crate::key_hints::EnterVerb;
        let cache = Cache::default();
        let bindings = Bindings {
            language: shellboy_protocol::startup::UiLanguage::Ja,
            send_key: "Ctrl+Enter".into(),
            ..Default::default()
        };
        for (verb, expected) in [
            (EnterVerb::Display, "Enter 表示"),
            (EnterVerb::Execute, "Enter 実行"),
            (EnterVerb::Send, "Enter 送信"),
        ] {
            let context = Context::Form(verb);
            let text = cache.text(
                context,
                120,
                bindings.language,
                &bindings.send_key,
                &bindings.newline_keys,
            );
            assert!(text.contains(expected), "{text}");
            assert!(
                !text.contains("Ctrl+Enter"),
                "form Enter is independent of composer keys"
            );
            let pointer = text.as_ptr();
            drop(text);
            assert_eq!(
                pointer,
                cache
                    .text(
                        context,
                        120,
                        bindings.language,
                        &bindings.send_key,
                        &bindings.newline_keys
                    )
                    .as_ptr()
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod owner_tests {
    use super::super::{
        UiState,
        overlay::Overlay,
        test_host::{Facts, TestHost},
    };
    use super::*;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    fn ui() -> UiState<TestHost> {
        UiState::new(&Facts::default(), std::path::PathBuf::from("/"))
    }
    fn key(ui: &mut UiState<TestHost>, code: KeyCode) {
        ui.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }
    #[test]
    fn help_is_an_escape_route_without_discarding_the_underlying_detail() {
        let mut ui = ui();
        ui.details = Some(super::super::details::Details::new(ui.view(), false));
        assert_eq!(ui.hint_context(), Context::Details);
        key(&mut ui, KeyCode::F(1));
        assert_eq!(ui.top_overlay(), Some(Overlay::Help));
        assert!(ui.details.is_some());
        key(&mut ui, KeyCode::Esc);
        assert_eq!(ui.top_overlay(), Some(Overlay::Details));
        assert!(ui.details.is_some());
    }
    #[test]
    fn footer_never_overwrites_a_notice_even_in_history_focus() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut ui = ui();
        ui.active_view_mut().items.active = true;
        ui.input_notice = Some("synthetic failure");
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| super::super::draw(f, &mut ui)).unwrap();
        let buffer = terminal.backend().buffer();
        let last = (0..80)
            .map(|x| buffer[(x, 23)].symbol())
            .collect::<String>();
        assert!(last.contains("synthetic failure"), "{last}");
        assert!(!last.contains("コピー"), "{last}");
    }
    #[test]
    fn english_detail_footers_are_localized_in_every_detail_context() {
        for context in [
            Context::Details,
            Context::Fields,
            Context::Original { next: true },
            Context::Original { next: false },
            Context::OriginalPending,
        ] {
            let footer = detail_footer_for(context, shellboy_protocol::startup::UiLanguage::En);
            assert!(footer.contains("Back"), "{footer}");
            assert!(
                !footer
                    .chars()
                    .any(|ch| ('\u{3040}'..='\u{30ff}').contains(&ch)),
                "{footer}"
            );
        }
    }
    #[test]
    fn detail_pages_only_advertise_real_continuations() {
        assert!(
            !detail_footer_for(
                Context::Original { next: false },
                shellboy_protocol::startup::UiLanguage::Ja
            )
            .contains("n 次page")
        );
        assert!(
            detail_footer_for(
                Context::Original { next: true },
                shellboy_protocol::startup::UiLanguage::Ja
            )
            .contains("n 次page")
        );
        assert!(
            detail_footer_for(Context::Fields, shellboy_protocol::startup::UiLanguage::Ja)
                .contains("v 要点/内部項目")
        );
        assert!(
            !detail_footer_for(
                Context::OriginalPending,
                shellboy_protocol::startup::UiLanguage::Ja
            )
            .contains("c コピー")
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod readonly_tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    #[test]
    fn readonly_case_normalization_never_rewrites_control_or_alt_chords() {
        for letter in ['O', 'C', 'N', 'P', 'V', 'A', 'R'] {
            assert_eq!(
                readonly_key(KeyEvent::new(KeyCode::Char(letter), KeyModifiers::SHIFT)).code,
                KeyCode::Char(letter.to_ascii_lowercase())
            );
            for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
                let key = KeyEvent::new(KeyCode::Char(letter), modifiers | KeyModifiers::SHIFT);
                assert_eq!(readonly_key(key), key);
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod selection_tests {
    use super::*;
    #[test]
    fn selection_tip_does_not_toggle_an_existing_history_focus_back_to_composer() {
        let cache = Cache::default();
        let bindings = Bindings {
            language: shellboy_protocol::startup::UiLanguage::Ja,
            ..Default::default()
        };
        let text = cache.text(
            Context::Selection,
            100,
            bindings.language,
            &bindings.send_key,
            &bindings.newline_keys,
        );
        assert!(text.contains("F2/Esc 戻る"));
        assert!(text.contains("会話の履歴で c"));
        assert!(!text.contains("Tab"));
    }
}
