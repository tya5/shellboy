//! Inventory and explicit removal of artifacts named by the maintenance writers.
use crate::{
    config::{PathEnvironment, resolve_cli_data_dir, resolve_config_path},
    protocol::{ApiError, ErrorCode},
};
use serde_json::{Value, json};
use std::{
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum ScratchGroup {
    Vacuum,
    Staging,
    Installer,
    Rollbacks,
}

#[derive(Debug)]
struct Item {
    path: PathBuf,
    pid: u32,
    directory: bool,
}

fn pid(text: &str) -> Option<u32> {
    let value: i32 = text.parse().ok()?;
    (value > 0 && value.to_string() == text).then_some(value as u32)
}

fn v4(text: &str, simple: bool) -> bool {
    uuid::Uuid::parse_str(text).is_ok_and(|id| {
        id.get_version_num() == 4
            && if simple {
                id.simple().to_string() == text
            } else {
                id.hyphenated().to_string() == text
            }
    })
}

fn vacuum_name(name: &str) -> Option<u32> {
    let (writer, id) = name.strip_prefix("vacuum-pid-")?.split_once('-')?;
    v4(id, false).then(|| pid(writer)).flatten()
}

fn stage_name(name: &str, accepts_target: impl FnOnce(&str) -> bool) -> Option<u32> {
    let (target, suffix) = name
        .strip_prefix('.')?
        .strip_suffix(".tmp")?
        .rsplit_once(".pid-")?;
    let (writer, id) = suffix.split_once('.')?;
    (accepts_target(target) && v4(id, false))
        .then(|| pid(writer))
        .flatten()
}

fn installer_name(name: &str, prefix: &str) -> Option<u32> {
    let (writer, suffix) = name.strip_prefix(prefix)?.split_once('.')?;
    let random = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let valid = if cfg!(windows) {
        suffix
            .split_once('.')
            .is_some_and(|(a, b)| random(a, 8) && random(b, 3))
    } else {
        random(suffix, 6)
    };
    valid.then(|| pid(writer)).flatten()
}

fn rollback_name(name: &str) -> Option<u32> {
    let (date, rest) = name
        .strip_prefix(if cfg!(windows) {
            "shellboy.exe.backup-"
        } else {
            "shellboy.backup-"
        })?
        .split_once('-')?;
    if date.len() != 16 || chrono::NaiveDateTime::parse_from_str(date, "%Y%m%dT%H%M%SZ").is_err() {
        return None;
    }
    if cfg!(windows) {
        let (writer, id) = rest.strip_prefix("pid-")?.split_once('-')?;
        v4(id, true).then(|| pid(writer)).flatten()
    } else {
        pid(rest)
    }
}

fn link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn label(path: &Path) -> Value {
    // A non-Unicode path is never a selectable string in a removal report.
    path.to_str().map_or_else(
        || json!({"display": path.to_string_lossy(), "non_unicode": true}),
        |s| json!(s),
    )
}

fn directory_entries(path: &Path) -> io::Result<Option<fs::ReadDir>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !link(&meta) => fs::read_dir(path).map(Some),
        Ok(_) => Err(io::Error::other("not a real directory")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Default)]
struct Scan {
    items: Vec<Item>,
    failures: Vec<Value>,
}

impl Scan {
    fn fail(&mut self, path: &Path, reason: impl std::fmt::Display) {
        self.failures
            .push(json!({"path":label(path), "reason":reason.to_string()}));
    }

    fn read(&mut self, root: &Path, directory: bool, identify: impl Fn(&str) -> Option<u32>) {
        let entries = match directory_entries(root) {
            Ok(Some(entries)) => entries,
            Ok(None) => return,
            Err(error) => return self.fail(root, error),
        };
        for entry in entries {
            match entry {
                Ok(entry) => {
                    if let Some(pid) = entry.file_name().to_str().and_then(&identify) {
                        self.items.push(Item {
                            path: entry.path(),
                            pid,
                            directory,
                        });
                    }
                }
                Err(error) => self.fail(root, error),
            }
        }
    }

    fn stage_target(&mut self, path: &Path) {
        // Match the actual target of the shared writer, without reading its contents.
        let target = match fs::canonicalize(path) {
            Ok(target) => target,
            Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
                Ok(_) => return self.fail(path, "cannot locate the linked writer destination; preserve and inspect its recovery files"),
                Err(error) => return self.fail(path, error),
            },
            Err(error) => return self.fail(path, error),
        };
        if let (Some(parent), Some(name)) = (target.parent(), target.file_name()) {
            self.read(parent, false, |entry| {
                stage_name(entry, |target| target == name.to_string_lossy())
            });
        }
    }

    fn sort(&mut self) {
        self.items.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        self.items.dedup_by(|a, b| a.path == b.path);
    }

    fn inventory(mut self, mut detail_bytes: usize) -> Value {
        self.sort();
        let mut total = 0u64;
        let mut items = Vec::new();
        let mut omitted_items = 0_u64;
        let mut omitted_failures = 0_u64;
        let mut failures = Vec::new();
        let mut include = |entry: &Value| {
            // A comma can precede each detail; the caller reserves envelope space.
            let bytes = entry.to_string().len().saturating_add(1);
            if bytes > detail_bytes {
                return false;
            }
            detail_bytes -= bytes;
            true
        };
        for item in std::mem::take(&mut self.items) {
            let bytes = match item.bytes() {
                Ok(bytes) => {
                    total = total.saturating_add(bytes);
                    Some(bytes)
                }
                Err(error) => {
                    self.fail(&item.path, error);
                    None
                }
            };
            let entry = json!({"path":label(&item.path),"bytes":bytes});
            if include(&entry) {
                items.push(entry);
            } else {
                omitted_items += 1;
            }
        }
        for failure in self.failures {
            if include(&failure) {
                failures.push(failure);
            } else {
                omitted_failures += 1;
            }
        }
        json!({"bytes":total,"items":items,"failures":failures,"omitted_items":omitted_items,"omitted_failures":omitted_failures})
    }
}

impl Item {
    fn validate(&self) -> io::Result<Metadata> {
        let meta = fs::symlink_metadata(&self.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.uid() != unsafe { libc::geteuid() } {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "not owned by the current user",
                ));
            }
        }
        if !link(&meta)
            && if self.directory {
                meta.is_dir()
            } else {
                meta.is_file()
            }
        {
            Ok(meta)
        } else {
            Err(io::Error::other(
                "not the expected regular file or directory",
            ))
        }
    }

    fn bytes(&self) -> io::Result<u64> {
        let meta = self.validate()?;
        if !self.directory {
            return Ok(meta.len());
        }
        let mut bytes = 0u64;
        let mut pending = vec![self.path.clone()];
        while let Some(dir) = pending.pop() {
            for entry in directory_entries(&dir)?.into_iter().flatten() {
                let path = entry?.path();
                let meta = fs::symlink_metadata(&path)?;
                if !link(&meta) {
                    if meta.is_dir() {
                        pending.push(path);
                    }
                    if meta.is_file() {
                        bytes = bytes.saturating_add(meta.len());
                    }
                }
            }
        }
        Ok(bytes)
    }
}

struct Roots<'a> {
    data: &'a Path,
    config: Option<&'a Path>,
    temp: PathBuf,
    install: Option<PathBuf>,
}

impl<'a> Roots<'a> {
    fn current(
        data: &'a Path,
        config: Option<&'a Path>,
        cwd: &Path,
        env: &PathEnvironment,
    ) -> Self {
        let var = |name| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let temp = if cfg!(windows) {
            std::env::temp_dir()
        } else {
            var("TMPDIR").unwrap_or_else(|| PathBuf::from("/tmp"))
        };
        let install = var("SHELLBOY_INSTALL_DIR").or_else(|| {
            if cfg!(windows) {
                env.localappdata
                    .as_ref()
                    .map(|path| path.join("Programs/shellboy"))
            } else {
                env.home.as_ref().map(|path| path.join(".local/bin"))
            }
        });
        let temp = cwd.join(temp);
        // The system temp alias can itself be a symlink (notably /tmp on macOS).
        let temp = fs::canonicalize(&temp).unwrap_or(temp);
        Self {
            data,
            config,
            temp,
            install: install.map(|path| cwd.join(path)),
        }
    }

    fn scan(&self, group: ScratchGroup) -> Scan {
        let mut scan = Scan::default();
        match group {
            ScratchGroup::Vacuum => scan.read(&self.data.join("tmp"), true, vacuum_name),
            ScratchGroup::Staging => {
                if let Some(path) = self.config {
                    scan.stage_target(path);
                    scan.stage_target(&crate::credential_store::path_beside(path));
                }
                let export = self.data.join("docs-export");
                match directory_entries(&export) {
                    Ok(Some(_)) => scan.read(&export.join("shellboy"), false, |name| {
                        stage_name(name, |target| {
                            target
                                .strip_prefix("guide-")
                                .and_then(|s| s.strip_suffix(".md"))
                                .is_some_and(|hash| {
                                    hash.len() == 64
                                        && hash.bytes().all(|b| {
                                            b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
                                        })
                                })
                        })
                    }),
                    Ok(None) => {}
                    Err(error) => scan.fail(&export, error),
                }
            }
            ScratchGroup::Installer => {
                scan.read(&self.temp, true, |name| {
                    installer_name(name, "shellboy-download-pid-")
                });
                if let Some(root) = &self.install {
                    scan.read(root, false, |name| {
                        installer_name(name, ".shellboy-install-pid-")
                    });
                }
            }
            ScratchGroup::Rollbacks => {
                if let Some(root) = &self.install {
                    scan.read(root, false, rollback_name);
                }
            }
        }
        scan
    }
}

pub(crate) fn inventory(
    data: &Path,
    config: Option<&Path>,
    cwd: &Path,
    detail_bytes: usize,
) -> Value {
    let roots = Roots::current(data, config, cwd, &PathEnvironment::current());
    json!({
        "vacuum": roots.scan(ScratchGroup::Vacuum).inventory(detail_bytes / 4),
        "staging": roots.scan(ScratchGroup::Staging).inventory(detail_bytes / 4),
        "installer": roots.scan(ScratchGroup::Installer).inventory(detail_bytes / 4),
        "rollbacks": roots.scan(ScratchGroup::Rollbacks).inventory(detail_bytes / 4),
    })
}

#[cfg(unix)]
fn writer_dead(pid: u32) -> io::Result<bool> {
    // Signal zero performs the kernel existence check without delivering a signal.
    if unsafe { libc::kill(pid as i32, 0) } == 0 {
        return Ok(false);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(true),
        Some(libc::EPERM) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(windows)]
fn writer_dead(pid: u32) -> io::Result<bool> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Storage::FileSystem::SYNCHRONIZE,
        System::Threading::{OpenProcess, WaitForSingleObject},
    };
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                Ok(true)
            } else {
                Err(error)
            };
        }
        let result = match WaitForSingleObject(handle, 0) {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        };
        CloseHandle(handle);
        result
    }
}

#[cfg(windows)]
fn delete_rollback(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::DeleteFileW;
    // Do not request POSIX disposition semantics on a potentially mapped image.
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { DeleteFileW(path.as_ptr()) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn delete_rollback(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

fn clear(
    roots: &Roots<'_>,
    group: ScratchGroup,
    file: Option<&Path>,
    confirm: bool,
) -> Result<Value, ApiError> {
    let _lock = if matches!(group, ScratchGroup::Vacuum) {
        Some(crate::app::OwnerLock::acquire(roots.data)?)
    } else {
        None
    };
    let mut scan = roots.scan(group);
    scan.sort();
    if let Some(path) = file {
        scan.items
            .retain(|item| item.path.as_os_str() == path.as_os_str());
        if scan.items.is_empty() {
            scan.fail(path, "not an exact path in the selected staging inventory");
        }
    }
    let mut removed = Vec::new();
    for item in std::mem::take(&mut scan.items) {
        let result = (|| -> io::Result<()> {
            if item.path.to_str().is_none() {
                return Err(io::Error::other("cannot report an exact non-Unicode path"));
            }
            item.validate()?;
            if !matches!(group, ScratchGroup::Vacuum) && !writer_dead(item.pid)? {
                return Err(io::Error::other(
                    "writer PID is still alive (or has been reused)",
                ));
            }
            if matches!(group, ScratchGroup::Installer) && !confirm {
                return Err(io::Error::other(
                    "cannot prove no installer child is still using this path; inspect it and pass --confirm-no-install only if no install is running",
                ));
            }
            if item.directory {
                fs::remove_dir_all(&item.path)
            } else if matches!(group, ScratchGroup::Rollbacks) {
                delete_rollback(&item.path)
            } else {
                fs::remove_file(&item.path)
            }
        })();
        match result {
            Ok(()) => removed.push(label(&item.path)),
            Err(error) => scan.fail(&item.path, error),
        }
    }
    let report = json!({"removed":removed,"failures":scan.failures});
    if scan.failures.is_empty() {
        Ok(report)
    } else {
        Err(
            ApiError::new(ErrorCode::IoFailed, "Some scratch paths were not removed")
                .details(report),
        )
    }
}

pub fn clear_scratch(
    data: Option<&Path>,
    config: Option<&Path>,
    cwd: &Path,
    group: ScratchGroup,
    file: Option<&Path>,
    confirm: bool,
) -> Result<Value, ApiError> {
    if matches!(group, ScratchGroup::Staging) != file.is_some()
        || (confirm && !matches!(group, ScratchGroup::Installer))
    {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Staging requires --file; --confirm-no-install is only for installer scratch",
        ));
    }
    let env = PathEnvironment::current();
    // Use the same selected data directory as storage status; do not parse config
    // contents to find a potential recovery copy of a malformed/missing config.
    let data = resolve_cli_data_dir(data, &env, cwd)
        .map_err(|e| ApiError::new(ErrorCode::ConfigInvalid, e.to_string()))?;
    let selected = if matches!(group, ScratchGroup::Staging) {
        Some(
            resolve_config_path(config, cwd, &env)
                .map_err(|e| ApiError::new(ErrorCode::ConfigInvalid, e.to_string()))?,
        )
    } else {
        None
    };
    clear(
        &Roots::current(&data, selected.as_deref(), cwd, &env),
        group,
        file,
        confirm,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(root: &Path) -> Roots<'_> {
        Roots {
            data: root,
            config: None,
            temp: root.join("downloads"),
            install: Some(root.join("install")),
        }
    }

    fn dead_writer() -> u32 {
        #[cfg(windows)]
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap();
        #[cfg(unix)]
        let mut child = std::process::Command::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        let id = child.id();
        assert!(child.wait().unwrap().success());
        assert!(writer_dead(id).unwrap());
        id
    }

    #[test]
    fn vacuum_listing_and_removal_only_cover_owned_names_and_require_owner_lock() {
        let root = tempfile::tempdir().unwrap();
        let roots = roots(root.path());
        let candidate = root.path().join(format!(
            "tmp/vacuum-pid-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(candidate.join("nested")).unwrap();
        fs::write(candidate.join("nested/sqlite-file"), b"one").unwrap();
        let unrelated = root.path().join("tmp/vacuum-pid-111-not-a-uuid");
        fs::create_dir(&unrelated).unwrap();
        let held = crate::app::OwnerLock::acquire(root.path()).unwrap();
        let status = roots.scan(ScratchGroup::Vacuum).inventory(usize::MAX);
        assert_eq!(status["bytes"], 3);
        assert_eq!(status["items"][0]["path"], label(&candidate));
        assert!(clear(&roots, ScratchGroup::Vacuum, None, false).is_err());
        assert!(candidate.exists());
        drop(held);
        assert_eq!(
            clear(&roots, ScratchGroup::Vacuum, None, false).unwrap()["removed"],
            json!([label(&candidate)])
        );
        assert!(!candidate.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn atomic_stage_needs_an_exact_path_and_a_dead_writer() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let roots = Roots {
            config: Some(&config),
            ..roots(root.path())
        };
        let stage = |name, pid| {
            root.path()
                .join(format!(".{name}.pid-{pid}.{}.tmp", uuid::Uuid::new_v4()))
        };
        let live = stage("config.toml", std::process::id());
        let dead = stage("credentials.toml", dead_writer());
        fs::write(&live, b"abc").unwrap();
        fs::write(&dead, b"abcd").unwrap();
        let other = stage("other.toml", dead_writer());
        fs::write(&other, b"ignored").unwrap();
        assert_eq!(
            roots.scan(ScratchGroup::Staging).inventory(usize::MAX)["bytes"],
            7
        );
        for path in [&live, &other] {
            assert!(clear(&roots, ScratchGroup::Staging, Some(path), false).is_err());
            assert!(path.exists());
        }
        assert_eq!(
            clear(&roots, ScratchGroup::Staging, Some(&dead), false).unwrap()["removed"],
            json!([label(&dead)])
        );
        assert!(!dead.exists());
        assert!(live.exists());
        assert!(!config.exists());
    }

    #[test]
    fn installer_confirmation_does_not_override_a_live_pid() {
        let root = tempfile::tempdir().unwrap();
        let roots = roots(root.path());
        let install = roots.install.as_ref().unwrap();
        fs::create_dir(&roots.temp).unwrap();
        fs::create_dir(install).unwrap();
        let suffix = if cfg!(windows) {
            "abcdefgh.ijk"
        } else {
            "abcdef"
        };
        let dead = roots
            .temp
            .join(format!("shellboy-download-pid-{}.{suffix}", dead_writer()));
        let live = install.join(format!(
            ".shellboy-install-pid-{}.{suffix}",
            std::process::id()
        ));
        fs::create_dir(&dead).unwrap();
        fs::write(dead.join("SHA256SUMS"), b"a").unwrap();
        fs::write(&live, b"b").unwrap();
        assert_eq!(
            roots.scan(ScratchGroup::Installer).inventory(usize::MAX)["bytes"],
            2
        );
        let report = clear(&roots, ScratchGroup::Installer, None, false)
            .unwrap_err()
            .details
            .unwrap();
        assert_eq!(report["failures"].as_array().unwrap().len(), 2);
        assert!(dead.exists());
        let report = clear(&roots, ScratchGroup::Installer, None, true)
            .unwrap_err()
            .details
            .unwrap();
        assert_eq!(report["removed"], json!([label(&dead)]));
        assert_eq!(report["failures"][0]["path"], label(&live));
        assert!(live.exists());
        assert!(!dead.exists());
    }

    #[test]
    fn rollback_scan_and_removal_leave_the_installed_binary() {
        let root = tempfile::tempdir().unwrap();
        let roots = roots(root.path());
        let install = roots.install.as_ref().unwrap();
        fs::create_dir(install).unwrap();
        let pid = dead_writer();
        let (binary, backup) = if cfg!(windows) {
            (
                "shellboy.exe",
                format!(
                    "shellboy.exe.backup-20261204T003000Z-pid-{pid}-{}",
                    uuid::Uuid::new_v4().simple()
                ),
            )
        } else {
            (
                "shellboy",
                format!("shellboy.backup-20261204T003000Z-{pid}"),
            )
        };
        let old = install.join(backup);
        fs::write(&old, b"old").unwrap();
        fs::write(install.join(binary), b"current").unwrap();
        assert_eq!(
            roots.scan(ScratchGroup::Rollbacks).inventory(usize::MAX)["bytes"],
            3
        );
        assert_eq!(
            clear(&roots, ScratchGroup::Rollbacks, None, false).unwrap()["removed"],
            json!([label(&old)])
        );
        assert_eq!(fs::read(install.join(binary)).unwrap(), b"current");
    }

    #[cfg(unix)]
    #[test]
    fn matching_link_is_reported_but_its_target_is_not_used() {
        let root = tempfile::tempdir().unwrap();
        let roots = roots(root.path());
        let target = root.path().join("outside");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep"), b"keep").unwrap();
        let tmp = root.path().join("tmp");
        fs::create_dir(&tmp).unwrap();
        let path = tmp.join(format!("vacuum-pid-1-{}", uuid::Uuid::new_v4()));
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let status = roots.scan(ScratchGroup::Vacuum).inventory(usize::MAX);
        assert_eq!(status["bytes"], 0);
        assert_eq!(status["failures"][0]["path"], label(&path));
        assert!(clear(&roots, ScratchGroup::Vacuum, None, false).is_err());
        assert_eq!(fs::read(target.join("keep")).unwrap(), b"keep");
    }
}
