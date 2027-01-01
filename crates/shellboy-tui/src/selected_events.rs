//! Saved and live event waits over the exact selected owner connection.
use crate::host::Host;
use shellboy_protocol::{
    Command, command_args::EventsWaitArgs, event_reply::EventsWaitResult,
    wire_defaults::DEFAULT_WAIT_TIMEOUT_MS,
};
use std::path::Path;

pub async fn wait<H: Host>(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
) -> Result<EventsWaitResult, H::Error> {
    wait_scoped::<H>(data_dir, instance, after, more, None).await
}

pub async fn wait_scoped<H: Host>(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
    thread: Option<String>,
) -> Result<EventsWaitResult, H::Error> {
    let include_text = thread.is_some();
    let include_output = thread.is_none();
    let timeout_ms = if after.is_none() || more {
        0
    } else {
        DEFAULT_WAIT_TIMEOUT_MS
    };
    H::selected_call(
        data_dir,
        instance,
        Command::EventsWait(EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: after,
            thread_ids: thread.iter().cloned().collect(),
            timeout_ms,
            include_text,
            include_reasoning_activity: false,
            include_output,
            include_calls: false,
            history_display: thread.is_some(),
            history_thread_ids: thread.into_iter().collect(),
            outputs_thread_ids: Vec::new(),
            named_request_recipient: None,
            named_request_fence: None,
        }),
    )
    .await
}
