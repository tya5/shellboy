//! Reactive terminal UI. Files, database, network, and clipboard work are routed
//! through finite action queues; only terminal event/drawing I/O runs here.
pub mod actions;
mod autosave;
mod update_batch;

use crate::presentation::{NodePresentation, PresentationField};
use crate::{
    config::Config,
    protocol::{
        ApiError, AttachmentListArgs, AttachmentRemoveArgs, Command, ContextEditAction,
        ContextEditArgs, HistorySearchArgs, IndexArgs, IndexScope, StatusArgs, ThreadDeleteArgs,
        ThreadDetails, ThreadForkArgs, ThreadRewindArgs, ThreadSetArgs, ThreadSummary,
        ThreadTarget,
    },
};

pub mod activity;
mod bell;
// Windows uses native console events; retain the Unix decoder for portable tests.
#[cfg_attr(windows, allow(dead_code))]
mod capability_probe;
pub(crate) mod chrome;
mod code_copy;
#[cfg_attr(windows, allow(dead_code))]
mod terminal_input;
pub(crate) use code_copy::caption as code_copy_caption;
pub use code_copy::{CopyBlock, CopyOffer};
mod command_diagnostics;
mod composer;
mod details;
pub mod live_work;
mod region;
pub mod thread_patch;
pub mod watch;
pub use details::{DetailSourceFacts, DetailSourceSnapshot};
pub(crate) mod draft;
pub use crate::draft::{DraftSnapshot, EditRequestTarget, PasteFold, UiAttachment, ViewAnchor};
mod help;
mod history_interaction;
mod history_items;
pub(crate) mod i18n;
#[cfg(test)]
pub(crate) use history_items::ItemState as PreviewItemState;
pub use history_items::{ItemKey, Preview as ToolPreview};
mod awaiting_human;
mod branches;
mod held_input;
mod input;
mod key_hints;
mod lifecycle;
mod management;
mod message_queue;
mod models;
#[allow(dead_code)]
pub(crate) mod observation_notice;
mod rewind;
pub use message_queue::{PendingMessage, PendingMessages, ReplyTarget, SubmittedMessage};
#[cfg(test)]
mod scroll_characterization_tests;
#[cfg(test)]
mod send_tests;
pub use management::ManagementPopup;
mod motion;
mod operations;

pub(crate) fn operation_catalogue_label(
    id: crate::operations::OperationId,
    language: crate::config::UiLanguage,
) -> String {
    operations::catalogue_label(id, language)
}
mod overlay;
mod popup;
mod popup_motion;
mod presentation;
#[cfg(test)]
mod program_status_tests;
mod redraw;
pub mod startup;
mod terminal_guard;
pub mod termination;
pub(crate) mod text_width;
#[cfg(all(test, unix))]
mod text_width_pty_tests;
pub(crate) mod theme;
use terminal_guard::TerminalGuard;
mod thread_deletion;
mod threads;
mod view;
use draft::{adjust_folds, prev_grapheme};
pub use threads::ThreadDisplayTime;
use view::{NavEvent, ReadEvent};
pub use view::{Navigation, ThreadView};
pub use watch::{
    BrowserMode, DescendantCount, PreparedWatchDetail, WatchActionTarget, WatchPageInfo,
    WatchSummary,
};

use crossterm::{
    event::{
        self, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyCode,
        KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind,
    },
    execute,
    terminal::{self, EnterAlternateScreen},
};
use ratatui::{
    Frame, Terminal,
    layout::{Constraint, Direction, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

/// One bounded, transient source window used only to verify a completion anchor.
#[derive(Clone, Debug)]
pub struct StreamRebase {
    pub thread_id: String,
    pub generation: u64,
    pub view_revision: u64,
    pub node_id: String,
    pub source: UiNode,
    pub anchor: ViewAnchor,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UiNode {
    pub node_id: String,
    pub role: String,
    pub text: String,
    pub base_char_offset: usize,
    pub total_chars: usize,
    #[serde(default)]
    pub reasoning_ranges: Vec<(usize, usize)>,
    #[serde(default)]
    pub presentation: NodePresentation,
}
impl UiNode {
    pub(crate) fn tool_stub(&self) -> Option<Self> {
        let blocks = self
            .presentation
            .blocks
            .iter()
            .filter_map(|block| {
                Some(crate::presentation::PresentationBlock {
                    kind: block.kind.clone(),
                    tool: Some(block.tool.clone()?),
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let notice_fields = self
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .cloned()
            .collect::<Vec<_>>();
        if blocks.is_empty() && notice_fields.is_empty() {
            return None;
        }
        Some(Self {
            node_id: self.node_id.clone(),
            role: self.role.clone(),
            text: String::new(),
            base_char_offset: 0,
            total_chars: 0,
            reasoning_ranges: vec![],
            presentation: NodePresentation {
                kind: self.presentation.kind.clone(),
                title: if notice_fields.is_empty() {
                    String::new()
                } else {
                    self.presentation.title.clone()
                },
                blocks,
                fields: notice_fields,
                ..Default::default()
            },
        })
    }
    fn refresh_tools(&mut self, source: &Self) -> bool {
        if self.node_id != source.node_id {
            return false;
        }
        let old = self
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .collect::<Vec<_>>();
        let incoming = source
            .presentation
            .fields
            .iter()
            .filter(|f| f.key.starts_with("/ui_notice/"))
            .collect::<Vec<_>>();
        let has_notice = !old.is_empty() || !incoming.is_empty();
        let mut changed = old != incoming;
        if has_notice {
            let current = &mut self.presentation.ui_messages;
            let next = &source.presentation.ui_messages;
            if current.notice != next.notice || current.source_error != next.source_error {
                current.notice.clone_from(&next.notice);
                current.source_error.clone_from(&next.source_error);
                changed = true;
            }
        }
        if old != incoming {
            self.presentation
                .fields
                .retain(|f| !f.key.starts_with("/ui_notice/"));
            self.presentation
                .fields
                .extend(incoming.into_iter().cloned());
        }
        if changed {
            self.presentation.bound_metadata();
        }
        for block in &mut self.presentation.blocks {
            if let Some(tool) = &mut block.tool
                && let Some(incoming) = source
                    .presentation
                    .blocks
                    .iter()
                    .filter_map(|block| block.tool.as_ref())
                    .find(|next| next.call_id == tool.call_id)
                && tool != incoming
            {
                *tool = incoming.clone();
                changed = true;
            }
        }
        // A paused source keeps its canonical body/offsets. Adopt only the
        // bounded per-call display tail and facts returned by the same reader.
        for marker in source
            .presentation
            .fields
            .iter()
            .filter(|field| field.key.starts_with("/ui_raw_stream_preview/"))
        {
            let call = marker
                .key
                .strip_prefix("/ui_raw_stream_preview/")
                .expect("filtered marker");
            let old_count = self.presentation.fields.len();
            self.presentation
                .fields
                .retain(|field| field.key != format!("/ui_raw_stream_preview_error/{call}"));
            changed |= old_count != self.presentation.fields.len();
            let Some(incoming) = source
                .presentation
                .blocks
                .iter()
                .filter_map(|block| block.tool.as_ref())
                .find(|tool| tool.call_id == call)
            else {
                continue;
            };
            let matching = |block: &crate::presentation::PresentationBlock| {
                block
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.call_id == call && tool.group_id == incoming.group_id)
            };
            let Some(origin) = self
                .presentation
                .blocks
                .iter()
                .find(|block| matching(block))
            else {
                continue;
            };
            let span = (origin.source_start, origin.source_end);
            let mut replacements = source
                .presentation
                .blocks
                .iter()
                .filter(|block| {
                    matching(block)
                        && block.kind == crate::presentation::BlockKind::ToolResult
                        && block.stream.is_some()
                        && !block.source_exact
                })
                .cloned()
                .map(|mut block| {
                    block.source_start = span.0;
                    block.source_end = span.1;
                    block
                })
                .collect::<Vec<_>>();
            let current = self
                .presentation
                .blocks
                .iter()
                .filter(|block| {
                    matching(block) && block.kind == crate::presentation::BlockKind::ToolResult
                })
                .collect::<Vec<_>>();
            if current == replacements.iter().collect::<Vec<_>>() {
                continue;
            }
            let old = std::mem::take(&mut self.presentation.blocks);
            let mut inserted = false;
            for block in old {
                let matches = matching(&block);
                if !(matches && block.kind == crate::presentation::BlockKind::ToolResult) {
                    self.presentation.blocks.push(block);
                }
                if matches && !inserted {
                    self.presentation.blocks.append(&mut replacements);
                    inserted = true;
                }
            }
            changed = true;
        }
        for field in source.presentation.fields.iter().filter(|field| {
            field.key.starts_with("/ui_raw_stream_preview/")
                || field.key.starts_with("/ui_raw_stream_preview_error/")
        }) {
            if let Some(existing) = self
                .presentation
                .fields
                .iter_mut()
                .find(|existing| existing.key == field.key)
            {
                if existing != field {
                    *existing = field.clone();
                    changed = true;
                }
            } else {
                self.presentation.fields.push(field.clone());
                changed = true;
            }
        }
        if changed {
            self.presentation.projection_stamp = None;
            self.presentation.bound_metadata();
        }
        changed
    }
    fn same_projection(&self, other: &Self) -> bool {
        self.node_id == other.node_id
            && self.presentation.projection_stamp.is_some()
            && self.presentation.projection_stamp == other.presentation.projection_stamp
    }
    /// A failed repeat read must not shrink a paused viewport's known preview.
    /// Keep only the bounded display copy, while publishing the latest read error.
    fn preserve_preview_on_transient_failure(&mut self, previous: &mut Self) {
        use crate::presentation::{BlockKind, OutputStream, PresentationKind};
        let verified = |block: &crate::presentation::PresentationBlock| {
            block.kind == BlockKind::ToolResult
                && matches!(
                    block.stream,
                    Some(OutputStream::Stdout | OutputStream::Stderr)
                )
        };
        if self.node_id != previous.node_id
            || self.text != previous.text
            || self.base_char_offset != previous.base_char_offset
            || self.total_chars != previous.total_chars
            || self.presentation.kind != PresentationKind::ToolResult
            || previous.presentation.kind != PresentationKind::ToolResult
            || !previous.presentation.blocks.iter().any(verified)
            || self.presentation.blocks.iter().any(verified)
            || !self.presentation.fields.iter().any(|field| {
                field.key == "/ui_raw_stream_preview_error" && field.value == "IoFailed"
            })
        {
            return;
        }
        self.presentation.projection_stamp = None;
        self.presentation.blocks = std::mem::take(&mut previous.presentation.blocks);
        self.presentation.links = std::mem::take(&mut previous.presentation.links);
        self.presentation.details_omitted |= previous.presentation.details_omitted;
        self.presentation.metadata_limited |= previous.presentation.metadata_limited;
        self.presentation.body_omitted_chars = previous.presentation.body_omitted_chars;
        if let Some(note) = self
            .presentation
            .fields
            .iter_mut()
            .find(|field| field.key == "/ui_raw_stream_preview")
        {
            note.value = "保持済みの表示用コピーを継続表示。今回のraw再取得はIoFailed。現在のraw可用性は未確認。".into();
        }
    }
    fn metadata_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            .saturating_add(self.node_id.capacity())
            .saturating_add(self.role.capacity())
    }
    fn evict_body(&mut self) {
        self.text = String::new();
        self.reasoning_ranges = Vec::new();
        let kind = self.presentation.kind.clone();
        let event_class = self.presentation.event_class;
        let read_revision = self.presentation.read_revision;
        self.presentation.clear();
        self.presentation.kind = kind;
        self.presentation.event_class = event_class;
        self.presentation.read_revision = read_revision;
        self.presentation.body_evicted = true;
    }
    fn cached_bytes(&self) -> usize {
        self.presentation
            .retained_bytes()
            .saturating_sub(std::mem::size_of::<NodePresentation>())
            .saturating_add(self.text.capacity())
            .saturating_add(
                self.reasoning_ranges
                    .capacity()
                    .saturating_mul(std::mem::size_of::<(usize, usize)>()),
            )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ReceiptStatus {
    Accepting,
    Unknown,
    Accepted,
    Preparing,
    Held,
    Applied,
    Failed,
    Cancelled,
    Completed,
}
#[derive(Clone, Debug)]
pub struct RecalledPrompt {
    pub ordinal: u64,
    pub node_id: String,
    pub text: String,
}
/// Identity of a UI display request; it never cancels a durable operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagementContext {
    pub epoch: u64,
    pub owner_draft: String,
    pub owner_thread: Option<String>,
}
/// Correlates a slash operation with its immutable UI input, never a core receipt.
#[derive(Clone, Debug)]
pub struct CommandSubmission {
    pub draft_id: String,
    pub revision: u64,
}
/// Copy extent is UI metadata; original text and core receipts are unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyScope {
    OriginalPage { has_more: bool },
    ManagementPage { has_more: bool },
    Value,
    Body,
    CodeBlock { index: usize },
}
#[derive(Clone, Debug)]
pub struct ToolObservation {
    pub revision: u64,
    pub view_revision: u64,
    pub nodes: Vec<UiNode>,
}
/// A pending clipboard action is the only strong owner of its retention pin.
#[derive(Clone, Debug, Default)]
pub struct ClipboardPastePin(Arc<()>);

#[derive(Clone, Debug)]
pub enum UiAction {
    NativeMemoryObservation {
        action: Box<UiAction>,
        caches: serde_json::Value,
    },
    ExternalObserved {
        generation: u64,
    },
    ProgramStatusSeen {
        thread_id: String,
        run_id: String,
    },

    ObserveBrowser {
        generation: u64,
        filter: String,
        selected: Option<String>,
        visible: bool,
        mode: BrowserMode,
        descendant_root: Option<String>,
        detail_ids: Vec<String>,
        detail_parent_ids: Vec<String>,
    },
    ObserveDescendants {
        generation: u64,
        roots: Vec<String>,
    },
    WatchAction(WatchActionTarget),
    /// Archive or unarchive one Thread and its descendants from the Thread list.
    ArchiveThreads {
        thread_id: String,
        archive: bool,
    },
    ObserveLiveWork {
        thread_id: String,
        generation: u64,
        revision: u64,
        executions: Vec<String>,
        open: Option<String>,
    },
    SelectAgents {
        request_id: String,
        draft_id: String,
        generation: u64,
        args: crate::protocol::ThreadCreateArgs,
    },
    ThreadDeletion {
        request_id: u64,
        args: ThreadDeleteArgs,
        execute: bool,
    },
    ManagementIntent {
        context: ManagementContext,
        action: Box<UiAction>,
    },
    RefreshTools {
        thread_id: String,
        generation: u64,
        revision: u64,
        view_revision: u64,
        nodes: Vec<UiNode>,
    },
    ClearToolObservation {
        thread_id: String,
        generation: u64,
    },
    SubmittedCommand {
        submission: CommandSubmission,
        action: Box<UiAction>,
    },
    FollowManagement {
        request_id: u64,
        pointer: String,
        mode: ManagementFollow,
    },
    LoadReceived {
        thread_id: String,
        cursor: Option<String>,
    },
    LoadModels {
        connection: String,
        request_id: u64,
    },
    RecallInput {
        thread_id: String,
        generation: u64,
        request_id: u64,
        before_ordinal: Option<u64>,
        before_node_id: Option<String>,
        older: bool,
    },
    RenderWidth {
        width: u16,
    },
    CopyText {
        text: String,
        scope: CopyScope,
    },
    LoadCopyChoices {
        node_id: String,
        request_id: u64,
        cancel: tokio_util::sync::CancellationToken,
    },
    LoadOriginal {
        node_id: String,
        cursor: Option<String>,
        request_id: u64,
    },
    LoadManagementDetail {
        request_id: u64,
        detail_request_id: u64,
        pointer: String,
        cursor: Option<String>,
    },
    CancelWait,
    /// The F8 management view closed: its shown result is not read again.
    ManagementClosed,
    CancelMessages {
        message_ids: Vec<String>,
        target: DraftRecoveryTarget,
    },
    ListRestore {
        thread_id: Option<String>,
        generation: u64,
        request_id: u64,
    },
    RestoreArchive {
        archive_id: String,
        target: DraftRecoveryTarget,
    },
    InterruptTurn {
        thread_id: String,
        turn_id: String,
    },
    Send {
        generation: u64,
        selection_revision: u64,

        snapshot: Option<Box<DraftSnapshot>>,
        draft_id: String,
        revision: u64,
        thread_id: Option<String>,
        cwd: PathBuf,
        text: String,
        attachments: Vec<UiAttachment>,
        connection: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    LoadEditRequest {
        thread_id: String,
        node_id: String,
        generation: u64,
        draft_revision: u64,
    },
    /// `thread rewind` for the one-key rewind (#246): first as `--dry-run` for
    /// the confirmation, then (Y) for real. The result returns as `RewindResult`.
    Rewind {
        request_id: u64,
        args: ThreadRewindArgs,
    },
    /// One page of `thread branches` for the branch panel (#237).
    LoadBranches {
        thread_id: String,
        request_id: u64,
        cursor: Option<String>,
    },
    SendEdited {
        generation: u64,
        selection_revision: u64,

        snapshot: Option<Box<DraftSnapshot>>,
        draft_id: String,
        revision: u64,
        source_thread_id: String,
        source_node_id: String,
        cwd: PathBuf,
        text: String,
        attachments: Vec<UiAttachment>,
        connection: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    ReloadAttachments {
        thread_id: String,
    },
    IndexPreview {
        args: IndexArgs,
        attempt: u64,
    },
    ClientOperation(Box<crate::client_operation::ClientOperation>),
    ConfirmedIndex {
        command: Command,
        attempt: u64,
    },
    Manage(Command),
    Command(Command),
    RestoreSnapshot {
        draft_id: String,
        revision: u64,
        node_id: String,
        thread_id: String,
        expected_revision: u64,
    },
    LoadHistoryWindow {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        ordinal: u64,
        char_offset: usize,
        from_end: bool,
        selection_revision: u64,
    },
    RebaseStream(Box<StreamRebase>),
    RebaseHistory {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        anchor: ViewAnchor,
    },
    LoadThreads {
        cursor: Option<String>,
        filter: String,
        generation: u64,
        mode: BrowserMode,
        archived: crate::protocol::ArchivedFilter,
        descendant_root: Option<String>,
    },
    SelectThread {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        known_view: Option<(ViewAnchor, bool)>,
    },
    ActivateDraft {
        draft_id: String,
    },
    ClipboardDecision {
        draft_id: String,
        attachment_id: String,
        accepted: bool,
    },
    DraftAttachments {
        draft_id: String,
        revision: u64,
        attachment_ids: Vec<String>,
    },
    LoadDetailLinks {
        thread_id: String,
        generation: u64,
        request_id: u64,
        node_ids: Vec<String>,
    },
    LoadToolPreview {
        thread_id: String,
        generation: u64,
        key: ItemKey,
        request_revision: u64,
        cancel: tokio_util::sync::CancellationToken,
        limit_bytes: usize,
        source_node_id: String,
        group_id: Option<String>,
        call_id: String,
    },
    LoadNodeWindow {
        thread_id: String,
        generation: u64,
        node_id: String,
        char_offset: usize,
        view_revision: u64,
    },
    LoadHistory {
        thread_id: String,
        generation: u64,
        before_cursor: Option<String>,
    },
    SaveDraft {
        thread_id: String,
        draft: DraftSnapshot,
        anchor: ViewAnchor,
        follow: bool,
    },
    Copy {
        node_id: String,
        code_block: Option<usize>,
    },
    CopySelected {
        node_id: String,
        code_block: Option<usize>,
        source_hash: String,
    },
    PasteImage {
        pin: ClipboardPastePin,
        draft_id: String,
        revision: u64,
        thread_id: Option<String>,
        position: usize,
    },
    Cancel {
        thread_id: String,
    },
    Background {
        thread_id: String,
        execution_id: String,
    },
    ReconnectCompose,
    Quit,
    ForceQuit,
    WaitForShutdown,
}
// Queue capacity is finite; keeping snapshots inline avoids changing the public
// worker protocol while heap-backed bodies remain separately byte-limited.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub struct DraftRecoveryTarget {
    pub draft_id: String,
    pub revision: u64,
    pub generation: u64,
    pub thread_id: Option<String>,
}
/// Provider-reported tokens of the latest adopted attempt; `None` is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextUsage {
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum UiUpdate {
    WatchDetails {
        generation: u64,
        read_sequence: u64,
        details: Vec<PreparedWatchDetail>,
        missing_ids: Vec<String>,
    },
    Descendants {
        generation: u64,
        read_sequence: u64,
        counts: Vec<DescendantCount>,
        error: Option<String>,
    },

    ProgramStatus(crate::program_status::Snapshot),

    BrowserPatch {
        patch: Box<thread_patch::BrowserPatch>,
    },
    BrowserPatchFailed {
        generation: u64,
        error: String,
    },
    BrowserResync {
        generation: u64,
        reason: String,
        reason_en: Option<String>,
    },
    LiveWorkObserved {
        thread_id: String,
        generation: u64,
        revision: u64,
        markers: Vec<(String, Instant)>,
    },
    LiveWorkPreview {
        thread_id: String,
        generation: u64,
        revision: u64,
        execution_id: String,
        result: Result<live_work::LiveOutputPreview, String>,
    },
    CurrentView {
        generation: u64,
        details: ThreadDetails,
        context_usage: ContextUsage,
        history: Box<UiUpdate>,
        received: Option<Box<UiUpdate>>,
        tool_facts: Option<ToolObservation>,
        committed: Vec<(String, String)>,
    },
    SendOperation {
        draft_id: String,
        revision: u64,
        operation_id: String,
    },
    ExactSubmission {
        operation_id: String,
        draft_id: String,
        revision: u64,
        generation: u64,
        thread_id: String,
        message_id: String,
    },
    SavedMessagePending {
        draft_id: String,
        revision: u64,
        generation: u64,
        thread_id: String,
    },
    SavedMessage {
        draft_id: String,
        revision: u64,
        generation: u64,
        thread_id: String,
        status: ReceiptStatus,
        history: Box<UiUpdate>,
    },
    DraftRecovery {
        target: DraftRecoveryTarget,
        draft: Option<Box<DraftSnapshot>>,
        message: String,
        notification_id: Option<String>,
    },
    RestoreArchives {
        thread_id: Option<String>,
        generation: u64,
        request_id: u64,
        entries: Vec<(String, String)>,
        error: Option<String>,
    },
    AgentsSelected {
        request_id: String,
        draft_id: String,
        generation: u64,
        result: Result<ThreadDetails, crate::protocol::ApiError>,
    },
    ThreadDeletion {
        request_id: u64,
        args: ThreadDeleteArgs,
        execute: bool,
        result: Result<ThreadDeletionReply, crate::protocol::ApiError>,
    },
    /// Committed recovery transition from any Thread, independent of selection.
    RecoveryBell,
    ScopedManagement {
        context: ManagementContext,
        update: Box<UiUpdate>,
    },
    ToolFacts {
        thread_id: String,
        generation: u64,
        revision: u64,
        result: Result<Vec<UiNode>, String>,
    },
    CommandOutcome {
        submission: CommandSubmission,
        result: Result<(), ApiError>,
    },
    DraftIndexPause {
        pause: Option<crate::index::PauseReason>,
    },
    Activity {
        thread_id: String,
        generation: u64,
        epoch: u64,
        snapshot: activity::ActivitySnapshot,
        observed_at: Instant,
    },
    ModelReceive {
        thread_id: String,
        generation: u64,
        attempt_id: String,
        observed_at: Instant,
    },
    ActivityUnavailable {
        thread_id: String,
        generation: u64,
        epoch: u64,
    },
    Models {
        request_id: u64,
        completed_at: chrono::DateTime<chrono::Utc>,
        result: Result<Vec<String>, String>,
    },
    RecalledInput {
        thread_id: String,
        generation: u64,
        request_id: u64,
        result: Result<Option<RecalledPrompt>, String>,
    },
    CopyChoices {
        node_id: String,
        request_id: u64,
        result: Result<CopyOffer, String>,
    },
    OriginalPage {
        request_id: u64,
        body: crate::protocol::HistoryBody,
        display: Vec<Line<'static>>,
    },
    ExternalManagement {
        generation: u64,
        owner: String,
        update: Box<UiUpdate>,
    },
    StructuredManagement {
        /// True only for a Status overview; operation receipt lookup is a general report.
        work_status: bool,
        request_id: u64,
        title: String,
        fields: Vec<PresentationField>,
        omitted: bool,
    },
    /// The shown result read again; it replaces the fields where they stand.
    ManagementRefreshed {
        work_status: bool,
        request_id: u64,
        fields: Vec<PresentationField>,
        omitted: bool,
    },
    ManagementDetailFailure {
        request_id: u64,
        detail_request_id: u64,
        pointer: String,
        error: String,
    },
    ManagementDetail {
        request_id: u64,
        detail_request_id: u64,
        pointer: String,
        text: String,
        next_cursor: Option<String>,
    },

    Initialize {
        cwd: PathBuf,
    },
    ThreadListFailed {
        generation: u64,
        error: String,
    },
    ThreadsArchived {
        archive: bool,
        result: Result<usize, ApiError>,
    },
    Threads {
        generation: u64,
        read_sequence: u64,
        requested_cursor: Option<String>,
        threads: Vec<ThreadSummary>,
        display_times: Vec<ThreadDisplayTime>,
        next_cursor: Option<String>,
        watch_summaries: Vec<WatchSummary>,
        watch_page: Option<WatchPageInfo>,
        notice: Option<String>,
    },
    Thread {
        generation: u64,
        details: ThreadDetails,
        draft: Option<DraftSnapshot>,
    },
    OwnerDisconnected(ApiError),
    StorageFailed {
        thread_id: String,
        message: String,
    },
    DraftViewSaved {
        thread_id: String,
        draft_id: String,
        revision: u64,
        cursor: usize,
        anchor: ViewAnchor,
        follow: bool,
        anchor_refusal: Option<crate::protocol::DraftAnchorRefusal>,
    },
    DraftSaveFailed {
        thread_id: String,
        message: String,
    },
    ReceiptSource {
        draft_id: String,
        revision: u64,
        node_id: String,
    },
    DraftSourceSaved {
        draft_id: String,
        source: crate::draft::RestoredSource,
    },
    RestoredSnapshot {
        source: crate::draft::RestoredSource,
        draft_id: String,
        revision: u64,
        expected_revision: u64,
        text: String,
        attachments: Vec<UiAttachment>,
    },
    LoadFailed {
        thread_id: String,
        generation: u64,
        view_revision: Option<u64>,
        message: String,
    },
    HistoryInvalidated {
        thread_id: String,
        generation: u64,
        view_revision: Option<u64>,
    },
    HistoryWindow {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        nodes: Vec<UiNode>,
        pending: PendingMessages,
        read_revision: u64,
        first_ordinal: u64,
        selection_revision: u64,
        total_nodes: u64,
        anchor: ViewAnchor,
    },
    History {
        thread_id: String,
        generation: u64,
        nodes: Vec<UiNode>,
        pending: PendingMessages,
        read_revision: u64,
        before_cursor: Option<String>,
        append: bool,
        first_ordinal: u64,
        selection_revision: u64,
        total_nodes: u64,
    },
    Receipt {
        draft_id: String,
        revision: u64,
        thread_id: Option<String>,
        status: ReceiptStatus,
        message: Option<String>,
    },
    StreamCommitted {
        thread_id: String,
        generation: u64,
        attempt_id: String,
        node_id: String,
    },
    Stream {
        thread_id: String,
        generation: u64,
        node_id: String,
        role: String,
        text: String,
        base_char_offset: usize,
        total_chars: usize,
        reasoning_ranges: Vec<(usize, usize)>,
        presentation: NodePresentation,
        ack: Option<Arc<tokio::sync::Notify>>,
    },
    HistoryRebaseNotice {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        anchor: ViewAnchor,
        message: String,
    },
    ReceivedList {
        title: String,
        fields: Vec<PresentationField>,
    },
    IncompleteResponses {
        thread_id: String,
        generation: u64,
        selection_revision: u64,
        view_revision: Option<u64>,
        root_revision: u64,
        // A saved preview belongs after this selected node, never at the tail
        // of an unrelated history page. This is not a canonical ordinal.
        nodes: Vec<(String, UiNode)>,
    },
    PreviewEnded {
        thread_id: String,
        generation: u64,
        attempts: Vec<String>,
    },
    PreviewGap {
        thread_id: String,
        generation: u64,
    },
    StreamSettled {
        thread_id: String,
        generation: u64,
        attempt_id: String,
        received_source: Option<(String, String)>,
        ack: Option<Arc<tokio::sync::Notify>>,
    },
    ViewState {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        anchor: ViewAnchor,
        follow: bool,
    },
    DetailSourcesChanged {
        thread_id: String,
        generation: u64,
    },
    DetailLinks {
        thread_id: String,
        generation: u64,
        request_id: u64,
        result: Result<DetailSourceSnapshot, String>,
    },
    ToolPreview {
        thread_id: String,
        generation: u64,
        key: ItemKey,
        request_revision: u64,
        result: Result<ToolPreview, String>,
    },
    NodeWindow {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        node: UiNode,
    },
    DraftStatus {
        draft_id: String,
        text: String,
    },
    TerminalRequest {
        bytes: Vec<u8>,
    },
    Status {
        thread_id: Option<String>,
        text: String,
    },
    ClipboardPasteSettled {
        pin: ClipboardPastePin,
        draft_id: String,
        revision: u64,
        attachment: Option<UiAttachment>,
    },
    Progress {
        thread_id: String,
        tool_calls: u64,
        cancelled_calls: u64,
        counts_capped: bool,
        state: String,
    },
    BranchesLoaded {
        request_id: u64,
        append: bool,
        result: Result<serde_json::Value, String>,
    },
    RewindResult {
        request_id: u64,
        args: ThreadRewindArgs,
        result: Result<serde_json::Value, String>,
    },
    EditRequestLoaded {
        thread_id: String,
        node_id: String,
        generation: u64,
        draft_revision: u64,
        selection_revision: u64,
        text: String,
        attachments: Vec<UiAttachment>,
        run_id: Option<String>,
    },
    Management {
        title: String,
        text: String,
    },
    IndexPreviewReady {
        args: IndexArgs,
        attempt: u64,
        text: String,
    },
    IndexPreviewFailed {
        args: IndexArgs,
        attempt: u64,
        error: String,
    },
    ShutdownProgress {
        elapsed_ms: u64,
        detail: String,
        force_available: bool,
    },
    ForceShutdown,
    Shutdown,
}
#[derive(Clone, Debug)]
pub struct PendingSend {
    cleared_draft: Option<DraftSnapshot>,
    restored_revision: Option<u64>,
    pub snapshot: DraftSnapshot,
    pub status: ReceiptStatus,
    pub message: Option<String>,
    pub source_node_id: Option<String>,
    pub operation_id: Option<String>,
    send: Option<SendProgress>,
}
#[derive(Clone, Debug)]
struct SendProgress {
    started_at: Instant,
    reflected: bool,
}
#[derive(Clone, Debug)]
pub struct ManagementView {
    pub title: String,
    pub text: String,
    pub scroll: u16,
}
#[derive(Clone, Debug)]
pub enum ThreadDeletionReply {
    Preview(serde_json::Value, chrono::DateTime<chrono::Utc>),
    Deleted(Vec<String>),
}
#[derive(Clone, Debug)]
enum Confirmation {
    Watch(WatchActionTarget),
    ThreadDeletion(thread_deletion::DeletionDialog),
    /// One-key rewind (#246): the owner's dry-run facts, executed on Y.
    Rewind {
        args: ThreadRewindArgs,
        facts: rewind::RewindFacts,
    },
    Index {
        command: Command,
        detail: String,
        attempt: u64,
    },
    Operation {
        command: Command,
        detail: String,
    },
    ForceQuit,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiExitReason {
    Normal,
    Forced,
}

fn details_refresh_failure(language: crate::config::UiLanguage, message: &str) -> String {
    match language {
        crate::config::UiLanguage::En => {
            text_width::glyphs::formatted!(
                "Refresh failed · Previous observation: {message}",
                "Refresh failed | Previous observation: {message}"
            )
        }
        crate::config::UiLanguage::Ja => text_width::glyphs::formatted!(
            "更新失敗 · 前回の観測値: {message}",
            "更新失敗 | 前回の観測値: {message}"
        ),
    }
}

impl UiUpdate {
    /// Prepare a raw page's display on a presentation worker, before UI delivery.
    pub fn original_page(request_id: u64, body: crate::protocol::HistoryBody) -> Self {
        let display = details::original_page_lines(&body);
        Self::OriginalPage {
            request_id,
            body,
            display,
        }
    }

    /// Prepare localized display on a presentation worker without changing the raw page.
    pub fn original_page_localized(
        request_id: u64,
        body: crate::protocol::HistoryBody,
        language: crate::config::UiLanguage,
    ) -> Self {
        let display = details::original_page_lines_for(&body, language);
        Self::OriginalPage {
            request_id,
            body,
            display,
        }
    }
}

// Cache keys contain revisions rather than copies or hashes of retained source
// bodies. Normal input/status drawing therefore does no history-body scan.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct HistoryLayoutKey {
    language: crate::config::UiLanguage,
    terminal_width: Option<u8>,
    view: String,
    thread: Option<String>,
    history_revision: u64,
    selection_revision: u64,
    anchor: Option<String>,
    expanded: Vec<String>,
    items_revision: u64,
    focused_item: Option<ItemKey>,
    describe_calls: bool,
    palette: theme::Palette,
    width: u16,
}
struct HistoryLayout {
    text: String,
    styled: Vec<Line<'static>>,
    lines: usize,
    targets: Vec<Arc<str>>,
    sources: Vec<presentation::RowSource>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RenderUnitKey {
    thread: Option<String>,
    language: crate::config::UiLanguage,
    terminal_width: Option<u8>,
    start: usize,
    end: usize,
    width: u16,
    stamps: Vec<([u8; 32], usize, usize)>,
    expanded: Vec<bool>,
    preceding_links: Vec<Arc<str>>,
    item: Option<ItemKey>,
    block_index: usize,
    item_revision: u64,
    focused: bool,
    describe_calls: bool,
    dependency: Option<usize>,
    palette: theme::Palette,
}
impl RenderUnitKey {
    fn new(
        view: &ThreadView,
        start: usize,
        end: usize,
        width: u16,
        links: &[Arc<str>],
    ) -> Option<Self> {
        Some(Self {
            language: view.language,
            terminal_width: text_width::terminal_width_observation(),
            thread: view.thread_id.clone(),
            start,
            end,
            width,
            stamps: view.nodes()[start..end]
                .iter()
                .map(|node| {
                    node.presentation
                        .projection_stamp
                        .map(|stamp| (stamp, node.base_char_offset, node.total_chars))
                })
                .collect::<Option<Vec<_>>>()?,
            expanded: view.nodes()[start..end]
                .iter()
                .map(|node| view.reasoning_expanded.contains(&node.node_id))
                .collect(),
            preceding_links: links.to_vec(),
            item: None,
            block_index: usize::MAX,
            item_revision: view.nodes()[start..end]
                .iter()
                .map(|node| {
                    view.items
                        .cache_revision(&ItemKey::Node(node.node_id.clone()))
                })
                .max()
                .unwrap_or(0),
            dependency: None,
            focused: false,
            describe_calls: view.describe_calls,
            palette: view.palette,
        })
    }
    fn item(
        view: &ThreadView,
        primary: usize,
        block_index: usize,
        dependency: Option<usize>,
        key: &ItemKey,
        width: u16,
        links: &[Arc<str>],
    ) -> Option<Self> {
        let mut result = Self::new(view, primary, primary + 1, width, links)?;
        result.item = Some(key.clone());
        result.focused = view.items.active && view.items.focus.as_ref() == Some(key);
        result.block_index = block_index;
        result.item_revision = view.items.cache_revision(key);
        result.dependency = dependency;
        if let Some(index) = dependency.filter(|index| *index != primary) {
            let node = view.nodes().get(index)?;
            result.stamps.push((
                node.presentation.projection_stamp?,
                node.base_char_offset,
                node.total_chars,
            ));
        }
        Some(result)
    }
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.thread.as_ref().map_or(0, String::capacity)
            + self.stamps.capacity() * std::mem::size_of::<([u8; 32], usize, usize)>()
            + self.item.as_ref().map_or(0, history_interaction::key_bytes)
            + self.expanded.capacity()
            + self.preceding_links.capacity() * std::mem::size_of::<Arc<str>>()
            + self
                .preceding_links
                .iter()
                .map(|link| link.len())
                .sum::<usize>()
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum LayoutKey {
    History(HistoryLayoutKey),
    Unit(RenderUnitKey),
    Popup(popup::RasterKey),
}
enum LayoutValue {
    History(Arc<HistoryLayout>),
    Popup(ratatui::buffer::Buffer, Arc<()>),
}
struct LayoutEntry {
    value: LayoutValue,
    bytes: usize,
    touched: Instant,
}
impl LayoutEntry {
    fn pinned(&self, frame: Option<Instant>) -> bool {
        match &self.value {
            LayoutValue::History(_) => frame.is_some_and(|frame| self.touched >= frame),
            LayoutValue::Popup(_, pin) => Arc::strong_count(pin) > 1,
        }
    }
}
#[derive(Default)]
struct HistoryLayoutCache {
    entries: BTreeMap<LayoutKey, LayoutEntry>,
    bytes: usize,
    budget: usize,
    #[cfg(test)]
    builds: usize,
    #[cfg(test)]
    unit_hits: usize,
    #[cfg(test)]
    unit_builds: usize,
    #[cfg(test)]
    popup_builds: usize,
}
impl HistoryLayoutKey {
    fn new(view_key: &str, view: &ThreadView, width: u16, _height: u16) -> Self {
        Self {
            language: view.language,
            terminal_width: text_width::terminal_width_observation(),
            view: view_key.into(),
            thread: view.thread_id.clone(),
            history_revision: view.history_revision(),
            selection_revision: view.selection_revision,
            anchor: view
                .nodes()
                .get(projection_node_index(view))
                .map(|n| n.node_id.clone()),
            expanded: view.reasoning_expanded.iter().cloned().collect(),
            items_revision: view.items.revision(),
            focused_item: view
                .items
                .active
                .then(|| view.items.focus.clone())
                .flatten(),
            describe_calls: view.describe_calls,
            palette: view.palette,
            width,
        }
    }
    fn bytes(&self) -> usize {
        self.view.capacity()
            + self.thread.as_ref().map_or(0, String::capacity)
            + self
                .focused_item
                .as_ref()
                .map_or(0, history_interaction::key_bytes)
            + self.anchor.as_ref().map_or(0, String::capacity)
            + self.expanded.capacity() * std::mem::size_of::<String>()
            + self.expanded.iter().map(String::capacity).sum::<usize>()
    }
}
impl HistoryLayoutCache {
    fn evict_oldest(&mut self, frame: Instant) -> bool {
        let Some(key) = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.pinned(Some(frame)))
            .min_by_key(|(_, entry)| entry.touched)
            .map(|(key, _)| key.clone())
        else {
            return false;
        };
        self.bytes -= self.entries.remove(&key).unwrap().bytes;
        true
    }
    fn accounting(&self, frame: Option<Instant>) -> (usize, usize) {
        let pinned = self
            .entries
            .values()
            .filter(|entry| entry.pinned(frame))
            .map(|entry| entry.bytes)
            .sum::<usize>();
        (self.bytes - pinned, pinned)
    }
    #[cfg(test)]
    fn evict(&mut self, budget: usize) {
        let boundary = Instant::now();
        while self.bytes > budget && self.evict_oldest(boundary) {}
    }
    fn lookup(&mut self, key: &LayoutKey) -> Option<&LayoutValue> {
        let entry = self.entries.get_mut(key)?;
        entry.touched = Instant::now();
        Some(&entry.value)
    }
    fn admit(&mut self, key: LayoutKey, value: LayoutValue, bytes: usize, budget: usize) {
        if bytes > budget || budget == 0 {
            return;
        }
        if let Some(old) = self.entries.insert(
            key,
            LayoutEntry {
                value,
                bytes,
                touched: Instant::now(),
            },
        ) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
    }
    fn unit(&mut self, key: &RenderUnitKey) -> Option<Arc<HistoryLayout>> {
        let hit = self.history(&LayoutKey::Unit(key.clone()));
        #[cfg(test)]
        {
            self.unit_hits += usize::from(hit.is_some());
        }
        hit
    }
    fn insert_unit(&mut self, key: RenderUnitKey, value: Arc<HistoryLayout>, budget: usize) {
        #[cfg(test)]
        {
            self.unit_builds += 1;
        }
        let bytes = key.bytes();
        self.insert_history(LayoutKey::Unit(key), value, bytes, budget);
    }
    fn remove_deleted(&mut self, threads: &BTreeSet<String>, views: &BTreeSet<String>) {
        let bytes = &mut self.bytes;
        self.entries.retain(|key, entry| {
            let thread = match key {
                LayoutKey::History(key) => &key.thread,
                LayoutKey::Unit(key) => &key.thread,
                LayoutKey::Popup(key) => &key.thread,
            };
            let remove = thread.as_ref().is_some_and(|id| threads.contains(id))
                || matches!(key, LayoutKey::History(key) if views.contains(&key.view));
            if remove {
                *bytes -= entry.bytes;
            }
            !remove
        });
    }
    fn discard_old_revision(&mut self, key: &HistoryLayoutKey) {
        let bytes = &mut self.bytes;
        self.entries.retain(|old, entry| {
            if matches!(old, LayoutKey::History(old) if old.view == key.view
                && (old.history_revision != key.history_revision || old.items_revision != key.items_revision)) {
                *bytes -= entry.bytes;
                false
            } else { true }
        });
    }
    fn history(&mut self, key: &LayoutKey) -> Option<Arc<HistoryLayout>> {
        match self.lookup(key)? {
            LayoutValue::History(history) => Some(Arc::clone(history)),
            LayoutValue::Popup(..) => unreachable!(),
        }
    }
    fn get(&mut self, key: &HistoryLayoutKey) -> Option<Arc<HistoryLayout>> {
        self.history(&LayoutKey::History(key.clone()))
    }
    fn insert(&mut self, key: HistoryLayoutKey, value: Arc<HistoryLayout>, budget: usize) {
        let bytes = key.bytes();
        self.insert_history(LayoutKey::History(key), value, bytes, budget);
    }
    fn insert_history(
        &mut self,
        key: LayoutKey,
        value: Arc<HistoryLayout>,
        key_bytes: usize,
        budget: usize,
    ) {
        let bytes = key_bytes
            + value.text.capacity()
            + presentation::bytes(&value.styled)
            + value.targets.capacity() * std::mem::size_of::<Arc<str>>()
            + value.targets.iter().map(|url| url.len()).sum::<usize>()
            + value.sources.capacity() * std::mem::size_of::<presentation::RowSource>()
            + history_interaction::region_bytes(&value.sources)
            + std::mem::size_of::<HistoryLayout>()
            + std::mem::size_of::<LayoutKey>()
            + std::mem::size_of::<LayoutEntry>()
            + 128;
        self.admit(key, LayoutValue::History(value), bytes, budget);
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ManagementFollow {
    Inspect,
    Read,
    Next,
    Refresh,
}
impl Confirmation {
    fn reader_body_bytes(&self) -> usize {
        match self {
            Self::Operation { detail, .. } | Self::Index { detail, .. } => detail.capacity(),
            Self::ThreadDeletion(dialog) => dialog.reader_body_bytes(),
            Self::Watch(target) => {
                target.thread_id.capacity()
                    + target.run_id.capacity()
                    + target.turn_id.as_ref().map_or(0, String::capacity)
                    + target.execution_id.as_ref().map_or(0, String::capacity)
            }
            Self::Rewind { args, .. } => {
                args.node_id.capacity()
                    + args.thread_id.as_ref().map_or(0, String::capacity)
                    + args.recovery_run_id.as_ref().map_or(0, String::capacity)
            }
            Self::ForceQuit => 0,
        }
    }
    fn sized_area(&self, area: Rect, language: crate::config::UiLanguage) -> Rect {
        if matches!(self, Self::ForceQuit) {
            popup::text_viewport(
                area,
                &[
                    &self.title(language),
                    &self.context(language),
                    &self.footer(language),
                    &self.text(language),
                ],
            )
        } else {
            area
        }
    }
    fn footer(&self, language: crate::config::UiLanguage) -> String {
        if let Some(footer) = overlay::confirmation_footer(self, language) {
            return text_width::glyphs::decorate(footer);
        }
        match self {
            Self::ForceQuit => {
                text_width::glyphs::decorate(&i18n::Message::ForceQuitFooter.render(language))
            }
            Self::ThreadDeletion(dialog) => dialog.footer(),
            _ => unreachable!("confirmation footer is localized by overlay"),
        }
    }
    fn context(&self, language: crate::config::UiLanguage) -> String {
        overlay::confirmation_context(self, language)
            .map(str::to_owned)
            .unwrap_or_else(|| i18n::Message::ForceQuitContext.render(language))
    }
    fn title(&self, language: crate::config::UiLanguage) -> String {
        overlay::confirmation_title(self, language)
            .map(str::to_owned)
            .unwrap_or_else(|| i18n::Message::ForceQuitTitle.render(language))
    }
    fn lines(&self, language: crate::config::UiLanguage) -> Vec<Line<'static>> {
        self.text(language)
            .lines()
            .map(|line| Line::from(line.to_owned()))
            .collect()
    }
    fn text(&self, language: crate::config::UiLanguage) -> String {
        if let Some(text) = overlay::confirmation_text(self, language) {
            return text;
        }
        match self {
            Confirmation::Operation { detail, .. } => detail.clone(),
            Confirmation::ThreadDeletion(dialog) => dialog.text(),
            Confirmation::ForceQuit => i18n::Message::ForceQuitBody.render(language),
            _ => unreachable!("confirmation text is localized by overlay"),
        }
    }
    fn layout(&self, area: Rect, language: crate::config::UiLanguage) -> (String, u16) {
        let area = self.sized_area(area, language);
        let text = self.text(language);
        let width = popup::reader_width(popup::body_area(
            area,
            &self.context(language),
            &self.footer(language),
            None,
        ))
        .max(1);
        let rows = Paragraph::new(text.as_str())
            .wrap(Wrap { trim: false })
            .line_count(width);
        // Border 2 + context 2 + divider 1 + the common footer's at most two rows.
        let overhead = 5 + self.footer(language).lines().count().clamp(1, 2);
        let height = rows.saturating_add(overhead).clamp(8, u16::MAX as usize) as u16;
        (text, height)
    }
    fn page(&self, area: Rect, language: crate::config::UiLanguage) -> u16 {
        let (_, height) = self.layout(area, language);
        let area = self.sized_area(area, language);
        popup::body_area(
            area,
            &self.context(language),
            &self.footer(language),
            Some(height),
        )
        .height
        .saturating_sub(1)
        .max(1)
    }
}
pub struct UiState {
    popup_epoch: u64,
    popup_paint: Option<(overlay::Overlay, u64, popup::PaintBounds)>,
    aux_popup_paint: std::cell::Cell<Option<popup::PaintBounds>>,
    help_cache: popup::Reader,
    confirmation_cache: popup::Reader,
    confirmation_paint_id: [u8; 32],
    palette: theme::Palette,
    diagnostics: Option<crate::diagnostics::Diagnostics>,
    bell: bell::Bell,
    autosave: autosave::Autosave,
    batching_updates: bool,
    retention_pending: bool,
    #[cfg(test)]
    retention_passes: usize,
    animation: activity::Animation,
    key_hints: key_hints::Cache,
    pub views: BTreeMap<String, ThreadView>,
    pub active: String,
    thread_browser: threads::ThreadBrowser,
    descendants: watch::DescendantView,
    pub selection_mode: bool,
    pub live_work_collapsed: bool,
    pub held_input_collapsed: bool,
    pub awaiting_human_collapsed: bool,
    region_owner: held_input::RegionOwner,
    selection_frozen_at: Option<String>,
    pub help_visible: bool,
    // F1 can temporarily cover a popup without discarding its selection/source.
    help_above_popups: bool,
    help_page: help::Page,
    help_scroll: u16,
    viewport: Rect,
    confirmation_scroll: u16,
    pub dirty: bool,
    full_redraw_requested: bool,
    painted_overlays: u16,
    painted_history: Option<redraw::HistoryPaint>,
    lifecycle: lifecycle::Lifecycle,
    // One static UI rejection, no pasted content; cleared by the next input gesture.
    input_notice: Option<&'static str>,
    pub management: management::ManagementPopup,
    confirmation: Option<Confirmation>,
    config: Config,
    startup_cwd: PathBuf,
    initialized: bool,
    generation: u64,
    next_fold: u64,
    deferred_actions: Vec<UiAction>,
    terminal_requests: Vec<Vec<u8>>,
    program_status_pending: Option<crate::program_status::Snapshot>,
    program_status_seen: Option<(String, String)>,
    layout_cache: HistoryLayoutCache,
    popup_layout_frame: Option<Instant>,
    visible_links: Vec<crate::terminal_links::LinkRegion>,
    // Last actually painted source IDs; bounded by the 128-node projection.
    painted_body_nodes: Option<(String, u64, Vec<String>)>,
    render_width: u16,
    render_pending: BTreeSet<(String, u64, u64, String, u16, usize)>,
    omitted_render_retries: BTreeSet<OmittedRenderAttempt>,
    details: Option<details::Details>,
    operations: Option<operations::Operations>,
    models: Option<models::ModelPicker>,
    branches: Option<branches::BranchPanel>,
    next_branches_request: u64,
    /// One-key rewind (#246): the request awaiting the owner, and the undo offer.
    next_rewind_request: u64,
    rewind_pending: Option<u64>,
    rewind_undo: Option<rewind::RewindUndo>,
    /// Selection revision at Y and the confirmed facts, until the result arrives.
    rewind_base: Option<(u64, rewind::RewindFacts)>,
    queue_popup: message_queue::QueuePopup,

    queue_notifications: VecDeque<String>,
    next_model_request: u64,
    next_detail_request: u64,
    next_input_request: u64,
    next_thread_deletion_request: u64,
    thread_deletions_inflight: BTreeMap<String, u64>,
    command_rejected: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct OmittedRenderAttempt {
    thread: String,
    generation: u64,
    node: String,
    start: usize,
    bytes: usize,
    total: usize,
    stamp: Option<[u8; 32]>,
}
impl OmittedRenderAttempt {
    fn matches_source(&self, node: &UiNode) -> bool {
        self.node == node.node_id
            && self.start == node.base_char_offset
            && self.bytes == node.text.len()
            && self.total == node.total_chars
            && self.stamp == node.presentation.projection_stamp
            && !node.presentation.body_evicted
    }
}

// Preserve source-window I/O intent before viewport reconciliation initializes
// or clamps the display row. These facts live for this draw only.
#[derive(Clone, Copy)]
struct RenderPreflight {
    anchor_changed: bool,
    initializing: bool,
}
impl RenderPreflight {
    fn new(view: &ThreadView) -> Self {
        Self {
            anchor_changed: !view.navigation.scroll.initialized()
                || view.navigation.scroll.anchor != view.navigation.anchor
                || view.navigation.scroll.revision != view.history_revision(),
            initializing: !view.navigation.scroll.initialized(),
        }
    }
}

impl UiState {
    fn background_visible_shell(&self) -> Option<UiAction> {
        let thread_id = self.view().thread_id.clone()?;
        let motion::MotionTarget::Shell { execution_id } = motion::select(self.view())? else {
            return None;
        };
        Some(UiAction::Background {
            thread_id,
            execution_id,
        })
    }

    fn no_foreground_shell(&self) -> &'static str {
        i18n::local!(
            self.config.ui.language,
            "前景で実行中のシェルが確認できません",
            "No foreground shell is visible"
        )
    }

    pub fn threads(&self) -> &[ThreadSummary] {
        self.thread_browser.items()
    }
    pub fn thread_selection(&self) -> usize {
        self.thread_browser.selected()
    }
    pub fn threads_visible(&self) -> bool {
        self.thread_browser.visible()
    }
    pub fn thread_filter(&self) -> &str {
        self.thread_browser.filter()
    }
    pub fn threads_next_cursor(&self) -> Option<&str> {
        self.thread_browser.next_cursor()
    }
    pub fn list_generation(&self) -> u64 {
        self.thread_browser.generation()
    }
    pub fn new(config: &Config, cwd: PathBuf) -> Self {
        let palette = theme::Palette::detect(config.ui.palette);
        let mut view = ThreadView::new(config, cwd.clone());
        view.palette = palette;
        let active = view.draft.draft_id.clone();
        let initialized = cwd.is_absolute();
        let mut thread_browser = threads::ThreadBrowser::default();
        thread_browser.set_language(config.ui.language);
        let mut management = management::ManagementPopup::default();
        management.set_language(config.ui.language);
        Self {
            popup_epoch: 0,
            popup_paint: None,
            aux_popup_paint: Default::default(),
            help_cache: popup::Reader::default(),
            confirmation_cache: popup::Reader::default(),
            confirmation_paint_id: [0; 32],
            palette,
            diagnostics: None,
            bell: bell::Bell::default(),
            animation: activity::Animation::new(Instant::now()),
            key_hints: key_hints::Cache::default(),
            views: BTreeMap::from([(active.clone(), view)]),
            active,
            thread_browser,
            descendants: Default::default(),
            selection_mode: false,
            live_work_collapsed: false,
            held_input_collapsed: false,
            awaiting_human_collapsed: false,
            region_owner: held_input::RegionOwner::Live,
            selection_frozen_at: None,
            help_visible: false,
            help_above_popups: false,
            help_page: help::Page::guide(config),
            help_scroll: 0,
            viewport: Rect::default(),
            confirmation_scroll: 0,
            dirty: true,
            full_redraw_requested: false,
            painted_overlays: 0,
            painted_history: None,
            lifecycle: Default::default(),
            input_notice: None,
            management,
            confirmation: None,
            config: config.clone(),
            startup_cwd: cwd,
            initialized,
            command_rejected: false,
            generation: 0,
            next_fold: 1,
            deferred_actions: Vec::new(),
            terminal_requests: Vec::new(),
            program_status_pending: None,
            program_status_seen: None,
            layout_cache: HistoryLayoutCache::default(),
            popup_layout_frame: None,
            visible_links: vec![],
            painted_body_nodes: None,
            render_width: 0,
            render_pending: BTreeSet::new(),
            omitted_render_retries: BTreeSet::new(),
            details: None,
            operations: None,
            models: None,
            branches: None,
            next_branches_request: 0,
            next_rewind_request: 0,
            rewind_pending: None,
            rewind_undo: None,
            rewind_base: None,
            queue_popup: message_queue::QueuePopup::default(),

            queue_notifications: VecDeque::new(),
            next_model_request: 0,
            autosave: Default::default(),
            batching_updates: false,
            retention_pending: false,
            #[cfg(test)]
            retention_passes: 0,
            next_detail_request: 0,
            next_input_request: 0,
            next_thread_deletion_request: 0,
            thread_deletions_inflight: BTreeMap::new(),
        }
    }
    pub fn set_diagnostics(&mut self, diagnostics: crate::diagnostics::Diagnostics) {
        self.diagnostics = Some(diagnostics);
    }
    fn trace_history(&self, trace: crate::diagnostics::UiHistoryTrace) {
        if let Some(diagnostics) = &self.diagnostics {
            diagnostics.record_ui_history(
                trace,
                crate::diagnostics::DiagnosticIds {
                    thread_id: self.view().thread_id.clone(),
                    ..Default::default()
                },
            );
        }
    }
    pub fn view(&self) -> &ThreadView {
        &self.views[&self.active]
    }
    /// Draft, status and viewport edits leave source revisions intact.
    /// Retained history enters through matched updates on its owning view.
    pub fn view_mut(&mut self) -> &mut ThreadView {
        self.active_view_mut()
    }
    fn view_for(&mut self, thread: &str, generation: u64) -> Option<&mut ThreadView> {
        let (key, view) = self
            .views
            .iter_mut()
            .find(|(_, view)| view.matches(thread, generation))?;
        self.autosave.touch(key);
        Some(view)
    }
    fn active_view_mut(&mut self) -> &mut ThreadView {
        self.autosave.touch(&self.active);
        self.views
            .get_mut(&self.active)
            .expect("active view exists")
    }
    // Display-only live work never changes draft/viewport save responsibility.
    fn live_work_mut(&mut self) -> &mut live_work::LiveWorkView {
        &mut self
            .views
            .get_mut(&self.active)
            .expect("active view exists")
            .live_work
    }
    fn prepare_visible_render_width(
        &mut self,
        width: u16,
        visible: &BTreeSet<usize>,
        preflight: RenderPreflight,
    ) {
        if self.render_width != width {
            self.render_width = width;
            self.render_pending.clear();
            self.omitted_render_retries.clear();
            self.deferred_actions.push(UiAction::RenderWidth { width });
        }
        let view = self.view();
        let Some(thread) = view.thread_id.clone() else {
            self.omitted_render_retries.clear();
            return;
        };
        if view.navigation.request().is_some() {
            return;
        }
        let mut retained_attempts = std::mem::take(&mut self.omitted_render_retries);
        let view = self.view();
        let mut working = working_node_ids(view);
        working.extend(
            visible
                .iter()
                .filter_map(|index| view.nodes().get(*index).map(|node| node.node_id.clone())),
        );
        working.sort();
        working.dedup();
        let generation = view.generation;
        let revision = view.navigation.view_revision;
        retained_attempts.retain(|attempt| {
            attempt.thread == thread
                && attempt.generation == generation
                && view.nodes().iter().any(|node| attempt.matches_source(node))
        });
        let requests = view
            .nodes()
            .iter()
            .filter(|node| working.contains(&node.node_id) && !view.closed_tool_source(node))
            .filter_map(|node| {
                let offset = if view.navigation.anchor.node_id.as_ref() == Some(&node.node_id)
                    && !view.navigation.follow()
                {
                    view.navigation.anchor.char_offset
                } else {
                    node.base_char_offset
                };
                let outside = preflight.anchor_changed
                    && !view.navigation.follow()
                    && view.navigation.anchor.node_id.as_ref() == Some(&node.node_id)
                    && (offset < node.base_char_offset
                        || (offset >= node.base_char_offset + node.text.chars().count()
                            && offset < node.total_chars));
                let mut needed = outside || node.presentation.body_evicted;
                let mut omitted = false;
                for block in &node.presentation.blocks {
                    if !matches!(
                        block.kind,
                        crate::presentation::BlockKind::Prose
                            | crate::presentation::BlockKind::Reasoning
                    ) {
                        continue;
                    }
                    needed |= block.rendered.as_ref().is_none_or(|r| r.width != width)
                        || (preflight.initializing
                            && block.source_exact
                            && offset > block.source_start
                            && offset < block.source_end);
                    omitted |= block.rendered.as_ref().is_some_and(|r| r.omitted);
                }
                let attempt =
                    (omitted && !node.presentation.anchor_window).then(|| OmittedRenderAttempt {
                        thread: thread.clone(),
                        generation,
                        node: node.node_id.clone(),
                        start: node.base_char_offset,
                        bytes: node.text.len(),
                        total: node.total_chars,
                        stamp: node.presentation.projection_stamp,
                    });
                (needed
                    || attempt
                        .as_ref()
                        .is_some_and(|key| !retained_attempts.contains(key)))
                .then(|| {
                    (
                        node.node_id.clone(),
                        offset,
                        outside || node.presentation.body_evicted,
                        attempt,
                    )
                })
            })
            .collect::<Vec<_>>();
        self.omitted_render_retries = retained_attempts;
        self.render_pending.retain(|(t, g, r, _, w, _)| {
            t == &thread && *g == generation && *r == revision && *w == width
        });
        for (node_id, char_offset, missing_source, attempt) in requests {
            if self.render_pending.len() >= 3 {
                break;
            }
            let request_key = (
                thread.clone(),
                generation,
                revision,
                node_id.clone(),
                width,
                char_offset,
            );
            if self.render_pending.insert(request_key) {
                if let Some(attempt) = attempt {
                    self.omitted_render_retries.insert(attempt);
                }
                if missing_source {
                    self.active_view_mut().navigation.set_loading(true);
                }
                self.deferred_actions.push(UiAction::LoadNodeWindow {
                    thread_id: thread.clone(),
                    generation,
                    view_revision: revision,
                    node_id,
                    char_offset,
                });
            }
        }
    }
    fn history_layout(&mut self, width: u16, height: u16) -> Arc<HistoryLayout> {
        let budget = usize::try_from(self.config.cache.layout_bytes).unwrap_or(usize::MAX);
        self.views
            .get_mut(&self.active)
            .expect("active view exists")
            .history_layout(&self.active, &mut self.layout_cache, budget, width, height)
    }
    /// Next pending visible UI action's coalescing delay; none means no timer.
    /// This never reads storage and is shared by native and headless UI loops.
    pub fn deferred_action_wait(&self, now: Instant) -> Option<Duration> {
        match self.top_overlay() {
            Some(overlay::Overlay::Details) => self
                .details
                .as_ref()
                .and_then(|details| details.refresh_wait(now)),
            Some(overlay::Overlay::Threads) => self.thread_browser.filter_wait(now),
            _ => None,
        }
    }
    pub fn take_deferred_actions(&mut self) -> Vec<UiAction> {
        self.take_deferred_actions_at(Instant::now())
    }
    fn take_deferred_actions_at(&mut self, now: Instant) -> Vec<UiAction> {
        let generation = self.thread_browser.generation();
        let browser_visible = self.top_overlay() == Some(overlay::Overlay::Threads);
        // Only the latest bounded visibility/filter observation is useful. A
        // rejected action is retained until a newer scope supersedes it.
        let observation = self.thread_browser.observe(browser_visible);
        if observation.is_some() {
            self.deferred_actions
                .retain(|action| !matches!(action, UiAction::ObserveBrowser { .. }));
        }
        self.deferred_actions.retain(|action| {
            !matches!(action,UiAction::LoadThreads {generation:requested,..}
                if !browser_visible || *requested!=generation)
        });
        if let Some(action) = observation {
            self.deferred_actions.push(action);
        }
        if browser_visible && let Some(action) = self.thread_browser.take_filter_request(now) {
            self.deferred_actions.push(action);
        }
        // Only the actually visible detail consumer requests saved facts. The
        // existing UI loop admits its notification-driven 500ms deadline; this
        // is not a timer that polls the database when nothing has changed.
        if self.top_overlay() == Some(overlay::Overlay::Details)
            && let Some(thread) = self.view().thread_id.clone()
        {
            let generation = self.view().generation;
            if let Some(mut details) = self.details.take() {
                details.reconcile_source_membership(self.view());
                if let Some(action) =
                    details.refresh_request(thread, generation, &mut self.next_detail_request, now)
                {
                    self.deferred_actions.push(action);
                }
                self.details = Some(details);
            }
        }
        if let Some(action) = self.active_view_mut().request_tool_refresh() {
            self.deferred_actions.push(action);
        }
        if let Some(thread) = self.view().thread_id.clone() {
            let generation = self.view().generation;
            let visible = self.composer_active() && self.top_overlay().is_none();
            if let Some(action) = self.live_work_mut().observe(thread, generation, visible) {
                self.deferred_actions.push(action);
            }
        }
        let mut roots = Vec::with_capacity(2);
        if !self.selection_mode
            && !self.is_quitting()
            && self.viewport.width >= 8
            && self.viewport.height >= 5
        {
            if let Some(root) = self.view().thread_id.clone() {
                roots.push(root);
            }
            if browser_visible && let Some(root) = self.thread_browser.descendant_root() {
                roots.push(root.into());
            }
        }
        if let Some(action) = self.descendants.observe(roots) {
            self.deferred_actions
                .retain(|action| !matches!(action, UiAction::ObserveDescendants { .. }));
            self.deferred_actions.push(action);
            let count = self
                .thread_browser
                .descendant_root()
                .and_then(|root| self.descendants.get(root))
                .cloned();
            let status = self
                .thread_browser
                .descendant_root()
                .and_then(|root| self.descendants.label_in(root, self.config.ui.language));
            self.thread_browser.set_descendant_count(count);
            self.thread_browser.set_descendant_status(status);
        }
        std::mem::take(&mut self.deferred_actions)
    }
    pub fn take_terminal_requests(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.terminal_requests)
    }
    pub fn apply(&mut self, update: UiUpdate) {
        if let UiUpdate::CurrentView {
            generation,
            details,
            context_usage,
            history,
            received,
            tool_facts,
            committed,
        } = update
        {
            self.apply_current_view(
                generation,
                (details, context_usage),
                *history,
                received,
                tool_facts,
                committed,
            );
            return;
        }
        if let UiUpdate::DetailSourcesChanged {
            thread_id,
            generation,
        } = &update
        {
            if self.view().matches(thread_id, *generation) {
                let visible = self.top_overlay() == Some(overlay::Overlay::Details);
                if let Some(details) = &mut self.details {
                    details.invalidate_sources();
                    self.dirty |= visible;
                }
            }
            return;
        }
        if matches!(&update, UiUpdate::SavedMessage { .. }) {
            self.touch_save_update(&update);
        }
        if let UiUpdate::SavedMessage {
            draft_id,
            revision,
            generation,
            thread_id,
            status,
            history,
        } = update
        {
            let matching_header = matches!(history.as_ref(),
                UiUpdate::History {thread_id:target,generation:target_generation,..}
                | UiUpdate::HistoryWindow {thread_id:target,generation:target_generation,..}
                if target==&thread_id && *target_generation==generation);
            if !matching_header {
                return;
            }
            let matching_view = self.views.values().any(|view| {
                view.generation == generation
                    && (view.thread_id.as_deref() == Some(&thread_id)
                        || view
                            .pending
                            .get(&revision)
                            .is_some_and(|pending| pending.snapshot.draft_id == draft_id))
            });
            if !matching_view {
                return;
            }
            // A prior Changed projection may already have consumed the local
            // accepting row. Only draft completion requires that row; newer
            // paired DB facts still belong to this same Thread generation.
            if let Some(view) = self.views.values_mut().find(|view| {
                view.generation == generation
                    && view
                        .pending
                        .get(&revision)
                        .is_some_and(|pending| pending.snapshot.draft_id == draft_id)
            }) {
                view.finish_saved_input(draft_id, revision, thread_id, status);
            }
            self.apply(*history);
            self.dirty = true;
            return;
        }

        let history_trace = self.history_trace_before(&update);
        let retains = update.needs_retention();
        self.apply_inner(update);
        self.record_history_trace(history_trace);
        self.retention_pending |= retains;
        if !self.batching_updates {
            self.finish_retention();
        }
    }
    fn history_trace_before(
        &self,
        update: &UiUpdate,
    ) -> Option<(String, crate::diagnostics::UiHistoryTrace)> {
        let (thread, generation, read_revision) = match update {
            UiUpdate::History {
                thread_id,
                generation,
                read_revision,
                ..
            }
            | UiUpdate::HistoryWindow {
                thread_id,
                generation,
                read_revision,
                ..
            } => (thread_id, *generation, *read_revision),
            _ => return None,
        };
        let view = self
            .views
            .values()
            .find(|view| view.matches(thread, generation))?;
        Some((
            thread.clone(),
            crate::diagnostics::UiHistoryTrace {
                reason: if read_revision < view.delivery_read_revision {
                    crate::diagnostics::UiHistoryReason::StaleWindow
                } else {
                    crate::diagnostics::UiHistoryReason::WindowApplied
                },
                generation,
                view_revision: view.navigation.view_revision,
                read_revision,
                before_nodes: view.nodes().len() as u64,
                follow_before: view.navigation.follow(),
                ..Default::default()
            },
        ))
    }
    fn record_history_trace(&self, trace: Option<(String, crate::diagnostics::UiHistoryTrace)>) {
        if let Some((thread, mut trace)) = trace
            && let Some(view) = self
                .views
                .values()
                .find(|view| view.matches(&thread, trace.generation))
            && let Some(diagnostics) = &self.diagnostics
        {
            trace.after_nodes = view.nodes().len() as u64;
            trace.follow_after = view.navigation.follow();
            diagnostics.record_ui_history(
                trace,
                crate::diagnostics::DiagnosticIds {
                    thread_id: Some(thread),
                    ..Default::default()
                },
            );
        }
    }
    fn apply_current_view(
        &mut self,
        generation: u64,
        (details, context_usage): (ThreadDetails, ContextUsage),
        history: UiUpdate,
        received: Option<Box<UiUpdate>>,
        tool_facts: Option<ToolObservation>,
        committed: Vec<(String, String)>,
    ) {
        let thread = details.thread_id.clone();
        let UiUpdate::History {
            thread_id,
            generation: child_generation,
            read_revision,
            selection_revision,
            ..
        } = &history
        else {
            return;
        };
        if thread_id != &thread || *child_generation != generation {
            return;
        }
        let Some(view) = self
            .views
            .values()
            .find(|view| view.matches(&thread, generation))
        else {
            return;
        };
        let history_trace = self.history_trace_before(&history);
        if *read_revision < view.delivery_read_revision
            || *selection_revision < view.selection_revision
        {
            if let Some(facts) = tool_facts
                && let Some(view) = self.view_for(&thread, generation)
                && view.tool_refresh == Some(facts.revision)
            {
                view.tool_refresh = None;
                view.tool_refresh_dirty = true;
            }
            self.record_history_trace(history_trace);
            return;
        }
        if let Some(received) = &received
            && !matches!(received.as_ref(),UiUpdate::IncompleteResponses {thread_id,generation:g,selection_revision:s,view_revision,..}
                if thread_id==&thread && *g==generation && s==selection_revision
                && view_revision.is_none_or(|r|view.received_window_revision==Some(r)))
        {
            return;
        }
        if tool_facts
            .as_ref()
            .is_some_and(|facts| facts.nodes.len() > 128)
        {
            return;
        }
        let settled = view.turn_id.is_some()
            && (view.turn_id != details.turn_id || details.recovery_reason.is_some());
        let read_revision = *read_revision;
        // Children have all been checked before any mutation. Retain paid stream
        // bindings before the canonical page and trim once after the whole frame.
        self.apply_inner(UiUpdate::Thread {
            generation,
            details,
            draft: None,
        });
        if let Some(view) = self.view_for(&thread, generation)
            && view.context_usage != context_usage
        {
            view.context_usage = context_usage;
            self.dirty = true;
        }
        for (attempt_id, node_id) in committed {
            self.apply_inner(UiUpdate::StreamCommitted {
                thread_id: thread.clone(),
                generation,
                attempt_id,
                node_id,
            });
        }
        self.apply_inner_with_settlement(history, settled);
        if let Some(received) = received {
            self.apply_inner(*received);
        }
        if let Some(observation) = tool_facts
            && let Some(view) = self.view_for(&thread, generation)
        {
            view.apply_tool_observation(observation, read_revision);
        }
        self.record_history_trace(history_trace);
        self.retention_pending = true;
        if !self.batching_updates {
            self.finish_retention();
        }
        self.dirty = true;
    }
    fn apply_inner(&mut self, update: UiUpdate) {
        self.apply_inner_with_settlement(update, false);
    }

    fn apply_inner_with_settlement(&mut self, update: UiUpdate, settled: bool) {
        let language = self.config.ui.language;
        if let UiUpdate::ProgramStatus(snapshot) = update {
            if self.config.ui.program_status == crate::config::ProgramStatus::Off {
                return;
            }
            if snapshot.selected == self.view().thread_id {
                if let Some(pair) = &snapshot.viewed
                    && snapshot.selected.as_deref() == Some(pair.0.as_str())
                    && self.program_status_seen.as_ref() != Some(pair)
                {
                    self.deferred_actions.push(UiAction::ProgramStatusSeen {
                        thread_id: pair.0.clone(),
                        run_id: pair.1.clone(),
                    });
                    self.program_status_seen = Some(pair.clone());
                }
                self.program_status_pending = Some(snapshot);
            }
            return;
        }
        if matches!(update, UiUpdate::RecoveryBell) {
            self.bell.request(self.config.ui.bell, Instant::now());
            return;
        }
        self.touch_save_update(&update);
        if let UiUpdate::ScopedManagement { context, update } = update {
            if self.management.accepts(
                &context,
                &self.view().draft.draft_id,
                self.view().thread_id.as_deref(),
            ) {
                self.apply(*update);
            }
            return;
        }
        if let UiUpdate::CommandOutcome { submission, result } = update {
            self.command_outcome(submission, result);
            return;
        }
        if let UiUpdate::Progress {
            thread_id,
            tool_calls,
            cancelled_calls,
            counts_capped,
            state,
        } = &update
            && let Some(view) = self
                .views
                .values_mut()
                .find(|view| view.thread_id.as_ref() == Some(thread_id))
            && view.tool_calls == *tool_calls
            && view.cancelled_calls == *cancelled_calls
            && view.counts_capped == *counts_capped
            && view.state == *state
        {
            return;
        }
        if let UiUpdate::ModelReceive {
            thread_id,
            generation,
            attempt_id,
            observed_at,
        } = update
        {
            let view = self.active_view_mut();
            if view.thread_id.as_deref() == Some(&thread_id)
                && view.generation == generation
                && view.activity.receive_at(&attempt_id, observed_at)
            {
                self.dirty = true;
            }
            return;
        }
        if let UiUpdate::ActivityUnavailable {
            thread_id,
            generation,
            epoch,
        } = update
        {
            let view = self.active_view_mut();
            if view.thread_id.as_deref() == Some(&thread_id)
                && view.generation == generation
                && view.activity.unavailable_at(epoch, Instant::now())
            {
                self.dirty = true;
            }
            return;
        }
        if let UiUpdate::Activity {
            thread_id,
            generation,
            epoch,
            snapshot,
            observed_at,
        } = update
        {
            let live_limit = self.config.ui.live_work_rows;
            let language = self.config.ui.language;
            let view = self.active_view_mut();
            if view.thread_id.as_deref() != Some(&thread_id) || view.generation != generation {
                return;
            }
            let previous_phase = view.activity.phase();
            let previous = view.activity.snapshot.as_ref();
            let has_attachment_notice =
                snapshot.attachment_unavailable || snapshot.attachment_check_limited;
            let new_attachment_notice = has_attachment_notice
                && previous.is_none_or(|old| {
                    old.attempt_id != snapshot.attempt_id
                        || !(old.attachment_unavailable || old.attachment_check_limited)
                });
            let unsupported = snapshot.attachment_unsupported;
            let unavailable = snapshot.attachment_unavailable;
            let clear_attachment_notice = !has_attachment_notice
                && previous.is_some_and(|old| old.attempt_id != snapshot.attempt_id);
            let changed = view.activity.accept_at(epoch, snapshot, observed_at);
            if changed
                && clear_attachment_notice
                && view.operation_notice.as_ref().is_some_and(|notice| {
                    notice.kind == history_interaction::NoticeKind::Attachment
                })
            {
                view.clear_operation_notice();
            }
            if changed && new_attachment_notice {
                view.status = if unsupported {
                    i18n::local!(language,
                        "形式未対応の添付は送信しませんでした。/reload-attachments で現在の内容を確認できます。",
                        "An attachment was not sent because its format is unsupported. Use /reload-attachments to inspect current contents.")
                } else if unavailable {
                    i18n::local!(language,
                        "読み取れない添付は送信しませんでした。/reload-attachments で現在の内容を確認できます。",
                        "An unavailable attachment was not sent. Use /reload-attachments to inspect current contents.")
                } else {
                    i18n::local!(language,
                        "添付の送信状態をすべて確認できません。/reload-attachments で現在の内容を確認できます。",
                        "Attachment states could not be fully verified. Use /reload-attachments to inspect current contents.")
                }.into();
                view.promote_status_notice(history_interaction::NoticeKind::Attachment);
            }
            let mut live = view
                .activity
                .snapshot
                .as_ref()
                .and_then(|s| s.live_work.clone());
            if let Some(snapshot) = &mut live {
                let hidden = snapshot.rows.len().saturating_sub(live_limit);
                snapshot.rows.truncate(live_limit);
                snapshot.overflow = snapshot.overflow.saturating_add(hidden as u64);
            }
            let changed = view.live_work.accept(live, Instant::now()) || changed;
            let phase = view.activity.phase();
            if changed || phase != previous_phase {
                let run = view
                    .activity
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.run_id.clone())
                    .unwrap_or_default();
                let turn = view
                    .activity
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.turn_id.clone())
                    .unwrap_or_default();
                if let Some(operations) = &mut self.operations {
                    operations.refresh_activity(phase, run, turn);
                }
                self.dirty = true;
            }
            return;
        }
        let window_reply = match &update {
            UiUpdate::NodeWindow {
                thread_id,
                generation,
                view_revision,
                node,
            } => self
                .views
                .iter()
                .find(|(_, view)| {
                    view.matches_navigation_reply(
                        thread_id,
                        *generation,
                        *view_revision,
                        Some(&node.node_id),
                    )
                })
                .map(|(key, _)| key.clone()),
            UiUpdate::HistoryWindow {
                thread_id,
                generation,
                view_revision,
                ..
            } => self
                .views
                .iter()
                .find(|(_, view)| {
                    view.matches_navigation_reply(thread_id, *generation, *view_revision, None)
                })
                .map(|(key, _)| key.clone()),
            _ => None,
        };
        let mut retry_window = false;
        match update {
            UiUpdate::SendOperation {
                draft_id,
                revision,
                operation_id,
            } => {
                if let Some(view) = self.views.values_mut().find(|v| {
                    v.pending
                        .get(&revision)
                        .is_some_and(|p| p.snapshot.draft_id == draft_id)
                }) {
                    view.pending
                        .get_mut(&revision)
                        .expect("matching submission")
                        .operation_id = Some(operation_id);
                    view.reconcile_saved_inputs();
                }
            }
            UiUpdate::ExactSubmission {
                operation_id,
                draft_id,
                revision,
                generation,
                thread_id,
                message_id,
            } => {
                if let Some(view) = self.views.values_mut().find(|view| {
                    view.generation == generation
                        && view.pending.get(&revision).is_some_and(|pending| {
                            pending.send.is_some()
                                && pending.snapshot.draft_id == draft_id
                                && pending.snapshot.revision == revision
                                && pending.operation_id.as_deref() == Some(&operation_id)
                                && pending
                                    .source_node_id
                                    .as_deref()
                                    .is_none_or(|id| id == message_id)
                        })
                }) {
                    view.finish_saved_input(draft_id, revision, thread_id, ReceiptStatus::Accepted);
                    self.dirty = true;
                }
            }
            UiUpdate::SavedMessagePending {
                draft_id,
                revision,
                generation,
                thread_id,
            } => {
                if let Some(view) = self.views.values_mut().find(|v| {
                    v.generation == generation
                        && v.pending
                            .get(&revision)
                            .is_some_and(|p| p.snapshot.draft_id == draft_id)
                }) {
                    view.thread_id = Some(thread_id);
                    view.status = i18n::local!(
                        language,
                        "入力は保存済みです。会話と反映待ちを取得中です",
                        "Input saved. Loading the conversation and pending messages"
                    )
                    .into();
                }
            }
            UiUpdate::DraftRecovery {
                target,
                draft,
                message,
                notification_id,
            } => {
                if let Some(id) = notification_id {
                    if self.queue_notifications.contains(&id) {
                        return;
                    }
                    self.queue_notifications.push_back(id);
                    if self.queue_notifications.len() > 128 {
                        self.queue_notifications.pop_front();
                    }
                }
                if self.view().draft.draft_id == target.draft_id
                    && self.view().generation == target.generation
                    && self.view().thread_id == target.thread_id
                {
                    let view = self.active_view_mut();
                    if view.draft.revision == target.revision
                        && view.draft.text.is_empty()
                        && view.draft.attachments.is_empty()
                        && let Some(mut draft) = draft
                    {
                        draft.draft_id = view.draft.draft_id.clone();
                        draft.revision = view.draft.revision + 1;
                        view.draft = *draft;
                    }
                    view.status = message;
                }
            }
            UiUpdate::RestoreArchives {
                thread_id,
                generation,
                request_id,
                entries,
                error,
            } => {
                if self.view().thread_id == thread_id
                    && self.view().generation == generation
                    && self.queue_popup.visible
                    && self.queue_popup.epoch == request_id
                {
                    self.queue_popup.archives = Some(entries);
                    self.queue_popup.archive_loading = false;
                    self.queue_popup.archive_error = error;
                }
            }
            UiUpdate::ThreadDeletion {
                request_id,
                args,
                execute,
                result,
            } => self.apply_thread_deletion(request_id, args, execute, result),
            UiUpdate::SavedMessage { .. } => {
                unreachable!("handled as atomic saved projection")
            }
            UiUpdate::ProgramStatus(_) => {
                unreachable!("handled before view updates")
            }
            UiUpdate::CurrentView { .. } => unreachable!("handled as atomic current view"),
            UiUpdate::RecoveryBell => unreachable!("handled before selected-view updates"),
            UiUpdate::ScopedManagement { .. } => {
                unreachable!("scoped result handled before normal updates")
            }
            UiUpdate::CommandOutcome { .. } => unreachable!("handled before normal UI updates"),
            UiUpdate::Activity { .. }
            | UiUpdate::ActivityUnavailable { .. }
            | UiUpdate::ModelReceive { .. } => {
                unreachable!("activity handled before general updates")
            }
            UiUpdate::DetailSourcesChanged { .. } => {
                unreachable!("handled before selected-view updates")
            }
            UiUpdate::LiveWorkObserved {
                thread_id,
                generation,
                revision,
                markers,
            } => {
                if self.view().matches(&thread_id, generation) && self.composer_active() {
                    let changed =
                        self.live_work_mut()
                            .accept_markers(revision, markers, Instant::now());
                    self.dirty |= changed;
                }
            }
            UiUpdate::LiveWorkPreview {
                thread_id,
                generation,
                revision,
                execution_id,
                result,
            } => {
                if self.view().matches(&thread_id, generation) && self.composer_active() {
                    let changed =
                        self.live_work_mut()
                            .accept_preview(revision, &execution_id, result);
                    self.dirty |= changed;
                }
            }
            UiUpdate::ToolPreview {
                thread_id,
                generation,
                key,
                request_revision,
                result,
            } => {
                self.accept_tool_preview(&thread_id, generation, key, request_revision, result);
            }
            UiUpdate::ToolFacts {
                thread_id,
                generation,
                revision,
                result,
            } => {
                if let Some(view) = self
                    .view_for(&thread_id, generation)
                    .filter(|view| view.tool_refresh == Some(revision))
                    && let Some(action) = view.on_tool_facts(result)
                {
                    self.deferred_actions.push(action);
                }
            }
            UiUpdate::Models {
                request_id,
                completed_at,
                result,
            } => {
                if let Some(picker) = &mut self.models {
                    picker.accept(request_id, completed_at, result);
                }
            }
            UiUpdate::RecalledInput {
                thread_id,
                generation,
                request_id,
                result,
            } => {
                self.apply_recalled_input(thread_id, generation, request_id, result);
            }
            UiUpdate::DetailLinks {
                thread_id,
                generation,
                request_id,
                result,
            } => {
                if self.view().matches(&thread_id, generation)
                    && let Some(details) = &mut self.details
                {
                    details.accept_links(request_id, result);
                }
            }
            UiUpdate::CopyChoices {
                node_id,
                request_id,
                result,
            } => {
                if let Some(mut details) = self.details.take() {
                    let action = details.copy_choices.as_mut().and_then(|choices| {
                        choices.accept(self.view(), request_id, &node_id, result)
                    });
                    if let Some(action) = action {
                        self.deferred_actions.push(action);
                    } else {
                        self.details = Some(details);
                    }
                }
            }
            UiUpdate::OriginalPage {
                request_id,
                body,
                display,
            } => {
                if let Some(details) = &mut self.details {
                    details.accept(request_id, body, display);
                }
            }
            UiUpdate::ExternalManagement {
                generation,
                owner,
                update,
            } => {
                let current = self.view().thread_id.as_ref().map_or_else(
                    || format!("draft:{}", self.view().draft.draft_id),
                    |id| format!("thread:{id}"),
                );
                if owner == current
                    && matches!(
                        self.top_overlay(),
                        None | Some(overlay::Overlay::Management)
                    )
                {
                    self.deferred_actions
                        .push(UiAction::ExternalObserved { generation });
                    self.apply(*update);
                }
            }
            UiUpdate::StructuredManagement {
                work_status,
                request_id,
                title,
                fields,
                omitted,
            } => {
                self.management
                    .open_structured(title, request_id, fields, omitted, work_status);
            }
            UiUpdate::ManagementRefreshed {
                work_status,
                request_id,
                fields,
                omitted,
            } => {
                self.management
                    .refresh_structured(request_id, fields, omitted, work_status);
            }
            UiUpdate::ManagementDetailFailure {
                request_id,
                detail_request_id,
                pointer,
                error,
            } => {
                self.dirty |=
                    self.management
                        .fail_detail(request_id, detail_request_id, &pointer, &error);
            }
            UiUpdate::ManagementDetail {
                request_id,
                detail_request_id,
                pointer,
                text,
                next_cursor,
            } => {
                self.management.accept_detail(
                    request_id,
                    detail_request_id,
                    pointer,
                    text,
                    next_cursor,
                );
            }
            UiUpdate::DraftIndexPause { pause } => {
                let view = self.active_view_mut();
                if view.thread_id.is_none() {
                    if let Some(snapshot) = view.activity.snapshot.as_mut() {
                        let changed = snapshot.index_pause != pause;
                        snapshot.index_pause = pause;
                        self.dirty |= changed;
                    } else if pause.is_some() {
                        view.activity.snapshot = Some(activity::ActivitySnapshot {
                            index_pause: pause,
                            ..Default::default()
                        });
                        self.dirty = true;
                    }
                }
            }
            UiUpdate::Initialize { cwd } => {
                if cwd.is_absolute() {
                    self.startup_cwd = cwd.clone();
                    self.initialized = true;
                    if self.view().thread_id.is_none() {
                        self.active_view_mut().cwd = cwd;
                    }
                } else {
                    self.active_view_mut().status =
                        i18n::local!(language, "起動cwdが未解決です", "Startup cwd is unresolved")
                            .into();
                }
            }
            UiUpdate::WatchDetails {
                generation,
                read_sequence,
                details,
                missing_ids,
            } => {
                if self.top_overlay() == Some(overlay::Overlay::Threads)
                    && self.thread_browser.mode() == BrowserMode::Watch
                {
                    self.dirty |= self.thread_browser.apply_watch_details(
                        generation,
                        read_sequence,
                        details,
                        missing_ids,
                    );
                }
            }
            UiUpdate::Descendants {
                generation,
                read_sequence,
                counts,
                error,
            } => {
                if self
                    .descendants
                    .accept(generation, read_sequence, counts, error)
                {
                    let count = self
                        .thread_browser
                        .descendant_root()
                        .and_then(|root| self.descendants.get(root))
                        .cloned();
                    let status = self
                        .thread_browser
                        .descendant_root()
                        .and_then(|root| self.descendants.label_in(root, language));
                    self.thread_browser.set_descendant_count(count);
                    self.thread_browser.set_descendant_status(status);
                    self.dirty = true;
                }
            }
            UiUpdate::BrowserPatch { patch } => {
                self.dirty |= self.thread_browser.patch(*patch);
            }
            UiUpdate::BrowserPatchFailed { generation, error } => {
                self.thread_browser.patch_failed(generation, error);
                self.dirty |= self.thread_browser.visible();
            }
            UiUpdate::BrowserResync {
                generation,
                reason,
                reason_en,
            } => {
                self.dirty |= self
                    .thread_browser
                    .resync_with_translation(generation, reason, reason_en);
            }
            UiUpdate::ThreadListFailed { generation, error } => {
                self.thread_browser.failed(generation, error)
            }
            UiUpdate::ThreadsArchived { archive, result } => {
                self.thread_browser.archive_result(archive, result)
            }
            UiUpdate::Threads {
                generation,
                read_sequence,
                requested_cursor,
                threads,
                display_times,
                next_cursor,
                watch_summaries,
                watch_page,
                notice,
            } => {
                // Unsent drafts are never archived; the archived list has none.
                let drafts =
                    if self.thread_browser.archived() == crate::protocol::ArchivedFilter::Only {
                        Vec::new()
                    } else {
                        self.local_drafts(self.thread_browser.filter())
                    };
                let active = self.view().thread_id.clone();
                if !self.thread_browser.apply(
                    generation,
                    read_sequence,
                    requested_cursor,
                    threads,
                    display_times,
                    next_cursor,
                    drafts,
                    active,
                ) {
                    return;
                }
                self.thread_browser.apply_watch_summaries(
                    generation,
                    read_sequence,
                    watch_summaries,
                );
                if let Some(info) = watch_page {
                    self.thread_browser
                        .apply_watch_page_info(generation, read_sequence, info);
                }
                if let Some(notice) = notice {
                    self.thread_browser.notice(notice);
                }
            }
            UiUpdate::AgentsSelected {
                request_id,
                draft_id,
                generation,
                result,
            } => {
                let Some((key, view)) = self
                    .views
                    .iter_mut()
                    .find(|(_, v)| v.draft.draft_id == draft_id)
                else {
                    return;
                };
                if view.generation != generation
                    || view.selecting_agents.as_deref() != Some(request_id.as_str())
                {
                    return;
                }
                view.selecting_agents = None;
                if view.thread_id.is_some() {
                    return;
                }
                match result {
                    Ok(details) => {
                        let thread = details.thread_id.clone();
                        view.thread_id = Some(thread.clone());
                        view.on_thread(details, None);
                        let key = key.clone();
                        if self.active == key {
                            let actions = self.select_thread(thread);
                            self.deferred_actions.extend(actions);
                        } else {
                            self.deferred_actions.push(UiAction::SaveDraft {
                                thread_id: thread,
                                draft: view.draft.clone(),
                                anchor: view.navigation.anchor.clone(),
                                follow: view.navigation.follow(),
                            });
                        }
                    }
                    Err(error) => {
                        view.status = command_diagnostics::agents_failure(language, error.message)
                    }
                }
            }
            UiUpdate::Thread {
                generation,
                details,
                draft,
            } => {
                let selected = self.view().matches(&details.thread_id, generation);
                let Some(view) = self.view_for(&details.thread_id, generation) else {
                    return;
                };
                view.on_thread(details, draft);
                if selected && let Some(details) = &mut self.details {
                    details.invalidate_sources();
                }
            }
            UiUpdate::History {
                thread_id,
                generation,
                nodes,
                pending,
                read_revision,
                before_cursor,
                append,
                first_ordinal,
                selection_revision,
                total_nodes,
            } => {
                self.bind_saved_history(&thread_id, generation, &pending);
                let Some(view) = self.view_for(&thread_id, generation) else {
                    return;
                };
                if read_revision < view.delivery_read_revision {
                    return;
                }
                if !view.on_history(
                    nodes,
                    before_cursor,
                    append,
                    first_ordinal,
                    selection_revision,
                    total_nodes,
                ) {
                    return;
                }
                view.delivery_read_revision = read_revision;
                view.pending_messages = pending;
                view.reconcile_saved_inputs();
                if !append {
                    let retired = view.reconcile_saved_preview(settled, None);
                    self.deferred_actions.extend(retired);
                }
            }
            UiUpdate::StreamCommitted {
                thread_id,
                generation,
                attempt_id,
                node_id,
            } => {
                let Some(view) = self.view_for(&thread_id, generation) else {
                    return;
                };
                if let Some(action) =
                    view.commit_stream_node(attempt_id, node_id, thread_id, generation)
                {
                    self.deferred_actions.push(action);
                }
            }
            UiUpdate::Stream {
                thread_id,
                generation,
                node_id,
                role,
                text,
                base_char_offset,
                total_chars,
                reasoning_ranges,
                presentation,
                ack,
            } => {
                // Ack means dequeued, including a stale generation rejected below.
                let verified = ack.is_some();
                if let Some(ack) = ack {
                    ack.notify_one();
                }
                if verified && !self.view().matches(&thread_id, generation) {
                    return;
                }
                let Some(view) = self.view_for(&thread_id, generation) else {
                    return;
                };
                let frame = UiNode {
                    node_id,
                    role,
                    text,
                    base_char_offset,
                    total_chars,
                    reasoning_ranges,
                    presentation,
                };
                if verified {
                    let retired = view.observe_preview(frame);
                    self.deferred_actions.extend(retired);
                } else {
                    view.on_stream(frame);
                }
            }
            UiUpdate::HistoryRebaseNotice {
                thread_id,
                generation,
                view_revision,
                anchor,
                message,
            } => {
                if let Some(view) = self.view_for(&thread_id, generation)
                    && view.navigation.view_revision == view_revision
                    && view.navigation.anchor == anchor
                    && !view.navigation.follow()
                    && !view.navigation.is_loading()
                {
                    view.status = message;
                }
            }
            UiUpdate::ReceivedList { title, fields } => {
                self.management
                    .open_structured(title, 0, fields, false, false);
                self.management.mode = management::ManagementMode::Received;
            }
            UiUpdate::IncompleteResponses {
                thread_id,
                generation,
                selection_revision,
                view_revision,
                root_revision,
                nodes,
            } => {
                if let Some(view) = self.view_for(&thread_id, generation)
                    && view.selection_revision == selection_revision
                    && view_revision
                        .is_none_or(|revision| view.received_window_revision == Some(revision))
                    && root_revision >= view.received_revision
                {
                    view.received_revision = root_revision;
                    view.on_incomplete_responses(nodes);
                }
            }
            UiUpdate::PreviewGap {
                thread_id,
                generation,
            } => {
                let view = self.active_view_mut();
                if view.matches(&thread_id, generation) {
                    view.activity.clear_receive_observation();
                    view.clear_unconfirmed_preview();
                    let retired = view.settle_other_streams("");
                    self.deferred_actions.extend(retired);
                }
            }
            UiUpdate::PreviewEnded {
                thread_id,
                generation,
                attempts,
            } => {
                if let Some(view) = self.view_for(&thread_id, generation) {
                    let actions = attempts
                        .iter()
                        .filter_map(|attempt| view.settle_stream(attempt))
                        .collect::<Vec<_>>();
                    self.deferred_actions.extend(actions);
                }
            }
            UiUpdate::StreamSettled {
                thread_id,
                generation,
                attempt_id,
                received_source,
                ack,
            } => {
                if let Some(ack) = ack {
                    ack.notify_one();
                }
                if let Some(view) = self.view_for(&thread_id, generation) {
                    if let Some((source, kind)) = received_source {
                        view.retain_incomplete_stream(&attempt_id, source, &kind);
                    } else if let Some(action) = view.settle_stream(&attempt_id) {
                        self.deferred_actions.push(action);
                    }
                }
            }
            UiUpdate::ViewState {
                thread_id,
                generation,
                view_revision,
                anchor,
                follow,
            } => {
                if let Some(view) = self
                    .view_for(&thread_id, generation)
                    .filter(|view| view.navigation.view_revision == view_revision)
                {
                    view.on_view_state(anchor, follow);
                }
            }
            UiUpdate::NodeWindow {
                thread_id,
                generation,
                view_revision,
                node,
            } => {
                self.render_pending
                    .retain(|(thread, generation_key, revision, node_id, _, _)| {
                        thread != &thread_id
                            || *generation_key != generation
                            || *revision != view_revision
                            || node_id != &node.node_id
                    });
                if let Some(view) = self
                    .view_for(&thread_id, generation)
                    .filter(|view| view.navigation.view_revision == view_revision)
                {
                    view.on_node_window(view_revision, node);
                }
            }
            UiUpdate::DraftStatus { draft_id, text } => {
                if let Some(view) = self
                    .views
                    .values_mut()
                    .find(|view| view.draft.draft_id == draft_id)
                {
                    view.status = text;
                }
            }
            UiUpdate::TerminalRequest { bytes } => {
                self.terminal_requests.push(bytes);
            }
            UiUpdate::StorageFailed { thread_id, message } => {
                if let Some(view) = self
                    .views
                    .values_mut()
                    .find(|v| v.thread_id.as_deref() == Some(&thread_id))
                {
                    view.save_retry = false;
                    view.status = message;
                }
            }
            UiUpdate::DraftViewSaved {
                thread_id,
                draft_id,
                revision,
                cursor,
                anchor,
                follow,
                anchor_refusal,
            } => {
                if let Some((key, view)) = self.views.iter_mut().find(|(_, view)| {
                    view.thread_id.as_deref() == Some(&thread_id) && view.draft.draft_id == draft_id
                }) {
                    let stamp = autosave::Signature {
                        draft_id,
                        revision,
                        cursor,
                        anchor,
                        follow,
                    };
                    if matches!(
                        anchor_refusal,
                        Some(crate::protocol::DraftAnchorRefusal::CursorExpired)
                    ) && !stamp.follow
                        && stamp == autosave::Signature::of(view)
                    {
                        view.status = "Saved view anchor is no longer selected".into();
                        if key == &self.active {
                            view.navigation
                                .on_event(NavEvent::Read(ReadEvent::RebaseRequested {
                                    ticket: (view.navigation.view_revision, None),
                                    pending: None,
                                }));
                            self.deferred_actions.push(UiAction::RebaseHistory {
                                thread_id,
                                generation: view.generation,
                                view_revision: view.navigation.view_revision,
                                anchor: stamp.anchor.clone(),
                            });
                        }
                    }
                    self.autosave.settled(key.clone(), stamp);
                }
            }
            UiUpdate::DraftSaveFailed { thread_id, message } => {
                self.retry_save(&thread_id, &message)
            }
            UiUpdate::ReceiptSource {
                draft_id,
                revision,
                node_id,
            } => {
                if let Some(view) = self.views.values_mut().find(|view| {
                    view.pending
                        .get(&revision)
                        .is_some_and(|p| p.snapshot.draft_id == draft_id)
                }) {
                    let pending = view.pending.get_mut(&revision).expect("matching receipt");
                    pending.source_node_id = Some(node_id);
                    if pending.status != ReceiptStatus::Accepting {
                        pending.snapshot.text = String::new();
                        pending.snapshot.attachments = Vec::new();
                    }
                    // Fold ranges and cursor are lightweight source offsets.
                    // Keep them so restoring a large paste stays folded.
                    view.observe_sent_nodes();
                }
            }
            UiUpdate::DraftSourceSaved { draft_id, source } => {
                for view in self
                    .views
                    .values_mut()
                    .filter(|view| view.draft.draft_id == draft_id)
                {
                    if view.draft.restored_source.as_ref() == Some(&source) {
                        view.draft.restored_source = None;
                    }
                }
            }
            UiUpdate::RestoredSnapshot {
                draft_id,
                source,
                revision,
                expected_revision,
                text,
                attachments,
            } => {
                if let Some(view) = self.views.values_mut().find(|v| {
                    v.pending
                        .get(&revision)
                        .is_some_and(|p| p.snapshot.draft_id == draft_id)
                }) && view.draft.revision == expected_revision
                    && view.pending.contains_key(&revision)
                {
                    view.on_restored_snapshot(revision, expected_revision, text, attachments);
                    view.draft.restored_source = Some(source);
                }
            }
            UiUpdate::LoadFailed {
                thread_id,
                generation,
                view_revision,
                message,
            } => {
                let language = self.config.ui.language;
                let selected = self.view().matches(&thread_id, generation);
                if let Some(view) = self.view_for(&thread_id, generation).filter(|v| {
                    view_revision.is_none_or(|revision| revision == v.navigation.view_revision)
                }) {
                    if view_revision.is_none() && view.navigation.request().is_some() {
                        // A background refresh failure does not own the in-flight window read.
                        view.status = message.clone();
                        view.promote_status_notice(history_interaction::NoticeKind::Failure);
                    } else {
                        view.on_load_failed(message.clone());
                    }
                    if selected && let Some(details) = &mut self.details {
                        details
                            .mark_stale(&command_diagnostics::refresh_failure(language, &message));
                    }
                }
            }
            UiUpdate::HistoryInvalidated {
                thread_id,
                generation,
                view_revision,
            } => {
                let Some(view) = self.view_for(&thread_id, generation) else {
                    return;
                };
                let Some(action) =
                    view.on_history_invalidated(thread_id, generation, view_revision)
                else {
                    return;
                };
                self.deferred_actions.push(action);
            }
            UiUpdate::HistoryWindow {
                thread_id,
                generation,
                view_revision,
                nodes,
                pending,
                read_revision,
                first_ordinal,
                selection_revision,
                total_nodes,
                anchor,
            } => {
                if let Some(view) = self.view_for(&thread_id, generation).filter(|v| {
                    v.navigation.view_revision == view_revision
                        && selection_revision >= v.selection_revision
                        && (read_revision >= v.delivery_read_revision
                            || (window_reply.is_some()
                                && selection_revision == v.selection_revision))
                }) {
                    if read_revision >= view.delivery_read_revision {
                        view.delivery_read_revision = read_revision;
                        view.pending_messages = pending;
                        view.reconcile_saved_inputs();
                    }
                    view.received_window_revision = Some(view_revision);
                    let refresh_tail = view.on_history_window(
                        nodes,
                        first_ordinal,
                        selection_revision,
                        total_nodes,
                        anchor.clone(),
                        window_reply.is_some(),
                    );
                    if !refresh_tail {
                        let retired = view.reconcile_saved_preview(false, Some(anchor));
                        self.deferred_actions.extend(retired);
                    }
                    if refresh_tail {
                        self.deferred_actions.push(UiAction::LoadHistory {
                            thread_id,
                            generation,
                            before_cursor: None,
                        });
                    }
                } else if window_reply.is_some() {
                    // A newer paired read may own queue facts while this
                    // required rebase still owns the older visible frame.
                    retry_window = true;
                }
            }
            UiUpdate::Receipt {
                draft_id,
                revision,
                thread_id,
                status,
                message,
            } => {
                let Some(view) = self.views.values_mut().find(|v| {
                    v.draft.draft_id == draft_id
                        || v.pending.values().any(|p| p.snapshot.draft_id == draft_id)
                }) else {
                    return;
                };
                // Generic receipt progress also serves slash operations. A
                // message transfers ownership only through SavedMessage's
                // atomic paired projection, or later source reconciliation.
                if !view.on_receipt(draft_id, revision, thread_id, status, message) {
                    return;
                }
            }
            UiUpdate::OwnerDisconnected(error) => {
                let text = format!("{:?}: {}. /reconnect | /quit", error.code, error.message);
                self.active_view_mut().status = text;
                self.active_view_mut()
                    .promote_status_notice(history_interaction::NoticeKind::Failure);
            }
            UiUpdate::Status { thread_id, text } => {
                if let Some(thread_id) = thread_id {
                    if let Some(view) = self
                        .views
                        .values_mut()
                        .find(|v| v.thread_id.as_deref() == Some(&thread_id))
                    {
                        view.status = text;
                        view.promote_status_notice(history_interaction::NoticeKind::Info);
                    }
                } else {
                    self.active_view_mut().status = text;
                    self.active_view_mut()
                        .promote_status_notice(history_interaction::NoticeKind::Info);
                }
            }
            UiUpdate::ClipboardPasteSettled {
                pin,
                draft_id,
                revision,
                attachment,
            } => {
                drop(pin);
                let Some(attachment) = attachment else {
                    return;
                };
                let attachment_id = attachment.id.clone();
                let limit = self.config.limits.draft_bytes as usize;
                let accepted =
                    if let Some(view) = self.views.values_mut().find(|view| {
                        view.draft.draft_id == draft_id && view.draft.revision == revision
                    }) {
                        view.on_clipboard_attachment(attachment, limit)
                    } else {
                        false
                    };
                self.deferred_actions.push(UiAction::ClipboardDecision {
                    draft_id,
                    attachment_id,
                    accepted,
                });
            }
            UiUpdate::Progress {
                thread_id,
                tool_calls,
                cancelled_calls,
                counts_capped,
                state,
            } => {
                if let Some(view) = self
                    .views
                    .values_mut()
                    .find(|view| view.thread_id.as_deref() == Some(&thread_id))
                {
                    view.on_progress(tool_calls, cancelled_calls, counts_capped, state);
                }
            }
            UiUpdate::BranchesLoaded {
                request_id,
                append,
                result,
            } => {
                self.branches_loaded(request_id, append, result);
            }
            UiUpdate::RewindResult {
                request_id,
                args,
                result,
            } => self.rewind_result(request_id, args, result),
            UiUpdate::EditRequestLoaded {
                thread_id,
                node_id,
                generation,
                draft_revision,
                selection_revision,
                text,
                attachments,
                run_id,
            } => {
                if self.view().thread_id.as_deref() != Some(&thread_id)
                    || self.view().generation != generation
                    || self.view().draft.revision != draft_revision
                {
                    return;
                }
                if text.len() > self.config.limits.draft_bytes as usize {
                    self.active_view_mut().status =
                        i18n::local!(language, "原依頼が下書き上限を超えています。取得内容を切り詰めず編集を中止しました", "The original request exceeds the draft limit. Editing stopped without truncating it")
                            .into();
                    return;
                }
                let previous = self.view();
                let mut view = ThreadView::new(&self.config, previous.cwd.clone());
                view.selection_revision = selection_revision;
                view.palette = self.palette;
                view.connection = previous.connection.clone();
                view.model = previous.model.clone();
                view.explicit_model = true;
                view.explicit_effort = true;
                view.effort = previous.effort.clone();
                view.auto_compact_at = previous.auto_compact_at;
                view.title =
                    i18n::local!(language, "依頼を編集して分岐", "Edit request and branch").into();
                view.draft.cursor = text.len();
                view.draft.text = text;
                view.draft.literal_paste = true;
                view.draft.typed_prefix = 0;
                view.draft.attachments = attachments;
                view.draft.edit = Some(EditRequestTarget {
                    thread_id,
                    node_id,
                    run_id,
                });
                view.status = i18n::local!(language, "原依頼・元会話は変更しません。編集後Enterで新しい会話へ送信", "The original request and conversation stay unchanged. Edit, then Enter to send in a new conversation").into();
                let key = view.draft.draft_id.clone();
                self.deferred_actions.extend(self.persist_active());
                self.views.insert(key.clone(), view);
                self.active_view_mut().items.cancel_pending();
                self.adopt_view(key);
                self.active_view_mut().items.cancel_pending();
                self.deferred_actions.push(UiAction::ActivateDraft {
                    draft_id: self.view().draft.draft_id.clone(),
                });
            }
            UiUpdate::IndexPreviewFailed {
                args,
                attempt,
                error,
            } => self.management.fail_preview(attempt, args, error),
            UiUpdate::IndexPreviewReady {
                args,
                attempt,
                text,
            } => {
                if self.management.accept_preview(attempt, args, text.clone())
                    && let Some(command) = self.management.pending.take()
                {
                    let label = if matches!(&command, Command::IndexRetry(args) if !management::explicit_index_targets(args))
                    {
                        i18n::local!(
                            self.config.ui.language,
                            "失敗した許可済み索引作業（全体）",
                            "Failed authorized index jobs (all)"
                        )
                        .into()
                    } else {
                        self.management.index_label()
                    };
                    self.set_confirmation(Confirmation::Index {
                        command,
                        attempt,
                        detail: match self.config.ui.language {
                            crate::config::UiLanguage::En => format!("{label}\n{text}\nExternal embedding API charges apply. Y to execute / N to cancel"),
                            crate::config::UiLanguage::Ja => format!("{label}\n{text}\n外部embedding APIの費用が発生します。Yで実行 / Nで取消"),
                        },
                    });
                }
            }
            UiUpdate::Management { title, text } => {
                self.management.append_text(title, text);
            }
            UiUpdate::ShutdownProgress {
                elapsed_ms,
                detail,
                force_available,
            } => {
                self.lifecycle
                    .accept_progress((elapsed_ms, detail, force_available));
                self.selection_mode = false;
                self.selection_frozen_at = None;
            }
            UiUpdate::ForceShutdown => {
                self.lifecycle.stop(true);
            }
            UiUpdate::Shutdown => self.lifecycle.stop(false),
        }
        if let Some(key) = window_reply {
            let budget = usize::try_from(self.config.cache.layout_bytes).unwrap_or(usize::MAX);
            let view = self.views.get_mut(&key).expect("matched navigation owner");
            view.navigation.set_loading(false);
            let amount = view.finish_navigation_reply();
            if retry_window {
                // Keep the user's unconsumed movement until fresh ordinals
                // arrive; never apply it against the rejected snapshot.
                view.navigation
                    .on_event(NavEvent::Read(ReadEvent::RebaseRequested {
                        ticket: (view.navigation.view_revision, None),
                        pending: Some(amount),
                    }));
                self.deferred_actions.push(UiAction::RebaseHistory {
                    thread_id: view
                        .thread_id
                        .clone()
                        .expect("navigation target has Thread"),
                    generation: view.generation,
                    view_revision: view.navigation.view_revision,
                    anchor: view.navigation.anchor.clone(),
                });
            } else if amount != 0 {
                let actions = view.scroll(amount, &key, &mut self.layout_cache, budget);
                self.deferred_actions.extend(actions);
            }
        }
        // Navigation is consumed before the batch/individual retention boundary.
        self.dirty = true;
    }
    fn command_outcome(&mut self, submission: CommandSubmission, result: Result<(), ApiError>) {
        let language = self.config.ui.language;
        let Some((key, view)) = self
            .views
            .iter_mut()
            .find(|(_, view)| view.draft.draft_id == submission.draft_id)
        else {
            return;
        };
        self.autosave.touch(key);
        let Some(pending) = view.pending.get_mut(&submission.revision) else {
            return;
        };
        let Some(cleared) = &pending.cleared_draft else {
            return;
        };
        if pending.status != ReceiptStatus::Accepting {
            return;
        }
        let replying = view
            .composer
            .reply_submission
            .as_ref()
            .is_some_and(|(revision, _)| *revision == submission.revision);
        let replied_to =
            replying.then(|| view.composer.reply_submission.as_ref().unwrap().1.clone());
        if replying {
            view.composer.reply_submission = None;
        }
        match result {
            Ok(()) => {
                if replied_to.as_deref().is_some_and(|id| {
                    view.composer
                        .reply
                        .as_ref()
                        .is_some_and(|target| target.message_id == id)
                }) {
                    view.composer.reply = None;
                }
                view.pending.remove(&submission.revision);
                if view
                    .operation_notice
                    .as_ref()
                    .is_none_or(|notice| notice.kind != history_interaction::NoticeKind::Failure)
                {
                    view.operation_notice = None;
                }
            }
            Err(error) => {
                pending.status = ReceiptStatus::Failed;
                pending.message = Some(error.message.clone());
                let restoration = if &view.draft == cleared {
                    let next = view.draft.revision + 1;
                    view.draft = pending.snapshot.clone();
                    view.draft.revision = next;
                    None
                } else {
                    Some(submission.revision)
                };
                let reason = error.message.lines().next().unwrap_or_default();
                let details = i18n::local!(language, "F6 エラー詳細", "F6 Error details");
                view.status = match restoration {
                    Some(revision) => format!("{details} | /restore {revision}: {reason}"),
                    None => format!(
                        "{details}: {reason} | {}",
                        i18n::local!(language, "入力を復元しました", "Input restored")
                    ),
                };
                view.operation_notice = Some(history_interaction::OperationNotice {
                    text: view.status.clone(),
                    kind: history_interaction::NoticeKind::Failure,
                    failure: Some(Box::new((restoration, error))),
                });
            }
        }
        self.dirty = true;
    }
    fn reject_agents_selection(&mut self, action: &UiAction) -> bool {
        match action {
            UiAction::SubmittedCommand { action, .. }
            | UiAction::ManagementIntent { action, .. } => self.reject_agents_selection(action),
            UiAction::SelectAgents {
                request_id,
                draft_id,
                generation,
                ..
            } => {
                if let Some(view) = self.views.values_mut().find(|v| {
                    v.draft.draft_id == *draft_id
                        && v.generation == *generation
                        && v.selecting_agents.as_deref() == Some(request_id.as_str())
                }) {
                    view.selecting_agents = None;
                    view.status = i18n::local!(
                        self.config.ui.language,
                        "AGENTS参照の選択は未受付です。本文を保持しています。再操作してください",
                        "AGENTS selection was not accepted. Text kept; try again"
                    )
                    .into();
                }
                true
            }
            _ => false,
        }
    }

    pub fn action_rejected(&mut self, action: &UiAction) {
        if let UiAction::NativeMemoryObservation { action, .. } = action {
            self.action_rejected(action);
            return;
        }
        let navigation = match action {
            UiAction::LoadNodeWindow {
                thread_id,
                generation,
                view_revision,
                node_id,
                ..
            } => Some((
                thread_id.as_str(),
                *generation,
                *view_revision,
                Some(node_id.as_str()),
            )),
            UiAction::LoadHistoryWindow {
                thread_id,
                generation,
                view_revision,
                ..
            } => Some((thread_id.as_str(), *generation, *view_revision, None)),
            _ => None,
        };
        if let Some((thread, generation, revision, node)) = navigation {
            if let Some(view) = self
                .views
                .values_mut()
                .find(|view| view.matches_navigation_reply(thread, generation, revision, node))
            {
                view.navigation
                    .on_event(NavEvent::Read(ReadEvent::OwnerRejected));
                view.status = i18n::local!(
                    self.config.ui.language,
                    "履歴の取得は未受付です。スクロールで再試行できます",
                    "History read was not accepted. Scroll to retry"
                )
                .into();
                self.dirty = true;
                return;
            }
            // A stale rejection must not disturb a newer navigation read.
            if self
                .views
                .values()
                .any(|view| view.matches(thread, generation) && view.navigation.request().is_some())
            {
                return;
            }
        }
        let rejected_agents = self.reject_agents_selection(action);

        if let UiAction::ManagementIntent {
            context,
            action: inner,
        } = action
            && let UiAction::IndexPreview { args, attempt } = inner.as_ref()
        {
            if self.management.accepts(
                context,
                &self.view().draft.draft_id,
                self.view().thread_id.as_deref(),
            ) {
                self.management.fail_preview(
                    *attempt,
                    args.clone(),
                    i18n::local!(
                        self.config.ui.language,
                        "索引previewは未受付です。P/Tで再操作してください",
                        "Index preview was not accepted. Retry with P/T"
                    )
                    .into(),
                );
                self.dirty = true;
            }
            return;
        }
        if let UiAction::IndexPreview { args, attempt } = action {
            self.management.fail_preview(
                *attempt,
                args.clone(),
                i18n::local!(
                    self.config.ui.language,
                    "索引previewは未受付です。P/Tで再操作してください",
                    "Index preview was not accepted. Retry with P/T"
                )
                .into(),
            );
            self.dirty = true;
            return;
        }
        if let UiAction::ManagementIntent { action, .. } = action {
            self.invalidate_management();
            self.action_rejected(action);
            return;
        }
        if let UiAction::SubmittedCommand { submission, action } = action {
            self.command_outcome(
                submission.clone(),
                Err(ApiError::new(
                    crate::protocol::ErrorCode::IoFailed,
                    i18n::local!(
                        self.config.ui.language,
                        "受付キューが満杯または終了済みです。再操作してください",
                        "The request queue is full or closed. Try again"
                    ),
                )),
            );
            if matches!(action.as_ref(), UiAction::ManagementIntent { action, .. } if matches!(action.as_ref(), UiAction::IndexPreview { .. }))
            {
                self.action_rejected(action);
            } else if matches!(action.as_ref(), UiAction::ManagementIntent { .. }) {
                self.invalidate_management();
            }
            return;
        }
        if rejected_agents {
            return;
        }
        if let UiAction::SaveDraft { thread_id, .. } = action {
            self.retry_save(
                thread_id,
                i18n::local!(
                    self.config.ui.language,
                    "下書き保存キューが満杯または終了済みです。本文を保持し再試行します",
                    "The draft-save queue is full or closed. Text kept; saving will retry"
                ),
            );
            return;
        }
        if matches!(action, UiAction::Quit) {
            // The frontend has not accepted shutdown. Keep editing and retry
            // available; a later rejected duplicate cannot undo an accepted one.
            self.lifecycle.reject_unaccepted();
        }
        if let UiAction::LoadToolPreview {
            thread_id,
            generation,
            key,
            request_revision,
            ..
        } = action
        {
            self.apply(UiUpdate::ToolPreview {
                thread_id: thread_id.clone(),
                generation: *generation,
                key: key.clone(),
                request_revision: *request_revision,
                result: Err(i18n::local!(
                    self.config.ui.language,
                    "出力の取得キューが満杯です。閉じて開くと再試行できます",
                    "The output-read queue is full. Close and reopen to retry"
                )
                .into()),
            });
            return;
        }
        if let UiAction::LoadDetailLinks {
            thread_id,
            generation,
            request_id,
            ..
        } = action
        {
            self.apply(UiUpdate::DetailLinks {
                thread_id: thread_id.clone(),
                generation: *generation,
                request_id: *request_id,
                result: Err(i18n::local!(
                    self.config.ui.language,
                    "リンクの取得キューが満杯です。閉じて開くと再試行できます",
                    "The link-read queue is full. Close and reopen to retry"
                )
                .into()),
            });
            return;
        }
        if let UiAction::RefreshTools {
            thread_id,
            generation,
            revision,
            ..
        } = action
        {
            self.apply(UiUpdate::ToolFacts {
                thread_id: thread_id.clone(),
                generation: *generation,
                revision: *revision,
                result: Err("tool state read queue is full".into()),
            });
            return;
        }
        let rebase = match action {
            UiAction::RebaseHistory {
                thread_id,
                generation,
                view_revision,
                ..
            } => Some((thread_id, generation, view_revision)),
            UiAction::RebaseStream(request) => Some((
                &request.thread_id,
                &request.generation,
                &request.view_revision,
            )),
            _ => None,
        };
        if let Some((thread_id, generation, view_revision)) = rebase {
            self.apply(UiUpdate::LoadFailed {
                thread_id: thread_id.clone(),
                generation: *generation,
                view_revision: Some(*view_revision),
                message: i18n::local!(
                    self.config.ui.language,
                    "履歴の再取得キューが満杯です。スクロールで再試行できます",
                    "The history-refresh queue is full. Scroll to retry"
                )
                .into(),
            });
            return;
        }
        if let UiAction::ThreadDeletion {
            request_id,
            args,
            execute,
            ..
        } = action
        {
            self.apply_thread_deletion(
                *request_id,
                args.clone(),
                *execute,
                Err(crate::protocol::ApiError::new(
                    crate::protocol::ErrorCode::InvalidState,
                    i18n::local!(
                        self.config.ui.language,
                        "処理キューが満杯です。削除は未受付です。もう一度開いてください",
                        "The work queue is full. Delete not accepted; reopen to retry"
                    ),
                )),
            );
            return;
        }
        if let UiAction::LoadModels { request_id, .. } = action {
            self.apply(UiUpdate::Models {
                request_id: *request_id,
                completed_at: chrono::Utc::now(),
                result: Err(i18n::local!(
                    self.config.ui.language,
                    "取得キューが満杯です。Ctrl+Rで再取得してください",
                    "The read queue is full. Ctrl+R retries"
                )
                .into()),
            });
            return;
        }
        if let UiAction::RecallInput {
            thread_id,
            generation,
            request_id,
            ..
        } = action
        {
            self.apply(UiUpdate::RecalledInput {
                thread_id: thread_id.clone(),
                generation: *generation,
                request_id: *request_id,
                result: Err(i18n::local!(
                    self.config.ui.language,
                    "処理キューが満杯です。もう一度上下キーで操作してください",
                    "The work queue is full. Use Up/Down again to retry"
                )
                .into()),
            });
            return;
        }
        if let UiAction::Send {
            draft_id, revision, ..
        }
        | UiAction::SendEdited {
            draft_id, revision, ..
        } = action
        {
            self.apply(UiUpdate::Receipt {
                draft_id: draft_id.clone(),
                revision: *revision,
                thread_id: None,
                status: ReceiptStatus::Failed,
                message: Some(
                    i18n::local!(
                        self.config.ui.language,
                        "受付キューが満杯です。本文を保持しました。再送してください",
                        "The request queue is full. Text kept; send again"
                    )
                    .into(),
                ),
            });
        } else {
            self.active_view_mut().status = i18n::local!(
                self.config.ui.language,
                "操作は未受付です。処理キューが空いてから再操作してください",
                "Operation not accepted. Try again when the work queue has room"
            )
            .into();
            self.dirty = true;
        }
    }
    fn begin_edit(&mut self) {
        let language = self.config.ui.language;
        let view = self.active_view_mut();
        if view.composer.edited() {
            view.status = i18n::local!(language, "入力できます", "Ready for input").into();
        }
        if view.pending.get(&view.draft.revision).is_some_and(|p| {
            matches!(
                p.status,
                ReceiptStatus::Accepted | ReceiptStatus::Preparing | ReceiptStatus::Held
            )
        }) {
            view.draft.text.clear();
            view.draft.cursor = 0;
            view.draft.attachments.clear();
            view.draft.folds.clear();
            view.draft.literal_paste = false;
            view.draft.typed_prefix = 0;
            view.draft.edit = None;
        }
        view.draft.revision += 1;
    }
    pub fn insert(&mut self, text: &str, pasted: bool) {
        let text = if pasted {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        let existing = self.view().draft.text.len();
        if existing.saturating_add(text.len()) > self.config.limits.draft_bytes as usize {
            self.active_view_mut().status = i18n::local!(
                self.config.ui.language,
                "下書きのbyte上限を超えます。貼付けを追加していません",
                "The paste would exceed the draft byte limit. Nothing added"
            )
            .into();
            self.dirty = true;
            return;
        }
        self.begin_edit();
        let fold = pasted
            && (text.chars().count() > self.config.ui.paste_fold_chars
                || text.lines().count() > self.config.ui.paste_fold_lines);
        let fold_id = self.next_fold;
        if fold {
            self.next_fold += 1;
        }
        let draft = &mut self.active_view_mut().draft;
        draft.insert_text(&text, pasted, fold.then_some(fold_id));
        self.dirty = true;
    }
    fn clear_current_draft(&mut self) {
        self.begin_edit();
        let draft = &mut self.active_view_mut().draft;
        draft.text.clear();
        draft.cursor = 0;
        draft.attachments.clear();
        draft.folds.clear();
        draft.literal_paste = false;
        draft.typed_prefix = 0;
        draft.edit = None;
        let action = self.view().draft_attachment_retention();
        self.deferred_actions.push(action);
        self.dirty = true;
    }
    fn delete(&mut self, backwards: bool) {
        let draft = &self.view().draft;
        if (backwards && draft.cursor == 0) || (!backwards && draft.cursor == draft.text.len()) {
            return;
        }
        self.begin_edit();
        let draft = &mut self.active_view_mut().draft;
        draft.delete_at_cursor(backwards);
        let action = self.view().draft_attachment_retention();
        self.deferred_actions.push(action);
        self.dirty = true;
    }
    fn persist_active(&self) -> Vec<UiAction> {
        let view = self.view();
        if !autosave::saveable(view) {
            return vec![];
        }
        view.thread_id
            .as_ref()
            .map(|thread_id| {
                vec![UiAction::SaveDraft {
                    thread_id: thread_id.clone(),
                    draft: view.draft.clone(),
                    anchor: view.navigation.anchor.clone(),
                    follow: view.navigation.follow(),
                }]
            })
            .unwrap_or_default()
    }
    fn local_drafts(&self, filter: &str) -> Vec<ThreadSummary> {
        self.views
            .iter()
            .filter(|(_, view)| {
                view.thread_id.is_none()
                    && (!view.draft.text.is_empty()
                        || !view.draft.attachments.is_empty()
                        || !view.pending.is_empty())
            })
            .map(|(key, view)| ThreadSummary {
                descendants: None,
                detail: None,
                title_truncated: false,
                activity_detail: None,
                latest_completion: None,
                awaiting_reply: 0,
                awaiting_thread_replies: 0,
                awaiting_named_count_exact: true,
                awaiting_named_count: 0,
                awaiting_thread_count: 0,
                awaiting_thread_count_exact: true,
                awaiting_replies_count_exact: true,
                awaiting_named_oldest_at: None,
                awaiting_replies: 0,
                last_end_message: None,
                last_input: None,
                activity: crate::activity::ActivityPhase::Idle,
                latest_run_stop_reason: None,
                revisit: None,
                thread_id: format!("draft:{key}"),
                title: i18n::local!(self.config.ui.language, "未送信の下書き", "Unsent draft")
                    .into(),
                cwd: view.cwd.to_string_lossy().into(),
                parent_thread_id: None,
                state: i18n::local!(self.config.ui.language, "未保存", "Not saved").into(),
                updated_at: String::new(),
                created_at: None,
                archived_at: None,
                tags: Vec::new(),
                excerpt: view.draft.text.chars().take(80).collect(),
                excerpt_complete: true,
            })
            .filter(|thread| {
                filter.is_empty()
                    || thread
                        .excerpt
                        .to_lowercase()
                        .contains(&filter.to_lowercase())
                    || thread.cwd.to_lowercase().contains(&filter.to_lowercase())
            })
            .collect()
    }
    fn adopt_view(&mut self, key: String) {
        self.views.get_mut(&key).expect("selected view").cache_touch = Some(Instant::now());
        self.active = key;
    }

    pub fn select_thread(&mut self, thread_id: String) -> Vec<UiAction> {
        self.thread_browser.mark_opened(&thread_id);
        self.operations = None;
        self.invalidate_management();
        self.models = None;
        self.branches = None;
        self.cancel_input_recall();
        if let Some(thread) = self.view().thread_id.clone() {
            let generation = self.view().generation;
            if let Some(action) = self.live_work_mut().deactivate(thread, generation) {
                self.deferred_actions.push(action);
            }
        }
        if let Some(action) = self.active_view_mut().clear_tool_observation() {
            self.deferred_actions.push(action);
        }
        self.active_view_mut().cancel_navigation();
        if let Some(key) = thread_id
            .strip_prefix("draft:")
            .filter(|key| self.views.contains_key(*key))
        {
            let key = key.to_owned();
            if let Some(saved) = self.views[&key].thread_id.clone() {
                return self.select_thread(saved);
            }
            let mut actions = self.persist_active();
            self.active_view_mut().items.cancel_pending();
            self.adopt_view(key);
            self.active_view_mut().items.cancel_pending();
            actions.push(UiAction::ActivateDraft {
                draft_id: self.view().draft.draft_id.clone(),
            });
            self.thread_browser.close();
            self.trim_bodies();
            self.dirty = true;
            return actions;
        }
        let mut actions = self.persist_active();
        self.generation += 1;
        let remembered = self
            .views
            .values()
            .find(|v| v.thread_id.as_deref() == Some(&thread_id))
            .map(|v| (v.navigation.anchor.clone(), v.navigation.follow()));
        let key = if let Some((key, _)) = self
            .views
            .iter()
            .find(|(_, v)| v.thread_id.as_deref() == Some(&thread_id))
        {
            key.clone()
        } else {
            let mut view = ThreadView::new(&self.config, self.startup_cwd.clone());
            view.palette = self.palette;
            view.thread_id = Some(thread_id.clone());
            view.draft_restore_pending = true;
            let key = view.draft.draft_id.clone();
            self.views.insert(key.clone(), view);
            key
        };
        self.active_view_mut().items.cancel_pending();
        self.active_view_mut().clear_unconfirmed_preview();
        self.adopt_view(key);
        self.active_view_mut().items.cancel_pending();
        self.thread_browser.close();
        let generation = self.generation;
        let view = self.active_view_mut();
        view.generation = generation;
        view.activity = Default::default();
        view.live_work.accept(None, Instant::now());
        view.navigation
            .on_event(NavEvent::Read(ReadEvent::ThreadSelected));
        actions.push(UiAction::SelectThread {
            thread_id: thread_id.clone(),
            generation,
            view_revision: view.navigation.view_revision,
            known_view: remembered,
        });
        self.trim_bodies();
        self.dirty = true;
        actions
    }
    pub fn new_chat(&mut self) -> Vec<UiAction> {
        self.operations = None;
        self.invalidate_management();
        self.models = None;
        self.branches = None;
        self.cancel_input_recall();
        if let Some(thread) = self.view().thread_id.clone() {
            let generation = self.view().generation;
            if let Some(action) = self.live_work_mut().deactivate(thread, generation) {
                self.deferred_actions.push(action);
            }
        }
        if let Some(action) = self.active_view_mut().clear_tool_observation() {
            self.deferred_actions.push(action);
        }
        self.active_view_mut().cancel_navigation();
        let mut actions = self.persist_active();
        let mut view = ThreadView::new(&self.config, self.startup_cwd.clone());
        view.palette = self.palette;
        let key = view.draft.draft_id.clone();
        self.views.insert(key.clone(), view);
        self.active_view_mut().items.cancel_pending();
        self.adopt_view(key);
        self.active_view_mut().items.cancel_pending();
        actions.push(UiAction::ActivateDraft {
            draft_id: self.view().draft.draft_id.clone(),
        });
        self.thread_browser.close();
        self.trim_bodies();
        self.dirty = true;
        actions
    }
    fn general_help(&self) -> help::Page {
        help::Page::guide(&self.config)
    }

    /// Animation deadlines only invalidate the visible footer; no worker action
    /// or history revision is produced by the display clock.
    pub fn animation_tick(&mut self, now: Instant) {
        // Commit the existing UI clock before drawing: a delayed observation
        // cannot move an already displayed second back into the past.
        // Display clocks never change a persisted draft or source anchor.
        self.views
            .get_mut(&self.active)
            .expect("active view exists")
            .activity
            .advance_clock(now);
        let visible = self.composer_active() && self.top_overlay().is_none();
        if visible && self.live_work_mut().advance(now) {
            self.dirty = true;
        }
        let browser_visible =
            self.top_overlay() == Some(overlay::Overlay::Threads) && !self.selection_mode;
        if self.thread_browser.watch_tick(browser_visible, now) {
            self.dirty = true;
        }
        let view = self.view();
        let demand = activity::MotionDemand {
            footer: view.footer_phase(),
            spinner: motion::select(view).is_some(),
            blink: view
                .live_work
                .blink_origin()
                .filter(|_| self.palette.live_work_dim().is_some()),
        };
        if self.animation.tick_demand(
            now,
            demand,
            visible,
            self.config.ui.max_fps,
            self.config.ui.motion == crate::config::MotionMode::On,
        ) {
            self.dirty = true;
        }
    }
    fn submit(&mut self) -> Vec<UiAction> {
        if !self.initialized {
            self.active_view_mut().status = i18n::local!(
                self.config.ui.language,
                "起動情報の読込み中です",
                "Loading startup information"
            )
            .into();
            return vec![];
        }
        self.active_view_mut().composer.stop_recall();
        let text = match crate::draft::decode(
            &self.view().draft.text,
            self.view().draft.attachments.clone(),
        ) {
            Ok((content, _)) => content.text,
            Err(error) => {
                self.active_view_mut().status = error.to_string();
                return vec![];
            }
        };
        if self.view().composer.reply.is_some() {
            return self.submit_reply();
        }
        if text.starts_with('/') && self.view().draft.command_is_typed() {
            let source = self.active.clone();
            let original = self.view().draft.clone();
            {
                let draft = &mut self.active_view_mut().draft;
                draft.clear_text();
                draft.literal_paste = false;
                draft.typed_prefix = 0;
                draft.revision += 1;
            }
            let cleared = self.view().draft.clone();
            self.command_rejected = false;
            let mut actions = self.slash(&text);
            if self.command_rejected {
                if let Some(view) = self.views.get_mut(&source) {
                    view.draft = original;
                }
            } else if actions.len() == 1
                && matches!(
                    actions[0],
                    UiAction::Command(_)
                        | UiAction::SelectAgents { .. }
                        | UiAction::Manage(_)
                        | UiAction::ReloadAttachments { .. }
                        | UiAction::Background { .. }
                        | UiAction::LoadEditRequest { .. }
                        | UiAction::Copy { .. }
                        | UiAction::RestoreSnapshot { .. }
                        | UiAction::PasteImage { .. }
                )
            {
                let submission = CommandSubmission {
                    draft_id: original.draft_id.clone(),
                    revision: original.revision,
                };
                if let Some(view) = self.views.get_mut(&source) {
                    view.pending.insert(
                        original.revision,
                        PendingSend {
                            snapshot: original,
                            cleared_draft: Some(cleared),
                            restored_revision: None,
                            status: ReceiptStatus::Accepting,
                            message: None,
                            source_node_id: None,
                            operation_id: None,
                            send: None,
                        },
                    );
                }
                let action = actions.pop().unwrap();
                actions.push(UiAction::SubmittedCommand {
                    submission,
                    action: Box::new(action),
                });
            } else if actions
                .iter()
                .any(|action| matches!(action, UiAction::Cancel { .. } | UiAction::CancelWait))
            {
                // A coalesced human control has no per-invocation receipt. Keep
                // its input rather than coupling priority admission to drafts.
                if let Some(view) = self.views.get_mut(&source) {
                    view.draft = original;
                }
            }
            return actions;
        }
        self.send_current()
    }
    fn submit_reply(&mut self) -> Vec<UiAction> {
        let language = self.config.ui.language;
        let view = self.active_view_mut();
        if view.composer.reply_submission.is_some() {
            return vec![];
        }
        if !view.draft.attachments.is_empty() || view.draft.edit.is_some() {
            view.status = i18n::local!(
                language,
                "返信は本文のみです。添付・編集を解除してください",
                "Replies are text only; remove attachments and edit mode"
            )
            .into();
            return vec![];
        }
        if view.draft.text.trim().is_empty() {
            return vec![];
        }
        let Some(target) = view.composer.reply.clone() else {
            return vec![];
        };
        let original = view.draft.clone();
        let submission = CommandSubmission {
            draft_id: original.draft_id.clone(),
            revision: original.revision,
        };
        view.draft.clear_text();
        view.draft.revision += 1;
        view.composer.reply_submission = Some((original.revision, target.message_id.clone()));
        view.pending.insert(
            original.revision,
            PendingSend {
                snapshot: original.clone(),
                cleared_draft: Some(view.draft.clone()),
                restored_revision: None,
                status: ReceiptStatus::Accepting,
                message: None,
                source_node_id: None,
                operation_id: None,
                send: None,
            },
        );
        vec![UiAction::SubmittedCommand {
            submission,
            action: Box::new(UiAction::Command(Command::MessageReply(
                crate::protocol::MessageReplyArgs {
                    message_id: target.message_id,
                    text: original.text,
                    sender_label: None,
                },
            ))),
        }]
    }
    /// An unsaved tab follows live defaults until the person explicitly picks a model.
    fn live_context_bar(&self) -> Option<chrome::ContextBar> {
        let view = self.view();
        let config = self.config.current();
        view.thread_id.as_ref().map(|_| chrome::ContextBar {
            usage: view.context_usage,
            auto_at: config.compaction.auto_at_tokens_for(
                view.auto_compact_at,
                view.connection
                    .as_deref()
                    .and_then(|name| config.connections.get(name)),
            ),
        })
    }
    fn refresh_connection_defaults(&mut self) {
        if self.view().thread_id.is_some() || self.view().explicit_model {
            return;
        }
        let config = self.config.current();
        let view = self.active_view_mut();
        view.connection = config.default_connection.clone();
        view.model = config.default_model.clone();
        if !view.explicit_effort {
            view.effort = config
                .default_connection
                .as_ref()
                .and_then(|name| config.connections.get(name))
                .and_then(|connection| connection.default_effort.clone());
        }
    }
    fn send_current(&mut self) -> Vec<UiAction> {
        self.refresh_connection_defaults();
        // The next submission ends the "right after the rewind" undo offer.
        self.rewind_undo = None;
        if self.view().composer.reply.is_some() {
            return self.submit_reply();
        }
        let language = self.config.ui.language;
        if self.view().selecting_agents.is_some() {
            self.active_view_mut().status = i18n::local!(
                language,
                "AGENTS参照を選択中です。本文を保持して完了を待ってください",
                "Selecting AGENTS reference. Text kept; wait for completion"
            )
            .into();
            return vec![];
        }

        self.dirty = true;
        let text = self.view().draft.text.clone();

        let view = self.active_view_mut();
        if view
            .pending
            .values()
            .any(|pending| pending.status == ReceiptStatus::Unknown)
        {
            view.status = i18n::local!(
                language,
                "送信結果を確認してから再送してください",
                "Check the unconfirmed operation receipt before sending again"
            )
            .into();
            return vec![];
        }
        if text.trim().is_empty() && view.draft.attachments.is_empty() {
            return vec![];
        }
        if view
            .pending
            .get(&view.draft.revision)
            .is_some_and(|p| p.status == ReceiptStatus::Accepting)
        {
            view.status = i18n::local!(language, "受付処理中です", "Accepting the request").into();
            return vec![];
        }
        if view
            .pending
            .get(&view.draft.revision)
            .is_some_and(|p| matches!(p.status, ReceiptStatus::Failed | ReceiptStatus::Cancelled))
        {
            view.draft.revision += 1;
        }
        let draft = view.draft.clone();
        // PendingSend owns the submitted copy while the worker waits for DB
        // admission. The composer is already the next input, not a saved ACK.
        view.draft.text.clear();
        view.draft.attachments.clear();
        view.draft.folds.clear();
        view.draft.cursor = 0;
        view.draft.literal_paste = false;
        view.draft.typed_prefix = 0;
        view.draft.edit = None;
        view.draft.revision += 1;
        let cleared = view.draft.clone();
        view.pending.retain(|_, pending| {
            !matches!(
                pending.status,
                ReceiptStatus::Completed | ReceiptStatus::Applied
            )
        });
        view.pending.insert(
            draft.revision,
            PendingSend {
                cleared_draft: Some(cleared),
                restored_revision: None,
                snapshot: draft.clone(),
                status: ReceiptStatus::Accepting,
                message: None,
                source_node_id: None,
                operation_id: None,
                send: Some(SendProgress {
                    started_at: Instant::now(),
                    reflected: false,
                }),
            },
        );
        view.status = i18n::local!(
            language,
            "送信要求を受け付け中",
            "Accepting the send request"
        )
        .into();
        view.follow_tail();
        let snapshot = Some(Box::new(draft.clone()));
        if let Some(edit) = draft.edit {
            return vec![UiAction::SendEdited {
                generation: view.generation,
                selection_revision: view.selection_revision,
                snapshot,
                draft_id: draft.draft_id,
                revision: draft.revision,
                source_thread_id: edit.thread_id,
                source_node_id: edit.node_id,
                cwd: view.cwd.clone(),
                text,
                attachments: draft.attachments,
                connection: view.connection.clone(),
                model: view.model.clone(),
                effort: view.effort.clone(),
            }];
        }
        vec![UiAction::Send {
            generation: view.generation,
            selection_revision: view.selection_revision,
            snapshot,
            draft_id: draft.draft_id,
            revision: draft.revision,
            thread_id: view.thread_id.clone(),
            cwd: view.cwd.clone(),
            text,
            attachments: draft.attachments,
            connection: view.connection.clone(),
            model: view.model.clone(),
            effort: view.effort.clone(),
        }]
    }
    fn slash_path(&self, argument: &str) -> Result<(PathBuf, String), &'static str> {
        let language = self.config.ui.language;
        let path = crate::input_path::relative_to(Path::new(unquote(argument)), &self.view().cwd);
        let wire = crate::input_path::utf8(&path)
            .map_err(|_| {
                i18n::local!(
                    language,
                    "パスはUTF-8で表現できる必要があります。操作は送信していません",
                    "The path must be representable in UTF-8. Operation not sent"
                )
            })?
            .to_owned();
        Ok((path, wire))
    }
    fn slash(&mut self, text: &str) -> Vec<UiAction> {
        let mut words = text.splitn(2, char::is_whitespace);
        let command = words.next().unwrap_or("");
        let argument = words.next().unwrap_or("").trim();
        self.active_view_mut().operation_notice = None;
        let thread_id = self.view().thread_id.clone();
        match command {
            "/ask" => match crate::cli::ask_slash(argument) {
                Ok(command) => self.execute_operation(command),
                Err(error) => self.command_error(error.trim()),
            },
            "/config" => match crate::cli::config_slash(argument) {
                Ok(crate::cli::ConfigSlashAction::Owner(command)) => self.execute_operation(*command),
                Ok(crate::cli::ConfigSlashAction::Check) => self.execute_client_operation(
                    crate::client_operation::ClientOperation::Config(crate::config_setup::ConfigCommand::Check),
                ),
                Err(error) => self.command_error(error.trim()),
            },
            "/schedule" | "/service" => match crate::cli::scheduled_work_slash(&text[1..]) {
                Ok(command) => self.execute_operation(command),
                Err(error) => self.command_error(error.trim()),
            },
            "/actions" | "/operations" => {
                self.open_operations(None);
                vec![]
            }
            "/details" => {
                self.details = Some(details::Details::new(self.view(), false));
                vec![]
            }
            "/links" => {
                self.details = Some(details::Details::new(self.view(), true));
                vec![]
            }
            "/received" => {
                let Some(thread_id) = thread_id else {
                    return self.command_error(i18n::local!(self.config.ui.language, "保存済みの会話を選択してください", "Select a saved conversation"));
                };
                if !argument.is_empty() {
                    return self.command_error(i18n::local!(self.config.ui.language,
                        "/received を実行し、一覧の「続き」を選んでください", "Use /received, then select More in the list"));
                }
                self.invalidate_management();
                self.management.open_text(ManagementView {
                    title: text_width::glyphs::localized!(
                        self.config.ui.language,
                        "受信記録 · 読込み中",
                        "受信記録 | 読込み中",
                        "Received records · Loading",
                        "Received records | Loading"
                    )
                    .into(),
                    text: String::new(),
                    scroll: 0,
                });
                vec![UiAction::LoadReceived { thread_id, cursor: None }]
            }
            "/retry" => {
                let Some(snapshot) = &self.view().activity.snapshot else {
                    return self
                        .command_error(i18n::local!(self.config.ui.language, "現在の復旧対象を読込み中です。F8で状態を確認してください", "Loading the recovery target. F8 shows its state"));
                };
                if snapshot.phase != activity::ActivityPhase::Recovery {
                    return self.command_error(
                        i18n::local!(self.config.ui.language, "現在の会話は復旧待ちではありません。F8で状態を確認してください", "This conversation is not awaiting recovery. F8 shows its state"),
                    );
                }
                let Some(run_id) = snapshot.run_id.clone() else {
                    return self.command_error(i18n::local!(self.config.ui.language, "復旧対象が未取得です。F8で状態を確認してください", "The recovery target is not loaded. F8 shows its state"));
                };
                vec![UiAction::Command(Command::RunRetry(
                    crate::protocol::RunRetryArgs::exact(run_id),
                ))]
            }
            "/stop" => thread_id
                .map(|thread_id| vec![UiAction::Cancel { thread_id }])
                .unwrap_or_default(),
            "/cancel-wait" => vec![UiAction::CancelWait],
            "/status" => {
                let (thread_id, all) = match argument {
                    "" => (None, false),
                    "all" => (None, true),
                    "thread" => match thread_id {
                        Some(thread_id) => (Some(thread_id), false),
                        None => {
                            return self.command_error(
                                i18n::local!(self.config.ui.language, "現在の会話は未保存です。全体は /status で確認できます", "This conversation is not saved. Use /status for global status"),
                            );
                        }
                    },
                    "global" => (None, false),
                    _ => {
                        return self
                            .command_error(i18n::local!(self.config.ui.language, "/status [all|thread]。条件の指定はF8の作業状態から", "/status [all|thread]. Use F8 Work status to set filters"));
                    }
                };
                self.execute_operation(Command::Status(StatusArgs {
                    thread_id,
                    all,
                    ..Default::default()
                }))
            }
            "/help" => self.show_help(self.general_help()),
            "/new" => self.new_chat(),
            "/threads" => {
                let drafts = self.local_drafts(argument);
                let preferred = self.view().thread_id.clone();
                if argument == "active" {
                    vec![
                        self.thread_browser
                            .open_watch(String::new(), None, preferred),
                    ]
                } else if argument == "descendants" {
                    self.open_descendant_watch()
                } else {
                    vec![self.thread_browser.open(argument.into(), drafts, preferred)]
                }
            }
            "/switch" if !argument.is_empty() => self.select_thread(argument.into()),
            "/compact-max" => vec![UiAction::Command(Command::ContextEdit(ContextEditArgs {
                max_chars: None,
                thread_id: thread_id.clone(),
                action: ContextEditAction::Maximal,
                from_node_id: None,
                to_node_id: None,
            }))],
            "/compact" => vec![UiAction::Command(Command::Compact(ThreadTarget {
                thread_id,
            }))],
            "/edit" => {
                let node_id = if argument.is_empty() {
                    self.view().navigation.anchor.node_id.clone().or_else(|| {
                        self.view()
                            .nodes()
                            .iter()
                            .rev()
                            .find(|node| node.role == "user")
                            .map(|node| node.node_id.clone())
                    })
                } else {
                    Some(argument.into())
                };
                if let (Some(thread_id), Some(node_id)) = (thread_id, node_id) {
                    vec![UiAction::LoadEditRequest {
                        thread_id,
                        node_id,
                        generation: self.view().generation,
                        draft_revision: self.view().draft.revision,
                    }]
                } else {
                    self.command_error(i18n::local!(self.config.ui.language, "/edit [user-node-id] は保存済み依頼で使えます", "/edit [user-node-id] requires a saved request"))
                }
            }
            "/rewind" => {
                // Pick a past request like /edit; the path is cut back to just
                // before it. The owner refuses while work is live.
                let request = if argument.is_empty() {
                    self.view().navigation.anchor.node_id.clone().or_else(|| {
                        self.view()
                            .nodes()
                            .iter()
                            .rev()
                            .find(|node| node.role == "user")
                            .map(|node| node.node_id.clone())
                    })
                } else {
                    Some(argument.into())
                };
                // The owner picks the path node just before the request.
                let not_a_request = request.as_ref().is_some_and(|request| {
                    self.view()
                        .nodes()
                        .iter()
                        .any(|node| &node.node_id == request && node.role != "user")
                });
                if let (Some(thread_id), Some(node_id), false) = (thread_id, request, not_a_request)
                {
                    // Same confirmation as the history key (#246).
                    self.begin_rewind(thread_id, node_id)
                } else {
                    self.command_error(i18n::local!(self.config.ui.language, "/rewind [user-node-id] は保存済みの過去の依頼で使えます", "/rewind [user-node-id] requires an earlier saved request"))
                }
            }
            "/branches" => self.open_branches((!argument.is_empty()).then(|| argument.to_owned())),
            "/index" => self.index_command(argument),
            "/search" if !argument.is_empty() => {
                self.management.scope = None;
                vec![UiAction::Manage(Command::HistorySearch(
                    HistorySearchArgs {
                        query: argument.into(),
                        limit: 20,
                        ..Default::default()
                    },
                ))]
            }
            "/fork" => {
                let node_id = if argument.is_empty() {
                    self.view()
                        .navigation
                        .anchor
                        .node_id
                        .clone()
                        .or_else(|| self.view().nodes().last().map(|n| n.node_id.clone()))
                } else {
                    Some(argument.into())
                };
                if let (Some(thread_id), Some(node_id)) = (thread_id, node_id) {
                    vec![UiAction::Command(Command::ThreadFork(ThreadForkArgs {
                        agents: None,
                        thread_id,
                        node_id,
                        cwd: None,
                    }))]
                } else {
                    self.command_error(i18n::local!(self.config.ui.language, "/fork [node-id] は保存済み履歴で使えます", "/fork [node-id] requires saved history"))
                }
            }
            "/models" => self.open_models(argument),
            "/model" if argument.is_empty() => {
                let view = self.view();
                self.show_help(help::Page::info(
                    i18n::local!(self.config.ui.language, "モデル設定", "Model settings"),
                    i18n::local!(self.config.ui.language, "現在の会話の設定", "Settings for the current conversation"),
                    command_diagnostics::model_settings(self.config.ui.language, view.connection.as_deref(), view.model.as_deref(), view.effort.as_deref()),
                ))
            }
            "/model" => {
                let parts: Vec<_> = argument.split_whitespace().collect();
                if parts.len() != 2 || !self.config.current().connections.contains_key(parts[0]) {
                    return self.command_error(i18n::local!(self.config.ui.language, "/model <connection> <model> を指定してください", "Specify /model <connection> <model>"));
                }
                self.change_model(parts[0].into(), parts[1].into())
            }
            "/effort" if !argument.is_empty() => {
                let effort = if argument == "none" {
                    String::new()
                } else {
                    argument.to_owned()
                };
                if thread_id.is_none() {
                    self.active_view_mut().effort = Some(effort);
                    self.active_view_mut().explicit_effort = true;
                    vec![]
                } else {
                    vec![UiAction::Command(Command::ThreadSet(Box::new(ThreadSetArgs {
                        thread_id,
                        effort: Some(effort),
                        ..Default::default()
                    })))]
                }
            }
            "/agents" if argument.is_empty() => self.show_help(help::Page::info(
                i18n::local!(self.config.ui.language, "AGENTS参照", "AGENTS reference"),
                i18n::local!(self.config.ui.language, "次の新しいTurnで読む指示ファイル（現在Turnのsnapshotは不変）", "Instruction file for the next new Turn (the current Turn snapshot stays unchanged)"),
                command_diagnostics::agents_path(self.config.ui.language, &self.view().agents_path),
            )),
            "/agents" => {
                if let Some(thread_id) = thread_id {
                    vec![UiAction::Command(Command::ThreadSet(Box::new(ThreadSetArgs {
                        thread_id: Some(thread_id),
                        agents: Some(argument.into()),
                        ..Default::default()
                    })))]
                } else {
                    let view = self.view();
                    let cwd = match crate::input_path::utf8(&view.cwd) {
                        Ok(cwd) => cwd.to_owned(),
                        Err(_) => {
                            return self.command_error(i18n::local!(self.config.ui.language, "作業場所はUTF-8で表現できる必要があります", "The working directory must be representable in UTF-8"));
                        }
                    };
                    let config = self.config.current();
                    let follow_defaults = !view.explicit_model;
                    let args = crate::protocol::ThreadCreateArgs {
                        agents: Some(argument.into()),
                        cwd: Some(cwd),
                        connection: if follow_defaults { config.default_connection.clone() } else { view.connection.clone() },
                        model: if follow_defaults { config.default_model.clone() } else { view.model.clone() },
                        effort: if follow_defaults && !view.explicit_effort {
                            config.default_connection.as_ref().and_then(|name| config.connections.get(name)).and_then(|connection| connection.default_effort.clone())
                        } else { view.effort.clone() },
                        parent_thread_id: None,
                    };
                    self.select_agents(args)
                }
            }
            "/cwd" if argument.is_empty() => self.show_help(help::Page::info(
                i18n::local!(self.config.ui.language, "作業フォルダー", "Working directory"),
                i18n::local!(self.config.ui.language, "現在の会話でコマンドを実行する場所", "Where commands run in the current conversation"),
                command_diagnostics::cwd_path(self.config.ui.language, self.view().cwd.display()),
            )),
            "/cwd" if !argument.is_empty() => {
                let (path, wire_path) = match self.slash_path(argument) {
                    Ok(path) => path,
                    Err(error) => return self.command_error(error),
                };
                if thread_id.is_none() {
                    self.active_view_mut().agents_path =
                        path.join("AGENTS.md").to_string_lossy().into_owned();
                    self.active_view_mut().cwd = path;
                    vec![]
                } else {
                    vec![UiAction::Command(Command::ThreadSet(Box::new(ThreadSetArgs {
                        thread_id,
                        cwd: Some(wire_path),
                        ..Default::default()
                    })))]
                }
            }
            "/attach" if !argument.is_empty() => {
                let (path, _) = match self.slash_path(argument) {
                    Ok(path) => path,
                    Err(error) => return self.command_error(error),
                };
                self.begin_edit();
                let position = self.view().draft.cursor;
                self.active_view_mut().draft.insert_attachment(
                    UiAttachment {
                        id: uuid::Uuid::new_v4().to_string(),
                        path,
                        kind: "file".into(),
                        state: "pending".into(),
                        position: None,
                    },
                    position,
                );
                vec![]
            }
            "/attachments" => {
                let language = self.config.ui.language;
                let mut text = self
                    .view()
                    .draft
                    .attachments
                    .iter()
                    .map(|a| match language {
                        crate::config::UiLanguage::Ja => text_width::glyphs::formatted!(
                            "下書き: {} · {} · {}\n{}",
                            "下書き: {} | {} | {}\n{}",
                            a.id,
                            a.kind,
                            a.state,
                            a.path.display()
                        ),
                        crate::config::UiLanguage::En => text_width::glyphs::formatted!(
                            "Draft: {} · {} · {}\n{}",
                            "Draft: {} | {} | {}\n{}",
                            a.id,
                            a.kind,
                            a.state,
                            a.path.display()
                        ),
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if text.is_empty() {
                    text =
                        i18n::local!(language, "下書きの添付はありません", "No draft attachments")
                            .into();
                }
                text.push_str(i18n::local!(language, "\n\n保存済みselectionはselected/managed/unavailable_reasonで表示します。/detach IDは送信選択だけを解除し、外部ファイルを削除しません。", "\n\nSaved selections show selected/managed/unavailable_reason. /detach ID only removes the send selection; it does not delete external files."));
                self.management.mode = management::ManagementMode::Attachments;
                self.management.scope = None;
                self.management.open_text(ManagementView {
                    title: i18n::local!(language, "添付管理", "Attachment management").into(),
                    text,
                    scroll: 0,
                });
                thread_id
                    .map(|thread_id| {
                        vec![UiAction::Manage(Command::AttachmentList(AttachmentListArgs {
                            attachment_ids: None,
                            thread_id: Some(thread_id),
limit: crate::protocol::DEFAULT_LIST_LIMIT,
cursor: None,
                        }))]
                    })
                    .unwrap_or_default()
            }
            "/reload-attachments" => thread_id
                .map(|thread_id| vec![UiAction::ReloadAttachments { thread_id }])
                .unwrap_or_else(|| {
                    self.command_error(i18n::local!(self.config.ui.language, "保存済み会話で /reload-attachments を実行してください", "Run /reload-attachments in a saved conversation"))
                }),
            "/detach" if !argument.is_empty() => {
                if self
                    .view()
                    .draft
                    .attachments
                    .iter()
                    .any(|a| a.id == argument)
                {
                    self.begin_edit();
                    self.active_view_mut().draft.remove_attachment(argument);
                    vec![self.view().draft_attachment_retention()]
                } else if let Some(thread_id) = thread_id {
                    vec![UiAction::Command(Command::AttachmentRemove(
                        AttachmentRemoveArgs {
                            thread_id: Some(thread_id),
                            attachment_id: argument.into(),
                        },
                    ))]
                } else {
                    self.command_error(i18n::local!(self.config.ui.language, "指定IDは下書きに存在しません", "The specified ID is not in the draft"))
                }
            }
            "/reasoning" => self.toggle_reasoning(argument),
            "/image" | "/paste-image" => {
                let view = self.view();
                let pin = ClipboardPastePin::default();
                let action = UiAction::PasteImage {
                    pin: pin.clone(),
                    draft_id: view.draft.draft_id.clone(),
                    revision: view.draft.revision,
                    thread_id: view.thread_id.clone().or_else(|| view.draft.edit.as_ref().map(|edit| edit.thread_id.clone())),
                    position: view.draft.cursor,
                };
                let view = self.active_view_mut();
                view.clipboard_pins.push((view.draft.draft_id.clone(), Arc::downgrade(&pin.0)));
                vec![action]
            }
            "/copy" => {
                let parts = argument.split_whitespace().collect::<Vec<_>>();
                match parts.as_slice() {
                    [] => self.choose_code(true),
                    ["all"] => self
                        .copy_target()
                        .map(|node_id| {
                            vec![UiAction::Copy {
                                node_id,
                                code_block: None,
                            }]
                        })
                        .unwrap_or_else(|| self.command_error(i18n::local!(self.config.ui.language, "コピー対象の回答がありません", "There is no response to copy"))),
                    [node] => vec![UiAction::Copy {
                        node_id: (*node).into(),
                        code_block: None,
                    }],
                    [node, index] => match index.parse::<usize>() {
                        Ok(index) => vec![UiAction::Copy {
                            node_id: (*node).into(),
                            code_block: Some(index),
                        }],
                        Err(_) => self.command_error(
                            i18n::local!(self.config.ui.language, "コード番号は0以上の整数です。/copy [all | node-id [番号]]", "Code index must be a non-negative integer. /copy [all | node-id [index]]"),
                        ),
                    },
                    _ => self.command_error(i18n::local!(self.config.ui.language, "/copy [all | node-id [番号]]", "/copy [all | node-id [index]]")),
                }
            }
            "/select" => {
                self.selection_mode = !self.selection_mode;
                vec![]
            }
            "/paste" => self.paste_command(argument),
            "/replies" => {
                self.queue_popup.epoch=self.queue_popup.epoch.wrapping_add(1); self.queue_popup.replies=true; self.queue_popup.visible=true; self.queue_popup.archives=None; self.queue_popup.selected=0; vec![]
            }
            "/queue" => {
                self.queue_popup.replies=false;
                self.queue_popup.epoch = self.queue_popup.epoch.wrapping_add(1);
                self.queue_popup.visible = true;
                self.queue_popup.archives = None;
                self.queue_popup.selected = 0;
                vec![]
            }
            "/restore" if argument == "list" => {
                self.queue_popup.replies=false;
                self.queue_popup.epoch = self.queue_popup.epoch.wrapping_add(1);
                self.queue_popup.visible = true;
                self.queue_popup.archive_loading = true;
                self.queue_popup.archive_error = None;
                self.queue_popup.archives = Some(vec![]);
                vec![UiAction::ListRestore {
                    thread_id: self.view().thread_id.clone(),
                    generation: self.view().generation,
                    request_id: self.queue_popup.epoch,
                }]
            }
            "/restore" if argument.starts_with("draft ") => vec![UiAction::RestoreArchive {
                archive_id: argument[6..].trim().into(),
                target: self.recovery_target(),
            }],
            "/restore" if argument.is_empty() => {
                let Some(thread_id) = thread_id else {
                    return self.command_error(i18n::local!(self.config.ui.language, "入力範囲の復元は保存済み会話で /restore を実行してください。下書きの復元は /restore 番号です", "Use /restore in a saved conversation to restore the input range. Use /restore <number> for a draft"));
                };
                vec![UiAction::Command(Command::ContextEdit(ContextEditArgs {
                    max_chars: None,
                    thread_id: Some(thread_id),
                    action: ContextEditAction::Restore,
                    from_node_id: None,
                    to_node_id: None,
                }))]
            }
            "/restore" => {
                let Some(revision) = argument.parse::<u64>().ok() else {
                    return self.command_error(i18n::local!(self.config.ui.language, "引数なしの /restore は入力範囲の復元、/restore 番号は失敗した下書きの復元です", "/restore restores the input range; /restore <number> restores a failed draft"));
                };
                if let Some(pending) = self.view().pending.get(&revision)
                    && let Some(node_id) = &pending.source_node_id
                    && let Some(thread_id) = thread_id.clone()
                {
                    return vec![UiAction::RestoreSnapshot {
                        draft_id: pending.snapshot.draft_id.clone(),
                        revision,
                        node_id: node_id.clone(),
                        thread_id,
                        expected_revision: self.view().draft.revision,
                    }];
                }
                let snapshot = self
                    .view()
                    .pending
                    .get(&revision)
                    .map(|p| p.snapshot.clone());
                if let Some(snapshot) = snapshot {
                    let next = self.view().draft.revision + 1;
                    self.active_view_mut().draft = snapshot;
                    self.active_view_mut().draft.revision = next;
                    vec![]
                } else {
                    self.command_error(i18n::local!(self.config.ui.language, "保存された失敗snapshotがありません", "No saved failure snapshot"))
                }
            }
            "/cancel" => thread_id
                .map(|thread_id| vec![UiAction::Cancel { thread_id }])
                .unwrap_or_default(),
            "/background" => match self.background_visible_shell() {
                Some(action) => vec![action],
                None if thread_id.is_some() => self.command_error(self.no_foreground_shell()),
                None => vec![],
            },
            "/reconnect" if argument.is_empty() => vec![UiAction::ReconnectCompose],
            "/quit" => {
                self.lifecycle.begin();
                self.selection_mode = false;
                let mut actions = self.persist_active();
                actions.push(UiAction::Quit);
                actions
            }
            _ => self.command_error(i18n::local!(self.config.ui.language, "未知のコマンドです。/help を参照してください", "Unknown command. See /help")),
        }
    }
    fn paste_command(&mut self, argument: &str) -> Vec<UiAction> {
        let mut parts = argument.split_whitespace();
        let Some(id) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "/paste <id> show|edit|remove を指定してください",
                "Specify /paste <id> show|edit|remove"
            ));
        };
        let mode = parts.next().unwrap_or("show");
        let Some(fold) = self.view().draft.folds.iter().find(|f| f.id == id).cloned() else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "貼付けブロックがありません",
                "No paste block found"
            ));
        };
        if mode == "remove" {
            let was_pending = self
                .view()
                .pending
                .get(&self.view().draft.revision)
                .is_some_and(|p| p.status == ReceiptStatus::Accepting);
            self.begin_edit();
            if was_pending {
                return vec![];
            }
            let draft = &mut self.active_view_mut().draft;
            draft.adjust_attachments(fold.start, fold.end, 0);
            draft.typed_prefix = draft.typed_prefix.min(fold.start);
            draft.text.replace_range(fold.start..fold.end, "");
            adjust_folds(&mut draft.folds, fold.start, fold.end, 0);
            draft.cursor = fold.start;
        } else if matches!(mode, "show" | "edit") {
            let draft = &mut self.active_view_mut().draft;
            if let Some(f) = draft.folds.iter_mut().find(|f| f.id == id) {
                f.expanded = true;
            }
            draft.cursor = fold.start;
        } else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "show|edit|remove を指定してください",
                "Specify show|edit|remove"
            ));
        }
        vec![]
    }
    fn toggle_reasoning(&mut self, argument: &str) -> Vec<UiAction> {
        let node_id = if argument.is_empty() {
            self.view().navigation.anchor.node_id.clone().or_else(|| {
                self.view()
                    .nodes()
                    .iter()
                    .rev()
                    .find(|n| !n.reasoning_ranges.is_empty())
                    .map(|n| n.node_id.clone())
            })
        } else {
            Some(argument.into())
        };
        let Some(node_id) = node_id else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "推論テキストを含むnodeがありません",
                "No node contains reasoning text"
            ));
        };
        let view = self.active_view_mut();
        let Some(node) = view
            .nodes()
            .iter()
            .find(|node| node.node_id == node_id && !node.reasoning_ranges.is_empty())
        else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "指定nodeに表示可能な推論テキストがありません",
                "The selected node has no displayable reasoning text"
            ));
        };
        let offset = node.reasoning_ranges[0].0;
        let source_start = node.base_char_offset;
        let source_end = source_start + node.text.chars().count();
        if view.reasoning_expanded.remove(&node_id) {
            return vec![];
        }
        view.reasoning_expanded.insert(node_id.clone());
        view.navigation.on_event(NavEvent::ReasoningExpanded {
            anchor: ViewAnchor {
                node_id: Some(node_id.clone()),
                char_offset: offset,
            },
        });
        if (offset < source_start || offset >= source_end)
            && let Some(thread_id) = view.thread_id.clone()
        {
            return vec![UiAction::LoadNodeWindow {
                thread_id,
                generation: view.generation,
                node_id,
                char_offset: offset,
                view_revision: view.navigation.view_revision,
            }];
        }
        vec![]
    }
    fn index_command(&mut self, argument: &str) -> Vec<UiAction> {
        let words: Vec<_> = argument.split_whitespace().collect();
        let (space, parts) = if words.first() == Some(&"space") {
            let Some(id) = words.get(1) else {
                return self.command_error(i18n::local!(
                    self.config.ui.language,
                    "/index space SPACE-ID [all|thread|threads ID...] を指定してください",
                    "Specify /index space SPACE-ID [all|thread|threads ID...]."
                ));
            };
            (Some((*id).to_owned()), &words[2..])
        } else {
            (None, words.as_slice())
        };
        // `/index all kinds all`: kinds to add for this selection.
        let (parts, kinds) = match parts.iter().position(|word| *word == "kinds") {
            Some(at) => (&parts[..at], parts[at + 1..].to_vec()),
            None => (parts, Vec::new()),
        };
        let mut selection = match parts {
            [] | ["status"] => None,
            ["all"] => Some(IndexArgs {
                kinds: Vec::new(),
                scope: Some(IndexScope::All),
                ..Default::default()
            }),
            ["threads", ids @ ..] if !ids.is_empty() => Some(IndexArgs {
                kinds: Vec::new(),
                scope: Some(IndexScope::Threads),
                thread_ids: ids.iter().map(|id| (*id).into()).collect(),
                ..Default::default()
            }),
            ["thread"] => self.view().thread_id.clone().map(|id| IndexArgs {
                kinds: Vec::new(),
                scope: Some(IndexScope::Threads),
                thread_ids: vec![id],
                ..Default::default()
            }),
            _ => {
                return self.command_error(i18n::local!(
                    self.config.ui.language,
                    "/index [status|all|thread|threads THREAD-ID ...] [kinds KIND ...] を指定してください",
                    "Specify /index [status|all|thread|threads THREAD-ID ...] [kinds KIND ...]."
                ));
            }
        };
        if let Some(selection) = selection.as_mut() {
            selection.kinds = kinds.iter().map(|kind| (*kind).to_owned()).collect();
        }
        if parts == ["thread"] && selection.is_none() {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "未保存の下書きには索引対象会話がありません",
                "An unsaved draft has no conversation to index"
            ));
        }
        if let Some(space) = space {
            let args = selection.get_or_insert_default();
            args.space_id = Some(space);
        }
        self.management.mode = management::ManagementMode::Index;
        self.management.scope = selection.clone();
        self.management.reset_preview();
        self.management.open_text(ManagementView {
            title: i18n::local!(self.config.ui.language, "Index管理", "Index management").into(),
            text: i18n::local!(self.config.ui.language,
                "現在の索引状態を取得中。停止理由は過去の記録で、待機中の要求を示しません。\nTで失敗分を再試行（previewと確認）。B/Rは明示対象が必要です。\n/search QUERYで検索。会話は続けられます。外部APIの利用で費用が発生する場合があります。",
                "Loading the current index status. A stop reason is a past record, not a waiting request.\nT retries failures after preview and confirmation. B/R require explicit targets.\nUse /search QUERY to search. You can continue the conversation. External API use may incur charges."
            ).into(),
            scroll: 0,
        });
        let args = selection.clone().unwrap_or_default();
        let mut actions = vec![UiAction::Manage(management::index_status(args))];
        if let Some(selection) = selection.filter(management::explicit_index_targets) {
            let attempt = self.management.begin_preview(selection.clone());
            actions.push(UiAction::IndexPreview {
                args: selection,
                attempt,
            });
        }
        actions
    }
    fn operation_context(&self, references: bool) -> operations::Context {
        let view = self.view();
        let node_id = self
            .details
            .as_ref()
            .map(|details| details.node_id.clone())
            .or_else(|| view.navigation.anchor.node_id.clone())
            .or_else(|| view.nodes().last().map(|node| node.node_id.clone()))
            .unwrap_or_default();
        // An observed empty snapshot is authoritative; do not revive an older
        // ThreadDetails target just because the current projection has no Run.
        let current_run = view
            .activity
            .snapshot
            .as_ref()
            .map_or_else(|| view.run_id.clone(), |snapshot| snapshot.run_id.clone())
            .unwrap_or_default();
        let current_turn = view
            .activity
            .snapshot
            .as_ref()
            .map_or_else(|| view.turn_id.clone(), |snapshot| snapshot.turn_id.clone())
            .unwrap_or_default();
        let mut context = operations::Context {
            phase: view.activity.phase(),
            follows_current: !references,
            thread: view.thread_id.clone().unwrap_or_default(),
            node: node_id.clone(),
            run: current_run.clone(),
            current_run,
            turn: current_turn,
            cwd: view.cwd.clone(),
            ..Default::default()
        };
        if !references {
            return context;
        }
        let mut fields = view
            .nodes()
            .iter()
            .find(|node| node.node_id == node_id)
            .map(|node| node.presentation.fields.clone())
            .unwrap_or_default();
        if let Some(field) = self
            .details
            .as_ref()
            .and_then(|details| details.selected_field(view))
        {
            fields.push(field);
        }
        if let Some(management) = self.management.structured()
            && let Some(field) = management.fields.get(management.selected)
        {
            fields.push(field.clone());
        }
        for field in fields {
            if let Some(target) = operations::TargetKind::from_field_key(&field.key) {
                context.set_reference(target, field.value);
            }
        }
        context
    }
    fn invalidate_management(&mut self) {
        if self.management.is_some() {
            self.deferred_actions.push(UiAction::ManagementClosed);
        }
        self.management.close();
        if matches!(
            self.confirmation,
            Some(Confirmation::Index { .. } | Confirmation::Operation { .. })
        ) {
            self.confirmation = None;
        }
    }
    fn open_operations(&mut self, selected: Option<operations::OpKind>) {
        let context = self.operation_context(selected.is_some());
        self.invalidate_management();
        let mut operations = operations::Operations::new(context);
        operations.set_language(self.config.ui.language);
        if let Some(selected) = selected {
            operations.select(selected);
        }
        self.operations = Some(operations);
    }
    fn detail_key(&mut self, key: KeyEvent) -> Vec<UiAction> {
        let mut details = self.details.take().unwrap();
        let mut next = self.next_detail_request;
        let outcome = details.key(key, self.view(), &mut next);
        self.next_detail_request = next;
        if !matches!(outcome, details::Outcome::Close) {
            self.details = Some(details);
        }
        match outcome {
            details::Outcome::Action(action) => vec![*action],
            details::Outcome::Operation(index) => {
                self.open_operations(Some(index));
                vec![]
            }
            _ => vec![],
        }
    }
    fn select_agents(&mut self, args: crate::protocol::ThreadCreateArgs) -> Vec<UiAction> {
        let view = self.active_view_mut();
        if view.selecting_agents.is_some() {
            return vec![];
        }
        let request_id = uuid::Uuid::new_v4().to_string();
        view.selecting_agents = Some(request_id.clone());
        vec![UiAction::SelectAgents {
            request_id,
            draft_id: view.draft.draft_id.clone(),
            generation: view.generation,
            args,
        }]
    }

    fn execute_client_operation(
        &mut self,
        operation: crate::client_operation::ClientOperation,
    ) -> Vec<UiAction> {
        let id = operation.catalogue();
        let language = self.config.ui.language;
        let meaning = operations::catalogue_meaning(id, language);
        self.details = None;
        self.management.mode = management::ManagementMode::General;
        self.management.open_text(ManagementView {
            title: operations::catalogue_label(id, language),
            text: match language {
                crate::config::UiLanguage::Ja => {
                    format!("{meaning}\n処理しています。閉じても受付済みの処理は続行します。")
                }
                crate::config::UiLanguage::En => format!(
                    "{meaning}\nProcessing. Accepted work continues even if this screen is closed."
                ),
            },
            scroll: 0,
        });
        vec![UiAction::ClientOperation(Box::new(operation))]
    }

    fn execute_operation(&mut self, command: Command) -> Vec<UiAction> {
        if let Command::ThreadCreate(args) = &command
            && args.agents.is_some()
            && self.view().thread_id.is_none()
        {
            return self.select_agents(args.clone());
        }

        if let Command::ThreadBranches(args) = &command {
            return self.open_branches(args.thread_id.clone());
        }
        self.details = None;
        match &command {
            Command::IndexBackfill(args)
            | Command::IndexRetry(args)
            | Command::IndexRebuild(args) => {
                if !matches!(&command, Command::IndexRetry(_))
                    && !management::explicit_index_targets(args)
                {
                    return self.command_error(i18n::local!(
                        self.config.ui.language,
                        "索引の実行対象を明示してください",
                        "Specify an indexing target"
                    ));
                }
                self.management.scope = Some(args.clone());
                self.management.reset_preview();
                self.management.pending = Some(command.clone());
                self.management.mode = management::ManagementMode::Index;
                let attempt = self.management.begin_preview(args.clone());
                self.management.open_text(ManagementView {
                    title: text_width::glyphs::localized!(
                        self.config.ui.language,
                        "索引 · 費用preview",
                        "索引 | 費用preview",
                        "Index · Cost preview",
                        "Index | Cost preview"
                    )
                    .into(),
                    text: i18n::local!(
                        self.config.ui.language,
                        "対象件数を確認しています。まだ実行していません",
                        "Checking the number of targets. Nothing has been executed yet."
                    )
                    .into(),
                    scroll: 0,
                });
                return vec![
                    UiAction::Manage(management::index_status(args.clone())),
                    UiAction::IndexPreview {
                        args: args.clone(),
                        attempt,
                    },
                ];
            }
            Command::ThreadDelete(args) => {
                return self.begin_thread_deletion_scope(args.thread_id.clone(), args.descendants);
            }
            Command::IndexRemove(args) if !args.dry_run => {
                self.set_confirmation(Confirmation::Operation {
                    command: command.clone(),
                    detail: match self.config.ui.language {
                        crate::config::UiLanguage::En => format!(
                            "Deleting index {} for good. Recreating it means paid embedding.",
                            args.space_id
                        ),
                        crate::config::UiLanguage::Ja => format!(
                            "索引 {} を完全に削除します。作り直すには埋め込みの費用がかかります。",
                            args.space_id
                        ),
                    },
                });
                return vec![];
            }
            Command::StorageCollect(args) => {
                self.set_confirmation(Confirmation::Operation {
                    command: command.clone(),
                    detail: match self.config.ui.language {
                        crate::config::UiLanguage::En => format!("Requesting collection of stored data. category={:?}. Review the collection results, including protected data.", args.category),
                        crate::config::UiLanguage::Ja => format!("保存データの回収を要求します。category={:?}。保護されたデータを含む回収結果を確認してください", args.category),
                    },
                });
                return vec![];
            }
            _ => {}
        }
        self.management.mode = if matches!(command, Command::Status(_)) {
            management::ManagementMode::Status
        } else {
            management::ManagementMode::General
        };
        self.management.open_text(ManagementView {
            title: text_width::glyphs::localized!(
                self.config.ui.language,
                "操作 · 受付待ち",
                "操作 | 受付待ち",
                "Operation · Awaiting acceptance",
                "Operation | Awaiting acceptance"
            )
            .into(),
            text: i18n::local!(
                self.config.ui.language,
                "処理しています。Wは明示waitの観測だけを取消します",
                "Processing. W cancels only observation of an explicit wait."
            )
            .into(),
            scroll: 0,
        });
        vec![UiAction::Manage(command)]
    }
    fn management_key(&mut self, key: KeyEvent) -> Vec<UiAction> {
        let page = self
            .management
            .page(popup::viewport(self.viewport), &self.view().status);
        let thread_id = self.view().thread_id.clone();
        match self.management.key(key, page, thread_id) {
            management::Outcome::Actions(actions) => actions,
            management::Outcome::Close => {
                self.invalidate_management();
                vec![]
            }
            management::Outcome::Original(node_id) => {
                let mut detail = details::Details::new(self.view(), false);
                let action = detail.open_source(node_id, &mut self.next_detail_request);
                self.details = Some(detail);
                vec![action]
            }
            management::Outcome::Operations => {
                self.open_operations(None);
                vec![]
            }
            management::Outcome::Confirm {
                command,
                detail,
                attempt,
            } => {
                self.set_confirmation(Confirmation::Index {
                    command: *command,
                    detail,
                    attempt,
                });
                vec![]
            }
        }
    }
    fn refresh_confirmation_paint_id(&mut self) {
        if let Some(confirmation) = &self.confirmation {
            // Hash just the presented body when it changes, never the command or its guards.
            self.confirmation_paint_id = popup::paint_id((
                "confirmation",
                std::mem::discriminant(confirmation),
                confirmation.text(self.config.ui.language),
            ));
        }
    }
    fn set_confirmation(&mut self, confirmation: Confirmation) {
        self.confirmation = Some(confirmation);
        self.refresh_confirmation_paint_id();
        self.confirmation_scroll = 0;
        self.confirmation_cache.clear();
        self.popup_paint = None;
        self.aux_popup_paint.set(None);
    }
    fn confirmation_key(&mut self, key: KeyEvent) -> Vec<UiAction> {
        if matches!(self.confirmation, Some(Confirmation::ThreadDeletion(_))) {
            return self.thread_deletion_key(key);
        }
        let page = self.confirmation.as_ref().map_or(1, |confirmation| {
            let visible = self.confirmation_cache.bounds().visible;
            if visible > 0 {
                visible.saturating_sub(1).max(1)
            } else {
                confirmation.page(popup::viewport(self.viewport), self.config.ui.language)
            }
        });
        if let Some(scroll) = popup::reader_key(key.code, self.confirmation_scroll, page) {
            self.confirmation_scroll = scroll;
        }

        if matches!(
            key.code,
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N')
        ) {
            self.confirmation_scroll = 0;
            self.confirmation_cache.clear();
            self.popup_paint = None;
            self.aux_popup_paint.set(None);
            self.confirmation = None;
            return vec![];
        }
        if !matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y')) {
            return vec![];
        }
        self.confirmation_scroll = 0;
        self.confirmation_cache.clear();
        self.popup_paint = None;
        self.aux_popup_paint.set(None);
        match self.confirmation.take() {
            Some(Confirmation::Watch(target)) => {
                if self.thread_browser.validates_watch_target(&target) {
                    vec![UiAction::WatchAction(target)]
                } else {
                    self.thread_browser.notice(
                        i18n::local!(
                            self.config.ui.language,
                            "対象が変わったため確認を取り消しました。選び直してください",
                            "The target changed, so confirmation was cancelled. Select it again"
                        )
                        .into(),
                    );
                    vec![]
                }
            }
            Some(Confirmation::Index {
                command, attempt, ..
            }) => {
                self.management.reset_preview();
                vec![UiAction::ConfirmedIndex { command, attempt }]
            }
            Some(Confirmation::Operation { command, .. }) => vec![UiAction::Manage(command)],
            Some(Confirmation::ThreadDeletion(_)) => {
                unreachable!("thread deletion owns its confirmation")
            }
            Some(Confirmation::Rewind { args, facts }) => self.execute_rewind(args, facts),
            Some(Confirmation::ForceQuit) => vec![UiAction::ForceQuit],
            None => vec![],
        }
    }
    fn shutdown_key(&mut self, key: KeyEvent) -> Vec<UiAction> {
        if matches!(self.confirmation, Some(Confirmation::ForceQuit)) {
            return self.confirmation_key(key);
        }
        match key.code {
            KeyCode::Char('w') | KeyCode::Char('W') | KeyCode::Enter => {
                vec![UiAction::WaitForShutdown]
            }
            KeyCode::Char('f') | KeyCode::Char('F')
                if self
                    .lifecycle
                    .progress()
                    .is_some_and(|(_, _, available)| *available) =>
            {
                self.set_confirmation(Confirmation::ForceQuit);
                vec![]
            }
            _ => vec![],
        }
    }
    fn draw_help(&mut self, frame: &mut Frame<'_>, area: Rect) {
        let body = popup::panel_recorded(
            frame,
            area,
            self.help_page.title,
            self.help_page.context,
            help::footer(self.config.ui.language),
            &self.aux_popup_paint,
        );

        self.help_scroll = self.help_cache.render_lines(
            &mut self.layout_cache,
            frame,
            body,
            self.help_scroll,
            (self.help_page.paint_id, None),
            || self.help_page.lines(popup::reader_width(body)).into_owned(),
        );
    }
    fn with_native_memory_observation(&mut self, action: UiAction) -> UiAction {
        let mut inner = &action;
        loop {
            match inner {
                UiAction::ManagementIntent { action, .. }
                | UiAction::SubmittedCommand { action, .. } => inner = action,
                UiAction::Command(Command::Status(args))
                | UiAction::Manage(Command::Status(args))
                    if args.memory =>
                {
                    break;
                }
                _ => return action,
            }
        }
        let working = self.retained_working_node_ids();
        let (retained, pinned) = self.body_cache_bytes(&working, |_, _, _| {});
        let (layout_retained, layout_pinned) =
            self.layout_cache.accounting(self.popup_layout_frame);
        UiAction::NativeMemoryObservation {
            action: Box::new(action),
            caches: serde_json::json!({
                "body_bytes": { "retained": retained, "pinned": pinned, "limit": self.config.cache.body_bytes },
                "layout_bytes": { "retained": layout_retained, "pinned": layout_pinned, "limit": self.config.cache.layout_bytes },
            }),
        }
    }
    fn popup_body_bytes(&self) -> usize {
        self.details
            .as_ref()
            .map_or(0, details::Details::reader_body_bytes)
            .saturating_add(self.management.reader_body_bytes())
            .saturating_add(self.help_page.reader_body_bytes())
            .saturating_add(
                self.operations
                    .as_ref()
                    .map_or(0, operations::Operations::reader_body_bytes),
            )
            .saturating_add(
                self.confirmation
                    .as_ref()
                    .map_or(0, Confirmation::reader_body_bytes),
            )
    }
    fn view_is_evictable(&self, key: &str, view: &ThreadView) -> bool {
        key != self.active
            && !view
                .clipboard_pins
                .iter()
                .any(|(draft, pin)| draft == &view.draft.draft_id && pin.strong_count() != 0)
            && view.selecting_agents.is_none()
            && !view.pending.values().any(|pending| {
                matches!(
                    pending.status,
                    ReceiptStatus::Accepting | ReceiptStatus::Unknown
                )
            })
            && if view.thread_id.is_none() {
                view.draft.text.is_empty()
                    && view.draft.attachments.is_empty()
                    && view.draft.edit.is_none()
                    && view.pending.is_empty()
            } else {
                self.autosave.reconstructible(key, view)
            }
    }
    // Keep observation and eviction on the same accounting and eligibility rules.
    fn body_cache_bytes(
        &self,
        working: &[String],
        mut candidate: impl FnMut(Option<Instant>, &str, usize),
    ) -> (usize, usize) {
        let (browser_bytes, browser_pinned) = self.thread_browser.cached_scope_bytes();
        let active_retained = retained_body_bytes(self.view(), working);
        let mut retained =
            active_retained.saturating_add(browser_bytes.saturating_sub(browser_pinned));
        let mut pinned = browser_pinned.saturating_add(self.popup_body_bytes());
        for (key, view) in &self.views {
            let weight = view
                .retained_view_bytes()
                .saturating_add(key.capacity())
                .saturating_add(self.autosave.cache_bytes(key));
            if key == &self.active {
                pinned = pinned.saturating_add(weight.saturating_sub(active_retained));
            } else if self.view_is_evictable(key, view) {
                retained = retained.saturating_add(weight);
                candidate(view.cache_touch, key, weight);
            } else {
                pinned = pinned.saturating_add(weight);
            }
        }
        (retained, pinned)
    }
    fn trim_layouts(&mut self, frame_start: Instant) {
        self.popup_layout_frame = Some(frame_start);
        let budget = self.config.cache.layout_bytes as usize;
        while self.layout_cache.bytes > budget && self.layout_cache.evict_oldest(frame_start) {}
    }
    fn draw_overlays(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
    ) -> Vec<crate::terminal_links::LinkRegion> {
        let mut link_regions = Vec::new();
        if self.help_visible && !self.help_above_popups {
            self.draw_help(frame, area);
        }
        let status = self
            .views
            .get(&self.active)
            .map_or("", |view| view.status.as_str());
        self.management.draw(
            frame,
            area,
            status,
            self.config.ui.language,
            &mut self.layout_cache,
        );
        if let Some(details) = &self.details {
            link_regions = details.draw(
                frame,
                area,
                &self.views[&self.active],
                self.config.ui.language,
                &mut self.layout_cache,
            );
        }
        if let Some(operations) = &self.operations {
            operations.draw(frame, area, &mut self.layout_cache);
            link_regions.clear();
        }
        if let Some(models) = &mut self.models {
            models.draw(frame, area);
            link_regions.clear();
        }
        if let Some(branches) = &self.branches {
            branches.draw(frame, area);
            link_regions.clear();
        }
        if self.help_visible && self.help_above_popups {
            self.draw_help(frame, area);
            link_regions.clear();
        }
        if self.is_quitting() {
            let language = self.config.ui.language;
            let text = if let Some((elapsed, detail, force)) = self.lifecycle.progress() {
                overlay::shutdown_progress(language, *elapsed, detail, *force)
            } else {
                overlay::shutdown_starting(language).into()
            };
            let footer = text_width::glyphs::decorate(overlay::shutdown_footer(language));
            let body = popup::compact_recorded(
                frame,
                area,
                overlay::shutdown_title(language),
                overlay::shutdown_context(language),
                &footer,
                12,
                &self.aux_popup_paint,
            );
            let lines = text
                .lines()
                .map(|line| Line::from(line.to_owned()))
                .collect::<Vec<_>>();
            popup::reader(frame, body, &lines, 0);
        }
        if let Some(confirmation) = &self.confirmation {
            let language = self.config.ui.language;
            let area = confirmation.sized_area(area, language);
            let context = confirmation.context(language);
            let footer = confirmation.footer(language);
            let title = confirmation.title(language);
            let width = popup::reader_width(popup::body_area(area, &context, &footer, None)).max(1);

            let source = self.confirmation_paint_id;
            let thread = match confirmation {
                Confirmation::Watch(target) => Some(target.thread_id.as_str()),
                Confirmation::ThreadDeletion(dialog) => Some(dialog.thread_id()),
                Confirmation::Rewind { args, .. } => args.thread_id.as_deref(),
                _ => None,
            };
            let overhead = 5 + footer.lines().count().clamp(1, 2);
            self.confirmation_scroll = self.confirmation_cache.render(
                &mut self.layout_cache,
                frame,
                width,
                self.confirmation_scroll,
                (source, thread),
                || popup::prepared_owned(confirmation.lines(language)),
                |frame, rows| {
                    let height = rows.saturating_add(overhead).clamp(8, u16::MAX as usize) as u16;
                    popup::compact_recorded(
                        frame,
                        area,
                        &title,
                        &context,
                        &footer,
                        height,
                        &self.aux_popup_paint,
                    )
                },
            );
        }
        if matches!(
            self.top_overlay(),
            Some(
                overlay::Overlay::Shutdown
                    | overlay::Overlay::Confirmation
                    | overlay::Overlay::Selection
            )
        ) {
            link_regions.clear();
        }
        link_regions
    }
    fn command_error(&mut self, message: &str) -> Vec<UiAction> {
        self.command_rejected = true;
        self.show_command_error(message);
        vec![]
    }
    fn show_command_error(&mut self, message: &str) {
        self.active_view_mut().status = format!(
            "{}: {message}",
            i18n::local!(self.config.ui.language, "コマンドエラー", "Command error")
        );
        self.active_view_mut()
            .promote_status_notice(history_interaction::NoticeKind::Failure);
    }
    fn open_descendant_watch(&mut self) -> Vec<UiAction> {
        let Some(root) = self.view().thread_id.clone() else {
            return self.command_error(i18n::local!(
                self.config.ui.language,
                "子孫の監視には保存済みの会話を選んでください",
                "Select a saved conversation to watch descendants"
            ));
        };
        vec![
            self.thread_browser
                .open_watch(String::new(), Some(root), None),
        ]
    }
    fn thread_key(&mut self, key: KeyEvent) -> Vec<UiAction> {
        let outcome = self.thread_browser.key(key);
        self.trim_bodies();
        match outcome {
            threads::ThreadOutcome::WatchAction(target) => {
                if target.kind == watch::WatchActionKind::Output {
                    vec![UiAction::WatchAction(target)]
                } else {
                    self.set_confirmation(Confirmation::Watch(target));
                    vec![]
                }
            }
            threads::ThreadOutcome::Delete(thread) => self.begin_thread_deletion(thread),
            threads::ThreadOutcome::Archive(thread_id, archive) => {
                vec![UiAction::ArchiveThreads { thread_id, archive }]
            }
            threads::ThreadOutcome::None => vec![],
            threads::ThreadOutcome::Load(action) => vec![*action],
            threads::ThreadOutcome::Open(thread) => self.select_thread(thread),
            threads::ThreadOutcome::Info(body) => self.show_help(help::Page::info(
                i18n::local!(self.config.ui.language, "会話の情報", "Conversation info"),
                i18n::local!(
                    self.config.ui.language,
                    "会話一覧で選んだ対象",
                    "Selected from the conversation list"
                ),
                body,
            )),
        }
    }
    /// Publish derived frame geometry without changing the durable source anchor.
    fn project_viewport(&mut self, layout: &HistoryLayout, width: u16, height: u16) -> usize {
        self.active_view_mut()
            .project_viewport(layout, width, height)
    }
    fn scroll(&mut self, amount: isize) -> Vec<UiAction> {
        let budget = usize::try_from(self.config.cache.layout_bytes).unwrap_or(usize::MAX);
        self.views
            .get_mut(&self.active)
            .expect("active view exists")
            .scroll(amount, &self.active, &mut self.layout_cache, budget)
    }
    fn remember_painted_bodies(&mut self, visible: &BTreeSet<usize>) {
        let view = self.view();
        let ids = visible
            .iter()
            .take(128)
            .filter_map(|index| view.nodes().get(*index).map(|node| node.node_id.clone()))
            .collect();
        self.painted_body_nodes = Some((self.active.clone(), view.generation, ids));
    }
    fn retained_working_node_ids(&mut self) -> Vec<String> {
        if self
            .painted_body_nodes
            .as_ref()
            .is_some_and(|(active, generation, _)| {
                active != &self.active || *generation != self.view().generation
            })
        {
            self.painted_body_nodes = None;
        }
        let mut working = working_node_ids(self.view());
        if let Some((_, _, painted)) = &self.painted_body_nodes {
            working.extend(
                painted
                    .iter()
                    .filter(|id| self.view().nodes().iter().any(|node| &node.node_id == *id))
                    .cloned(),
            );
        }
        // settle_other_streams leaves one current unsaved source. It cannot
        // be hydrated from history by its attempt ID until a commit exists.
        working.extend(self.view().current_uncommitted_preview());
        working.sort();
        working.dedup();
        working
    }
    fn trim_bodies(&mut self) {
        #[cfg(test)]
        {
            self.retention_passes += 1;
        }
        let limit = usize::try_from(self.config.cache.body_bytes).unwrap_or(usize::MAX);
        let mut inactive = Vec::new();
        self.views
            .values_mut()
            .for_each(ThreadView::retain_source_ids);
        let working = self.retained_working_node_ids();
        let (mut retained, pinned) = self.body_cache_bytes(&working, |touch, key, weight| {
            inactive.push((touch, key.to_owned(), weight));
        });
        // Pinned data consumes body-budget space but never enters the LRU.
        let budget = limit.saturating_sub(pinned);
        if retained <= budget {
            return;
        }
        inactive.sort_unstable();
        let mut evicted = BTreeSet::new();
        let mut inactive = inactive.into_iter().peekable();
        while retained > budget {
            let oldest_scope = self.thread_browser.oldest_scope();
            if oldest_scope.is_some()
                && inactive
                    .peek()
                    .is_none_or(|(touch, _, _)| oldest_scope < *touch)
            {
                let bytes = self
                    .thread_browser
                    .evict_oldest_scope()
                    .expect("oldest browser scope");
                retained = retained.saturating_sub(bytes);
            } else if let Some((_, key, weight)) = inactive.next() {
                self.views.remove(&key);
                evicted.insert(key);
                retained = retained.saturating_sub(weight);
            } else {
                break;
            }
        }
        self.autosave.forget_views(&evicted);
        let mut evicted_bodies = 0;
        let view = self.active_view_mut();
        if retained > budget {
            let protected = view
                .nodes()
                .iter()
                .filter(|node| working.contains(&node.node_id))
                .flat_map(|node| {
                    node.presentation
                        .blocks
                        .iter()
                        .enumerate()
                        .filter_map(move |(i, block)| {
                            block
                                .tool
                                .as_ref()
                                .map(|tool| ItemKey::tool(tool, &node.node_id, i))
                        })
                })
                .chain(view.items.focus.iter().cloned())
                .collect::<Vec<_>>();
            retained = retained.saturating_sub(view.items.evict_previews_except(&protected));
            retained = retained.saturating_sub(view.compact_node_slots());
        }
        if retained > budget {
            let before = view.nodes().len();
            retained = retained.saturating_sub(view.discard_committed_previews_except(&working));
            evicted_bodies += before.saturating_sub(view.nodes().len()) as u64;
        }
        let protected = viewport_node_index(view);
        let mut candidates = (0..view.nodes().len())
            .filter(|index| !working.contains(&view.nodes()[*index].node_id))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|index| (std::cmp::Reverse(index.abs_diff(protected)), *index));
        for index in candidates {
            if retained <= budget {
                break;
            }
            let freed = view.evict_node_body(index);
            evicted_bodies += u64::from(freed > 0);
            retained = retained.saturating_sub(freed);
        }
        view.trim_page_edges(&working, &mut retained, budget);
        if evicted_bodies > 0 {
            let view = self.view();
            self.trace_history(crate::diagnostics::UiHistoryTrace {
                reason: crate::diagnostics::UiHistoryReason::BodyEviction,
                generation: view.generation,
                view_revision: view.navigation.view_revision,
                read_revision: view.delivery_read_revision,
                after_nodes: view.nodes().len() as u64,
                evicted_bodies,
                follow_before: view.navigation.follow(),
                follow_after: view.navigation.follow(),
                ..Default::default()
            });
        }
    }
}
fn merge_navigation_window(view: &mut ThreadView, incoming: &mut Vec<UiNode>, first: &mut u64) {
    view.merge_navigation_window(incoming, first);
}
fn viewport_node_index(view: &ThreadView) -> usize {
    view.viewport_node_index()
}
fn projection_node_index(view: &ThreadView) -> usize {
    view.projection_node_index()
}
fn working_node_ids(view: &ThreadView) -> Vec<String> {
    view.working_node_ids()
}
fn expanded_id_bytes(id: &String) -> usize {
    std::mem::size_of::<String>() + id.capacity() + 48
}
fn retained_body_bytes(view: &ThreadView, working: &[String]) -> usize {
    view.retained_body_bytes(working)
}
fn valid_draft(draft: &DraftSnapshot) -> bool {
    draft.cursor <= draft.text.len()
        && draft.text.is_char_boundary(draft.cursor)
        && crate::draft::decode(&draft.text, draft.attachments.clone()).is_ok()
        && draft.folds.iter().all(|f| {
            f.start <= f.end
                && f.end <= draft.text.len()
                && draft.text.is_char_boundary(f.start)
                && draft.text.is_char_boundary(f.end)
        })
}
fn receipt_label(status: &ReceiptStatus) -> &'static str {
    match status {
        ReceiptStatus::Accepting => "受付処理中",
        ReceiptStatus::Unknown => "送信結果不明",
        ReceiptStatus::Accepted => "受付済み",
        ReceiptStatus::Preparing => "受付済み／準備中",
        ReceiptStatus::Held => "保留",
        ReceiptStatus::Failed => "失敗",
        ReceiptStatus::Cancelled => "取消済み",
        ReceiptStatus::Applied => "会話へ反映済み",
        ReceiptStatus::Completed => "完了",
    }
}
fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value)
}
pub fn key_matches(binding: &str, key: KeyEvent) -> bool {
    let mut parts: Vec<_> = binding.split('+').collect();
    let name = parts.pop().unwrap_or("");
    let mut modifiers = KeyModifiers::NONE;
    for part in parts {
        modifiers |= match part.to_ascii_lowercase().as_str() {
            "ctrl" => KeyModifiers::CONTROL,
            "alt" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return false,
        };
    }
    let code = match name.to_ascii_lowercase().as_str() {
        "enter" => KeyCode::Enter,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "esc" | "escape" => KeyCode::Esc,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "space" => KeyCode::Char(' '),
        _ => {
            if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse().ok()) {
                KeyCode::F(number)
            } else if name.chars().count() == 1 {
                KeyCode::Char(name.chars().next().unwrap().to_ascii_lowercase())
            } else {
                return false;
            }
        }
    };
    let actual = if let KeyCode::Char(ch) = key.code {
        KeyCode::Char(ch.to_ascii_lowercase())
    } else {
        key.code
    };
    actual == code && key.modifiers == modifiers
}

/// Display representation and byte cursor; folded text remains intact in DraftSnapshot.
pub fn draft_display(draft: &DraftSnapshot) -> (String, usize) {
    input::draft_display(draft)
}
pub fn cursor_position(text: &str, byte_cursor: usize, width: u16) -> (u16, u16) {
    input::cursor_position(text, byte_cursor, width)
}
/// Render a cached source window without changing canonical text or offsets.
fn rendered_node_text(
    node: &UiNode,
    expanded: bool,
    start: usize,
    limit: usize,
    language: crate::config::UiLanguage,
) -> String {
    if node.presentation.body_evicted || (node.text.is_empty() && node.total_chars > 0) {
        return match language {
            crate::config::UiLanguage::Ja => text_width::glyphs::select(
                "[本文未キャッシュ · スクロールで原文を再取得]",
                "[本文未キャッシュ | スクロールで原文を再取得]",
            )
            .into(),
            crate::config::UiLanguage::En => {
                "[Body not cached; scroll to reload the original]".into()
            }
        };
    }
    let start = start.max(node.base_char_offset);
    let mut range = 0;
    while range < node.reasoning_ranges.len() && node.reasoning_ranges[range].1 <= start {
        range += 1;
    }
    let mut hidden_until = 0;
    let mut out = String::new();
    let mut displayed = 0;
    for (index, ch) in node
        .text
        .chars()
        .enumerate()
        .skip(start - node.base_char_offset)
    {
        if displayed >= limit {
            break;
        }
        let global = node.base_char_offset + index;
        if global < hidden_until {
            continue;
        }
        while range < node.reasoning_ranges.len() && node.reasoning_ranges[range].1 <= global {
            range += 1;
        }
        if !expanded
            && let Some(&(begin, end)) = node.reasoning_ranges.get(range)
            && begin <= global
            && global < end
        {
            let label = match language {
                crate::config::UiLanguage::Ja => text_width::glyphs::formatted!(
                    "[推論 {}文字 · 折りたたみ /reasoning]\n",
                    "[推論 {}文字 | 折りたたみ /reasoning]\n",
                    end.saturating_sub(begin)
                ),
                crate::config::UiLanguage::En => crate::ui::text_width::glyphs::formatted!(
                    "[Reasoning · {} chars · collapsed /reasoning]\n",
                    "[Reasoning | {} chars | collapsed /reasoning]\n",
                    end.saturating_sub(begin)
                ),
            };
            out.push_str(&label);
            displayed += label.chars().count();
            hidden_until = end;
        } else {
            out.push(ch);
            displayed += 1;
        }
    }
    out
}
fn draw_recovery(
    frame: &mut Frame<'_>,
    area: Rect,
    snapshot: &activity::ActivitySnapshot,
    language: crate::config::UiLanguage,
) {
    if snapshot.recovery.is_none() {
        return;
    }
    if area.height == 0 {
        return;
    }
    let lines = presentation::recovery_lines(
        snapshot,
        language,
        area.width.saturating_sub(1),
        area.height,
    );
    frame.render_widget(
        Paragraph::new(lines)
            .style(Style::default().fg(theme::WARNING))
            .block(
                Block::default()
                    .borders(Borders::LEFT)
                    .border_set(text_width::glyphs::border(popup::ASCII_BORDER)),
            ),
        area,
    );
}

fn draw_header(frame: &mut Frame<'_>, area: Rect, state: &UiState) {
    frame.render_widget(Clear, area);
    frame.buffer_mut().set_style(area, state.palette.header());
    let content = theme::header_content(area);
    frame.render_widget(
        Paragraph::new(chrome::header_line(
            state.view(),
            content.width,
            state.selection_mode,
            state.palette,
            state.selection_frozen_at.as_deref(),
        )),
        content,
    );
    // Header markers may reset their own background; the surface owns its full extent.
    frame.buffer_mut().set_style(
        area,
        Style::default().bg(state
            .palette
            .header()
            .bg
            .unwrap_or(ratatui::style::Color::Reset)),
    );
}
fn draw_conversation(
    frame: &mut Frame<'_>,
    area: Rect,
    history: &HistoryLayout,
    scroll: usize,
    view: &ThreadView,
    spinner: Option<&'static str>,
) {
    let content = theme::conversation_content(area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(ratatui::style::Color::Reset));
    let start = scroll.min(history.styled.len());
    let end = history
        .styled
        .len()
        .min(scroll.saturating_add(content.height as usize));
    let mut visible = presentation::borrowed(&history.styled[start..end]);
    presentation::paint_live_times(
        &mut visible,
        &history.styled[start..end],
        &history.sources[start..end],
        view,
        content.width,
        Instant::now(),
    );
    if let Some(spinner) = spinner
        && let Some(target) = motion::select(view)
    {
        motion::paint_spinner(
            &mut visible,
            &history.sources[start..end],
            view,
            &target,
            spinner,
        );
    }
    frame.render_widget(Paragraph::new(visible).wrap(Wrap { trim: false }), content);
    paint_conversation_edges(
        frame,
        content,
        &history.styled[start..end],
        &history.sources[start..end],
        view,
    );
}
fn paint_conversation_edges(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: &[Line<'static>],
    sources: &[presentation::RowSource],
    view: &ThreadView,
) {
    for (row, (line, source)) in lines
        .iter()
        .zip(sources)
        .enumerate()
        .take(usize::from(area.height))
    {
        let y = area.y + row as u16;
        let user = view.nodes().get(source.node).filter(|node| {
            node.role == "user"
                && source.item.as_ref().is_some_and(
                    |item| matches!(&item.key, ItemKey::Node(id) if id == &node.node_id),
                )
        });
        if let Some(node) = user {
            let mut style = view.palette.user_band(node.presentation.input_source);
            style.fg = None;
            frame
                .buffer_mut()
                .set_style(Rect::new(area.x, y, area.width, 1), style);
        } else {
            // Preserve real code/inline backgrounds, clearing only stale edge color.
            for x in area.width.saturating_sub(2)..area.width {
                let mut column = 0;
                let mut bg = line.style.bg.unwrap_or(ratatui::style::Color::Reset);
                for span in &line.spans {
                    let end = column + span.width();
                    if usize::from(x) < end {
                        bg = span
                            .style
                            .bg
                            .or(line.style.bg)
                            .unwrap_or(ratatui::style::Color::Reset);
                        break;
                    }
                    column = end;
                }
                frame.buffer_mut()[(area.x + x, y)].set_bg(bg);
            }
        }
    }
}
fn draw_input(
    frame: &mut Frame<'_>,
    input_area: Rect,
    state: &UiState,
    input: &input::Display,
    metrics: &input::Metrics,
) -> (u16, u16) {
    let input_width = input_area.width.saturating_sub(2).max(1);
    let input_body_height = input_area.height.saturating_sub(2);
    let (x, y) = metrics.cursor;
    let input_scroll = y.saturating_sub(usize::from(input_body_height.saturating_sub(1)));
    frame.render_widget(
        Paragraph::new(input::visible(
            input,
            input_width,
            input_scroll,
            input_body_height,
        ))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_set(text_width::glyphs::border(popup::ASCII_BORDER))
                .border_style(Style::default().fg(state.palette.muted())),
        ),
        input_area,
    );
    (
        input_area.x + 1 + x.min(usize::from(input_width - 1)) as u16,
        input_area.y
            + 1
            + y.saturating_sub(input_scroll)
                .min(usize::from(input_body_height.saturating_sub(1))) as u16,
    )
}
fn draw_status(frame: &mut Frame<'_>, area: Rect, state: &UiState) {
    let view = state.view();
    let phase = view.footer_phase();
    let mut spans =
        if view.thread_id.is_some() && view.activity.snapshot.is_none() && view.sending().is_none()
        {
            vec![Span::styled(
                match state.config.ui.language {
                    crate::config::UiLanguage::Ja => "状態を確認中",
                    crate::config::UiLanguage::En => "Observing state",
                },
                Style::default().fg(state.palette.muted()),
            )]
        } else {
            state.animation.spans_localized(
                phase,
                Style::default().fg(state.palette.muted()),
                Instant::now(),
                state.config.ui.language,
            )
        };
    let recovery = view
        .activity
        .snapshot
        .as_ref()
        .and_then(|s| s.recovery.as_ref())
        .filter(|r| !r.resolved)
        .map(|r| {
            (
                if r.usage_limit.is_some() {
                    activity::FooterText::RecoveryActions.localized(state.config.ui.language)
                } else {
                    r.message.as_str()
                },
                true,
            )
        });
    let notice = state
        .input_notice
        .map(|text| (text, true))
        .or_else(|| {
            view.operation_notice.as_ref().map(|n| {
                (
                    n.text.as_str(),
                    n.kind == history_interaction::NoticeKind::Failure,
                )
            })
        })
        .or(recovery);
    if let Some(label) = view
        .thread_id
        .as_deref()
        .and_then(|root| state.descendants.label_in(root, state.config.ui.language))
    {
        spans.push(Span::raw(format!(
            "{}{label}",
            text_width::glyphs::separator()
        )));
    }
    let hints = state
        .key_hints
        .text(state.hint_context(), area.width, &state.config);
    let context = state.live_context_bar();
    let lines = chrome::footer_lines(
        view,
        area.width,
        &hints,
        state.palette,
        spans,
        notice,
        context,
    );
    frame.render_widget(Paragraph::new(lines), area);
}

fn visible_render_nodes(
    layout: &HistoryLayout,
    row: usize,
    height: u16,
    nodes: usize,
) -> BTreeSet<usize> {
    layout
        .sources
        .iter()
        .skip(row)
        .take(usize::from(height))
        .flat_map(|source| source.node..source.covered_end.min(nodes))
        .collect()
}

pub fn draw(frame: &mut Frame<'_>, state: &mut UiState) {
    let layout_frame = Instant::now();
    state.refresh_connection_defaults();
    let area = frame.area();
    state.popup_paint = None;
    state.aux_popup_paint.set(None);
    state.viewport = area;
    if area.width < 8 || area.height < 5 {
        frame.render_widget(
            Paragraph::new(text_width::glyphs::select(
                "Shellboy · enlarge terminal",
                "Shellboy | enlarge terminal",
            )),
            area,
        );
        state.visible_links.clear();
        state.dirty = false;
        return;
    }
    let input = input::display(&state.view().draft, state.config.ui.language);
    let input_width = area.width.saturating_sub(2).max(1);
    let input_metrics = input::measure(&input.text, input.cursor, input_width);
    let mut input_height = input_metrics
        .rows
        .saturating_add(2)
        .min(usize::from((area.height / 4).clamp(3, 8)))
        .min(usize::from(area.height.saturating_sub(4))) as u16;
    if state.view().composer.reply.is_some() {
        input_height = input_height
            .saturating_add(1)
            .min(area.height.saturating_sub(4));
    }
    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(input_height),
            Constraint::Length(popup::STATUS_ROWS),
        ])
        .split(area);
    let recovery_height = if state
        .view()
        .activity
        .snapshot
        .as_ref()
        .is_some_and(|snapshot| snapshot.recovery.is_some())
    {
        6.min(layout[1].height.saturating_sub(3))
    } else {
        0
    };
    let remaining = layout[1].height.saturating_sub(recovery_height);
    let human_height = awaiting_human::height(
        remaining,
        state.awaiting_human_collapsed,
        state.config.ui.awaiting_human_rows,
        state.view().pending_messages.awaiting_replies.len(),
    );
    let held_height = held_input::height(
        state.view(),
        remaining.saturating_sub(human_height),
        state.held_input_collapsed,
        state.config.ui.held_input_rows,
    );
    {
        let (collapsed, rows) = (state.live_work_collapsed, state.config.ui.live_work_rows);
        state.live_work_mut().configure(collapsed, rows);
    }
    let live_height = state.view().live_work.height(
        layout[1]
            .height
            .saturating_sub(recovery_height)
            .saturating_sub(held_height)
            .saturating_sub(human_height),
    );
    let body_area = Rect {
        height: layout[1]
            .height
            .saturating_sub(recovery_height)
            .saturating_sub(held_height)
            .saturating_sub(human_height)
            .saturating_sub(live_height),
        ..layout[1]
    };
    let held_area = Rect::new(
        layout[1].x,
        body_area.bottom() + recovery_height + live_height,
        layout[1].width,
        held_height,
    );
    let live_area = Rect::new(
        layout[1].x,
        body_area.bottom() + recovery_height,
        layout[1].width,
        live_height,
    );
    let human_area = Rect::new(
        layout[1].x,
        held_area.bottom(),
        layout[1].width,
        human_height,
    );
    state.live_work_mut().set_area(live_area);
    let (human_fold, human_cap) = (
        state.awaiting_human_collapsed,
        state.config.ui.awaiting_human_rows,
    );
    awaiting_human::configure(state.active_view_mut(), human_fold, human_cap, human_area);
    let (fold, cap) = (state.held_input_collapsed, state.config.ui.held_input_rows);
    held_input::configure(state.active_view_mut(), fold, cap, held_area);
    let recovery_area = Rect {
        y: body_area.bottom(),
        height: recovery_height,
        ..layout[1]
    };
    let render_preflight = RenderPreflight::new(state.view());
    let history = state.history_layout(
        body_area.width.saturating_sub(2),
        body_area.height.saturating_sub(2),
    );
    let scroll = state.project_viewport(
        &history,
        body_area.width.saturating_sub(2),
        body_area.height.saturating_sub(2),
    );
    let visible = visible_render_nodes(
        &history,
        scroll,
        body_area.height.saturating_sub(2),
        state.view().nodes().len(),
    );
    state.remember_painted_bodies(&visible);
    state.prepare_visible_tool_previews(&history, scroll, body_area.height.saturating_sub(2));
    state.prepare_visible_render_width(
        body_area.width.saturating_sub(4).max(1),
        &visible,
        render_preflight,
    );
    state.active_view_mut().navigation.scroll.area = Some(body_area);
    let view = state.view();
    if !state.selection_mode {
        draw_header(frame, layout[0], state);
    }
    if view.thread_id.is_none()
        && view.nodes().is_empty()
        && view.provisional_nodes.is_empty()
        && (view.pending.is_empty()
            || (view.pending.values().all(|pending| {
                matches!(
                    pending.status,
                    ReceiptStatus::Failed | ReceiptStatus::Cancelled
                )
            }) && !crate::config_setup::report(
                &state.config,
                view.connection.as_deref(),
                view.model.as_deref(),
                crate::config_setup::credential_set,
            )
            .missing
            .is_empty()))
    {
        // Keep setup facts visible after a rejected first send; no saved history is hidden.
        frame.render_widget(
            Paragraph::new(chrome::welcome(
                view,
                &state.config,
                state.palette,
                body_area.width.saturating_sub(2),
                body_area.height.saturating_sub(2),
            ))
            .wrap(Wrap { trim: false })
            .block(Block::default().padding(ratatui::widgets::Padding::uniform(1))),
            body_area,
        );
    } else {
        draw_conversation(
            frame,
            body_area,
            &history,
            scroll,
            view,
            state.animation.spinner(Instant::now()),
        );
        history_interaction::highlight(
            frame,
            body_area,
            &history,
            scroll,
            state.view(),
            state.palette,
        );
    }
    if let Some(snapshot) = &view.activity.snapshot {
        draw_recovery(frame, recovery_area, snapshot, state.config.ui.language);
    }
    held_input::draw(frame, held_area, view, state.config.ui.language);
    awaiting_human::draw(frame, human_area, view, state.config.ui.language);
    live_work::draw(
        frame,
        live_area,
        &view.live_work,
        state.palette,
        view.describe_calls,
        state.animation.blink_dim(Instant::now()),
    );
    let mut input_area = layout[2];
    if let Some(target) = &state.view().composer.reply {
        frame.render_widget(
            Paragraph::new(target.caption(state.config.ui.language)),
            Rect {
                height: 1,
                ..input_area
            },
        );
        input_area.y = input_area.y.saturating_add(1);
        input_area.height = input_area.height.saturating_sub(1);
    }

    let input_body_height = input_area.height.saturating_sub(2);
    let cursor = draw_input(frame, input_area, state, &input, &input_metrics);
    draw_status(frame, layout[3], state);
    state.draw_completions(frame, input_area);
    if input_body_height > 0
        && state.composer_active()
        && !state.view().live_work.region.active
        && !state.view().held_input.active
        && !state.view().awaiting_human.active
    {
        frame.set_cursor_position(cursor);
    }
    let popup_area = popup::viewport(area);
    state.queue_popup.draw(
        frame,
        popup_area,
        &state.view().pending_messages,
        state.config.ui.language,
    );
    if state.thread_browser.visible() {
        let active = state.view().thread_id.as_deref();
        let notice_visible = state.top_overlay() == Some(overlay::Overlay::Threads);
        state
            .thread_browser
            .draw(frame, popup_area, active, notice_visible);
    }
    state.layout_cache.budget = state.config.cache.layout_bytes as usize;
    let overlay_links = state.draw_overlays(frame, popup_area);
    state.trim_layouts(layout_frame);
    state.visible_links = overlay_links;
    if state.history_links_active() {
        state.visible_links.extend(
            presentation::link_regions(
                &history.styled[scroll.min(history.styled.len())
                    ..history
                        .styled
                        .len()
                        .min(scroll.saturating_add(body_area.height.saturating_sub(2) as usize))],
                &history.targets,
                body_area.width.saturating_sub(2),
                body_area.height.saturating_sub(2),
                0,
            )
            .into_iter()
            .map(|mut region| {
                region.x += body_area.x + 1;
                region.y += body_area.y + 1;
                region
            }),
        );
    }
    if state.selection_mode {
        // The selection owner remains visible even when a minimum-size popup
        // occupies row zero. Its input/footer state is otherwise unchanged.
        draw_header(frame, layout[0], state);
    }
    if state.palette.plain() {
        for cell in &mut frame.buffer_mut().content {
            cell.set_fg(ratatui::style::Color::Reset)
                .set_bg(ratatui::style::Color::Reset);
            cell.underline_color = ratatui::style::Color::Reset;
        }
    }
    state.capture_popup_paint();
    state.dirty = false;
}
pub const HELP: &str = "操作するときはEscで会話へ戻る | / でコマンド候補を表示";
pub const HELP_EN: &str = "Press Esc to return to the conversation | / lists commands";

pub fn help_for(language: crate::config::UiLanguage) -> &'static str {
    match language {
        crate::config::UiLanguage::Ja => HELP,
        crate::config::UiLanguage::En => HELP_EN,
    }
}
#[cfg(test)]
mod help_copy_tests {
    #[test]
    fn global_help_copy_follows_language() {
        assert!(super::help_for(crate::config::UiLanguage::Ja).contains("会話へ戻る"));
        let english = super::help_for(crate::config::UiLanguage::En);
        assert!(english.contains("conversation") && english.is_ascii());
    }
}

/// Must run on the main OS thread. Updates should be sent through a bounded
/// std::sync::mpsc::sync_channel; the UI only calls try_recv and try_send.
pub fn run(
    config: &Config,
    actions: impl Into<actions::ActionSender>,
    updates: Receiver<UiUpdate>,
) -> io::Result<UiExitReason> {
    let mut session = TerminalSession::enter()?;
    run_in_session(&mut session, config, actions, updates)
}

/// Reuse one terminal session across initialization and the normal UI.
pub struct TerminalSession {
    terminal: Terminal<crate::terminal_links::HyperlinkBackend<io::Stdout>>,
    link_snapshot: std::rc::Rc<std::cell::RefCell<crate::terminal_links::LinkSnapshot>>,
    _guard: TerminalGuard,
    capabilities: terminal_input::SessionInput,
    diagnostics: Option<crate::diagnostics::Diagnostics>,
}
impl TerminalSession {
    pub fn set_diagnostics(&mut self, diagnostics: crate::diagnostics::Diagnostics) {
        record_terminal_width(&diagnostics, self.width_observation());
        self.diagnostics = Some(diagnostics);
    }

    pub fn enter() -> io::Result<Self> {
        Self::enter_with_width(None)
    }

    pub fn enter_with_width(width: Option<u8>) -> io::Result<Self> {
        Self::enter_inner(None, width)
    }

    pub fn width_observation(&self) -> Option<u8> {
        self.capabilities.width_observation
    }

    /// Called only for a successful new measurement, never for the cache baseline.
    pub fn on_width_observation(&mut self, observer: impl FnMut(u8) + 'static) {
        self.capabilities.set_observer(Box::new(observer));
    }

    #[cfg(all(test, unix))]
    pub(crate) fn enter_with_keyboard_enhancement(
        support_override: Option<bool>,
    ) -> io::Result<Self> {
        Self::enter_inner(support_override, None)
    }

    fn enter_inner(support_override: Option<bool>, width: Option<u8>) -> io::Result<Self> {
        let guard = TerminalGuard::new();
        terminal::enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;
        let supported = support_override.unwrap_or(false);
        let keyboard_enhancement_enabled = if supported {
            match guard.push_keyboard_enhancement() {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::Unsupported => false,
                Err(error) => return Err(error),
            }
        } else {
            false
        };
        let link_snapshot = std::rc::Rc::new(std::cell::RefCell::new(
            crate::terminal_links::LinkSnapshot::default(),
        ));
        let terminal = Terminal::new(crate::terminal_links::HyperlinkBackend::new(
            io::stdout(),
            std::rc::Rc::clone(&link_snapshot),
        ))?;
        let capabilities = terminal_input::SessionInput::new(width, keyboard_enhancement_enabled)?;
        text_width::set_process_terminal_width(width);
        Ok(Self {
            terminal,
            link_snapshot,
            _guard: guard,
            capabilities,
            diagnostics: None,
        })
    }
}

fn record_terminal_width(diagnostics: &crate::diagnostics::Diagnostics, width: Option<u8>) {
    use crate::diagnostics::{DiagnosticEvent, DiagnosticIds};
    let event = match width {
        Some(1) => DiagnosticEvent::UiTerminalWidthOne,
        Some(2) => DiagnosticEvent::UiTerminalWidthTwo,
        _ => DiagnosticEvent::UiTerminalWidthUnknown,
    };
    diagnostics.record(event, DiagnosticIds::default());
    if width == Some(2) {
        diagnostics.record(
            DiagnosticEvent::UiTerminalWidthMismatch,
            DiagnosticIds::default(),
        );
    }
}

pub fn run_in_session(
    session: &mut TerminalSession,
    config: &Config,
    actions: impl Into<actions::ActionSender>,
    updates: Receiver<UiUpdate>,
) -> io::Result<UiExitReason> {
    run_session(session, config, actions.into(), updates, None)
}
pub fn run_in_session_with_termination(
    session: &mut TerminalSession,
    config: &Config,
    actions: impl Into<actions::ActionSender>,
    updates: Receiver<UiUpdate>,
    termination: &termination::Termination,
) -> io::Result<UiExitReason> {
    run_session(session, config, actions.into(), updates, Some(termination))
}
fn run_session(
    session: &mut TerminalSession,
    config: &Config,
    actions: actions::ActionSender,
    updates: Receiver<UiUpdate>,
    termination: Option<&termination::Termination>,
) -> io::Result<UiExitReason> {
    let requested_newline_keys = config.ui.newline_keys.clone();
    let mut runtime_config = config.clone();
    runtime_config.ui.newline_keys = input::available_newline_keys(
        &requested_newline_keys,
        session.capabilities.keyboard_enabled,
    );
    let config = &runtime_config;
    let terminal = &mut session.terminal;
    let link_snapshot = &session.link_snapshot;
    let mut state = UiState::new(config, PathBuf::new());
    if let Some(diagnostics) = &session.diagnostics {
        state.set_diagnostics(diagnostics.clone());
    }
    state.viewport = terminal.get_frame().area();
    let frame_time = Duration::from_secs_f64(1.0 / config.ui.max_fps.max(1) as f64);
    let mut last_draw = Instant::now() - frame_time;
    let mut selecting = false;
    let mut last_save = Instant::now();
    let mut detached = false;
    let mut program_status = crate::program_status::Publisher::new(config.ui.program_status);
    loop {
        if termination.is_some_and(termination::Termination::forced) {
            return Ok(UiExitReason::Forced);
        }
        if termination.is_some_and(termination::Termination::requested)
            && !state.is_quitting()
            && !state.is_stopped()
        {
            let quit = state.event(Event::Key(KeyEvent::new(
                KeyCode::Char('q'),
                KeyModifiers::CONTROL,
            )));
            for error in actions.try_send_batch(quit) {
                state.action_rejected(&error.into_inner());
            }
        }
        state.drain_updates(&updates);
        if state.is_stopped() {
            break;
        }
        for action in state.take_deferred_actions() {
            if let Err(error) = actions.try_send(action) {
                state.deferred_actions.push(error.into_inner());
            }
        }
        if state.autosave.pending() && last_save.elapsed() >= Duration::from_millis(250) {
            state.submit_saves(&actions);
            last_save = Instant::now();
        }
        if detached {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }
        let rendered = (|| -> io::Result<()> {
            termination::check_terminal()?;
            if let Some(snapshot) = state.program_status_pending.take()
                && snapshot.selected == state.view().thread_id
            {
                program_status.sync(&snapshot, terminal.backend_mut())?;
            }
            state.bell.flush(terminal.backend_mut(), Instant::now())?;
            for bytes in state.take_terminal_requests() {
                use std::io::Write;
                terminal.backend_mut().write_all(&bytes)?;
                terminal.backend_mut().flush()?;
            }
            let mode_changed = selecting != state.selection_mode;
            if mode_changed {
                if state.selection_mode {
                    execute!(terminal.backend_mut(), DisableMouseCapture)?;
                } else {
                    execute!(terminal.backend_mut(), EnableMouseCapture)?;
                }
                selecting = state.selection_mode;
            }
            state.animation_tick(Instant::now());
            if state.draw_due(mode_changed, last_draw.elapsed(), frame_time) {
                redraw::draw_terminal(terminal, &mut state, link_snapshot)?;
                last_draw = Instant::now();
            }
            let wait = if state.dirty && (!state.selection_mode || state.full_redraw_requested) {
                frame_time
                    .saturating_sub(last_draw.elapsed())
                    .min(Duration::from_millis(25))
            } else {
                Duration::from_millis(25)
            };
            let wait = state
                .deferred_action_wait(Instant::now())
                .map_or(wait, |remaining| wait.min(remaining));
            let event =
                session
                    .capabilities
                    .poll(&session._guard, session.diagnostics.as_ref(), wait)?;
            if session.capabilities.take_changed() {
                state.config.ui.newline_keys = input::available_newline_keys(
                    &requested_newline_keys,
                    session.capabilities.keyboard_enabled,
                );
                state.full_redraw_requested = true;
                state.dirty = true;
            }
            if let Some(event) = event {
                let actions_to_send = state
                    .event(event)
                    .into_iter()
                    .map(|action| state.with_native_memory_observation(action))
                    .collect();
                for error in actions.try_send_batch(actions_to_send) {
                    state.action_rejected(&error.into_inner());
                }
            }
            Ok(())
        })();
        if let Err(error) = rendered {
            if let Some(termination) = termination {
                // Losing a PTY must not discard the owner shutdown future.
                termination.terminal_lost();
                detached = true;
            } else {
                return Err(error);
            }
        }
    }
    if !state.is_forced() && !detached {
        program_status.clear(terminal.backend_mut())?;
    }
    Ok(if state.is_forced() {
        UiExitReason::Forced
    } else {
        UiExitReason::Normal
    })
}

#[cfg(test)]
mod layout_cache_tests {
    #[test]
    fn details_refresh_failure_preserves_raw_reason_in_both_languages() {
        let reason = "provider: 更新失敗 | opaque error";
        assert_eq!(
            super::details_refresh_failure(crate::config::UiLanguage::En, reason),
            format!("Refresh failed | Previous observation: {reason}")
        );
        assert_eq!(
            super::details_refresh_failure(crate::config::UiLanguage::Ja, reason),
            format!("更新失敗 | 前回の観測値: {reason}")
        );
    }

    use super::*;

    #[test]
    fn confirmation_glyphs_do_not_rewrite_details() {
        let raw = "user | · → │ detail";
        for policy in [Some(1), Some(2), None] {
            text_width::set_terminal_width(policy);
            for language in [crate::config::UiLanguage::En, crate::config::UiLanguage::Ja] {
                let confirmation = Confirmation::Operation {
                    command: Command::ThreadGet(crate::protocol::ThreadGetArgs {
                        thread_id: Some("fixture".into()),
                        display: false,
                    }),
                    detail: raw.into(),
                };
                assert!(confirmation.text(language).contains(raw));
                let footer = confirmation.footer(language);
                let (separator, arrows) = if policy == Some(1) {
                    (" · ", "↑↓")
                } else {
                    (" | ", "^v")
                };
                assert!(
                    footer.contains(separator) && footer.contains(arrows),
                    "{policy:?}: {footer}"
                );
                assert_eq!(confirmation.text(language).matches(raw).count(), 1);
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn source_window_retains_raw_user_and_model_text_under_each_width() {
        let raw = "user | · → │ model";
        for policy in [Some(1), Some(2), None] {
            text_width::set_terminal_width(policy);
            for role in ["user", "assistant"] {
                let mut value = node("n", raw);
                value.role = role.into();
                value.reasoning_ranges = vec![(0, raw.chars().count())];
                assert_eq!(
                    rendered_node_text(&value, true, 0, 256, crate::config::UiLanguage::Ja),
                    raw
                );
                let hidden =
                    rendered_node_text(&value, false, 0, 256, crate::config::UiLanguage::Ja);
                assert!(
                    hidden.contains(text_width::glyphs::separator()),
                    "{policy:?}: {hidden}"
                );
                let hidden_en =
                    rendered_node_text(&value, false, 0, 256, crate::config::UiLanguage::En);
                assert!(hidden_en.contains("Reasoning") && hidden_en.contains("chars"));
                assert!(!hidden_en.contains("推論"), "{hidden_en}");
                assert_eq!(value.text, raw);
            }
        }
        let mut evicted = node("evicted", "");
        evicted.presentation.body_evicted = true;
        let ja = rendered_node_text(&evicted, true, 0, 256, crate::config::UiLanguage::Ja);
        let en = rendered_node_text(&evicted, true, 0, 256, crate::config::UiLanguage::En);
        assert!(ja.contains("本文未キャッシュ"));
        assert_eq!(en, "[Body not cached; scroll to reload the original]");
        assert!(en.is_ascii());
        text_width::clear_terminal_width();
    }
    fn node(id: &str, text: &str) -> UiNode {
        UiNode {
            presentation: Default::default(),
            node_id: id.into(),
            role: "assistant".into(),
            text: text.into(),
            base_char_offset: 0,
            total_chars: text.chars().count(),
            reasoning_ranges: vec![],
        }
    }
    fn history(ui: &mut UiState, thread: &str, text: &str) {
        let generation = ui.view().generation;
        ui.apply(UiUpdate::History {
            pending: Default::default(),
            read_revision: 0,
            thread_id: thread.into(),
            generation,
            nodes: vec![node("n", text)],
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 1,
            total_nodes: 1,
        });
    }

    #[test]
    fn management_selection_is_typed_and_controls_stay_fixed() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        let copied = "full value\n› this is data, not a selection marker";
        ui.apply(UiUpdate::StructuredManagement {
            work_status: false,
            request_id: 44,
            title: "結果".into(),
            omitted: false,
            fields: vec![
                PresentationField {
                    value_omitted: false,
                    omission: None,
                    display: None,
                    key: "/first".into(),
                    label: "group › first".into(),
                    value: "one".into(),
                },
                PresentationField {
                    value_omitted: false,
                    omission: None,
                    display: None,
                    key: "/second".into(),
                    label: "group › second".into(),
                    value: copied.into(),
                },
            ],
        });
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let footer = |terminal: &Terminal<TestBackend>| {
            let buffer = terminal.backend().buffer();
            (0..24).find(|y| {
                (0..80)
                    .map(|x| buffer[(x, *y)].symbol())
                    .collect::<String>()
                    .contains("Esc")
            })
        };
        let before = footer(&terminal).unwrap();
        assert!(
            ui.event(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)))
                .is_empty()
        );
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        assert_eq!(footer(&terminal), Some(before));
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::NONE,
        )));
        assert!(matches!(&actions[..], [UiAction::CopyText { text, .. }] if text == copied));
        assert_eq!(ui.management.structured().unwrap().selected, 1);
    }
    #[test]
    fn confirmation_helpers_are_used_by_the_real_bilingual_screen() {
        fn configure(ui: &mut UiState) {
            ui.set_confirmation(Confirmation::Operation {
                command: Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    thread_id: Some("fixture".into()),
                    display: false,
                }),
                detail: "INDEX-ID".into(),
            });
        }
        fn expected(language: crate::config::UiLanguage) -> &'static [&'static str] {
            match language {
                crate::config::UiLanguage::En => &["Confirm action", "INDEX-ID", "Y Execute"],
                crate::config::UiLanguage::Ja => &["実行の確認", "INDEX-ID", "Y 実行"],
            }
        }
        i18n::verify_screen(configure, expected);
    }

    #[test]
    fn long_confirmation_can_be_read_without_accepting_it() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut config = Config::default();
        config.ui.language = crate::config::UiLanguage::Ja;
        let mut ui = UiState::new(&config, std::env::temp_dir());
        ui.set_confirmation(Confirmation::Operation {
            command: Command::ThreadGet(crate::protocol::ThreadGetArgs {
                thread_id: Some("fixture".into()),
                display: false,
            }),
            detail: (0..80).map(|n| format!("CHECK {n:03}\n")).collect(),
        });
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        assert!(
            ui.event(Event::Key(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::NONE
            )))
            .is_empty()
        );
        assert!(ui.confirmation.is_some(), "Enter cannot confirm a mutation");
        assert!(
            ui.event(Event::Key(KeyEvent::new(
                KeyCode::PageDown,
                KeyModifiers::NONE
            )))
            .is_empty()
        );
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        assert!(ui.confirmation_scroll > 0);
        use crate::ui::text_width::UnicodeWidthStr;
        let text = (0..24)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0;
                while x < 80 {
                    let symbol = terminal.backend().buffer()[(x, y)].symbol();
                    row.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                row
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("N / Esc") && text.contains("Y 実行"));
        assert!(
            ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)))
                .is_empty()
        );
        assert!(ui.confirmation.is_none());
    }

    #[test]
    fn markdown_width_change_requests_a_worker_rerender() {
        let source = "# Heading\n\nA paragraph with **bold** and `code`.";
        let mut value = node("answer", source);
        value.presentation = crate::presentation::project(
            "assistant",
            &serde_json::json!({"text":source}),
            source,
            0,
        );
        crate::presentation::render_markdown(&mut value.presentation, 74);
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        *ui.view_mut().nodes_mut_for_test() = vec![value];
        ui.view_mut().total_nodes = 1;
        ui.render_width = 74;
        ui.prepare_visible_render_width(76, &BTreeSet::from([0]), RenderPreflight::new(ui.view()));
        assert!(ui
            .take_deferred_actions()
            .iter()
            .any(|action| matches!(action, UiAction::LoadNodeWindow { node_id, .. } if node_id == "answer")));
    }

    #[test]
    fn omitted_markdown_projection_requests_one_bounded_reload_only() {
        let source = format!("# Large\n\n{}", "**bold** repeated text\n\n".repeat(6000));
        let mut value = node("answer", &source);
        value.total_chars = source.chars().count();
        value.presentation = crate::presentation::project(
            "assistant",
            &serde_json::json!({"text":source}),
            &source,
            0,
        );
        crate::presentation::render_markdown(&mut value.presentation, 76);
        assert!(value.presentation.blocks.iter().any(|block| {
            block
                .rendered
                .as_ref()
                .is_some_and(|rendered| rendered.omitted)
        }));

        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        *ui.view_mut().nodes_mut_for_test() = vec![value.clone()];
        ui.view_mut().total_nodes = 1;
        ui.render_width = 76;
        let generation = ui.view().generation;
        let revision = ui.view().navigation.view_revision;
        ui.prepare_visible_render_width(76, &BTreeSet::from([0]), RenderPreflight::new(ui.view()));
        let first = ui.take_deferred_actions();
        assert_eq!(
            first
                .iter()
                .filter(|action| matches!(action, UiAction::LoadNodeWindow { .. }))
                .count(),
            1
        );

        ui.view_mut().navigation.view_revision += 1;
        ui.prepare_visible_render_width(76, &BTreeSet::from([0]), RenderPreflight::new(ui.view()));
        assert!(ui.take_deferred_actions().is_empty());
        value.presentation.anchor_window = true;
        // The old response is not installed after a navigation revision change.
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision: revision,
            node: value.clone(),
        });
        assert!(!ui.view().nodes()[0].presentation.anchor_window);
        let revision = ui.view().navigation.view_revision;
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision: revision,
            node: value,
        });
        ui.prepare_visible_render_width(76, &BTreeSet::from([0]), RenderPreflight::new(ui.view()));
        assert!(
            ui.take_deferred_actions()
                .iter()
                .all(|action| !matches!(action, UiAction::LoadNodeWindow { .. }))
        );
    }

    #[test]
    fn a_bounded_markdown_window_does_not_skip_initializing_a_different_anchor() {
        let source = "First **paragraph** with an interior anchor.";
        let mut value = node("answer", source);
        value.total_chars = source.len();
        value.presentation = crate::presentation::project(
            "assistant",
            &serde_json::json!({"text":source}),
            source,
            0,
        );
        crate::presentation::render_markdown(&mut value.presentation, 76);
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        *ui.view_mut().nodes_mut_for_test() = vec![value.clone()];
        ui.view_mut().total_nodes = 1;
        ui.render_width = 76;
        // Simulate an accepted bounded read at the start of the source.
        value.presentation.anchor_window = true;
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation: ui.view().generation,
            view_revision: ui.view().navigation.view_revision,
            node: value,
        });
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("answer".into()),
            char_offset: 20,
        };
        ui.prepare_visible_render_width(76, &BTreeSet::from([0]), RenderPreflight::new(ui.view()));
        assert!(
            ui.take_deferred_actions()
                .iter()
                .any(|action| matches!(action,
                    UiAction::LoadNodeWindow { node_id, char_offset: 20, .. } if node_id == "answer"
                ))
        );
    }

    #[test]
    fn completed_markdown_single_rows_remain_monotonic_across_body_reloads() {
        markdown_single_row_witness(false);
    }

    #[test]
    fn compact_viewport_scrolls_omitted_markdown_without_reloading_each_row() {
        markdown_single_row_witness(true);
    }

    fn markdown_single_row_witness(compact: bool) {
        use ratatui::{Terminal, backend::TestBackend};
        let source = (0..2500)
            .map(|i| {
                if i % 80 == 0 {
                    format!(
                        "\n## Section {i}\n\n```rust\nM{i:05} let value = \"{}\";\n",
                        "words ".repeat(5)
                    )
                } else if i % 80 == 40 {
                    format!("M{i:05} final_code_line();\n```\n\n")
                } else {
                    format!(
                        "M{i:05} example paragraph with **bold** and `code` {}\n",
                        "content ".repeat(4)
                    )
                }
            })
            .collect::<String>();
        let payload = serde_json::json!({"text":source});
        let window = |offset: usize| {
            let start = offset.saturating_sub(512);
            let bytes = if compact { 8 * 1024 } else { 4 * 1024 };
            let end = (start + bytes).min(source.len());
            let mut value = node("answer", &source[start..end]);
            value.base_char_offset = start;
            value.total_chars = source.len();
            value.presentation =
                crate::presentation::project("assistant_response", &payload, &value.text, start);
            crate::presentation::render_markdown(&mut value.presentation, 76);
            value
        };
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        let initial = window(64_000);
        if compact {
            assert!(initial.presentation.blocks.iter().any(|block| {
                block
                    .rendered
                    .as_ref()
                    .is_some_and(|rendered| rendered.omitted)
            }));
        }
        *ui.view_mut().nodes_mut_for_test() = vec![initial];
        ui.view_mut().total_nodes = 1;
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("answer".into()),
            char_offset: 64_000,
        };
        // Preserve the original ten-row witness and independently characterize 18 rows.
        let mut terminal =
            Terminal::new(TestBackend::new(80, if compact { 28 } else { 20 })).unwrap();
        if compact {
            // Exercise the same 18 conversation rows before and after compact headings land.
            terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
            let height = ui.view().navigation.scroll.height;
            terminal = Terminal::new(TestBackend::new(80, 28 + 18 - height)).unwrap();
        }
        let mut previous = 0;
        let mut read_count = 0;
        for step in 0..100 {
            terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
            let buffer = terminal.backend().buffer();
            let viewport = ui.view().navigation.scroll.area.unwrap();
            if compact {
                assert_eq!(ui.view().navigation.scroll.height, 18);
            }
            let text = (viewport.y + 1..viewport.bottom() - 1)
                .map(|y| (1..79).map(|x| buffer[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            let first = text
                .match_indices('M')
                .find_map(|(i, _)| {
                    text.get(i + 1..i + 6)
                        .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
                        .and_then(|n| n.parse::<usize>().ok())
                })
                .unwrap_or_else(|| panic!("step={step} read_count={read_count} screen={text:?}"));
            assert!(
                first >= previous,
                "step={step} read_count={read_count} top={previous}->{first}, anchor={:?}",
                ui.view().navigation.anchor
            );
            previous = first;
            let mut requests = std::collections::VecDeque::from(ui.take_deferred_actions());
            if !compact {
                requests.extend(ui.scroll(1));
            }
            let mut scroll_pending = compact;
            let mut requested_offsets = BTreeSet::new();
            loop {
                let Some(action) = requests.pop_front() else {
                    if std::mem::take(&mut scroll_pending) {
                        requests.extend(ui.scroll(1));
                        continue;
                    }
                    break;
                };
                if let UiAction::LoadNodeWindow {
                    thread_id,
                    generation,
                    view_revision,
                    char_offset,
                    ..
                } = action
                {
                    if compact {
                        assert!(
                            requested_offsets.insert(char_offset),
                            "duplicate read at {char_offset}"
                        );
                    }
                    read_count += 1;
                    assert!(read_count < 30, "bounded navigation must converge");
                    ui.apply(UiUpdate::NodeWindow {
                        thread_id,
                        generation,
                        view_revision,
                        node: {
                            let mut node = window(char_offset);
                            node.presentation.anchor_window = true;
                            node
                        },
                    });
                    requests.extend(ui.take_deferred_actions());
                }
            }
        }
        assert!(read_count > 0);
    }

    #[test]
    fn downward_single_rows_never_return_to_an_older_projection() {
        for height in [8, 32, 80, 160] {
            let mut config = Config::default();
            config.cache.body_bytes = u64::MAX;
            let mut ui = UiState::new(&config, std::env::temp_dir());
            ui.select_thread("t".into());
            *ui.view_mut().nodes_mut_for_test() = (0..400)
                .map(|i| {
                    let lines = if i % 7 == 0 { 100 } else { 1 };
                    node(
                        &format!("n{i}"),
                        &(0..lines)
                            .map(|j| format!("NODE{i:04} ROW{j:03} {}\n", "x".repeat(60)))
                            .collect::<String>(),
                    )
                })
                .collect();
            ui.view_mut().total_nodes = 400;
            ui.view_mut().navigation.select_reading();
            ui.view_mut().navigation.anchor = ViewAnchor {
                node_id: Some("n100".into()),
                char_offset: 0,
            };
            let layout = ui.history_layout(80, height);
            let top = layout.lines.saturating_sub(usize::from(height) + 2);
            let source = &layout.sources[top];
            ui.view_mut().navigation.anchor = ViewAnchor {
                node_id: Some(ui.view().nodes()[source.node].node_id.clone()),
                char_offset: source.offset,
            };
            ui.active_view_mut().navigation.scroll.within = top
                - layout
                    .sources
                    .iter()
                    .position(|r| r.node == source.node && r.offset == source.offset)
                    .unwrap();
            ui.active_view_mut().navigation.scroll.anchor = ui.view().navigation.anchor.clone();
            let mut previous = (0, 0, 0);
            for step in 0..80 {
                let layout = ui.history_layout(80, height);
                let top = ui.project_viewport(&layout, 80, height);
                let source = &layout.sources[top];
                let first = layout
                    .sources
                    .iter()
                    .position(|r| r.node == source.node && r.offset == source.offset)
                    .unwrap();
                let position = (source.node, source.offset, top - first);
                assert!(
                    position >= previous,
                    "height={height} step={step}: {previous:?} -> {position:?}"
                );
                previous = position;
                let actions = ui.scroll(1);
                assert!(actions.is_empty(), "all sources are cached");
            }
        }
    }

    #[test]
    fn attachment_unavailable_notice_is_localized_and_not_repeated_for_same_attempt() {
        for (language, expected) in [
            (crate::config::UiLanguage::Ja, "形式未対応"),
            (crate::config::UiLanguage::En, "format is unsupported"),
        ] {
            let mut config = Config::default();
            config.ui.language = language;
            let mut ui = UiState::new(&config, std::env::temp_dir());
            ui.select_thread("t".into());
            let generation = ui.view().generation;
            let update = |epoch| UiUpdate::Activity {
                thread_id: "t".into(),
                generation,
                epoch,
                observed_at: Instant::now(),
                snapshot: activity::ActivitySnapshot {
                    attempt_id: Some("a".into()),
                    attachment_unavailable: true,
                    attachment_unsupported: true,
                    ..Default::default()
                },
            };
            ui.apply(update(1));
            assert!(ui.view().status.contains(expected));
            assert!(
                ui.view()
                    .operation_notice
                    .as_ref()
                    .unwrap()
                    .text
                    .contains(expected)
            );
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(180, 2)).unwrap();
            terminal
                .draw(|frame| draw_status(frame, frame.area(), &ui))
                .unwrap();
            let screen = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            let visible = if language == crate::config::UiLanguage::Ja {
                screen.replace(' ', "")
            } else {
                screen.clone()
            };
            assert!(
                visible.contains(expected),
                "warning must be visible in the footer: {screen:?}"
            );
            ui.apply(UiUpdate::Status {
                thread_id: Some("t".into()),
                text: "background update".into(),
            });
            assert!(
                ui.view()
                    .operation_notice
                    .as_ref()
                    .unwrap()
                    .text
                    .contains(expected),
                "background information must not erase an attachment warning"
            );
            ui.view_mut().clear_operation_notice();
            ui.apply(update(2));
            assert!(
                ui.view().operation_notice.is_none(),
                "same attempt must not repeatedly replace another notice"
            );
            let mut next = activity::ActivitySnapshot {
                attempt_id: Some("b".into()),
                attachment_unavailable: true,
                attachment_unsupported: true,
                ..Default::default()
            };
            ui.apply(UiUpdate::Activity {
                thread_id: "t".into(),
                generation,
                epoch: 3,
                observed_at: Instant::now(),
                snapshot: next.clone(),
            });
            assert!(ui.view().operation_notice.is_some());
            next.attempt_id = Some("c".into());
            next.attachment_unavailable = false;
            next.attachment_unsupported = false;
            ui.apply(UiUpdate::Activity {
                thread_id: "t".into(),
                generation,
                epoch: 4,
                observed_at: Instant::now(),
                snapshot: next,
            });
            assert!(
                ui.view().operation_notice.is_none(),
                "a later sendable attempt clears only the old attachment warning"
            );
        }
    }

    #[test]
    fn revisit_footer_shows_saved_continuation_and_clears_with_new_snapshot() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        let generation = ui.view().generation;
        for (epoch, label) in [(1, Some("↻5+".to_owned())), (2, None)] {
            ui.apply(UiUpdate::Activity {
                thread_id: "t".into(),
                generation,
                epoch,
                observed_at: Instant::now(),
                snapshot: activity::ActivitySnapshot {
                    phase: activity::ActivityPhase::Running,
                    revisit: label,
                    ..Default::default()
                },
            });
            let mut terminal = Terminal::new(TestBackend::new(160, 2)).unwrap();
            terminal
                .draw(|frame| draw_status(frame, frame.area(), &ui))
                .unwrap();
            let shown = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            assert_eq!(shown.contains("↻5+"), epoch == 1);
        }
    }

    #[test]
    fn retry_footer_renders_saved_counts_and_clears_them_after_success() {
        use crate::ui::text_width::UnicodeWidthStr;
        use ratatui::{Terminal, backend::TestBackend};
        let mut config = Config::default();
        config.ui.language = crate::config::UiLanguage::Ja;
        let mut ui = UiState::new(&config, std::env::temp_dir());
        ui.select_thread("t".into());
        let generation = ui.view().generation;
        let update = |phase, automatic_retry, epoch| UiUpdate::Activity {
            thread_id: "t".into(),
            generation,
            epoch,
            observed_at: Instant::now(),
            snapshot: activity::ActivitySnapshot {
                phase,
                automatic_retry,
                ..Default::default()
            },
        };
        ui.apply(update(
            activity::ActivityPhase::Retrying,
            Some(activity::AutomaticRetrySnapshot {
                number: 1,
                limit: 2,
                delay_ms: 60_000,
                partial_response_discarded: true,
            }),
            1,
        ));
        let mut terminal = Terminal::new(TestBackend::new(140, 2)).unwrap();
        terminal
            .draw(|frame| draw_status(frame, frame.area(), &ui))
            .unwrap();
        let line = |terminal: &Terminal<TestBackend>| {
            let buffer = terminal.backend().buffer();
            let mut text = String::new();
            let mut x = 0;
            while x < 140 {
                let symbol = buffer[(x, 0)].symbol();
                text.push_str(symbol);
                // A wide glyph owns its following cell; its placeholder is
                // not a rendered space between Japanese characters.
                x += symbol.width().max(1) as u16;
            }
            text
        };
        assert!(line(&terminal).contains("一時的なエラーのため再試行中"));
        assert!(line(&terminal).contains("（1/2）"));
        assert!(line(&terminal).contains("1分0秒待機"));
        assert!(line(&terminal).contains("途中応答を保存して作り直し"));
        assert!(line(&terminal).contains("重複課金の可能性"));
        assert_ne!(terminal.backend().buffer()[(0, 0)].fg, theme::ATTENTION);
        ui.apply(update(activity::ActivityPhase::Completed, None, 2));
        terminal
            .draw(|frame| draw_status(frame, frame.area(), &ui))
            .unwrap();
        assert!(line(&terminal).contains("完了"));
        assert!(!line(&terminal).contains("再試行"));
        assert!(!line(&terminal).contains("（1/2）"));
        assert_ne!(terminal.backend().buffer()[(0, 0)].fg, theme::ATTENTION);
    }

    #[test]
    fn receive_gap_updates_are_scoped_and_preserve_history_layout() {
        let at = Instant::now();
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        history(&mut ui, "t", "unchanged conversation");
        let layout = ui.history_layout(80, 20);
        let revision = ui.view().history_revision();
        let generation = ui.view().generation;
        ui.apply(UiUpdate::Activity {
            thread_id: "t".into(),
            generation,
            epoch: 1,
            observed_at: at,
            snapshot: activity::ActivitySnapshot {
                attempt_id: Some("attempt".into()),
                phase: activity::ActivityPhase::AwaitingModel,
                ..Default::default()
            },
        });
        let receive = |thread: &str, generation, attempt: &str| UiUpdate::ModelReceive {
            thread_id: thread.into(),
            generation,
            attempt_id: attempt.into(),
            observed_at: at + Duration::from_secs(31),
        };
        ui.dirty = false;
        ui.apply(receive("other", generation, "attempt"));
        ui.apply(receive("t", generation + 1, "attempt"));
        ui.apply(receive("t", generation, "stale"));
        assert!(!ui.dirty);
        assert!(
            ui.view()
                .activity
                .receive_gap_note(at + Duration::from_secs(31))
                .is_some()
        );
        ui.apply(receive("t", generation, "attempt"));
        assert!(
            ui.dirty,
            "receipt clears the visible silence hint immediately"
        );
        assert_eq!(
            ui.view()
                .activity
                .receive_gap_note(at + Duration::from_secs(31)),
            None
        );
        assert_eq!(ui.view().history_revision(), revision);
        assert!(Arc::ptr_eq(&layout, &ui.history_layout(80, 20)));
        assert!(ui.take_deferred_actions().is_empty());
        ui.select_thread("other".into());
        ui.select_thread("t".into());
        ui.apply(receive("t", generation, "attempt"));
        assert_eq!(
            ui.view()
                .activity
                .receive_gap_note(at + Duration::from_secs(999)),
            None
        );
    }

    #[test]
    fn activity_clock_preserves_history_and_rejects_stale_updates() {
        use activity::{ActivityPhase as Phase, ActivitySnapshot};
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        history(&mut ui, "t", "unchanged history");
        let layout = ui.history_layout(80, 20);
        let revision = ui.view().history_revision();
        let generation = ui.view().generation;
        let snapshot = ActivitySnapshot {
            timing: Default::default(),
            tool_running: false,
            waiting_reason: None,
            live_work: None,
            revisit: None,
            context_reduction: None,
            attachment_unavailable: false,
            attachment_unsupported: false,
            attachment_check_limited: false,
            automatic_retry: None,
            automatic_compaction: None,
            index_pause: None,
            recovery: None,
            run_id: Some("run".into()),
            turn_id: Some("turn".into()),
            attempt_id: Some("attempt".into()),
            phase: Phase::AwaitingModel,
            turn_in_progress: true,
        };
        let update = |generation, epoch, snapshot| UiUpdate::Activity {
            thread_id: "t".into(),
            generation,
            epoch,
            snapshot,
            observed_at: Instant::now(),
        };
        ui.apply(update(generation, 2, snapshot.clone()));
        ui.dirty = false;
        ui.apply(update(generation, 2, snapshot.clone()));
        assert!(!ui.dirty, "identical facts do not invalidate the screen");
        let now = Instant::now();
        ui.animation_tick(now);
        assert!(ui.dirty);
        ui.dirty = false;
        ui.animation_tick(now + Duration::from_millis(50));
        assert!(!ui.dirty);
        ui.animation_tick(now + Duration::from_millis(100));
        assert!(ui.dirty);
        assert_eq!(ui.view().history_revision(), revision);
        assert!(Arc::ptr_eq(&layout, &ui.history_layout(80, 20)));
        assert!(ui.take_deferred_actions().is_empty());
        ui.help_visible = true;
        ui.dirty = false;
        ui.animation_tick(now + Duration::from_secs(1));
        assert!(!ui.dirty, "overlay pauses animation invalidation");
        ui.help_visible = false;
        ui.selection_mode = true;
        ui.animation_tick(now + Duration::from_secs(2));
        assert!(!ui.dirty, "selection pauses animation invalidation");
        ui.selection_mode = false;
        let completed = ActivitySnapshot {
            phase: Phase::Completed,
            turn_in_progress: false,
            ..snapshot.clone()
        };
        ui.apply(update(generation, 3, completed));
        ui.dirty = false;
        ui.apply(update(generation, 2, snapshot.clone()));
        ui.apply(update(generation + 1, 4, snapshot));
        ui.animation_tick(now + Duration::from_secs(3));
        assert!(
            !ui.dirty,
            "terminal state and rejected stale facts stay quiet"
        );
        assert_eq!(ui.view().activity.phase(), Phase::Completed);
        ui.select_thread("other".into());
        ui.dirty = false;
        ui.animation_tick(now + Duration::from_secs(4));
        assert!(!ui.dirty, "new selection never inherits the old animation");
    }

    #[test]
    fn observation_loss_freezes_only_the_matching_view_without_reversing_a_displayed_second() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        let generation = ui.view().generation;
        let at = Instant::now();
        ui.apply(UiUpdate::Activity {
            thread_id: "t".into(),
            generation,
            epoch: 2,
            observed_at: at,
            snapshot: activity::ActivitySnapshot {
                run_id: Some("r".into()),
                turn_id: Some("u".into()),
                phase: activity::ActivityPhase::Running,
                turn_in_progress: true,
                ..Default::default()
            },
        });
        ui.animation_tick(at + Duration::from_secs(100));
        assert_eq!(ui.view().activity.displayed_elapsed_ms(), Some(100_000));
        for (generation, epoch) in [(generation + 1, 2), (generation, 1)] {
            ui.apply(UiUpdate::ActivityUnavailable {
                thread_id: "t".into(),
                generation,
                epoch,
            });
            assert_eq!(
                ui.view().activity.elapsed_ms(at + Duration::from_secs(101)),
                Some(101_000)
            );
        }
        ui.apply(UiUpdate::ActivityUnavailable {
            thread_id: "t".into(),
            generation,
            epoch: 2,
        });
        ui.animation_tick(at + Duration::from_secs(900));
        assert_eq!(ui.view().activity.displayed_elapsed_ms(), Some(100_000));
        assert_eq!(
            ui.view().activity.phase(),
            activity::ActivityPhase::Running,
            "losing an observation does not fail the actual Run"
        );
    }

    #[test]
    fn unchanged_visible_progress_does_not_invalidate_the_screen() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        let update = |tool_calls| UiUpdate::Progress {
            thread_id: "t".into(),
            tool_calls,
            cancelled_calls: 0,
            counts_capped: false,
            state: "モデル応答待ち".into(),
        };
        ui.apply(update(2));
        ui.dirty = false;
        ui.apply(update(2));
        assert!(!ui.dirty);
        ui.apply(update(3));
        assert!(ui.dirty, "a changed visible count still updates");
        ui.dirty = false;
        ui.apply(UiUpdate::Progress {
            thread_id: "t".into(),
            tool_calls: 3,
            cancelled_calls: 0,
            counts_capped: true,
            state: "モデル応答待ち".into(),
        });
        assert!(
            ui.dirty,
            "a count becoming a lower bound changes its display"
        );
    }

    #[test]
    fn draft_and_status_reuse_layout_but_same_length_source_and_reload_invalidate() {
        let mut config = Config::default();
        config.ui.language = crate::config::UiLanguage::Ja;
        let mut ui = UiState::new(&config, std::env::temp_dir());
        ui.select_thread("t".into());
        history(&mut ui, "t", "aaaa 日本語");
        let first = ui.history_layout(24, 8);
        ui.event(Event::Key(KeyEvent::new(
            KeyCode::Char('x'),
            KeyModifiers::NONE,
        )));
        ui.apply(UiUpdate::Status {
            thread_id: Some("t".into()),
            text: "status only".into(),
        });
        let again = ui.history_layout(24, 8);
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(ui.layout_cache.builds, 1);
        let generation = ui.view().generation;
        let view_revision = ui.view().navigation.view_revision;
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision,
            node: node("n", "bbbb 日本語"),
        });
        let replaced = ui.history_layout(24, 8);
        assert!(!Arc::ptr_eq(&first, &replaced));
        assert!(replaced.text.contains("bbbb 日本語"));
        assert!(!replaced.text.contains("aaaa"));
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision: view_revision + 1,
            node: node("n", "stale window"),
        });
        assert!(Arc::ptr_eq(&replaced, &ui.history_layout(24, 8)));
        ui.view_mut().nodes_mut_for_test()[0].evict_body();
        let evicted = ui.history_layout(24, 8);
        assert!(evicted.text.contains("本文未キャッシュ"));
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision,
            node: node("n", "cccc 日本語"),
        });
        assert!(ui.history_layout(24, 8).text.contains("cccc 日本語"));
    }
    #[test]
    fn anchor_fold_dimensions_and_cross_thread_switch_have_distinct_layouts() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("a".into());
        history(&mut ui, "a", "hidden 日本語 visible tail words words words");
        ui.view_mut().nodes_mut_for_test()[0].reasoning_ranges = vec![(0, 10)];
        let a = ui.history_layout(20, 8);
        assert_eq!(
            a.lines,
            Paragraph::new(presentation::borrowed(&a.styled))
                .wrap(Wrap { trim: false })
                .line_count(20)
        );
        ui.active_view_mut().reasoning_expanded.insert("n".into());
        let expanded = ui.history_layout(20, 8);
        assert!(!Arc::ptr_eq(&a, &expanded));
        assert!(expanded.text.contains("hidden 日本語"));
        assert!(!Arc::ptr_eq(&expanded, &ui.history_layout(21, 8)));
        assert!(Arc::ptr_eq(&expanded, &ui.history_layout(20, 9)));
        ui.active_view_mut().navigation.select_reading();
        ui.active_view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("n".into()),
            char_offset: 11,
        };
        let anchored = ui.history_layout(20, 8);
        assert!(
            Arc::ptr_eq(&expanded, &anchored),
            "source navigation reuses the wrapped chunk"
        );
        let anchor = ui.view().navigation.anchor.clone();
        ui.select_thread("b".into());
        history(&mut ui, "b", "thread b");
        let b = ui.history_layout(20, 8);
        assert!(b.text.contains("thread b"));
        ui.select_thread("a".into());
        assert_eq!(ui.view().navigation.anchor, anchor);
        assert!(Arc::ptr_eq(&anchored, &ui.history_layout(20, 8)));
    }
    #[test]
    fn deleting_thread_retires_its_layouts_but_preserves_unrelated_popup() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("deleted".into());
        history(&mut ui, "deleted", "unique deleted history");
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 26)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let open = |ui: &mut UiState| {
            ui.management.open_text(ManagementView {
                title: "unrelated".into(),
                text: "unrelated popup contents".into(),
                scroll: 0,
            })
        };
        open(&mut ui);
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        ui.management.close();
        ui.management.owner = Some(ManagementContext {
            epoch: ui.management.epoch,
            owner_draft: ui.view().draft.draft_id.clone(),
            owner_thread: Some("deleted".into()),
        });
        open(&mut ui);
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let builds = ui.layout_cache.popup_builds;
        let (retained, pinned) = ui.layout_cache.accounting(None);
        ui.apply_thread_deletion(
            1,
            ThreadDeleteArgs {
                thread_id: "deleted".into(),
                descendants: false,
                preview_marker: None,
            },
            true,
            Ok(ThreadDeletionReply::Deleted(vec!["deleted".into()])),
        );
        assert!(pinned > 0);
        let (after_retained, after_pinned) = ui.layout_cache.accounting(None);
        assert_eq!(after_pinned, 0);
        assert!(after_retained < retained);
        open(&mut ui);
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let rendered: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(rendered.contains("unrelated popup contents"));
        assert!(!rendered.contains("unique deleted history"));
        assert_eq!(ui.layout_cache.popup_builds, builds);
    }

    fn assert_uncached_equivalent(ui: &mut UiState, width: u16, height: u16) {
        let frame = Instant::now();
        let layout = ui.history_layout(width, height);
        ui.trim_layouts(frame);
        let (lines, targets, sources) = presentation::history(ui.view(), width);
        assert_eq!(layout.styled, lines);
        assert_eq!(
            layout.lines,
            Paragraph::new(presentation::borrowed(&lines))
                .wrap(Wrap { trim: false })
                .line_count(width)
        );
        assert_eq!(layout.targets, targets);
        assert_eq!(
            layout
                .sources
                .iter()
                .map(|s| (s.node, s.covered_end, s.offset))
                .collect::<Vec<_>>(),
            sources
                .iter()
                .map(|s| (s.node, s.covered_end, s.offset))
                .collect::<Vec<_>>()
        );
        assert!(
            ui.layout_cache.bytes <= ui.config.cache.layout_bytes as usize,
            "layout bytes {}, limit {}",
            ui.layout_cache.bytes,
            ui.config.cache.layout_bytes
        );
    }
    #[test]
    fn render_units_reuse_grouped_history_and_keep_links_sources_and_budget_identical() {
        use crate::presentation::{
            BlockKind, EventClass, PresentationBlock, PresentationKind, ToolPresentation,
        };
        fn source(id: String, text: String, width: u16) -> UiNode {
            let mut node = UiNode {
                node_id: id,
                role: "assistant".into(),
                total_chars: text.chars().count(),
                presentation: crate::presentation::project_stream_window(&text, 0, &[], width),
                text,
                ..Default::default()
            };
            node.presentation.provisional_stream = false;
            crate::frontend::stream_metrics::seal(&mut node);
            node
        }
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("layout-fixture".into());
        let generation = ui.view().generation;
        let mut nodes = vec![source(
            "a".into(),
            "[first](https://example.com/a) 日本語\n```rust\nlet a=1;\n```".into(),
            60,
        )];
        for n in 0..2 {
            let mut event = source(format!("event{n}"), String::new(), 60);
            event.presentation.kind = PresentationKind::Event;
            event.presentation.event_class = EventClass::Change;
            event.presentation.title = format!("changed {n}");
            crate::frontend::stream_metrics::seal(&mut event);
            nodes.push(event);
        }
        for (kind, id) in [
            (BlockKind::ToolCall, "call"),
            (BlockKind::ToolResult, "result"),
        ] {
            let mut node = source(id.into(), String::new(), 60);
            node.presentation.blocks = vec![PresentationBlock {
                kind,
                tool: Some(ToolPresentation {
                    call_id: "same-call".into(),
                    command: "printf output".into(),
                    status: "exited".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }];
            crate::frontend::stream_metrics::seal(&mut node);
            nodes.push(node);
        }
        ui.apply(UiUpdate::History {
            pending: Default::default(),
            read_revision: 0,
            thread_id: "layout-fixture".into(),
            generation,
            nodes,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 0,
            total_nodes: 5,
        });
        assert_uncached_equivalent(&mut ui, 60, 10);
        let before = ui.layout_cache.unit_hits;
        for n in 0..4 {
            let node = source(
                "attempt".into(),
                format!("stream {n}: [last](https://example.com/{n}) **日本語**"),
                60,
            );
            ui.apply(UiUpdate::Stream {
                thread_id: "layout-fixture".into(),
                generation,
                node_id: node.node_id,
                role: node.role,
                text: node.text,
                base_char_offset: 0,
                total_chars: node.total_chars,
                reasoning_ranges: vec![],
                presentation: node.presentation,
                ack: None,
            });
            assert_uncached_equivalent(&mut ui, 60, 10);
        }
        assert!(
            ui.layout_cache.unit_hits > before,
            "unchanged render units must survive stream revisions"
        );
        assert_uncached_equivalent(&mut ui, 30, 10);
        // Zero budget retains no unit cache and produces the same renderer output.
        ui.config.cache.layout_bytes = 0;
        assert_uncached_equivalent(&mut ui, 60, 10);
    }

    #[test]
    fn popup_layout_pressure_evicts_older_popup_before_history() {
        let mut config = Config::default();
        config.cache.layout_bytes = 96 * 1024;
        let mut ui = UiState::new(&config, std::env::temp_dir());
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 26)).unwrap();
        let mut paint = |ui: &mut UiState, text: &str| {
            terminal.draw(|frame| draw(frame, ui)).unwrap();
            let rendered: String = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(rendered.contains(text), "missing {text:?}");
        };
        let open = |ui: &mut UiState, text: &str| {
            ui.management.open_text(ManagementView {
                title: "Management fixture".into(),
                text: format!("{text}\n").repeat(12),
                scroll: 0,
            });
        };
        ui.select_thread("a".into());
        history(&mut ui, "a", "history a");
        open(&mut ui, "retained management text");
        paint(&mut ui, "retained management text");
        let popup_builds = ui.layout_cache.popup_builds;
        ui.management.close();
        open(&mut ui, "second management source");
        paint(&mut ui, "second management source");
        assert_eq!(ui.layout_cache.popup_builds, popup_builds + 1);
        ui.management.close();
        paint(&mut ui, "history a");
        open(&mut ui, "retained management text");
        paint(&mut ui, "retained management text");
        assert_eq!(ui.layout_cache.popup_builds, popup_builds + 1);
        ui.management.close();
        // Make the other source newer; the ensuing History pressure can evict this one first.
        open(&mut ui, "second management source");
        paint(&mut ui, "second management source");
        assert_eq!(ui.layout_cache.popup_builds, popup_builds + 1);
        ui.management.close();
        paint(&mut ui, "history a");
        let history_builds = ui.layout_cache.builds;
        ui.select_thread("b".into());
        history(
            &mut ui,
            "b",
            &"history b pressure and visible text ".repeat(190),
        );
        paint(&mut ui, "history b pressure");
        assert!(ui.layout_cache.builds > history_builds);
        let history_builds = ui.layout_cache.builds;
        ui.select_thread("a".into());
        paint(&mut ui, "history a");
        assert_eq!(ui.layout_cache.builds, history_builds);
        open(&mut ui, "retained management text");
        paint(&mut ui, "retained management text");
        assert_eq!(ui.layout_cache.popup_builds, popup_builds + 2);
    }

    #[test]
    fn layout_global_lru_zero_oversize_and_eviction_release_owned_buffers() {
        let ui = UiState::new(&Config::default(), std::env::temp_dir());
        let key = |name: &str| HistoryLayoutKey::new(name, ui.view(), 20, 8);
        let value = || {
            Arc::new(HistoryLayout {
                text: "small".into(),
                styled: vec![],
                targets: vec![],
                sources: vec![],
                lines: 1,
            })
        };
        let mut cache = HistoryLayoutCache::default();
        cache.insert(key("a"), value(), usize::MAX);
        let one = cache.bytes;
        cache.insert(key("b"), value(), 2 * one);
        let owned = cache.get(&key("a")).unwrap();
        let weak = Arc::downgrade(&owned);
        cache.insert(key("c"), value(), 2 * one);
        cache.evict(2 * one);
        assert!(cache.get(&key("b")).is_none());
        assert!(cache.get(&key("a")).is_some());
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.bytes <= 2 * one);
        cache.evict(0);
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.is_empty());
        assert!(
            weak.upgrade().is_some(),
            "current frame can finish after cache eviction"
        );
        drop(owned);
        assert!(weak.upgrade().is_none());
        cache.insert(key("d"), value(), 0);
        cache.insert(key("e"), value(), 1);
        assert!(cache.entries.is_empty());
    }
    #[test]
    fn painted_viewport_protects_all_visible_kinds_beyond_three_nodes() {
        use crate::presentation::{BlockKind, PresentationBlock, PresentationKind};
        use ratatui::{Terminal, backend::TestBackend};
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("inactive".into());
        history(&mut ui, "inactive", &"old ".repeat(4096));
        let inactive = ui.active.clone();
        ui.select_thread("visible".into());
        let nodes = (0..24)
            .map(|index| {
                let mut value = node(&format!("visible-{index}"), &format!("VISIBLE{index:02}"));
                value.presentation.kind = match index % 3 {
                    0 => PresentationKind::Assistant,
                    1 => PresentationKind::ToolResult,
                    _ => PresentationKind::Event,
                };
                value.presentation.blocks.push(PresentationBlock {
                    kind: BlockKind::Prose,
                    text: value.text.clone(),
                    ..Default::default()
                });
                if index % 3 == 2 {
                    value.presentation.event_class = crate::presentation::EventClass::Attention;
                }
                value
            })
            .collect();
        let generation = ui.view().generation;
        ui.apply(UiUpdate::History {
            thread_id: "visible".into(),
            generation,
            nodes,
            pending: Default::default(),
            read_revision: 1,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 1,
            total_nodes: 24,
        });
        let mut terminal = Terminal::new(TestBackend::new(90, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        let painted = ui.painted_body_nodes.as_ref().unwrap().2.clone();
        assert!(
            painted.len() > 3,
            "fixture must paint beyond the old working set"
        );
        assert!(painted.len() <= 128);
        ui.config.cache.body_bytes = 0;
        ui.trim_bodies();
        for id in &painted {
            let value = ui
                .view()
                .nodes()
                .iter()
                .find(|node| &node.node_id == id)
                .unwrap();
            assert!(!value.presentation.body_evicted, "painted body lost: {id}");
            assert!(!value.text.is_empty(), "painted source lost: {id}");
        }
        assert!(!ui.views.contains_key(&inactive));
        // This is a viewport lease, never a growing Turn lease.
        ui.remember_painted_bodies(&BTreeSet::from([0]));
        assert_eq!(ui.painted_body_nodes.as_ref().unwrap().2.len(), 1);
        ui.view_mut().generation += 1;
        ui.retained_working_node_ids();
        assert!(ui.painted_body_nodes.is_none());
    }
    #[test]
    fn evicted_empty_tool_and_event_windows_reload_without_prose_blocks() {
        use crate::presentation::{BlockKind, PresentationBlock, PresentationKind};
        let mut config = Config::default();
        config.ui.language = crate::config::UiLanguage::Ja;
        let mut ui = UiState::new(&config, std::env::temp_dir());
        ui.select_thread("t".into());
        let generation = ui.view().generation;
        let mut original = vec![];
        for (id, kind) in [
            ("tool", PresentationKind::ToolResult),
            ("event", PresentationKind::Event),
        ] {
            let mut value = node(id, "");
            value.presentation.kind = kind;
            value.presentation.read_revision = 7;
            value.presentation.blocks.push(PresentationBlock {
                kind: BlockKind::ToolResult,
                text: format!("restored {id}"),
                ..Default::default()
            });
            original.push(value);
        }
        ui.apply(UiUpdate::History {
            thread_id: "t".into(),
            generation,
            nodes: original.clone(),
            pending: Default::default(),
            read_revision: 7,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 1,
            total_nodes: 2,
        });
        ui.take_deferred_actions();
        for (index, original_node) in original.iter().enumerate().take(2) {
            ui.view_mut().evict_node_body(index);
            let value = &ui.view().nodes()[index];
            assert!(value.presentation.body_evicted);
            assert_eq!(value.presentation.read_revision, 7);
            assert_eq!(value.presentation.kind, original_node.presentation.kind);
        }
        let layout = ui.history_layout(80, 20);
        assert!(
            layout.text.contains("本文未キャッシュ"),
            "all evicted kinds need a visible placeholder"
        );
        let preflight = RenderPreflight::new(ui.view());
        ui.prepare_visible_render_width(80, &BTreeSet::from([0, 1]), preflight);
        let requests = ui
            .take_deferred_actions()
            .into_iter()
            .filter_map(|action| match action {
                UiAction::LoadNodeWindow { node_id, .. } => Some(node_id),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(requests, BTreeSet::from(["event".into(), "tool".into()]));
        assert!(ui.render_pending.len() <= 3);
        let view_revision = ui.view().navigation.view_revision;
        for mut value in original {
            value.presentation.read_revision = 8;
            ui.apply(UiUpdate::NodeWindow {
                thread_id: "t".into(),
                generation,
                view_revision,
                node: value,
            });
        }
        assert!(
            ui.view()
                .nodes()
                .iter()
                .all(|node| !node.presentation.body_evicted)
        );
        assert!(!ui.history_layout(80, 20).text.contains("本文未キャッシュ"));
    }
    #[tokio::test]
    async fn inactive_view_lru_retains_scroll_until_evicted_then_restores_owner_state() {
        use crate::protocol::{DraftGetArgs, DraftSaveArgs, DraftState, ThreadGetArgs};
        let (root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        owner
            .db
            .call(|db| {
                let tx = db.transaction()?;
                for (thread, node) in [("thread", "older-node"), ("independent", "recent-node")] {
                    crate::history::append_node(
                        &tx,
                        thread,
                        node,
                        None,
                        "user",
                        &serde_json::json!({"role":"user","content":"saved reading node"}),
                        "2026-01-01T00:00:00Z",
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap();

        async fn load(
            ui: &mut UiState,
            data_dir: &std::path::Path,
            thread: &str,
            actions: &[UiAction],
        ) {
            let Some(UiAction::SelectThread {
                generation,
                view_revision,
                known_view: None,
                ..
            }) = actions.last()
            else {
                panic!("{thread}: expected owner restore");
            };
            let read = |command| crate::ipc::call(data_dir, command, None, None);
            let state: DraftState = serde_json::from_value(
                read(Command::DraftGet(DraftGetArgs {
                    thread_id: Some(thread.into()),
                    operation_id: None,
                }))
                .await
                .unwrap()
                .result
                .unwrap(),
            )
            .unwrap();
            let details = serde_json::from_value(
                read(Command::ThreadGet(ThreadGetArgs {
                    thread_id: Some(thread.into()),
                    display: false,
                }))
                .await
                .unwrap()
                .result
                .unwrap(),
            )
            .unwrap();
            ui.apply(UiUpdate::Thread {
                generation: *generation,
                details,
                draft: state.draft,
            });
            if let Some(view) = state.view {
                ui.apply(UiUpdate::ViewState {
                    thread_id: thread.into(),
                    generation: *generation,
                    view_revision: *view_revision,
                    anchor: view.anchor,
                    follow: view.follow_tail,
                });
            }
        }

        let data_dir = &owner.loaded.data_dir;
        let mut ui = UiState::new(&Config::default(), root.path().into());
        let older_text = "older ".repeat(29 * 1024);
        let recent_text = "newer ".repeat(29 * 1024);
        let older = ViewAnchor {
            node_id: Some("older-node".into()),
            char_offset: 4,
        };
        let recent = ViewAnchor {
            node_id: Some("recent-node".into()),
            char_offset: 5,
        };
        for (thread, text, anchor) in [
            ("thread", &older_text, &older),
            ("independent", &recent_text, &recent),
        ] {
            let actions = ui.select_thread(thread.into());
            load(&mut ui, data_dir, thread, &actions).await;
            ui.insert(text, false);
            ui.view_mut().navigation.select_reading();
            ui.view_mut().navigation.anchor = anchor.clone();
            let draft = ui.view().draft.clone();
            let saved = crate::ipc::call(
                data_dir,
                Command::DraftSave(DraftSaveArgs {
                    thread_id: thread.into(),
                    draft: Box::new(draft.clone()),
                    expected_source_message: None,
                    expected_thread_revision: None,
                    anchor: anchor.clone(),
                    follow_tail: false,
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(saved.ok, "{:?}", saved.error);
            let saved: crate::protocol::DraftSaveResult =
                serde_json::from_value(saved.result.unwrap()).unwrap();
            assert!(saved.accepted);
            assert_eq!(saved.anchor_refusal, None);
            ui.apply(UiUpdate::DraftViewSaved {
                thread_id: thread.into(),
                draft_id: draft.draft_id,
                revision: draft.revision,
                cursor: draft.cursor,
                anchor: anchor.clone(),
                follow: false,
                anchor_refusal: None,
            });
        }
        ui.select_thread("thread".into());
        assert_eq!(ui.view().draft.text, older_text);
        assert_eq!(ui.view().navigation.anchor, older);
        assert!(!ui.view().navigation.follow());
        ui.select_thread("independent".into());
        assert_eq!(ui.view().draft.text, recent_text);
        assert_eq!(ui.view().navigation.anchor, recent);
        ui.new_chat();
        ui.config.cache.body_bytes = 256 * 1024;
        ui.trim_bodies();

        ui.select_thread("independent".into());
        assert_eq!(ui.view().draft.text, recent_text);
        assert_eq!(ui.view().navigation.anchor, recent);
        assert!(!ui.view().navigation.follow());
        let actions = ui.select_thread("thread".into());
        assert!(ui.view().draft.text.is_empty());
        load(&mut ui, data_dir, "thread", &actions).await;
        assert_eq!(ui.view().draft.text, older_text);
        assert_eq!(ui.view().navigation.anchor, older);
        assert!(!ui.view().navigation.follow());
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[test]
    fn empty_new_chats_age_out_without_losing_a_threadless_draft() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.insert("unsaved local input", false);
        let pending = ui.active.clone();
        ui.new_chat();
        let empty = ui.active.clone();
        ui.config.cache.body_bytes = 0;
        ui.new_chat();
        assert!(!ui.views.contains_key(&empty));
        assert_eq!(ui.views[&pending].draft.text, "unsaved local input");
    }
    #[test]
    fn pinned_input_consumes_body_budget_without_becoming_an_eviction_candidate() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("cached".into());
        let cached = ui.active.clone();
        ui.select_thread("pinned".into());
        let pinned = ui.active.clone();
        let text = "input ".repeat(64 * 1024);
        ui.insert(&text, false);
        ui.select_thread("current".into());
        assert!(ui.views.contains_key(&cached));
        ui.config.cache.body_bytes = 256 * 1024;
        ui.trim_bodies();
        assert!(!ui.views.contains_key(&cached));
        assert_eq!(ui.views[&pinned].draft.text, text);
    }
    #[test]
    fn refused_anchor_does_not_settle_a_later_navigation_snapshot() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        ui.insert("durable input", false);
        let key = ui.active.clone();
        let draft = ui.view().draft.clone();
        let a = ViewAnchor {
            node_id: Some("expired-a".into()),
            char_offset: 0,
        };
        let b = ViewAnchor {
            node_id: Some("selected-b".into()),
            char_offset: 4,
        };
        let saved = |anchor, anchor_refusal| UiUpdate::DraftViewSaved {
            thread_id: "old".into(),
            draft_id: draft.draft_id.clone(),
            revision: draft.revision,
            cursor: draft.cursor,
            anchor,
            follow: false,
            anchor_refusal,
        };
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = a.clone();
        let attempted = ui.save_requests().pop().expect("snapshot A");
        assert!(matches!(attempted.action, UiAction::SaveDraft { anchor, .. } if anchor == a));
        ui.view_mut().navigation.anchor = b.clone();
        ui.config.cache.body_bytes = 0;
        ui.select_thread("other".into());
        ui.apply(saved(
            a,
            Some(crate::protocol::DraftAnchorRefusal::CursorExpired),
        ));
        assert_eq!(ui.views[&key].navigation.anchor, b);
        ui.apply(saved(b, None));
        assert!(!ui.views.contains_key(&key));
    }

    #[test]
    fn inactive_unknown_send_and_unconfirmed_save_pin_the_view() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        ui.insert("exact unsent text", false);
        let old = ui.active.clone();
        let draft = ui.view().draft.clone();
        let anchor = ui.view().navigation.anchor.clone();
        let follow = ui.view().navigation.follow();
        ui.view_mut().pending.insert(
            draft.revision,
            PendingSend {
                snapshot: draft.clone(),
                status: ReceiptStatus::Unknown,
                operation_id: Some("exact-op".into()),
                message: None,
                source_node_id: None,
                cleared_draft: None,
                restored_revision: None,
                send: None,
            },
        );
        ui.config.cache.body_bytes = 0;
        ui.select_thread("other".into());
        assert_eq!(ui.views[&old].draft.text, "exact unsent text");
        ui.apply(UiUpdate::DraftViewSaved {
            thread_id: "old".into(),
            draft_id: draft.draft_id.clone(),
            revision: draft.revision,
            cursor: draft.cursor,
            anchor,
            follow,
            anchor_refusal: Some(crate::protocol::DraftAnchorRefusal::CursorExpired),
        });
        assert!(
            ui.views.contains_key(&old),
            "an owner save cannot unpin an unknown send"
        );
        ui.apply(UiUpdate::Receipt {
            draft_id: draft.draft_id,
            revision: draft.revision,
            thread_id: None,
            status: ReceiptStatus::Failed,
            message: Some("not adopted".into()),
        });
        assert!(
            !ui.views.contains_key(&old),
            "the resolved send no longer pins the saved view"
        );
    }
    #[test]
    fn projection_work_and_row_metadata_are_bounded_independently_of_retained_history() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        *ui.view_mut().nodes_mut_for_test() = (0..32)
            .map(|i| node(&format!("n{i}"), &"word ".repeat(12_800)))
            .collect();
        ui.view_mut().total_nodes = 32;
        let layout = ui.history_layout(80, 20);
        let indexes = layout
            .sources
            .iter()
            .map(|r| r.node)
            .collect::<BTreeSet<_>>();
        assert!(indexes.len() <= 3);
        assert!(
            indexes
                .iter()
                .map(|i| ui.view().nodes()[*i].text.len())
                .sum::<usize>()
                <= 192 * 1024
        );
        assert!(
            layout.sources.capacity() * std::mem::size_of::<presentation::RowSource>()
                <= ui.layout_cache.bytes
        );
        let weak = Arc::downgrade(&layout);
        ui.layout_cache.evict(0);
        drop(layout);
        assert!(
            weak.upgrade().is_none(),
            "row maps share the evicted layout's lifetime"
        );
    }

    #[test]
    fn row_scrolling_across_short_nodes_reuses_a_stable_projection_focus() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        *ui.view_mut().nodes_mut_for_test() = (0..20)
            .map(|i| node(&format!("n{i}"), &format!("row {i}")))
            .collect();
        ui.view_mut().total_nodes = 20;
        let first = ui.history_layout(20, 8);
        ui.project_viewport(&first, 20, 8);
        assert!(ui.scroll(-3).is_empty());
        let next = ui.history_layout(20, 8);
        assert!(Arc::ptr_eq(&first, &next));
        assert_ne!(ui.view().navigation.anchor.node_id.as_deref(), Some("n19"));
        assert_eq!(ui.view().navigation.scroll.focus.as_deref(), Some("n19"));
    }
    #[test]
    fn pending_wheel_reply_at_coalesced_event_tail_finishes_without_nested_scroll() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("t".into());
        let mut first = node("event-0", "context changed");
        first.presentation.kind = crate::presentation::PresentationKind::Event;
        first.presentation.title = "状態変更 | AGENTS更新".into();
        let mut second = first.clone();
        second.node_id = "event-1".into();
        ui.apply(UiUpdate::History {
            pending: Default::default(),
            read_revision: 0,
            thread_id: "t".into(),
            generation: ui.view().generation,
            nodes: vec![first, second.clone()],
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 1,
            total_nodes: 2,
        });
        let layout = ui.history_layout(80, 16);
        ui.project_viewport(&layout, 80, 16);
        assert_eq!(layout.sources.last().unwrap().node, 0);
        assert_eq!(layout.sources.last().unwrap().covered_end, 2);
        let generation = ui.view().generation;
        let view_revision = ui.view().navigation.view_revision;
        let view = ui.active_view_mut();
        view.navigation.set_loading(true);
        view.navigation.seed_pending(3);
        view.navigation
            .set_request(Some((view_revision, Some(second.node_id.clone()))));
        ui.apply(UiUpdate::NodeWindow {
            thread_id: "t".into(),
            generation,
            view_revision,
            node: second,
        });
        assert!(!ui.view().navigation.is_loading());
        assert!(ui.view().navigation.follow());
        assert_eq!(ui.view().navigation.pending(), 0);
        assert!(ui.view().navigation.request().is_none());
        assert!(ui.take_deferred_actions().is_empty());
    }
}

#[cfg(test)]
mod recovery_context_tests {
    use super::*;
    #[test]
    fn past_management_reference_does_not_change_current_recovery_or_normal_operation_context() {
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/tmp"));
        ui.select_thread("current-thread".into());
        ui.view_mut().run_id = Some("stale-view-run".into());
        ui.apply(UiUpdate::Activity {
            thread_id: "current-thread".into(),
            generation: ui.view().generation,
            epoch: 1,
            observed_at: Instant::now(),
            snapshot: activity::ActivitySnapshot {
                run_id: Some("current-run".into()),
                turn_id: Some("current-turn".into()),
                phase: activity::ActivityPhase::Recovery,
                ..Default::default()
            },
        });
        ui.apply(UiUpdate::StructuredManagement {
            work_status: false,
            request_id: 1,
            title: "古い照会結果".into(),
            omitted: false,
            fields: vec![PresentationField {
                value_omitted: false,
                omission: None,
                display: None,
                key: "/run_id".into(),
                label: "Run ID".into(),
                value: "past-run".into(),
            }],
        });
        let current = ui.operation_context(false);
        assert_eq!(current.thread, "current-thread");
        assert_eq!(current.run, "current-run");
        let reference = ui.operation_context(true);
        assert_eq!(reference.run, "past-run");
        assert_eq!(reference.current_run, "current-run");
        ui.apply(UiUpdate::Activity {
            thread_id: "current-thread".into(),
            generation: ui.view().generation,
            epoch: 2,
            observed_at: Instant::now(),
            snapshot: activity::ActivitySnapshot::default(),
        });
        assert!(ui.operation_context(false).current_run.is_empty());
        assert!(ui.operation_context(true).current_run.is_empty());
        ui.management_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(ui.management.structured().is_none());
    }
}

#[cfg(test)]
mod tool_refresh_tests {
    use super::*;
    fn tool(state: &str) -> UiNode {
        let payload = serde_json::json!({"output":[{"type":"function_call","name":"shell","call_id":"call","arguments":"{\"command\":\"tail -f /dev/null\"}"}]});
        let text = crate::history::text_of_payload(&payload);
        let mut node = UiNode {
            node_id: "call-node".into(),
            role: "assistant".into(),
            text: text.clone(),
            base_char_offset: 500,
            total_chars: 1000,
            reasoning_ranges: vec![],
            presentation: crate::presentation::project("assistant_response", &payload, &text, 0),
        };
        node.presentation.blocks[0].source_start = 500;
        node.presentation.blocks[0].source_end = 500 + text.chars().count();
        node.presentation.blocks[0]
            .tool
            .as_mut()
            .unwrap()
            .current_state = Some(state.into());
        node.presentation.blocks[0]
            .tool
            .as_mut()
            .unwrap()
            .current_exit_code = match state {
            "exited" => Some(7),
            "stopped" => Some(0),
            _ => None,
        };
        node
    }
    fn history(ui: &mut UiState, nodes: Vec<UiNode>) {
        ui.apply(UiUpdate::History {
            pending: Default::default(),
            read_revision: 0,
            thread_id: "t".into(),
            generation: ui.view().generation,
            nodes,
            before_cursor: None,
            append: false,
            first_ordinal: 50,
            selection_revision: 0,
            total_nodes: 60,
        });
    }
    fn details() -> ThreadDetails {
        ThreadDetails {
            display_coverage: None,
            instruction_sources: None,
            instruction_warnings: Vec::new(),
            archived_at: None,
            tags: Vec::new(),
            auto_compact_at: None,
            effective_auto_compact_at: None,
            auto_compact_target_percent: None,
            summary_max_chars: None,
            max_tokens: None,
            spill: None,
            effective_spill: true,
            effective_auto_compact_target_percent: None,
            effective_summary_max_chars: None,
            effective_max_tokens: None,
            pending_replies: Default::default(),
            last_end_message: None,
            last_input: None,
            last_compaction: None,
            summarizing: false,
            activity: None,
            thread_id: "t".into(),
            title: "paired header".into(),
            cwd: "/".into(),
            agents_path: "/AGENTS.md".into(),
            connection: "p".into(),
            model: "m".into(),
            effort: None,
            parent_thread_id: None,
            run_id: None,
            turn_id: None,
            shells_count: 0,
            recovery_reason: None,
            parent_change: None,
            context: None,
            context_usage: None,
        }
    }
    fn frame(ui: &UiState, read_revision: u64, facts: Option<ToolObservation>) -> UiUpdate {
        UiUpdate::CurrentView {
            generation: ui.view().generation,
            details: details(),
            context_usage: Default::default(),
            history: Box::new(UiUpdate::History {
                thread_id: "t".into(),
                generation: ui.view().generation,
                nodes: vec![],
                pending: Default::default(),
                read_revision,
                before_cursor: None,
                append: false,
                first_ordinal: 50,
                selection_revision: 0,
                total_nodes: 60,
            }),
            received: None,
            tool_facts: facts,
            committed: vec![],
        }
    }
    fn paused() -> UiState {
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
        ui.select_thread("t".into());
        *ui.view_mut().nodes_mut_for_test() = vec![tool("running_current")];
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("call-node".into()),
            char_offset: 505,
        };
        ui
    }
    fn observation(ui: &mut UiState) -> ToolObservation {
        let actions = ui.take_deferred_actions();
        let [
            UiAction::RefreshTools {
                revision,
                view_revision,
                nodes,
                ..
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}")
        };
        ToolObservation {
            revision: *revision,
            view_revision: *view_revision,
            nodes: nodes.clone(),
        }
    }
    #[test]
    fn saved_window_retires_an_anchored_preview_only_after_eligible_install() {
        let (send, receive) = crate::frontend::test_outbox();
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
        ui.select_thread("t".into());
        let generation = ui.view().generation;
        let thread_id = "t".to_owned();
        let ack = Arc::new(tokio::sync::Notify::new());
        let frame = || UiUpdate::Stream {
            thread_id: thread_id.clone(),
            generation,
            node_id: "preview".into(),
            role: "assistant".into(),
            text: "one chunk".into(),
            base_char_offset: 0,
            total_chars: 9,
            reasoning_ranges: vec![],
            presentation: NodePresentation {
                preview_source: Some(crate::presentation::PreviewSource {
                    input_through_node_id: None,
                }),
                ..Default::default()
            },
            ack: Some(ack.clone()),
        };
        send(frame());
        ui.apply(receive());
        assert_eq!(ui.view().nodes()[0].text, "one chunk");
        let anchor = ViewAnchor {
            node_id: Some("preview".into()),
            char_offset: 2,
        };
        ui.view_mut().on_view_state(anchor.clone(), false);
        let superseded = ui.view().navigation.view_revision;
        ui.view_mut().navigation.on_event(NavEvent::ScrollInitiated);
        let current = ui.view().navigation.view_revision;
        assert_ne!(current, superseded);
        let saved_anchor = ViewAnchor {
            node_id: Some("saved".into()),
            char_offset: 1,
        };
        let window = |view_revision, read_revision, id: &str| UiUpdate::HistoryWindow {
            thread_id: thread_id.clone(),
            generation,
            view_revision,
            nodes: vec![UiNode {
                node_id: id.into(),
                role: "assistant".into(),
                text: "saved answer".into(),
                total_chars: 12,
                ..Default::default()
            }],
            read_revision,
            selection_revision: read_revision,
            total_nodes: 1,
            first_ordinal: 0,
            pending: Default::default(),
            anchor: saved_anchor.clone(),
        };
        send(window(superseded, 4, "superseded"));
        ui.apply(receive());
        assert_eq!(ui.view().navigation.anchor, anchor);
        assert_eq!(ui.view().nodes()[0].node_id, "preview");
        assert_eq!(ui.view().delivery_read_revision, 0);
        assert!(ui.take_deferred_actions().is_empty());
        send(window(current, 3, "saved"));
        send(frame()); // An already rendered old frame arrives after the new window.
        ui.apply(receive());
        assert_eq!(ui.view().navigation.anchor, saved_anchor);
        assert_eq!(ui.view().navigation.view_revision, current);
        assert_eq!(
            ui.view()
                .nodes()
                .iter()
                .map(|node| node.node_id.as_str())
                .collect::<Vec<_>>(),
            ["saved"]
        );
        assert!(
            ui.take_deferred_actions().is_empty(),
            "viewport replacement needs no second read"
        );
        ui.apply(receive());
        assert_eq!(
            ui.view().nodes().len(),
            1,
            "late frame cannot restore the retired preview"
        );
    }

    #[test]
    fn new_preview_before_matching_saved_tail_adopts_without_a_second_frame() {
        for ended in [false, true] {
            let (send, receive) = crate::frontend::test_outbox();
            let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
            ui.select_thread("t".into());
            let generation = ui.view().generation;
            let ui_revision = ui.view().navigation.view_revision;
            let window = |revision, id: &str| UiUpdate::HistoryWindow {
                thread_id: "t".into(),
                generation,
                view_revision: ui_revision,
                nodes: vec![UiNode {
                    node_id: id.into(),
                    role: "user".into(),
                    text: "saved input".into(),
                    total_chars: 11,
                    ..Default::default()
                }],
                read_revision: revision,
                selection_revision: revision,
                total_nodes: 1,
                first_ordinal: 0,
                pending: Default::default(),
                anchor: ViewAnchor::default(),
            };
            send(window(1, "old"));
            ui.apply(receive());
            send(UiUpdate::Stream {
                thread_id: "t".into(),
                generation,
                node_id: "attempt".into(),
                role: "assistant".into(),
                text: "only chunk".into(),
                base_char_offset: 0,
                total_chars: 10,
                reasoning_ranges: vec![],
                presentation: NodePresentation {
                    preview_source: Some(crate::presentation::PreviewSource {
                        input_through_node_id: Some("new".into()),
                    }),
                    ..Default::default()
                },
                ack: Some(Arc::new(tokio::sync::Notify::new())),
            });
            ui.apply(receive());
            assert_eq!(ui.view().nodes().len(), 1);
            if ended {
                send(UiUpdate::PreviewEnded {
                    thread_id: "t".into(),
                    generation,
                    attempts: vec!["attempt".into()],
                });
                ui.apply(receive());
            }
            send(window(2, "new"));
            ui.apply(receive());
            let texts = ui
                .view()
                .nodes()
                .iter()
                .map(|node| node.text.as_str())
                .collect::<Vec<_>>();
            if ended {
                assert_eq!(texts, ["saved input"]);
            } else {
                assert_eq!(texts, ["saved input", "only chunk"]);
            }
            assert!(ui.take_deferred_actions().is_empty());
        }
    }

    #[test]
    fn saved_tail_notices_skip_baseline_and_repeated_reads() {
        saved_notices(false);
    }

    #[test]
    fn saved_window_first_notifies_once() {
        saved_notices(true);
    }

    fn saved_notices(window_first: bool) {
        use crate::presentation::{BlockKind, PresentationBlock, ToolPresentation, ToolReasonKind};
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
        ui.select_thread("t".into());
        let cancelled = |id: &str| UiNode {
            node_id: id.into(),
            role: "tool".into(),
            presentation: NodePresentation {
                blocks: vec![PresentationBlock {
                    kind: BlockKind::ToolResult,
                    tool: Some(ToolPresentation {
                        call_id: id.into(),
                        status: "cancelled".into(),
                        reason: "Saved cancellation".into(),
                        reason_kind: ToolReasonKind::RunStopped,
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let tail = |ui: &UiState, revision, total| {
            let mut update = frame(ui, revision, None);
            if let UiUpdate::CurrentView {
                history, details, ..
            } = &mut update
                && let UiUpdate::History {
                    nodes,
                    total_nodes,
                    first_ordinal,
                    selection_revision,
                    ..
                } = history.as_mut()
            {
                details.turn_id = Some("turn".into());
                *first_ordinal = 0;
                *selection_revision = total;
                *total_nodes = total;
                nodes.push(cancelled("old"));
                if total > 1 {
                    nodes.push(cancelled("new"));
                }
            }
            update
        };
        ui.apply(tail(&ui, 1, 1));
        assert!(
            ui.view().operation_notice.is_none(),
            "baseline is history, not a notice"
        );
        if window_first {
            let view = ui.view();
            ui.apply(UiUpdate::HistoryWindow {
                thread_id: "t".into(),
                generation: view.generation,
                view_revision: view.navigation.view_revision,
                nodes: vec![cancelled("old"), cancelled("new")],
                pending: Default::default(),
                read_revision: 2,
                first_ordinal: 0,
                selection_revision: 2,
                total_nodes: 2,
                anchor: view.navigation.anchor.clone(),
            });
        } else {
            ui.apply(tail(&ui, 2, 2));
        }
        assert!(
            ui.view().operation_notice.is_some(),
            "new saved cancellation should notify"
        );
        assert!(ui.view().nodes().iter().any(|node| node.node_id == "new"));
        ui.view_mut().clear_operation_notice();
        ui.apply(tail(&ui, 3, 2));
        assert!(
            ui.view().operation_notice.is_none(),
            "reread must not replay the notice"
        );
    }

    #[test]
    fn saved_path_rewrite_is_a_notice_baseline_even_when_old_results_move() {
        use crate::presentation::{BlockKind, PresentationBlock, ToolPresentation};
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
        ui.select_thread("t".into());
        let result = |id: &str| UiNode {
            node_id: id.into(),
            role: "tool".into(),
            presentation: NodePresentation {
                blocks: vec![PresentationBlock {
                    kind: BlockKind::ToolResult,
                    tool: Some(ToolPresentation {
                        call_id: id.into(),
                        status: "cancelled".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let adopt = |ui: &mut UiState, revision, nodes: Vec<UiNode>| {
            ui.apply(UiUpdate::History {
                thread_id: "t".into(),
                generation: ui.view().generation,
                total_nodes: nodes.len() as u64,
                nodes,
                pending: Default::default(),
                read_revision: revision,
                before_cursor: None,
                append: false,
                first_ordinal: 0,
                selection_revision: revision,
            });
        };
        adopt(&mut ui, 1, vec![result("old")]);
        adopt(&mut ui, 2, vec![result("inserted"), result("old")]);
        assert!(
            ui.view().operation_notice.is_none(),
            "new positions on a replaced path are a baseline"
        );
        adopt(
            &mut ui,
            3,
            vec![result("inserted"), result("old"), result("appended")],
        );
        assert!(
            ui.view().operation_notice.is_some(),
            "append on the replacement path still notifies"
        );
    }

    #[test]
    fn paired_paused_facts_converge_without_secondary_read_and_keep_source_window() {
        let mut ui = paused();
        let mut observed = observation(&mut ui);
        observed.nodes = vec![tool("exited")];
        let anchor = ui.view().navigation.anchor.clone();
        let original = ui.view().nodes()[0].clone();
        ui.apply(frame(&ui, 10, Some(observed.clone())));
        assert_eq!(ui.view().title, "paired header");
        assert_eq!(ui.view().nodes()[0].text, original.text);
        assert_eq!(ui.view().nodes()[0].base_char_offset, 500);
        assert_eq!(
            ui.view().nodes()[0].presentation.blocks[0].source_start,
            500
        );
        assert_eq!(ui.view().navigation.anchor, anchor);
        assert_eq!(
            ui.view().nodes()[0].presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .current_state
                .as_deref(),
            Some("exited")
        );
        assert!(ui.view().tool_refresh.is_none());
        for _ in 0..5 {
            assert!(ui.take_deferred_actions().is_empty());
            ui.apply(frame(&ui, 10, Some(observed.clone())));
        }
        assert!(ui.take_deferred_actions().is_empty());
    }
    #[test]
    fn context_usage_changes_only_with_an_adopted_snapshot_and_never_on_the_clock() {
        let mut ui = paused();
        let with = |ui: &UiState, input| {
            let mut update = frame(ui, 10, None);
            if let UiUpdate::CurrentView { context_usage, .. } = &mut update {
                *context_usage = ContextUsage {
                    input_tokens: Some(input),
                    cached_tokens: Some(1),
                    output_tokens: Some(2),
                };
            }
            update
        };
        ui.apply(with(&ui, 100));
        assert_eq!(ui.view().context_usage.input_tokens, Some(100));
        // The same adopted usage in later snapshots is not a context change.
        let mut redraws = 0;
        for _ in 0..5 {
            ui.dirty = false;
            ui.apply(with(&ui, 100));
            ui.dirty = false;
            let base = Instant::now();
            for second in 1..=10 {
                ui.animation_tick(base + Duration::from_secs(second));
            }
            // Idle clock ticks never invalidate the screen for the context bar.
            redraws += usize::from(ui.dirty);
        }
        assert_eq!(redraws, 0);
        ui.dirty = false;
        ui.apply(with(&ui, 150));
        assert!(ui.dirty);
        assert_eq!(ui.view().context_usage.input_tokens, Some(150));
    }
    #[test]
    fn stale_initial_context_waits_for_a_new_adoptable_observation() {
        let mut ui = paused();
        ui.view_mut().delivery_read_revision = 2;
        let usage = ContextUsage {
            input_tokens: Some(159534),
            cached_tokens: Some(103424),
            output_tokens: None,
        };
        let snapshot = |ui: &UiState, revision| {
            let mut update = frame(ui, revision, None);
            if let UiUpdate::CurrentView { context_usage, .. } = &mut update {
                *context_usage = usage;
            }
            update
        };
        // A startup tick's older snapshot may arrive after the initial page.
        ui.apply(snapshot(&ui, 1));
        assert_eq!(ui.view().context_usage, ContextUsage::default());
        assert_eq!(ui.view().delivery_read_revision, 2);
        // Repainting alone cannot make stale saved usage authoritative.
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(180, 40)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui)).unwrap();
        assert_eq!(ui.view().context_usage, ContextUsage::default());
        ui.apply(snapshot(&ui, 3));
        assert_eq!(ui.view().context_usage, usage);
        assert_eq!(ui.view().delivery_read_revision, 3);
    }
    #[tokio::test]
    async fn paired_history_preserves_shrink_and_stale_diagnostics_with_one_retention_pass() {
        let root = tempfile::tempdir().unwrap();
        let diagnostics = crate::diagnostics::Diagnostics::start(
            root.path().into(),
            crate::config::Logging::default(),
        );
        let mut ui = paused();
        ui.view_mut().navigation.request_tail();
        ui.set_diagnostics(diagnostics.clone());
        let before = ui.retention_passes;
        ui.apply(frame(&ui, 10, None));
        assert!(ui.view().nodes().is_empty());
        assert_eq!(ui.retention_passes, before + 1);
        ui.apply(frame(&ui, 9, None));
        assert_eq!(
            ui.retention_passes,
            before + 1,
            "stale frame performs no retention"
        );
        diagnostics.shutdown().await;
        let body = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
        let records = body
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|record| record["event"] == "ui_history")
            .collect::<Vec<_>>();
        assert_eq!(
            records.len(),
            2,
            "one shrink and one stale observation: {body}"
        );
        assert_eq!(records[0]["ui_history"]["reason"], "window_applied");
        assert_eq!(records[0]["ui_history"]["before_nodes"], 1);
        assert_eq!(records[0]["ui_history"]["after_nodes"], 0);
        assert_eq!(records[0]["ids"]["thread_id"], "t");
        assert_eq!(records[1]["ui_history"]["reason"], "stale_window");
        assert_eq!(records[1]["ui_history"]["read_revision"], 9);
        assert!(
            !body.contains("tail -f /dev/null"),
            "source content must never enter history traces"
        );
    }
    #[test]
    fn paired_history_keeps_saved_sender_projection_with_header_update() {
        let mut ui = paused();
        let mut user = UiNode {
            node_id: "saved-user".into(),
            role: "user".into(),
            text: "saved request".into(),
            total_chars: 13,
            ..Default::default()
        };
        user.presentation.kind = crate::presentation::PresentationKind::User;
        user.presentation.input_source = crate::presentation::InputSource::OtherModel;
        user.presentation.created_at = Some("2026-10-31T00:00:00Z".into());
        user.presentation.read_revision = 12;
        ui.view_mut().navigation.request_tail();
        let mut update = frame(&ui, 12, None);
        if let UiUpdate::CurrentView { history, .. } = &mut update
            && let UiUpdate::History { nodes, .. } = history.as_mut()
        {
            *nodes = vec![user];
        }
        ui.apply(update);
        assert_eq!(ui.view().title, "paired header");
        let saved = &ui.view().nodes()[0];
        assert_eq!(
            saved.presentation.input_source,
            crate::presentation::InputSource::OtherModel
        );
        assert_eq!(
            saved.presentation.created_at.as_deref(),
            Some("2026-10-31T00:00:00Z")
        );
        assert_eq!(saved.text, "saved request");
    }
    #[test]
    fn stale_frame_retires_read_slot_and_cannot_regress_header_or_facts() {
        let mut ui = paused();
        let observed = observation(&mut ui);
        ui.view_mut().delivery_read_revision = 20;
        let title = ui.view().title.clone();
        ui.apply(frame(&ui, 10, Some(observed)));
        assert_eq!(ui.view().title, title);
        assert!(ui.view().tool_refresh.is_none());
        let next = observation(&mut ui);
        assert!(next.revision > 1);
        ui.apply(frame(&ui, 21, Some(next)));
        assert!(ui.take_deferred_actions().is_empty());
    }
    #[test]
    fn malformed_paired_child_does_not_partially_apply_header_or_history() {
        let mut ui = paused();
        let mut update = frame(&ui, 10, None);
        if let UiUpdate::CurrentView { received, .. } = &mut update {
            *received = Some(Box::new(UiUpdate::Status {
                thread_id: None,
                text: "wrong child".into(),
            }));
        }
        let title = ui.view().title.clone();
        ui.apply(update);
        assert_eq!(ui.view().title, title);
        assert_eq!(ui.view().delivery_read_revision, 0);
    }
    #[test]
    fn follow_and_thread_switch_clear_saved_observation_once() {
        let mut ui = paused();
        let _ = observation(&mut ui);
        ui.view_mut().navigation.request_tail();
        assert!(
            matches!(ui.take_deferred_actions().as_slice(),[UiAction::ClearToolObservation {thread_id,..}] if thread_id=="t")
        );
        assert!(ui.take_deferred_actions().is_empty());
        ui.view_mut().navigation.select_reading();
        let _ = observation(&mut ui);
        ui.select_thread("other".into());
        assert!(
            matches!(ui.take_deferred_actions().as_slice(),[UiAction::ClearToolObservation {thread_id,..}] if thread_id=="t")
        );
        assert!(ui.take_deferred_actions().is_empty());
    }

    #[test]
    fn pinned_tool_changes_only_metadata_and_refresh_requests_coalesce_without_source_loss() {
        let mut ui = UiState::new(&Config::default(), PathBuf::from("/"));
        ui.select_thread("t".into());
        let original = tool("background_current");
        let view = ui.view_mut();
        *view.nodes_mut_for_test() = vec![original.clone()];
        view.navigation.select_reading();
        view.navigation.anchor = ViewAnchor {
            node_id: Some("call-node".into()),
            char_offset: 505,
        };
        let anchor = ui.view().navigation.anchor.clone();
        history(&mut ui, vec![tool("exited")]);
        let node = &ui.view().nodes()[0];
        assert_eq!(node.text, original.text);
        assert_eq!(node.base_char_offset, 500);
        assert_eq!(node.presentation.blocks[0].source_start, 500);
        assert_eq!(ui.view().navigation.anchor, anchor);
        assert_eq!(
            node.presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .current_state
                .as_deref(),
            Some("exited")
        );
        let requests = ui.take_deferred_actions();
        let [
            UiAction::RefreshTools {
                generation,
                revision,
                nodes,
                ..
            },
        ] = requests.as_slice()
        else {
            panic!("{requests:?}")
        };
        assert!(nodes[0].text.is_empty());
        assert!(nodes[0].presentation.fields.is_empty());
        history(&mut ui, vec![]);
        assert!(ui.take_deferred_actions().is_empty());
        ui.view_mut().navigation.view_revision += 1;
        assert!(ui.take_deferred_actions().is_empty());
        ui.apply(UiUpdate::ToolFacts {
            thread_id: "t".into(),
            generation: *generation,
            revision: revision + 99,
            result: Ok(vec![tool("running_current")]),
        });
        assert_eq!(
            ui.view().nodes()[0].presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .current_state
                .as_deref(),
            Some("exited")
        );
        ui.apply(UiUpdate::ToolFacts {
            thread_id: "t".into(),
            generation: *generation,
            revision: *revision,
            result: Ok(vec![tool("stopped")]),
        });
        assert_eq!(
            ui.view().nodes()[0].presentation.blocks[0]
                .tool
                .as_ref()
                .unwrap()
                .current_state
                .as_deref(),
            Some("stopped")
        );
        let next = ui.take_deferred_actions();
        assert_eq!(
            next.len(),
            1,
            "one coalesced reread observes changes while the first was pending"
        );
        ui.action_rejected(&next[0]);
        assert!(ui.view().tool_refresh.is_none());
        let tool = ui.view().nodes()[0].presentation.blocks[0]
            .tool
            .as_ref()
            .unwrap();
        assert_eq!(
            tool.current_state.as_deref(),
            Some("observation_unavailable")
        );
        assert_eq!(tool.current_exit_code, None);
        assert!(tool.heading_ja().contains("現在状態は未確認"));
        assert_eq!(ui.view().nodes()[0].text, original.text);
        assert_eq!(ui.view().navigation.anchor, anchor);
    }
}

#[cfg(test)]
mod ask_slash_tests;
#[cfg(test)]
mod config_slash_tests;
#[cfg(test)]
mod management_tests;
#[cfg(test)]
mod scheduled_work_slash_tests;

#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod thread_view_boundary_tests {
    use super::*;
    fn node(id: &str, text: &str) -> UiNode {
        UiNode {
            node_id: id.into(),
            role: "assistant".into(),
            text: text.into(),
            base_char_offset: 0,
            total_chars: text.chars().count(),
            reasoning_ranges: vec![],
            presentation: Default::default(),
        }
    }
    fn history(ui: &mut UiState, text: &str) {
        ui.apply(UiUpdate::History {
            pending: Default::default(),
            read_revision: 0,
            thread_id: "old".into(),
            generation: ui.view().generation,
            nodes: vec![node("saved", text)],
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 1,
            total_nodes: 1,
        });
    }
    #[test]
    fn storage_failure_preserves_unsaved_draft_and_disables_retry() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        ui.view_mut().draft.text = "unsaved input".into();
        ui.view_mut().save_retry = true;
        ui.apply(UiUpdate::StorageFailed {
            thread_id: "old".into(),
            message: "storage stopped".into(),
        });
        assert_eq!(ui.view().draft.text, "unsaved input");
        assert_eq!(ui.view().status, "storage stopped");
        assert!(!ui.view().save_retry);
    }

    #[test]
    fn draft_status_and_source_anchor_edits_reuse_layout_but_source_and_width_do_not() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        history(&mut ui, "original source paragraphs for visual anchors");
        let layout = ui.history_layout(40, 8);
        let revision = ui.view().history_revision();
        ui.view_mut().draft.text = "unsent".into();
        ui.view_mut().status = "local status".into();
        ui.view_mut().save_retry = true;
        // The 250ms loop performs exactly this after SaveDraft queue admission.
        assert!(matches!(
            ui.persist_active().as_slice(),
            [UiAction::SaveDraft { .. }]
        ));
        ui.view_mut().save_retry = false;
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("saved".into()),
            char_offset: 5,
        };
        assert_eq!(ui.view().history_revision(), revision);
        assert!(Arc::ptr_eq(&layout, &ui.history_layout(40, 8)));
        assert_eq!(ui.layout_cache.builds, 1);
        let resized = ui.history_layout(20, 8);
        assert!(!Arc::ptr_eq(&layout, &resized));
        assert_eq!(ui.view().navigation.anchor.char_offset, 5);
        ui.view_mut().navigation.request_tail();
        history(&mut ui, "changed retained source");
        let changed = ui.history_layout(40, 8);
        assert!(!Arc::ptr_eq(&layout, &changed));
        assert!(changed.text.contains("changed retained source"));
        ui.view_mut().selection_revision += 1;
        assert!(!Arc::ptr_eq(&changed, &ui.history_layout(40, 8)));
        assert!(ui.layout_cache.bytes <= ui.config.cache.layout_bytes as usize);
    }
    #[test]
    fn background_stream_commit_keeps_temporary_source_until_its_owner_is_rebased() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        let owner = ui.active.clone();
        let generation = ui.view().generation;
        ui.apply(UiUpdate::Stream {
            thread_id: "old".into(),
            generation,
            node_id: "attempt".into(),
            role: "assistant".into(),
            text: "partial source".into(),
            base_char_offset: 0,
            total_chars: 14,
            reasoning_ranges: vec![],
            presentation: Default::default(),
            ack: None,
        });
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("attempt".into()),
            char_offset: 7,
        };
        ui.select_thread("current".into());
        let current_anchor = ui.view().navigation.anchor.clone();
        ui.take_deferred_actions();
        let commit = |generation| UiUpdate::StreamCommitted {
            thread_id: "old".into(),
            generation,
            attempt_id: "attempt".into(),
            node_id: "saved".into(),
        };
        ui.apply(commit(generation + 1));
        assert_eq!(ui.views[&owner].nodes()[0].node_id, "attempt");
        ui.apply(commit(generation));
        let old = &ui.views[&owner];
        assert_eq!(old.nodes()[0].node_id, "attempt");
        assert_eq!(old.navigation.anchor.node_id.as_deref(), Some("attempt"));
        assert_eq!(old.navigation.anchor.char_offset, 7);
        assert!(old.provisional_nodes.contains("attempt"));
        assert_eq!(ui.view().thread_id.as_deref(), Some("current"));
        assert_eq!(ui.view().navigation.anchor, current_anchor);
        assert!(
            matches!(ui.take_deferred_actions().as_slice(), [UiAction::RebaseStream(request)] if request.thread_id == "old" && request.generation == generation && request.node_id == "saved" && request.anchor.char_offset == 7 && request.source.text == "partial source")
        );
        ui.apply(commit(generation));
        assert!(ui.take_deferred_actions().is_empty());
        let revision = ui.views[&owner].navigation.view_revision;
        ui.apply(UiUpdate::HistoryWindow {
            pending: Default::default(),
            read_revision: 0,
            thread_id: "old".into(),
            generation,
            view_revision: revision,
            nodes: vec![node("saved", "fully saved source")],
            first_ordinal: 3,
            selection_revision: 2,
            total_nodes: 4,
            anchor: ViewAnchor {
                node_id: Some("saved".into()),
                char_offset: 7,
            },
        });
        assert!(!ui.views[&owner].navigation.is_loading());
        assert!(!ui.views[&owner].navigation.is_rebasing());
        assert!(ui.views[&owner].navigation.request().is_none());
        assert_eq!(ui.views[&owner].first_ordinal, 3);
        assert_eq!(ui.view().navigation.anchor, current_anchor);
        assert_eq!(ui.view().thread_id.as_deref(), Some("current"));
    }
    #[test]
    fn background_invalidation_checks_its_generation_and_view_revision() {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("old".into());
        history(&mut ui, "saved source");
        let owner = ui.active.clone();
        let generation = ui.view().generation;
        ui.view_mut().navigation.select_reading();
        ui.view_mut().navigation.anchor = ViewAnchor {
            node_id: Some("saved".into()),
            char_offset: 3,
        };
        ui.select_thread("current".into());
        let revision = ui.views[&owner].navigation.view_revision;
        let invalidate = |generation, revision| UiUpdate::HistoryInvalidated {
            thread_id: "old".into(),
            generation,
            view_revision: Some(revision),
        };
        ui.take_deferred_actions();
        ui.apply(invalidate(generation + 1, revision));
        ui.apply(invalidate(generation, revision + 1));
        assert!(!ui.views[&owner].navigation.is_rebasing());
        assert!(ui.take_deferred_actions().is_empty());
        ui.apply(invalidate(generation, revision));
        assert!(ui.views[&owner].navigation.is_rebasing());
        assert!(!ui.view().navigation.is_rebasing());
        assert!(
            matches!(ui.take_deferred_actions().as_slice(), [UiAction::RebaseHistory { thread_id, generation: actual, .. }] if thread_id == "old" && *actual == generation)
        );
        ui.apply(invalidate(generation, revision));
        assert!(ui.take_deferred_actions().is_empty());
    }
}

#[cfg(test)]
mod stale_rebase_retry_tests {
    use super::*;

    fn node(text: &str, read: u64) -> UiNode {
        let mut presentation =
            crate::presentation::project("user", &serde_json::json!({"text":text}), text, 0);
        presentation.read_revision = read;
        UiNode {
            node_id: "anchor".into(),
            role: "user".into(),
            text: text.into(),
            total_chars: text.chars().count(),
            presentation,
            ..Default::default()
        }
    }
    fn setup() -> (UiState, u64, u64, String) {
        let mut ui = UiState::new(&Config::default(), std::env::temp_dir());
        ui.select_thread("thread".into());
        let generation = ui.view().generation;
        let text = (0..200)
            .map(|i| format!("retained line {i:03}\n"))
            .collect::<String>();
        ui.apply(UiUpdate::History {
            thread_id: "thread".into(),
            generation,
            nodes: vec![node(&text, 9)],
            pending: Default::default(),
            read_revision: 9,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 5,
            total_nodes: 1,
        });
        let view = ui.view_mut();
        view.navigation.select_reading();
        view.navigation.anchor = ViewAnchor {
            node_id: Some("anchor".into()),
            char_offset: 0,
        };
        view.navigation.seed_rebasing(true);
        view.navigation.set_loading(true);
        view.navigation.seed_pending(7);
        view.navigation
            .set_request(Some((view.navigation.view_revision, None)));
        let revision = view.navigation.view_revision;
        ui.take_deferred_actions();
        (ui, generation, revision, text)
    }

    #[test]
    fn newer_paired_tail_then_older_required_rebase_retries_without_losing_frame_or_wheel() {
        let (mut ui, generation, revision, text) = setup();
        let anchor = ui.view().navigation.anchor.clone();
        ui.apply(UiUpdate::History {
            thread_id: "thread".into(),
            generation,
            nodes: vec![node("not the preserved frame", 20)],
            pending: crate::ui::message_queue::PendingMessages {
                total: 7,
                ..Default::default()
            },
            read_revision: 20,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 7,
            total_nodes: 1,
        });
        assert_eq!(ui.view().selection_revision, 5);
        assert_eq!(ui.view().delivery_read_revision, 20);
        assert_eq!(ui.view().nodes()[0].text, text);
        ui.apply(UiUpdate::HistoryWindow {
            thread_id: "thread".into(),
            generation,
            view_revision: revision,
            nodes: vec![node("rejected intermediate snapshot", 10)],
            pending: Default::default(),
            read_revision: 10,
            first_ordinal: 0,
            selection_revision: 6,
            total_nodes: 1,
            anchor: anchor.clone(),
        });
        assert_eq!(ui.view().nodes()[0].text, text);
        assert_eq!(ui.view().pending_messages.total, 7);
        assert_eq!(ui.view().delivery_read_revision, 20);
        assert_eq!(ui.view().navigation.pending(), 7);
        assert_eq!(ui.view().navigation.request(), Some(&(revision, None)));
        assert!(ui.view().navigation.is_rebasing() && ui.view().navigation.is_loading());
        assert!(
            matches!(ui.take_deferred_actions().as_slice(),[UiAction::RebaseHistory{thread_id,generation:g,view_revision:r,anchor:a}] if thread_id=="thread"&&*g==generation&&*r==revision&&a==&anchor)
        );
        ui.apply(UiUpdate::HistoryWindow {
            thread_id: "thread".into(),
            generation,
            view_revision: revision,
            nodes: vec![node(&text, 21)],
            pending: crate::ui::message_queue::PendingMessages {
                total: 2,
                ..Default::default()
            },
            read_revision: 21,
            first_ordinal: 0,
            selection_revision: 7,
            total_nodes: 1,
            anchor,
        });
        assert_eq!(ui.view().selection_revision, 7);
        assert_eq!(ui.view().delivery_read_revision, 21);
        assert_eq!(ui.view().pending_messages.total, 2);
        assert!(!ui.view().navigation.is_rebasing());
        assert!(!ui.view().navigation.is_loading());
        assert!(ui.view().navigation.request().is_none());
        assert_eq!(ui.view().navigation.pending(), 0);
        assert!(!ui.view().navigation.follow());
        assert_eq!(ui.view().nodes()[0].text, text);
        assert!(ui.take_deferred_actions().is_empty());
    }

    #[test]
    fn obsolete_generation_or_view_does_not_reissue_or_consume_current_navigation() {
        let (mut ui, generation, revision, text) = setup();
        for (g, r) in [(generation + 1, revision), (generation, revision + 1)] {
            ui.apply(UiUpdate::HistoryWindow {
                thread_id: "thread".into(),
                generation: g,
                view_revision: r,
                nodes: vec![node("obsolete", 10)],
                pending: Default::default(),
                read_revision: 10,
                first_ordinal: 0,
                selection_revision: 6,
                total_nodes: 1,
                anchor: ViewAnchor::default(),
            });
            assert_eq!(ui.view().nodes()[0].text, text);
            assert_eq!(ui.view().navigation.request(), Some(&(revision, None)));
            assert_eq!(ui.view().navigation.pending(), 7);
            assert!(ui.take_deferred_actions().is_empty());
        }
    }
}

#[cfg(test)]
mod paused_tool_preview_tests {
    use super::*;
    use crate::presentation::{BlockKind, OutputStream, PresentationBlock, ToolPresentation};
    #[test]
    fn notice_refresh_updates_typed_title_and_keeps_canonical_text() {
        use crate::presentation::messages::Message;
        let mut node = UiNode {
            node_id: "n".into(),
            text: "canonical".into(),
            presentation: NodePresentation {
                fields: vec![PresentationField {
                    key: "/ui_notice/title".into(),
                    value: "old".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        node.presentation.ui_messages.notice = Some(Message::ThreadNotice {
            title: Some("old".into()),
        });
        let mut incoming = node.tool_stub().unwrap();
        incoming.presentation.fields[0].value = "new".into();
        incoming.presentation.ui_messages.notice = Some(Message::ThreadNotice {
            title: Some("new".into()),
        });
        assert!(node.refresh_tools(&incoming));
        assert_eq!(
            node.presentation.ui_messages.notice,
            incoming.presentation.ui_messages.notice
        );
        assert_eq!(node.text, "canonical");
        assert!(!node.refresh_tools(&incoming));
    }

    #[test]
    fn paused_tool_refresh_adopts_tail_without_replacing_prose_or_source_offsets() {
        let tool = ToolPresentation {
            call_id: "c".into(),
            group_id: Some("g".into()),
            status: "requested".into(),
            ..Default::default()
        };
        let mut node = UiNode {
            node_id: "n".into(),
            text: "paid canonical prose".into(),
            base_char_offset: 40,
            total_chars: 60,
            presentation: NodePresentation {
                read_revision: 7,
                blocks: vec![
                    PresentationBlock {
                        kind: BlockKind::Prose,
                        text: "paid canonical prose".into(),
                        source_start: 40,
                        source_end: 60,
                        source_exact: true,
                        ..Default::default()
                    },
                    PresentationBlock {
                        kind: BlockKind::ToolCall,
                        tool: Some(tool.clone()),
                        source_start: 60,
                        source_end: 80,
                        source_exact: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let mut incoming = node.tool_stub().unwrap();
        let mut failed = tool;
        failed.status = "failed".into();
        failed.exit_code = Some(7);
        incoming.presentation.blocks[0].tool = Some(failed.clone());
        incoming.presentation.blocks.push(PresentationBlock {
            kind: BlockKind::ToolResult,
            stream: Some(OutputStream::Stderr),
            text: "true tail".into(),
            tool: Some(failed),
            source_exact: false,
            ..Default::default()
        });
        incoming.presentation.fields.push(PresentationField {
            key: "/ui_raw_stream_preview/c".into(),
            label: "tail".into(),
            value: "bounded suffix".into(),
            ..Default::default()
        });
        assert!(node.refresh_tools(&incoming));
        assert_eq!(node.text, "paid canonical prose");
        assert_eq!(node.base_char_offset, 40);
        assert_eq!(node.presentation.read_revision, 7);
        assert_eq!(node.presentation.blocks[0].text, "paid canonical prose");
        let tail = node
            .presentation
            .blocks
            .iter()
            .find(|block| block.stream == Some(OutputStream::Stderr))
            .unwrap();
        assert_eq!(tail.text, "true tail");
        assert_eq!((tail.source_start, tail.source_end), (60, 80));
        assert!(
            !node.refresh_tools(&incoming),
            "unchanged facts and tail do not invalidate layout"
        );
    }
}

#[cfg(test)]
mod band_extent_tests {
    use super::*;
    use ratatui::{backend::TestBackend, style::Color};
    #[test]
    fn header_background_is_full_width_but_both_text_edges_are_blank() {
        for width in [80, 81, 140] {
            for mode in [
                crate::config::PaletteMode::Dark,
                crate::config::PaletteMode::Light,
            ] {
                for plain in [false, true] {
                    let mut state = UiState::new(&Config::default(), PathBuf::from("/fixture"));
                    state.palette = theme::Palette::from_capabilities(mode, plain, true);
                    let mut terminal = Terminal::new(TestBackend::new(width, 4)).unwrap();
                    terminal
                        .draw(|frame| {
                            draw_header(frame, Rect::new(0, 0, width, 1), &state);
                            for x in 0..width {
                                assert_eq!(
                                    frame.buffer_mut()[(x, 0)].bg,
                                    state.palette.header().bg.unwrap_or(Color::Reset),
                                    "frame width={width} plain={plain} x={x}"
                                );
                            }
                        })
                        .unwrap();
                    let row = terminal.backend().buffer();
                    assert_eq!(row[(0, 0)].symbol(), " ");
                    assert_eq!(row[(width - 1, 0)].symbol(), " ");
                    // TestBackend skips wide-glyph continuation cells. The frame
                    // assertions above and real VT capture cover those colors.
                    assert_ne!(row[(1, 0)].symbol(), " ");
                }
            }
        }
    }
    #[test]
    fn a_short_continuation_and_a_later_plain_row_own_their_last_cells() {
        for width in [80, 81, 140] {
            for mode in [
                crate::config::PaletteMode::Dark,
                crate::config::PaletteMode::Light,
            ] {
                let mut view = ThreadView::new(&Config::default(), PathBuf::from("/fixture"));
                view.palette = theme::Palette::from_capabilities(mode, false, true);
                *view.nodes_mut_for_test() = vec![
                    UiNode {
                        node_id: "user".into(),
                        role: "user".into(),
                        ..Default::default()
                    },
                    UiNode {
                        node_id: "plain".into(),
                        role: "assistant".into(),
                        ..Default::default()
                    },
                ];
                let region = |id: &str| {
                    Arc::new(history_items::ItemRegion {
                        key: ItemKey::Node(id.into()),
                        source_node_ids: vec![id.into()],
                        primary_node_id: id.into(),
                        execution_id: None,
                        expandable: true,
                        default_open: true,
                        outcome: String::new(),
                    })
                };
                let mut history = HistoryLayout {
                    text: String::new(),
                    styled: vec![Line::raw("first"), Line::raw("short continuation")],
                    lines: 2,
                    targets: vec![],
                    sources: vec![
                        presentation::RowSource {
                            node: 0,
                            covered_end: 1,
                            offset: 0,
                            item: Some(region("user")),
                        },
                        presentation::RowSource {
                            node: 0,
                            covered_end: 1,
                            offset: 5,
                            item: Some(region("user")),
                        },
                    ],
                };
                let mut terminal = Terminal::new(TestBackend::new(width, 6)).unwrap();
                terminal
                    .draw(|frame| {
                        draw_conversation(
                            frame,
                            Rect::new(0, 0, width, 6),
                            &history,
                            0,
                            &view,
                            None,
                        )
                    })
                    .unwrap();
                let bg = view
                    .palette
                    .user_band(view.nodes()[0].presentation.input_source)
                    .bg
                    .unwrap();
                for y in [1, 2] {
                    for x in 1..width - 1 {
                        assert_eq!(terminal.backend().buffer()[(x, y)].bg, bg);
                    }
                    assert_eq!(terminal.backend().buffer()[(0, y)].bg, Color::Reset);
                    assert_eq!(terminal.backend().buffer()[(width - 1, y)].bg, Color::Reset);
                }
                history.styled = vec![Line::raw("plain")];
                history.sources = vec![presentation::RowSource {
                    node: 1,
                    covered_end: 2,
                    offset: 0,
                    item: Some(region("plain")),
                }];
                history.lines = 1;
                terminal
                    .draw(|frame| {
                        draw_conversation(
                            frame,
                            Rect::new(0, 0, width, 6),
                            &history,
                            0,
                            &view,
                            None,
                        )
                    })
                    .unwrap();
                for y in 1..5 {
                    for x in [width - 3, width - 2, width - 1] {
                        assert_eq!(terminal.backend().buffer()[(x, y)].bg, Color::Reset);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod initial_management_language_tests {
    use super::*;
    use crate::config::UiLanguage;

    #[test]
    fn initial_pages_preserve_raw_attachment_fields_and_localize_copy() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let mut config = Config::default();
            config.ui.language = language;
            let mut ui = UiState::new(&config, std::env::temp_dir());
            ui.active_view_mut().draft.insert_attachment(
                UiAttachment {
                    id: "RAW-ID".into(),
                    path: PathBuf::from("RAW-PATH"),
                    kind: "RAW-KIND".into(),
                    state: "RAW-STATE".into(),
                    position: None,
                },
                0,
            );
            ui.insert("/attachments", false);
            ui.submit();
            let page = ui.management.as_ref().unwrap();
            for raw in [
                "RAW-ID",
                "RAW-PATH",
                "RAW-KIND",
                "RAW-STATE",
                "selected/managed/unavailable_reason",
                "/detach ID",
            ] {
                assert!(page.text.contains(raw), "{raw}: {}", page.text);
            }
            assert_eq!(
                page.title,
                if language == UiLanguage::En {
                    "Attachment management"
                } else {
                    "添付管理"
                }
            );
            assert!(page.text.contains(if language == UiLanguage::En {
                "does not delete external files"
            } else {
                "外部ファイルを削除しません"
            }));

            ui.index_command("");
            let page = ui.management.as_ref().unwrap();
            assert_eq!(
                page.title,
                if language == UiLanguage::En {
                    "Index management"
                } else {
                    "Index管理"
                }
            );
            for raw in ["T", "B/R", "/search QUERY"] {
                assert!(page.text.contains(raw));
            }
            assert!(page.text.contains(if language == UiLanguage::En {
                "External API use may incur charges"
            } else {
                "外部APIの利用で費用"
            }));

            let operation = crate::client_operation::ClientOperation::Config(
                crate::config_setup::ConfigCommand::Init,
            );
            let id = operation.catalogue();
            ui.execute_client_operation(operation);
            let page = ui.management.as_ref().unwrap();
            assert_eq!(page.title, operations::catalogue_label(id, language));
            assert!(
                page.text
                    .starts_with(operations::catalogue_meaning(id, language))
            );
            assert!(page.text.contains(if language == UiLanguage::En {
                "continues even if this screen is closed"
            } else {
                "閉じても受付済みの処理は続行"
            }));
        }
    }
}

#[cfg(test)]
mod command_diagnostics_screen_tests {
    use super::*;
    use crate::config::UiLanguage;

    #[test]
    fn unknown_command_uses_configured_language() {
        fn configure(ui: &mut UiState) {
            ui.slash("/unknown-command");
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Unknown command", "/help"],
                UiLanguage::Ja => &["未知のコマンド", "/help"],
            }
        }
        i18n::verify_screen(configure, expected);
    }

    #[test]
    fn model_settings_preserves_raw_names() {
        fn configure(ui: &mut UiState) {
            let view = ui.active_view_mut();
            view.connection = Some("RAW-CONNECTION".into());
            view.model = Some("RAW-MODEL".into());
            ui.slash("/model");
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Model settings", "RAW-CONNECTION", "RAW-MODEL"],
                UiLanguage::Ja => &["モデル設定", "RAW-CONNECTION", "RAW-MODEL"],
            }
        }
        i18n::verify_screen(configure, expected);
    }
}
