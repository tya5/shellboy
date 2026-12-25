use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};

pub(super) type ModelRequest = (Value, oneshot::Sender<Value>);
pub(super) type OwnerFixture = (
    DataOwner,
    Arc<Control>,
    mpsc::UnboundedReceiver<ModelRequest>,
    tokio::task::JoinHandle<()>,
);
pub(super) type Fixture = (
    tempfile::TempDir,
    DataOwner,
    Arc<Control>,
    mpsc::UnboundedReceiver<ModelRequest>,
    tokio::task::JoinHandle<()>,
);
pub(super) async fn fixture() -> Fixture {
    fixture_with_settings("").await
}
pub(super) async fn fixture_with_settings(extra: &str) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let (owner, control, receive, serving) = fixture_in(root.path(), extra).await;
    (root, owner, control, receive, serving)
}
pub(super) async fn fixture_in(root: &std::path::Path, extra: &str) -> OwnerFixture {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (send, receive) = mpsc::unbounded_channel();
    let serving = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let send = send.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let split = loop {
                    let mut part = [0; 4096];
                    let count = stream.read(&mut part).await.unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&part[..count]);
                    if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let length = String::from_utf8_lossy(&bytes[..split])
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                while bytes.len() < split + length {
                    let mut part = [0; 4096];
                    let count = stream.read(&mut part).await.unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&part[..count]);
                }
                let (reply, waiting) = oneshot::channel::<Value>();
                send.send((
                    serde_json::from_slice(&bytes[split..split + length]).unwrap(),
                    reply,
                ))
                .unwrap();
                if let Ok(value) = waiting.await {
                    let body = value.to_string();
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    if stream.write_all(header.as_bytes()).await.is_ok() {
                        let _ = stream.write_all(body.as_bytes()).await;
                    }
                }
            });
        }
    });
    let config = root.join("config.toml");
    // A test that needs another grace states it in `extra`; the default never expires inside a test.
    let grace = if extra.contains("self_reply_grace_ms") {
        ""
    } else {
        "self_reply_grace_ms=60000\n"
    };
    std::fs::write(&config,format!("default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://{address}/v1'\n[io]\nterm_grace_ms=50\ndrain_timeout_ms=100\n{grace}{extra}")).unwrap();
    let owner = DataOwner::start(Some(config), Some(root.join("data")), root.into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.into());
    (owner, control, receive, serving)
}
pub(super) async fn rpc(control: &Arc<Control>, command: Command) -> Value {
    let response = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            command,
        ))
        .await;
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}
pub(super) async fn start(control: &Arc<Control>) -> String {
    let thread = rpc(
        control,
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
    rpc(
        control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,
            human: false,
            sender_label: None,
            deliver: crate::protocol::Deliver::Next,
            thread_id: Some(thread.clone()),
            text: "shell lifecycle fixture".into(),
        }),
    )
    .await;
    thread
}
pub(super) async fn incoming(requests: &mut mpsc::UnboundedReceiver<ModelRequest>) -> ModelRequest {
    crate::test_watchdog::watchdog("synthetic model request", requests.recv())
        .await
        .unwrap()
        .unwrap()
}
#[cfg(unix)]
pub(super) fn tool(command: &str) -> Value {
    json!({"id":"lifecycle-response","status":"completed","output":[{"type":"function_call","call_id":"lifecycle-call","name":"shell","arguments":json!({"command":command,"stdin_open":true,"initial_stdin":"INITIAL"}).to_string()}]})
}
pub(super) fn answer() -> Value {
    json!({"id":"finished","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}]})
}
