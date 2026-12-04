//! VACUUM enumeration and removal stay under the directory that supplies owner.lock.
use std::{ffi::OsStr, fs::File, io, path::Path};

use super::{Item, Scan, vacuum_name};

pub(super) struct VacuumTree(Dir);

impl VacuumTree {
    pub(super) fn open(data: &Path) -> io::Result<Self> {
        Dir::open(data).map(Self)
    }

    pub(super) fn lock(
        &self,
        data: &Path,
    ) -> Result<std::sync::Arc<crate::app::OwnerLock>, crate::protocol::ApiError> {
        self.0.lock(data)
    }

    pub(super) fn scan_tmp(&self, data: &Path) -> (Scan, Option<Dir>) {
        let mut scan = Scan::default();
        let path = data.join("tmp");
        let result = self.0.child(OsStr::new("tmp"));
        let tmp = match result {
            Ok(tmp) => tmp,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return (scan, None),
            Err(error) => {
                scan.fail(&path, error);
                return (scan, None);
            }
        };
        match tmp.names() {
            Ok(names) => {
                for name in names {
                    if let Some(pid) = name.to_str().and_then(vacuum_name) {
                        scan.items.push(Item {
                            path: path.join(name),
                            pid,
                            directory: true,
                        });
                    }
                }
            }
            Err(error) => scan.fail(&path, error),
        }
        (scan, Some(tmp))
    }
}

impl Dir {
    pub(super) fn scratch(&self, name: &OsStr, remove: bool) -> io::Result<u64> {
        let bytes = self.child(name)?.contents(remove)?;
        if remove {
            self.unlink(name, true)?;
        }
        Ok(bytes)
    }

    fn contents(&self, remove: bool) -> io::Result<u64> {
        let mut bytes = 0_u64;
        for name in self.names()? {
            match self.entry(&name)? {
                Entry::Directory => bytes = bytes.saturating_add(self.scratch(&name, remove)?),
                Entry::File(len) => {
                    bytes = bytes.saturating_add(len);
                    if remove {
                        self.unlink(&name, false)?;
                    }
                }
            }
        }
        Ok(bytes)
    }
}

enum Entry {
    Directory,
    File(u64),
}

#[cfg(unix)]
use unix::Dir;
#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        ffi::{CStr, CString, OsString},
        fs::OpenOptions,
        os::{
            fd::{AsRawFd, FromRawFd, IntoRawFd},
            unix::{
                ffi::{OsStrExt, OsStringExt},
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
    };

    pub(in crate::storage::scratch) struct Dir {
        file: File,
        device: u64,
    }

    fn name(raw: &OsStr) -> io::Result<CString> {
        CString::new(raw.as_bytes()).map_err(io::Error::other)
    }

    fn own(uid: u32, device: u64, expected: u64) -> io::Result<()> {
        if uid != unsafe { libc::geteuid() } || device != expected {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "scratch crosses the owner or filesystem boundary",
            ));
        }
        Ok(())
    }

    impl Dir {
        pub(super) fn open(path: &Path) -> io::Result<Self> {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(path)?;
            let meta = file.metadata()?;
            own(meta.uid(), meta.dev(), meta.dev())?;
            Ok(Self {
                file,
                device: meta.dev(),
            })
        }

        fn open_at(
            &self,
            entry: &CStr,
            flags: libc::c_int,
            mode: libc::c_uint,
        ) -> io::Result<File> {
            let fd = unsafe {
                libc::openat(
                    self.file.as_raw_fd(),
                    entry.as_ptr(),
                    flags | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                    mode,
                )
            };
            if fd < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(unsafe { File::from_raw_fd(fd) })
            }
        }

        pub(super) fn lock(
            &self,
            path: &Path,
        ) -> Result<std::sync::Arc<crate::app::OwnerLock>, crate::protocol::ApiError> {
            let file = self
                .open_at(
                    c"owner.lock",
                    libc::O_RDWR | libc::O_NONBLOCK | libc::O_CREAT,
                    0o600,
                )
                .map_err(|e| {
                    crate::protocol::ApiError::new(
                        crate::protocol::ErrorCode::IoFailed,
                        e.to_string(),
                    )
                })?;
            crate::app::OwnerLock::lock_file(path, file)
        }

        pub(super) fn child(&self, entry: &OsStr) -> io::Result<Self> {
            let file = self.open_at(&name(entry)?, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            let meta = file.metadata()?;
            own(meta.uid(), meta.dev(), self.device)?;
            Ok(Self {
                file,
                device: self.device,
            })
        }

        pub(super) fn entry(&self, entry: &OsStr) -> io::Result<Entry> {
            let name = name(entry)?;
            let mut meta = std::mem::MaybeUninit::<libc::stat>::uninit();
            if unsafe {
                libc::fstatat(
                    self.file.as_raw_fd(),
                    name.as_ptr(),
                    meta.as_mut_ptr(),
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            } != 0
            {
                return Err(io::Error::last_os_error());
            }
            let meta = unsafe { meta.assume_init() };
            // st_dev is signed on macOS and unsigned on Linux.
            #[cfg(target_os = "macos")]
            let device = meta.st_dev as u64;
            #[cfg(not(target_os = "macos"))]
            let device = meta.st_dev;
            own(meta.st_uid, device, self.device)?;
            match meta.st_mode & libc::S_IFMT {
                libc::S_IFDIR => Ok(Entry::Directory),
                libc::S_IFREG => Ok(Entry::File(meta.st_size as u64)),
                _ => Err(io::Error::other("not a regular file or real directory")),
            }
        }

        pub(super) fn names(&self) -> io::Result<Vec<OsString>> {
            struct Stream(*mut libc::DIR);
            impl Drop for Stream {
                fn drop(&mut self) {
                    unsafe {
                        libc::closedir(self.0);
                    }
                }
            }
            let fd = self.file.try_clone()?.into_raw_fd();
            let stream = unsafe { libc::fdopendir(fd) };
            if stream.is_null() {
                let error = io::Error::last_os_error();
                unsafe {
                    libc::close(fd);
                }
                return Err(error);
            }
            let stream = Stream(stream);
            let mut names = Vec::new();
            loop {
                #[cfg(target_os = "macos")]
                let errno = unsafe { libc::__error() };
                #[cfg(not(target_os = "macos"))]
                let errno = unsafe { libc::__errno_location() };
                let entry = unsafe {
                    *errno = 0;
                    libc::readdir(stream.0)
                };
                if entry.is_null() {
                    return if unsafe { *errno } == 0 {
                        Ok(names)
                    } else {
                        Err(io::Error::last_os_error())
                    };
                }
                let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
                if name != b"." && name != b".." {
                    names.push(OsString::from_vec(name.to_owned()));
                }
            }
        }

        pub(super) fn unlink(&self, entry: &OsStr, directory: bool) -> io::Result<()> {
            let name = name(entry)?;
            let flags = if directory { libc::AT_REMOVEDIR } else { 0 };
            if unsafe { libc::unlinkat(self.file.as_raw_fd(), name.as_ptr(), flags) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
    }
}

#[cfg(windows)]
use windows::Dir;
#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        ffi::OsString,
        fs::{self, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        path::PathBuf,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    };

    pub(in crate::storage::scratch) struct Dir {
        path: PathBuf,
        _pins: Vec<File>,
    }

    fn pin(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_dir() || super::super::link(&meta) {
            return Err(io::Error::other("not a real directory"));
        }
        Ok(file)
    }

    impl Dir {
        pub(super) fn open(path: &Path) -> io::Result<Self> {
            if super::super::link(&fs::symlink_metadata(path)?) {
                return Err(io::Error::other("not a real data directory"));
            }
            let path = fs::canonicalize(path)?;
            // Hold every resolved component without write/delete sharing so the
            // canonical spelling cannot be redirected during path-based Win32 I/O.
            let ancestors = path
                .ancestors()
                .filter(|part| part.has_root())
                .collect::<Vec<_>>();
            let pins = ancestors
                .into_iter()
                .rev()
                .map(pin)
                .collect::<io::Result<_>>()?;
            Ok(Self { path, _pins: pins })
        }

        pub(super) fn lock(
            &self,
            _: &Path,
        ) -> Result<std::sync::Arc<crate::app::OwnerLock>, crate::protocol::ApiError> {
            crate::app::OwnerLock::acquire_file(&self.path)
        }

        pub(super) fn child(&self, entry: &OsStr) -> io::Result<Self> {
            let path = self.path.join(entry);
            let file = pin(&path)?;
            Ok(Self {
                path,
                _pins: vec![file],
            })
        }

        pub(super) fn names(&self) -> io::Result<Vec<OsString>> {
            fs::read_dir(&self.path)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect()
        }

        pub(super) fn entry(&self, entry: &OsStr) -> io::Result<Entry> {
            let meta = fs::symlink_metadata(self.path.join(entry))?;
            if !super::super::link(&meta) {
                if meta.is_dir() {
                    return Ok(Entry::Directory);
                }
                if meta.is_file() {
                    return Ok(Entry::File(meta.len()));
                }
            }
            Err(io::Error::other("not a regular file or real directory"))
        }

        pub(super) fn unlink(&self, entry: &OsStr, directory: bool) -> io::Result<()> {
            let path = self.path.join(entry);
            // These are non-recursive operations: a replaced leaf is never followed.
            if directory {
                fs::remove_dir(path)
            } else {
                fs::remove_file(path)
            }
        }
    }
}
