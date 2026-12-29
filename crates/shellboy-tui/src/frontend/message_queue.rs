//! Bounded current-input reads and source-backed draft restoration.
use super::*;
use crate::ui_update::UiUpdate;
use shellboy_protocol::command_args::{
    DraftGetArgs, DraftListArgs, DraftListKind, DraftRestoreArgs,
};
use shellboy_protocol::draft::{DraftListPage, DraftRecord, DraftState};
use std::sync::atomic::{AtomicU64, Ordering};
static READ_REVISION: AtomicU64 = AtomicU64::new(1);
pub(crate) fn read_revision() -> u64 {
    READ_REVISION.fetch_add(1, Ordering::Relaxed)
}
pub(super) fn submission_snapshot<H: Host>(
    snapshot: Option<Box<DraftSnapshot>>,
    draft_id: &str,
    revision: u64,
    text: &str,
    attachments: &[UiAttachment],
    edit: Option<(&str, &str)>,
    limit: u64,
) -> Result<DraftSnapshot, H::Error> {
    let snapshot = snapshot
        .map(|snapshot| *snapshot)
        .unwrap_or_else(|| DraftSnapshot {
            draft_id: draft_id.into(),
            revision,
            text: text.into(),
            cursor: text.len(),
            attachments: attachments.to_vec(),
            edit: edit.map(
                |(thread, node)| shellboy_protocol::draft::EditRequestTarget {
                    thread_id: thread.into(),
                    node_id: node.into(),
                    run_id: None,
                },
            ),
            ..Default::default()
        });
    if snapshot.draft_id != draft_id
        || snapshot.revision != revision
        || snapshot.text != text
        || snapshot.attachments != attachments
        || snapshot
            .edit
            .as_ref()
            .map(|edit| (edit.thread_id.as_str(), edit.node_id.as_str()))
            != edit
    {
        return Err(H::error(
            ErrorCode::InvalidArgument,
            "Submission snapshot does not match the sent draft; retain the original draft",
        ));
    }
    H::validate_draft(&snapshot, crate::host::DraftValidation::Positions(limit))?;
    Ok(snapshot)
}
const DRAFT_VIEW_LIMIT: u32 = 128;

async fn draft_records<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    thread_id: Option<String>,
    kind: DraftListKind,
) -> Result<Vec<DraftRecord>, H::Error> {
    let page: DraftListPage = owner
        .call(Command::DraftList(DraftListArgs {
            thread_id,
            kind,
            limit: DRAFT_VIEW_LIMIT,
            cursor: None,
        }))
        .await?;
    Ok(page.items)
}

pub(super) async fn exact_submission<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    operation: &str,
    draft_id: &str,
    revision: u64,
    generation: u64,
) -> Result<(String, UiUpdate<H::Error, H::ContentFilterFacts>), H::Error> {
    let saved: DraftState = owner
        .call(Command::DraftGet(DraftGetArgs {
            thread_id: None,
            operation_id: Some(operation.into()),
        }))
        .await?;
    match saved.record {
        Some(DraftRecord::Submitted {
            operation_id,
            source_draft_id,
            source_revision,
            thread_id,
            message_id,
            ..
        }) if operation_id == operation
            && source_draft_id == draft_id
            && source_revision == revision =>
        {
            Ok((
                thread_id.clone(),
                UiUpdate::ExactSubmission {
                    operation_id,
                    draft_id: source_draft_id,
                    revision,
                    generation,
                    thread_id,
                    message_id,
                },
            ))
        }
        _ => Err(H::error(
            ErrorCode::InvalidState,
            "Saved submission is not the pending draft revision",
        )),
    }
}
pub(super) async fn archives<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    language: UiLanguage,
    thread: Option<String>,
) -> Result<Vec<(String, String)>, H::Error> {
    let separator = crate::text_width::glyphs::separator();
    draft_records(owner, thread, DraftListKind::Restorable)
        .await?
        .into_iter()
        .map(|record| match record {
            DraftRecord::Cancelled {
                draft_id,
                source_message_id,
            } => Ok((
                draft_id,
                match language {
                    UiLanguage::Ja => format!(
                        "取消した入力{separator}{}",
                        source_message_id.as_deref().unwrap_or("不明")
                    ),
                    UiLanguage::En => format!(
                        "Cancelled input{separator}{}",
                        source_message_id.as_deref().unwrap_or("unknown")
                    ),
                },
            )),
            DraftRecord::Unconfirmed { draft_id, excerpt } => Ok((
                draft_id,
                match language {
                    UiLanguage::Ja => format!("未確定の送信{separator}{excerpt}"),
                    UiLanguage::En => format!("Unconfirmed send{separator}{excerpt}"),
                },
            )),
            DraftRecord::Submitted { .. } => Err(H::error(
                ErrorCode::ProtocolMismatch,
                "Invalid restorable draft record",
            )),
        })
        .collect()
}
pub(super) async fn restore_archive<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    id: String,
) -> Result<DraftSnapshot, H::Error> {
    owner
        .call(Command::DraftRestore(DraftRestoreArgs { archive_id: id }))
        .await
}
fn validate_restore<H: Host>(snapshot: &DraftSnapshot, limit: u64) -> Result<(), H::Error> {
    H::validate_draft(snapshot, crate::host::DraftValidation::Restore(limit))
}
pub(super) async fn restore<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    language: UiLanguage,
    updates: &dyn UpdateTarget<H::Error, H::ContentFilterFacts>,
    target: DraftRecoveryTarget,
    id: String,
) {
    let (draft, message) = match restore_archive(owner, id).await {
        Ok(draft) => (
            Some(Box::new(draft)),
            i18n::local!(language, "復元元は /restore list に保持しています。入力欄が空で変更されていなければ復元します", "Source kept in /restore list. Restore only into an empty, unchanged composer")
                .into(),
        ),
        Err(error) => (None, match language {UiLanguage::Ja=>format!("復元できません: {error}"),UiLanguage::En=>format!("Could not restore: {error}")}),
    };
    update(
        updates,
        UiUpdate::DraftRecovery {
            target,
            draft,
            message,
            notification_id: None,
        },
    )
    .await;
}
fn append_restored<H: Host>(
    combined: &mut DraftSnapshot,
    mut part: DraftSnapshot,
    limit: u64,
) -> bool {
    let separator = if combined.text.is_empty() && combined.attachments.is_empty() {
        ""
    } else {
        "\n\n"
    };
    let offset = combined.text.len() + separator.len();
    if offset.saturating_add(part.text.len()) as u64 > limit {
        return false;
    }
    combined.text.push_str(separator);
    combined.text.push_str(&part.text);
    for reference in &mut part.attachments {
        if let Some(position) = &mut reference.position {
            *position += offset;
        }
    }
    for fold in &mut part.folds {
        fold.start += offset;
        fold.end += offset;
    }
    combined.attachments.extend(part.attachments);
    combined.folds.extend(part.folds);
    combined.cursor = combined.text.len();
    combined.literal_paste = true;
    validate_restore::<H>(combined, limit).is_ok()
        && serde_json::to_vec(combined).is_ok_and(|body| {
            body.len() as u64
                <= limit
                    .saturating_mul(6)
                    .saturating_add(MAX_FRAME_BYTES as u64)
        })
}
pub(super) async fn cancel<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    language: UiLanguage,
    draft_bytes: u64,
    updates: &dyn UpdateTarget<H::Error, H::ContentFilterFacts>,
    target: DraftRecoveryTarget,
    ids: Vec<String>,
) {
    let (notification_id, result) = H::cancel_messages(*owner, ids).await;
    let mut result = match result {
        Ok(result) => result,
        Err(error) => {
            update(
                updates,
                UiUpdate::DraftRecovery {
                    target,
                    draft: None,
                    message: match language {
                        UiLanguage::Ja => format!("取消できません: {error}"),
                        UiLanguage::En => format!("Cancellation failed: {error}"),
                    },
                    notification_id,
                },
            )
            .await;
            return;
        }
    };
    result
        .items
        .sort_by_key(|item| item.archive_order.unwrap_or(u32::MAX));
    let mut combined = DraftSnapshot::default();
    let mut newly_cancelled = 0;
    let mut restorable = true;
    for item in &result.items {
        if item.outcome != MessageCancelOutcome::Cancelled {
            continue;
        }
        let order = newly_cancelled;
        newly_cancelled += 1;
        if item.archive_order != Some(order) {
            restorable = false;
        }
        let Some(id) = item.archive_draft_id.clone() else {
            restorable = false;
            continue;
        };
        if !restorable {
            continue;
        }
        match restore_archive(owner, id).await {
            Ok(part) => restorable = append_restored::<H>(&mut combined, part, draft_bytes),
            Err(_) => restorable = false,
        }
    }
    let mut counts = std::collections::BTreeMap::<&str, (MessageCancelOutcome, usize)>::new();
    for item in &result.items {
        let label = match item.outcome {
            MessageCancelOutcome::Cancelled => "取消",
            MessageCancelOutcome::AlreadyCancelled => "取消済み",
            MessageCancelOutcome::ReplyCancelled => "返信依頼の取消",
            MessageCancelOutcome::AlreadyAdmitted => "すでに会話へ反映済み",
            MessageCancelOutcome::AlreadyAnswered => {
                "受理済みの回答は残ります。訂正は別のメッセージで送信してください"
            }
            MessageCancelOutcome::NotFound => "見つかりません",
            MessageCancelOutcome::Unavailable => "対象を利用できません",
            MessageCancelOutcome::Forbidden => "このメッセージをキャンセルする権限がありません",
        };
        counts.entry(label).or_insert((item.outcome, 0)).1 += 1;
    }
    let outcomes = counts
        .into_iter()
        .map(|(label, (outcome, count))| match language {
            UiLanguage::Ja => format!("{label} {count}件"),
            UiLanguage::En => cancelled_summary(outcome, count),
        })
        .collect::<Vec<_>>()
        .join(crate::text_width::glyphs::separator());
    let message = if newly_cancelled == 0 {
        outcomes
    } else {
        let separator = crate::text_width::glyphs::separator();
        match language {
            UiLanguage::Ja => {
                format!("{outcomes}{separator}/restore list に保存済み。編集中の入力は保持します")
            }
            UiLanguage::En => {
                format!("{outcomes}{separator}Saved in /restore list. Current input is kept")
            }
        }
    };
    update(
        updates,
        UiUpdate::DraftRecovery {
            target,
            draft: (restorable && newly_cancelled > 0).then(|| Box::new(combined)),
            message,
            notification_id,
        },
    )
    .await;
}

fn cancelled_summary(outcome: MessageCancelOutcome, count: usize) -> String {
    let noun = if count == 1 { "input" } else { "inputs" };
    match outcome {
        MessageCancelOutcome::ReplyCancelled => format!("{count} reply duties cancelled"),
        MessageCancelOutcome::Cancelled => format!("{count} {noun} cancelled"),
        MessageCancelOutcome::AlreadyCancelled => format!("{count} {noun} already cancelled"),
        MessageCancelOutcome::AlreadyAdmitted => {
            format!("{count} {noun} already applied to the conversation")
        }
        MessageCancelOutcome::AlreadyAnswered => {
            let answers = if count == 1 {
                "answer stays"
            } else {
                "answers stay"
            };
            format!("{count} accepted {answers}; send a correction instead")
        }
        MessageCancelOutcome::NotFound => format!("{count} {noun} not found"),
        MessageCancelOutcome::Unavailable => format!("{count} {noun} unavailable"),
        MessageCancelOutcome::Forbidden => format!("{count} {noun} forbidden"),
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    use crate::host::DraftValidation;
    use crate::ui::test_host::{TestHost, expecting_draft_validation};

    #[tokio::test]
    async fn answer_refusal_restores_only_cancelled_input() {
        use crate::ui::test_host::{DRAFT_VALIDATION, QUEUE_CANCEL, QUEUE_RESTORE};
        use shellboy_protocol::thread_reply::{MessageCancelItem, MessageCancelResult};

        for mixed in [false, true] {
            let answer = MessageCancelItem {
                message_id: "answer".into(),
                outcome: MessageCancelOutcome::AlreadyAnswered,
                thread_id: Some("thread".into()),
                reply_state: None,
                archive_draft_id: None,
                archive_order: None,
            };
            let mut items = vec![answer];
            if mixed {
                items.push(MessageCancelItem {
                    message_id: "ordinary".into(),
                    outcome: MessageCancelOutcome::Cancelled,
                    thread_id: Some("thread".into()),
                    reply_state: None,
                    archive_draft_id: Some("archive-ordinary".into()),
                    archive_order: Some(0),
                });
            }
            let ids: Vec<_> = items.iter().map(|item| item.message_id.clone()).collect();
            let (updates, received) = std::sync::mpsc::sync_channel(1);
            let target = DraftRecoveryTarget {
                draft_id: "composer".into(),
                revision: 0,
                generation: 0,
                thread_id: Some("thread".into()),
            };
            let restore = mixed.then(|| {
                (
                    "archive-ordinary".into(),
                    DraftSnapshot {
                        text: "ordinary input".into(),
                        cursor: 14,
                        literal_paste: true,
                        ..Default::default()
                    },
                )
            });
            let validation = restore
                .as_ref()
                .map(|(_, draft)| (draft.clone(), DraftValidation::Restore(4096)));
            DRAFT_VALIDATION
                .scope(
                    std::cell::Cell::new(validation),
                    QUEUE_CANCEL.scope(
                        std::cell::Cell::new(Some((ids.clone(), MessageCancelResult { items }))),
                        QUEUE_RESTORE.scope(std::cell::Cell::new(restore), async {
                            cancel(
                                &crate::selected_history::Owner::<TestHost>::new(
                                    std::path::Path::new("."),
                                    "owner",
                                ),
                                UiLanguage::En,
                                4096,
                                &updates,
                                target,
                                ids,
                            )
                            .await;
                            assert!(DRAFT_VALIDATION.with(std::cell::Cell::take).is_none());
                            assert!(QUEUE_CANCEL.with(std::cell::Cell::take).is_none());
                            assert!(QUEUE_RESTORE.with(std::cell::Cell::take).is_none());
                        }),
                    ),
                )
                .await;
            let UiUpdate::DraftRecovery { draft, message, .. } = received.try_recv().unwrap()
            else {
                panic!("expected a draft recovery update");
            };
            assert_eq!(
                draft.as_ref().map(|draft| draft.text.as_str()),
                mixed.then_some("ordinary input")
            );
            assert!(message.contains("answer stays"));
        }
    }

    #[test]
    fn cancellation_summary_uses_english_for_all_outcomes_and_counts() {
        let cases = [
            (MessageCancelOutcome::Cancelled, "cancelled"),
            (MessageCancelOutcome::AlreadyCancelled, "already cancelled"),
            (
                MessageCancelOutcome::AlreadyAdmitted,
                "already applied to the conversation",
            ),
            (MessageCancelOutcome::NotFound, "not found"),
            (MessageCancelOutcome::Unavailable, "unavailable"),
        ];
        for (outcome, text) in cases {
            assert_eq!(cancelled_summary(outcome, 1), format!("1 input {text}"));
            assert_eq!(cancelled_summary(outcome, 2), format!("2 inputs {text}"));
        }
    }

    #[test]
    fn frozen_submission_identity_and_content_cannot_diverge_from_sent_input() {
        let snapshot = DraftSnapshot {
            draft_id: "source".into(),
            revision: 7,
            text: "A".into(),
            cursor: 1,
            ..Default::default()
        };
        for (draft, revision, text) in [
            ("different", 7, "A"),
            ("source", 8, "A"),
            ("source", 7, "B"),
        ] {
            assert!(
                submission_snapshot::<TestHost>(
                    Some(Box::new(snapshot.clone())),
                    draft,
                    revision,
                    text,
                    &[],
                    None,
                    4096
                )
                .is_err()
            );
        }
        assert_eq!(
            expecting_draft_validation(snapshot.clone(), DraftValidation::Positions(4096), || {
                submission_snapshot::<TestHost>(
                    Some(Box::new(snapshot.clone())),
                    "source",
                    7,
                    "A",
                    &[],
                    None,
                    4096,
                )
                .unwrap()
            }),
            snapshot
        );
    }
    #[test]
    fn tiny_text_budget_does_not_count_snapshot_json_metadata_as_user_text() {
        let mut combined = DraftSnapshot::default();
        let part = DraftSnapshot {
            text: "hi".into(),
            ..Default::default()
        };
        let expected = DraftSnapshot {
            cursor: 2,
            literal_paste: true,
            text: part.text.clone(),
            ..combined.clone()
        };
        assert!(expecting_draft_validation(
            expected,
            DraftValidation::Restore(2),
            || { append_restored::<TestHost>(&mut combined, part, 2) }
        ));
        assert_eq!(combined.text, "hi");
        assert!(!append_restored::<TestHost>(
            &mut combined,
            DraftSnapshot {
                text: "x".into(),
                ..Default::default()
            },
            2
        ));
    }
    #[test]
    fn merged_restore_preserves_attachment_positions_folds_and_budget() {
        let mut combined = DraftSnapshot::default();
        let first = DraftSnapshot {
            text: "first".into(),
            cursor: 5,
            folds: vec![shellboy_protocol::draft::PasteFold {
                id: 1,
                start: 0,
                end: 5,
                expanded: false,
            }],
            ..Default::default()
        };
        let expected = DraftSnapshot {
            literal_paste: true,
            text: first.text.clone(),
            cursor: first.cursor,
            folds: first.folds.clone(),
            ..combined.clone()
        };
        assert!(expecting_draft_validation(
            expected,
            DraftValidation::Restore(4096),
            || { append_restored::<TestHost>(&mut combined, first, 4096) }
        ));
        let part = DraftSnapshot {
            text: format!("前{}後", crate::draft_editor::MARKER),
            cursor: 9,
            attachments: vec![UiAttachment {
                id: "attachment".into(),
                path: Some(PathBuf::from("/synthetic/file")),
                kind: "text".into(),
                state: "saved".into(),
                position: Some(3),
            }],
            ..Default::default()
        };
        let mut expected = combined.clone();
        expected.text = format!("first\n\n{}", part.text);
        expected.cursor = expected.text.len();
        expected.attachments = part.attachments.clone();
        expected.attachments[0].position = Some("first\n\n前".len());
        assert!(expecting_draft_validation(
            expected,
            DraftValidation::Restore(4096),
            || { append_restored::<TestHost>(&mut combined, part, 4096) }
        ));
        assert_eq!(combined.attachments[0].position, Some("first\n\n前".len()));
        assert_eq!(combined.folds[0].end, 5);
        assert!(!append_restored::<TestHost>(
            &mut combined,
            DraftSnapshot {
                text: "x".repeat(5000),
                ..Default::default()
            },
            4096
        ));
    }
}
