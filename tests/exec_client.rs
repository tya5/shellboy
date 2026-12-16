//! Native CLI orchestration through a real owner and synthetic loopback Responses.
use serde_json::{Value, json};
use shellboy::{
    app::DataOwner,
    control::{Control, EngineEvent},
    ipc::LocalServer,
    protocol::*,
};
use shellboy_protocol::event_reply::EventsWaitResult;
use shellboy_protocol::event_reply::EventsWaitStatus;
use std::{
    path::Path,
    process::{Output, Stdio},
    sync::Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

struct Incoming {
    body: Value,
    reply: oneshot::Sender<String>,
}
type FollowGate = oneshot::Sender<(EventsWaitArgs, oneshot::Sender<()>)>;
struct Fixture {
    root: tempfile::TempDir,
    owner: DataOwner,
    control: Arc<Control>,
    server: LocalServer,
    incoming: mpsc::Receiver<Incoming>,
    stop: CancellationToken,
    mock: JoinHandle<()>,
    /// Every command the owner received, in order (name only), for client-behaviour tests.
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    follow_gate: Arc<std::sync::Mutex<Option<FollowGate>>>,
    /// While true, the next `events.wait` that carries a cursor is answered with a
    /// synthetic `resync_required` instead of reaching the owner.
    resync_next: Arc<std::sync::atomic::AtomicBool>,
    resync_read: Arc<std::sync::Mutex<Option<oneshot::Sender<String>>>>,
    /// While true, every `events.wait` that carries a cursor is answered (after a short
    /// pause) with `timeout` and the same cursor, as if the owner had sent no hint.
    swallow_hints: Arc<std::sync::atomic::AtomicBool>,
    /// Message IDs of every `reply_received` wait the owner received, signalled
    /// through `reply_wait`.
    reply_waits: Arc<std::sync::Mutex<Vec<String>>>,
    reply_wait: Arc<tokio::sync::Notify>,
    /// Every condition of every `wait` the owner received, in order.
    wait_conditions: Arc<std::sync::Mutex<Vec<WaitCondition>>>,
    /// While true, the next `message.ask` is refused instead of reaching the owner.
    refuse_next_ask: Arc<std::sync::atomic::AtomicBool>,
    /// Fires once with the message ID from the first successful `message.ask` response.
    first_ask_message: Option<oneshot::Receiver<String>>,
}
async fn read_request(stream: &mut TcpStream) -> Option<Value> {
    let mut bytes = Vec::new();
    loop {
        let mut buffer = [0; 8192];
        let n = stream.read(&mut buffer).await.unwrap();
        if n == 0 && bytes.is_empty() {
            // The HTTP client can close an unused connection before sending a request.
            return None;
        }
        assert!(n > 0, "EOF after a partial fixture request");
        bytes.extend_from_slice(&buffer[..n]);
        assert!(bytes.len() < 4 * 1024 * 1024);
        if let Some(split) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..split]);
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(str::trim)
                        .and_then(|v| v.parse::<usize>().ok())
                })
                .unwrap();
            if bytes.len() >= split + 4 + length {
                return Some(
                    serde_json::from_slice(&bytes[split + 4..split + 4 + length]).unwrap(),
                );
            }
        }
    }
}
#[tokio::test]
async fn mock_provider_accepts_eof_before_a_request() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (mut server, _) = listener.accept().await.unwrap();
    drop(client);
    let request =
        crate::test_watchdog::watchdog("unused provider connection", read_request(&mut server))
            .await
            .unwrap();
    assert!(request.is_none());
}

fn http(status: u16, body: Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
fn answer(text: &str) -> String {
    http(
        200,
        json!({"id":"exec-fixture","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]}),
    )
}
impl Fixture {
    async fn new() -> Self {
        Self::with_final_read_rejection(None).await
    }
    // false: reject the preflight as an old owner; true: lose support after send.
    async fn with_final_read_rejection(after_send: Option<bool>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        let token = stop.clone();
        let (sender, incoming) = mpsc::channel(16);
        let mock = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _=token.cancelled()=>break,
                    accepted=listener.accept()=>{
                        let(mut stream,_)=accepted.unwrap();let sender=sender.clone();let stop=token.clone();
                        connections.spawn(async move {
                            let Some(body) = read_request(&mut stream).await else { return };
                            let (reply, received) = oneshot::channel();
                            if sender.send(Incoming { body, reply }).await.is_err() {
                                return;
                            }
                            tokio::select! {
                                _ = stop.cancelled() => {},
                                response = received => {
                                    if let Ok(response) = response {
                                        let _ = stream.write_all(response.as_bytes()).await;
                                    }
                                }
                            }
                        });
                    }
                    result=connections.join_next(),if !connections.is_empty()=>{result.unwrap().unwrap();}
                }
            }
            connections.abort_all();
            while connections.join_next().await.is_some() {}
        });
        let config = root.path().join("config.toml");
        std::fs::write(&config,format!("default_connection='fixture'\ndefault_model='fixture-model'\n[connections.fixture]\nbase_url='http://{address}/v1'\nresponse_header_timeout_ms=60000\nstream_idle_timeout_ms=60000\nresponse_max_retries=0\n")).unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, mut receive) = mpsc::channel::<shellboy::ipc::Invocation>(16);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let (forward, requests) = mpsc::channel(16);
        tokio::spawn(control.clone().serve(requests));
        let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let follow_gate = Arc::new(std::sync::Mutex::new(None::<FollowGate>));
        let gate = follow_gate.clone();
        let resync_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let resync_read = Arc::new(std::sync::Mutex::new(None::<oneshot::Sender<String>>));
        let read_after_resync = resync_read.clone();
        let swallow_hints = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (log, resync, swallow) = (seen.clone(), resync_next.clone(), swallow_hints.clone());
        let reply_waits = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let reply_wait = Arc::new(tokio::sync::Notify::new());
        let (waits, waited) = (reply_waits.clone(), reply_wait.clone());
        let wait_conditions = Arc::new(std::sync::Mutex::new(Vec::<WaitCondition>::new()));
        let conditions = wait_conditions.clone();
        let refuse_next_ask = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refuse_ask = refuse_next_ask.clone();
        let (first_ask_sender, first_ask_message) = oneshot::channel::<String>();
        let mut first_ask = Some(first_ask_sender);
        tokio::spawn(async move {
            let mut sent = false;
            let mut last_turn = None;
            let mut resync_turn = None;
            while let Some(mut invocation) = receive.recv().await {
                let debug = format!("{:?}", invocation.request.command);
                log.lock()
                    .unwrap()
                    .push(debug.split('(').next().unwrap_or_default().to_owned());
                if let Command::TurnGet(args) = &invocation.request.command {
                    if resync_turn.as_ref() == Some(&args.turn_id) {
                        resync_turn = None;
                        if let Some(witness) = read_after_resync.lock().unwrap().take() {
                            witness.send(args.turn_id.clone()).unwrap();
                        }
                    }
                    last_turn = Some(args.turn_id.clone());
                }
                if let Command::EventsWait(args) = &invocation.request.command
                    && args.change_cursor.is_some()
                    && args.timeout_ms > 0
                {
                    let held = gate.lock().unwrap().take();
                    if let Some(held) = held {
                        let (release, released) = oneshot::channel();
                        let (tap, actual) = oneshot::channel();
                        let args = args.clone();
                        let reply = std::mem::replace(&mut invocation.reply, tap);
                        let follow_log = log.clone();
                        let operation = invocation.request.operation_id.clone();
                        log.lock().unwrap().push(format!("FollowHeld:{operation}"));
                        held.send((args, release)).unwrap();
                        tokio::spawn(async move {
                            if let Ok(actual) = actual.await
                                && released.await.is_ok()
                            {
                                assert!(actual.ok);
                                assert_eq!(actual.operation_id, operation);
                                assert!(reply.send(actual).is_ok());
                                follow_log
                                    .lock()
                                    .unwrap()
                                    .push(format!("FollowReply:{operation}"));
                            }
                        });
                    }
                }
                if let Command::Wait(args) = &invocation.request.command {
                    conditions
                        .lock()
                        .unwrap()
                        .extend(args.conditions.iter().cloned());
                    for condition in &args.conditions {
                        if let WaitCondition::ReplyReceived { message_id } = condition {
                            waits.lock().unwrap().push(message_id.clone());
                            waited.notify_waiters();
                        }
                    }
                }
                if let Command::EventsWait(a) = &invocation.request.command
                    && let Some(cursor) = a.change_cursor.clone()
                    && swallow.load(std::sync::atomic::Ordering::SeqCst)
                {
                    let result = EventsWaitResult {
                        named_request_changes: None,
                        execution_change: None,
                        named_request_fence: None,
                        named_request_unit_cursor: None,
                        status: EventsWaitStatus::Timeout,
                        change_cursor: cursor,
                        changes: vec![],
                        more: false,
                        config_changed: false,
                        index_changed: false,
                        retention_changed: false,
                        live_text: None,
                        attempt_ends: None,
                        output: None,
                        recovery_transitions: vec![],
                        shell_placement_changes: vec![],
                        reasoning_activity: vec![],
                    };
                    let _ = invocation.reply.send(Response::success(
                        invocation.request.operation_id.clone(),
                        serde_json::to_value(result).unwrap(),
                    ));
                    continue;
                }
                if matches!(&invocation.request.command, Command::EventsWait(a) if a.change_cursor.is_some())
                    && resync.swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    let result = EventsWaitResult {
                        named_request_changes: None,
                        execution_change: None,
                        named_request_fence: None,
                        named_request_unit_cursor: None,
                        status: EventsWaitStatus::ResyncRequired,
                        change_cursor: EventCursor {
                            v: 1,
                            instance_id: "synthetic-other-instance".into(),
                            seq: 0,
                        }
                        .encode(),
                        changes: vec![],
                        more: false,
                        config_changed: false,
                        index_changed: false,
                        retention_changed: false,
                        live_text: None,
                        attempt_ends: None,
                        output: None,
                        recovery_transitions: vec![],
                        shell_placement_changes: vec![],
                        reasoning_activity: vec![],
                    };
                    if invocation
                        .reply
                        .send(Response::success(
                            invocation.request.operation_id.clone(),
                            serde_json::to_value(result).unwrap(),
                        ))
                        .is_ok()
                    {
                        resync_turn.clone_from(&last_turn);
                    }
                    continue;
                }
                if matches!(&invocation.request.command, Command::MessageAsk(_))
                    && refuse_ask.swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    let _ = invocation.reply.send(Response::failure(
                        invocation.request.operation_id.clone(),
                        ApiError::new(ErrorCode::InvalidState, "synthetic refused ask"),
                    ));
                    continue;
                }
                if matches!(&invocation.request.command, Command::MessageSend(_)) {
                    sent = true;
                }
                let reject = after_send.is_some_and(|late| !late || sent)
                    && matches!(&invocation.request.command,Command::HistoryRead(args)if args.end_message_only);
                if reject {
                    let _ = invocation.reply.send(Response::failure(
                        invocation.request.operation_id.clone(),
                        ApiError::new(
                            ErrorCode::InvalidArgument,
                            "unknown field `end_message_only` (synthetic old owner)",
                        ),
                    ));
                } else {
                    if matches!(&invocation.request.command, Command::MessageAsk(_)) {
                        let (tap, response) = oneshot::channel::<Response<Value>>();
                        let original = std::mem::replace(&mut invocation.reply, tap);
                        let first_ask = first_ask.take();
                        tokio::spawn(async move {
                            if let Ok(response) = response.await {
                                if let (Some(first_ask), Some(id)) = (
                                    first_ask,
                                    response
                                        .result
                                        .as_ref()
                                        .and_then(|r| r["message_id"].as_str()),
                                ) {
                                    let _ = first_ask.send(id.to_owned());
                                }
                                let _ = original.send(response);
                            }
                        });
                    }
                    if forward.send(invocation).await.is_err() {
                        break;
                    }
                }
            }
        });
        Self {
            root,
            owner,
            control,
            server,
            incoming,
            stop,
            mock,
            seen,
            follow_gate,
            resync_next,
            resync_read,
            swallow_hints,
            reply_waits,
            reply_wait,
            wait_conditions,
            refuse_next_ask,
            first_ask_message: Some(first_ask_message),
        }
    }
    /// Returns once a client asked the owner to wait for this message's reply.
    async fn reply_wait_issued(&self, message: &str) {
        crate::test_watchdog::watchdog("tests/exec_client.rs: reply_wait_issued", async {
            loop {
                let issued = self.reply_wait.notified();
                tokio::pin!(issued);
                issued.as_mut().enable();
                if self
                    .reply_waits
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|id| id == message)
                {
                    break;
                }
                issued.await;
            }
        })
        .await
        .unwrap();
    }
    fn count(&self, name: &str) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|n| *n == name)
            .count()
    }
    fn schema(&self) -> std::path::PathBuf {
        let path = self.root.path().join("schema.json");
        std::fs::write(&path,br#"{"type":"object","properties":{"value":{"type":"string"}},"required":["value"],"additionalProperties":false}"#).unwrap();
        path
    }
    fn command(&self, schema: &Path) -> tokio::process::Command {
        self.command_mode(schema, "turn-end")
    }
    fn command_mode(&self, schema: &Path, mode: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
        command
            .arg("--data-dir")
            .arg(self.root.path().join("data"))
            .arg("exec")
            .arg("--result")
            .arg(mode)
            .arg("--schema")
            .arg(schema)
            .current_dir(self.root.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }
    async fn next(&mut self, child: &mut JoinHandle<Output>) -> Incoming {
        crate::test_watchdog::watchdog("tests/exec_client.rs: next",async{tokio::select!{request=self.incoming.recv()=>request.expect("mock receiver"),out=&mut *child=>panic!("exec exited before its request: {:?}",out.unwrap())}}).await.unwrap()
    }
    async fn close(self) {
        crate::test_watchdog::watchdog("tests/exec_client.rs: close", self.server.shutdown())
            .await
            .unwrap()
            .unwrap();
        crate::test_watchdog::watchdog("tests/exec_client.rs: close", self.control.shutdown())
            .await
            .unwrap()
            .unwrap();
        crate::test_watchdog::watchdog("tests/exec_client.rs: close", self.owner.shutdown())
            .await
            .unwrap()
            .unwrap();
        self.stop.cancel();
        crate::test_watchdog::watchdog("tests/exec_client.rs: close", self.mock)
            .await
            .unwrap()
            .unwrap();
    }
    async fn active(&mut self) -> (MessageAccepted, Incoming) {
        let thread = self
            .control
            .request(Request::new(
                format!(
                    "{}:{}",
                    self.owner.operation_epoch.current(),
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
            ))
            .await;
        assert!(thread.ok, "{:?}", thread.error);
        let id = thread.result.unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let accepted = self
            .control
            .request(Request::new(
                format!(
                    "{}:{}",
                    self.owner.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(id),
                    text: "initial work".into(),
                }),
            ))
            .await;
        assert!(accepted.ok, "{:?}", accepted.error);
        let accepted = serde_json::from_value(accepted.result.unwrap()).unwrap();
        let request =
            crate::test_watchdog::watchdog("tests/exec_client.rs: active", self.incoming.recv())
                .await
                .unwrap()
                .unwrap();
        (accepted, request)
    }
    async fn queued_exec(&self, thread: &str) {
        let mut events = self.control.subscribe();
        let target = thread.to_owned();
        crate::test_watchdog::watchdog("tests/exec_client.rs: queued_exec", async {
            loop {
                let id = target.clone();
                let count = self
                    .owner
                    .db
                    .call(move |db| {
                        Ok(receipt_senders(db, Some(&id))
                            .iter()
                            .filter(|s| s.label.as_deref() == Some("shellboy exec"))
                            .count())
                    })
                    .await
                    .unwrap();
                if count > 0 {
                    break;
                }
                loop {
                    match events.recv().await {
                        Ok(EngineEvent::Changed { thread_id, .. }) if thread_id == target => break,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                        Err(e) => panic!("{e}"),
                        _ => {}
                    }
                }
            }
        })
        .await
        .unwrap();
    }
}
fn spawn(mut command: tokio::process::Command) -> JoinHandle<Output> {
    tokio::spawn(async move {
        crate::test_watchdog::watchdog(
            "tests/exec_client.rs: spawn",
            command.spawn().unwrap().wait_with_output(),
        )
        .await
        .unwrap()
        .unwrap()
    })
}
fn diagnostic(output: &Output) -> Value {
    serde_json::from_slice(&output.stderr).unwrap_or_else(|_| {
        panic!(
            "invalid stderr JSON: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn native_stdout_is_only_validated_utf8_final_json_and_sender_is_recorded() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("--text-stdin").stdin(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all("work \u{65e5}\u{672c}".as_bytes())
        .await
        .unwrap();
    let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
    let incoming = fixture.next(&mut child).await;
    assert!(incoming.body.to_string().contains("Final answer contract"));
    assert!(incoming.body.to_string().contains("work"));
    let value = json!({"value":format!("{}\u{65e5}\u{672c}\u{8a9e}","x".repeat(70_000))});
    incoming.reply.send(http(200,json!({"id":"with-reasoning","status":"completed","output":[{"type":"reasoning","summary":[{"type":"summary_text","text":"This is reasoning, not the JSON answer."}]},{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":value.to_string()}]}]}))).unwrap();
    let output = crate::test_watchdog::watchdog("tests/exec_client.rs: native_stdout_is_only_validated_utf8_final_json_and_sender_is_recorded", child).await.unwrap().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        value
    );
    assert!(!output.stdout.starts_with(&[0xef, 0xbb, 0xbf]));
    let diag = diagnostic(&output);
    assert_eq!(diag["repairs"], 0);
    assert!(
        output.stdout.iter().any(|byte| *byte >= 128),
        "the result must exercise real UTF-8 bytes"
    );
    assert_eq!(diag["turn_usage"].as_array().unwrap().len(), 1);
    assert_eq!(diag["turn_usage"][0]["turn_id"], diag["turn_id"]);
    let original = crate::test_watchdog::watchdog("tests/exec_client.rs: native_stdout_is_only_validated_utf8_final_json_and_sender_is_recorded",
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(fixture.root.path().join("data"))
            .args(["history", "read", "--node"])
            .arg(diag["end_message_node_id"].as_str().unwrap())
            .arg("--end-message-only")
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(original.status.success(), "{original:?}");
    let original: Value = serde_json::from_slice(&original.stdout).unwrap();
    assert!(
        value
            .to_string()
            .starts_with(original["result"]["text"].as_str().unwrap())
    );
    assert!(
        original["result"]["next_cursor"].is_string(),
        "ordinary CLI history reads remain paged"
    );
    let thread = diag["thread_id"].as_str().unwrap().to_owned();
    fixture
        .owner
        .db
        .call(move |db| {
            let senders = receipt_senders(db, Some(&thread));
            assert_eq!(senders.len(), 1);
            assert_eq!(
                senders[0].kind,
                shellboy_protocol::sender::SenderKind::ExternalCli
            );
            assert_eq!(senders[0].label.as_deref(), Some("shellboy exec"));
            Ok(())
        })
        .await
        .unwrap();
    fixture.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bounded_repairs_stay_in_history_and_report_raw_answer_on_schema_failure() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("--max-repairs").arg("2").arg("report a value");
    let mut child = spawn(command);
    for n in 0..3 {
        let incoming = fixture.next(&mut child).await;
        if n > 0 {
            assert!(incoming.body.to_string().contains("Correct ONLY"));
            assert!(
                incoming
                    .body
                    .to_string()
                    .contains("do not repeat completed side effects")
            );
        }
        incoming
            .reply
            .send(answer(if n == 0 {
                "not JSON"
            } else {
                "{\"value\":123}"
            }))
            .unwrap();
    }
    let output = crate::test_watchdog::watchdog("tests/exec_client.rs: bounded_repairs_stay_in_history_and_report_raw_answer_on_schema_failure", child).await.unwrap().unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    let diag = diagnostic(&output);
    assert_eq!(diag["repairs"], 2);
    assert_eq!(diag["raw_answer"], "{\"value\":123}");
    assert!(!diag["validation_errors"].as_array().unwrap().is_empty());
    let thread = diag["thread_id"].as_str().unwrap().to_owned();
    fixture
        .owner
        .db
        .call(move |db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM receipt WHERE target_thread_id=?1",
                    [thread],
                    |r| r.get::<_, i64>(0)
                )?,
                3
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM thread", [], |r| r.get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    fixture.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_corrective_message_can_produce_a_valid_result() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("report value");
    let mut child = spawn(command);
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("{}"))
        .unwrap();
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("{\"value\":\"corrected\"}"))
        .unwrap();
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: one_corrective_message_can_produce_a_valid_result",
        child,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"value":"corrected"})
    );
    assert_eq!(diagnostic(&output)["repairs"], 1);
    fixture.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recovery_wait_is_not_an_implicit_retry_or_success() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("report value");
    let mut child = spawn(command);
    fixture
        .next(&mut child)
        .await
        .reply
        .send(http(
            400,
            json!({"error":{"message":"synthetic permanent provider failure"}}),
        ))
        .unwrap();
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: recovery_wait_is_not_an_implicit_retry_or_success",
        child,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    let diag = diagnostic(&output);
    assert_eq!(diag["status"], "recovery_wait");
    assert!(diag["run_id"].is_string());
    fixture.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_added_to_an_active_turn_waits_for_its_real_answer() {
    let mut fixture = Fixture::new().await;
    let (accepted, first) = fixture.active().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command
        .arg("--thread")
        .arg(&accepted.thread_id)
        .arg("report appended value");
    let mut child = spawn(command);
    fixture.queued_exec(&accepted.thread_id).await;
    first.reply.send(http(200,json!({"id":"tool-boundary","status":"completed","output":[{"type":"function_call","call_id":"fixture-call","name":"shell","arguments":json!({"command":"echo exec-fixture"}).to_string()}]}))).unwrap();
    let next = fixture.next(&mut child).await;
    assert!(next.body.to_string().contains("report appended value"));
    next.reply.send(answer("{\"value\":\"appended\"}")).unwrap();
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: input_added_to_an_active_turn_waits_for_its_real_answer",
        child,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"value":"appended"})
    );
    assert_eq!(diagnostic(&output)["run_id"], accepted.run_id.unwrap());
    fixture.close().await;
}
#[tokio::test]
async fn absent_owner_and_unsupported_schema_have_distinct_stderr_only_failures() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("no-owner");
    let schema = root.path().join("schema.json");
    std::fs::write(&schema, br#"{"type":"object"}"#).unwrap();
    async fn invoke(data: &Path, schema: &Path, extra: Option<&str>) -> Output {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
        command
            .arg("--data-dir")
            .arg(data)
            .arg("exec")
            .arg("--result")
            .arg("turn-end")
            .arg("--schema")
            .arg(schema)
            .arg("work");
        if let Some(extra) = extra {
            command.arg(extra);
        }
        crate::test_watchdog::watchdog("tests/exec_client.rs: invoke", command.output())
            .await
            .unwrap()
            .unwrap()
    }
    let output = invoke(&data, &schema, None).await;
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());
    assert_eq!(diagnostic(&output)["status"], "owner_error");
    assert!(!data.exists());
    std::fs::write(&schema, br#"{"$ref":"https://example.invalid/no-network"}"#).unwrap();
    let output = invoke(&data, &schema, None).await;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(diagnostic(&output)["status"], "input_error");
    assert!(!data.exists());
    let output = invoke(&data, &schema, Some("--not-an-exec-flag")).await;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_thread_is_input_error_not_a_provider_call() {
    let fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.args(["--thread", "does-not-exist", "report value"]);
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: missing_thread_is_input_error_not_a_provider_call",
        command.output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(diagnostic(&output)["status"], "input_error");
    fixture
        .owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validated_numeric_json_spelling_is_not_rounded_by_the_client() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    std::fs::write(&schema, br#"{"type":"number"}"#).unwrap();
    let mut command = fixture.command(&schema);
    command.arg("report a numeric value");
    let mut child = spawn(command);
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("9007199254740993.0"))
        .unwrap();
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: validated_numeric_json_spelling_is_not_rounded_by_the_client",
        child,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "9007199254740993.0\n"
    );
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn old_owner_is_rejected_before_creating_or_sending_work() {
    let fixture = Fixture::with_final_read_rejection(Some(false)).await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("do not execute on an incompatible owner");
    let output = crate::test_watchdog::watchdog(
        "tests/exec_client.rs: old_owner_is_rejected_before_creating_or_sending_work",
        command.output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());
    let diagnostic = diagnostic(&output);
    assert_eq!(diagnostic["status"], "owner_version_mismatch");
    assert_eq!(diagnostic["stage"], "capability");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("history read")
    );
    fixture
        .owner
        .db
        .call(|db| {
            for table in ["thread", "receipt", "model_attempt"] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
            }
            Ok(())
        })
        .await
        .unwrap();
    fixture.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn final_read_refusal_after_work_is_owner_error_with_answer_ids_and_no_resend() {
    let mut fixture = Fixture::with_final_read_rejection(Some(true)).await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("execute once and retain the answer");
    let mut child = spawn(command);
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("{\"value\":\"already done\"}"))
        .unwrap();
    let output = crate::test_watchdog::watchdog("tests/exec_client.rs: final_read_refusal_after_work_is_owner_error_with_answer_ids_and_no_resend", child).await.unwrap().unwrap();
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());
    let diagnostic = diagnostic(&output);
    assert_eq!(diagnostic["status"], "owner_version_mismatch");
    assert_eq!(diagnostic["stage"], "answer");
    assert_eq!(diagnostic["repairs"], 0);
    for key in [
        "thread_id",
        "message_id",
        "run_id",
        "turn_id",
        "end_message_node_id",
    ] {
        assert!(diagnostic[key].is_string(), "{diagnostic}");
    }
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("do not resend")
    );
    let original = crate::test_watchdog::watchdog("tests/exec_client.rs: final_read_refusal_after_work_is_owner_error_with_answer_ids_and_no_resend",
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(fixture.root.path().join("data"))
            .args(["history", "read", "--node"])
            .arg(diagnostic["end_message_node_id"].as_str().unwrap())
            .args(["--limit-bytes", "65536"])
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(original.status.success());
    let original: Value = serde_json::from_slice(&original.stdout).unwrap();
    assert_eq!(original["result"]["text"], "{\"value\":\"already done\"}");
    fixture
        .owner
        .db
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM receipt", [], |r| r.get::<_, i64>(0))?,
                1
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_end_message_succeeds_even_with_schema() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("work");
    let child = command.spawn().unwrap();
    let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
    let incoming = fixture.next(&mut child).await;
    incoming.reply.send(http(200, json!({"id":"empty", "status":"completed", "output":[{"type":"reasoning","summary":[{"type":"summary_text","text":"internal"}]}]}))).unwrap();
    let output = crate::test_watchdog::watchdog("empty end message", child)
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"\n");
    assert_eq!(diagnostic(&output)["repairs"], 0);
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_end_returns_assigned_runs_last_end_message() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.schema();
    let mut command = fixture.command_mode(&schema, "run-end");
    command.arg("work");
    let mut child = spawn(command);
    let incoming = fixture.next(&mut child).await;
    incoming.reply.send(answer("{\"value\":\"last\"}")).unwrap();
    let output = crate::test_watchdog::watchdog("run end result", child)
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"value":"last"})
    );
    assert!(diagnostic(&output)["run_id"].is_string());
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_end_selects_last_turn_after_processing_turn() {
    let mut fixture = Fixture::new().await;
    let (accepted, first) = fixture.active().await;
    let schema = fixture.schema();
    let mut command = fixture.command_mode(&schema, "run-end");
    command.arg("--thread").arg(&accepted.thread_id).arg("work");
    let mut child = spawn(command);
    fixture.queued_exec(&accepted.thread_id).await;
    first.reply.send(http(200,json!({"id":"boundary","status":"completed","output":[{"type":"function_call","call_id":"fixture-call","name":"shell","arguments":json!({"command":"echo fixture"}).to_string()}]}))).unwrap();
    let processing = fixture.next(&mut child).await;
    let response = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                thread_id: Some(accepted.thread_id.clone()),
                text: "later turn".into(),
                deliver: Deliver::Complete,
                sender_label: None,
            }),
        ))
        .await;
    assert!(response.ok, "{:?}", response.error);
    processing
        .reply
        .send(answer("{\"value\":\"processing\"}"))
        .unwrap();
    let last = fixture.next(&mut child).await;
    last.reply.send(answer("{\"value\":\"last\"}")).unwrap();
    let output = crate::test_watchdog::watchdog("multi-turn run end", child)
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"value":"last"})
    );
    assert_eq!(diagnostic(&output)["turn_id"], accepted.turn_id.unwrap());
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn esc_ended_processing_turn_exits_four() {
    let mut fixture = Fixture::new().await;
    let (accepted, first) = fixture.active().await;
    let schema = fixture.schema();
    let mut command = fixture.command(&schema);
    command.arg("--thread").arg(&accepted.thread_id).arg("work");
    let mut child = spawn(command);
    fixture.queued_exec(&accepted.thread_id).await;
    first.reply.send(http(200,json!({"id":"boundary","status":"completed","output":[{"type":"function_call","call_id":"fixture-call","name":"shell","arguments":json!({"command":"echo fixture"}).to_string()}]}))).unwrap();
    let pending = fixture.next(&mut child).await;
    fixture
        .control
        .interrupt_turn(accepted.turn_id.unwrap())
        .await
        .unwrap();
    drop(pending);
    let output = crate::test_watchdog::watchdog("esc turn result", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert_eq!(diagnostic(&output)["status"], "execution_unavailable");
    assert!(output.stdout.is_empty());
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reply_mode_returns_explicit_reply_not_end_message() {
    let mut fixture = Fixture::new().await;
    let (accepted, first) = fixture.active().await;
    let schema = fixture.schema();
    let mut command = fixture.command_mode(&schema, "reply");
    command.arg("--thread").arg(&accepted.thread_id).arg("work");
    let mut child = spawn(command);
    fixture.queued_exec(&accepted.thread_id).await;
    first.reply.send(http(200,json!({"id":"boundary","status":"completed","output":[{"type":"function_call","call_id":"fixture-call","name":"shell","arguments":json!({"command":"echo fixture"}).to_string()}]}))).unwrap();
    let processing = fixture.next(&mut child).await;
    let thread = accepted.thread_id.clone();
    let id: String = fixture
        .owner
        .db
        .call(move |db| Ok(exec_message_id(db, &thread)))
        .await
        .unwrap();
    let admitted = id.clone();
    fixture.owner.db.call(move |db| { db.execute("UPDATE receipt SET state='applied',path_admission='admitted' WHERE message_node_id=?1", [&admitted])?; Ok(()) }).await.unwrap();
    let reply = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageReply(MessageReplyArgs::Text {
                message_id: id,
                text: "{\"value\":\"reply\"}".into(),
                sender_label: None,
            }),
        ))
        .await;
    assert!(reply.ok, "{:?}", reply.error);
    processing
        .reply
        .send(answer("{\"value\":\"end\"}"))
        .unwrap();
    let output = crate::test_watchdog::watchdog("reply result", child)
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"value":"reply"})
    );
    fixture.close().await;
}

/// #446: a diagnostic describes only its own message. After an invalid reply,
/// a refused repair ask reports no reply state from the earlier duty.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refused_repair_ask_reports_no_earlier_reply_state() {
    let mut fixture = Fixture::new().await;
    let schema = fixture.root.path().join("integer.json");
    std::fs::write(&schema, br#"{"type":"integer"}"#).unwrap();
    let mut command = fixture.command_mode(&schema, "reply");
    command.arg("work");
    let mut child = spawn(command);
    let first = fixture.next(&mut child).await;
    // The first ask reached the owner; the repair ask will be refused.
    fixture
        .refuse_next_ask
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let duty = crate::test_watchdog::watchdog(
        "first ask message ID",
        fixture.first_ask_message.take().unwrap(),
    )
    .await
    .unwrap()
    .expect("first ask response carried a message ID");
    first
        .reply
        .send(cli_call(&[
            "message",
            "reply",
            "--message",
            &duty,
            "--text",
            "not an integer",
        ]))
        .unwrap();
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("Replied."))
        .unwrap();
    let output = crate::test_watchdog::watchdog("refused repair", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let diagnostic = diagnostic(&output);
    assert_eq!(diagnostic["repairs"], 1, "{diagnostic}");
    assert!(diagnostic["message_id"].is_null(), "{diagnostic}");
    assert!(diagnostic["reply_state"].is_null(), "{diagnostic}");
    fixture.close().await;
}

fn cli_call(args: &[&str]) -> String {
    let quote = |text: &str| {
        if cfg!(windows) {
            format!("'{}'", text.replace('\'', "''"))
        } else {
            format!("'{}'", text.replace('\'', "'\\''"))
        }
    };
    let mut command = if cfg!(windows) {
        "& ".to_owned()
    } else {
        String::new()
    };
    command.push_str(&quote(env!("CARGO_BIN_EXE_shellboy")));
    for arg in args {
        command.push(' ');
        command.push_str(&quote(arg));
    }
    if cfg!(windows) {
        // PowerShell reports 1 for a failing native command unless the script
        // exits with its code; Shellboy adds no implicit exit.
        command.push_str("; exit $LASTEXITCODE");
    }
    tool_call(&command)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn external_ignore_settles_named_ask_and_notifies_waiting_model() {
    let mut fixture = Fixture::new().await;
    let (active, first) = fixture.active().await;
    first
        .reply
        .send(cli_call(&[
            "message",
            "ask",
            "--to",
            "claude-a",
            "--text",
            "Do you have an answer?",
        ]))
        .unwrap();
    let id =
        crate::test_watchdog::watchdog("named Ask ID", fixture.first_ask_message.take().unwrap())
            .await
            .unwrap()
            .unwrap();
    let conditions = json!([{"type":"reply_received","message_id":id}]);
    let conditions_json = conditions.to_string();
    let operation = format!(
        "{}:{}",
        fixture.owner.operation_epoch.current(),
        uuid::Uuid::new_v4()
    );
    let wait_call = if cfg!(windows) {
        let exe = env!("CARGO_BIN_EXE_shellboy").replace('\'', "''");
        // Windows PowerShell's legacy argument binder strips JSON's double quotes.
        // Pass a literal Windows argv tail, escaping quotes for the native parser.
        let json_arg = conditions_json.replace('"', r#"\""#);
        tool_call(&format!(
            r#"& '{exe}' --% --operation-id {operation} wait --conditions-json "{json_arg}" --timeout-ms 600000
exit $LASTEXITCODE"#
        ))
    } else {
        cli_call(&[
            "--operation-id",
            &operation,
            "wait",
            "--conditions-json",
            &conditions_json,
            "--timeout-ms",
            "600000",
        ])
    };
    let mut changes = fixture.control.subscribe();
    model_request(&mut fixture)
        .await
        .reply
        .send(wait_call)
        .unwrap();
    let root = fixture.root.path().to_owned();
    let command = |args: &[&str]| {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
        child
            .arg("--data-dir")
            .arg(root.join("data"))
            .args(args)
            .current_dir(&root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        spawn(child)
    };
    // A projected wait exists only after the owner subscribes and registers it.
    let registered =
        crate::test_watchdog::watchdog("owner registered exact named Ask wait", async {
            loop {
                let output = command(&["shell", "list", "--thread", &active.thread_id])
                    .await
                    .unwrap();
                assert!(output.status.success(), "{output:?}");
                let listed: Value = serde_json::from_slice(&output.stdout).unwrap();
                if listed["result"]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| {
                        item["wait"]["operation_id"] == operation
                            && item["wait"]["first_condition"] == conditions[0]
                    })
                {
                    break;
                }
                loop {
                    match changes.recv().await {
                        Ok(shellboy::control::EngineEvent::Changed { thread_id, .. })
                            if thread_id == active.thread_id =>
                        {
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                        Err(error) => panic!("Ask wait change stream: {error}"),
                        _ => {}
                    }
                }
            }
        });
    tokio::select! {
        result = registered => result.unwrap(),
        early = fixture.incoming.recv() => panic!(
            "model wait returned before settlement: {}",
            early.expect("model request after wait").body["input"]
        ),
    }

    let output = command(&["message", "ignore", "--message", &id])
        .await
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let ignored: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ignored["result"]["message_id"], id);
    crate::operation_result_schema::assert_result("message.ignore", &ignored["result"]);
    let at = ignored["result"]["at"].as_str().unwrap();

    for args in [
        vec!["message", "ignore", "--message", &id],
        vec![
            "message",
            "reply",
            "--message",
            &id,
            "--text",
            "Late answer",
        ],
    ] {
        let refused = command(&args).await.unwrap();
        assert!(!refused.status.success(), "{refused:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.stdout).unwrap()["error"]["details"]["reply_state"],
            "ignored"
        );
    }
    let cancel = command(&["message", "cancel", "--message", &id])
        .await
        .unwrap();
    let cancel: Value = serde_json::from_slice(&cancel.stdout).unwrap();
    let item = &cancel["result"]["items"][0];
    assert_eq!(item["reply_state"], "ignored");
    assert_ne!(item["outcome"], "reply_cancelled");
    assert_ne!(item["outcome"], "cancelled");

    let mut wait_seen = false;
    let mut notice_seen = false;
    crate::test_watchdog::watchdog("named Ask wait result and sender notice", async {
        while !(wait_seen && notice_seen) {
            let request = fixture.incoming.recv().await.expect("model request");
            for item in request.body["input"].as_array().unwrap() {
                if item["type"] == "function_call_output"
                    && let Some(tool) = item["output"]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    && let Some(wait) = tool["output"]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Value>(s.trim()).ok())
                    && wait["result"]["matched"] == conditions
                {
                    assert_eq!(tool["exit_code"], 0);
                    assert_eq!(wait["operation_id"], operation);
                    let snapshot = &wait["result"]["snapshot"]["conditions"][0];
                    assert_eq!(snapshot["state"], "ignored");
                    assert_eq!(snapshot["at"], at);
                    wait_seen = true;
                }
                if let Some(content) = item["content"].as_array() {
                    for text in content.iter().filter_map(|part| part["text"].as_str()) {
                        if let Some(event) = text
                            .strip_prefix("Shellboy event v1: ")
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            && event["kind"] == "reply_outcome"
                            && event["payload"]["message_id"] == id
                        {
                            assert_eq!(event["payload"]["state"], "ignored");
                            notice_seen = true;
                        }
                    }
                }
            }
            request.reply.send(answer("Observed.")).unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("named Ask {id}: wait={wait_seen}, notice={notice_seen}"));
    let thread_ask = command(&[
        "message",
        "ask",
        "--thread",
        &active.thread_id,
        "--text",
        "Separate Thread Ask",
    ])
    .await
    .unwrap();
    assert!(thread_ask.status.success(), "{thread_ask:?}");
    let thread_ask: Value = serde_json::from_slice(&thread_ask.stdout).unwrap();
    let refused = command(&[
        "message",
        "ignore",
        "--message",
        thread_ask["result"]["message_id"].as_str().unwrap(),
    ])
    .await
    .unwrap();
    assert!(!refused.status.success(), "{refused:?}");
    let refusal: Response<Value> = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(refusal.error.unwrap().code, ErrorCode::InvalidArgument);
    let thread_ask_id = thread_ask["result"]["message_id"].as_str().unwrap();
    let saved = command(&["message", "get", "--message", thread_ask_id])
        .await
        .unwrap();
    assert!(saved.status.success(), "{saved:?}");
    let saved: Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(saved["result"]["reply"]["state"], "pending");

    fixture.close().await;
}

/// #441: exec in reply mode; the recipient asks back (`--to claude`) and ends
/// its Run, leaving the duty `awaiting_own_ask` (#433). Returns once exec waits
/// for that duty's reply: (exec, duty, the recipient's ask).
async fn exec_waiting_on_an_ask_back(
    fixture: &mut Fixture,
) -> (JoinHandle<Output>, String, String) {
    let (accepted, first) = fixture.active().await;
    // A scalar result keeps the model's shell reply free of quoted JSON.
    let schema = fixture.root.path().join("integer.json");
    std::fs::write(&schema, br#"{"type":"integer"}"#).unwrap();
    let mut command = fixture.command_mode(&schema, "reply");
    command.arg("--thread").arg(&accepted.thread_id).arg("work");
    let mut child = spawn(command);
    fixture.queued_exec(&accepted.thread_id).await;
    let thread = accepted.thread_id.clone();
    let duty: String = fixture
        .owner
        .db
        .call(move |db| Ok(exec_message_id(db, &thread)))
        .await
        .unwrap();
    // The exec request is admitted at the next boundary; then the model asks back.
    first.reply.send(tool_call("echo boundary")).unwrap();
    fixture
        .next(&mut child)
        .await
        .reply
        .send(cli_call(&[
            "message",
            "ask",
            "--to",
            "claude",
            "--text",
            "Which option?",
        ]))
        .unwrap();
    fixture
        .next(&mut child)
        .await
        .reply
        .send(answer("Asked Claude; waiting."))
        .unwrap();
    // The saved Run-ended fact, then one read of the duty it left open.
    let run = accepted.run_id.clone().unwrap();
    let ended = crate::test_watchdog::watchdog(
        "recipient Run ended",
        fixture.control.request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: run.clone(),
                }],
                timeout_ms: 60_000,
            }),
        )),
    )
    .await
    .unwrap();
    assert!(ended.ok, "{:?}", ended.error);
    assert_eq!(ended.result.unwrap()["status"], "satisfied");
    let saved = duty.clone();
    let (run_state, reply_state, question): (String, String, String) = fixture
        .owner
        .db
        .call(move |db| {
            let run_state: String =
                db.query_row("SELECT state FROM run WHERE id=?1", [&run], |r| r.get(0))?;
            let reply = shellboy::control::db::message_details(db, &saved)?
                .reply
                .unwrap();
            Ok((
                run_state,
                reply["state"].as_str().unwrap().to_owned(),
                reply["blocking_message_id"].as_str().unwrap().to_owned(),
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        (run_state.as_str(), reply_state.as_str()),
        ("completed", "awaiting_own_ask")
    );
    // exec classified the duty as open and now waits for its reply.
    fixture.reply_wait_issued(&duty).await;
    assert!(
        !child.is_finished(),
        "exec must keep waiting while the duty is open"
    );
    (child, duty, question)
}

/// #441: the duty stays open while the recipient awaits its own ask, so exec
/// keeps waiting until the recipient's reply after the answer arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_mode_waits_while_the_recipient_awaits_its_own_ask() {
    let mut fixture = Fixture::new().await;
    let (mut child, duty, question) = exec_waiting_on_an_ask_back(&mut fixture).await;

    // The answer starts a later Run, whose model replies to the duty.
    let answered = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageReply(MessageReplyArgs::Text {
                message_id: question,
                text: "Option A".into(),
                sender_label: None,
            }),
        ))
        .await;
    assert!(answered.ok, "{:?}", answered.error);
    fixture
        .next(&mut child)
        .await
        .reply
        .send(cli_call(&[
            "message",
            "reply",
            "--message",
            &duty,
            "--text",
            "42",
        ]))
        .unwrap();
    let output = crate::test_watchdog::watchdog("reply result", child)
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!(42)
    );
    // exec returned on the reply itself; the recipient's Turn then ends.
    crate::test_watchdog::watchdog("recipient end", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap()
        .reply
        .send(answer("Replied."))
        .unwrap();
    fixture.close().await;
}

/// #441: a terminal state arriving in the reply wait's own snapshot ends exec
/// with exit 4 naming it; no further read is needed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_mode_reports_a_cancelled_duty_from_the_wait_snapshot() {
    let mut fixture = Fixture::new().await;
    let (child, duty, _) = exec_waiting_on_an_ask_back(&mut fixture).await;
    let reads = fixture.count("MessageGet");
    let cancelled = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageCancel(MessageCancelArgs {
                message_ids: vec![duty],
            }),
        ))
        .await;
    assert!(cancelled.ok, "{:?}", cancelled.error);
    let output = crate::test_watchdog::watchdog("cancelled result", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("reply_unavailable"), "{stderr}");
    assert!(stderr.contains("cancelled"), "{stderr}");
    assert_eq!(
        fixture.count("MessageGet"),
        reads,
        "the wait snapshot decides"
    );
    fixture.close().await;
}

async fn model_request(fixture: &mut Fixture) -> Incoming {
    crate::test_watchdog::watchdog("model request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap()
}
async fn reply_state(fixture: &Fixture, duty: &str) -> String {
    let duty = duty.to_owned();
    fixture
        .owner
        .db
        .call(move |db| {
            Ok(shellboy::control::db::message_details(db, &duty)?
                .reply
                .unwrap()["state"]
                .as_str()
                .unwrap()
                .to_owned())
        })
        .await
        .unwrap()
}
/// The latest shell tool result in a model request: its exit code and exec's
/// typed stderr diagnostic.
fn exec_tool_result(body: &Value) -> (i64, Value) {
    let result: Value = body["input"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|item| item["type"] == "function_call_output")
        .and_then(|item| serde_json::from_str(item["output"].as_str()?).ok())
        .unwrap_or_else(|| panic!("no tool result in {body}"));
    let diagnostic = result["output"]
        .as_str()
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["command"] == "exec")
        .unwrap_or_else(|| panic!("no exec diagnostic in {result}"));
    (result["exit_code"].as_i64().unwrap(), diagnostic)
}
/// #441: input for the Thread whose shell runs exec interrupts the reply wait
/// after the duty was reopened; exec exits 5 `interrupted` for that message
/// and the duty stays open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_mode_interruption_after_a_reopen_leaves_the_duty_open() {
    let mut fixture = Fixture::new().await;
    let created = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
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
        ))
        .await;
    assert!(created.ok, "{:?}", created.error);
    let recipient = created.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let schema = fixture.root.path().join("integer.json");
    std::fs::write(&schema, br#"{"type":"integer"}"#).unwrap();
    // The caller's model runs exec in its own shell, so exec carries its Origin.
    let (caller, first) = fixture.active().await;
    first
        .reply
        .send(cli_call(&[
            "exec",
            "--result",
            "reply",
            "--schema",
            schema.to_str().unwrap(),
            "--thread",
            &recipient,
            "work",
        ]))
        .unwrap();
    // The recipient asks back and ends its Run with the duty awaiting that ask.
    model_request(&mut fixture)
        .await
        .reply
        .send(cli_call(&[
            "message",
            "ask",
            "--to",
            "claude",
            "--text",
            "Which option?",
        ]))
        .unwrap();
    model_request(&mut fixture)
        .await
        .reply
        .send(answer("Asked Claude; waiting."))
        .unwrap();
    let target = recipient.clone();
    let duty: String = fixture
        .owner
        .db
        .call(move |db| {
            Ok(receipt_ids(db, Some(&target))
                .into_iter()
                .find(|id| {
                    shellboy::control::db::message_details(db, id)
                        .unwrap()
                        .expect_reply
                })
                .expect("fixture has no reply-expected message"))
        })
        .await
        .unwrap();
    // exec saw the Run end with the duty open and now waits for its reply.
    fixture.reply_wait_issued(&duty).await;
    assert_eq!(reply_state(&fixture, &duty).await, "awaiting_own_ask");
    let saved = duty.clone();
    let question: String = fixture
        .owner
        .db
        .call(move |db| {
            Ok(shellboy::control::db::message_details(db, &saved)?
                .reply
                .unwrap()["blocking_message_id"]
                .as_str()
                .unwrap()
                .to_owned())
        })
        .await
        .unwrap();
    // The answer reopens the duty for a later recipient Run, held here.
    let answered = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageReply(MessageReplyArgs::Text {
                message_id: question,
                text: "Option A".into(),
                sender_label: None,
            }),
        ))
        .await;
    assert!(answered.ok, "{:?}", answered.error);
    let held = model_request(&mut fixture).await;
    assert_eq!(reply_state(&fixture, &duty).await, "pending");
    // Input for the caller's Thread interrupts exec's wait.
    let input = fixture
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                fixture.owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(caller.thread_id.clone()),
                text: "new input".into(),
            }),
        ))
        .await;
    assert!(input.ok, "{:?}", input.error);
    let after = model_request(&mut fixture).await;
    let (exit, diagnostic) = exec_tool_result(&after.body);
    assert_eq!(exit, 5, "{diagnostic}");
    assert_eq!(diagnostic["status"], "interrupted", "{diagnostic}");
    assert_eq!(diagnostic["message_id"], duty.as_str(), "{diagnostic}");
    // The state comes from the owner's snapshot at the interruption, not the
    // saved awaiting_own_ask exec read before its wait.
    assert_eq!(diagnostic["reply_state"], "pending", "{diagnostic}");
    assert_eq!(
        reply_state(&fixture, &duty).await,
        "pending",
        "the duty stays open"
    );
    after.reply.send(answer("Handled.")).unwrap();
    // The held recipient Run replies, then ends.
    held.reply
        .send(cli_call(&[
            "message",
            "reply",
            "--message",
            &duty,
            "--text",
            "42",
        ]))
        .unwrap();
    model_request(&mut fixture)
        .await
        .reply
        .send(answer("Replied."))
        .unwrap();
    fixture.close().await;
}

/// #446: the Run-end and Turn-end waits follow the reply wait's rule. One
/// wait is sent for the open target; the owner's `interrupted` (here, input for
/// the Thread whose shell runs exec) ends exec's observation with exit 5, and
/// the target stays open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_mode_interruption_sends_one_wait_and_leaves_the_target_running() {
    for (mode, field) in [("turn-end", "turn_id"), ("run-end", "run_id")] {
        let mut fixture = Fixture::new().await;
        let created = fixture
            .control
            .request(Request::new(
                format!(
                    "{}:{}",
                    fixture.owner.operation_epoch.current(),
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
            ))
            .await;
        assert!(created.ok, "{:?}", created.error);
        let recipient = created.result.unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let schema = fixture.schema();
        let (caller, first) = fixture.active().await;
        first
            .reply
            .send(cli_call(&[
                "exec",
                "--result",
                mode,
                "--schema",
                schema.to_str().unwrap(),
                "--thread",
                &recipient,
                "work",
            ]))
            .unwrap();
        // The recipient's Turn stays running on its held model request.
        let held = model_request(&mut fixture).await;
        let input = fixture
            .control
            .request(Request::new(
                format!(
                    "{}:{}",
                    fixture.owner.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(caller.thread_id.clone()),
                    text: "new input".into(),
                }),
            ))
            .await;
        assert!(input.ok, "{:?}", input.error);
        let after = model_request(&mut fixture).await;
        let (exit, diagnostic) = exec_tool_result(&after.body);
        assert_eq!(exit, 5, "{mode}: {diagnostic}");
        assert_eq!(diagnostic["status"], "interrupted", "{mode}: {diagnostic}");
        // Exactly one wait went to the owner, of the kind the mode requires.
        let sent = fixture.wait_conditions.lock().unwrap().clone();
        let (target, kind) = match (mode, sent.as_slice()) {
            ("turn-end", [WaitCondition::TurnCompleted { turn_id }]) => (turn_id.clone(), "turn"),
            ("run-end", [WaitCondition::RunEnded { run_id }]) => (run_id.clone(), "run"),
            _ => panic!("{mode}: one {field} wait expected, got {sent:?}"),
        };
        assert_eq!(diagnostic[field], target.as_str(), "{mode}: {diagnostic}");
        let id = target.clone();
        let (thread, state): (String, String) = fixture
            .owner
            .db
            .call(move |db| {
                Ok(db.query_row(
                    &format!("SELECT thread_id,state FROM {kind} WHERE id=?1"),
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(thread, recipient, "{mode}: the recipient's {kind}");
        let live = if kind == "turn" { "running" } else { "live" };
        assert_eq!(state, live, "{mode}: the target stays open");
        after.reply.send(answer("Handled.")).unwrap();
        held.reply.send(answer(r#"{"value":"done"}"#)).unwrap();
        fixture.close().await;
    }
}

// ---- shellboy chat: thin client over the same owner RPCs ----

fn chat_command(fixture: &Fixture, args: &[&str]) -> tokio::process::Command {
    chat_command_at(fixture.root.path(), args)
}
fn chat_command_at(root: &Path, args: &[&str]) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
    command
        .arg("--data-dir")
        .arg(root.join("data"))
        .arg("chat")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}
fn tool_call(command: &str) -> String {
    http(
        200,
        json!({"id":"chat-tool","status":"completed","output":[{"type":"function_call","call_id":"chat-call","name":"shell","arguments":json!({"command":command}).to_string()}]}),
    )
}
fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("not JSON: {l}")))
        .collect()
}
fn receipt_ids(db: &rusqlite::Connection, thread: Option<&str>) -> Vec<String> {
    db.prepare("SELECT message_node_id FROM receipt WHERE ?1 IS NULL OR target_thread_id=?1 ORDER BY rowid")
        .unwrap()
        .query_map([thread], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}
fn receipt_senders(
    db: &rusqlite::Connection,
    thread: Option<&str>,
) -> Vec<shellboy_protocol::sender::MessageSender> {
    receipt_ids(db, thread)
        .iter()
        .map(|id| {
            shellboy::control::db::message_details(db, id)
                .unwrap()
                .sender
        })
        .collect()
}
fn exec_message_id(db: &rusqlite::Connection, thread: &str) -> String {
    receipt_ids(db, Some(thread))
        .into_iter()
        .find(|id| {
            shellboy::control::db::message_details(db, id)
                .unwrap()
                .sender
                .label
                .as_deref()
                == Some("shellboy exec")
        })
        .expect("fixture has no exec message")
}
async fn senders(fixture: &Fixture) -> Vec<String> {
    fixture
        .owner
        .db
        .call(|db| {
            Ok(receipt_senders(db, None)
                .iter()
                .map(|s| {
                    serde_json::to_value(s.kind)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect())
        })
        .await
        .unwrap()
}
fn chat_options(tty_json: bool) -> shellboy::chat_client::ChatOptions {
    shellboy::chat_client::ChatOptions {
        thread_id: None,
        create: shellboy::cli::ThreadCreateOptions {
            agents: None,
            cwd: None,
            connection: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        },
        json: tty_json,
        until: shellboy::exec_client::ResultMode::TurnEnd,
        timeout_ms: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_piped_json_session_with_tool_progress_and_multiline_input() {
    let mut fixture = Fixture::new().await;
    let mut command = chat_command(&fixture, &["--json"]);
    let mut child = command.spawn().unwrap();
    // Message 1 is one line; message 2 continues over a trailing backslash; /exit ignores the rest.
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"first question\nsecond \\\nline two\n/exit\nignored\n")
        .await
        .unwrap();
    let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
    let first = fixture.next(&mut child).await;
    assert!(first.body.to_string().contains("first question"));
    first
        .reply
        .send(tool_call("echo chat-tool-output"))
        .unwrap();
    let after_tool = fixture.next(&mut child).await;
    after_tool.reply.send(answer("answer one")).unwrap();
    let second = fixture.next(&mut child).await;
    assert!(
        second.body.to_string().contains("second \\nline two"),
        "{}",
        second.body
    );
    second.reply.send(answer("answer two")).unwrap();
    let output = crate::test_watchdog::watchdog("chat json", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let lines = json_lines(&output);
    let types: Vec<&str> = lines.iter().map(|l| l["type"].as_str().unwrap()).collect();
    let pos = |t: &str| {
        types
            .iter()
            .position(|x| *x == t)
            .unwrap_or_else(|| panic!("{t} missing in {types:?}"))
    };
    assert!(pos("thread") < pos("message_accepted"));
    assert!(pos("tool_started") < pos("tool_finished"));
    assert!(pos("tool_finished") < pos("end_message"));
    let ends: Vec<&Value> = lines
        .iter()
        .filter(|l| l["type"] == "end_message")
        .collect();
    assert_eq!(ends.len(), 2);
    assert_eq!(ends[0]["text"], "answer one");
    assert_eq!(ends[1]["text"], "answer two");
    let finished = lines.iter().find(|l| l["type"] == "tool_finished").unwrap();
    assert_eq!(finished["exit_code"], 0);
    assert!(
        finished["summary"]
            .as_str()
            .unwrap()
            .contains("echo chat-tool-output")
    );
    for line in &lines {
        for key in [
            "thread_id",
            "run_id",
            "turn_id",
            "message_id",
            "execution_id",
            "node_id",
            "state",
            "summary",
            "exit_code",
            "at",
            "text",
        ] {
            assert!(line.get(key).is_some(), "{key} missing in {line}");
        }
    }
    assert_eq!(ends[0]["thread_id"], lines[0]["thread_id"]);
    assert!(ends[0]["node_id"].is_string() && ends[0]["turn_id"].is_string());
    // Piped stdin is not a terminal: external_cli.
    assert_eq!(
        senders(&fixture).await,
        vec!["external_cli", "external_cli"]
    );
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_terminal_input_records_human_and_prints_progress_and_plain_end_message() {
    let mut fixture = Fixture::new().await;
    let (_signal, interrupts) = mpsc::channel(4);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let task = tokio::spawn(async move {
        let mut out: Vec<u8> = Vec::new();
        let result = shellboy::chat_client::run(
            chat_options(false),
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(&b"hello\n"[..]),
            &mut out,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: true,
                interrupts,
            },
        )
        .await;
        (result, out)
    });
    let first = crate::test_watchdog::watchdog("chat human first", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    first.reply.send(tool_call("echo human-tool")).unwrap();
    let second = crate::test_watchdog::watchdog("chat human second", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    second
        .reply
        .send(answer("**plain** reply\x1b[31m"))
        .unwrap();
    let (result, out) = crate::test_watchdog::watchdog("chat human", task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap(), 0);
    let out = String::from_utf8(out).unwrap();
    println!("--- sample chat session (terminal) ---\n{out}--- end ---");
    assert!(out.starts_with("> "), "{out}");
    assert!(out.contains("[thread] "));
    assert!(out.contains("[turn] completed"));
    assert!(out.contains("[tool] echo human-tool"), "{out}");
    assert!(out.contains("[tool] exited, exit 0"), "{out}");
    assert!(
        out.contains("**plain** reply"),
        "Markdown stays unrendered: {out}"
    );
    assert!(!out.contains('\x1b'), "no escape sequences are printed");
    assert_eq!(senders(&fixture).await, vec!["human"]);
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_ctrl_c_stops_the_run_then_second_ctrl_c_leaves() {
    let mut fixture = Fixture::new().await;
    let (signal, interrupts) = mpsc::channel(4);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let task = tokio::spawn(async move {
        let mut out: Vec<u8> = Vec::new();
        let result = shellboy::chat_client::run(
            chat_options(false),
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(&b"long work\n"[..]),
            &mut out,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await;
        (result, out)
    });
    // The model request stays unanswered, so the Run is live.
    let pending = crate::test_watchdog::watchdog("chat ctrl-c request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    signal.send(()).await.unwrap();
    let (result, out) = crate::test_watchdog::watchdog("chat ctrl-c", task)
        .await
        .unwrap()
        .unwrap();
    let out = String::from_utf8(out).unwrap();
    println!("--- sample chat session (Ctrl+C) ---\n{out}--- end ---");
    assert_eq!(
        result.unwrap(),
        4,
        "a stopped Run is an abnormal end: {out}"
    );
    assert!(out.contains("[stop] stopping the Run"), "{out}");
    assert!(
        out.contains("ended as stopped") || out.contains("[turn] stopped"),
        "{out}"
    );
    drop(pending);
    // Ctrl+C at the prompt leaves chat without sending anything.
    let (signal, interrupts) = mpsc::channel(4);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    signal.send(()).await.unwrap();
    signal.send(()).await.unwrap();
    let (result, out) = crate::test_watchdog::watchdog("chat double ctrl-c", async move {
        let mut out: Vec<u8> = Vec::new();
        let result = shellboy::chat_client::run(
            chat_options(false),
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(&b"more work\n"[..]),
            &mut out,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await;
        (result, out)
    })
    .await
    .unwrap();
    // Interrupts queued before any prompt read exit the client at the prompt.
    assert_eq!(result.unwrap(), 0);
    assert!(
        out.is_empty(),
        "an interrupt at the prompt leaves before sending"
    );
    fixture.close().await;
}

#[tokio::test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Checks the client timeout or follow handoff against the explicitly paused clock"
)]
async fn chat_timeout_exits_five_without_stopping_work() {
    use clap::Parser;
    use shellboy::cli::{Cli, CliCommand};

    let mut fixture = Fixture::new().await;
    let cli = Cli::try_parse_from(["shellboy", "chat", "--json", "--timeout-ms", "500"]).unwrap();
    let Some(CliCommand::Chat(options)) = cli.command else {
        panic!("expected the chat command");
    };
    let budget = std::time::Duration::from_millis(options.timeout_ms.unwrap());
    let (gate, held) = oneshot::channel();
    *fixture.follow_gate.lock().unwrap() = Some(gate);
    fixture
        .resync_next
        .store(true, std::sync::atomic::Ordering::SeqCst);

    tokio::time::pause();
    let at = tokio::time::Instant::now();
    // Tokio disables automatic clock advances while a blocking task is active.
    // The watchdog also releases this guard if a gated observation never arrives.
    let (resume, frozen) = std::sync::mpsc::channel();
    let clock_guard = tokio::task::spawn_blocking(move || {
        crate::test_watchdog::blocking_recv("chat clock guard", &frozen)
    });
    let (_signal, interrupts) = mpsc::channel(1);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let chat = tokio::spawn(async move {
        let mut out = Vec::new();
        let result = shellboy::chat_client::run(
            options,
            &shellboy::ipc::Client::published(data),
            &cwd,
            None,
            tokio::io::BufReader::new(&b"slow work\n"[..]),
            &mut out,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await;
        (result, out)
    });
    let (_, release) = crate::test_watchdog::watchdog("chat follows its admitted Turn", held)
        .await
        .unwrap()
        .unwrap();
    let pending =
        crate::test_watchdog::watchdog("provider request before expiry", fixture.incoming.recv())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(tokio::time::Instant::now(), at);
    // Resync only asks chat to read again; it cannot account for exit 5.
    tokio::time::advance(budget).await;
    release.send(()).unwrap();
    let (exit, out) = crate::test_watchdog::watchdog("chat exits after controlled expiry", chat)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(exit.unwrap(), 5);
    assert_eq!(tokio::time::Instant::now() - at, budget);
    tokio::time::resume();
    resume.send(()).unwrap();
    clock_guard.await.unwrap().unwrap();
    let timeout = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|line| line["type"] == "notice" && line["state"] == "timeout")
        .expect("chat reports the expiry");
    let turn_id = timeout["turn_id"].as_str().unwrap().to_owned();

    // Only answer the provider after chat has returned. The owner must still
    // commit a normal completion for the exact Turn chat stopped following.
    pending.reply.send(answer("finished after chat")).unwrap();
    let client = shellboy::ipc::Client::published(fixture.root.path().join("data"));
    let completed = crate::test_watchdog::watchdog(
        "owner commits the Turn after chat exits",
        client.call(
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::TurnCompleted { turn_id }],
                timeout_ms: 60_000,
            }),
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(completed.ok, "{:?}", completed.error);
    let saved = completed.result.unwrap();
    assert_eq!(saved["status"], "satisfied");
    let turn = &saved["snapshot"]["conditions"][0];
    assert_eq!(turn["turn_id"], timeout["turn_id"]);
    assert_eq!(turn["state"], "completed");
    assert!(turn["end_message_node_id"].is_string());
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_run_end_mode_waits_for_the_run_and_reports_abnormal_end_as_four() {
    let mut fixture = Fixture::new().await;
    let mut command = chat_command(&fixture, &["--json", "--until", "run-end"]);
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"work\n")
        .await
        .unwrap();
    let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
    let first = fixture.next(&mut child).await;
    first.reply.send(answer("run done")).unwrap();
    let output = crate::test_watchdog::watchdog("chat run-end", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let lines = json_lines(&output);
    assert!(
        lines
            .iter()
            .any(|l| l["type"] == "end_message" && l["text"] == "run done")
    );
    // A provider failure leaves the Turn without an end message: exit 4.
    let mut command = chat_command(
        &fixture,
        &[
            "--json",
            "--thread",
            lines[0]["thread_id"].as_str().unwrap(),
        ],
    );
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"again\n")
        .await
        .unwrap();
    let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
    let second = fixture.next(&mut child).await;
    second
        .reply
        .send(http(
            400,
            json!({"error":{"message":"bad request","type":"invalid_request_error"}}),
        ))
        .unwrap();
    let output = crate::test_watchdog::watchdog("chat failed turn", child)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(json_lines(&output).iter().any(|l| l["type"] == "notice"));
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_without_owner_exits_six_and_suggests_serve() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("data")).unwrap();
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--data-dir")
        .arg(root.path().join("data"))
        .arg("chat")
        .current_dir(root.path())
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(6), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("shellboy serve"));
}

#[derive(Clone, Default)]
struct SharedOut {
    bytes: Arc<std::sync::Mutex<Vec<u8>>>,
    written: Arc<tokio::sync::Notify>,
}
impl std::io::Write for SharedOut {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.bytes.lock().unwrap().extend_from_slice(bytes);
        self.written.notify_waiters();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl SharedOut {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
    }
    async fn until_contains(&self, needle: &str) {
        crate::test_watchdog::watchdog("chat displays expected output", async {
            loop {
                let written = self.written.notified();
                if self.text().contains(needle) {
                    break;
                }
                written.await;
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_run_end_provider_failure_and_recovery_wait_end_with_four_not_a_polling_loop() {
    for status in [400u16, 500] {
        let mut fixture = Fixture::new().await;
        let mut command = chat_command(&fixture, &["--json", "--until", "run-end"]);
        let mut child = command.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"work\n")
            .await
            .unwrap();
        let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
        let request = fixture.next(&mut child).await;
        request
            .reply
            .send(http(
                status,
                json!({"error":{"message":"synthetic","type":"server_error"}}),
            ))
            .unwrap();
        let output = crate::test_watchdog::watchdog("chat run-end failure", child)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(output.status.code(), Some(4), "{status}: {output:?}");
        let lines = json_lines(&output);
        let notices: Vec<&Value> = lines.iter().filter(|l| l["type"] == "notice").collect();
        println!(
            "status {status}: {:?}",
            notices
                .iter()
                .map(|n| n["state"].clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(notices.len(), 1, "exactly one notice: {lines:?}");
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_existing_turn_message_that_is_not_applied_is_a_held_notice() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let (requests, mut incoming) = mpsc::channel::<shellboy::ipc::Invocation>(4);
    let server = LocalServer::bind(&owner, requests).await.unwrap();
    let dispatcher = tokio::spawn(async move {
        // This is a CLI rendering witness: return one exact held receipt
        // for the submitted message, independent of a finished existing Turn.
        const THREAD: &str = "aaaaaaaa-0000-4000-8000-000000000001";
        const RUN: &str = "aaaaaaaa-0000-4000-8000-000000000002";
        const TURN: &str = "aaaaaaaa-0000-4000-8000-000000000003";
        const MESSAGE: &str = "aaaaaaaa-0000-4000-8000-000000000004";
        let mut supplied_held = false;
        while let Some(call) = incoming.recv().await {
            let result = match call.request.command {
                Command::ThreadList(_) => json!({"items": []}),
                Command::ThreadCreate(_) => json!({"thread_id": THREAD}),
                Command::EventsWait(args) if args.change_cursor.is_none() => json!({
                    "status":"baseline", "change_cursor":"fixture", "changes":[], "more":false,
                    "config_changed":false, "index_changed":false, "retention_changed":false
                }),
                Command::MessageSend(args) => {
                    assert_eq!(args.thread_id.as_deref(), Some(THREAD));
                    assert_eq!(args.text, "added");
                    json!({"message_id": MESSAGE,"thread_id": THREAD,"run_id": RUN,
                        "turn_id": TURN,"delivery_status":"accepted","assignment":"existing_turn"})
                }
                Command::TurnGet(args) => {
                    assert_eq!(args.turn_id, TURN);
                    json!({"turn_id":TURN,"run_id":RUN,"thread_id":THREAD,"state":"completed",
                        "context":{"state":"completed"},"end_message_node_id":"unrelated-answer"})
                }
                Command::ShellList(_) => json!({"items": []}),
                Command::MessageGet(args) => {
                    assert_eq!(args.message_id, MESSAGE);
                    assert!(!supplied_held);
                    supplied_held = true;
                    json!({"message_id":MESSAGE,"thread_id":THREAD,"delivery_status":"held",
                        "assignment":"existing_turn","context":{"state":"held"},"sender":{"kind":"external_cli"}})
                }
                other => panic!("unexpected request for held receipt: {other:?}"),
            };
            call.reply
                .send(Response::success(call.request.operation_id, result))
                .unwrap();
        }
        assert!(supplied_held);
    });
    let mut child = chat_command_at(root.path(), &["--json"]).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"added\n")
        .await
        .unwrap();
    let output = crate::test_watchdog::watchdog(
        "chat finishes with one held receipt",
        child.wait_with_output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    let lines = json_lines(&output);
    assert!(
        lines
            .iter()
            .any(|l| l["type"] == "notice" && l["state"] == "held"),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l["type"] == "end_message"),
        "{lines:?}"
    );
    server.shutdown().await.unwrap();
    crate::test_watchdog::watchdog("held receipt dispatcher shutdown", dispatcher)
        .await
        .unwrap()
        .unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_ctrl_c_at_the_prompt_stops_a_run_left_live_by_a_timeout_then_second_leaves() {
    let mut fixture = Fixture::new().await;
    let (signal, interrupts) = mpsc::channel(4);
    let (mut feed, reader) = tokio::io::duplex(1024);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let out = SharedOut::default();
    let mut writer = out.clone();
    let mut options = chat_options(false);
    options.timeout_ms = Some(300);
    let task = tokio::spawn(async move {
        shellboy::chat_client::run(
            options,
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(reader),
            &mut writer,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await
    });
    feed.write_all(b"slow\n").await.unwrap();
    let _pending = crate::test_watchdog::watchdog("chat live request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    out.until_contains("timed out").await;
    signal.send(()).await.unwrap();
    out.until_contains("[stop] stopping the Run that timed out")
        .await;
    signal.send(()).await.unwrap();
    let code = crate::test_watchdog::watchdog("chat leave", task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(code, 5);
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_second_ctrl_c_during_follow_leaves_without_further_stops() {
    let mut fixture = Fixture::new().await;
    let (signal, interrupts) = mpsc::channel(4);
    let (mut feed, reader) = tokio::io::duplex(1024);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let out = SharedOut::default();
    let mut writer = out.clone();
    let task = tokio::spawn(async move {
        shellboy::chat_client::run(
            chat_options(false),
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(reader),
            &mut writer,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await
    });
    feed.write_all(b"work\n").await.unwrap();
    let _pending = crate::test_watchdog::watchdog("chat live request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    signal.send(()).await.unwrap();
    signal.send(()).await.unwrap();
    let code = crate::test_watchdog::watchdog("chat double", task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = out.text();
    println!("{text}");
    assert!(text.contains("[stop] stopping the Run"));
    assert!(code == 0 || code == 4, "{code}");
    drop(feed);
    fixture.close().await;
}

async fn run_chat_in_process(
    fixture: &Fixture,
    input: &'static [u8],
) -> (
    mpsc::Sender<()>,
    JoinHandle<(Result<u8, shellboy::chat_client::ChatError>, Vec<u8>)>,
) {
    let (signal, interrupts) = mpsc::channel(4);
    let data = fixture.root.path().join("data");
    let cwd = fixture.root.path().to_path_buf();
    let task = tokio::spawn(async move {
        let mut out: Vec<u8> = Vec::new();
        let result = shellboy::chat_client::run(
            chat_options(false),
            &shellboy::ipc::Client::published(data.clone()),
            &cwd,
            None,
            tokio::io::BufReader::new(input),
            &mut out,
            shellboy::chat_client::ChatEnv {
                stdin_is_tty: false,
                interrupts,
            },
        )
        .await;
        (result, out)
    });
    (signal, task)
}

#[tokio::test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Checks the client timeout or follow handoff against the explicitly paused clock"
)]
async fn chat_follow_reads_the_turn_after_the_wait_returns() {
    let mut fixture = Fixture::new().await;
    let (gate, held) = oneshot::channel();
    *fixture.follow_gate.lock().unwrap() = Some(gate);
    let (_signal, task) = run_chat_in_process(&fixture, b"long work\n").await;
    let pending =
        crate::test_watchdog::watchdog("chat open provider request", fixture.incoming.recv())
            .await
            .unwrap()
            .unwrap();
    let (args, release) =
        crate::test_watchdog::watchdog("chat's cursor-bearing follow request", held)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(args.thread_ids.len(), 1);
    assert!(args.change_cursor.is_some());
    assert!(args.timeout_ms > 0);
    tokio::time::pause();
    let at = tokio::time::Instant::now();
    pending.reply.send(answer("done")).unwrap();
    release.send(()).unwrap();
    // Keep Tokio's clock frozen while the wall-clock watchdog bounds a hang.
    let watchdog =
        crate::test_watchdog::deadline::Deadline::new("chat finishes after the follow response");
    while !task.is_finished() {
        watchdog.check();
        tokio::task::yield_now().await;
    }
    let (result, out) = task.await.unwrap();
    assert_eq!(tokio::time::Instant::now(), at);
    tokio::time::resume();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(out.contains("done"), "{out}");
    {
        let trace = fixture.seen.lock().unwrap();
        let (held, operation) = trace
            .iter()
            .enumerate()
            .find_map(|(index, event)| event.strip_prefix("FollowHeld:").map(|id| (index, id)))
            .expect("a cursor-bearing follow invocation was held");
        let order: Vec<_> = trace[held + 1..]
            .iter()
            .filter(|event| event.starts_with("FollowReply:") || event.as_str() == "TurnGet")
            .take(2)
            .map(String::as_str)
            .collect();
        assert_eq!(
            order,
            [format!("FollowReply:{operation}").as_str(), "TurnGet"]
        );
    }
    fixture.close().await;
}

// A synthetic `resync_required` (as after an owner restart) makes chat read again and
// continue with the new cursor; the session still shows the tool and the end message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_resync_required_rereads_and_follows_to_the_end() {
    let mut fixture = Fixture::new().await;
    let (_signal, task) = run_chat_in_process(&fixture, b"work with tool\n").await;
    let first = crate::test_watchdog::watchdog("chat resync request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    let (observed, reread) = oneshot::channel();
    assert!(
        fixture
            .resync_read
            .lock()
            .unwrap()
            .replace(observed)
            .is_none()
    );
    fixture
        .resync_next
        .store(true, std::sync::atomic::Ordering::SeqCst);
    first.reply.send(tool_call("echo resync-tool")).unwrap();
    let second = crate::test_watchdog::watchdog("chat resync second", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    // The provider reply is still held: Chat must reread its exact saved Turn
    // after processing ResyncRequired, not merely receive a fixture reply.
    crate::test_watchdog::watchdog("Chat rereads its Turn after resync", reread)
        .await
        .unwrap()
        .unwrap();
    second.reply.send(answer("after resync")).unwrap();
    let (result, out) = crate::test_watchdog::watchdog("chat resync end", task)
        .await
        .unwrap()
        .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(
        !fixture
            .resync_next
            .load(std::sync::atomic::Ordering::SeqCst),
        "the synthetic resync was served"
    );
    assert!(out.contains("echo resync-tool"), "{out}");
    assert!(out.contains("after resync"), "{out}");
    fixture.close().await;
}

// A saved change whose hint never arrives is still picked up: a `timeout` makes chat read
// again. Every hint is swallowed (answered as `timeout`), so the Turn's end is found only
// by the reads that follow each timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_state_change_without_a_hint_is_found_after_a_timeout() {
    let mut fixture = Fixture::new().await;
    fixture
        .swallow_hints
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (_signal, task) = run_chat_in_process(&fixture, b"unhinted work\n").await;
    let pending = crate::test_watchdog::watchdog("chat unhinted request", fixture.incoming.recv())
        .await
        .unwrap()
        .unwrap();
    pending.reply.send(answer("found without a hint")).unwrap();
    let (result, out) = crate::test_watchdog::watchdog("chat unhinted end", task)
        .await
        .unwrap()
        .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(result.unwrap(), 0, "{out}");
    assert!(out.contains("found without a hint"), "{out}");
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_and_exec_resolve_thread_and_parent_prefixes_before_targeting() {
    let mut fixture = Fixture::new().await;
    let created = fixture
        .control
        .request(Request::new(
            format!("{}:prefix-seed", fixture.owner.operation_epoch.current()),
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
        ))
        .await;
    let id = created.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let prefix = &id[..8];
    for (chat, flag) in [
        (true, "--thread"),
        (true, "--parent-thread"),
        (false, "--thread"),
        (false, "--parent-thread"),
    ] {
        let mut command = if chat {
            chat_command(&fixture, &["--json", flag, prefix])
        } else {
            let mut command = fixture.command(&fixture.schema());
            command.args([flag, prefix, "prefix fixture"]);
            command
        };
        let mut child = command.spawn().unwrap();
        if chat {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"prefix fixture\n")
                .await
                .unwrap();
        }
        let mut child = tokio::spawn(async move { child.wait_with_output().await.unwrap() });
        fixture
            .next(&mut child)
            .await
            .reply
            .send(answer(r#"{"value":"ok"}"#))
            .unwrap();
        let output = crate::test_watchdog::watchdog("chat and exec prefix result", child)
            .await
            .unwrap()
            .unwrap();
        assert!(output.status.success(), "{chat} {flag}: {output:?}");
        let selected = if chat {
            json_lines(&output)
                .into_iter()
                .find(|line| line["type"] == "message_accepted")
                .unwrap()["thread_id"]
                .clone()
        } else {
            diagnostic(&output)["thread_id"].clone()
        };
        if flag == "--thread" {
            assert_eq!(selected, id);
        } else {
            let detail = fixture
                .control
                .request(Request::new(
                    format!(
                        "{}:prefix-child-check",
                        fixture.owner.operation_epoch.current()
                    ),
                    Command::ThreadGet(shellboy::protocol::ThreadGetArgs {
                        include_execution: false,
                        thread_id: Some(selected.as_str().unwrap().into()),
                        display: false,
                    }),
                ))
                .await;
            assert_eq!(detail.result.unwrap()["parent_thread_id"], id);
        }
    }
    assert_eq!(fixture.count("IdResolve"), 4);
    fixture.close().await;
}
