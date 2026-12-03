//! Bounded frontend browser observations, not a public CLI result.
use shellboy_protocol::{activity::ActivityPhase, thread_reply::ThreadSummary};

#[derive(Clone, Debug)]
pub struct BrowserPatch {
    pub generation: u64,
    pub read_sequence: u64,
    pub rows: Vec<ThreadSummary>,
    pub watch_summaries: Vec<WatchSummary>,
    pub display_times: Vec<ThreadDisplayTime>,
    pub missing_ids: Vec<String>,
    pub limited_titles: Vec<String>,
    pub excerpt: Option<(String, Result<String, String>)>,
}

/// Reader-prepared wall-clock labels. Raw timestamps remain authoritative.
#[derive(Clone, Debug)]
pub struct ThreadDisplayTime {
    pub thread_id: String,
    pub raw_updated_at: String,
    pub date_time: String,
    pub time: String,
}

#[derive(Clone, Debug)]
pub struct WatchSummary {
    pub thread_id: String,
    pub title: String,
    pub phase: ActivityPhase,
    pub updated_at: String,
    pub latest_run_id: Option<String>,
    pub created_at: Option<String>,
    /// The saved stop reason names an app exit/owner restart (never inferred).
    pub interrupted: bool,
}
impl WatchSummary {
    /// Worker-only bounded text preparation. updated_at is cache freshness, not unread identity.
    pub fn prepare(summary: &ThreadSummary) -> Self {
        Self {
            thread_id: summary.thread_id.clone(),
            title: safe_watch_text(&summary.title, 160),
            phase: summary.activity,
            updated_at: summary.updated_at.clone(),
            latest_run_id: None,
            created_at: summary.created_at.clone(),
            interrupted: matches!(
                summary.latest_run_stop_reason.as_deref(),
                Some("previous_instance_interrupted" | "app_shutdown")
            ),
        }
    }
    pub fn with_run(mut self, run: Option<String>) -> Self {
        self.latest_run_id = run;
        self
    }
}
pub fn watch_summary_bytes(summary: &WatchSummary) -> usize {
    [&summary.thread_id, &summary.title, &summary.updated_at]
        .into_iter()
        .chain(summary.latest_run_id.iter())
        .chain(summary.created_at.iter())
        .map(String::capacity)
        .sum()
}

pub fn safe_watch_text(text: &str, chars: usize) -> String {
    shellboy_protocol::plain_text::sanitize_plain(&text.chars().take(chars).collect::<String>(), 0)
        .0
        .replace(['\n', '\r', '\t'], " ")
        .chars()
        .take(chars)
        .collect()
}

pub fn thread_display_times(threads: &[ThreadSummary]) -> Vec<ThreadDisplayTime> {
    threads
        .iter()
        .map(|thread| {
            let (date_time, time) = match chrono::DateTime::parse_from_rfc3339(&thread.updated_at) {
                Ok(time) => {
                    let local = time.with_timezone(&chrono::Local);
                    (
                        local.format("%m-%d %H:%M").to_string(),
                        local.format("%H:%M").to_string(),
                    )
                }
                Err(_) => (thread.updated_at.clone(), thread.updated_at.clone()),
            };
            ThreadDisplayTime {
                thread_id: thread.thread_id.clone(),
                raw_updated_at: thread.updated_at.clone(),
                date_time,
                time,
            }
        })
        .collect()
}

pub fn limited_thread_titles(rows: &[ThreadSummary]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.title_truncated)
        .map(|row| row.thread_id.clone())
        .collect()
}
