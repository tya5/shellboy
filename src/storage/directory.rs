//! Directory-relative filesystem access for maintenance writers and owner locks.
use std::{ffi::OsStr, fs::File, io, path::Path};

impl Dir {
    pub(crate) fn regular_len(&self, name: &OsStr) -> io::Result<u64> {
        match self.entry(name)? {
            Entry::File(bytes) => Ok(bytes),
            Entry::Directory => Err(io::Error::other("not a regular file")),
        }
    }

    fn require_removal(&self) -> io::Result<()> {
        match self.removal_block() {
            Some(reason) => Err(io::Error::new(io::ErrorKind::PermissionDenied, reason)),
            None => Ok(()),
        }
    }

    pub(crate) fn scratch(
        &self,
        name: &OsStr,
        remove: bool,
    ) -> io::Result<(u64, Option<&'static str>)> {
        if remove {
            self.require_removal()?;
        }
        let measured = self.child(name)?.contents(remove)?;
        if remove {
            self.unlink(name, true)?;
        }
        Ok(measured)
    }

    fn contents(&self, remove: bool) -> io::Result<(u64, Option<&'static str>)> {
        if remove {
            self.require_removal()?;
        }
        let mut bytes = 0_u64;
        let mut blocked = self.removal_block();
        self.visit_names(|name| {
            match self.entry(name)? {
                Entry::Directory => {
                    let (nested_bytes, nested_block) = self.scratch(name, remove)?;
                    bytes = bytes.saturating_add(nested_bytes);
                    blocked = blocked.or(nested_block);
                }
                Entry::File(len) => {
                    bytes = bytes.saturating_add(len);
                    if remove {
                        self.unlink(name, false)?;
                    }
                }
            }
            Ok(())
        })?;
        Ok((bytes, blocked))
    }
}

pub(crate) enum Entry {
    Directory,
    File(u64),
}

#[cfg(unix)]
pub(crate) use unix::Dir;
#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        ffi::{CStr, CString},
        fs::OpenOptions,
        os::{
            fd::{AsRawFd, FromRawFd, IntoRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
            },
        },
    };

    pub(crate) struct Dir {
        file: File,
        device: u64,
        uid: u32,
        mode: u32,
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
        pub(crate) fn open(path: &Path) -> io::Result<Self> {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(path)?;
            let meta = file.metadata()?;
            Ok(Self {
                file,
                device: meta.dev(),
                uid: meta.uid(),
                mode: meta.mode(),
            })
        }

        pub(crate) fn open_at(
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

        pub(crate) fn metadata(&self) -> io::Result<std::fs::Metadata> {
            self.file.metadata()
        }

        pub(crate) fn set_permissions(&mut self, mode: std::fs::Permissions) -> io::Result<()> {
            let bits = mode.mode();
            self.file.set_permissions(mode)?;
            self.mode = bits;
            Ok(())
        }

        pub(crate) fn removal_block(&self) -> Option<&'static str> {
            if self.mode & 0o022 != 0 && self.mode & 0o1000 == 0 {
                Some("scratch directory is writable by group or others without sticky protection")
            } else if self.uid != 0 && self.uid != unsafe { libc::geteuid() } {
                // Even a sticky directory's owner can replace its entries.
                Some("scratch directory is owned by another user")
            } else {
                None
            }
        }

        pub(crate) fn child(&self, entry: &OsStr) -> io::Result<Self> {
            let file = self.open_at(&name(entry)?, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
            let meta = file.metadata()?;
            own(meta.uid(), meta.dev(), self.device)?;
            Ok(Self {
                file,
                device: self.device,
                uid: meta.uid(),
                mode: meta.mode(),
            })
        }

        pub(crate) fn entry(&self, entry: &OsStr) -> io::Result<Entry> {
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

        pub(crate) fn visit_names(
            &self,
            mut visit: impl FnMut(&OsStr) -> io::Result<()>,
        ) -> io::Result<()> {
            struct Stream(*mut libc::DIR);
            impl Drop for Stream {
                fn drop(&mut self) {
                    unsafe {
                        libc::closedir(self.0);
                    }
                }
            }
            let fd = self
                .open_at(c".", libc::O_RDONLY | libc::O_DIRECTORY, 0)?
                .into_raw_fd();
            let stream = unsafe { libc::fdopendir(fd) };
            if stream.is_null() {
                let error = io::Error::last_os_error();
                unsafe {
                    libc::close(fd);
                }
                return Err(error);
            }
            let stream = Stream(stream);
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
                        Ok(())
                    } else {
                        Err(io::Error::last_os_error())
                    };
                }
                let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
                if name != b"." && name != b".." {
                    visit(OsStr::from_bytes(name))?;
                }
            }
        }

        pub(crate) fn unlink(&self, entry: &OsStr, directory: bool) -> io::Result<()> {
            self.require_removal()?;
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
pub(crate) use windows::Dir;
#[cfg(windows)]
mod windows {
    use super::*;
    use std::sync::Arc;
    use std::{
        fs::{self, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        path::PathBuf,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    };

    pub(crate) struct Dir {
        path: PathBuf,
        pins: Vec<Arc<File>>,
    }

    fn is_reparse(meta: &fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    fn pin(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_dir() || is_reparse(&meta) {
            return Err(io::Error::other("not a real directory"));
        }
        Ok(file)
    }

    impl Dir {
        pub(crate) fn open(path: &Path) -> io::Result<Self> {
            if is_reparse(&fs::symlink_metadata(path)?) {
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
                .map(|path| pin(path).map(Arc::new))
                .collect::<io::Result<_>>()?;
            Ok(Self { path, pins })
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }

        pub(crate) fn child(&self, entry: &OsStr) -> io::Result<Self> {
            let path = self.path.join(entry);
            let mut pins = self.pins.clone();
            pins.push(Arc::new(pin(&path)?));
            Ok(Self { path, pins })
        }

        pub(crate) fn visit_names(
            &self,
            mut visit: impl FnMut(&OsStr) -> io::Result<()>,
        ) -> io::Result<()> {
            for entry in fs::read_dir(&self.path)? {
                visit(&entry?.file_name())?;
            }
            Ok(())
        }

        pub(crate) fn entry(&self, entry: &OsStr) -> io::Result<Entry> {
            let meta = fs::symlink_metadata(self.path.join(entry))?;
            if !is_reparse(&meta) {
                if meta.is_dir() {
                    return Ok(Entry::Directory);
                }
                if meta.is_file() {
                    return Ok(Entry::File(meta.len()));
                }
            }
            Err(io::Error::other("not a regular file or real directory"))
        }

        pub(crate) fn removal_block(&self) -> Option<&'static str> {
            None
        }

        pub(crate) fn unlink(&self, entry: &OsStr, directory: bool) -> io::Result<()> {
            let path = self.path.join(entry);
            // These are non-recursive operations: a replaced leaf is never followed.
            if directory {
                fs::remove_dir(path)
            } else {
                use std::os::windows::ffi::OsStrExt;
                use windows_sys::Win32::Storage::FileSystem::DeleteFileW;
                // Traditional deletion lets Windows refuse a mapped executable.
                let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                if unsafe { DeleteFileW(path.as_ptr()) } == 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            }
        }
    }
}
