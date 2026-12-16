use crate::draft_editor::{DraftEditing, MARKER};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_protocol::draft::{DraftSnapshot, UiAttachment};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{
        UiState,
        test_host::{Facts, TestHost},
    };
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    fn attachment(id: &str, position: Option<usize>) -> UiAttachment {
        UiAttachment {
            id: id.into(),
            path: Some(format!("/{id}.png").into()),
            kind: "image".into(),
            state: "active".into(),
            position,
        }
    }
    #[test]
    fn clipboard_paste_survives_switch_under_body_pressure() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        let key = ui.active.clone();
        let refused = ui.slash("/paste-image").pop().unwrap();
        let action = ui.slash("/paste-image").pop().unwrap();
        let UiAction::PasteImage {
            pin,
            draft_id,
            revision,
            ..
        } = action
        else {
            panic!("expected clipboard paste");
        };
        ui.config.body_cache_bytes = 0;
        ui.new_chat();
        drop(refused);
        ui.trim_bodies();
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin,
            draft_id,
            revision,
            attachment: Some(attachment("captured", Some(0))),
        });
        ui.select_thread(format!("draft:{key}"));
        assert_eq!(ui.view().draft.attachments[0].id, "captured");
        assert!(ui.take_deferred_actions().iter().any(|action| matches!(action, UiAction::ClipboardDecision { attachment_id, accepted: true, .. } if attachment_id == "captured")));
    }
    #[test]
    fn dropping_last_queued_paste_releases_empty_draft() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        let original = ui.active.clone();
        let target = format!("draft:{original}");
        let queued = ui.slash("/image").pop().unwrap();
        ui.config.body_cache_bytes = 0;
        ui.new_chat();
        ui.trim_bodies();
        let actions = ui.select_thread(target.clone());
        assert!(
            actions.iter().any(
                |a| matches!(a, UiAction::ActivateDraft { draft_id } if draft_id == &original)
            )
        );
        ui.new_chat();
        drop(queued);
        ui.trim_bodies();
        let actions = ui.select_thread(target);
        assert!(
            !actions.iter().any(
                |a| matches!(a, UiAction::ActivateDraft { draft_id } if draft_id == &original)
            )
        );
    }
    #[test]
    fn collapsed_paste_cursor_skips_hidden_graphemes_and_editing_is_atomic() {
        fn folded() -> DraftSnapshot {
            let mut draft = DraftSnapshot::default();
            draft.insert_text("前", false, None);
            draft.insert_text("日👨‍👩‍👧‍👦\n中e\u{301}\n後", true, Some(1));
            draft.insert_text("末", false, None);
            draft
        }
        let mut draft = folded();
        let (start, end) = (draft.folds[0].start, draft.folds[0].end);
        let original = draft.text.clone();
        draft.cursor = end;
        for (key, expected) in [
            (KeyCode::Left, start),
            (KeyCode::Right, end),
            (KeyCode::Home, start),
            (KeyCode::End, end),
            (KeyCode::Up, start),
            (KeyCode::Down, end),
        ] {
            draft.move_cursor(key);
            assert_eq!(draft.cursor, expected, "{key:?}");
        }
        assert_eq!(draft.text, original);
        draft.cursor = start + "日".len(); // A restored cursor inside a collapsed block.
        draft.insert_text("追加", false, None);
        assert_eq!(&draft.text[end..], "追加末");
        assert_eq!(draft.folds[0].end, end);
        for backwards in [false, true] {
            let mut draft = folded();
            draft.cursor = if backwards { end } else { start };
            draft.delete_at_cursor(backwards);
            assert_eq!(draft.text, "前末");
            assert!(draft.folds.is_empty());
            assert_eq!(draft.cursor, start);
        }
        let mut draft = folded();
        draft.folds[0].expanded = true;
        draft.cursor = end;
        draft.move_cursor(KeyCode::Left);
        assert_eq!(draft.cursor, end - "後".len());
        draft.delete_at_cursor(false);
        assert_eq!(&draft.text[start..], "日👨‍👩‍👧‍👦\n中e\u{301}\n末");
    }
    #[test]
    fn deleting_fold_preserves_attachment_offsets_and_actual_send_text() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.insert("前", false);
        ui.insert(&"日本語\n".repeat(50), true);
        let fold = ui.view().draft.folds[0].clone();
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin: Default::default(),
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            attachment: Some(attachment("after", Some(fold.end))),
        });
        ui.view_mut().draft.cursor = fold.start;
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Delete,
            KeyModifiers::NONE,
        )));
        let draft = &ui.view().draft;
        assert_eq!(draft.text, format!("前{MARKER}"));
        assert_eq!(draft.attachments[0].position, Some("前".len()));
        assert!(ui.take_deferred_actions().iter().any(|action| matches!(action, UiAction::DraftAttachments {attachment_ids,..} if attachment_ids == &["after".to_owned()])));
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert!(actions.iter().any(|action| matches!(action, UiAction::Send{text,attachments,..} if text == &format!("前{MARKER}") && attachments[0].id == "after")));
    }
    #[test]
    fn unicode_edits_move_chips_and_backspace_removes_the_reference_with_its_marker() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.insert("前後", false);
        ui.view_mut().draft.cursor = "前".len();
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin: Default::default(),
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            attachment: Some(attachment("a", Some(3))),
        });
        ui.insert("中", false);
        assert_eq!(ui.view().draft.text, format!("前{MARKER}中後"));
        ui.view_mut().draft.cursor = 0;
        ui.insert("頭", true);
        assert_eq!(ui.view().draft.attachments[0].position, Some(6));
        let (display, _) = crate::ui::draft_display(&ui.view().draft);
        assert!(display.contains("頭前[Image: a.png]中後"));
        ui.view_mut().draft.cursor = 9;
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Backspace,
            KeyModifiers::NONE,
        )));
        assert_eq!(ui.view().draft.text, "頭前中後");
        assert!(ui.view().draft.attachments.is_empty());
        assert!(ui.take_deferred_actions().iter().any(|a|matches!(a,UiAction::DraftAttachments{attachment_ids,..}if attachment_ids.is_empty())));
    }
    #[test]
    fn rejected_send_retains_ordered_snapshot_and_restore_does_not_use_edited_positions() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.insert("前後", false);
        ui.view_mut().draft.cursor = 3;
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin: Default::default(),
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            attachment: Some(attachment("a", Some(3))),
        });
        let snapshot = ui.view().draft.clone();
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert!(matches!(actions.first(), Some(UiAction::Send { .. })));
        ui.action_rejected(&actions[0]);
        let mut restored = ui.view().draft.clone();
        assert!(restored.revision > snapshot.revision);
        restored.revision = snapshot.revision;
        assert_eq!(restored, snapshot);
        ui.insert("編集", false);
        ui.slash(&format!("/restore {}", snapshot.revision));
        let restored = &ui.view().draft;
        assert_eq!(restored.text, snapshot.text);
        assert_eq!(restored.attachments, snapshot.attachments);
    }
    #[test]
    fn slash_operations_keep_owned_chips_and_rejection_restores_original_positions() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), std::env::temp_dir());
        ui.select_thread("thread".into());
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin: Default::default(),
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            attachment: Some(attachment("a", Some(0))),
        });
        ui.insert("/attachments", false);
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert_eq!(ui.view().draft.text, MARKER);
        assert_eq!(ui.view().draft.attachments[0].position, Some(0));
        assert!(ui.management.is_some());
        ui.invalidate_management();
        ui.insert("/compact", false);
        let original = ui.view().draft.clone();
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert!(matches!(
            actions.first(),
            Some(UiAction::SubmittedCommand { .. })
        ));
        assert_eq!(ui.view().draft.text, MARKER);
        ui.action_rejected(&actions[0]);
        let mut recovered = ui.view().draft.clone();
        assert!(recovered.revision > original.revision);
        recovered.revision = original.revision;
        assert_eq!(recovered, original);
        ui.view_mut().draft.text = MARKER.into();
        ui.view_mut().draft.cursor = MARKER.len();
        ui.insert("/detach a", false);
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        assert!(ui.view().draft.attachments.is_empty());
        assert!(ui.view().draft.text.is_empty());
    }
}
