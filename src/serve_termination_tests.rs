use super::*;
use crate::owner_termination::Termination;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

/// #716: the child is this libtest binary, and libtest writes its own text to
/// stdout before the test body runs. Serve's stdout protocol therefore travels
/// on a separate pipe whose inherited descriptor this variable names; the body
/// points fd 1 at it only while serve runs.
const SERVE_STDOUT_FD: &str = "SHELLBOY_SERVE_STDOUT_FD";

/// Point fd 1 at the protocol pipe. libtest's bytes are flushed first, so they
/// stay on the original stdout; the test body is the only writer meanwhile.
fn attach_serve_stdout() -> OwnedFd {
    let protocol: RawFd = std::env::var(SERVE_STDOUT_FD).unwrap().parse().unwrap();
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    let original = unsafe { libc::dup(1) };
    assert!(original >= 0, "{}", std::io::Error::last_os_error());
    assert_eq!(unsafe { libc::dup2(protocol, 1) }, 1);
    assert_eq!(unsafe { libc::close(protocol) }, 0);
    // SAFETY: `original` was just returned by dup and is owned only here.
    unsafe { std::os::fd::FromRawFd::from_raw_fd(original) }
}

/// Restore libtest's stdout; this closes the protocol pipe's last write end.
fn detach_serve_stdout(original: OwnedFd) {
    std::io::Write::flush(&mut std::io::stdout()).unwrap();
    assert_eq!(unsafe { libc::dup2(original.as_raw_fd(), 1) }, 1);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "isolated Unix serve signal fixture"]
async fn owner_child() {
    let root = PathBuf::from(std::env::var_os("SHELLBOY_SERVE_SIGNAL_ROOT").unwrap());
    let original_stdout = attach_serve_stdout();
    let mut termination = Termination::install_serve(&tokio::runtime::Handle::current()).unwrap();
    let grace = termination.serve_fixture_frames();
    if std::env::var_os("SHELLBOY_SERVE_DRIVE_EXPIRY").is_some() {
        tokio::task::spawn_blocking(move || {
            let mut byte = [0];
            std::io::Read::read_exact(&mut std::io::stdin(), &mut byte).unwrap();
            assert_eq!(byte, [1]);
            grace.cancel();
        });
    }
    let success = run_unix(
        Some(root.join("config.toml")),
        root.join("data"),
        Default::default(),
        &termination,
    )
    .await
    .unwrap();
    assert!(success);
    termination.require_graceful_serve_disposition().await;
    detach_serve_stdout(original_stdout);
}

async fn ready_child(
    drive_expiry: bool,
) -> (
    tempfile::TempDir,
    tokio::process::Child,
    tokio::io::Lines<tokio::io::BufReader<tokio::net::unix::pipe::Receiver>>,
    tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStderr>>,
) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "").unwrap();
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "serve::termination_tests::owner_child",
            "--ignored",
            "--nocapture",
        ])
        .env("SHELLBOY_SERVE_SIGNAL_ROOT", root.path());
    if drive_expiry {
        command.env("SHELLBOY_SERVE_DRIVE_EXPIRY", "1");
    }
    let (protocol, writer) = std::io::pipe().unwrap();
    let writer_fd = writer.as_raw_fd();
    command.env(SERVE_STDOUT_FD, writer_fd.to_string());
    // The pipe is close-on-exec; only this child inherits its write end, at the
    // same descriptor number. SAFETY: fcntl is async-signal-safe.
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(writer_fd, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // The child holds the only write end, so the pipe ends when serve's output does.
    drop(writer);
    let protocol =
        tokio::net::unix::pipe::Receiver::from_owned_fd(OwnedFd::from(protocol)).unwrap();
    let mut stdout = tokio::io::BufReader::new(protocol).lines();
    let stderr = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    for expected in ["starting", "ready"] {
        let line = stdout
            .next_line()
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("serve stdout ended before {expected}"));
        let frame: Value = serde_json::from_str(&line)
            .unwrap_or_else(|error| panic!("serve stdout line is not JSON ({error}): {line:?}"));
        assert_eq!(
            frame["event"], expected,
            "unexpected serve stdout line: {line:?}"
        );
    }
    (root, child, stdout, stderr)
}

fn hold_owner_db(root: &std::path::Path) -> rusqlite::Connection {
    let hold = rusqlite::Connection::open(root.join("data/shellboy.db")).unwrap();
    hold.execute_batch("BEGIN IMMEDIATE").unwrap();
    hold
}

async fn assert_force(signal: libc::c_int, second_signal: Option<libc::c_int>) {
    crate::test_watchdog::watchdog("Unix serve forces during owner shutdown", async {
        let (root, mut child, mut stdout, mut stderr) = ready_child(second_signal.is_none()).await;
        let hold = hold_owner_db(root.path());
        let pid = child.id().unwrap() as i32;
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-stop-accepted")
        );
        let decision = if let Some(second) = second_signal {
            assert_eq!(unsafe { libc::kill(pid, second) }, 0);
            "signal-force-explicit"
        } else {
            child.stdin.take().unwrap().write_all(&[1]).await.unwrap();
            "signal-force-deadline"
        };
        assert_eq!(stderr.next_line().await.unwrap().as_deref(), Some(decision));
        assert_eq!(child.wait().await.unwrap().code(), Some(1));
        assert_eq!(
            stdout.next_line().await.unwrap(),
            None,
            "forced serve must not report stopped"
        );
        hold.execute_batch("ROLLBACK").unwrap();
    })
    .await
    .unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn repeated_term_forces_and_skips_stopped() {
    assert_force(libc::SIGTERM, Some(libc::SIGTERM)).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn repeated_interrupt_forces_and_skips_stopped() {
    assert_force(libc::SIGINT, Some(libc::SIGINT)).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn term_after_interrupt_forces_and_skips_stopped() {
    assert_force(libc::SIGINT, Some(libc::SIGTERM)).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn hup_budget_expiry_forces_and_skips_stopped() {
    assert_force(libc::SIGHUP, None).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn hup_completes_without_force_and_emits_stopped() {
    crate::test_watchdog::watchdog("Unix serve completes real HUP without force", async {
        let (_root, mut child, mut stdout, mut stderr) = ready_child(false).await;
        assert_eq!(
            unsafe { libc::kill(child.id().unwrap() as i32, libc::SIGHUP) },
            0
        );
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-stop-accepted")
        );
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-observer-completed-without-force")
        );
        let stopped: Value =
            serde_json::from_str(&stdout.next_line().await.unwrap().expect("serve Stopped"))
                .unwrap();
        assert_eq!(stopped["event"], "stopped");
        assert_eq!(stopped["state"], "stopped");
        assert_eq!(stopped["ok"], true);
        assert!(child.wait().await.unwrap().success());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn hup_after_interrupt_does_not_force_the_held_drain() {
    crate::test_watchdog::watchdog("follow-up HUP leaves the drain graceful", async {
        let (root, mut child, mut stdout, mut stderr) = ready_child(false).await;
        let hold = hold_owner_db(root.path());
        let pid = child.id().unwrap() as i32;
        assert_eq!(unsafe { libc::kill(pid, libc::SIGINT) }, 0);
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-stop-accepted")
        );
        assert_eq!(unsafe { libc::kill(pid, libc::SIGHUP) }, 0);
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-followup-hup-accepted")
        );
        hold.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-observer-completed-without-force")
        );
        let stopped: Value =
            serde_json::from_str(&stdout.next_line().await.unwrap().expect("serve Stopped"))
                .unwrap();
        assert_eq!(stopped["event"], "stopped");
        assert_eq!(stopped["state"], "stopped");
        assert_eq!(stopped["ok"], true);
        assert!(child.wait().await.unwrap().success());
    })
    .await
    .unwrap();
}
