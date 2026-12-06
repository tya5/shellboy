use crate::protocol::{ApiError, ErrorCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use shellboy_protocol::file_transfer::{
    FileIdentity, FileKind, FilePage, FileReadArgs, MAX_FILE_PAGE_BYTES,
};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

type Result<T> = std::result::Result<T, ApiError>;

fn read(args: FileReadArgs, limit: usize) -> Result<FilePage> {
    let path = Path::new(&args.path);
    if !path.is_absolute() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "File path must be absolute",
        ));
    }
    if args.offset != 0 && args.expected.is_none() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "File offset requires the previous page identity",
        ));
    }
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
    let remaining = identity.size.checked_sub(args.offset).ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "File offset is past the end of the file",
        )
    })?;
    let len = remaining.min(limit as u64) as usize;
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
    if identity != self::identity(&file)?
        || identity != self::identity(&open_regular(path).map_err(|_| conflict())?)?
    {
        return Err(conflict());
    }
    let end = args.offset + len as u64;
    Ok(FilePage {
        identity,
        kind: FileKind::Regular,
        bytes_base64: STANDARD.encode(bytes),
        next_offset: (remaining > len as u64).then_some(end),
    })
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

// The owner handles only the bounded pipes. The child is the only process that
// ever resolves or opens the target, including when the target is the live DB.
#[derive(serde::Serialize, serde::Deserialize)]
struct ChildRequest {
    args: FileReadArgs,
    byte_limit: usize,
}

pub(super) async fn read_in_child(args: FileReadArgs, operation_id: &str) -> Result<FilePage> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    let empty = crate::protocol::Response::success(
        operation_id,
        FilePage {
            identity: FileIdentity {
                volume: u64::MAX.to_string(),
                file: u64::MAX.to_string(),
                size: u64::MAX,
                modified_at: "0".repeat(64),
            },
            kind: FileKind::Regular,
            bytes_base64: String::new(),
            next_offset: Some(u64::MAX),
        },
    );
    let overhead = crate::protocol::encode_frame(&empty)?.len();
    let byte_limit = MAX_FILE_PAGE_BYTES.min((crate::protocol::MAX_FRAME_BYTES - overhead) / 4 * 3);
    if byte_limit == 0 {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "File page reply has no room for content",
        ));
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
    let mut input = child.stdin.take().ok_or_else(read_failed)?;
    let mut output = child.stdout.take().ok_or_else(read_failed)?;
    crate::protocol::write_frame(&mut input, &ChildRequest { args, byte_limit }).await?;
    input.shutdown().await.map_err(|_| read_failed())?;
    drop(input);
    let page = crate::protocol::read_frame::<_, Result<FilePage>>(&mut output)
        .await
        .map_err(|_| read_failed())?
        .ok_or_else(read_failed)?;
    if !child.wait().await.map_err(|_| read_failed())?.success() {
        return Err(read_failed());
    }
    page
}

pub fn run_file_read_child() -> std::process::ExitCode {
    use crate::protocol::{MAX_FRAME_BYTES, validation::ValidateArgument};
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
        let ChildRequest { args, byte_limit } = serde_json::from_slice(&body).ok()?;
        if !(1..=MAX_FILE_PAGE_BYTES).contains(&byte_limit) {
            return None;
        }
        let page = args.validate().and_then(|()| read(args, byte_limit));
        let bytes = crate::protocol::encode_frame(&page).ok()?;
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
