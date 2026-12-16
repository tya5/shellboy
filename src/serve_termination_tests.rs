use super::*;
use crate::owner_termination::Termination;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "isolated Unix serve signal fixture"]
async fn owner_child() {
    let root = PathBuf::from(std::env::var_os("SHELLBOY_SERVE_SIGNAL_ROOT").unwrap());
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
    if std::env::var_os("SHELLBOY_SERVE_PIPE_HOLD").is_some() {
        let database = root.join("data/shellboy.db");
        tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let mut input = std::io::stdin().lock();
            let mut byte = [0];
            input.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [1]);
            let hold = rusqlite::Connection::open(database).unwrap();
            hold.execute_batch("BEGIN IMMEDIATE").unwrap();
            eprintln!("serve-drain-hold-acquired");
            input.read_exact(&mut byte).unwrap();
            assert_eq!(byte, [2]);
            hold.execute_batch("ROLLBACK").unwrap();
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
}

async fn ready_child(
    drive_expiry: bool,
    pipe_hold: bool,
) -> (
    tempfile::TempDir,
    tokio::process::Child,
    tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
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
    if pipe_hold {
        command.env("SHELLBOY_SERVE_PIPE_HOLD", "1");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let stderr = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    loop {
        let line = stdout.next_line().await.unwrap().expect("serve Ready");
        if serde_json::from_str::<Value>(&line).is_ok_and(|v| v["event"] == "ready") {
            break;
        }
    }
    (root, child, stdout, stderr)
}

async fn assert_force(signal: libc::c_int, second_signal: Option<libc::c_int>) {
    crate::test_watchdog::watchdog("Unix serve forces during owner shutdown", async {
        let (root, mut child, mut stdout, mut stderr) =
            ready_child(second_signal.is_none(), false).await;
        let hold = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
        hold.execute_batch("BEGIN IMMEDIATE").unwrap();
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

#[tokio::test]
async fn repeated_term_forces_and_skips_stopped() {
    assert_force(libc::SIGTERM, Some(libc::SIGTERM)).await;
}

#[tokio::test]
async fn repeated_interrupt_forces_and_skips_stopped() {
    assert_force(libc::SIGINT, Some(libc::SIGINT)).await;
}

#[tokio::test]
async fn term_after_interrupt_forces_and_skips_stopped() {
    assert_force(libc::SIGINT, Some(libc::SIGTERM)).await;
}

#[tokio::test]
async fn hup_budget_expiry_forces_and_skips_stopped() {
    assert_force(libc::SIGHUP, None).await;
}

#[tokio::test]
async fn hup_completes_without_force_and_emits_stopped() {
    crate::test_watchdog::watchdog("Unix serve completes real HUP without force", async {
        let (_root, mut child, mut stdout, mut stderr) = ready_child(false, false).await;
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
        let (_root, mut child, mut stdout, mut stderr) = ready_child(false, true).await;
        let mut release = child.stdin.take().unwrap();
        let pid = child.id().unwrap() as i32;
        release.write_all(&[1]).await.unwrap();
        assert_eq!(
            stderr.next_line().await.unwrap().as_deref(),
            Some("serve-drain-hold-acquired")
        );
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
        release.write_all(&[2]).await.unwrap();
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
