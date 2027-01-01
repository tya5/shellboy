//! Responses retries through a real owner with a synthetic loopback provider.
extern crate shellboy;
#[path = "support/response_retry_fixture.rs"]
mod fixture;
use fixture::{
    Fixture, FixtureSettings, Reply, changed, fixture_request_log_lines, proxy, request,
    terminal_sse,
};
use serde_json::{Value, json};
use shellboy::{app::DataOwner, control::Control, protocol::*};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transient_http_errors_retry_consumed_error_bodies_with_bounded_backoff() {
    // 429 and 5xx have distinct public usage counters; 5xx shares one retry path.
    for status in [429, 503] {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        let first = fixture.incoming().await;
        let original = first.body;
        let retry_after = "Retry-After: invalid-fixture\r\n";
        first
            .reply
            .send(Reply::error(status, retry_after))
            .ok()
            .unwrap();
        let second = fixture.incoming().await;
        let saved_before_retry = fixture.attempts().await[0].clone();
        assert_eq!(second.body, original, "retry changed the prepared request");
        second.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(fixture.settled().await, "completed", "HTTP {status}");
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].0, "failed");
        assert_eq!(attempts[1].0, "completed");
        let first_error = attempts[0].1.as_ref().unwrap();
        assert_eq!(first_error["rate_observation"]["status"], status);
        assert_eq!(first_error["rate_observation"]["retry_after_present"], true);
        assert!(first_error["rate_observation"]["retry_after_ms"].is_null());
        assert_eq!(first_error["rate_observation"]["applied_wait_ms"], 0);
        assert_eq!(attempts[0], saved_before_retry);
        let turn = fixture.accepted.turn_id.clone().unwrap();
        let wait=fixture.control.store.database.call({let turn=turn.clone(); move |db| Ok(db.query_row("SELECT json_extract(input_manifest_json,'$.rate_observation.applied_wait_ms') FROM model_attempt WHERE turn_id=?1 AND state='completed'",[turn],|r|r.get::<_,i64>(0))?)}).await.unwrap();
        assert!(wait >= 10);
        for group_by in [None, Some("thread".into())] {
            let grouped = group_by.is_some();
            let result = request(
                &fixture.control,
                Command::UsageGet(UsageGetArgs {
                    turn_id: Some(turn.clone()),
                    group_by,
                    ..Default::default()
                }),
            )
            .await;
            let result = if grouped {
                &result["items"][0]
            } else {
                &result
            };
            let rates = &result["connection_rates"]["by_connection"]["fixture"];
            assert_eq!(rates["applied_wait_ms"], wait);
            assert_eq!(rates["http_429"], u64::from(status == 429));
            assert_eq!(rates["http_5xx"], u64::from(status >= 500));
        }
        let retry = &first_error["automatic_retry"];
        assert_eq!(retry["number"], 1);
        assert_eq!(retry["limit"], 2);
        assert_eq!(retry["delay_ms"], 10);
        assert_eq!(retry["possible_duplicate_charge"], true);
        let recovery_artifacts: i64 = fixture
            .control
            .store
            .database
            .call(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM node WHERE kind='incomplete_response'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(recovery_artifacts, 0);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retry_budget_is_exact_and_zero_disables_retries() {
    for limit in [0, 2] {
        let mut fixture = Fixture::new(limit, 10, 5_000).await;
        for _ in 0..=limit {
            fixture
                .incoming()
                .await
                .reply
                .send(Reply::error(503, ""))
                .ok()
                .unwrap();
        }
        assert_eq!(fixture.settled().await, "recovery_wait");
        assert_eq!(fixture_request_log_lines(&fixture), limit as usize + 1);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn successful_tool_groups_reset_consecutive_budget_but_context_overflow_does_not() {
    let mut fixture = Fixture::new(2, 10, 5_000).await;
    let mut pending = fixture.incoming().await;
    for number in 1..=3 {
        pending.reply.send(Reply::error(503, "")).ok().unwrap();
        let retried = fixture.incoming().await;
        let response = json!({
            "id":format!("response-tool-{number}"),"status":"completed",
            "output":[{"type":"function_call","name":"shell",
                "call_id":format!("call-{number}"),
                "arguments":json!({"command":format!("echo retry-group-{number}")}).to_string()}]
        });
        retried
            .reply
            .send(Reply::http(
                200,
                "application/json",
                &response.to_string(),
                "",
            ))
            .ok()
            .unwrap();
        pending = fixture.incoming_after_tool().await;
        assert!(
            pending.body["input"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| {
                    item["type"] == "function_call_output"
                        && item["call_id"] == format!("call-{number}")
                })
        );
    }
    pending.reply.send(Reply::error(503, "")).ok().unwrap();
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(503, ""))
        .ok()
        .unwrap();
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(503, ""))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 9);
    assert_eq!(
        attempts.last().unwrap().1.as_ref().unwrap()["automatic_retry_exhausted"],
        json!({"retries":2,"limit":2})
    );
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_an_empty_response_body_retries_before_any_successful_response_bytes() {
    for reply in [
        Reply {
            bytes: Vec::new(),
            hold_open: false,
        },
        Reply::partial("", false),
        Reply::http(200, "text/event-stream", "", ""),
    ] {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        fixture.incoming().await.reply.send(reply).ok().unwrap();
        fixture
            .incoming()
            .await
            .reply
            .send(Reply::success())
            .ok()
            .unwrap();
        assert_eq!(fixture.settled().await, "completed");
        assert_eq!(fixture.attempts().await.len(), 2);
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_and_partial_output_transport_loss_retry_by_default_without_executing_tools() {
    let tool = json!({"type":"response.function_call_arguments.delta","item_id":"synthetic_call","delta":"{\"command\":"});
    let text = json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":"visible partial text"});
    let body = format!(": heartbeat\n\ndata: {tool}\n\ndata: {text}\n\n");
    let replies = [Reply::partial(&body, false)];
    for reply in replies {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        fixture.incoming().await.reply.send(reply).ok().unwrap();
        let retried = fixture.incoming().await;
        assert!(!retried.body.to_string().contains("visible partial text"));
        assert!(!retried.body.to_string().contains("synthetic_call"));
        retried.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(fixture.settled().await, "completed");
        let shell = request(
            &fixture.control,
            Command::ShellList(
                serde_json::from_value(json!({"thread_id":fixture.accepted.thread_id})).unwrap(),
            ),
        )
        .await;
        assert!(
            shell["items"].as_array().unwrap().is_empty(),
            "incomplete streamed tool arguments executed"
        );
        assert_eq!(fixture_request_log_lines(&fixture), 2);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permanent_http_and_successful_protocol_failures_are_not_retried() {
    for reply in [
        Reply::error(401, ""),
        Reply::http(200, "application/json", "{invalid", ""),
    ] {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        fixture.incoming().await.reply.send(reply).ok().unwrap();
        assert_eq!(fixture.settled().await, "recovery_wait");
        assert_eq!(fixture_request_log_lines(&fixture), 1);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalled_empty_or_partial_response_retries() {
    for body in [
        "",
        ": heartbeat\n\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"timeout-partial\"}\n\n",
    ] {
        let mut fixture = Fixture::new(2, 10, 300).await;
        fixture
            .incoming()
            .await
            .reply
            .send(Reply::partial(body, true))
            .ok()
            .unwrap();
        fixture
            .incoming()
            .await
            .reply
            .send(Reply::success())
            .ok()
            .unwrap();
        assert_eq!(fixture.settled().await, "completed");
        assert_eq!(fixture.attempts().await.len(), 2);
        let attempts = fixture.attempts().await;
        assert!(
            attempts[0]
                .1
                .as_ref()
                .unwrap()
                .to_string()
                .contains("timeout")
        );
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_cancels_a_persisted_retry_wait_without_another_request() {
    let mut fixture = Fixture::new(2, 30_000, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 30\r\n"))
        .ok()
        .unwrap();
    fixture.waiting_for_retry().await;
    crate::test_watchdog::watchdog(
        "tests/response_retries.rs: stop_cancels_a_persisted_retry_wait_without_another_request",
        request(
            &fixture.control,
            Command::RunStop(shellboy::protocol::RunStopTarget::exact(
                fixture.accepted.run_id.clone().unwrap(),
            )),
        ),
    )
    .await
    .expect("stop did not finish within fixture watchdog");
    assert_eq!(fixture.settled().await, "stopped");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 1);
    let rate = &attempts[0].1.as_ref().unwrap()["rate_observation"];
    assert_eq!(rate["status"], 429);
    assert_eq!(rate["retry_after_ms"], 30_000);
    assert_eq!(rate["applied_wait_ms"], 0);
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_shutdown_cancels_a_persisted_retry_wait_without_another_request() {
    let mut fixture = Fixture::new(2, 30_000, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(503, "Retry-After: 30\r\n"))
        .ok()
        .unwrap();
    fixture.waiting_for_retry().await;
    crate::test_watchdog::watchdog("tests/response_retries.rs: owner_shutdown_cancels_a_persisted_retry_wait_without_another_request", fixture.control.shutdown())
        .await
        .expect("shutdown did not finish within fixture watchdog")
        .unwrap();
    assert_eq!(fixture.attempts().await.len(), 1);
    fixture.no_more_requests().await;
    crate::test_watchdog::watchdog("tests/response_retries.rs: owner_shutdown_cancels_a_persisted_retry_wait_without_another_request", fixture.owner.shutdown())
        .await
        .expect("owner shutdown did not finish")
        .unwrap();
    fixture.server.abort();
    let _ = fixture.server.await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_retry_after_over_ten_minutes_is_deferred_instead_of_shortened() {
    let mut fixture = Fixture::new(2, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(503, "Retry-After: 601\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 1);
    let error = attempts[0].1.as_ref().unwrap();
    assert!(error.get("automatic_retry").is_none());
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("automatic wait limit is 600s")
    );
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_retry_is_audited_outside_selected_history_and_never_replayed_or_executed() {
    let mut fixture = Fixture::new(2, 10, 5_000).await;
    let tool = json!({"type":"function_call","id":"unadopted_call","call_id":"must_not_execute",
        "name":"shell","arguments":"{\"command\":\"echo never-run\"}"});
    let body = format!(
        "data: {}\n\ndata: {}\n\n",
        json!({"type":"response.output_text.delta","delta":"paid-partial-fixture"}),
        json!({"type":"response.output_item.done","output_index":0,"item":tool})
    );
    fixture
        .incoming()
        .await
        .reply
        .send(terminal_sse(&body, TERMINAL_SSE_500, ""))
        .ok()
        .unwrap();
    let next = fixture.incoming().await;
    assert!(!next.body.to_string().contains("paid-partial-fixture"));
    assert!(!next.body.to_string().contains("must_not_execute"));
    next.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(fixture.settled().await, "completed");
    let attempts = fixture.attempts().await;
    let failure = attempts[0].1.as_ref().unwrap();
    assert_terminal_stream_failure(failure, Some(500));
    let retry = &failure["automatic_retry"];
    assert_eq!(retry["partial_response_discarded"], true);
    assert_eq!(retry["possible_duplicate_charge"], true);
    fixture.control.store.database.call(|db| {
        let (saved, selected): (String, i64) = db.query_row(
            "SELECT n.payload_json, EXISTS(SELECT 1 FROM thread_path p WHERE p.node_id=n.id) FROM node n WHERE n.kind='incomplete_response'",
            [], |row| Ok((row.get(0)?, row.get(1)?)))?;
        assert!(saved.contains("paid-partial-fixture"));
        assert!(saved.contains("must_not_execute"));
        assert_eq!(selected, 0, "failed partial response entered model replay");
        assert_eq!(db.query_row("SELECT count(*) FROM shell_execution", [], |row| row.get::<_, i64>(0))?, 0);
        Ok(())
    }).await.unwrap();
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_eligible_failure_reduces_but_first_retry_is_unchanged() {
    let has_user_text = |body: &Value, marker: &str| {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "user")
            .flat_map(|item| item["content"].as_array().into_iter().flatten())
            .any(|part| {
                part["type"] == "input_text"
                    && part["text"]
                        .as_str()
                        .is_some_and(|text| text.contains(marker))
            })
    };
    let mut f = Fixture::with_history(8, 10, 500, true, Some(10_000), "current request").await;
    for _ in 0..2 {
        let pending = f.incoming().await;
        assert!(
            has_user_text(&pending.body, "DENSE_OLD_CONTEXT"),
            "first retry keeps the old context"
        );
        pending.reply.send(Reply::error(503, "")).ok().unwrap();
    }
    let reduced = f.incoming().await;
    assert!(!has_user_text(&reduced.body, "DENSE_OLD_CONTEXT"));
    assert!(has_user_text(&reduced.body, "current request"));
    reduced.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_overflow_reduces_immediately_within_the_same_retry_budget() {
    let mut f = Fixture::with_history(1, 10, 5000, true, Some(10_000), "current request").await;
    f.incoming()
        .await
        .reply
        .send(Reply::http(
            400,
            "application/json",
            &json!({"error":{"code":"context_length_exceeded","message":"context limit"}})
                .to_string(),
            "",
        ))
        .ok()
        .unwrap();
    let reduced = f.incoming().await;
    assert!(!reduced.body.to_string().contains("DENSE_OLD_CONTEXT"));
    reduced.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(f.attempts().await.len(), 2);
    f.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_automatic_reduction_and_rate_limits_preserve_input() {
    for (enabled, status) in [(false, 503), (true, 429)] {
        let mut f = Fixture::with_history(3, 10, 5000, enabled, Some(10_000), "current").await;
        for _ in 0..3 {
            let request = f.incoming().await;
            assert!(request.body.to_string().contains("DENSE_OLD_CONTEXT"));
            request.reply.send(Reply::error(status, "")).ok().unwrap();
        }
        let request = f.incoming().await;
        assert!(request.body.to_string().contains("DENSE_OLD_CONTEXT"));
        request.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(f.settled().await, "completed");
        f.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_maximum_is_api_free_and_recovery_retry_uses_the_new_model() {
    use shellboy::protocol::{ContextEditAction, ContextEditArgs, ThreadSetArgs};
    let mut f = Fixture::with_history(0, 10, 5000, true, Some(10_000), "current").await;
    f.incoming()
        .await
        .reply
        .send(Reply::error(400, ""))
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let thread = f.accepted.thread_id.clone();
    let edit = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::ContextEdit(ContextEditArgs {
                max_chars: None,
                thread_id: Some(thread.clone()),
                action: ContextEditAction::Maximal,
                from_node_id: None,
                to_node_id: None,
            }),
        ))
        .await;
    assert!(edit.ok, "{:?}", edit.error);
    let operation = edit.operation_id.clone();
    let mut events = f.control.subscribe();
    crate::test_watchdog::watchdog("tests/response_retries.rs: manual_maximum_is_api_free_and_recovery_retry_uses_the_new_model", async {
        loop {
            let result = f
                .control
                .request(Request::new(
                    format!("{}:{}", f.control.store.operation_epoch.current(), uuid::Uuid::new_v4()),
                    Command::OperationGet(shellboy::protocol::OperationTarget {
                        operation_id: operation.clone(),
                    }),
                ))
                .await;
            if result
                .result
                .as_ref()
                .is_some_and(|r| r["downstream"]["state"] == "completed")
            {
                break;
            }
            changed(&mut events, &thread, std::panic::Location::caller()).await;
        }
    })
    .await
    .expect("manual maximum compaction must finish within the fixture watchdog");
    assert_eq!(
        f.attempts().await.len(),
        1,
        "manual edit issues no model request"
    );
    let changed = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::ThreadSet(Box::new(ThreadSetArgs {
                thread_id: Some(thread),
                model: Some("changed-model".into()),
                ..Default::default()
            })),
        ))
        .await;
    assert!(changed.ok, "{:?}", changed.error);
    let retried = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::RunRetry(shellboy::protocol::RunRetryArgs::exact(
                f.accepted.run_id.clone().unwrap(),
            )),
        ))
        .await;
    assert!(retried.ok, "{:?}", retried.error);
    let next = f.incoming().await;
    assert_eq!(next.body["model"], "changed-model");
    assert!(!next.body.to_string().contains("DENSE_OLD_CONTEXT"));
    next.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.close().await;
}

/// The first large-input trim runs at a closed-loop boundary (the seeded
/// history ends with a final answer). Once the Turn's own tool loop is open,
/// #182 defers the second trim: transient failures retry unchanged and the
/// deferral is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_turn_defers_the_large_input_trim_while_its_tool_loop_is_open() {
    fn tool(name: &str, command: String) -> Reply {
        Reply::http(200,"application/json",&json!({"id":name,"status":"completed","output":[{
            "type":"function_call","call_id":name,"name":"shell","arguments":json!({"command":command}).to_string()
        }]}).to_string(),"")
    }
    let mut f =
        Fixture::with_history(8, 10, 5000, true, Some(10_000), "protected current request").await;
    for _ in 0..2 {
        f.incoming()
            .await
            .reply
            .send(Reply::error(503, ""))
            .ok()
            .unwrap();
    }
    let reduced = f.incoming().await;
    assert!(!reduced.body.to_string().contains("DENSE_OLD_CONTEXT"));
    reduced
        .reply
        .send(tool(
            "first-work",
            format!("echo FIRST_PROGRESS{}", "x".repeat(10_000)),
        ))
        .ok()
        .unwrap();
    f.incoming_after_tool()
        .await
        .reply
        .send(tool("second-work", "echo SECOND_PROGRESS".into()))
        .ok()
        .unwrap();
    for _ in 0..2 {
        f.incoming_after_tool()
            .await
            .reply
            .send(Reply::error(503, ""))
            .ok()
            .unwrap();
    }
    let reduced_again = f.incoming().await;
    assert!(reduced_again.body.to_string().contains("FIRST_PROGRESS"));
    assert!(reduced_again.body.to_string().contains("SECOND_PROGRESS"));
    assert!(
        reduced_again
            .body
            .to_string()
            .contains("protected current request")
    );
    reduced_again.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM replacement WHERE format_version='context-trim-v1'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            assert!(
                db.query_row(
                    "SELECT count(*) FROM automatic_compaction WHERE outcome='deferred'",
                    [],
                    |r| r.get::<_, i64>(0)
                )? >= 1
            );
            Ok(())
        })
        .await
        .unwrap();
    f.close().await;
}

/// #185/#182: an overflow inside a huge Turn must not silently drop user
/// input delivered in that Turn. With the tool loop open, the overflow falls
/// back to the active-Turn summary: the request stays in place, the summarizer
/// sees every mid-Turn message in order and must keep its instructions, and a
/// message after the latest round stays on the path.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overflow_trim_keeps_every_user_input_of_the_active_turn() {
    fn tool(name: &str, command: String) -> Reply {
        Reply::http(200,"application/json",&json!({"id":name,"status":"completed","output":[{
            "type":"function_call","call_id":name,"name":"shell","arguments":json!({"command":command}).to_string()
        }]}).to_string(),"")
    }
    let mut f = Fixture::with_history(8, 10, 5000, true, None, "TURN_REQUEST_MARKER").await;
    let thread = f.accepted.thread_id.clone();
    let mut sent = Vec::new();
    for (index, work) in ["early-work", "middle-work", "late-work"]
        .into_iter()
        .enumerate()
    {
        let current = f.incoming().await;
        // A leader/user message arrives while the Turn is waiting on the model;
        // it is delivered into this Turn at the next boundary.
        let text = format!("MIDTURN_INSTRUCTION_{index}");
        request(
            &f.control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: Some("leader".into()),
                deliver: Deliver::Next,
                thread_id: Some(thread.clone()),
                text: text.clone(),
            }),
        )
        .await;
        sent.push(text);
        current
            .reply
            .send(tool(
                work,
                format!("echo {}{}", work.to_uppercase(), "x".repeat(20_000)),
            ))
            .ok()
            .unwrap();
    }
    let overflowing = f.incoming_after_tool().await;
    let body = overflowing.body.to_string();
    for text in &sent {
        assert!(
            body.contains(text.as_str()),
            "{text} was delivered into the Turn before the overflow"
        );
    }
    overflowing
        .reply
        .send(Reply::http(
            400,
            "application/json",
            &json!({"error":{"code":"context_length_exceeded","message":"context limit"}})
                .to_string(),
            "",
        ))
        .ok()
        .unwrap();
    // Map segments and their reduce are tool-free summary requests.
    let mut summaries = 0;
    let mut material = String::new();
    let reduced = loop {
        let next = f.incoming().await;
        if next.body["tools"] != json!([]) {
            break next;
        }
        summaries += 1;
        assert!(summaries <= 8, "bounded summary requests");
        let body = next.body.to_string();
        assert!(body.contains("User instructions to keep"));
        material.push_str(&body);
        next.reply
            .send(Reply::http(
                200,
                "application/json",
                &json!({"id":format!("summary-{summaries}"),"status":"completed","output":[{
                "type":"message","role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"## Goal\nwork summarized"}]}]})
                .to_string(),
                "",
            ))
            .ok()
            .unwrap();
    };
    assert!(summaries >= 1, "the active-Turn summary ran");
    // Map HTTP requests run concurrently, so arrival order is not source order.
    // Every source must still be presented; durable provenance below checks chronology.
    for marker in [
        "EARLY-WORK",
        "MIDTURN_INSTRUCTION_0",
        "MIDDLE-WORK",
        "MIDTURN_INSTRUCTION_1",
    ] {
        assert!(
            material.contains(marker),
            "summary map inputs omitted {marker}"
        );
    }
    let input = reduced.body["input"].as_array().unwrap().clone();
    let reduced_text = reduced.body.to_string();
    assert!(reduced_text.contains("TURN_REQUEST_MARKER"));
    assert!(
        !reduced_text.contains("EARLY-WORKxxxx"),
        "summarized work proves the reduction ran"
    );
    let notice = input
        .iter()
        .position(|item| {
            item.to_string()
                .contains("tool work below in the active Turn was summarized")
        })
        .expect("active-Turn summary notice");
    assert!(
        input
            .iter()
            .all(|item| item.get("type").is_none_or(|t| t == "message")),
        "no tool call or result remains: {input:?}"
    );
    let request_at = input
        .iter()
        .position(|item| item.to_string().contains("TURN_REQUEST_MARKER"))
        .unwrap();
    // #182 user decision B (simplified): messages delivered during the
    // replaced rounds are carried by the summary (the mock does not echo
    // them); the last message arrived after the latest round and stays.
    assert!(
        input[notice]
            .to_string()
            .contains("2 user message(s) delivered during the summarized work")
    );
    let third = input
        .iter()
        .position(|item| item.to_string().contains("MIDTURN_INSTRUCTION_2"))
        .unwrap();
    assert!(
        request_at < notice && notice < third,
        "order: request, summary, later message: {input:?}"
    );
    reduced.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM shell_execution", [], |r| r
                    .get::<_, i64>(0))?,
                3
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM replacement WHERE format_version='context-trim-v1'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM node WHERE kind='summary'", [], |r| {
                    r.get::<_, i64>(0)
                })?,
                1
            );
            let summary_node: String = db.query_row("SELECT id FROM node WHERE kind='summary' ORDER BY rowid DESC LIMIT 1", [], |r| r.get(0))?;
            let ordered_sources = db.prepare("SELECT n.payload_json FROM replacement r JOIN replacement_source s ON s.replacement_id=r.id JOIN node n ON n.id=s.source_node_id WHERE r.output_node_id=?1 ORDER BY s.ordinal")?
                .query_map([summary_node], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let source_text = ordered_sources.join("\n");
            let at = |marker: &str| source_text.find(marker).unwrap_or_else(|| panic!("missing source marker {marker}"));
            assert!(at("EARLY-WORK") < at("MIDTURN_INSTRUCTION_0"));
            assert!(at("MIDTURN_INSTRUCTION_0") < at("MIDDLE-WORK"));
            assert!(at("MIDDLE-WORK") < at("MIDTURN_INSTRUCTION_1"));
            Ok(())
        })
        .await
        .unwrap();
    f.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreducible_explicit_overflow_recovers_without_any_resend() {
    let mut f = Fixture::with_history(8, 10, 5000, true, None, "only protected request").await;
    let first = f.incoming().await;
    let target = f.accepted.thread_id.clone();
    let turn = f.accepted.turn_id.clone().unwrap();
    f.control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let request: String = tx.query_row(
                "SELECT message_node_id FROM receipt WHERE turn_id=?1",
                [turn],
                |r| r.get(0),
            )?;
            let revision: i64 = tx.query_row(
                "SELECT selection_revision FROM thread WHERE id=?1",
                [&target],
                |r| r.get(0),
            )?;
            shellboy::history::select_path(
                &tx,
                &target,
                revision as u64,
                &[request],
                "2026-10-30T00:00:00Z",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    first.reply.send(Reply::http(400,"application/json",&json!({"error":{"code":"context_length_exceeded","message":"explicit capacity rejection"}}).to_string(),"")).ok().unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let attempts = f.attempts().await;
    assert_eq!(
        attempts.len(),
        1,
        "no retry is admitted for unchanged explicitly rejected input"
    );
    assert_eq!(
        f.reduction_outcomes().await,
        [Some("no_safe_reduction".into())]
    );
    let detail = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::TurnGet(TurnTarget {
                turn_id: f.accepted.turn_id.clone().unwrap(),
            }),
        ))
        .await;
    assert!(detail.ok);
    let reason = &detail.result.unwrap()["context"]["recovery_reason"];
    assert_eq!(reason["details"]["automatic_retries"], 0);
    assert_eq!(reason["details"]["automatic_reduction_unavailable"], true);
    assert!(
        reason["message"]
            .as_str()
            .unwrap()
            .contains("no further automatic input reduction")
    );
    // The activity shows the model's own message; the hint keeps this fact (#752).
    assert!(
        reason["hint"]
            .as_str()
            .unwrap()
            .starts_with("No further automatic input reduction is available. "),
        "{reason}"
    );
    // The activity reads the kind from the attempt the reason names (#752).
    let thread = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::ThreadGet(ThreadGetArgs {
                thread_id: Some(f.accepted.thread_id.clone()),
                display: false,
                include_execution: false,
            }),
        ))
        .await;
    let attempt = &thread.result.unwrap()["activity"]["current_attempt"];
    assert_eq!(reason["details"]["attempt_id"], attempt["attempt_id"]);
    assert_eq!(attempt["error_kind"], "model_context_limit");
    assert_eq!(attempt["error_message"], "explicit capacity rejection");
    assert!(
        f.requests.try_recv().is_err(),
        "no outbound request is queued after terminal recovery"
    );
    f.close().await;
}

async fn usage_limit_new_conversation(f: &mut Fixture) {
    let thread = request(
        &f.control,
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
    f.accepted = serde_json::from_value(
        request(
            &f.control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread),
                text: "synthetic quota observation".into(),
            }),
        )
        .await,
    )
    .unwrap();
}

#[tokio::test]
async fn explicit_usage_limit_recovers_without_resend_blocks_other_thread_and_expires() {
    let mut f = Fixture::new(8, 60_000, 120_000).await;
    let resets_at = chrono::Utc::now().timestamp() + 3600;
    let fact = json!({"error":{"type":"usage_limit_reached","resets_at":resets_at,"limit_window_minutes":10080}});
    let first = f.incoming().await;
    first
        .reply
        .send(Reply::http(429, "application/json", &fact.to_string(), ""))
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let run = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: f.accepted.run_id.clone().unwrap(),
        }),
    )
    .await;
    let reason = &run["context"]["recovery_reason"];
    let limit = &reason["details"]["usage_limit"];
    assert_eq!(limit["resets_at"], resets_at);
    assert_eq!(limit["limit_window_minutes"], 10080);
    assert_eq!(limit["locally_blocked"], false);
    assert!(
        reason["message"]
            .as_str()
            .unwrap()
            .contains(limit["resets_at_utc"].as_str().unwrap())
    );
    assert!(reason["hint"].as_str().unwrap().contains("/model"));
    usage_limit_new_conversation(&mut f).await;
    assert_eq!(f.settled().await, "recovery_wait");
    assert_eq!(fixture_request_log_lines(&f), 1);
    let run = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: f.accepted.run_id.clone().unwrap(),
        }),
    )
    .await;
    assert_eq!(
        run["context"]["recovery_reason"]["details"]["usage_limit"]["locally_blocked"],
        true
    );
    assert!(run["context"]["recovery_reason"]["details"]["http"].is_null());
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(3602)).await;
    tokio::time::resume();
    usage_limit_new_conversation(&mut f).await;
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(fixture_request_log_lines(&f), 2);
    f.close().await;
}

#[tokio::test]
async fn human_retry_usage_limit_observes_early_reset_and_unblocks_the_connection() {
    let mut f = Fixture::new(0, 60_000, 120_000).await;
    let reset = chrono::Utc::now().timestamp() + 3600;
    let limit = |resets_at| {
        Reply::http(
            429,
            "application/json",
            &json!({
                "error": {"type": "usage_limit_reached", "resets_at": resets_at}
            })
            .to_string(),
            "",
        )
    };
    f.incoming().await.reply.send(limit(reset)).ok().unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let original = f.accepted.clone();

    usage_limit_new_conversation(&mut f).await;
    assert_eq!(f.settled().await, "recovery_wait");
    assert_eq!(
        fixture_request_log_lines(&f),
        1,
        "another Thread stays blocked"
    );
    f.accepted = original;
    let retry = Command::RunRetry(RunRetryArgs::exact(f.accepted.run_id.clone().unwrap()));
    request(&f.control, retry.clone()).await;
    let replacement = reset - 1800;
    f.incoming()
        .await
        .reply
        .send(limit(replacement))
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let original = f.accepted.clone();
    usage_limit_new_conversation(&mut f).await;
    assert_eq!(f.settled().await, "recovery_wait");
    let blocked = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: f.accepted.run_id.clone().unwrap(),
        }),
    )
    .await;
    let fact = &blocked["context"]["recovery_reason"]["details"]["usage_limit"];
    assert_eq!(fact["resets_at"], replacement);
    assert_eq!(fact["locally_blocked"], true);
    assert_eq!(fixture_request_log_lines(&f), 2);

    f.accepted = original;
    request(&f.control, retry).await;
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    usage_limit_new_conversation(&mut f).await;
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(fixture_request_log_lines(&f), 4);
    f.close().await;
}

#[tokio::test]
async fn human_retry_usage_limit_from_header_survives_a_transient_response() {
    let mut f = Fixture::new(1, 10, 5_000).await;
    f.incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 3600\r\n"))
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let original = f.accepted.clone();
    let run = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: original.run_id.clone().unwrap(),
        }),
    )
    .await;
    assert_eq!(
        run["context"]["recovery_reason"]["details"]["usage_limit"]["kind"],
        "rate_limit_retry_after"
    );
    usage_limit_new_conversation(&mut f).await;
    assert_eq!(f.settled().await, "recovery_wait");
    assert_eq!(fixture_request_log_lines(&f), 1);

    f.accepted = original;
    request(
        &f.control,
        Command::RunRetry(RunRetryArgs::exact(f.accepted.run_id.clone().unwrap())),
    )
    .await;
    let resumed = f.incoming().await;
    resumed.reply.send(Reply::error(503, "")).ok().unwrap();
    let resent = f.incoming().await;
    assert_eq!(resumed.body, resent.body);
    resent.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    usage_limit_new_conversation(&mut f).await;
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(fixture_request_log_lines(&f), 4);
    f.close().await;
}

#[tokio::test]
async fn short_explicit_usage_limit_keeps_the_normal_retry_schedule() {
    let mut f = Fixture::new(8, 60_000, 120_000).await;
    let reset = chrono::Utc::now().timestamp() + 30;
    let body = json!({"error":{"type":"usage_limit_reached","resets_at":reset}}).to_string();
    f.incoming()
        .await
        .reply
        .send(Reply::http(429, "application/json", &body, ""))
        .ok()
        .unwrap();
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(fixture_request_log_lines(&f), 2);
    let attempts = f.attempts().await;
    assert_eq!(attempts.len(), 2);
    assert_eq!(
        attempts[0].1.as_ref().unwrap()["automatic_retry"]["number"],
        1
    );
    f.close().await;
}

#[tokio::test]
async fn unknown_429_keeps_retry_policy_without_inferred_usage_limit() {
    let mut f = Fixture::new(8, 60_000, 120_000).await;
    // Zero Retry-After keeps ordinary retry eligibility; the shared gate adds its safety floor.
    f.incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 0\r\n"))
        .ok()
        .unwrap();
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    assert_eq!(fixture_request_log_lines(&f), 2);
    let attempts = f.attempts().await;
    assert_eq!(attempts.len(), 2);
    assert_eq!(
        attempts[0].1.as_ref().unwrap()["automatic_retry"]["number"],
        1
    );
    assert!(
        attempts[0].1.as_ref().unwrap()["error"]
            .get("usage_limit")
            .is_none()
    );
    f.close().await;
}

/// A documented thinking-binding refusal consumes one shared retry slot for
/// the reasoning-stripped POST. Zero slots permit no resend. A second refusal
/// never resends, even when another slot remains.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thinking_binding_rejection_is_resent_once_without_reasoning_and_recorded() {
    const BINDING: &str = "messages.3.content.0: Invalid `signature` in `thinking` block. The block is bound to a different conversation. Remove the block, or set `thinking.block_binding.prefix_mismatch_behavior` to \"drop_block\".";
    let binding = || {
        Reply::http(
            400,
            "application/json",
            &json!({"type":"error","error":{"code":"invalid_request_error","message":BINDING}})
                .to_string(),
            "",
        )
    };
    for (slots, second_rejection) in [(0, false), (1, false), (2, true)] {
        let mut f = Fixture::new(slots, 10, 5_000).await;
        let first = f.incoming().await;
        first.reply.send(Reply::http(200,"application/json",&json!({"id":"tool","status":"completed","output":[
            {"type":"reasoning","id":"rs-tool","summary":[],"encrypted_content":"SIGNED"},
            {"type":"function_call","call_id":"call","name":"shell","arguments":json!({"command":"echo BINDING"}).to_string()}
        ]}).to_string(),"")).ok().unwrap();
        let after_tool = f.incoming_after_tool().await;
        assert!(
            after_tool.body.to_string().contains("SIGNED"),
            "reasoning is replayed before the rejection"
        );
        after_tool.reply.send(binding()).ok().unwrap();
        if slots == 0 {
            assert_eq!(f.settled().await, "recovery_wait");
            let attempts = f.attempts().await;
            assert_eq!(
                attempts.len(),
                2,
                "only the tool POST and the rejected POST"
            );
            let error = attempts[1].1.as_ref().unwrap();
            assert_eq!(error["error"]["provider_code"], "invalid_request_error");
            assert_eq!(error["error"]["status"], 400);
            assert!(error.get("thinking_binding_retry").is_none());
            f.no_more_requests().await;
            f.close().await;
            continue;
        }
        let resent = f.incoming().await;
        let input = resent.body["input"].as_array().unwrap();
        assert!(
            input.iter().all(|item| item["type"] != "reasoning"),
            "{input:?}"
        );
        assert!(
            input
                .iter()
                .any(|item| item["type"] == "function_call_output"),
            "tool result kept"
        );
        if second_rejection {
            resent.reply.send(binding()).ok().unwrap();
            assert_eq!(f.settled().await, "recovery_wait");
        } else {
            resent.reply.send(Reply::success()).ok().unwrap();
            assert_eq!(f.settled().await, "completed");
        }
        let attempts = f.attempts().await;
        let recorded: Vec<_> = attempts
            .iter()
            .filter_map(|(_, error)| error.as_ref())
            .filter(|error| error.get("thinking_binding_retry").is_some())
            .collect();
        assert_eq!(recorded.len(), 1, "{attempts:?}");
        assert_eq!(recorded[0]["automatic_retry"]["reason"], "thinking_binding");
        assert_eq!(recorded[0]["automatic_retry"]["number"], 1);
        assert_eq!(recorded[0]["automatic_retry"]["limit"], slots);
        assert_eq!(
            attempts.len(),
            3,
            "tool request, rejected request, one resend"
        );
        let epoch: i64 = f
            .control
            .store
            .database
            .call(|db| Ok(db.query_row("SELECT reasoning_epoch FROM thread", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(epoch, 1);
        f.no_more_requests().await;
        f.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connection_cooldown_blocks_other_thread_and_stop_remains_responsive() {
    let mut fixture = Fixture::new(0, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 30\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let thread = request(
        &fixture.control,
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
    let accepted: MessageAccepted = serde_json::from_value(
        request(
            &fixture.control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread),
                text: "second synthetic thread".into(),
            }),
        )
        .await,
    )
    .unwrap();
    crate::test_watchdog::watchdog(
        "connection cooldown stop",
        request(
            &fixture.control,
            Command::RunStop(shellboy::protocol::RunStopTarget::exact(
                accepted.run_id.unwrap(),
            )),
        ),
    )
    .await
    .expect("stop must not wait for the cooldown");
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connection_cooldown_revalidates_model_before_second_thread_sends() {
    let mut fixture = Fixture::new(0, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 1\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let thread = request(
        &fixture.control,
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
    let _: MessageAccepted = serde_json::from_value(
        request(
            &fixture.control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread.clone()),
                text: "second synthetic thread".into(),
            }),
        )
        .await,
    )
    .unwrap();
    request(
        &fixture.control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(thread),
            model: Some("changed-model".into()),
            ..Default::default()
        })),
    )
    .await;
    let sent = fixture.incoming().await;
    assert_eq!(sent.body["model"], "changed-model");
    sent.reply.send(Reply::success()).ok().unwrap();
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_restart_clears_connection_cooldown_without_resuming_old_work() {
    let mut fixture = Fixture::new(0, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 30\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let Fixture {
        _root: root,
        owner,
        control,
        mut requests,
        server,
        ..
    } = fixture;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    drop(control);
    let owner = DataOwner::start(
        Some(root.path().join("config.toml")),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    assert!(
        requests.try_recv().is_err(),
        "restart must not replay old work"
    );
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
    request(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,

            human: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(thread),
            text: "explicit post-restart work".into(),
        }),
    )
    .await;
    let next = crate::test_watchdog::watchdog(
        "owner restart clears connection cooldown without resuming old work",
        requests.recv(),
    )
    .await
    .expect("new owner must not retain the old 30-second cooldown")
    .unwrap();
    next.reply.send(Reply::success()).ok().unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

// Start paused so the five-second cooldown lands on a timer tick. Pausing
// after runtime startup can leave the deadline between ticks while loopback
// I/O inhibits auto-advance.
#[tokio::test(start_paused = true)]
async fn successful_connection_probe_releases_queued_threads_without_serializing_requests() {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let clock = tokio::task::spawn_blocking(move || {
        crate::test_watchdog::blocking_recv("hold virtual loopback clock", &held)
    });
    let mut fixture = Fixture::new(0, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 5\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let mut runs = Vec::new();
    for index in 0..3 {
        let thread = request(
            &fixture.control,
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
        let accepted: MessageAccepted = serde_json::from_value(
            request(
                &fixture.control,
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(thread),
                    text: format!("queued synthetic thread {index}"),
                }),
            )
            .await,
        )
        .unwrap();
        runs.push(accepted.run_id.unwrap());
    }
    tokio::time::advance(std::time::Duration::from_secs(5)).await;
    let probe = fixture.incoming().await;
    probe.reply.send(Reply::success()).ok().unwrap();
    let earlier = fixture.incoming().await;
    // Keep the earlier request in flight: the next queued Thread must still send.
    let later = fixture.incoming().await;
    earlier.reply.send(Reply::success()).ok().unwrap();
    later.reply.send(Reply::success()).ok().unwrap();
    // A wait with multiple conditions returns when any one is satisfied.
    for run_id in runs {
        let ended = crate::test_watchdog::watchdog(
            "released Run settles",
            request(
                &fixture.control,
                Command::Wait(WaitArgs {
                    settlement_cursor: None,
                    conditions: vec![WaitCondition::RunEnded {
                        run_id: run_id.clone(),
                    }],
                    timeout_ms: 5_000,
                }),
            ),
        )
        .await
        .unwrap();
        assert_eq!(ended["status"], "satisfied", "{ended}");
        let state = &ended["snapshot"]["conditions"][0];
        assert_eq!(state["run_id"], run_id);
        assert_eq!(state["state"], "completed", "{state}");
    }
    tokio::time::resume();
    release.send(()).unwrap();
    clock.await.unwrap().unwrap();
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_limit_stop_matches_wire_in_live_ends_and_saved_usage() {
    let response = |reason: &str| {
        json!({"type":"response.incomplete","response":{
            "id":"limited","status":"incomplete",
            "output":[{"type":"message","role":"assistant","status":"incomplete","content":[{"type":"output_text","text":"partial answer"}]}],
            "incomplete_details":{"reason":reason}
        }})
    };
    for (connection, thread_limit, wire_limit, source, reason) in [
        (
            "max_tokens=5678\n",
            Some(1234),
            json!(1234),
            Some("thread_override"),
            "max_output_tokens",
        ),
        (
            "max_tokens=5678\n",
            None,
            json!(5678),
            None,
            "content_filter",
        ),
    ] {
        let key = "max_output_tokens";
        let settings = FixtureSettings {
            connection,
            max_tokens: thread_limit,
            ..Default::default()
        };
        let mut fixture =
            Fixture::configured(0, 10, 5_000, false, None, "output limit", settings).await;
        let incoming = fixture.incoming().await;
        assert_eq!(incoming.body[key], wire_limit);
        let events = |after: Option<String>| {
            let timeout_ms = if after.is_some() { 5_000 } else { 0 };
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: after,
                thread_ids: vec![fixture.accepted.thread_id.clone()],
                timeout_ms,
                include_text: true,
                include_reasoning_activity: false,
                include_output: false,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            })
        };
        let cursor = request(&fixture.control, events(None)).await["change_cursor"]
            .as_str()
            .unwrap()
            .to_owned();
        let body = format!("data: {}\n\n", response(reason));
        incoming
            .reply
            .send(Reply::partial(&body, false))
            .ok()
            .unwrap();
        let limited = matches!(reason, "max_output_tokens" | "max_tokens" | "length");
        let settled = fixture.settled().await;
        let expected_state = if limited {
            "completed"
        } else {
            "recovery_wait"
        };
        assert_eq!(settled, expected_state, "{connection:?} / {reason}");
        let result = crate::test_watchdog::watchdog("committed attempt end", async {
            let mut cursor = cursor;
            loop {
                let result = request(&fixture.control, events(Some(cursor))).await;
                if result["attempt_ends"]
                    .as_array()
                    .is_some_and(|ends| !ends.is_empty())
                {
                    break result;
                }
                assert_ne!(result["status"], "resync_required");
                cursor = result["change_cursor"].as_str().unwrap().to_owned();
            }
        })
        .await
        .unwrap();
        let ends = result["attempt_ends"].as_array().unwrap();
        assert_eq!(ends.len(), 1, "{result}");
        let end = &ends[0];
        let attempt = end["attempt_id"].as_str().unwrap();
        let usage = request(
            &fixture.control,
            Command::UsageGet(UsageGetArgs {
                attempt_id: Some(attempt.into()),
                ..Default::default()
            }),
        )
        .await;
        if !limited {
            assert_eq!(end["outcome"], "not_adopted");
            assert!(end.get("output_limit").is_none());
            assert_eq!(usage["output_limit"], Value::Null);
        } else {
            assert_eq!(end["outcome"], "adopted");
            for (view, report) in [
                ("attempt end", &end["output_limit"]),
                ("usage", &usage["output_limit"]),
            ] {
                assert_eq!(report["stop"], true, "{view}");
                assert_eq!(report["sent_max_tokens"], wire_limit, "{view}");
                assert_eq!(report["source"].as_str(), source, "{view}");
                assert_eq!(report["connection"], "fixture", "{view}");
            }
        }
        fixture.close().await;
    }
}

const TERMINAL_SSE_500: &str = r#"{"error":{"code":"500","message":"fixture"}}"#;

fn assert_terminal_stream_failure(failure: &Value, witness: Option<u16>) {
    assert_eq!(failure["error"]["kind"], "provider");
    assert_eq!(failure["rate_observation"]["status"], 200);
    assert!(failure["error"]["status"].is_null());
    assert!(
        failure["error"]
            .get("strict_untyped_stream_error_before_done")
            .is_none()
    );
    if let Some(code) = witness {
        assert_eq!(
            failure["error"]["stream_provider_status"],
            json!({"value":code,"source":"stream_error_code"})
        );
    } else {
        assert!(failure["error"].get("stream_provider_status").is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strict_untyped_terminal_after_full_response_and_reasoning_item_retries() {
    let response = json!({
        "id": "resp_fixture", "object": "response", "created_at": 1,
        "model": "fixture", "status": "in_progress", "output": [],
        "error": null, "incomplete_details": null, "usage": null,
        "instructions": "Fixture instructions", "tools": [],
        "tool_choice": "auto", "parallel_tool_calls": true,
        "reasoning": {"effort": "medium", "summary": null},
        "text": {"format": {"type": "text"}}, "metadata": {},
        "temperature": 1.0, "top_p": 1.0, "max_output_tokens": null,
        "previous_response_id": null, "store": false, "truncation": "disabled"
    });
    let created = json!({"type": "response.created", "sequence_number": 0, "response": &response});
    let in_progress =
        json!({"type": "response.in_progress", "sequence_number": 1, "response": &response});
    let reasoning = json!({
        "type": "response.output_item.added", "sequence_number": 2, "output_index": 0,
        "item": {"id": "rs_fixture", "type": "reasoning", "summary": []}
    });
    let prefix = format!("data: {created}\n\ndata: {in_progress}\n\ndata: {reasoning}\n\n");
    for code in [500, 429] {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        let first = fixture.incoming().await;
        let event = json!({"error":{
            "code":code.to_string(), "message":"Fixture upstream closed",
            "param":"None", "type":"None"
        }});
        first
            .reply
            .send(terminal_sse(&prefix, &event.to_string(), ""))
            .ok()
            .unwrap();
        let second = fixture.incoming().await;
        assert_eq!(second.body, first.body);
        // Observe the committed attempt while the second request still awaits its reply.
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0].0, "failed");
        let failure = attempts[0].1.as_ref().unwrap();
        assert_terminal_stream_failure(failure, Some(code));
        assert_eq!(failure["raw_response"], event);
        assert_eq!(failure["partial_text"], "");
        assert_eq!(failure["partial_reasoning"], "");
        assert_eq!(failure["completed_items"], json!({}));
        assert_eq!(failure["rate_observation"]["retry_after_present"], false);
        assert_eq!(
            failure["automatic_retry"],
            json!({"number":1,"limit":2,"delay_ms":10,"partial_response_discarded":true,
                "possible_duplicate_charge":true})
        );
        second.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(fixture.settled().await, "completed");
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].0, "completed");
        assert!(attempts[1].1.is_none());
        assert_eq!(fixture_request_log_lines(&fixture), 2);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untyped_terminal_sse_does_not_retry_after_invalid_json() {
    let prefix = "data: {\"error\":{\"code\":\"599\"}\n\n";
    let mut fixture = Fixture::new(2, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(terminal_sse(prefix, TERMINAL_SSE_500, ""))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 1);
    let failure = attempts[0].1.as_ref().unwrap();
    assert_eq!(failure["error"]["kind"], "protocol");
    assert_eq!(failure["rate_observation"]["status"], 200);
    // Invalid JSON fails before the following terminal can supply a witness.
    assert!(failure["error"].get("stream_provider_status").is_none());
    assert!(failure["raw_response"].is_null());
    assert!(failure.get("automatic_retry").is_none());
    assert!(failure.get("automatic_retry_exhausted").is_none());
    assert_eq!(fixture_request_log_lines(&fixture), 1);
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untyped_terminal_sse_retry_does_not_apply_to_http_200_json() {
    let mut fixture = Fixture::new(2, 10, 5_000).await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::http(200, "application/json", TERMINAL_SSE_500, ""))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 1);
    let failure = attempts[0].1.as_ref().unwrap();
    assert_eq!(failure["rate_observation"]["status"], 200);
    assert_eq!(failure["error"]["provider_code"], "500");
    assert!(failure["error"].get("stream_provider_status").is_none());
    assert!(failure.get("automatic_retry").is_none());
    assert_eq!(fixture_request_log_lines(&fixture), 1);
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untyped_terminal_sse_uses_the_same_budget_including_zero_and_exhaustion() {
    for limit in [0, 2] {
        let mut fixture = Fixture::new(limit, 10, 5_000).await;
        for _ in 0..=limit {
            fixture
                .incoming()
                .await
                .reply
                .send(terminal_sse("", TERMINAL_SSE_500, ""))
                .ok()
                .unwrap();
        }
        assert_eq!(fixture.settled().await, "recovery_wait");
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), limit as usize + 1);
        for (index, (_, error)) in attempts.iter().enumerate() {
            let failure = error.as_ref().unwrap();
            assert_terminal_stream_failure(failure, Some(500));
            if index < limit as usize {
                assert_eq!(failure["automatic_retry"]["number"], index + 1);
                assert_eq!(failure["automatic_retry"]["limit"], limit);
                assert_eq!(failure["automatic_retry"]["delay_ms"], 10);
            } else {
                assert!(failure.get("automatic_retry").is_none());
                assert_eq!(
                    failure.get("automatic_retry_exhausted").cloned(),
                    (limit > 0).then(|| json!({"retries":limit,"limit":limit}))
                );
            }
        }
        assert_eq!(fixture_request_log_lines(&fixture), limit as usize + 1);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untyped_terminal_sse_honors_real_retry_after_and_stop() {
    for seconds in [30, 601] {
        let mut fixture = Fixture::new(2, 10, 5_000).await;
        let header = format!("Retry-After: {seconds}\r\n");
        fixture
            .incoming()
            .await
            .reply
            .send(terminal_sse("", TERMINAL_SSE_500, &header))
            .ok()
            .unwrap();
        if seconds == 30 {
            fixture.waiting_for_retry().await;
            crate::test_watchdog::watchdog(
                "tests/response_retries.rs: untyped_terminal_sse_honors_real_retry_after_and_stop",
                request(
                    &fixture.control,
                    Command::RunStop(shellboy::protocol::RunStopTarget::exact(
                        fixture.accepted.run_id.clone().unwrap(),
                    )),
                ),
            )
            .await
            .expect("stop did not finish within fixture watchdog");
            assert_eq!(fixture.settled().await, "stopped");
        } else {
            assert_eq!(fixture.settled().await, "recovery_wait");
        }
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), 1);
        let failure = attempts[0].1.as_ref().unwrap();
        assert_terminal_stream_failure(failure, Some(500));
        assert_eq!(
            failure["rate_observation"]["retry_after_ms"],
            seconds * 1_000
        );
        if seconds == 30 {
            assert_eq!(failure["automatic_retry"]["delay_ms"], 30_000);
        } else {
            assert_eq!(
                failure["automatic_retry_deferred"]["retry_after_ms"],
                601_000
            );
        }
        assert_eq!(fixture_request_log_lines(&fixture), 1);
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_terminal_sse_error_does_not_retry_and_preserves_partial_facts() {
    let mut fixture = Fixture::new(2, 1, 5_000).await;
    let partial = format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\n",
        json!({"type":"response.output_text.delta","delta":"visible partial text"}),
        json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"partial-call","name":"shell","arguments":"{\"command\":\"echo never\"}"}}),
        json!({"type":"response.failed","response":{"error":{"code":"503","message":"SECRET_STREAM_ERROR"}}}),
    );
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::partial(&partial, false))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(
        attempts.len(),
        1,
        "typed terminal stream failure cannot retry"
    );
    let failure = attempts[0].1.as_ref().unwrap();
    assert_eq!(failure["partial_text"], "visible partial text");
    assert_eq!(failure["completed_items"]["0"]["call_id"], "partial-call");
    assert_eq!(failure["error"]["stream_provider_status"]["value"], 503);
    assert_eq!(
        failure["error"]["stream_provider_status"]["source"],
        "stream_error_code"
    );
    let tools: i64 = fixture
        .control
        .store
        .database
        .call(|db| Ok(db.query_row("SELECT count(*) FROM shell_execution", [], |row| row.get(0))?))
        .await
        .unwrap();
    assert_eq!(
        tools, 0,
        "partial completed tool items are recorded but never executed"
    );
    fixture.no_more_requests().await;
    fixture.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn genuine_eof_partial_output_retries_and_never_executes_saved_tools() {
    let mut fixture = Fixture::new(2, 1, 5_000).await;
    let body = format!(
        "data: {}\n\ndata: {}\n\n",
        json!({"type":"response.output_text.delta","delta":"S1B_PARTIAL_SENTINEL"}),
        json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"S1B_PARTIAL_CALL","name":"shell","arguments":"{\"command\":\"echo never\"}"}}),
    );
    for _ in 0..3 {
        let request = fixture.incoming().await;
        assert!(!request.body.to_string().contains("S1B_PARTIAL_SENTINEL"));
        assert!(!request.body.to_string().contains("S1B_PARTIAL_CALL"));
        request
            .reply
            .send(Reply::http(200, "text/event-stream", &body, ""))
            .ok()
            .unwrap();
    }
    assert_eq!(fixture.settled().await, "recovery_wait");
    let attempts = fixture.attempts().await;
    assert_eq!(attempts.len(), 3);
    let last = attempts.last().unwrap().1.as_ref().unwrap();
    assert_eq!(last["partial_text"], "S1B_PARTIAL_SENTINEL");
    assert_eq!(last["completed_items"]["0"]["call_id"], "S1B_PARTIAL_CALL");
    let tool_executions: i64 = fixture
        .control
        .store
        .database
        .call(|db| Ok(db.query_row("SELECT count(*) FROM shell_execution", [], |row| row.get(0))?))
        .await
        .unwrap();
    assert_eq!(
        tool_executions, 0,
        "partial completed tool items are retained but not run"
    );
    fixture.no_more_requests().await;
    fixture.close().await;
}

impl Fixture {
    async fn park_at_usage_limit_after(&mut self, seconds: i64) -> chrono::DateTime<chrono::Utc> {
        let first = self.incoming().await;
        let reset =
            chrono::DateTime::from_timestamp(chrono::Utc::now().timestamp() + seconds, 0).unwrap();
        let body = usage_limit_body(reset);
        first
            .reply
            .send(Reply::http(429, "application/json", &body, ""))
            .ok()
            .unwrap();
        assert_eq!(self.settled().await, "recovery_wait");
        assert_eq!(fixture_request_log_lines(self), 1);
        reset
    }

    async fn restart(self, expire_reset: Option<chrono::DateTime<chrono::Utc>>) -> Self {
        self.restart_after(Stop::Clean, expire_reset, None).await
    }

    /// `seed` runs on the stopped owner's database with `?1` = Run ID and `?2` = Turn ID.
    async fn restart_after(
        self,
        stop: Stop,
        expire_reset: Option<chrono::DateTime<chrono::Utc>>,
        seed: Option<&'static str>,
    ) -> Self {
        let Self {
            _root,
            owner,
            control,
            requests,
            server,
            accepted,
        } = self;
        match stop {
            Stop::Clean => control.shutdown().await.unwrap(),
            // A crash leaves the saved state as it was: no shutdown capture or drain.
            Stop::Crash => {}
        }
        drop(control);
        if let Some(sql) = seed {
            let run = accepted.run_id.clone().unwrap();
            let turn = accepted.turn_id.clone().unwrap();
            owner
                .db
                .call(move |db| {
                    db.execute(sql, rusqlite::params![run, turn])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        if let (Stop::Clean, Some(reset)) = (stop, expire_reset) {
            // Clean shutdown joined maintenance; startup must see an already-due reset.
            Self::expire_parked_reset(&owner, &accepted, reset).await;
        }
        owner.shutdown().await.unwrap();
        let owner = DataOwner::start(
            Some(_root.path().join("config.toml")),
            Some(_root.path().join("data")),
            _root.path().into(),
        )
        .await
        .unwrap();
        if let (Stop::Crash, Some(reset)) = (stop, expire_reset) {
            // Startup has settled the old work, and neither Control can admit a retry here.
            Self::expire_parked_reset(&owner, &accepted, reset).await;
        }
        let control = Control::new(&owner, _root.path().into());
        control.start().await.unwrap();
        Self {
            _root,
            owner,
            control,
            requests,
            server,
            accepted,
        }
    }

    async fn expire_parked_reset(
        owner: &DataOwner,
        accepted: &MessageAccepted,
        reset: chrono::DateTime<chrono::Utc>,
    ) {
        let run = accepted.run_id.clone().unwrap();
        let turn = accepted.turn_id.clone().unwrap();
        owner
            .db
            .call(move |db| {
                let path = "$.details.usage_limit.resets_at";
                let overdue = chrono::Utc::now().timestamp() - 3600;
                let updated = db.execute(
                    "UPDATE turn SET recovery_reason_json=json_set(recovery_reason_json,?1,?2)
                 WHERE id=?3 AND state='recovery_wait' AND json_extract(recovery_reason_json,?1)=?4
                   AND run_id=(SELECT id FROM run WHERE id=?5 AND state='live')",
                    rusqlite::params![path, overdue, turn, reset.timestamp(), run],
                )?;
                assert_eq!(
                    updated, 1,
                    "expected the original live Run and its exact parked reset"
                );
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn assert_usage_limit_admissions(&self, expected: i64) {
        self.owner.db.call(move |db| {
            let count: i64 = db.query_row("SELECT count(*) FROM event WHERE json_extract(payload_ref_json,'$.kind')='recovery_resumed' AND json_extract(source_json,'$.kind')='owner'", [], |row| row.get(0))?;
            assert_eq!(count, expected);
            Ok(())
        }).await.unwrap();
    }
}

#[tokio::test]
async fn owner_start_rediscovers_overdue_usage_limit_once() {
    let mut f = Fixture::new(0, 100, 120_000).await;
    let reset = f.park_at_usage_limit_after(3600).await;
    let mut f = f.restart(Some(reset)).await;
    let resumed = f.incoming().await;
    resumed.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.assert_usage_limit_admissions(1).await;
    let mut f = f.restart(None).await;
    assert_eq!(f.settled().await, "completed");
    f.no_more_requests().await;
    assert_eq!(fixture_request_log_lines(&f), 2);
    f.assert_usage_limit_admissions(1).await;
    f.close().await;
}

#[derive(Clone, Copy, Debug)]
enum Stop {
    Clean,
    Crash,
}

impl Fixture {
    /// The interruption events (shutdown and startup captures) saved for this Thread.
    async fn interruption_events(&self) -> Vec<Value> {
        let thread = self.accepted.thread_id.clone();
        self.owner
            .db
            .call(move |db| {
                let mut statement = db.prepare(
                    "SELECT payload_ref_json FROM event WHERE target_thread_id=?1 AND kind='context_changed'
                     AND json_extract(payload_ref_json,'$.kind') IN ('previous_instance_interrupted','app_shutdown')
                     ORDER BY rowid",
                )?;
                let rows = statement
                    .query_map([thread], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows
                    .iter()
                    .map(|text| serde_json::from_str(text).unwrap())
                    .collect())
            })
            .await
            .unwrap()
    }

    async fn receipt(&self) -> (String, Option<String>) {
        let message = self.accepted.message_id.clone();
        self.owner
            .db
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT state,hold_reason FROM receipt WHERE message_node_id=?1",
                    [message],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .await
            .unwrap()
    }

    async fn run_state(&self) -> String {
        let run = self.accepted.run_id.clone().unwrap();
        self.owner
            .db
            .call(move |db| {
                Ok(db.query_row("SELECT state FROM run WHERE id=?1", [run], |row| row.get(0))?)
            })
            .await
            .unwrap()
    }
}

/// #768: a Run kept for its usage-limit reset did not end. After a crash or a clean stop no
/// interruption event names it, its Turn or its message, the message stays accepted, and the
/// retried request holds the message once and no interruption event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_kept_for_its_usage_limit_reset_is_not_interrupted_by_a_restart() {
    for stop in [Stop::Crash, Stop::Clean] {
        let mut f = Fixture::new(0, 100, 120_000).await;
        let reset = f.park_at_usage_limit_after(3600).await;
        let mut f = f.restart_after(stop, Some(reset), None).await;
        let resumed = f.incoming().await;
        let named = [
            f.accepted.run_id.clone().unwrap(),
            f.accepted.turn_id.clone().unwrap(),
            f.accepted.message_id.clone(),
        ];
        for event in f.interruption_events().await {
            let text = event.to_string();
            for id in &named {
                assert!(!text.contains(id.as_str()), "{stop:?} names {id}: {text}");
            }
        }
        assert_eq!(f.receipt().await, ("accepted".into(), None), "{stop:?}");
        let input = resumed.body["input"].to_string();
        assert_eq!(
            input.matches("synthetic retry regression").count(),
            1,
            "{stop:?}: {input}"
        );
        for reason in ["previous_instance_interrupted", "app_shutdown"] {
            assert!(!input.contains(reason), "{stop:?}: {input}");
        }
        resumed.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(f.settled().await, "completed", "{stop:?}");
        assert_eq!(f.receipt().await.0, "applied", "{stop:?}");
        f.close().await;
    }
}

/// #768: the shell of a kept Run did end, so the startup event names it, and only it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_runs_background_shell_is_the_only_work_its_restart_event_names() {
    let mut f = Fixture::new(0, 100, 120_000).await;
    let reset = f.park_at_usage_limit_after(3600).await;
    let mut f = f
        .restart_after(
            Stop::Crash,
            Some(reset),
            Some("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('kept-run-shell',?1,?2,'kept-run-shell-op','running','/','{}','UTF-8','UTF-8','open','now')"),
        )
        .await;
    let resumed = f.incoming().await;
    let events = f.interruption_events().await;
    assert_eq!(events.len(), 1, "{events:?}");
    let change = &events[0]["change"];
    assert_eq!(change["shells"]["count"], 1, "{change}");
    assert_eq!(
        change["shells"]["items"][0]["execution_id"],
        "kept-run-shell"
    );
    for section in ["runs", "turns", "unreflected_messages"] {
        assert_eq!(change[section]["count"], 0, "{section}: {change}");
    }
    assert_eq!(f.receipt().await, ("accepted".into(), None));
    resumed.reply.send(Reply::success()).ok().unwrap();
    assert_eq!(f.settled().await, "completed");
    f.close().await;
}

/// #767: with the setting off the parked Run is still kept over a restart; the setting
/// decides only the retry at the reset, so none is sent even when the reset has passed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_automatic_usage_limit_retry_a_restart_keeps_the_parked_run_and_sends_nothing() {
    for stop in [Stop::Crash, Stop::Clean] {
        let mut f = Fixture::configured(
            0,
            100,
            120_000,
            true,
            None,
            "synthetic retry regression",
            FixtureSettings {
                connection: "[recovery]\nauto_retry_usage_limit=false\n",
                ..Default::default()
            },
        )
        .await;
        let reset = f.park_at_usage_limit_after(3600).await;
        let mut f = f.restart_after(stop, Some(reset), None).await;
        f.assert_kept_wait(stop).await;
        f.no_more_requests().await;
        f.close().await;
    }
}

impl Fixture {
    async fn turn_state_and_reason(&self) -> (String, Option<String>) {
        let turn = self.accepted.turn_id.clone().unwrap();
        self.owner
            .db
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT state,recovery_reason_json FROM turn WHERE id=?1",
                    [turn],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .await
            .unwrap()
    }

    /// The Run and its recovery wait are as before the restart, and no interruption
    /// event names the Run, its Turn or its message.
    async fn assert_kept_wait(&self, stop: Stop) {
        assert_eq!(self.run_state().await, "live", "{stop:?}");
        assert_eq!(
            self.turn_state_and_reason().await.0,
            "recovery_wait",
            "{stop:?}"
        );
        assert_eq!(self.receipt().await, ("accepted".into(), None), "{stop:?}");
        let named = [
            self.accepted.run_id.clone().unwrap(),
            self.accepted.turn_id.clone().unwrap(),
            self.accepted.message_id.clone(),
        ];
        for event in self.interruption_events().await {
            let text = event.to_string();
            for id in &named {
                assert!(!text.contains(id.as_str()), "{stop:?} names {id}: {text}");
            }
        }
    }
}

/// #767: a Turn waiting after a model error has nothing under way, so an owner restart
/// keeps the wait with its exact saved reason, and `run retry` admits the same Turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recovery_wait_survives_a_restart_and_run_retry_admits_it() {
    for stop in [Stop::Crash, Stop::Clean] {
        let mut f = Fixture::new(0, 100, 120_000).await;
        f.incoming()
            .await
            .reply
            .send(Reply::error(503, ""))
            .ok()
            .unwrap();
        assert_eq!(f.settled().await, "recovery_wait", "{stop:?}");
        let (_, reason) = f.turn_state_and_reason().await;
        let mut f = f.restart_after(stop, None, None).await;
        f.assert_kept_wait(stop).await;
        assert_eq!(f.turn_state_and_reason().await.1, reason, "{stop:?}");
        let retried = f
            .control
            .request(Request::new(
                format!(
                    "{}:{}",
                    f.control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::RunRetry(RunRetryArgs::exact(f.accepted.run_id.clone().unwrap())),
            ))
            .await;
        assert!(retried.ok, "{stop:?}: {:?}", retried.error);
        let resumed = f.incoming().await;
        let input = resumed.body["input"].to_string();
        assert_eq!(
            input.matches("synthetic retry regression").count(),
            1,
            "{stop:?}: {input}"
        );
        resumed.reply.send(Reply::success()).ok().unwrap();
        assert_eq!(f.settled().await, "completed", "{stop:?}");
        f.close().await;
    }
}

/// #767 keeps only an untouched wait: one whose interrupt was asked, or whose Run is
/// stopping, ends at startup as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_stops_a_recovery_wait_that_was_interrupted_or_stopping() {
    for seed in [
        "UPDATE turn SET interrupt_requested_at='2026-01-01T00:00:00Z' WHERE id=?2 AND ?1 IS NOT NULL",
        "UPDATE run SET state='stopping' WHERE id=?1 AND ?2 IS NOT NULL",
    ] {
        let mut f = Fixture::new(0, 100, 120_000).await;
        f.incoming()
            .await
            .reply
            .send(Reply::error(503, ""))
            .ok()
            .unwrap();
        assert_eq!(f.settled().await, "recovery_wait");
        let mut f = f.restart_after(Stop::Crash, None, Some(seed)).await;
        assert_eq!(f.run_state().await, "stopped", "{seed}");
        assert_eq!(f.turn_state_and_reason().await.0, "stopped", "{seed}");
        f.no_more_requests().await;
        f.close().await;
    }
}

/// #767 keeps a waiting Turn, not one a Retry already admitted: a crash while the
/// retried request is in flight stops the Run, and nothing is sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_a_retry_admitted_the_turn_stops_it_without_retrying() {
    let mut f = Fixture::new(0, 100, 120_000).await;
    f.incoming()
        .await
        .reply
        .send(Reply::error(503, ""))
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "recovery_wait");
    let retried = f
        .control
        .request(Request::new(
            format!(
                "{}:{}",
                f.control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::RunRetry(RunRetryArgs::exact(f.accepted.run_id.clone().unwrap())),
        ))
        .await;
    assert!(retried.ok, "{:?}", retried.error);
    // Held unanswered across the crash, so the old owner saves no outcome for it.
    let in_flight = f.incoming().await;
    let mut f = f.restart_after(Stop::Crash, None, None).await;
    assert_eq!(f.run_state().await, "stopped");
    assert_eq!(f.turn_state_and_reason().await.0, "stopped");
    f.no_more_requests().await;
    drop(in_flight);
    f.close().await;
}

fn usage_limit_body(reset: chrono::DateTime<chrono::Utc>) -> String {
    json!({"error":{"type":"usage_limit_reached","resets_at":reset.timestamp()}}).to_string()
}

#[tokio::test]
async fn model_filter_changes_catalog_not_direct_model_execution() {
    let root = tempfile::tempdir().unwrap();
    let (url, mut requests, server) = proxy(root.path().join("requests.jsonl")).await;
    let path = root.path().join("config.toml");
    std::fs::write(
        &path,
        format!(
            r#"
        default_connection = 'gpt'
        default_model = 'gpt-4'
        [embedding]
        connection = 'gpt'
        model = 'embed-test'
        [connections.gpt]
        base_url = {url:?}
        models.include = ['gpt-*']
        models.exclude = ['*-preview']
        [connections.claude]
        base_url = {url:?}
        models.include = ['claude-?']
        [connections.raw]
        base_url = {url:?}
        [connections.empty]
        base_url = {url:?}
        models.include = ['no-match-*']
    "#
        ),
    )
    .unwrap();
    let owner = DataOwner::start(
        Some(path),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    for (connection, diagnostic, expected) in [
        ("gpt", false, vec!["gpt-4"]),
        ("claude", false, vec!["claude-x"]),
        (
            "raw",
            false,
            vec!["GPT-4", "claude-x", "gpt-4", "gpt-4-preview"],
        ),
        ("empty", false, vec![]),
        (
            "gpt",
            true,
            vec!["GPT-4", "claude-x", "gpt-4", "gpt-4-preview"],
        ),
    ] {
        let command = if diagnostic {
            Command::ConnectionTest(ConnectionTestArgs {
                connection: Some(connection.into()),
                ..Default::default()
            })
        } else {
            Command::ModelList(ModelListArgs {
                connection: Some(connection.into()),
                thread_id: None,
            })
        };
        let respond = async {
            let incoming = requests.recv().await.unwrap();
            assert!(incoming.body.is_null(), "catalog must be a GET");
            let catalog = json!({"data":[{"id":"gpt-4-preview"},{"id":"gpt-4"},{"id":"GPT-4"},{"id":"claude-x"}]});
            incoming
                .reply
                .send(Reply::http(
                    200,
                    "application/json",
                    &catalog.to_string(),
                    "",
                ))
                .ok()
                .unwrap();
        };
        let (result, ()) = tokio::join!(request(&control, command), respond);
        assert_eq!(result["models"], json!(expected), "{connection}");
    }
    let config = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
    let changed = request(
        &control,
        Command::ConfigSet(ConfigSetArgs {
            expected_hash: Some(config["file"]["content_hash"].as_str().unwrap().into()),
            changes: vec![
                ConfigChange {
                    field: "connections.gpt.models.exclude".into(),
                    value: Some(json!([])),
                },
                ConfigChange {
                    field: "connections.raw.models.include".into(),
                    value: Some(json!(["gpt-*"])),
                },
            ],
        }),
    )
    .await;
    assert_eq!(changed["written"], true);
    assert_eq!(changed["restart_required"], false);
    let changes = changed["changes"].as_array().unwrap();
    assert!(
        changes
            .iter()
            .any(|entry| entry["field"] == "connections.gpt.models.exclude"
                && entry["restart_required"] == false)
    );
    assert!(
        changes
            .iter()
            .any(|entry| entry["field"] == "connections.raw.models.include"
                && entry["restart_required"] == false)
    );
    for (connection, expected) in [
        ("gpt", vec!["gpt-4-preview", "gpt-5"]),
        ("raw", vec!["gpt-4-preview", "gpt-5"]),
    ] {
        let respond = async {
            let incoming = requests.recv().await.unwrap();
            assert!(incoming.body.is_null());
            incoming
                .reply
                .send(Reply::http(
                    200,
                    "application/json",
                    r#"{"data":[{"id":"gpt-5"},{"id":"gpt-4-preview"},{"id":"claude-z"}]}"#,
                    "",
                ))
                .ok()
                .unwrap();
        };
        let (listed, ()) = tokio::join!(
            request(
                &control,
                Command::ModelList(ModelListArgs {
                    connection: Some(connection.into()),
                    thread_id: None
                })
            ),
            respond
        );
        assert_eq!(
            listed["models"],
            json!(expected),
            "fresh provider list with the effective connection settings"
        );
    }
    let thread = request(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            cwd: None,
            parent_thread_id: None,
            connection: Some("gpt".into()),
            model: None,
            effort: None,
        }),
    )
    .await["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    request(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(thread.clone()),
            model: Some("claude-z".into()),
            ..Default::default()
        })),
    )
    .await;
    let (accepted, ()) = tokio::join!(
        request(
            &control,
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread),
                text: "synthetic direct model".into(),
            })
        ),
        async {
            let incoming = crate::test_watchdog::watchdog("direct model POST", async {
                loop {
                    let incoming = requests.recv().await.unwrap();
                    if incoming.body["model"] != "embed-test" {
                        break incoming;
                    }
                    let input = incoming.body["input"].as_array().expect("embedding inputs");
                    let data: Vec<_> = input
                        .iter()
                        .enumerate()
                        .map(|(index, _)| json!({"index":index,"embedding":[1.0,2.0]}))
                        .collect();
                    incoming
                        .reply
                        .send(Reply::http(
                            200,
                            "application/json",
                            &json!({"data":data}).to_string(),
                            "",
                        ))
                        .ok()
                        .unwrap();
                }
            })
            .await
            .unwrap();
            assert_eq!(incoming.body["model"], "claude-z");
            incoming.reply.send(Reply::success()).ok().unwrap();
        }
    );
    let fixture = Fixture {
        _root: root,
        owner,
        control,
        requests,
        server,
        accepted: serde_json::from_value(accepted).unwrap(),
    };
    assert_eq!(fixture.settled().await, "completed");
    fixture.close().await;
}

#[tokio::test]
async fn model_request_ceiling_stops_before_resending() {
    let mut f = Fixture::configured(
        2,
        1,
        5_000,
        false,
        None,
        "one request",
        FixtureSettings {
            max_model_requests: std::num::NonZeroU32::new(1),
            ..Default::default()
        },
    )
    .await;
    let first = f.incoming().await;
    first.reply.send(Reply::error(500, "")).ok().unwrap();
    assert_eq!(f.settled().await, "stopped");
    let run = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: f.accepted.run_id.clone().unwrap(),
        }),
    )
    .await;
    assert_eq!(run["state"], "stopped");
    assert_eq!(
        run["stop_reason"],
        json!({"kind":"model_request_ceiling_reached","requests_used":1})
    );
    assert_eq!(f.attempts().await.len(), 1);
    f.no_more_requests().await;
    f.close().await;
}

#[tokio::test]
async fn model_request_ceiling_allows_normal_completion() {
    let mut f = Fixture::configured(
        2,
        1,
        5_000,
        false,
        None,
        "two available",
        FixtureSettings {
            max_model_requests: std::num::NonZeroU32::new(2),
            ..Default::default()
        },
    )
    .await;
    f.incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(f.settled().await, "completed");
    let run = request(
        &f.control,
        Command::RunGet(RunTarget {
            run_id: f.accepted.run_id.clone().unwrap(),
        }),
    )
    .await;
    assert_eq!(run["model_requests"], json!({"ceiling":2,"used":1}));
    assert!(run.get("stop_reason").is_none());
    f.close().await;
}

#[tokio::test]
async fn model_request_ceiling_reservation_survives_owner_restart() {
    let mut f = Fixture::configured(
        2,
        1,
        5_000,
        false,
        None,
        "interrupt first request",
        FixtureSettings {
            max_model_requests: std::num::NonZeroU32::new(2),
            ..Default::default()
        },
    )
    .await;
    let first = f.incoming().await;
    let Fixture {
        _root: root,
        owner,
        control,
        mut requests,
        server,
        accepted,
    } = f;
    crate::test_watchdog::watchdog("restart owner with reserved request", async {
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        drop(control);
        drop(first);
        let owner = DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.start().await.unwrap();
        let run = request(
            &control,
            Command::RunGet(RunTarget {
                run_id: accepted.run_id.unwrap(),
            }),
        )
        .await;
        assert_eq!(run["state"], "stopped");
        assert_eq!(run["model_requests"], json!({"ceiling":2,"used":1}));
        assert!(requests.try_recv().is_err());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    })
    .await
    .unwrap();
    server.abort();
}
