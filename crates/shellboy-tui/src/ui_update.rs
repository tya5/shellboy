use crate::{
    activity_model::ActivitySnapshot,
    context_bar::ContextUsage,
    copy_presentation::CopyOffer,
    history_items::{ItemKey, Preview},
    history_node::UiNode,
    input_recall::RecalledPrompt,
    management_state::ManagementContext,
    presentation::{PresentationField, PresentationKind, PresentationLink},
    program_status::Snapshot,
    queue_model::PendingMessages,
    selected_lineage::DescendantCount,
    selected_preview::LiveOutputPreview,
    selection::ToolObservation,
    thread_patch::{BrowserPatch, ThreadDisplayTime, WatchSummary},
    ui_action::{ClipboardPastePin, CommandSubmission, DraftRecoveryTarget},
    watch::{PreparedWatchDetail, WatchPageInfo},
};
use ratatui::text::Line;
use shellboy_protocol::{
    command_args::{IndexArgs, ThreadDeleteArgs, ThreadRewindArgs},
    draft::{DraftAnchorRefusal, DraftSnapshot, RestoredSource, UiAttachment, ViewAnchor},
    history_reply::HistoryBody,
    startup::UiLanguage,
    states::PauseReason,
    thread_reply::{ThreadDetails, ThreadSummary},
};
use std::{path::PathBuf, sync::Arc, time::Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailSourceFacts {
    pub node_id: String,
    pub kind: PresentationKind,
    pub fields: Vec<PresentationField>,
    pub links: Vec<PresentationLink>,
    pub unavailable_reason: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailSourceSnapshot {
    pub read_revision: u64,
    pub observed_at: String,
    pub sources: Vec<DetailSourceFacts>,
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
pub enum ThreadDeletionReply {
    Preview(serde_json::Value, chrono::DateTime<chrono::Utc>),
    Deleted(Vec<String>),
}
pub type AppliedReply = Option<shellboy_protocol::command_args::PaintedReply>;
type ReplyApplyReceipt = Arc<std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReplyViewport {
    pub revision: u64,
    pub anchor: Option<ViewAnchor>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ComposeHistoryRefusal {
    Pending,
    Failed,
}

#[derive(Debug)]
enum ComposeAdmission {
    Awaiting(Option<u64>),
    Ready(u64),
    Failed(Option<u64>),
}

impl Default for ComposeAdmission {
    fn default() -> Self {
        Self::Awaiting(None)
    }
}

#[derive(Debug, Default)]
pub struct SelectedReplyDemand {
    requested: u64,
    covered: u64,
    painted: AppliedReply,
    pub(crate) viewport: ReplyViewport,
    pub(crate) history_fence: Option<(String, u64)>,
    recovery: Option<(String, Option<String>, Option<String>)>,
    compose: ComposeAdmission,
}

impl SelectedReplyDemand {
    pub(crate) fn wake(&mut self) {
        self.requested = self.requested.wrapping_add(1);
    }

    /// A newly observed recovery requires a History read started after it.
    /// Preview-only replies never satisfy this demand.
    pub(crate) fn observe_recovery<F>(&mut self, activity: &ActivitySnapshot<F>) -> bool {
        use shellboy_protocol::activity::ActivityPhase;
        let recovery = if activity.phase == ActivityPhase::Recovery {
            activity.run_id.as_ref().map(|run| {
                (
                    run.clone(),
                    activity.turn_id.clone(),
                    activity.attempt_id.clone(),
                )
            })
        } else {
            None
        };
        if self.recovery == recovery {
            return false;
        }
        self.recovery = recovery;
        if self.recovery.is_none() {
            return false;
        }
        self.wake();
        self.compose = ComposeAdmission::Awaiting(Some(self.requested));
        true
    }

    pub(crate) fn compose_revision(&self) -> Result<u64, ComposeHistoryRefusal> {
        match self.compose {
            ComposeAdmission::Ready(revision) => Ok(revision),
            ComposeAdmission::Awaiting(_) => Err(ComposeHistoryRefusal::Pending),
            ComposeAdmission::Failed(_) => Err(ComposeHistoryRefusal::Failed),
        }
    }

    pub(crate) fn accept_compose_history(&mut self, revision: u64, ticket: Option<u64>) {
        let accepted = match self.compose {
            ComposeAdmission::Awaiting(required) | ComposeAdmission::Failed(required) => {
                ticket >= required
            }
            ComposeAdmission::Ready(current) => revision >= current,
        };
        if accepted {
            self.compose = ComposeAdmission::Ready(revision);
        }
    }

    pub(crate) fn fail_compose_history(&mut self, ticket: Option<u64>) {
        if let ComposeAdmission::Awaiting(required) | ComposeAdmission::Failed(required) =
            self.compose
            && ticket >= required
        {
            self.compose = ComposeAdmission::Failed(required);
        }
    }

    pub(crate) fn ticket(&self) -> (u64, AppliedReply, ReplyViewport) {
        (self.requested, self.painted.clone(), self.viewport.clone())
    }

    pub fn painted(&self) -> bool {
        self.painted.is_some()
    }

    pub fn pending(&self) -> bool {
        self.requested != self.covered
    }

    pub(crate) fn replace_painted(&mut self, painted: AppliedReply) {
        self.painted = painted;
    }

    pub(crate) fn cover(&mut self, ticket: u64, painted: AppliedReply) {
        self.covered = ticket;
        self.painted = painted;
    }
}

pub type SelectedReplyScope = std::sync::Weak<std::sync::Mutex<SelectedReplyDemand>>;

#[derive(Clone, Debug)]
pub struct ReplyCut {
    pub history_fence: Option<(String, Option<String>)>,
    pub requested: AppliedReply,
    pub ticket: Option<u64>,
    pub viewport: ReplyViewport,
    pub applied: Option<ReplyApplyReceipt>,
    pub disposition: Option<shellboy_protocol::history_reply::ReplyDisposition>,
    pub successor: Option<(shellboy_protocol::command_args::PaintedReply, UiNode)>,
}

#[derive(Clone, Debug)]
pub struct SavedHistoryAppend {
    pub base_revision: u64,
    pub revision: u64,
    pub total: u64,
    pub predecessor: Option<String>,
    pub node: UiNode,
    pub adopted: bool,
    pub applied: Arc<std::sync::Mutex<Option<tokio::sync::oneshot::Sender<Option<u64>>>>>,
}

#[derive(Clone, Debug)]
pub enum UiUpdate<E, F> {
    TypedQuestionPage {
        request_id: uuid::Uuid,
        result: Result<shellboy_protocol::history_reply::HistoryBody, E>,
    },
    TypedReplyOutcome {
        request_id: uuid::Uuid,
        result: Result<(), E>,
    },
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

    ProgramStatus(Snapshot),

    BrowserPatch {
        patch: Box<BrowserPatch>,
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
        result: Result<LiveOutputPreview, String>,
    },
    SavedHistoryAppend {
        thread_id: String,
        generation: u64,
        append: Box<SavedHistoryAppend>,
    },
    CurrentView {
        reply: Option<Box<ReplyCut>>,
        generation: u64,
        thread_id: String,
        history: Box<UiUpdate<E, F>>,
        received: Option<Box<UiUpdate<E, F>>>,
        tool_facts: Option<ToolObservation>,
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
        history: Box<UiUpdate<E, F>>,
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
        result: Result<String, E>,
    },
    ThreadDeletion {
        request_id: u64,
        args: ThreadDeleteArgs,
        execute: bool,
        result: Result<ThreadDeletionReply, E>,
    },
    /// Committed recovery transition from any Thread, independent of selection.
    RecoveryBell,
    ScopedManagement {
        context: ManagementContext,
        update: Box<UiUpdate<E, F>>,
    },
    ToolFacts {
        thread_id: String,
        generation: u64,
        revision: u64,
        result: Result<Vec<UiNode>, String>,
    },
    CommandOutcome {
        submission: CommandSubmission,
        result: Result<(), E>,
    },
    IndexPause {
        pause: Option<PauseReason>,
    },
    Activity {
        thread_id: String,
        generation: u64,
        epoch: u64,
        snapshot: ActivitySnapshot<F>,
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
        body: HistoryBody,
        display: Vec<Line<'static>>,
    },
    ExternalManagement {
        generation: u64,
        owner: String,
        update: Box<UiUpdate<E, F>>,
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
        result: Result<usize, E>,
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
    OwnerDisconnected(E),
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
        anchor_refusal: Option<DraftAnchorRefusal>,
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
        source: RestoredSource,
    },
    RestoredSnapshot {
        source: RestoredSource,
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
        history_ticket: Option<u64>,
        message: String,
    },
    /// The read position left the selected path: the view rebases. A ticketed
    /// selected read that ends this way gives no compose basis.
    HistoryInvalidated {
        thread_id: String,
        generation: u64,
        view_revision: Option<u64>,
        history_ticket: Option<u64>,
    },
    SelectedPreview {
        thread_id: String,
        generation: u64,
        cut: Box<ReplyCut>,
    },
    SelectedDraft {
        thread_id: String,
        generation: u64,
        draft: Option<Box<DraftSnapshot>>,
    },
    SelectedHeader {
        generation: u64,
        details: Box<ThreadDetails>,
        usage: ContextUsage,
    },
    SelectedPendingHold {
        thread_id: String,
        generation: u64,
        read_sequence: u64,
        items: Vec<shellboy_protocol::event_reply::PendingHoldDisposition>,
        applied: Arc<std::sync::Mutex<Option<tokio::sync::oneshot::Sender<bool>>>>,
    },
    SelectedPendingCut {
        thread_id: String,
        generation: u64,
        read_revision: u64,
        pending: shellboy_protocol::history_reply::HistoryWindowPending,
    },
    SelectedPending {
        thread_id: String,
        generation: u64,
        read_revision: u64,
        pending: PendingMessages,
    },
    HistoryWindow {
        thread_id: String,
        generation: u64,
        view_revision: u64,
        compose_ticket: Option<u64>,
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
        result: Result<Preview, String>,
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
        state: shellboy_protocol::activity::ActivityPhase,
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
impl<E, F> UiUpdate<E, F> {
    /// Prepare a raw page's display on a presentation worker, before UI delivery.
    pub fn original_page(request_id: u64, body: HistoryBody) -> Self {
        let display = crate::original_page::original_page_lines_for(&body, UiLanguage::Ja);
        Self::OriginalPage {
            request_id,
            body,
            display,
        }
    }

    /// Prepare localized display on a presentation worker without changing the raw page.
    pub fn original_page_localized(
        request_id: u64,
        body: HistoryBody,
        language: UiLanguage,
    ) -> Self {
        let display = crate::original_page::original_page_lines_for(&body, language);
        Self::OriginalPage {
            request_id,
            body,
            display,
        }
    }
}

impl<E, F> UiUpdate<E, F> {
    pub fn needs_retention(&self) -> bool {
        // Exhaustive: new update kinds must choose their cache responsibility.
        match self {
            Self::DraftViewSaved { .. }
            | Self::Receipt { .. }
            | Self::ExactSubmission { .. }
            | Self::CurrentView { .. }
            | Self::SavedHistoryAppend { .. }
            | Self::ToolPreview { .. }
            | Self::ToolFacts { .. }
            | Self::HistoryWindow { .. }
            | Self::SelectedPendingHold { .. }
            | Self::SelectedPending { .. }
            | Self::SelectedPendingCut { .. }
            | Self::SelectedHeader { .. }
            | Self::SelectedDraft { .. }
            | Self::SelectedPreview { .. }
            | Self::History { .. }
            | Self::IncompleteResponses { .. }
            | Self::ViewState { .. }
            | Self::NodeWindow { .. }
            | Self::EditRequestLoaded { .. }
            | Self::BranchesLoaded { .. }
            | Self::RewindResult { .. }
            | Self::SavedMessage { .. }
            | Self::ClipboardPasteSettled { .. } => true,
            // Scoped updates delegate to apply, which owns the inner effect.
            Self::ManagementDetailFailure { .. }
            | Self::WatchDetails { .. }
            | Self::Descendants { .. }
            | Self::ProgramStatus(_)
            | Self::BrowserPatch { .. }
            | Self::BrowserPatchFailed { .. }
            | Self::BrowserResync { .. }
            | Self::LiveWorkObserved { .. }
            | Self::LiveWorkPreview { .. }
            | Self::DetailSourcesChanged { .. }
            | Self::DetailLinks { .. }
            | Self::CopyChoices { .. }
            | Self::SendOperation { .. }
            | Self::DraftRecovery { .. }
            | Self::RestoreArchives { .. }
            | Self::SavedMessagePending { .. }
            | Self::AgentsSelected { .. }
            | Self::ThreadDeletion { .. }
            | Self::ScopedManagement { .. }
            | Self::ExternalManagement { .. }
            | Self::RecoveryBell
            | Self::CommandOutcome { .. }
            | Self::TypedReplyOutcome { .. }
            | Self::TypedQuestionPage { .. }
            | Self::IndexPause { .. }
            | Self::Activity { .. }
            | Self::ActivityUnavailable { .. }
            | Self::ModelReceive { .. }
            | Self::Models { .. }
            | Self::RecalledInput { .. }
            | Self::OriginalPage { .. }
            | Self::ReceivedList { .. }
            | Self::StructuredManagement { .. }
            | Self::ManagementRefreshed { .. }
            | Self::ManagementDetail { .. }
            | Self::Initialize { .. }
            | Self::ThreadListFailed { .. }
            | Self::ThreadsArchived { .. }
            | Self::Threads { .. }
            | Self::OwnerDisconnected(_)
            | Self::StorageFailed { .. }
            | Self::DraftSaveFailed { .. }
            | Self::ReceiptSource { .. }
            | Self::RestoredSnapshot { .. }
            | Self::DraftSourceSaved { .. }
            | Self::LoadFailed { .. }
            | Self::HistoryInvalidated { .. }
            | Self::DraftStatus { .. }
            | Self::TerminalRequest { .. }
            | Self::Status { .. }
            | Self::Progress { .. }
            | Self::Management { .. }
            | Self::IndexPreviewReady { .. }
            | Self::IndexPreviewFailed { .. }
            | Self::ShutdownProgress { .. }
            | Self::ForceShutdown
            | Self::Shutdown => false,
        }
    }
}
