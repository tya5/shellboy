use super::{ReadEndpoint, decode_request_bytes, endpoint_mismatch};
use crate::protocol::{ApiError, Command, ErrorCode, MAX_FRAME_BYTES, Response};
use serde_json::Value;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Bridge handler stdio to the same selected native IPC endpoint on every line.
pub async fn relay_handler_stdio() -> Result<(), ApiError> {
    let data = std::env::var_os("SHELLBOY_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let instance = std::env::var("SHELLBOY_INSTANCE_ID").ok();
    let endpoint = match (data, instance) {
        (Some(data), Some(instance)) => ReadEndpoint::select(&data).await.and_then(|endpoint| {
            if endpoint.0.instance_id == instance {
                Ok(endpoint)
            } else {
                Err(endpoint_mismatch())
            }
        }),
        _ => Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Missing handler owner environment",
        )),
    };
    let mut input = BufReader::new(tokio::io::stdin());
    let mut output = tokio::io::stdout();
    let mut line = Vec::new();
    let io = |_| ApiError::new(ErrorCode::IoFailed, "Handler relay stdio failed");
    loop {
        line.clear();
        let mut oversized = false;
        loop {
            let chunk = input.fill_buf().await.map_err(io)?;
            if chunk.is_empty() {
                if line.is_empty() && !oversized {
                    return Ok(());
                }
                break;
            }
            let newline = chunk.iter().position(|&byte| byte == b'\n');
            let length = newline.unwrap_or(chunk.len());
            oversized |= length > MAX_FRAME_BYTES - line.len();
            if !oversized {
                line.extend_from_slice(&chunk[..length]);
            }
            input.consume(length + usize::from(newline.is_some()));
            if newline.is_some() {
                break;
            }
        }
        let response = if oversized {
            Response::failure(
                "",
                ApiError::new(
                    ErrorCode::InputLimit,
                    "Handler request exceeds the native frame limit",
                ),
            )
        } else {
            relay_line(endpoint.as_ref(), &line).await
        };
        let mut bytes = serde_json::to_vec(&response)
            .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Cannot encode handler response"))?;
        bytes.push(b'\n');
        output.write_all(&bytes).await.map_err(io)?;
        output.flush().await.map_err(io)?;
    }
}

pub(super) fn exchange_failure(
    id: String,
    launch_id: Option<String>,
    mut error: ApiError,
) -> Response<Value> {
    let details = error.details.get_or_insert_with(|| serde_json::json!({}));
    if !details.is_object() {
        *details = serde_json::json!({"cause_details": details.take()});
    }
    let details = details.as_object_mut().expect("object details");
    details
        .entry("request_may_have_been_applied")
        .or_insert(Value::Bool(false));
    details.insert("operation_id".into(), Value::String(id.clone()));
    if let Some(launch_id) = launch_id {
        details.insert("launch_id".into(), Value::String(launch_id));
    }
    Response::failure(id, error)
}

pub(crate) async fn relay_line(
    endpoint: Result<&ReadEndpoint, &ApiError>,
    line: &[u8],
) -> Response<Value> {
    let request = match decode_request_bytes(line) {
        Ok(Ok(request)) => request,
        Ok(Err((id, error))) => return exchange_failure(id.unwrap_or_default(), None, error),
        Err(error) => return exchange_failure(String::new(), None, error),
    };
    if let Err(error) = request.validate_envelope() {
        return exchange_failure(request.operation_id, None, error);
    }
    if !matches!(
        request.command,
        Command::AgentTurnWait(_)
            | Command::AgentSessionBind(_)
            | Command::AgentTurnAppend(_)
            | Command::AgentTurnFinish(_)
            | Command::AgentCheckFinish(_)
            | Command::AgentProcessIssue(_)
            | Command::AgentProcessRetire(_)
    ) {
        return exchange_failure(
            request.operation_id,
            None,
            ApiError::new(
                ErrorCode::InvalidArgument,
                "Handler relay accepts only handler requests",
            ),
        );
    }
    match endpoint {
        Ok(endpoint) => endpoint.relay_call(request).await,
        Err(error) => exchange_failure(request.operation_id, None, error.clone()),
    }
}
