//! Core composition for an already handshaken terminal client.
use crate::{
    attachments::clipboard::{ClipboardAdapter, ClipboardPixels, CopyOutcome},
    config::CopyBackend,
    diagnostics::Diagnostics,
    frontend::{ClipboardBackend, ClipboardFuture},
    protocol::ApiError,
    shared::content_filter::ContentFilterFacts,
    tui_client_operations as client_operations,
};
use shellboy_tui::action_channel::COMMAND_CAPACITY;
use shellboy_tui::frontend::{ClientExit, run_client};
use shellboy_tui::{ui_update::UiUpdate, update_delivery::BufferedUpdates};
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
    Box::pin(run_client::<crate::tui_terminal::Native>(
        Diagnostics::disabled(),
        actions.into(),
        BufferedUpdates::new(updates),
        cwd,
        context,
        Arc::new(loaded.config),
        welcome.instance_id,
        Arc::new(ClipboardAdapter::new()?),
        Arc::new(Semaphore::new(COMMAND_CAPACITY)),
    ))
    .await
    .map_err(client_error)
}

pub(crate) fn client_error(error: ClientExit<ApiError>) -> ApiError {
    match error {
        ClientExit::Native(error) => error,
        ClientExit::Forced(message) => forced_shutdown_error(message),
    }
}

pub(crate) fn forced_shutdown_error(message: &'static str) -> ApiError {
    ApiError::new(crate::protocol::ErrorCode::InvalidState, message)
        .details(serde_json::json!({"forced_shutdown": true}))
}

async fn checked_storage<T>(
    control: &crate::control::Control,
    result: Result<T, ApiError>,
) -> Result<T, ApiError> {
    if result
        .as_ref()
        .err()
        .is_some_and(|error| error.is_storage_failure())
    {
        control.fail_storage().await;
    }
    result
}

pub async fn copy_source(
    control: &crate::control::Control,
    node_id: String,
    code_block: Option<usize>,
) -> Result<String, ApiError> {
    checked_storage(
        control,
        crate::tui_copying::text(
            control.store.config.ui.language,
            &crate::tui_host::selected_owner(control),
            node_id,
            code_block,
            None,
        )
        .await,
    )
    .await
}
