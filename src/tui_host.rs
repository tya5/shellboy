//! Root binding for the attached client. Transport and the worker stay here.
use crate::{
    frontend::host::Host,
    protocol::{ApiError, Command, ErrorCode},
};
use serde::de::DeserializeOwned;
use std::path::Path;

pub(crate) struct Native;

impl Host for Native {
    type Error = ApiError;
    type OperationId = crate::shared::operations::OperationId;

    fn alias_paths(id: Self::OperationId) -> impl Iterator<Item = String> {
        crate::cli_catalogue::alias_paths(id)
    }

    async fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> Result<T, ApiError> {
        let response =
            crate::ipc::call_selected_operation(data_dir, instance, command, None).await?;
        if !response.ok {
            return Err(response.error.unwrap_or_else(invalid_response));
        }
        serde_json::from_value(response.result.ok_or_else(invalid_response)?)
            .map_err(|_| invalid_response())
    }

    async fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        crate::blocking_projection::work(work).await
    }
}

pub(crate) fn invalid_response() -> ApiError {
    ApiError::new(
        ErrorCode::ProtocolMismatch,
        "Invalid selected history response",
    )
}
