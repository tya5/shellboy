//! Owner-wide saved Thread hints, owner marks and committed output entries; the
//! selected-Thread preview wait carries live text instead.
pub(super) use crate::tui_host::{wait_events as wait, wait_scoped_events as wait_scoped};
use shellboy_protocol::event_reply::EventsWaitResult;

/// Retire the old page ticket. Its normal first-page path supplies the bounded read.
pub(super) fn schedule_reload(
    page: &EventsWaitResult,
    browser: &mut shellboy_tui::browser_schedule::Browser,
) -> bool {
    use shellboy_protocol::event_reply::EventsWaitStatus;
    match page.status {
        EventsWaitStatus::ResyncRequired => browser.request_resync_localized(
            "会話一覧の変更通知を取りこぼしました。最新のページから再取得します",
            "Conversation-list changes were missed. Reloading from the newest page",
        ),
        EventsWaitStatus::Baseline => browser
            .request_resync_localized("会話一覧を再取得します", "Reloading the conversation list"),
        _ => return false,
    }
    true
}

#[cfg(test)]
pub(super) mod tests;
