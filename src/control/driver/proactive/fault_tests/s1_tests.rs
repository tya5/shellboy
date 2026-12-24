//! Public terminal facts from deterministic localhost provider responses.
//! The meaning of each provider answer is decided directly in
//! `compaction::single_request`; these four cases join that decision to the
//! saved, listed and projected outcome and to the real request count.
use super::*;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t10_responses_untyped_error_is_terminal_with_separate_status_provenance() {
    terminal_public_case("sse_terminal_responses").await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t11_responses_genuine_eof_retains_bounded_retry_vector() {
    terminal_public_case("sse_eof_responses").await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t5_provider_failure_has_one_public_outcome() {
    terminal_public_case("provider").await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t5_context_terminal_has_one_public_outcome() {
    terminal_public_case("context").await;
}

async fn terminal_public_case(case: &str) {
    let context = case == "context";
    let sse_terminal = case == "sse_terminal_responses";
    let sse_eof = case == "sse_eof_responses";
    let stream_case = sse_terminal || sse_eof;
    let expected_summary_posts = if context || stream_case { 3 } else { 1 };
    // These cases exercise the shape and terminal outcome of eligible
    // reductions, not the zero-budget boundary. Every reduced POST costs a slot.
    let retry_limit = expected_summary_posts - 1;
    crate::test_watchdog::watchdog("public terminal compaction contract", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, mut heads, server) = proxy().await;
        let owner = proactive_owner_retries(root.path(), &url, "auto_at_tokens=200\nsummary_max_chars=4000\n", retry_limit).await;
        let control = Control::new(&owner, root.path().into());
        let target = thread(&control).await;
        send(&control, &target, &"A".repeat(8192)).await;
        let initial = incoming(&control, &mut receive).await;
        initial.reply.send((200, answer_with_usage(&"C".repeat(8192), 100))).unwrap();
        settled(&control, &target).await;
        send(&control, &target, &"B".repeat(8192)).await;
        let initial = incoming(&control, &mut receive).await;
        initial.reply.send((200, answer_with_usage(&"D".repeat(8192), 200))).unwrap();
        settled(&control, &target).await;
        send(&control, &target, "trigger summary").await;
        // A send receipt can precede driver registration. Hold the first provider
        // response so its driver has registered and cannot retire during capture.
        let mut first_request = Some(incoming(&control, &mut receive).await);
        let slot = control
            .live
            .test_drivers()
            .lock()
            .await
            .get(&target)
            .cloned()
            .expect("trigger Run retains the original proactive summary job");
        let mut terminal_identity = None;
        let mut ordinary_resolved = false;
        let mut summary_posts = 0;
        let mut held_sse_release = None;
        loop {
            let event = if let Some(request) = first_request.take() {
                HeldFixtureEvent::Request(request)
            } else if let Some(identity) = terminal_identity.as_ref() {
                next_held_fixture_event_for_attempt(
                    &control,
                    &target,
                    &mut receive,
                    &mut heads,
                    &slot,
                    identity,
                )
                .await
            } else {
                next_held_fixture_event(&control, &target, &mut receive, &mut heads, &slot).await
            };
            match event {
                HeldFixtureEvent::Request(mut next) => {
                    if next.body["tools"] == json!([]) {
                        if terminal_identity.is_none() {
                            terminal_identity =
                                Some(capture_terminal_identity(&control, &target, true).await);
                        }
                        summary_posts += 1;
                        if stream_case {
                            let raw = if sse_eof {
                                "data: {\"type\":\"response.created\",\"response\":{\"id\":\"eof\",\"status\":\"in_progress\"}}\n\n"
                            } else {
                                "data: {\"error\":{\"code\":\"400\",\"message\":\"SECRET_PROVIDER_MESSAGE\"}}\n\n"
                            };
                            if !sse_eof {
                                held_sse_release = next.release.take();
                            }
                            next.reply.send((200,json!({"_test_sse_body":raw,"_test_hold_sse_open":!sse_eof}))).unwrap();
                            continue;
                        }
                        let code = if context { "context_length_exceeded" } else { "SECRET_PROVIDER_CODE" };
                        let body = json!({"error":{"message":"SECRET_PROVIDER_MESSAGE","code":code,"compaction_outcome":{"kind":"rejected","reason":"profile_changed"}}});
                        let response = (if context { 400 } else { 401 }, body);
                        next.reply.send(response).unwrap();
                    } else {
                        if let Some(release) = held_sse_release.take() {
                            let _ = release.send(());
                        }
                        next.reply.send((200, answer_with_usage("conversation continues", 10))).unwrap();
                        ordinary_resolved = true;
                    }
                }
                HeldFixtureEvent::Header(_) => {}
                HeldFixtureEvent::OriginalFinished => {
                    let identity = terminal_identity
                        .as_ref()
                        .expect("capture original receipt at first summary request");
                    assert!(
                        terminal_record_written(
                            &control,
                            identity,
                            "failed",
                        )
                        .await,
                        "exact original FINISH must preserve the case outcome and stage"
                    );
                    break;
                }
                HeldFixtureEvent::JobFinished(facts) => panic!(
                    "job-slot completion without the original terminal predicate is not acceptance: {facts:?}"
                ),
            }
        }
        if !ordinary_resolved {
            // The ordinary trigger request can still be pending after the original FINISH.
            let next = tokio::select! {
                next = incoming(&control, &mut receive) => Some(next),
                _ = settled(&control, &target) => None,
            };
            if let Some(next) = next {
                assert_ne!(next.body["tools"], json!([]), "finished original job cannot produce another summary request");
                if let Some(release) = held_sse_release.take() {
                    let _ = release.send(());
                }
                next.reply.send((200, answer_with_usage("conversation continues", 10))).unwrap();
            }
            ordinary_resolved = true;
        }
        assert!(ordinary_resolved, "ordinary trigger request replied or settled locally after original FINISH");
        settled(&control, &target).await;
        let page = request(&control, Command::Status(StatusArgs { thread_id: Some(target.clone()), all: true, limit: 200, ..Default::default() })).await;
        let list = request(&control, Command::CompactList(CompactListArgs { thread_id: Some(target.clone()), since: None, until: None, limit: 20 })).await;
        let details = request(&control, Command::ThreadGet(crate::protocol::ThreadGetArgs { include_execution: false,thread_id: Some(target.clone()), display: false, })).await;
        let scope = target.clone();
        let failure_slots = control.store.database.call(move |db| {
            let mut statement = db.prepare("SELECT key,value FROM app_meta WHERE key IN (?1,?2) ORDER BY key")?;
            let rows = statement.query_map(params![format!("compact.deterministic_range_failure.closed.{scope}"),format!("compact.deterministic_range_failure.active.{scope}")], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        }).await.unwrap();
        // On a mismatch, show the owner's compaction list, not private attempt JSON.
        let mismatch = (summary_posts != expected_summary_posts).then(|| list.to_string());
        control.shutdown().await.unwrap();
        drop(control);
        owner.shutdown().await.unwrap();
        server.abort();
        if let Some(list) = mismatch {
            assert_eq!(summary_posts, expected_summary_posts,
                "fixed original-source admission vector; compact list: {list}");
        }
        let expected = match case { "context" => "context_limit_terminal", "sse_terminal_responses" => "rejected_at_minimum", "sse_eof_responses" => "unclassified", _ => "provider_error" };
        let items = list["items"].as_array().unwrap();
        let original = terminal_identity.expect("capture original receipt at first summary request");
        let item = items.iter().find(|v| v["attempt_id"].as_str() == Some(original.attempt.as_str())).expect("the original FINISH must remain listed");
        assert_eq!(item["kind"], "automatic_reduction");
        let fact = &item["compaction_outcome"];
        assert_eq!(fact["outcome"]["kind"], "failed", "missing classified terminal public fact: {list:#}");
        assert_eq!(fact["outcome"]["reason"], expected);
        assert_eq!(fact["phase"], "closed_summary");
        assert_eq!(fact["outcome"]["origin"], if expected == "unclassified" { "protocol" } else { "provider_response" });
        // The written failure-memory slot follows the outcome's class.
        assert_eq!(failure_slots.len(), usize::from(!sse_eof), "{case}, {fact:#?}");
        if sse_terminal {
            assert_eq!(fact["outcome"]["http_status"], 200);
            assert_eq!(fact["outcome"]["provider_status"], 400);
            assert_eq!(fact["outcome"]["provider_status_source"], "stream_error_code");
        } else if sse_eof {
            assert!(fact["outcome"].get("http_status").is_none());
            assert!(fact["outcome"].get("provider_status").is_none());
            assert!(fact["outcome"].get("provider_status_source").is_none());
        } else {
            assert_eq!(fact["outcome"]["http_status"], if context { 400 } else { 401 });
        }
        assert!(fact.to_string().len() <= 1024);
        assert!(fact["outcome"].get("provider_code").is_none());
        assert!(fact["outcome"].get("message").is_none());
        assert_eq!(item["metrics"]["summary_usage"]["requests"], summary_posts);
        assert_eq!(item["metrics"]["model_requests"], summary_posts);
        assert_eq!(item["metrics"]["summary_usage"]["input_tokens"]["unknown_count"], summary_posts);
        assert_eq!(item["metrics"]["summary_usage"]["input_tokens"]["known_sum"], Value::Null);
        if context || sse_terminal {
            assert_eq!(fact["outcome"]["final_group_count"], 1);
            assert!(fact["outcome"]["final_source_nodes"].as_u64().is_some_and(|n| n > 0));
        }
        let status_item = page["items"].as_array().unwrap().iter().find(|v| v["id"] == item["attempt_id"]).unwrap();
        assert_eq!(status_item["compaction_outcome"], *fact);
        assert_eq!(details["last_compaction"]["bounded_candidate"]["compaction_outcome"], *fact);
        // The saved outcome is authoritative. The best-effort diagnostic queue
        // is checked separately with a single producer and a joined writer.
        for value in [&page, &list, &details] {
            let text = value.to_string();
            assert!(!text.contains("SECRET_PROVIDER_CODE"));
            assert!(!text.contains("SECRET_PROVIDER_MESSAGE"));
        }
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_canonical_guard_causes_share_one_public_projection_without_requests() {
    use crate::compaction::discard::{Outcome, RejectionReason as R};
    let root = tempfile::tempdir().unwrap();
    let (url, mut receive, _heads, server) = proxy().await;
    let owner = proactive_owner(root.path(), &url, "").await;
    let emitted = owner.diagnostics.observe_emitted();
    let control = Control::new(&owner, root.path().into());
    let target = thread(&control).await;
    let scope = target.clone();
    control.store.database.call(move |db| {
        db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('guard-run',?1,'completed','2026-11-01T00:00:00Z')", [&scope])?;
        db.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('guard-turn',?1,'guard-run','completed','2026-11-01T00:00:00Z')", [&scope])?;
        Ok(())
    }).await.unwrap();
    let reasons = [
        R::Cancelled,
        R::ThreadUnavailable,
        R::SelectionChanged,
        R::ProfileChanged,
        R::SummarySettingsChanged,
        R::EpochChanged,
        R::RunStarted,
        R::RunStopped,
        R::TurnStarted,
        R::TurnChanged,
        R::SourceChanged,
        R::SourcePruned,
    ];
    for (index, reason) in reasons.into_iter().enumerate() {
        let id = format!("guard-attempt-{index:02}");
        let automatic = Automatic {
            attempt: id.clone(),
            token: id.clone(),
            thread: target.clone(),
            turn: "guard-turn".into(),
        };
        let attempt = id.clone();
        control.store.database.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='guard-turn'),?1,'guard-turn',0,0,'fixture','fixture',0,'completed','{}','2026-11-01T00:00:00Z')", [&attempt])?;
            crate::compaction::attempt_begin_tx(
                &tx,
                &attempt,
                &attempt,
                REASON,
                crate::compaction::ABoundaryObservation::Observe,
                &json!({}),

            )?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        // Explicit owned-cause injection tests the common observation boundary;
        // real guard branch/precedence coverage lives in compaction guard tests.
        let mut error = ApiError::new(ErrorCode::InvalidState, "unchanged guard error");
        error.compaction_cause = Some(Box::new(Outcome::Rejected { reason }));
        let result = automatic
            .observed::<()>(&control, "closed_summary", async { Err(error.clone()) })
            .await
            .unwrap_err();
        assert_eq!(result, error);
        let page = request(
            &control,
            Command::Status(StatusArgs {
                thread_id: Some(target.clone()),
                all: true,
                limit: 200,
                ..Default::default()
            }),
        )
        .await;
        let list = request(
            &control,
            Command::CompactList(CompactListArgs {
                thread_id: Some(target.clone()),
                since: None,
                until: None,
                limit: 20,
            }),
        )
        .await;
        let details = request(
            &control,
            Command::ThreadGet(crate::protocol::ThreadGetArgs {
                include_execution: false,
                thread_id: Some(target.clone()),
                display: false,
            }),
        )
        .await;
        let item = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .unwrap();
        let fact = &item["compaction_outcome"];
        assert_eq!(fact["outcome"], json!({"kind":"rejected","reason":reason}));
        let listed = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["attempt_id"] == id)
            .unwrap();
        assert_eq!(listed["compaction_outcome"], *fact);
        // Equal timestamps are ordered by the fixed attempt IDs, newest first.
        assert_eq!(
            details["last_compaction"]["bounded_candidate"]["compaction_outcome"],
            *fact
        );
        assert!(fact.to_string().len() <= 1024);
    }
    let scope = target.clone();
    control
        .store
        .database
        .call(move |db| {
            assert_eq!(
                db.query_row(
                    "SELECT reasoning_epoch FROM thread WHERE id=?1",
                    [&scope],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM thread_path WHERE thread_id=?1",
                    [&scope],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                    crate::storage::key_range("compact.deterministic_range_failure"),
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        receive.try_recv().is_err(),
        "observation never starts a model request"
    );
    control.shutdown().await.unwrap();
    drop(control);
    owner.shutdown().await.unwrap();
    server.abort();
    let records: Vec<_> = emitted.try_iter().collect();
    let outcomes: Vec<_> = records
        .iter()
        .filter(|record| record["event"] == "compaction_outcome")
        .collect();
    assert_eq!(outcomes.len(), reasons.len());
    for (event, reason) in outcomes.iter().zip(reasons) {
        assert_eq!(
            event["compaction_outcome"]["outcome"],
            json!({"kind":"rejected","reason":reason})
        );
    }
    assert!(
        records
            .iter()
            .all(|record| record["event"] != "compaction_discard")
    );
}
