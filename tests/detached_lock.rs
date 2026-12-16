#![deny(clippy::disallowed_methods, clippy::disallowed_types)]
#![cfg(unix)]

use fs2::FileExt;
#[path = "../src/serve/detached_child.rs"]
mod detached_child;
use std::{
    fs::File,
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Command, Stdio},
};

#[test]
fn detached_exec_does_not_retain_a_caller_lock() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("caller.lock");
    let locked = File::create(&path).unwrap();
    let witness = File::options().read(true).write(true).open(&path).unwrap();
    locked.try_lock_exclusive().unwrap();
    let contention = witness.try_lock_exclusive().unwrap_err();
    assert_eq!(contention.kind(), std::io::ErrorKind::WouldBlock);

    let fd = locked.as_raw_fd();
    let mut command = Command::new("/bin/cat");
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Simulate a caller that made its lock inheritable before production setup.
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    detached_child::configure_detached_child(&mut command).unwrap();
    let mut child = command.spawn().unwrap();
    assert!(child.try_wait().unwrap().is_none());
    drop(locked);
    witness
        .try_lock_exclusive()
        .expect("live detached exec must not retain the caller lock");
    let _ = child.kill();
    let _ = child.wait();
}
