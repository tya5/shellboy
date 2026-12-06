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
    control: &super::Control,
    request: Request,
    disconnected: &CancellationToken,
) -> Result<serde_json::Value> {
    use std::process::Stdio;
    let stop = &control.stop;
    if stop.is_cancelled() || disconnected.is_cancelled() {
        return Err(cancelled());
    }
    #[cfg(all(test, unix))]
    let probe = control.file_read_probe.lock().unwrap().take();
    #[cfg(all(test, unix))]
    if let Some(mut probe) = probe {
        return finish_child(
            &mut probe.child,
            &request,
            stop,
            disconnected,
            Some(probe.reap),
        )
        .await;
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
    finish_child(
        &mut child,
        &request,
        stop,
        disconnected,
        #[cfg(all(test, unix))]
        None,
    )
    .await
}

#[cfg(all(test, unix))]
pub(super) struct ReaderProbe {
    child: tokio::process::Child,
    reap: ReapProbe,
}

#[cfg(all(test, unix))]
struct ReapProbe {
    before_wait: tokio::sync::oneshot::Sender<()>,
    permit_wait: tokio::sync::oneshot::Receiver<()>,
    after_wait: tokio::sync::oneshot::Sender<std::process::ExitStatus>,
}

async fn finish_child(
    child: &mut tokio::process::Child,
    request: &Request,
    stop: &CancellationToken,
    disconnected: &CancellationToken,
    #[cfg(all(test, unix))] probe: Option<ReapProbe>,
) -> Result<serde_json::Value> {
    use tokio::io::AsyncWriteExt;
    let exchange = async {
        let mut input = child.stdin.take().ok_or_else(read_failed)?;
        let mut output = child.stdout.take().ok_or_else(read_failed)?;
        crate::protocol::write_frame(&mut input, request).await?;
        input.shutdown().await.map_err(|_| read_failed())?;
        drop(input);
        crate::protocol::read_frame::<_, Response<serde_json::Value>>(&mut output)
            .await
            .map_err(|_| read_failed())?
            .ok_or_else(read_failed)
    };
    let result = tokio::select! { biased;
        _ = stop.cancelled() => Err(cancelled()),
        _ = disconnected.cancelled() => Err(cancelled()),
        result = exchange => result,
    };
    if result.is_err() {
        let _ = child.start_kill();
    }
    #[cfg(all(test, unix))]
    let probe = if let Some(probe) = probe {
        let _ = probe.before_wait.send(());
        let _ = probe.permit_wait.await;
        Some(probe.after_wait)
    } else {
        None
    };
    // A valid exchange still owns the child until exit. Cancellation during
    // this wait requests termination without abandoning the reap obligation.
    let (result, status) = if result.is_ok() {
        let received = tokio::select! { biased;
            _ = stop.cancelled() => None,
            _ = disconnected.cancelled() => None,
            status = child.wait() => Some(status),
        };
        match received {
            Some(status) => (result, status),
            None => {
                let _ = child.start_kill();
                (Err(cancelled()), child.wait().await)
            }
        }
    } else {
        (result, child.wait().await)
    };
    let status = status.map_err(|_| read_failed())?;
    #[cfg(all(test, unix))]
    if let Some(reaped) = probe {
        let _ = reaped.send(status);
    }
    let reply = result?;
    if !status.success() || reply.operation_id != request.operation_id {
        return Err(read_failed());
    }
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
    let run = || -> Option<()> {
        let runtime = tokio::runtime::Builder::new_current_thread().build().ok()?;
        runtime.block_on(async {
            let request: Request = crate::protocol::read_frame(&mut tokio::io::stdin())
                .await
                .ok()??;
            request.validate().ok()?;
            let Command::FileRead(args) = request.command else {
                return None;
            };
            let reply = match read(args, &request.operation_id) {
                Ok(page) => Response::success(request.operation_id, page),
                Err(error) => Response::failure(request.operation_id, error),
            };
            crate::protocol::write_frame(&mut tokio::io::stdout(), &reply)
                .await
                .ok()
        })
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

    fn request(id: String) -> Request {
        Request::new(
            id,
            Command::FileRead(FileReadArgs {
                path: "/fixture".into(),
                offset: 0,
                expected: None,
            }),
        )
    }

    fn parked_reader(before_park: &str) -> tokio::process::Child {
        tokio::process::Command::new("/bin/sh")
            .args(["-c", before_park])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    }

    fn assert_killed(status: std::process::ExitStatus) {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn file_page_maximizes_native_envelope_across_cursor_width_boundary() {
        let mut page = FilePage {
            identity: FileIdentity {
                volume: "volume".into(),
                file: "file".into(),
                size: 30_000_000,
                modified_at: "2026-12-06T00:00:00Z".into(),
            },
            kind: FileKind::Regular,
            bytes_base64: String::new(),
            next_offset: None,
        };
        let op = "fixture-page";
        let boundary = 10_000_000;
        let template = page.clone();
        let encode = |len: usize, offset: u64| {
            let mut reply = template.clone();
            reply.next_offset = Some(offset + len as u64);
            reply.bytes_base64 = STANDARD.encode(vec![0; len]);
            crate::protocol::encode_frame(&Response::success(op, reply))
        };
        // Find the last candidate that fits at the wider cursor. Each probe
        // describes a real page ending at that cursor, at its own offset.
        let (mut fits, mut exceeds) = (0, MAX_FRAME_BYTES + 1);
        while exceeds - fits > 1 {
            let len = fits + (exceeds - fits) / 2;
            match encode(len, boundary - len as u64) {
                Ok(_) => fits = len,
                Err(error) => {
                    assert_eq!(error.code, ErrorCode::InputLimit);
                    exceeds = len;
                }
            }
        }
        let offset = boundary - exceeds as u64;
        let len = page_len(&mut page, offset, op).unwrap();
        assert_eq!(offset + len as u64, boundary - 1);
        assert_eq!(page.next_offset, Some(boundary - 1));
        assert!(encode(len, offset).is_ok());
        assert_eq!(offset + len as u64 + 1, boundary);
        assert_eq!(
            encode(len + 1, offset).unwrap_err().code,
            ErrorCode::InputLimit
        );
    }

    #[tokio::test]
    async fn file_read_admission_stays_held_until_cancelled_reader_is_reaped() {
        use tokio::io::AsyncReadExt;
        crate::test_watchdog::watchdog("cancel and reap admitted file readers", async {
            for stop_owner in [false, true] {
                let root = tempfile::tempdir().unwrap();
                let config = root.path().join("config.toml");
                std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
                let owner = crate::app::DataOwner::start(Some(config), Some(root.path().join("data")), root.path().into()).await.unwrap();
                let control = super::super::Control::new(&owner, root.path().into());
                let mut child = parked_reader("cat >/dev/null; printf R >&2; kill -STOP $$");
                let mut ready = child.stderr.take().unwrap();
                let (before_wait, waiting) = tokio::sync::oneshot::channel();
                let (permit, permit_wait) = tokio::sync::oneshot::channel();
                let (after_wait, reaped) = tokio::sync::oneshot::channel();
                *control.file_read_probe.lock().unwrap() = Some(ReaderProbe { child, reap: ReapProbe { before_wait, permit_wait, after_wait } });
                let disconnect = CancellationToken::new();
                let request = request(control.store.operation_epoch.mint());
                let response = tokio::spawn({
                    let control = control.clone();
                    let disconnect = disconnect.clone();
                    async move { control.request_cancellable(request, disconnect).await }
                });
                assert_eq!(ready.read_u8().await.unwrap(), b'R');
                assert_eq!(control.admission.active_count(), 1);
                if stop_owner { control.stop.cancel(); } else { disconnect.cancel(); }
                waiting.await.unwrap();
                assert_eq!(control.admission.active_count(), 1);
                assert!(!response.is_finished());
                permit.send(()).unwrap();
                assert_killed(reaped.await.unwrap());
                let reply = response.await.unwrap();
                assert_eq!(reply.error.unwrap().code, ErrorCode::InvalidState);
                assert_eq!(control.admission.active_count(), 0);
            }
        }).await.unwrap();
    }

    #[tokio::test]
    async fn file_read_reaps_after_bad_child_frame() {
        let mut child = parked_reader("printf '\\000\\000\\000\\000'; kill -STOP $$");
        let (before_wait, _) = tokio::sync::oneshot::channel();
        let (permit, permit_wait) = tokio::sync::oneshot::channel();
        permit.send(()).unwrap();
        let (after_wait, mut reaped) = tokio::sync::oneshot::channel();
        let error = crate::test_watchdog::watchdog(
            "reap file reader after malformed frame",
            finish_child(
                &mut child,
                &request("probe".into()),
                &CancellationToken::new(),
                &CancellationToken::new(),
                Some(ReapProbe {
                    before_wait,
                    permit_wait,
                    after_wait,
                }),
            ),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::IoFailed);
        assert_killed(
            reaped
                .try_recv()
                .expect("production wait reaped before returning"),
        );
        assert!(child.id().is_none());
    }
}
