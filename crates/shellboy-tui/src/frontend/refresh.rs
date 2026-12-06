//! The selected current view from the native owner: header, one window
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
    pub epoch: u64,
    pub pause_notification_epoch: u64,
    pub render_width: u16,
    pub tool_scope: Option<ToolObservation>,
    pub known: Vec<KnownSubmission>,
    pub ticket: Option<(u64, AppliedReply, ReplyViewport)>,
}

/// Pinned tool nodes outside the window share its observation, at most 128.
const TOOL_SCOPE_NODES: usize = 128;

struct Current<F> {
    details: ThreadDetails,
    page: Page,
    reply: ReplyCut,
    before_cursor: Option<String>,
    received: Option<received::Prepared>,
    activity: ActivityProjection<F>,
    context_usage: ContextUsage,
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
    stop: CancellationToken,
    (painted, viewport): (Option<PaintedReply>, ReplyViewport),
) -> Result<Current<H::ContentFilterFacts>, H::Error> {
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
    let details = owner.thread_header(thread).await?;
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
        requested: painted,
        applied: None,
        ticket: None,
        viewport: viewport.clone(),
        disposition: cut.painted,
        successor,
    };
    let window = owner
        .hydrate_window(
            cut.window,
            None,
            |items| 0..items.len(),
            |source| match anchor.filter(|anchor| anchor.node_id.as_ref() == Some(&source.node_id))
            {
                Some(anchor) => shellboy_protocol::command_args::HistoryDisplayPosition::Absolute {
                    offset: anchor.char_offset as u64,
                },
                None => shellboy_protocol::command_args::HistoryDisplayPosition::Tail,
            },
        )
        .await?;
    let page =
        history_reader::project_page(language, owner, render_width, known, thread, window, |_| {
            None
        })
        .await?;
    let before_cursor =
        history_reader::before_cursor::<H>(thread, page.info.first, page.info.revision)?;
    let read_revision = page.info.read_revision;
    let context_usage = reported_context_usage(details.context_usage.as_ref());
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
    let activity =
        H::project_activity(*owner, config, thread, details.activity.clone(), stop).await?;
    Ok(Current {
        details: crate::display_header::project(details, language),
        page,
        reply,
        before_cursor,
        received,
        activity,
        context_usage,
        tool_scope,
    })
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

pub(super) async fn run<H: Host<Error: Clone>>(
    query: Query,
    config: Arc<H::Config>,
    updates: impl UpdateTarget<H::Error, H::ContentFilterFacts> + Send + 'static,
    sender: mpsc::Sender<BackgroundResult<H::Error, H::ContentFilterFacts>>,
    stop: CancellationToken,
    progress_slots: Arc<Semaphore>,
    permit: tokio::sync::OwnedSemaphorePermit,
) {
    let Query {
        data_dir,
        instance_id,
        thread,
        ids,
        generation,
        visible,
        epoch,
        pause_notification_epoch,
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
            let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions:Vec::new(),receipts}).await;
            return;
        }
        let generation=generation.expect("visible generation checked above");
        let tool_revision=tool_scope.as_ref().map(|scope|scope.revision);
        let Ok(_progress_permit)=progress_slots.acquire_owned().await else {
            let error=H::error(ErrorCode::InvalidState,"Current-view progress admission is closed");
            if let Some(revision)=tool_revision {
                update(&updates,UiUpdate::ToolFacts {thread_id:thread.clone(),generation,revision,result:Err(error.to_string())}).await;
            }
            let _=sender.send(BackgroundResult::Progress {thread_id:thread.clone(),epoch,generation,pause_notification_epoch,result:Box::new(Err(error))}).await;
            let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions:Vec::new(),receipts}).await;
            return;
        };
        let (serial, scope) = ticket.map_or((None, (None, ReplyViewport::default())), |(serial, painted, viewport)| (Some(serial), (painted, viewport)));
        let current = read_current::<H>(&config, &owner, &thread, render_width, &known, tool_scope, stop.clone(), scope).await;
        drop(_progress_permit);
        let mut settled_submissions = Vec::new();
        let result: Result<_, H::Error>=async {
            let Current {details, page, mut reply, before_cursor, received, activity, context_usage, mut tool_scope} = current?;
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
            let (applied, received_apply) = tokio::sync::oneshot::channel();
            reply.ticket = serial;
            if serial.is_some() {
                reply.applied = Some(Arc::new(std::sync::Mutex::new(Some(applied))));
            }
            update(&updates,UiUpdate::CurrentView {
                reply:Some(Box::new(reply)),generation,details,context_usage,
                history:Box::new(UiUpdate::History {
                    thread_id:thread.clone(),generation,nodes,pending:info.pending,
                    read_revision:info.read_revision,before_cursor,append:false,
                    first_ordinal:info.first,selection_revision:info.revision,total_nodes:info.total,
                }),
                received,tool_facts:tool_scope,
            }).await;
            Ok((activity, serial.is_some().then_some(received_apply)))
        }.await;
        let (progress, received_apply) = match result {
            Ok((activity, received_apply)) => (Ok(activity), received_apply),
            Err(error) => {
                if let Some(revision)=tool_revision {
                    update(&updates,UiUpdate::ToolFacts {thread_id:thread.clone(),generation,revision,result:Err(error.to_string())}).await;
                }
                load_failed::<H>(&updates,thread.clone(),generation,error.clone()).await;
                (Err(error), None)
            }
        };
        // Activity is owner evidence, not an acknowledgement of the reply cut.
        // Keep the refresh slot held until apply without withholding activity.
        let _=sender.send(BackgroundResult::Progress {thread_id:thread.clone(),epoch,generation,pause_notification_epoch,result:Box::new(progress)}).await;
        if let Some(received_apply) = received_apply { let _ = received_apply.await; }
        let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions,receipts}).await;
    }=>{}}
}

#[cfg(test)]
mod tests {
    use super::*;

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
            CancellationToken::new(),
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
