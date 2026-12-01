pub(super) fn configure_detached_child(command: &mut std::process::Command) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    #[cfg(target_os = "macos")]
    let fd_limit = {
        let mut limit: libc::c_int = 0;
        let mut size = std::mem::size_of_val(&limit);
        // The system's per-process ceiling, not the caller's possibly lowered RLIMIT_NOFILE.
        if unsafe {
            libc::sysctlbyname(
                c"kern.maxfilesperproc".as_ptr(),
                (&mut limit as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } != 0
            || limit < 3
        {
            return Err(std::io::Error::last_os_error());
        }
        limit
    };
    // Mark instead of closing: Command's private exec error pipe still needs to
    // work until exec succeeds. These operations mutate only the forked child.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            if libc::syscall(
                libc::SYS_close_range,
                3_u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) == -1
            {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "macos")]
            for fd in 3..fd_limit {
                if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
                    let error = std::io::Error::last_os_error();
                    if error.raw_os_error() != Some(libc::EBADF) {
                        return Err(error);
                    }
                }
            }
            Ok(())
        });
    }
    Ok(())
}
