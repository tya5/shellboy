//! Discover Watch rows through the selected owner's creation-order ThreadList.
use crate::{
    host::Host,
    selected_browser::Browser,
    selected_history::Owner,
    thread_patch::{ThreadDisplayTime, WatchSummary, limited_thread_titles, thread_display_times},
};
use shellboy_protocol::{
    command_args::{ArchivedFilter, ThreadListArgs},
    states::ErrorCode,
    thread_reply::{ThreadListPage, ThreadSummary},
};
use tokio_util::sync::CancellationToken;

pub struct PreparedPage {
    pub page: ThreadListPage,
    pub watch_summaries: Vec<WatchSummary>,
    pub display_times: Vec<ThreadDisplayTime>,
    pub limited_titles: Vec<String>,
    pub read_at: String,
    pub continuation_limited: bool,
    pub notice: Option<String>,
}

pub fn summary(row: &ThreadSummary) -> WatchSummary {
    let activity = row.activity_detail.as_ref();
    WatchSummary::prepare(row).with_run(activity.map(|activity| activity.run.run_id.clone()))
}

pub async fn read<H: Host>(
    owner: &Owner<'_, H>,
    mut args: ThreadListArgs,
    stop: CancellationToken,
    progress_slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<PreparedPage, H::Error> {
    args.archived = ArchivedFilter::Include;
    args.include_activity = true;
    let _permit = tokio::select! { biased;
        _ = stop.cancelled() => return Err(H::error(ErrorCode::InvalidState, "Watch page observation closed")),
        permit = progress_slots.acquire_owned() => permit.map_err(|_| H::error(ErrorCode::InvalidState, "Watch page admission closed"))?,
    };
    let native = Browser::<H>::new(owner.data_dir, owner.instance);
    let page = native.list(args, &stop).await?;
    drop(_permit);
    let continuation_limited = page.items.is_empty() && page.next_cursor.is_some();
    let watch_summaries = page.items.iter().map(summary).collect();
    let display_times = thread_display_times(&page.items);
    Ok(PreparedPage {
        limited_titles: limited_thread_titles(&page.items),
        page,
        watch_summaries,
        display_times,
        read_at: chrono::Utc::now().to_rfc3339(),
        continuation_limited,
        notice: None,
    })
}
