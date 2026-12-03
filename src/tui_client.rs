//! Core composition for an already handshaken terminal client.
use crate::{
    attachments::clipboard::{ClipboardAdapter, ClipboardPixels, CopyOutcome},
    config::CopyBackend,
    diagnostics::Diagnostics,
    frontend::{
        COMMAND_CAPACITY, ClipboardBackend, ClipboardFuture, run_client,
        update_delivery::BufferedUpdates,
    },
    protocol::ApiError,
    shared::content_filter::ContentFilterFacts,
    tui_client_operations as client_operations,
};
use shellboy_tui::ui_update::UiUpdate;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc::SyncSender},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

impl ClipboardBackend for ClipboardAdapter {
    fn capture(
        &self,
        timeout_ms: u64,
        cancel: CancellationToken,
    ) -> ClipboardFuture<'_, ClipboardPixels> {
        Box::pin(ClipboardAdapter::capture(self, timeout_ms, cancel))
    }
    fn copy(
        &self,
        text: String,
        backend: CopyBackend,
        max_bytes: usize,
        timeout_ms: u64,
        cancel: CancellationToken,
    ) -> ClipboardFuture<'_, CopyOutcome> {
        Box::pin(self.copy_text(text, backend, max_bytes, timeout_ms, cancel))
    }
}

/// Run the terminal client against the already handshaken owner instance.
pub async fn run_attached(
    loaded: crate::config::LoadedConfig,
    welcome: crate::ipc::Welcome,
    cwd: PathBuf,
    actions: impl Into<
        shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
    >,
    updates: SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
) -> Result<(), ApiError> {
    let context = client_operations::ClientContext {
        config_path: loaded.config_path,
        data_dir: loaded.data_dir,
        cwd: cwd.clone(),
    };
    Box::pin(run_client(
        Diagnostics::disabled(),
        actions.into(),
        BufferedUpdates::new(updates),
        cwd,
        context,
        Arc::new(loaded.config),
        welcome.instance_id,
        Arc::new(ClipboardAdapter::new()?),
        Arc::new(Semaphore::new(COMMAND_CAPACITY)),
        #[cfg(test)]
        None,
    ))
    .await
}
