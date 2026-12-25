//! The selected current view from the native owner: one window
//! observation with its display extents and queue, and the bounded pinned
//! tool nodes' facts from the same observation.
use super::*;
use crate::queue_model::KnownSubmission;
use crate::ui_update::{AppliedReply, ReplyCut, ReplyViewport, UiUpdate};
use crate::{context_bar::ContextUsage, selection::ToolObservation};
use history_reader::{Anchor, Page};
use shellboy_protocol::command_args::PaintedReply;
use shellboy_protocol::history_reply::LiveReply;

pub(super) struct Query {
    pub data_dir: std::path::PathBuf,
    pub instance_id: String,
    pub thread: String,
    pub ids: Vec<String>,
    pub generation: Option<u64>,
    pub visible: bool,
    pub render_width: u16,
    pub tool_scope: Option<ToolObservation>,
    pub known: Vec<KnownSubmission>,
    pub ticket: Option<(u64, AppliedReply, ReplyViewport)>,
}

/// Pinned tool nodes outside the window share its observation, at most 128.
const TOOL_SCOPE_NODES: usize = 128;

struct Current {
    page: Page,
    reply: ReplyCut,
    before_cursor: Option<String>,
    received: Option<received::Prepared>,
    tool_scope: Option<ToolObservation>,
}

/// Provider-reported tokens of `thread.get`'s last successful attempt; all
/// unknown when the owner reported none or could not bound that evidence.
fn reported_context_usage(usage: Option<&Value>) -> ContextUsage {
    let latest = usage.map(|usage| &usage["last_successful_attempt"]);
    let tokens = |key: &str| latest.and_then(|latest| latest[key].as_u64());
    ContextUsage {
        input_tokens: tokens("input_tokens"),
        cached_tokens: tokens("cached_tokens"),
        output_tokens: tokens("output_tokens"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn read_current<H: Host>(
    config: &H::Config,
    owner: &crate::selected_history::Owner<'_, H>,
    thread: &str,
    render_width: u16,
    known: &[KnownSubmission],
    mut tool_scope: Option<ToolObservation>,
    (painted, viewport): (Option<PaintedReply>, ReplyViewport),
) -> Result<Current, H::Error> {
    let language = H::language(config);
    if tool_scope
        .as_ref()
        .is_some_and(|scope| scope.nodes.len() > TOOL_SCOPE_NODES)
    {
        return Err(H::error(
            ErrorCode::InputLimit,
            "Visible tool source scope exceeds its node bound",
        ));
    }
    let pinned = tool_scope
        .as_ref()
        .map(|scope| {
            scope
                .nodes
                .iter()
                .map(|node| node.node_id.clone())
                .collect()
        })
        .unwrap_or_default();
    let anchor = viewport.anchor.as_ref();
    let (window_anchor, before, after) = match anchor.and_then(|anchor| anchor.node_id.clone()) {
        Some(node) => (Anchor::Node(node), 24, 25),
        None => (Anchor::Tail, 49, 0),
    };
    let cut = owner
        .conversation(
            history_reader::window_args(thread, window_anchor, before, after, pinned),
            painted.clone(),
            anchor.map(|anchor| anchor.char_offset as u64),
        )
        .await?;
    let successor = match cut.live {
        Some(live) if !live.text.is_empty() => {
            let instance = cut.instance_id;
            let thread = thread.to_owned();
            H::projection_work(move || project_reply(instance, thread, live, render_width)).await?
        }
        _ => None,
    };
    let reply = ReplyCut {
        history_fence: Some((
            cut.window
                .change_cursor
                .clone()
                .ok_or_else(crate::selected_history::invalid_response::<H>)?,
            cut.tail_node_id,
        )),
        requested: painted,
        applied: None,
        ticket: None,
        viewport: viewport.clone(),
        disposition: cut.painted,
        successor,
    };
    let window = crate::selected_history::SelectedWindow::from_display(
        cut.window,
        cut.display.unwrap_or_default(),
    )
    .ok_or_else(crate::selected_history::invalid_response::<H>)?;
    let page =
        history_reader::project_page(language, owner, render_width, known, thread, window, |_| {
            None
        })
        .await?;
    let before_cursor =
        history_reader::before_cursor::<H>(thread, page.info.first, page.info.revision)?;
    let read_revision = page.info.read_revision;
    if let Some(scope) = &mut tool_scope {
        let tools = page.observation.tools.clone();
        let sources = page.observation.pinned_sources.clone();
        let mut nodes = std::mem::take(&mut scope.nodes);
        nodes = H::projection_work(move || {
            crate::source_projection::apply_pinned(&mut nodes, &sources);
            crate::history_observation::tools::reset_observations(&mut nodes);
            crate::history_observation::tools::apply_window(&mut nodes, &tools);
            for node in &mut nodes {
                node.presentation.read_revision = read_revision;
            }
            nodes
        })
        .await?;
        scope.nodes = nodes;
    }
    let received = Some(received::read_native(owner, &page, render_width, language).await?);
    Ok(Current {
        page,
        reply,
        before_cursor,
        received,
        tool_scope,
    })
}

/// What became of the selected History baseline a refresh read offered (#694).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Baseline {
    /// The UI applied it; its fence is the scoped wait's baseline.
    Accepted,
    /// The UI dropped it: a newer History or preview was already shown.
    Rejected,
    /// The read failed before any baseline existed.
    Failed,
}

pub(super) enum HistoryPage {
    Accepted {
        cursor: String,
        more: bool,
        revision: u64,
    },
    Recover,
}

pub struct SelectedPage {
    pub(super) history: HistoryPage,
    preview_changed: bool,
    pub(super) facts_changed: bool,
    pub(super) settled_submissions: Vec<String>,
}

/// Reads selected by scoped History application; admission is owned by the client loop.
#[derive(Debug, PartialEq, Eq)]
pub enum SelectedPageRead {
    Preview,
    Baseline,
}

impl SelectedPage {
    pub fn request_reads(&self, mut request: impl FnMut(SelectedPageRead)) {
        if self.preview_changed {
            request(SelectedPageRead::Preview);
        }
        if matches!(self.history, HistoryPage::Recover) {
            request(SelectedPageRead::Baseline);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn apply_event_page<H: Host>(
    updates: &impl UpdateTarget<H::Error, H::ContentFilterFacts>,
    thread: &str,
    generation: u64,
    language: shellboy_protocol::startup::UiLanguage,
    width: u16,
    page: shellboy_protocol::event_reply::EventsWaitResult,
    mut revision: u64,
    stop: CancellationToken,
    owner: crate::selected_history::Owner<'_, H>,
    known: &[KnownSubmission],
) -> SelectedPage {
    use shellboy_protocol::event_reply::{EventsWaitStatus, PendingHoldUpdate};
    let ends = page.attempt_ends.unwrap_or_default();
    let resync = page.status == EventsWaitStatus::ResyncRequired || page.retention_changed;
    let mut gap = resync;
    // Shared saved notices belong to the owner-wide facts wait.
    let facts_changed = resync
        || page
            .changes
            .iter()
            .any(|change| change.thread_id == thread && change.thread_facts_seq.is_some())
        || ends.iter().any(|end| end.thread_id == thread);
    let mut covered_reply = None;
    let mut pending_lost = false;
    if !gap {
        for change in page
            .changes
            .into_iter()
            .filter(|change| change.thread_id == thread)
        {
            match change.pending_hold {
                Some(PendingHoldUpdate::Complete {
                    read_sequence,
                    items,
                }) => {
                    let (applied, receipt) = tokio::sync::oneshot::channel();
                    update(
                        updates,
                        UiUpdate::SelectedPendingHold {
                            thread_id: thread.into(),
                            generation,
                            read_sequence,
                            items,
                            applied: Arc::new(std::sync::Mutex::new(Some(applied))),
                        },
                    )
                    .await;
                    pending_lost |= !tokio::select! { _ = stop.cancelled() => false, result = receipt => result.unwrap_or(false) };
                }
                Some(PendingHoldUpdate::Lost { .. }) => pending_lost = true,
                None => {}
            }
            if change.history_coverage_lost {
                gap = true;
                break;
            }
            let Some(next) = change.history_revision else {
                continue;
            };
            if next <= revision {
                continue;
            }
            let Some(image) = change.history.filter(|image| image.revision == next) else {
                gap = true;
                break;
            };
            let adopted = ends.iter().find(|end| {
                end.thread_id == thread
                    && end.seq <= change.seq
                    && end.reply_id.as_ref() == Some(&image.row.node_id)
            });
            match apply_append::<H>(
                updates,
                thread,
                generation,
                language,
                width,
                image,
                adopted.is_some(),
                stop.clone(),
            )
            .await
            {
                Some((id, accepted_revision)) => {
                    revision = accepted_revision;
                    if let Some(end) = adopted {
                        covered_reply = Some((id, end.attempt_id.as_str()));
                    }
                }
                None => {
                    gap = true;
                    break;
                }
            }
        }
    }
    let mut changed = resync
        || ends.iter().any(|end| {
            end.thread_id == thread
                && !covered_reply.as_ref().is_some_and(|(id, attempt)| {
                    end.reply_id.as_ref() == Some(id) && end.attempt_id == *attempt
                })
        });
    for live in page
        .live_text
        .unwrap_or_default()
        .into_iter()
        .filter(|live| live.thread_id == thread)
    {
        if !covered_reply.as_ref().is_some_and(|(id, attempt)| {
            live.reply_id.as_ref() == Some(id) && live.attempt_id == *attempt
        }) {
            changed |= live.gap || live.deltas.iter().any(|delta| !delta.reasoning);
        }
        if let Some(age) = live.receive_age_ms
            && let Some(observed_at) =
                std::time::Instant::now().checked_sub(Duration::from_millis(age))
        {
            update(
                updates,
                UiUpdate::ModelReceive {
                    thread_id: thread.into(),
                    generation,
                    attempt_id: live.attempt_id,
                    observed_at,
                },
            )
            .await;
        }
    }
    let mut settled_submissions = Vec::new();
    if !gap && (pending_lost || facts_changed) {
        let cut = tokio::select! {
            _ = stop.cancelled() => None,
            result = read_pending_cut::<H>(owner, thread) => Some(result),
        };
        match cut {
            Some(Ok((read_revision, pending))) => {
                let enriched = if facts_changed {
                    match H::read_pending_queue(owner, thread, &pending, known).await {
                        Ok(queue) => Some(queue),
                        Err(error) => {
                            status(updates, Some(thread.into()), error).await;
                            None
                        }
                    }
                } else {
                    None
                };
                let update_value = if let Some(queue) = enriched {
                    settled_submissions.extend(
                        queue
                            .submitted
                            .iter()
                            .map(|entry| entry.operation_id.clone()),
                    );
                    UiUpdate::SelectedPending {
                        thread_id: thread.into(),
                        generation,
                        read_revision,
                        pending: queue,
                    }
                } else {
                    UiUpdate::SelectedPendingCut {
                        thread_id: thread.into(),
                        generation,
                        read_revision,
                        pending,
                    }
                };
                update(updates, update_value).await;
            }
            Some(Err(error)) => {
                status(updates, Some(thread.into()), error).await;
                gap = true;
            }
            None => gap = true,
        }
    }
    SelectedPage {
        history: if gap {
            HistoryPage::Recover
        } else {
            HistoryPage::Accepted {
                cursor: page.change_cursor,
                more: page.more,
                revision,
            }
        },
        preview_changed: changed,
        facts_changed,
        settled_submissions,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn apply_append<H: Host>(
    updates: &impl UpdateTarget<H::Error, H::ContentFilterFacts>,
    thread: &str,
    generation: u64,
    language: shellboy_protocol::startup::UiLanguage,
    width: u16,
    image: shellboy_protocol::history_reply::SelectedHistoryImage,
    adopted: bool,
    stop: CancellationToken,
) -> Option<(String, u64)> {
    let ordinal = image.total.checked_sub(1)?;
    if image.row.selection.thread_id != thread || image.row.selection.ordinal != ordinal {
        return None;
    }
    let selected = crate::selected_history::SelectedNode::from_display(image.row, image.display?)?;
    let id = selected.source.node_id.clone();
    let mut node = H::projection_work(move || {
        selected
            .display
            .into_ui_node(selected.source.node_id, width, language)
    })
    .await
    .ok()?;
    streams::seal_nodes::<H>(std::slice::from_mut(&mut node))
        .await
        .ok()?;
    let (applied, receipt) = tokio::sync::oneshot::channel();
    update(
        updates,
        UiUpdate::SavedHistoryAppend {
            thread_id: thread.into(),
            generation,
            append: Box::new(crate::ui_update::SavedHistoryAppend {
                base_revision: image.base_revision,
                revision: image.revision,
                total: image.total,
                predecessor: image.predecessor_node_id,
                node,
                adopted,
                applied: Arc::new(std::sync::Mutex::new(Some(applied))),
            }),
        },
    )
    .await;
    tokio::select! {
        _ = stop.cancelled() => None,
        result = receipt => result.ok()?.map(|revision| (id, revision)),
    }
}

fn project_reply(
    instance_id: String,
    thread_id: String,
    live: LiveReply,
    width: u16,
) -> Option<(PaintedReply, UiNode)> {
    use sha2::{Digest, Sha256};
    let start = usize::try_from(live.start).ok()?;
    let end = usize::try_from(live.end).ok()?;
    if start.checked_add(live.text.chars().count()) != Some(end) {
        return None;
    }
    let stamp = PaintedReply {
        instance_id,
        thread_id,
        reply_id: live.reply_id.clone(),
        start: live.start,
        end: live.end,
        sha256: Sha256::digest(&live.text)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    };
    let presentation = crate::presentation::project_stream_window(&live.text, start, &[], width);
    let node = UiNode {
        node_id: live.reply_id,
        role: "assistant".into(),
        text: live.text,
        base_char_offset: start,
        total_chars: end,
        reasoning_ranges: vec![],
        presentation,
    };
    Some((stamp, node))
}

pub(super) async fn read_preview<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    thread: &str,
    instance: &str,
    width: u16,
    (ticket, requested, viewport): (u64, AppliedReply, ReplyViewport),
) -> Result<ReplyCut, H::Error> {
    let observed: shellboy_protocol::history_reply::ConversationObservation = owner
        .call(Command::ConversationObserve(
            shellboy_protocol::command_args::ConversationObserveArgs {
                thread_id: thread.into(),
                display: None,
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 0,
                after: 0,
                painted: requested.clone(),
            },
        ))
        .await?;
    if observed.instance_id != instance || observed.window.thread_id != thread {
        return Err(crate::selected_history::invalid_response::<H>());
    }
    let successor = match observed.live {
        Some(live) if !live.text.is_empty() => {
            let thread = thread.to_owned();
            H::projection_work(move || project_reply(observed.instance_id, thread, live, width))
                .await?
        }
        _ => None,
    };
    Ok(ReplyCut {
        history_fence: None,
        requested,
        ticket: Some(ticket),
        viewport,
        applied: None,
        disposition: observed.painted,
        successor,
    })
}

async fn read_pending_cut<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    thread: &str,
) -> Result<(u64, shellboy_protocol::history_reply::HistoryWindowPending), H::Error> {
    let cut: shellboy_protocol::history_reply::HistoryPendingCut = owner
        .call(shellboy_protocol::Command::HistoryPendingCohort(
            shellboy_protocol::command_args::HistoryPendingCohortArgs {
                thread_id: thread.into(),
            },
        ))
        .await?;
    Ok((cut.read_sequence, cut.pending))
}

pub(super) async fn read_pending<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    thread: &str,
    known: &[KnownSubmission],
) -> Result<(u64, crate::queue_model::PendingMessages), H::Error> {
    let (sequence, cut) = read_pending_cut::<H>(owner, thread).await?;
    Ok((
        sequence,
        H::read_pending_queue(owner, thread, &cut, known).await?,
    ))
}

pub(super) struct FactQuery {
    pub data_dir: std::path::PathBuf,
    pub instance_id: String,
    pub thread: String,
    pub generation: u64,
    pub epoch: u64,
    pub unscoped_pending: Option<Vec<KnownSubmission>>,
    pub ids: Vec<String>,
}

pub(super) async fn facts<H: Host>(
    query: FactQuery,
    config: Arc<H::Config>,
    updates: impl UpdateTarget<H::Error, H::ContentFilterFacts> + Send + 'static,
    sender: mpsc::Sender<BackgroundResult<H::Error, H::ContentFilterFacts>>,
    stop: CancellationToken,
    _permit: tokio::sync::OwnedSemaphorePermit,
) {
    let FactQuery {
        data_dir,
        instance_id,
        thread,
        generation,
        epoch,
        unscoped_pending,
        ids,
    } = query;
    let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance_id);
    let receipts = H::read_receipt_states(owner, &ids);
    let visible = async {
        let activity = async {
            let header = owner.thread_header(&thread).await?;
            let usage = reported_context_usage(header.context_usage.as_ref());
            let activity = header.activity.clone();
            let details = owner
                .project_thread_header(header, H::language(&config))
                .await?;
            update(
                &updates,
                UiUpdate::SelectedHeader {
                    generation,
                    details: Box::new(details),
                    usage,
                },
            )
            .await;
            H::project_activity(owner, &config, &thread, activity, stop.clone()).await
        };
        let queue = async {
            match unscoped_pending {
                Some(known) => Some(read_pending::<H>(owner, &thread, &known).await),
                None => None,
            }
        };
        let (activity, queue) = tokio::join!(activity, queue);
        let mut settled = Vec::new();
        match queue {
            Some(Ok((read_revision, pending))) => {
                settled.extend(
                    pending
                        .submitted
                        .iter()
                        .map(|entry| entry.operation_id.clone()),
                );
                update(
                    &updates,
                    UiUpdate::SelectedPending {
                        thread_id: thread.clone(),
                        generation,
                        read_revision,
                        pending,
                    },
                )
                .await;
            }
            Some(Err(error)) => status(&updates, Some(thread.clone()), error).await,
            None => {}
        }
        let _ = sender
            .send(BackgroundResult::Progress {
                thread_id: thread.clone(),
                generation,
                epoch,
                result: Box::new(activity),
            })
            .await;
        settled
    };
    let (receipts, settled_submissions) = tokio::join!(receipts, async {
        tokio::select! { biased; _ = stop.cancelled() => Vec::new(), settled = visible => settled }
    });
    let _ = sender
        .send(BackgroundResult::SelectedFactsRead {
            thread_id: thread,
            generation,
            receipts,
            settled_submissions,
        })
        .await;
}

pub(super) async fn run<H: Host<Error: Clone>>(
    query: Query,
    config: Arc<H::Config>,
    updates: impl UpdateTarget<H::Error, H::ContentFilterFacts> + Send + 'static,
    sender: mpsc::Sender<BackgroundResult<H::Error, H::ContentFilterFacts>>,
    stop: CancellationToken,
    permit: tokio::sync::OwnedSemaphorePermit,
) {
    let Query {
        data_dir,
        instance_id,
        thread,
        ids,
        generation,
        visible,
        render_width,
        tool_scope,
        known,
        ticket,
    } = query;
    let _permit = permit;
    let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance_id);
    tokio::select! {biased;_=stop.cancelled()=>{},_=async {
        let receipts = H::read_receipt_states(owner, &ids).await;
        if !visible || generation.is_none() {
            let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions:Vec::new(),receipts,baseline:None}).await;
            return;
        }
        let generation=generation.expect("visible generation checked above");
        let tool_revision=tool_scope.as_ref().map(|scope|scope.revision);
        let (serial, scope) = ticket.map_or((None, (None, ReplyViewport::default())), |(serial, painted, viewport)| (Some(serial), (painted, viewport)));
        let current = read_current::<H>(&config, &owner, &thread, render_width, &known, tool_scope, scope).await;
        let mut settled_submissions = Vec::new();
        let result: Result<_, H::Error>=async {
            let Current {page, mut reply, before_cursor, received, mut tool_scope} = current?;
            let Page {mut nodes, info, ..} = page;
            let page_len=nodes.len();
            if let Some(scope)=&mut tool_scope {nodes.append(&mut scope.nodes);}
            // Raw previews are owned by visible UI items, not every Changed snapshot.
            streams::seal_nodes::<H>(&mut nodes).await?;
            if let Some(scope)=&mut tool_scope {scope.nodes=nodes.split_off(page_len);}
            let received=received.map(|received|Box::new(UiUpdate::IncompleteResponses {
                thread_id:thread.clone(),generation,selection_revision:received.selection_revision,
                view_revision:None,root_revision:received.root_revision,nodes:received.nodes,
            }));
            settled_submissions.extend(info.pending.submitted.iter().map(|entry|entry.operation_id.clone()));
            // The UI acknowledges only an applied baseline; a dropped one drops the sender.
            let (applied, received_apply) = tokio::sync::oneshot::channel();
            reply.ticket = serial;
            reply.applied = Some(Arc::new(std::sync::Mutex::new(Some(applied))));
            update(&updates,UiUpdate::CurrentView {
                reply:Some(Box::new(reply)),generation,thread_id:thread.clone(),
                history:Box::new(UiUpdate::History {
                    thread_id:thread.clone(),generation,nodes,pending:info.pending,
                    read_revision:info.read_revision,before_cursor,append:false,
                    first_ordinal:info.first,selection_revision:info.revision,total_nodes:info.total,
                }),
                received,tool_facts:tool_scope,
            }).await;
            Ok(received_apply)
        }.await;
        let baseline = match result {
            Ok(received_apply) => {
                if received_apply.await.is_ok() { Baseline::Accepted } else { Baseline::Rejected }
            }
            Err(error) => {
                if let Some(revision)=tool_revision {
                    update(&updates,UiUpdate::ToolFacts {thread_id:thread.clone(),generation,revision,result:Err(error.to_string())}).await;
                }
                if let Some(ticket) = serial {
                    // A reading position that left the selected path is not a failure:
                    // the view rebases to it or to the tail (#762).
                    let update_for_error = if H::error_code(&error) == ErrorCode::CursorExpired {
                        UiUpdate::HistoryInvalidated {
                            thread_id: thread.clone(), generation, view_revision: None,
                            history_ticket: Some(ticket),
                        }
                    } else {
                        UiUpdate::LoadFailed {
                            thread_id: thread.clone(), generation, view_revision: None,
                            history_ticket: Some(ticket), message: error.to_string(),
                        }
                    };
                    update(&updates, update_for_error).await;
                } else {
                    load_failed::<H>(&updates,thread.clone(),generation,error).await;
                }
                Baseline::Failed
            }
        };
        let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions,receipts,baseline:Some((generation,baseline))}).await;
    }=>{}}
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    struct GoneAnchor;
    impl crate::ui::test_host::FixtureClient for GoneAnchor {
        fn from_fixture(_: crate::ui::test_host::FixtureOperation) -> Self {
            panic!("the selected read opens no editor")
        }
        fn fixture(&self) -> &crate::ui::test_host::FixtureOperation {
            panic!("the selected read opens no editor")
        }
        async fn selected<T: serde::de::DeserializeOwned>(
            command: shellboy_protocol::Command,
        ) -> Result<T, crate::ui::test_host::TestError> {
            match command {
                shellboy_protocol::Command::ConversationObserve(_) => {
                    Err(crate::ui::test_host::TestError::new(
                        ErrorCode::CursorExpired,
                        "node is not on the selected path",
                    ))
                }
                command => panic!("unexpected owner call {command:?}"),
            }
        }
    }

    #[tokio::test]
    async fn a_saved_position_off_the_selected_path_rebases_without_a_failure() {
        use crate::ui::test_host::{Facts, TestHost};
        let (raw, incoming) = std::sync::mpsc::sync_channel(8);
        let (sender, mut results) = mpsc::channel(1);
        let viewport = ReplyViewport {
            revision: 3,
            anchor: Some(shellboy_protocol::draft::ViewAnchor {
                node_id: Some("rewound".into()),
                char_offset: 0,
            }),
        };
        run::<TestHost<GoneAnchor>>(
            Query {
                data_dir: ".".into(),
                instance_id: "fixture".into(),
                thread: "t".into(),
                ids: Vec::new(),
                generation: Some(1),
                visible: true,
                render_width: 80,
                tool_scope: None,
                known: Vec::new(),
                ticket: Some((5, None, viewport)),
            },
            Arc::new(Facts::default()),
            crate::update_delivery::BufferedUpdates::new(raw),
            sender,
            CancellationToken::new(),
            Arc::new(tokio::sync::Semaphore::new(1))
                .try_acquire_owned()
                .unwrap(),
        )
        .await;
        let delivered: Vec<_> = incoming.try_iter().collect();
        assert!(
            matches!(
                delivered.as_slice(),
                [UiUpdate::HistoryInvalidated {
                    thread_id,
                    generation: 1,
                    view_revision: None,
                    history_ticket: Some(5),
                }] if thread_id == "t"
            ),
            "{delivered:?}"
        );
        assert!(matches!(
            results.try_recv(),
            Ok(BackgroundResult::Refreshed {
                baseline: Some((1, Baseline::Failed)),
                ..
            })
        ));
    }

    #[tokio::test]
    async fn oversized_paused_scope_is_rejected_before_any_owner_read() {
        use crate::ui::test_host::{Facts, TestHost};

        let selected =
            crate::selected_history::Owner::<TestHost>::new(std::path::Path::new("."), "fixture");
        let scope = ToolObservation {
            revision: 7,
            view_revision: 3,
            anchor: None,
            nodes: (0..129)
                .map(|n| UiNode {
                    node_id: format!("source-{n}"),
                    ..Default::default()
                })
                .collect(),
        };
        let error = read_current::<TestHost>(
            &Facts::default(),
            &selected,
            "t",
            80,
            &[],
            Some(scope),
            (None, ReplyViewport::default()),
        )
        .await
        .err()
        .expect("scope must be rejected");
        assert_eq!(
            <TestHost as Host>::error_code(&error),
            ErrorCode::InputLimit
        );
    }
}
