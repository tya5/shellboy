//! Transport deadlines exercised against sockets that remain open deliberately.
use futures_util::{FutureExt, future::join_all};
use serde_json::{Value, json};
use shellboy::{
    config::Connection,
    model::{http::HttpModelClient, response_request},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

async fn read_request(stream: &mut TcpStream) {
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0; 1024];
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "client disconnected before request headers");
        bytes.extend_from_slice(&chunk[..count]);
        assert!(bytes.len() <= 16 * 1024);
        if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
            return;
        }
    }
}

fn headers(status: u16, content_type: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

async fn stalled(
    mut connection: Connection,
    initial: Vec<u8>,
) -> (HttpModelClient, oneshot::Receiver<()>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    connection.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let client = HttpModelClient::for_connection("deadline_fixture", connection).unwrap();
    let (ready, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_request(&mut stream).await;
        stream.write_all(&initial).await.unwrap();
        let _ = ready.send(());
        std::future::pending::<()>().await;
    });
    (client, received, server)
}

fn completed() -> Value {
    json!({"id":"response_deadline_fixture","status":"completed","output":[{
        "type":"message","id":"message_deadline_fixture","role":"assistant",
        "status":"completed","content":[{"type":"output_text","text":"complete"}]
    }]})
}

fn terminal_frame() -> Vec<u8> {
    format!(
        "data: {}\n\n",
        json!({"type":"response.completed","response":completed()})
    )
    .into_bytes()
}

#[tokio::test]
async fn embeddings_deadline_bounds_headers_empty_partial_and_error_bodies() {
    crate::test_watchdog::watchdog("tests/http_deadlines.rs: embeddings_deadline_bounds_headers_empty_partial_and_error_bodies", async {
        let mut empty = headers(200, "application/json");
        let mut partial = empty.clone();
        partial.extend_from_slice(b"{\"data\":[");
        let mut error = headers(503, "application/json");
        error.extend_from_slice(b"{\"error\":");
        let unauthorized = headers(401, "application/json");
        let fixtures = [
            Vec::new(),
            std::mem::take(&mut empty),
            partial,
            error,
            unauthorized,
        ];
        join_all(
            fixtures
                .into_iter()
                .enumerate()
                .map(|(index, initial)| async move {
                    let (client, _, server) = stalled(
                        Connection {
                            request_timeout_ms: 1_000,
                            ..Default::default()
                        },
                        initial,
                    )
                    .await;
                    let error = client
                        .embeddings(
                            "fixture",
                            &["synthetic".into()],
                            None,
                            None,
                            CancellationToken::new(),
                        )
                        .await
                        .unwrap_err();
                    assert_eq!(error.kind, "timeout", "variant {index}: {error}");
                    if index == 3 {
                        assert_eq!(error.status, Some(503));
                    }
                    if index == 4 {
                        assert_eq!(error.status, Some(401));
                    }
                    assert!(
                        error
                            .message
                            .contains("connections.deadline_fixture.request_timeout_ms")
                    );
                    assert!(
                        error
                            .message
                            .contains(if index == 0 { "headers" } else { "body" })
                    );
                    server.abort();
                    let _ = server.await;
                }),
        )
        .await;
    })
    .await
    .expect("embedding requests escaped their deadline");
}

#[tokio::test]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Uses the paused Tokio clock to check model stream deadline and retained text"
)]
async fn stream_timeout_retains_partial_text_and_public_model_events() {
    crate::test_watchdog::watchdog(
        "tests/http_deadlines.rs: stream_timeout_retains_partial_text_and_public_model_events",
        async {
            let event = json!({"type":"response.output_text.delta","delta":"already received"});
            let mut initial = headers(200, "text/event-stream");
            initial.extend_from_slice(format!("data: {event}\n\n").as_bytes());
            let (client, _, server) = stalled(
                Connection {
                    stream_idle_timeout_ms: 500,
                    ..Default::default()
                },
                initial,
            )
            .await;
            let (sender, mut events) = mpsc::channel(4);
            let watchdog =
                crate::test_watchdog::deadline::Deadline::new("client observes partial delta");
            tokio::time::pause();
            let at = tokio::time::Instant::now();
            let response = tokio::spawn(async move {
                client
                    .response(
                        response_request("fixture", vec![], None, false),
                        CancellationToken::new(),
                        Some(sender),
                    )
                    .await
            });
            // Keep the runtime runnable so it cannot auto-advance while the
            // real socket delivers the first delta.
            let observed = loop {
                watchdog.check();
                match events.try_recv() {
                    Ok(event) => break event,
                    Err(mpsc::error::TryRecvError::Empty) => tokio::task::yield_now().await,
                    Err(error) => panic!("stream ended before the delta: {error}"),
                }
            };
            assert_eq!(observed, event);
            assert_eq!(tokio::time::Instant::now(), at);
            tokio::time::advance(std::time::Duration::from_millis(500)).await;
            let failure = response.await.unwrap().unwrap_err();
            tokio::time::resume();
            assert_eq!(failure.error.kind, "timeout");
            assert_eq!(failure.partial_text, "already received");
            assert!(failure.facts.received == shellboy::model::http::ResponseReceived::Output);
            assert!(
                failure
                    .error
                    .message
                    .contains("connections.deadline_fixture.stream_idle_timeout_ms")
            );
            assert!(
                events.recv().await.is_none(),
                "transport observations leaked into public model events"
            );
            server.abort();
            let _ = server.await;
        },
    )
    .await
    .expect("partial stream escaped inactivity timeout");
}

#[tokio::test]
async fn heartbeat_chunks_are_accepted_before_the_terminal_frame() {
    crate::test_watchdog::watchdog(
        "tests/http_deadlines.rs: heartbeat_chunks_are_accepted_before_the_terminal_frame",
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                read_request(&mut stream).await;
                stream
                    .write_all(&headers(200, "text/event-stream"))
                    .await
                    .unwrap();
                for _ in 0..6 {
                    stream.write_all(b": heartbeat\n\n").await.unwrap();
                }
                stream.write_all(&terminal_frame()).await.unwrap();
            });
            let client = HttpModelClient::for_connection(
                "deadline_fixture",
                Connection {
                    base_url: format!("http://{address}/v1"),
                    stream_idle_timeout_ms: 0,
                    ..Default::default()
                },
            )
            .unwrap();
            let (sender, mut events) = mpsc::channel(4);
            let response = client
                .response(
                    response_request("fixture", vec![], None, false),
                    CancellationToken::new(),
                    Some(sender),
                )
                .await
                .unwrap();
            assert_eq!(response.text, "complete");
            assert_eq!(response.raw["id"], completed()["id"]);
            assert_eq!(
                events.recv().await.unwrap(),
                json!({"type":"response.completed","response":completed()})
            );
            assert!(events.recv().await.is_none());
            server.await.unwrap();
        },
    )
    .await
    .expect("healthy heartbeat stream failed to complete");
}

#[tokio::test]
async fn disabled_stream_deadline_still_allows_cancellation() {
    crate::test_watchdog::watchdog(
        "tests/http_deadlines.rs: disabled_stream_deadline_still_allows_cancellation",
        async {
            let (client, ready, server) = stalled(
                Connection {
                    stream_idle_timeout_ms: 0,
                    request_timeout_ms: 1_000,
                    ..Default::default()
                },
                headers(200, "text/event-stream"),
            )
            .await;
            let cancel = CancellationToken::new();
            let task = tokio::spawn({
                let cancel = cancel.clone();
                async move {
                    client
                        .response(
                            response_request("fixture", vec![], None, false),
                            cancel,
                            None,
                        )
                        .await
                }
            });
            ready.await.unwrap();
            cancel.cancel();
            let failure = crate::test_watchdog::watchdog(
                "tests/http_deadlines.rs: disabled_stream_deadline_still_allows_cancellation",
                task,
            )
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
            assert_eq!(failure.error.kind, "cancelled");
            server.abort();
            let _ = server.await;
        },
    )
    .await
    .expect("disabled deadline prevented cancellation");
}

#[tokio::test]
async fn configured_model_catalog_deadline_covers_an_incomplete_body() {
    crate::test_watchdog::watchdog(
        "tests/http_deadlines.rs: configured_model_catalog_deadline_covers_an_incomplete_body",
        async {
            let mut initial = headers(200, "application/json");
            initial.extend_from_slice(b"{\"data\":[");
            let (client, _, server) = stalled(
                Connection {
                    request_timeout_ms: 1_000,
                    ..Default::default()
                },
                initial,
            )
            .await;
            let error = client.models(CancellationToken::new()).await.unwrap_err();
            assert_eq!(error.kind, "timeout");
            assert!(error.message.contains("limit 1000 ms"));
            assert!(
                error
                    .message
                    .contains("connections.deadline_fixture.request_timeout_ms")
            );
            server.abort();
            let _ = server.await;
        },
    )
    .await
    .expect("catalog ignored its configured deadline");
}

#[tokio::test]
async fn separate_connections_do_not_share_stream_deadlines() {
    crate::test_watchdog::watchdog(
        "tests/http_deadlines.rs: separate_connections_do_not_share_stream_deadlines",
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let connection = Connection {
                base_url: format!("http://{}", listener.local_addr().unwrap()),
                stream_idle_timeout_ms: 500,
                ..Default::default()
            };
            let fast = HttpModelClient::for_connection("short", connection.clone()).unwrap();
            let slow = HttpModelClient::for_connection(
                "long",
                Connection {
                    stream_idle_timeout_ms: 0,
                    ..connection
                },
            )
            .unwrap();
            let (short_done, wait_for_short) = tokio::sync::oneshot::channel();
            let server = tokio::spawn(async move {
                let wait_for_short = wait_for_short.shared();
                let mut tasks = Vec::new();
                for _ in 0..2 {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let wait_for_short = wait_for_short.clone();
                    tasks.push(tokio::spawn(async move {
                        read_request(&mut stream).await;
                        stream
                            .write_all(&headers(200, "text/event-stream"))
                            .await
                            .unwrap();
                        wait_for_short.await.unwrap();
                        // The short-deadline client may already have closed its socket.
                        let _ = stream.write_all(&terminal_frame()).await;
                    }));
                }
                for task in tasks {
                    task.await.unwrap();
                }
            });
            let (short_result, long_result) = tokio::join!(
                async {
                    let result = fast
                        .response(
                            response_request("fixture", vec![], None, false),
                            CancellationToken::new(),
                            None,
                        )
                        .await;
                    short_done.send(()).unwrap();
                    result
                },
                slow.response(
                    response_request("fixture", vec![], None, false),
                    CancellationToken::new(),
                    None
                ),
            );
            let failure = short_result.unwrap_err();
            assert_eq!(failure.error.kind, "timeout");
            assert!(
                failure
                    .error
                    .message
                    .contains("connections.short.stream_idle_timeout_ms")
            );
            assert_eq!(long_result.unwrap().text, "complete");
            server.await.unwrap();
        },
    )
    .await
    .expect("per-connection deadline fixture failed to complete");
}

#[tokio::test]
async fn inactivity_retry_facts_distinguish_headers_metadata_and_partial_json() {
    crate::test_watchdog::watchdog("tests/http_deadlines.rs: inactivity_retry_facts_distinguish_headers_metadata_and_partial_json", async {
        let mut metadata = headers(200, "text/event-stream");
        metadata.extend_from_slice(b": heartbeat\n\ndata: {\"type\":\"response.created\",\"response\":{\"output\":[]}}\n\n");
        let mut json_partial = headers(200, "application/json");
        json_partial.extend_from_slice(b"{\"output\":[");
        for (initial, partial) in [
            (Vec::new(), false),
            (headers(200, "text/event-stream"), false),
            (metadata, false),
            (json_partial, true),
        ] {
            let (client, _, server) = stalled(Connection { response_header_timeout_ms: 500, stream_idle_timeout_ms: 500, ..Default::default() }, initial).await;
            let failure = client.response(response_request("fixture", vec![], None, false), CancellationToken::new(), None).await.unwrap_err();
            assert_eq!(failure.error.kind, "timeout");
            assert_eq!(failure.facts.received == shellboy::model::http::ResponseReceived::Output, partial);
            server.abort();
            let _ = server.await;
        }
    }).await.expect("inactivity classification escaped deadline");
}
