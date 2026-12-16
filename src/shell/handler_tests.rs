use super::*;
use std::io::Write;

const ROLE: &str = "SHELLBOY_TEST_NATIVE_HANDLER_ROLE";
const FIXTURE: &str = "shell::handler_tests::native_handler_fixture";
const READY: &str = "native handler descendant ready\n";

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn native_handler_fixture() {
    match std::env::var(ROLE).as_deref() {
        Ok("handler") => {
            assert!(std::env::var_os("SHELLBOY_NATIVE_HANDLER_WRONG_ENV").is_none());
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", FIXTURE, "--nocapture"])
                .env(ROLE, "descendant")
                .status()
                .unwrap();
            assert!(status.success());
        }
        Ok("descendant") => {
            let mut out = std::io::stdout().lock();
            out.write_all(READY.as_bytes()).unwrap();
            out.flush().unwrap();
            loop {
                std::thread::park();
            }
        }
        _ => {}
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn native_handler_cleanup_retires_its_contained_descendant() {
    crate::test_watchdog::watchdog("native handler launch and cleanup", async {
        let cwd = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        // A handler must neither invoke the configured shell nor apply its environment.
        config.shell.executable = Some(cwd.path().join("not-a-shell"));
        config
            .shell
            .env
            .insert("SHELLBOY_NATIVE_HANDLER_WRONG_ENV".into(), "wrong".into());
        let supervisor = ShellSupervisor::new(&config);
        let argv = vec![
            std::env::current_exe()
                .unwrap()
                .into_os_string()
                .into_string()
                .unwrap(),
            "--exact".into(),
            FIXTURE.into(),
            "--nocapture".into(),
        ];
        let ShellExecution {
            handle,
            mut events,
            mut completion,
        } = supervisor
            .spawn_handler(
                "handler-fixture".into(),
                cwd.path().into(),
                &argv,
                BTreeMap::from([(ROLE.into(), "handler".into())]),
            )
            .await
            .unwrap();
        let mut stdout = Vec::new();
        loop {
            let event = events
                .recv()
                .await
                .expect("handler exited before its descendant was ready");
            if let ShellEvent::Output(chunk) = event
                && chunk.stream == OutputStream::Stdout
            {
                stdout.extend_from_slice(&chunk.bytes);
                if stdout
                    .windows(READY.len())
                    .any(|part| part == READY.as_bytes())
                {
                    break;
                }
            }
        }
        supervisor.close_start_admission();
        handle.stop();
        let drain = tokio::spawn(async move { while events.recv().await.is_some() {} });
        let end = completion
            .wait_for(Option::is_some)
            .await
            .unwrap()
            .clone()
            .unwrap();
        assert!(end.group_cleanup_confirmed, "{end:?}");
        assert!(end.output_complete, "{end:?}");
        drain.await.unwrap();
    })
    .await
    .unwrap();
}
