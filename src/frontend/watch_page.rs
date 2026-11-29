//! Discover Watch rows through the selected owner's creation-order ThreadList.
use crate::{
    protocol::{ApiError, ErrorCode, Page, ThreadListArgs, ThreadSummary},
    ui::{ThreadDisplayTime, watch::WatchSummary},
};
use tokio_util::sync::CancellationToken;

pub(super) struct PreparedPage {
    pub page: Page<ThreadSummary>,
    pub watch_summaries: Vec<WatchSummary>,
    pub display_times: Vec<ThreadDisplayTime>,
    pub read_sequence: u64,
    pub limited_titles: Vec<String>,
    pub scope: Option<super::lineage::DescendantSnapshot>,
    pub read_at: String,
    pub continuation_limited: bool,
    pub notice: Option<String>,
}

pub(super) fn summary(row: &ThreadSummary) -> WatchSummary {
    let activity = row.activity_detail.as_ref();
    WatchSummary::prepare(row).with_identity(
        activity.map(|activity| activity.run.run_id.clone()),
        activity
            .and_then(|activity| activity.turn.as_ref())
            .and_then(|turn| turn.answer_node_id.clone()),
    )
}

pub(super) async fn read(
    owner: &super::native_history::Owner<'_>,
    mut args: ThreadListArgs,
    stop: CancellationToken,
    progress_slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<PreparedPage, ApiError> {
    args.archived = crate::protocol::ArchivedFilter::Include;
    args.include_activity = true;
    let _permit = tokio::select! { biased;
        _ = stop.cancelled() => return Err(ApiError::new(ErrorCode::InvalidState, "Watch page observation closed")),
        permit = progress_slots.acquire_owned() => permit.map_err(|_| ApiError::new(ErrorCode::InvalidState, "Watch page admission closed"))?,
    };
    let native = super::browser::NativeBrowser::new(owner.data_dir, owner.instance);
    let page = native.list(args, &stop).await?;
    drop(_permit);
    let continuation_limited = page.items.is_empty() && page.next_cursor.is_some();
    let watch_summaries = page.items.iter().map(summary).collect();
    let display_times = super::thread_display_times(&page.items);
    Ok(PreparedPage {
        limited_titles: super::limited_thread_titles(&page.items),
        page: Page {
            items: page.items,
            next_cursor: page.next_cursor,
        },
        watch_summaries,
        display_times,
        read_sequence: page.read_sequence,
        scope: None,
        read_at: chrono::Utc::now().to_rfc3339(),
        continuation_limited,
        notice: None,
    })
}
