//! Writer-owned exact foreground-shell placement. The receiver is only a delivery handle.
use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn bind(db: &Connection, execution: &str) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "INSERT INTO turn_foreground_hold(turn_id, execution_id)
         SELECT u.id, s.id FROM shell_execution s
           JOIN turn u ON u.id=s.turn_id JOIN run r ON r.id=s.owner_run_id
           JOIN tool_call c ON c.operation_id=s.operation_id
           JOIN tool_group g ON g.id=c.group_id JOIN model_attempt a ON a.id=g.attempt_id
         WHERE s.id=?1 AND s.operation_id=?1 AND s.state='running' AND s.schedule_id IS NULL
           AND r.id=u.run_id AND r.thread_id=u.thread_id AND r.state='live'
           AND u.interrupt_requested_at IS NULL AND u.state IN ('running','waiting')
           AND c.tool_name='shell' AND c.state='running' AND g.state='running'
           AND g.turn_id=u.id AND a.turn_id=u.id AND a.generation=u.generation
         ON CONFLICT DO NOTHING",
        [execution],
    )? != 0)
}

pub(super) fn retire(db: &Connection, execution: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM turn_foreground_hold WHERE execution_id=?1
         RETURNING (SELECT thread_id FROM turn WHERE id=turn_id)",
        [execution],
        |row| row.get(0),
    )
    .optional()
}

pub(super) fn release(
    db: &Connection,
    thread: &str,
    run: &str,
    execution: &str,
) -> rusqlite::Result<Option<bool>> {
    let Some((turn, current)) = db
        .query_row(
            "SELECT u.id,h.execution_id FROM shell_execution s
           JOIN turn u ON u.id=s.turn_id AND u.run_id=s.owner_run_id
           JOIN run r ON r.id=u.run_id
           JOIN tool_call c ON c.operation_id=s.id
           JOIN tool_group g ON g.id=c.group_id AND g.turn_id=u.id
           JOIN model_attempt a ON a.id=g.attempt_id AND a.generation=u.generation
           LEFT JOIN turn_foreground_hold h ON h.turn_id=u.id
         WHERE u.thread_id=?1 AND r.id=?2 AND s.id=?3 AND r.state='live'
           AND u.state IN ('running','waiting') AND u.interrupt_requested_at IS NULL
           AND s.state='running' AND c.state='running' AND g.state='running'",
            params![thread, run, execution],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    match current.as_deref() {
        Some(current) if current == execution => {
            db.execute(
                "DELETE FROM turn_foreground_hold WHERE turn_id=?1 AND execution_id=?2",
                params![turn, execution],
            )?;
            Ok(Some(true))
        }
        None => Ok(Some(false)),
        Some(_) => Ok(None),
    }
}

pub(super) fn clear_previous_owner(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM turn_foreground_hold", [])?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) enum Transition {
    Bind,
    Release,
    Complete,
    Cancel,
    Startup,
    Retire,
}

pub(crate) fn commit(
    tx: rusqlite::Transaction<'_>,
    transition: Transition,
) -> rusqlite::Result<()> {
    #[cfg(test)]
    crash_at(transition, "before_commit");
    tx.commit()?;
    #[cfg(test)]
    crash_at(transition, "after_commit");
    #[cfg(not(test))]
    let _ = transition;
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn crash_at(transition: Transition, boundary: &str) {
    let verb = match transition {
        Transition::Bind => "bind",
        Transition::Release => "release",
        Transition::Complete => "complete",
        Transition::Cancel => "cancel",
        Transition::Startup => "startup",
        Transition::Retire => "retire",
    };
    let point = format!("{verb}:{boundary}");
    if std::env::var("SHELLBOY_TEST_HOLD_CRASH").is_ok_and(|value| value == point) {
        std::process::exit(79);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::super::model_fixture::{fixture_in, incoming, rpc, start};
    use super::*;
    use crate::{
        app::DataOwner,
        protocol::{Command, ExecutionTarget, TurnTarget},
        test_watchdog::watchdog,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};

    const ROOT: &str = "SHELLBOY_TEST_HOLD_ROOT";
    const POINT: &str = "SHELLBOY_TEST_HOLD_CRASH";
    const CHILD: &str = "control::foreground_hold::tests::foreground_hold_crash_child";

    async fn restart(root: &Path) -> DataOwner {
        DataOwner::start(
            Some(root.join("config.toml")),
            Some(root.join("data")),
            root.into(),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn foreground_hold_crash_child() {
        let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
            return;
        };
        let point = std::env::var(POINT).unwrap();
        let verb = point.split(':').next().unwrap();
        if verb == "startup" {
            let _owner = restart(&root).await;
            panic!("startup missed {point}");
        }
        let (_owner, control, mut requests, _server) = fixture_in(&root, "").await;
        let thread = start(&control).await;
        let (_, reply) = incoming(&mut requests).await;
        let command = if cfg!(windows) {
            "[Console]::In.ReadToEnd()"
        } else {
            "cat"
        };
        let wait = |cursor| {
            Command::EventsWait(serde_json::from_value(json!({
            "change_cursor": cursor, "thread_ids": [thread], "history_thread_ids": [thread], "timeout_ms": 30000
        })).unwrap())
        };
        let baseline = rpc(&control, wait(None::<String>)).await;
        let mut cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        reply
            .send(
                json!({"id":"hold-crash-response","status":"completed","output":[{
                    "type":"function_call","call_id":"hold-crash-call","name":"shell",
                    "arguments":json!({"command":command,"stdin_open":true}).to_string()
                }]}),
            )
            .unwrap();
        watchdog("ordered foreground bind event", async {
            loop {
                let page = rpc(&control, wait(Some(cursor))).await;
                cursor = page["change_cursor"].as_str().unwrap().to_owned();
                if page["changes"].as_array().unwrap().iter().any(|change| {
                    change["thread_id"] == thread && change.get("pending_hold").is_some()
                }) {
                    break;
                }
                assert_eq!(page["status"], "changed");
            }
        })
        .await
        .unwrap();
        let list = rpc(
            &control,
            Command::ShellList(
                serde_json::from_value(json!({"thread_id":thread,"state":"running"})).unwrap(),
            ),
        )
        .await;
        let shell = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|shell| shell["foreground"] == true)
            .unwrap();
        let turn_id = shell["turn_id"].as_str().unwrap().to_owned();
        let execution_id = shell["execution_id"].as_str().unwrap().to_owned();
        let pending = rpc(
            &control,
            Command::MessageSend(
                serde_json::from_value(json!({
                    "thread_id": thread, "text": "pending across owner crash", "deliver": "next"
                }))
                .unwrap(),
            ),
        )
        .await;
        let message = pending["message_id"].as_str().unwrap();
        let held = rpc(
            &control,
            Command::MessageGet(crate::protocol::MessageTarget {
                source_thread_id: None,
                message_id: message.to_owned(),
            }),
        )
        .await;
        assert_eq!(
            held["held_by"],
            json!({"kind":"foreground_shell", "execution_id":execution_id})
        );
        std::fs::write(root.join("pending-id"), message).unwrap();
        let execution = ExecutionTarget { execution_id };
        match verb {
            "seed" => std::process::exit(78),
            "release" => {
                rpc(&control, Command::ShellBackground(execution)).await;
            }
            "complete" => {
                rpc(&control, Command::ShellEof(execution)).await;
                // EOF is acknowledged before the collector commits. The parent bounds this wait.
                std::future::pending::<()>().await;
            }
            "cancel" => {
                rpc(&control, Command::TurnInterrupt(TurnTarget { turn_id })).await;
            }
            _ => panic!("unexpected phase {point}"),
        }
        panic!("writer missed {point}");
    }

    async fn crash(root: &Path, point: &str, exit_code: i32) {
        let mut child = tokio::process::Command::new(std::env::current_exe().unwrap());
        child
            .kill_on_drop(true)
            .args(["--exact", CHILD, "--nocapture"])
            .env(ROOT, root)
            .env(POINT, point);
        let output = watchdog("foreground hold crash subprocess", child.output())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(exit_code),
            "{point}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn read_cut(root: &Path) -> (bool, String, bool, String, bool, String) {
        let db = Connection::open(root.join("data/shellboy.db")).unwrap();
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM turn_foreground_hold), s.state,
            EXISTS(SELECT 1 FROM event WHERE id='shell-ended-'||s.id), u.state,
            u.interrupt_requested_at IS NOT NULL, s.id
            FROM shell_execution s JOIN turn u ON u.id=s.turn_id",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .unwrap()
    }

    #[tokio::test]
    async fn foreground_hold_crash_matrix_uses_real_owner_transactions() {
        for verb in ["bind", "release", "complete", "cancel", "startup"] {
            for boundary in ["before_commit", "after_commit"] {
                let root = tempfile::tempdir().unwrap();
                let path = root.path();
                if verb == "startup" {
                    crash(path, "seed", 78).await;
                }
                let point = format!("{verb}:{boundary}");
                crash(path, &point, 79).await;
                let committed = boundary == "after_commit";
                let (held, shell, ended, turn, interrupted, execution_id) = read_cut(path);
                assert_eq!(held, committed == (verb == "bind"), "{point}");
                assert_eq!(interrupted, verb == "cancel" && committed, "{point}");
                assert_eq!(ended, verb == "complete" && committed, "{point}");
                assert_eq!(turn == "stopped", verb == "startup" && committed, "{point}");
                let state = match (verb, committed) {
                    ("bind", false) => "starting",
                    ("complete", true) => "exited",
                    ("startup", true) if cfg!(unix) => "failed",
                    ("startup", true) => "stopped",
                    _ => "running",
                };
                assert_eq!(shell, state, "{point}");
                for _ in 0..2 {
                    let owner = restart(path).await;
                    let control = crate::control::Control::new(&owner, path.to_path_buf());
                    let shell = rpc(
                        &control,
                        Command::ShellGet(ExecutionTarget {
                            execution_id: execution_id.clone(),
                        }),
                    )
                    .await;
                    assert_eq!(shell["foreground"], false, "{point}");
                    if verb == "complete" && committed {
                        assert_eq!(shell["state"], "exited", "{point}");
                        assert_eq!(shell["exit_code"], 0, "{point}");
                    }
                    if verb != "bind" {
                        let message_id = std::fs::read_to_string(path.join("pending-id")).unwrap();
                        let receipt = rpc(
                            &control,
                            Command::MessageGet(crate::protocol::MessageTarget {
                                source_thread_id: None,
                                message_id: message_id.clone(),
                            }),
                        )
                        .await;
                        assert_eq!(receipt["message_id"], message_id, "{point}");
                        assert_ne!(receipt["held_by"]["kind"], "foreground_shell", "{point}");
                    }
                    drop(control);
                    owner.shutdown().await.unwrap();
                    assert!(!read_cut(path).0, "{point} retained a dead owner's hold");
                }
            }
        }
    }
}
