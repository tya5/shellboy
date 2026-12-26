//! Async TUI adapter. Files, clipboard, DB, and preparation never run on the UI.
use crate::admission;
use crate::history_items::ItemKey;
use crate::history_node::UiNode;
use crate::management_state::ManagementContext;
use crate::thread_patch::ThreadDisplayTime;
use crate::ui_action::UiAction;
use crate::ui_action::{CommandSubmission, DraftRecoveryTarget};
use crate::ui_diagnostics::CopyScope;
use crate::ui_update::ReceiptStatus;
use crate::watch::{self, BrowserMode, WatchPageInfo};
use crate::{
    selection::ToolObservation,
    ui_update::{ThreadDeletionReply, UiUpdate},
};
use admission::{spawn_read, spawn_work};
use shellboy_protocol::draft::{DraftSnapshot, UiAttachment, ViewAnchor};
pub(crate) mod browser;
mod draft_saver;
pub(crate) mod history_reader;
use crate::host::{ComposeReceipt, DrainStage, Host, SendMilestone};
use crate::inspection_external;
use crate::live_output;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod management_schedule_tests;
mod message_queue;
mod preview_reads;
pub(crate) mod receipt_delivery;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod receipt_schedule_tests;
mod received;
mod saved_events;
mod thread_deletion;
mod update_delivery;
mod view_read;
use crate::pending_updates::{UpdateTarget, update};
use crate::update_delivery::BufferedUpdates;
use history_reader::{HistoryReader, Reply, WindowReply, WindowRequest};
mod management;
use crate::management_state;
pub(crate) use management::{explicit_index_targets, index_scope_label};
mod refresh;
pub use refresh::{SelectedPage, SelectedPageRead, apply_event_page as apply_selected_event_page};
mod selection;
mod streams;
use crate::{
    thread_patch::{limited_thread_titles, thread_display_times},
    watch_page,
};
mod watch_read;

use crate::i18n;
use crate::ui_diagnostics;
use shellboy_protocol::startup::UiLanguage;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod ui_diagnostics_mount;
use serde_json::Value;
use shellboy_protocol::history_reply::HistoryBody;
use shellboy_protocol::thread_reply::ThreadDetails;
use shellboy_protocol::thread_reply::ThreadSummary;
use shellboy_protocol::{
    Command, DEFAULT_LIST_LIMIT, command_args::*, execution::*, states::*, thread_reply::Page,
    wire_defaults::*,
};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    sync::{Semaphore, mpsc},
    task::JoinSet,
    time::{Duration, MissedTickBehavior},
};
use tokio_util::sync::CancellationToken;

/// Only the post-commit projection is disposable; accepted sends are not.
/// `None` means shutdown released it; a failed projection is returned, not dropped.
async fn post_commit_projection<T, E>(
    stop: &CancellationToken,
    projection: impl std::future::Future<Output = Result<T, E>>,
) -> Option<Result<T, E>> {
    tokio::select! { biased;
        _ = stop.cancelled() => None,
        result = projection => Some(result),
    }
}

type SavedProjection<E, F> = Option<Result<Box<UiUpdate<E, F>>, E>>;

/// Install the saved projection, or fall back to the pending mark and report why.
async fn saved_projection<H: Host>(
    updates: &(impl UpdateTarget<H::Error, H::ContentFilterFacts> + ?Sized),
    projection: SavedProjection<H::Error, H::ContentFilterFacts>,
    thread: Option<String>,
    draft_id: String,
    revision: u64,
    generation: u64,
) {
    match projection {
        Some(Ok(projection)) => update(updates, *projection).await,
        other => {
            if let Some(thread_id) = thread.clone() {
                update(
                    updates,
                    UiUpdate::SavedMessagePending {
                        draft_id,
                        revision,
                        generation,
                        thread_id,
                    },
                )
                .await;
            }
            if let Some(Err(error)) = other {
                update(
                    updates,
                    UiUpdate::Status {
                        thread_id: thread,
                        text: H::display_error(&error),
                    },
                )
                .await;
            }
        }
    }
}

async fn management_update<E, F>(
    sender: &(impl UpdateTarget<E, F> + ?Sized),
    context: Option<ManagementContext>,
    value: UiUpdate<E, F>,
) {
    update(
        sender,
        match context {
            Some(context) => UiUpdate::ScopedManagement {
                context,
                update: Box::new(value),
            },
            None => value,
        },
    )
    .await;
}
async fn management_status<E, F>(
    sender: &(impl UpdateTarget<E, F> + ?Sized),
    context: Option<ManagementContext>,
    text: impl ToString,
) {
    management_update(
        sender,
        context,
        UiUpdate::Status {
            thread_id: None,
            text: text.to_string(),
        },
    )
    .await;
}

async fn status<E, F>(
    sender: &(impl UpdateTarget<E, F> + ?Sized),
    thread_id: Option<String>,
    text: impl std::fmt::Display,
) {
    update(
        sender,
        UiUpdate::Status {
            thread_id,
            text: text.to_string(),
        },
    )
    .await;
}
struct ProgramStatusSession {
    pub started: chrono::DateTime<chrono::Utc>,
    pub seen: std::collections::BTreeSet<(String, String)>,
}
impl ProgramStatusSession {
    fn accept<E>(
        result: Result<crate::program_status::Snapshot, E>,
        dirty: &mut bool,
    ) -> Option<crate::program_status::Snapshot> {
        match result {
            Ok(snapshot) => Some(snapshot),
            Err(_) => {
                *dirty = true;
                None
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[test]
fn failed_program_status_observation_retries_at_existing_admission() {
    let mut dirty = false;
    assert!(ProgramStatusSession::accept(Err(()), &mut dirty).is_none());
    assert!(dirty);
}
enum ThreadPageResult {
    List(Page<ThreadSummary>, Vec<ThreadDisplayTime>, u64),
    Watch(Box<watch_page::PreparedPage>),
}
enum UnknownCompose {
    Save,
    Send {
        draft_id: String,
        revision: u64,
        generation: u64,
        attachments: HashSet<String>,
    },
    Image {
        draft_id: String,
    },
}

type ActivityProjection<F> = crate::activity_model::Projection<F>;

enum BackgroundResult<E, F> {
    IndexPause(Result<Option<shellboy_protocol::states::PauseReason>, E>),
    ProgramStatus {
        epoch: u64,
        result: Result<crate::program_status::Snapshot, E>,
    },
    ViewFacts {
        tickets: crate::browser_schedule::Tickets,
        result: Result<Box<(view_read::Prepared<E>, u64)>, E>,
    },
    ThreadPage {
        generation: u64,
        requested_cursor: Option<String>,
        stop: CancellationToken,
        result: Result<ThreadPageResult, E>,
    },
    ThreadDeletion {
        request_id: u64,
        args: ThreadDeleteArgs,
        execute: bool,
        result: Result<thread_deletion::Outcome, E>,
    },
    LivePreview {
        ticket: live_output::Ticket,
        result: live_output::ReadResult,
    },
    DraftSaved {
        thread_id: String,
        restored: Option<(String, shellboy_protocol::draft::RestoredSource)>,
        stamp: (String, u64, usize),
        anchor: ViewAnchor,
        follow: bool,
        result: Result<(bool, Option<shellboy_protocol::draft::DraftAnchorRefusal>), E>,
    },
    Refreshed {
        thread_id: String,
        settled_submissions: Vec<String>,
        receipts: Result<Vec<(String, ReceiptStatus)>, E>,
        /// The selected History baseline this read offered; `None` for a hidden Thread.
        baseline: Option<(u64, refresh::Baseline)>,
    },
    SelectedFactsRead {
        thread_id: String,
        generation: u64,
        settled_submissions: Vec<String>,
        receipts: Result<Vec<(String, ReceiptStatus)>, E>,
    },
    Progress {
        thread_id: String,
        epoch: u64,
        generation: u64,
        result: Box<Result<ActivityProjection<F>, E>>,
    },
    SendStarted {
        thread: Option<String>,
        submission: crate::queue_model::KnownSubmission,
        registered: tokio::sync::oneshot::Sender<()>,
    },
    Sent {
        generation: u64,
        projection: SavedProjection<E, F>,
        draft_id: String,
        revision: u64,
        attachments: HashSet<String>,
        result: Result<Value, E>,
    },
    Image {
        ticket: u64,
        pin: crate::ui_action::ClipboardPastePin,
        draft_id: String,
        revision: u64,
        position: usize,
        submission: Option<CommandSubmission>,
        result: Result<UiAttachment, E>,
    },
    Copied {
        scope: CopyScope,
        result: Result<(Option<Vec<u8>>, usize), E>,
    },
    Command {
        external: Option<inspection_external::ExternalReply>,
        work_status: bool,
        context: Option<ManagementContext>,
        generation: u64,
        title: String,
        result: Result<management::Report, E>,
    },
    IndexPreview {
        context: Option<ManagementContext>,
        args: IndexArgs,
        attempt: u64,
        result: Result<String, E>,
    },
    EditRequest {
        thread_id: String,
        node_id: String,
        generation: u64,
        draft_revision: u64,
        result: Result<EditableRequest, E>,
    },
    Branches {
        request_id: u64,
        append: bool,
        result: Result<Value, E>,
    },
}
struct EditableRequest {
    selection_revision: u64,
    text: String,
    attachments: Vec<UiAttachment>,
    run_id: Option<String>,
}
// Report operation acceptance separately from presentation: a report-rendering
// failure must not invite retrying an already-applied mutation.
async fn command_outcome<T, E: Clone, F>(
    updates: &(impl UpdateTarget<E, F> + ?Sized),
    submission: Option<CommandSubmission>,
    result: &Result<T, E>,
) {
    if let Some(submission) = submission {
        update(
            updates,
            UiUpdate::CommandOutcome {
                submission,
                result: result.as_ref().map(|_| ()).map_err(Clone::clone),
            },
        )
        .await;
    }
}
async fn settle_paste<E: Clone + std::fmt::Display + Send, F: Send>(
    updates: &BufferedUpdates<E, F>,
    submission: Option<CommandSubmission>,
    pin: crate::ui_action::ClipboardPastePin,
    draft_id: String,
    revision: u64,
    result: Result<UiAttachment, E>,
) {
    if submission.is_none()
        && let Err(error) = &result
    {
        update(
            updates,
            UiUpdate::DraftStatus {
                draft_id: draft_id.clone(),
                text: error.to_string(),
            },
        )
        .await;
    }
    command_outcome(updates, submission, &result).await;
    update(
        updates,
        UiUpdate::ClipboardPasteSettled {
            pin,
            draft_id,
            revision,
            attachment: result.ok(),
        },
    )
    .await;
}
fn external_owner(context: Option<&ManagementContext>) -> Option<String> {
    let context = context?;
    Some(context.owner_thread.as_ref().map_or_else(
        || format!("draft:{}", context.owner_draft),
        |id| format!("thread:{id}"),
    ))
}

async fn prepare_external<H: Host>(
    language: UiLanguage,
    mut response: Result<Value, H::Error>,
    budget: u64,
    external: Option<(
        crate::observation_notice::RequestWitness,
        crate::observation_notice::ObservationKind,
        Option<Arc<Value>>,
    )>,
) -> (
    Option<inspection_external::ExternalReply>,
    Result<management::Report, H::Error>,
) {
    let reply = external.map(|(identity, kind, previous)| {
        let value = response
            .as_ref()
            .ok()
            .filter(|value| {
                value.get("error").is_none()
                    && value.get("ok").and_then(Value::as_bool) != Some(false)
                    && value
                        .get("exit_code")
                        .and_then(Value::as_i64)
                        .is_none_or(|code| code == 0)
            })
            .and_then(inspection_external::capture_value);
        let completed_at = chrono::Utc::now();
        if value.is_none()
            && let Some(previous) = previous
        {
            response = Ok((*previous).clone());
        }
        inspection_external::ExternalReply {
            identity,
            kind,
            completed_at,
            result: value.ok_or(()),
        }
    });
    (
        reply,
        prepare_management::<H>(language, response, budget).await,
    )
}

async fn prepare_management<H: Host>(
    language: UiLanguage,
    result: Result<Value, H::Error>,
    budget: u64,
) -> Result<management::Report, H::Error> {
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            let facts = H::report_error(&error);
            let mut fields = serde_json::json!({"code": H::error_code(&error), "message": H::error_message(&error)});
            if let Some(hint) = facts.hint {
                fields["hint"] = hint.into();
            }
            if let Some(detail) = facts.detail {
                fields["details"] = detail.clone();
            }
            serde_json::json!({"error":fields})
        }
    };
    H::projection_work(move || {
        management::report_in::<H>(language, value, budget.min(MAX_FRAME_BYTES as u64) as usize)
    })
    .await
}

/// One bounded page of the selected Thread's branch tree.
async fn load_branches<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    thread_id: &str,
    cursor: Option<String>,
) -> Result<Value, H::Error> {
    owner
        .call(Command::ThreadBranches(ThreadBranchesArgs {
            thread_id: Some(thread_id.to_owned()),
            limit: shellboy_protocol::wire_defaults::MAX_LIST_LIMIT,
            cursor,
            revision: None,
            range: None,
        }))
        .await
}
async fn load_edit_request<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    thread_id: &str,
    node_id: &str,
) -> Result<EditableRequest, H::Error> {
    let source = selected_message_source(owner, thread_id, node_id).await?;
    let thread: ThreadDetails = owner
        .call(Command::ThreadGet(ThreadGetArgs {
            include_execution: false,
            thread_id: Some(thread_id.into()),
            display: false,
        }))
        .await?;
    if thread.thread_id != thread_id {
        return Err(H::error(
            ErrorCode::ProtocolMismatch,
            "Invalid edit activity Thread",
        ));
    }
    Ok(EditableRequest {
        selection_revision: source.selection_revision,
        text: source.text,
        attachments: source.attachments,
        run_id: thread.activity.and_then(|activity| {
            matches!(activity.run.state, RunState::Live | RunState::Stopping)
                .then_some(activity.run.run_id)
        }),
    })
}
async fn load_failed<H: Host>(
    sender: &(impl UpdateTarget<H::Error, H::ContentFilterFacts> + ?Sized),
    thread_id: String,
    generation: u64,
    error: H::Error,
) {
    load_failed_at::<H>(sender, thread_id, generation, None, error).await;
}
async fn load_failed_at<H: Host>(
    sender: &(impl UpdateTarget<H::Error, H::ContentFilterFacts> + ?Sized),
    thread_id: String,
    generation: u64,
    view_revision: Option<u64>,
    error: H::Error,
) {
    load_failed_with_history_ticket::<H>(sender, thread_id, generation, view_revision, None, error)
        .await;
}
async fn load_failed_with_history_ticket<H: Host>(
    sender: &(impl UpdateTarget<H::Error, H::ContentFilterFacts> + ?Sized),
    thread_id: String,
    generation: u64,
    view_revision: Option<u64>,
    history_ticket: Option<u64>,
    error: H::Error,
) {
    let invalidated = H::error_code(&error) == ErrorCode::CursorExpired;
    if !invalidated || history_ticket.is_some() {
        update(
            sender,
            UiUpdate::LoadFailed {
                thread_id: thread_id.clone(),
                generation,
                view_revision,
                history_ticket,
                message: error.to_string(),
            },
        )
        .await;
    }
    if invalidated && history_ticket.is_none() {
        update(
            sender,
            UiUpdate::HistoryInvalidated {
                thread_id,
                generation,
                view_revision,
                history_ticket,
            },
        )
        .await;
    }
}

async fn selected_message_source<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    thread: &str,
    node_id: &str,
) -> Result<shellboy_protocol::history_reply::MessageSource, H::Error> {
    let source: shellboy_protocol::history_reply::MessageSource = owner
        .call(Command::MessageGet(MessageTarget {
            message_id: node_id.to_owned(),
            source_thread_id: Some(thread.to_owned()),
        }))
        .await?;
    if source.message_id != node_id || source.thread_id != thread {
        return Err(H::error(
            ErrorCode::ProtocolMismatch,
            "Invalid selected message source",
        ));
    }
    Ok(source)
}

#[allow(clippy::too_many_arguments)]
fn dispatch_shown_refresh<
    H: Host<Error: Send + 'static, ContentFilterFacts: Send + 'static> + 'static,
>(
    management: &mut management_state::Management,
    workers: &mut JoinSet<()>,
    permit: tokio::sync::OwnedSemaphorePermit,
    owner: crate::selected_history::Owner<'_, H>,
    background_tx: &mpsc::Sender<BackgroundResult<H::Error, H::ContentFilterFacts>>,
    body_bytes: u64,
    language: UiLanguage,
) {
    let Some((generation, shown)) = management.start_refresh() else {
        return;
    };
    let sender = background_tx.clone();
    let data_dir = owner.data_dir.to_owned();
    let instance = owner.instance.to_owned();
    spawn_work(workers, permit, async move {
        let response = H::request_management(
            crate::selected_history::Owner::<H>::new(&data_dir, &instance),
            shown.command,
            CancellationToken::new(),
        )
        .await;
        let result = prepare_management::<H>(
            language,
            response.map(management::admission_fields::<H>),
            body_bytes,
        )
        .await;
        let _ = sender
            .send(BackgroundResult::Command {
                external: None,
                work_status: shown.work_status,
                context: shown.context,
                generation,
                title: shown.title,
                result,
            })
            .await;
    });
}
#[derive(Clone)]
pub struct ClientContext {
    pub config_path: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub cwd: PathBuf,
}

#[allow(clippy::too_many_arguments)]
pub async fn run_client<H: Host + 'static>(
    diagnostics: H::Diagnostics,
    mut actions: crate::action_channel::ActionReceiver<H::ClientOperation>,
    updates: BufferedUpdates<H::Error, H::ContentFilterFacts>,
    cwd: PathBuf,
    client_context: ClientContext,
    config: Arc<H::Config>,
    instance: String,
    clipboard: Arc<H::Clipboard>,
    command_slots: Arc<Semaphore>,
) -> Result<(), ClientExit<H::Error>>
where
    H::Error: Clone + Send + Sync + 'static,
    H::ContentFilterFacts: Send + 'static,
    H::ClientOperation: Send + 'static,
    H::Diagnostics: Send + Sync + 'static,
    H::Config: Send + Sync + 'static,
    H::Clipboard: 'static,
    H::CopyBackend: 'static,
{
    let event_instance = &instance;
    let event_directory = &client_context.data_dir;
    let selected = crate::selected_history::Owner::<H>::new(event_directory, event_instance);
    let language = H::language(&config);
    let mut selection = crate::selection::Selection::default();
    let mut live_output = live_output::Observation::default();
    let mut control_tasks = JoinSet::new();
    let mut delivery_next = tokio::time::Instant::now();
    let (mut pending, mut receipt_batch) = (
        HashMap::<String, crate::queue_model::PendingReceipt>::new(),
        receipt_delivery::Batch::default(),
    );
    let mut images = crate::draft_images::DraftImages::default();
    let (background_tx, mut background_rx) = mpsc::channel(32);
    let mut workers = JoinSet::new();
    let mut send_workers = JoinSet::new();
    let mut read_workers = JoinSet::new();
    let read_slots = Arc::new(Semaphore::new(8));
    let read_cancel = CancellationToken::new();
    let progress_slots = Arc::new(Semaphore::new(1));
    let mut reply_scope = crate::ui_update::SelectedReplyScope::new();
    let mut live_wake = false;
    let mut dirty_threads: HashSet<String> = HashSet::new();
    // Draft operations this client submitted and has not seen settled, per Thread.
    let mut known_submissions: HashMap<String, Vec<crate::queue_model::KnownSubmission>> =
        HashMap::new();
    let mut browser = crate::browser_schedule::Browser::default();
    let mut descendants = crate::lineage_observer::Observer::default();
    let mut view_reads = crate::browser_schedule::Cadence::default();
    let mut refreshing: HashSet<String> = HashSet::new();
    let compose_disconnected = Arc::new(AtomicBool::new(false));
    let mut draft_saver = draft_saver::DraftSaver::new(
        selected,
        language,
        background_tx.clone(),
        compose_disconnected.clone(),
    );
    let clipboard_slots = Arc::new(Semaphore::new(2));
    let mut render_width = 80_u16;
    let mut management = management_state::Management::default();
    let mut external_observation: Option<inspection_external::ExternalObservation> = None;
    let mut pending_external: Option<(u64, inspection_external::ExternalReply)> = None;
    // Frontend receipt ordering is independent of UI update delivery.
    let mut accepted_index: Option<(u64, IndexArgs)> = None;
    let mut accepted_deletion: Option<(u64, ThreadDeleteArgs)> = None;
    let mut pending_index: Option<u64> = None;
    let mut pending_deletion: Option<u64> = None;
    let cancel = CancellationToken::new();
    let mut saved_events = Some(Box::pin(crate::selected_events::wait::<H>(
        event_directory,
        event_instance,
        None,
        false,
    )));
    enum SelectedHistory<Wait, Apply> {
        AwaitingBaseline,
        Waiting { revision: u64, wait: Wait },
        Applying(Apply),
        Recovering,
    }
    let mut preview_scope = None;
    let mut preview_baseline = None;
    let mut selected_history = SelectedHistory::AwaitingBaseline;
    let mut selected_preview_dirty = false;
    let mut selected_facts_dirty = false;
    let mut selected_facts_inflight = None;
    let mut baseline_after_fact: Option<(String, u64)> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut status_session = ProgramStatusSession {
        started: chrono::Utc::now(),
        seen: std::collections::BTreeSet::new(),
    };
    let status_enabled = H::program_status_forced(&config);
    let mut status_dirty = status_enabled;
    let mut status_ready = true;
    let mut status_inflight = false;
    let mut status_epoch = 0u64;
    let mut status_selected: Option<String> = None;
    // The first owner event page is a baseline and schedules the initial read.
    let mut index_pause_dirty = false;
    let mut index_pause_running = false;
    let mut initialize = Some(UiUpdate::Initialize { cwd });
    let mut draft_failure = None;
    let mut compose_unknown = HashMap::<String, UnknownCompose>::new();
    loop {
        while !compose_disconnected.load(Ordering::Acquire)
            && let Some((draft, attachment)) = images.next_release()
        {
            if let Err(error) = H::release_draft_image(selected, &draft, attachment).await {
                status(&updates, None, error).await;
            }
        }
        if index_pause_dirty && !index_pause_running && !updates.backpressured() {
            let data_dir = event_directory.clone();
            let instance = event_instance.clone();
            let sender = background_tx.clone();
            if spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance);
                let result = owner
                    // Only the pause is read, on every index mark: no inventory counts (#743).
                    .call(Command::IndexStatus(
                        shellboy_protocol::command_args::IndexStatusArgs {
                            inventory: false,
                            ..Default::default()
                        },
                    ))
                    .await
                    .map(|status: shellboy_protocol::index_reply::IndexStatus| status.pause_kind);
                let _ = sender.send(BackgroundResult::IndexPause(result)).await;
            }) {
                index_pause_dirty = false;
                index_pause_running = true;
            }
        }
        // Submission work carries its own generation in the send/receipt record.
        selection.retire_generations(|thread| refreshing.contains(thread));
        live_output.retain(selection.active_thread.as_deref(), &selection.generations);
        if let Some(value) = initialize.take() {
            initialize = updates.defer(value);
        }
        if initialize.is_none() {
            receipt_batch.drain(&mut pending, &updates);
        }
        if !compose_disconnected.load(Ordering::Acquire) {
            draft_saver.pump_delivery(&mut draft_failure, &updates);
        }

        while !updates.backpressured() {
            let Some(thread) = dirty_threads
                .iter()
                .find(|thread| {
                    !refreshing.contains(*thread)
                        && (live_wake
                            && selection.active_thread.as_deref() == Some(thread)
                            && reply_scope.upgrade().is_some_and(|scope| {
                                scope.lock().expect("reply demand mutex").pending()
                            })
                            || selection.refresh_ready(thread, tokio::time::Instant::now()))
                })
                .cloned()
            else {
                break;
            };
            let Ok(permit) = read_slots.clone().try_acquire_owned() else {
                break;
            };
            dirty_threads.remove(&thread);
            let ids = crate::queue_model::next_ids(&mut pending, &thread);
            let generation = selection.generations.get(&thread).copied();
            let visible = selection.active_thread.as_deref() == Some(&thread);
            if ids.is_empty() && !visible {
                continue;
            }
            let ticket = if visible {
                live_wake = false;
                reply_scope
                    .upgrade()
                    .map(|scope| scope.lock().expect("reply demand mutex").ticket())
            } else {
                None
            };
            refreshing.insert(thread.clone());
            selection.refresh_started(&thread, tokio::time::Instant::now());
            let tool_scope = visible.then(|| selection.tool_scope.clone()).flatten();
            let known = known_submissions.get(&thread).cloned().unwrap_or_default();
            read_workers.spawn(refresh::run::<H>(
                refresh::Query {
                    data_dir: client_context.data_dir.clone(),
                    instance_id: event_instance.clone(),
                    thread,
                    ids,
                    generation,
                    visible,
                    render_width,
                    known,
                    tool_scope,
                    ticket,
                },
                config.clone(),
                updates.worker(),
                background_tx.clone(),
                read_cancel.clone(),
                permit,
            ));
        }
        if let Some((generation, reason, reason_en)) = browser.take_resync() {
            update(
                &updates,
                UiUpdate::BrowserResync {
                    generation,
                    reason,
                    reason_en,
                },
            )
            .await;
        }
        if updates.closed() {
            break;
        }
        if status_enabled && status_selected != selection.active_thread {
            status_selected = selection.active_thread.clone();
            status_epoch = status_epoch.wrapping_add(1);
            status_dirty = true;
            status_ready = true;
        }
        if status_enabled
            && status_dirty
            && status_ready
            && !status_inflight
            && !updates.backpressured()
        {
            let selected = status_selected.clone();
            let started = status_session.started;
            let seen = status_session.seen.clone();
            let epoch = status_epoch;
            let directory = event_directory.clone();
            let instance = event_instance.clone();
            let sender = background_tx.clone();
            if spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                let result =
                    H::read_program_status(&directory, &instance, selected, started, seen).await;
                let _ = sender
                    .send(BackgroundResult::ProgramStatus { epoch, result })
                    .await;
            }) {
                status_dirty = false;
                status_ready = false;
                status_inflight = true;
            }
        }
        let selected_preview = selection
            .active_thread
            .as_ref()
            .filter(|_| !compose_disconnected.load(Ordering::Acquire))
            .and_then(|thread| {
                selection
                    .generations
                    .get(thread)
                    .map(|generation| (thread.clone(), *generation))
            });
        let baseline = reply_scope.upgrade().and_then(|scope| {
            scope
                .lock()
                .expect("reply demand mutex")
                .history_fence
                .clone()
        });
        if preview_scope != selected_preview {
            selected_preview_dirty = false;
            selected_facts_dirty = selected_preview.is_some();
        }
        if preview_scope != selected_preview || preview_baseline != baseline {
            preview_scope = selected_preview;
            preview_baseline = baseline.clone();
            selected_history = match preview_scope.as_ref().zip(baseline) {
                Some(((thread, _), (after, revision))) => SelectedHistory::Waiting {
                    revision,
                    wait: Box::pin(crate::selected_events::wait_scoped::<H>(
                        event_directory,
                        event_instance,
                        Some(after),
                        false,
                        Some(thread.clone()),
                    )),
                },
                None => SelectedHistory::AwaitingBaseline,
            };
        }
        if !updates.backpressured()
            && let Some((thread, generation)) = &preview_scope
        {
            if selected_preview_dirty
                && read_slots.available_permits() > 0
                && let Some(scope) = reply_scope.upgrade()
            {
                let ticket = {
                    let mut scope = scope.lock().expect("reply demand mutex");
                    scope.wake();
                    scope.ticket()
                };
                let thread = thread.clone();
                let generation = *generation;
                let data_dir = event_directory.clone();
                let instance = event_instance.clone();
                let sender = updates.worker();
                let width = render_width;
                selected_preview_dirty = !spawn_read(
                    &mut read_workers,
                    &read_slots,
                    &selection.cancel,
                    async move {
                        let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance);
                        match refresh::read_preview::<H>(owner, &thread, &instance, width, ticket)
                            .await
                        {
                            Ok(cut) => {
                                update(
                                    &sender,
                                    UiUpdate::SelectedPreview {
                                        thread_id: thread,
                                        generation,
                                        cut: Box::new(cut),
                                    },
                                )
                                .await
                            }
                            Err(error) => status(&sender, Some(thread), error).await,
                        }
                    },
                );
            }
            if selected_facts_dirty
                && selected_facts_inflight.is_none()
                && let Ok(permit) = read_slots.clone().try_acquire_owned()
            {
                selected_facts_dirty = false;
                selected_facts_inflight = Some(*generation);
                let query = refresh::FactQuery {
                    data_dir: event_directory.clone(),
                    instance_id: event_instance.clone(),
                    thread: thread.clone(),
                    generation: *generation,
                    epoch: selection.progress_epoch,
                    // Without a scoped baseline, the ordinary wait still refreshes pending.
                    unscoped_pending: matches!(selected_history, SelectedHistory::AwaitingBaseline)
                        .then(|| known_submissions.get(thread).cloned().unwrap_or_default()),
                    ids: crate::queue_model::next_ids(&mut pending, thread),
                };
                read_workers.spawn(refresh::facts::<H>(
                    query,
                    config.clone(),
                    updates.worker(),
                    background_tx.clone(),
                    selection.cancel.clone(),
                    permit,
                ));
            }
        }
        actions.enable_cancel(control_tasks.is_empty());
        let refresh_deadline = selection.refresh_deadline(&dirty_threads, &refreshing);
        let live_deadline = live_output.deadline();
        let browser_deadline = view_reads.deadline(&browser, &descendants);
        tokio::select! {
            _=tokio::time::sleep_until(browser_deadline.unwrap_or_else(||tokio::time::Instant::now()+Duration::from_secs(86400))),
                if browser_deadline.is_some() && !updates.backpressured() && read_slots.available_permits()>0=>{
                if let Ok(permit)=read_slots.clone().try_acquire_owned()
                    && let Some(tickets)=view_reads.take(&mut browser,&mut descendants,tokio::time::Instant::now()) {
                    let directory=event_directory.clone();let instance=event_instance.clone();let results=background_tx.clone();
                    let progress_slots=progress_slots.clone();let stop=read_cancel.clone();
                    read_workers.spawn(async move {
                        let _permit=permit;
                        let result=view_read::read(&crate::selected_history::Owner::<H>::new(&directory, &instance),&tickets,language,progress_slots,stop).await;
                        let _=results.send(BackgroundResult::ViewFacts {tickets,result:result.map(Box::new)}).await;
                    });
                }
            },
            _=tokio::time::sleep_until(live_deadline.unwrap_or_else(||tokio::time::Instant::now()+Duration::from_secs(86400))),
                if live_deadline.is_some() && !updates.backpressured() && read_slots.available_permits()>0=>{
                if let Ok(permit)=read_slots.clone().try_acquire_owned()
                    && let Some(ticket)=live_output.take(tokio::time::Instant::now()) {
                    let data_dir=event_directory.clone();let instance=event_instance.clone();let results=background_tx.clone();
                    read_workers.spawn(async move {
                        let _permit=permit;
                        let owner=crate::selected_history::Owner::<H>::new(&data_dir, &instance);
                        let result=tokio::select! {biased;_=ticket.stop.cancelled()=>Err("Live output view closed".into()),r=live_output::read(&owner,&ticket)=>r};
                        let _=results.send(BackgroundResult::LivePreview {ticket,result}).await;
                    });
                }
            },
            _=tokio::time::sleep_until(refresh_deadline.unwrap_or_else(||tokio::time::Instant::now()+Duration::from_secs(86400))),
                if refresh_deadline.is_some() && !updates.backpressured() && read_slots.available_permits()>0=>{},
            _=tokio::task::yield_now(),if receipt_batch.active() && updates.main_slot()=> {},
            completed=control_tasks.join_next(),if !control_tasks.is_empty()=> {
                actions.complete_cancel();
                match completed {
                    Some(Ok((thread_id, Err(error)))) => status(&updates, Some(thread_id), error).await,
                    Some(Err(_)) => {
                        status(
                            &updates,
                            None,
                            i18n::local!(language, "中断処理の観測が失敗しました。対象状態を確認してください", "Interrupt observation failed. Check the target state"),
                        )
                        .await
                    }
                    _ => {}
                }
            },
            _=updates.notified()=> {
                updates.flush();
                delivery_next=tokio::time::Instant::now()+Duration::from_millis(5);
            },
            _=tokio::time::sleep_until(delivery_next),if updates.pending()=> {
                updates.flush();
                delivery_next=tokio::time::Instant::now()+Duration::from_millis(5);
            },
            action=crate::action_channel::recv_with_admission(&mut actions, !updates.backpressured())=> {
                let Some(action) = action else {
                    break;
                };
                let mut action = action;
                let mut submission = None;
                let mut context = None;
                let mut native_caches = None;
                let action = loop {
                    match action {
                        UiAction::NativeMemoryObservation { action: inner, caches } => {
                            action = *inner;
                            native_caches = Some(caches);
                        }
                        UiAction::SubmittedCommand {
                            submission: input,
                            action: inner,
                        } => {
                            submission = Some(input);
                            action = *inner;
                        }
                        UiAction::ManagementIntent {
                            context: owner,
                            action: inner,
                        } => {
                            context = Some(owner);
                            action = *inner;
                        }
                        action => break action,
                    }
                };
                let (action, expected_copy_hash) = match action {
                    UiAction::CopySelected { node_id, code_block, source_hash } =>
                        (UiAction::Copy { node_id, code_block }, Some(source_hash)),
                    UiAction::ConfirmedIndex { command, attempt } => {
                        let args = match &command {
                            Command::IndexBackfill(args) | Command::IndexRetry(args) | Command::IndexRebuild(args) => Some(args),
                            _ => None,
                        };
                        if !accepted_index.take().is_some_and(|(id, saved)| id == attempt && args == Some(&saved)) {
                            management_status(&updates, context.clone(), i18n::local!(language, "索引確認が古くなりました。再確認してください", "Index confirmation is stale. Confirm again")).await;
                            continue;
                        }
                        (UiAction::Manage(command), None)
                    }
                    other => (other, None),
                };
                let has_submission = submission.is_some();
                if compose_disconnected.load(Ordering::Acquire) && !matches!(action, UiAction::ReconnectCompose | UiAction::Quit | UiAction::ForceQuit | UiAction::WaitForShutdown) {
                    let text = i18n::local!(language, "接続が切れました。/reconnect または /quit を使用してください", "Disconnected. Use /reconnect or /quit");
                    match action {
                        UiAction::PasteImage { pin, draft_id, revision, .. } => {
                            settle_paste(&updates, submission, pin, draft_id, revision, Err(H::error(ErrorCode::IoFailed, text))).await;
                        }
                        UiAction::Send { draft_id, revision, .. } | UiAction::SendEdited { draft_id, revision, .. } => {
                            update(&updates, UiUpdate::Receipt { draft_id: draft_id.clone(), revision, thread_id: None, status: ReceiptStatus::Failed, message: Some(text.into()) }).await;
                        }
                        UiAction::SaveDraft { thread_id, .. } => {
                            update(&updates, UiUpdate::StorageFailed { thread_id: thread_id.clone(), message: text.into() }).await;
                        }
                        _ => status(&updates, None, text).await,
                    }
                    continue;
                }
                match action {
                    UiAction::ReconnectCompose => {
                        if !compose_disconnected.load(Ordering::Acquire) { continue; }
                        let result = reconcile_compose(selected, &updates, &mut compose_unknown, &mut known_submissions, &mut images, &mut selection, &mut dirty_threads).await;
                        match result {
                            Ok(()) => {
                                if saved_events.is_none() {
                                    saved_events = Some(Box::pin(crate::selected_events::wait::<H>(event_directory, event_instance, None, false)));
                                    preview_scope = None;
                                    selected_history = SelectedHistory::AwaitingBaseline;
                                }
                                compose_disconnected.store(false, Ordering::Release);
                                status(&updates, None, i18n::local!(language, "再接続しました。未確認の操作は再送していません", "Reconnected. Unconfirmed writes were not replayed")).await;
                            }
                            Err(error) => status(&updates, None, format!("/reconnect: {:?}: {}", H::error_code(&error), H::error_message(&error).to_owned())).await,
                        }
                    }
                    UiAction::CopySelected { .. } | UiAction::ConfirmedIndex { .. } => unreachable!("selection normalized before dispatch"),
                    UiAction::NativeMemoryObservation { .. } | UiAction::SubmittedCommand { .. } | UiAction::ManagementIntent { .. } => {
                        unreachable!("only one UI submission wrapper is emitted")
                    }
                    UiAction::Quit => break,
                    UiAction::SelectedViewRestored { thread_id, generation } => {
                        if selection.active_thread.as_deref() == Some(&thread_id)
                            && selection.generations.get(&thread_id) == Some(&generation)
                        {
                            if let Some(scope) = reply_scope.upgrade() {
                                scope.lock().expect("reply demand mutex").wake();
                            }
                            live_wake = true;
                            dirty_threads.insert(thread_id);
                        }
                    }
                    UiAction::RenderWidth { width } => {
                        render_width = width.max(1);
                        if let Some(thread) = &selection.active_thread {
                            if let Some(scope) = reply_scope.upgrade() {
                                scope.lock().expect("reply demand mutex").wake();
                            }
                            live_wake = true;
                            dirty_threads.insert(thread.clone());
                        }
                    }
                    UiAction::LoadReceived{thread_id,cursor}=>{
                        let selected_dir=client_context.data_dir.clone();let instance=event_instance.clone();let sender=updates.worker();
                        let reply_context=context.clone();
                        if !spawn_read(&mut read_workers,&read_slots,&read_cancel,async move{
                            match received::list(&crate::selected_history::Owner::<H>::new(&selected_dir, &instance),language,thread_id,cursor).await{
                                Ok((title,fields))=>management_update(&sender,reply_context,UiUpdate::ReceivedList{title,fields}).await,
                                Err(error)=>management_status(&sender,reply_context,error).await,
                            }
                        }){management_status(&updates,context,i18n::local!(language, "読取り枠が満杯です。再操作してください", "Read capacity is full. Try again")).await;}
                    }
                    UiAction::LoadModels {
                        connection,
                        request_id,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let token = read_cancel.child_token();
                        if !spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                            let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance);
                            let result = tokio::select! { biased;
                                _ = token.cancelled() => return,
                                result = owner.call::<shellboy_protocol::thread_reply::ModelListResult>(Command::ModelList(ModelListArgs {
                                    connection: Some(connection), thread_id: None,
                                })) => result,
                            }
                            .map_err(|error| error.to_string())
                            .map(|result| result.models);
                            update(&sender, UiUpdate::Models { request_id, completed_at: chrono::Utc::now(), result }).await;
                        }) {
                            update(
                                &updates,
                                UiUpdate::Models {
                                    request_id,
                                    completed_at: chrono::Utc::now(),
                                    result: Err(
                                        i18n::local!(language, "取得キューが満杯です。Ctrl+Rで再取得してください", "The read queue is full. Ctrl+R retries").into()
                                    ),
                                },
                            )
                            .await;
                        }
                    }
                    UiAction::InterruptTurn {thread_id,turn_id} => {
                        if !control_tasks.is_empty() {status(&updates,Some(thread_id),i18n::local!(language, "中断操作を処理中です。状態を確認して再操作してください", "An interrupt is being processed. Check its state, then try again")).await;continue;}
                        let data_dir=client_context.data_dir.clone();
                        let instance=event_instance.clone();
                        control_tasks.spawn(async move {
                            let result=(crate::selected_history::Owner::<H>::new(&data_dir, &instance)).call::<TurnInterruptResult>(Command::TurnInterrupt(TurnTarget {turn_id})).await.map(|_|());
                            (thread_id,result)
                        });
                    }
                    UiAction::CancelMessages {message_ids,target} => {
                        let Ok(permit)=command_slots.clone().try_acquire_owned() else {status(&updates,target.thread_id.clone(),i18n::local!(language, "取消キューが満杯です。未受付です", "The cancel queue is full. Request not accepted")).await;continue;};
                        let data_dir=event_directory.clone();let instance=event_instance.clone();let sender=updates.worker();
                        let draft_bytes=H::draft_bytes(&config);
                        spawn_work(&mut workers,permit,async move {message_queue::cancel(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),language,draft_bytes,&sender,target,message_ids).await;});
                    }
                    UiAction::RestoreArchive {archive_id,target} => {
                        let data_dir=event_directory.clone();let instance=event_instance.clone();let sender=updates.worker();let rejected=target.thread_id.clone();
                        if !spawn_read(&mut read_workers,&read_slots,&read_cancel,async move {message_queue::restore(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),language,&sender,target,archive_id).await;}) {status(&updates,rejected,i18n::local!(language, "復元キューが満杯です。再操作してください", "The restore queue is full. Try again")).await;}
                    }
                    UiAction::ListRestore {thread_id,generation,request_id} => {
                        let data_dir=event_directory.clone();let instance=event_instance.clone();let sender=updates.worker();let rejected=thread_id.clone();
                        if !spawn_read(&mut read_workers,&read_slots,&read_cancel,async move {
                            match message_queue::archives(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),language,thread_id.clone()).await {
                                Ok(entries)=>update(&sender,UiUpdate::RestoreArchives {thread_id,generation,request_id,entries,error:None}).await,
                                Err(error)=>update(&sender,UiUpdate::RestoreArchives {thread_id,generation,request_id,entries:vec![],error:Some(error.to_string())}).await,
                            }
                        }) {status(&updates,rejected,i18n::local!(language, "下書き一覧の取得キューが満杯です", "The draft-list read queue is full")).await;}
                    }
                    UiAction::Send {
                        generation, selection_revision, snapshot, reply_scope: scope,
                        draft_id,
                        revision,
                        thread_id,
                        cwd,
                        text,
                        attachments,
                        connection,
                        model,
                        effort,
                    } => {
                        let diagnostics = diagnostics.clone();
                        selection.active_draft = Some(draft_id.clone());
                        reply_scope = scope;
                        selection.active_thread = thread_id.clone();
                        let mut known = thread_id.as_ref().and_then(|thread| known_submissions.get(thread)).cloned().unwrap_or_default();
                        let projection_stop = cancel.clone();
                        images.begin_send(&draft_id, &attachments);
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let draft_bytes = H::draft_bytes(&config);
                        let sender = background_tx.clone();
                        send_workers.spawn(async move {
                            let trace_thread = thread_id.as_deref().map(str::to_owned);
                            let ids = attachments
                                .iter()
                                .map(|attachment| attachment.id.clone())
                                .collect();
                            let result = async {
                                let cwd = cwd.into_os_string().into_string().map_err(|_| {
                                    H::error(
                                        ErrorCode::InvalidArgument,
                                        "Thread cwd must be valid Unicode",
                                    )
                                })?;
                                let snapshot=message_queue::submission_snapshot::<H>(snapshot,&draft_id,revision,&text,&attachments,None,draft_bytes)?;
                                let command =
                                    Command::DraftSubmit(Box::new(DraftSubmitArgs {
                                        external_send: None,
                                        expected_thread_revision: thread_id.as_ref().map(|_| selection_revision),
                                        expected_source_message: None,

                                        thread_id,
                                        create: ThreadCreateArgs { agents: None, connection, cwd: Some(cwd), model, effort, parent_thread_id: None },
                                        draft: Box::new(snapshot),
                                        deliver: Deliver::Next,
                                     }));
                                submit_announced::<H>(&data_dir, &instance, command, &sender, &diagnostics, trace_thread.as_deref(), &draft_id, revision, &mut known).await
                            }.await;
                            let projection=match &result {
                                Ok(value)=>post_commit_projection(&projection_stop,
                                    HistoryReader::saved(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),language,render_width,known,(draft_id.clone(),revision),generation,value)).await,
                                Err(_)=>None,
                            };
                            let _ = sender
                                .send(BackgroundResult::Sent {
                                    generation, projection: projection.map(|result| result.map(Box::new)),
                                    draft_id,
                                    revision,
                                    attachments: ids,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::SelectAgents { request_id, draft_id, generation, args } => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            let error=H::error(ErrorCode::InvalidState,"設定の変更キューが満杯です");
                            command_outcome::<(), _, _>(&updates,submission,&Err(error.clone())).await;
                            update(&updates,UiUpdate::AgentsSelected { request_id,draft_id,generation,result:Err(error) }).await;
                            continue;
                        };
                        let data_dir=event_directory.clone();let instance=event_instance.clone();
                        let sender=updates.worker();
                        spawn_work(&mut workers,permit,async move {
                            let result=(crate::selected_history::Owner::<H>::new(&data_dir, &instance)).call::<ThreadDetails>(Command::ThreadCreate(args)).await;
                            command_outcome(&sender,submission,&result).await;
                            update(&sender,UiUpdate::AgentsSelected {request_id,draft_id,generation,result:result.map(|details| details.thread_id)}).await;
                        });
                    }
                    UiAction::Command(Command::ThreadSet(args)) => {
                        let target = args
                            .thread_id
                            .clone()
                            .or_else(|| selection.active_thread.clone());
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            command_outcome::<(), _, _>(
                                &updates,
                                submission,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "設定の変更キューが満杯です。完了後に再操作してください",
                                )),
                            )
                            .await;
                            if !has_submission {
                                status(
                                    &updates,
                                    target,
                                    i18n::local!(language, "設定の変更キューが満杯です。完了後に再操作してください", "The settings-change queue is full. Wait for completion, then try again"),
                                )
                                .await;
                            }
                            continue;
                        };
                        status(&updates, target.clone(), crate::text_width::glyphs::select(i18n::local!(language, "設定を反映中…", "Applying settings…"), i18n::local!(language, "設定を反映中.", "Applying settings."))).await;
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let result =
                                (crate::selected_history::Owner::<H>::new(&data_dir, &instance)).call::<ThreadDetails>(Command::ThreadSet(args)).await;
                            command_outcome(&sender, submission, &result).await;
                            match result {
                                Ok(details) => {
                                    let thread = details.thread_id.clone();
                                    let message = ui_diagnostics::settings_changed(language, &details.connection, &details.model);
                                    status(&sender, Some(thread), message).await;
                                }
                                Err(error) => {
                                    if !has_submission {
                                        status(&sender, target, error).await;
                                    }
                                }
                            }
                        });
                    }
                    // Thread list Ctrl+A: archive (or unarchive) with descendants, then
                    // report the count in the list notice. The row itself leaves or
                    // joins the list through the ordinary changed-Thread patch.
                    UiAction::ArchiveThreads { thread_id, archive } => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            update(&updates, UiUpdate::ThreadsArchived { archive, result: Err(H::error(ErrorCode::InvalidState, i18n::local!(language, "操作キューが満杯です。完了後に再操作してください", "The operation queue is full. Wait for completion, then try again"))) }).await;
                            continue;
                        };
                        let data_dir = client_context.data_dir.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let result = crate::selected_browser::Browser::from_owner(crate::selected_history::Owner::<H>::new(&data_dir, &instance))
                                .set_archived(thread_id, archive).await;
                            update(&sender, UiUpdate::ThreadsArchived { archive, result }).await;
                        });
                    }
                    // Human /retry is an action on the current conversation. F8
                    // Manage(RunRetry) remains an explicit inspectable report.
                    UiAction::Command(Command::RunRetry(args)) => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            command_outcome::<(), _, _>(
                                &updates,
                                submission,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "再試行の準備キューが満杯です。完了後に再操作してください",
                                )),
                            )
                            .await;
                            if !has_submission {
                                status(
                                    &updates,
                                    selection.active_thread.clone(),
                                    i18n::local!(language, "再試行の準備キューが満杯です。完了後に再操作してください", "The retry-preparation queue is full. Wait for completion, then try again"),
                                )
                                .await;
                            }
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = selection.active_thread.clone();
                        spawn_work(&mut workers, permit, async move {
                            let result = (crate::selected_history::Owner::<H>::new(&data_dir, &instance)).call::<Value>(Command::RunRetry(args)).await;
                            command_outcome(&sender, submission, &result).await;
                            match result {
                                Ok(_) => {
                                    status(&sender, target, i18n::local!(language, "同じ内容で再試行を受け付けました", "Retry accepted with the same content")).await
                                }
                                Err(error) => {
                                    if !has_submission {
                                        status(&sender, target, error).await;
                                    }
                                }
                            }
                        });
                    }
                    UiAction::ThreadDeletion { request_id, args, execute, .. } => {
                        if execute {
                            let accepted = accepted_deletion.take().is_some_and(|(preview_id, saved)|
                                request_id == preview_id.wrapping_add(1)
                                    && saved.thread_id == args.thread_id
                                    && saved.descendants == args.descendants);
                            if !accepted {
                                update(&updates, UiUpdate::ThreadDeletion { request_id, args, execute, result: Err(H::error(ErrorCode::InvalidState, "削除確認が古くなりました。再確認してください")) }).await;
                                continue;
                            }
                        } else {
                            accepted_deletion = None;
                            pending_deletion = Some(request_id);
                        }
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let results = background_tx.clone();
                        let action_args = args.clone();
                        let refusal_args = args.clone();
                        let work = async move {
                            let result = thread_deletion::guard::<H, _>(
                                thread_deletion::run(crate::selected_history::Owner::<H>::new(&data_dir, &instance), action_args, execute),
                                language,
                            )
                            .await;
                            let _ = results.send(BackgroundResult::ThreadDeletion { request_id, args, execute, result }).await;
                        };
                        if execute {
                            let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                                // The work future owns its arguments but has not polled or mutated.
                                drop(work);
                                update(&updates, UiUpdate::ThreadDeletion { request_id, args: refusal_args, execute, result: Err(H::error(ErrorCode::InvalidState, "操作キューが満杯です。削除は未受付です")) }).await;
                                continue;
                            };
                            spawn_work(&mut workers, permit, work);
                        } else if !spawn_read(&mut read_workers, &read_slots, &read_cancel, work) {
                            update(&updates, UiUpdate::ThreadDeletion { request_id, args: refusal_args, execute, result: Err(H::error(ErrorCode::InvalidState, "読取りキューが満杯です。削除確認を再操作してください")) }).await;
                        }
                    }
                    UiAction::ExternalObserved { generation } => {
                        if management.accepts(generation) && pending_external.as_ref().is_some_and(|(id, _)| *id == generation)
                            && let Some((_, reply)) = pending_external.take() {
                            let identity = reply.identity.clone();
                            inspection_external::completed_observation(&mut external_observation, &identity, reply, true, false);
                        }
                    }
                    UiAction::ClientOperation(operation) => {
                        let notice_owner = management::NoticeOwner::capture(
                            context.as_ref(), submission.as_ref(),
                            selection.active_thread.as_deref(), selection.active_draft.as_deref(),
                        );
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            management_status(&updates, context, i18n::local!(language, "操作キューが満杯です。未受付です", "The operation queue is full. Request not accepted")).await;
                            continue;
                        };
                        let generation = management.next_generation();
                        let scope = external_owner(context.as_ref());
                        let crate::host::ClientOperationFacts { title, mutation, observation } =
                            H::client_operation_facts(&operation, language, scope.as_deref().map(|owner| (owner, generation)));
                        let external = observation
                            .map(|identity| {
                                let kind = crate::observation_notice::ObservationKind::StandaloneClient;
                                let previous = inspection_external::retained_result(&external_observation, &identity, kind);
                                (identity, kind, previous)
                            });
                        let client_context = client_context.clone();
                        let body_bytes = H::body_cache_bytes(&config);
                        let sender = background_tx.clone();
                        let outcomes = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let completion = H::execute_client_operation(*operation, client_context.config_path.as_deref(), &client_context.data_dir, &client_context.cwd).await;
                            let success = completion.as_ref().is_ok_and(|completion| completion.success);
                            let response = completion.map(|completion| {
                                let mut value = Value::Object(completion.fields);
                                if let Some(code) = completion.exit_code { value["exit_code"] = code.into(); }
                                value["ok"] = completion.success.into();
                                value["client_observation"] = serde_json::json!({
                                    "completed_at": chrono::Utc::now().to_rfc3339(),
                                    "scope": "standalone client result",
                                    "refresh": "Reopen the same F8 form to read again; an explicit mutation or exec can repeat work and costs",
                                });
                                value
                            });
                            if mutation && let Some(owner) = notice_owner {
                                update(&outcomes, owner.update(format!("{title}{}{}", crate::text_width::glyphs::separator(), if success {i18n::local!(language, "処理結果を受信", "Result received")} else {crate::text_width::glyphs::select(i18n::local!(language, "失敗 · 詳細を確認してください", "Failed · Check details"), i18n::local!(language, "失敗 | 詳細を確認してください", "Failed | Check details"))}))).await;
                            }
                            let (external, result) = prepare_external::<H>(language,response, body_bytes, external).await;
                            let _ = sender.send(BackgroundResult::Command { external, work_status: false, context, generation, title, result }).await;
                        });
                    }
                    UiAction::SubmitTypedReply { request_id, reply } => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            let error = H::error(ErrorCode::InvalidState, i18n::local!(language,
                                "操作キューが満杯です。完了後に再操作してください",
                                "The command queue is full. Try again after it clears"));
                            update(&updates, UiUpdate::TypedReplyOutcome { request_id, result: Err(error) }).await;
                            continue;
                        };
                        let data_dir = client_context.data_dir.clone();
                        let instance = event_instance.clone();
                        let outcomes = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let command = Command::MessageReply(shellboy_protocol::command_args::MessageReplyArgs::Typed(reply));
                            let result = crate::selected_history::Owner::<H>::new(&data_dir, &instance)
                                .call::<serde_json::Value>(command).await.map(|_| ());
                            update(&outcomes, UiUpdate::TypedReplyOutcome { request_id, result }).await;
                        });
                    }
                    UiAction::Command(command) | UiAction::Manage(command) => {
                        let title = H::command_title(&command, language);
                        let mutation = !command.is_read_only();
                        let notice_owner = management::NoticeOwner::capture(
                            context.as_ref(),
                            submission.as_ref(),
                            selection.active_thread.as_deref(),
                            selection.active_draft.as_deref(),
                        );
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            let error = H::error(
                                ErrorCode::InvalidState,
                                "操作キューが満杯です。完了後に再操作してください",
                            );
                            command_outcome::<(), _, _>(&updates, submission, &Err(error.clone())).await;
                            if mutation {
                                if let Some(owner) = notice_owner {
                                    update(
                                        &updates,
                                        owner.update(ui_diagnostics::not_accepted(language, &title, H::error_message(&error))),
                                    )
                                    .await;
                                }
                            } else if !has_submission {
                                management_status(&updates, context.clone(), H::error_message(&error).to_owned()).await;
                            }
                            continue;
                        };
                        let generation = management.next_generation();
                        let stop = matches!(command, Command::RunStop(_));
                        let work_status = management::work_status(&command);
                        management.dispatched(generation, management_state::Shown::of(&command, &title, &context, work_status));
                        let body_bytes = H::body_cache_bytes(&config);
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        let outcomes = updates.worker();
                        let observe = management.observe(&command);
                        let memory_observation = matches!(&command, Command::Status(args) if args.memory);
                        let external = memory_observation.then(|| external_owner(context.as_ref())
                            .and_then(|owner| inspection_external::request_identity(&owner, &command, generation))
                            .map(|identity| {
                                let kind = crate::observation_notice::ObservationKind::NativeMemory;
                                let previous = inspection_external::retained_result(&external_observation, &identity, kind);
                                (identity, kind, previous)
                            })).flatten();
                        let data_dir = client_context.data_dir.clone();
                        spawn_work(&mut workers, permit, async move {
                            let response = H::request_management(crate::selected_history::Owner::<H>::new(&data_dir, &instance), command, observe).await;
                            let outcome = response.as_ref().map_err(Clone::clone).and_then(|admission| {
                                admission.result.as_ref().map(|_| ()).map_err(|failure| failure.error.clone())
                            });
                            command_outcome(&outcomes, submission, &outcome).await;
                            if mutation && let Some(owner) = notice_owner {
                                update(&outcomes, owner.update(management::admission_notice::<H>(language, &title, stop, &response))).await;
                            }
                            let mut response = response.map(management::admission_fields::<H>);
                            if memory_observation && let Ok(value) = &mut response {
                                value["client_observation"] = serde_json::json!({
                                    "completed_at": chrono::Utc::now().to_rfc3339(),
                                    "scope": "native memory observation, not an atomic snapshot",
                                    "refresh": "Repeat status --memory explicitly to observe again",
                                });
                                if let Some(caches) = native_caches {
                                    value["client_observation"]["native_caches"] = caches;
                                }
                            }
                            let (external, result) =
                                prepare_external::<H>(language,response, body_bytes, external).await;
                            let _ = sender
                                .send(BackgroundResult::Command { external,
                                    work_status,
                                    context,
                                    generation,
                                    title,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::ReloadAttachments { thread_id } => {
                        let notice_owner = management::NoticeOwner::capture(
                            context.as_ref(),
                            submission.as_ref(),
                            selection.active_thread.as_deref(),
                            selection.active_draft.as_deref(),
                        );
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            let error = H::error(
                                ErrorCode::InvalidState,
                                "添付操作を準備中です。完了後に再操作してください",
                            );
                            command_outcome::<(), _, _>(&updates, submission, &Err(error.clone())).await;
                            if let Some(owner) = notice_owner {
                                update(
                                    &updates,
                                    owner.update(ui_diagnostics::not_accepted(language, i18n::local!(language, "添付再読込", "Reload attachments"), H::error_message(&error))),
                                )
                                .await;
                            }
                            continue;
                        };
                        let generation = management.next_generation();
                        let body_bytes = H::body_cache_bytes(&config);
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        let outcomes = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let title = ui_diagnostics::attachments_reloaded(language, &thread_id);
                            let response = crate::selected_history::Owner::<H>::new(&data_dir, &instance).call::<shellboy_protocol::attachment_reply::AttachmentReloadResult>(Command::AttachmentReload(AttachmentReloadArgs { thread_id })).await.and_then(|result| serde_json::to_value(result).map_err(|_| {
                                H::error(ErrorCode::ProtocolMismatch, "Invalid attachment reload response")
                            }));
                            command_outcome(&outcomes, submission, &response).await;
                            if let Some(owner) = notice_owner {
                                update(
                                    &outcomes,
                                    owner.update(management::reload_notice::<H>(language,&title,&response)),
                                )
                                .await;
                            }
                            let result =
                                prepare_management::<H>(language,response, body_bytes)
                                    .await;
                            let _ = sender
                                .send(BackgroundResult::Command { external:None,
                                    work_status: false,
                                    context,
                                    generation,
                                    title,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::IndexPreview { args, attempt } => {
                        accepted_index = None;
                        pending_index = Some(attempt);
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            management_update(
                                &updates,
                                context.clone(),
                                UiUpdate::IndexPreviewFailed { args, attempt, error: i18n::local!(language, "索引操作を準備中です。完了後に再操作してください", "Preparing an index operation. Wait for completion, then try again").into() },
                            )
                            .await;
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        spawn_work(&mut workers, permit, async move {
                            let result = crate::selected_history::Owner::<H>::new(&data_dir, &instance)
                                .call::<Value>(Command::IndexPreview(args.clone())).await;
                            let captured_at = chrono::Utc::now();
                            let result = match result {
                                Ok(value) => {
                                    let preview_args = args.clone();
                                    H::projection_work(move || management::index_preview_confirmation_in(language, &preview_args, &value, captured_at)).await
                                }
                                Err(error) => Err(error),
                            };
                            let _ = sender
                                .send(BackgroundResult::IndexPreview {
                                    context,
                                    args,
                                    attempt,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::LoadBranches { thread_id, request_id, cursor } => {
                        let append = cursor.is_some();
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            update(
                                &updates,
                                UiUpdate::BranchesLoaded {
                                    request_id,
                                    append,
                                    result: Err(i18n::local!(language, "履歴操作を準備中です。完了後に再操作してください", "Preparing a history operation. Wait for completion, then try again").into()),
                                },
                            )
                            .await;
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        spawn_work(&mut workers, permit, async move {
                            let result = load_branches(&crate::selected_history::Owner::<H>::new(&data_dir, &instance), &thread_id, cursor).await;
                            let _ = sender
                                .send(BackgroundResult::Branches { request_id, append, result })
                                .await;
                        });
                    }
                    UiAction::Rewind { request_id, args } => {
                        // #246: the dry run for the confirmation, then the real
                        // rewind; both are the owner's `thread.rewind`.
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            let message = i18n::local!(language, "履歴操作を準備中です。完了後に再操作してください", "Preparing a history operation. Wait for completion, then try again");
                            command_outcome::<(), _, _>(&updates, submission, &Err(H::error(ErrorCode::InvalidState, message))).await;
                            update(&updates, UiUpdate::RewindResult { request_id, args, result: Err(message.into()) }).await;
                            continue;
                        };
                        let command = Command::ThreadRewind(args.clone());
                        let observe = management.observe(&command);
                        let instance = event_instance.clone();
                        let outcomes = updates.worker();
                        let data_dir = client_context.data_dir.clone();
                        spawn_work(&mut workers, permit, async move {
                            let response = H::request_management(crate::selected_history::Owner::<H>::new(&data_dir, &instance), command, observe).await;
                            let result = response.and_then(|admission| match admission.result {
                                Ok(_) => Ok(management::admission_fields::<H>(admission)),
                                Err(failure) => Err(failure.error),
                            });
                            command_outcome(&outcomes, submission, &result).await;
                            update(&outcomes, UiUpdate::RewindResult { request_id, args, result: result.map_err(|error| H::error_message(&error).to_owned()) }).await;
                        });
                    }
                    UiAction::LoadEditRequest {
                        thread_id,
                        node_id,
                        generation,
                        draft_revision,
                    } => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            command_outcome::<(), _, _>(
                                &updates,
                                submission,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "履歴操作を準備中です。完了後に再操作してください",
                                )),
                            )
                            .await;
                            if !has_submission {
                                status(
                                    &updates,
                                    None,
                                    i18n::local!(language, "履歴操作を準備中です。完了後に再操作してください", "Preparing a history operation. Wait for completion, then try again"),
                                )
                                .await;
                            }
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        let outcomes = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let result = load_edit_request(&crate::selected_history::Owner::<H>::new(&data_dir, &instance), &thread_id, &node_id).await;
                            command_outcome(&outcomes, submission, &result).await;
                            if has_submission && result.is_err() {
                                return;
                            }
                            let _ = sender
                                .send(BackgroundResult::EditRequest {
                                    thread_id,
                                    node_id,
                                    generation,
                                    draft_revision,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::SendEdited {
                        generation, selection_revision, snapshot, reply_scope: scope,
                        draft_id,
                        revision,
                        source_thread_id,
                        source_node_id,
                        text,
                        attachments,
                        cwd,
                        connection,
                        model,
                        effort,
                    } => {
                        let diagnostics = diagnostics.clone();
                        selection.active_draft = Some(draft_id.clone());
                        reply_scope = scope;
                        selection.active_thread = None;
                        let mut known = Vec::new();
                        let projection_stop = cancel.clone();
                        images.begin_send(&draft_id, &attachments);
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let draft_bytes = H::draft_bytes(&config);
                        let sender = background_tx.clone();
                        send_workers.spawn(async move {
                            let trace_thread = Some(source_thread_id.clone());
                            let ids = attachments.iter().map(|a| a.id.clone()).collect();
                            let result = async {
                                let snapshot=message_queue::submission_snapshot::<H>(snapshot,&draft_id,revision,&text,&attachments,Some((&source_thread_id,&source_node_id)),draft_bytes)?;
                                let cwd = match cwd.into_os_string().into_string() {
                                    Ok(cwd) => cwd,
                                    Err(_) => {
                                        // Preserve edited-input error precedence without revalidating successful sends.
                                        H::validate_draft(&snapshot, crate::host::DraftValidation::EditedInputs)?;
                                        return Err(H::error(ErrorCode::InvalidArgument, "Thread cwd must be valid Unicode"));
                                    }
                                };
                                let command = Command::DraftSubmit(Box::new(DraftSubmitArgs {
                                    external_send: None,
                                    thread_id: Some(source_thread_id),
                                    expected_thread_revision: Some(selection_revision),
                                    expected_source_message: snapshot.edit.as_ref().map(|edit| edit.node_id.clone()),
                                    create: ThreadCreateArgs { agents: None, cwd: Some(cwd), connection, model, effort, parent_thread_id: None },
                                    draft: Box::new(snapshot),
                                    deliver: Deliver::Next,
                                 }));
                                submit_announced::<H>(&data_dir, &instance, command, &sender, &diagnostics, trace_thread.as_deref(), &draft_id, revision, &mut known).await
                            }.await;
                            let projection=match &result {
                                Ok(value)=>post_commit_projection(&projection_stop,
                                    HistoryReader::saved(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),language,render_width,known,(draft_id.clone(),revision),generation,value)).await,
                                Err(_)=>None,
                            };
                            let _ = sender
                                .send(BackgroundResult::Sent {
                                    generation, projection: projection.map(|result| result.map(Box::new)),
                                    draft_id,
                                    revision,
                                    attachments: ids,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::WaitForShutdown | UiAction::ForceQuit => {
                        status(
                            &updates,
                            None,
                            i18n::local!(language, "終了操作は /quit または Ctrl+Q の後に選択してください", "Select shutdown actions after /quit or Ctrl+Q"),
                        )
                        .await
                    }
                    UiAction::RestoreSnapshot {
                        draft_id,
                        revision,
                        node_id,
                        thread_id,
                        expected_revision,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let rejected = submission.clone();
                        if !spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                            let result = selected_message_source(&crate::selected_history::Owner::<H>::new(&data_dir, &instance), &thread_id, &node_id).await;
                            command_outcome(&sender, submission, &result).await;
                            match result {
                                Ok(source) => {
                                    update(
                                        &sender,
                                        UiUpdate::RestoredSnapshot {
                                            draft_id,
                                            revision,
                                            expected_revision,
                                            source: shellboy_protocol::draft::RestoredSource { message_id: source.message_id, selection_revision: source.selection_revision },
                                            text: source.text,
                                            attachments: source.attachments,
                                        },
                                    )
                                    .await
                                }
                                Err(error) => {
                                    if !has_submission {
                                        status(&sender, None, error).await;
                                    }
                                }
                            }
                        }) {
                            command_outcome::<(), _, _>(
                                &updates,
                                rejected,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "原文読込キューが満杯です。完了後に再操作してください",
                                )),
                            )
                            .await;
                            if !has_submission {
                                status(
                                    &updates,
                                    None,
                                    i18n::local!(language, "原文読込キューが満杯です。完了後に再操作してください", "The original-read queue is full. Wait for completion, then try again"),
                                )
                                .await;
                            }
                        }
                    }
                    UiAction::ObserveBrowser {generation,filter,selected,visible,mode,descendant_root,detail_ids,detail_parent_ids}=>{
                        if let Err((code,message))=browser.observe_view(generation,filter,selected,visible,mode,descendant_root,detail_ids,detail_parent_ids) {update(&updates,UiUpdate::BrowserPatchFailed {generation,error:H::error(code,message).to_string()}).await;}
                    },
                    UiAction::ObserveDescendants {generation,roots}=>{
                        if let Err((code,message))=descendants.observe(generation,roots) {update(&updates,UiUpdate::Descendants {generation,read_sequence:message_queue::read_revision(),counts:Vec::new(),error:Some(H::error(code,message).to_string())}).await;}
                    },
                    UiAction::LoadThreads {cursor,filter,generation,mode,archived,descendant_root,..}=>{
                        let page_stop=match browser.begin_page_view(generation,filter.clone(),mode,descendant_root.clone()) {
                            Ok(Some(stop))=>stop,Ok(None)=>continue,
                            Err((code,message))=>{update(&updates,UiUpdate::ThreadListFailed {generation,error:H::error(code,message).to_string()}).await;continue;}
                        };
                        let data_dir=event_directory.clone();let instance=event_instance.clone();let results=background_tx.clone();let progress_slots=progress_slots.clone();
                        if !spawn_read(&mut read_workers,&read_slots,&read_cancel,async move {
                            let requested_cursor=cursor.clone();
                            let result=tokio::select! { biased;_=page_stop.cancelled()=>return,
                                value=async {
                                    if mode==BrowserMode::Watch {
                                        watch_page::read(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),ThreadListArgs {limit:Some(DEFAULT_LIST_LIMIT),cursor,query:(!filter.is_empty()).then_some(filter),archived,root:descendant_root,..Default::default()},page_stop.clone(),progress_slots).await.map(|page|ThreadPageResult::Watch(Box::new(page)))
                                    } else {
                                        crate::selected_browser::Browser::from_owner(crate::selected_history::Owner::<H>::new(&data_dir, &instance)).page(ThreadListArgs {limit:Some(DEFAULT_LIST_LIMIT),cursor,query:(!filter.is_empty()).then_some(filter),archived,..Default::default()},page_stop.clone(),progress_slots).await.map(|(page,times)|ThreadPageResult::List(Page { items: page.items, next_cursor: page.next_cursor },times,page.read_sequence))
                                    }
                                }=>value,
                            };
                            let _=results.send(BackgroundResult::ThreadPage {generation,requested_cursor,stop:page_stop,result}).await;
                        }) {update(&updates,UiUpdate::ThreadListFailed {generation,error:i18n::local!(language, "会話一覧の読込キューが満杯です。Ctrl+Rで再取得してください", "The conversation-list queue is full. Ctrl+R retries").into()}).await;}
                    },
                    UiAction::WatchAction(target)=>{
                        let Ok(permit)=command_slots.clone().try_acquire_owned() else {status(&updates,selection.active_thread.clone(),i18n::local!(language, "Watchの操作キューが満杯です。再操作してください", "The Watch operation queue is full. Try again")).await;continue;};
                        let output=target.kind==watch::WatchActionKind::Output;
                        let title=match target.kind {watch::WatchActionKind::Stop=>crate::text_width::glyphs::select(i18n::local!(language, "Watch · 停止", "Watch · Stop"), i18n::local!(language, "Watch | 停止", "Watch | Stop")),watch::WatchActionKind::Retry=>crate::text_width::glyphs::select(i18n::local!(language, "Watch · 再試行", "Watch · Retry"), i18n::local!(language, "Watch | 再試行", "Watch | Retry")),watch::WatchActionKind::Output=>crate::text_width::glyphs::select(i18n::local!(language, "Watch · 保存出力", "Watch · Saved output"), i18n::local!(language, "Watch | 保存出力", "Watch | Saved output"))}.to_owned();
                        let generation=if output {management.next_generation()}else{0};
                        let selected=selection.active_thread.clone();let results=background_tx.clone();let outcomes=updates.worker();
                        let data_dir=client_context.data_dir.clone();let instance=event_instance.clone();
                        let body_bytes=H::body_cache_bytes(&config);
                        spawn_work(&mut workers,permit,async move {
                            let response=crate::watch_action::execute(&crate::selected_history::Owner::<H>::new(&data_dir, &instance),target).await;
                            if output {
                                let result=prepare_management::<H>(language,response,body_bytes).await;
                                let _=results.send(BackgroundResult::Command { external:None,work_status:false,context:None,generation,title,result}).await;
                            } else {match response {Ok(_)=>status(&outcomes,selected,ui_diagnostics::accepted(language, &title)).await,Err(error) => {
                                let message = if let Some(operation) = H::uncertain_receipt_operation(&error) {
                                    i18n::local!(language,
                                        "操作結果が不明です。再操作する前に operation get で確認してください",
                                        "Operation outcome unknown. Check operation get before trying again")
                                        .to_owned() + ": " + operation
                                } else {
                                    ui_diagnostics::not_applied(language, &title, error)
                                };
                                status(&outcomes,selected,message).await;
                            },}}
                        });
                    },
                    UiAction::ProgramStatusSeen { thread_id, run_id } => {
                        if status_enabled && status_session.seen.insert((thread_id, run_id)) {
                            status_epoch = status_epoch.wrapping_add(1);
                            status_dirty = true;
                        }
                    }
                    UiAction::ActivateDraft { draft_id } => {
                        selection.activate_draft(draft_id);
                        reply_scope = Default::default();
                        live_wake = false;
                    }
                    UiAction::SelectThread {
                        thread_id,
                        generation,
                        view_revision,
                        known_view,
                        reply_scope: scope,

                    } => {
                        selection.select_thread(thread_id.clone(), generation);
                        reply_scope = scope;
                        live_wake = true;
                        dirty_threads.insert(thread_id.clone());
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                if let Err(error) = select_thread(
                                    crate::selected_history::Owner::<H>::new(&data_dir, &instance),
                                    &sender,
                                    &target,
                                    generation,
                                    view_revision,
                                    !known_view,
                                )
                                .await
                                {
                                    load_failed::<H>(&sender, target, generation, error).await;
                                }
                            },
                        ) {
                            load_failed::<H>(
                                &updates,
                                thread_id,
                                generation,
                                H::error(
                                    ErrorCode::InvalidState,
                                    "History read queue is busy; reselect to retry",
                                ),
                            )
                            .await;
                        }
                    }
                    UiAction::LoadHistory {
                        thread_id,
                        generation,
                        before_cursor,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        let known = known_submissions.get(&thread_id).cloned().unwrap_or_default();
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                let reply = Reply::new(target, generation);
                                if let Err(error) = HistoryReader::new(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, &sender, render_width)
                                    .with_submissions(known)
                                    .page(&reply, before_cursor)
                                    .await
                                {
                                    reply.failed::<H>(&sender, error).await;
                                }
                            },
                        ) {
                            load_failed::<H>(
                                &updates,
                                thread_id,
                                generation,
                                H::error(ErrorCode::InvalidState, "History read queue is busy"),
                            )
                            .await;
                        }
                    }
                    UiAction::ObserveLiveWork {thread_id,generation,revision,executions,open} => {
                        if selection.active_thread.as_deref()==Some(&thread_id) && selection.generations.get(&thread_id)==Some(&generation)
                            && let Err(message)=live_output.observe(thread_id.clone(),generation,revision,executions,open) {
                            status(&updates,Some(thread_id),H::error(ErrorCode::InputLimit,message)).await;
                        }
                    }
                    UiAction::RefreshTools {
                        thread_id,generation,revision,view_revision,anchor,nodes,
                    } => {
                        match selection.observe_tools(&thread_id,generation,ToolObservation {revision,view_revision,anchor,nodes}) {
                            Ok(true)=>{dirty_threads.insert(thread_id);},
                            Ok(false)=>{},
                            Err(message)=>update(&updates,UiUpdate::ToolFacts {thread_id,generation,revision,result:Err(H::error(ErrorCode::InputLimit,message).to_string())}).await,
                        }
                    }
                    UiAction::ClearToolObservation {thread_id,generation} => {
                        selection.clear_tools(&thread_id,generation);
                    }
                    UiAction::RebaseHistory {
                        thread_id,
                        generation,
                        view_revision,
                        anchor,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        let known = known_submissions.get(&thread_id).cloned().unwrap_or_default();
                        let compose_ticket = (selection.active_thread.as_deref() == Some(&thread_id)
                            && selection.generations.get(&thread_id) == Some(&generation))
                            .then(|| reply_scope.upgrade())
                            .flatten()
                            .map(|scope| scope.lock().expect("reply demand mutex").ticket().0);
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                let reply = WindowReply::new(target.clone(), generation, view_revision);
                                if let Err(error) = HistoryReader::new(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, &sender, render_width)
                                    .with_submissions(known)
                                    .rebase(&reply, anchor, compose_ticket)
                                    .await
                                {
                                    load_failed_with_history_ticket::<H>(&sender, target, generation, Some(view_revision), compose_ticket, error).await;
                                }
                            },
                        ) {
                            load_failed_with_history_ticket::<H>(
                                &updates,
                                thread_id,
                                generation,
                                Some(view_revision),
                                compose_ticket,
                                H::error(
                                    ErrorCode::InvalidState,
                                    "History read queue is busy; scroll to retry",
                                ),
                            )
                            .await;
                        }
                    }
                    UiAction::LoadHistoryWindow {
                        thread_id,
                        generation,
                        view_revision,
                        ordinal,
                        char_offset,
                        from_end,
                        selection_revision,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        let known = known_submissions.get(&thread_id).cloned().unwrap_or_default();
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                let reply = WindowReply::new(target, generation, view_revision);
                                let query = WindowRequest::new(
                                    ordinal,
                                    char_offset,
                                    from_end,
                                    selection_revision,
                                );
                                if let Err(error) = HistoryReader::new(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, &sender, render_width)
                                    .with_submissions(known)
                                    .window(&reply, query)
                                    .await
                                {
                                    reply.failed::<H>(&sender, error).await;
                                }
                            },
                        ) {
                            load_failed_at::<H>(
                                &updates,
                                thread_id,
                                generation,
                                Some(view_revision),
                                H::error(ErrorCode::InvalidState, "History read queue is busy"),
                            )
                            .await;
                        }
                    }
                    UiAction::LoadDetailLinks { thread_id, generation, request_id, node_ids } => {
                        let data_dir=event_directory.clone();let instance=event_instance.clone();
                        let sender=updates.worker();
                        let target=thread_id.clone();
                        if !spawn_read(&mut read_workers,&read_slots,&selection.cancel,async move {
                            let result=HistoryReader::new(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, &sender,render_width).links(&target, node_ids).await.map_err(|error|error.to_string());
                            update(&sender,UiUpdate::DetailLinks {thread_id:target,generation,request_id,result}).await;
                        }) {
                            update(&updates,UiUpdate::DetailLinks {thread_id,generation,request_id,result:Err(i18n::local!(language, "リンクの読込キューが満杯です。完了後に再操作してください", "The link-read queue is full. Wait for completion, then try again").into())}).await;
                        }
                    }
                    UiAction::LoadToolPreview {
                        thread_id,
                        generation,
                        key,
                        request_revision,
                        cancel,
                        limit_bytes,
                        source_node_id,
                        group_id,
                        call_id,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let tool_excerpt_bytes = H::tool_excerpt_bytes(&config);
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        let requested_key = key.clone();
                        if selection.active_thread.as_deref() != Some(&thread_id)
                            || selection.generations.get(&thread_id) != Some(&generation) { continue; }
                        if cancel.is_cancelled() { continue; }
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                tokio::select! { biased; _ = cancel.cancelled() => {}, _ = async {
                                let identity_matches = match &requested_key {
                                    ItemKey::Tool { group_id: expected_group, call_id: expected_call } => {
                                        group_id.as_deref() == Some(expected_group.as_str()) && call_id == *expected_call
                                    }
                                    ItemKey::LocalTool { node_id, .. } => node_id == &source_node_id,
                                    ItemKey::Node(_) | ItemKey::NoticeGroup(_) => false,
                                };
                                let result = if !identity_matches {
                                    Err(i18n::local!(language, "出力の表示対象が変わりました。項目を開き直してください", "The displayed output target changed. Reopen the item").into())
                                } else {
                                    let limit = limit_bytes.min(tool_excerpt_bytes.min(16 * 1024) as usize).max(1);
                                    preview_reads::load(crate::selected_history::Owner::<H>::new(&data_dir, &instance),
                                        crate::selected_preview::Source { thread: &target, node: &source_node_id, group: group_id.as_deref(), call: &call_id },
                                        limit, language).await
                                };
                                update(&sender, UiUpdate::ToolPreview {
                                    thread_id: target, generation, key: requested_key, request_revision, result,
                                }).await;
                                } => {} }
                            },
                        ) {
                            update(&updates, UiUpdate::ToolPreview {
                                thread_id, generation, key, request_revision,
                                result: Err(i18n::local!(language, "出力の読込キューが満杯です。完了後に再操作してください", "The output-read queue is full. Wait for completion, then try again").into()),
                            }).await;
                        }
                    }
                    UiAction::LoadNodeWindow {
                        thread_id,
                        generation,
                        node_id,
                        char_offset,
                        view_revision,
                    } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                let reply = WindowReply::new(target.clone(), generation, view_revision);
                                match HistoryReader::new(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, &sender, render_width)
                                    .node(node_id, char_offset, &target)
                                    .await
                                {
                                    Ok(node) => reply.deliver_node(&sender, node).await,
                                    Err(error) => reply.failed::<H>(&sender, error).await,
                                }
                            },
                        ) {
                            load_failed_at::<H>(
                                &updates,
                                thread_id,
                                generation,
                                Some(view_revision),
                                H::error(ErrorCode::InvalidState, "History read queue is busy"),
                            )
                            .await;
                        }
                    }
                    UiAction::RecallInput {
                        thread_id,
                        generation,
                        request_id,
                        before_ordinal,
                        before_node_id,
                        older,
                    } => {
                        let data_dir = client_context.data_dir.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let target = thread_id.clone();
                        if !spawn_read(
                            &mut read_workers,
                            &read_slots,
                            &selection.cancel,
                            async move {
                                let result = crate::input_recall::recall(
                                    &crate::selected_history::Owner::<H>::new(&data_dir, &instance),
                                    target.clone(),
                                    before_ordinal,
                                    before_node_id,
                                    older,
                                )
                                .await
                                .map_err(|error| error.to_string());
                                update(
                                    &sender,
                                    UiUpdate::RecalledInput {
                                        thread_id: target,
                                        generation,
                                        request_id,
                                        result,
                                    },
                                )
                                .await;
                            },
                        ) {
                            update(
                                &updates,
                                UiUpdate::RecalledInput {
                                    thread_id,
                                    generation,
                                    request_id,
                                    result: Err(
                                        i18n::local!(language, "入力履歴の読込キューが満杯です。完了後に再操作してください", "The input-history queue is full. Wait for completion, then try again")
                                            .into(),
                                    ),
                                },
                            )
                            .await;
                        }
                    }
                    UiAction::SaveDraft {
                        thread_id,
                        draft,
                        anchor,
                        follow,
                    } => {
                        images.associate(&draft.draft_id, &thread_id);
                        if draft_saver.enqueue(
                            thread_id.clone(),
                            draft,
                            anchor,
                            follow,
                            actions.is_closing(),
                        ) {
                        } else {
                            update(
                                &updates,
                                UiUpdate::DraftSaveFailed {
                                    thread_id,
                                    message: draft_saver.rejected_message(language).into(),
                                },
                            )
                            .await;
                        }
                    }
                    UiAction::DraftAttachments {
                        draft_id,
                        revision,
                        attachment_ids,
                    } => {
                        images.release(&draft_id, revision, &attachment_ids.into_iter().collect());
                    }
                    UiAction::ClipboardDecision {
                        draft_id,
                        attachment_id,
                        accepted,
                    } => {
                        images.decision(draft_id, attachment_id, accepted);
                    }
                    UiAction::PasteImage {
                        pin, draft_id, revision, position, thread_id,
                    } => {
                        let Ok(permit) = clipboard_slots.clone().try_acquire_owned() else {
                            settle_paste(&updates, submission, pin, draft_id, revision, Err(H::error(
                                ErrorCode::InvalidState,
                                i18n::local!(language, "画像の準備中です。完了後に再操作してください", "Preparing an image. Wait for completion, then try again"),
                            ))).await;
                            continue;
                        };
                        update(
                            &updates,
                            UiUpdate::DraftStatus {
                                draft_id: draft_id.clone(),
                                text: crate::text_width::glyphs::select(i18n::local!(language, "クリップボード画像を保存中…", "Saving clipboard image…"), i18n::local!(language, "クリップボード画像を保存中.", "Saving clipboard image.")).into(),
                            },
                        )
                        .await;
                        let ticket = images.begin_image(&draft_id, thread_id.as_deref());
                        let clipboard = clipboard.clone();
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let timeout = H::file_prepare_timeout_ms(&config);
                        let cancel = cancel.child_token();
                        let sender = background_tx.clone();
                        spawn_work(&mut workers, permit, async move {
                            let result = async {
                                let png = H::capture_clipboard_png(clipboard.as_ref(), timeout, cancel).await?;
                                H::upload_draft_image(crate::selected_history::Owner::<H>::new(&data_dir, &instance), &draft_id, png).await
                            }
                            .await.map_err(|error| H::image_acquisition_error(error, image_acquisition_suffix(language)));
                            {
                                let _ = sender
                                    .send(BackgroundResult::Image {
                                        ticket,
                                        pin,
                                        draft_id,
                                        revision,
                                        position,
                                        submission,
                                        result,
                                    })
                                    .await;
                            }
                        });
                    }
                    UiAction::ManagementClosed => management.close(),
                    UiAction::CancelWait => {
                        management.cancel_wait();
                        status(
                            &updates,
                            None,
                            i18n::local!(language, "待機の観測の取消を要求しました。対象処理は継続します", "Wait observation cancellation requested. The target process continues"),
                        )
                        .await;
                    }
                    UiAction::LoadCopyChoices { node_id, request_id, cancel } => {
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        let read_node = node_id.clone();
                        if cancel.is_cancelled() { continue; }
                        if !spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                            tokio::select! { biased; _=cancel.cancelled()=>{}, _=async {
                                let result = H::copy_choices(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, read_node.clone()).await
                                    .map_err(|error| error.to_string());
                                update(&sender, UiUpdate::CopyChoices { node_id: read_node, request_id, result }).await;
                            } => {} }
                        }) {
                            update(&updates, UiUpdate::CopyChoices { node_id, request_id,
                                result: Err(i18n::local!(language, "原文読込キューが満杯です。Esc後に再操作してください", "The original-read queue is full. Esc, then try again").into()) }).await;
                        }
                    }
                    action @ (UiAction::LoadOriginal { .. } | UiAction::ReadTypedQuestion { .. }) => {
                        #[derive(Clone, Copy)]
                        enum OriginalTarget { History(u64), TypedAsk(uuid::Uuid) }
                        let (target, node_id, cursor) = match action {
                            UiAction::LoadOriginal { request_id, node_id, cursor } => (OriginalTarget::History(request_id), node_id, cursor),
                            UiAction::ReadTypedQuestion { request_id, node_id, cursor } => (OriginalTarget::TypedAsk(request_id), node_id, cursor),
                            _ => unreachable!(),
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let sender = updates.worker();
                        if !spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                            let result = crate::selected_history::Owner::<H>::new(&data_dir, &instance)
                                .call::<HistoryBody>(Command::HistoryRead(HistoryReadArgs {
                                    excerpt_chars: None, node_ids: None, display: None,
                                    end_message_only: false, parts: false, node_id, cursor,
                                    limit_bytes: MAX_BODY_BYTES, encoding: DEFAULT_ENCODING.into(),
                                })).await;
                            match target {
                                OriginalTarget::TypedAsk(request_id) => update(&sender, UiUpdate::TypedQuestionPage { request_id, result }).await,
                                OriginalTarget::History(request_id) => match result {
                                    Ok(body) => match H::projection_work(move || UiUpdate::original_page_localized(request_id, body, language)).await {
                                        Ok(page) => update(&sender, page).await,
                                        Err(error) => status(&sender, None, error).await,
                                    },
                                    Err(error) => status(&sender, None, error).await,
                                },
                            }
                        }) {
                            let message = i18n::local!(language, "原文読込キューが満杯です", "The original-read queue is full");
                            match target {
                                OriginalTarget::TypedAsk(request_id) => {
                                    let error = H::error(ErrorCode::InvalidState, message);
                                    update(&updates, UiUpdate::TypedQuestionPage { request_id, result: Err(error) }).await;
                                }
                                OriginalTarget::History(_) => status(&updates, None, message).await,
                            }
                        }
                    }
                    UiAction::FollowManagement {
                        request_id,
                        pointer,
                        mode,
                    } => {
                        if request_id != management.request_id {
                            management_status(
                                &updates,
                                context.clone(),
                                i18n::local!(language, "結果が更新されました。現在の一覧から選択してください", "Results changed. Select from the current list"),
                            )
                            .await;
                            continue;
                        }
                        let Some((value,resolved_pointer)) = management.detail_source(&pointer) else {
                            management_status(
                                &updates,
                                context.clone(),
                                i18n::local!(language, "詳細が未保持です。範囲を絞って再照会してください", "Details are not retained. Narrow the scope and query again"),
                            )
                            .await;
                            continue;
                        };
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            management_status(&updates, context.clone(), i18n::local!(language, "操作キューが満杯です", "The operation queue is full")).await;
                            continue;
                        };
                        let generation = management.next_generation();
                        let body_bytes = H::body_cache_bytes(&config);
                        let instance = event_instance.clone();
                        let sender = background_tx.clone();
                        let follow_updates = updates.worker();
                        let data_dir = client_context.data_dir.clone();
                        spawn_work(&mut workers, permit, async move {
                            let result =
                                H::projection_work(move || management::follow_target_in::<H>(
                                    &value,
                                    &resolved_pointer,
                                    mode,
                                    language,
                                ))
                                    .await;
                            let command = match result {
                                Ok(Ok(command)) => command,
                                Ok(Err(error)) | Err(error) => {
                                    management_status(&follow_updates, context.clone(), error).await;
                                    return;
                                }
                            };
                            let title=H::command_title(&command, language);
                            let work_status=management::work_status(&command);
                            let response=H::request_management(crate::selected_history::Owner::<H>::new(&data_dir, &instance), command,CancellationToken::new()).await;
                            let observed=match response {
                                Ok(admission)=>management::admission_fields::<H>(admission),
                                Err(error)=> {
                                    management_status(&follow_updates,context.clone(),error).await;
                                    return;
                                },
                            };
                            if let Some(error) = observed.get("error") {
                                management_status(
                                    &follow_updates,
                                    context.clone(),
                                    error
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or(i18n::local!(language, "参照を取得できません。Rで一覧を更新してください", "References are unavailable. R refreshes the list")),
                                )
                                .await;
                                return;
                            }
                            let result =
                                prepare_management::<H>(language,Ok(observed), body_bytes)
                                    .await;
                            let _ = sender
                                .send(BackgroundResult::Command { external:None,
                                    work_status,
                                    context,
                                    generation,
                                    title,
                                    result,
                                })
                                .await;
                        });
                    }
                    UiAction::LoadManagementDetail {
                        request_id,
                        detail_request_id,
                        pointer,
                        cursor,
                    } => {
                        if request_id != management.request_id {
                            management_update(&updates,context.clone(),UiUpdate::ManagementDetailFailure {request_id,detail_request_id,pointer,error:i18n::local!(language, "管理結果が更新されました。現在の同じ対象を再取得してください", "Management results changed. Retrieve the same current target again").into()}).await;
                            continue;
                        }
                        let Some((value,resolved_pointer)) = management.detail_source(&pointer) else {
                            management_update(&updates,context.clone(),UiUpdate::ManagementDetailFailure {request_id,detail_request_id,pointer,error:i18n::local!(language, "詳細は本文cache予算を超えたため未保持。対象IDから原文pageを取得するか範囲を絞って再照会してください", "Details exceed the body-cache budget and were not retained. Read an original page by ID or narrow the query").into()}).await;
                            continue;
                        };
                        let sender = updates.worker();
                        let worker_context = context.clone();
                        let refused_pointer = pointer.clone();
                        if !spawn_read(&mut read_workers, &read_slots, &read_cancel, async move {
                            let selected = resolved_pointer;
                            match H::projection_work(move || {
                                management::detail_page::<H>(&value, &selected, cursor.as_deref(), language)
                            })
                            .await
                            {
                                Ok(Ok((text, next_cursor))) => {
                                    management_update(
                                        &sender,
                                        worker_context.clone(),
                                        UiUpdate::ManagementDetail {
                                            request_id,
                                            detail_request_id,
                                            pointer,
                                            text,
                                            next_cursor,
                                        },
                                    )
                                    .await
                                }
                                Ok(Err(error)) | Err(error) => {
                                    management_update(&sender,worker_context.clone(),UiUpdate::ManagementDetailFailure {request_id,detail_request_id,pointer,error:error.to_string()}).await
                                }
                            }
                        }) {
                            management_update(&updates,context.clone(),UiUpdate::ManagementDetailFailure {request_id,detail_request_id,pointer:refused_pointer,error:i18n::local!(language, "詳細読込キューが満杯です", "The detail-read queue is full").into()}).await;
                        }
                    }
                    UiAction::CopyText { text, scope } => {
                        let Ok(permit) = clipboard_slots.clone().try_acquire_owned() else {
                            management_status(&updates, context.clone(), i18n::local!(language, "クリップボードの準備中です", "Preparing the clipboard"))
                                .await;
                            continue;
                        };
                        let copy_backend = H::copy_backend(&config);
                        let prepare_timeout = H::file_prepare_timeout_ms(&config);
                        let clipboard = clipboard.clone();
                        let sender = background_tx.clone();
                        let cancel = cancel.child_token();
                        spawn_work(&mut workers, permit, async move {
                            let characters = text.chars().count();
                            let result = H::copy_clipboard(
                                    clipboard.as_ref(),
                                    text,
                                    copy_backend,
                                    MAX_BODY_BYTES as usize,
                                    prepare_timeout,
                                    cancel,
                                )
                                .await.map(|outcome| (outcome, characters));
                            let _ = sender
                                .send(BackgroundResult::Copied { scope, result })
                                .await;
                        });
                    }
                    UiAction::Copy {
                        node_id,
                        code_block,
                    } => {
                        let scope = if let Some(index) = code_block {
                            CopyScope::CodeBlock { index }
                        } else {
                            CopyScope::Body
                        };
                        let Ok(permit) = clipboard_slots.clone().try_acquire_owned() else {
                            command_outcome::<(), _, _>(
                                &updates,
                                submission,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "クリップボードの準備中です。完了後に再操作してください",
                                )),
                            )
                            .await;
                            if !has_submission {
                                management_status(
                                    &updates,
                                    context.clone(),
                                    i18n::local!(language, "クリップボードの準備中です。完了後に再操作してください", "Preparing the clipboard. Wait for completion, then try again"),
                                )
                                .await;
                            }
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        let copy_backend = H::copy_backend(&config);
                        let prepare_timeout = H::file_prepare_timeout_ms(&config);
                        let clipboard = clipboard.clone();
                        let sender = background_tx.clone();
                        let outcomes = updates.worker();
                        let cancel = cancel.child_token();
                        spawn_work(&mut workers, permit, async move {
                            let result = async {
                                let text = H::copy_text(crate::selected_history::Owner::<H>::new(&data_dir, &instance), language, node_id, code_block, expected_copy_hash).await?;
                                let characters = text.chars().count();
                                H::copy_clipboard(
                                        clipboard.as_ref(),
                                        text,
                                        copy_backend,
                                        MAX_BODY_BYTES as usize,
                                        prepare_timeout,
                                        cancel,
                                    )
                                    .await.map(|outcome| (outcome, characters))
                            }
                            .await;
                            command_outcome(&outcomes, submission, &result).await;
                            if !has_submission || result.is_ok() {
                                let _ = sender
                                    .send(BackgroundResult::Copied { scope, result })
                                    .await;
                            }
                        });
                    }
                    UiAction::Cancel { thread_id } => {
                        if !control_tasks.is_empty() {
                            status(
                                &updates,
                                Some(thread_id),
                                i18n::local!(language, "中断操作を処理中です。対象状態を確認して再操作してください", "An interrupt is being processed. Check the target state, then try again"),
                            )
                            .await;
                            continue;
                        };
                        let data_dir = event_directory.clone();
                        let instance = event_instance.clone();
                        control_tasks.spawn(async move {
                            let result = (crate::selected_history::Owner::<H>::new(&data_dir, &instance)).call::<Value>(Command::RunStop(RunStopTarget::Thread {
                                thread_id: thread_id.clone(), expected_turn: None,
                            })).await.map(|_| ());
                            (thread_id, result)
                        });
                    }
                    UiAction::Background { thread_id, execution_id } => {
                        let Ok(permit) = command_slots.clone().try_acquire_owned() else {
                            command_outcome::<(), _, _>(
                                &updates,
                                submission,
                                &Err(H::error(
                                    ErrorCode::InvalidState,
                                    "操作キューが満杯です。背景化は未受付です",
                                )),
                            )
                            .await;
                            if !has_submission {
                                status(
                                    &updates,
                                    Some(thread_id),
                                    i18n::local!(language, "操作キューが満杯です。背景化は未受付です", "The operation queue is full. Backgrounding not accepted"),
                                )
                                .await;
                            }
                            continue;
                        };
                        let data_dir = client_context.data_dir.clone();
                        let instance = event_instance.clone();
                        let updates = updates.worker();
                        spawn_work(&mut workers, permit, async move {
                            let result = (crate::selected_history::Owner::<H>::new(&data_dir, &instance))
                                .call::<ShellBackgroundResult>(Command::ShellBackground(ExecutionTarget { execution_id })).await;
                            command_outcome(&updates, submission, &result).await;
                            if let Err(error) = result
                                && !has_submission
                            {
                                status(&updates, Some(thread_id), error).await;
                            }
                        });
                    }
                }
            },
            result=background_rx.recv(),if !receipt_batch.active() && updates.main_ready()=> match result {
                Some(BackgroundResult::IndexPause(result)) => {
                    index_pause_running = false;
                    if !index_pause_dirty && let Ok(pause) = result {
                        update(&updates, UiUpdate::IndexPause { pause }).await;
                    }
                }
                Some(BackgroundResult::ProgramStatus { epoch, result }) => {
                    status_inflight = false;
                    if epoch == status_epoch && status_selected == selection.active_thread {
                        if let Some(snapshot) = ProgramStatusSession::accept(result, &mut status_dirty) {
                            update(&updates, UiUpdate::ProgramStatus(snapshot)).await;
                        }
                    } else { status_dirty = true; }
                }
                Some(BackgroundResult::ThreadDeletion { request_id, args, execute, result }) => {
                    if !execute {
                        if pending_deletion != Some(request_id) {
                            continue;
                        }
                        pending_deletion = None;
                        if result.is_ok() {
                            accepted_deletion = Some((request_id, args.clone()));
                        }
                    }
                    let result = match result {
                        Ok(thread_deletion::Outcome::Preview(value, captured_at)) => Ok(ThreadDeletionReply::Preview(value, captured_at)),
                        Ok(thread_deletion::Outcome::Applied(deleted)) => {
                            let ids: HashSet<_> = deleted.iter().cloned().collect();
                            draft_saver.forget_threads(&ids);
                            images.forget_threads(&ids);
                            selection.generations.retain(|thread, _| !ids.contains(thread));
                            dirty_threads.retain(|thread| !ids.contains(thread));
                            refreshing.retain(|thread| !ids.contains(thread));
                            pending.retain(|_, value| !ids.contains(&value.thread));
                            if selection.active_thread.as_ref().is_some_and(|thread| ids.contains(thread)) {
                                selection.activate_draft(uuid::Uuid::new_v4().to_string());
                                selected_history = SelectedHistory::AwaitingBaseline;
                                preview_scope = None;
                                reply_scope = Default::default();
                                live_wake = false;
                            }
                            Ok(ThreadDeletionReply::Deleted(deleted))
                        }
                        Err(error) => Err(error),
                    };
                    update(&updates, UiUpdate::ThreadDeletion { request_id, args, execute, result }).await;
                }
                Some(BackgroundResult::DraftSaved { thread_id, result: Err(error), .. }) => {
                    if H::compose_transport_error(&error) {
                        compose_disconnected.store(true, Ordering::Release);
                        if let Some(operation) = H::uncertain_receipt_operation(&error) {
                            compose_unknown.insert(operation.into(), UnknownCompose::Save);
                        }
                        update(&updates, UiUpdate::StorageFailed { thread_id, message: compose_disconnected_message::<H>(&error) }).await;
                    } else if H::is_storage_failure(&error) {
                        update(&updates,UiUpdate::StorageFailed{thread_id,message:ui_diagnostics::save_failed(language, error)}).await;
                    } else {
                        update(&updates, UiUpdate::StorageFailed { thread_id, message: H::display_error(&error) }).await;
                    }
                }
                Some(BackgroundResult::DraftSaved { thread_id, restored, stamp: (draft_id, revision, cursor), anchor, follow, result: Ok((_, anchor_refusal)) }) => {
                    if let Some((draft_id, source)) = restored {
                        update(&updates, UiUpdate::DraftSourceSaved { draft_id, source }).await;
                    }
                    update(&updates, UiUpdate::DraftViewSaved { thread_id, draft_id, revision, cursor, anchor, follow, anchor_refusal }).await;
                }
                Some(BackgroundResult::SelectedFactsRead { thread_id, generation, settled_submissions, receipts }) => {
                    // Clear the mark in every build; a release build drops the assertion (#747).
                    let inflight = selected_facts_inflight.take();
                    debug_assert_eq!(inflight, Some(generation));
                    crate::queue_model::retire_submissions(&mut known_submissions, &settled_submissions);
                    match receipts {
                        Ok(receipts) => {
                            receipt_batch = receipt_delivery::Batch::new(receipts);
                            if crate::queue_model::continue_scan(&mut pending, &thread_id) {
                                if preview_scope.as_ref() == Some(&(thread_id.clone(), generation)) {
                                    selected_facts_dirty = true;
                                } else {
                                    dirty_threads.insert(thread_id);
                                }
                            }
                        }
                        Err(error) => status(&updates, Some(thread_id), error).await,
                    }
                }
                Some(BackgroundResult::Refreshed {
                    thread_id,
                    settled_submissions,
                    receipts,
                    baseline,
                }) => {
                    refreshing.remove(&thread_id);
                    // The baseline demand ends when the UI accepts the baseline, not when it is read (#694).
                    if let Some((generation, outcome)) = baseline
                        && selection.active_thread.as_deref() == Some(&thread_id)
                        && selection.generations.get(&thread_id) == Some(&generation)
                    {
                        // The newest result decides; an earlier failure's demand is superseded.
                        baseline_after_fact = None;
                        match outcome {
                            refresh::Baseline::Accepted => {}
                            // A newer History or a newer painted preview: due again under the refresh cadence.
                            refresh::Baseline::Rejected => {
                                dirty_threads.insert(thread_id.clone());
                            }
                            // Read again on the next owner fact, not in a loop.
                            refresh::Baseline::Failed => baseline_after_fact = Some((thread_id.clone(), generation)),
                        }
                    }
                    crate::queue_model::retire_submissions(&mut known_submissions, &settled_submissions);
                    match receipts {
                        Ok(receipts) => {
                            receipt_batch = receipt_delivery::Batch::new(receipts);
                            if crate::queue_model::continue_scan(&mut pending, &thread_id) {
                                dirty_threads.insert(thread_id);
                            }
                        }
                        Err(error) => status(&updates, Some(thread_id), error).await,
                    }
                }
                Some(BackgroundResult::ViewFacts {tickets,result})=>{
                    view_read::complete::<H>(&diagnostics,&mut browser,&mut descendants,&updates,tickets,result.map(|value|*value)).await;
                },
                Some(BackgroundResult::ThreadPage {generation,requested_cursor,stop,result})=>{
                    if !stop.is_cancelled()&&browser.generation()==Some(generation) {
                        match result {
                            Ok(ThreadPageResult::List(page,display_times,read_sequence))=>{
                                browser.adopt_page(generation,read_sequence,&page.items,None);
                                update(&updates,UiUpdate::Threads {generation,read_sequence,requested_cursor,threads:page.items,display_times,next_cursor:page.next_cursor,watch_summaries:Vec::new(),watch_page:None,notice:None}).await;
                            },
                            Ok(ThreadPageResult::Watch(prepared))=>{
                                browser.adopt_page(generation,prepared.page.read_sequence,&prepared.page.items,None);
                                update(&updates,UiUpdate::Threads {generation,read_sequence:prepared.page.read_sequence,requested_cursor,threads:prepared.page.items,display_times:prepared.display_times,next_cursor:prepared.page.next_cursor,watch_summaries:prepared.watch_summaries,notice:prepared.notice,watch_page:Some(WatchPageInfo {read_at:prepared.read_at,limited_titles:prepared.limited_titles,continuation_limited:prepared.continuation_limited})}).await;
                            },
                            Err(error)=>update(&updates,UiUpdate::ThreadListFailed {generation,error:error.to_string()}).await,
                        }
                    }
                },
                Some(BackgroundResult::LivePreview {ticket,result})=>{
                    if live_output.complete(&ticket) {
                        update(&updates,UiUpdate::LiveWorkPreview {thread_id:ticket.thread,generation:ticket.generation,revision:ticket.revision,execution_id:ticket.execution,result}).await;
                    }
                },
                Some(BackgroundResult::Progress {
                    thread_id,
                    result,
                    epoch,
                    generation,
                }) => {
                    if selection.accepts(&thread_id, generation, epoch)
                        && let Ok(projection) = result.as_ref()
                        && let Some(scope) = reply_scope.upgrade()
                        && scope.lock().expect("reply demand mutex").observe_recovery(&projection.snapshot)
                    {
                        dirty_threads.insert(thread_id.clone());
                        live_wake = true;
                    }
                    selection::publish_activity(&mut selection, &updates, thread_id, generation, epoch, *result).await;
                }
                Some(BackgroundResult::SendStarted { thread, submission, registered }) => {
                    if !actions.is_closing() {
                        update(&updates, UiUpdate::SendOperation { draft_id: submission.draft_id.clone(), revision: submission.revision, operation_id: submission.operation_id.clone() }).await;
                    }
                    if let Some(thread) = thread {
                        crate::queue_model::remember(known_submissions.entry(thread).or_default(), submission);
                    }
                    let _ = registered.send(());
                },
                Some(BackgroundResult::Sent {
                    generation, projection,
                    draft_id,
                    revision,
                    attachments,
                    result,
                }) => {
                    if !result.as_ref().err().is_some_and(|error| H::uncertain_receipt_operation(error).is_some()) {
                        images.end_send(&draft_id, &attachments);
                        // A known outcome settles locally; an unknown one stays
                        // for exact receipt settlement on the next installs.
                        for known in known_submissions.values_mut() {
                            known.retain(|submission| {
                                submission.draft_id != draft_id || submission.revision != revision
                            });
                        }
                        known_submissions.retain(|_, known| !known.is_empty());
                    }
                    match result {
                    Ok(value) => {
                        images.sent(&draft_id, &attachments);
                        let thread = value
                            .get("thread_id")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        Box::pin(saved_projection::<H>(&updates,projection,thread.clone(),draft_id.clone(),revision,generation)).await;
                        if let Some(node_id) = value.get("message_id").and_then(Value::as_str) {
                            update(
                                &updates,
                                UiUpdate::ReceiptSource {
                                    draft_id: draft_id.clone(),
                                    revision,
                                    node_id: node_id.into(),
                                },
                            )
                            .await;
                        }
                        if let Some(thread) = thread {
                            images.associate(&draft_id, &thread);
                            selection.sent(&thread, &draft_id);
                            dirty_threads.insert(thread);
                        }
                    }
                    Err(error) => {
                        if H::compose_transport_error(&error) { compose_disconnected.store(true, Ordering::Release); }
                        if let Some(operation) = H::uncertain_receipt_operation(&error) {
                            compose_unknown.insert(operation.into(), UnknownCompose::Send { draft_id: draft_id.clone(), revision, generation, attachments });
                        }
                        update(
                            &updates,
                            UiUpdate::Receipt {
                                draft_id,
                                revision,
                                thread_id: None,
                                status: if H::uncertain_receipt_operation(&error).is_some() { ReceiptStatus::Unknown } else { ReceiptStatus::Failed },
                                message: Some(if H::compose_transport_error(&error) { compose_disconnected_message::<H>(&error) } else { H::display_error(&error) }),
                            },
                        )
                        .await;
                    }
                    }
                },
                Some(BackgroundResult::Image {
                    ticket, pin, draft_id, revision, position, submission, mut result,
                }) => {
                    if let Err(error) = &result && H::compose_transport_error(error) {
                        compose_disconnected.store(true, Ordering::Release);
                        if let Some(operation) = H::uncertain_receipt_operation(error) {
                            compose_unknown.insert(operation.into(), UnknownCompose::Image { draft_id: draft_id.clone() });
                        }
                        status(&updates, None, compose_disconnected_message::<H>(error)).await;
                    }
                    match (images.accept_image(ticket), &mut result) {
                        (Some(threadless), Ok(attachment)) => {
                            attachment.position = Some(position);
                            if threadless { images.insert(draft_id.clone(), revision, attachment.id.clone()); }
                        }
                        (None, Ok(attachment)) => {
                            images.reject(draft_id.clone(), attachment.id.clone());
                            result = Err(H::error(ErrorCode::TargetUnavailable, "Clipboard image target is no longer available"));
                        }
                        (_, Err(_)) => {}
                    }
                    settle_paste(&updates, submission, pin, draft_id, revision, result).await;
                },
                Some(BackgroundResult::Copied {
                    scope,
                    result: Ok((None, characters)),
                }) => status(&updates, None, ui_diagnostics::copied(language, scope, characters, false)).await,
                Some(BackgroundResult::Copied {
                    scope,
                    result: Ok((Some(bytes), characters)),
                }) => {
                    update(&updates, UiUpdate::TerminalRequest { bytes }).await;
                    status(
                        &updates,
                        None,
                        ui_diagnostics::copied(language, scope, characters, true),
                    )
                    .await;
                }
                Some(BackgroundResult::Copied {
                    result: Err(error), ..
                }) => status(&updates, None, error).await,
                Some(BackgroundResult::Command {
                    external,
                    work_status,
                    context,
                    generation,
                    title,
                    result,
                }) => {
                    if !management.accepts(generation) {
                        continue;
                    }
                    let mut external_owner_for_delivery = None;
                    let notice = external.and_then(|reply| {
                        let identity = reply.identity.clone();
                        let mut preview = external_observation.clone();
                        let outcome = inspection_external::completed_observation(&mut preview, &identity, reply.clone(), true, false);
                        match outcome {
                            inspection_external::CompletionOutcome::Accepted | inspection_external::CompletionOutcome::FailedRetained | inspection_external::CompletionOutcome::FailedUnavailable => {
                                external_owner_for_delivery = Some(identity.owner.clone());
                                pending_external = Some((generation, reply));
                                preview.as_ref().map(|observation| inspection_external::prepare_refresh_notice(observation, &identity, true, false, false).text_in(language))
                            }
                            _ => None,
                        }
                    });
                    let management_id = match management.begin_result() {
                        management_state::Arrival::Replace(id) => id,
                        management_state::Arrival::Refresh => {
                            // The shown result read again: update it in place; a failed
                            // read leaves what is shown and the next mark reads again.
                            if let Ok(report) = result {
                                management.detail = report.detail.map(Arc::new);
                                management_update(&updates, context, UiUpdate::ManagementRefreshed {
                                    work_status, request_id: management.request_id,
                                    fields: report.fields, omitted: report.omitted,
                                }).await;
                            }
                            continue;
                        }
                    };
                    match result {
                        Ok(mut report) => {
                            if let Some(notice) = notice {
                                report.fields.insert(0, crate::presentation::PresentationField { key: "/observation_notice".into(), label: i18n::local!(language, "観測", "Observation").into(), value: notice, display: None, value_omitted: false, omission: None });
                            }
                            management.detail = report.detail.map(Arc::new);
                            let structured = UiUpdate::StructuredManagement {
                                work_status, request_id: management_id, title,
                                fields: report.fields, omitted: report.omitted,
                            };
                            let displayed = match external_owner_for_delivery {
                                Some(owner) => UiUpdate::ExternalManagement { generation, owner, update: Box::new(structured) },
                                None => structured,
                            };
                            management_update(&updates, context, displayed).await;
                        }
                        Err(error) => {
                            management_update(
                                &updates,
                                context,
                                UiUpdate::Management {
                                    title,
                                    text: format!(
                                        "{}\ncode: {:?}\nhint: {}",
                                        H::error_message(&error).to_owned(),
                                        H::error_code(&error),
                                        H::report_error(&error).hint.unwrap_or_default()
                                    ),
                                },
                            )
                            .await
                        }
                    }
                }
                Some(BackgroundResult::IndexPreview {
                    context,
                    args,
                    attempt,
                    result,
                }) => match result {
                    Ok(text) if pending_index == Some(attempt) => {
                        pending_index = None;
                        accepted_index = Some((attempt, args.clone()));
                        management_update(
                            &updates,
                            context,
                            UiUpdate::IndexPreviewReady { args, attempt, text },
                        )
                        .await
                    }
                    Err(error) if pending_index == Some(attempt) => {
                        pending_index = None;
                        management_update(
                            &updates,
                            context,
                            UiUpdate::IndexPreviewFailed { args, attempt, error: error.to_string() },
                        )
                        .await
                    }
                    _ => {},
                },
                Some(BackgroundResult::Branches { request_id, append, result }) => {
                    update(
                        &updates,
                        UiUpdate::BranchesLoaded {
                            request_id,
                            append,
                            result: result.map_err(|error| error.to_string()),
                        },
                    )
                    .await
                }
                Some(BackgroundResult::EditRequest {
                    thread_id,
                    node_id,
                    generation,
                    draft_revision,
                    result,
                }) => match result {
                    Ok(edit) => {
                        update(
                            &updates,
                            UiUpdate::EditRequestLoaded {
                                thread_id,
                                node_id,
                                generation,
                                draft_revision,
                                selection_revision: edit.selection_revision,
                                text: edit.text,
                                attachments: edit.attachments,
                                run_id: edit.run_id,
                            },
                        )
                        .await
                    }
                    Err(error) => status(&updates, Some(thread_id), error).await,
                },
                None => {}
            },
            event = async { saved_events.as_mut().expect("guarded native wait").await }, if saved_events.is_some() => {
                match event {
                    Ok(page) => {
                        if let Some((thread, generation)) = baseline_after_fact.take()
                            && selection.active_thread.as_deref() == Some(&thread)
                            && selection.generations.get(&thread) == Some(&generation)
                        {
                            dirty_threads.insert(thread);
                        }
                        let resync = saved_events::schedule_reload(&page, &mut browser);
                        // Saved facts stay current even without a scoped History cursor.
                        if let Some(thread) = selection.active_thread.as_ref()
                            && (resync || page.config_changed || page.changes.iter().any(|change| &change.thread_id == thread && change.thread_facts_seq.is_some()))
                        {
                            let thread = thread.clone();
                            selection.changed(&thread);
                            selected_facts_dirty = true;
                        }
                        if resync {
                            status_dirty |= status_enabled;
                            descendants.resync();
                            live_output.resync();
                            for receipt in pending.values_mut() { receipt.repeat = true; }
                            dirty_threads.extend(pending.values()
                                .filter(|value| selection.active_thread.as_ref() != Some(&value.thread))
                                .map(|value| value.thread.clone()));
                        }
                        if resync || page.index_changed {
                            index_pause_dirty = true;
                        }
                        if management.wants_refresh(&page, resync) {
                            // The shown F8 result is read again with the command that made it.
                            match command_slots.clone().try_acquire_owned() {
                                Ok(permit) => dispatch_shown_refresh::<H>(&mut management, &mut workers, permit, crate::selected_history::Owner::<H>::new(event_directory, event_instance), &background_tx, H::body_cache_bytes(&config), language),
                                Err(_) => {
                                    management.defer_refresh();
                                }
                            }
                        }
                        if (resync || page.retention_changed)
                            && let Some(thread)=selection.active_thread.as_ref()
                            && let Some(generation)=selection.generations.get(thread).copied()
                        {
                            update(&updates,UiUpdate::DetailSourcesChanged {thread_id:thread.clone(),generation}).await;
                        }
                        if let Some(output) = page.output.as_deref().filter(|output| !output.is_empty()) {
                            browser.output(output);
                            if let Some(live_output::Observed {thread_id, generation, revision, markers}) = live_output.output(output, std::time::Instant::now(), chrono::Utc::now()) {
                                update(&updates, UiUpdate::LiveWorkObserved {thread_id, generation, revision, markers}).await;
                            }
                        }
                        if H::bell_enabled(&config) {
                            for _ in &page.recovery_transitions {
                                update(&updates, UiUpdate::RecoveryBell).await;
                            }
                        }
                        for change in page.changes {
                            let thread_id = change.thread_id;
                            status_dirty |= status_enabled;
                            browser.changed(&thread_id);
                            descendants.changed(&thread_id);
                            crate::queue_model::changed(&mut pending, &thread_id);
                            if selection.active_thread.as_deref() != Some(&thread_id)
                                && pending.values().any(|receipt| receipt.thread == thread_id) {
                                dirty_threads.insert(thread_id);
                            }
                        }
                        saved_events = Some(Box::pin(crate::selected_events::wait::<H>(event_directory, event_instance, Some(page.change_cursor), page.more)));
                    }
                    Err(error) => {
                        saved_events = None;
                        preview_scope = None;
                        selected_history = SelectedHistory::AwaitingBaseline;
                        compose_disconnected.store(true, Ordering::Release);
                        update(&updates, UiUpdate::OwnerDisconnected(error)).await;
                    }
                }
            },
            event = async {
                match &mut selected_history {
                    SelectedHistory::Waiting { revision, wait } => Ok((*revision, wait.await)),
                    SelectedHistory::Applying(apply) => Err(apply.await),
                    _ => unreachable!("guarded selected History work"),
                }
            }, if matches!(selected_history, SelectedHistory::Waiting { .. } | SelectedHistory::Applying(_)) => {
                match event {
                    Ok((revision, event)) => {
                        let (thread, generation) = preview_scope.as_ref().expect("guarded selected Thread");
                        match event {
                            Ok(page) => {
                                let thread = thread.clone();
                                let generation = *generation;
                                let stop = selection.cancel.clone();
                                let sender = updates.worker();
                                let width = render_width;
                                let known = known_submissions.get(&thread).cloned().unwrap_or_default();
                                selected_history = SelectedHistory::Applying(Box::pin(async move {
                                    apply_selected_event_page::<H>(&sender, &thread, generation, language, width, page, revision, stop, crate::selected_history::Owner::<H>::new(event_directory, event_instance), &known).await
                                }));
                            }
                            Err(error) if H::error_code(&error) == ErrorCode::CursorExpired => {
                                selected_history = SelectedHistory::Recovering;
                                selection.changed(thread);
                                selected_facts_dirty = true;
                                selected_preview_dirty = true;
                                dirty_threads.insert(thread.clone());
                            }
                            Err(error) => {
                                selected_history = SelectedHistory::Recovering;
                                status(&updates, Some(thread.clone()), error).await;
                            }
                        }
                    }
                    Err(event) => {
                        let (thread, _) = preview_scope.as_ref().expect("guarded selected Thread");
                        crate::queue_model::retire_submissions(&mut known_submissions, &event.settled_submissions);
                        event.request_reads(|request| match request {
                            SelectedPageRead::Preview => selected_preview_dirty = true,
                            SelectedPageRead::Baseline => {
                                if let Some(scope) = reply_scope.upgrade() {
                                    scope.lock().expect("reply demand mutex").wake();
                                }
                                live_wake = true;
                                dirty_threads.insert(thread.clone());
                            }
                        });
                        if event.facts_changed {
                            selection.changed(thread);
                            selected_facts_dirty = true;
                        }
                        selected_history = match event.history {
                            refresh::HistoryPage::Recover => SelectedHistory::Recovering,
                            refresh::HistoryPage::Accepted { cursor, more, revision } => {
                                SelectedHistory::Waiting {
                                    revision,
                                    wait: Box::pin(crate::selected_events::wait_scoped::<H>(event_directory, event_instance, Some(cursor), more, Some(thread.clone()))),
                                }
                            }
                        };
                    }
                }
            },
            _=tick.tick(),if status_enabled && status_dirty=> { status_ready = true; },
            _=read_workers.join_next(),if !read_workers.is_empty()=> {},
            _=workers.join_next(),if !workers.is_empty()=> {
                // The slot a stale shown result waited for is free again.
                if management.refresh_ready()
                    && let Ok(permit) = command_slots.clone().try_acquire_owned()
                {
                    dispatch_shown_refresh::<H>(&mut management, &mut workers, permit, crate::selected_history::Owner::<H>::new(event_directory, event_instance), &background_tx, H::body_cache_bytes(&config), language);
                }
            },
            _=send_workers.join_next(),if !send_workers.is_empty()=> {},
        }
    }
    drop(saved_events);
    drop(selected_history);
    read_cancel.cancel();
    drop(live_output);
    drop(browser);
    drop(descendants);
    selection.cancel.cancel();
    cancel.cancel();
    drop(background_rx);
    let grace = Duration::from_millis(H::shutdown_grace_ms(&config));
    let shutdown_updates = &updates;
    let shutdown_diagnostics = diagnostics.clone();
    // Keep the drain future heap-pinned across the nested shutdown waiters.
    let shutdown = Box::pin(async move {
        let started = std::time::Instant::now();
        let trace = |stage, end| {
            H::record_client_drain(
                &shutdown_diagnostics,
                stage,
                end,
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        };
        // Coalesced autosaves retain the newest snapshot per Thread; FIFO
        // database admission within each Thread is preserved on shutdown too.
        trace(DrainStage::DraftEnqueue, false);
        let save_worker = draft_saver.finish().await;
        trace(DrainStage::DraftEnqueue, true);
        // Retain accepted-send workers until their durable commit/result closes.
        trace(DrainStage::AcceptedSends, false);
        while send_workers.join_next().await.is_some() {}
        trace(DrainStage::AcceptedSends, true);
        trace(DrainStage::DraftSave, false);
        let save_result = save_worker
            .await
            .map_err(|_| H::error(ErrorCode::SaveFailed, "Draft save worker failed"))
            .and_then(|result| result);
        trace(DrainStage::DraftSave, true);
        trace(DrainStage::ControlTasks, false);
        while control_tasks.join_next().await.is_some() {}
        trace(DrainStage::ControlTasks, true);
        trace(DrainStage::ReadWorkers, false);
        while read_workers.join_next().await.is_some() {}
        trace(DrainStage::ReadWorkers, true);
        trace(DrainStage::Images, false);
        drop(images);
        trace(DrainStage::Images, true);
        trace(DrainStage::Workers, false);
        while workers.join_next().await.is_some() {}
        trace(DrainStage::Workers, true);
        if let Some(value) = initialize {
            update(shutdown_updates, value).await;
        }
        receipt_batch.finish(&mut pending, shutdown_updates).await;
        save_result
    });
    wait_for_shutdown_delivery_localized(&mut actions, &updates, grace, shutdown, language).await
}

pub enum ClientExit<E> {
    Native(E),
    Forced(&'static str),
}

// Drive delivery while the shutdown future is pending, not just the active loop.
async fn wait_for_shutdown_delivery_localized<C: Send, E: std::fmt::Display + Send, F: Send>(
    actions: &mut crate::action_channel::ActionReceiver<C>,
    updates: &BufferedUpdates<E, F>,
    grace: Duration,
    shutdown: impl Future<Output = Result<(), E>>,
    language: UiLanguage,
) -> Result<(), ClientExit<E>> {
    let result = {
        let waiting =
            crate::lifecycle::wait_for_shutdown(actions, updates, grace, shutdown, language);
        tokio::pin!(waiting);
        loop {
            tokio::select! {
                result = &mut waiting => break result.map_err(ClientExit::Forced)?,
                _ = updates.notified() => updates.flush(),
                _ = tokio::time::sleep(Duration::from_millis(5)), if updates.pending() => updates.flush(),
            }
        }
    };
    if updates.drain(actions).await {
        return Err(ClientExit::Forced(
            "Forced shutdown while UI delivery was pending",
        ));
    }
    result.map_err(ClientExit::Native)
}

fn compose_disconnected_message<H: Host>(error: &H::Error) -> String {
    let mut message = format!(
        "{:?}: {}. /reconnect | /quit",
        H::error_code(error),
        H::error_message(error)
    );
    if let Some(operation) = H::uncertain_receipt_operation(error) {
        message.push_str(&format!(" ({operation})"));
    }
    message
}

// Keep receipt reconciliation out of the terminal loop's stack frame.
fn reconcile_compose<'a, H: Host<Error: Send, ContentFilterFacts: Send> + 'a>(
    owner: crate::selected_history::Owner<'a, H>,
    updates: &'a BufferedUpdates<H::Error, H::ContentFilterFacts>,
    compose_unknown: &'a mut HashMap<String, UnknownCompose>,
    known_submissions: &'a mut HashMap<String, Vec<crate::queue_model::KnownSubmission>>,
    images: &'a mut crate::draft_images::DraftImages,
    selection: &'a mut crate::selection::Selection,
    dirty_threads: &'a mut HashSet<String>,
) -> Pin<Box<impl Future<Output = Result<(), H::Error>> + Send + 'a>> {
    Box::pin(async move {
        if compose_unknown.is_empty() {
            H::check_compose_connection(owner).await?;
        }
        let operations: Vec<_> = compose_unknown.keys().cloned().collect();
        for operation in operations {
            if let Some(UnknownCompose::Send {
                draft_id,
                revision,
                generation,
                ..
            }) = compose_unknown.get(&operation)
            {
                match message_queue::exact_submission::<H>(
                    &owner,
                    &operation,
                    draft_id,
                    *revision,
                    *generation,
                )
                .await
                {
                    Ok((thread, fact)) => {
                        let Some(UnknownCompose::Send {
                            draft_id,
                            attachments,
                            ..
                        }) = compose_unknown.remove(&operation)
                        else {
                            unreachable!()
                        };
                        crate::queue_model::forget_operation(known_submissions, &operation);
                        images.end_send(&draft_id, &attachments);
                        images.sent(&draft_id, &attachments);
                        images.associate(&draft_id, &thread);
                        update(updates, fact).await;
                        selection.sent(&thread, &draft_id);
                        dirty_threads.insert(thread);
                        continue;
                    }
                    // Only look up an explicit failure; a successful operation
                    // receipt cannot replace the exact draft binding.
                    Err(error) if H::error_code(&error) == ErrorCode::TargetUnavailable => {}
                    Err(error) => return Err(error),
                }
            }
            let outcome = H::compose_receipt(owner, &operation).await?;
            if matches!(outcome, ComposeReceipt::Succeeded { .. })
                && matches!(
                    compose_unknown.get(&operation),
                    Some(UnknownCompose::Send { .. })
                )
            {
                return Err(H::error(
                    ErrorCode::TargetUnavailable,
                    "Exact saved draft binding is unavailable",
                ));
            }
            match compose_unknown.remove(&operation).expect("known operation") {
                UnknownCompose::Save => {}
                UnknownCompose::Image { draft_id } => {
                    if let ComposeReceipt::Succeeded {
                        committed_attachment: Some(attachment),
                    } = outcome
                    {
                        // A lost paste reply never inserted a chip into the composer.
                        images.reject(draft_id, attachment);
                    }
                }
                UnknownCompose::Send {
                    draft_id,
                    revision,
                    attachments,
                    ..
                } => {
                    crate::queue_model::forget_operation(known_submissions, &operation);
                    let ComposeReceipt::Failed(error) = outcome else {
                        unreachable!("unconfirmed send was retained")
                    };
                    images.end_send(&draft_id, &attachments);
                    update(
                        updates,
                        UiUpdate::Receipt {
                            draft_id,
                            revision,
                            thread_id: None,
                            status: ReceiptStatus::Failed,
                            message: Some(error.to_string()),
                        },
                    )
                    .await;
                }
            }
        }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
async fn submit_announced<H: Host>(
    data: &Path,
    instance: &str,
    command: Command,
    sender: &mpsc::Sender<BackgroundResult<H::Error, H::ContentFilterFacts>>,
    diagnostics: &H::Diagnostics,
    thread: Option<&str>,
    draft_id: &str,
    revision: u64,
    known: &mut Vec<crate::queue_model::KnownSubmission>,
) -> Result<Value, H::Error> {
    let (announce, mut announced) = tokio::sync::oneshot::channel();
    let mut announce = Some(announce);
    let mut report_id = |id: &str| {
        let announce = announce.take()?;
        let (registered, ready) = tokio::sync::oneshot::channel();
        announce
            .send((id.to_owned(), registered))
            .ok()
            .map(|()| ready)
    };
    let dispatch = H::submit_announced(data, instance, command, &mut report_id);
    tokio::pin!(dispatch);
    let mut complete = None;
    let id = tokio::select! { biased;
        id = &mut announced => id.ok(),
        reply = &mut dispatch => { complete = Some(reply); announced.try_recv().ok() },
    };
    let trace = if let Some((operation_id, registered)) = id {
        let submission = crate::queue_model::KnownSubmission {
            operation_id,
            draft_id: draft_id.into(),
            revision,
        };
        H::record_client_send(
            diagnostics,
            &submission,
            SendMilestone::Queued,
            thread,
            None,
        );
        crate::queue_model::remember(known, submission.clone());
        let _ = sender
            .send(BackgroundResult::SendStarted {
                thread: thread.map(str::to_owned),
                submission: submission.clone(),
                registered,
            })
            .await;
        H::record_client_send(
            diagnostics,
            &submission,
            SendMilestone::Processing,
            thread,
            None,
        );
        Some(submission)
    } else {
        None
    };
    let result = match complete {
        Some(result) => result,
        None => dispatch.await,
    };
    if let Some(trace) = trace {
        H::record_client_send(
            diagnostics,
            &trace,
            if result.is_ok() {
                SendMilestone::Saved
            } else {
                SendMilestone::Failed
            },
            thread,
            result.as_ref().ok(),
        );
    }
    result
}

/// The draft and, for a view new to this TUI, its saved reading position. The
/// selected read (`conversation.observe`) that the same press marked due is the
/// first page and its baseline (#761).
async fn select_thread<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    updates: &dyn UpdateTarget<H::Error, H::ContentFilterFacts>,
    thread: &str,
    generation: u64,
    view_revision: u64,
    restore: bool,
) -> Result<(), H::Error> {
    let state: shellboy_protocol::draft::DraftState = owner
        .call(Command::DraftGet(
            shellboy_protocol::command_args::DraftGetArgs {
                thread_id: Some(thread.into()),
                operation_id: None,
            },
        ))
        .await?;
    update(
        updates,
        UiUpdate::SelectedDraft {
            thread_id: thread.into(),
            generation,
            draft: state.draft.map(Box::new),
        },
    )
    .await;
    if restore && let Some(view) = state.view {
        update(
            updates,
            UiUpdate::ViewState {
                thread_id: thread.into(),
                generation,
                view_revision,
                anchor: view.anchor,
                follow: view.follow_tail,
            },
        )
        .await;
    }
    Ok(())
}
fn expired_history_cursor<H: Host>() -> H::Error {
    H::error(
        ErrorCode::CursorExpired,
        "History selection changed; reload from the latest page",
    )
}

#[derive(Clone, Copy)]
enum NodePosition {
    At(usize),
    FromEnd(usize),
}
impl NodePosition {
    fn offset(self, total: usize) -> usize {
        match self {
            Self::At(offset) => offset.min(total),
            Self::FromEnd(offset) => total.saturating_sub(offset),
        }
    }
}
fn image_acquisition_suffix(language: UiLanguage) -> &'static str {
    match language {
        shellboy_protocol::startup::UiLanguage::Ja => {
            "。画像ファイルがあれば /attach パス で下書きに添付できます"
        }
        shellboy_protocol::startup::UiLanguage::En => {
            ". If you have an image file, use /attach PATH to attach it to the draft"
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn thread_time_projection_preserves_raw_identity() {
        let rows = vec![
            ThreadSummary {
                detail_revision: 0,
                has_children: false,
                title_fallback: None,
                descendants: None,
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
                archived_at: None,
                tags: Vec::new(),
                last_end_message: None,
                last_input: None,
                activity: shellboy_protocol::activity::ActivityPhase::Idle,
                latest_run_stop_reason: None,
                revisit: None,
                thread_id: "valid".into(),
                title: String::new(),
                cwd: String::new(),
                parent_thread_id: None,
                state: "idle".into(),
                updated_at: "2026-10-25T09:30:00Z".into(),
                created_at: None,
                excerpt: String::new(),
                excerpt_complete: true,
            },
            ThreadSummary {
                detail_revision: 0,
                has_children: false,
                title_fallback: None,
                descendants: None,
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
                archived_at: None,
                tags: Vec::new(),
                last_end_message: None,
                last_input: None,
                activity: shellboy_protocol::activity::ActivityPhase::Idle,
                latest_run_stop_reason: None,
                revisit: None,
                thread_id: "unknown".into(),
                title: String::new(),
                cwd: String::new(),
                parent_thread_id: None,
                state: "idle".into(),
                updated_at: "unknown timezone/date".into(),
                created_at: None,
                excerpt: String::new(),
                excerpt_complete: true,
            },
        ];
        let times = thread_display_times(&rows);
        assert_eq!(times[0].thread_id, "valid");
        assert_eq!(times[0].raw_updated_at, "2026-10-25T09:30:00Z");
        assert_eq!(times[0].date_time.len(), 11);
        assert_eq!(times[0].time.len(), 5);
        assert_eq!(times[1].thread_id, "unknown");
        assert_eq!(times[1].date_time, "unknown timezone/date");
        assert_eq!(times[1].time, times[1].raw_updated_at);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod image_guidance_tests {
    #[test]
    fn offers_file_attachment_without_claiming_acquisition() {
        use shellboy_protocol::startup::UiLanguage;
        for (language, suffix) in [
            (
                UiLanguage::Ja,
                "。画像ファイルがあれば /attach パス で下書きに添付できます",
            ),
            (
                UiLanguage::En,
                ". If you have an image file, use /attach PATH to attach it to the draft",
            ),
        ] {
            assert_eq!(super::image_acquisition_suffix(language), suffix);
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod external_observation_tests {
    #[tokio::test]
    async fn external_refresh_failure_keeps_exact_accepted_result_and_reports_failure() {
        use crate::inspection_external::{self, CompletionOutcome};
        use crate::observation_notice::ObservationKind;
        let kind = ObservationKind::StandaloneClient;
        let first = inspection_external::request_identity("thread:a", &"same request", 1).unwrap();
        let mut slot = None;
        let (reply, report) = super::prepare_external::<crate::ui::test_host::TestHost>(
            shellboy_protocol::startup::UiLanguage::Ja,
            Ok(serde_json::json!({"ok":true,"fact":"original"})),
            65536,
            Some((first.clone(), kind, None)),
        )
        .await;
        assert!(
            report
                .unwrap()
                .fields
                .iter()
                .any(|field| field.value == "original")
        );
        let reply = reply.unwrap();
        let captured_at = reply.completed_at;
        assert_eq!(
            inspection_external::completed_observation(&mut slot, &first, reply, true, false),
            CompletionOutcome::Accepted
        );
        let second = inspection_external::request_identity("thread:a", &"same request", 2).unwrap();
        let previous = inspection_external::retained_result(&slot, &second, kind).unwrap();
        let (reply, report) = super::prepare_external::<crate::ui::test_host::TestHost>(
            shellboy_protocol::startup::UiLanguage::Ja,
            Ok(serde_json::json!({"ok":false,"error":"failed"})),
            65536,
            Some((second.clone(), kind, Some(previous))),
        )
        .await;
        assert!(
            report
                .unwrap()
                .fields
                .iter()
                .any(|field| field.value == "original")
        );
        assert_eq!(
            inspection_external::completed_observation(
                &mut slot,
                &second,
                reply.unwrap(),
                true,
                false
            ),
            CompletionOutcome::FailedRetained
        );
        let notice = inspection_external::prepare_refresh_notice(
            slot.as_ref().unwrap(),
            &second,
            true,
            false,
            false,
        );
        assert_eq!(notice.captured_at, Some(captured_at));
        assert!(
            notice
                .text_in(shellboy_protocol::startup::UiLanguage::Ja)
                .contains("再取得に失敗")
        );
        let other = inspection_external::request_identity("thread:b", &"same request", 3).unwrap();
        assert!(inspection_external::retained_result(&slot, &other, kind).is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod selection_read_tests {
    use super::*;
    use crate::ui::test_host::{FixtureClient, FixtureOperation, TestError, TestHost};

    /// The owner answers only `draft.get`; any other call fails the test.
    struct DraftOnly;
    impl FixtureClient for DraftOnly {
        fn from_fixture(_: FixtureOperation) -> Self {
            panic!("selection opens no editor")
        }
        fn fixture(&self) -> &FixtureOperation {
            panic!("selection opens no editor")
        }
        async fn selected<T: serde::de::DeserializeOwned>(
            command: Command,
        ) -> Result<T, TestError> {
            let Command::DraftGet(_) = command else {
                panic!("selection reads no History of its own: {command:?}")
            };
            Ok(serde_json::from_value(serde_json::json!({
                "selection_revision": 2,
                "draft": null,
                "view": {"anchor": {"node_id": "saved", "char_offset": 3}, "follow_tail": false},
            }))
            .expect("fixture draft state"))
        }
    }

    #[tokio::test]
    async fn selecting_a_thread_reads_only_its_draft_and_saved_position() {
        let (raw, incoming) = std::sync::mpsc::sync_channel(8);
        let updates = crate::update_delivery::BufferedUpdates::new(raw);
        let owner = crate::selected_history::Owner::<TestHost<DraftOnly>>::new(
            std::path::Path::new("."),
            "fixture",
        );
        select_thread(owner, &updates, "t", 1, 4, true)
            .await
            .unwrap();
        let delivered: Vec<_> = incoming.try_iter().collect();
        assert!(
            matches!(
                delivered.as_slice(),
                [
                    UiUpdate::SelectedDraft { thread_id, generation: 1, draft: None },
                    UiUpdate::ViewState { generation: 1, view_revision: 4, anchor, follow: false, .. },
                ] if thread_id == "t" && anchor.node_id.as_deref() == Some("saved")
            ),
            "{delivered:?}"
        );
        // A view this TUI already holds takes no saved position.
        let (raw, incoming) = std::sync::mpsc::sync_channel(8);
        let updates = crate::update_delivery::BufferedUpdates::new(raw);
        let owner = crate::selected_history::Owner::<TestHost<DraftOnly>>::new(
            std::path::Path::new("."),
            "fixture",
        );
        select_thread(owner, &updates, "t", 2, 4, false)
            .await
            .unwrap();
        assert!(matches!(
            incoming.try_iter().collect::<Vec<_>>().as_slice(),
            [UiUpdate::SelectedDraft { generation: 2, .. }]
        ));
    }
}
