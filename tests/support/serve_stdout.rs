use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// Wait for Ready, not merely for the first sign of a startup attempt.
pub(crate) async fn wait_for_serve_ready(stdout: &mut (impl AsyncBufRead + Unpin)) -> Value {
    let mut line = String::new();
    loop {
        line.clear();
        assert!(
            stdout.read_line(&mut line).await.unwrap() > 0,
            "serve stdout closed before ready"
        );
        let value: Value = serde_json::from_str(&line).expect("serve stdout JSON");
        match value["event"].as_str() {
            Some("ready") => return value,
            Some("starting") => {}
            _ => panic!("serve did not become ready: {value}"),
        }
    }
}
