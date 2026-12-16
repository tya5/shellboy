use crate as shellboy;
use crate::protocol::*;
#[path = "../../tests/support/response_retry_fixture.rs"]
#[allow(dead_code)] // The same fixture supports the wider integration suite.
mod fixture;
use fixture::{Fixture, Reply, fixture_request_log_lines, request};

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
    let mut rate_limits: Vec<_> = emitted
        .try_iter()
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
