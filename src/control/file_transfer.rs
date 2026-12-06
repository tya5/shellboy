use crate::protocol::{ApiError, ErrorCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use shellboy_protocol::file_transfer::{FileIdentity, FileKind, FilePage, FileReadArgs, MAX_FILE_PAGE_BYTES};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

type Result<T> = std::result::Result<T, ApiError>;

pub(super) fn read(args: FileReadArgs) -> Result<FilePage> {
    let path = Path::new(&args.path);
    if !path.is_absolute() {
        return Err(ApiError::new(ErrorCode::InvalidArgument, "File path must be absolute"));
    }
    if args.offset != 0 && args.expected.is_none() {
        return Err(ApiError::new(ErrorCode::InvalidArgument, "File offset requires the previous page identity"));
    }
    let mut file = open_regular(path).map_err(|error| if args.expected.is_some() { conflict() } else { error })?;
    let identity = identity(&file)?;
    if args.expected.as_ref().is_some_and(|expected| expected != &identity) {
        return Err(conflict());
    }
    let remaining = identity.size.checked_sub(args.offset).ok_or_else(|| {
        ApiError::new(ErrorCode::InvalidArgument, "File offset is past the end of the file")
    })?;
    let len = remaining.min(MAX_FILE_PAGE_BYTES as u64) as usize;
    let mut bytes = vec![0; len];
    file.seek(SeekFrom::Start(args.offset)).map_err(|_| read_failed())?;
    if let Err(error) = file.read_exact(&mut bytes) {
        return Err(if error.kind() == std::io::ErrorKind::UnexpectedEof { conflict() } else { read_failed() });
    }
    if identity != self::identity(&file)? || identity != self::identity(&open_regular(path).map_err(|_| conflict())?)? {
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
    let unavailable = || ApiError::new(ErrorCode::TargetUnavailable, "Cannot open a regular file at this path");
    let path = path.canonicalize().map_err(|_| unavailable())?;
    if !path.symlink_metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(unavailable());
    }
    crate::app::startup_stage::bounded_open(&path, u64::MAX).ok_or_else(unavailable)
}

fn identity(file: &File) -> Result<FileIdentity> {
    let metadata = file.metadata().map_err(|_| read_failed())?;
    let (volume, id) = file_key(file, &metadata)?;
    let modified_at = chrono::DateTime::<chrono::Utc>::from(metadata.modified().map_err(|_| read_failed())?).to_rfc3339();
    Ok(FileIdentity { volume: volume.to_string(), file: id.to_string(), size: metadata.len(), modified_at })
}

#[cfg(unix)]
fn file_key(_: &File, metadata: &Metadata) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn file_key(file: &File, _: &Metadata) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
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
        .details(serde_json::json!({"reason": "file_changed", "request_may_have_been_applied": false}))
}

fn read_failed() -> ApiError {
    ApiError::new(ErrorCode::IoFailed, "Cannot read file page")
        .hint("Discard any partial bytes and check that the owner can read the file")
}
