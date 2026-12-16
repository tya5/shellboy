//! Real process death and durable fault fixtures; no provider or default data.
use rusqlite::params;
use serde_json::{Value, json};
use shellboy::{app::DataOwner, control::Control, history, protocol::*};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

struct Proxy {
    url: String,
    incoming: mpsc::Receiver<Value>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Proxy {
    async fn new(first: Option<Value>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (send, incoming) = mpsc::channel(8);
        let task = tokio::spawn(async move {
            let mut first = first;
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                socket.set_nodelay(true).unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0; 65536];
                let body = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0, "request ended before body");
                    bytes.extend_from_slice(&chunk[..n]);
                    assert!(bytes.len() < 8 * 1024 * 1024);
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
                            break serde_json::from_slice::<Value>(&bytes[at + 4..at + 4 + len])
                                .unwrap();
                        }
                    }
                };
                send.send(body).await.unwrap();
                let response=first.take().unwrap_or_else(||json!({"id":"repair-answer","status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"continued after interruption"}]}]})).to_string();
                socket.write_all(format!("HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
            }
        });
        Self {
            url,
            incoming,
            task,
        }
    }
    async fn next(&mut self) -> Value {
        crate::test_watchdog::watchdog(
            "tests/tool_group_crash_recovery.rs: next",
            self.incoming.recv(),
        )
        .await
        .expect("model request watchdog")
        .expect("proxy stopped")
    }
}
fn config(root: &Path, url: &str) -> PathBuf {
    let path = root.join("config.toml");
    std::fs::write(&path,format!("default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url={url:?}\nresponse_max_retries=0\nresponse_header_timeout_ms=10000\n")).unwrap();
    path
}
async fn open(root: &Path) -> DataOwner {
    DataOwner::start(
        Some(root.join("config.toml")),
        Some(root.join("data")),
        root.into(),
    )
    .await
    .unwrap()
}
async fn rpc(control: &Arc<Control>, command: Command) -> Value {
    let response = crate::test_watchdog::watchdog(
        "tests/tool_group_crash_recovery.rs: rpc",
        control.request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            command,
        )),
    )
    .await
    .expect("Control request watchdog");
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}
async fn send_and_complete(control: &Arc<Control>, thread: &str, marker: &str) {
    let accepted: MessageAccepted = serde_json::from_value(
        rpc(
            control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread.into()),
                text: marker.into(),
            }),
        )
        .await,
    )
    .unwrap();
    let saved = rpc(
        control,
        Command::Wait(WaitArgs {
            conditions: vec![WaitCondition::TurnCompleted {
                turn_id: accepted.turn_id.unwrap(),
            }],
            settlement_cursor: None,
            timeout_ms: test_watchdog::WATCHDOG.as_millis() as u64,
        }),
    )
    .await;
    assert_eq!(saved["status"], "satisfied", "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], "completed",
        "{saved}"
    );
}
fn assert_pairs(request: &Value, expected: &[&str], new_marker: &str) {
    let input = request["input"].as_array().unwrap();
    let calls = input
        .iter()
        .enumerate()
        .filter(|(_, item)| item["type"] == "function_call")
        .collect::<Vec<_>>();
    assert_eq!(
        calls
            .iter()
            .map(|(_, item)| item["call_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        expected.to_vec()
    );
    let start = calls.last().unwrap().0 + 1;
    for (offset, call) in expected.iter().enumerate() {
        assert_eq!(
            input[start + offset]["type"],
            "function_call_output",
            "all outputs must be contiguous immediately after the call block: {input:?}"
        );
        assert_eq!(input[start + offset]["call_id"], *call);
        assert_eq!(
            input
                .iter()
                .filter(|item| item["type"] == "function_call_output" && item["call_id"] == *call)
                .count(),
            1
        );
    }
    let newest = input
        .iter()
        .position(|item| item["role"] == "user" && item.to_string().contains(new_marker))
        .expect("new request missing");
    assert!(
        newest >= start + expected.len(),
        "new user message precedes repaired outputs"
    );
}
async fn result_snapshot(owner: &DataOwner) -> Vec<(String, String, String)> {
    owner.db.call(|db|Ok(db.prepare("SELECT r.call_id,r.node_id,n.payload_json FROM tool_result r JOIN node n ON n.id=r.node_id ORDER BY r.call_id")?.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn startup_repairs_pending_partial_old_terminal_and_child_groups_idempotently() {
    let root = tempfile::tempdir().unwrap();
    let mut proxy = Proxy::new(None).await;
    config(root.path(), &proxy.url);
    let owner = open(root.path()).await;
    let cwd = root.path().to_string_lossy().into_owned();
    owner.db.call(move|db| {
        let tx=db.transaction()?;
        tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('parent',?1,'','fixture','fixture','now')",[&cwd])?;
        tx.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('parent-run','parent','live','now')",[])?;
        tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('parent-turn','parent','parent-run','waiting','now')",[])?;
        for (thread,count,terminal,child) in [("pending",1,false,false),("partial",2,false,false),("terminal",1,true,false),("child",1,false,true)] {
            let run=format!("run-{thread}");let turn=format!("turn-{thread}");let attempt=format!("attempt-{thread}");let group=format!("group-{thread}");let source=format!("source-{thread}");
            tx.execute("INSERT INTO thread(id,parent_thread_id,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,?2,?3,'','fixture','fixture','now')",params![thread,child.then_some("parent"),cwd])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES(?1,?2,?3,'now')",params![run,thread,if terminal{"stopped"}else{"live"}])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES(?1,?2,?3,?4,'now')",params![turn,thread,run,if terminal{"stopped"}else{"running"}])?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?2),?1,?2,0,0,'fixture','fixture',0,'completed','{}','now')",params![attempt,turn])?;
            tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES(?1,?2,?3,'running','now')",params![group,attempt,turn])?;
            let calls=(0..count).map(|i|json!({"type":"function_call","call_id":format!("call-{thread}-{i}"),"name":"shell","arguments":"{\"command\":\"fixture never executes\"}"})).collect::<Vec<_>>();
            history::append_node(&tx,thread,&source,Some(&turn),"assistant_response",&json!({"output":calls,"group_id":group,"reasoning_epoch":0}),"now")?;
            for (i,item) in calls.iter().enumerate() {
                let call=item["call_id"].as_str().unwrap();let completed=thread=="partial"&&i==0;let running=thread=="partial"&&i==1;
                tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES(?1,?2,'function_call','completed',?3,?4)",params![attempt,i as i64,item.to_string(),source])?;
                tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES(?1,?2,?3,'shell',?4,?5,?6)",params![group,call,i as i64,item["arguments"].as_str().unwrap(),if completed{"completed"}else if running{"running"}else{"pending"},running.then_some("execution-partial")])?;
                if completed {let payload=json!({"item":{"type":"function_call_output","call_id":call,"output":"{\"status\":\"exited\",\"text\":\"KEEP_EXISTING\",\"exit_code\":0}"},"group_id":group});history::append_node(&tx,thread,"saved-result",Some(&turn),"tool_result",&payload,"now")?;tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES(?1,?2,'saved-result','exited')",params![group,call])?;}
                if running {tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('execution-partial',?1,?2,'execution-partial','running',?3,'{\"command\":\"synthetic saved running metadata\"}','UTF-8','UTF-8','open','now')",params![run,turn,cwd])?;}
            }
            if terminal {history::append_node(&tx,thread,"old-audit",None,"interruption_context",&json!({"role":"developer","content":[{"type":"input_text","text":"LEGACY_AUDIT_AFTER_UNPAIRED_CALL"}]}),"now")?;}
        }
        tx.commit()?;Ok(())
    }).await.unwrap();
    let before = result_snapshot(&owner).await;
    assert_eq!(before.len(), 1);
    owner.shutdown().await.unwrap();
    let owner = open(root.path()).await;
    let repaired = result_snapshot(&owner).await;
    assert_eq!(repaired.len(), 5);
    assert!(
        repaired.contains(&before[0]),
        "previous result ID and payload were rewritten"
    );
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM tool_group WHERE state!='completed'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM tool_call WHERE state!='completed'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    for (call, _, payload) in &repaired {
        if call == "call-partial-0" {
            continue;
        }
        let payload: Value = serde_json::from_str(payload).unwrap();
        let output: Value =
            serde_json::from_str(payload["item"]["output"].as_str().unwrap()).unwrap();
        assert_eq!(output["reason"], "previous_instance_interrupted");
        assert_eq!(output["output_complete"], false);
        if call == "call-partial-1" {
            assert_eq!(output["status"], "interrupted");
            assert_eq!(output["execution_id"], "execution-partial");
            assert_eq!(output["result_uncertain"], true);
        } else {
            assert_eq!(output["status"], "not_started");
            assert_eq!(output["result_uncertain"], false);
            assert!(output.get("execution_id").is_none());
        }
    }
    owner.shutdown().await.unwrap();
    let owner = open(root.path()).await;
    assert_eq!(
        result_snapshot(&owner).await,
        repaired,
        "second restart duplicated or rewrote repair results"
    );
    let control = Control::new(&owner, root.path().into());
    for (thread, calls) in [
        ("pending", vec!["call-pending-0"]),
        ("partial", vec!["call-partial-0", "call-partial-1"]),
        ("terminal", vec!["call-terminal-0"]),
        ("child", vec!["call-child-0"]),
    ] {
        let marker = format!("AFTER_RESTART_{thread}");
        send_and_complete(&control, thread, &marker).await;
        let body = proxy.next().await;
        assert_pairs(&body, &calls, &marker);
        if thread == "terminal" {
            let input = body["input"].as_array().unwrap();
            let audit = input
                .iter()
                .position(|item| {
                    item.to_string()
                        .contains("LEGACY_AUDIT_AFTER_UNPAIRED_CALL")
                })
                .unwrap();
            let output = input
                .iter()
                .position(|item| item["type"] == "function_call_output")
                .unwrap();
            assert!(
                output < audit,
                "legacy interruption audit split call/result ordering"
            );
        }
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_result_write_failure_is_repaired_after_storage_is_restored() {
    let root = tempfile::tempdir().unwrap();
    let tool = json!({"id":"storage-tool","status":"completed","output":[{"type":"function_call","call_id":"call-storage","name":"shell","arguments":"{\"command\":\"echo STORAGE_TOOL_FINISHED\"}"}]});
    let mut proxy = Proxy::new(Some(tool)).await;
    config(root.path(), &proxy.url);
    let owner = open(root.path()).await;
    let control = Control::new(&owner, root.path().into());
    let mut events = control.subscribe();
    let thread = rpc(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            cwd: None,
            parent_thread_id: None,
            connection: None,
            model: None,
            effort: None,
        }),
    )
    .await["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.db.call(|db|{db.execute_batch("CREATE TRIGGER refuse_tool_result BEFORE INSERT ON tool_result BEGIN SELECT RAISE(ABORT,'synthetic result persistence failure'); END;")?;Ok(())}).await.unwrap();
    rpc(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(thread.clone()),
            text: "run one synthetic shell".into(),
        }),
    )
    .await;
    let _initial = proxy.next().await;
    crate::test_watchdog::watchdog("tests/tool_group_crash_recovery.rs: real_result_write_failure_is_repaired_after_storage_is_restored", async {
        loop {
            if let shellboy::control::EngineEvent::Error { error, .. } =
                events.recv().await.unwrap()
                && error.code == ErrorCode::SaveFailed
            {
                break;
            }
        }
    })
    .await
    .expect("tool-result trigger did not stop the real Driver with SaveFailed");
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM tool_result", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            db.execute_batch("DROP TRIGGER refuse_tool_result")?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        control.shutdown().await.unwrap_err().code,
        ErrorCode::SaveFailed
    );
    owner.shutdown().await.unwrap();
    let owner = open(root.path()).await;
    let repaired = result_snapshot(&owner).await;
    assert_eq!(repaired.len(), 1);
    assert_eq!(repaired[0].0, "call-storage");
    let control = Control::new(&owner, root.path().into());
    send_and_complete(&control, &thread, "AFTER_STORAGE_REPAIR").await;
    assert_pairs(
        &proxy.next().await,
        &["call-storage"],
        "AFTER_STORAGE_REPAIR",
    );
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                1,
                "startup must not execute the old tool again"
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[cfg(unix)]
#[test]
#[ignore = "subprocess entry point for the real SIGKILL owner regression"]
fn crash_owner_process_child() {
    let root = PathBuf::from(
        std::env::var_os("SHELLBOY_CRASH_FIXTURE_ROOT")
            .expect("only invoke as the isolated fixture child"),
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let owner = open(&root).await;
        let control = Control::new(&owner, root.clone());
        let (send, receive) = mpsc::channel(16);
        let _server = shellboy::ipc::LocalServer::bind(&owner, send)
            .await
            .unwrap();
        tokio::spawn(control.serve(receive));
        println!("crash-owner-ready");
        std::future::pending::<()>().await;
    });
}

#[cfg(unix)]
struct KilledOwner {
    child: std::process::Child,
    shell_group: Option<i32>,
    active: bool,
}
#[cfg(unix)]
impl KilledOwner {
    fn kill(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let owner_group = i32::try_from(self.child.id()).unwrap();
        // SAFETY: these are process groups created and owned by this fixture.
        if self.child.try_wait().ok().flatten().is_none() {
            unsafe {
                libc::kill(-owner_group, libc::SIGKILL);
            }
        }
        if let Some(shell_group) = self.shell_group.take() {
            assert!(shell_group > 1 && shell_group != owner_group);
            // The production shell intentionally starts in a separate process
            // group. Killing the owner group alone must not leave this fixture's
            // waiting shell behind, even when an assertion unwinds.
            unsafe {
                libc::kill(-shell_group, libc::SIGKILL);
            }
        }
        let _ = self.child.wait();
    }
}
#[cfg(unix)]
impl Drop for KilledOwner {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sigkill_real_owner_during_native_shell_then_first_post_has_adjacent_pairs() {
    use std::os::unix::process::CommandExt;
    let root = tempfile::tempdir().unwrap();
    let command = "printf 'CRASH_READY %s\n' \"$$\" && read fixture_line";
    let tool = json!({"id":"crash-tool","status":"completed","output":[{"type":"function_call","call_id":"call-crash","name":"shell","arguments":json!({"command":command,"stdin_open":true}).to_string()}]});
    let mut proxy = Proxy::new(Some(tool)).await;
    config(root.path(), &proxy.url);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "crash_owner_process_child",
            "--ignored",
            "--nocapture",
        ])
        .env("SHELLBOY_CRASH_FIXTURE_ROOT", root.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .process_group(0)
        .spawn()
        .unwrap();
    let mut killed = KilledOwner {
        child,
        shell_group: None,
        active: true,
    };
    child_frame(&mut killed.child, "crash-owner-ready".into()).await;
    let directory = root.path().join("data");
    let response = shellboy::ipc::call(
        &directory,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            cwd: None,
            parent_thread_id: None,
            connection: None,
            model: None,
            effort: None,
        }),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(response.ok, "{:?}", response.error);
    let thread = response.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let events = async |change_cursor| {
        let response = shellboy::ipc::call(
            &directory,
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: Some(thread.clone()),
                thread_ids: vec![thread.clone()],
                change_cursor,
                timeout_ms: 30_000,
                include_output: true,
                include_text: false,
                include_reasoning_activity: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(response.ok, "{:?}", response.error);
        let value = response.result.unwrap();
        assert_ne!(value["status"], "timeout", "{value}");
        value["change_cursor"].as_str().unwrap().to_owned()
    };
    let before_shell = events(None).await;
    let response = shellboy::ipc::call(
        &directory,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(thread.clone()),
            text: "start the actual native shell".into(),
        }),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(response.ok, "{:?}", response.error);
    let _initial = proxy.next().await;
    let pid: i32 = test_watchdog::watchdog("crash fixture's shell output commits", async {
        let mut cursor = before_shell;
        loop {
            let frame = {
                let db = rusqlite::Connection::open_with_flags(
                    directory.join("shellboy.db"),
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .unwrap();
                crate::shell_ready::frame(&db, &thread, "CRASH_READY ").unwrap()
            };
            if let Some(frame) = frame {
                break frame.parse().unwrap();
            }
            cursor = events(Some(cursor)).await;
        }
    })
    .await
    .unwrap();
    assert!(pid > 1);
    let group = unsafe { libc::getpgid(pid) };
    assert!(group > 1 && group != killed.child.id() as i32);
    killed.shell_group = Some(group);
    // Kill only the real owner PID, not its group and not the shell group.
    assert_eq!(
        unsafe { libc::kill(killed.child.id() as i32, libc::SIGKILL) },
        0
    );
    killed.child.wait().unwrap();
    let group = killed.shell_group.unwrap();
    crate::test_watchdog::observe_process_disappearance([
        crate::test_watchdog::NativeAbsence::Group(group),
    ])
    .await
    .unwrap();
    killed.shell_group = None;
    let owner = open(root.path()).await;
    let rows = result_snapshot(&owner).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "call-crash");
    let saved: Value = serde_json::from_str(&rows[0].2).unwrap();
    let output: Value = serde_json::from_str(saved["item"]["output"].as_str().unwrap()).unwrap();
    assert_eq!(output["status"], "interrupted");
    assert_eq!(output["result_uncertain"], true);
    assert_eq!(output["output_complete"], false);
    assert_eq!(
        output["saved_execution"]["state"],
        if cfg!(unix) { "failed" } else { "stopped" }
    );
    assert_eq!(output["saved_execution"]["output_complete"], false);
    let control = Control::new(&owner, root.path().into());
    let details = control
        .request(Request::new(
            "read-interrupted-shell",
            Command::ShellGet(ExecutionTarget {
                execution_id: output["execution_id"].as_str().unwrap().into(),
            }),
        ))
        .await;
    assert!(details.ok, "{:?}", details.error);
    let details = details.result.unwrap();
    assert_eq!(details["state"], "failed");
    assert_eq!(
        details["reason"],
        "previous_instance_interrupted_os_state_unverified"
    );
    for field in [
        "exit_code",
        "exit_signal",
        "forced",
        "group_cleanup_confirmed",
    ] {
        assert!(
            details.get(field).is_none_or(Value::is_null),
            "unverified fact was fabricated: {field}"
        );
    }
    send_and_complete(&control, &thread, "AFTER_SIGKILL").await;
    assert_pairs(&proxy.next().await, &["call-crash"], "AFTER_SIGKILL");
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                1,
                "old shell was replayed"
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[path = "support/watchdog.rs"]
pub(crate) mod test_watchdog;

#[test]
#[ignore = "owned subprocess entry for shutdown crash boundaries"]
fn shutdown_owner_crash_child() {
    let Some(root) = std::env::var_os("SHELLBOY_SHUTDOWN_CRASH_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    let phase = std::env::var("SHELLBOY_SHUTDOWN_CRASH_PHASE").unwrap();
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(async {
        let mut gate = [0];
        std::io::Read::read_exact(&mut std::io::stdin(), &mut gate).unwrap();
        assert_eq!(gate, [1]);
        let owner=open(&root).await;
        let control=Control::new(&owner, root.clone());
        if phase == "service" {
            use shellboy::protocol::{ServiceAddArgs, ThreadCreateArgs};
            let (send, receive) = tokio::sync::mpsc::channel(8);
            let _server = shellboy::ipc::LocalServer::bind(&owner, send).await.unwrap();
            let _dispatcher = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            let t = rpc(&control, Command::ThreadCreate(ThreadCreateArgs {
                agents:None, connection:None, cwd:None, model:None, effort:None, parent_thread_id:None,
            })).await;
            let port: u16 = std::env::var("SHELLBOY_SERVICE_READY_PORT").unwrap().parse().unwrap();
            let command = if cfg!(windows) {
                format!(r#"$socket = [Net.Sockets.TcpClient]::new('127.0.0.1', {port}); $writer = [IO.StreamWriter]::new($socket.GetStream()); $writer.WriteLine($PID); $writer.Flush(); [void]$socket.GetStream().ReadByte(); $writer.Dispose(); $socket.Dispose()"#)
            } else {
                format!(r#"exec /bin/bash -c 'exec 9<>/dev/tcp/127.0.0.1/{port} && printf "%s\n" "$$" >&9 && IFS= read -r fixture_input <&9'"#)
            };
            rpc(&control, Command::ServiceAdd(ServiceAddArgs {
                name: None,
                thread_id:Some(t["thread_id"].as_str().unwrap().into()),
                cwd:Some(root.to_string_lossy().into_owned()), description:None, command,
            })).await;
            std::future::pending::<()>().await;
            return;
        }
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','','','fixture','fixture','now')",[])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','now')",[])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','running','now')",[])?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'fixture','fixture',0,'completed','{}','now')",[])?;
            tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','running','now')",[])?;
            let calls=(0..3).map(|i|json!({"type":"function_call","call_id":format!("c{i}"),"name":"shell","arguments":"{\"command\":\"MUST_NOT_REEXECUTE\"}"})).collect::<Vec<_>>();
            history::append_node(&tx,"t","calls",Some("u"),"assistant_response",&json!({"output":calls,"group_id":"g","reasoning_epoch":0}),"now")?;
            for (i,item) in calls.iter().enumerate() {
                let call=format!("c{i}");
                tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES('a',?1,'function_call','completed',?2,'calls')",params![i as i64,item.to_string()])?;
                tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g',?1,?2,'shell',?3,?4,?5)",params![call,i as i64,item["arguments"].as_str().unwrap(),["completed","running","pending"][i],(i==1).then_some("saved-execution")])?;
            }
            let real=json!({"item":{"type":"function_call_output","call_id":"c0","output":"{\"status\":\"exited\",\"text\":\"ORIGINAL_SAVED_FACT\",\"exit_code\":0}"},"group_id":"g"});
            history::append_node(&tx,"t","original-result",Some("u"),"tool_result",&real,"now")?;
            tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c0','original-result','exited')",[])?;
            tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('saved-execution','r','u','saved-execution','running','','{}','UTF-8','UTF-8','open','now')",[])?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let mut barrier=None;
        if phase=="control-await" || phase=="control-transaction" || phase=="owner-await" {
            if phase=="owner-await" { test_watchdog::watchdog("Control shutdown before owner boundary",control.shutdown()).await.unwrap().unwrap(); }
            let (entered,ready)=tokio::sync::oneshot::channel();
            let (release,gate)=std::sync::mpsc::channel::<()>();
            let in_transaction=phase=="control-transaction";
            let reply=owner.db.try_call(move |db| {
                let tx=if in_transaction { Some(db.transaction()?) } else {None};
                if let Some(tx)=&tx { tx.execute("UPDATE node SET payload_json=json_set(payload_json,'$.uncommitted',true) WHERE id='original-result'",[])?; }
                entered.send(()).unwrap();
                test_watchdog::blocking_recv("forced termination of fixture DB barrier", &gate).unwrap();
                Ok(())
            }).unwrap();
            ready.await.unwrap();
            barrier=Some((release,reply));
        }
        match phase.as_str() {
            "before-control" => {},
            "control-await" | "control-transaction" => {
                let shutdown=control.shutdown();tokio::pin!(shutdown);
                assert!(futures_util::poll!(&mut shutdown).is_pending());
                println!("shutdown-boundary-ready:{phase}");
                std::future::pending::<()>().await;
            },
            "after-control" => { test_watchdog::watchdog("Control shutdown",control.shutdown()).await.unwrap().unwrap(); },
            "owner-await" => {
                let shutdown=owner.shutdown();tokio::pin!(shutdown);
                assert!(futures_util::poll!(&mut shutdown).is_pending());
                println!("shutdown-boundary-ready:{phase}");
                std::future::pending::<()>().await;
            },
            _=>panic!("unknown crash boundary"),
        }
        println!("shutdown-boundary-ready:{phase}");
        // Keep the test-only barrier sender alive until the native force-kill.
        let _barrier=barrier;
        std::future::pending::<()>().await;
    });
}

struct ShutdownVictim {
    child: std::process::Child,
    active: bool,
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
}
impl ShutdownVictim {
    fn kill(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        #[cfg(unix)]
        if self.child.try_wait().unwrap().is_none() {
            assert_eq!(
                unsafe { libc::kill(self.child.id() as i32, libc::SIGKILL) },
                0
            );
        }
        #[cfg(windows)]
        assert_ne!(
            unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 137) },
            0
        );
        let _ = self.child.wait();
    }
}
impl Drop for ShutdownVictim {
    fn drop(&mut self) {
        self.kill();
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job);
        }
    }
}
fn spawn_shutdown_victim(command: &mut std::process::Command) -> ShutdownVictim {
    let child = command.spawn().unwrap();
    #[cfg(windows)]
    let job = {
        use std::os::windows::io::AsRawHandle;
        let job = unsafe {
            windows_sys::Win32::System::JobObjects::CreateJobObjectW(
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        assert!(!job.is_null());
        assert_ne!(
            unsafe {
                windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(
                    job,
                    child.as_raw_handle(),
                )
            },
            0
        );
        job
    };
    ShutdownVictim {
        child,
        active: true,
        #[cfg(windows)]
        job,
    }
}

async fn child_frame(child: &mut std::process::Child, frame: String) {
    let stdout = child.stdout.take().unwrap();
    test_watchdog::watchdog(
        "owned child reaches fixture boundary",
        tokio::task::spawn_blocking(move || {
            use std::io::BufRead;
            assert!(
                std::io::BufReader::new(stdout)
                    .lines()
                    .any(|line| line.unwrap() == frame),
                "child exited before {frame}"
            );
        }),
    )
    .await
    .unwrap()
    .unwrap();
}

fn release_contained(victim: &mut ShutdownVictim) {
    std::io::Write::write_all(&mut victim.child.stdin.take().unwrap(), &[1]).unwrap();
}

#[tokio::test]
async fn forced_owner_death_cleans_and_restarts_enabled_service() {
    let root = tempfile::tempdir().unwrap();
    config(root.path(), "http://127.0.0.1:1/v1");
    let readiness = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "shutdown_owner_crash_child",
            "--ignored",
            "--nocapture",
        ])
        .env("SHELLBOY_SHUTDOWN_CRASH_ROOT", root.path())
        .env("SHELLBOY_SHUTDOWN_CRASH_PHASE", "service")
        .env(
            "SHELLBOY_SERVICE_READY_PORT",
            readiness.local_addr().unwrap().port().to_string(),
        )
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    let mut victim = spawn_shutdown_victim(&mut command);
    release_contained(&mut victim);
    async fn pid(readiness: &TcpListener) -> (u32, tokio::net::TcpStream) {
        use tokio::io::AsyncBufReadExt;
        test_watchdog::watchdog("service publishes native PID", async {
            let (stream, _) = readiness.accept().await.unwrap();
            let mut reader = tokio::io::BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let pid = line
                .strip_suffix('\n')
                .expect("complete PID frame")
                .trim()
                .parse()
                .unwrap();
            assert!(pid > 1);
            (pid, reader.into_inner())
        })
        .await
        .unwrap()
    }
    let (first, _first_hold) = pid(&readiness).await;
    #[cfg(windows)]
    let process = {
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, first) };
        assert!(!process.is_null());
        process
    };
    // Kill only the owner, not the outer containment Job. Its own lifeline
    // or kill-on-close Job must clean the service process.
    victim.child.kill().unwrap();
    victim.child.wait().unwrap();
    #[cfg(unix)]
    crate::test_watchdog::observe_process_disappearance([
        crate::test_watchdog::NativeAbsence::Group(first as i32),
    ])
    .await
    .unwrap();
    #[cfg(windows)]
    unsafe {
        let result = windows_sys::Win32::System::Threading::WaitForSingleObject(process, 5000);
        windows_sys::Win32::Foundation::CloseHandle(process);
        assert_eq!(result, windows_sys::Win32::Foundation::WAIT_OBJECT_0);
    }
    let owner = open(root.path()).await;
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(8);
    let server = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let dispatcher = tokio::spawn(control.clone().serve(receive));
    control.start().await.unwrap();
    let (second, _second_hold) = pid(&readiness).await;
    assert_ne!(second, first);
    owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT enabled FROM schedule WHERE kind='service'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM shell_execution WHERE schedule_id IS NOT NULL",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                2
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM receipt WHERE client_operation_id LIKE 'service-ended:%'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    server.shutdown().await.unwrap();
    dispatcher.await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn forced_shutdown_boundaries_preserve_facts_and_recover_without_duplicate_tools() {
    for phase in [
        "before-control",
        "control-await",
        "control-transaction",
        "after-control",
        "owner-await",
    ] {
        let root = tempfile::tempdir().unwrap();
        config(root.path(), "http://127.0.0.1:1/v1");
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "shutdown_owner_crash_child",
                "--ignored",
                "--nocapture",
            ])
            .env("SHELLBOY_SHUTDOWN_CRASH_ROOT", root.path())
            .env("SHELLBOY_SHUTDOWN_CRASH_PHASE", phase)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit());
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("SHELLBOY_") {
                command.env_remove(key);
            }
        }
        command
            .env("SHELLBOY_SHUTDOWN_CRASH_ROOT", root.path())
            .env("SHELLBOY_SHUTDOWN_CRASH_PHASE", phase);
        let mut victim = spawn_shutdown_victim(&mut command);
        release_contained(&mut victim);
        child_frame(
            &mut victim.child,
            format!("shutdown-boundary-ready:{phase}"),
        )
        .await;
        let before = {
            let db = rusqlite::Connection::open_with_flags(
                root.path().join("data/shellboy.db"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            db.query_row(
                "SELECT payload_json FROM node WHERE id='original-result'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
        };
        victim.kill();
        let owner = open(root.path()).await;
        let rows = result_snapshot(&owner).await;
        assert_eq!(rows.len(), 3, "{phase}");
        assert!(
            rows.iter()
                .any(|r| r.0 == "c0" && r.1 == "original-result" && r.2 == before),
            "saved real result changed at {phase}"
        );
        for row in rows.iter().filter(|r| r.0 != "c0") {
            let body: Value = serde_json::from_str(&row.2).unwrap();
            let result: Value =
                serde_json::from_str(body["item"]["output"].as_str().unwrap()).unwrap();
            assert_eq!(
                result["status"],
                if row.0 == "c2" {
                    "not_started"
                } else {
                    "interrupted"
                },
                "{phase}"
            );
        }
        owner
            .db
            .call(|db| {
                let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
                assert_eq!(integrity, "ok");
                assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
                assert_eq!(
                    db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                        .get::<_, i64>(0))?,
                    1
                );
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM tool_call WHERE state!='completed'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        let owner = open(root.path()).await;
        assert_eq!(
            result_snapshot(&owner).await,
            rows,
            "startup duplicated repaired results at {phase}"
        );
        owner.shutdown().await.unwrap();
    }
}

#[cfg(unix)]
#[path = "support/shell_ready.rs"]
mod shell_ready;
