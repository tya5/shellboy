//! Explicit cleanup of the diagnostic writer's numbered rotations.
use crate::protocol::{ApiError, ErrorCode};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

fn eligible_name(name: &str) -> bool {
    name.strip_prefix("shellboy.log.").is_some_and(|suffix| {
        matches!(suffix.as_bytes().first(), Some(b'1'..=b'9')) && suffix.parse::<usize>().is_ok()
    })
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn real_directory(directory: &Path) -> io::Result<Option<bool>> {
    let metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(metadata.is_dir() && !is_link(&metadata)))
}

fn candidate(entry: &fs::DirEntry) -> bool {
    entry.file_name().to_str().is_some_and(eligible_name)
}

pub(crate) fn rotated_bytes(directory: &Path) -> Result<u64, ApiError> {
    if real_directory(directory).map_err(|e| scan_error(directory, e))? != Some(true) {
        return Ok(0);
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(scan_error(directory, error)),
    };
    let mut bytes = 0_u64;
    for entry in entries {
        let entry = entry.map_err(|e| scan_error(directory, e))?;
        if !candidate(&entry) {
            continue;
        }
        match fs::symlink_metadata(entry.path()) {
            Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {
                bytes = bytes.saturating_add(metadata.len());
            }
            Ok(_) => {}
            // The live diagnostic writer can rotate between listing and metadata.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(scan_error(&entry.path(), error)),
        }
    }
    Ok(bytes)
}

pub fn clear_rotated_logs(
    config: Option<&Path>,
    data_dir: Option<&Path>,
    cwd: &Path,
) -> Result<Value, ApiError> {
    let loaded = crate::config::Config::load_with_overrides(
        config,
        data_dir,
        cwd,
        &crate::config::PathEnvironment::current(),
    )
    .map_err(|error| ApiError::new(ErrorCode::ConfigInvalid, error.to_string()))?;
    clear_directory(&loaded.data_dir)
}

fn clear_directory(data_dir: &Path) -> Result<Value, ApiError> {
    reportable_path(data_dir)?;
    let lock = crate::app::OwnerLock::acquire_file(data_dir)?;
    let directory = lock.resolved_directory(data_dir).join("logs");
    reportable_path(&directory)?;
    let mut paths = Vec::new();
    match real_directory(&directory).map_err(|e| scan_error(&directory, e))? {
        Some(true) => {
            // Complete enumeration and validate report paths before any unlink.
            let entries = fs::read_dir(&directory).map_err(|e| scan_error(&directory, e))?;
            for entry in entries {
                let entry = entry.map_err(|e| scan_error(&directory, e))?;
                if candidate(&entry) {
                    let path = entry.path();
                    let report = reportable_path(&path)?.to_owned();
                    paths.push((path, report));
                }
            }
        }
        None => {}
        Some(false) => {
            return Err(scan_error(
                &directory,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "diagnostics path is not a real directory",
                ),
            ));
        }
    }
    paths.sort_unstable();
    let mut removed = Vec::new();
    let mut failures = Vec::new();
    for (path, report) in paths {
        match remove(&path) {
            Ok(()) => removed.push(report),
            Err(error) => failures.push(json!({"path": report, "reason": error.to_string(), "os_error": error.raw_os_error()})),
        }
    }
    let result = json!({"removed": removed, "failures": failures});
    if failures.is_empty() {
        Ok(result)
    } else {
        Err(ApiError::new(
            ErrorCode::IoFailed,
            "Some rotated diagnostic logs could not be removed",
        )
        .details(result))
    }
}

fn remove(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular diagnostic log file",
        ));
    }
    fs::remove_file(path)
}

fn reportable_path(path: &Path) -> Result<&str, ApiError> {
    path.to_str().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "Log cleanup requires UTF-8 paths; no logs were removed",
        )
    })
}

fn scan_error(path: &Path, error: io::Error) -> ApiError {
    ApiError::new(
        ErrorCode::IoFailed,
        "Could not inspect rotated diagnostic logs",
    )
    .details(json!({"path": path.to_string_lossy(), "reason": error.to_string(), "os_error": error.raw_os_error()}))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_log_usage_counts_only_writer_rotations() {
        let root = tempfile::tempdir().unwrap();
        for (name, body) in [
            ("shellboy.log", "current"),
            ("shellboy.log.1", "one"),
            ("shellboy.log.23", "three"),
            ("shellboy.log.01", "other"),
            ("shellboy.log.+2", "other"),
        ] {
            fs::write(root.path().join(name), body).unwrap();
        }
        fs::create_dir(root.path().join("shellboy.log.2")).unwrap();
        assert_eq!(rotated_bytes(root.path()).unwrap(), 8);
    }
}
