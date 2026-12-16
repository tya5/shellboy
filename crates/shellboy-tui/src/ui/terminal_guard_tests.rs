use super::deadline;

use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use std::io;
use std::{
    fs::File,
    io::Read,
    os::fd::{AsRawFd, FromRawFd},
    process::{Command, Stdio},
};
const FIXTURE: &str = "SHELLBOY_TERMINAL_PANIC_FIXTURE";
const KEYBOARD_SUPPORT_FIXTURE: &str = "SHELLBOY_TERMINAL_KEYBOARD_SUPPORT_FIXTURE";
const RESTORE: &[u8] = b"\x1b[?1049l";
const DIAGNOSTIC: &[u8] = b"PRIOR_HOOK_DIAGNOSTIC";

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn terminal_panic_fixture() {
    let Ok(mode) = std::env::var(FIXTURE) else {
        return;
    };
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("PRIOR_HOOK_DIAGNOSTIC");
        previous(info);
    }));
    let keyboard_support = std::env::var(KEYBOARD_SUPPORT_FIXTURE)
        .map(|value| value == "1")
        .unwrap_or(false);
    let session = crate::terminal_session::Session::enter(Some(keyboard_support), None).unwrap();
    if mode == "owner" {
        panic!("FATAL_UI_OWNER_PANIC");
    }
    assert!(
        std::thread::spawn(|| panic!("RECOVERABLE_WORKER_PANIC"))
            .join()
            .is_err()
    );
    eprintln!("UI_STILL_ACTIVE");
    drop(session);
    eprintln!("SESSION_CLOSED");
    // Normal session Drop must restore the previous hook as well as modes.
    assert!(std::panic::catch_unwind(|| panic!("AFTER_SESSION_PANIC")).is_err());
}
fn enter_alternate_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    crossterm::execute!(&mut bytes, crossterm::terminal::EnterAlternateScreen).unwrap();
    bytes
}

fn keyboard_push_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    crossterm::execute!(
        &mut bytes,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )
    .unwrap();
    bytes
}

fn keyboard_pop_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    crossterm::execute!(&mut bytes, PopKeyboardEnhancementFlags).unwrap();
    bytes
}

fn run_fixture(mode: &str, keyboard_support: bool) -> (std::process::ExitStatus, Vec<u8>) {
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: initialized output pointers; each successful FD becomes one owned File.
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::addr_of_mut!(size),
            )
        },
        0
    );
    let mut master = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    // SAFETY: only our live master descriptor is inspected and updated.
    let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "ui::terminal_guard_tests::terminal_panic_fixture",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(FIXTURE, mode)
        .env(
            KEYBOARD_SUPPORT_FIXTURE,
            if keyboard_support { "1" } else { "0" },
        )
        .env("TERM", "xterm-256color")
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::from(slave.try_clone().unwrap()))
        .stderr(Stdio::from(slave.try_clone().unwrap()))
        .spawn()
        .unwrap();
    drop(slave);
    let deadline = deadline::Deadline::new("PTY subprocess exit");
    let mut output = Vec::new();
    loop {
        let mut bytes = [0; 8192];
        match master.read(&mut bytes) {
            Ok(n) => output.extend_from_slice(&bytes[..n]),
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.raw_os_error() == Some(libc::EIO) => {
            }
            Err(e) => panic!("fixture PTY: {e}"),
        }
        assert!(output.len() < 64 * 1024, "fixture output bounded");
        if let Some(status) = child.try_wait().unwrap() {
            // Drain while the child runs above; final bytes can still remain queued.
            while let Ok(n) = master.read(&mut bytes) {
                if n == 0 {
                    break;
                }
                output.extend_from_slice(&bytes[..n]);
            }
            return (status, output);
        }
        if deadline.expired() {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("fixture watchdog: {}", String::from_utf8_lossy(&output));
        }
        let remaining = deadline.remaining();
        let millis = i32::try_from(remaining.as_millis()).unwrap().max(1);
        let mut fd = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // Only our live PTY is observed; the outer watchdog still kills and waits on expiry.
        if unsafe { libc::poll(&mut fd, 1, millis) } < 0 {
            let error = io::Error::last_os_error();
            assert_eq!(
                error.kind(),
                io::ErrorKind::Interrupted,
                "fixture PTY poll: {error}"
            );
        }
    }
}
fn at(bytes: &[u8], needle: &[u8]) -> usize {
    bytes
        .windows(needle.len())
        .position(|v| v == needle)
        .unwrap_or_else(|| {
            panic!(
                "missing {:?}: {}",
                String::from_utf8_lossy(needle),
                String::from_utf8_lossy(bytes)
            )
        })
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn owner_panic_restores_real_terminal_before_delegating_the_diagnostic() {
    let (status, output) = run_fixture("owner", true);
    assert!(!status.success(), "fixture panic must remain a failure");
    let enter = enter_alternate_bytes();
    let push = keyboard_push_bytes();
    let pop = keyboard_pop_bytes();
    assert!(at(&output, &enter) < at(&output, &push));
    assert!(at(&output, &push) < at(&output, &pop));
    assert!(at(&output, &pop) < at(&output, RESTORE));
    assert!(at(&output, RESTORE) < at(&output, DIAGNOSTIC));
    assert!(at(&output, DIAGNOSTIC) < at(&output, b"FATAL_UI_OWNER_PANIC"));
    assert_eq!(
        output
            .windows(RESTORE.len())
            .filter(|v| *v == RESTORE)
            .count(),
        1
    );
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn unsupported_terminal_skips_keyboard_enhancement_commands() {
    let (status, output) = run_fixture("worker", false);
    assert!(status.success(), "{}", String::from_utf8_lossy(&output));
    let push = keyboard_push_bytes();
    let pop = keyboard_pop_bytes();
    assert!(
        !output
            .windows(push.len())
            .any(|window| window == push.as_slice())
    );
    assert!(
        !output
            .windows(pop.len())
            .any(|window| window == pop.as_slice())
    );
    assert!(at(&output, RESTORE) < at(&output, b"SESSION_CLOSED"));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn worker_panic_keeps_terminal_active_and_normal_drop_restores_once() {
    let (status, output) = run_fixture("worker", true);
    assert!(status.success(), "{}", String::from_utf8_lossy(&output));
    assert!(at(&output, DIAGNOSTIC) < at(&output, b"UI_STILL_ACTIVE"));
    let enter = enter_alternate_bytes();
    let push = keyboard_push_bytes();
    let pop = keyboard_pop_bytes();
    assert!(at(&output, &enter) < at(&output, &push));
    assert!(at(&output, &push) < at(&output, b"UI_STILL_ACTIVE"));
    assert!(at(&output, b"UI_STILL_ACTIVE") < at(&output, &pop));
    assert!(at(&output, &pop) < at(&output, RESTORE));
    assert!(at(&output, RESTORE) < at(&output, b"SESSION_CLOSED"));
    assert_eq!(
        output
            .windows(RESTORE.len())
            .filter(|v| *v == RESTORE)
            .count(),
        1
    );
    assert_eq!(
        output
            .windows(DIAGNOSTIC.len())
            .filter(|v| *v == DIAGNOSTIC)
            .count(),
        2
    );
}
