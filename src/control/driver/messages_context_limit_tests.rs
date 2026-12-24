//! #748: Anthropic Messages refuses an input above the context window with a
//! 400 `invalid_request_error` "prompt is too long" and no code. It must take
//! the same automatic reduction as a coded context refusal, the reduced retry
//! is accepted, and a refusal no reduction fixes reads as a context limit.
use super::preparation_tests::{close, fixture_with_config};
use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const TEXT_SSE: &str = include_str!("../../../tests/fixtures/messages/text-usage.sse");
const EARLIER: &str = "EARLIER-ANSWER ";

/// An earlier completed Turn (older than the fixture's Run) whose reply is
/// long enough that omitting it behind a trim marker shortens the path.
async fn seed(control: &Arc<Control>, thread: &str) {
    let thread = thread.to_owned();
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        tx.execute_batch(&format!("INSERT INTO run(id,thread_id,state,created_at)VALUES('earlier-run','{thread}','completed','2000-01-01T00:00:00Z');
            INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('earlier-turn','{thread}','earlier-run','completed','2000-01-01T00:00:00Z');"))?;
        crate::history::append_node(&tx, &thread, "earlier-reply", None, "assistant_response", &json!({"output":[
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":EARLIER.repeat(1_000)}]},
        ],"reasoning_epoch":0}), "now")?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
}

async fn read_body(stream: &mut tokio::net::TcpStream) -> Value {
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let n = stream.read(&mut chunk).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(at) = bytes.windows(4).position(|p| p == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..at]);
            let length: usize = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse().unwrap())
                })
                .unwrap();
            if bytes.len() >= at + 4 + length {
                return serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap();
            }
        }
    }
}

fn refusal() -> String {
    json!({"type":"error","error":{"type":"invalid_request_error",
        "message":"prompt is too long: 215000 tokens > 200000 maximum"},"request_id":"req_fixture"})
    .to_string()
}

async fn answer(stream: &mut tokio::net::TcpStream, status: &str, kind: &str, reply: &str) {
    stream
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
}

/// Refuses the first conversation request as Anthropic does and accepts the
/// second; returns both request bodies.
async fn backend(listener: TcpListener) -> Vec<Value> {
    let refusal = refusal();
    let mut bodies = Vec::new();
    for (status, kind, reply) in [
        ("400 Bad Request", "application/json", refusal.as_str()),
        ("200 OK", "text/event-stream", TEXT_SSE),
    ] {
        let (mut stream, _) = listener.accept().await.unwrap();
        bodies.push(read_body(&mut stream).await);
        answer(&mut stream, status, kind, reply).await;
    }
    bodies
}

/// Refuses every request.
async fn refusing_backend(listener: TcpListener) {
    let refusal = refusal();
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        read_body(&mut stream).await;
        answer(&mut stream, "400 Bad Request", "application/json", &refusal).await;
    }
}

fn slot(accepted: &MessageAccepted) -> DriverSlot {
    DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(tokio::sync::Mutex::new(None)),
        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn prompt_too_long_on_messages_trims_and_the_retry_is_accepted() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (_root, owner, control, accepted) = fixture_with_config(
        &format!("http://{}/v1", listener.local_addr().unwrap()),
        "api=\"anthropic_messages\"\n",
    )
    .await;
    seed(&control, &accepted.thread_id).await;
    let server = tokio::spawn(backend(listener));
    crate::test_watchdog::watchdog(
        "src/control/driver/messages_context_limit_tests.rs: drive",
        drive(control.clone(), accepted.thread_id.clone(), slot(&accepted)),
    )
    .await
    .unwrap()
    .unwrap();
    let bodies = server.await.unwrap();
    assert!(bodies[0].to_string().contains(EARLIER));
    // The retry was reduced without a model request: the earlier reply is
    // omitted behind the trim marker, the current request stays.
    assert!(!bodies[1].to_string().contains(EARLIER));
    let thread = accepted.thread_id.clone();
    let turn = accepted.turn_id.clone().unwrap();
    let (trimmed, turn_state, attempts) = control
        .store
        .database
        .call(move |db| {
            Ok((
                db.query_row(
                    "SELECT count(*) FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND json_extract(n.payload_json,'$.context_trim') IS NOT NULL",
                    [&thread],
                    |r| r.get::<_, i64>(0),
                )?,
                db.query_row("SELECT state FROM turn WHERE id=?1", [&turn], |r| {
                    r.get::<_, String>(0)
                })?,
                db.query_row(
                    "SELECT count(*) FROM model_attempt WHERE thread_id=?1 AND kind='conversation'",
                    [&thread],
                    |r| r.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(trimmed, 1);
    assert_eq!(attempts, 2);
    assert_eq!(turn_state, "completed");
    close(control, owner).await;
}

/// The trim does not fix it and the retry budget (1) runs out: the Turn
/// waits for recovery, and the saved attempt still reads as a context limit,
/// not a generic request error, because the mark is saved with the error.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_unfixed_prompt_too_long_reads_as_a_context_limit_in_the_activity() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (_root, owner, control, accepted) = fixture_with_config(
        &format!("http://{}/v1", listener.local_addr().unwrap()),
        "api=\"anthropic_messages\"\nresponse_max_retries=1\n",
    )
    .await;
    seed(&control, &accepted.thread_id).await;
    let server = tokio::spawn(refusing_backend(listener));
    crate::test_watchdog::watchdog(
        "src/control/driver/messages_context_limit_tests.rs: unfixed",
        drive(control.clone(), accepted.thread_id.clone(), slot(&accepted)),
    )
    .await
    .unwrap()
    .unwrap_err();
    server.abort();
    let thread = control
        .store
        .execute(
            Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    thread_id: Some(accepted.thread_id.clone()),
                    display: false,
                    include_execution: false,
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(
        thread["activity"]["turn"]["state"], "recovery_wait",
        "{thread}"
    );
    assert_eq!(
        thread["activity"]["current_attempt"]["error_kind"],
        json!(crate::protocol::ThreadActivityErrorKind::ModelContextLimit),
        "{thread}"
    );
    close(control, owner).await;
}
