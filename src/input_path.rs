//! Local input paths only: no filesystem access, canonicalization, or wire policy.
pub(crate) use shellboy_protocol::input_path::{relative_to, utf8};

/// Maximum entries observed by a registered-folder walk.
pub(crate) const FOLDER_WALK_MAX_DEPTH: usize = 64;
pub(crate) const FOLDER_WALK_MAX_ENTRIES: usize = 100_000;

pub(crate) fn slash_path(
    argument: &str,
    cwd: &std::path::Path,
) -> Result<(std::path::PathBuf, String), &'static str> {
    let path = relative_to(std::path::Path::new(unquote(argument)), cwd);
    let wire = utf8(&path)?.to_owned();
    Ok((path, wire))
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value)
}
