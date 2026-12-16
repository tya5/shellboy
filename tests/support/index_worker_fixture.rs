use super::shellboy::{
    config::{Config, Connection},
    index::IndexService,
    storage::DbWorker,
};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;
pub(super) enum Reply {
    Error(u16, &'static str),
    Embed(usize),
    ProtocolError,
    UncodedError(String),
    Wait(oneshot::Sender<()>, oneshot::Receiver<()>, usize),
}
pub(super) struct Proxy {
    pub(super) url: String,
    pub(super) requests: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}
impl Proxy {
    pub(super) async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        let replies = Arc::new(Mutex::new(VecDeque::new()));
        let queued = replies.clone();
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = tokio::select! {_=token.cancelled()=>break,result=listener.accept()=>result.unwrap()};
                // Local fixture responses must not depend on delayed ACK/Nagle
                // timing between tiny header and body writes.
                stream.set_nodelay(true).unwrap();
                let mut bytes = Vec::new();
                let split = loop {
                    let mut buffer = [0; 4096];
                    let n = stream.read(&mut buffer).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buffer[..n]);
                    if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&bytes[..split]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                    })
                    .unwrap();
                while bytes.len() < split + length {
                    let mut buffer = [0; 4096];
                    let n = stream.read(&mut buffer).await.unwrap();
                    bytes.extend_from_slice(&buffer[..n]);
                }
                let request: Value = serde_json::from_slice(&bytes[split..split + length]).unwrap();
                captured.lock().unwrap().push(request.clone());
                let reply = queued
                    .lock()
                    .unwrap()
                    .pop_front()
                    .unwrap_or(Reply::Embed(3));
                let (status, body) = match reply {
                    Reply::ProtocolError => (200, json!({"invalid":"embedding response"})),
                    Reply::UncodedError(message) => (400, json!({"error":{"message":message}})),
                    Reply::Error(status, code) => (
                        status,
                        json!({"error":{"code":code,"message":"synthetic embedding failure"}}),
                    ),
                    other => {
                        let dimension = match other {
                            Reply::Embed(d) => d,
                            Reply::Wait(entered, release, d) => {
                                let _ = entered.send(());
                                let _ = release.await;
                                d
                            }
                            _ => unreachable!(),
                        };
                        let input = request["input"][0].as_str().unwrap();
                        let coordinate = if input.contains("cat") {
                            0
                        } else if input.contains("dog") {
                            1
                        } else {
                            2
                        };
                        let mut vector = vec![0.0; dimension];
                        vector[coordinate.min(dimension - 1)] = 1.0;
                        (200, json!({"data":[{"index":0,"embedding":vector}]}))
                    }
                };
                let body = serde_json::to_vec(&body).unwrap();
                let head = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let mut response = head.into_bytes();
                response.extend_from_slice(&body);
                let _ = stream.write_all(&response).await;
            }
        });
        Self {
            url,
            requests,
            replies,
            cancel,
            task,
        }
    }
    pub(super) fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
    pub(super) fn push(&self, reply: Reply) {
        self.replies.lock().unwrap().push_back(reply);
    }
    pub(super) async fn close(self) {
        self.cancel.cancel();
        self.task.await.unwrap();
    }
}
pub(super) struct Fixture {
    pub(super) _temp: tempfile::TempDir,
    pub(super) db: DbWorker,
    pub(super) service: Arc<IndexService>,
    pub(super) config: Arc<Config>,
    pub(super) proxy: Proxy,
}
impl Fixture {
    /// Legacy behavior for the older tests: every searchable kind is automatic.
    pub(super) async fn new(mut config: Config) -> Self {
        config.indexing.auto_kinds = super::shellboy::config::INDEXABLE_KINDS
            .map(String::from)
            .to_vec();
        Self::with_request_timeout(config, 60_000).await
    }

    pub(super) async fn with_request_timeout(mut config: Config, request_timeout_ms: u64) -> Self {
        let proxy = Proxy::new().await;
        config.connections = BTreeMap::from([(
            "embed".into(),
            Connection {
                base_url: proxy.url.clone(),
                request_timeout_ms,
                ..Connection::default()
            },
        )]);
        config.embedding.connection = Some("embed".into());
        config.embedding.model = Some("embedding-fixture".into());
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("shellboy.db"))
            .await
            .unwrap();
        let config = Arc::new(config);
        let service = IndexService::new(db.clone(), config.clone());
        Self {
            _temp: temp,
            db,
            service,
            config,
            proxy,
        }
    }
    pub(super) async fn node(&self, id: &str, text: &str) {
        self.payload(
            id,
            "user",
            json!({"role":"user","content":[{"type":"input_text","text":text}]}),
        )
        .await;
    }

    pub(super) async fn payload(&self, id: &str, kind: &str, payload: Value) {
        let id = id.to_owned();
        let kind = kind.to_owned();
        let body = payload.to_string();
        let hash = Sha256::digest(body.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        self.db.call(move|db|{db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES(?1,?2,'2026-01-01T00:00:00Z',?3,?4,?5)",params![id,kind,body,body.len()as i64,hash])?;Ok(())}).await.unwrap();
    }

    /// Reads leave their pin rows to the maintenance Pins pass; run it so raw

    pub(super) async fn drain(&self) {
        for _ in 0..1000 {
            if !self
                .service
                .process_one(CancellationToken::new())
                .await
                .unwrap()
            {
                return;
            }
        }
        panic!("index worker did not settle");
    }
    pub(super) async fn close(self) {
        self.db.shutdown().await.unwrap();
        self.proxy.close().await;
    }
}
