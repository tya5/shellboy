//! Startup must isolate an invalid selected cursor before writing its snapshot.
use serde_json::{Value, json};
use shellboy::{app::DataOwner, control::Control, history, ipc::LocalServer};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn saved_end(
    control: &std::sync::Arc<Control>,
    condition: shellboy::protocol::WaitCondition,
) -> Value {
    use shellboy::protocol::{Command, Request, WaitArgs};
    let response = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::Wait(WaitArgs {
                conditions: vec![condition],
                settlement_cursor: None,
                timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
            }),
        ))
        .await;
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}

async fn cli(directory: &std::path::Path, args: &[&str]) -> Value {
    let output = crate::test_watchdog::watchdog(
        "tests/tool_repair_isolation.rs: cli",
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .kill_on_drop(true)
            .arg("--data-dir")
            .arg(directory)
            .args(args)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "CLI JSON: {e}, stderr={}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert!(output.status.success(), "{value}");
    assert_eq!(value["ok"], true, "{value}");
    value["result"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_cursor_does_not_block_owner_good_conversation_or_cli_deletion() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("AGENTS.md"), "").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let config = root.path().join("config.toml");
    let directory = root.path().join("data");
    std::fs::write(&config,format!("default_connection='p'\ndefault_model='m'\n[connections.p]\nbase_url={url:?}\nresponse_max_retries=0\n")).unwrap();
    let owner = DataOwner::start(
        Some(config.clone()),
        Some(directory.clone()),
        root.path().into(),
    )
    .await
    .unwrap();
    let cwd = root.path().to_string_lossy().into_owned();
    owner.db.call(move|db| {
        let tx=db.transaction()?;
        for id in ["baa00000-0000-4000-8000-000000000001","600d0000-0000-4000-8000-000000000002","1c0a0000-0000-4000-8000-000000000003"] {
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,?1,?2,?3,'p','m','old')",rusqlite::params![id,cwd,format!("{cwd}/AGENTS.md")])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES(?1,?1,'live','old')",[id])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES(?1,?1,?1,'running','old')",[id])?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),?1,?1,0,0,'p','m',0,'completed','{}','old')",[id])?;
            tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES(?1,?1,?1,'running','old')",[id])?;
            let call=json!({"type":"function_call","call_id":format!("call-{id}"),"name":"shell","arguments":"{}"});
            if id=="1c0a0000-0000-4000-8000-000000000003" {
                history::append_node(&tx,id,"before-incomplete",None,"user",&json!({"role":"user","content":[{"type":"input_text","text":"complete earlier request"}]}),"old")?;
            }
            let source=format!("source-{id}");
            history::append_node(&tx,id,&source,Some(id),"assistant_response",&json!({"output":[call],"group_id":id}),"old")?;
            if id!="1c0a0000-0000-4000-8000-000000000003" {
            tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id) VALUES(?1,0,'function_call','completed',?2,?3)",rusqlite::params![id,call.to_string(),source])?;
            }
            tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state) VALUES(?1,?2,0,'shell','{}','pending')",rusqlite::params![id,format!("call-{id}")])?;
        }
        history::append_node(&tx,"baa00000-0000-4000-8000-000000000001","bad-tail",None,"interruption_context",&json!({"text":"old audit"}),"old")?;
        tx.execute("UPDATE thread SET cursor_node_id='source-baa00000-0000-4000-8000-000000000001' WHERE id='baa00000-0000-4000-8000-000000000001'",[])?;
        tx.commit()?;Ok(())
    }).await.unwrap();
    // Closing only the store preserves the deliberately interrupted durable fixture.
    owner.shutdown().await.unwrap();
    let owner = DataOwner::start(Some(config), Some(directory.clone()), root.path().into())
        .await
        .expect("one corrupt Thread must not block startup");
    owner.db.call(|db| {
        assert_eq!(db.query_row("SELECT cursor_node_id FROM thread WHERE id='baa00000-0000-4000-8000-000000000001'",[],|r|r.get::<_,String>(0))?,"source-baa00000-0000-4000-8000-000000000001");
        assert_eq!(db.query_row("SELECT count(*) FROM thread_path WHERE thread_id='baa00000-0000-4000-8000-000000000001'",[],|r|r.get::<_,i64>(0))?,2);
        assert_eq!(db.query_row("SELECT count(*) FROM tool_result WHERE group_id='baa00000-0000-4000-8000-000000000001'",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(db.query_row("SELECT state FROM tool_group WHERE id='baa00000-0000-4000-8000-000000000001'",[],|r|r.get::<_,String>(0))?,"running");
        assert_eq!(db.query_row("SELECT count(*) FROM tool_result WHERE group_id='600d0000-0000-4000-8000-000000000002'",[],|r|r.get::<_,i64>(0))?,1);
        assert!(db.query_row("SELECT EXISTS(SELECT 1 FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id='600d0000-0000-4000-8000-000000000002' AND n.kind='interruption_context')",[],|r|r.get::<_,bool>(0))?);
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let list = cli(&directory, &["thread", "list"]).await;
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["thread_id"] == "baa00000-0000-4000-8000-000000000001")
    );
    let broken = cli(
        &directory,
        &[
            "message",
            "send",
            "--thread",
            "1c0a0000-0000-4000-8000-000000000003",
            "--text",
            "show local failure",
        ],
    )
    .await;
    let broken_turn = broken["turn_id"].as_str().unwrap().to_owned();
    let saved = saved_end(
        &control,
        shellboy::protocol::WaitCondition::TurnCompleted {
            turn_id: broken_turn.clone(),
        },
    )
    .await;
    assert_eq!(saved["status"], "recovery_wait", "{saved}");
    let reason = owner
        .db
        .call(move |db| {
            Ok(db.query_row(
                "SELECT recovery_reason_json FROM turn WHERE id=?1 AND state='recovery_wait'",
                [broken_turn],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert!(
        reason.contains("fork at a complete node before the incomplete tool group"),
        "{reason}"
    );
    assert!(reason.contains("delete the affected Thread"), "{reason}");
    assert!(!reason.contains("Restart Shellboy"));
    assert!(
        futures_util::FutureExt::now_or_never(listener.accept()).is_none(),
        "unresolved group must fail locally before any HTTP connection"
    );
    let forked = cli(
        &directory,
        &[
            "thread",
            "fork",
            "--thread",
            "1c0a0000-0000-4000-8000-000000000003",
            "--node",
            "before-incomplete",
        ],
    )
    .await;
    assert_ne!(forked["thread_id"], "1c0a0000-0000-4000-8000-000000000003");
    let model = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let body = loop {
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            assert!(bytes.len() < 1024 * 1024);
            if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let len = String::from_utf8_lossy(&bytes[..at])
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= at + 4 + len {
                    break serde_json::from_slice::<Value>(&bytes[at + 4..at + 4 + len]).unwrap();
                }
            }
        };
        let response=json!({"id":"good-answer","status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"good conversation continued"}]}]}).to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
        body
    });
    let accepted = cli(
        &directory,
        &[
            "message",
            "send",
            "--thread",
            "600d0000-0000-4000-8000-000000000002",
            "--text",
            "continue good conversation",
        ],
    )
    .await;
    let body = crate::test_watchdog::watchdog("tests/tool_repair_isolation.rs: bad_cursor_does_not_block_owner_good_conversation_or_cli_deletion", model)
        .await
        .unwrap()
        .unwrap();
    let input = body["input"].as_array().unwrap();
    let call = input
        .iter()
        .position(|item| item["type"] == "function_call")
        .unwrap();
    assert_eq!(input[call + 1]["type"], "function_call_output");
    assert_eq!(
        input[call + 1]["call_id"],
        "call-600d0000-0000-4000-8000-000000000002"
    );
    let run = accepted["run_id"].as_str().unwrap().to_owned();
    let saved = saved_end(
        &control,
        shellboy::protocol::WaitCondition::RunEnded { run_id: run },
    )
    .await;
    assert_eq!(saved["status"], "satisfied", "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], "completed",
        "{saved}"
    );
    cli(
        &directory,
        &[
            "thread",
            "delete",
            "--thread",
            "baa00000-0000-4000-8000-000000000001",
        ],
    )
    .await;
    owner
        .db
        .call(|db| {
            assert!(db.query_row(
                "SELECT deleted_at IS NOT NULL FROM thread WHERE id='baa00000-0000-4000-8000-000000000001'",
                [],
                |r| r.get::<_, bool>(0)
            )?);
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    serving.abort();
    owner.shutdown().await.unwrap();
    let logs = std::fs::read_dir(directory.join("logs"))
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect::<String>();
    assert!(
        logs.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|entry| entry["tool_repair"]["thread_id"]
                == "baa00000-0000-4000-8000-000000000001"
                && entry["tool_repair"]["reason"] == "capture_cursor_mismatch")
    );
}

#[tokio::test]
async fn check_violating_recovery_json_remains_a_fatal_startup_integrity_error() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    let directory = root.path().join("data");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config.clone()),
        Some(directory.clone()),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.db.call(|db| {
        // Deliberately bypass the CHECK solely to simulate an integrity-violating DB.
        db.execute_batch("PRAGMA ignore_check_constraints=ON;
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('bad','/','/','p','m','old');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('bad','bad','live','old');
            INSERT INTO turn(id,thread_id,run_id,state,created_at,recovery_reason_json) VALUES('bad','bad','bad','recovery_wait','old','{');
            PRAGMA ignore_check_constraints=OFF;")?;
        Ok(())
    }).await.unwrap();
    owner.shutdown().await.unwrap();
    // Simulate an interrupted previous owner so startup must run quick_check.
    std::fs::write(directory.join("owner.lock"), b"shellboy-owner-active-v1\n").unwrap();
    let error =
        match DataOwner::start(Some(config), Some(directory.clone()), root.path().into()).await {
            Ok(owner) => {
                owner.shutdown().await.unwrap();
                panic!("CHECK-violating records must not be accepted as an isolated Thread defect");
            }
            Err(error) => error,
        };
    assert_eq!(error.code, shellboy::protocol::ErrorCode::SaveFailed);
    assert!(error.message.contains("quick_check"), "{error:?}");
    assert!(
        error.message.contains("CHECK constraint failed in turn"),
        "{error:?}"
    );
    let db = rusqlite::Connection::open(directory.join("shellboy.db")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT recovery_reason_json FROM turn WHERE id='bad'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "{"
    );
    assert_eq!(
        db.query_row("SELECT state FROM run WHERE id='bad'", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "live"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM node", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}
