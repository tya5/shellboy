//! Static capabilities supplied by the binary composition root.
use serde::de::DeserializeOwned;
use shellboy_protocol::{Command, states::ErrorCode};
use std::{future::Future, path::Path};

pub trait Host {
    type Error;
    type OperationId;

    fn error(code: ErrorCode, message: &'static str) -> Self::Error;

    fn alias_paths(id: Self::OperationId) -> impl Iterator<Item = String>;

    fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send;

    fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send;
}
