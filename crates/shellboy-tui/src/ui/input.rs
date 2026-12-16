use crate::composer::{display, measure, visible};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use ratatui::style::Modifier;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_protocol::{
    draft::{self, DraftSnapshot},
    startup::UiLanguage,
};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn hints(
    config: &super::test_host::Facts,
    phase: Option<shellboy_protocol::activity::ActivityPhase>,
    folded: bool,
) -> (String, String) {
    use shellboy_protocol::activity::ActivityPhase;
    let action = match phase {
        Some(ActivityPhase::Recovery) => "新しい指示で再開",
        Some(ActivityPhase::Stopping) => "保留送信",
        Some(phase) if phase.is_active() => "追加指示（次の区切り）",
        _ => "送信",
    };
    let mut primary = format!("{} {action}", config.send_key);
    if action == "送信"
        && let Some(newline) = config.newline_keys.first()
    {
        primary.push_str(&format!(
            "{}{newline} 改行",
            crate::ui::text_width::glyphs::separator()
        ));
    }
    let mut secondary = Vec::new();
    if phase.is_some_and(shellboy_protocol::activity::ActivityPhase::is_active) {
        secondary.push("Ctrl+C 中断");
        if phase == Some(ActivityPhase::Tools) {
            secondary.push("Ctrl+B 背景化");
        }
    }
    if !config.send_key.eq_ignore_ascii_case("Ctrl+U")
        && !config
            .newline_keys
            .iter()
            .any(|key| key.eq_ignore_ascii_case("Ctrl+U"))
    {
        secondary.push("Ctrl+U 消去");
    }
    if folded {
        secondary.push("/paste 番号 show|edit|remove");
    }
    (
        primary,
        secondary.join(crate::ui::text_width::glyphs::separator()),
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{
        UiState,
        test_host::{Facts, TestHost},
    };
    use crate::ui_update::ReceiptStatus;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend, style::Color};
    use shellboy_protocol::activity::ActivityPhase;
    use shellboy_protocol::draft::{EditRequestTarget, UiAttachment};
    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }
    #[test]
    fn measured_width_preserves_user_content_and_drives_cursor() {
        let text = "A\u{00b7}\u{2192}👩\u{200d}💻";
        for measured in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(measured);
            let draft = DraftSnapshot {
                text: text.into(),
                cursor: text.len(),
                ..Default::default()
            };
            let display = display(&draft, UiLanguage::En);
            assert_eq!(display.text, text);
            assert_eq!(visible(&display, 120, 0, 1)[0].to_string(), text);
            assert_eq!(
                measure(text, text.len(), 120).cursor,
                (crate::ui::text_width::UnicodeWidthStr::width(text), 0)
            );
            for line in visible(&display, 4, 0, 20) {
                assert!(
                    line.width() <= 4,
                    "wrapped input overflows under {measured:?}"
                );
            }
            assert_eq!(draft.text, text);
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn character_wrap_matches_visible_words_unicode_caret_and_large_scroll_without_a_full_buffer() {
        let projected = display(
            &DraftSnapshot {
                text: "abcde fgh".into(),
                cursor: 6,
                ..Default::default()
            },
            UiLanguage::En,
        );
        let metrics = measure(&projected.text, projected.cursor, 8);
        assert_eq!(metrics.cursor, (6, 0));
        let lines = visible(&projected, 8, 0, 3);
        assert_eq!(lines[0].to_string(), "abcde fg");
        assert_eq!(lines[1].to_string(), "h");
        for (text, cursor, width, expected) in [
            ("ab\n", 3, 2, (0, 1)),
            ("a\r\nb", 3, 8, (0, 1)),
            ("ab", 2, 2, (0, 1)),
            ("a😀", 1, 2, (0, 1)),
            ("日e\u{301}😀", "日e\u{301}".len(), 20, (3, 0)),
            ("日本", 6, 3, (2, 1)),
        ] {
            assert_eq!(measure(text, cursor, width).cursor, expected, "{text:?}");
        }
        let projected = display(
            &DraftSnapshot {
                text: format!("{}LAST", "\n".repeat(70_000)),
                cursor: 70_004,
                ..Default::default()
            },
            UiLanguage::En,
        );
        let metrics = measure(&projected.text, projected.cursor, 20);
        assert_eq!(metrics.cursor, (4, 70_000));
        assert_eq!(metrics.rows, 70_001);
        let lines = visible(&projected, 20, 69_998, 3);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2].to_string(), "LAST");
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.insert("abcde fgh", false);
        ui.view_mut().draft.cursor = 6;
        let mut terminal = Terminal::new(TestBackend::new(10, 24)).unwrap();
        terminal
            .draw(|frame| crate::ui::draw(frame, &mut ui))
            .unwrap();
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!(
            terminal.backend().buffer()[(cursor.x, cursor.y)].symbol(),
            "f",
            "OS cursor is on the same rendered glyph"
        );
    }
    #[test]
    fn folded_paste_uses_projected_height_and_typed_chip_style_without_changing_send_text() {
        let config = Facts {
            language: UiLanguage::Ja,
            ..Default::default()
        };
        let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
        // This assertion exercises the rich palette deliberately. The host may
        // set NO_COLOR/TERM=dumb; never mutate process-wide environment in tests.
        let palette = super::super::theme::Palette::from_capabilities(
            shellboy_protocol::startup::PaletteMode::Dark,
            false,
            true,
        );
        ui.palette = palette;
        ui.view_mut().palette = palette;
        let original = "source line 日本語\n".repeat(40);
        ui.insert(&original, true);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| crate::ui::draw(frame, &mut ui))
            .unwrap();
        assert_eq!(
            ui.view().navigation.scroll.area.unwrap().height,
            16,
            "three-row folded input leaves room for both empty region headings"
        );
        let chip = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .find(|cell| cell.symbol() == "貼")
            .unwrap();
        assert_eq!(chip.fg, Color::Cyan);
        assert!(chip.modifier.contains(Modifier::BOLD));
        assert_eq!(ui.view().draft.text, original);
        ui.view_mut().draft.folds[0].expanded = true;
        terminal
            .draw(|frame| crate::ui::draw(frame, &mut ui))
            .unwrap();
        assert_eq!(
            ui.view().navigation.scroll.area.unwrap().height,
            13,
            "expanded input keeps its quarter-screen cap beside both empty headings"
        );
        let actions = ui.event(key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            actions
                .iter()
                .any(|action| matches!(action,UiAction::Send{text,..} if text==&original))
        );
        for (width, height) in [(8, 5), (20, 10), (60, 20), (120, 40)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| crate::ui::draw(frame, &mut ui))
                .unwrap();
        }
    }
    #[test]
    fn clear_keeps_accepted_snapshots_and_rejects_late_receipts_while_custom_bindings_win() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.insert("original request", false);
        let revision = ui.view().draft.revision;
        ui.event(key(KeyCode::Enter, KeyModifiers::NONE));
        let draft_id = ui.view().draft.draft_id.clone();
        ui.insert("\nnew draft\n".repeat(6).as_str(), true);
        ui.view_mut().draft.attachments.push(UiAttachment {
            id: "local".into(),
            path: Some("kept-external-file".into()),
            kind: "file".into(),
            state: "ready".into(),
            position: None,
        });
        ui.view_mut().draft.edit = Some(EditRequestTarget {
            thread_id: "source".into(),
            node_id: "node".into(),
            run_id: None,
        });
        ui.event(key(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(ui.view().draft.text.is_empty());
        assert!(ui.view().draft.attachments.is_empty());
        assert!(ui.view().draft.folds.is_empty());
        assert!(ui.view().draft.edit.is_none());
        assert_eq!(ui.view().draft.cursor, 0);
        assert!(!ui.view().draft.literal_paste);
        assert!(ui.view().draft.revision > revision);
        assert_eq!(
            ui.view().pending[&revision].snapshot.text,
            "original request"
        );
        assert!(ui.take_deferred_actions().iter().any(|action|matches!(action,UiAction::DraftAttachments{attachment_ids,..} if attachment_ids.is_empty())));
        ui.apply(UiUpdate::Receipt {
            draft_id,
            revision,
            thread_id: None,
            status: ReceiptStatus::Failed,
            message: Some("late refusal".into()),
        });
        assert!(
            ui.view().draft.text.is_empty(),
            "a late receipt cannot restore cleared input"
        );
        let config = Facts {
            send_key: "Ctrl+U".into(),
            ..Default::default()
        };
        let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
        ui.insert("configured send", false);
        assert!(
            ui.event(key(KeyCode::Char('u'), KeyModifiers::CONTROL))
                .iter()
                .any(|action| matches!(action,UiAction::Send{text,..} if text=="configured send"))
        );
        assert!(!hints(&config, None, false).1.contains("Ctrl+U 消去"));
        let config = Facts::default();
        assert!(
            hints(&config, Some(ActivityPhase::Receiving), false)
                .0
                .contains("追加指示（次の区切り）")
        );
        assert!(
            hints(&config, Some(ActivityPhase::Recovery), false)
                .0
                .contains("新しい指示で再開")
        );
        assert!(
            hints(&config, Some(ActivityPhase::Stopping), false)
                .0
                .contains("保留送信")
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod language_tests {
    use super::*;
    use crate::ui::text_width::UnicodeWidthStr;
    use crate::ui::{
        UiState,
        test_host::{Facts, TestHost},
    };
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_protocol::draft::{PasteFold, UiAttachment};

    fn composer(ui: &mut UiState<TestHost>) {
        ui.insert(&"pasted\n".repeat(40), true);
        let draft = &mut ui.view_mut().draft;
        let position = draft.text.len();
        draft.text.push_str(draft::MARKER);
        draft.cursor = draft.text.len();
        draft.attachments.push(UiAttachment {
            id: "attachment-id".into(),
            path: Some("picture.png".into()),
            kind: "image".into(),
            state: "ready".into(),
            position: Some(position),
        });
    }
    #[test]
    fn composer_screen_is_registered_in_both_languages() {
        crate::ui::i18n::verify_screen(composer, |language| match language {
            UiLanguage::En => &["Paste 1", "40 lines/280 chars", "Image: picture.png"],
            UiLanguage::Ja => &["貼付け1", "40行/280字", "画像: picture.png"],
        });
    }
    #[test]
    fn paste_chip_uses_measured_separator_and_keeps_raw_draft() {
        let raw = "user | · → │ data";
        for observed in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(observed);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let text = format!("A{raw}Z");
                let draft = DraftSnapshot {
                    text: text.clone(),
                    cursor: 1 + raw.len(),
                    folds: vec![PasteFold {
                        id: 7,
                        start: 1,
                        end: 1 + raw.len(),
                        expanded: false,
                    }],
                    ..Default::default()
                };
                let projected = display(&draft, language);
                assert_eq!(draft.text, text);
                assert!(
                    projected
                        .text
                        .contains(crate::ui::text_width::glyphs::separator()),
                    "{}",
                    projected.text
                );
                assert!(projected.text.starts_with('A') && projected.text.ends_with('Z'));
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn localized_chips_project_the_same_source_caret_without_mutating_draft_or_send() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            for observed in [Some(1), Some(2), None] {
                crate::ui::text_width::set_terminal_width(observed);
                let raw = "日本語·👩‍💻\n".repeat(40);
                let text = format!("A{raw}Z{}", draft::MARKER);
                let mut draft = DraftSnapshot {
                    text,
                    cursor: 1 + raw.len(),
                    folds: vec![PasteFold {
                        id: 1,
                        start: 1,
                        end: 1 + raw.len(),
                        expanded: false,
                    }],
                    attachments: vec![UiAttachment {
                        id: "raw-id".into(),
                        path: Some("原文·👩‍💻.png".into()),
                        kind: "image".into(),
                        state: "raw-state".into(),
                        position: Some(2 + raw.len()),
                    }],
                    ..Default::default()
                };
                let before = serde_json::to_value(&draft).unwrap();
                let projection = display(&draft, language);
                assert!(projection.text[projection.cursor..].starts_with('Z'));
                assert!(projection.text.contains("原文·👩‍💻.png"));
                assert!(!projection.text.contains(&raw));
                for width in [80, 120] {
                    let metrics = measure(&projection.text, projection.cursor, width);
                    let visible = visible(&projection, width, 0, metrics.rows as u16);
                    let (x, y) = metrics.cursor;
                    let line = visible[y].to_string();
                    let before_z = line.split('Z').next().unwrap();
                    assert_eq!(before_z.width(), x);
                }
                assert_eq!(serde_json::to_value(&draft).unwrap(), before);
                let config = Facts {
                    language,
                    ..Default::default()
                };
                let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
                assert!(crate::ui::valid_draft::<TestHost>(&draft));
                draft.cursor = draft.text.len();
                ui.view_mut().draft = draft.clone();
                let actions = ui.event(Event::Key(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::NONE,
                )));
                assert!(actions.iter().any(|action| matches!(action, UiAction::Send { text, attachments, .. } if text == &draft.text && attachments == &draft.attachments)));
            }
        }
        crate::ui::text_width::set_terminal_width(None);
    }
}
