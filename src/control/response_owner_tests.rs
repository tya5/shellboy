use crate as shellboy;
use crate::protocol::*;
#[path = "../../tests/support/response_retry_fixture.rs"]
#[allow(dead_code)] // The same fixture supports the wider integration suite.
mod fixture;
use fixture::{Fixture, Reply, fixture_request_log_lines, request, terminal_sse};

#[tokio::test]
async fn stalled_permanent_error_body_is_not_retried() {
    for status in [400, 401, 403, 422] {
        tokio::time::pause();
        // A pending blocking task prevents Tokio's paused clock from auto-
        // advancing while the real loopback headers are still in transit.
        let (release, held) = std::sync::mpsc::channel::<()>();
        let clock = tokio::task::spawn_blocking(move || {
            crate::test_watchdog::blocking_recv("hold virtual loopback clock", &held)
        });
        let mut fixture = Fixture::new(2, 10, 500).await;
        let thread = fixture.accepted.thread_id.clone();
        let received = fixture
            .control
            .change_clock
            .observe_accepted_receive(thread);
        fixture.incoming().await.reply.send(Reply {
            bytes: format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: 99999\r\nConnection: close\r\n\r\n").into_bytes(),
            hold_open:true,
        }).ok().unwrap();
        crate::test_watchdog::watchdog("response intake accepts permanent headers", received)
            .await
            .unwrap()
            .unwrap();
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        tokio::time::resume();
        release.send(()).unwrap();
        clock.await.unwrap().unwrap();
        assert_eq!(fixture.settled().await, "recovery_wait", "status {status}");
        let attempts = fixture.attempts().await;
        assert_eq!(attempts.len(), 1, "status {status}: {attempts:?}");
        assert_eq!(
            fixture_request_log_lines(&fixture),
            1,
            "one actual HTTP request"
        );
        let saved = attempts[0].1.as_ref().unwrap();
        assert_eq!(saved["error"]["kind"], "timeout");
        assert_eq!(saved["error"]["status"], status);
        assert!(saved.get("automatic_retry").is_none());
        fixture.no_more_requests().await;
        fixture.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_threads_record_independent_429_observations() {
    let mut fixture = Fixture::new(0, 10, 120_000).await;
    let emitted = fixture.owner.diagnostics.observe_emitted();
    let first = fixture.incoming().await;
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
    let second_accepted: MessageAccepted = serde_json::from_value(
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
    let second = fixture.incoming().await;
    let turn1 = fixture.accepted.turn_id.clone().unwrap();
    first
        .reply
        .send(Reply::error(429, "Retry-After: 0\r\n"))
        .ok()
        .unwrap();
    second.reply.send(Reply::error(429, "")).ok().unwrap();
    let turn2 = second_accepted.turn_id.unwrap();
    for turn_id in [&turn1, &turn2] {
        let outcome = request(
            &fixture.control,
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::TurnCompleted {
                    turn_id: turn_id.clone(),
                }],
                timeout_ms: 60_000,
            }),
        )
        .await;
        assert_eq!(outcome["status"], "recovery_wait", "{outcome}");
    }
    let expected_turns = [turn1.clone(), turn2.clone()];
    fixture.control.store.database.call(move |db| {
        for turn in [turn1, turn2] {
            let count = db.query_row(
                "SELECT count(*) FROM model_attempt WHERE turn_id=?1 AND json_extract(input_manifest_json,'$.rate_observation.status')=429",
                [turn], |row| row.get::<_, i64>(0),
            )?;
            assert_eq!(count, 1);
        }
        Ok(())
    }).await.unwrap();
    let records: Vec<_> = emitted.try_iter().collect();
    for turn in &expected_turns {
        assert_eq!(
            records
                .iter()
                .filter(
                    |row| row["event"] == "model_failure" && row["ids"]["turn_id"] == turn.as_str()
                )
                .count(),
            1,
            "each response handler emits a failure for its own Turn"
        );
    }
    let mut rate_limits: Vec<_> = records
        .iter()
        .filter(|row| row["event"] == "model_rate_limited")
        .collect();
    rate_limits.sort_by_key(|row| row["rate_limit"]["retry_after_present"].as_bool());
    assert_eq!(rate_limits.len(), 2);
    for (row, retry_after_present) in rate_limits.iter().zip([false, true]) {
        assert_eq!(row["rate_limit"]["status"], 429);
        assert_eq!(
            row["rate_limit"]["retry_after_present"],
            retry_after_present
        );
    }
    fixture.no_more_requests().await;
    fixture.close().await;
}

fn summary_edit(fixture: &Fixture) -> ContextEditArgs {
    ContextEditArgs {
        thread_id: Some(fixture.accepted.thread_id.clone()),
        action: ContextEditAction::Summary,
        from_node_id: Some("old-large-context".into()),
        to_node_id: Some("old-answer".into()),
        max_chars: None,
    }
}

async fn submit_summary(
    fixture: &Fixture,
    edit: ContextEditArgs,
) -> (
    String,
    tokio::sync::oneshot::Receiver<Option<crate::compaction::discard::Outcome>>,
) {
    let operation = fixture.control.store.operation_epoch.mint();
    let observed = fixture
        .control
        .summary_observers
        .settlement_committed(operation.clone());
    queue_summary(fixture, edit, &operation).await;
    (operation, observed)
}

async fn queue_summary(fixture: &Fixture, edit: ContextEditArgs, operation: &str) {
    let reply = crate::test_watchdog::watchdog(
        "manual Summary queues",
        fixture.control.request(Request::new(
            operation.to_owned(),
            Command::ContextEdit(edit),
        )),
    )
    .await
    .unwrap();
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(reply.result.unwrap()["operation_id"], operation);
}

#[tokio::test]
async fn manual_summary_waits_for_connection_cooldown_and_shutdown_cancels_it() {
    tokio::time::pause();
    let (release, held) = std::sync::mpsc::channel::<()>();
    // Real loopback work must not auto-advance the virtual cooldown.
    let clock = tokio::task::spawn_blocking(move || {
        crate::test_watchdog::blocking_recv("hold Summary cooldown clock", &held)
    });
    let mut fixture =
        Fixture::with_history(0, 10, 5_000, true, Some(1_000), "synthetic summary wait").await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::error(429, "Retry-After: 30\r\n"))
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "recovery_wait");
    let operation = fixture.control.store.operation_epoch.mint();
    let observers = &fixture.control.summary_observers;
    let waiting = observers.reservation_pending(operation.clone());
    let settled = observers.settlement_committed(operation.clone());
    queue_summary(&fixture, summary_edit(&fixture), &operation).await;
    crate::test_watchdog::watchdog("manual Summary waits on its rate reservation", waiting)
        .await
        .unwrap()
        .unwrap();
    let changed = request(
        &fixture.control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(fixture.accepted.thread_id.clone()),
            model: Some("changed-model".into()),
            ..Default::default()
        })),
    );
    crate::test_watchdog::watchdog(
        "manual summary waits for connection cooldown and shutdown cancels it",
        changed,
    )
    .await
    .expect("Thread boundary remains available during admission wait");
    fixture.shutdown_control().await;
    use crate::compaction::discard::{FailureOrigin, FailureReason, Outcome, RejectionReason};
    let committed =
        crate::test_watchdog::watchdog("manual Summary commits its shutdown outcome", settled)
            .await
            .unwrap()
            .unwrap();
    assert!(
        matches!(
            committed,
            Some(Outcome::Rejected {
                reason: RejectionReason::Cancelled
            }) | Some(Outcome::Failed {
                reason: FailureReason::Cancelled,
                origin: FailureOrigin::Cancellation,
                ..
            })
        ),
        "expected the Summary owner's cancellation classification, got {committed:?}"
    );
    let thread = fixture.accepted.thread_id.clone();
    let key = crate::compaction::CompactionKeys::result(&operation);
    let (outcome, attempts) = fixture
        .control
        .store
        .database
        .call(move |db| {
            let outcome: String =
                db.query_row("SELECT value FROM app_meta WHERE key=?1", [key], |row| {
                    row.get(0)
                })?;
            // This fresh Thread has only the manual Summary registered above.
            let attempts: i64 = db.query_row(
                "SELECT count(*) FROM model_attempt WHERE kind='summary' AND thread_id=?1",
                [thread],
                |row| row.get(0),
            )?;
            Ok((outcome, attempts))
        })
        .await
        .unwrap();
    let outcome: serde_json::Value = serde_json::from_str(&outcome).unwrap();
    assert_eq!(outcome["state"], "failed");
    assert_eq!(attempts, 0, "shutdown must not dispatch the Summary");
    fixture.close_owner().await;
    release.send(()).unwrap();
    clock.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_limit_does_not_adopt_a_summary() {
    let mut fixture =
        Fixture::with_history(0, 10, 5_000, false, Some(1_000), "summary limit").await;
    fixture
        .incoming()
        .await
        .reply
        .send(Reply::success())
        .ok()
        .unwrap();
    assert_eq!(fixture.settled().await, "completed");
    let (operation_id, settled) = submit_summary(&fixture, summary_edit(&fixture)).await;
    let cut = r#"{"type":"response.incomplete","response":{"id":"cut-summary","status":"incomplete","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"cut summary"}]}],"incomplete_details":{"reason":"max_output_tokens"}}}"#;
    fixture
        .incoming()
        .await
        .reply
        .send(terminal_sse("", cut, ""))
        .ok()
        .unwrap();
    crate::test_watchdog::watchdog("cut Summary commits its failure", settled)
        .await
        .unwrap()
        .unwrap();
    let result = request(
        &fixture.control,
        Command::OperationGet(OperationTarget { operation_id }),
    )
    .await;
    let downstream = &result["downstream"];
    assert_eq!(downstream["state"], "failed");
    assert!(downstream["outcome"]["error"].is_object(), "{downstream}");
    // The cut summary was not adopted: the selected range is still on the path.
    let thread = fixture.accepted.thread_id.clone();
    fixture.control.store.database.call(move |db| {
        let kept: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id='old-large-context')",
            [thread],
            |r| r.get(0),
        )?;
        assert!(kept);
        Ok(())
    }).await.unwrap();
    fixture.close().await;
}

#[tokio::test]
async fn conversation_and_summary_commit_each_transient_retry_before_dispatch() {
    let mut fixture =
        Fixture::with_history(1, 10, 5_000, false, Some(1_000), "shared request policy").await;
    for kind in ["conversation", "summary"] {
        let operation = if kind == "summary" {
            Some(submit_summary(&fixture, summary_edit(&fixture)).await)
        } else {
            None
        };
        let mut previous = None;
        let mut first_body = None;
        for ordinal in 1..=2 {
            let incoming = fixture.incoming().await;
            if let Some(first) = &first_body {
                assert_eq!(
                    first, &incoming.body,
                    "{kind} transient retry must resend the same input"
                );
            } else {
                first_body = Some(incoming.body.clone());
            }
            let thread = fixture.accepted.thread_id.clone();
            let ids = fixture.control.store.database.call(move |db| {
                Ok(db.prepare("SELECT id FROM model_attempt WHERE thread_id=?1 AND kind=?2 ORDER BY rowid")?
                    .query_map(rusqlite::params![thread,kind], |row| row.get::<_,String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            }).await.unwrap();
            assert_eq!(
                ids.len(),
                ordinal,
                "{kind} dispatch {ordinal} requires a committed attempt"
            );
            assert_ne!(previous, ids.last().cloned());
            previous = ids.last().cloned();
            incoming
                .reply
                .send(if ordinal == 1 {
                    Reply::error(500, "")
                } else {
                    Reply::success()
                })
                .ok()
                .unwrap();
        }
        if let Some((operation_id, settled)) = operation {
            crate::test_watchdog::watchdog("retried Summary commits its outcome", settled)
                .await
                .unwrap()
                .unwrap();
            let status = request(
                &fixture.control,
                Command::OperationGet(OperationTarget { operation_id }),
            )
            .await;
            assert_eq!(status["downstream"]["state"], "completed", "{status}");
        } else {
            assert_eq!(fixture.settled().await, "completed");
        }
    }
    fixture.no_more_requests().await;
    fixture.close().await;
}
