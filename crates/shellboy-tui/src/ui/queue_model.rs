use crate::i18n;
use crate::ui_update::ReceiptStatus;
use shellboy_protocol::{
    history_reply::MessageHeldBy, sender::SenderKind, startup::UiLanguage, states::DeliveryStatus,
};
use std::collections::HashMap;

impl PendingMessages {
    pub fn retained_bytes(&self) -> usize {
        use std::mem::size_of;
        self.items.capacity() * size_of::<PendingMessage>()
            + self
                .items
                .iter()
                .map(PendingMessage::retained_bytes)
                .sum::<usize>()
            + self.submitted.capacity() * size_of::<SubmittedMessage>()
            + self
                .submitted
                .iter()
                .map(|item| {
                    item.operation_id.capacity()
                        + item.source_draft_id.capacity()
                        + item.message_id.capacity()
                })
                .sum::<usize>()
            + self.awaiting_replies.capacity() * size_of::<ReplyTarget>()
            + self
                .awaiting_replies
                .iter()
                .map(ReplyTarget::retained_bytes)
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingMessages {
    pub items: Vec<PendingMessage>,
    pub total: u64,
    pub submitted: Vec<SubmittedMessage>,
    pub awaiting_replies: Vec<ReplyTarget>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyRecipient {
    Name(String),
    Thread(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTarget {
    pub message_id: String,
    pub created_at: String,
    pub excerpt: String,
    pub applied: bool,
    pub recipient: ReplyRecipient,
    pub elapsed_ms: u64,
    pub answer_schema: Option<String>,
}
pub(super) enum ReplyAction {
    Reply,
    Status,
}

impl ReplyTarget {
    pub fn is_for_human(&self) -> bool {
        matches!(&self.recipient, ReplyRecipient::Name(name) if name == "human")
    }
    pub(super) fn action(&self) -> ReplyAction {
        if self.is_for_human() && self.applied {
            ReplyAction::Reply
        } else {
            ReplyAction::Status
        }
    }
    pub(super) fn recipient_label(&self, language: UiLanguage) -> String {
        match &self.recipient {
            ReplyRecipient::Name(name) if name == "human" => {
                i18n::local!(language, "人の判断", "Human decision").into()
            }
            ReplyRecipient::Name(name) => name.clone(),
            ReplyRecipient::Thread(id) => id.chars().take(8).collect(),
        }
    }
    pub fn retained_bytes(&self) -> usize {
        self.message_id.capacity()
            + match &self.recipient {
                ReplyRecipient::Name(label) | ReplyRecipient::Thread(label) => label.capacity(),
            }
            + self.created_at.capacity()
            + self.excerpt.capacity()
            + self.answer_schema.as_ref().map_or(0, String::capacity)
    }

    pub fn caption(&self, language: UiLanguage) -> String {
        let text = shellboy_protocol::plain_text::sanitize_plain(
            &format!("{}: {}", self.recipient_label(language), self.excerpt),
            0,
        )
        .0
        .replace(['\n', '\r'], " ");
        match language {
            UiLanguage::Ja => format!("返信先 {text}"),
            UiLanguage::En => format!("Replying to {text}"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmittedMessage {
    pub operation_id: String,
    pub source_draft_id: String,
    pub revision: u64,
    pub message_id: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingMessage {
    pub held_by: Option<MessageHeldBy>,
    pub message_id: String,
    pub operation_id: String,
    pub sender_thread: Option<String>,
    pub sender_kind: SenderKind,
    pub completion_scheduled: bool,
    pub created_at: String,
    pub held: bool,
    pub uncertain: bool,
    pub excerpt: String,
    pub excerpt_truncated: bool,
    pub attachment_count: u64,
    pub expect_reply: bool,
}
impl PendingMessage {
    fn retained_bytes(&self) -> usize {
        self.message_id.capacity()
            + self.operation_id.capacity()
            + self.created_at.capacity()
            + self.excerpt.capacity()
            + self.sender_thread.as_ref().map_or(0, String::capacity)
            + match &self.held_by {
                Some(MessageHeldBy::ForegroundShell { execution_id }) => execution_id.capacity(),
                _ => 0,
            }
    }

    fn sender(&self, language: UiLanguage) -> String {
        match (&self.sender_thread, language) {
            (Some(id), UiLanguage::Ja) => {
                format!("会話 {}", id.chars().take(8).collect::<String>())
            }
            (Some(id), UiLanguage::En) => {
                format!("Conversation {}", id.chars().take(8).collect::<String>())
            }
            (None, _) => match self.sender_kind {
                SenderKind::Human => i18n::local!(language, "人", "Person"),
                SenderKind::ExternalCli => {
                    i18n::local!(language, "外部CLI", "External CLI")
                }
                SenderKind::Model => i18n::local!(language, "モデル", "Model"),
                SenderKind::Unknown => {
                    i18n::local!(language, "送信元不明", "Unknown sender")
                }
            }
            .into(),
        }
    }
    fn state(&self, language: UiLanguage) -> &'static str {
        if self.uncertain {
            i18n::local!(language, "反映状況不明", "Delivery unknown")
        } else if self.held {
            i18n::local!(language, "保留", "Held")
        } else {
            i18n::local!(language, "反映待ち", "Pending")
        }
    }
    /// The saved hold reason is the owner's typed `held_by`.
    fn reason(&self, language: UiLanguage) -> Option<&'static str> {
        use shellboy_protocol::history_reply::MessageHeldBy as HeldBy;
        Some(match self.held_by.as_ref()? {
            HeldBy::ForegroundShell { .. } => i18n::local!(
                language,
                "フォアグラウンドのシェル待ち",
                "Waiting for foreground shell"
            ),
            HeldBy::ResponseGeneration => {
                i18n::local!(language, "応答生成待ち", "Waiting for response generation")
            }
            HeldBy::RunCompletion => i18n::local!(
                language,
                "作業の完了時に届ける",
                "Delivered when the Run completes"
            ),
            HeldBy::RecoveryWait => i18n::local!(language, "復旧待ち", "Waiting for recovery"),
            HeldBy::Stopping => i18n::local!(language, "停止", "Stopped"),
            HeldBy::PreviousInstanceInterrupted => i18n::local!(
                language,
                "前回の終了で中断",
                "Interrupted by previous shutdown"
            ),
            HeldBy::TerminalBeforePathAdmission => i18n::local!(
                language,
                "中断前の未反映",
                "Not delivered before interruption"
            ),
            HeldBy::UncertainPathAdmission => {
                i18n::local!(language, "反映を確認できず", "Not verified")
            }
            HeldBy::Unknown => return None,
        })
    }
    pub fn action(&self, language: UiLanguage) -> Option<&'static str> {
        if self.uncertain {
            return Some(i18n::local!(
                language,
                "再送前に操作結果を確認してください",
                "Check the operation receipt before resending."
            ));
        }
        matches!(self.held_by, Some(MessageHeldBy::RecoveryWait)).then(|| {
            i18n::local!(
                language,
                "保留中のターンを確認してください",
                "Inspect the parked Turn."
            )
        })
    }
    fn delivery_flags(&self, language: UiLanguage, label: &mut String) {
        let sep = crate::text_width::glyphs::separator();
        if self.expect_reply {
            label.push_str(sep);
            label.push_str(crate::presentation::ReplyState::Pending.label(language));
        }
    }
    pub fn label(&self, language: UiLanguage) -> String {
        let sep = crate::text_width::glyphs::separator();
        let mut label = format!("{}{sep}{}", self.sender(language), self.state(language));
        self.delivery_flags(language, &mut label);
        if let Some(reason) = self.reason(language) {
            label.push_str(sep);
            label.push_str(reason);
        }
        label
    }
    pub fn region_metadata(&self, language: UiLanguage) -> String {
        let mut label = self.state(language).to_owned();
        if let Some(reason) = self.reason(language) {
            label.push_str(crate::text_width::glyphs::separator());
            label.push_str(reason);
        }
        self.delivery_flags(language, &mut label);
        label
    }
}

/// A draft operation this client submitted to a Thread whose saved outcome
/// it has not received. The frontend loop keeps at most this many per Thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownSubmission {
    pub operation_id: String,
    pub draft_id: String,
    pub revision: u64,
}
pub fn forget_operation(
    known: &mut std::collections::HashMap<String, Vec<KnownSubmission>>,
    operation: &str,
) {
    retire_submissions(known, &[operation.to_owned()]);
}

pub fn retire_submissions(
    known: &mut std::collections::HashMap<String, Vec<KnownSubmission>>,
    operations: &[String],
) {
    if !operations.is_empty() {
        known.retain(|_, submissions| {
            submissions.retain(|submission| !operations.contains(&submission.operation_id));
            !submissions.is_empty()
        });
    }
}

pub const KNOWN_SUBMISSIONS: usize = 128;

/// Remember one submission, keeping only the newest bounded set.
pub fn remember(known: &mut Vec<KnownSubmission>, submission: KnownSubmission) {
    known.retain(|old| old.operation_id != submission.operation_id);
    known.push(submission);
    if known.len() > KNOWN_SUBMISSIONS {
        known.remove(0);
    }
}

pub fn pending_message(
    row: &shellboy_protocol::history_reply::HistoryWindowPendingMessage,
) -> PendingMessage {
    PendingMessage {
        held_by: row.held_by.clone(),
        message_id: row.message_id.clone(),
        operation_id: row.operation_id.clone(),
        sender_thread: row.sender.thread_id.clone(),
        sender_kind: row.sender.kind,
        completion_scheduled: row.completion_scheduled,
        created_at: row.created_at.clone(),
        held: row.delivery_status == DeliveryStatus::Held,
        uncertain: row.admission_uncertain,
        excerpt: row.excerpt.clone(),
        excerpt_truncated: row.excerpt_truncated,
        attachment_count: row.attachment_count,
        expect_reply: row.expect_reply,
    }
}

/// A terminal Turn is not evidence that its original input was cancelled or
/// answered. Shared recovery owns that distinction in the saved receipt.
pub fn project_state(receipt: &str, turn: Option<&str>) -> Option<ReceiptStatus> {
    match (receipt, turn) {
        ("cancelled", _) => Some(ReceiptStatus::Cancelled),
        ("applied", Some("completed")) => Some(ReceiptStatus::Completed),
        ("applied", _) => Some(ReceiptStatus::Applied),
        ("held", _) => Some(ReceiptStatus::Held),
        _ => None,
    }
}
pub const BATCH_LIMIT: usize = 128;
pub struct PendingReceipt {
    pub thread: String,
    pub draft: String,
    pub revision: u64,
    // One bit per existing pending receipt; no per-thread cursor cache.
    pub checked: bool,
    pub repeat: bool,
}
pub fn next_ids(pending: &mut HashMap<String, PendingReceipt>, thread: &str) -> Vec<String> {
    let any_checked = pending
        .values()
        .any(|receipt| receipt.thread == thread && receipt.checked);
    let any_unchecked = pending
        .values()
        .any(|receipt| receipt.thread == thread && !receipt.checked);
    if !any_checked || !any_unchecked {
        // A fresh query observes all changes so far. Only a mixed partial pass
        // must retain a request to revisit already checked IDs.
        for receipt in pending
            .values_mut()
            .filter(|receipt| receipt.thread == thread)
        {
            receipt.checked = false;
            receipt.repeat = false;
        }
    }
    pending
        .iter_mut()
        .filter(|(_, receipt)| receipt.thread == thread && !receipt.checked)
        .take(BATCH_LIMIT)
        .map(|(id, receipt)| {
            receipt.checked = true;
            id.clone()
        })
        .collect()
}

// Do not restart a partial scan: that would starve IDs past its first page.
pub fn changed(pending: &mut HashMap<String, PendingReceipt>, thread: &str) {
    for receipt in pending.values_mut().filter(|r| r.thread == thread) {
        receipt.repeat = true;
    }
}
pub fn continue_scan(pending: &mut HashMap<String, PendingReceipt>, thread: &str) -> bool {
    if pending.values().any(|r| r.thread == thread && !r.checked) {
        return true;
    }
    let repeat = pending.values().any(|r| r.thread == thread && r.repeat);
    for receipt in pending.values_mut().filter(|r| r.thread == thread) {
        receipt.checked = false;
        receipt.repeat = false;
    }
    repeat
}
