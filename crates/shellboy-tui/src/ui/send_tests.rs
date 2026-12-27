use super::*;
use crate::queue_model::{PendingMessage, PendingMessages, ReplyTarget, SubmittedMessage};
use crate::ui::test_host::{Facts, TestError, TestHost};
use crate::ui_action::UiAction;
use crate::ui_update::ReceiptStatus;
use crate::ui_update::UiUpdate;
use ratatui::{Terminal, backend::TestBackend};

fn ui() -> UiState<TestHost> {
    ui_in(shellboy_protocol::startup::UiLanguage::En)
}
fn ui_in(language: shellboy_protocol::startup::UiLanguage) -> UiState<TestHost> {
    let config = Facts {
        language,
        ..Default::default()
    };
    let mut ui = UiState::<TestHost>::new(&config, std::env::temp_dir());
    ui.apply(UiUpdate::Initialize {
        cwd: std::env::temp_dir(),
    });
    ui
}
fn send(
    ui: &mut UiState<TestHost>,
    text: &str,
) -> (String, u64, UiAction<std::convert::Infallible>) {
    ui.insert(text, false);
    let key = (ui.view().draft.draft_id.clone(), ui.view().draft.revision);
    let action = ui.submit().remove(0);
    assert!(matches!(action, UiAction::Send { .. }));
    (key.0, key.1, action)
}
fn receipt(ui: &mut UiState<TestHost>, id: &str, revision: u64, status: ReceiptStatus) {
    ui.apply(UiUpdate::Receipt {
        draft_id: id.into(),
        revision,
        thread_id: Some("t".into()),
        status,
        message: None,
    });
}
fn source(ui: &mut UiState<TestHost>, id: &str, revision: u64, node: &str) {
    ui.apply(UiUpdate::ReceiptSource {
        draft_id: id.into(),
        revision,
        node_id: node.into(),
    });
}
fn history(ui: &mut UiState<TestHost>, node: &str, revision: u64) {
    ui.apply(UiUpdate::History {
        pending: Default::default(),
        read_revision: revision,
        thread_id: "t".into(),
        generation: ui.view().generation,
        nodes: vec![UiNode {
            node_id: node.into(),
            role: "user".into(),
            text: "saved request".into(),
            ..Default::default()
        }],
        before_cursor: None,
        append: false,
        first_ordinal: 0,
        selection_revision: revision,
        total_nodes: 1,
    });
}
fn saved(
    ui: &mut UiState<TestHost>,
    id: &str,
    revision: u64,
    node: &str,
    read_revision: u64,
    admitted: bool,
) {
    let pending = PendingMessages {
        awaiting_replies: Vec::new(),
        items: if admitted {
            vec![]
        } else {
            vec![PendingMessage {
                held_by: None,
                sender_kind: shellboy_protocol::sender::SenderKind::Human,
                completion_scheduled: false,
                expect_reply: false,
                message_id: node.into(),
                operation_id: "operation".into(),
                sender_thread: None,
                created_at: "2026-10-30T00:00:00Z".into(),
                held: false,
                uncertain: false,
                excerpt: "saved request".into(),
                excerpt_truncated: false,
                attachment_count: 0,
            }]
        },
        total: u64::from(!admitted),
        submitted: vec![SubmittedMessage {
            operation_id: "operation".into(),
            source_draft_id: id.into(),
            revision,
            message_id: node.into(),
        }],
    };
    let generation = ui.view().generation;
    let history = UiUpdate::History {
        thread_id: "t".into(),
        generation,
        nodes: if admitted {
            vec![UiNode {
                node_id: node.into(),
                role: "user".into(),
                text: "saved request".into(),
                ..Default::default()
            }]
        } else {
            vec![]
        },
        pending,
        read_revision,
        before_cursor: None,
        append: false,
        first_ordinal: 0,
        selection_revision: u64::from(admitted),
        total_nodes: u64::from(admitted),
    };
    ui.apply(UiUpdate::SavedMessage {
        draft_id: id.into(),
        revision,
        generation,
        thread_id: "t".into(),
        status: ReceiptStatus::Accepted,
        history: Box::new(history),
    });
}
fn footer(ui: &UiState<TestHost>) -> String {
    footer_at(ui, 100)
}
fn footer_at(ui: &UiState<TestHost>, width: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, 2)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            draw_status(frame, area, ui)
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..2 {
        let mut x = 0;
        while x < width {
            let symbol = buffer[(x, y)].symbol();
            text.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        text.push('\n');
    }
    text
}
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn preparing(ui: &mut UiState<TestHost>) {
    ui.apply(UiUpdate::Activity {
        thread_id: "t".into(),
        generation: ui.view().generation,
        epoch: 1,
        snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            phase: shellboy_protocol::activity::ActivityPhase::Preparing,
            run_id: Some("r".into()),
            turn_id: Some("u".into()),
            turn_in_progress: true,
            ..Default::default()
        },
        observed_at: crate::test_clock::std_now(),
    });
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn capacity_wait_keeps_the_existing_accepting_status() {
    let mut ui = ui_in(shellboy_protocol::startup::UiLanguage::Ja);
    let (_, revision, _) = send(&mut ui, "waiting for receipt capacity");
    let start = crate::test_clock::std_now();
    for seconds in [0, 5, 30] {
        ui.animation_tick(start + std::time::Duration::from_secs(seconds));
        assert_eq!(
            ui.view().pending[&revision].status,
            ReceiptStatus::Accepting
        );
        assert!(footer(&ui).contains("送信受付中"));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn enter_draws_and_animates_before_frontend_then_hands_off_only_after_matching_history() {
    let mut ui = ui_in(shellboy_protocol::startup::UiLanguage::Ja);
    let (id, rev, _) = send(&mut ui, "first request");
    assert!(ui.dirty);
    assert!(footer(&ui).contains("送信受付中"));
    assert!(!footer(&ui).contains("入力できます"));
    ui.dirty = false;
    ui.animation_tick(crate::test_clock::std_now());
    assert!(
        ui.dirty,
        "local send uses the existing animation clock before a Run exists"
    );
    ui.apply(UiUpdate::SendOperation {
        draft_id: id.clone(),
        revision: rev,
        operation_id: "operation".into(),
    });
    saved(&mut ui, &id, rev, "m1", 1, false);
    preparing(&mut ui);
    assert!(footer(&ui).contains("準備中"));
    assert!(!footer(&ui).contains("保存済み・取得中"));
    assert!(
        ui.view().pending.is_empty(),
        "the DB projection owns committed input"
    );
    assert_eq!(ui.view().pending_messages.items[0].message_id, "m1");
    assert!(
        ui.view().nodes().is_empty(),
        "queued input has not entered the selected path"
    );
    source(&mut ui, &id, rev, "m1");
    receipt(&mut ui, &id, rev, ReceiptStatus::Accepting);
    assert!(
        ui.view().pending.is_empty(),
        "late progress/source replies cannot recreate local copies"
    );
    history(&mut ui, "m1", 2);
    assert_eq!(ui.view().nodes()[0].node_id, "m1");
    assert_eq!(
        ui.view().pending_messages.total,
        0,
        "one paired snapshot moves input out of the queue"
    );
    assert!(footer(&ui).contains("準備中"));
    history(&mut ui, "another-page", 3);
    assert!(
        ui.view().sending().is_none(),
        "scroll/cache changes cannot recreate a local saved-message clock"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn fast_completion_and_history_before_source_do_not_drop_the_message_binding() {
    let mut ui = ui();
    let (id, rev, _) = send(&mut ui, "fast");
    saved(&mut ui, &id, rev, "m", 1, true);
    assert!(
        ui.view().pending.is_empty(),
        "saved history carries the immutable message binding before a source callback"
    );
    assert_eq!(ui.view().nodes()[0].node_id, "m");
    assert_eq!(ui.view().pending_messages.total, 0);
    receipt(&mut ui, &id, rev, ReceiptStatus::Completed);
    history(&mut ui, "stale-page", 0);
    source(&mut ui, &id, rev, "m");
    assert_eq!(
        ui.view().nodes()[0].node_id,
        "m",
        "an older history page must not replace the paired commit"
    );
    assert!(ui.view().pending.is_empty());
    assert!(ui.view().sending().is_none());
    assert!(!footer(&ui).contains("保存済み・取得中"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn sends_keep_separate_revisions_and_failed_admission_stops_motion_without_clearing_input() {
    let mut ui = ui();
    let (id, first, _) = send(&mut ui, "first");
    receipt(&mut ui, &id, first, ReceiptStatus::Accepted);
    ui.apply(UiUpdate::History {
        thread_id: ui.view().thread_id.clone().unwrap(),
        generation: ui.view().generation,
        pending: Default::default(),
        read_revision: 1,
        nodes: vec![],
        before_cursor: None,
        append: false,
        first_ordinal: 0,
        selection_revision: 0,
        total_nodes: 0,
    });
    let (_, second, action) = send(&mut ui, "second");
    assert_ne!(first, second);
    assert_eq!(ui.view().sending().unwrap().1, 2);
    source(&mut ui, &id, first, "m1");
    history(&mut ui, "m1", 1);
    assert_eq!(ui.view().sending().unwrap().1, 1);
    assert_eq!(ui.view().pending[&second].status, ReceiptStatus::Accepting);
    ui.action_rejected(&action);
    assert!(ui.view().sending().is_none());
    assert_eq!(ui.view().draft.text, "second");
    assert_eq!(ui.view().pending[&second].status, ReceiptStatus::Failed);
    let (_, third, _) = send(&mut ui, " again");
    assert!(
        third > second,
        "explicit retry/new send is a separate UI request"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn switching_threads_does_not_show_another_threads_pending_send() {
    let mut ui = ui();
    let (id, rev, _) = send(&mut ui, "first");
    ui.new_chat();
    assert!(ui.view().sending().is_none());
    receipt(&mut ui, &id, rev, ReceiptStatus::Accepted);
    assert!(ui.view().sending().is_none());
    assert!(!footer(&ui).contains("表示待ち"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn older_completed_sends_outside_the_history_window_do_not_leave_stale_progress() {
    let mut ui = ui();
    let (id, first, _) = send(&mut ui, "first");
    receipt(&mut ui, &id, first, ReceiptStatus::Accepted);
    source(&mut ui, &id, first, "m1");
    ui.apply(UiUpdate::History {
        thread_id: ui.view().thread_id.clone().unwrap(),
        generation: ui.view().generation,
        pending: Default::default(),
        read_revision: 1,
        nodes: vec![],
        before_cursor: None,
        append: false,
        first_ordinal: 0,
        selection_revision: 0,
        total_nodes: 0,
    });
    let (_, second, _) = send(&mut ui, "second");
    receipt(&mut ui, &id, second, ReceiptStatus::Accepted);
    source(&mut ui, &id, second, "m2");
    history(&mut ui, "m2", 1);
    receipt(&mut ui, &id, first, ReceiptStatus::Completed);
    receipt(&mut ui, &id, second, ReceiptStatus::Completed);
    assert!(ui.view().sending().is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn completed_send_with_a_bound_source_outside_the_history_window_is_no_longer_busy() {
    let mut ui = ui();
    let (id, rev, _) = send(&mut ui, "request outside the current window");
    receipt(&mut ui, &id, rev, ReceiptStatus::Accepted);
    source(&mut ui, &id, rev, "m1");
    history(&mut ui, "later-tool-output", 1);
    receipt(&mut ui, &id, rev, ReceiptStatus::Completed);
    assert!(ui.view().sending().is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn recovery_stays_static_when_a_new_send_is_pending() {
    let mut ui = ui_in(shellboy_protocol::startup::UiLanguage::Ja);
    let _ = send(&mut ui, "resume request");
    ui.active_view_mut().activity.snapshot = Some(crate::activity_model::ActivitySnapshot::<
        crate::ui::test_host::FilterFacts,
    > {
        phase: shellboy_protocol::activity::ActivityPhase::Recovery,
        ..Default::default()
    });
    assert!(footer(&ui).contains("復旧待ち"));
    assert!(footer(&ui).contains("送信受付中"));
    ui.animation_tick(crate::test_clock::std_now());
    ui.dirty = false;
    ui.animation_tick(crate::test_clock::std_now() + std::time::Duration::from_secs(1));
    assert!(
        !ui.dirty,
        "a pending send does not animate a static critical phase"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn terminal_admission_is_not_answered_or_cancelled_and_keeps_late_source_binding() {
    let mut ui = ui();
    let (id, rev, _) = send(&mut ui, "interrupted after admission");
    receipt(&mut ui, &id, rev, ReceiptStatus::Accepted);
    receipt(&mut ui, &id, rev, ReceiptStatus::Applied);
    assert!(ui.view().status.contains("Applied to conversation"));
    assert!(!ui.view().status.contains("完了"));
    assert!(!ui.view().status.contains("取消"));
    assert!(!ui.view().status.contains("/restore"));
    assert!(ui.view().sending().is_none());
    assert!(ui.view().pending.contains_key(&rev));
    receipt(&mut ui, &id, rev, ReceiptStatus::Cancelled);
    assert_eq!(ui.view().pending[&rev].status, ReceiptStatus::Applied);
    source(&mut ui, &id, rev, "original-message");
    assert!(!ui.view().pending.contains_key(&rev));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn send_progress_does_not_become_a_stale_operation_notice() {
    let mut ui = ui_in(shellboy_protocol::startup::UiLanguage::Ja);
    ui.insert("synthetic request", false);
    let id = ui.view().draft.draft_id.clone();
    let revision = ui.view().draft.revision;
    let actions = ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, UiAction::Send { .. }))
    );
    assert!(ui.view().operation_notice.is_none());
    assert!(footer(&ui).contains("送信受付中"));
    receipt(&mut ui, &id, revision, ReceiptStatus::Accepted);
    source(&mut ui, &id, revision, "m1");
    history(&mut ui, "m1", 1);
    receipt(&mut ui, &id, revision, ReceiptStatus::Completed);
    let generation = ui.view().generation;
    ui.apply(UiUpdate::Activity {
        thread_id: "t".into(),
        generation,
        epoch: 1,
        observed_at: crate::test_clock::std_now(),
        snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            phase: shellboy_protocol::activity::ActivityPhase::Completed,
            ..Default::default()
        },
    });
    ui.event(Event::Key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)));
    assert!(
        ui.view().operation_notice.is_none(),
        "navigation cannot announce an old receipt again"
    );
    assert!(!footer(&ui).contains("送信要求を受け付け中"));
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn history_failure_remains_visible_in_quiet_footer() {
    let mut ui = ui();
    ui.select_thread("t".into());
    let generation = ui.view().generation;
    ui.apply(UiUpdate::LoadFailed {
        thread_id: "t".into(),
        generation,
        view_revision: None,
        history_ticket: None,
        message: "synthetic history read failed".into(),
    });
    assert_eq!(
        ui.view().operation_notice.as_ref().unwrap().kind,
        history_interaction::NoticeKind::Failure
    );
    assert!(footer(&ui).contains("synthetic history read failed"));
    ui.apply(UiUpdate::Status {
        thread_id: Some("t".into()),
        text: "background status".into(),
    });
    assert!(footer(&ui).contains("synthetic history read failed"));
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
#[allow(
    clippy::disallowed_types,
    reason = "Supplies snapshot and animation frame times during synchronous UI action reduction"
)]
fn unknown_activity_is_not_displayed_as_known_idle() {
    let mut ui = ui_in(shellboy_protocol::startup::UiLanguage::Ja);
    ui.select_thread("t".into());
    assert!(footer(&ui).contains("状態を確認中"));
    assert!(!footer(&ui).contains("入力できます"));
    let generation = ui.view().generation;
    ui.apply(UiUpdate::Activity {
        thread_id: "t".into(),
        generation,
        epoch: 1,
        observed_at: crate::test_clock::std_now(),
        snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            phase: shellboy_protocol::activity::ActivityPhase::Idle,
            ..Default::default()
        },
    });
    assert!(footer(&ui).contains("入力できます"));
    assert!(!footer(&ui).contains("状態を確認中"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn noop_delete_of_next_input_during_send_preserves_revision_after_commit() {
    for (key, at_start) in [(KeyCode::Delete, false), (KeyCode::Backspace, true)] {
        let mut ui = ui();
        let (id, revision, _) = send(&mut ui, "synthetic queued input");
        let next_revision = ui.view().draft.revision;
        if at_start {
            ui.active_view_mut().draft.cursor = 0;
        }
        ui.event(Event::Key(KeyEvent::new(key, KeyModifiers::NONE)));
        assert_eq!(ui.view().draft.revision, next_revision);
        assert!(ui.view().draft.text.is_empty());
        saved(&mut ui, &id, revision, "m1", 1, false);
        assert_eq!(ui.view().pending_messages.total, 1);
        assert!(ui.view().draft.text.is_empty());
        assert!(ui.submit().is_empty());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn effective_delete_during_send_preserves_user_edit_after_commit() {
    let mut ui = ui();
    let (id, revision, _) = send(&mut ui, "synthetic queued input");
    ui.insert("next input", false);
    ui.event(Event::Key(KeyEvent::new(
        KeyCode::Backspace,
        KeyModifiers::NONE,
    )));
    assert!(ui.view().draft.revision > revision);
    saved(&mut ui, &id, revision, "m1", 1, false);
    assert_eq!(ui.view().draft.text, "next inpu");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn submitting_owns_a_frozen_copy_and_composer_accepts_only_the_next_input() {
    for language in [
        shellboy_protocol::startup::UiLanguage::En,
        shellboy_protocol::startup::UiLanguage::Ja,
    ] {
        let mut ui = ui_in(language);
        let (id, revision, _) = send(&mut ui, "submitted copy");
        assert!(ui.view().draft.text.is_empty());
        assert_eq!(ui.view().pending[&revision].snapshot.text, "submitted copy");
        assert_eq!(
            ui.view().pending[&revision].status,
            ReceiptStatus::Accepting
        );
        assert!(
            ui.submit().is_empty(),
            "Enter cannot resubmit the pending copy"
        );
        ui.insert("next input", false);
        let next = ui.view().draft.clone();
        saved(&mut ui, &id, revision, "saved", 1, false);
        assert_eq!(
            ui.view().draft,
            next,
            "late commit cannot clear new editing"
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn failed_submissions_restore_only_an_unchanged_composer_including_attachment_metadata() {
    for edited in [false, true] {
        let mut ui = ui();
        ui.insert("original", false);
        ui.apply(UiUpdate::ClipboardPasteSettled {
            pin: Default::default(),
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            attachment: Some(UiAttachment {
                id: "attachment".into(),
                kind: "file".into(),
                path: Some("/synthetic".into()),
                state: "ready".into(),
                position: Some(8),
            }),
        });
        let original = ui.view().draft.clone();
        let action = ui.submit().remove(0);
        assert!(ui.view().draft.attachments.is_empty());
        if edited {
            ui.insert("newer!", false);
            ui.delete(true);
            assert!(ui.take_deferred_actions().iter().any(|action| matches!(action,
                UiAction::DraftAttachments { attachment_ids, .. } if attachment_ids == &["attachment".to_owned()]
            )), "editing the next input cannot unpin the pending snapshot's image");
        }
        ui.action_rejected(&action);
        assert_eq!(
            ui.view().draft.text,
            if edited { "newer" } else { &original.text }
        );
        assert_eq!(ui.view().pending[&original.revision].snapshot, original);
        if !edited {
            assert_eq!(ui.view().draft.attachments, original.attachments);
        }
        assert!(ui.view().sending().is_none());
        let restored = ui.view().draft.clone();
        ui.action_rejected(&action);
        assert_eq!(
            ui.view().draft,
            restored,
            "duplicate failure must not restore twice"
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn durable_commit_after_observed_failure_clears_only_untouched_automatic_restore() {
    for edited in [false, true] {
        let mut ui = ui();
        let (id, revision, action) = send(&mut ui, "original request");
        ui.action_rejected(&action);
        assert_eq!(ui.view().draft.text, "original request");
        if edited {
            ui.insert(" changed", false);
        }
        saved(&mut ui, &id, revision, "saved-after-error", 1, false);
        assert_eq!(
            ui.view().draft.text,
            if edited {
                "original request changed"
            } else {
                ""
            }
        );
        assert!(!ui.view().pending.contains_key(&revision));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn edited_send_uses_the_same_local_handoff_and_failure_restore() {
    let mut ui = ui();
    ui.insert("edited request", false);
    let target = EditRequestTarget {
        thread_id: "t".into(),
        node_id: "original".into(),
        run_id: None,
    };
    ui.view_mut().draft.edit = Some(target.clone());
    let revision = ui.view().draft.revision;
    let action = ui.submit().remove(0);
    assert!(
        matches!(&action, UiAction::SendEdited { source_node_id, .. } if source_node_id == "original")
    );
    assert!(ui.view().draft.text.is_empty());
    assert!(ui.view().draft.edit.is_none());
    assert_eq!(
        ui.view().pending[&revision].snapshot.edit,
        Some(target.clone())
    );
    ui.action_rejected(&action);
    assert_eq!(ui.view().draft.text, "edited request");
    assert_eq!(ui.view().draft.edit, Some(target));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn autosave_and_thread_switch_own_next_draft_not_the_pending_request() {
    let mut ui = ui();
    let _ = ui.select_thread("t".into());
    history(&mut ui, "previous", 0);
    let (_, revision, action) = send(&mut ui, "pending request");
    for request in ui.persist_active() {
        assert!(
            matches!(request, UiAction::SaveDraft { draft, .. } if draft.text.is_empty() && draft.revision > revision)
        );
    }
    ui.insert("new input", false);
    let key = ui.active.clone();
    let actions = ui.select_thread("other".into());
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, UiAction::SaveDraft { draft, .. } if draft.text == "new input"))
    );
    ui.insert("other thread input", false);
    ui.action_rejected(&action);
    assert_eq!(ui.view().draft.text, "other thread input");
    assert_eq!(ui.views[&key].draft.text, "new input");
    assert_eq!(
        ui.views[&key].pending[&revision].snapshot.text,
        "pending request"
    );
    assert!(matches!(
        ui.views[&key].pending[&revision].status,
        ReceiptStatus::Failed
    ));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn refused_edit_restores_only_untouched_draft() {
    for edited in [false, true] {
        let mut ui = ui();
        ui.insert("edited original", false);
        ui.view_mut().draft.edit = Some(EditRequestTarget {
            thread_id: "old".into(),
            node_id: "original".into(),
            run_id: Some("old-run".into()),
        });
        let serialized = serde_json::to_value(&ui.view().draft).unwrap();
        let restored: DraftSnapshot = serde_json::from_value(serialized).unwrap();
        assert_eq!(
            restored.edit.as_ref().unwrap().run_id.as_deref(),
            Some("old-run")
        );
        let draft_id = ui.view().draft.draft_id.clone();
        let revision = ui.view().draft.revision;
        assert!(matches!(&ui.submit()[0], UiAction::SendEdited { .. }));
        if edited {
            ui.insert("next input", false);
        }
        ui.apply(UiUpdate::Receipt {
            draft_id,
            revision,
            thread_id: None,
            status: ReceiptStatus::Failed,
            message: Some("Run is active".into()),
        });
        if edited {
            assert_eq!(ui.view().draft.text, "next input");
        } else {
            assert_eq!(ui.view().draft.text, "edited original");
            assert!(ui.view().draft.edit.is_some());
        }
        assert_eq!(ui.view().pending[&revision].status, ReceiptStatus::Failed);
    }
}

fn reply_target(id: &str) -> ReplyTarget {
    ReplyTarget {
        message_id: id.into(),
        created_at: "now".into(),
        excerpt: "original request".into(),
        applied: true,
        recipient: crate::queue_model::ReplyRecipient::Name("human".into()),
        elapsed_ms: 1000,
        answer_schema: None,
    }
}
fn reply_action(ui: &mut UiState<TestHost>, text: &str) -> CommandSubmission {
    ui.insert(text, false);
    let mut actions = ui.submit();
    let UiAction::SubmittedCommand { submission, action } = actions.remove(0) else {
        panic!("reply submission required")
    };
    assert!(matches!(
        *action,
        UiAction::Command(Command::MessageReply(_))
    ));
    submission
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn reply_submit_is_text_only_preserves_slash_text_and_restores_failed_draft() {
    let mut ui = ui();
    ui.active_view_mut().composer.reply = Some(reply_target("original"));
    let submission = reply_action(&mut ui, "/literal reply");
    assert!(ui.view().draft.text.is_empty());
    assert!(ui.submit().is_empty());
    ui.command_outcome(
        submission,
        Err(TestError::new(
            shellboy_protocol::states::ErrorCode::IoFailed,
            "synthetic cancelled",
        )),
    );
    assert_eq!(ui.view().draft.text, "/literal reply");
    assert_eq!(
        ui.view().composer.reply.as_ref().unwrap().message_id,
        "original"
    );
}

fn typed_question_body(
    text: &str,
    next: Option<&str>,
) -> shellboy_protocol::history_reply::HistoryBody {
    serde_json::from_value(serde_json::json!({
        "node_id": "typed-original", "kind": "message", "text": text,
        "context": {"state":"present","node_id":"typed-original","created_at":"2026-10-25T00:00:00Z"},
        "provenance": {"kind":"message","created_at":"2026-10-25T00:00:00Z","source_revision":0},
        "previous_node_ids": [], "next_node_ids": [], "source_node_ids": [], "next_cursor": next
    })).unwrap()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn typed_ask_from_replies_keeps_draft_and_restores_form_after_core_rejection() {
    use shellboy_protocol::command_args::TypedMessageReply;
    use shellboy_protocol::states::ErrorCode;
    let mut ui = ui();
    ui.insert("separate draft", false);
    let mut target = reply_target("typed-original");
    target.answer_schema = Some(
        serde_json::json!({
            "type": "object", "properties": {"count": {"type": "integer", "maximum": 5}}
        })
        .to_string(),
    );
    ui.active_view_mut().composer.reply = Some(target.clone());
    assert!(
        ui.submit().is_empty(),
        "a typed target cannot use the text composer"
    );
    ui.active_view_mut().composer.reply = None;
    ui.active_view_mut()
        .pending_messages
        .awaiting_replies
        .push(target);
    ui.queue_popup.visible = true;
    ui.queue_popup.replies = true;
    let key = |code| crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let actions = ui.event(key(KeyCode::Enter));
    let [
        UiAction::ReadTypedQuestion {
            request_id,
            node_id,
            cursor: None,
        },
    ] = actions.as_slice()
    else {
        panic!("expected an exact original question request: {actions:?}");
    };
    assert_eq!(node_id, "typed-original");
    assert!(!ui.composer_active());
    assert!(
        ui.event(key(KeyCode::Enter)).is_empty(),
        "cannot answer during the original read"
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut rendered = |ui: &mut UiState<TestHost>| {
        let frame = terminal.draw(|frame| draw(frame, ui)).unwrap();
        frame
            .buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
    };
    ui.apply(UiUpdate::TypedQuestionPage {
        request_id: *request_id,
        result: Ok(typed_question_body(
            "How many?\nCount only confirmed items",
            Some("page-2"),
        )),
    });
    assert!(rendered(&mut ui).contains("Count only confirmed items"));
    let pin = |ui: &UiState<TestHost>| ui.typed_ask.as_ref().unwrap().reader_body_bytes();
    assert!(pin(&ui) >= "Count only confirmed items".len());
    let actions = ui.event(key(KeyCode::Enter));
    let [
        UiAction::ReadTypedQuestion {
            request_id,
            node_id,
            cursor: Some(cursor),
        },
    ] = actions.as_slice()
    else {
        panic!("expected the next original page: {actions:?}");
    };
    assert_eq!(pin(&ui), 0, "page turns retire the old pin");
    assert_eq!(
        (node_id.as_str(), cursor.as_str()),
        ("typed-original", "page-2")
    );
    ui.apply(UiUpdate::TypedQuestionPage {
        request_id: *request_id,
        result: Ok(typed_question_body("Exclude pending items", None)),
    });
    assert!(rendered(&mut ui).contains("Exclude pending items"));
    assert!(pin(&ui) >= "Exclude pending items".len());
    assert!(ui.event(key(KeyCode::Enter)).is_empty());
    assert_eq!(pin(&ui), 0, "editing retires the final pin");
    ui.event(crossterm::event::Event::Paste("9007199254740993".into()));
    ui.event(key(KeyCode::Down));
    let actions = ui.event(key(KeyCode::Enter));
    let [
        UiAction::SubmitTypedReply {
            request_id,
            reply: TypedMessageReply::Accept {
                message_id, answer, ..
            },
        },
    ] = actions.as_slice()
    else {
        panic!("expected a typed accept action: {actions:?}");
    };
    assert_eq!(message_id, "typed-original");
    assert_eq!(answer["count"], 9_007_199_254_740_993_u64);
    assert!(
        ui.event(key(KeyCode::Enter)).is_empty(),
        "wait for the owner's outcome"
    );
    ui.apply(UiUpdate::TypedReplyOutcome {
        request_id: *request_id,
        result: Err(TestError::new(
            ErrorCode::InvalidArgument,
            "Typed Ask field did not satisfy the required constraint",
        )
        .with_fields(serde_json::json!({"field":"/count","keyword":"maximum"}))),
    });
    let refusal = rendered(&mut ui);
    assert!(refusal.contains("/count") && refusal.contains("maximum"));
    assert!(!ui.composer_active());
    ui.event(key(KeyCode::Down));
    let actions = ui.event(key(KeyCode::Enter));
    let [
        UiAction::SubmitTypedReply {
            request_id,
            reply: TypedMessageReply::Accept { answer, .. },
        },
    ] = actions.as_slice()
    else {
        panic!("expected the maintained answer: {actions:?}");
    };
    assert_eq!(answer["count"], 9_007_199_254_740_993_u64);
    ui.apply(UiUpdate::TypedReplyOutcome {
        request_id: *request_id,
        result: Ok(()),
    });
    assert!(ui.composer_active());
    assert_eq!(ui.view().draft.text, "separate draft");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn typed_ask_focused_reader_scrolls_and_returns_to_the_same_draft() {
    use shellboy_protocol::command_args::TypedMessageReply;
    let mut ui = ui();
    let prefix = "Shared wording ".repeat(34);
    let mut target = reply_target("typed-original");
    target.answer_schema = Some(
        serde_json::json!({"type":"object","properties":{
            "count":{"type":"integer","title":format!("{prefix}Quantity"),"maximum":55555},
            "tier":{"type":"string","oneOf":[
                {"const":"a","title":format!("{prefix}Amber")},
                {"const":"b","title":format!("{prefix}Cobalt")}
            ]}
        }})
        .to_string(),
    );
    ui.active_view_mut()
        .pending_messages
        .awaiting_replies
        .push(target);
    ui.queue_popup.visible = true;
    ui.queue_popup.replies = true;
    let key = |code| crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let actions = ui.event(key(KeyCode::Enter));
    let [UiAction::ReadTypedQuestion { request_id, .. }] = actions.as_slice() else {
        panic!("expected the original question read: {actions:?}");
    };
    ui.apply(UiUpdate::TypedQuestionPage {
        request_id: *request_id,
        result: Ok(typed_question_body(
            "Choose a tier and enter the quantity",
            None,
        )),
    });
    let mut terminal = Terminal::new(TestBackend::new(45, 20)).unwrap();
    let mut render = |ui: &mut UiState<TestHost>| -> String {
        let frame = terminal.draw(|frame| draw(frame, ui)).unwrap();
        frame
            .buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    };
    render(&mut ui);
    ui.event(key(KeyCode::Enter));
    ui.event(crossterm::event::Event::Paste("4321".into()));
    let mut inspect = |ui: &mut UiState<TestHost>| {
        ui.event(key(KeyCode::F(4)));
        render(ui);
        ui.event(key(KeyCode::PageDown));
        ui.event(key(KeyCode::PageDown));
        let details = render(ui);
        ui.event(key(KeyCode::Esc));
        details
    };
    let field = inspect(&mut ui);
    assert!(field.contains("Quantity") && field.contains("55555") && field.contains("4321"));
    ui.event(key(KeyCode::Down));
    ui.event(key(KeyCode::Down));
    let amber = inspect(&mut ui);
    assert!(amber.contains("Amber") && !amber.contains("Cobalt"));
    ui.event(key(KeyCode::Down));
    let cobalt = inspect(&mut ui);
    assert!(cobalt.contains("Cobalt") && !cobalt.contains("Amber"));
    ui.event(key(KeyCode::Enter));
    ui.event(key(KeyCode::Down));
    let actions = ui.event(key(KeyCode::Enter));
    let [
        UiAction::SubmitTypedReply {
            reply: TypedMessageReply::Accept { answer, .. },
            ..
        },
    ] = actions.as_slice()
    else {
        panic!("expected the answer after returning from inspection: {actions:?}");
    };
    assert_eq!(answer["count"], 4321);
    assert_eq!(answer["tier"], "b");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn typed_ask_declines_tombstone_and_shows_uncertain_receipt_without_replaying() {
    use shellboy_protocol::{command_args::TypedMessageReply, states::ErrorCode};
    let mut ui = ui();
    let mut target = reply_target("typed-original");
    target.answer_schema = Some(r#"{"type":"object","properties":{}}"#.into());
    let key = |code| crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    ui.active_view_mut()
        .pending_messages
        .awaiting_replies
        .push(target);
    ui.queue_popup.visible = true;
    ui.queue_popup.replies = true;
    let actions = ui.event(key(KeyCode::Enter));
    let [UiAction::ReadTypedQuestion { request_id, .. }] = actions.as_slice() else {
        panic!("expected question read: {actions:?}");
    };
    ui.apply(UiUpdate::TypedQuestionPage {
        request_id: *request_id,
        result: Ok(serde_json::from_value(serde_json::json!({
            "node_id": "typed-original", "kind": "message", "text": "",
            "context": {"state":"present","node_id":"typed-original","created_at":"2026-10-25T00:00:00Z"},
            "provenance": {"kind":"message","created_at":"2026-10-25T00:00:00Z","source_revision":0},
            "previous_node_ids": [], "next_node_ids": [], "source_node_ids": [],
            "tombstone_reason": "expired"
        })).unwrap()),
    });
    assert!(ui.event(key(KeyCode::Enter)).is_empty());
    let actions = ui.event(key(KeyCode::F(5)));
    let [
        UiAction::SubmitTypedReply {
            request_id,
            reply: TypedMessageReply::Decline { message_id, .. },
        },
    ] = actions.as_slice()
    else {
        panic!("expected typed decline: {actions:?}");
    };
    assert_eq!(message_id, "typed-original");
    ui.apply(UiUpdate::TypedReplyOutcome {
        request_id: *request_id,
        result: Err(TestError::new(
            ErrorCode::InvalidState,
            "Decline was refused",
        )),
    });
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let frame = terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
    let rendered: String = frame
        .buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("Decline was refused"));
    assert!(rendered.contains("The saved question is unavailable"));
    assert!(ui.event(key(KeyCode::Enter)).is_empty());
    let actions = ui.event(key(KeyCode::F(5)));
    let [
        UiAction::SubmitTypedReply {
            request_id,
            reply: TypedMessageReply::Decline { .. },
        },
    ] = actions.as_slice()
    else {
        panic!("expected another typed decline after definitive refusal: {actions:?}");
    };
    ui.apply(UiUpdate::TypedReplyOutcome {
        request_id: *request_id,
        result: Err(TestError::new(ErrorCode::IoFailed, "Connection closed")
            .with_detail(
                "Look up the receipt: shellboy operation get --operation lost-reply".into(),
            )
            .with_unknown_receipt("lost-reply")),
    });
    let frame = terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
    let rendered: String = frame
        .buffer
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(rendered.contains("operation get") && rendered.contains("lost-reply"));
    assert!(ui.event(key(KeyCode::Esc)).is_empty());
    assert!(
        ui.event(key(KeyCode::Enter)).is_empty(),
        "do not send a new answer"
    );
    assert!(ui.event(key(KeyCode::Down)).is_empty());
    assert!(
        ui.event(key(KeyCode::Enter)).is_empty(),
        "do not send another decline"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn composer_lost_reply_exposes_receipt_action_and_id_at_eighty_columns() {
    let mut ui = ui();
    ui.active_view_mut().composer.reply = Some(reply_target("original"));
    let submission = reply_action(&mut ui, "keep this draft");
    let reason = "The owner connection closed before the reply arrived";
    let hint = "Look up the saved receipt before sending again";
    let id = "owner:41aa9e0a-a797-45d1-af94-eb1a3099839d";
    ui.apply(UiUpdate::CommandOutcome {
        submission,
        result: Err(
            TestError::new(shellboy_protocol::states::ErrorCode::IoFailed, reason)
                .with_detail(format!("IoFailed\n{hint}\n{id}"))
                .with_unknown_receipt(id),
        ),
    });
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut screen = |ui: &mut UiState<TestHost>| {
        terminal.draw(|frame| draw(frame, ui)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>()
    };
    let footer = screen(&mut ui);
    assert!(
        footer.contains("F6 Error details") && footer.contains(reason),
        "{footer}"
    );
    assert!(!footer.contains(hint) && !footer.contains(id), "{footer}");
    assert!(
        ui.event(Event::Key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE)))
            .is_empty()
    );
    let details = screen(&mut ui);
    for part in ["IoFailed", hint, id] {
        assert!(details.contains(part), "missing {part}: {details}");
    }
    assert_eq!(ui.view().draft.text, "keep this draft");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn reply_ack_does_not_clear_a_newer_target_or_draft() {
    let mut ui = ui();
    ui.active_view_mut().composer.reply = Some(reply_target("old"));
    let submission = reply_action(&mut ui, "reply");
    ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    ui.active_view_mut().composer.reply = Some(reply_target("new"));
    ui.insert("new draft", false);
    ui.command_outcome(submission, Ok(()));
    assert_eq!(ui.view().draft.text, "new draft");
    assert_eq!(ui.view().composer.reply.as_ref().unwrap().message_id, "new");
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn reply_mode_is_per_view_and_escape_preserves_draft() {
    let mut ui = ui();
    ui.select_thread("one".into());
    ui.active_view_mut().composer.reply = Some(reply_target("original"));
    ui.insert("draft", false);
    ui.select_thread("two".into());
    assert!(ui.view().composer.reply.is_none());
    ui.select_thread("one".into());
    assert!(ui.view().composer.reply.is_some());
    ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    assert!(ui.view().composer.reply.is_none());
    assert_eq!(ui.view().draft.text, "draft");
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn replies_popup_selects_only_applied_requests_and_draws_both_languages() {
    for language in [
        shellboy_protocol::startup::UiLanguage::Ja,
        shellboy_protocol::startup::UiLanguage::En,
    ] {
        let mut ui = ui_in(language);
        let mut target = reply_target("original");
        target.applied = false;
        ui.active_view_mut()
            .pending_messages
            .awaiting_replies
            .push(target);
        let (status_title, popup_title) = match language {
            shellboy_protocol::startup::UiLanguage::Ja => ("依頼の状態", "返事待ち"),
            shellboy_protocol::startup::UiLanguage::En => ("Request status", "Awaiting replies"),
        };
        ui.slash("/replies");
        let enter = Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        ui.event(enter.clone());
        assert_eq!(
            ui.management.as_ref().map(|view| view.title.as_str()),
            Some(status_title)
        );
        assert!(!ui.queue_popup.visible);
        assert!(ui.view().composer.reply.is_none());

        ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        ui.active_view_mut().pending_messages.awaiting_replies[0].applied = true;
        ui.slash("/replies");
        for width in [24, 80] {
            let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
            terminal
                .draw(|f| {
                    ui.queue_popup.draw(
                        f,
                        f.area(),
                        &ui.view().pending_messages,
                        language,
                        ui.view().clock_offset(),
                    )
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let mut text = String::new();
            for y in 0..buffer.area.height {
                let mut x = 0;
                while x < width {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                text.push('\n');
            }
            assert!(text.contains(popup_title), "{text}");
        }
        ui.event(enter);
        assert_eq!(
            ui.view().composer.reply.as_ref().unwrap().message_id,
            "original"
        );
        assert!(!ui.queue_popup.visible);
        let caption = ui.view().composer.reply.as_ref().unwrap().caption(language);
        assert!(
            caption.contains(if language == shellboy_protocol::startup::UiLanguage::Ja {
                "返信先"
            } else {
                "Replying to"
            })
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn reply_local_handoff_keeps_new_input_without_a_db_ack_for_success_or_failure() {
    for language in [
        shellboy_protocol::startup::UiLanguage::En,
        shellboy_protocol::startup::UiLanguage::Ja,
    ] {
        for success in [false, true] {
            let mut ui = ui_in(language);
            ui.active_view_mut().composer.reply = Some(reply_target("original"));
            let submission = reply_action(&mut ui, "frozen reply");
            let pending = &ui.view().pending[&submission.revision];
            assert_eq!(pending.snapshot.text, "frozen reply");
            assert_eq!(pending.status, ReceiptStatus::Accepting);
            assert_eq!(pending.cleared_draft.as_ref(), Some(&ui.view().draft));
            assert!(pending.restored_revision.is_none());
            assert!(ui.view().draft.text.is_empty());
            assert!(ui.view().draft.revision > submission.revision);
            ui.insert("next input", false);
            assert!(
                ui.submit().is_empty(),
                "cannot submit a second reply before the first completes"
            );
            let next = ui.view().draft.clone();
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
            let screen = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(screen.contains("next input"));
            ui.command_outcome(
                submission.clone(),
                if success {
                    Ok(())
                } else {
                    Err(TestError::new(
                        shellboy_protocol::states::ErrorCode::IoFailed,
                        "synthetic failure",
                    ))
                },
            );
            assert_eq!(
                ui.view().draft,
                next,
                "late reply result must not overwrite newer input"
            );
            if success {
                assert!(!ui.view().pending.contains_key(&submission.revision));
            } else {
                assert_eq!(
                    ui.view().pending[&submission.revision].snapshot.text,
                    "frozen reply"
                );
                assert_eq!(
                    ui.view().pending[&submission.revision].status,
                    ReceiptStatus::Failed
                );
            }
        }
    }
}
