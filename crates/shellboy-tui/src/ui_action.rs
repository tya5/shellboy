use crate::{
    history_items::ItemKey,
    history_node::UiNode,
    management_state::ManagementContext,
    ui_diagnostics::CopyScope,
    watch::{BrowserMode, WatchActionTarget},
};
use shellboy_protocol::{
    Command,
    command_args::{
        ArchivedFilter, IndexArgs, ThreadCreateArgs, ThreadDeleteArgs, ThreadRewindArgs,
    },
    draft::{DraftSnapshot, UiAttachment, ViewAnchor},
};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

/// Correlates a slash operation with its immutable UI input, never a core receipt.
#[derive(Clone, Debug)]
pub struct CommandSubmission {
    pub draft_id: String,
    pub revision: u64,
}

/// A pending clipboard action is the only strong owner of its retention pin.
#[derive(Clone, Debug, Default)]
pub struct ClipboardPastePin(Arc<()>);

pub fn weak_clipboard_pin(pin: &ClipboardPastePin) -> Weak<()> {
    Arc::downgrade(&pin.0)
}

#[derive(Clone, Debug)]
pub enum UiAction<C> {
    ReadTypedQuestion {
        request_id: uuid::Uuid,
        node_id: String,
        cursor: Option<String>,
    },
    SubmitTypedReply {
        request_id: uuid::Uuid,
        reply: shellboy_protocol::command_args::TypedMessageReply,
    },
    NativeMemoryObservation {
        action: Box<UiAction<C>>,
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
        args: ThreadCreateArgs,
    },
    ThreadDeletion {
        request_id: u64,
        args: ThreadDeleteArgs,
        execute: bool,
    },
    ManagementIntent {
        context: ManagementContext,
        action: Box<UiAction<C>>,
    },
    RefreshTools {
        thread_id: String,
        generation: u64,
        revision: u64,
        view_revision: u64,
        anchor: Option<ViewAnchor>,
        nodes: Vec<UiNode>,
    },
    ClearToolObservation {
        thread_id: String,
        generation: u64,
    },
    SubmittedCommand {
        submission: CommandSubmission,
        action: Box<UiAction<C>>,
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
        reply_scope: crate::ui_update::SelectedReplyScope,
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
        reply_scope: crate::ui_update::SelectedReplyScope,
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
    ClientOperation(Box<C>),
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
        archived: ArchivedFilter,
        descendant_root: Option<String>,
    },
    SelectThread {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        /// This TUI already holds a view of the Thread, so its saved reading
        /// position is not restored.
        known_view: bool,
        reply_scope: crate::ui_update::SelectedReplyScope,
    },
    /// Applying the saved reading position of a selected view moved its viewport;
    /// the selected read is due at once, at the restored position.
    SelectedViewRestored {
        thread_id: String,
        generation: u64,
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

#[derive(Clone, Copy, Debug)]
pub enum ManagementFollow {
    Inspect,
    Read,
    Next,
    Refresh,
}
