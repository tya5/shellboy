//! Resolve portable sources from the canonical database directory, not the CWD.
use super::*;

fn unavailable() -> Error {
    err(
        "source_unavailable",
        "Portable source is missing or escapes its store",
    )
}

fn confined(base: &Path, relative: &str) -> Result<PathBuf> {
    if relative
        .split('/')
        .any(|part| matches!(part, "" | "." | "..") || part.contains(['\\', ':', '\0']))
    {
        return Err(err(
            "invalid_argument",
            "Portable paths must use relative slash-separated components",
        ));
    }
    let mut path = base.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        if std::fs::symlink_metadata(&path)
            .map_err(|_| unavailable())?
            .is_symlink()
        {
            return Err(unavailable());
        }
    }
    let canonical = std::fs::canonicalize(path).map_err(|_| unavailable())?;
    if !canonical.starts_with(base) {
        return Err(unavailable());
    }
    Ok(canonical)
}

pub(in crate::rag) fn resolve(database: &Path, relative: &str) -> Result<PathBuf> {
    confined(database.parent().ok_or_else(unavailable)?, relative)
}

pub(in crate::rag) fn original(database: &Path, root: &str, key: &str) -> Result<PathBuf> {
    let base = resolve(database, root)?;
    let path = if base.is_file() && base.file_name().and_then(|s| s.to_str()) == Some(key) {
        base
    } else {
        confined(&base, key)?
    };
    if !path.is_file() {
        return Err(unavailable());
    }
    Ok(path)
}
