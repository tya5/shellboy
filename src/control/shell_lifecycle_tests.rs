#[path = "../../tests/support/operation_result_schema.rs"]
mod operation_result_schema;

use super::model_fixture::{answer, fixture, incoming, rpc, start, tool};
use super::*;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn starting_stop_and_eof_survive_the_real_driver_pre_spawn_boundary() {
    for eof in [false, true] {
        let (root, owner, control, mut requests, server) = fixture().await;
        // Origin publication occurs after starting commit and before spawn.
        // Holding that existing mutex is an acknowledged real boundary.
        let origin_gate = control.origins.lock().await;
        let thread = start(&control).await;
        let reserved = control.observe_shell_reservation_committed(thread);
        let (_, reply) = incoming(&mut requests).await;
        let marker = root.path().join("must-not-spawn");
        let command = if eof {
            "cat; printf EOF_SEEN".to_owned()
        } else {
            format!("printf STARTED > '{}'; cat", marker.display())
        };
        reply.send(tool(&command)).unwrap();
        let execution = crate::test_watchdog::watchdog("shell reservation committed", reserved)
            .await
            .unwrap()
            .unwrap();
        let result = rpc(
            &control,
            if eof {
                Command::ShellEof(ExecutionTarget {
                    execution_id: execution.clone(),
                })
            } else {
                Command::ShellStop(ExecutionTarget {
                    execution_id: execution.clone(),
                })
            },
        )
        .await;
        assert_eq!(result["accepted"], true);
        let observed = execution.clone();
        control
            .store
            .database
            .call(move |db| {
                let (state, stdin): (String, String) = db.query_row(
                    "SELECT state,stdin_state FROM shell_execution WHERE id=?1",
                    [observed],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                if eof {
                    assert_eq!(stdin, "closed");
                } else {
                    assert_eq!(state, "stopping");
                }
                Ok(())
            })
            .await
            .unwrap();
        drop(origin_gate);
        let (next, reply) = incoming(&mut requests).await;
        if eof {
            assert!(next.to_string().contains("INITIALEOF_SEEN"));
        } else {
            assert!(!marker.exists());
            assert!(next.to_string().contains("stopped_before_spawn"));
        }
        reply.send(answer()).unwrap();
        control.shutdown().await.unwrap();
        let execution_copy = execution.clone();
        control.store.database.call(move|db| {
            let (spawned,state):(Option<bool>,String)=db.query_row("SELECT json_extract(shell_json,'$.spawned'),state FROM shell_execution WHERE id=?1",[execution_copy],|r|Ok((r.get(0)?,r.get(1)?)))?;
            assert_eq!(spawned.unwrap_or(false),eof);assert!(!matches!(state.as_str(),"starting"|"running"|"stopping"));Ok(())
        }).await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }
}

async fn saved_signal(control: &Control, execution: &str, eof: bool) -> bool {
    let execution = execution.to_owned();
    control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                if eof {
                    "SELECT stdin_state='closed' FROM shell_execution WHERE id=?1"
                } else {
                    "SELECT state='stopping' FROM shell_execution WHERE id=?1"
                },
                [execution],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .await
        .unwrap()
}

fn readiness_pipe(
    path: &std::path::Path,
) -> (
    tokio::net::unix::pipe::Receiver,
    tokio::net::unix::pipe::Sender,
) {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let options = tokio::net::unix::pipe::OpenOptions::new();
    (
        options.open_receiver(path).unwrap(),
        options.open_sender(path).unwrap(),
    )
}

async fn child_ready(
    mut read: tokio::net::unix::pipe::Receiver,
    _keep_writer: tokio::net::unix::pipe::Sender,
) {
    use tokio::io::AsyncReadExt;
    let mut ready = [0];
    crate::test_watchdog::watchdog(
        "child wrote readiness before registration",
        read.read_exact(&mut ready),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(ready, *b"R");
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_and_eof_during_real_spawn_registration_are_reapplied() {
    for eof in [false, true] {
        let (root, owner, control, mut requests, server) = fixture().await;
        let origin_gate = control.origins.lock().await;
        let thread = start(&control).await;
        let reserved = control.observe_shell_reservation_committed(thread.clone());
        let (_, reply) = incoming(&mut requests).await;
        let marker = root.path().join("spawned");
        let (ready, keep_writer) = readiness_pipe(&marker);
        reply
            .send(tool(&format!(
                "printf R > '{}'; cat; printf EOF_SEEN",
                marker.display()
            )))
            .unwrap();
        let execution = crate::test_watchdog::watchdog("shell reservation committed", reserved)
            .await
            .unwrap()
            .unwrap();
        let registration_gate = control.live.test_shells().lock().await;
        drop(origin_gate);
        child_ready(ready, keep_writer).await; // Real OS side effect before handle publication.
        let committed = control
            .waits
            .keyed
            .subscribe([super::wait::wakes::Key::Changed(Some(thread))]);
        let signaling = control.clone();
        let target = execution.clone();
        let signal = tokio::spawn(async move {
            rpc(
                &signaling,
                if eof {
                    Command::ShellEof(ExecutionTarget {
                        execution_id: target,
                    })
                } else {
                    Command::ShellStop(ExecutionTarget {
                        execution_id: target,
                    })
                },
            )
            .await
        });
        crate::test_watchdog::watchdog("exact shell signal committed", async {
            loop {
                committed.notify.notified().await;
                if saved_signal(&control, &execution, eof).await {
                    break;
                }
            }
        })
        .await
        .unwrap();
        drop(registration_gate);
        assert_eq!(signal.await.unwrap()["accepted"], true);
        let (next, reply) = incoming(&mut requests).await;
        if eof {
            assert!(next.to_string().contains("INITIALEOF_SEEN"));
        }
        reply.send(answer()).unwrap();
        control.shutdown().await.unwrap();
        control.store.database.call(move|db| {
            let (spawned,state):(bool,String)=db.query_row("SELECT json_extract(shell_json,'$.spawned'),state FROM shell_execution WHERE id=?1",[execution],|r|Ok((r.get(0)?,r.get(1)?)))?;
            assert!(spawned);assert!(!matches!(state.as_str(),"starting"|"running"|"stopping"));Ok(())
        }).await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn self_stop_during_registration_keeps_reply_grace_owned_until_shutdown_drain() {
    let (root, owner, control, mut requests, server) = fixture().await;
    let origin_gate = control.origins.lock().await;
    let thread = start(&control).await;
    let reserved = control.observe_shell_reservation_committed(thread);
    let (_, reply) = incoming(&mut requests).await;
    let marker = root.path().join("self-stop-spawned");
    let (ready, keep_writer) = readiness_pipe(&marker);
    reply
        .send(tool(&format!("printf R > '{}'; cat", marker.display())))
        .unwrap();
    let execution = crate::test_watchdog::watchdog("shell reservation committed", reserved)
        .await
        .unwrap()
        .unwrap();
    let registration_gate = control.live.test_registration.lock().await;
    drop(origin_gate);
    child_ready(ready, keep_writer).await;
    let origin = control
        .origins
        .lock()
        .await
        .values()
        .map(|entry| &entry.origin)
        .find(|o| o.execution_id == execution)
        .unwrap()
        .clone();
    let operation = format!(
        "{}:self-stop-registration",
        control.store.operation_epoch.current()
    );
    let mut request = Request::new(
        operation.clone(),
        Command::ShellStop(ExecutionTarget {
            execution_id: execution.clone(),
        }),
    );
    request.origin = Some(origin);
    let sending = control.clone();
    let signal = tokio::spawn(async move { sending.request(request).await });
    let response = crate::test_watchdog::watchdog("src/control/shell_lifecycle_tests.rs: self_stop_during_registration_keeps_reply_grace_owned_until_shutdown_drain", signal)
        .await
        .unwrap()
        .unwrap();
    assert!(response.ok, "{:?}", response.error);
    // Acceptance is deliberately observed before live publication. The old
    // test raced this valid order after releasing the registry mutex.
    assert!(
        !control
            .live
            .test_shells()
            .lock()
            .await
            .contains_key(&execution)
    );
    assert!(saved_signal(&control, &execution, false).await);
    let published = control.live.observe_shell_published(&execution);
    drop(registration_gate);
    crate::test_watchdog::watchdog("self-stop handle publication", published)
        .await
        .unwrap()
        .unwrap();
    let handle = control.live.clone_shell_handle(&execution).await.unwrap();
    assert_eq!(
        handle
            .write("AFTER_ACCEPTED", "UTF-8")
            .await
            .unwrap()
            .status,
        crate::shell::StdinWriteStatus::Complete
    );
    assert!(
        control
            .runtime_operations
            .lock()
            .await
            .contains_key(&operation),
        "saved reply must not release its grace owner"
    );
    crate::test_watchdog::watchdog("src/control/shell_lifecycle_tests.rs: self_stop_during_registration_keeps_reply_grace_owned_until_shutdown_drain", control.shutdown())
        .await
        .unwrap()
        .unwrap();

    assert!(control.runtime_operations.lock().await.is_empty());
    assert!(control.live.test_shells().lock().await.is_empty());
    assert_eq!(control.admission.active_count(), 0);
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_stop_reply_grace_remains_in_the_request_guard_and_freeze_releases_it() {
    let (_root, owner, control, mut requests, server) = fixture().await;
    let thread = start(&control).await;
    let _pending = incoming(&mut requests).await;
    let target = thread.clone();
    let run = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT id FROM run WHERE thread_id=?1 AND state='live'",
                [target],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    let committed = control
        .waits
        .keyed
        .subscribe([super::wait::wakes::Key::Changed(Some(thread))]);
    let request = rpc(
        &control,
        Command::RunStop(crate::protocol::RunStopTarget::exact(run.clone())),
    );
    tokio::pin!(request);
    let stopping = async {
        loop {
            committed.notify.notified().await;
            let run = run.clone();
            let stopping = control
                .store
                .database
                .call(move |db| {
                    Ok(db.query_row(
                        "SELECT state='stopping' FROM run WHERE id=?1",
                        [run],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .await
                .unwrap();
            if stopping {
                break;
            }
        }
    };
    crate::test_watchdog::watchdog("RunStop commits before grace ends", async {
        tokio::select! {
            _ = &mut request => panic!("RunStop returned before its grace was released"),
            () = stopping => {}
        }
    })
    .await
    .unwrap();
    assert!(futures_util::poll!(request.as_mut()).is_pending());
    let (shutdown, _) =
        crate::test_watchdog::watchdog("shutdown releases the RunStop request guard", async {
            tokio::join!(control.shutdown(), &mut request)
        })
        .await
        .unwrap();
    shutdown.unwrap();
    assert!(control.work_is_drained().await);
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn starting_signal_acknowledges_saved_intent_without_a_live_handle() {
    let (_root, owner, control, _requests, server) = fixture().await;
    let thread = rpc(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            model: None,
            effort: None,
            cwd: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let thread = thread["thread_id"].as_str().unwrap().to_owned();
    // This fixture is intentionally DB-only; the other cases exercise real OS
    // startup. It isolates the public acceptance/intent boundary without I/O.
    control.store.database.call(move|db| {
        db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('signal-run',?1,'live','now')",[thread])?;
        db.execute_batch("INSERT INTO turn(id,thread_id,run_id,state,created_at)SELECT 'signal-turn',thread_id,id,'running','now' FROM run WHERE id='signal-run';
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('stop-starting','signal-run','signal-turn','starting-stop','starting','/','{}','UTF-8','UTF-8','open','now');
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('eof-starting','signal-run','signal-turn','starting-eof','starting','/','{}','UTF-8','UTF-8','open','now');")?;
        Ok(())
    }).await.unwrap();
    let mut changes = control.subscribe();
    for (execution, eof) in [("stop-starting", false), ("eof-starting", true)] {
        let target = ExecutionTarget {
            execution_id: execution.into(),
        };
        let result = rpc(
            &control,
            if eof {
                Command::ShellEof(target)
            } else {
                Command::ShellStop(target)
            },
        )
        .await;
        assert_eq!(
            result["accepted"], true,
            "starting intent must not degrade into a state query"
        );
        assert!(
            matches!(changes.try_recv(), Ok(EngineEvent::Changed { .. })),
            "saved intent must notify reactive observers before handle registration"
        );
        assert!(saved_signal(&control, execution, eof).await);
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_grace_owner_does_not_swallow_another_saved_stop() {
    let (_root, owner, control, mut requests, server) = fixture().await;
    let origin_gate = control.origins.lock().await;
    let thread = start(&control).await;
    let reserved = control.observe_shell_reservation_committed(thread);
    let (_, reply) = incoming(&mut requests).await;
    reply.send(tool("cat")).unwrap();
    let execution = crate::test_watchdog::watchdog("shell reservation committed", reserved)
        .await
        .unwrap()
        .unwrap();
    let registered = control.live.observe_shell_published(&execution);
    let foreground = control
        .waits
        .keyed
        .subscribe([super::wait::wakes::Key::Foreground(execution.clone())]);
    drop(origin_gate);
    crate::test_watchdog::watchdog("exact shell handle published", registered)
        .await
        .unwrap()
        .unwrap();
    // Exclude the installer's own intent reapply before saving the synthetic stop.
    crate::test_watchdog::watchdog(
        "installer published the exact foreground binding",
        foreground.notify.notified(),
    )
    .await
    .unwrap();
    let handle = control.live.clone_shell_handle(&execution).await.unwrap();
    // Isolate a pending self-stop owner which will fail. Another caller's
    // already-saved stop must still reach the real registered process.
    let (result, receive) = tokio::sync::watch::channel(None);
    control.runtime_operations.lock().await.insert(
        "failed-grace-owner".into(),
        RuntimeOperation {
            fingerprint: Value::Null,
            observation_cancel: super::runtime::ObservationCancel::Unsupported,
            deferred_shell_stop: Some(execution.clone()),
            receive,
        },
    );
    let target = execution.clone();
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE shell_execution SET state='stopping' WHERE id=?1",
                [target],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let waiting = std::rc::Rc::new(std::cell::Cell::new(false));
    let applying = super::runtime::REAPPLY_OWNER_PENDING.scope(
        waiting.clone(),
        control.reapply_shell_intent(&execution, &handle),
    );
    tokio::pin!(applying);
    crate::test_watchdog::watchdog(
        "reapplying intent awaits the outstanding owner",
        std::future::poll_fn(|cx| {
            assert!(std::future::Future::poll(applying.as_mut(), cx).is_pending());
            if waiting.get() {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        handle.write("still held\n", "UTF-8").await.unwrap().status,
        crate::shell::StdinWriteStatus::Complete
    );
    result
        .send(Some(Err(ApiError::new(
            ErrorCode::OperationConflict,
            "fixture owner rejected",
        ))))
        .unwrap();
    applying.await.unwrap();
    crate::test_watchdog::watchdog(
        "rejected owner lets saved stop reach the real shell",
        handle.finished_for_test(),
    )
    .await
    .unwrap();
    control
        .runtime_operations
        .lock()
        .await
        .remove("failed-grace-owner");
    let (_, reply) = incoming(&mut requests).await;
    reply.send(answer()).unwrap();
    control.shutdown().await.unwrap();
    assert!(control.live.test_shells().lock().await.is_empty());
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_self_stop_owner_does_not_preempt_another_saved_reply_grace() {
    let (_root, owner, control, mut requests, server) = fixture().await;
    let origin_gate = control.origins.lock().await;
    let thread = start(&control).await;
    let reserved = control.observe_shell_reservation_committed(thread);
    let (_, reply) = incoming(&mut requests).await;
    reply.send(tool("cat")).unwrap();
    let execution = crate::test_watchdog::watchdog("shell reservation committed", reserved)
        .await
        .unwrap()
        .unwrap();
    let registered = control.live.observe_shell_published(&execution);
    let foreground = control
        .waits
        .keyed
        .subscribe([super::wait::wakes::Key::Foreground(execution.clone())]);
    drop(origin_gate);
    crate::test_watchdog::watchdog("exact shell handle published", registered)
        .await
        .unwrap()
        .unwrap();
    // Exclude the installer's own intent reapply before saving the synthetic stop.
    crate::test_watchdog::watchdog(
        "installer published the exact foreground binding",
        foreground.notify.notified(),
    )
    .await
    .unwrap();
    let handle = control.live.clone_shell_handle(&execution).await.unwrap();
    let (failed, failed_watch) = tokio::sync::watch::channel(Some(Err(ApiError::new(
        ErrorCode::OperationConflict,
        "fixture rejected owner",
    ))));
    let (accepted, accepted_watch) =
        tokio::sync::watch::channel(Some(Ok(json!({"accepted":true}))));
    for (id, receive) in [
        ("failed-owner", failed_watch),
        ("accepted-owner", accepted_watch),
    ] {
        control.runtime_operations.lock().await.insert(
            id.into(),
            RuntimeOperation {
                fingerprint: Value::Null,
                observation_cancel: super::runtime::ObservationCancel::Unsupported,
                deferred_shell_stop: Some(execution.clone()),
                receive,
            },
        );
    }
    let target = execution.clone();
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE shell_execution SET state='stopping' WHERE id=?1",
                [target],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    control
        .reapply_shell_intent(&execution, &handle)
        .await
        .unwrap();
    assert_eq!(
        handle
            .write("STILL_OWNS_REPLY_GRACE", "UTF-8")
            .await
            .unwrap()
            .status,
        crate::shell::StdinWriteStatus::Complete
    );
    for id in ["failed-owner", "accepted-owner"] {
        control.runtime_operations.lock().await.remove(id);
    }
    drop((failed, accepted));
    let stop = || {
        Command::ShellStop(ExecutionTarget {
            execution_id: execution.clone(),
        })
    };
    let accepted = rpc(&control, stop()).await;
    assert_eq!(accepted, serde_json::json!({"accepted": true}));
    operation_result_schema::assert_result("shell.stop", &accepted);
    let (_, reply) = incoming(&mut requests).await;
    reply.send(answer()).unwrap();
    let ended = rpc(
        &control,
        Command::Wait(WaitArgs {
            conditions: vec![WaitCondition::ShellEnded {
                execution_id: execution.clone(),
            }],
            timeout_ms: 30_000,
            settlement_cursor: None,
        }),
    )
    .await;
    assert_eq!(ended["status"], "satisfied");
    let completed = rpc(&control, stop()).await;
    assert_eq!(
        completed,
        rpc(
            &control,
            Command::ShellGet(ExecutionTarget {
                execution_id: execution
            })
        )
        .await
    );
    operation_result_schema::assert_result("shell.stop", &completed);
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn saved_self_stop_replay_does_not_create_a_new_grace_owner_or_stop_effect() {
    let (_root, owner, control, _requests, server) = fixture().await;
    let thread = rpc(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            model: None,
            effort: None,
            cwd: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let thread = thread["thread_id"].as_str().unwrap().to_owned();
    let target = thread.clone();
    control.store.database.call(move|db|{
        db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('replay-run',?1,'live','now')",[target])?;
        db.execute_batch("INSERT INTO turn(id,thread_id,run_id,state,created_at)SELECT 'replay-turn',thread_id,id,'running','now' FROM run WHERE id='replay-run';
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('replay-shell','replay-run','replay-turn','replay-shell-start','starting','/','{}','UTF-8','UTF-8','open','now');")?;Ok(())
    }).await.unwrap();
    let origin = Origin {
        instance_id: control.store.instance_id.clone(),
        thread_id: thread,
        run_id: "replay-run".into(),
        turn_id: "replay-turn".into(),
        execution_id: "replay-shell".into(),
        token: "fixture-replay-token".into(),
    };
    control
        .origins
        .lock()
        .await
        .insert(origin.token.clone(), origin.clone().into());
    let operation = format!(
        "{}:saved-self-stop",
        control.store.operation_epoch.current()
    );
    let mut request = Request::new(
        operation.clone(),
        Command::ShellStop(ExecutionTarget {
            execution_id: origin.execution_id.clone(),
        }),
    );
    request.origin = Some(origin.clone());
    assert!(matches!(
        control
            .store
            .reserve_runtime(request.clone(), Some(origin))
            .await
            .unwrap(),
        db::RuntimeReservation::New(_)
    ));
    control
        .store
        .finalize_runtime(operation.clone(), Ok(json!({"accepted":true})))
        .await
        .unwrap();
    let response = control.request(request).await;
    assert!(response.ok);
    crate::test_watchdog::watchdog("saved replay releases its runtime operation", async {
        loop {
            let retired = control.changed.notified();
            tokio::pin!(retired);
            retired.as_mut().enable();
            if !control
                .runtime_operations
                .lock()
                .await
                .contains_key(&operation)
            {
                break;
            }
            retired.await;
        }
    })
    .await
    .expect("a saved result must not schedule a new grace");
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT state FROM shell_execution WHERE id='replay-shell'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "starting"
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn largest_configured_reply_grace_preserves_library_bounds_and_remains_cancellable() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    // Largest TOML integer is a valid positive u64 configuration value. Reuse
    // Tokio sleep's existing safe-delay policy instead of overflowing Instant.
    std::fs::write(&config, format!("[io]\nself_reply_grace_ms={}\n", i64::MAX)).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    assert_eq!(control.store.config.io.self_reply_grace_ms, i64::MAX as u64);
    let delay = control.reply_grace();
    tokio::pin!(delay);
    assert!(
        futures_util::poll!(delay.as_mut()).is_pending(),
        "largest configured grace must remain pending before freeze"
    );
    control.prepare_shutdown().await.unwrap();
    crate::test_watchdog::watchdog("src/control/shell_lifecycle_tests.rs: largest_configured_reply_grace_preserves_library_bounds_and_remains_cancellable", delay).await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn initial_stdin_fact_is_committed_before_terminal_and_survives_readback() {
    let (_root, owner, control, mut requests, server) = fixture().await;
    let origin_gate = control.origins.lock().await;
    let thread = start(&control).await;
    let reserved = control.observe_shell_reservation_committed(thread);
    let (_, reply) = incoming(&mut requests).await;
    reply.send(json!({"id":"stdin-fact","status":"completed","output":[{"type":"function_call","call_id":"stdin-fact-call","name":"shell","arguments":json!({"command":"cat >/dev/null","initial_stdin":"initial saved bytes"}).to_string()}]})).unwrap();
    let execution =
        crate::test_watchdog::watchdog("initial stdin shell reservation committed", reserved)
            .await
            .unwrap()
            .unwrap();
    let terminal = control
        .waits
        .keyed
        .subscribe([super::wait::wakes::Key::ShellTerminal(execution.clone())]);
    drop(origin_gate);
    crate::test_watchdog::watchdog(
        "initial stdin shell terminal commit",
        terminal.notify.notified(),
    )
    .await
    .unwrap();
    let fact = control
        .store
        .database
        .call(move |db| {
            let state: String = db.query_row(
                "SELECT state FROM shell_execution WHERE id=?1",
                [&execution],
                |r| r.get(0),
            )?;
            let fact = crate::stdin_facts::read(db, &execution)?;
            Ok((state, fact))
        })
        .await
        .unwrap();
    assert_eq!(fact.0, "exited");
    assert_eq!(fact.1.0, Some(false));
    assert!(
        fact.1.1.is_some(),
        "initial successful write must not disappear at completion"
    );
    let (_, reply) = incoming(&mut requests).await;
    reply.send(answer()).unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stdin_write_reply_and_eof_reply_observe_committed_owner_facts() {
    let (_root, owner, control, mut requests, server) = fixture().await;
    let origin_gate = control.origins.lock().await;
    let thread = start(&control).await;
    let reserved = control.observe_shell_reservation_committed(thread);
    let (_, reply) = incoming(&mut requests).await;
    let command = if cfg!(windows) {
        "[void][Console]::In.ReadToEnd()"
    } else {
        "cat >/dev/null"
    };
    reply.send(json!({"id":"stdin-write-response","status":"completed","output":[{"type":"function_call","call_id":"stdin-write-call","name":"shell","arguments":json!({"command":command,"stdin_open":true}).to_string()}]})).unwrap();
    let execution = crate::test_watchdog::watchdog("stdin shell reservation committed", reserved)
        .await
        .unwrap()
        .unwrap();
    let foreground = control
        .waits
        .keyed
        .subscribe([super::wait::wakes::Key::Foreground(execution.clone())]);
    drop(origin_gate);
    crate::test_watchdog::watchdog(
        "stdin shell foreground committed",
        foreground.notify.notified(),
    )
    .await
    .unwrap();
    let id = execution.clone();
    let state: String = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT state FROM shell_execution WHERE id=?1",
                [&id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(state, "running");
    // Foreground publication proves the shell is installed, not that the
    // collector saved stdin metadata. The write reply is that commit witness.
    rpc(
        &control,
        Command::ShellWrite(ShellWriteArgs {
            execution_id: execution.clone(),
            text: "nonempty actual bytes".into(),
            encoding: "UTF-8".into(),
        }),
    )
    .await;
    let id = execution.clone();
    let written = control
        .store
        .database
        .call(move |db| crate::stdin_facts::read(db, &id).map_err(Into::into))
        .await
        .unwrap();
    assert_eq!(written.0, Some(true));
    assert!(
        written.1.is_some(),
        "write success must not precede the metadata commit"
    );
    rpc(
        &control,
        Command::ShellWrite(ShellWriteArgs {
            execution_id: execution.clone(),
            text: String::new(),
            encoding: "UTF-8".into(),
        }),
    )
    .await;
    rpc(
        &control,
        Command::ShellEof(ExecutionTarget {
            execution_id: execution.clone(),
        }),
    )
    .await;
    let id = execution.clone();
    let closed = control
        .store
        .database
        .call(move |db| crate::stdin_facts::read(db, &id).map_err(Into::into))
        .await
        .unwrap();
    assert_eq!(closed.0, Some(false));
    assert_eq!(
        closed.1, written.1,
        "empty write and EOF cannot replace successful write time"
    );
    let (_, reply) = incoming(&mut requests).await;
    reply.send(answer()).unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}
