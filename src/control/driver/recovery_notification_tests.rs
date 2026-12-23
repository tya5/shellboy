use super::*;
use crate::control::state::recover_turn_tx;
use crate::protocol::ApiError;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;

pub(super) fn assert_reason_and_event(
    db: &rusqlite::Connection,
    turn: &str,
    generation: i64,
) -> serde_json::Value {
    let (raw, count): (String, i64) = db.query_row(
        "SELECT recovery_reason_json, (SELECT count(*) FROM json_each(recovery_reason_json, '$.details') WHERE key='last_failure_at') FROM turn WHERE id=?1 AND state='recovery_wait'",
        [turn], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!(count, 1);
    let reason: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let timestamp = reason
        .pointer("/details/last_failure_at")
        .and_then(|v| v.as_str())
        .unwrap();
    chrono::DateTime::parse_from_rfc3339(timestamp).expect("RFC3339 transition time");
    let event: String = db
        .query_row(
            "SELECT payload_ref_json FROM event WHERE id=?1 AND kind='recovery_wait'",
            [format!("recovery-{turn}-{generation}")],
            |r| r.get(0),
        )
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&event).unwrap();
    assert_eq!(payload.get("error"), Some(&reason));
    reason
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_attention_is_committed_once_per_transition_and_silent_for_stale_or_stopped_turns()
{
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let mut snapshot = preparation_tests::ready(&control, &accepted).await;
    let mut events = control.subscribe();
    assert!(
        events.try_recv().is_err(),
        "existing state is never replayed as a notification"
    );
    let error = ApiError::new(ErrorCode::InvalidState, "synthetic recovery");
    recover(&control, &snapshot, error.clone(), None)
        .await
        .unwrap();
    assert!(
        matches!(events.try_recv(), Ok(super::super::EngineEvent::Changed { recovery: true, thread_id }) if thread_id == snapshot.thread)
    );
    let saved = saved_run(&control, &snapshot.run).await;
    assert_eq!(saved["turn_id"], snapshot.turn);
    assert_eq!(recovery(&saved).unwrap()["message"], "synthetic recovery");
    recover(&control, &snapshot, error.clone(), None)
        .await
        .unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(super::super::EngineEvent::Changed {
            recovery: false,
            ..
        })
    ));

    // Same Turn can enter recovery again after an explicit resume. No per-Turn
    // cache may suppress its second committed transition.
    let turn = snapshot.turn.clone();
    owner
        .db
        .call(move |db| {
            db.execute(
                "UPDATE turn SET state='running',generation=generation+1 WHERE id=?1",
                [turn],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    recover(&control, &snapshot, error.clone(), None)
        .await
        .unwrap();
    assert!(
        matches!(
            events.try_recv(),
            Ok(super::super::EngineEvent::Changed {
                recovery: false,
                ..
            })
        ),
        "late old-generation failures must remain silent"
    );
    snapshot.generation += 1;
    recover(&control, &snapshot, error.clone(), None)
        .await
        .unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(super::super::EngineEvent::Changed { recovery: true, .. })
    ));
    let turn = snapshot.turn.clone();
    owner
        .db
        .call(move |db| {
            db.execute("UPDATE turn SET state='stopped' WHERE id=?1", [turn])?;
            Ok(())
        })
        .await
        .unwrap();
    recover(&control, &snapshot, error, None).await.unwrap();
    assert!(
        matches!(
            events.try_recv(),
            Ok(super::super::EngineEvent::Changed {
                recovery: false,
                ..
            })
        ),
        "a stopped Turn must not notify"
    );
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn preparation_recovery_also_publishes_only_the_new_transition() {
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let mut events = control.subscribe();
    let error = ApiError::new(ErrorCode::InvalidArgument, "synthetic preparation failure");
    recover_preparation(
        &control,
        accepted.thread_id.clone(),
        accepted.run_id.clone().unwrap(),
        error.clone(),
    )
    .await
    .unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(super::super::EngineEvent::Changed { recovery: true, .. })
    ));
    let run = accepted.run_id.as_deref().unwrap();
    let parked = saved_run(&control, run).await;
    assert_eq!(
        timed_recovery(&parked)["message"],
        "synthetic preparation failure"
    );
    recover_preparation(&control, accepted.thread_id, run.into(), error)
        .await
        .unwrap();
    assert!(
        events.try_recv().is_err(),
        "already waiting is not a new transition"
    );
    assert_eq!(saved_run(&control, run).await, parked);
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frontend_delivers_background_and_child_recovery_without_selecting_them() {
    let (root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let (rpc, mut incoming_rpc) = tokio::sync::mpsc::channel::<crate::ipc::Invocation>(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = tokio::sync::mpsc::channel(16);
    let serving = tokio::spawn(control.clone().serve(requests));
    let (baseline, observed) = tokio::sync::oneshot::channel();
    let relay = tokio::spawn(async move {
        let mut baseline = Some(baseline);
        while let Some(invocation) = incoming_rpc.recv().await {
            if matches!(&invocation.request.command, crate::protocol::Command::EventsWait(args) if args.change_cursor.is_some() && args.thread_ids.is_empty())
                && let Some(baseline) = baseline.take()
            {
                let _ = baseline.send(());
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let (sender, receiver) = shellboy_tui::action_channel::channel(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_attached_fixture::run_attached_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    // A cursor-bearing wait proves the client has installed the native baseline.
    crate::test_watchdog::watchdog("recovery bell native baseline", observed)
        .await
        .unwrap()
        .unwrap();
    let error = ApiError::new(ErrorCode::InvalidState, "synthetic background failure");
    recover(&control, &snapshot, error.clone(), None)
        .await
        .unwrap();
    let expect_bell = || {
        crate::test_watchdog::receive_until(
            "recovery bell from frontend bridge",
            &incoming,
            crate::test_watchdog::WATCHDOG,
            |update| matches!(update, UiUpdate::RecoveryBell).then_some(()),
        )
    };
    expect_bell().await;
    let thread = snapshot.thread.clone();
    let turn = snapshot.turn.clone();
    control.store.database.call(move |db| {
        // Thread organization does not redirect the local recovery bell.
        db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) SELECT 'bell-parent','parent',cwd,agents_path,profile_id,model_id,updated_at FROM thread WHERE id=?1", [&thread])?;
        db.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES('bell-parent-run','bell-parent','live','2026-11-24T00:00:00Z')", [])?;
        db.execute("UPDATE thread SET parent_thread_id='bell-parent' WHERE id=?1", [&thread])?;
        db.execute("UPDATE turn SET state='running',generation=generation+1 WHERE id=?1", [&turn])?;
        Ok(())
    }).await.unwrap();
    let mut child = snapshot;
    child.generation += 1;
    recover(&control, &child, error, None).await.unwrap();
    expect_bell().await;
    let saved = saved_run(&control, &child.run).await;
    assert_eq!(saved["turn_id"], child.turn);
    timed_recovery(&saved);
    sender.try_send(UiAction::Quit).unwrap();
    crate::test_watchdog::watchdog(
        "recovery bridge drain",
        crate::test_watchdog::drain_to_completion(
            bridge,
            &incoming,
            crate::test_watchdog::WATCHDOG,
        ),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    relay.await.unwrap();
    serving.await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_timestamp_is_atomic_fenced_and_preserves_details() {
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let turn = snapshot.turn.clone();
    let thread = snapshot.thread.clone();
    let run = snapshot.run.clone();
    owner
        .db
        .call(move |db| {
            for (generation, state, details) in [
                (10, "preparing", None),
                (
                    11,
                    "running",
                    Some(json!({"kept":42,"last_failure_at":"old"})),
                ),
                (12, "waiting", Some(json!(["preserved", 7]))),
                (13, "running", Some(json!(null))),
                (14, "running", Some(json!("original"))),
            ] {
                db.execute(
                    "UPDATE turn SET state=?2,generation=?3 WHERE id=?1",
                    params![turn, state, generation],
                )?;
                let mut error =
                    ApiError::new(ErrorCode::InvalidArgument, "fixture").hint("keep hint");
                error.details = details.clone();
                let original = error.clone();
                let before = chrono::Utc::now();
                let tx = db.transaction()?;
                assert!(recover_turn_tx(
                    &tx, &thread, &run, &turn, generation, &error
                )?);
                tx.commit()?;
                let after = chrono::Utc::now();
                assert_eq!(error, original, "the caller's error is unchanged");
                let reason = assert_reason_and_event(db, &turn, generation);
                let at = chrono::DateTime::parse_from_rfc3339(
                    reason["details"]["last_failure_at"].as_str().unwrap(),
                )
                .unwrap();
                assert!(at >= before && at <= after);
                assert_eq!(reason["message"], "fixture");
                assert_eq!(reason["hint"], "keep hint");
                match details {
                    Some(Value::Object(_)) => assert_eq!(reason["details"]["kept"], 42),
                    Some(value) => assert_eq!(reason["details"]["original_details"], value),
                    None => assert!(reason["details"].get("original_details").is_none()),
                }
            }
            let original: String = db.query_row(
                "SELECT recovery_reason_json FROM turn WHERE id=?1",
                [&turn],
                |r| r.get(0),
            )?;
            let count: i64 = db.query_row(
                "SELECT count(*) FROM event WHERE kind='recovery_wait'",
                [],
                |r| r.get(0),
            )?;
            let error = ApiError::new(ErrorCode::InvalidState, "late");
            for (state, generation) in [
                ("running", 99),
                ("stopped", 14),
                ("completed", 14),
                ("recovery_wait", 14),
            ] {
                db.execute("UPDATE turn SET state=?2 WHERE id=?1", params![turn, state])?;
                let tx = db.transaction()?;
                assert!(!recover_turn_tx(
                    &tx, &thread, &run, &turn, generation, &error
                )?);
                tx.commit()?;
                assert_eq!(
                    db.query_row(
                        "SELECT recovery_reason_json FROM turn WHERE id=?1",
                        [&turn],
                        |r| r.get::<_, String>(0)
                    )?,
                    original
                );
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM event WHERE kind='recovery_wait'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )?,
                    count
                );
            }
            db.execute(
                "UPDATE turn SET state='running',generation=15 WHERE id=?1",
                [&turn],
            )?;
            {
                let tx = db.transaction()?;
                assert!(recover_turn_tx(&tx, &thread, &run, &turn, 15, &error)?);
            }
            assert_eq!(
                db.query_row(
                    "SELECT recovery_reason_json FROM turn WHERE id=?1",
                    [&turn],
                    |r| r.get::<_, String>(0)
                )?,
                original
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM event WHERE kind='recovery_wait'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                count
            );
            Ok(())
        })
        .await
        .unwrap();
    preparation_tests::close(control, owner).await;
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn terminal_provider_failure_through_retry_persists_one_transition_time() {
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let turn = snapshot.turn.clone();
    let generation = snapshot.generation;
    let selection = snapshot.selection;
    let profile = snapshot.profile.clone();
    let model = snapshot.model.clone();
    owner.db.call({let turn = turn.clone(); move |db| {
        db.execute("UPDATE turn SET state='running' WHERE id=?1", [&turn])?;
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?1),'synthetic-attempt',?1,?2,?3,?4,?5,0,'inflight','{}','now')", params![turn,generation,selection,profile,model])?;
        Ok(())
    }}).await.unwrap();
    let slot = DriverSlot {
        id: id(),
        run_id: snapshot.run.clone(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(tokio::sync::Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    let mut failure: model::http::AttemptFailure =
        model::ModelError::new("provider", "synthetic permanent failure").into();
    failure.facts.status = Some(400);
    let body = json!({"error":failure.error});
    owner
        .db
        .call(move |db| {
            model::request_path::incomplete_attempt(db, "synthetic-attempt", &body, &now())?;
            Ok(())
        })
        .await
        .unwrap();
    let mutex = tokio::sync::Mutex::new(());
    let returned = retry::retry_or_recover(
        &control,
        &snapshot,
        &slot,
        "synthetic-attempt".into(),
        failure,
        false,
        model::request_path::FailureDecision {
            policy: model::retry_class::RetryPolicy::Ineligible,
            used: 0,
            limit: 0,
            drop_reasoning: false,
        },
        &mut retry::RetryBudget::default(),
        &mut OverflowBudget::default(),
        &mut crate::compaction::boundary::Boundary::new(&mutex, mutex.lock().await),
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(returned.code, ErrorCode::ModelRequestRejected);
    assert!(returned.message.contains("synthetic permanent failure"));
    assert!(
        returned
            .hint
            .as_deref()
            .unwrap()
            .contains("shellboy config get")
    );
    assert_eq!(
        returned.details.as_ref().unwrap()["failure_kind"],
        "provider"
    );
    let reason = timed_recovery(&saved_run(&control, &snapshot.run).await);
    assert_eq!(reason["details"]["failure_kind"], "provider");
    assert_eq!(reason["details"]["automatic_retries"], 0);
    let thread = read_command(
        &control,
        Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some(snapshot.thread.clone()),
            display: false,
            include_execution: false,
        }),
    )
    .await;
    let attempt = &thread["activity"]["current_attempt"];
    assert_eq!(attempt["attempt_id"], "synthetic-attempt");
    assert_eq!(attempt["state"], "incomplete");
    preparation_tests::close(control, owner).await;
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn capacity_failure_through_drive_persists_one_transition_time() {
    let (root, mut owner, old_control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    drop(old_control);
    // Mutate only this disposable owner's in-memory configuration after setup.
    owner.loaded.config.limits.data_max_bytes = 0;
    let control = Control::new(&owner, root.path().into());
    let slot = DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(tokio::sync::Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    let error = drive(control.clone(), accepted.thread_id, slot)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageLimit);
    let reason = timed_recovery(&saved_run(&control, accepted.run_id.as_deref().unwrap()).await);
    assert_eq!(reason["details"]["limit_bytes"], 0);
    assert!(reason["details"]["logical_live_bytes"].is_u64());
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn low_disk_holds_the_turn_and_explicit_retry_resumes_after_space_returns() {
    let (root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    // Injected free space for this temporary data directory; no disk is filled.
    let data = owner.loaded.data_dir.clone();
    crate::gc::force_free_for_test(&data, Some(1 << 30));
    let slot = DriverSlot {
        id: id(),
        run_id: accepted.run_id.clone().unwrap(),
        stop: CancellationToken::new(),
        nudge: Arc::new(Notify::new()),
        foreground: Arc::new(ForegroundSlot::default()),
        turn: Arc::new(tokio::sync::Mutex::new(None)),

        driver_active: Arc::new(AtomicBool::new(true)),
        proactive_job: Arc::default(),
        proactive_join_done: Arc::new(tokio::sync::Notify::new()),
    };
    let error = drive(control.clone(), accepted.thread_id.clone(), slot)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageLimit);
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "disk_free_low");
    assert_eq!(details["filesystem_free_bytes"], 1u64 << 30);
    assert_eq!(details["disk_free_min_bytes"], 5u64 << 30);
    let reason = timed_recovery(&saved_run(&control, accepted.run_id.as_deref().unwrap()).await);
    assert_eq!(reason["details"]["reason"], "disk_free_low");
    // Space returns: an explicit retry makes the same Turn runnable again and
    // the gate passes without any other step.
    crate::gc::force_free_for_test(&data, Some(100 << 30));
    let retried = control
        .request(Request::new(
            format!("{}:{}", control.store.operation_epoch.current(), id()),
            Command::RunRetry(crate::protocol::RunRetryArgs::exact(
                accepted.run_id.clone().unwrap(),
            )),
        ))
        .await;
    assert!(retried.ok, "{:?}", retried.error);
    control.gc.require_capacity().await.unwrap();
    let ready = preparation_tests::ready(&control, &accepted).await;
    assert_eq!(ready.thread, accepted.thread_id);
    preparation_tests::close(control, owner).await;
    drop(root);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn existing_turn_preparation_failure_persists_one_transition_time() {
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    recover_preparation(
        &control,
        accepted.thread_id,
        snapshot.run.clone(),
        ApiError::new(ErrorCode::InvalidArgument, "existing preparation failure"),
    )
    .await
    .unwrap();
    let saved = saved_run(&control, &snapshot.run).await;
    assert_eq!(saved["turn_id"], snapshot.turn);
    assert_eq!(
        timed_recovery(&saved)["message"],
        "existing preparation failure"
    );
    preparation_tests::close(control, owner).await;
}

async fn read_command(control: &Control, command: Command) -> Value {
    control
        .store
        .execute(
            Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                command,
            ),
            None,
        )
        .await
        .unwrap()
        .result
}

async fn saved_run(control: &Control, run: &str) -> Value {
    let result = read_command(
        control,
        Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
    )
    .await;
    json!({"state": result["state"], "turn_id": result["turn_id"], "recovery_hint": result["recovery_hint"]})
}

fn recovery(run: &Value) -> Option<Value> {
    run["recovery_hint"]
        .as_str()
        .map(|hint| serde_json::from_str(hint).unwrap())
}

fn timed_recovery(run: &Value) -> Value {
    let reason = recovery(run).unwrap();
    chrono::DateTime::parse_from_rfc3339(reason["details"]["last_failure_at"].as_str().unwrap())
        .unwrap();
    reason
}

/// The hint says Core will not resume the Turn at its reset.
fn manual_hint(reason: &Value) -> bool {
    reason["hint"]
        .as_str()
        .is_some_and(|hint| hint.starts_with("Wait until the reported reset"))
}

fn limit(at: chrono::DateTime<chrono::Utc>) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, "synthetic limit").details(json!({
        "usage_limit": {"kind":"usage_limit_reached", "resets_at":at.timestamp()}
    }))
}

fn reset_time() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn usage_limit_retry_does_not_resume_a_stopping_run() {
    use crate::control::usage_limit_retry::drive;
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = reset_time();
    recover(&control, &snapshot, limit(at), None).await.unwrap();
    control
        .store
        .execute(
            Request::new(
                format!("{}:{}", owner.operation_epoch.current(), id()),
                Command::RunStop(crate::protocol::RunStopTarget::exact(snapshot.run.clone())),
            ),
            None,
        )
        .await
        .unwrap();
    let stopped = saved_run(&control, &snapshot.run).await;
    assert_eq!(stopped["state"], "stopping");
    drive(&control, move || at).await.unwrap();
    assert_eq!(saved_run(&control, &snapshot.run).await, stopped);
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn human_message_consumes_the_saved_usage_limit_reset() {
    use crate::control::usage_limit_retry::drive;
    use crate::protocol::{Deliver, MessageTarget};
    for held in [0, 129] {
        let (_root, owner, control, accepted) =
            preparation_tests::fixture("http://127.0.0.1:9/v1").await;
        let snapshot = preparation_tests::ready(&control, &accepted).await;
        let at = reset_time();
        recover(&control, &snapshot, limit(at), None).await.unwrap();
        let send = |human, text| {
            control.store.execute(
                Request::new(
                    format!("{}:{}", owner.operation_epoch.current(), id()),
                    Command::MessageSend(MessageSendArgs {
                        max_model_requests: None,
                        resume_recovery: false,
                        human,
                        sender_label: None,
                        deliver: Deliver::Next,
                        thread_id: Some(accepted.thread_id.clone()),
                        text,
                    }),
                ),
                None,
            )
        };
        let mut ids = Vec::new();
        for index in 0..held {
            let reply = send(false, format!("Held input {index}")).await.unwrap();
            assert_eq!(reply.result["delivery_status"], "held");
            ids.push(reply.result["message_id"].as_str().unwrap().to_owned());
        }
        let promised = saved_run(&control, &snapshot.run).await;
        assert!(
            !manual_hint(&timed_recovery(&promised)),
            "the first limit is promised"
        );
        send(true, "Resume before reset".into()).await.unwrap();

        if held == 0 {
            let resumed = preparation_tests::ready(&control, &accepted).await;
            assert_eq!(resumed.turn, snapshot.turn);
            recover(&control, &resumed, limit(at), None).await.unwrap();
        }
        let held_ids = || async {
            let mut held = Vec::new();
            for message_id in &ids {
                let details = read_command(
                    &control,
                    Command::MessageGet(MessageTarget {
                        source_thread_id: None,
                        message_id: message_id.clone(),
                    }),
                )
                .await;
                if details["delivery_status"] == "held" {
                    held.push(message_id.clone());
                }
            }
            held
        };
        let remaining = held_ids().await;
        assert_eq!(remaining.len(), usize::from(held > 0));
        let turn_state = || async {
            read_command(
                &control,
                Command::TurnGet(crate::protocol::TurnTarget {
                    turn_id: snapshot.turn.clone(),
                }),
            )
            .await["state"]
                .clone()
        };
        let parked = saved_run(&control, &snapshot.run).await;
        assert_eq!(parked["turn_id"], snapshot.turn);
        assert!(
            manual_hint(&recovery(&parked).unwrap()),
            "the consumed reset is not promised again, held {held}"
        );
        assert_eq!(turn_state().await, "recovery_wait");
        // No maintenance worker is running; crossing the reset is explicit.
        drive(&control, move || at).await.unwrap();
        assert_eq!(held_ids().await, remaining);
        assert_eq!(saved_run(&control, &snapshot.run).await, parked);
        assert_eq!(turn_state().await, "recovery_wait");
        preparation_tests::close(control, owner).await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn owner_usage_limit_evaluation_respects_opt_out_after_reset() {
    use crate::control::usage_limit_retry::drive;
    let (_root, owner, control, accepted) = preparation_tests::fixture_with_config(
        "http://127.0.0.1:9/v1",
        "[recovery]\nauto_retry_usage_limit=false\n",
    )
    .await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = reset_time();
    recover(&control, &snapshot, limit(at), None).await.unwrap();
    let parked = saved_run(&control, &snapshot.run).await;
    assert!(manual_hint(&timed_recovery(&parked)));
    drive(&control, move || at + chrono::Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!(saved_run(&control, &snapshot.run).await, parked);
    preparation_tests::close(control, owner).await;
}

fn agent_limit(resets_at: Option<i64>, now: chrono::DateTime<chrono::Utc>) -> ApiError {
    super::delegated::reported_failure(
        Some(shellboy_protocol::agent::AgentFailureReason::UsageLimit { resets_at }),
        now,
    )
}

/// An agent handler's reported limit (#737) is the saved fact of #321: one retry at its
/// reset, and nothing for an unknown or past reset or with the setting off.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_agent_usage_limit_parks_and_resumes_once_at_its_reset() {
    use crate::control::usage_limit_retry::drive;
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = reset_time();
    recover(
        &control,
        &snapshot,
        agent_limit(Some(at.timestamp()), at - chrono::Duration::hours(1)),
        None,
    )
    .await
    .unwrap();
    let parked = saved_run(&control, &snapshot.run).await;
    let reason = timed_recovery(&parked);
    assert!(
        reason["message"]
            .as_str()
            .unwrap()
            .starts_with("The agent's usage limit was reached; it resets at ")
    );
    assert_eq!(
        reason["details"]["agent_failure_reason"],
        json!({"usage_limit":{"resets_at":at.timestamp()}})
    );
    assert!(reason["hint"].as_str().unwrap().contains("retries once"));
    assert_eq!(
        reason["details"]["usage_limit"]["kind"],
        "usage_limit_reached"
    );
    assert_eq!(
        reason["details"]["usage_limit"]["resets_at"],
        at.timestamp()
    );
    drive(&control, move || at - chrono::Duration::nanoseconds(1))
        .await
        .unwrap();
    assert_eq!(saved_run(&control, &snapshot.run).await, parked);
    drive(&control, move || at).await.unwrap();
    assert!(recovery(&saved_run(&control, &snapshot.run).await).is_none());
    let resumed = preparation_tests::ready(&control, &accepted).await;
    assert_eq!(resumed.turn, snapshot.turn);
    recover(
        &control,
        &resumed,
        agent_limit(Some(at.timestamp()), at - chrono::Duration::hours(1)),
        None,
    )
    .await
    .unwrap();
    let parked_again = saved_run(&control, &snapshot.run).await;
    assert!(
        timed_recovery(&parked_again)["hint"]
            .as_str()
            .unwrap()
            .starts_with("Wait until the reported reset"),
        "a consumed reset is not promised again"
    );
    drive(&control, move || at + chrono::Duration::hours(1))
        .await
        .unwrap();
    assert_eq!(
        saved_run(&control, &snapshot.run).await,
        parked_again,
        "the same reset is consumed and arms nothing again"
    );
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_unknown_or_passed_agent_reset_arms_nothing_and_says_which() {
    use crate::control::usage_limit_retry::drive;
    let at = reset_time();
    let unknown = "The agent's usage limit was reached; its reset time is not known, so Core does not resume the Turn by itself.";
    let passed = |at: chrono::DateTime<chrono::Utc>| {
        format!(
            "The agent's usage limit was reached; the reset it reported ({}) is not in the future, so a retry can work now.",
            at.to_rfc3339()
        )
    };
    for (resets_at, now, message) in [
        (None, at, unknown.to_owned()),
        (
            Some(at.timestamp() - 1),
            at,
            passed(at - chrono::Duration::seconds(1)),
        ),
        (Some(at.timestamp()), at, passed(at)),
        (Some(0), at, unknown.to_owned()),
        (Some(i64::MAX), at, unknown.to_owned()),
    ] {
        let (_root, owner, control, accepted) =
            preparation_tests::fixture("http://127.0.0.1:9/v1").await;
        let snapshot = preparation_tests::ready(&control, &accepted).await;
        recover(&control, &snapshot, agent_limit(resets_at, now), None)
            .await
            .unwrap();
        let parked = saved_run(&control, &snapshot.run).await;
        let reason = timed_recovery(&parked);
        assert_eq!(reason["message"], message, "{resets_at:?}");
        assert!(
            reason["details"].get("usage_limit").is_none(),
            "{resets_at:?}"
        );
        drive(&control, move || at + chrono::Duration::days(365))
            .await
            .unwrap();
        assert_eq!(
            saved_run(&control, &snapshot.run).await,
            parked,
            "{resets_at:?}"
        );
        preparation_tests::close(control, owner).await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_agent_usage_limit_arms_nothing_with_the_setting_off() {
    use crate::control::usage_limit_retry::drive;
    let (_root, owner, control, accepted) = preparation_tests::fixture_with_config(
        "http://127.0.0.1:9/v1",
        "[recovery]\nauto_retry_usage_limit=false\n",
    )
    .await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = reset_time();
    recover(
        &control,
        &snapshot,
        agent_limit(Some(at.timestamp()), at - chrono::Duration::hours(1)),
        None,
    )
    .await
    .unwrap();
    let parked = saved_run(&control, &snapshot.run).await;
    assert!(manual_hint(&timed_recovery(&parked)));
    drive(&control, move || at + chrono::Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!(saved_run(&control, &snapshot.run).await, parked);
    preparation_tests::close(control, owner).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn only_a_new_usage_limit_reset_can_admit_the_turn_again() {
    use crate::control::usage_limit_retry::drive;
    for manual in [false, true] {
        let (_root, owner, control, accepted) =
            preparation_tests::fixture("http://127.0.0.1:9/v1").await;
        let snapshot = preparation_tests::ready(&control, &accepted).await;
        let at = reset_time();
        let newer = at + chrono::Duration::hours(1);
        recover(&control, &snapshot, limit(at), None).await.unwrap();
        let parked = saved_run(&control, &snapshot.run).await;
        assert!(recovery(&parked).is_some());
        drive(&control, move || at - chrono::Duration::nanoseconds(1))
            .await
            .unwrap();
        assert_eq!(saved_run(&control, &snapshot.run).await, parked);
        if manual {
            retry_saved_run(&control, &snapshot.run).await;
        }
        drive(&control, move || at).await.unwrap();
        assert!(recovery(&saved_run(&control, &snapshot.run).await).is_none());
        let resumed = preparation_tests::ready(&control, &accepted).await;
        assert_eq!(resumed.turn, snapshot.turn);
        recover(&control, &resumed, limit(at), None).await.unwrap();
        let parked_again = saved_run(&control, &snapshot.run).await;
        assert!(recovery(&parked_again).is_some());
        drive(&control, move || at + chrono::Duration::seconds(1))
            .await
            .unwrap();
        assert_eq!(saved_run(&control, &snapshot.run).await, parked_again);

        retry_saved_run(&control, &snapshot.run).await;
        let resumed = preparation_tests::ready(&control, &accepted).await;
        recover(&control, &resumed, limit(newer), None)
            .await
            .unwrap();
        let newer_wait = saved_run(&control, &snapshot.run).await;
        assert!(recovery(&newer_wait).is_some());
        drive(&control, move || at).await.unwrap();
        assert_eq!(saved_run(&control, &snapshot.run).await, newer_wait);
        drive(&control, move || newer).await.unwrap();
        let runnable = saved_run(&control, &snapshot.run).await;
        assert_eq!(runnable["turn_id"], snapshot.turn);
        assert!(recovery(&runnable).is_none());
        drive(&control, move || newer).await.unwrap();
        assert_eq!(saved_run(&control, &snapshot.run).await, runnable);
        preparation_tests::close(control, owner).await;
    }
}

async fn retry_saved_run(control: &Control, run: &str) {
    control
        .store
        .execute(
            Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                Command::RunRetry(crate::protocol::RunRetryArgs::exact(run.into())),
            ),
            None,
        )
        .await
        .unwrap();
}
