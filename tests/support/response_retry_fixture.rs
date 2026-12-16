//! Automatic Responses retries through a real owner, using only synthetic loopback traffic.
use super::shellboy;
use super::shellboy::{
    app::DataOwner,
    control::{Control, EngineEvent},
    protocol::*,
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

// Fixture progress/cleanup bounds are not product latency assertions.

pub(super) struct Incoming {
    pub(super) body: Value,
    pub(super) reply: oneshot::Sender<Reply>,
}

pub(super) struct Reply {
    pub(super) bytes: Vec<u8>,
    pub(super) hold_open: bool,
}

impl Reply {
    pub(super) fn http(status: u16, content_type: &str, body: &str, extra_headers: &str) -> Self {
        Self {
            bytes: format!(
                "HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra_headers}Connection: close\r\n\r\n{body}",
                body.len()
            )
            .into_bytes(),
            hold_open: false,
        }
    }

    pub(super) fn error(status: u16, extra_headers: &str) -> Self {
        Self::http(
            status,
            "application/json",
            r#"{"error":{"code":"synthetic_failure","message":"fixture"}}"#,
            extra_headers,
        )
    }

    pub(super) fn success() -> Self {
        Self::http(
            200,
            "application/json",
            &json!({"id":"response_retry_fixture","status":"completed","output":[{
                "type":"message","role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"recovered"}]
            }]})
            .to_string(),
            "",
        )
    }

    pub(super) fn partial(body: &str, hold_open: bool) -> Self {
        Self {
            // Deliberately advertise an incomplete body to distinguish transport loss
            // from a clean but invalid Responses document.
            bytes: format!(
                "HTTP/1.1 200 Fixture\r\nContent-Type: text/event-stream\r\nContent-Length: 99999\r\nConnection: close\r\n\r\n{body}"
            )
            .into_bytes(),
            hold_open,
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> Value {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "client closed before the request body");
        bytes.extend_from_slice(&chunk[..count]);
        assert!(bytes.len() < 1024 * 1024, "unexpected fixture request size");
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..index]);
            if head.starts_with("GET /v1/models ") {
                return Value::Null;
            }
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap();
            if bytes.len() >= index + 4 + length {
                return serde_json::from_slice(&bytes[index + 4..index + 4 + length]).unwrap();
            }
        }
    }
}

pub(super) async fn proxy(
    log: std::path::PathBuf,
) -> (String, mpsc::Receiver<Incoming>, JoinHandle<()>) {
    std::fs::write(&log, "").unwrap();
    assert!(
        std::fs::read(&log).unwrap().is_empty(),
        "request JSONL starts at zero rows"
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (sender, receiver) = mpsc::channel(8);
    let task = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let (mut stream, _) = accepted.unwrap();
                    stream.set_nodelay(true).unwrap();
                    let sender = sender.clone();
                    let log = log.clone();
                    connections.spawn(async move {
                        let body = read_request(&mut stream).await;
                        use std::io::Write;
                        writeln!(std::fs::OpenOptions::new().append(true).open(log).unwrap(), "{}", body).unwrap();
                        let (reply, receive) = oneshot::channel();
                        if sender.send(Incoming { body, reply }).await.is_err() {
                            return;
                        }
                        let Ok(reply) = receive.await else { return; };
                        if stream.write_all(&reply.bytes).await.is_ok() && reply.hold_open {
                            let mut byte = [0];
                            let _ = stream.read(&mut byte).await;
                        }
                    });
                }
                completed = connections.join_next(), if !connections.is_empty() => {
                    completed.unwrap().unwrap();
                }
            }
        }
    });
    (url, receiver, task)
}

pub(super) struct Fixture {
    pub(super) _root: tempfile::TempDir,
    pub(super) owner: DataOwner,
    pub(super) control: Arc<Control>,
    pub(super) requests: mpsc::Receiver<Incoming>,
    pub(super) server: JoinHandle<()>,
    pub(super) accepted: MessageAccepted,
}

#[derive(Default)]
pub(super) struct FixtureSettings {
    pub(super) connection: &'static str,
    pub(super) max_tokens: Option<u64>,
    pub(super) max_model_requests: Option<std::num::NonZeroU32>,
}

impl Fixture {
    pub(super) async fn new(retries: u32, max_delay_ms: u64, idle_ms: u64) -> Self {
        Self::with_history(
            retries,
            max_delay_ms,
            idle_ms,
            true,
            None,
            "synthetic retry regression",
        )
        .await
    }

    pub(super) async fn with_history(
        retries: u32,
        max_delay_ms: u64,
        idle_ms: u64,
        trim_enabled: bool,
        seed_chars: Option<usize>,
        text: &str,
    ) -> Self {
        Self::configured(
            retries,
            max_delay_ms,
            idle_ms,
            trim_enabled,
            seed_chars,
            text,
            FixtureSettings::default(),
        )
        .await
    }

    pub(super) async fn configured(
        retries: u32,
        max_delay_ms: u64,
        idle_ms: u64,
        trim_enabled: bool,
        seed_chars: Option<usize>,
        text: &str,
        settings: FixtureSettings,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let (url, requests, server) = proxy(root.path().join("requests.jsonl")).await;
        let config = root.path().join("config.toml");
        let trim_settings = format!("auto_trim_on_disconnect={trim_enabled}\n");
        std::fs::write(
            &config,
            format!(
                "default_connection=\"fixture\"\ndefault_model=\"fixture\"\n[connections.fixture]\nbase_url={url:?}\nresponse_max_retries={retries}\nresponse_retry_max_delay_ms={max_delay_ms}\nstream_idle_timeout_ms={idle_ms}\nresponse_header_timeout_ms={idle_ms}\n{trim_settings}{}", settings.connection
            ),
        )
        .unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let thread = request(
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
        if let Some(max_tokens) = settings.max_tokens {
            request(
                &control,
                Command::ThreadSet(Box::new(ThreadSetArgs {
                    thread_id: Some(thread.clone()),
                    max_tokens: Some(max_tokens.to_string()),
                    ..Default::default()
                })),
            )
            .await;
        }
        if let Some(seed_chars) = seed_chars {
            let target = thread.clone();
            control.store.database.call(move |db| {
                let tx = db.transaction()?;
                shellboy::history::append_node(&tx, &target, "old-large-context", None, "user_message",
                    &json!({"role":"user","content":[{"type":"input_text","text":format!("DENSE_OLD_CONTEXT {}", "x".repeat(seed_chars))}]}), "2026-10-01T00:00:00Z")?;
                shellboy::history::append_node(&tx, &target, "old-answer", None, "assistant_response",
                    &json!({"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"old completed response"}]}]}), "2026-10-01T00:00:01Z")?;
                tx.commit()?;
                Ok(())
            }).await.unwrap();
        }
        let accepted = serde_json::from_value(
            request(
                &control,
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: settings.max_model_requests,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(thread),
                    text: text.into(),
                }),
            )
            .await,
        )
        .unwrap();
        Self {
            _root: root,
            owner,
            control,
            requests,
            server,
            accepted,
        }
    }

    #[track_caller]
    pub(super) fn incoming(&mut self) -> impl std::future::Future<Output = Incoming> + '_ {
        self.incoming_observed()
    }

    #[track_caller]
    pub(super) fn incoming_after_tool(
        &mut self,
    ) -> impl std::future::Future<Output = Incoming> + '_ {
        self.incoming_observed()
    }

    #[track_caller]
    pub(super) fn incoming_observed(&mut self) -> impl std::future::Future<Output = Incoming> + '_ {
        let caller = std::panic::Location::caller();
        async move {
            match crate::test_watchdog::watchdog(
                "tests/response_retries.rs: incoming_with_timeout",
                self.requests.recv(),
            )
            .await
            {
                Ok(Some(value)) => value,
                result => {
                    let diagnostic = crate::test_watchdog::watchdog(
                        "tests/response_retries.rs: incoming_with_timeout",
                        progress(&self.control, self.accepted.turn_id.clone()),
                    )
                    .await;
                    panic!(
                        "HTTP request watchdog at {}:{}; receive={}; saved lifecycle facts={diagnostic:?}",
                        caller.file(),
                        caller.line(),
                        if result.is_err() {
                            "timeout"
                        } else {
                            "sender closed"
                        }
                    );
                }
            }
        }
    }

    pub(super) async fn attempts(&self) -> Vec<(String, Option<Value>)> {
        let turn = self.accepted.turn_id.clone().unwrap();
        self.control.store.database.call(move |db| {
            let rows = db.prepare("SELECT state,CASE WHEN error_json IS NULL THEN NULL ELSE json_set(error_json,'$.rate_observation',json_extract(input_manifest_json,'$.rate_observation')) END FROM model_attempt WHERE turn_id=?1 ORDER BY rowid")?
                .query_map([turn], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows.into_iter().map(|(state, error)| (state, error.map(|value| serde_json::from_str(&value).unwrap()))).collect())
        }).await.unwrap()
    }

    pub(super) async fn reduction_outcomes(&self) -> Vec<Option<String>> {
        let turn = self.accepted.turn_id.clone().unwrap();
        self.control.store.database.call(move |db| {
            db.prepare("SELECT c.outcome FROM model_attempt a LEFT JOIN automatic_compaction c ON c.attempt_id=a.id WHERE a.turn_id=?1 ORDER BY a.rowid")?
                .query_map([turn], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>().map_err(Into::into)
        }).await.unwrap()
    }

    #[track_caller]
    pub(super) fn settled(&self) -> impl std::future::Future<Output = String> + '_ {
        let caller = std::panic::Location::caller();
        let turn = self.accepted.turn_id.clone().unwrap();
        let thread = self.accepted.thread_id.clone();
        let mut events = self.control.subscribe();
        async move {
            let result =
                crate::test_watchdog::watchdog("tests/response_retries.rs: settled", async {
                    loop {
                        let turn = turn.clone();
                        let state: String = self
                            .control
                            .store
                            .database
                            .call(move |db| {
                                Ok(db.query_row(
                                    "SELECT state FROM turn WHERE id=?1",
                                    [turn],
                                    |row| row.get(0),
                                )?)
                            })
                            .await
                            .unwrap();
                        if !matches!(state.as_str(), "preparing" | "running" | "waiting") {
                            return state;
                        }
                        changed(&mut events, &thread, caller).await;
                    }
                })
                .await;
            match result {
                Ok(state) => state,
                Err(_) => {
                    let diagnostic = crate::test_watchdog::watchdog(
                        "tests/response_retries.rs: settled",
                        progress(&self.control, Some(turn)),
                    )
                    .await;
                    panic!(
                        "Turn did not settle within fixture watchdog at {}:{}; saved lifecycle facts={diagnostic:?}",
                        caller.file(),
                        caller.line()
                    );
                }
            }
        }
    }

    #[track_caller]
    pub(super) fn waiting_for_retry(&self) -> impl std::future::Future<Output = ()> + '_ {
        let caller = std::panic::Location::caller();
        let thread = self.accepted.thread_id.clone();
        let mut events = self.control.subscribe();
        async move {
            let result = crate::test_watchdog::watchdog(
                "tests/response_retries.rs: waiting_for_retry",
                async {
                    loop {
                        if self.attempts().await.iter().any(|(state, error)| {
                            state == "failed"
                                && error
                                    .as_ref()
                                    .is_some_and(|value| value.get("automatic_retry").is_some())
                        }) {
                            return;
                        }
                        // The executor publishes Changed after the automatic_retry
                        // transaction commits, before releasing the boundary for backoff.
                        changed(&mut events, &thread, caller).await;
                    }
                },
            )
            .await;
            if result.is_err() {
                let diagnostic = crate::test_watchdog::watchdog(
                    "tests/response_retries.rs: waiting_for_retry",
                    progress(&self.control, self.accepted.turn_id.clone()),
                )
                .await;
                panic!(
                    "Automatic retry was not persisted within fixture watchdog at {}:{}; saved lifecycle facts={diagnostic:?}",
                    caller.file(),
                    caller.line()
                );
            }
        }
    }

    pub(super) async fn no_more_requests(&mut self) {
        assert!(self.requests.try_recv().is_err(), "unexpected HTTP replay");
    }

    #[track_caller]
    pub(super) fn shutdown_control(&self) -> impl std::future::Future<Output = ()> + '_ {
        let caller = std::panic::Location::caller();
        async move {
            match crate::test_watchdog::watchdog(
                "tests/response_retries.rs: close",
                self.control.shutdown(),
            )
            .await
            {
                Ok(result) => result.unwrap(),
                Err(_) => {
                    let diagnostic = crate::test_watchdog::watchdog(
                        "tests/response_retries.rs: close",
                        progress(&self.control, self.accepted.turn_id.clone()),
                    )
                    .await;
                    panic!(
                        "Control shutdown watchdog at {}:{}; saved lifecycle facts={diagnostic:?}",
                        caller.file(),
                        caller.line()
                    );
                }
            }
        }
    }

    pub(super) async fn close(self) {
        self.shutdown_control().await;
        self.close_owner().await;
    }

    #[track_caller]
    pub(super) fn close_owner(self) -> impl std::future::Future<Output = ()> {
        let caller = std::panic::Location::caller();
        async move {
            match crate::test_watchdog::watchdog(
                "tests/response_retries.rs: close",
                self.owner.shutdown(),
            )
            .await
            {
                Ok(result) => result.unwrap(),
                Err(_) => {
                    let diagnostic = crate::test_watchdog::watchdog(
                        "tests/response_retries.rs: close",
                        progress(&self.control, self.accepted.turn_id.clone()),
                    )
                    .await;
                    panic!(
                        "Owner shutdown watchdog at {}:{}; saved lifecycle facts={diagnostic:?}",
                        caller.file(),
                        caller.line()
                    );
                }
            }
            self.server.abort();
            let _ = self.server.await;
        }
    }
}

// Watchdogs are fixture deadlock guards. Failure reports retain bounded saved
// states/phase codes only, never request bodies, raw errors or response text.
async fn progress(
    control: &Control,
    turn: Option<String>,
) -> Result<Value, shellboy::storage::StorageError> {
    control.store.database.call(move |db| {
        let mut state = serde_json::Map::new();
        for (name, query) in [
            ("runs", "SELECT json_object('id',substr(id,1,128),'state',substr(state,1,64),'stop_reason',substr(stop_reason,1,128)) FROM run WHERE (?1 IS NULL OR id=(SELECT run_id FROM turn WHERE id=?1)) ORDER BY rowid DESC LIMIT 8"),
            ("turns", "SELECT json_object('id',substr(id,1,128),'state',substr(state,1,64),'generation',generation,'instruction_snapshot_present',instruction_snapshot_id IS NOT NULL,'recovery_code',substr(json_extract(recovery_reason_json,'$.code'),1,128)) FROM turn WHERE (?1 IS NULL OR id=?1) ORDER BY rowid DESC LIMIT 8"),
            ("attempts", "SELECT json_object('id',substr(id,1,128),'state',substr(state,1,64)) FROM model_attempt WHERE (?1 IS NULL OR turn_id=?1) ORDER BY rowid DESC LIMIT 8"),
        ] {
            let rows = db.prepare(query)?.query_map([turn.as_deref()], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            state.insert(name.into(), json!(rows));
        }
        Ok(Value::Object(state))
    }).await
}
pub(super) async fn changed(
    events: &mut tokio::sync::broadcast::Receiver<EngineEvent>,
    thread: &str,
    caller: &'static std::panic::Location<'static>,
) {
    loop {
        match events.recv().await {
            Ok(EngineEvent::Changed { thread_id, .. }) if thread_id == thread => return,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => return,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => panic!(
                "Fixture event stream closed at {}:{} for Thread {thread}",
                caller.file(),
                caller.line()
            ),
            _ => {}
        }
    }
}
#[track_caller]
pub(super) fn request(
    control: &Arc<Control>,
    command: Command,
) -> impl std::future::Future<Output = Value> + '_ {
    let caller = std::panic::Location::caller();
    async move {
        let response = match crate::test_watchdog::watchdog(
            "tests/response_retries.rs: request",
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
        {
            Ok(response) => response,
            Err(_) => {
                let diagnostic = crate::test_watchdog::watchdog(
                    "tests/response_retries.rs: request",
                    progress(control, None),
                )
                .await;
                panic!(
                    "Control request watchdog at {}:{}; saved lifecycle facts={diagnostic:?}",
                    caller.file(),
                    caller.line()
                );
            }
        };
        assert!(response.ok, "{:?}", response.error);
        response.result.unwrap()
    }
}

pub(super) fn fixture_request_log_lines(f: &Fixture) -> usize {
    std::fs::read_to_string(f._root.path().join("requests.jsonl"))
        .unwrap()
        .lines()
        .count()
}

pub(super) fn terminal_sse(prefix: &str, event: &str, headers: &str) -> Reply {
    Reply::http(
        200,
        "text/event-stream",
        &format!("{prefix}data: {event}\n\n"),
        headers,
    )
}
