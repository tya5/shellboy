//! Equality token for the current kernel boot, not an integrity certificate.
#[cfg(target_os = "linux")]
pub(super) fn read() -> Option<String> {
    let value = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let id = uuid::Uuid::parse_str(value.trim()).ok()?;
    (!id.is_nil()).then(|| format!("linux:{id}"))
}

#[cfg(target_os = "macos")]
pub(super) fn read() -> Option<String> {
    let mut buf = [0_u8; 37]; // Kernel UUID text and terminating NUL.
    let mut size = buf.len();
    // SAFETY: The name is NUL-terminated and the output buffer is writable.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.bootsessionuuid".as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size != buf.len() || buf[36] != 0 {
        return None;
    }
    let id = uuid::Uuid::try_parse_ascii(&buf[..36]).ok()?;
    (!id.is_nil()).then(|| format!("macos:{id}"))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn read() -> Option<String> {
    None
}

/// Elapsed kernel uptime, rounded down to seconds. Diagnostic only: clocks
/// differ in suspend behavior and are not boot/session identifiers.
pub(super) fn uptime_estimate_seconds() -> Option<u64> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        #[cfg(target_os = "linux")]
        let clock = libc::CLOCK_BOOTTIME;
        #[cfg(target_os = "macos")]
        let clock = libc::CLOCK_MONOTONIC_RAW;
        let mut elapsed = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: elapsed is writable and clock names a supported system clock.
        (unsafe { libc::clock_gettime(clock, &mut elapsed) } == 0)
            .then(|| u64::try_from(elapsed.tv_sec).ok())
            .flatten()
    }
    #[cfg(windows)]
    {
        // SAFETY: GetTickCount64 takes no arguments and has no preconditions.
        Some(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    None
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
#[test]
fn native_uptime_is_available_and_nondecreasing() {
    let first = uptime_estimate_seconds().expect("system uptime");
    assert!(uptime_estimate_seconds().expect("system uptime") >= first);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    #[test]
    fn native_boot_identity_is_available_and_stable() {
        let first = super::read().expect("native boot identity");
        assert_eq!(super::read(), Some(first));
    }
}
