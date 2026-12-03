//! Root binding for the attached client. Transport and the worker stay here.
use crate::{
    control::Control,
    protocol::{ApiError, Command, ErrorCode},
};
use serde::de::DeserializeOwned;
use shellboy_tui::host::Host;
use std::path::Path;

pub(crate) struct Native;
pub(crate) type SelectedOwner<'a> = shellboy_tui::selected_history::Owner<'a, Native>;

pub(crate) type SelectedBrowser<'a> = shellboy_tui::selected_browser::Browser<'a, Native>;

pub(crate) fn browser_observation_closed() -> ApiError {
    shellboy_tui::selected_browser::observation_closed::<Native>()
}

pub(crate) async fn wait_events(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
) -> Result<crate::protocol::EventsWaitResult, ApiError> {
    shellboy_tui::selected_events::wait::<Native>(data_dir, instance, after, more).await
}

pub(crate) async fn wait_scoped_events(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
    thread: Option<String>,
) -> Result<crate::protocol::EventsWaitResult, ApiError> {
    shellboy_tui::selected_events::wait_scoped::<Native>(data_dir, instance, after, more, thread)
        .await
}

pub(crate) fn from_native_tail(
    execution: &str,
    output: crate::protocol::ShellOutput,
    limit: usize,
    terminal: bool,
) -> Result<shellboy_tui::selected_preview::PreviewPage, ApiError> {
    shellboy_tui::selected_preview::from_native_tail::<Native>(execution, output, limit, terminal)
}

impl Host for Native {
    type Error = ApiError;
    type OperationId = crate::shared::operations::OperationId;

    fn error(code: ErrorCode, message: &'static str) -> ApiError {
        ApiError::new(code, message)
    }

    fn alias_paths(id: Self::OperationId) -> impl Iterator<Item = String> {
        crate::cli_catalogue::alias_paths(id)
    }

    async fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> Result<T, ApiError> {
        let events = matches!(&command, Command::EventsWait(_));
        let malformed = || {
            if events {
                ApiError::new(ErrorCode::ProtocolMismatch, "Invalid events response")
            } else {
                invalid_response()
            }
        };
        let response =
            crate::ipc::call_selected_operation(data_dir, instance, command, None).await?;
        if !response.ok {
            return Err(response.error.unwrap_or_else(malformed));
        }
        serde_json::from_value(response.result.ok_or_else(malformed)?).map_err(|_| malformed())
    }

    async fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        crate::blocking_projection::work(work).await
    }
}

pub(crate) fn invalid_response() -> ApiError {
    shellboy_tui::selected_history::invalid_response::<Native>()
}

fn compose_data_dir(control: &Control) -> &std::path::Path {
    control
        .store
        .database
        .path()
        .parent()
        .expect("owner database has a directory")
}

pub(crate) fn selected_owner(control: &Control) -> SelectedOwner<'_> {
    SelectedOwner::new(compose_data_dir(control), &control.store.instance_id)
}

async fn checked_storage<T>(control: &Control, result: Result<T, ApiError>) -> Result<T, ApiError> {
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
    control: &Control,
    node_id: String,
    code_block: Option<usize>,
) -> Result<String, ApiError> {
    checked_storage(
        control,
        crate::frontend::copying::text(
            control.store.config.ui.language,
            &selected_owner(control),
            node_id,
            code_block,
            None,
        )
        .await,
    )
    .await
}
