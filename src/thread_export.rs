//! Client-side JSONL export. Only a complete, synced file is published.
use crate::atomic_file::AtomicFile;
use crate::protocol::{ApiError, Command, ErrorCode, Origin, PROTOCOL_VERSION};
use serde_json::{Value, json};
use shellboy_protocol::thread_export::{ExportError, stream};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, clap::Args)]
pub struct ExportOptions {
    #[arg(long = "thread")]
    pub thread_id: String,
    #[arg(long)]
    pub out: PathBuf,
}

pub async fn execute(
    options: ExportOptions,
    client: &crate::ipc::Client,
    origin: Option<Origin>,
) -> Result<Value, ApiError> {
    let target = Command::ThreadGet(crate::protocol::ThreadGetArgs {
        include_execution: false,
        thread_id: Some(options.thread_id),
        display: false,
    });
    let target = crate::cli::resolve_id_arguments(target, |kind, prefix| {
        crate::cli::resolve_owner_prefix(client, origin.as_ref(), kind, prefix, false)
    })
    .await?;
    let Command::ThreadGet(crate::protocol::ThreadGetArgs {
        include_execution: false,
        thread_id: Some(thread_id),
        ..
    }) = &target
    else {
        unreachable!()
    };
    let call = |command| async {
        let response = client.call(command, None, origin.clone()).await?;
        if response.ok {
            response.result
        } else {
            return Err(response.error.unwrap_or_else(bad_response));
        }
        .ok_or_else(bad_response)
    };
    let mut file = None;
    let trailer = stream(
        thread_id.clone(),
        || chrono::Utc::now().to_rfc3339(),
        PROTOCOL_VERSION,
        call,
        |bytes| {
            let mut write = || {
                if file.is_none() {
                    file = Some(new_output(&options.out)?);
                }
                file.as_mut()
                    .expect("output opened")
                    .file()
                    .write_all(&bytes)
            };
            std::future::ready(write())
        },
    )
    .await
    .map_err(|error| match error {
        ExportError::Owner(error) => error,
        ExportError::InvalidPage(_) => bad_response(),
        ExportError::Encode(error) => write_error(error.into()),
        ExportError::Sink(error) => write_error(error),
    })?;
    file.expect("successful export wrote its trailer")
        .publish(&options.out)
        .map_err(write_error)?;
    let result = json!({"lines":trailer.lines,"sha256":trailer.sha256});
    #[cfg(windows)]
    let result = match crate::atomic_file::privacy_warning(&options.out) {
        Some(warning) => {
            let mut result = result;
            result["warning"] = json!(warning);
            result
        }
        None => result,
    };
    Ok(result)
}

fn bad_response() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "Owner returned an invalid Thread export result",
    )
}
fn write_error(error: io::Error) -> ApiError {
    if let Some(in_use) = crate::atomic_file::file_in_use(&error) {
        return in_use;
    }
    ApiError::new(
        ErrorCode::IoFailed,
        format!("Cannot write Thread export: {error}"),
    )
}

fn new_output(path: &Path) -> io::Result<AtomicFile> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    AtomicFile::new(
        parent.join(format!(".thread-export-{}.tmp", uuid::Uuid::new_v4())),
        true,
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests;
