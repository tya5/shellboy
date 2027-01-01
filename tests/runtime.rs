#![cfg(unix)]
//! Real local HTTP + SQLite + shell vertical paths; no production credentials.
use crate::test_watchdog::watchdog;
use serde_json::{Value, json};
use shellboy::{app::DataOwner, control::Control, protocol::*};
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;
use std::sync::Arc;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

struct Reply {
    status: u16,
    kind: &'static str,
    body: Vec<u8>,
}
impl Reply {
    fn json(value: Value) -> Self {
        Self {
            status: 200,
            kind: "application/json",
            body: value.to_string().into_bytes(),
        }
    }
    fn incomplete(text: &str) -> Self {
        Self {
            status: 200,
            kind: "text/event-stream",
            body: format!(
                "event: response.output_text.delta\ndata: {}\n\n",
                json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":text})
            )
            .into_bytes(),
        }
    }
}
struct Incoming {
    body: Value,
    reply: oneshot::Sender<Reply>,
}
async fn read_request(stream: &mut TcpStream) -> Value {
    let mut bytes = Vec::new();
    let split = loop {
        let mut buffer = [0; 4096];
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            break split + 4;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..split]);
    let length = head
        .lines()
        .find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length:")
                .and_then(|value| value.trim().parse::<usize>().ok())
        })
        .unwrap();
    while bytes.len() < split + length {
        let mut buffer = [0; 4096];
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&buffer[..count]);
    }
    serde_json::from_slice(&bytes[split..split + length]).unwrap()
}
async fn proxy() -> (String, mpsc::UnboundedReceiver<Incoming>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (send, receive) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let send = send.clone();
            tokio::spawn(async move {
                let body = read_request(&mut stream).await;
                let (reply, receive) = oneshot::channel();
                if send.send(Incoming { body, reply }).is_err() {
                    return;
                }
                let Ok(reply) = receive.await else {
                    return;
                };
                let head = format!(
                    "HTTP/1.1 {} Fixture\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.status,
                    reply.kind,
                    reply.body.len()
                );
                if stream.write_all(head.as_bytes()).await.is_ok() {
                    let _ = stream.write_all(&reply.body).await;
                }
            });
        }
    });
    (url, receive, task)
}
async fn runtime(url: &str) -> (tempfile::TempDir, DataOwner, Arc<Control>) {
    runtime_with_io(url, "").await
}
async fn runtime_with_io(url: &str, io: &str) -> (tempfile::TempDir, DataOwner, Arc<Control>) {
    runtime_with_io_and_drain_timeout(url, io, 100).await
}
async fn runtime_with_io_and_drain_timeout(
    url: &str,
    io: &str,
    drain_timeout_ms: u64,
) -> (tempfile::TempDir, DataOwner, Arc<Control>) {
    // These vertical paths exercise explicit recovery/retry and its saved facts.
    // Disable automatic resend here; response_retries exercises that policy.
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config,format!("default_connection='test'\ndefault_model='fixture'\n[connections.test]\nbase_url='{url}'\nresponse_max_retries=0\n[io]\nterm_grace_ms=100\ndrain_timeout_ms={drain_timeout_ms}\nself_reply_grace_ms=10\nshutdown_grace_ms=2000\n{io}")).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(directory.path().join("data")),
        directory.path().to_path_buf(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, directory.path().to_path_buf());
    (directory, owner, control)
}
async fn command(control: &Arc<Control>, command: Command) -> Value {
    let request = Request::new(
        format!(
            "{}:{}",
            control.store.operation_epoch.current(),
            uuid::Uuid::new_v4()
        ),
        command,
    );
    let response = control.request(request).await;
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}
async fn start(control: &Arc<Control>) -> MessageAccepted {
    let thread = command(
        control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await;
    serde_json::from_value(
        command(
            control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                human: false,
                resume_recovery: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread["thread_id"].as_str().unwrap().into()),
                text: "fixture instruction".into(),
            }),
        )
        .await,
    )
    .unwrap()
}
#[tokio::test]
async fn accepted_send_operation_id_is_projected_after_driver_admission() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let thread = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let thread_id = thread["thread_id"].as_str().unwrap();
    // The saved JSON envelope pushes these inputs beyond the window source budget.
    let prefix = "same saved request";
    let body = format!(
        "{prefix}{}",
        "x".repeat(shellboy::history::items::NODE_SOURCE_BYTES - prefix.len())
    );
    let send = || {
        Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                thread_id: Some(thread_id.into()),
                text: body.clone(),
                deliver: Deliver::Next,
                human: false,
                resume_recovery: false,
                sender_label: None,
            }),
        )
    };
    let first = send();
    let first_id = first.operation_id.clone();
    let first = control.request(first).await;
    assert!(first.ok, "{:?}", first.error);
    let first: MessageAccepted = serde_json::from_value(first.result.unwrap()).unwrap();
    let first_request = incoming(&mut requests).await;

    let second = send();
    let second_id = second.operation_id.clone();
    let second = control.request(second).await;
    assert!(second.ok, "{:?}", second.error);
    let second: MessageAccepted = serde_json::from_value(second.result.unwrap()).unwrap();
    assert_ne!(first_id, second_id);
    let expected = [
        (&first.message_id, &first_id),
        (&second.message_id, &second_id),
    ];
    for (node, operation_id) in expected {
        let get = command(
            &control,
            Command::HistoryRead(serde_json::from_value(json!({"node_id":node})).unwrap()),
        )
        .await;
        assert_eq!(
            get["provenance"]["client_operation_id"].as_str(),
            Some(operation_id.as_str())
        );
        assert!(get["text"].as_str().unwrap().contains("same saved request"));
    }
    let list =
        || Command::HistoryList(serde_json::from_value(json!({"thread_id":thread_id})).unwrap());
    let before = command(&control, list()).await;
    assert!(
        !before["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["node_id"].as_str() == Some(second.message_id.as_str()))
    );

    first_request
        .reply
        .send(final_answer("first complete"))
        .ok()
        .unwrap();
    let second_request = incoming(&mut requests).await;
    assert!(
        second_request
            .body
            .to_string()
            .contains("same saved request")
    );
    let window = Command::HistoryWindow(
        serde_json::from_value(json!({"thread_id":thread_id,"before":20,"items":true})).unwrap(),
    );
    for (projection, window_items) in [(list(), false), (window, true)] {
        let page = command(&control, projection).await;
        for (node, operation_id) in expected {
            let item = page["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["node_id"].as_str() == Some(node.as_str()))
                .unwrap();
            if window_items {
                assert_eq!(item["items"][0]["reason"], "source_budget");
            }
            assert_eq!(
                item["provenance"]["client_operation_id"].as_str(),
                Some(operation_id.as_str())
            );
        }
    }
    second_request
        .reply
        .send(final_answer("second complete"))
        .ok()
        .unwrap();
    close(control, owner, server).await;
}

async fn incoming(receiver: &mut mpsc::UnboundedReceiver<Incoming>) -> Incoming {
    crate::test_watchdog::watchdog("tests/runtime.rs: incoming", receiver.recv())
        .await
        .unwrap()
        .unwrap()
}
fn final_answer(text: &str) -> Reply {
    Reply::json(
        json!({"id":uuid::Uuid::new_v4().to_string(),"status":"completed","output":[{"id":uuid::Uuid::new_v4().to_string(),"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":text}]}]}),
    )
}
fn tool(command: &str, background: bool) -> Reply {
    Reply::json(
        json!({"id":"fixture-tool-response","status":"completed","output":[{"type":"function_call","id":"fixture-tool-item","call_id":"fixture-call","name":"shell","arguments":json!({"command":command,"background":background}).to_string()}]}),
    )
}
async fn runtime_events(
    control: &Arc<Control>,
    thread: &str,
    change_cursor: Option<String>,
) -> Value {
    let timeout_ms = if change_cursor.is_some() { 30_000 } else { 0 };
    command(
        control,
        Command::EventsWait(EventsWaitArgs {
            change_cursor,
            timeout_ms,
            thread_ids: vec![thread.into()],
            include_output: true,
            include_calls: false,
            include_text: false,
            include_reasoning_activity: false,
            history_thread_ids: Vec::new(),
            outputs_thread_ids: Vec::new(),
            execution_thread_id: None,
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
        }),
    )
    .await
}
#[derive(Clone)]
enum OutputSubject {
    Execution(String),
    Tool {
        run_id: String,
        call_id: &'static str,
    },
    Service(String),
}

async fn saved_output(
    control: &Arc<Control>,
    thread: &str,
    before: Value,
    subject: OutputSubject,
    prefix: &[u8],
) -> String {
    watchdog("exact shell publishes the complete saved prefix", async {
        let mut cursor = before["change_cursor"].as_str().unwrap().to_owned();
        loop {
            let saved = control.store.database.call({
                let subject = subject.clone();
                move |db| {
                    use rusqlite::OptionalExtension;
                    let execution: Option<String> = match subject {
                        OutputSubject::Execution(id) => Some(id),
                        OutputSubject::Tool { run_id, call_id } => db.query_row(
                            "SELECT s.id FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id WHERE s.owner_run_id=?1 AND c.call_id=?2",
                            rusqlite::params![run_id, call_id],
                            |row| row.get(0),
                        ).optional()?,
                        OutputSubject::Service(id) => db.query_row(
                            "SELECT id FROM shell_execution WHERE schedule_id=?1",
                            [id], |row| row.get(0),
                        ).optional()?,
                    };
                    let Some(id) = execution else { return Ok(None); };
                    let mut query = db.prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 AND stream='stdout' ORDER BY sequence")?;
                    let rows = query.query_map([&id], |row| row.get::<_, Vec<u8>>(0))?;
                    Ok(Some((id, rows.collect::<Result<Vec<_>, _>>()?.concat())))
                }
            }).await.unwrap();
            if let Some((id, bytes)) = saved {
                if bytes.starts_with(prefix) { return id; }
                assert!(prefix.starts_with(&bytes), "unexpected saved bytes from {id}: {bytes:?}");
            }
            let page = runtime_events(control, thread, Some(cursor)).await;
            assert_eq!(page["status"], "changed", "{page}");
            cursor = page["change_cursor"].as_str().unwrap().into();
        }
    }).await.unwrap()
}

async fn await_foreground_hold(control: &Arc<Control>, execution: &str) {
    let mut changes = control.subscribe();
    watchdog("exact shell commits its foreground hold", async {
        loop {
            let shell = command(
                control,
                Command::ShellGet(ExecutionTarget {
                    execution_id: execution.to_owned(),
                }),
            )
            .await;
            if shell["foreground"] == true {
                assert_eq!(shell["state"], "running", "{shell}");
                return;
            }
            match changes.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("runtime change stream: {error}"),
            }
        }
    })
    .await
    .unwrap();
}

async fn wait_saved(control: &Arc<Control>, condition: WaitCondition) -> Value {
    command(
        control,
        Command::Wait(WaitArgs {
            conditions: vec![condition],
            settlement_cursor: None,
            timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
        }),
    )
    .await
}
async fn expect_wait_state(
    control: &Arc<Control>,
    condition: WaitCondition,
    status: &str,
    wanted: &str,
) {
    let saved = wait_saved(control, condition).await;
    assert_eq!(saved["status"], status, "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], wanted,
        "{saved}"
    );
}

async fn await_turn_state(control: &Arc<Control>, id: &str, wanted: &str) {
    let mut changes = control.subscribe();
    let id = id.to_owned();
    let wanted = wanted.to_owned();
    let result = watchdog("saved runtime state", async {
        loop {
            let id = id.clone();
            let value = control
                .store
                .database
                .call(move |db| {
                    Ok(
                        db.query_row("SELECT state FROM turn WHERE id=?1", [id], |row| {
                            row.get::<_, String>(0)
                        })?,
                    )
                })
                .await
                .unwrap();
            if value == wanted {
                break;
            }
            match changes.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("runtime change stream: {error}"),
            }
        }
    })
    .await;
    if result.is_err() {
        let diagnostic = watchdog("saved runtime state diagnostics", control.store.database.call(|db| {
            let turns = db.prepare("SELECT id,state,generation FROM turn ORDER BY rowid")?
                .query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,i64>(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let shells = db.prepare("SELECT id,state,json_extract(shell_json,'$.spawned'),saved_sequence FROM shell_execution ORDER BY rowid")?
                .query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<bool>>(2)?,row.get::<_,i64>(3)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let waits = db.query_row("SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",[],|row|row.get::<_,i64>(0))?;
            Ok((turns,shells,waits))
        })).await;
        panic!("Turn {id} did not become {wanted}: {diagnostic:?}");
    }
}
async fn close(control: Arc<Control>, owner: DataOwner, server: JoinHandle<()>) {
    watchdog("runtime fixture shutdown", control.shutdown())
        .await
        .unwrap()
        .unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_history_keeps_the_identity_of_a_replied_cross_thread_ask() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let sender = start(&control).await;
    let first = incoming(&mut requests).await;
    let recipient = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: Some(sender.thread_id.clone()),
        }),
    )
    .await;
    let recipient = recipient["thread_id"].as_str().unwrap();
    let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    let question = "cold-history cross-thread fixture question";
    first
        .reply
        .send(tool(
            &format!("'{executable}' message ask --thread '{recipient}' --text '{question}'"),
            false,
        ))
        .ok()
        .unwrap();

    // The two Turns may reach the provider in either order. Hold the sender
    // while the recipient answers, so the next request gates the reply commit.
    let first = incoming(&mut requests).await;
    let second = incoming(&mut requests).await;
    let is_recipient = |request: &Incoming| {
        request.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "user")
            .filter_map(|item| item["content"].as_array())
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .any(|text| text.contains(question))
    };
    let (ask, sender_turn) = if is_recipient(&first) {
        (first, second)
    } else {
        (second, first)
    };
    assert!(is_recipient(&ask));
    let duties = command(
        &control,
        Command::MessageList(MessageListArgs {
            include_change_cursor: false,
            reply_state: None,
            owed_by_thread_id: Some(recipient.into()),
            asked_by_thread_id: Some(sender.thread_id.clone()),
            to: None,
            limit: 10,
            cursor: None,
        }),
    )
    .await;
    let id = duties["items"][0]["message_id"].as_str().unwrap();
    ask.reply
        .send(tool(
            &format!("'{executable}' message reply --message '{id}' --text 'fixture answer'"),
            false,
        ))
        .ok()
        .unwrap();
    let after_reply = incoming(&mut requests).await;
    let answer = command(
        &control,
        Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: id.into(),
        }),
    )
    .await;
    let reply_id = answer["reply"]["node_id"].as_str().unwrap();
    after_reply
        .reply
        .send(final_answer("recipient finished"))
        .ok()
        .unwrap();
    sender_turn
        .reply
        .send(final_answer("sender finished"))
        .ok()
        .unwrap();
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;

    let cold = shellboy::control::db::Store::new(
        shellboy::storage::DbWorker::open_with_manual_quiet(
            directory.path().join("data/shellboy.db"),
        )
        .await
        .unwrap(),
        Arc::new(shellboy::config::Config::default()),
        directory.path().into(),
        "fixture".into(),
    );
    let request = |command| {
        Request::new(
            format!(
                "{}:{}",
                cold.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            command,
        )
    };
    let window = cold.execute(request(serde_json::from_value(json!({
        "command":"history.window", "args":{"thread_id":recipient,"node_id":id,"items":true}
    })).unwrap()),None).await.unwrap().result;
    let row = window["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["node_id"] == id)
        .unwrap();
    let message = &row["provenance"]["message"];
    assert_eq!(message["expect_reply"], true);
    assert!(message.get("reply_state").is_none());
    assert!(message.get("reply_node_id").is_none());
    assert_eq!(row["provenance"]["sender"]["thread_id"], sender.thread_id);
    let saved = cold
        .execute(
            request(Command::MessageGet(MessageTarget {
                source_thread_id: None,
                message_id: row["node_id"].as_str().unwrap().into(),
            })),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(saved["reply"]["state"], "replied");
    assert_eq!(saved["reply"]["node_id"], reply_id);
    cold.database.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_read_keeps_target_raw_separate_from_message_send_and_observer_output() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let other_thread = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let accepted = start(&control).await;
    incoming(&mut requests)
        .await
        .reply
        .send(tool("printf SHELLBOY_BG_READ_V1", true))
        .ok()
        .unwrap();
    let continuation = incoming(&mut requests).await;
    let result = continuation.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    let result: Value = serde_json::from_str(result["output"].as_str().unwrap()).unwrap();
    let target = result["execution_id"].as_str().unwrap().to_owned();
    assert_eq!(result["command"], "printf SHELLBOY_BG_READ_V1");
    assert_eq!(result["thread_id"], accepted.thread_id);
    assert_eq!(result["run_id"], accepted.run_id.as_deref().unwrap());
    assert_eq!(result["turn_id"], accepted.turn_id.as_deref().unwrap());
    assert!(result["cwd"].as_str().unwrap().starts_with('/'));
    let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    // A second genuine model tool call observes the first one over IPC. Its stdout
    // includes a message receipt, while the target must retain only its own token.
    let script = format!(
        "test -n \"$SHELLBOY_SOCKET\" || exit 91\n\
         '{executable}' message send --thread '{}' --text 'unrelated receipt fixture'\n\
         '{executable}' wait --conditions-json '[{{\"type\":\"shell_ended\",\"execution_id\":\"{target}\"}}]' --timeout-ms 30000\n\
         '{executable}' shell get --execution '{target}'\n\
         '{executable}' shell read --execution '{target}' --encoding UTF-8 --limit-bytes 65536",
        other_thread["thread_id"].as_str().unwrap()
    );
    continuation.reply.send(Reply::json(json!({
        "id":"observer-response","status":"completed","output":[{
            "type":"function_call","id":"observer-item","call_id":"observer-call","name":"shell",
            "arguments":json!({"command":script,"background":false}).to_string()
        }]
    }))).ok().unwrap();
    let observed = loop {
        let request = incoming(&mut requests).await;
        let output = request.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| {
                item["type"] == "function_call_output" && item["call_id"] == "observer-call"
            });
        if let Some(output) = output {
            let result: Value = serde_json::from_str(output["output"].as_str().unwrap()).unwrap();
            request
                .reply
                .send(final_answer("observer checked"))
                .ok()
                .unwrap();
            break result;
        }
        request
            .reply
            .send(final_answer("unrelated message handled"))
            .ok()
            .unwrap();
    };
    let observer = observed["execution_id"].as_str().unwrap();
    assert_ne!(observer, target);
    let observer_details = command(
        &control,
        Command::ShellGet(ExecutionTarget {
            execution_id: observer.into(),
        }),
    )
    .await;
    assert_eq!(observer_details["command"], script);
    for field in ["cwd", "thread_id", "run_id", "turn_id"] {
        assert_eq!(observer_details[field], result[field], "{field}");
    }
    assert_eq!(observed["status"], "exited");
    let replies: Vec<Value> = observed["output"]
        .as_str()
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 4);
    for reply in &replies {
        assert_eq!(reply["ok"], true, "{reply}");
    }
    assert_eq!(replies[0]["result"]["delivery_status"], "accepted");
    assert_eq!(replies[1]["result"]["status"], "satisfied");
    assert_eq!(replies[2]["result"]["state"], "exited");
    assert_eq!(replies[2]["result"]["exit_code"], 0);
    for field in ["command", "cwd", "thread_id", "run_id", "turn_id"] {
        assert_eq!(replies[2]["result"][field], result[field], "{field}");
    }
    let read = &replies[3]["result"];
    assert_eq!(read["execution_id"], target);
    assert_eq!(read["text"], "SHELLBOY_BG_READ_V1");
    assert!(read.get("segments").is_none());
    assert_eq!(read["raw_bytes"], b"SHELLBOY_BG_READ_V1".len());
    assert_eq!(read["encoding"], "UTF-8");
    assert_eq!(read["decode_errors"], false);
    assert_eq!(read["output_complete"], true);
    let observer_read = command(
        &control,
        Command::ShellRead(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: observer.into(),
            cursor: None,
            encoding: Some("UTF-8".into()),
            limit_bytes: 65536,
        }),
    )
    .await;
    assert_eq!(observer_read["text"], observed["output"]);
    let sent_id = replies[0]["result"]["message_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let observer_id = observer.to_owned();
    control
        .store
        .database
        .call(move |db| {
            let raw = db
                .prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence")?
                .query_map([target], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .concat();
            assert_eq!(raw, b"SHELLBOY_BG_READ_V1");
            // Genuine inherited shell credentials crossed the local IPC boundary:
            // sender provenance and both read/wait runtime intents must omit them.
            for sql in [
                "SELECT count(*) FROM operation_receipt WHERE json_type(origin_json,'$.token') IS NOT NULL",
                "SELECT count(*) FROM receipt WHERE json_type(sender_json,'$.token') IS NOT NULL",
            ] {
                assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0))?, 0);
            }
            let sender = shellboy::control::db::message_details(db, &sent_id)?.sender;
            assert_eq!(sender.execution_id.as_deref(), Some(observer_id.as_str()));
            Ok(())
        })
        .await
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn omitted_shell_output_resumes_exactly_after_the_shown_head() {
    let (url, mut requests, server) = proxy().await;
    let (dir, owner, control) = runtime(&url).await;
    let text = format!("START{}END", "\u{65e5}\u{672c}\u{8a9e}".repeat(4000));
    let path = dir.path().join("output.txt");
    std::fs::write(&path, &text).unwrap();
    let accepted = start(&control).await;
    incoming(&mut requests)
        .await
        .reply
        .send(tool(&format!("cat '{}'", path.display()), false))
        .ok()
        .unwrap();
    let continuation = incoming(&mut requests).await;
    let result: Value = continuation.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .map(|item| serde_json::from_str(item["output"].as_str().unwrap()).unwrap())
        .unwrap();
    let execution = result["execution_id"].as_str().unwrap();
    let read = result["output_read"].as_str().unwrap();
    let cursor = read
        .strip_prefix(&format!(
            "shellboy shell read --execution {execution} --cursor "
        ))
        .unwrap();
    let output = result["output"].as_str().unwrap();
    assert!(output.len() <= control.store.config.limits.tool_excerpt_bytes as usize);
    assert!(output.ends_with("日本語END"));
    // The fixture uses a distinct alphabet at the cut, so the shared prefix
    // stops where displayed output ends without interpreting the notice.
    let head: String = text
        .chars()
        .zip(output.chars())
        .take_while(|(expected, shown)| expected == shown)
        .map(|(_, shown)| shown)
        .collect();
    assert!(head.starts_with("START日本語"));
    let read = command(
        &control,
        Command::ShellRead(ShellReadArgs {
            execution_id: execution.into(),
            expected_owner: None,
            tail: false,
            segments: false,
            cursor: Some(cursor.into()),
            encoding: None,
            limit_bytes: 65536,
        }),
    )
    .await;
    assert_eq!(format!("{head}{}", read["text"].as_str().unwrap()), text);
    continuation
        .reply
        .send(final_answer("read retained output"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accepted_message_proxy_shell_final_and_reopen_preserve_original() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    let first = incoming(&mut requests).await;
    assert_eq!(first.body["store"], false);
    assert!(first.body.to_string().contains("fixture instruction"));
    first
        .reply
        .send(tool("printf 'runtime fixture 日本語'", false))
        .ok()
        .unwrap();
    let second = incoming(&mut requests).await;
    let result = second.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    let result: Value = serde_json::from_str(result["output"].as_str().unwrap()).unwrap();
    let details = command(
        &control,
        Command::ShellGet(ExecutionTarget {
            execution_id: result["execution_id"].as_str().unwrap().into(),
        }),
    )
    .await;
    let started =
        chrono::DateTime::parse_from_rfc3339(details["started_at"].as_str().unwrap()).unwrap();
    let ended = chrono::DateTime::parse_from_rfc3339(result["ended_at"].as_str().unwrap()).unwrap();
    assert!(ended >= started);
    assert!(details["elapsed_ms"].as_u64().is_some());
    assert!(
        result["output"]
            .as_str()
            .unwrap()
            .contains("runtime fixture 日本語")
    );
    second
        .reply
        .send(final_answer("finished fixture"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    control
        .store
        .database
        .call(|db| {
            let raw: Vec<u8> = db
                .prepare("SELECT bytes FROM output_chunk ORDER BY sequence")?
                .query_map([], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .concat();
            assert_eq!(String::from_utf8(raw).unwrap(), "runtime fixture 日本語");
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM model_attempt WHERE state='completed'",
                    [],
                    |row| row.get::<_, i64>(0)
                )?,
                2
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM delivery WHERE state='pending'",
                    [],
                    |row| row.get::<_, i64>(0)
                )?,
                0,
                "foreground completion is consumed by its tool result"
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(requests.try_recv().is_err(), "no spurious completion Turn");
    close(control, owner, server).await;
    let reopened = shellboy::storage::DbWorker::open_with_manual_quiet(
        directory.path().join("data/shellboy.db"),
    )
    .await
    .unwrap();
    reopened
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM receipt WHERE state='applied'",
                    [],
                    |row| row.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    reopened.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ordinary_input_does_not_wake_foreground_and_stop_reaps_background_shell() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    let command_text = "printf ready; cat";
    let before = runtime_events(&control, &accepted.thread_id, None).await;
    incoming(&mut requests)
        .await
        .reply
        .send(Reply::json(json!({"id":"group","status":"completed","output":[{"type":"function_call","id":"first","call_id":"first-call","name":"shell","arguments":json!({"command":command_text,"stdin_open":true}).to_string()}]})))
        .ok()
        .unwrap();
    let shell = saved_output(
        &control,
        &accepted.thread_id,
        before,
        OutputSubject::Tool {
            run_id: accepted.run_id.clone().unwrap(),
            call_id: "first-call",
        },
        b"ready",
    )
    .await;
    await_foreground_hold(&control, &shell).await;
    let additional = crate::test_watchdog::watchdog(
        "tests/runtime.rs: ordinary_input_does_not_wake_foreground_and_stop_reaps_background_shell",
        command(
            &control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                human: false,
                resume_recovery: false,
                sender_label: None,
                thread_id: Some(accepted.thread_id.clone()),
                text: "while foreground waits".into(),
                deliver: Deliver::Next,
            }),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        additional["turn_id"],
        accepted.turn_id.as_ref().unwrap().as_str()
    );
    let message_id = additional["message_id"].as_str().unwrap();
    let held = command(
        &control,
        Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: message_id.into(),
        }),
    )
    .await;
    let execution = held["held_by"]["execution_id"]
        .as_str()
        .expect("ordinary input must remain held by the foreground shell");
    assert_eq!(held["held_by"]["kind"], "foreground_shell");
    assert!(requests.try_recv().is_err());
    command(
        &control,
        Command::ShellBackground(ExecutionTarget {
            execution_id: execution.into(),
        }),
    )
    .await;
    let second = incoming(&mut requests).await;
    assert!(second.body.to_string().contains("while foreground waits"));
    assert!(second.body.to_string().contains("shell_backgrounded"));
    let released = second.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    let released: Value = serde_json::from_str(released["output"].as_str().unwrap()).unwrap();
    assert_eq!(released["command"], command_text);
    assert_eq!(released["thread_id"], accepted.thread_id);
    assert_eq!(released["turn_id"], accepted.turn_id.as_deref().unwrap());
    second
        .reply
        .send(final_answer("background remains"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    let run_id = accepted.run_id.unwrap();
    command(
        &control,
        Command::RunStop(shellboy::protocol::RunStopTarget::exact(run_id.clone())),
    )
    .await;
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: run_id.clone(),
        },
        "satisfied",
        "stopped",
    )
    .await;
    control.store.database.call(|db|{
        assert_eq!(db.query_row("SELECT count(*) FROM shell_execution WHERE state IN ('starting','running','stopping')",[],|row|row.get::<_,i64>(0))?,0);
        Ok(())
    }).await.unwrap();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn incomplete_response_created_after_gc_roots_survives_sweep() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    let request = incoming(&mut requests).await;
    // Finish the initial maintenance pass, then hold the GC requester so the
    // deletion signal's maintenance pass cannot step this job concurrently
    // (#171: deletion now starts collection at once instead of on a timer).
    control
        .gc
        .collect(StorageCategory::History, chrono::Utc::now())
        .await
        .unwrap();
    let mut hold = control.gc.hold().await;
    let deleted = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let deleted_thread = deleted["thread_id"].as_str().unwrap().to_owned();
    let fixture_thread = deleted_thread.clone();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            shellboy::history::append_node(
                &tx,
                &fixture_thread,
                "unreachable",
                None,
                "message",
                &json!({"text":"collect me"}),
                "now",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: deleted_thread,
            descendants: false,
        }),
    )
    .await;
    let job = control
        .gc
        .start_history_with(&mut hold)
        .await
        .unwrap()
        .unwrap();
    loop {
        if control
            .gc
            .history_step_with(&mut hold, &job)
            .await
            .unwrap()
            .stage
            == "sweep"
        {
            break;
        }
    }
    let marked_revision = control
        .store
        .database
        .call({
            let job = job.clone();
            move |db| {
                Ok(
                    db.query_row("SELECT root_revision FROM gc_job WHERE id=?1", [job], |r| {
                        r.get::<_, i64>(0)
                    })?,
                )
            }
        })
        .await
        .unwrap();
    // The mock holds EOF until after Roots/Provenance, so this is not a timing race.
    request
        .reply
        .send(Reply::incomplete("audit partial after roots"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "recovery_wait",
        "recovery_wait",
    )
    .await;
    let before = control.store.database.call(|db| {
        Ok(db.query_row("SELECT id,payload_json,payload_revision,turn_id FROM node WHERE kind='incomplete_response'", [], |row| Ok((row.get::<_,String>(0)?, row.get::<_,String>(1)?, row.get::<_,i64>(2)?, row.get::<_,String>(3)?)))?)
    }).await.unwrap();
    let step = control.gc.history_step_with(&mut hold, &job).await.unwrap();
    assert!(
        !step.restarted,
        "bounded GC progress must survive new roots"
    );
    assert!(
        step.root_revision > marked_revision,
        "recover must still publish its newly rooted audit node"
    );
    loop {
        if control
            .gc
            .history_step_with(&mut hold, &job)
            .await
            .unwrap()
            .complete
        {
            break;
        }
    }
    drop(hold);
    control.store.database.call(move |db| {
        let after = db.query_row("SELECT id,payload_json,payload_revision,turn_id FROM node WHERE kind='incomplete_response'", [], |row| Ok((row.get::<_,String>(0)?, row.get::<_,Option<String>>(1)?, row.get::<_,i64>(2)?, row.get::<_,String>(3)?)))?;
        assert_eq!(after, (before.0, Some(before.1), before.2, before.3), "the original audit body and version must survive");
        let deleted: (Option<String>,String) = db.query_row("SELECT payload_json,deleted_reason FROM node WHERE id='unreachable'", [], |row| Ok((row.get(0)?,row.get(1)?)))?;
        assert_eq!(deleted, (None,"thread_deleted_unreachable".into()));
        let audit_on_path: i64 = db.query_row("SELECT COUNT(*) FROM thread_path WHERE node_id=?1", [&after.0], |row| row.get(0))?;
        assert_eq!(audit_on_path, 0, "preserving audit data must not select it for replay");
        Ok(())
    }).await.unwrap();
    close(control, owner, server).await;
}

fn foreground_pair() -> Reply {
    Reply::json(
        json!({"id":"foreground-pair","status":"completed","output":[
            {"type":"function_call","id":"pair-first","call_id":"pair-first-call","name":"shell","arguments":json!({"command":"printf FIRST","background":false}).to_string()},
            {"type":"function_call","id":"pair-second","call_id":"pair-second-call","name":"shell","arguments":json!({"command":"printf SECOND","background":false}).to_string()}
        ]}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn retry_executes_both_foreground_calls_without_a_spurious_interrupt() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    incoming(&mut requests)
        .await
        .reply
        .send(Reply::incomplete("retry fixture"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "recovery_wait",
        "recovery_wait",
    )
    .await;
    command(
        &control,
        Command::RunRetry(shellboy::protocol::RunRetryArgs::exact(
            accepted.run_id.clone().unwrap(),
        )),
    )
    .await;
    incoming(&mut requests)
        .await
        .reply
        .send(foreground_pair())
        .ok()
        .unwrap();
    let next = incoming(&mut requests).await;
    let results: Vec<Value> = next.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .map(|item| serde_json::from_str(item["output"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(results.len(), 2);
    for (result, output) in results.iter().zip(["FIRST", "SECOND"]) {
        assert_eq!(result["status"], "exited");
        assert_eq!(result["output"], output);
    }
    next.reply
        .send(final_answer("both calls complete"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn incomplete_attempt_is_preserved_retry_reuses_turn_instruction_snapshot_and_tools_do_not_repeat()
 {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    std::fs::write(
        directory.path().join("AGENTS.md"),
        "first fixed instruction",
    )
    .unwrap();
    let accepted = start(&control).await;
    let first = incoming(&mut requests).await;
    assert!(first.body.to_string().contains("first fixed instruction"));
    first.reply.send(tool("printf once", false)).ok().unwrap();
    let after_tool = incoming(&mut requests).await;
    after_tool
        .reply
        .send(Reply::incomplete("partial preserved answer"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "recovery_wait",
        "recovery_wait",
    )
    .await;
    std::fs::write(
        directory.path().join("AGENTS.md"),
        "changed instruction must wait for NEXT Turn",
    )
    .unwrap();
    command(
        &control,
        Command::RunRetry(shellboy::protocol::RunRetryArgs::exact(
            accepted.run_id.clone().unwrap(),
        )),
    )
    .await;
    let retry = incoming(&mut requests).await;
    assert!(retry.body.to_string().contains("first fixed instruction"));
    assert!(!retry.body.to_string().contains("changed instruction"));
    assert!(
        !retry.body.to_string().contains("partial preserved answer"),
        "incomplete text is audit-only"
    );
    retry
        .reply
        .send(final_answer("retry complete"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |row| row
                    .get::<_, i64>(0))?,
                1,
                "retry must not reexecute saved shell calls"
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM instruction_snapshot", [], |row| row
                    .get::<_, i64>(
                    0
                ))?,
                1
            );
            let saved: String = db.query_row(
                "SELECT payload_json FROM node WHERE kind='incomplete_response'",
                [],
                |row| row.get(0),
            )?;
            assert!(saved.contains("partial preserved answer"));
            Ok(())
        })
        .await
        .unwrap();
    let next = command(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            human: false,
            resume_recovery: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(accepted.thread_id.clone()),
            text: "next turn".into(),
        }),
    )
    .await;
    let next_request = incoming(&mut requests).await;
    assert!(
        next_request
            .body
            .to_string()
            .contains("changed instruction must wait for NEXT Turn")
    );
    let instructions: Vec<&Value> = next_request.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| {
            item["role"] == "developer"
                && item
                    .to_string()
                    .contains("changed instruction must wait for NEXT Turn")
        })
        .collect();
    assert_eq!(
        instructions.len(),
        1,
        "new instructions are loaded once at the new Turn"
    );
    next_request
        .reply
        .send(final_answer("next complete"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: next["run_id"].as_str().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_completion_before_answer_is_durable_and_reaches_a_model_boundary_once() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    incoming(&mut requests)
        .await
        .reply
        .send(tool("printf background-complete", true))
        .ok()
        .unwrap();
    let second = incoming(&mut requests).await;
    let has_event = |body: &Value| {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["role"] == "developer" && item.to_string().contains("shell_ended"))
    };
    let mut delivered = usize::from(has_event(&second.body));
    let run = accepted.run_id.clone().unwrap();
    let execution = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT s.id FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id WHERE s.owner_run_id=?1 AND c.call_id='fixture-call'",
                [run],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    let saved = wait_saved(
        &control,
        WaitCondition::ShellEnded {
            execution_id: execution,
        },
    )
    .await;
    assert_eq!(saved["status"], "satisfied", "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], "exited",
        "{saved}"
    );
    second
        .reply
        .send(final_answer("initial answer"))
        .ok()
        .unwrap();
    if delivered == 0 {
        let third = incoming(&mut requests).await;
        delivered += usize::from(has_event(&third.body));
        third
            .reply
            .send(final_answer("background observed"))
            .ok()
            .unwrap();
    }
    assert_eq!(delivered, 1);
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    assert!(
        requests.try_recv().is_err(),
        "completion event must not generate duplicate Turns"
    );
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn raw_save_failure_stops_admission_reaps_shell_and_reports_failed_shutdown() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let mut events = control.subscribe();
    let accepted = start(&control).await;
    let first = incoming(&mut requests).await;
    control.store.database.call(|db|{db.execute_batch("CREATE TRIGGER fixture_raw_save_failure BEFORE INSERT ON output_chunk BEGIN SELECT RAISE(ABORT,'fixture raw source save failure'); END;")?;Ok(())}).await.unwrap();
    first
        .reply
        .send(Reply::json(json!({"id":"fixture-tool-response","status":"completed","output":[{"type":"function_call","id":"fixture-tool-item","call_id":"fixture-call","name":"shell","arguments":json!({"command":"printf save-failure; cat","stdin_open":true}).to_string()}]})))
        .ok()
        .unwrap();
    watchdog("raw save failure observation", async {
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
    .unwrap();
    let reply = control
        .request(Request::new(
            format!(
                "{}:after-save-failure",
                control.store.operation_epoch.current()
            ),
            Command::ThreadList(ThreadListArgs::default()),
        ))
        .await;
    assert_eq!(reply.error.unwrap().code, ErrorCode::InvalidState);
    let shutdown = watchdog("failed-save owner shutdown", control.shutdown())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(
        shutdown.code,
        ErrorCode::SaveFailed,
        "normal and failed-save shutdown remain distinguishable"
    );
    let run = accepted.run_id.clone().unwrap();
    let attempts = owner.db.call(move |db| {
        // Shutdown has joined owned work and the admission gate is closed.
        let state: String = db.query_row("SELECT state FROM run WHERE id=?1", [&run], |row| row.get(0))?;
        assert_eq!(state, "stopped");
        Ok(db.query_row("SELECT count(*) FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE t.run_id=?1",[run],|row|row.get::<_,i64>(0))?)
    }).await.unwrap();
    assert_eq!(
        attempts, 1,
        "save failure must not create another model attempt"
    );
    assert!(
        requests.try_recv().is_err(),
        "after owned work drains, no additional model request may have been sent"
    );
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn binary_shell_output_survives_natural_exit() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime_with_io_and_drain_timeout(
        &url,
        "output_batch_bytes=32768\noutput_batch_ms=10\noutput_buffer_bytes=524288\n",
        1_000,
    )
    .await;
    let stdout: Vec<u8> = (0..1024 * 1024).map(|i| (i % 256) as u8).collect();
    let stderr: Vec<u8> = (0..1024 * 1024).map(|i| (255 - i % 256) as u8).collect();
    let out = directory.path().join("stdout.bin");
    let err = directory.path().join("stderr.bin");
    std::fs::write(&out, &stdout).unwrap();
    std::fs::write(&err, &stderr).unwrap();
    let accepted = start(&control).await;
    let request = incoming(&mut requests).await;
    let output_events = |change_cursor, timeout_ms| {
        command(
            &control,
            Command::EventsWait(EventsWaitArgs {
                change_cursor,
                thread_ids: vec![accepted.thread_id.clone()],
                timeout_ms,
                include_text: false,
                include_reasoning_activity: false,
                include_output: true,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                execution_thread_id: None,
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
        )
    };
    let baseline = output_events(None, 0).await;
    request
        .reply
        .send(Reply::json(json!({"id":"binary-output","status":"completed","output":[{
            "type":"function_call","id":"tool-item","call_id":"tool-call","name":"shell",
            "arguments":json!({"command":format!("cat '{}'; IFS= read -r release; cat '{}' >&2; cat >/dev/null",out.display(),err.display()),"stdin_open":true,"background":false}).to_string()
        }]})))
        .ok()
        .unwrap();
    let execution = watchdog("committed binary stdout", async {
        let mut cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        loop {
            let page = output_events(Some(cursor), 60_000).await;
            if let Some(marker) = page["output"]
                .as_array()
                .unwrap()
                .iter()
                .find(|marker| marker["thread_id"] == accepted.thread_id)
            {
                break marker["execution_id"].as_str().unwrap().to_owned();
            }
            cursor = page["change_cursor"].as_str().unwrap().to_owned();
        }
    })
    .await
    .unwrap();
    // The first batch is committed, but stderr cannot be emitted until release.
    // Assert control responds with the remaining output still pending.
    let probe = crate::test_watchdog::watchdog(
        "tests/runtime.rs: binary_shell_output_survives_natural_exit",
        command(
            &control,
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
        ),
    )
    .await
    .unwrap();
    assert!(
        probe["thread_id"].is_string(),
        "probe must return a created Thread: {probe}"
    );
    // Releasing stdin is the completion event; DB work above cannot race natural exit.
    command(
        &control,
        Command::ShellWrite(ShellWriteArgs {
            execution_id: execution.clone(),
            text: "release\n".into(),
            encoding: "UTF-8".into(),
        }),
    )
    .await;
    command(
        &control,
        Command::ShellEof(ExecutionTarget {
            execution_id: execution.clone(),
        }),
    )
    .await;
    let next = match crate::test_watchdog::watchdog(
        "tests/runtime.rs: binary_shell_output_survives_natural_exit",
        requests.recv(),
    )
    .await
    {
        Ok(Some(request)) => request,
        outcome => {
            let snapshot = control.store.database.call(|db| {
                let mut rows = Vec::new();
                for sql in [
                    "SELECT json_object('table','turn','id',id,'state',state,'reason',recovery_reason_json) FROM turn",
                    "SELECT json_object('table','shell','id',id,'state',state,'sequence',saved_sequence,'reason',end_reason) FROM shell_execution",
                    "SELECT json_object('table','raw','chunks',COUNT(*),'bytes',COALESCE(SUM(length(bytes)),0)) FROM output_chunk",
                    "SELECT json_object('table','group','id',id,'state',state) FROM tool_group",
                    "SELECT json_object('table','call','state',state,'execution',operation_id) FROM tool_call",
                    "SELECT json_object('table','result','status',status,'node',node_id) FROM tool_result",
                    "SELECT json_object('table','attempt','id',id,'state',state,'start',started_at,'end',ended_at) FROM model_attempt",
                    "SELECT json_object('table','pin','kind',resource_kind,'resource',resource_id) FROM runtime_pin",
                    "SELECT json_object('table','node','kind',kind,'bytes',payload_bytes) FROM node ORDER BY rowid DESC LIMIT 10",
                    "SELECT json_object('table','delivery','kind',e.kind,'state',d.state) FROM delivery d JOIN event e ON d.event_id=e.id",
                ] {
                    rows.extend(db.prepare(sql)?.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>,_>>()?);
                }
                Ok(rows)
            }).await;
            panic!(
                "missing post-shell model request: timeout={}, snapshot={snapshot:?}",
                outcome.is_err()
            );
        }
    };
    let result: Value = next.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .map(|item| serde_json::from_str(item["output"].as_str().unwrap()).unwrap())
        .unwrap();
    let (out, err) = control
        .store
        .database
        .call(move |db| {
            let mut query = db.prepare(
                "SELECT stream,bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence",
            )?;
            let mut rows = query.query([execution])?;
            let (mut out, mut err) = (Vec::new(), Vec::new());
            while let Some(row) = rows.next()? {
                let bytes: Vec<u8> = row.get(1)?;
                match row.get::<_, String>(0)?.as_str() {
                    "stdout" => out.extend(bytes),
                    "stderr" => err.extend(bytes),
                    stream => panic!("unexpected output stream: {stream}"),
                }
            }
            Ok((out, err))
        })
        .await
        .unwrap();
    assert_eq!(
        out.len(),
        stdout.len(),
        "stdout byte count; completion={result}"
    );
    assert!(
        out == stdout,
        "stdout including its final binary bytes; completion={result}"
    );
    assert_eq!(
        err.len(),
        stderr.len(),
        "stderr byte count; completion={result}"
    );
    assert!(
        err == stderr,
        "stderr including its final binary bytes; completion={result}"
    );
    assert_eq!(result["status"], "exited");
    assert_eq!(result["output_complete"], true);
    next.reply
        .send(final_answer("binary output complete"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shell_output_wait_wakes_after_commit_while_shell_and_model_remain_blocked() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    let gate = directory.path().join("output-gate");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&gate)
            .status()
            .unwrap()
            .success()
    );
    let shell_command = format!(
        "read -r release < '{}'; printf READY; read -r finish",
        gate.to_string_lossy().replace('\'', "'\\''")
    );
    start(&control).await;
    incoming(&mut requests).await.reply.send(Reply::json(json!({
        "id":"output-wait-response","status":"completed","output":[{
            "type":"function_call","id":"output-wait-item","call_id":"output-wait-call","name":"shell",
            "arguments":json!({"command":shell_command,"background":true,"stdin_open":true}).to_string()
        }]
    }))).ok().unwrap();
    // All model/tool transitions are past; hold the next HTTP response throughout
    // the observation so it cannot provide an unrelated change notification.
    let _continuation = incoming(&mut requests).await;
    let execution = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row("SELECT id FROM shell_execution", [], |row| {
                row.get::<_, String>(0)
            })?)
        })
        .await
        .unwrap();
    // Read directly through the production reader: an ordinary CLI runtime
    // request completion also wakes observers and would hide this missing wake.
    let reader = shellboy::control::output::ShellOutputReader::new(
        control.store.database.clone(),
        control.store.instance_id.clone(),
    );
    let empty = reader
        .read(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: execution.clone(),
            cursor: None,
            encoding: Some("UTF-8".into()),
            limit_bytes: 100,
        })
        .await
        .unwrap();
    assert_eq!(empty.raw_bytes, 0);
    let operation = format!("{}:output-wait", control.store.operation_epoch.current());
    let request = Request::new(
        operation.clone(),
        Command::Wait(WaitArgs {
            settlement_cursor: None,
            conditions: vec![WaitCondition::ShellOutput {
                execution_id: execution.clone(),
                cursor: empty.cursor,
            }],
            timeout_ms: 30_000,
        }),
    );
    let observer = control.clone();
    let mut waiting = tokio::spawn(async move { observer.request(request).await });
    crate::test_watchdog::watchdog("tests/runtime.rs: shell_output_wait_wakes_after_commit_while_shell_and_model_remain_blocked", async {
        loop {
            let key = format!("wait.pending.{operation}");
            let registered = control
                .store
                .database
                .call(move |db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)",
                        [key],
                        |row| row.get::<_, bool>(0),
                    )?)
                })
                .await
                .unwrap();
            if registered {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    // Release the FIFO from outside Control: neither a CLI completion nor shell
    // exit can wake the observer. The second read keeps the shell alive.
    tokio::task::spawn_blocking(move || std::fs::write(gate, b"release\n"))
        .await
        .unwrap()
        .unwrap();
    let observed = crate::test_watchdog::watchdog("tests/runtime.rs: shell_output_wait_wakes_after_commit_while_shell_and_model_remain_blocked", &mut waiting).await;
    waiting.abort();
    let saved = control
        .store
        .database
        .call(move |db| {
            let state: String = db.query_row(
                "SELECT state FROM shell_execution WHERE id=?1",
                [&execution],
                |row| row.get(0),
            )?;
            let raw = db
                .prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence")?
                .query_map([execution], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .concat();
            Ok((state, raw))
        })
        .await
        .unwrap();
    close(control, owner, server).await;
    assert_eq!(saved, ("running".into(), b"READY".to_vec()));
    let response = observed
        .expect("saved output must wake wait before its 30-second deadline")
        .unwrap();
    assert!(response.ok, "{:?}", response.error);
    assert_eq!(response.result.unwrap()["status"], "satisfied");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stdin_operation_retransmission_writes_once_and_wait_any_observes_completion() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    let first = incoming(&mut requests).await;
    first.reply.send(Reply::json(json!({"id":"stdin-response","status":"completed","output":[{"type":"function_call","id":"stdin-item","call_id":"stdin-call","name":"shell","arguments":json!({"command":"cat","background":true,"stdin_open":true}).to_string()}]}))).ok().unwrap();
    let second = incoming(&mut requests).await;
    let run = accepted.run_id.clone().unwrap();
    let execution = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT s.id FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id WHERE s.owner_run_id=?1 AND c.call_id='stdin-call' AND s.state='running'",
                [run],
                |row| row.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    let write = Request::new(
        format!("{}:write-once", control.store.operation_epoch.current()),
        Command::ShellWrite(ShellWriteArgs {
            execution_id: execution.clone(),
            text: "once\n".into(),
            encoding: "UTF-8".into(),
        }),
    );
    let (a, b) = tokio::join!(control.request(write.clone()), control.request(write));
    assert!(a.ok && b.ok);
    assert_eq!(a.result, b.result);
    command(
        &control,
        Command::ShellEof(ExecutionTarget {
            execution_id: execution.clone(),
        }),
    )
    .await;
    let waited = command(
        &control,
        Command::Wait(WaitArgs {
            settlement_cursor: None,
            conditions: vec![WaitCondition::ShellEnded {
                execution_id: execution.clone(),
            }],
            timeout_ms: 5000,
        }),
    )
    .await;
    assert_eq!(waited["status"], "satisfied");
    let execution_copy = execution.clone();
    control
        .store
        .database
        .call(move |db| {
            let raw = db
                .prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence")?
                .query_map([execution_copy], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .concat();
            assert_eq!(raw, b"once\n");
            Ok(())
        })
        .await
        .unwrap();
    let event_in_second = second.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["role"] == "developer" && item.to_string().contains("shell_ended"));
    second
        .reply
        .send(final_answer("stdin observed"))
        .ok()
        .unwrap();
    if !event_in_second {
        incoming(&mut requests)
            .await
            .reply
            .send(final_answer("completion observed"))
            .ok()
            .unwrap();
    }
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    let completed = command(
        &control,
        Command::Wait(WaitArgs {
            settlement_cursor: None,
            conditions: vec![
                WaitCondition::TurnCompleted {
                    turn_id: accepted.turn_id.unwrap(),
                },
                WaitCondition::RunEnded {
                    run_id: accepted.run_id.unwrap(),
                },
            ],
            timeout_ms: 0,
        }),
    )
    .await;
    assert_eq!(completed["matched"].as_array().unwrap().len(), 2);
    // A fresh EOF against closed stdin is rejected, including after the
    // live handle retires. Replaying the same operation returns its receipt.
    let repeat = Request::new(
        format!("{}:terminal-eof", control.store.operation_epoch.current()),
        Command::ShellEof(ExecutionTarget {
            execution_id: execution.clone(),
        }),
    );
    let first = control.request(repeat.clone()).await;
    assert!(!first.ok);
    assert_eq!(first.error.as_ref().unwrap().code, ErrorCode::InvalidState);
    assert!(
        first
            .error
            .as_ref()
            .unwrap()
            .message
            .contains("stdin_open: true")
    );
    assert_eq!(control.request(repeat).await, first);
    let fresh = control
        .request(Request::new(
            format!(
                "{}:fresh-terminal-eof",
                control.store.operation_epoch.current()
            ),
            Command::ShellEof(ExecutionTarget {
                execution_id: execution.clone(),
            }),
        ))
        .await;
    assert_eq!(fresh.error.unwrap().code, ErrorCode::InvalidState);
    let late_write = control
        .request(Request::new(
            format!("{}:terminal-write", control.store.operation_epoch.current()),
            Command::ShellWrite(ShellWriteArgs {
                execution_id: execution.clone(),
                text: "late".into(),
                encoding: "UTF-8".into(),
            }),
        ))
        .await;
    assert_eq!(late_write.error.unwrap().code, ErrorCode::InvalidState);
    let missing = control
        .request(Request::new(
            format!("{}:unknown-eof", control.store.operation_epoch.current()),
            Command::ShellEof(ExecutionTarget {
                execution_id: "unknown-execution".into(),
            }),
        ))
        .await;
    assert_eq!(missing.error.unwrap().code, ErrorCode::TargetUnavailable);
    control
        .store
        .database
        .call(move |db| {
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            let raw = db
                .prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence")?
                .query_map([execution], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .concat();
            assert_eq!(raw, b"once\n");
            Ok(())
        })
        .await
        .unwrap();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_shell_cli_may_write_and_stop_an_independent_runs_shell_and_run() {
    async fn snapshot(
        control: &Control,
        execution: &str,
    ) -> (String, String, i64, Vec<u8>, String) {
        let execution = execution.to_owned();
        control.store.database.call(move |db| {
            let (state, stdin, sequence, run) = db.query_row(
                "SELECT s.state,s.stdin_state,s.saved_sequence,r.state FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE s.id=?1",
                [&execution], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
            let raw = db.prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 ORDER BY sequence")?
                .query_map([execution], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?.concat();
            Ok((state, stdin, sequence, raw, run))
        }).await.unwrap()
    }
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let victim = start(&control).await;
    incoming(&mut requests)
        .await
        .reply
        .send(Reply::json(json!({
            "id":"victim-response","status":"completed","output":[{
                "type":"function_call","id":"victim-item","call_id":"victim-call","name":"shell",
                "arguments":json!({"command":"cat","background":true,"stdin_open":true}).to_string()
            }]
        })))
        .ok()
        .unwrap();
    // Hold the victim's HTTP continuation while another independent Run executes real CLI calls.
    let victim_continuation = incoming(&mut requests).await;
    let victim_run = victim.run_id.unwrap();
    let execution = control
        .store
        .database
        .call({
            let run = victim_run.clone();
            move |db| {
                Ok(db.query_row(
                    "SELECT s.id FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id WHERE s.owner_run_id=?1 AND c.call_id='victim-call' AND s.state='running'",
                    [run],
                    |row| row.get::<_, String>(0),
                )?)
            }
        })
        .await
        .unwrap();
    let output_before = runtime_events(&control, &victim.thread_id, None).await;
    command(
        &control,
        Command::ShellWrite(ShellWriteArgs {
            execution_id: execution.clone(),
            text: "baseline\n".into(),
            encoding: "UTF-8".into(),
        }),
    )
    .await;
    saved_output(
        &control,
        &victim.thread_id,
        output_before,
        OutputSubject::Execution(execution.clone()),
        b"baseline\n",
    )
    .await;
    let before = snapshot(&control, &execution).await;
    assert_eq!(before.3, b"baseline\n");
    assert_eq!(before.0, "running");
    assert_eq!(before.4, "live");

    let attacker = start(&control).await;
    let attacker_request = incoming(&mut requests).await;
    control
        .store
        .database
        .call({
            let victim = victim_run.clone();
            let attacker = attacker.run_id.clone().unwrap();
            move |db| {
                let independent: i64 = db.query_row(
                    "SELECT count(*) FROM run WHERE id IN (?1,?2)",
                    [victim, attacker],
                    |row| row.get(0),
                )?;
                assert_eq!(independent, 2);
                Ok(())
            }
        })
        .await
        .unwrap();
    let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    // Each command gets the genuine shell-issued Origin through inherited environment + IPC.
    // There is no ownership boundary (#256): a non-owner may write to and stop another Run.
    let script = format!(
        "'{executable}' shell write --execution '{execution}' --text 'from-other-run\n'\n\
         '{executable}' run stop --run '{victim_run}'"
    );
    attacker_request
        .reply
        .send(tool(&script, false))
        .ok()
        .unwrap();
    let continuation = incoming(&mut requests).await;
    let output = continuation.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    let output: Value = serde_json::from_str(output["output"].as_str().unwrap()).unwrap();
    let results: Vec<Value> = output["output"]
        .as_str()
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(results.len(), 2);
    for result in results {
        assert_eq!(result["ok"], true, "{result}");
    }
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: victim_run.clone(),
        },
        "satisfied",
        "stopped",
    )
    .await;
    continuation
        .reply
        .send(final_answer("ownership boundary observed"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: attacker.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    command(
        &control,
        Command::RunStop(shellboy::protocol::RunStopTarget::exact(victim_run.clone())),
    )
    .await;
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: victim_run.clone(),
        },
        "satisfied",
        "stopped",
    )
    .await;
    drop(victim_continuation);
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_shell_cli_starts_independent_child_without_parent_retention_or_lifecycle_notices() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let parent = start(&control).await;
    let parent_request = incoming(&mut requests).await;
    let child = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: Some(parent.thread_id.clone()),
        }),
    )
    .await;
    let child_id = child["thread_id"].as_str().unwrap().to_owned();
    let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    parent_request
        .reply
        .send(tool(
            &format!("'{executable}' message send --thread '{child_id}' --text 'child fixture'"),
            false,
        ))
        .ok()
        .unwrap();
    let is_child = |body: &Value| {
        body["input"].as_array().unwrap().iter().any(|item| {
            item["role"] == "developer" && item.to_string().contains(&format!("thread={child_id}"))
        })
    };
    let mut child_request = None;
    let mut parent_continuation = None;
    for _ in 0..2 {
        let request = incoming(&mut requests).await;
        if is_child(&request.body) {
            child_request = Some(request);
        } else {
            parent_continuation = Some(request);
        }
    }
    parent_continuation
        .unwrap()
        .reply
        .send(final_answer("child is still running"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: parent.turn_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: parent.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    let child_query = child_id.clone();
    let child_run: String = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT id FROM run WHERE thread_id=?1 AND state='live'",
                [child_query],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    child_request
        .unwrap()
        .reply
        .send(final_answer("child final answer"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: child_run.clone(),
        },
        "satisfied",
        "completed",
    )
    .await;
    assert!(
        requests.try_recv().is_err(),
        "child completion must not synthesize a parent request"
    );
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_shell_cli_backgrounds_only_the_execution_named_by_the_message_hold() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let recipient = start(&control).await;
    let call = |id: &str, script: &str| {
        json!({
            "type":"function_call","id":id,"call_id":id,"name":"shell",
            "arguments":json!({"command":script,"stdin_open":true}).to_string()
        })
    };
    incoming(&mut requests).await.reply.send(Reply::json(json!({
        "id":"target-group","status":"completed","output":[call("target", "cat"),call("later", "printf must-not-run")]
    }))).ok().unwrap();
    let sender = start(&control).await;
    let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    let script = format!(
        "IFS= read -r target && '{executable}' shell background --execution \"$target\"; cat"
    );
    incoming(&mut requests)
        .await
        .reply
        .send(Reply::json(json!({
            "id":"sender-group","status":"completed","output":[call("intervention", &script)]
        })))
        .ok()
        .unwrap();

    async fn queue(control: &Arc<Control>, thread: &str, text: &str) -> String {
        command(
            control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread.to_owned()),
                text: text.to_owned(),
            }),
        )
        .await["message_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    async fn message(control: &Arc<Control>, id: &str) -> Value {
        command(
            control,
            Command::MessageGet(shellboy::protocol::MessageTarget {
                source_thread_id: None,
                message_id: id.to_owned(),
            }),
        )
        .await
    }
    async fn blocker(control: &Arc<Control>, id: &str) -> String {
        let mut changes = control.subscribe();
        watchdog("message is held by a live foreground execution", async {
            loop {
                let detail = message(control, id).await;
                if detail["held_by"]["kind"] == "foreground_shell" {
                    break detail["held_by"]["execution_id"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                }
                match changes.recv().await {
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(error) => panic!("runtime change stream: {error}"),
                }
            }
        })
        .await
        .unwrap()
    }
    let pending = queue(
        &control,
        &recipient.thread_id,
        "exact background fixture instruction",
    )
    .await;
    let other_pending = queue(
        &control,
        &sender.thread_id,
        "unrelated foreground instruction",
    )
    .await;
    let target = blocker(&control, &pending).await;
    let other = blocker(&control, &other_pending).await;
    assert_ne!(target, other);
    async fn assert_foreground(
        control: &Arc<Control>,
        thread: &str,
        execution: &str,
        expected: bool,
    ) {
        let get = command(
            control,
            Command::ShellGet(ExecutionTarget {
                execution_id: execution.into(),
            }),
        )
        .await;
        assert_eq!(get["state"], "running");
        assert_eq!(get["foreground"], expected);
        for scope in [Some(thread), None] {
            let list = command(
                control,
                Command::ShellList(
                    serde_json::from_value(json!({"thread_id":scope,"state":"running"})).unwrap(),
                ),
            )
            .await;
            let row = list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["execution_id"] == execution)
                .unwrap();
            assert_eq!(row["foreground"], expected);
        }
    }
    assert_foreground(&control, &recipient.thread_id, &target, true).await;
    assert_foreground(&control, &sender.thread_id, &other, true).await;
    // The real CLI receives the sender's shell-issued Origin through IPC.
    command(
        &control,
        Command::ShellWrite(ShellWriteArgs {
            execution_id: other.clone(),
            text: format!("{target}\n"),
            encoding: "UTF-8".into(),
        }),
    )
    .await;
    let next = incoming(&mut requests).await;
    let input = next.body["input"].as_array().unwrap();
    let result = |id: &str| -> Value {
        let item = input
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
            .unwrap();
        serde_json::from_str(item["output"].as_str().unwrap()).unwrap()
    };
    let released = result("target");
    assert_eq!(released["execution_id"], target);
    assert_eq!(released["thread_id"], recipient.thread_id);
    assert_eq!(released["run_id"], recipient.run_id.as_deref().unwrap());
    assert_eq!(released["turn_id"], recipient.turn_id.as_deref().unwrap());
    assert_eq!(released["status"], "running");
    assert_eq!(released["reason"], "shell_backgrounded");
    assert_eq!(released["cancel_remaining_calls"], true);
    let later = result("later");
    assert_eq!(later["status"], "cancelled");
    assert_eq!(later["executed"], false);
    assert_eq!(
        later["reason"],
        "previous_wait_released_by_shell_background"
    );
    assert_eq!(later["prerequisite"]["execution_id"], target);
    assert!(
        next.body["input"]
            .to_string()
            .contains("exact background fixture instruction")
    );
    assert_eq!(
        message(&control, &other_pending).await["held_by"],
        json!({"kind":"foreground_shell","execution_id":other})
    );
    assert_eq!(
        command(
            &control,
            Command::ShellGet(ExecutionTarget {
                execution_id: target.clone()
            })
        )
        .await["state"],
        "running"
    );
    assert_foreground(&control, &recipient.thread_id, &target, false).await;
    assert_foreground(&control, &sender.thread_id, &other, true).await;
    let stale = control
        .request(Request::new(
            format!("{}:old-foreground", control.store.operation_epoch.current()),
            Command::ShellBackground(ExecutionTarget {
                execution_id: target,
            }),
        ))
        .await
        .error
        .unwrap();
    assert_eq!(stale.code, ErrorCode::InvalidState);
    assert_eq!(
        message(&control, &other_pending).await["held_by"]["execution_id"],
        other
    );
    next.reply
        .send(final_answer("target resumed"))
        .ok()
        .unwrap();
    // Durable application follows adoption of the model response, not request dispatch.
    let delivered = command(
        &control,
        Command::Wait(WaitArgs {
            conditions: vec![WaitCondition::MessageDelivered {
                message_id: pending.clone(),
            }],
            timeout_ms: 30_000,
            settlement_cursor: None,
        }),
    )
    .await;
    assert_eq!(
        delivered["matched"],
        json!([{"type":"message_delivered","message_id":pending}])
    );
    assert_eq!(
        message(&control, &pending).await["delivery_status"],
        "applied"
    );
    local.shutdown().await.unwrap();
    serving.await.unwrap();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_keeps_the_first_shell_alive_and_cancels_remaining_calls_with_notice() {
    assert_background_notice(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_of_a_single_shell_notifies_ui_and_model_without_cancelled_calls() {
    assert_background_notice(false).await;
}

async fn assert_background_notice(has_remaining_call: bool) {
    let (url, mut requests, proxy_server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let mut events = control.subscribe();
    let (rpc_send, rpc_receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, rpc_send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(rpc_receive));
    let (actions, actions_receive) = mpsc::channel(16);
    let (updates, updates_receive) = std::sync::mpsc::sync_channel(128);
    let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
        owner,
        control.clone(),
        local,
        _directory.path().into(),
        actions_receive,
        updates,
    )
    .await;
    let accepted = start(&control).await;
    // Send admission is not the saved prompt cut. Hold the provider response
    // after the driver has committed its input, then select that saved cut.
    let first = incoming(&mut requests).await;
    let mut ui = shellboy_tui::ui::UiState::<shellboy::tui_terminal::Native>::new(
        &control.store.config,
        _directory.path().into(),
    );
    for action in ui.select_thread(accepted.thread_id.clone()) {
        actions.send(action).await.unwrap();
    }
    let generation = ui.view().generation;
    crate::test_watchdog::receive_until(
        "selected saved prompt installed before background notice",
        &updates_receive,
        crate::test_watchdog::WATCHDOG,
        |update| {
            ui.apply(update);
            let view = ui.view();
            (view.thread_id.as_deref() == Some(accepted.thread_id.as_str())
                && view.generation == generation
                && view
                    .nodes()
                    .iter()
                    .rev()
                    // The first provider request can append saved context after the prompt.
                    .find(|node| node.role == "user")
                    .is_some_and(|node| node.node_id == accepted.message_id))
            .then_some(())
        },
    )
    .await;
    let mut calls = vec![
        json!({"type":"function_call","id":"first","call_id":"first-call","name":"shell","arguments":json!({"command":"cat","background":false,"stdin_open":true}).to_string()}),
        json!({"type":"function_call","id":"second","call_id":"second-call","name":"shell","arguments":json!({"command":"printf must-not-run","background":false}).to_string()}),
    ];
    if !has_remaining_call {
        calls.pop();
    }
    first
        .reply
        .send(Reply::json(
            json!({"id":"group","status":"completed","output":calls}),
        ))
        .ok()
        .unwrap();
    let execution_id = watchdog("committed foreground shell admission", async {
        loop {
            if matches!(events.recv().await.unwrap(), shellboy::control::EngineEvent::Changed { thread_id, .. } if thread_id == accepted.thread_id) {
                let running = command(
                    &control,
                    Command::ShellList(serde_json::from_value(json!({"thread_id":accepted.thread_id,"state":"running"})).unwrap()),
                ).await;
                if let Some(shell) = running["items"].as_array().unwrap().iter().find(|shell| shell["foreground"] == true) {
                    break shell["execution_id"].as_str().unwrap().to_owned();
                }
            }
        }
    }).await.unwrap();
    command(
        &control,
        Command::ShellBackground(ExecutionTarget {
            execution_id: execution_id.clone(),
        }),
    )
    .await;
    let next = incoming(&mut requests).await;
    let results: Vec<Value> = next.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .map(|item| serde_json::from_str(item["output"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(
        next.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "user")
            .count(),
        1,
        "commentless backgrounding must not fabricate a user message"
    );
    let cancelled_count = usize::from(has_remaining_call);
    assert_eq!(results.len(), 1 + cancelled_count);
    assert_eq!(results[0]["reason"], "shell_backgrounded");
    assert_eq!(results[0]["execution_id"], execution_id);
    if has_remaining_call {
        assert_eq!(results[1]["status"], "cancelled");
    }
    let shell = command(
        &control,
        Command::ShellGet(ExecutionTarget {
            execution_id: execution_id.clone(),
        }),
    )
    .await;
    assert_eq!(shell["state"], "running");
    assert_eq!(shell["foreground"], false);
    // This next model boundary is reached only after all group results and
    // the completion notice were published. No sleep can turn absence into success.
    let mut notices = 0;
    while let Ok(event) = events.try_recv() {
        if let shellboy::control::EngineEvent::Notice {
            thread_id,
            foreground_release,
            cancelled_calls,
        } = event
        {
            assert_eq!(thread_id, accepted.thread_id);
            assert_eq!(cancelled_calls, cancelled_count);
            assert_eq!(
                foreground_release,
                Some((
                    results[0]["execution_id"].as_str().unwrap().to_owned(),
                    shellboy::control::ForegroundRelease::Background
                ))
            );
            notices += 1;
        }
    }
    assert_eq!(
        notices, 1,
        "background release must notify even without later calls"
    );
    assert_eq!(
        control.store.config.ui.language,
        shellboy::shared::startup::UiLanguage::En
    );
    let notice_call = if has_remaining_call {
        "second-call"
    } else {
        "first-call"
    };
    crate::test_watchdog::receive_until(
        "saved Background result notice",
        &updates_receive,
        crate::test_watchdog::WATCHDOG,
        |update| {
            ui.apply(update);
            ui.view()
                .nodes()
                .iter()
                .flat_map(|node| &node.presentation.blocks)
                .any(|block| {
                    block.kind == shellboy_tui::presentation::BlockKind::ToolResult
                        && block.tool.as_ref().is_some_and(|tool| {
                            tool.call_id == notice_call
                                && ui.view().status
                                    == shellboy_tui::presentation::messages::tool_heading(
                                        tool,
                                        false,
                                        shellboy::shared::startup::UiLanguage::En,
                                    )
                        })
                })
                .then_some(())
        },
    )
    .await;
    next.reply
        .send(final_answer("background running"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: accepted.turn_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    command(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            agent_session_reset: false,
            auto_compact_target_percent: None,
            summary_max_chars: None,
            max_tokens: None,
            spill: None,
            auto_compact_at: None,
            agents: None,
            title: None,
            thread_id: Some(accepted.thread_id.clone()),
            cwd: None,
            connection: None,
            model: None,
            effort: Some("low".into()),
            parent_thread_id: None,
        })),
    )
    .await;
    assert!(
        requests.try_recv().is_err(),
        "settings must not wake background-only waiting"
    );
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM turn", [], |r| r.get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    actions
        .send(UiAction::Cancel {
            thread_id: accepted.thread_id.clone(),
        })
        .await
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: accepted.run_id.as_deref().unwrap().into(),
        },
        "satisfied",
        "stopped",
    )
    .await;
    let stopped = crate::test_watchdog::receive_until(
        "UI publishes saved interruption",
        &updates_receive,
        crate::test_watchdog::WATCHDOG,
        |update| match update {
            UiUpdate::Progress {
                ref thread_id,
                ref state,
                ..
            } if thread_id == &accepted.thread_id
                && *state == shellboy_protocol::activity::ActivityPhase::Stopped =>
            {
                Some(update)
            }
            _ => None,
        },
    )
    .await;
    ui.apply(stopped);
    assert_eq!(
        ui.view().state,
        shellboy_protocol::activity::ActivityPhase::Stopped
    );
    actions.send(UiAction::Quit).await.unwrap();
    crate::test_watchdog::watchdog("tests/runtime.rs: assert_background_notice", bridge)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    attached.shutdown().await;
    crate::test_watchdog::watchdog("tests/runtime.rs: assert_background_notice", serving)
        .await
        .unwrap()
        .unwrap();
    proxy_server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_attachment_and_deleted_draft_targets_leave_other_work_alive() {
    let (url, mut requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let accepted = start(&control).await;
    let first = incoming(&mut requests).await;
    first
        .reply
        .send(tool("tail -f /dev/null", true))
        .ok()
        .unwrap();
    // The next model request proves that the background shell has been admitted.
    let next = incoming(&mut requests).await;
    let execution: String = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row(
                "SELECT id FROM shell_execution WHERE state='running'",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    let response = control
        .request(Request::new(
            format!(
                "{}:missing-attachment-target",
                control.store.operation_epoch.current()
            ),
            Command::AttachmentAdd(AttachmentAddArgs {
                thread_id: Some("typo-thread".into()),
                paths: vec!["fixture.txt".into()],
                kind: AttachmentKind::File,
            }),
        ))
        .await;
    assert_eq!(response.error.unwrap().code, ErrorCode::ThreadNotFound);
    let cli = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--data-dir")
        .arg(&owner.loaded.data_dir)
        .args([
            "attachment",
            "add",
            "--thread",
            "typo-thread",
            "--path",
            "fixture.txt",
            "--kind",
            "file",
        ])
        .output()
        .await
        .unwrap();
    assert!(!cli.status.success());
    let reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(reply["error"]["code"], "not_found");
    let args = ThreadCreateArgs {
        agents: None,
        connection: None,
        cwd: None,
        model: None,
        effort: None,
        parent_thread_id: None,
    };
    let target = command(&control, Command::ThreadCreate(args.clone())).await;
    let target = target["thread_id"].as_str().unwrap().to_owned();
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: target.clone(),
            descendants: false,
        }),
    )
    .await;
    let error = control
        .send_draft(
            format!(
                "{}:deleted-draft-target",
                control.store.operation_epoch.current()
            ),
            args,
            Some(target.clone()),
            "retained draft".into(),
            vec![],
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ThreadNotFound);
    let error = control
        .edit_request(
            format!(
                "{}:deleted-edit-target",
                control.store.operation_epoch.current()
            ),
            target,
            "old-node".into(),
            "retained edit".into(),
            vec![],
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ThreadNotFound);
    let shell = command(
        &control,
        Command::ShellGet(ExecutionTarget {
            execution_id: execution,
        }),
    )
    .await;
    assert_eq!(shell["state"], "running");
    let run = command(
        &control,
        Command::RunGet(RunTarget {
            run_id: accepted.run_id.unwrap(),
        }),
    )
    .await;
    assert_eq!(run["state"], "live");
    command(&control, Command::ThreadList(ThreadListArgs::default())).await;
    next.reply.send(final_answer("still alive")).ok().unwrap();
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn graceful_shutdown_captures_real_shell_wait_once_and_replays_context_after_gc_restart() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    let before = runtime_events(&control, &accepted.thread_id, None).await;
    incoming(&mut requests)
        .await
        .reply
        .send(Reply::json(json!({"id":"shutdown-shell-response","status":"completed","output":[{"type":"function_call","call_id":"shutdown-shell","name":"shell","arguments":json!({"command":"printf SHUTDOWN_READY; read -r finish","background":false,"stdin_open":true}).to_string()}]})))
        .ok()
        .unwrap();
    let execution = saved_output(
        &control,
        &accepted.thread_id,
        before,
        OutputSubject::Tool {
            run_id: accepted.run_id.clone().unwrap(),
            call_id: "shutdown-shell",
        },
        b"SHUTDOWN_READY",
    )
    .await;
    await_foreground_hold(&control, &execution).await;
    let operation = format!(
        "{}:graceful-real-wait",
        control.store.operation_epoch.current()
    );
    let wait = tokio::spawn({
        let control = control.clone();
        let execution = execution.clone();
        let operation = operation.clone();
        async move {
            control
                .request(Request::new(
                    operation,
                    Command::Wait(WaitArgs {
                        settlement_cursor: None,
                        conditions: vec![WaitCondition::ShellEnded {
                            execution_id: execution,
                        }],
                        timeout_ms: 30_000,
                    }),
                ))
                .await
        }
    });
    let registered = crate::test_watchdog::watchdog("tests/runtime.rs: graceful_shutdown_captures_real_shell_wait_once_and_replays_context_after_gc_restart", async {
        loop {
            let key = format!("wait.pending.{operation}");
            if control
                .store
                .database
                .call(move |db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)",
                        [key],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .await
                .unwrap()
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    if registered.is_err() {
        if wait.is_finished() {
            panic!("wait ended before registration: {:?}", wait.await.unwrap());
        }
        panic!("wait did not register before shutdown");
    }
    let old_root = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row(
                "SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    let (first, second) = tokio::join!(control.prepare_shutdown(), control.prepare_shutdown());
    first.unwrap();
    second.unwrap();
    crate::test_watchdog::watchdog("tests/runtime.rs: graceful_shutdown_captures_real_shell_wait_once_and_replays_context_after_gc_restart", control.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(wait.await.unwrap().ok);
    let target = accepted.thread_id.clone();
    let run = accepted.run_id.clone().unwrap();
    let op = operation.clone();
    let saved_execution = execution.clone();
    let snapshot_nodes=control.store.database.call(move|db|{
        let root:i64=db.query_row("SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'",[],|r|r.get(0))?;assert!(root>old_root);
        assert_eq!(db.query_row("SELECT stop_reason FROM run WHERE id=?1",[run],|r|r.get::<_,String>(0))?,"app_shutdown");
        let body:String=db.query_row("SELECT payload_ref_json FROM event WHERE kind='context_changed' AND json_extract(payload_ref_json,'$.change.reason')='app_shutdown' AND target_thread_id=?1",[target],|r|r.get(0))?;
        let snapshot:Value=serde_json::from_str(&body).unwrap();assert_eq!(snapshot["actor"]["source"],"shutdown");assert_eq!(snapshot["change"]["shells"]["items"][0]["previous_state"],"running");assert_eq!(snapshot["change"]["shells"]["items"][0]["planned_state"],"stopped");assert_eq!(snapshot["change"]["cancelled_waits"]["items"][0]["operation_id"],op);
        assert_eq!(db.query_row("SELECT COUNT(*) FROM event WHERE json_extract(payload_ref_json,'$.change.reason')='app_shutdown'",[],|r|r.get::<_,i64>(0))?,1);
        assert_eq!(db.query_row("SELECT COUNT(*) FROM shell_execution WHERE state IN ('starting','running','stopping')",[],|r|r.get::<_,i64>(0))?,0);
        let raw = db.prepare("SELECT bytes FROM output_chunk WHERE execution_id=?1 AND stream='stdout' ORDER BY sequence")?
            .query_map([saved_execution], |r| r.get::<_, Vec<u8>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?.concat();
        assert!(raw.starts_with(b"SHUTDOWN_READY"));
        let nodes=db.prepare("SELECT id,payload_json FROM node WHERE kind IN ('interruption_context','interruption_details','interrupted_wait') ORDER BY id")?.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(nodes)
    }).await.unwrap();
    control
        .store
        .database
        .call({
            let target = accepted.thread_id.clone();
            let ids = snapshot_nodes
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            move |db| {
                for id in ids {
                    assert!(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id=?2)",
                    rusqlite::params![target,id],
                    |row|row.get::<_,bool>(0),
                )?,"post-drain shutdown capture is selected before compaction starts");
                }
                Ok(())
            }
        })
        .await
        .unwrap();
    let compactor = shellboy::compaction::Compactor::new(
        control.store.database.clone(),
        control.store.config.clone(),
    );
    let spill = compactor.spill(&accepted.thread_id, true).await.unwrap();
    assert_eq!(
        spill.spilled_groups, 1,
        "audit nodes must not split one call/result group"
    );
    // Shutdown now appends its audit records after the completed call/result group.
    // They remain rooted at the selected tail or by later compaction provenance.
    let job = "shutdown-gc".to_owned();
    control.store.database.call(|db| {db.execute("INSERT INTO gc_job(id,kind,root_revision,state)VALUES('shutdown-gc','history',(SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'),'pending')",[])?;Ok(())}).await.unwrap();
    control.gc.start_history().await.unwrap().unwrap();
    drop(control);
    owner.shutdown().await.unwrap();
    let owner = DataOwner::start(
        Some(directory.path().join("config.toml")),
        Some(directory.path().join("data")),
        directory.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, directory.path().into());
    // Resume a saved GC job after restart; captured sources remain rooted,
    // and startup must not duplicate the completed graceful capture.
    control.gc.history_step(&job).await.unwrap();
    control
        .gc
        .collect(StorageCategory::History, chrono::Utc::now())
        .await
        .unwrap();
    control.store.database.call({
        let target=accepted.thread_id.clone();
        move|db|{
            for (id,body) in snapshot_nodes {
                assert_eq!(db.query_row("SELECT payload_json FROM node WHERE id=?1",[&id],|r|r.get::<_,String>(0))?,body);
                assert!(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id=?2) OR EXISTS(SELECT 1 FROM thread_replacement tr JOIN replacement_source rs ON rs.replacement_id=tr.replacement_id WHERE tr.thread_id=?1 AND rs.source_node_id=?2)",
                    rusqlite::params![target,id],|r|r.get::<_,bool>(0),
                )?,"each original shutdown source remains rooted by selected history or replacement provenance");
            }
            assert_eq!(db.query_row("SELECT COUNT(*) FROM event WHERE json_extract(payload_ref_json,'$.change.reason')='app_shutdown'",[],|r|r.get::<_,i64>(0))?,1);
            Ok(())
        }
    }).await.unwrap();
    let restored = command(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            human: false,
            resume_recovery: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(accepted.thread_id.clone()),
            text: "explicit next input after shutdown".into(),
        }),
    )
    .await;
    let next = incoming(&mut requests).await;
    let input = next.body.to_string();
    assert!(input.contains("app_shutdown") && input.contains(&operation));
    assert!(input.contains(&execution));
    next.reply
        .send(final_answer("context restored"))
        .ok()
        .unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: restored["run_id"].as_str().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn graceful_context_revision_does_not_adopt_a_late_model_response() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) = runtime(&url).await;
    let accepted = start(&control).await;
    // The real driver has admitted an inflight attempt and reached HTTP. Hold
    // the response until capture changes the selected path and cancels it.
    let pending = incoming(&mut requests).await;
    control.prepare_shutdown().await.unwrap();
    let _ = pending.reply.send(final_answer("LATE_SHUTDOWN_ANSWER"));
    crate::test_watchdog::watchdog(
        "tests/runtime.rs: graceful_context_revision_does_not_adopt_a_late_model_response",
        control.shutdown(),
    )
    .await
    .unwrap()
    .unwrap();
    let turn = accepted.turn_id.clone().unwrap();
    control
        .store
        .database
        .call(move |db| {
            assert_eq!(
                db.query_row(
                    "SELECT state FROM model_attempt WHERE turn_id=?1",
                    [&turn],
                    |r| r.get::<_, String>(0)
                )?,
                "cancelled"
            );
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM node WHERE payload_json LIKE '%LATE_SHUTDOWN_ANSWER%'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row("SELECT state FROM turn WHERE id=?1", [turn], |r| r
                    .get::<_, String>(0))?,
                "stopped"
            );
            let body: String = db.query_row(
                "SELECT payload_json FROM node WHERE kind='interruption_context'",
                [],
                |r| r.get(0),
            )?;
            let wrapper: Value = serde_json::from_str(&body).unwrap();
            let value: Value = serde_json::from_str(wrapper["text"].as_str().unwrap()).unwrap();
            assert_eq!(value["change"]["result_uncertain"], true);
            assert_eq!(value["change"]["automatic_replay"], false);
            Ok(())
        })
        .await
        .unwrap();
    drop(control);
    owner.shutdown().await.unwrap();
    let owner = DataOwner::start(
        Some(directory.path().join("config.toml")),
        Some(directory.path().join("data")),
        directory.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, directory.path().into());
    assert!(
        requests.try_recv().is_err(),
        "restart must not replay the interrupted request"
    );
    let fresh = command(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            human: false,
            resume_recovery: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(accepted.thread_id.clone()),
            text: "new explicit input".into(),
        }),
    )
    .await;
    let next = incoming(&mut requests).await;
    let input = next.body.to_string();
    assert!(input.contains("app_shutdown") && input.contains("result_uncertain"));
    assert!(!input.contains("LATE_SHUTDOWN_ANSWER"));
    next.reply.send(final_answer("fresh answer")).ok().unwrap();
    expect_wait_state(
        &control,
        WaitCondition::RunEnded {
            run_id: fresh["run_id"].as_str().unwrap().into(),
        },
        "satisfied",
        "completed",
    )
    .await;
    control.shutdown().await.unwrap();
    drop(control);
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn explicit_foreground_wait_is_durable_and_human_backgrounding_releases_only_the_turn() {
    for background in [false, true] {
        let (url, mut requests, server) = proxy().await;
        let (_directory, owner, control) = runtime(&url).await;
        let (send, receive) = mpsc::channel(32);
        let local = shellboy::ipc::LocalServer::bind(&owner, send)
            .await
            .unwrap();
        let serving = tokio::spawn(control.clone().serve(receive));
        let accepted = start(&control).await;
        incoming(&mut requests).await.reply.send(Reply::json(json!({
            "id":"target-response","status":"completed","output":[{
                "type":"function_call","id":"target-item","call_id":"target-call","name":"shell",
                "arguments":json!({"command":"read -r finish; printf TARGET_DONE","background":true,"stdin_open":true}).to_string()
            }]
        }))).ok().unwrap();
        let continuation = incoming(&mut requests).await;
        let target: Value = continuation.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["type"] == "function_call_output")
            .map(|item| serde_json::from_str(item["output"].as_str().unwrap()).unwrap())
            .unwrap();
        let target = target["execution_id"].as_str().unwrap().to_owned();
        let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
        let script = format!(
            "'{executable}' wait --conditions-json '[{{\"type\":\"shell_ended\",\"execution_id\":\"{target}\"}}]' --timeout-ms 30000; printf WAIT_RELEASED; read -r finish"
        );
        continuation.reply.send(Reply::json(json!({
            "id":"wait-response","status":"completed","output":[{
                "type":"function_call","id":"wait-item","call_id":"wait-call","name":"shell",
                "arguments":json!({"command":script,"background":false,"stdin_open":true}).to_string()
            }]
        }))).ok().unwrap();
        let turn = accepted.turn_id.as_deref().unwrap();
        await_turn_state(&control, turn, "waiting").await;
        let execution: String = control
            .store
            .database
            .call(|db| {
                Ok(db.query_row(
                    "SELECT operation_id FROM tool_call WHERE call_id='wait-call'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        control.store.database.call(|db| {
            assert_eq!(db.query_row("SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%' AND json_type(value,'$.turn_wait_generation')='integer'",[],|r|r.get::<_,i64>(0))?,1);
            Ok(())
        }).await.unwrap();
        if background {
            control.background(&accepted.thread_id, None).await.unwrap();
            let next = incoming(&mut requests).await;
            await_turn_state(&control, turn, "running").await;
            control
                .store
                .database
                .call(|db| {
                    assert_eq!(
                        db.query_row(
                            "SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",
                            [],
                            |r| r.get::<_, i64>(0)
                        )?,
                        1
                    );
                    Ok(())
                })
                .await
                .unwrap();
            next.reply
                .send(final_answer("waiting shell continues in background"))
                .ok()
                .unwrap();
            expect_wait_state(
                &control,
                WaitCondition::TurnCompleted {
                    turn_id: turn.into(),
                },
                "satisfied",
                "completed",
            )
            .await;
            command(
                &control,
                Command::RunStop(shellboy::protocol::RunStopTarget::exact(
                    accepted.run_id.clone().unwrap(),
                )),
            )
            .await;
            expect_wait_state(
                &control,
                WaitCondition::RunEnded {
                    run_id: accepted.run_id.as_deref().unwrap().into(),
                },
                "satisfied",
                "stopped",
            )
            .await;
        } else {
            command(
                &control,
                Command::ShellWrite(ShellWriteArgs {
                    execution_id: target,
                    text: "finish\n".into(),
                    encoding: "UTF-8".into(),
                }),
            )
            .await;
            await_turn_state(&control, turn, "running").await;
            command(
                &control,
                Command::ShellWrite(ShellWriteArgs {
                    execution_id: execution,
                    text: "finish\n".into(),
                    encoding: "UTF-8".into(),
                }),
            )
            .await;
            incoming(&mut requests)
                .await
                .reply
                .send(final_answer("wait completed"))
                .ok()
                .unwrap();
            expect_wait_state(
                &control,
                WaitCondition::RunEnded {
                    run_id: accepted.run_id.as_deref().unwrap().into(),
                },
                "satisfied",
                "completed",
            )
            .await;
        }
        control
            .store
            .database
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        local.shutdown().await.unwrap();
        serving.await.unwrap();
        close(control, owner, server).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stalled_stream_enters_durable_recovery_and_preserves_received_text_without_replay() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (closed, disconnected) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _request = read_request(&mut stream).await;
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let event = format!(
            "data: {}\n\n",
            json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":"timeout text must remain available"})
        );
        stream.write_all(event.as_bytes()).await.unwrap();
        // Keep the HTTP response open: recovery must come from receive
        // inactivity, rather than EOF or an explicit incomplete event.
        let mut byte = [0];
        assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
        let _ = closed.send(());
    });
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, format!("default_connection='test'\ndefault_model='fixture'\n[connections.test]\nbase_url='{url}'\nresponse_max_retries=0\nstream_idle_timeout_ms=1000\n")).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(directory.path().join("data")),
        directory.path().to_path_buf(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, directory.path().to_path_buf());
    let accepted = start(&control).await;
    let turn = accepted.turn_id.clone().unwrap();
    expect_wait_state(
        &control,
        WaitCondition::TurnCompleted {
            turn_id: turn.clone(),
        },
        "recovery_wait",
        "recovery_wait",
    )
    .await;
    crate::test_watchdog::watchdog("tests/runtime.rs: stalled_stream_enters_durable_recovery_and_preserves_received_text_without_replay", disconnected)
        .await
        .unwrap()
        .unwrap();
    control
        .store
        .database
        .call(move |db| {
            let reason: String = db.query_row(
                "SELECT recovery_reason_json FROM turn WHERE id=?1",
                [&turn],
                |row| row.get(0),
            )?;
            let reason: Value = serde_json::from_str(&reason).unwrap();
            assert!(reason.to_string().contains("timeout"));
            assert!(
                reason
                    .to_string()
                    .contains("connections.test.stream_idle_timeout_ms")
            );
            let (attempt_state, error): (String, String) = db.query_row(
                "SELECT state,error_json FROM model_attempt WHERE turn_id=?1",
                [&turn],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert!(matches!(attempt_state.as_str(), "failed" | "incomplete"));
            assert!(error.contains("timeout text must remain available"));
            assert!(error.contains("timeout"));
            let received: String = db.query_row(
                "SELECT payload_json FROM node WHERE turn_id=?1 AND kind='incomplete_response'",
                [&turn],
                |row| row.get(0),
            )?;
            assert!(received.contains("timeout text must remain available"));
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM model_attempt WHERE turn_id=?1",
                    [&turn],
                    |row| row.get::<_, i64>(0)
                )?,
                1,
                "timeout must not automatically resend the conversation"
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |row| row
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expected_reply_terminal_and_cancel_outcomes_deliver_http_after_sender_run_ended() {
    for outcome in ["completed", "stopped", "cancelled"] {
        let (url, mut requests, server) = proxy().await;
        let (_directory, owner, control) = runtime(&url).await;
        let (send, receive) = mpsc::channel(32);
        let local = shellboy::ipc::LocalServer::bind(&owner, send)
            .await
            .unwrap();
        let serving = tokio::spawn(control.clone().serve(receive));
        let parent = start(&control).await;
        let first = incoming(&mut requests).await;
        let child = command(
            &control,
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: Some(parent.thread_id.clone()),
            }),
        )
        .await;
        let child = child["thread_id"].as_str().unwrap().to_owned();
        let executable = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
        first
            .reply
            .send(tool(
                &format!("'{executable}' message ask --thread '{child}' --text 'outcome fixture'"),
                false,
            ))
            .ok()
            .unwrap();
        let mut recipient = None;
        for _ in 0..2 {
            let request = incoming(&mut requests).await;
            if request.body["input"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| {
                    item["role"] == "developer"
                        && item.to_string().contains(&format!("thread={child}"))
                })
            {
                recipient = Some(request);
            } else {
                request
                    .reply
                    .send(final_answer("wait for explicit outcome"))
                    .ok()
                    .unwrap();
            }
        }
        expect_wait_state(
            &control,
            WaitCondition::RunEnded {
                run_id: parent.run_id.as_deref().unwrap().into(),
            },
            "satisfied",
            "completed",
        )
        .await;
        let child_query = child.clone();
        let (message, run): (String, String) = control
            .store
            .database
            .call(move |db| {
                let ids: Vec<String> = db
                    .prepare("SELECT message_node_id FROM receipt WHERE target_thread_id=?1")?
                    .query_map([child_query], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for id in ids {
                    let details = shellboy::control::db::message_details(db, &id)?;
                    if details.expect_reply {
                        return Ok((id, details.run_id.unwrap()));
                    }
                }
                panic!("fixture has no reply-expected message")
            })
            .await
            .unwrap();
        match outcome {
            "completed" => {
                recipient
                    .take()
                    .unwrap()
                    .reply
                    .send(final_answer("no explicit reply"))
                    .ok()
                    .unwrap();
                // The existing once-only unanswered-duty reminder remains mandatory.
                incoming(&mut requests)
                    .await
                    .reply
                    .send(final_answer("still no reply"))
                    .ok()
                    .unwrap();
            }
            "stopped" => {
                command(
                    &control,
                    Command::RunStop(shellboy::protocol::RunStopTarget::exact(run.clone())),
                )
                .await;
            }
            _ => {
                command(
                    &control,
                    Command::MessageCancel(MessageCancelArgs {
                        message_ids: vec![message.clone()],
                    }),
                )
                .await;
            }
        }
        let resumed = incoming(&mut requests).await;
        let input = resumed.body["input"].to_string();
        assert!(
            input.contains("reply_outcome") && input.contains(&message),
            "{outcome}: {input}"
        );
        assert!(input.contains(if outcome == "cancelled" {
            "cancelled"
        } else {
            "ignored"
        }));
        let sender = parent.thread_id.clone();
        let old = parent.run_id.clone().unwrap();
        let resumed_run: String = control
            .store
            .database
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT id FROM run WHERE thread_id=?1 AND state='live' AND id<>?2",
                    [sender, old],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        resumed
            .reply
            .send(final_answer("outcome observed"))
            .ok()
            .unwrap();
        expect_wait_state(
            &control,
            WaitCondition::RunEnded {
                run_id: resumed_run.clone(),
            },
            "satisfied",
            "completed",
        )
        .await;
        if outcome == "cancelled" {
            command(
                &control,
                Command::RunStop(shellboy::protocol::RunStopTarget::exact(run)),
            )
            .await;
        }
        drop(recipient);
        local.shutdown().await.unwrap();
        serving.abort();
        close(control, owner, server).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn startup_maintenance_settles_terminal_reply_backlog_beyond_one_batch() {
    let (url, mut incoming_requests, server) = proxy().await;
    let (_directory, owner, control) = runtime(&url).await;
    let mut threads = Vec::new();
    for _ in 0..3 {
        let created = control
            .store
            .execute(
                Request::new(
                    format!(
                        "{}:{}",
                        control.store.operation_epoch.current(),
                        uuid::Uuid::new_v4()
                    ),
                    Command::ThreadCreate(ThreadCreateArgs {
                        agents: None,
                        connection: None,
                        cwd: None,
                        model: None,
                        effort: None,
                        parent_thread_id: None,
                    }),
                ),
                None,
            )
            .await
            .unwrap();
        threads.push(created.result["thread_id"].as_str().unwrap().to_owned());
    }
    let sender1 = threads[0].clone();
    let sender2 = threads[1].clone();
    let target = threads[2].clone();
    control.store.database.call(move|db| {
        let tx=db.transaction()?;
        tx.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES('terminal-backlog',?1,'completed','0','1')",[&target])?;
        for n in 0..129 {
            let id=format!("backlog-{n}");
            let sender=json!({"kind":"model","instance_id":"synthetic","thread_id":if n%2==0 {&sender1}else{&sender2},"run_id":"prior-run","turn_id":"prior-turn","execution_id":"prior-shell"});
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user','0','{}')",[&id])?;
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,state,path_admission,created_at,result_json) VALUES(?1,?1,?2,?3,?1,'terminal-backlog','applied','admitted','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\",\"owner_run_id\":\"terminal-backlog\"}}')",rusqlite::params![id,sender.to_string(),target])?;
        }
        tx.commit()?;Ok(())
    }).await.unwrap();
    // No stop command or run-ended signal: a fresh maintenance start finds durable work.
    control.start().await.unwrap();
    let expected = (0..129)
        .map(|n| format!("backlog-{n}"))
        .collect::<std::collections::HashSet<_>>();
    let mut observed = std::collections::HashSet::new();
    watchdog(
        "terminal startup sweep delivers every saved outcome",
        async {
            while observed != expected {
                let request = incoming_requests.recv().await.unwrap();
                let mut delivered = std::collections::HashSet::new();
                let notices = request.body["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|item| item["content"].as_array())
                    .flatten()
                    .filter_map(|part| part["text"].as_str()?.strip_prefix("Shellboy event v1: "))
                    .map(|notice| serde_json::from_str::<Value>(notice).unwrap())
                    .filter(|notice| notice["kind"] == "reply_outcome");
                for notice in notices {
                    let id = notice["payload"]["message_id"].as_str().unwrap().to_owned();
                    assert_eq!(notice["payload"]["state"], "ignored");
                    assert!(expected.contains(&id), "unexpected outcome: {notice}");
                    assert!(
                        delivered.insert(id.clone()),
                        "duplicate outcome in sender input: {notice}"
                    );
                    observed.insert(id);
                }
                request
                    .reply
                    .send(final_answer("terminal backlog observed"))
                    .ok()
                    .unwrap();
            }
        },
    )
    .await
    .unwrap();
    control
        .store
        .database
        .call(move |db| {
            for id in expected {
                let receipt = shellboy::control::db::message_details(db, &id)?;
                assert_eq!(receipt.reply.unwrap()["state"], "ignored", "{id}");
            }
            Ok(())
        })
        .await
        .unwrap();
    close(control, owner, server).await;
}

#[tokio::test]
async fn thread_service_file_trigger_sends_through_ipc_and_drains() {
    let (url, mut requests, server) = proxy().await;
    let (directory, owner, control) =
        runtime_with_io(&url, "\n[limits]\nshell_raw_bytes=8192\n").await;
    let (send, receive) = mpsc::channel(32);
    let local = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    control.start().await.unwrap();
    let created = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await;
    let thread = created["thread_id"].as_str().unwrap().to_owned();
    let exe = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\\''");
    let release = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = release.local_addr().unwrap().port();
    let script = format!(
        r#"exec 9<>/dev/tcp/127.0.0.1/{port} || exit 92; printf prefix; IFS= read -r release <&9 || exit 93; cat payload; printf retained-tail; '{exe}' message send --thread "$SHELLBOY_THREAD_ID" --text 'service file trigger witness' || exit 91; IFS= read -r stop <&9"#
    );
    let initial_output = runtime_events(&control, &thread, None).await;
    let added = command(
        &control,
        Command::ServiceAdd(ServiceAddArgs {
            name: None,
            thread_id: Some(thread.clone()),
            cwd: Some(directory.path().to_string_lossy().into_owned()),
            description: None,
            command: format!("exec /bin/bash -c '{}'", script.replace('\'', "'\\''")),
        }),
    )
    .await;
    let service_id = added["service_id"].as_str().unwrap().to_owned();
    let execution = saved_output(
        &control,
        &thread,
        initial_output,
        OutputSubject::Service(service_id.clone()),
        b"prefix",
    )
    .await;
    let listed = command(
        &control,
        Command::ServiceList(ThreadTarget {
            thread_id: Some(thread.clone()),
        }),
    )
    .await;
    let latest = &listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["service_id"] == service_id)
        .unwrap()["latest"];
    assert_eq!(latest["execution_id"], execution);
    assert_eq!(latest["output_tail"], "prefix");
    let read = command(
        &control,
        Command::ShellRead(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: execution.clone(),
            cursor: None,
            encoding: None,
            limit_bytes: 1,
        }),
    )
    .await;
    assert_eq!(read["text"], "p");
    let old_cursor = read["cursor"].as_str().unwrap().to_owned();
    let waited = command(
        &control,
        Command::Wait(WaitArgs {
            settlement_cursor: None,
            conditions: vec![WaitCondition::ShellOutput {
                execution_id: execution.clone(),
                cursor: old_cursor.clone(),
            }],
            timeout_ms: 0,
        }),
    )
    .await;
    assert_eq!(waited["status"], "satisfied");
    assert_eq!(waited["matched"][0]["type"], "shell_output");
    std::fs::write(directory.path().join("payload"), vec![b'x'; 32768]).unwrap();
    let (mut release, _) = watchdog("service connects release pipe", release.accept())
        .await
        .unwrap()
        .unwrap();
    release.write_all(b"ready\n").await.unwrap();
    let model = incoming(&mut requests).await;
    assert!(
        model
            .body
            .to_string()
            .contains("service file trigger witness")
    );
    model.reply.send(Reply::json(json!({"id":"service-witness","status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"received"}]}]}))).ok().unwrap();
    command(
        &control,
        Command::ServiceStop(ServiceTarget {
            service_id: service_id.clone(),
        }),
    )
    .await;
    let waited = command(
        &control,
        Command::Wait(WaitArgs {
            settlement_cursor: None,
            conditions: vec![WaitCondition::ShellEnded {
                execution_id: execution.clone(),
            }],
            timeout_ms: 0,
        }),
    )
    .await;
    assert_eq!(waited["status"], "satisfied");
    assert_eq!(waited["matched"][0]["type"], "shell_ended");
    let listed = command(
        &control,
        Command::ServiceList(ThreadTarget {
            thread_id: Some(thread),
        }),
    )
    .await;
    let item = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["service_id"] == service_id)
        .unwrap();
    assert_eq!(item["latest"]["execution_id"], execution);
    assert_eq!(item["enabled"], false);
    assert_eq!(item["latest"]["state"], "stopped");
    let read = command(
        &control,
        Command::ShellRead(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: execution.clone(),
            cursor: None,
            encoding: None,
            limit_bytes: 8192,
        }),
    )
    .await;
    assert!(read["text"].as_str().unwrap().contains("retained-tail"));
    let oldest = read["oldest_sequence"].as_u64().unwrap();
    assert!(oldest > 0);
    assert!(read["stdout_start_offset"].as_u64().unwrap() >= 24576);
    let expired = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::ShellRead(ShellReadArgs {
                expected_owner: None,
                tail: false,
                segments: false,
                execution_id: execution,
                cursor: Some(old_cursor),
                encoding: None,
                limit_bytes: 8192,
            }),
        ))
        .await
        .error
        .unwrap();
    assert_eq!(expired.code, ErrorCode::OutputExpired);
    let details = expired.details.unwrap();
    assert_eq!(details["oldest_sequence"], oldest);
    assert_eq!(details["retention_generation"], 0);
    local.shutdown().await.unwrap();
    serving.abort();
    close(control, owner, server).await;
}
