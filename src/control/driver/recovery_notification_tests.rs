use super::*;
use crate::protocol::ApiError;
use crate::shared::content_filter::ContentFilterFacts;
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
    let turn = snapshot.turn.clone();
    let state: String = owner
        .db
        .call(move |db| {
            Ok(db.query_row("SELECT state FROM turn WHERE id=?1", [turn], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(
        state, "recovery_wait",
        "the fact is emitted only after the commit"
    );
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
    let (raw, count) = owner
        .db
        .call(|db| {
            let (turn, generation): (String, i64) =
                db.query_row("SELECT id,generation FROM turn", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            assert_reason_and_event(db, &turn, generation);
            Ok((
                db.query_row("SELECT recovery_reason_json FROM turn", [], |r| {
                    r.get::<_, String>(0)
                })?,
                db.query_row(
                    "SELECT count(*) FROM event WHERE kind='recovery_wait'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?,
            ))
        })
        .await
        .unwrap();
    recover_preparation(
        &control,
        accepted.thread_id,
        accepted.run_id.unwrap(),
        error,
    )
    .await
    .unwrap();
    assert!(
        events.try_recv().is_err(),
        "already waiting is not a new transition"
    );
    owner
        .db
        .call(move |db| {
            assert_eq!(
                db.query_row("SELECT recovery_reason_json FROM turn", [], |r| r
                    .get::<_, String>(0))?,
                raw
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
    async fn expect_bell(
        incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
    ) {
        crate::test_watchdog::watchdog(
            "src/control/driver/recovery_notification_tests.rs: expect_bell",
            async {
                loop {
                    if matches!(incoming.try_recv(), Ok(UiUpdate::RecoveryBell)) {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
    }
    expect_bell(&incoming).await;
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
    expect_bell(&incoming).await;
    let child_turn = child.turn.clone();
    let child_generation = child.generation;
    control
        .store
        .database
        .call(move |db| {
            assert_reason_and_event(db, &child_turn, child_generation);
            Ok(())
        })
        .await
        .unwrap();
    sender.try_send(UiAction::Quit).unwrap();
    crate::test_watchdog::watchdog(
        "src/control/driver/recovery_notification_tests.rs: expect_bell",
        async {
            while !bridge.is_finished() {
                while incoming.try_recv().is_ok() {}
                tokio::task::yield_now().await;
            }
        },
    )
    .await
    .unwrap();
    bridge.await.unwrap().unwrap();
    relay.await.unwrap();
    serving.await.unwrap();
}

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
            assert_eq!(
                model::request_path::incomplete_attempt(db, "synthetic-attempt", &body, &now())?,
                super::super::state::AttemptTransition::Applied
            );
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
    owner
        .db
        .call(move |db| {
            let reason = assert_reason_and_event(db, &turn, generation);
            assert_eq!(reason["details"]["failure_kind"], "provider");
            assert_eq!(reason["details"]["automatic_retries"], 0);
            assert_eq!(
                db.query_row(
                    "SELECT state FROM model_attempt WHERE id='synthetic-attempt'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "incomplete"
            );
            Ok(())
        })
        .await
        .unwrap();
    preparation_tests::close(control, owner).await;
}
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
        run_id: accepted.run_id.unwrap(),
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
    owner
        .db
        .call(|db| {
            let (turn, generation): (String, i64) =
                db.query_row("SELECT id,generation FROM turn", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let reason = assert_reason_and_event(db, &turn, generation);
            assert_eq!(reason["details"]["limit_bytes"], 0);
            assert!(reason["details"]["logical_live_bytes"].is_u64());
            Ok(())
        })
        .await
        .unwrap();
    preparation_tests::close(control, owner).await;
}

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
    owner
        .db
        .call(|db| {
            let (turn, generation): (String, i64) =
                db.query_row("SELECT id,generation FROM turn", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let reason = assert_reason_and_event(db, &turn, generation);
            assert_eq!(reason["details"]["reason"], "disk_free_low");
            Ok(())
        })
        .await
        .unwrap();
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

#[tokio::test]
async fn existing_turn_preparation_failure_persists_one_transition_time() {
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let turn = snapshot.turn.clone();
    let generation = snapshot.generation;
    recover_preparation(
        &control,
        accepted.thread_id,
        accepted.run_id.unwrap(),
        ApiError::new(ErrorCode::InvalidArgument, "existing preparation failure"),
    )
    .await
    .unwrap();
    owner
        .db
        .call(move |db| {
            let reason = assert_reason_and_event(db, &turn, generation);
            assert_eq!(reason["message"], "existing preparation failure");
            assert_eq!(
                db.query_row("SELECT count(*) FROM turn", [], |r| r.get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    preparation_tests::close(control, owner).await;
}

#[tokio::test]
async fn usage_limit_retry_admission_uses_one_saved_reset() {
    use crate::control::usage_limit_retry::{Step, step};
    use crate::protocol::{Command, Request, RunTarget};
    let at = chrono::Utc::now() + chrono::Duration::hours(1);
    let at = chrono::DateTime::from_timestamp(at.timestamp(), 0).unwrap();
    for case in ["owner", "manual", "stop"] {
        let (_root, owner, control, accepted) =
            preparation_tests::fixture("http://127.0.0.1:9/v1").await;
        let snapshot = preparation_tests::ready(&control, &accepted).await;
        let error = |reset: i64| {
            ApiError::new(ErrorCode::IoFailed, "synthetic limit").details(json!({
                "usage_limit": {"kind":"usage_limit_reached", "resets_at":reset}
            }))
        };
        recover(&control, &snapshot, error(at.timestamp()), None)
            .await
            .unwrap();
        owner.db.call(move |db| {
            let tx = db.transaction()?;
            assert!(matches!(step(&tx, at - chrono::Duration::nanoseconds(1))?, Step::Waiting(Some(saved)) if saved == at));
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let target = RunTarget {
            run_id: snapshot.run.clone(),
        };
        match case {
            "manual" | "stop" => {
                let command = if case == "manual" {
                    Command::RunRetry(crate::protocol::RunRetryArgs::exact(target.run_id))
                } else {
                    Command::RunStop(crate::protocol::RunStopTarget::exact(target.run_id))
                };
                control
                    .store
                    .execute(
                        Request::new(
                            format!("{}:{case}", owner.operation_epoch.current()),
                            command,
                        ),
                        None,
                    )
                    .await
                    .unwrap();
            }
            _ => {}
        }
        let thread = snapshot.thread.clone();
        let run = snapshot.run.clone();
        let turn = snapshot.turn.clone();
        let same = error(at.timestamp());
        let newer_at = at + chrono::Duration::hours(1);
        let newer = error(newer_at.timestamp());
        owner.db.call(move |db| {
            let tx = db.transaction()?;
            if case == "owner" {
                assert!(matches!(step(&tx, at)?, Step::Admitted(id, _) if id == thread));
            } else {
                assert!(matches!(step(&tx, at)?, Step::Waiting(None)));
            }
            if matches!(case, "owner" | "manual") {
                let generation = tx.query_row("SELECT generation FROM turn WHERE id=?1", [&turn], |r| r.get(0))?;
                assert!(recover_turn_tx(&tx, &thread, &run, &turn, generation, &same)?);
                assert!(matches!(step(&tx, at + chrono::Duration::seconds(1))?, Step::Waiting(None)));
                // Carry consumption through another explicit admission, then
                // receive a genuinely newer limit on the same Turn.
                super::super::db::resume_run_tx(&tx, (&thread, &run, &turn, generation), json!({"kind":"human"}), &at.to_rfc3339())?;
                assert!(recover_turn_tx(&tx, &thread, &run, &turn, generation + 1, &newer)?);
                assert!(matches!(step(&tx, at)?, Step::Waiting(Some(saved)) if saved == newer_at));
                assert!(matches!(step(&tx, newer_at)?, Step::Admitted(id, _) if id == thread));
            }
            assert!(matches!(step(&tx, newer_at)?, Step::Waiting(None)));
            let owner_events: i64 = tx.query_row("SELECT count(*) FROM event WHERE json_extract(payload_ref_json,'$.kind')='recovery_resumed' AND json_extract(source_json,'$.kind')='owner'", [], |r| r.get(0))?;
            assert_eq!(owner_events, match case { "owner" => 2, "manual" => 1, _ => 0 });
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        preparation_tests::close(control, owner).await;
    }
}

#[tokio::test]
async fn human_message_consumes_the_saved_usage_limit_reset() {
    use crate::control::usage_limit_retry::{Step, drive};
    use crate::protocol::Deliver;

    for held in [0, 129] {
        // Only the explicit evaluations below can run owner maintenance.
        let (_root, owner, control, accepted) =
            preparation_tests::fixture("http://127.0.0.1:9/v1").await;
        let snapshot = preparation_tests::ready(&control, &accepted).await;
        let at = chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap();
        let before = at - chrono::Duration::nanoseconds(1);
        let limit = || {
            ApiError::new(ErrorCode::IoFailed, "synthetic limit").details(json!({
                "usage_limit": {"kind":"usage_limit_reached", "resets_at":at.timestamp()}
            }))
        };
        recover(&control, &snapshot, limit(), None).await.unwrap();
        assert!(matches!(
            drive(&control, move || before).await.unwrap(),
            Step::Waiting(Some(saved)) if saved == at
        ));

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
        for index in 0..held {
            let reply = send(false, format!("Held input {index}")).await.unwrap();
            let queued: MessageAccepted = serde_json::from_value(reply.result).unwrap();
            assert_eq!(
                queued.delivery_status,
                crate::protocol::DeliveryStatus::Held
            );
        }
        send(true, "Resume before reset".into()).await.unwrap();

        if held == 0 {
            let resumed = preparation_tests::ready(&control, &accepted).await;
            recover(&control, &resumed, limit(), None).await.unwrap();
        } else {
            let turn = snapshot.turn.clone();
            owner.db.call(move |db| {
                let (state, remaining): (String, i64) = db.query_row(
                    "SELECT state, (SELECT count(*) FROM receipt WHERE turn_id=?1 AND state='held' AND hold_reason='recovery_wait') FROM turn WHERE id=?1",
                    [turn],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                assert_eq!((state.as_str(), remaining), ("recovery_wait", 1));
                Ok(())
            }).await.unwrap();
        }
        assert!(matches!(
            drive(&control, move || at).await.unwrap(),
            Step::Waiting(None)
        ));
        preparation_tests::close(control, owner).await;
    }
}

#[tokio::test]
async fn owner_usage_limit_evaluation_respects_opt_out_after_reset() {
    use crate::control::usage_limit_retry::{Step, drive, next};
    let (_root, owner, control, accepted) = preparation_tests::fixture_with_config(
        "http://127.0.0.1:9/v1",
        "[recovery]\nauto_retry_usage_limit=false\n",
    )
    .await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap();
    let error = ApiError::new(ErrorCode::IoFailed, "synthetic limit").details(json!({
        "usage_limit": {"kind":"usage_limit_reached", "resets_at":at.timestamp()}
    }));
    recover(&control, &snapshot, error, None).await.unwrap();
    assert!(matches!(
        drive(&control, move || at + chrono::Duration::seconds(1))
            .await
            .unwrap(),
        Step::Waiting(None)
    ));
    owner.db.call(move |db| {
        assert_eq!(next(db)?.unwrap().at, at);
        let admissions: i64 = db.query_row("SELECT count(*) FROM event WHERE json_extract(payload_ref_json,'$.kind')='recovery_resumed' AND json_extract(source_json,'$.kind')='owner'", [], |row| row.get(0))?;
        assert_eq!(admissions, 0);
        Ok(())
    }).await.unwrap();
    preparation_tests::close(control, owner).await;
}

#[tokio::test]
async fn owner_admits_once_at_the_saved_usage_limit_reset() {
    use crate::control::usage_limit_retry::{Step, drive};
    // No maintenance task competes with the two completed owner evaluations.
    // The replacement-owner integration test separately observes the HTTP resend.
    let (_root, owner, control, accepted) =
        preparation_tests::fixture("http://127.0.0.1:9/v1").await;
    let snapshot = preparation_tests::ready(&control, &accepted).await;
    let at = chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap();
    let error = ApiError::new(ErrorCode::IoFailed, "synthetic limit").details(json!({
        "usage_limit": {"kind":"usage_limit_reached", "resets_at":at.timestamp()}
    }));
    recover(&control, &snapshot, error, None).await.unwrap();
    let turn = snapshot.turn.clone();
    let saved = || async {
        let turn = turn.clone();
        owner
            .db
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT state, generation, recovery_reason_json FROM turn WHERE id=?1",
                    [&turn],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )?)
            })
            .await
            .unwrap()
    };
    let parked = saved().await;
    assert_eq!(parked.0, "recovery_wait");
    assert!(
        matches!(drive(&control, move || at - chrono::Duration::nanoseconds(1)).await.unwrap(), Step::Waiting(Some(next)) if next == at)
    );
    assert_eq!(saved().await, parked);
    assert!(
        matches!(drive(&control, move || at).await.unwrap(), Step::Admitted(thread, keys) if thread == accepted.thread_id && keys.contains(&Key::Turn(turn.clone())))
    );
    let resumed = saved().await;
    assert_eq!(resumed.1, parked.1 + 1);
    assert_ne!(resumed.0, "recovery_wait");
    assert!(matches!(
        drive(&control, move || at).await.unwrap(),
        Step::Waiting(None)
    ));
    assert_eq!(saved().await, resumed);
    preparation_tests::close(control, owner).await;
}
