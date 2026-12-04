//! Inventory and explicit removal of artifacts named by the maintenance writers.
use super::directory::Dir;
use crate::{
    config::{PathEnvironment, resolve_cli_data_dir, resolve_config_path},
    protocol::{ApiError, ErrorCode},
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum ScratchGroup {
    Vacuum,
    Staging,
    Installer,
    Rollbacks,
    /// Remove unfinished Ready endpoint publications with the owner stopped.
    EndpointTemps,
}

struct Item {
    root: Arc<Dir>,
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

fn label(path: &Path) -> Value {
    // A non-Unicode path is never a selectable string in a removal report.
    path.to_str().map_or_else(
        || json!({"display": path.to_string_lossy(), "non_unicode": true}),
        |s| json!(s),
    )
}

pub(crate) enum Detail {
    Item { path: Value, bytes: Option<u64> },
    Failure(Value),
}

#[derive(Default)]
struct Scan<'a> {
    observe: Option<&'a mut dyn FnMut(Detail)>,
    targets: std::collections::BTreeSet<PathBuf>,
    items: Vec<Item>,
    failures: Vec<Value>,
    roots: std::collections::BTreeMap<PathBuf, Arc<Dir>>,
}

impl Scan<'_> {
    fn fail(&mut self, path: &Path, reason: impl std::fmt::Display) {
        let detail = json!({"path":label(path), "reason":reason.to_string()});
        if let Some(observe) = &mut self.observe {
            observe(Detail::Failure(detail));
        } else {
            self.failures.push(detail);
        }
    }

    fn found(&mut self, item: Item) {
        if self.observe.is_none() {
            self.items.push(item);
            return;
        }
        let bytes = match item.measure() {
            Ok((bytes, blocked)) => {
                if let Some(reason) = blocked {
                    self.fail(&item.path, reason);
                }
                Some(bytes)
            }
            Err(error) => {
                self.fail(&item.path, error);
                None
            }
        };
        self.observe.as_mut().unwrap()(Detail::Item {
            path: label(&item.path),
            bytes,
        });
    }

    fn optional_root(&mut self, path: &Path) -> Option<Arc<Dir>> {
        if let Some(dir) = self.roots.get(path) {
            return Some(dir.clone());
        }
        match Dir::open(path) {
            Ok(dir) => {
                let dir = Arc::new(dir);
                self.roots.insert(path.to_path_buf(), dir.clone());
                Some(dir)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                self.fail(path, error);
                None
            }
        }
    }

    fn read(&mut self, path: &Path, directory: bool, identify: impl Fn(&str) -> Option<u32>) {
        if let Some(dir) = self.optional_root(path) {
            self.read_open(path, dir, directory, identify);
        }
    }

    fn read_open(
        &mut self,
        path: &Path,
        root: Arc<Dir>,
        directory: bool,
        identify: impl Fn(&str) -> Option<u32>,
    ) {
        if self.observe.is_some()
            && let Some(reason) = root.removal_block()
        {
            self.fail(path, reason);
        }
        if let Err(error) = root.visit_names(|name| {
            if let Some(pid) = name.to_str().and_then(&identify) {
                self.found(Item {
                    root: root.clone(),
                    path: path.join(name),
                    pid,
                    directory,
                });
            }
            Ok(())
        }) {
            self.fail(path, error);
        }
    }

    fn read_child(
        &mut self,
        parent: &Dir,
        path: &Path,
        name: &str,
        directory: bool,
        identify: impl Fn(&str) -> Option<u32>,
    ) {
        let path = path.join(name);
        match parent.child(name.as_ref()) {
            Ok(dir) => self.read_open(&path, Arc::new(dir), directory, identify),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => self.fail(&path, error),
        }
    }

    fn stage_target(&mut self, path: &Path) {
        let target = match stage_target(path) {
            Ok(target) => target,
            Err(error) => return self.fail(path, error),
        };
        if let (Some(parent), Some(name)) = (target.parent(), target.file_name())
            && self.targets.insert(target.clone())
        {
            self.read(parent, false, |entry| {
                stage_name(entry, |target| target == name.to_string_lossy())
            });
        }
    }

    fn sort(&mut self) {
        self.items.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        self.items.dedup_by(|a, b| a.path == b.path);
    }
}

fn stage_target(path: &Path) -> io::Result<PathBuf> {
    // Match the actual target of the shared writer, without reading its contents.
    match fs::canonicalize(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.to_path_buf()),
            Ok(_) => Err(io::Error::other(
                "cannot locate the linked writer destination; preserve and inspect its recovery files",
            )),
            Err(error) => Err(error),
        },
        result => result,
    }
}

fn guide_target(target: &str) -> bool {
    target
        .strip_prefix("guide-")
        .and_then(|s| s.strip_suffix(".md"))
        .is_some_and(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

impl Item {
    fn name(&self) -> &OsStr {
        self.path.file_name().expect("directory entry has a name")
    }

    fn measure(&self) -> io::Result<(u64, Option<&'static str>)> {
        if self.directory {
            self.root.scratch(self.name(), false)
        } else {
            self.root
                .regular_len(self.name())
                .map(|bytes| (bytes, None))
        }
    }

    fn remove(&self) -> io::Result<()> {
        if self.directory {
            self.root.scratch(self.name(), true).map(|_| ())
        } else {
            self.root.regular_len(self.name())?;
            self.root.unlink(self.name(), false)
        }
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

    fn select_staging(&self, file: &Path) -> io::Result<Item> {
        let invalid =
            || io::Error::other("not an exact staging path under the selected writer roots");
        let name = file
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(invalid)?;
        let parent = file.parent().ok_or_else(invalid)?;
        if parent.join(name).as_os_str() != file.as_os_str() {
            return Err(invalid());
        }
        let export = self.data.join("docs-export").join("shellboy");
        let (pid, dir) = if let Some(pid) =
            stage_name(name, guide_target).filter(|_| parent.as_os_str() == export.as_os_str())
        {
            (
                pid,
                Dir::open(self.data)?
                    .child(OsStr::new("docs-export"))?
                    .child(OsStr::new("shellboy"))?,
            )
        } else {
            let pid = self
                .config
                .into_iter()
                .flat_map(|path| {
                    [
                        path.to_path_buf(),
                        crate::credential_store::path_beside(path),
                    ]
                })
                .filter_map(|path| stage_target(&path).ok())
                .find_map(|target| {
                    if target.parent()?.as_os_str() != parent.as_os_str() {
                        return None;
                    }
                    let target = target.file_name()?.to_string_lossy();
                    stage_name(name, |name| name == target)
                })
                .ok_or_else(invalid)?;
            (pid, Dir::open(parent)?)
        };
        Ok(Item {
            root: Arc::new(dir),
            path: file.to_path_buf(),
            pid,
            directory: false,
        })
    }

    fn scan(&self, group: ScratchGroup) -> Scan<'static> {
        let mut scan = Scan::default();
        self.scan_into(group, &mut scan);
        scan
    }

    fn scan_into(&self, group: ScratchGroup, scan: &mut Scan<'_>) {
        match group {
            ScratchGroup::EndpointTemps => unreachable!("endpoint temps have a summary only"),
            ScratchGroup::Vacuum => {
                if let Some(root) = scan.optional_root(self.data) {
                    scan_vacuum(scan, &root, self.data);
                }
            }
            ScratchGroup::Staging => {
                if let Some(path) = self.config {
                    scan.stage_target(path);
                    scan.stage_target(&crate::credential_store::path_beside(path));
                }
                let export = self.data.join("docs-export");
                let export_dir = scan.optional_root(self.data).and_then(|root| {
                    match root.child(OsStr::new("docs-export")) {
                        Ok(dir) => Some(dir),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                        Err(error) => {
                            scan.fail(&export, error);
                            None
                        }
                    }
                });
                if let Some(parent) = export_dir {
                    scan.read_child(&parent, &export, "shellboy", false, |name| {
                        stage_name(name, guide_target)
                    });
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
    }
}

fn scan_vacuum(scan: &mut Scan<'_>, dir: &Dir, data: &Path) {
    scan.read_child(dir, data, "tmp", true, vacuum_name);
}

pub(crate) const GROUPS: [(ScratchGroup, &str); 4] = [
    (ScratchGroup::Vacuum, "vacuum"),
    (ScratchGroup::Staging, "staging"),
    (ScratchGroup::Installer, "installer"),
    (ScratchGroup::Rollbacks, "rollbacks"),
];

pub(crate) fn inventory(
    data: &Path,
    config: Option<&Path>,
    cwd: &Path,
    mut observe: impl FnMut(&str, Detail),
) {
    let roots = Roots::current(data, config, cwd, &PathEnvironment::current());
    for (group, key) in GROUPS {
        roots.scan_into(
            group,
            &mut Scan {
                observe: Some(&mut |detail| observe(key, detail)),
                ..Scan::default()
            },
        );
    }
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

fn clear(
    roots: &Roots<'_>,
    group: ScratchGroup,
    file: Option<&Path>,
    confirm: bool,
) -> Result<Value, ApiError> {
    #[cfg(windows)]
    let authority = matches!(group, ScratchGroup::Vacuum)
        .then(|| Dir::open(roots.data))
        .transpose()
        .map_err(|e| ApiError::new(ErrorCode::IoFailed, e.to_string()))?;
    #[cfg(windows)]
    let lock = authority
        .as_ref()
        .map(crate::app::OwnerLock::lock_directory)
        .transpose()?;
    #[cfg(unix)]
    let lock = matches!(group, ScratchGroup::Vacuum)
        .then(|| crate::app::OwnerLock::acquire_existing(roots.data))
        .transpose()?;
    #[cfg(unix)]
    let authority = lock.as_ref().map(|lock| lock.directory());
    #[cfg(windows)]
    let authority = authority.as_ref();
    let mut scan = if let Some(root) = authority {
        let mut scan = Scan::default();
        scan_vacuum(&mut scan, root, roots.data);
        scan
    } else if let Some(file) = file {
        let mut scan = Scan::default();
        match roots.select_staging(file) {
            Ok(item) => scan.items.push(item),
            Err(error) => scan.fail(file, error),
        }
        scan
    } else {
        roots.scan(group)
    };
    scan.sort();
    let mut removed = Vec::new();
    for item in std::mem::take(&mut scan.items) {
        let result = (|| -> io::Result<()> {
            if item.path.to_str().is_none() {
                return Err(io::Error::other("cannot report an exact non-Unicode path"));
            }
            if matches!(group, ScratchGroup::Vacuum) {
                return item.remove();
            }
            if !writer_dead(item.pid)? {
                return Err(io::Error::other(
                    "writer PID is still alive (or has been reused)",
                ));
            }
            if matches!(group, ScratchGroup::Installer) && !confirm {
                return Err(io::Error::other(
                    "cannot prove no installer child is still using this path; inspect it and pass --confirm-no-install only if no install is running",
                ));
            }
            item.remove()
        })();
        match result {
            Ok(()) => removed.push(label(&item.path)),
            Err(error) => scan.fail(&item.path, error),
        }
    }
    drop(lock);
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
    if matches!(group, ScratchGroup::EndpointTemps) {
        return super::endpoint_temps::clear(&data);
    }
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

    fn observe(roots: &Roots<'_>, group: ScratchGroup) -> Vec<Detail> {
        let mut details = Vec::new();
        roots.scan_into(
            group,
            &mut Scan {
                observe: Some(&mut |detail| details.push(detail)),
                ..Scan::default()
            },
        );
        details
    }

    fn measured(details: &[Detail]) -> u64 {
        details
            .iter()
            .filter_map(|detail| match detail {
                Detail::Item { bytes, .. } => *bytes,
                Detail::Failure(_) => None,
            })
            .sum()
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
        let candidate = root.path().join("tmp").join(format!(
            "vacuum-pid-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(candidate.join("nested")).unwrap();
        fs::write(candidate.join("nested").join("sqlite-file"), b"one").unwrap();
        let unrelated = root.path().join("tmp").join("vacuum-pid-111-not-a-uuid");
        fs::create_dir(&unrelated).unwrap();
        let held = crate::app::OwnerLock::acquire(root.path()).unwrap();
        let mut measured = 0;
        let mut observe = |detail| match detail {
            Detail::Item { path, bytes } => {
                assert_eq!(path, label(&candidate));
                measured += bytes.unwrap();
            }
            Detail::Failure(failure) => panic!("unexpected observation failure: {failure}"),
        };
        roots.scan_into(
            ScratchGroup::Vacuum,
            &mut Scan {
                observe: Some(&mut observe),
                ..Scan::default()
            },
        );
        assert_eq!(measured, 3);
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

    #[cfg(unix)]
    #[test]
    fn unix_shared_writer_directories_allow_status_but_require_sticky_protection_for_clear() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let mut roots = roots(root.path());
        let config_dir = root.path().join("config-dir");
        fs::create_dir(&config_dir).unwrap();
        let config = config_dir.join("config.toml");
        roots.config = Some(&config);
        let stage = config_dir.join(format!(
            ".config.toml.pid-{}.{}.tmp",
            dead_writer(),
            uuid::Uuid::new_v4()
        ));
        fs::write(&stage, b"stage").unwrap();
        fs::set_permissions(&config_dir, fs::Permissions::from_mode(0o770)).unwrap();

        let vacuum = root.path().join("tmp").join(format!(
            "vacuum-pid-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let nested = vacuum.join("nested");
        fs::create_dir_all(&nested).unwrap();
        let sqlite_file = nested.join("sqlite-file");
        fs::write(&sqlite_file, b"data").unwrap();
        fs::set_permissions(&nested, fs::Permissions::from_mode(0o707)).unwrap();

        for (group, selected, observed, blocked, bytes) in [
            (
                ScratchGroup::Staging,
                Some(stage.as_path()),
                &stage,
                &config_dir,
                5,
            ),
            (ScratchGroup::Vacuum, None, &vacuum, &vacuum, 4),
        ] {
            let mut item_seen = false;
            let mut reason_seen = false;
            let mut observe = |detail| match detail {
                Detail::Item {
                    path,
                    bytes: observed_bytes,
                } if path == label(observed) => {
                    assert_eq!(observed_bytes, Some(bytes));
                    item_seen = true;
                }
                Detail::Failure(failure) if failure["path"] == label(blocked) => {
                    reason_seen = true;
                }
                _ => {}
            };
            roots.scan_into(
                group,
                &mut Scan {
                    observe: Some(&mut observe),
                    ..Scan::default()
                },
            );
            assert!(item_seen && reason_seen);
            let report = clear(&roots, group, selected, false)
                .unwrap_err()
                .details
                .unwrap();
            assert!(report["removed"].as_array().unwrap().is_empty());
            assert_eq!(report["failures"][0]["path"], label(observed));
        }
        assert!(stage.exists() && sqlite_file.exists());

        fs::set_permissions(&config_dir, fs::Permissions::from_mode(0o1770)).unwrap();
        fs::set_permissions(&nested, fs::Permissions::from_mode(0o1707)).unwrap();
        clear(&roots, ScratchGroup::Staging, Some(&stage), false).unwrap();
        clear(&roots, ScratchGroup::Vacuum, None, false).unwrap();
        assert!(!stage.exists() && !vacuum.exists());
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
        assert_eq!(measured(&observe(&roots, ScratchGroup::Staging)), 7);
        for path in [&live, &other] {
            assert!(clear(&roots, ScratchGroup::Staging, Some(path), false).is_err());
            assert!(path.exists());
        }
        let export = root.path().join("docs-export").join("shellboy");
        fs::create_dir_all(&export).unwrap();
        let guide_stage = export.join(format!(
            ".guide-{}.md.pid-{}.{}.tmp",
            "a".repeat(64),
            dead_writer(),
            uuid::Uuid::new_v4()
        ));
        fs::write(&guide_stage, b"guide").unwrap();
        clear(&roots, ScratchGroup::Staging, Some(&guide_stage), false).unwrap();
        assert!(!guide_stage.exists());
        fs::remove_dir(&export).unwrap();
        fs::remove_dir(export.parent().unwrap()).unwrap();
        let bad_export = root.path().join("docs-export");
        fs::write(&bad_export, b"not a directory").unwrap();
        assert!(observe(&roots, ScratchGroup::Staging).iter().any(|detail| matches!(detail, Detail::Failure(failure) if failure["path"] == label(&bad_export))));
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
        assert_eq!(measured(&observe(&roots, ScratchGroup::Installer)), 2);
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
        assert_eq!(measured(&observe(&roots, ScratchGroup::Rollbacks)), 3);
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
        let details = observe(&roots, ScratchGroup::Vacuum);
        assert_eq!(measured(&details), 0);
        assert!(details.iter().any(
            |detail| matches!(detail, Detail::Failure(failure) if failure["path"] == label(&path))
        ));
        assert!(clear(&roots, ScratchGroup::Vacuum, None, false).is_err());
        assert_eq!(fs::read(target.join("keep")).unwrap(), b"keep");
    }
    #[cfg(unix)]
    #[test]
    fn dangling_config_link_reports_missing_destination_not_its_sibling() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::os::unix::fs::symlink("elsewhere/actual.toml", &config).unwrap();
        let sibling = root.path().join(format!(
            ".config.toml.pid-{}.{}.tmp",
            dead_writer(),
            uuid::Uuid::new_v4()
        ));
        fs::write(&sibling, b"keep").unwrap();
        let roots = Roots {
            config: Some(&config),
            ..roots(root.path())
        };
        let details = observe(&roots, ScratchGroup::Staging);
        assert!(
            !details
                .iter()
                .any(|detail| matches!(detail, Detail::Item { .. }))
        );
        assert!(details.iter().any(
            |detail| matches!(detail, Detail::Failure(failure) if failure["path"] == label(&config))
        ));
        assert!(clear(&roots, ScratchGroup::Staging, Some(&sibling), false).is_err());
        assert!(sibling.exists());
    }

    #[cfg(unix)]
    #[test]
    fn vacuum_lock_and_traversal_stay_on_the_open_root_after_parent_moves() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let selected = parent.join("data");
        let moved = root.path().join("moved");
        let foreign = root.path().join("foreign");
        let name = format!("vacuum-pid-1-{}", uuid::Uuid::new_v4());
        for dir in [&selected, &foreign.join("data")] {
            let scratch = dir.join("tmp").join(&name);
            fs::create_dir_all(&scratch).unwrap();
            fs::write(scratch.join("contents"), b"xyz").unwrap();
        }
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        fs::set_permissions(&selected, fs::Permissions::from_mode(0o755)).unwrap();
        let root_dir = Dir::open(&selected).unwrap();
        fs::rename(&parent, &moved).unwrap();
        std::os::unix::fs::symlink(&foreign, &parent).unwrap();
        let other_lock = crate::app::OwnerLock::acquire(&foreign.join("data")).unwrap();
        let lock = crate::app::OwnerLock::lock_directory(&selected, root_dir).unwrap();
        assert_eq!(
            fs::metadata(moved.join("data")).unwrap().mode() & 0o7777,
            0o700
        );
        assert!(crate::app::OwnerLock::acquire(&moved.join("data")).is_err());
        let mut scan = Scan::default();
        scan_vacuum(&mut scan, lock.directory(), &selected);
        assert_eq!(scan.items[0].measure().unwrap().0, 3);
        scan.items[0].remove().unwrap();
        assert!(!moved.join("data").join("tmp").join(&name).exists());
        assert!(
            foreign
                .join("data")
                .join("tmp")
                .join(&name)
                .join("contents")
                .exists()
        );
        drop(other_lock);
    }

    #[cfg(unix)]
    #[test]
    fn selected_non_vacuum_scratch_uses_open_writer_parents_after_redirect() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let moved = root.path().join("moved");
        let foreign = root.path().join("foreign");
        let roots = roots(&parent);
        let config = parent.join("config.toml");
        let roots = Roots {
            config: Some(&config),
            ..roots
        };
        let stage = format!(".config.toml.pid-123.{}.tmp", uuid::Uuid::new_v4());
        let download = "shellboy-download-pid-123.abcdef";
        let install_stage = ".shellboy-install-pid-123.abcdef";
        let rollback = "shellboy.backup-20261204T003000Z-123";
        for dir in [&parent, &foreign] {
            fs::create_dir_all(dir.join("downloads").join(download)).unwrap();
            fs::create_dir_all(dir.join("install")).unwrap();
            for (relative, bytes) in [
                (PathBuf::from(&stage), b"stage".as_slice()),
                (
                    Path::new("downloads").join(download).join("archive"),
                    b"download",
                ),
                (Path::new("install").join(install_stage), b"install"),
                (Path::new("install").join(rollback), b"rollback"),
            ] {
                fs::write(dir.join(relative), bytes).unwrap();
            }
        }
        let selections = [
            ScratchGroup::Staging,
            ScratchGroup::Installer,
            ScratchGroup::Rollbacks,
        ]
        .map(|group| roots.scan(group));
        assert_eq!(
            selections.each_ref().map(|scan| scan.items.len()),
            [1, 2, 1]
        );
        fs::rename(&parent, &moved).unwrap();
        std::os::unix::fs::symlink(&foreign, &parent).unwrap();
        for scan in selections {
            assert!(scan.failures.is_empty());
            for item in scan.items {
                let relative = item.path.strip_prefix(&parent).unwrap();
                assert!(item.measure().unwrap().0 > 0);
                item.remove().unwrap();
                assert!(!moved.join(relative).exists());
                assert!(foreign.join(relative).exists());
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn rollback_of_a_live_renamed_image_fails_until_process_exit() {
        use std::process::{Child, Command, Stdio};
        struct Running(Child);
        impl Drop for Running {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let root = tempfile::tempdir().unwrap();
        let roots = roots(root.path());
        let install = roots.install.as_ref().unwrap();
        fs::create_dir(install).unwrap();
        let writer = dead_writer();
        let image = install.join("shellboy.exe");
        let backup = install.join(format!(
            "shellboy.exe.backup-20261204T003000Z-pid-{writer}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::copy(
            std::env::var_os("ComSpec").expect("Windows command processor"),
            &image,
        )
        .unwrap();
        let mut running = Running(
            Command::new(&image)
                .args(["/D", "/Q", "/K"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        fs::rename(&image, &backup).unwrap();
        assert!(running.0.try_wait().unwrap().is_none());
        assert!(writer_dead(writer).unwrap());
        assert!(
            observe(&roots, ScratchGroup::Rollbacks).iter().any(
                |detail| matches!(detail, Detail::Item { path, .. } if *path == label(&backup))
            )
        );
        let report = clear(&roots, ScratchGroup::Rollbacks, None, false)
            .unwrap_err()
            .details
            .unwrap();
        assert_eq!(report["failures"][0]["path"], label(&backup));
        assert!(backup.is_file());
        drop(running);
        assert_eq!(
            clear(&roots, ScratchGroup::Rollbacks, None, false).unwrap()["removed"],
            json!([label(&backup)])
        );
        assert!(!backup.exists());
    }
}
