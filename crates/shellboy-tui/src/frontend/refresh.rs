//! The selected current view from the native owner: header, one window
//! observation with its display extents and queue, and the bounded pinned
//! tool nodes' facts from the same observation.
use super::*;
use crate::queue_model::KnownSubmission;
use crate::ui_update::UiUpdate;
use crate::{context_bar::ContextUsage, selection::ToolObservation};
use history_reader::{Anchor, Page};

pub(super) struct Query {
    pub data_dir: std::path::PathBuf,
    pub instance_id: String,
    pub thread: String,
    pub ids: Vec<String>,
    pub generation: Option<u64>,
    pub visible: bool,
    pub epoch: u64,
    pub render_width: u16,
    pub tool_scope: Option<ToolObservation>,
    pub known: Vec<KnownSubmission>,
    pub attempt_ids: Vec<String>,
}

/// The first pass covers every ID; inconclusive IDs only rotate on normal demand.
pub(super) struct PreviewResync {
    pub thread: String,
    pub generation: u64,
    unserved: std::collections::VecDeque<String>,
    recheck: std::collections::VecDeque<String>,
}

impl PreviewResync {
    pub fn new(thread: String, generation: u64, ids: Vec<String>) -> Self {
        Self {
            thread,
            generation,
            unserved: ids.into(),
            recheck: Default::default(),
        }
    }

    pub fn batch(&self) -> Vec<String> {
        let queue = if self.unserved.is_empty() {
            &self.recheck
        } else {
            &self.unserved
        };
        queue
            .iter()
            .take(shellboy_protocol::history_reply::MAX_HISTORY_ATTEMPT_IDS)
            .cloned()
            .collect()
    }

    pub fn accept(&mut self, observed: &[String], visible: &[String]) -> bool {
        let qualified = observed
            .iter()
            .filter(|id| self.unserved.contains(id) || self.recheck.contains(id))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let visited_first_pass = self.unserved.iter().any(|id| qualified.contains(id));
        let still_live = observed
            .iter()
            .filter(|id| qualified.contains(id.as_str()) && visible.contains(id))
            .cloned()
            .collect::<Vec<_>>();
        self.unserved
            .retain(|id| visible.contains(id) && !qualified.contains(id));
        self.recheck
            .retain(|id| visible.contains(id) && !qualified.contains(id));
        self.recheck.extend(still_live);
        visited_first_pass && !self.unserved.is_empty()
    }
}

/// Pinned tool nodes outside the window share its observation, at most 128.
const TOOL_SCOPE_NODES: usize = 128;

struct Current<F> {
    details: ThreadDetails,
    page: Page,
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
    attempt_ids: Vec<String>,
    mut tool_scope: Option<ToolObservation>,
    stop: CancellationToken,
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
    let mut args = history_reader::window_args(thread, Anchor::Tail, 49, 0, pinned);
    args.attempt_ids = attempt_ids;
    let page = history_reader::read_page(
        language,
        owner,
        render_width,
        known,
        args,
        None,
        |items| 0..items.len(),
        |_| None,
    )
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
        before_cursor,
        received,
        activity,
        context_usage,
        tool_scope,
    })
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
        render_width,
        tool_scope,
        known,
        attempt_ids,
    } = query;
    let _permit = permit;
    let owner = crate::selected_history::Owner::<H>::new(&data_dir, &instance_id);
    tokio::select! {biased;_=stop.cancelled()=>{},_=async {
        let receipts = H::read_receipt_states(owner, &ids).await;
        if !visible || generation.is_none() {
            let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions:Vec::new(),receipts,progress:None,epoch,generation}).await;
            return;
        }
        let generation=generation.expect("visible generation checked above");
        let tool_revision=tool_scope.as_ref().map(|scope|scope.revision);
        let Ok(_progress_permit)=progress_slots.acquire_owned().await else {
            let error=H::error(ErrorCode::InvalidState,"Current-view progress admission is closed");
            if let Some(revision)=tool_revision {
                update(&updates,UiUpdate::ToolFacts {thread_id:thread.clone(),generation,revision,result:Err(error.to_string())}).await;
            }
            let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions:Vec::new(),receipts,progress:Some(Err(error)),epoch,generation:Some(generation)}).await;
            return;
        };
        let current = read_current::<H>(&config, &owner, &thread, render_width, &known, attempt_ids, tool_scope, stop.clone()).await;
        drop(_progress_permit);
        let mut settled_submissions = Vec::new();
        let result: Result<ActivityProjection<H::ContentFilterFacts>, H::Error>=async {
            let Current {details, page, before_cursor, received, activity, context_usage, mut tool_scope} = current?;
            let Page {mut nodes, info, observation, ..} = page;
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
            update(&updates,UiUpdate::CurrentView {
                generation,details,context_usage,
                history:Box::new(UiUpdate::History {
                    thread_id:thread.clone(),generation,nodes,pending:info.pending,
                    read_revision:info.read_revision,before_cursor,append:false,
                    first_ordinal:info.first,selection_revision:info.revision,total_nodes:info.total,
                }),
                received,tool_facts:tool_scope,committed:info.committed,
                attempt_outcomes: observation.attempt_outcomes,
            }).await;
            Ok(activity)
        }.await;
        if let Err(error)=&result {
            if let Some(revision)=tool_revision {
                update(&updates,UiUpdate::ToolFacts {thread_id:thread.clone(),generation,revision,result:Err(error.to_string())}).await;
            }
            load_failed::<H>(&updates,thread.clone(),generation,error.clone()).await;
        }
        let _=sender.send(BackgroundResult::Refreshed {thread_id:thread,settled_submissions,receipts,progress:Some(result),epoch,generation:Some(generation)}).await;
    }=>{}}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_resync_preserves_failed_batch_then_covers_all_displayed_attempts() {
        let ids = (0..19).map(|n| format!("attempt-{n}")).collect::<Vec<_>>();
        let mut ledger = PreviewResync::new("t".into(), 1, ids.clone());
        let first = ledger.batch();
        assert_eq!(first.len(), 16);
        // A failure has no accepted delivery and therefore no acknowledgment.
        assert_eq!(ledger.batch(), first);
        let mut visible = ids.clone();
        visible.remove(0);
        assert!(ledger.accept(&first, &visible));
        let second = ledger.batch();
        assert_eq!([first.clone(), second.clone()].concat(), ids);
        assert!(!ledger.accept(&second, &visible));
        assert!(!ledger.batch().contains(&ids[0]));
        assert_eq!(ledger.batch()[..15], first[1..]);
    }

    #[tokio::test]
    async fn oversized_paused_scope_is_rejected_before_any_owner_read() {
        use crate::ui::test_host::{Facts, TestHost};

        let selected =
            crate::selected_history::Owner::<TestHost>::new(std::path::Path::new("."), "fixture");
        let scope = ToolObservation {
            revision: 7,
            view_revision: 3,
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
            Vec::new(),
            Some(scope),
            CancellationToken::new(),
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
