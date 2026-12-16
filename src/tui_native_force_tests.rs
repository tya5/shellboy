use super::*;
use crate::shell::{OutputStream, ShellEvent};
use std::{path::PathBuf, process::Stdio};
use tokio::io::AsyncBufReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "isolated resident owner signal fixture"]
async fn resident_owner_child() {
    let root = PathBuf::from(std::env::var_os("SHELLBOY_NATIVE_FORCE_FIXTURE").unwrap());
    let termination = Termination::install(&tokio::runtime::Handle::current()).unwrap();
    assert!(termination.shared.force_decision.set(force_frame).is_ok());
    let (accepted, mut signals) = tokio::sync::mpsc::unbounded_channel();
    assert!(termination.shared.accepted.set(accepted).is_ok());
    let prepared = crate::owner_session::initialize_reporting(
        Some(root.join("config.toml")),
        Some(root.join("data")),
        CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap()
    .unwrap();
    let supervisor = prepared.control.shell_shutdown_handle();
    termination.bind_shell(supervisor.clone());
    let mut shell = supervisor
        .spawn(
            "native-force-shell".into(),
            root,
            serde_json::from_value(serde_json::json!({
                "command": "trap '' TERM; printf '%s\\n' \"$$\"; exec sleep 60"
            }))
            .unwrap(),
            Default::default(),
        )
        .await
        .unwrap();
    let mut stdout = Vec::new();
    loop {
        if let ShellEvent::Output(chunk) = shell.events.recv().await.unwrap()
            && chunk.stream == OutputStream::Stdout
        {
            stdout.extend_from_slice(&chunk.bytes);
            if let Some(end) = stdout.iter().position(|byte| *byte == b'\n') {
                let pid: i32 = std::str::from_utf8(&stdout[..end])
                    .unwrap()
                    .parse()
                    .unwrap();
                let group = unsafe { libc::getpgid(pid) };
                assert!(pid > 1 && group > 1);
                eprintln!("native-group {group}");
                break;
            }
        }
    }
    assert!(matches!(signals.recv().await, Some(Source::Term)));
    prepared.server.stop_accepting().await;
    eprintln!("native-listener-closed");
    prepared.shutdown().await.unwrap();
    termination.complete();
}

#[tokio::test]
async fn second_signal_forces_without_waiting_for_blocked_database_cleanup() {
    struct NativeGroup(i32);
    impl Drop for NativeGroup {
        fn drop(&mut self) {
            if self.0 > 1 {
                unsafe { libc::kill(-self.0, libc::SIGKILL) };
            }
        }
    }

    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("config.toml"),
        "[io]\nterm_grace_ms=2000\n",
    )
    .unwrap();
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tui_termination::native_force::resident_owner_child",
            "--ignored",
            "--nocapture",
        ])
        .env("SHELLBOY_NATIVE_FORCE_FIXTURE", root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut frames = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let group: i32 =
        crate::test_watchdog::watchdog("native shell sends its complete group frame", async {
            let frame = frames.next_line().await.unwrap().unwrap();
            frame
                .strip_prefix("native-group ")
                .unwrap()
                .parse()
                .unwrap()
        })
        .await
        .unwrap();
    assert!(group > 1);
    let mut native = NativeGroup(group);
    let hold = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    hold.execute_batch("BEGIN IMMEDIATE").unwrap();
    let pid = child.id().unwrap() as i32;
    crate::test_watchdog::watchdog("resident owner retires while the database is held", async {
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
        assert_eq!(
            frames.next_line().await.unwrap().as_deref(),
            Some("native-listener-closed")
        );
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
        assert_eq!(
            frames.next_line().await.unwrap().as_deref(),
            Some("signal-force-explicit")
        );
        assert_eq!(child.wait().await.unwrap().code(), Some(1));
    })
    .await
    .unwrap();
    hold.execute_batch("ROLLBACK").unwrap();
    crate::test_watchdog::wait_for_condition(
        "forced exit retires its native process group",
        async || {
            if unsafe { libc::kill(-group, 0) } == 0 {
                None
            } else {
                Some(())
            }
        },
    )
    .await
    .expect("forced exit left its known native process group alive");
    native.0 = 0;
}
