//! Recovery guidance uses recorded IDs and read-only inspection before side effects.
use clap::Parser;
use serde_json::{Value, json};
use shellboy::protocol::Validate;
use shellboy::{
    app::DataOwner,
    cli::Cli,
    ipc::{self, LocalServer},
    protocol::{ApiError, Command, ErrorCode, MessageSendArgs, Response},
};

async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    crate::test_watchdog::watchdog("tests/recovery_paths.rs: bounded", future)
        .await
        .expect("finite recovery fixture deadline")
}

#[tokio::test]
async fn next_observation_examples_parse_and_validate() {
    let cases = [
        vec!["thread", "create", "--parent-thread", "THREAD_ID"],
        vec![
            "message",
            "ask",
            "--thread",
            "CHILD_THREAD_ID",
            "--text",
            "Read-only audit; reply with evidence",
        ],
        vec!["message", "get", "--message", "MESSAGE_ID"],
        vec!["turn", "get", "--turn", "TURN_ID"],
        vec!["history", "read", "--node", "END_MESSAGE_NODE_ID"],
        vec!["shell", "get", "--execution", "WORK_EXECUTION_ID"],
        vec![
            "shell",
            "read",
            "--execution",
            "WORK_EXECUTION_ID",
            "--limit-bytes",
            "65536",
        ],
        vec![
            "shell",
            "read",
            "--execution",
            "WORK_EXECUTION_ID",
            "--cursor",
            "CURSOR",
            "--limit-bytes",
            "65536",
        ],
        vec!["operation", "get", "--operation", "OPERATION_ID"],
        vec![
            "wait",
            "--conditions-json",
            r#"[{"type":"shell_ended","execution_id":"WORK_EXECUTION_ID"}]"#,
            "--timeout-ms",
            "30000",
        ],
        vec![
            "wait",
            "--conditions-json",
            r#"[{"type":"turn_completed","turn_id":"CHILD_TURN_ID"}]"#,
            "--timeout-ms",
            "30000",
        ],
    ];
    for args in cases {
        let cli = Cli::try_parse_from(std::iter::once("shellboy").chain(args)).unwrap();
        cli.into_command(std::path::Path::new("/"))
            .await
            .unwrap()
            .unwrap()
            .validate()
            .unwrap();
    }
}

#[test]
fn generic_recovery_preserves_specific_hints_and_never_promises_safe_reexecution() {
    for code in [
        ErrorCode::OperationConflict,
        ErrorCode::OperationNotFound,
        ErrorCode::OperationExpired,
        ErrorCode::IoFailed,
        ErrorCode::InvalidState,
        ErrorCode::SaveFailed,
        ErrorCode::OutputExpired,
    ] {
        let response =
            Response::<Value>::failure("receipt", ApiError::new(code, "anonymous failure"));
        assert!(response.error.unwrap().hint.is_some());
    }
    let error = ApiError::new(ErrorCode::CursorExpired, "cursor gone")
        .hint("specific target hint")
        .with_recovery_hint();
    assert_eq!(error.hint.as_deref(), Some("specific target hint"));
    let error = ApiError::new(ErrorCode::OperationNotFound, "receipt gone").with_recovery_hint();
    assert!(error.hint.unwrap().contains("does not prove"));
}

async fn owner(root: &std::path::Path) -> DataOwner {
    let config = root.join("config.toml");
    std::fs::write(&config, "").unwrap();
    DataOwner::start(Some(config), Some(root.join("data")), root.into())
        .await
        .unwrap()
}

// Human wait registration has no Changed event. Observe the durable predicate,
// not a short scheduling interval or completion of an unrelated startup worker.
async fn wait_registered(
    owner: &DataOwner,
    operation: &str,
    task: &mut tokio::task::JoinHandle<Response<Value>>,
) {
    let observed =
        crate::test_watchdog::wait_for_condition("owner persists wait registration", async || {
            let key = format!("wait.pending.{operation}");
            let registered = owner
                .db
                .call(move |db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)",
                        [key],
                        |row| row.get::<_, bool>(0),
                    )?)
                })
                .await
                .unwrap();
            registered.then_some(())
        });
    tokio::select! {
        biased;
        result = observed => result.unwrap_or_else(|_| panic!("wait {operation} did not persist its registration within the fixture watchdog")),
        result = &mut *task => panic!("wait {operation} completed before registration: {result:?}"),
    }
}

#[tokio::test]
async fn dropped_mutation_reply_preserves_auto_operation_id_and_does_not_resend() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let directory = owner.loaded.data_dir.clone();
    let client = tokio::spawn(async move {
        ipc::call(
            &directory,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: shellboy::protocol::Deliver::Next,
                thread_id: Some("synthetic-thread".into()),
                text: "one instruction".into(),
            }),
            None,
            None,
        )
        .await
    });
    let invocation = bounded(receive.recv()).await.unwrap();
    let id = invocation.request.operation_id.clone();
    drop(invocation);
    let response = bounded(client).await.unwrap().unwrap();
    let error = response.error.unwrap();
    assert_eq!(
        error.details.as_ref().unwrap()["reason"],
        "reply_sender_dropped"
    );
    assert_eq!(error.details.as_ref().unwrap()["stage"], "await_reply");
    assert_eq!(response.operation_id, id);
    assert_eq!(error.code, ErrorCode::IoFailed);
    assert_eq!(error.details.as_ref().unwrap()["operation_id"], id);
    assert_eq!(
        error.details.as_ref().unwrap()["next_operation"]["command"],
        "operation.get"
    );
    assert!(
        matches!(serde_json::from_value::<Command>(error.details.as_ref().unwrap()["next_operation"].clone()).unwrap(),Command::OperationGet(target) if target.operation_id==id)
    );
    assert_eq!(
        error.details.as_ref().unwrap()["request_may_have_been_applied"],
        true
    );
    assert!(error.hint.unwrap().contains("do not resubmit"));
    assert!(receive.try_recv().is_err());
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn dropped_status_reply_guides_a_fresh_read_without_a_nonexistent_receipt() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let directory = owner.loaded.data_dir.clone();
    let client = tokio::spawn(async move {
        ipc::call(&directory, Command::Status(Default::default()), None, None).await
    });
    let invocation = bounded(receive.recv()).await.unwrap();
    drop(invocation);
    let response = bounded(client).await.unwrap().unwrap();
    let error = response.error.unwrap();
    assert_eq!(
        error.details.as_ref().unwrap()["reason"],
        "reply_sender_dropped"
    );
    assert_eq!(error.details.as_ref().unwrap()["stage"], "await_reply");
    assert!(error.hint.unwrap().contains("Repeat shellboy status"));
    let details = error.details.unwrap();
    assert_eq!(details["read_only"], true);
    assert_eq!(details["request_may_have_been_applied"], false);
    assert!(details.get("next_operation").is_none());
    assert!(receive.try_recv().is_err());
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn mismatched_reply_keeps_the_requested_id_for_receipt_lookup() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let directory = owner.loaded.data_dir.clone();
    let id = format!(
        "{}:explicit-not-a-command-$()",
        owner.operation_epoch.current()
    );
    let request_id = id.clone();
    let client = tokio::spawn(async move {
        ipc::call(
            &directory,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: shellboy::protocol::Deliver::Next,
                thread_id: Some("synthetic-thread".into()),
                text: "one instruction".into(),
            }),
            Some(request_id),
            None,
        )
        .await
    });
    let invocation = bounded(receive.recv()).await.unwrap();
    invocation
        .reply
        .send(Response::success("unrelated", json!({})))
        .unwrap();
    let error = bounded(client).await.unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::ProtocolMismatch);
    assert_eq!(error.details.as_ref().unwrap()["operation_id"], id);
    assert!(!error.hint.unwrap().contains("$()"));
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_json_exposes_generated_operation_after_unknown_result() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let directory = owner.loaded.data_dir.clone();
    let client = tokio::spawn(async move {
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .kill_on_drop(true)
            .arg("--data-dir")
            .arg(directory)
            .args([
                "message",
                "send",
                "--thread",
                "12345678-1234-4234-8234-123456789abc",
                "--text",
                "one instruction",
            ])
            .output()
            .await
            .unwrap()
    });
    let invocation = bounded(receive.recv()).await.unwrap();
    let id = invocation.request.operation_id.clone();
    drop(invocation);
    let output = bounded(client).await.unwrap();
    assert!(!output.status.success());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["operation_id"], id);
    assert_eq!(reply["error"]["details"]["operation_id"], id);
    assert_eq!(reply["error"]["details"]["reason"], "reply_sender_dropped");
    assert_eq!(reply["error"]["details"]["stage"], "await_reply");
    assert!(receive.try_recv().is_err());
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn graceful_shutdown_records_wait_children_and_shell_and_keeps_a_recovery_wait_after_restart()
{
    use shellboy::{
        control::Control,
        protocol::{Request, WaitArgs, WaitCondition},
    };
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let control = Control::new(&owner, root.path().into());
    bounded(control.start()).await.unwrap();
    owner.db.call(|db| {
        let tx=db.transaction()?;
        for (thread,run,turn,state) in [("parent","r-parent","u-parent","running"),("child","r-child","u-child","running"),("recovering","r-recovery","u-recovery","recovery_wait")] {
            tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,'/','/AGENTS.md','','','now')",[thread])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES(?1,?2,'live','now')",rusqlite::params![run,thread])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,recovery_reason_json,created_at)VALUES(?1,?2,?3,?4,?5,'now')",rusqlite::params![turn,thread,run,state,if state=="recovery_wait" {Some(r#"{"code":"config_invalid","message":"fixture recovery reason"}"#)}else{None}])?;
        }
        // Durable shell metadata is fixture data; no fake PID/OS process is inspected.
        tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('s-parent','r-parent','u-parent','shell-op','running','/','{}','UTF-8','UTF-8','open','now')",[])?;
        tx.commit()?;Ok(())
    }).await.unwrap();
    let operation = format!("{}:shutdown-observation", owner.operation_epoch.current());
    let mut wait = tokio::spawn({
        let control = control.clone();
        let operation = operation.clone();
        async move {
            control
                .request(Request::new(
                    operation,
                    Command::Wait(WaitArgs {
                        settlement_cursor: None,
                        conditions: vec![WaitCondition::RunEnded {
                            run_id: "r-parent".into(),
                        }],
                        timeout_ms: 120000,
                    }),
                ))
                .await
        }
    });
    wait_registered(&owner, &operation, &mut wait).await;
    control.shutdown().await.unwrap();
    assert!(wait.await.unwrap().ok);
    owner.shutdown().await.unwrap();
    let restarted = self::owner(root.path()).await;
    let (contexts, runs, recovering) = restarted.db.call(|db| {
        let rows=db.prepare("SELECT payload_ref_json FROM event WHERE kind='context_changed' ORDER BY target_thread_id")?.query_map([],|r|r.get::<_,String>(0))?.collect::<Result<Vec<_>,_>>()?;
        assert_eq!(db.query_row("SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",[],|r|r.get::<_,i64>(0))?,0);
        let runs=db.prepare("SELECT id,state FROM run ORDER BY id")?.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?;
        let recovering=db.query_row("SELECT state,recovery_reason_json FROM turn WHERE id='u-recovery'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
        Ok((rows,runs,recovering))
    }).await.unwrap();
    restarted.shutdown().await.unwrap();
    // The Run waiting for recovery is kept as it was (#767); the other two end.
    assert_eq!(
        runs,
        [
            ("r-child".to_owned(), "stopped".to_owned()),
            ("r-parent".to_owned(), "stopped".to_owned()),
            ("r-recovery".to_owned(), "live".to_owned()),
        ]
    );
    assert_eq!(
        recovering,
        (
            "recovery_wait".to_owned(),
            r#"{"code":"config_invalid","message":"fixture recovery reason"}"#.to_owned()
        )
    );
    assert_eq!(
        contexts.len(),
        2,
        "each stopped Thread's context survives exactly once: {contexts:?}"
    );
    assert!(
        contexts
            .iter()
            .all(|body| !body.contains("r-recovery") && !body.contains("u-recovery")),
        "no context names the kept Run: {contexts:?}"
    );
    let contexts: Vec<Value> = contexts
        .iter()
        .map(|body| serde_json::from_str(body).unwrap())
        .collect();
    let parent = contexts
        .iter()
        .find(|v| v["change"]["runs"]["items"][0]["run_id"] == "r-parent")
        .unwrap();
    assert_eq!(parent["change"]["reason"], "app_shutdown");
    assert_eq!(parent["change"]["cancelled_waits"]["count"], 1);
    assert_eq!(
        parent["change"]["cancelled_waits"]["items"][0]["operation_id"],
        operation
    );
    assert!(parent["change"].get("owned_children").is_none());
    assert_eq!(
        parent["change"]["shells"]["items"][0]["execution_id"],
        "s-parent"
    );
    assert!(!parent.to_string().contains("previous_instance_interrupted"));
    let child = contexts
        .iter()
        .find(|v| v["change"]["runs"]["items"][0]["run_id"] == "r-child")
        .unwrap();
    assert_eq!(child["change"]["reason"], "app_shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_context_save_failure_is_cached_but_wait_and_run_still_drain() {
    use shellboy::{
        control::Control,
        protocol::{ErrorCode, Request, WaitArgs, WaitCondition},
    };
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path()).await;
    let control = Control::new(&owner, root.path().into());
    bounded(control.start()).await.unwrap();
    owner.db.call(|db|{db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','','','now'); INSERT INTO run(id,thread_id,state,stop_reason,created_at)VALUES('r','t','live','explicit_stop','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','running','now'); CREATE TRIGGER reject_shutdown_context BEFORE INSERT ON event WHEN NEW.kind='context_changed' AND json_extract(NEW.payload_ref_json,'$.kind')='interruption_capture_row' BEGIN SELECT RAISE(ABORT,'fixture capture failed'); END;")?;Ok(())}).await.unwrap();
    let operation = format!("{}:failed-context-wait", owner.operation_epoch.current());
    let mut wait = tokio::spawn({
        let control = control.clone();
        let operation = operation.clone();
        async move {
            control
                .request(Request::new(
                    operation,
                    Command::Wait(WaitArgs {
                        settlement_cursor: None,
                        conditions: vec![WaitCondition::RunEnded { run_id: "r".into() }],
                        timeout_ms: 120000,
                    }),
                ))
                .await
        }
    });
    wait_registered(&owner, &operation, &mut wait).await;
    let failure = control.prepare_shutdown().await.unwrap_err();
    assert_eq!(failure.code, ErrorCode::SaveFailed);
    owner
        .db
        .call(|db| {
            db.execute_batch("DROP TRIGGER reject_shutdown_context")?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(control.prepare_shutdown().await.unwrap_err()).unwrap(),
        serde_json::to_value(&failure).unwrap(),
        "the failed capture is not retried after cancellation removed its evidence"
    );
    let shutdown = crate::test_watchdog::watchdog("tests/recovery_paths.rs: shutdown_context_save_failure_is_cached_but_wait_and_run_still_drain", control.shutdown())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(
        serde_json::to_value(shutdown).unwrap(),
        serde_json::to_value(failure).unwrap()
    );
    assert!(wait.await.unwrap().ok);
    owner.db.call(|db|{
        assert_eq!(db.query_row("SELECT state,stop_reason FROM run WHERE id='r'",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?,("stopped".into(),"explicit_stop".into()));
        assert_eq!(db.query_row("SELECT COUNT(*) FROM node WHERE kind IN ('interruption_context','interruption_details','interrupted_wait')",[],|r|r.get::<_,i64>(0))?,0,"all source nodes roll back with capture failure");
        assert_eq!(db.query_row("SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",[],|r|r.get::<_,i64>(0))?,0);Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
}
