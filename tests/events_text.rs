//! Unsaved model text over `events.wait` (#243 E3), through a real driver and a loopback
//! provider that streams exactly the chunks a test writes. Temporary database only.
use crate::runtime_features::{answer, owner, send, settled, thread};
use crate::test_watchdog::watchdog;
use serde_json::{Value, json};
use shellboy::{
    control::Control,
    protocol::{
        Command, Deliver, ErrorCode, EventsWaitArgs, HistoryListArgs, MessageSendArgs, Request,
        ThreadSetArgs,
    },
};
use std::sync::Arc;
use tokio::sync::mpsc;

#[path = "support/streaming_provider.rs"]
mod streaming_provider;
use streaming_provider::{Provider, provider, sse};

impl Provider {
    fn reasoning(&self, text: &str) {
        self.raw(sse(
            &json!({"type":"response.reasoning_summary_text.delta","delta":text}),
        ));
    }
    fn complete(self, text: &str) {
        let mut response = answer(text);
        response["output"][0]["id"] = json!("fixture-message");
        self.raw(sse(
            &json!({"type":"response.completed","response":response}),
        ));
    }
}

/// Every test here ends within the shared deadlock budget and says which one did not.
async fn bounded(name: &'static str, test: impl std::future::Future<Output = ()>) {
    assert!(
        watchdog(name, test).await.is_ok(),
        "test exceeded the deadlock budget: {name}"
    );
}

struct Fixture {
    _root: tempfile::TempDir,
    owner: shellboy::app::DataOwner,
    control: Arc<Control>,
    requests: mpsc::Receiver<Provider>,
    server: tokio::task::JoinHandle<()>,
}
impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let (url, requests, server) = provider().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        Self {
            _root: root,
            owner,
            control,
            requests,
            server,
        }
    }
    /// The partial-output transport retry is on by default; `response_max_retries` enables it.
    async fn with_retries() -> Self {
        let root = tempfile::tempdir().unwrap();
        let (url, requests, server) = provider().await;
        let config = root.path().join("config.toml");
        std::fs::write(
            &config,
            format!("default_connection=\"fixture\"\ndefault_model=\"fixture\"\n[connections.fixture]\nbase_url={url:?}\nresponse_max_retries=2\nresponse_retry_max_delay_ms=10\n"),
        )
        .unwrap();
        let owner = shellboy::app::DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        Self {
            _root: root,
            owner,
            control,
            requests,
            server,
        }
    }
    async fn next_request(&mut self) -> Provider {
        watchdog("provider request", self.requests.recv())
            .await
            .unwrap()
            .unwrap()
    }
    async fn close(self) {
        self.control.shutdown().await.unwrap();
        self.owner.shutdown().await.unwrap();
        self.server.abort();
    }
}

fn wait_command(after: Option<&str>, threads: &[&str], timeout_ms: u64, text: bool) -> Command {
    Command::EventsWait(EventsWaitArgs {
        execution_thread_id: None,
        change_cursor: after.map(str::to_owned),
        thread_ids: threads.iter().map(|id| (*id).to_owned()).collect(),
        timeout_ms,
        include_text: text,
        include_reasoning_activity: false,
        include_output: false,
        include_calls: false,
        history_thread_ids: Vec::new(),
        outputs_thread_ids: Vec::new(),
        history_display: false,
        named_request_recipient: None,
        named_request_fence: None,
    })
}
fn wait_request(control: &Control, command: Command) -> Request {
    Request::new(
        format!(
            "{}:{}",
            control.store.operation_epoch.current(),
            uuid::Uuid::new_v4()
        ),
        command,
    )
}
async fn poll(
    control: &Arc<Control>,
    after: Option<&str>,
    threads: &[&str],
    timeout: u64,
) -> Value {
    let request = wait_request(control, wait_command(after, threads, timeout, true));
    let response = watchdog("events.wait text", control.request(request))
        .await
        .unwrap();
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}
fn cursor(value: &Value) -> String {
    value["change_cursor"].as_str().unwrap().to_owned()
}
fn entry<'a>(value: &'a Value, thread: &str) -> Option<&'a Value> {
    value["live_text"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["thread_id"] == thread)
}
fn joined(entry: &Value) -> String {
    entry["deltas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|delta| delta["text"].as_str().unwrap())
        .collect()
}
/// Polls until `thread`'s text from `at` reaches `wanted`; asserts the pieces are contiguous.
async fn read_text(
    control: &Arc<Control>,
    at: &mut String,
    thread: &str,
    start: u64,
    wanted: &str,
) -> String {
    let mut text = String::new();
    let mut offset = start;
    let mut attempt = String::new();
    while text != wanted {
        assert!(wanted.starts_with(&text), "unexpected text {text:?}");
        let value = poll(control, Some(at), &[thread], 30_000).await;
        assert_ne!(value["status"], "timeout", "no text for {wanted:?}");
        *at = cursor(&value);
        let Some(item) = entry(&value, thread) else {
            continue;
        };
        assert_eq!(item["gap"], false);
        attempt = item["attempt_id"].as_str().unwrap().to_owned();
        let deltas = item["deltas"].as_array().unwrap();
        if !deltas.is_empty() {
            assert!(item["receive_age_ms"].is_number());
        }
        for delta in deltas {
            assert_eq!(delta["offset"].as_u64().unwrap(), offset);
            let piece = delta["text"].as_str().unwrap();
            offset += piece.chars().count() as u64;
            text.push_str(piece);
        }
    }
    attempt
}
async fn attempts(control: &Control, thread: &str) -> Vec<String> {
    let thread = thread.to_owned();
    control
        .store
        .database
        .call(move |db| {
            let mut query = db.prepare(
                "SELECT a.id FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE t.thread_id=?1 ORDER BY a.rowid",
            )?;
            let rows = query
                .query_map([thread], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
        .unwrap()
}
async fn history(control: &Arc<Control>, thread: &str) -> Value {
    let request = wait_request(
        control,
        Command::HistoryList(HistoryListArgs {
            thread_id: thread.to_owned(),
            excerpt_chars: 4096,
            limit: 50,
            cursor: None,
            run_id: None,
            since: None,
            shell_state: None,
        }),
    );
    let response = watchdog("history list", control.request(request))
        .await
        .unwrap();
    assert!(response.ok, "{:?}", response.error);
    response.result.unwrap()
}

async fn saved(control: &Arc<Control>, thread: &str) -> String {
    history(control, thread).await.to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_and_completion_held_sends_identify_their_own_turns() {
    witness_held_send_identity(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_legacy_first_held_send_delivers_without_input_operation_id() {
    witness_held_send_identity(true).await;
}

async fn witness_held_send_identity(legacy: bool) {
    bounded(
        "send operation identity in Turn-start and live facts",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            let t = thread(&control).await;
            let epoch = control.store.operation_epoch.current();
            let build_send = |operation: &str, deliver, text: &str| {
                Request::new(
                    operation,
                    Command::MessageSend(MessageSendArgs {
                        max_model_requests: None,
                        human: false,
                        resume_recovery: false,
                        sender_label: None,
                        deliver,
                        thread_id: Some(t.clone()),
                        text: text.into(),
                    }),
                )
            };
            let first_id = format!("{epoch}:{}", "\u{1}".repeat(1024 - epoch.len() - 1));
            let too_long = format!("{first_id}a");
            if !legacy {
                let refused = control.request(build_send(&too_long, Deliver::Next, "refused send")).await;
                let error = refused
                    .error
                    .expect("oversized ID refused before admitting the send");
                assert_eq!(error.code, ErrorCode::InvalidArgument);
                assert_eq!(error.details.unwrap()["field"], "operation_id");
            }
            let first = control.request(build_send(&first_id, Deliver::Next, "idle send")).await;
            assert!(first.ok, "{:?}", first.error);
            let first = first.result.unwrap();
            let first_provider = fixture.next_request().await;
            let held_first_id = format!("{epoch}:held-first");
            let held_last_id = format!("{epoch}:held-last");
            for (operation_id, text) in [(&held_first_id, "first held send"), (&held_last_id, "last held send")] {
                let response = control.request(build_send(operation_id, Deliver::Complete, text)).await;
                assert!(response.ok, "{:?}", response.error);
                assert_eq!(response.result.unwrap()["delivery_status"], "held");
            }
            if legacy {
                // Public admission cannot create this pre-upgrade receipt anymore.
                let regular_id = held_first_id.clone();
                control.store.database.call(move |db| {
                    assert_eq!(db.execute(
                        "UPDATE receipt SET client_operation_id=?2 WHERE client_operation_id=?1 AND state='held'",
                        rusqlite::params![regular_id, too_long],
                    )?, 1);
                    Ok(())
                }).await.unwrap();
            }
            let mut at = cursor(&poll(&control, None, &[&t], 0).await);
            first_provider.delta("first");
            read_text(&control, &mut at, &t, 0, "first").await;
            let live = poll(&control, None, &[&t], 0).await;
            assert_eq!(entry(&live, &t).unwrap()["input_operation_id"], first_id);
            let first_start = turn_start(&first_provider.body, |change| change["turn_id"] == first["turn_id"]);
            assert_eq!(first_start["input_operation_id"], first_id);
            first_provider.complete("first");

            let second_provider = fixture.next_request().await;
            let second_start = turn_start(&second_provider.body, |change| change["turn_id"] != first_start["turn_id"]);
            assert_eq!(second_start["run_id"], first_start["run_id"]);
            let expected = (!legacy).then_some(held_first_id.as_str());
            assert_eq!(second_start.get("input_operation_id"), expected.map(Value::from).as_ref());
            for text in ["first held send", "last held send"] {
                assert!(second_provider.body["input"].as_array().unwrap().iter().any(|item|
                    item["role"] == "user" && item["content"].as_array().unwrap().iter().any(|part| part["text"] == text)), "held send missing: {text}");
            }
            second_provider.delta("second");
            read_text(&control, &mut at, &t, 0, "second").await;
            let live = poll(&control, None, &[&t], 0).await;
            assert_eq!(entry(&live, &t).unwrap().get("input_operation_id"), expected.map(Value::from).as_ref());
            second_provider.complete("second");
            settled(&control, &t).await;
            let page = history(&control, &t).await;
            for (turn, operation) in [(&first_start, Some(first_id.as_str())), (&second_start, expected)] {
                let row = page["items"].as_array().unwrap().iter().find(|row| {
                    row["provenance"]["turn_id"] == turn["turn_id"]
                        && row["provenance"]["notification"]["kind"] == "turn_started"
                }).expect("saved Turn-start notification has typed History provenance");
                assert_eq!(row["provenance"]["notification"].get("input_operation_id"), operation.map(Value::from).as_ref());
            }
            fixture.close().await;
        },
    )
    .await;
}

fn turn_start(body: &Value, matches: impl Fn(&Value) -> bool) -> Value {
    body["input"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter_map(|part| part["text"].as_str()?.strip_prefix("Shellboy event v1: "))
        .filter_map(|text| serde_json::from_str::<Value>(text).ok())
        .find(|event| event["kind"] == "turn_started" && matches(&event["change"]))
        .expect("provider input contains the Turn-start fact")["change"]
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deltas_arrive_in_order_with_offsets_then_the_attempt_ends_and_saved_output_stays() {
    bounded(
        "deltas_arrive_in_order_with_offsets_then_the_attempt_ends_and_saved_output_stays",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            let t = thread(&control).await;
            send(&control, &t, "go").await;
            let provider = fixture.next_request().await;
            // A declaration may precede receipt of the loopback response headers.
            let base = poll(&control, None, &[&t], 0).await;
            assert_eq!(base["status"], "baseline");
            for item in base["live_text"].as_array().unwrap() {
                assert_eq!(item["thread_id"], t);
                assert_eq!(item["deltas"], json!([]));
            }
            let mut at = cursor(&base);

            provider.delta("hello");
            let attempt = read_text(&control, &mut at, &t, 0, "hello").await;
            assert_eq!(attempts(&control, &t).await, std::slice::from_ref(&attempt));
            // Offsets count Unicode scalar values, not bytes: 5 ASCII then 3 kana and an emoji.
            provider.delta(" こんに😀");
            read_text(&control, &mut at, &t, 5, " こんに😀").await;
            // Wait for a subscriber that opted in to observe the reasoning delta
            // before checking the view that must not advance for that delta.
            let reasoning_wait = |after| {
                wait_request(
                    &control,
                    Command::EventsWait(EventsWaitArgs {
                        execution_thread_id: None,
                        change_cursor: after,
                        thread_ids: vec![t.clone()],
                        timeout_ms: 30_000,
                        include_text: false,
                        include_reasoning_activity: true,
                        include_output: false,
                        include_calls: false,
                        history_thread_ids: Vec::new(),
                        outputs_thread_ids: Vec::new(),
                        history_display: false,
                        named_request_recipient: None,
                        named_request_fence: None,
                    }),
                )
            };
            let baseline = control.request(reasoning_wait(None)).await.result.unwrap();
            provider.reasoning("hmm");
            let progress = control
                .request(reasoning_wait(Some(cursor(&baseline))))
                .await
                .result
                .unwrap();
            assert_eq!(progress["status"], "text");
            assert_eq!(progress["reasoning_activity"][0]["attempt_id"], attempt);
            assert_eq!(progress["reasoning_activity"][0]["received_bytes"], 3);
            let idle = poll(&control, Some(&at), &[&t], 0).await;
            assert_eq!(idle["status"], "timeout");
            assert!(entry(&idle, &t).unwrap()["receive_age_ms"].is_number());
            assert_eq!(entry(&idle, &t).unwrap()["deltas"], json!([]));
            assert_eq!(entry(&idle, &t).unwrap()["attempt_id"], attempt);
            assert_eq!(attempts(&control, &t).await, std::slice::from_ref(&attempt));
            at = cursor(&idle);

            // A late joiner gets the retained text at once, complete from offset 0.
            let late = poll(&control, None, &[&t], 0).await;
            assert_eq!(late["status"], "baseline");
            let tail = entry(&late, &t).unwrap();
            assert_eq!(tail["gap"], false);
            assert_eq!(tail["deltas"].as_array().unwrap().len(), 1);
            assert_eq!(joined(tail), "hello こんに😀");

            let saved_text = "hello こんに😀";
            provider.complete(saved_text);
            settled(&control, &t).await;
            // No delta after the attempt ended; a hint told the watcher; saved output is what stays.
            let done = poll(&control, Some(&at), &[&t], 30_000).await;
            assert_eq!(done["status"], "changed");
            assert_eq!(done["live_text"], json!([]));
            let after_end = poll(&control, None, &[], 0).await;
            assert_eq!(after_end["live_text"], json!([]));
            assert!(saved(&control, &t).await.contains(saved_text));
            fixture.close().await;
        },
    )
    .await;
}

#[test]
fn sse_decoder_reassembles_a_split_multibyte_character() {
    let event = json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":"日本語😀"});
    let body = sse(&event);
    let split = body
        .iter()
        .position(|byte| *byte == "本".as_bytes()[0])
        .unwrap()
        + 1;
    let mut decoder = shellboy::model::SseDecoder::default();
    assert!(decoder.push(&body[..split]).unwrap().is_empty());
    assert_eq!(decoder.push(&body[split..]).unwrap(), vec![event]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multibyte_delta_arrives_whole_end_to_end() {
    bounded("a_multibyte_delta_arrives_whole_end_to_end", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let t = thread(&control).await;
        send(&control, &t, "go").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&t], 0).await);
        let body = sse(&json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":"日本語😀"}));
        let split = body
            .iter()
            .position(|byte| *byte == "本".as_bytes()[0])
            .unwrap()
            + 1;
        provider.raw(&body[..split]);
        provider.raw(&body[split..]);
        read_text(&control, &mut at, &t, 0, "日本語😀").await;
        provider.delta("!");
        read_text(&control, &mut at, &t, 4, "!").await;
        provider.complete("日本語😀!");
        settled(&control, &t).await;
        fixture.close().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retry_is_a_new_attempt_whose_offsets_restart() {
    bounded("a_retry_is_a_new_attempt_whose_offsets_restart", async {
        let mut fixture = Fixture::with_retries().await;
        let control = fixture.control.clone();
        let t = thread(&control).await;
        send(&control, &t, "go").await;
        let first = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&t], 0).await);
        first.delta("first try");
        let failed = read_text(&control, &mut at, &t, 0, "first try").await;
        // Transport loss: the body ends without a terminal event.
        drop(first);
        let second = fixture.next_request().await;
        second.delta("second");
        let retained_cursor = at.clone();
        let retried = read_text(&control, &mut at, &t, 0, "second").await;
        let ended = poll(&control, Some(&retained_cursor), &[&t], 0).await;
        assert_eq!(ended["attempt_ends"][0]["attempt_id"], failed);
        assert_eq!(ended["attempt_ends"][0]["outcome"], "not_adopted");
        assert_ne!(failed, retried);
        assert_eq!(
            attempts(&control, &t).await,
            [failed.clone(), retried.clone()]
        );
        second.complete("second");
        settled(&control, &t).await;
        let saved_output = saved(&control, &t).await;
        assert!(saved_output.contains("second"));
        fixture.close().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_message_advances_live_boundary_without_losing_previous_end() {
    witness_previous_end(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fenced_received_success_end_survives_the_successor_live_text() {
    witness_previous_end(true).await;
}

async fn witness_previous_end(fenced: bool) {
    bounded("selected input boundary and previous attempt end", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let t = thread(&control).await;
        send(&control, &t, "initial message").await;
        let first = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&t], 0).await);
        send(&control, &t, "queued P").await;
        first.delta("R0");
        let r0 = read_text(&control, &mut at, &t, 0, "R0").await;
        let baseline = poll(&control, None, &[&t], 0).await;
        let before = entry(&baseline, &t).unwrap()["input_through_node_id"].as_str().unwrap().to_owned();
        at = cursor(&baseline);
        if fenced {
            // R0 is still held by the provider; fence its Turn without cancelling HTTP.
            let attempt = r0.clone();
            control.store.database.call(move |db| {
                let changed = db.execute("UPDATE turn SET generation=generation+1, interrupt_requested_at=?2
                    WHERE (id,generation)=(SELECT turn_id,generation FROM model_attempt WHERE id=?1 AND state='inflight')",
                    rusqlite::params![attempt, chrono::Utc::now().to_rfc3339()])?;
                assert_eq!(changed, 1, "fence the held R0 generation");
                Ok(())
            }).await.unwrap();
            let mut response = answer("R0");
            response["id"] = json!("r0-fenced");
            first.raw(sse(&json!({"type":"response.completed","response":response})));
            drop(first);
        } else {
            first.complete("R0");
        }
        let second = fixture.next_request().await;
        second.delta("R1");
        // Wait for R1's text without advancing the cursor used by the paused consumer.
        let mut observer = at.clone();
        let r1 = read_text(&control, &mut observer, &t, 0, "R1").await;
        let together = poll(&control, Some(&at), &[&t], 0).await;
        let live = entry(&together, &t).unwrap();
        assert_eq!(live["attempt_id"], r1);
        assert_eq!(joined(live), "R1");
        let after = live["input_through_node_id"].as_str().unwrap().to_owned();
        let scope = t.clone();
        let (before_ordinal, after_ordinal, message_ordinal) = control.store.database.call(move |db| {
            let ordinal = |node: &str| db.query_row("SELECT ordinal FROM thread_path WHERE thread_id=?1 AND node_id=?2", rusqlite::params![scope,node], |row|row.get::<_,i64>(0));
            let message = db.query_row("SELECT message_node_id FROM receipt WHERE target_thread_id=?1 ORDER BY rowid DESC LIMIT 1",[&scope],|row|row.get::<_,String>(0))?;
            Ok((ordinal(&before)?,ordinal(&after)?,ordinal(&message)?))
        }).await.unwrap();
        assert!(before_ordinal < message_ordinal && message_ordinal <= after_ordinal);
        let ends = together["attempt_ends"].as_array().unwrap();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0]["attempt_id"], r0);
        assert_eq!(ends[0]["outcome"], if fenced { "not_adopted" } else { "adopted" });
        if fenced {
            control.store.database.call(move |db| {
                let facts = db.query_row("SELECT state,response_id,json_extract(input_manifest_json,'$.adoption.reason'),EXISTS(SELECT 1 FROM output_item WHERE attempt_id=a.id) FROM model_attempt a WHERE id=?1",[r0],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,bool>(3)?)))?;
                assert_eq!(facts,("completed".into(),"r0-fenced".into(),"turn_fenced".into(),false));
                Ok(())
            }).await.unwrap();
        }
        assert_eq!(poll(&control, Some(&cursor(&together)), &[&t], 0).await["attempt_ends"], json!([]));
        second.complete("R1");
        settled(&control, &t).await;
        fixture.close().await;
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_reader_gets_an_explicit_gap_and_the_retained_tail() {
    bounded(
        "a_slow_reader_gets_an_explicit_gap_and_the_retained_tail",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            let t = thread(&control).await;
            send(&control, &t, "go").await;
            let provider = fixture.next_request().await;
            let slow = cursor(&poll(&control, None, &[&t], 0).await);
            let piece = "あ".repeat(341); // 1023 bytes, 341 characters.
            let mut tracking = slow.clone();
            // Overrun the delivery ring without approaching writer admission.
            let pieces = 100u64;
            for _ in 0..pieces {
                provider.delta(&piece);
            }
            provider.delta("END");
            // A follower that keeps up after the burst eventually reads the last piece.
            loop {
                let value = poll(&control, Some(&tracking), &[&t], 30_000).await;
                tracking = cursor(&value);
                if entry(&value, &t).is_some_and(|item| joined(item).ends_with("END")) {
                    break;
                }
            }
            let value = poll(&control, Some(&slow), &[&t], 0).await;
            let item = entry(&value, &t).unwrap();
            assert_eq!(item["gap"], true);
            let deltas = item["deltas"].as_array().unwrap();
            let start = deltas[0]["offset"].as_u64().unwrap();
            assert!(start > 0);
            let text = joined(item);
            assert!(text.ends_with("END"));
            assert!(text.len() <= 64 * 1024, "{}", text.len());
            // Offsets stay exact across the gap: the tail ends at the total streamed so far.
            assert_eq!(start + text.chars().count() as u64, pieces * 341 + 3);
            // Whoever saw the newest text has no gap, and the gap never harmed the stream.
            let current = poll(&control, Some(&cursor(&value)), &[&t], 0).await;
            assert_eq!(entry(&current, &t).unwrap()["gap"], false);
            let saved_text = format!("{}END", piece.repeat(pieces as usize));
            provider.complete(&saved_text);
            settled(&control, &t).await;
            fixture.close().await;
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_filter_excludes_other_threads_and_the_cursor_moves_past_them() {
    bounded(
        "a_filter_excludes_other_threads_and_the_cursor_moves_past_them",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            let a = thread(&control).await;
            let b = thread(&control).await;
            send(&control, &a, "go").await;
            let provider_a = fixture.next_request().await;
            send(&control, &b, "go").await;
            let provider_b = fixture.next_request().await;
            // A visible delta from each provider establishes both streams before the baseline.
            let initial = cursor(&poll(&control, None, &[], 0).await);
            let mut ready_a = initial.clone();
            let mut ready_b = initial;
            provider_a.delta("ready ");
            provider_b.delta("ready ");
            read_text(&control, &mut ready_a, &a, 0, "ready ").await;
            read_text(&control, &mut ready_b, &b, 0, "ready ").await;
            let mut at = cursor(&poll(&control, None, &[], 0).await);
            provider_b.delta("not for you");
            let mut hidden_cursor = at.clone();
            read_text(&control, &mut hidden_cursor, &b, 6, "not for you").await;
            assert_ne!(hidden_cursor, at);
            let filtered = poll(&control, Some(&at), &[&a], 0).await;
            assert_eq!(filtered["status"], "timeout");
            for item in filtered["live_text"].as_array().unwrap() {
                assert_eq!(item["thread_id"], a);
                assert_eq!(item["deltas"], json!([]));
                assert!(item["receive_age_ms"].is_number());
            }
            assert_eq!(
                cursor(&filtered),
                hidden_cursor,
                "cursor passes the hidden delta"
            );
            at = cursor(&filtered);
            provider_a.delta("for you");
            read_text(&control, &mut at, &a, 6, "for you").await;
            provider_a.complete("ready for you");
            provider_b.complete("ready not for you");
            settled(&control, &a).await;
            settled(&control, &b).await;
            fixture.close().await;
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watching_text_keeps_change_hints_and_a_plain_poll_never_sees_text() {
    bounded(
        "watching_text_keeps_change_hints_and_a_plain_poll_never_sees_text",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            let t = thread(&control).await;
            let other = thread(&control).await;
            send(&control, &t, "go").await;
            let provider = fixture.next_request().await;
            let plain_at = cursor(&poll(&control, None, &[&other], 0).await);
            let plain = {
                let control = control.clone();
                let request = wait_request(
                    &control,
                    wait_command(Some(&plain_at), &[&other], 600_000, false),
                );
                tokio::spawn(async move { control.request(request).await })
            };
            let mut at = cursor(&poll(&control, None, &[], 0).await);
            provider.delta("words");
            read_text(&control, &mut at, &t, 0, "words").await;
            // A saved change during the stream reaches the text watcher as a hint with the text state.
            let update = wait_request(
                &control,
                Command::ThreadSet(Box::new(ThreadSetArgs {
                    thread_id: Some(other.clone()),
                    title: Some("renamed".into()),
                    ..Default::default()
                })),
            );
            assert!(control.request(update).await.ok);
            let value = poll(&control, Some(&at), &[], 30_000).await;
            assert_eq!(value["status"], "changed");
            assert!(
                value["changes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|change| change["thread_id"] == other)
            );
            assert!(entry(&value, &t).is_some());
            let response = watchdog("plain poll", plain).await.unwrap().unwrap();
            let result = response.result.unwrap();
            assert_eq!(result["status"], "changed");
            assert!(result.get("live_text").is_none(), "{result}");
            provider.complete("words");
            settled(&control, &t).await;
            fixture.close().await;
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_entry_is_freed_when_the_attempt_is_stopped_or_interrupted() {
    use crate::runtime_features::request;
    use sha2::{Digest, Sha256};
    use shellboy::protocol::{
        AttachmentAddArgs, AttachmentKind, ConversationObserveArgs, PaintedReply,
    };

    bounded(
        "the_entry_is_freed_when_the_attempt_is_stopped_or_interrupted",
        async {
            let mut fixture = Fixture::new().await;
            let control = fixture.control.clone();
            for stop in [true, false] {
                let t = thread(&control).await;
                let file = fixture._root.path().join("first-inclusion.txt");
                std::fs::write(&file, "fixture attachment").unwrap();
                request(&control, Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some(t.clone()), paths: vec![file.to_string_lossy().into_owned()], kind: AttachmentKind::File,
                })).await;
                send(&control, &t, "go").await;
                let provider = fixture.next_request().await;
                let mut at = cursor(&poll(&control, None, &[&t], 0).await);
                provider.delta("held");
                read_text(&control, &mut at, &t, 0, "held").await;
                let live = poll(&control, None, &[&t], 0).await;
                let live = entry(&live, &t).expect("published positioned reply");
                let ordinal = live["position"]["ordinal"].as_u64().unwrap();
                let reply_id = live["reply_id"].as_str().unwrap().to_owned();
                let observe = |painted| Command::ConversationObserve(ConversationObserveArgs {
                    display: None, thread_id: t.clone(), observe_node_ids: Vec::new(), ordinal: None,
                    node_id: None, expect_node_id: None, before: 10, after: 0, painted,
                });
                let before = request(&control, observe(None)).await;
                let painted = PaintedReply {
                    instance_id: before["instance_id"].as_str().unwrap().to_owned(),
                    thread_id: t.clone(), reply_id: reply_id.clone(), start: 0, end: 4,
                    sha256: Sha256::digest("held").iter().map(|byte| format!("{byte:02x}")).collect(),
                };
                let (run, turn) = {
                    let thread = t.clone();
                    control
                        .store
                        .database
                        .call(move |db| {
                            Ok(db.query_row(
                                "SELECT run_id,id FROM turn WHERE thread_id=?1 ORDER BY rowid DESC LIMIT 1",
                                [thread],
                                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                            )?)
                        })
                        .await
                        .unwrap()
                };
                let mut after = cursor(&poll(&control, None, &[&t], 0).await);
                if stop {
                    let request = wait_request(&control, Command::RunStop(shellboy::protocol::RunStopTarget::exact(run)));
                    assert!(control.request(request).await.ok);
                } else {
                    control.interrupt_turn(turn).await.unwrap();
                }
                // The provider stream stays open: only the stop or interrupt can end the attempt.
                watchdog("stopped attempt releases live text", async {
                    while entry(&poll(&control, None, &[&t], 0).await, &t).is_some() {
                        let change = poll(&control, Some(&after), &[&t], 30_000).await;
                        assert!(matches!(change["status"].as_str(), Some("text" | "changed")), "{change}");
                        after = cursor(&change);
                    }
                }).await.unwrap();
                assert_eq!(poll(&control, None, &[], 0).await["live_text"], json!([]));
                let saved = request(&control, observe(Some(painted))).await;
                assert_eq!(saved["painted"]["state"], "saved", "{saved}");
                assert_eq!(saved["painted"]["window_matches"], true, "{saved}");
                assert_eq!(saved["painted"]["ordinal"].as_u64().unwrap() + 1, ordinal, "failed first-inclusion notice is not saved");
                assert_eq!(saved["window"]["items"].as_array().unwrap().iter().filter(|row| row["node_id"] == reply_id).count(), 1);
                drop(provider);
            }
            fixture.close().await;
        },
    )
    .await;
}

/// A reader that asked and then never reads holds nothing the driver waits on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_reader_does_not_block_the_driver() {
    bounded("a_stalled_reader_does_not_block_the_driver", async {
        use futures_util::FutureExt;
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let t = thread(&control).await;
        send(&control, &t, "go").await;
        let provider = fixture.next_request().await;
        let at = cursor(&poll(&control, None, &[&t], 0).await);
        // Polled once, parked in the clock's Notify and never polled again: nobody reads its reply.
        let mut stalled = Box::pin(control.request(wait_request(
            &control,
            wait_command(Some(&at), &[&t], 600_000, true),
        )));
        assert!((&mut stalled).now_or_never().is_none());
        let piece = "x".repeat(4096);
        let mut body = String::new();
        let mut write = |count: usize| {
            for _ in 0..count {
                provider.delta(&piece);
                body.push_str(&piece);
            }
        };
        // Retained text large enough that these replies can exceed a socket buffer. Whether a
        // server write really blocks depends on the OS and is not observed here.
        write(16);
        // 12 pieces: the budget charges 40 bytes per delta, so 16 x 4096 could never be retained.
        wait_retained(&control, &t, 12 * 4096).await;
        #[cfg(unix)]
        let sockets = stalled_sockets(&fixture, &t).await;
        write(496);
        provider.complete(&body);
        settled(&control, &t).await;
        assert!(saved(&control, &t).await.contains(&piece[..64]));
        drop(stalled);
        #[cfg(unix)]
        {
            let (sockets, server) = sockets;
            drop(sockets);
            server.shutdown().await.unwrap();
        }
        fixture.close().await;
    })
    .await;
}

/// Waits until the baseline view holds `wanted` retained bytes for `thread`.
async fn wait_retained(control: &Arc<Control>, thread: &str, wanted: usize) {
    watchdog("retained text reaches the requested byte count", async {
        let mut baseline = poll(control, None, &[thread], 0).await;
        loop {
            if entry(&baseline, thread).is_some_and(|item| joined(item).len() >= wanted) {
                break;
            }
            let at = cursor(&baseline);
            let change = poll(control, Some(&at), &[thread], 30_000).await;
            assert!(
                matches!(change["status"].as_str(), Some("text" | "changed")),
                "{change}"
            );
            baseline = poll(control, None, &[thread], 0).await;
        }
    })
    .await
    .unwrap();
}

/// Real socket clients that send an `events.wait` with text and never read the reply.
#[cfg(unix)]
async fn stalled_sockets(
    fixture: &Fixture,
    thread: &str,
) -> (Vec<tokio::net::UnixStream>, shellboy::ipc::LocalServer) {
    use shellboy::protocol::{PROTOCOL_VERSION, read_frame, write_frame};
    let (send, receive) = mpsc::channel(8);
    let server = shellboy::ipc::LocalServer::bind(&fixture.owner, send)
        .await
        .unwrap();
    tokio::spawn(fixture.control.clone().serve(receive));
    let endpoint: Value = serde_json::from_slice(
        &std::fs::read(fixture.owner.loaded.data_dir.join("endpoint.json")).unwrap(),
    )
    .unwrap();
    let address = endpoint["address"].as_str().unwrap().to_owned();
    let mut sockets = Vec::new();
    for _ in 0..2 {
        let mut stream = tokio::net::UnixStream::connect(&address).await.unwrap();
        write_frame(&mut stream, &json!({"protocol_version":PROTOCOL_VERSION}))
            .await
            .unwrap();
        let _: Option<Value> = read_frame(&mut stream).await.unwrap();
        let request = wait_request(&fixture.control, wait_command(None, &[thread], 0, true));
        write_frame(&mut stream, &request).await.unwrap();
        sockets.push(stream);
    }
    (sockets, server)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_reply_id_survives_provider_output_limit_and_adoption() {
    use crate::runtime_features::request;
    use sha2::{Digest, Sha256};
    use shellboy::protocol::{ConversationObserveArgs, PaintedReply};

    bounded("selected reply across real request and adoption", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "Show a reply").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&thread], 0).await);
        let text = "visible reply";
        provider.delta(text);
        let attempt = read_text(&control, &mut at, &thread, 0, text).await;
        let observe = |painted| {
            Command::ConversationObserve(ConversationObserveArgs {
                display: None,
                thread_id: thread.clone(),
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 2,
                after: 0,
                painted,
            })
        };
        let live = request(&control, observe(None)).await;
        let reply_id = live["live"]["reply_id"].as_str().unwrap().to_owned();
        assert_ne!(reply_id, attempt);
        assert_eq!(live["live"]["text"], text);
        let painted = PaintedReply {
            instance_id: live["instance_id"].as_str().unwrap().to_owned(),
            thread_id: thread.clone(),
            reply_id: reply_id.clone(),
            start: 0,
            end: text.chars().count() as u64,
            sha256: Sha256::digest(text)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        };
        assert_eq!(
            request(&control, observe(Some(painted.clone()))).await["painted"]["state"],
            "live"
        );
        let mut response = answer(text);
        response["status"] = json!("incomplete");
        response["incomplete_details"] = json!({"reason":"max_output_tokens"});
        provider.raw(sse(
            &json!({"type":"response.incomplete","response":response}),
        ));
        drop(provider);
        settled(&control, &thread).await;
        let saved = request(&control, observe(Some(painted))).await;
        assert_eq!(saved["painted"]["state"], "saved");
        assert_eq!(saved["painted"]["window_matches"], true);
        assert!(saved.get("live").is_none());
        assert!(
            saved["window"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["node_id"] == reply_id && row["kind"] == "assistant_response")
        );
        fixture.close().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn published_reply_settles_as_same_id_commentary_after_tool_call() {
    use crate::runtime_features::request;
    use sha2::{Digest, Sha256};
    use shellboy::protocol::{ConversationObserveArgs, PaintedReply};

    bounded("same live row survives tool-only completion", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "Use a tool").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&thread], 0).await);
        let text = "Keeping this commentary before the tool.";
        provider.delta(text);
        provider.reasoning("Not public commentary");
        read_text(&control, &mut at, &thread, 0, text).await;
        let observe = |painted| Command::ConversationObserve(ConversationObserveArgs {
            display: Some(shellboy::protocol::SelectedDisplayArgs { anchor_offset: None }),
            thread_id: thread.clone(),
            observe_node_ids: Vec::new(),
            ordinal: None,
            node_id: None,
            expect_node_id: None,
            before: 3,
            after: 0,
            painted,
        });
        let live = request(&control, observe(None)).await;
        let reply_id = live["live"]["reply_id"].as_str().unwrap().to_owned();
        assert_eq!(live["live"]["text"], text);
        let painted = PaintedReply {
            instance_id: live["instance_id"].as_str().unwrap().to_owned(),
            thread_id: thread.clone(),
            reply_id: reply_id.clone(),
            start: 0,
            end: text.chars().count() as u64,
            sha256: Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect(),
        };
        let mut response = answer("");
        response["output"] = json!([{"type":"function_call","id":"tool-item","call_id":"tool-call","name":"shell","arguments":"{\"command\":\"echo commentary-tool\"}"}]);
        provider.raw(sse(&json!({"type":"response.completed","response":response})));
        drop(provider);
        let next = fixture.next_request().await;
        let saved = request(&control, observe(Some(painted))).await;
        assert_eq!(saved["painted"]["state"], "saved", "{saved}");
        assert_eq!(saved["painted"]["window_matches"], true, "{saved}");
        let nodes = saved["window"]["items"].as_array().unwrap();
        assert_eq!(nodes.iter().filter(|node| node["node_id"] == reply_id).count(), 1);
        assert!(!saved.to_string().contains("Not public commentary"));
        // The one-item live rule resets at the next attempt, not at the Turn.
        let mut after_tool = cursor(&poll(&control, None, &[&thread], 0).await);
        let final_text = "Tool finished with status: ok";
        next.raw(sse(&json!({"type":"response.output_text.delta","item_id":"answer-item","content_index":0,"delta":"Tool finished with status: "})));
        next.raw(sse(&json!({"type":"response.output_text.delta","item_id":"answer-item","content_index":1,"delta":"ok"})));
        next.raw(sse(&json!({"type":"response.output_text.delta","item_id":"later-item","content_index":0,"delta":"Later public item"})));
        read_text(&control, &mut after_tool, &thread, 0, final_text).await;
        let live_after_tool = request(&control, observe(None)).await;
        let next_id = live_after_tool["live"]["reply_id"].as_str().unwrap();
        assert_ne!(next_id, reply_id);
        assert_eq!(live_after_tool["live"]["text"], final_text);
        let next_painted = PaintedReply {
            instance_id: live_after_tool["instance_id"].as_str().unwrap().to_owned(),
            thread_id: thread.clone(),
            reply_id: next_id.to_owned(),
            start: 0,
            end: final_text.chars().count() as u64,
            sha256: Sha256::digest(final_text).iter().map(|byte| format!("{byte:02x}")).collect(),
        };
        let mut result = answer("Tool finished with status: "); // Terminal omitted the second painted part.
        result["output"][0]["id"] = json!("answer-item");
        let mut later = answer("Later public item")["output"][0].clone();
        later["id"] = json!("later-item");
        result["output"].as_array_mut().unwrap().push(later);
        next.raw(sse(&json!({"type":"response.completed","response":result})));
        drop(next);
        settled(&control, &thread).await;
        let committed = request(&control, observe(Some(next_painted))).await;
        assert_eq!(committed["painted"]["state"], "saved");
        assert_eq!(committed["painted"]["window_matches"], true);
        let items = committed["window"]["items"].as_array().unwrap();
        let position = items.iter().position(|node| node["node_id"] == next_id).unwrap();
        let later_id = items[position + 1]["node_id"].as_str().unwrap();
        assert_eq!(later_id, committed["tail_node_id"]);
        for (id, text) in [(next_id, final_text), (later_id, "Later public item")] {
            let painted = PaintedReply {
                instance_id: live_after_tool["instance_id"].as_str().unwrap().to_owned(),
                thread_id: thread.clone(), reply_id: id.to_owned(), start: 0,
                end: text.chars().count() as u64,
                sha256: Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect(),
            };
            let evidence = request(&control, observe(Some(painted))).await;
            assert_eq!(evidence["painted"]["state"], "saved");
            assert_eq!(evidence["painted"]["window_matches"], true, "{evidence}");
        }
        fixture.close().await;
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incompatible_terminal_part_is_displayed_after_painted_text_and_replayed_once() {
    use crate::runtime_features::request;
    use shellboy::protocol::{ConversationObserveArgs, SelectedDisplayArgs};

    bounded("incompatible terminal part display and replay", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "first").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&thread], 0).await);
        let observe = || {
            Command::ConversationObserve(ConversationObserveArgs {
                display: Some(SelectedDisplayArgs {
                    anchor_offset: None,
                }),
                thread_id: thread.clone(),
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 5,
                after: 0,
                painted: None,
            })
        };
        provider.delta("Painted preview");
        read_text(&control, &mut at, &thread, 0, "Painted preview").await;
        let live = request(&control, observe()).await;
        let reply_id = live["live"]["reply_id"].as_str().unwrap();
        let mut terminal = answer("Corrected terminal");
        terminal["output"][0]["id"] = json!("fixture-message");
        terminal["output"][0]["content"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"output_text","text":"second terminal part"}));
        let mut later = answer("Later provider item")["output"][0].clone();
        later["id"] = json!("later-item");
        terminal["output"].as_array_mut().unwrap().push(later);
        provider.raw(sse(
            &json!({"type":"response.completed","response":terminal}),
        ));
        drop(provider);
        settled(&control, &thread).await;
        let saved = request(&control, observe()).await;
        let rows = saved["window"]["items"].as_array().unwrap();
        let slot = rows
            .iter()
            .position(|row| row["node_id"] == reply_id)
            .unwrap();
        let display = saved["display"].as_array().unwrap();
        assert_eq!(display[slot]["text"], "Painted preview");
        let incompatible = display[slot + 1]["text"].as_str().unwrap();
        assert!(
            incompatible.starts_with("Corrected terminal")
                && incompatible.ends_with("second terminal part")
        );
        assert_eq!(display[slot + 2]["text"], "Later provider item");

        send(&control, &thread, "second").await;
        let next = fixture.next_request().await;
        let assistant: Vec<_> = next.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "assistant")
            .map(|item| &item["content"])
            .collect();
        assert_eq!(
            assistant,
            vec![
                &terminal["output"][0]["content"],
                &terminal["output"][1]["content"]
            ]
        );
        next.complete("done");
        settled(&control, &thread).await;
        fixture.close().await;
    })
    .await;
}

// The painted reply row owns ledger items of the same attempt as the call, but
// only the row owning the attempt's function_call items is the request node.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn painted_text_before_a_shell_call_keeps_the_call_row_as_request_node() {
    use crate::runtime_features::request;
    use shellboy::protocol::{
        ConversationObserveArgs, HistoryListArgs, HistoryReadArgs, SelectedDisplayArgs,
    };

    bounded("painted text before a shell call", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "Run one command").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&thread], 0).await);
        provider.delta("Running it now.");
        read_text(&control, &mut at, &thread, 0, "Running it now.").await;
        let live = request(
            &control,
            Command::ConversationObserve(ConversationObserveArgs {
                display: Some(SelectedDisplayArgs {
                    anchor_offset: None,
                }),
                thread_id: thread.clone(),
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 3,
                after: 0,
                painted: None,
            }),
        )
        .await;
        let reply_id = live["live"]["reply_id"].as_str().unwrap().to_owned();
        let mut terminal = answer("Running it now.");
        terminal["output"][0]["id"] = json!("fixture-message");
        terminal["output"].as_array_mut().unwrap().push(json!({
            "type":"function_call","id":"tool-item","call_id":"tool-call","name":"shell",
            "arguments":"{\"command\":\"echo painted-tool\"}"
        }));
        provider.raw(sse(
            &json!({"type":"response.completed","response":terminal}),
        ));
        drop(provider);
        fixture.next_request().await.complete("done");
        settled(&control, &thread).await;

        let listed = request(
            &control,
            Command::HistoryList(HistoryListArgs {
                excerpt_chars: shellboy::protocol::DEFAULT_HISTORY_EXCERPT_CHARS,
                thread_id: thread.clone(),
                limit: 20,
                cursor: None,
                run_id: None,
                since: None,
                shell_state: None,
            }),
        )
        .await;
        let items = listed["items"].as_array().unwrap();
        let painted = items
            .iter()
            .find(|item| item["node_id"] == reply_id)
            .unwrap();
        assert!(painted.get("executions").is_none(), "{painted}");
        let call_row = items
            .iter()
            .find(|item| item["node_id"] != reply_id && item.get("executions").is_some())
            .unwrap_or_else(|| panic!("no call row in {listed}"));
        let link = &call_row["executions"][0];
        assert_eq!(link["request_node_id"], call_row["node_id"], "{call_row}");
        let read = request(
            &control,
            Command::HistoryRead(HistoryReadArgs {
                excerpt_chars: None,
                node_ids: None,
                display: None,
                end_message_only: false,
                parts: false,
                node_id: link["request_node_id"].as_str().unwrap().into(),
                limit_bytes: 4096,
                cursor: None,
                encoding: "UTF-8".into(),
            }),
        )
        .await;
        // The call row's text is the shell call's arguments, not the painted prose.
        let text = read["text"].as_str().unwrap();
        assert!(text.contains("echo painted-tool"), "{read}");
        assert!(!text.contains("Running it now."), "{read}");
        // A fork at the painted row holds no call, so it needs no later result.
        let fork = request(
            &control,
            Command::ThreadFork(shellboy::protocol::ThreadForkArgs {
                agents: None,
                thread_id: thread.clone(),
                node_id: reply_id.clone(),
                cwd: None,
            }),
        )
        .await;
        assert!(fork["thread_id"].is_string(), "{fork}");
        fixture.close().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unqualified_responses_text_waits_for_terminal_history() {
    bounded("unqualified Responses text stays out of the live row", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "go").await;
        let provider = fixture.next_request().await;
        let at = cursor(&poll(&control, None, &[&thread], 0).await);
        provider.raw(sse(&json!({"type":"response.output_text.delta","delta":"unqualified"})));
        provider.raw(sse(&json!({"type":"response.output_text.delta","item_id":"fixture-message","delta":"missing part index"})));
        provider.reasoning("ordered barrier");
        let Command::EventsWait(mut wait) = wait_command(Some(&at), &[&thread], 30_000, true) else { unreachable!() };
        wait.include_reasoning_activity = true;
        loop {
            let page = crate::runtime_features::request(&control, Command::EventsWait(wait.clone())).await;
            assert_ne!(page["status"], "timeout");
            assert!(entry(&page, &thread).is_none_or(|live| joined(live).is_empty()));
            if page["reasoning_activity"].as_array().is_some_and(|activity| activity.iter().any(|item| item["received_bytes"] == 15)) { break; }
            wait.change_cursor = Some(cursor(&page));
        }
        provider.complete("terminal-only answer");
        settled(&control, &thread).await;
        let history = saved(&control, &thread).await;
        assert!(history.contains("terminal-only answer"));
        assert!(!history.contains("unqualified") && !history.contains("missing part index"));
        fixture.close().await;
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_published_reply_retains_a_readable_same_id_row_and_terminal_overflow() {
    use crate::runtime_features::request;
    use sha2::{Digest, Sha256};
    use shellboy::protocol::{ConversationObserveArgs, PaintedReply};

    bounded("long published reply retains same-id display", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        send(&control, &thread, "go").await;
        let provider = fixture.next_request().await;
        let mut at = cursor(&poll(&control, None, &[&thread], 0).await);
        let observe = |painted: Option<PaintedReply>, anchor_offset, node_id: Option<String>| {
            Command::ConversationObserve(ConversationObserveArgs {
                display: Some(shellboy::protocol::SelectedDisplayArgs { anchor_offset }),
                thread_id: thread.clone(),
                observe_node_ids: Vec::new(),
                ordinal: None,
                node_id: node_id
                    .or_else(|| painted.as_ref().map(|painted| painted.reply_id.clone())),
                expect_node_id: None,
                before: 3,
                after: if painted.is_some() { 1 } else { 0 },
                painted,
            })
        };
        let piece = "a".repeat(32 * 1024);
        // Leave one delivery-sized chunk below the documented 1 MiB source limit.
        for n in 0..31 {
            provider.delta(&piece);
            read_text(&control, &mut at, &thread, n * piece.len() as u64, &piece).await;
        }
        let prefix = piece.repeat(31);
        let mut crossing = String::new();
        for n in 0..4096 {
            use std::fmt::Write;
            write!(crossing, "boundary-{n:04}-").unwrap();
        }
        crossing.push_str("STREAMED OVERFLOW");
        assert!(prefix.len() + crossing.len() > 1024 * 1024);
        let signal = "after crossing the source boundary";
        provider.delta(&crossing);
        // The same SSE stream delivers this after the crossing delta, before completion.
        provider.reasoning(signal);
        let mut published = String::new();
        loop {
            let Command::EventsWait(mut wait) = wait_command(Some(&at), &[&thread], 30_000, true)
            else {
                unreachable!();
            };
            wait.include_reasoning_activity = true;
            let page = request(&control, Command::EventsWait(wait)).await;
            assert_ne!(page["status"], "timeout", "missing ordered provider signal");
            assert!(page["attempt_ends"].as_array().is_none_or(Vec::is_empty));
            at = cursor(&page);
            if let Some(live) = entry(&page, &thread) {
                assert_eq!(live["gap"], false);
                for delta in live["deltas"].as_array().unwrap() {
                    assert_eq!(delta["offset"], prefix.len() + published.len());
                    published.push_str(delta["text"].as_str().unwrap());
                }
            }
            if page["reasoning_activity"]
                .as_array()
                .is_some_and(|activity| {
                    activity.iter().any(|item| {
                        item["thread_id"] == thread && item["received_bytes"] == signal.len()
                    })
                })
            {
                break;
            }
        }
        assert!(
            !published.is_empty(),
            "the crossing delta must publish a prefix"
        );
        assert!(crossing.starts_with(&published));
        assert!(
            published.len() < crossing.len(),
            "live publication crossed the source limit"
        );
        let painted_prefix = format!("{prefix}{published}");
        let end = painted_prefix.len();
        let start = end - 64;
        let tail = &painted_prefix[start..end];
        let live = request(&control, observe(None, None, None)).await;
        assert_eq!(live["live"]["end"], end);
        let reply_id = live["live"]["reply_id"].as_str().unwrap().to_owned();
        let painted = PaintedReply {
            instance_id: live["instance_id"].as_str().unwrap().to_owned(),
            thread_id: thread.clone(),
            reply_id: reply_id.clone(),
            start: start as u64,
            end: end as u64,
            sha256: Sha256::digest(tail)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        };
        provider.complete(&format!("{prefix}{crossing} TERMINAL END"));
        settled(&control, &thread).await;
        let committed = request(&control, observe(Some(painted), Some(start as u64), None)).await;
        assert_eq!(committed["painted"]["state"], "saved");
        let rows = committed["window"]["items"].as_array().unwrap();
        let index = rows
            .iter()
            .position(|item| item["node_id"] == reply_id)
            .unwrap();
        assert_eq!(rows[index + 1]["node_id"], committed["tail_node_id"]);
        let display = committed["display"].as_array().unwrap();
        // The bounded digest proof cannot read a row of this size. Use the
        // public positioned display to verify the painted range and any text
        // appended to that same row during settlement.
        let saved = &display[index];
        let page_start = saved["projection"]["page"]["start"].as_u64().unwrap() as usize;
        let saved_end = saved["projection"]["total_chars"].as_u64().unwrap() as usize;
        let relative_start = start.checked_sub(page_start).unwrap();
        let relative_end = end.checked_sub(page_start).unwrap();
        let relative_saved_end = saved_end.checked_sub(page_start).unwrap();
        let saved_text = saved["text"].as_str().unwrap();
        assert_eq!(saved_text.get(relative_start..relative_end), Some(tail));
        let unsent = format!("{} TERMINAL END", &crossing[published.len()..]);
        let appended = saved_end.checked_sub(end).unwrap();
        assert!(appended < unsent.len());
        assert_eq!(
            saved_text.get(relative_end..relative_saved_end),
            Some(&unsent[..appended]),
        );
        let overflow_id = rows[index + 1]["node_id"].as_str().unwrap();
        let beginning = request(&control, observe(None, Some(0), Some(overflow_id.into()))).await;
        assert_eq!(
            beginning["window"]["items"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["node_id"],
            overflow_id
        );
        let overflow = beginning["display"].as_array().unwrap().last().unwrap();
        assert_eq!(overflow["projection"]["page"]["start"], 0);
        let first_page = overflow["text"].as_str().unwrap();
        assert!(!first_page.is_empty());
        assert!(
            unsent[appended..].starts_with(first_page),
            "overflow must continue exactly where the same-ID row ends"
        );
        assert!(
            display[index + 1]["text"]
                .as_str()
                .unwrap()
                .ends_with("STREAMED OVERFLOW TERMINAL END")
        );
        fixture.close().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachment_edits_requalify_a_live_reply_without_moving_it() {
    use crate::runtime_features::request;
    use shellboy::protocol::{AttachmentAddArgs, AttachmentKind, AttachmentRemoveArgs};

    bounded("attachment edits requalify a live reply", async {
        let mut fixture = Fixture::new().await;
        let control = fixture.control.clone();
        let thread = thread(&control).await;
        let at = cursor(&poll(&control, None, &[&thread], 0).await);
        send(&control, &thread, "Show a reply").await;
        let provider = fixture.next_request().await;
        let admitted = poll(&control, Some(&at), &[&thread], 0).await;
        let first = entry(&admitted, &thread).expect("textless admission");
        assert!(first["deltas"].as_array().unwrap().is_empty());
        let attempt_id = first["attempt_id"].as_str().unwrap();
        let reply_id = first["reply_id"].as_str().unwrap();
        let ordinal = first["position"]["ordinal"].as_u64().unwrap();
        let mut revision = first["position"]["revision"].as_u64().unwrap();

        let file = fixture._root.path().join("note.txt");
        std::fs::write(&file, "fixture attachment").unwrap();
        let added = request(
            &control,
            Command::AttachmentAdd(AttachmentAddArgs {
                thread_id: Some(thread.clone()),
                paths: vec![file.to_string_lossy().into_owned()],
                kind: AttachmentKind::File,
            }),
        )
        .await;
        let after_add = poll(&control, Some(&cursor(&admitted)), &[&thread], 0).await;
        let updated = entry(&after_add, &thread).expect("placement after attachment add");
        assert_eq!(updated["reply_id"], reply_id);
        assert_eq!(updated["position"]["ordinal"], ordinal);
        assert!(updated["position"]["revision"].as_u64().unwrap() > revision);
        revision = updated["position"]["revision"].as_u64().unwrap();

        request(
            &control,
            Command::AttachmentRemove(AttachmentRemoveArgs {
                thread_id: Some(thread.clone()),
                attachment_id: added[0]["attachment_id"].as_str().unwrap().to_owned(),
            }),
        )
        .await;
        let after_remove = poll(&control, Some(&cursor(&after_add)), &[&thread], 0).await;
        let updated = entry(&after_remove, &thread).expect("placement after attachment removal");
        assert_eq!(updated["reply_id"], reply_id);
        assert_eq!(updated["position"]["ordinal"], ordinal);
        assert!(updated["position"]["revision"].as_u64().unwrap() > revision);

        provider.complete("done");
        // Removing the file from selection does not cancel its accepted source.
        // The driver delivers that source at the next safe Turn boundary.
        fixture.next_request().await.complete("attachment observed");
        settled(&control, &thread).await;
        let finished = poll(&control, Some(&cursor(&after_remove)), &[&thread], 0).await;
        assert!(
            finished["attempt_ends"]
                .as_array()
                .unwrap()
                .iter()
                .any(|end| end["attempt_id"] == attempt_id && end["outcome"] == "adopted")
        );
        fixture.close().await;
    })
    .await;
}
