//! Loopback SSE transport driven by explicit test events.
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

/// One provider request: chunks written here reach the socket in order; dropping it ends the body.
pub(crate) struct Provider {
    pub(crate) body: Value,
    chunks: mpsc::UnboundedSender<Vec<u8>>,
}
impl Provider {
    pub(crate) fn raw(&self, bytes: impl Into<Vec<u8>>) {
        self.chunks.send(bytes.into()).unwrap();
    }
    pub(crate) fn delta(&self, text: &str) {
        self.raw(sse(
            &json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":text}),
        ));
    }
}
pub(crate) fn sse(value: &Value) -> Vec<u8> {
    format!("data: {value}\n\n").into_bytes()
}

pub(crate) async fn provider() -> (
    String,
    mpsc::Receiver<Provider>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (requests, receive) = mpsc::channel(8);
    let task = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let requests = requests.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut chunk = [0; 8192];
                let body = loop {
                    let Ok(count) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if count == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&chunk[..count]);
                    if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                        let length: usize = head
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|value| value.trim().parse().ok())
                            .unwrap();
                        if bytes.len() >= end + 4 + length {
                            break serde_json::from_slice(&bytes[end + 4..end + 4 + length])
                                .unwrap();
                        }
                    }
                };
                let (chunks, mut written) = mpsc::unbounded_channel::<Vec<u8>>();
                if requests.send(Provider { body, chunks }).await.is_err() {
                    return;
                }
                let head = "HTTP/1.1 200 Fixture\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                if stream.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                while let Some(chunk) = written.recv().await {
                    if stream.write_all(&chunk).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (url, receive, task)
}
