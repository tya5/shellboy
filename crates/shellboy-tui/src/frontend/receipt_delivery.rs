//! Bounded continuation of receipt projections, owned by the frontend loop.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use super::*;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::ReceiptStatus;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::queue_model::BATCH_LIMIT;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::queue_model::PendingReceipt;
mod batch;
pub(super) use batch::Batch;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue_model::{changed, continue_scan, next_ids, project_state};
    use crate::ui::test_host::{Facts, FilterFacts, TestError, TestHost};
    #[test]
    fn saved_delivery_fact_precedes_terminal_turn_labels() {
        for turn in [
            None,
            Some("preparing"),
            Some("running"),
            Some("stopped"),
            Some("failed"),
        ] {
            assert_eq!(project_state("applied", turn), Some(ReceiptStatus::Applied));
            assert_eq!(project_state("held", turn), Some(ReceiptStatus::Held));
            assert_eq!(
                project_state("cancelled", turn),
                Some(ReceiptStatus::Cancelled)
            );
            assert_eq!(project_state("accepted", turn), None);
        }
        assert_eq!(
            project_state("applied", Some("completed")),
            Some(ReceiptStatus::Completed)
        );
    }
    #[test]
    fn held_is_tracked_until_its_saved_admission_without_restore_hint() {
        let (send, receive) = std::sync::mpsc::sync_channel(8);
        let updates = BufferedUpdates::<TestError, FilterFacts>::new(send);
        let mut pending = HashMap::from([(
            "message".into(),
            PendingReceipt {
                thread: "thread".into(),
                draft: "draft".into(),
                revision: 1,
                checked: true,
                repeat: false,
            },
        )]);
        Batch::new(vec![("message".into(), ReceiptStatus::Held)]).drain(&mut pending, &updates);
        assert!(pending.contains_key("message"));
        assert!(matches!(
            receive.try_recv().unwrap(),
            UiUpdate::Receipt {
                status: ReceiptStatus::Held,
                message: None,
                ..
            }
        ));
        Batch::new(vec![("message".into(), ReceiptStatus::Applied)]).drain(&mut pending, &updates);
        assert!(!pending.contains_key("message"));
        assert!(matches!(
            receive.try_recv().unwrap(),
            UiUpdate::Receipt {
                status: ReceiptStatus::Applied,
                message: None,
                ..
            }
        ));
    }
    #[test]
    fn restore_hints_follow_ui_language_without_changing_receipt_facts() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            for status in [ReceiptStatus::Cancelled, ReceiptStatus::Failed] {
                for edit_after_send in [false, true] {
                    let (send, receive) = std::sync::mpsc::sync_channel(8);
                    let updates = BufferedUpdates::<TestError, FilterFacts>::new(send);
                    let config = Facts::with_language(language);
                    let mut ui = crate::ui::UiState::<TestHost>::new(&config, std::env::temp_dir());
                    let enter = crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                        crossterm::event::KeyCode::Enter,
                        crossterm::event::KeyModifiers::NONE,
                    ));
                    for ch in "draft".chars() {
                        ui.event(crossterm::event::Event::Key(
                            crossterm::event::KeyEvent::new(
                                crossterm::event::KeyCode::Char(ch),
                                crossterm::event::KeyModifiers::NONE,
                            ),
                        ));
                    }
                    let action = ui.event(enter);
                    let (draft_id, revision) = action
                        .iter()
                        .find_map(|action| match action {
                            UiAction::Send {
                                draft_id, revision, ..
                            } => Some((draft_id.clone(), *revision)),
                            _ => None,
                        })
                        .unwrap();
                    if edit_after_send {
                        for ch in "next".chars() {
                            ui.event(crossterm::event::Event::Key(
                                crossterm::event::KeyEvent::new(
                                    crossterm::event::KeyCode::Char(ch),
                                    crossterm::event::KeyModifiers::NONE,
                                ),
                            ));
                        }
                    }
                    let mut pending = HashMap::from([(
                        "message".into(),
                        PendingReceipt {
                            thread: "thread".into(),
                            draft: draft_id.clone(),
                            revision,
                            checked: true,
                            repeat: false,
                        },
                    )]);
                    Batch::new(vec![("message".into(), status.clone())])
                        .drain(&mut pending, &updates);
                    assert!(pending.is_empty());
                    let update = receive.try_recv().unwrap();
                    let UiUpdate::Receipt {
                        draft_id: delivered_draft,
                        revision: delivered_revision,
                        thread_id,
                        status: delivered_status,
                        message,
                    } = update.clone()
                    else {
                        panic!("cancelled/failed receipt should be delivered");
                    };
                    assert_eq!(delivered_draft, draft_id);
                    assert_eq!(delivered_revision, revision);
                    assert_eq!(thread_id.as_deref(), Some("thread"));
                    assert_eq!(delivered_status, status);
                    assert_eq!(message, None, "the UI owns localized restore guidance");
                    ui.apply(update);
                    let displayed = ui.view().status.clone();
                    let restore = format!("/restore {revision}");
                    if edit_after_send {
                        assert_eq!(displayed.matches(&restore).count(), 1, "{displayed}");
                    } else {
                        assert!(!displayed.contains(&restore), "{displayed}");
                        let action = match language {
                            UiLanguage::En => "edit the restored draft",
                            UiLanguage::Ja => "復元した入力を編集してください",
                        };
                        assert!(displayed.contains(action), "{displayed}");
                    }
                    assert_eq!(
                        ui.view().draft.text,
                        if edit_after_send { "next" } else { "draft" }
                    );
                }
            }
        }
    }

    #[test]
    fn change_before_a_fresh_scan_is_observed_without_an_extra_pass() {
        for count in [1, 128, 200] {
            for previously_checked in [false, true] {
                let mut pending = (0..count)
                    .map(|n| {
                        (
                            n.to_string(),
                            PendingReceipt {
                                thread: "thread".into(),
                                draft: "draft".into(),
                                revision: n,
                                checked: previously_checked,
                                repeat: false,
                            },
                        )
                    })
                    .collect::<HashMap<_, _>>();
                changed(&mut pending, "thread");
                let mut seen = HashSet::new();
                let mut batches = 0;
                loop {
                    let ids = next_ids(&mut pending, "thread");
                    assert!(!ids.is_empty());
                    for id in ids {
                        assert!(
                            seen.insert(id),
                            "a pre-scan change must not request a duplicate pass"
                        );
                    }
                    batches += 1;
                    if !continue_scan(&mut pending, "thread") {
                        break;
                    }
                    assert!(batches < 3, "finite two-page fixture unexpectedly repeated");
                }
                assert_eq!(seen.len(), count as usize);
                assert_eq!(batches, (count as usize).div_ceil(BATCH_LIMIT));
                assert!(pending.values().all(|receipt| !receipt.repeat));
            }
        }
    }
    #[test]
    fn send_after_completed_scan_does_not_create_a_false_partial_pass() {
        let mut pending = HashMap::from([(
            "old".into(),
            PendingReceipt {
                thread: "thread".into(),
                draft: "old".into(),
                revision: 1,
                checked: false,
                repeat: false,
            },
        )]);
        assert_eq!(next_ids(&mut pending, "thread"), vec!["old"]);
        assert!(!continue_scan(&mut pending, "thread"));
        pending.insert(
            "new".into(),
            PendingReceipt {
                thread: "thread".into(),
                draft: "new".into(),
                revision: 2,
                checked: false,
                repeat: false,
            },
        );
        changed(&mut pending, "thread");
        let ids = next_ids(&mut pending, "thread");
        assert_eq!(ids.len(), 2);
        assert!(
            !continue_scan(&mut pending, "thread"),
            "a completed pass plus later send must require only one query"
        );
        assert!(pending.values().all(|r| !r.checked && !r.repeat));
    }
    #[test]
    fn change_during_partial_scan_revisits_early_ids_after_fair_completion() {
        let mut pending = (0..200)
            .map(|n| {
                (
                    n.to_string(),
                    PendingReceipt {
                        thread: "thread".into(),
                        draft: "draft".into(),
                        revision: n,
                        checked: false,
                        repeat: false,
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        let first = next_ids(&mut pending, "thread");
        assert_eq!(first.len(), 128);
        let changed_id = first[0].clone();
        changed(&mut pending, "thread");
        assert!(continue_scan(&mut pending, "thread"));
        let tail = next_ids(&mut pending, "thread");
        assert_eq!(tail.len(), 72);
        assert!(tail.iter().all(|id| !first.contains(id)));
        assert!(continue_scan(&mut pending, "thread"));
        let mut second_pass = next_ids(&mut pending, "thread");
        assert!(continue_scan(&mut pending, "thread"));
        second_pass.extend(next_ids(&mut pending, "thread"));
        assert_eq!(second_pass.len(), 200);
        assert!(second_pass.contains(&changed_id));
        assert!(
            !continue_scan(&mut pending, "thread"),
            "one change requests exactly one further pass"
        );
    }
    #[test]
    fn receipt_queries_bound_the_continuation_without_starving_later_pending_messages() {
        let mut pending = (0..BATCH_LIMIT * 2 + 1)
            .map(|n| {
                (
                    n.to_string(),
                    PendingReceipt {
                        thread: "thread".into(),
                        draft: "draft".into(),
                        revision: n as u64,
                        checked: false,
                        repeat: false,
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        let mut seen = HashSet::new();
        for expected in [BATCH_LIMIT, BATCH_LIMIT, 1] {
            let ids = next_ids(&mut pending, "thread");
            assert_eq!(ids.len(), expected);
            for id in ids {
                assert!(seen.insert(id));
            }
        }
        assert_eq!(seen.len(), pending.len());
        assert_eq!(next_ids(&mut pending, "thread").len(), BATCH_LIMIT);
        assert!(next_ids(&mut pending, "other").is_empty());
    }
}
