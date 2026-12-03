//! Core-owned public frontend contracts.
pub mod activity;
use crate::{
    attachments::clipboard::{ClipboardPixels, CopyOutcome},
    config::CopyBackend,
    protocol::{ApiError, ErrorCode},
    shared::{content_filter::ContentFilterFacts, startup::UiLanguage},
};
use shellboy_tui::{
    action_channel::ActionStream,
    pending_updates::{UpdateTarget, update},
    ui_update::UiUpdate,
};
use std::{future::Future, pin::Pin, sync::mpsc::SyncSender, time::Duration};
use tokio_util::sync::CancellationToken;

pub type ClipboardFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ApiError>> + Send + 'a>>;
/// The native adapter is injectable so tests never modify the host clipboard.
pub trait ClipboardBackend: Send + Sync {
    fn capture(
        &self,
        timeout_ms: u64,
        cancel: CancellationToken,
    ) -> ClipboardFuture<'_, ClipboardPixels>;
    fn copy(
        &self,
        text: String,
        backend: CopyBackend,
        max_bytes: usize,
        timeout_ms: u64,
        cancel: CancellationToken,
    ) -> ClipboardFuture<'_, CopyOutcome>;
}
/// Publish saved progress facts; return whether foreground polling is needed.
/// An answered Run with owned background work remains visible through Changed
/// and local display clocks without periodic database polling.
pub async fn progress(
    data_dir: &std::path::Path,
    instance: &str,
    ui: &crate::config::Ui,
    updates: &SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
    thread: &str,
) -> Result<bool, ApiError> {
    let projection = activity::read(data_dir, instance, ui, thread).await?;
    update(updates, projection.progress_update(thread)).await;
    Ok(projection.poll_running)
}

/// Keep the terminal responsive while owned shutdown proceeds. A force request
/// becomes available only after the configured grace and is always explicit.
pub async fn wait_for_shutdown<F: Future<Output = Result<(), ApiError>>>(
    actions: &mut impl ActionStream<crate::client_operation::ClientOperation>,
    updates: &SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
    grace: Duration,
    shutdown: F,
) -> Result<(), ApiError> {
    wait_for_shutdown_updates(actions, updates, grace, shutdown).await
}
async fn wait_for_shutdown_updates<F: Future<Output = Result<(), ApiError>>>(
    actions: &mut impl ActionStream<crate::client_operation::ClientOperation>,
    updates: &(impl UpdateTarget<ApiError, ContentFilterFacts> + ?Sized),
    grace: Duration,
    shutdown: F,
) -> Result<(), ApiError> {
    wait_for_shutdown_updates_localized(actions, updates, grace, shutdown, UiLanguage::En).await
}
pub(crate) async fn wait_for_shutdown_updates_localized<
    F: Future<Output = Result<(), ApiError>>,
>(
    actions: &mut impl ActionStream<crate::client_operation::ClientOperation>,
    updates: &(impl UpdateTarget<ApiError, ContentFilterFacts> + ?Sized),
    grace: Duration,
    shutdown: F,
    language: UiLanguage,
) -> Result<(), ApiError> {
    shellboy_tui::lifecycle::wait_for_shutdown(actions, updates, grace, shutdown, language)
        .await
        .map_err(|message| {
            ApiError::new(ErrorCode::InvalidState, message)
                .details(serde_json::json!({"forced_shutdown": true}))
        })?
}
