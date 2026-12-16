//! Metadata and explicit removal for unfinished Ready endpoint publications.
use super::directory::{Dir, Entry};
use crate::{
    app::OwnerLock,
    protocol::{ApiError, ErrorCode},
};
use serde_json::{Value, json};
use std::{ffi::OsStr, io, path::Path};

const PREFIX: &str = "endpoint-";
const SUFFIX: &str = ".tmp";

pub(crate) fn name(instance_id: &str) -> String {
    format!("{PREFIX}{instance_id}{SUFFIX}")
}

fn eligible(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(PREFIX))
        .and_then(|name| name.strip_suffix(SUFFIX))
        .is_some_and(|text| {
            uuid::Uuid::parse_str(text)
                .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == text)
        })
}

pub(crate) fn summary(data: &Path) -> Value {
    let measure = || -> io::Result<(u64, u64)> {
        let dir = Dir::open(data)?;
        let (mut bytes, mut count) = (0_u64, 0_u64);
        dir.visit_names(|name| {
            if eligible(name) {
                match dir.entry(name) {
                    Ok(Entry::File(len)) => {
                        bytes = bytes.saturating_add(len);
                        count = count.saturating_add(1);
                    }
                    Ok(Entry::Directory) => {}
                    // Publication can finish while the read-only scan is in progress.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        })?;
        Ok((bytes, count))
    };
    match measure() {
        Ok((bytes, count)) => json!({"bytes": bytes, "count": count}),
        Err(_) => json!({"unavailable": true}),
    }
}

pub fn clear_endpoint_temps(
    config: Option<&Path>,
    data: Option<&Path>,
    cwd: &Path,
) -> Result<Value, ApiError> {
    let profile = crate::config::Config::load_with_overrides(
        config,
        data,
        cwd,
        &crate::config::PathEnvironment::current(),
    )
    .map_err(|error| ApiError::new(ErrorCode::ConfigInvalid, error.to_string()))?;
    clear(&profile.data_dir)
}

pub(crate) fn clear(data: &Path) -> Result<Value, ApiError> {
    let dir = Dir::open(data).map_err(io_error)?;
    #[cfg(unix)]
    let lock = OwnerLock::lock_existing_directory(data, dir)?;
    #[cfg(unix)]
    let dir = lock.directory();
    #[cfg(windows)]
    let _lock = OwnerLock::lock_existing_directory(&dir)?;
    #[cfg(windows)]
    let data = dir.path();

    if let Some(reason) = dir.removal_block() {
        return Err(ApiError::new(ErrorCode::IoFailed, reason));
    }
    let Some(prefix) = data.to_str() else {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Endpoint temp paths must be UTF-8",
        ));
    };
    let mut names = Vec::new();
    dir.visit_names(|name| {
        if eligible(name) {
            names.push(name.to_os_string());
        }
        Ok(())
    })
    .map_err(io_error)?;
    let mut removed = Vec::new();
    let mut failures = Vec::new();
    for name in names {
        let path = Path::new(prefix).join(&name);
        let path = path.to_str().expect("UTF-8 directory and filename");
        match dir
            .regular_len(&name)
            .and_then(|_| dir.unlink(&name, false))
        {
            Ok(()) => removed.push(path.to_owned()),
            Err(error) => failures.push(json!({"path": path, "reason": error.to_string()})),
        }
    }
    let report = json!({"removed": removed, "failures": failures});
    if failures.is_empty() {
        Ok(report)
    } else {
        Err(ApiError::new(
            ErrorCode::IoFailed,
            "Some endpoint temporaries could not be removed",
        )
        .details(report))
    }
}

fn io_error(error: io::Error) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, error.to_string())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_temps_status_distinguishes_empty_measured_and_unavailable() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        assert_eq!(summary(&data)["unavailable"], true);
        std::fs::create_dir(&data).unwrap();
        assert_eq!(summary(&data)["count"], 0);
        std::fs::write(data.join("endpoint.json"), "ready").unwrap();
        for unrelated in [
            "endpoint-other.tmp",
            "endpoint-00000000-0000-1000-8000-000000000000.tmp",
            "endpoint-ABCDEF00-0000-4000-8000-000000000000.tmp",
        ] {
            std::fs::write(data.join(unrelated), "other").unwrap();
        }
        std::fs::write(data.join(name(&uuid::Uuid::new_v4().to_string())), "temp").unwrap();
        let measured = summary(&data);
        assert_eq!(measured["count"], 1);
        assert_eq!(measured["bytes"], 4);
    }
}
