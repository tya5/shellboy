use crate::protocol::{
    ApiError, Command, ErrorCode, FileIdentity, FileKind, FilePage, FileReadArgs, MAX_FRAME_BYTES,
    Request, Response, Validate,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, ApiError>;

fn read(args: FileReadArgs, operation_id: &str) -> Result<FilePage> {
    let path = Path::new(&args.path);
    let mut file = open_regular(path).map_err(|error| {
        if args.expected.is_some() {
            conflict()
        } else {
            error
        }
    })?;
    let identity = identity(&file)?;
    if args
        .expected
        .as_ref()
        .is_some_and(|expected| expected != &identity)
    {
        return Err(conflict());
    }
    let mut page = FilePage {
        identity,
        kind: FileKind::Regular,
        bytes_base64: String::new(),
        next_offset: None,
    };
    let len = page_len(&mut page, args.offset, operation_id)?;
    let mut bytes = vec![0; len];
    file.seek(SeekFrom::Start(args.offset))
        .map_err(|_| read_failed())?;
    if let Err(error) = file.read_exact(&mut bytes) {
        return Err(if error.kind() == std::io::ErrorKind::UnexpectedEof {
            conflict()
        } else {
            read_failed()
        });
    }
    if page.identity != self::identity(&file)?
        || page.identity != self::identity(&open_regular(path).map_err(|_| conflict())?)?
    {
        return Err(conflict());
    }
    page.bytes_base64 = STANDARD.encode(bytes);
    Ok(page)
}

fn page_len(page: &mut FilePage, offset: u64, operation_id: &str) -> Result<usize> {
    let remaining = page.identity.size.checked_sub(offset).ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "File offset is past the end of the file",
        )
    })?;
    let overhead = |page: &FilePage| -> Result<usize> {
        Ok(serde_json::to_vec(&Response::success(operation_id, page))
            .map_err(|_| read_failed())?
            .len())
    };
    // Base64 JSON text needs no escaping. A terminal page uses null instead
    // of a numeric cursor, so check that envelope separately.
    let final_overhead = overhead(page)?;
    if final_overhead <= MAX_FRAME_BYTES
        && remaining <= ((MAX_FRAME_BYTES - final_overhead) / 4 * 3) as u64
    {
        return Ok(remaining as usize);
    }
    page.next_offset = Some(0);
    let cursor_overhead = overhead(page)? - 1; // omit the one digit in the placeholder
    let mut low = 0;
    let mut high = (remaining.saturating_sub(1)).min((MAX_FRAME_BYTES / 4 * 3) as u64);
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        let digits = (offset + mid).ilog10() as usize + 1;
        if cursor_overhead + digits + (mid as usize).div_ceil(3) * 4 <= MAX_FRAME_BYTES {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    if low == 0 {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "File page reply has no room for content",
        ));
    }
    page.next_offset = Some(offset + low);
    Ok(low as usize)
}

fn open_regular(path: &Path) -> Result<File> {
    let unavailable = || {
        ApiError::new(
            ErrorCode::TargetUnavailable,
            "Cannot open a regular file at this path",
        )
    };
    let path = path.canonicalize().map_err(|_| unavailable())?;
    if !path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
    {
        return Err(unavailable());
    }
    crate::app::startup_stage::bounded_open(&path, u64::MAX).ok_or_else(unavailable)
}

fn identity(file: &File) -> Result<FileIdentity> {
    let metadata = file.metadata().map_err(|_| read_failed())?;
    let (volume, id) = file_key(file, &metadata)?;
    let modified_at =
        chrono::DateTime::<chrono::Utc>::from(metadata.modified().map_err(|_| read_failed())?)
            .to_rfc3339();
    Ok(FileIdentity {
        volume: volume.to_string(),
        file: id.to_string(),
        size: metadata.len(),
        modified_at,
    })
}

#[cfg(unix)]
fn file_key(_: &File, metadata: &Metadata) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_key(file: &File, _: &Metadata) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The owned handle remains live through the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(read_failed());
    }
    let info = unsafe { info.assume_init() };
    let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    if id == 0 {
        return Err(read_failed());
    }
    Ok((u64::from(info.dwVolumeSerialNumber), id))
}

fn conflict() -> ApiError {
    ApiError::new(ErrorCode::OperationConflict, "File changed during transfer")
        .hint("Discard any partial bytes and start a new file read")
        .details(
            serde_json::json!({"reason": "file_changed", "request_may_have_been_applied": false}),
        )
}

fn read_failed() -> ApiError {
    ApiError::new(ErrorCode::IoFailed, "Cannot read file page")
        .hint("Discard any partial bytes and check that the owner can read the file")
}

pub const FILE_READ_CHILD_ARG: &str = "--internal-file-read-page";

// Only the short-lived child resolves or opens the target, including a live DB.
pub(super) async fn read_in_child(
    request: Request,
    stop: &CancellationToken,
    disconnected: &CancellationToken,
) -> Result<serde_json::Value> {
    use std::process::Stdio;
    if stop.is_cancelled() || disconnected.is_cancelled() {
        return Err(cancelled());
    }
    let exe = std::env::current_exe().map_err(|_| read_failed())?;
    let mut child = tokio::process::Command::new(exe)
        .arg(FILE_READ_CHILD_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| read_failed())?;
    finish_child(&mut child, &request, stop, disconnected).await
}

async fn finish_child(
    child: &mut tokio::process::Child,
    request: &Request,
    stop: &CancellationToken,
    disconnected: &CancellationToken,
) -> Result<serde_json::Value> {
    use tokio::io::AsyncWriteExt;
    let exchange = async {
        let mut input = child.stdin.take().ok_or_else(read_failed)?;
        let mut output = child.stdout.take().ok_or_else(read_failed)?;
        crate::protocol::write_frame(&mut input, request).await?;
        input.shutdown().await.map_err(|_| read_failed())?;
        drop(input);
        let reply = crate::protocol::read_frame::<_, Response<serde_json::Value>>(&mut output)
            .await
            .map_err(|_| read_failed())?
            .ok_or_else(read_failed)?;
        let status = child.wait().await.map_err(|_| read_failed())?;
        if !status.success() || reply.operation_id != request.operation_id {
            return Err(read_failed());
        }
        Ok(reply)
    };
    let result = tokio::select! { biased;
        _ = stop.cancelled() => Err(cancelled()),
        _ = disconnected.cancelled() => Err(cancelled()),
        result = exchange => result,
    };
    let reply = match result {
        Ok(reply) => reply,
        Err(error) => {
            // Even if signaling fails (for example, the child already exited),
            // collect its status before returning to the admitted request.
            let _ = child.start_kill();
            child.wait().await.map_err(|_| read_failed())?;
            return Err(error);
        }
    };
    if reply.ok {
        reply.result.ok_or_else(read_failed)
    } else {
        Err(reply.error.unwrap_or_else(read_failed))
    }
}

fn cancelled() -> ApiError {
    ApiError::new(ErrorCode::InvalidState, "File read cancelled")
}

pub fn run_file_read_child() -> std::process::ExitCode {
    use std::io::Write;
    let run = || -> Option<()> {
        let mut stdin = std::io::stdin().lock();
        let mut header = [0; 4];
        stdin.read_exact(&mut header).ok()?;
        let size = u32::from_be_bytes(header) as usize;
        if size == 0 || size > MAX_FRAME_BYTES {
            return None;
        }
        let mut body = Vec::new();
        stdin.take(size as u64).read_to_end(&mut body).ok()?;
        if body.len() != size {
            return None;
        }
        let request: Request = serde_json::from_slice(&body).ok()?;
        request.validate().ok()?;
        let Command::FileRead(args) = request.command else {
            return None;
        };
        let reply = match read(args, &request.operation_id) {
            Ok(page) => Response::success(request.operation_id, page),
            Err(error) => Response::failure(request.operation_id, error),
        };
        let bytes = crate::protocol::encode_frame(&reply).ok()?;
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(&(bytes.len() as u32).to_be_bytes()).ok()?;
        stdout.write_all(&bytes).ok()?;
        stdout.flush().ok()
    };
    if run().is_some() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[tokio::test]
    async fn file_read_reaps_before_returning_after_cancellation_or_pipe_failure() {
        for mode in ["disconnect", "stop", "bad_frame"] {
            let stop = CancellationToken::new();
            let disconnected = CancellationToken::new();
            let request = Request::new(
                "probe",
                Command::FileRead(FileReadArgs {
                    path: "/fixture".into(),
                    offset: 0,
                    expected: None,
                }),
            );
            let script = if mode == "bad_frame" {
                "printf '\\000\\000\\000\\000'; exec sleep 60"
            } else {
                "exec sleep 60"
            };
            let mut child = tokio::process::Command::new("/bin/sh")
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            match mode {
                "disconnect" => disconnected.cancel(),
                "stop" => stop.cancel(),
                _ => {}
            }
            let error = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                finish_child(&mut child, &request, &stop, &disconnected),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert_eq!(
                error.code,
                if mode == "bad_frame" {
                    ErrorCode::IoFailed
                } else {
                    ErrorCode::InvalidState
                }
            );
            assert!(
                child.id().is_none(),
                "the wait must have reaped the process for {mode}"
            );
        }
    }
}
