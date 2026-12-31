use super::*;
use crate::protocol::{
    Deliver, MessageAskArgs, MessageReplyArgs, MessageTarget, Origin, RunRetryArgs, RunStopTarget,
    ThreadDeleteArgs,
};
use futures_util::FutureExt;

async fn command(
    control: &Control,
    command: Command,
    origin: Option<Origin>,
) -> Result<Value, ApiError> {
    control
        .store
        .execute(
            Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                command,
            ),
            origin,
        )
        .await
        .map(|r| r.result)
}

async fn create(control: &Control) -> String {
    command(
        control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        }),
        None,
    )
    .await
    .unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .into()
}

async fn send(control: &Control, thread: &str) -> MessageAccepted {
    serde_json::from_value(
        command(
            control,
            Command::MessageSend(MessageSendArgs {
                thread_id: Some(thread.into()),
                text: "continue the work".into(),
                human: true,
                deliver: Deliver::Next,
                max_model_requests: None,
                resume_recovery: false,
                sender_label: None,
            }),
            None,
        )
        .await
        .unwrap(),
    )
    .unwrap()
}

fn origin(owner: &DataOwner, snapshot: &Snapshot) -> Origin {
    // Store receives the authenticated origin from the command boundary.
    Origin {
        instance_id: owner.instance_id.clone(),
        thread_id: snapshot.thread.clone(),
        run_id: snapshot.run.clone(),
        turn_id: snapshot.turn.clone(),
        execution_id: id(),
        token: id(),
    }
}

async fn ask(control: &Control, from: Origin, to: &str) -> MessageAccepted {
    serde_json::from_value(
        command(
            control,
            Command::MessageAsk(MessageAskArgs {
                thread_id: Some(to.into()),
                text: "check checkout shipping".into(),
                human: false,
                deliver: Deliver::Next,
                to: None,
                answer_schema: None,
                sender_label: None,
            }),
            Some(from),
        )
        .await
        .unwrap(),
    )
    .unwrap()
}

async fn details(control: &Control, message: &str) -> Value {
    command(
        control,
        Command::MessageGet(MessageTarget {
            message_id: message.into(),
            source_thread_id: None,
        }),
        None,
    )
    .await
    .unwrap()
}

async fn answer(control: &Control, from: Origin, message: &str) -> Result<Value, ApiError> {
    command(
        control,
        Command::MessageReply(MessageReplyArgs::Text {
            message_id: message.into(),
            text: "shipping is per order".into(),
            sender_label: None,
        }),
        Some(from),
    )
    .await
}

async fn agent_fixture() -> (tempfile::TempDir, DataOwner, Arc<Control>) {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    // Drive the production handler-to-store boundaries directly, without a process.
    std::fs::write(&config, "default_connection='agent'\n[connections.agent]\nkind='agent'\nhandler.command=['unused-handler']\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    (root, owner, control)
}

async fn start(control: &Arc<Control>, snapshot: &Snapshot) -> String {
    let mut prepared = control
        .attachments
        .prepare_at_revision(
            &snapshot.thread,
            CancellationToken::new(),
            false,
            snapshot.selection,
        )
        .await
        .unwrap();
    if snapshot.agent_input.is_some() {
        super::super::delegated::grant_attachments(&mut prepared);
    } else {
        super::super::request::prepare_request(snapshot, None, &mut prepared, None, None).unwrap();
    }
    let prepared = Arc::new(prepared);
    let attempt = id();
    assert!(
        admit_attempt(control, snapshot, &attempt, prepared, 0, 0)
            .await
            .unwrap()
    );
    attempt
}

async fn step(control: &Control, snapshot: &Snapshot, attempt: &str) {
    assert!(adoption::settle_delegated_step(control, snapshot, attempt, adoption::DelegatedStep {
        items: vec![json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Checking shipping"}]})],
        results: Vec::new(), approvals: Default::default(), positioned: false, attachments: None,
    }).await.unwrap().is_some());
}

async fn finish(control: &Control, snapshot: &Snapshot, attempt: &str) {
    assert!(
        adoption::finish_delegated_steps(
            control,
            snapshot,
            attempt,
            adoption::DelegatedFinish {
                operation: id(),
                reported_selection: None
            },
            json!({"output": []}),
            None,
            None
        )
        .await
        .unwrap()
    );
}

async fn complete_history_gc(control: &Control, job: &str) -> bool {
    for _ in 0..64 {
        if control.gc.history_step(job).await.unwrap().complete {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn cancelled_ask_is_not_delivered_as_reply_expected_after_retry() {
    for collect_before_retry in [true, false] {
        let (_root, owner, control) = agent_fixture().await;
        let sender = send(&control, &create(&control).await).await;
        let sender_turn = ready(&control, &sender).await;
        let sender_attempt = start(&control, &sender_turn).await;
        let recipient = send(&control, &create(&control).await).await;
        let recipient_turn = ready(&control, &recipient).await;
        enter_synthetic_recovery_wait(&control, &recipient, &recipient_turn).await;
        let held = ask(&control, origin(&owner, &sender_turn), &recipient.thread_id).await;
        let message = &held.message_id;
        assert_eq!(
            details(&control, message).await["context"]["hold_reason"],
            "recovery_wait"
        );
        step(&control, &sender_turn, &sender_attempt).await;
        finish(&control, &sender_turn, &sender_attempt).await;
        assert!(matches!(
            next(&control, &sender_turn.thread, &sender_turn.run)
                .await
                .unwrap(),
            Next::Done
        ));
        command(
            &control,
            Command::ThreadDelete(ThreadDeleteArgs {
                thread_id: sender.thread_id,
                descendants: false,
                preview_marker: None,
            }),
            None,
        )
        .await
        .unwrap();
        if collect_before_retry {
            let job = control.gc.start_history().await.unwrap().unwrap();
            assert!(complete_history_gc(&control, &job).await);
            assert_eq!(
                details(&control, message).await["reply"]["cancel_reason"],
                "sender_deleted"
            );
        }
        command(
            &control,
            Command::RunRetry(RunRetryArgs::exact(recipient_turn.run.clone())),
            None,
        )
        .await
        .unwrap();
        let retried = ready(&control, &recipient).await;
        assert_eq!(
            details(&control, message).await["delivery_status"],
            "cancelled"
        );
        assert_eq!(
            details(&control, message).await["reply"]["cancel_reason"],
            "sender_deleted"
        );
        let prompt = retried
            .agent_input
            .as_ref()
            .unwrap()
            .granted
            .items
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let attempt = start(&control, &retried).await;
        step(&control, &retried, &attempt).await;
        let reply = answer(&control, origin(&owner, &retried), message).await;
        close(control, owner).await;
        assert!(
            !prompt.contains("check checkout shipping"),
            "withdrawn body leaked into Retry"
        );
        assert!(!prompt.contains(&format!("message reply --message {message}")));
        assert!(reply.is_err());
    }
}

#[tokio::test]
async fn deleted_asker_after_handoff_does_not_leave_reply_work() {
    for boundary in [
        "join",
        "stop-then-run",
        "stop-then-gc",
        "stop-after-gc",
        "carry",
    ] {
        let (_root, owner, control) = agent_fixture().await;
        let sender = ready(&control, &send(&control, &create(&control).await).await).await;
        let sender_attempt = start(&control, &sender).await;
        let receiver = ready(&control, &send(&control, &create(&control).await).await).await;
        let _receiver_attempt = start(&control, &receiver).await;
        let ask = ask(&control, origin(&owner, &sender), &receiver.thread).await;
        let assignment =
            adoption::assign_mid_turn_input(&control, &receiver, vec![ask.message_id.clone()])
                .await
                .unwrap()
                .unwrap();
        let [(receipt, node)] = assignment.as_slice() else {
            panic!("expected one handoff")
        };
        finish(&control, &sender, &sender_attempt).await;
        assert!(matches!(
            next(&control, &sender.thread, &sender.run).await.unwrap(),
            Next::Done
        ));
        command(
            &control,
            Command::ThreadDelete(ThreadDeleteArgs {
                thread_id: sender.thread.clone(),
                descendants: false,
                preview_marker: None,
            }),
            None,
        )
        .await
        .unwrap();
        let wait = control
            .waits
            .keyed
            .subscribe([crate::control::wait::wakes::Key::Reply(node.clone())]);
        if boundary == "join" {
            assert_eq!(
                adoption::admit_mid_turn_input(&control, &receiver, receipt, node)
                    .await
                    .unwrap(),
                Some(true)
            );
            let saved = details(&control, node).await;
            assert_eq!(saved["delivery_status"], "applied");
            assert_eq!(saved["expect_reply"], true);
        } else if boundary == "carry" {
            let interrupt = crate::control::turn_interrupt::admit_locked(
                &control,
                &receiver.thread,
                &receiver.turn,
                None,
            )
            .await
            .unwrap();
            assert_eq!(interrupt["requested"], true);
            crate::control::turn_interrupt::acknowledge(&control, &receiver.thread, &receiver.run)
                .await
                .unwrap();
            assert!(
                matches!(
                    next(&control, &receiver.thread, &receiver.run)
                        .await
                        .unwrap(),
                    Next::Done
                ),
                "the deleted ask must not start a replacement Turn"
            );
        } else {
            if boundary == "stop-after-gc" {
                let job = control.gc.start_history().await.unwrap().unwrap();
                assert!(complete_history_gc(&control, &job).await);
                let saved = details(&control, node).await;
                assert_eq!(saved["delivery_status"], "accepted");
                assert_eq!(saved["reply"]["cancel_reason"], "sender_deleted");
            }
            command(
                &control,
                Command::RunStop(RunStopTarget::exact(receiver.run.clone())),
                None,
            )
            .await
            .unwrap();
            assert!(stop_without_driver(&control, &receiver.run).await);
            let returned = details(&control, node).await;
            if boundary == "stop-after-gc" {
                assert_eq!(returned["delivery_status"], "cancelled");
            } else {
                assert_eq!(returned["delivery_status"], "held");
                assert_eq!(returned["reply"]["state"], "pending");
                assert!(wait.notify.notified().now_or_never().is_none());
            }
            if boundary == "stop-then-gc" {
                let job = control.gc.start_history().await.unwrap().unwrap();
                assert!(complete_history_gc(&control, &job).await);
                assert_eq!(
                    details(&control, node).await["delivery_status"],
                    "cancelled"
                );
            }
            let replacement = ready(&control, &send(&control, &receiver.thread).await).await;
            assert!(
                !replacement
                    .agent_input
                    .as_ref()
                    .unwrap()
                    .granted
                    .items
                    .iter()
                    .any(|item| item.to_string().contains("check checkout shipping")),
                "{boundary}"
            );
        }
        let saved = details(&control, node).await;
        if boundary != "join" {
            assert_eq!(saved["delivery_status"], "cancelled", "{boundary}");
        }
        assert_eq!(
            saved["reply"]["cancel_reason"], "sender_deleted",
            "{boundary}"
        );
        assert!(
            wait.notify.notified().now_or_never().is_some(),
            "reply waiter did not wake: {boundary}"
        );
        let thread = receiver.thread.clone();
        let input = control
            .store
            .database
            .call(move |db| {
                let replay = crate::control::replay::load_uncached(db, &thread, None, 0)?;
                Ok(replay.items().cloned().collect::<Vec<_>>())
            })
            .await
            .unwrap();
        let input = serde_json::to_string(&input).unwrap();
        assert_eq!(
            input.contains("check checkout shipping"),
            boundary == "join",
            "{boundary}"
        );
        assert!(!input.contains(&format!("message reply --message {node}")));
        close(control, owner).await;
    }
}

async fn idle_attachment(
    control: &Control,
    owner: &DataOwner,
    root: &std::path::Path,
    receiver: &str,
) -> Value {
    use crate::attachments::{AttachmentInput, AttachmentService};
    use crate::protocol::{AttachmentAddArgs, AttachmentKind};
    let path = root.join("idle.txt");
    std::fs::write(&path, b"synthetic attachment").unwrap();
    let services = AttachmentService::new(
        control.store.database.clone(),
        &control.store.config,
        root.into(),
        owner.instance_id.clone(),
    );
    let plan = services
        .plan_explicit_add(
            receiver,
            vec![AttachmentInput {
                path: path.clone(),
                kind: AttachmentKind::File,
            }],
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    control
        .store
        .execute_with_plan(
            Request::new(
                owner.operation_epoch.mint(),
                Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some(receiver.into()),
                    paths: vec![path.to_str().unwrap().into()],
                    kind: AttachmentKind::File,
                }),
            ),
            None,
            plan,
        )
        .await
        .unwrap()
        .result
}

#[tokio::test]
async fn idle_attachment_waits_for_the_run_that_admits_the_older_ask() {
    let (root, owner, control) = agent_fixture().await;
    let receiver = create(&control).await;
    let request = id();
    let (thread, message) = (receiver.clone(), request.clone());
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user',?2,?3)", params![message,now(),json!({"role":"user","content":[{"type":"input_text","text":"older request"}]}).to_string()])?;
        tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json) VALUES(?1,?1,'{\"kind\":\"human\"}',?2,?1,'accepted','unadmitted',?3,'{\"expect_reply\":true,\"reply\":{\"state\":\"pending\"}}')", params![message,thread,now()])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let added = idle_attachment(&control, &owner, root.path(), &receiver).await;
    assert_eq!(added[0]["delivery_status"], "accepted");
    let source = added[0]["source_node_id"].as_str().unwrap();
    let before = details(&control, &request).await;
    assert_eq!(before["delivery_status"], "accepted");
    let accepted = send(&control, &receiver).await;
    let (earlier, assigned_run, assigned_turn) = (
        request.clone(),
        accepted.run_id.clone().unwrap(),
        accepted.turn_id.clone().unwrap(),
    );
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE receipt SET run_id=?2,turn_id=?3 WHERE id=?1",
                params![earlier, assigned_run, assigned_turn],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let run = ready(&control, &accepted).await;
    let history = command(
        &control,
        Command::HistoryWindow(
            serde_json::from_value(json!({
                "thread_id":receiver,"node_id":source,"items":true,"before":16,"after":0
            }))
            .unwrap(),
        ),
        None,
    )
    .await
    .unwrap();
    let sequence: Vec<_> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["node_id"].as_str())
        .filter(|node| *node == request || *node == source)
        .collect();
    assert_eq!(sequence, [request.as_str(), source]);
    let attempt = start(&control, &run).await;
    step(&control, &run, &attempt).await;
    assert_eq!(
        details(&control, &request).await["delivery_status"],
        "applied"
    );
    command(
        &control,
        Command::RunStop(RunStopTarget::exact(run.run.clone())),
        None,
    )
    .await
    .unwrap();
    assert!(stop_without_driver(&control, &run.run).await);
    assert_eq!(
        details(&control, &request).await["reply"]["state"],
        "ignored"
    );
    close(control, owner).await;
}

#[tokio::test]
async fn idle_attachment_skips_an_open_ask_whose_sender_was_deleted() {
    let (root, owner, control) = agent_fixture().await;
    let sender = create(&control).await;
    let live_sender = create(&control).await;
    let receiver = create(&control).await;
    let candidates = [(id(), "accepted"), (id(), "held"), (id(), "applied")];
    let live_question = id();
    let question = live_question.clone();
    let stored = candidates.clone();
    let (s, r) = (sender.clone(), receiver.clone());
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        // The attachment merges the accepted prefix and then staged named questions.
        let at = now();
        for (m, state, sender) in stored.into_iter().map(|(m, state)| (m, state, s.as_str())).chain([(question, "applied", live_sender.as_str())]) {
            let mut request = json!({"expect_reply":true,"reply":{"state":"pending"}});
            if state == "applied" {
                request["to_human"] = json!(1);
                request["ask_name"] = json!("reviewer");
            }
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user',?2,'{}')", params![m, at])?;
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json) VALUES(?1,?1,?2,?3,?1,?4,'unadmitted',?5,?6)", params![m,json!({"kind":"model","thread_id":sender}).to_string(),r,state,at,request.to_string()])?;
        }
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            thread_id: sender,
            descendants: false,
            preview_marker: None,
        }),
        None,
    )
    .await
    .unwrap();

    let added = idle_attachment(&control, &owner, root.path(), &receiver).await;
    assert_eq!(added[0]["delivery_status"], "applied");
    let source = added[0]["source_node_id"].as_str().unwrap();
    let history = command(
        &control,
        Command::HistoryWindow(
            serde_json::from_value(json!({
                "thread_id": receiver, "node_id":source, "before":16, "after":0, "items":true
            }))
            .unwrap(),
        ),
        None,
    )
    .await
    .unwrap();
    let history = history["items"].as_array().unwrap();
    let admitted: Vec<_> = history
        .iter()
        .filter_map(|row| row["node_id"].as_str())
        .filter(|node| *node == live_question || *node == source)
        .collect();
    assert_eq!(admitted, [live_question.as_str(), source]);
    for (ask, expected) in &candidates {
        assert!(!history.iter().any(|row| row["node_id"] == ask.as_str()));
        let before = details(&control, ask).await;
        assert_eq!(before["delivery_status"], *expected);
        assert_eq!(before["reply"]["state"], "pending");
    }
    let job = control.gc.start_history().await.unwrap().unwrap();
    assert!(complete_history_gc(&control, &job).await);
    for (ask, _) in &candidates {
        let after = details(&control, ask).await;
        assert_eq!(after["delivery_status"], "cancelled");
        assert_eq!(after["reply"]["cancel_reason"], "sender_deleted");
    }
    close(control, owner).await;
}

async fn sweep(control: &Control) {
    // The same committed sweep unit run by the maintenance loop on driver retirement.
    control
        .store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            crate::control::reply::terminal_batch_tx(&tx, None, &now())?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn recovered_ask_is_replyable_while_replacement_run_is_working() {
    let (_root, owner, control) = agent_fixture().await;
    let sender = send(&control, &create(&control).await).await;
    let sender_turn = ready(&control, &sender).await;
    let _sender_attempt = start(&control, &sender_turn).await;
    let recipient = send(&control, &create(&control).await).await;
    let recipient_turn = ready(&control, &recipient).await;
    enter_synthetic_recovery_wait(&control, &recipient, &recipient_turn).await;
    let held = ask(&control, origin(&owner, &sender_turn), &recipient.thread_id).await;
    let message = &held.message_id;
    assert_eq!(held.run_id.as_deref(), Some(recipient_turn.run.as_str()));
    assert_eq!(
        details(&control, message).await["context"]["hold_reason"],
        "recovery_wait"
    );
    command(
        &control,
        Command::RunStop(RunStopTarget::exact(recipient_turn.run.clone())),
        None,
    )
    .await
    .unwrap();
    assert!(stop_without_driver(&control, &recipient_turn.run).await);
    assert_eq!(
        details(&control, message).await["reply"]["state"],
        "pending"
    );
    let replacement = send(&control, &recipient.thread_id).await;
    let replacement = ready(&control, &replacement).await;
    assert_ne!(replacement.run, recipient_turn.run);
    let _attempt = start(&control, &replacement).await;
    let before = details(&control, message).await;
    assert_eq!(before["delivery_status"], "applied");
    assert_eq!(before["reply"]["state"], "pending");
    let unrelated = ready(&control, &send(&control, &create(&control).await).await).await;
    let slot = control
        .live
        .register_live_run_driver(&control.store.database, &unrelated.thread, &control.stop)
        .await
        .unwrap()
        .unwrap();
    let unrelated_attempt = start(&control, &unrelated).await;
    step(&control, &unrelated, &unrelated_attempt).await;
    finish(&control, &unrelated, &unrelated_attempt).await;
    assert!(matches!(
        next(&control, &unrelated.thread, &unrelated.run)
            .await
            .unwrap(),
        Next::Done
    ));
    control.retire_driver(unrelated.thread, slot).await;
    sweep(&control).await;
    let after = details(&control, message).await;
    let reply = answer(&control, origin(&owner, &replacement), message).await;
    close(control, owner).await;
    assert!(
        reply.is_ok(),
        "reply during live replacement Run {} failed: {reply:?}; duty state after sweep: {}; original assignment: {}",
        replacement.run,
        after["reply"]["state"],
        before["run_id"]
    );
}

#[tokio::test]
async fn mid_turn_answer_settles_reopened_duty_at_run_completion() {
    answer_survives_cancel_and_settles_duty(false).await;
}

#[tokio::test]
async fn stopped_thread_retains_held_answer_on_cancel() {
    answer_survives_cancel_and_settles_duty(true).await;
}

async fn answer_survives_cancel_and_settles_duty(stop: bool) {
    use crate::protocol::MessageCancelOutcome::{AlreadyAdmitted, AlreadyAnswered, Cancelled};
    let (_root, owner, control) = agent_fixture().await;
    let requester = send(&control, &create(&control).await).await;
    let d = ready(&control, &requester).await;
    let _d_attempt = start(&control, &d).await;
    let owed = ask(&control, origin(&owner, &d), &create(&control).await).await;
    let b = ready(&control, &owed).await;
    let b_attempt = start(&control, &b).await;
    step(&control, &b, &b_attempt).await;
    let question = ask(&control, origin(&owner, &b), &create(&control).await).await;
    let c = ready(&control, &question).await;
    let c_attempt = start(&control, &c).await;
    step(&control, &c, &c_attempt).await;
    finish(&control, &b, &b_attempt).await;
    assert!(matches!(
        next(&control, &b.thread, &b.run).await.unwrap(),
        Next::Done
    ));
    assert_eq!(
        details(&control, &owed.message_id).await["reply"]["state"],
        "awaiting_own_ask"
    );
    let resumed = ready(&control, &send(&control, &b.thread).await).await;
    let attempt = start(&control, &resumed).await;
    let delivered = answer(&control, origin(&owner, &c), &question.message_id)
        .await
        .unwrap();
    assert_eq!(delivered["delivery"]["delivery_status"], "held");
    let response = delivered["message_id"].as_str().unwrap();
    if stop {
        command(
            &control,
            Command::RunStop(RunStopTarget::exact(resumed.run.clone())),
            None,
        )
        .await
        .unwrap();
        assert!(stop_without_driver(&control, &resumed.run).await);
        assert_eq!(details(&control, response).await["delivery_status"], "held");
    }
    let ordinary = if stop {
        None
    } else {
        Some(send(&control, &b.thread).await)
    };
    let mut ids = vec![response.into()];
    ids.extend(ordinary.map(|message| message.message_id));
    let cancelled = cancel(&control, ids, origin(&owner, &c)).await;
    assert_eq!(cancelled.items[0].outcome, AlreadyAnswered);
    assert!(cancelled.items[0].archive_draft_id.is_none());
    if !stop {
        assert_eq!(cancelled.items[1].outcome, Cancelled);
        assert!(cancelled.items[1].archive_draft_id.is_some());
    }
    if stop {
        let replacement = ready(&control, &send(&control, &b.thread).await).await;
        assert_ne!(replacement.run, resumed.run);
        assert_eq!(
            details(&control, response).await["delivery_status"],
            "applied"
        );
        close(control, owner).await;
        return;
    }
    let assigned = adoption::assign_mid_turn_input(&control, &resumed, vec![response.into()])
        .await
        .unwrap()
        .unwrap();
    let [(receipt, node)] = assigned.as_slice() else {
        panic!("expected exactly the offered reply: {assigned:?}")
    };
    assert_eq!(
        adoption::admit_mid_turn_input(&control, &resumed, receipt, node)
            .await
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        details(&control, response).await["delivery_status"],
        "applied"
    );
    assert_eq!(
        cancel(&control, vec![response.into()], origin(&owner, &c))
            .await
            .items[0]
            .outcome,
        AlreadyAdmitted
    );
    finish(&control, &resumed, &attempt).await;
    assert!(matches!(
        next(&control, &resumed.thread, &resumed.run).await.unwrap(),
        Next::Done
    ));
    let duty = details(&control, &owed.message_id).await;
    close(control, owner).await;
    assert_eq!(
        duty["reply"]["state"], "ignored",
        "B finished after admitting C's answer, with no work left; D's duty is {}",
        duty["reply"]
    );
}

async fn cancel(
    control: &Control,
    ids: Vec<String>,
    actor: Origin,
) -> crate::protocol::MessageCancelResult {
    serde_json::from_value(
        command(
            control,
            Command::MessageCancel(crate::protocol::MessageCancelArgs { message_ids: ids }),
            Some(actor),
        )
        .await
        .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn a_second_dutys_reminder_keeps_the_first_open_until_run_end() {
    let (_root, owner, control) = agent_fixture().await;
    let sender = ready(&control, &send(&control, &create(&control).await).await).await;
    let _sender_attempt = start(&control, &sender).await;
    let first = ask(&control, origin(&owner, &sender), &create(&control).await).await;
    let recipient = ready(&control, &first).await;
    let attempt = start(&control, &recipient).await;
    step(&control, &recipient, &attempt).await;
    finish(&control, &recipient, &attempt).await;

    let Next::Ready(reminder) = next(&control, &recipient.thread, &recipient.run)
        .await
        .unwrap()
    else {
        panic!("the first duty should get a reminder");
    };
    let attempt = start(&control, &reminder).await;
    step(&control, &reminder, &attempt).await;
    let second = ask(&control, origin(&owner, &sender), &recipient.thread).await;
    let assigned =
        adoption::assign_mid_turn_input(&control, &reminder, vec![second.message_id.clone()])
            .await
            .unwrap()
            .unwrap();
    let [(receipt, node)] = assigned.as_slice() else {
        panic!("expected only the second request");
    };
    assert_eq!(
        adoption::admit_mid_turn_input(&control, &reminder, receipt, node)
            .await
            .unwrap(),
        Some(true)
    );
    finish(&control, &reminder, &attempt).await;

    let Next::Ready(last_reminder) = next(&control, &recipient.thread, &recipient.run)
        .await
        .unwrap()
    else {
        panic!("the second duty should get a reminder in the same Run");
    };
    for request in [&first, &second] {
        assert_eq!(
            details(&control, &request.message_id).await["reply"]["state"],
            "pending"
        );
    }
    let attempt = start(&control, &last_reminder).await;
    step(&control, &last_reminder, &attempt).await;
    finish(&control, &last_reminder, &attempt).await;
    assert!(matches!(
        next(&control, &recipient.thread, &recipient.run)
            .await
            .unwrap(),
        Next::Done
    ));
    for request in [&first, &second] {
        assert_eq!(
            details(&control, &request.message_id).await["reply"]["state"],
            "ignored"
        );
    }
    close(control, owner).await;
}

#[tokio::test]
async fn first_refused_request_wakes_the_idle_asker_once() {
    first_refusal_notifies_asker(true).await;
}

#[tokio::test]
async fn first_refused_request_joins_the_live_askers_next_request() {
    first_refusal_notifies_asker(false).await;
}

async fn first_refusal_notifies_asker(idle: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (_root, owner, control, initial) =
        fixture_with_config(&url, "response_max_retries=0\n").await;
    let asker = ready(&control, &initial).await;
    let attempt = start(&control, &asker).await;
    let recipient = create(&control).await;
    let request = ask(&control, origin(&owner, &asker), &recipient).await;
    let recipient_run = request.run_id.as_deref().unwrap();
    let slot = control
        .live
        .register_or_nudge_driver(&asker.thread, asker.run.clone(), &control.stop)
        .await
        .unwrap();
    if idle {
        finish(&control, &asker, &attempt).await;
        assert!(matches!(
            next(&control, &asker.thread, &asker.run).await.unwrap(),
            Next::Done
        ));
    }
    Box::pin(drive_notice_attempt(
        &control,
        &listener,
        &recipient,
        recipient_run,
        false,
        (AttemptEnding::Park, false),
    ))
    .await;
    assert_notice_parked(&control, recipient_run).await;
    let receipt = details(&control, &request.message_id).await;
    assert_eq!(receipt["delivery_status"], "accepted");
    assert_eq!(receipt["reply"]["state"], "pending");
    let status = command(
        &control,
        Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some(asker.thread.clone()),
            display: false,
            include_execution: false,
        }),
        None,
    )
    .await
    .unwrap();
    let run = status["run_id"]
        .as_str()
        .expect("first refusal must notify the asker");
    assert_eq!(run != asker.run, idle);
    if !idle {
        finish(&control, &asker, &attempt).await;
    }
    control
        .live
        .remove_driver_if_current(&asker.thread, &slot.id)
        .await;
    Box::pin(drive_notice_attempt(
        &control,
        &listener,
        &asker.thread,
        run,
        false,
        (
            AttemptEnding::CompleteWithNotice(&request.message_id),
            false,
        ),
    ))
    .await;
    let notices = recovery_notices(&control, &asker.thread, recipient_run).await;
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].1["change"]["message_ids"],
        json!([request.message_id])
    );
    recovery_notice_descriptor(&control, &asker.thread, &recipient).await;
    close(control, owner).await;
}

#[tokio::test]
async fn manual_recovery_wakes_idle_asker_and_retry_delivers_reply() {
    recovery_notice_witness(NoticeCase::Reply).await;
}

#[tokio::test]
async fn preparation_failure_parks_and_retry_admits_pending_notice() {
    recovery_notice_witness(NoticeCase::Preparation).await;
}

#[tokio::test]
async fn failure_after_notice_link_settles_delivery() {
    recovery_notice_witness(NoticeCase::FailAfterLink).await;
    recovery_notice_witness(NoticeCase::FailAfterTool).await;
}

#[tokio::test]
async fn delegated_failure_after_notice_admission_settles_delivery() {
    recovery_notice_witness(NoticeCase::Delegated).await;
}

#[tokio::test]
async fn additional_driving_input_preserves_recovery_wait() {
    recovery_notice_witness(NoticeCase::Message).await;
    recovery_notice_witness(NoticeCase::ShellEnd).await;
}

#[tokio::test]
async fn automatically_resumable_park_does_not_wake_asker() {
    recovery_notice_witness(NoticeCase::AutoResume).await;
    recovery_notice_witness(NoticeCase::ManualResume).await;
}

#[tokio::test]
async fn unadmitted_recovery_notice_survives_owner_restart() {
    recovery_notice_witness(NoticeCase::Restart).await;
}

#[tokio::test]
async fn interrupted_preparation_still_parks_without_notifying_the_asker() {
    recovery_notice_witness(NoticeCase::InterruptedPreparation).await;
}

#[tokio::test]
async fn carried_message_keeps_recovery_notice_turn_retryable() {
    recovery_notice_witness(NoticeCase::Carried).await;
}

#[tokio::test]
async fn refused_wake_notice_reaches_next_delegated_grant() {
    for arrives_before in [true, false] {
        crate::test_watchdog::watchdog(
            "real recovery notice wake refusal",
            Box::pin(real_wake_notice_witness(arrives_before)),
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn exhausted_automatic_resume_notifies_asker_once() {
    recovery_notice_witness(NoticeCase::AutoResumeRemaining).await;
}

#[tokio::test]
async fn late_accepted_message_parks_and_is_admitted_on_retry() {
    recovery_notice_witness(NoticeCase::LateMessage).await;
}

#[tokio::test]
async fn prepared_but_unattempted_notice_waits_across_restart() {
    recovery_notice_witness(NoticeCase::RestartPrepared).await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeCase {
    Reply,
    Preparation,
    InterruptedPreparation,
    FailAfterLink,
    FailAfterTool,
    Delegated,
    Message,
    ShellEnd,
    AutoResume,
    ManualResume,
    Restart,
    RestartPrepared,
    LateMessage,
    Carried,
    AutoResumeRemaining,
}

async fn recovery_notice_witness(case: NoticeCase) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let extra = match case {
        NoticeCase::ManualResume => "[recovery]\nauto_retry_usage_limit=false\n".into(),
        _ if case == NoticeCase::Delegated => {
            let argv = [
                std::env::current_exe()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                "--exact".into(),
                "control::agent_handlers::tests::idle_pull_child".into(),
            ];
            format!(
                "[connections.notice_agent]\nkind='agent'\nhandler.command={}\n",
                serde_json::to_string(&argv).unwrap()
            )
        }
        _ => "response_max_retries=0\n".into(),
    };
    let (root, owner, control, initial) = fixture_with_config(&url, &extra).await;
    let initial = if case == NoticeCase::Delegated {
        let result = command(
            &control,
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: Some("notice_agent".into()),
                cwd: None,
                model: Some("fixture".into()),
                effort: None,
                parent_thread_id: None,
            }),
            None,
        )
        .await
        .unwrap();
        send(&control, result["thread_id"].as_str().unwrap()).await
    } else {
        initial
    };
    let asker = ready(&control, &initial).await;
    let asker_attempt = start(&control, &asker).await;
    let recipient = create(&control).await;
    let request = ask(&control, origin(&owner, &asker), &recipient).await;
    let second = if case == NoticeCase::Reply {
        Some(ask(&control, origin(&owner, &asker), &recipient).await)
    } else {
        None
    };
    let parked = ready(&control, &request).await;
    let attempt = start(&control, &parked).await;
    step(&control, &parked, &attempt).await;
    let carried = if case == NoticeCase::Carried {
        let input = send(&control, &asker.thread).await;
        assert_eq!(input.turn_id.as_deref(), Some(asker.turn.as_str()));
        let interrupted = crate::control::turn_interrupt::admit_locked(
            &control,
            &asker.thread,
            &asker.turn,
            None,
        )
        .await
        .unwrap();
        assert_eq!(interrupted["requested"], true);
        crate::control::turn_interrupt::acknowledge(&control, &asker.thread, &asker.run)
            .await
            .unwrap();
        Some(input)
    } else {
        finish(&control, &asker, &asker_attempt).await;
        None
    };
    // Retain the retiring driver slot so the notice's next boundary is under
    // test control. The real post-commit nudge is still required.
    let retiring = control
        .live
        .register_or_nudge_driver(&asker.thread, asker.run.clone(), &control.stop)
        .await
        .unwrap();
    if carried.is_none() {
        assert!(matches!(
            next(&control, &asker.thread, &asker.run).await.unwrap(),
            Next::Done
        ));
    }
    let mut failure = ApiError::new(ErrorCode::IoFailed, "fixture failure");
    if matches!(
        case,
        NoticeCase::AutoResume | NoticeCase::ManualResume | NoticeCase::AutoResumeRemaining
    ) {
        failure = failure.details(
            json!({"usage_limit":{"kind":"usage_limit_reached","resets_at":2_000_000_000}}),
        );
    }
    if case == NoticeCase::InterruptedPreparation {
        let recipient_driver = control
            .live
            .register_or_nudge_driver(&parked.thread, parked.run.clone(), &control.stop)
            .await
            .unwrap();
        let interrupted = control.interrupt_turn(parked.turn.clone()).await.unwrap();
        assert_eq!(interrupted["requested"], true);
        assert_eq!(
            details(&control, &request.message_id).await["reply"]["state"],
            "pending"
        );
        recover_preparation(&control, parked.thread.clone(), parked.run.clone(), failure)
            .await
            .unwrap();
        assert_notice_parked(&control, &parked.run).await;
        let asker_state = command(
            &control,
            Command::ThreadGet(crate::protocol::ThreadGetArgs {
                thread_id: Some(asker.thread.clone()),
                display: false,
                include_execution: false,
            }),
            None,
        )
        .await
        .unwrap();
        assert!(asker_state["run_id"].is_null());
        assert!(
            recovery_notices(&control, &asker.thread, &parked.run)
                .await
                .is_empty()
        );
        control
            .live
            .remove_driver_if_current(&parked.thread, &recipient_driver.id)
            .await;
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        return;
    }
    recover(&control, &parked, failure.clone(), None)
        .await
        .unwrap();
    let read = |command| self::command(&control, command, None);
    let status = read(Command::ThreadGet(crate::protocol::ThreadGetArgs {
        thread_id: Some(asker.thread.clone()),
        display: false,
        include_execution: false,
    }))
    .await
    .unwrap();
    if case == NoticeCase::AutoResumeRemaining {
        use crate::control::usage_limit_retry::{Step, drive};
        assert!(status["run_id"].is_null());
        // One more than a single recovery admission batch.
        for index in 0..129 {
            let held = command(
                &control,
                Command::MessageSend(MessageSendArgs {
                    thread_id: Some(recipient.clone()),
                    text: format!("held input {index}"),
                    human: false,
                    deliver: Deliver::Next,
                    max_model_requests: None,
                    resume_recovery: false,
                    sender_label: None,
                }),
                None,
            )
            .await
            .unwrap();
            assert_eq!(held["delivery_status"], "held");
        }
        let at = chrono::DateTime::from_timestamp(2_000_000_000, 0).unwrap();
        assert!(
            matches!(drive(&control, move || at).await.unwrap(), Step::Admitted(thread, _) if thread == recipient)
        );
        assert_notice_parked(&control, &parked.run).await;
        let status = read(Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some(asker.thread.clone()),
            display: false,
            include_execution: false,
        }))
        .await
        .unwrap();
        let run = status["run_id"]
            .as_str()
            .expect("manual wait must wake the asker");
        crate::test_watchdog::watchdog(
            "manual recovery notice wakes asker",
            retiring.nudge.notified(),
        )
        .await
        .unwrap();
        assert!(matches!(
            next(&control, &asker.thread, run).await.unwrap(),
            Next::Ready(_)
        ));
        let notices = recovery_notices(&control, &asker.thread, &parked.run).await;
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].1["change"]["generation"], parked.generation + 1);
        assert_eq!(notices[0].1["at"], at.to_rfc3339());
        assert_eq!(
            notices[0].1["change"]["message_ids"],
            json!([request.message_id])
        );
        assert!(matches!(
            drive(&control, move || at).await.unwrap(),
            Step::Waiting(None)
        ));
        assert_eq!(
            recovery_notices(&control, &asker.thread, &parked.run).await,
            notices
        );
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        return;
    }
    if case == NoticeCase::Carried {
        assert_eq!(status["run_id"], asker.run);
        let Next::Ready(successor) = next(&control, &asker.thread, &asker.run).await.unwrap()
        else {
            panic!("carried input did not open a successor");
        };
        assert_ne!(successor.turn, asker.turn);
        let receipt = details(&control, &carried.unwrap().message_id).await;
        assert_eq!(receipt["turn_id"], asker.turn);
        assert_eq!(receipt["delivery_status"], "applied");
        assert_eq!(
            recovery_notices(&control, &asker.thread, &parked.run)
                .await
                .len(),
            1
        );
        assert_eq!(
            recover(&control, &successor, failure, None).await.unwrap(),
            RecoveryDisposition::Parked
        );
        assert_notice_parked(&control, &asker.run).await;
        read(Command::RunRetry(RunRetryArgs::exact(asker.run.clone())))
            .await
            .unwrap();
        let Next::Ready(retried) = next(&control, &asker.thread, &asker.run).await.unwrap() else {
            panic!("carried input must be retryable");
        };
        assert_eq!(retried.turn, successor.turn);
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        return;
    }
    if case == NoticeCase::AutoResume {
        assert!(status["run_id"].is_null());
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        return;
    }
    crate::test_watchdog::watchdog("recovery notice wakes asker", retiring.nudge.notified())
        .await
        .unwrap();
    let run = status["run_id"].as_str().unwrap().to_owned();
    assert_ne!(run, asker.run);
    assert_eq!(
        details(&control, &request.message_id).await["reply"]["state"],
        "pending"
    );
    if matches!(
        case,
        NoticeCase::FailAfterLink | NoticeCase::FailAfterTool | NoticeCase::Delegated
    ) {
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        let delegated = case == NoticeCase::Delegated;
        let (failed, _) = Box::pin(drive_notice_attempt(
            &control,
            &listener,
            &asker.thread,
            &run,
            delegated,
            (
                AttemptEnding::NoticeOnlyFailure,
                case == NoticeCase::FailAfterTool,
            ),
        ))
        .await;
        let turn = read(Command::TurnGet(crate::protocol::TurnTarget {
            turn_id: failed,
        }))
        .await
        .unwrap();
        assert_eq!(turn["state"], "failed");
        let notices = recovery_notices(&control, &asker.thread, &parked.run).await;
        assert_eq!(notices.len(), 1);
        assert_eq!(
            notices[0].1["change"]["message_ids"],
            json!([request.message_id])
        );
        let normal = send(&control, &asker.thread).await;
        let next_run = normal.run_id.as_deref().unwrap();
        assert_ne!(next_run, run);
        Box::pin(drive_notice_attempt(
            &control,
            &listener,
            &asker.thread,
            next_run,
            delegated,
            (AttemptEnding::Complete, false),
        ))
        .await;
        assert_eq!(
            recovery_notices(&control, &asker.thread, &parked.run).await,
            notices
        );
        close(control, owner).await;
        return;
    }
    if case == NoticeCase::LateMessage {
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        let (turn, late) = Box::pin(drive_notice_attempt(
            &control,
            &listener,
            &asker.thread,
            &run,
            false,
            (AttemptEnding::LateInputFailure, false),
        ))
        .await;
        let late = late.unwrap();
        assert_notice_parked(&control, &run).await;
        let retry_slot = control
            .live
            .register_or_nudge_driver(&asker.thread, run.clone(), &control.stop)
            .await
            .unwrap();
        read(Command::RunRetry(RunRetryArgs::exact(run.clone())))
            .await
            .unwrap();
        let Next::Ready(retried) = next(&control, &asker.thread, &run).await.unwrap() else {
            panic!("Retry must prepare the late message");
        };
        assert_eq!(retried.turn, turn);
        assert!(
            retried
                .input
                .as_ref()
                .unwrap()
                .sourced_items()
                .any(|(node, _, item)| node == late.message_id
                    && item["role"] == "user"
                    && item.to_string().contains("continue the work"))
        );
        control
            .live
            .remove_driver_if_current(&asker.thread, &retry_slot.id)
            .await;
        close(control, owner).await;
        return;
    }
    if matches!(case, NoticeCase::Restart | NoticeCase::RestartPrepared) {
        let prepared = if case == NoticeCase::RestartPrepared {
            assert!(matches!(
                next(&control, &asker.thread, &run).await.unwrap(),
                Next::Ready(_)
            ));
            let notices = recovery_notices(&control, &asker.thread, &parked.run).await;
            assert_eq!(notices.len(), 1);
            Some(notices)
        } else {
            None
        };
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        let owner = DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let restarted = command(
            &control,
            Command::ThreadGet(crate::protocol::ThreadGetArgs {
                thread_id: Some(asker.thread.clone()),
                display: false,
                include_execution: false,
            }),
            None,
        )
        .await
        .unwrap();
        assert!(
            restarted["run_id"].is_null(),
            "restart must not start an asker"
        );
        let normal = ready(&control, &send(&control, &asker.thread).await).await;
        assert_ne!(normal.run, run);
        let notices = recovery_notices(&control, &asker.thread, &parked.run).await;
        assert_eq!(notices.len(), 1);
        if let Some(prepared) = prepared {
            assert_eq!(notices, prepared);
            let [(node, notice)] = notices.as_slice() else {
                panic!("expected one recovery notice");
            };
            let (described_node, _) =
                recovery_notice_descriptor(&control, &asker.thread, &parked.thread).await;
            assert_eq!(*node, described_node);
            assert!(
                normal
                    .events
                    .iter()
                    .any(|event| notice["event_id"] == *event)
            );
        }
        let attempt = start(&control, &normal).await;
        finish(&control, &normal, &attempt).await;
        assert!(matches!(
            next(&control, &normal.thread, &normal.run).await.unwrap(),
            Next::Done
        ));
        close(control, owner).await;
        return;
    }
    if case == NoticeCase::Preparation {
        assert!(
            recovery_notices(&control, &asker.thread, &parked.run)
                .await
                .is_empty()
        );
        recover_preparation(&control, asker.thread.clone(), run.clone(), failure.clone())
            .await
            .unwrap();
        assert_notice_parked(&control, &run).await;
        read(Command::RunRetry(RunRetryArgs::exact(run.clone())))
            .await
            .unwrap();
    }
    if case == NoticeCase::Message {
        send(&control, &asker.thread).await;
    } else if case == NoticeCase::ShellEnd {
        let (thread, run) = (asker.thread.clone(), run.clone());
        control.store.database.call(move |db| {
            let tx = db.transaction()?;
            let event = id();
            tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,target_run_id,payload_ref_json,created_at) VALUES(?1,'shell_ended','{}',?2,?3,?4,?5)",params![event,thread,run,json!({"execution_id":"fixture","state":"exited","exit_code":0}).to_string(),now()])?;
            tx.execute("INSERT INTO delivery(event_id,recipient_id,state) VALUES(?1,?2,'pending')",params![event,run])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
    }
    let Next::Ready(snapshot) = next(&control, &asker.thread, &run).await.unwrap() else {
        panic!("notice did not join a Turn");
    };
    let notices = recovery_notices(&control, &asker.thread, &parked.run).await;
    assert_eq!(notices.len(), 1);
    let ids = notices[0].1["change"]["message_ids"].as_array().unwrap();
    assert!(ids.contains(&json!(request.message_id)));
    if let Some(second) = &second {
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&json!(second.message_id)));
        assert_eq!(
            details(&control, &second.message_id).await["reply"]["state"],
            "pending"
        );
    }
    if matches!(case, NoticeCase::Message | NoticeCase::ShellEnd) {
        assert!(
            fail_turn(&control, &snapshot, failure.clone())
                .await
                .is_err()
        );
        assert_notice_parked(&control, &run).await;
        if case == NoticeCase::Message {
            read(Command::RunRetry(RunRetryArgs::exact(run.clone())))
                .await
                .unwrap();
            let Next::Ready(resumed) = next(&control, &asker.thread, &run).await.unwrap() else {
                panic!("Retry must run the same Turn");
            };
            assert_eq!(resumed.turn, snapshot.turn);
            assert_ne!(resumed.generation, snapshot.generation);
            assert_eq!(
                recover_with_observation(
                    &control,
                    &snapshot,
                    failure.clone(),
                    None,
                    None,
                    Vec::new(),
                    None
                )
                .await
                .unwrap(),
                RecoveryDisposition::Stale
            );
            assert!(fail_turn(&control, &resumed, failure).await.is_err());
            assert_notice_parked(&control, &run).await;
        }
        control
            .live
            .remove_driver_if_current(&asker.thread, &retiring.id)
            .await;
        close(control, owner).await;
        return;
    }
    let attempt = start(&control, &snapshot).await;
    finish(&control, &snapshot, &attempt).await;
    assert!(matches!(
        next(&control, &asker.thread, &run).await.unwrap(),
        Next::Done
    ));
    if case == NoticeCase::Preparation {
        let normal = ready(&control, &send(&control, &asker.thread).await).await;
        assert_ne!(normal.run, run);
        assert_eq!(
            recovery_notices(&control, &asker.thread, &parked.run).await,
            notices
        );
    } else if case == NoticeCase::Reply {
        let descriptor = recovery_notice_descriptor(&control, &asker.thread, &parked.thread).await;
        read(Command::RunRetry(RunRetryArgs::exact(parked.run.clone())))
            .await
            .unwrap();
        assert_eq!(
            recovery_notice_descriptor(&control, &asker.thread, &parked.thread).await,
            descriptor
        );
        let retried = ready(&control, &request).await;
        recover(&control, &retried, failure, None).await.unwrap();
        crate::test_watchdog::watchdog(
            "second recovery notice wakes asker",
            retiring.nudge.notified(),
        )
        .await
        .unwrap();
        let status = read(Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some(asker.thread.clone()),
            display: false,
            include_execution: false,
        }))
        .await
        .unwrap();
        let second_run = status["run_id"].as_str().unwrap();
        assert_ne!(second_run, run);
        let Next::Ready(second_turn) = next(&control, &asker.thread, second_run).await.unwrap()
        else {
            panic!("second park did not open a Turn");
        };
        let after = recovery_notices(&control, &asker.thread, &parked.run).await;
        assert_eq!(after.len(), 2);
        assert!(after.contains(&notices[0]));
        assert!(
            after
                .iter()
                .any(|(_, notice)| notice["change"]["generation"] == retried.generation)
        );
        let attempt = start(&control, &second_turn).await;
        finish(&control, &second_turn, &attempt).await;
        assert!(matches!(
            next(&control, &asker.thread, second_run).await.unwrap(),
            Next::Done
        ));
        read(Command::RunRetry(RunRetryArgs::exact(parked.run.clone())))
            .await
            .unwrap();
        let retried = ready(&control, &request).await;
        let delivered = answer(&control, origin(&owner, &retried), &request.message_id)
            .await
            .unwrap();
        assert_eq!(
            details(&control, &request.message_id).await["reply"]["state"],
            "replied"
        );
        assert_eq!(
            details(&control, delivered["message_id"].as_str().unwrap()).await["thread_id"],
            asker.thread
        );
    }
    control
        .live
        .remove_driver_if_current(&asker.thread, &retiring.id)
        .await;
    close(control, owner).await;
}

async fn assert_notice_parked(control: &Control, run: &str) {
    let status = command(
        control,
        Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
        None,
    )
    .await
    .unwrap();
    assert!(status["recovery_hint"].is_string());
}

async fn recovery_notice_history(control: &Control, thread: &str) -> Value {
    command(
        control,
        Command::HistoryWindow(
            serde_json::from_value(json!({"thread_id":thread,"before":40,"after":0})).unwrap(),
        ),
        None,
    )
    .await
    .unwrap()
}

async fn recovery_notice_descriptor(
    control: &Control,
    asker: &str,
    asked: &str,
) -> (String, Value) {
    let history = recovery_notice_history(control, asker).await;
    let mut notices = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["provenance"]["notification"]["kind"] == "reply_recovery_wait");
    let notice = notices.next().expect("typed recovery-wait notice");
    assert!(
        notices.next().is_none(),
        "exactly one typed recovery-wait notice"
    );
    let node = notice["node_id"].as_str().unwrap();
    let body = command(
        control,
        Command::HistoryRead(serde_json::from_value(json!({"node_id":node})).unwrap()),
        None,
    )
    .await
    .unwrap();
    let descriptor = &body["provenance"]["notification"];
    assert_eq!(
        *descriptor,
        json!({"kind":"reply_recovery_wait","thread_id":asked})
    );
    assert_eq!(notice["provenance"]["notification"], *descriptor);
    (node.to_owned(), descriptor.clone())
}

async fn recovery_notices(
    control: &Control,
    thread: &str,
    recipient_run: &str,
) -> Vec<(String, Value)> {
    let history = recovery_notice_history(control, thread).await;
    let mut notices = Vec::new();
    for item in history["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "event")
    {
        let node = item["node_id"].as_str().unwrap();
        let body = command(
            control,
            Command::HistoryRead(serde_json::from_value(json!({"node_id":node})).unwrap()),
            None,
        )
        .await
        .unwrap();
        let Some(text) = body["text"].as_str() else {
            continue;
        };
        let Some(json_start) = text.find('{') else {
            continue;
        };
        if let Ok(notice) = serde_json::from_str::<Value>(&text[json_start..])
            && notice["kind"] == "reply_recovery_wait"
            && notice["change"]["run_id"] == recipient_run
        {
            notices.push((node.to_owned(), notice));
        }
    }
    notices
}

async fn real_wake_notice_witness(arrives_before: bool) {
    use crate::control::agent_handlers::{FinishCutAt, Slot, wake};
    use shellboy_protocol::agent::{FinishArgs, Outcome, TurnStartArgs, WaitArgs};
    let argv = [
        std::env::current_exe()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned(),
        "--exact".into(),
        "control::agent_handlers::tests::idle_pull_child".into(),
    ];
    let config = format!(
        "[connections.notice_agent]\nkind='agent'\nhandler.command={}\n",
        serde_json::to_string(&argv).unwrap()
    );
    let (_root, owner, control, _) = fixture_with_config("http://127.0.0.1:1/v1", &config).await;
    let chosen = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: Some("notice_agent".into()),
            cwd: None,
            model: Some("fixture".into()),
            effort: None,
            parent_thread_id: None,
        }),
        None,
    )
    .await
    .unwrap();
    let thread = chosen["thread_id"].as_str().unwrap();
    let initial = send(&control, thread).await;
    let opening = ready(&control, &initial).await;
    let driver_slot = control
        .live
        .register_or_nudge_driver(thread, opening.run.clone(), &control.stop)
        .await
        .unwrap();
    let mut task = Some(tokio::spawn(Box::pin(drive(
        control.clone(),
        thread.into(),
        driver_slot.clone(),
    ))));
    let handler_slot = Slot::turn("notice_agent", thread);
    let publication = control.waits.keyed.subscribe([wake(&handler_slot)]);
    let handler_after = async |previous: Option<&str>| loop {
        if let Some(handler) = control.agent_handlers.fixture_handler(&handler_slot).await
            && previous != Some(handler.token.as_str())
        {
            break handler;
        }
        publication.notify.notified().await;
    };
    let invoke = async |command| {
        let reply = control
            .request(Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                command,
            ))
            .await;
        reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
    };
    let pull = async |handler| {
        invoke(Command::AgentTurnWait(WaitArgs {
            input: false,
            handler,
            attempt_id: None,
        }))
        .await
    };
    let finish = async |handler, grant: &Value, outcome, background_pending| {
        assert_eq!(
            invoke(Command::AgentTurnFinish(FinishArgs {
                handler,
                attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                outcome,
                failure_reason: None,
                usage: None,
                reported_selection: None,
                context: None,
                background_pending,
            }))
            .await["kind"],
            "reported"
        );
    };
    let opener = handler_after(None).await;
    let original = pull(opener.clone()).await;
    assert_eq!(original["turn_id"], opening.turn);
    let recipient = create(&control).await;
    let ask = ask(&control, origin(&owner, &opening), &recipient).await;
    let recipient = ready(&control, &ask).await;
    let attempt = start(&control, &recipient).await;
    step(&control, &recipient, &attempt).await;
    let park = async || {
        recover(
            &control,
            &recipient,
            ApiError::new(ErrorCode::IoFailed, "fixture failure"),
            None,
        )
        .await
        .unwrap();
    };
    finish(opener.clone(), &original, Outcome::Completed, true).await;
    let cut = if arrives_before {
        FinishCutAt::BeforeInstructions
    } else {
        FinishCutAt::Published
    };
    let (entered, release) = control
        .agent_handlers
        .fixture_publication_cut(thread, cut)
        .await;
    let started = invoke(Command::AgentTurnStart(TurnStartArgs {
        handler: opener.clone(),
    }))
    .await;
    assert_eq!(started["kind"], "started");
    entered.await.unwrap();
    let (release, linked) = if arrives_before {
        park().await;
        let (publishing, publish) = control
            .agent_handlers
            .fixture_publication_cut(thread, FinishCutAt::Published)
            .await;
        release.send(()).unwrap();
        publishing.await.unwrap();
        let linked = recovery_notices(&control, thread, &recipient.run).await;
        assert_eq!(linked.len(), 1);
        (publish, linked)
    } else {
        assert!(
            recovery_notices(&control, thread, &recipient.run)
                .await
                .is_empty()
        );
        (release, Vec::new())
    };
    control.agent_handlers.fixture_exit(&handler_slot).await;
    release.send(()).unwrap();
    if !arrives_before {
        task.take().unwrap().await.unwrap().unwrap();
        let failed = invoke(Command::TurnGet(crate::protocol::TurnTarget {
            turn_id: started["turn_id"].as_str().unwrap().into(),
        }))
        .await;
        assert_eq!(failed["state"], "failed");
        control
            .live
            .remove_driver_if_current(thread, &driver_slot.id)
            .await;
        park().await;
    }
    let successor = handler_after(Some(&opener.token)).await;
    let grant = pull(successor.clone()).await;
    assert_eq!(grant["trigger"], "input");
    assert_ne!(grant["turn_id"], started["turn_id"]);
    assert_eq!(grant["run_id"] == original["run_id"], arrives_before);
    let failed = invoke(Command::TurnGet(crate::protocol::TurnTarget {
        turn_id: started["turn_id"].as_str().unwrap().into(),
    }))
    .await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(
        grant["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| {
                let text = item.to_string();
                text.contains("reply_recovery_wait") && text.contains(&ask.message_id)
            })
            .count(),
        1
    );
    finish(successor, &grant, Outcome::Failed, false).await;
    let run = grant["run_id"].as_str().unwrap().to_owned();
    if let Some(task) = task {
        task.await.unwrap().unwrap();
        control
            .live
            .remove_driver_if_current(thread, &driver_slot.id)
            .await;
    } else {
        invoke(Command::Wait(crate::protocol::WaitArgs {
            conditions: vec![crate::protocol::WaitCondition::RunEnded {
                run_id: run.clone(),
            }],
            timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
            settlement_cursor: None,
        }))
        .await;
    }
    let saved = invoke(Command::RunGet(crate::protocol::RunTarget { run_id: run })).await;
    assert_eq!(saved["state"], "completed");
    assert_eq!(saved["turn_id"], grant["turn_id"]);
    let notices = recovery_notices(&control, thread, &recipient.run).await;
    assert_eq!(notices.len(), 1);
    if arrives_before {
        assert_eq!(notices, linked);
    }
    close(control, owner).await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttemptEnding<'a> {
    Complete,
    CompleteWithNotice(&'a str),
    NoticeOnlyFailure,
    Park,
    LateInputFailure,
}

async fn drive_notice_attempt(
    control: &Arc<Control>,
    listener: &TcpListener,
    thread: &str,
    run: &str,
    agent: bool,
    (ending, adopt_tool): (AttemptEnding<'_>, bool),
) -> (String, Option<MessageAccepted>) {
    use crate::control::agent_handlers::{Slot, wake};
    use shellboy_protocol::agent::{FinishArgs, Outcome, WaitArgs};
    use tokio::io::{AsyncBufReadExt, BufReader};
    let fail = !matches!(
        ending,
        AttemptEnding::Complete | AttemptEnding::CompleteWithNotice(_)
    );
    let send_late = ending == AttemptEnding::LateInputFailure;
    let receive = || async {
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = BufReader::new(stream);
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.unwrap();
        (stream, serde_json::from_slice::<Value>(&body).unwrap())
    };
    let respond = async |stream: &mut BufReader<tokio::net::TcpStream>,
                         status: &str,
                         payload: Value| {
        let payload = payload.to_string();
        stream.get_mut().write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len()).as_bytes()).await.unwrap();
    };
    let slot = control
        .live
        .register_or_nudge_driver(thread, run.into(), &control.stop)
        .await
        .unwrap();
    let exchange = async {
        if agent {
            let handler_slot = Slot::turn("notice_agent", thread);
            let wakes = control.waits.keyed.subscribe([wake(&handler_slot)]);
            let handler = loop {
                if let Some(key) = control.agent_handlers.fixture_handler(&handler_slot).await {
                    break key;
                }
                wakes.notify.notified().await;
            };
            let request = async |command| {
                let reply = control
                    .request(Request::new(
                        format!("{}:{}", control.store.operation_epoch.current(), id()),
                        command,
                    ))
                    .await;
                reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
            };
            let grant = request(Command::AgentTurnWait(WaitArgs {
                handler: handler.clone(),
                attempt_id: None,
                input: false,
            }))
            .await;
            let result = request(Command::AgentTurnFinish(FinishArgs {
                handler,
                attempt_id: grant["attempt_id"].as_str().unwrap().into(),
                outcome: if fail {
                    Outcome::Failed
                } else {
                    Outcome::Completed
                },
                failure_reason: None,
                usage: None,
                reported_selection: None,
                context: None,
                background_pending: false,
            }))
            .await;
            assert_eq!(result["kind"], "reported");
            (grant["turn_id"].as_str().unwrap().to_owned(), None)
        } else {
            let (mut stream, body) = receive().await;
            if let AttemptEnding::CompleteWithNotice(message_id) = ending {
                let notices = body["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|item| {
                        let text = item.pointer("/content/0/text")?.as_str()?;
                        let event = text.strip_prefix("Shellboy event v1: ")?;
                        let value: Value = serde_json::from_str(event).ok()?;
                        (value["kind"] == "reply_recovery_wait").then_some(value)
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    notices.len(),
                    1,
                    "asker's request must contain one recovery notice"
                );
                assert_eq!(notices[0]["change"]["message_ids"], json!([message_id]));
            }
            if adopt_tool {
                respond(&mut stream, "200 OK", json!({"id":"fixture-tool","status":"completed","output":[{
                    "type":"function_call","name":"shell","call_id":"fixture-call","arguments":"{\"command\":\"printf tool\"}"
                }]})).await;
                let turn = command(
                    control,
                    Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
                    None,
                )
                .await
                .unwrap();
                let original_turn = turn["turn_id"].clone();
                let (next, body) = receive().await;
                stream = next;
                assert_eq!(
                    body["input"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|item| item.to_string().contains("reply_recovery_wait"))
                        .count(),
                    1
                );
                assert!(
                    body["input"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|item| item["type"] == "function_call_output"
                            && item["call_id"] == "fixture-call")
                );
                let turn = command(
                    control,
                    Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
                    None,
                )
                .await
                .unwrap();
                assert_eq!(turn["turn_id"], original_turn);
            }
            let run = command(
                control,
                Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
                None,
            )
            .await
            .unwrap();
            let turn = run["turn_id"].as_str().unwrap().to_owned();
            let late = if send_late {
                let late = send(control, thread).await;
                assert_eq!(late.turn_id.as_deref(), Some(turn.as_str()));
                assert_eq!(
                    details(control, &late.message_id).await["delivery_status"],
                    "accepted"
                );
                Some(late)
            } else {
                None
            };
            let (status, payload) = if fail {
                (
                    "401 Unauthorized",
                    json!({"error":{"message":"fixture provider refused", "type":"invalid_request_error"}}),
                )
            } else {
                (
                    "200 OK",
                    json!({"id":"response-fixture","status":"completed","output":[{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"fixture answer"}]}]}),
                )
            };
            respond(&mut stream, status, payload).await;
            (turn, late)
        }
    };
    let (result, (turn, late)) =
        crate::test_watchdog::watchdog("real recovery notice driver and provider", async {
            tokio::join!(
                tokio::spawn(Box::pin(drive(
                    control.clone(),
                    thread.into(),
                    slot.clone()
                ))),
                exchange
            )
        })
        .await
        .unwrap();
    let parks = matches!(
        ending,
        AttemptEnding::Park | AttemptEnding::LateInputFailure
    );
    if parks {
        assert_eq!(result.unwrap().unwrap_err().code, ErrorCode::ModelAuth);
    } else {
        result.unwrap().unwrap();
    }
    let saved = command(
        control,
        Command::RunGet(crate::protocol::RunTarget { run_id: run.into() }),
        None,
    )
    .await
    .unwrap();
    if !parks {
        assert_eq!(saved["state"], "completed");
        assert_eq!(saved["turn_id"], turn);
    }
    control
        .live
        .remove_driver_if_current(thread, &slot.id)
        .await;
    (turn, late)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutcomeWake {
    BeforePreparation,
    DuringWake,
    Refused,
    Stopped,
}

#[tokio::test]
async fn reply_outcome_before_wake_preparation() {
    crate::test_watchdog::watchdog(
        "pending reply outcome after a completed unprompted wake",
        reply_outcome_across_wake(OutcomeWake::BeforePreparation),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn reply_outcome_during_wake() {
    crate::test_watchdog::watchdog(
        "reply outcome arriving in an active unprompted wake",
        reply_outcome_across_wake(OutcomeWake::DuringWake),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn reply_outcome_after_refused_wake() {
    crate::test_watchdog::watchdog(
        "pending reply outcome after refusal of an unprompted wake",
        reply_outcome_across_wake(OutcomeWake::Refused),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn reply_outcome_after_stopped_wake() {
    crate::test_watchdog::watchdog(
        "pending reply outcome after Stop and later input",
        reply_outcome_across_wake(OutcomeWake::Stopped),
    )
    .await
    .unwrap();
}

async fn reply_outcome_across_wake(case: OutcomeWake) {
    use crate::control::agent_handlers::{FinishCutAt, Slot, wake};
    use crate::protocol::{RunTarget, WaitArgs, WaitCondition};
    use crate::test_watchdog::watchdog;
    use shellboy_protocol::agent::{FinishArgs, Outcome, TurnStartArgs};

    let config = format!(
        "[connections.outcome_agent]\nkind='agent'\nhandler.command={}\n",
        serde_json::to_string(&[
            std::env::current_exe().unwrap().to_str().unwrap(),
            "--exact",
            "control::agent_handlers::tests::idle_pull_child",
        ])
        .unwrap()
    );
    let (_root, owner, control, initial) =
        fixture_with_config("http://127.0.0.1:1/v1", &config).await;
    let d = ready(&control, &initial).await;
    let d_attempt = start(&control, &d).await;
    let b_thread = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: Some("outcome_agent".into()),
            cwd: None,
            model: Some("fixture".into()),
            effort: None,
            parent_thread_id: None,
        }),
        None,
    )
    .await
    .unwrap();
    let thread = b_thread["thread_id"].as_str().unwrap();
    let owed = ask(&control, origin(&owner, &d), thread).await;
    let b = ready(&control, &owed).await;
    let start_driver = async |run: &str| {
        let slot = control
            .live
            .register_or_nudge_driver(thread, run.into(), &control.stop)
            .await
            .unwrap();
        let task = tokio::spawn(Box::pin(drive(
            control.clone(),
            thread.into(),
            slot.clone(),
        )));
        (slot, task)
    };
    let (initial_slot, initial_task) = start_driver(&b.run).await;
    let handler_slot = Slot::turn("outcome_agent", thread);
    let publication = control.waits.keyed.subscribe([wake(&handler_slot)]);
    let handler_after = async |previous: Option<&str>| loop {
        if let Some(handler) = control.agent_handlers.fixture_handler(&handler_slot).await
            && previous != Some(handler.token.as_str())
        {
            break handler;
        }
        watchdog(
            "delegated handler publication",
            publication.notify.notified(),
        )
        .await
        .unwrap();
    };
    let invoke = async |command| {
        let reply = control
            .request(Request::new(
                format!("{}:{}", control.store.operation_epoch.current(), id()),
                command,
            ))
            .await;
        reply.result.unwrap_or_else(|| panic!("{:?}", reply.error))
    };
    let pull = async |handler| {
        invoke(Command::AgentTurnWait(shellboy_protocol::agent::WaitArgs {
            input: false,
            handler,
            attempt_id: None,
        }))
        .await
    };
    let finish_grant = async |handler, grant: &Value, outcome, background_pending| {
        invoke(Command::AgentTurnFinish(FinishArgs {
            handler,
            attempt_id: grant["attempt_id"].as_str().unwrap().into(),
            outcome,
            failure_reason: None,
            usage: None,
            reported_selection: None,
            context: None,
            background_pending,
        }))
        .await
    };
    let reply_wait = |timeout_ms| {
        Command::Wait(WaitArgs {
            conditions: vec![WaitCondition::ReplyReceived {
                message_id: owed.message_id.clone(),
            }],
            timeout_ms,
            settlement_cursor: None,
        })
    };
    let assert_reply_open = async || {
        assert_eq!(invoke(reply_wait(0)).await["status"], "timeout");
    };
    let wait_end = async |run: &str| {
        let end = invoke(Command::Wait(WaitArgs {
            conditions: vec![WaitCondition::RunEnded { run_id: run.into() }],
            timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
            settlement_cursor: None,
        }))
        .await;
        assert_eq!(end["status"], "satisfied");
    };

    let opener = handler_after(None).await;
    let original = pull(opener.clone()).await;
    assert_eq!(original["turn_id"], b.turn);
    let question = ask(&control, origin(&owner, &b), &create(&control).await).await;
    let c = ready(&control, &question).await;
    let c_attempt = start(&control, &c).await;
    step(&control, &c, &c_attempt).await;
    assert_eq!(
        finish_grant(opener, &original, Outcome::Completed, false).await["kind"],
        "reported"
    );
    wait_end(&b.run).await;
    initial_task.await.unwrap().unwrap();
    control
        .live
        .remove_driver_if_current(thread, &initial_slot.id)
        .await;
    assert_eq!(
        details(&control, &owed.message_id).await["reply"]["state"],
        "awaiting_own_ask"
    );

    let wait_operation = format!("{}:{}", control.store.operation_epoch.current(), id());
    let parked = control.observe_wait_park(&wait_operation);
    let reply_waiter = tokio::spawn({
        let control = control.clone();
        let request = Request::new(
            wait_operation,
            reply_wait(crate::protocol::DEFAULT_WAIT_TIMEOUT_MS),
        );
        async move { control.request(request).await }
    });
    watchdog("asker wait parked before the wake", parked)
        .await
        .unwrap()
        .unwrap();

    let later = send(&control, thread).await;
    let wake_run = later.run_id.unwrap();
    let (mut driver_slot, mut task) = start_driver(&wake_run).await;
    let opener = handler_after(None).await;
    let background = pull(opener.clone()).await;
    assert_eq!(background["run_id"], wake_run);
    assert_eq!(
        finish_grant(opener.clone(), &background, Outcome::Completed, true).await["kind"],
        "reported"
    );

    let end_question = async || {
        command(
            &control,
            Command::RunStop(RunStopTarget::exact(c.run.clone())),
            None,
        )
        .await
        .unwrap();
        assert!(stop_without_driver(&control, &c.run).await);
        assert_eq!(
            details(&control, &question.message_id).await["reply"]["state"],
            "ignored"
        );
        assert_eq!(
            details(&control, &owed.message_id).await["reply"]["state"],
            "pending"
        );
    };
    let boundary = control.boundary(thread).await;
    let hold = if matches!(case, OutcomeWake::BeforePreparation | OutcomeWake::Refused) {
        Some(boundary.lock().await)
    } else {
        None
    };
    let refusal_cut = if case == OutcomeWake::Refused {
        Some(
            control
                .agent_handlers
                .fixture_publication_cut(thread, FinishCutAt::Published)
                .await,
        )
    } else {
        None
    };
    let started = invoke(Command::AgentTurnStart(TurnStartArgs {
        handler: opener.clone(),
    }))
    .await;
    assert_eq!(started["kind"], "started");
    if hold.is_some() {
        end_question().await;
    }
    drop(hold);

    let count_outcome = |grant: &Value| {
        grant["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| {
                let event = item
                    .pointer("/content/0/text")?
                    .as_str()?
                    .strip_prefix("Shellboy event v1: ")?;
                serde_json::from_str::<Value>(event).ok()
            })
            .filter(|event| {
                event["payload"]["kind"] == "reply_outcome"
                    && event["payload"]["message_id"] == question.message_id
            })
            .count()
    };
    let (handler, run) = if let Some((published, release)) = refusal_cut {
        watchdog(
            "unprompted wake grant published before first pull",
            published,
        )
        .await
        .unwrap()
        .unwrap();
        control.agent_handlers.fixture_exit(&handler_slot).await;
        release.send(()).unwrap();
        (handler_after(Some(&opener.token)).await, wake_run.clone())
    } else {
        let grant = pull(opener.clone()).await;
        assert_eq!(grant["turn_id"], started["turn_id"]);
        assert_eq!(grant["trigger"], "agent");
        assert_eq!(
            count_outcome(&grant),
            0,
            "an unprompted grant took the reply outcome"
        );
        assert_reply_open().await;
        if case == OutcomeWake::Stopped {
            let (swept, release) = control
                .agent_handlers
                .fixture_finish_cut(thread, FinishCutAt::Swept)
                .await;
            invoke(Command::RunStop(RunStopTarget::exact(wake_run.clone()))).await;
            let (cancelled, ()) = tokio::join!(
                finish_grant(opener.clone(), &grant, Outcome::Cancelled, false),
                async {
                    watchdog(
                        "stopping Run swept its agent slot before terminal settlement",
                        swept,
                    )
                    .await
                    .unwrap()
                    .unwrap();
                    end_question().await;
                    assert_reply_open().await;
                    release.send(()).unwrap();
                }
            );
            assert_eq!(cancelled["kind"], "cancelled");
            wait_end(&wake_run).await;
            assert_eq!(
                invoke(Command::RunGet(RunTarget {
                    run_id: wake_run.clone()
                }))
                .await["state"],
                "stopped"
            );
            assert_reply_open().await;
            task.await.unwrap().unwrap();
            control
                .live
                .remove_driver_if_current(thread, &driver_slot.id)
                .await;
            let later = send(&control, thread).await;
            assert_eq!(later.assignment, crate::protocol::Assignment::NewRun);
            let run = later.run_id.unwrap();
            assert_ne!(run, wake_run);
            (driver_slot, task) = start_driver(&run).await;
            (handler_after(Some(&opener.token)).await, run)
        } else {
            if case == OutcomeWake::DuringWake {
                end_question().await;
            }
            assert_reply_open().await;
            assert_eq!(
                finish_grant(opener.clone(), &grant, Outcome::Completed, false).await["kind"],
                "reported"
            );
            (opener, wake_run.clone())
        }
    };

    assert_reply_open().await;
    let prompted = pull(handler.clone()).await;
    assert_eq!(prompted["trigger"], "input");
    assert_eq!(prompted["run_id"], run);
    assert_ne!(prompted["turn_id"], started["turn_id"]);
    assert_eq!(count_outcome(&prompted), 1);
    if case == OutcomeWake::Refused {
        let refused = invoke(Command::TurnGet(crate::protocol::TurnTarget {
            turn_id: started["turn_id"].as_str().unwrap().into(),
        }))
        .await;
        assert_eq!(refused["state"], "failed");
    }
    let reply_from = Origin {
        turn_id: prompted["turn_id"].as_str().unwrap().into(),
        run_id: run.clone(),
        ..origin(&owner, &b)
    };
    let answered = answer(&control, reply_from.clone(), &owed.message_id)
        .await
        .unwrap();
    let settled = reply_waiter.await.unwrap().result.unwrap();
    assert_eq!(settled["status"], "satisfied");
    assert_eq!(settled["matched"].as_array().unwrap().len(), 1);
    assert_eq!(
        details(&control, &owed.message_id).await["reply"]["node_id"],
        answered["message_id"]
    );
    assert!(
        answer(&control, reply_from, &owed.message_id)
            .await
            .is_err()
    );
    assert_eq!(
        finish_grant(handler, &prompted, Outcome::Completed, false).await["kind"],
        "reported"
    );
    wait_end(&run).await;
    assert_eq!(
        invoke(Command::RunGet(RunTarget { run_id: run })).await["turn_id"],
        prompted["turn_id"]
    );
    task.await.unwrap().unwrap();
    control
        .live
        .remove_driver_if_current(thread, &driver_slot.id)
        .await;
    finish(&control, &d, &d_attempt).await;
    close(control, owner).await;
}

#[tokio::test]
async fn human_question_relation_is_saved_readable_and_live() {
    crate::test_watchdog::watchdog("human question and answer in History", async {
        let (root, owner, control) = agent_fixture().await;
        let thread = create(&control).await;
        let first = send(&control, &thread).await;
        let snapshot = ready(&control, &first).await;
        let attempt = start(&control, &snapshot).await;
        let schema = json!({"type":"object","title":"Choice","properties":{"choice":{"type":"string","oneOf":[{"const":"review","title":"Review"}]}},"required":["choice"]});
        let wire = |name: &str, args: Value| serde_json::from_value::<Command>(json!({"command":name,"args":args})).unwrap();
        let read = async |control: &Control, node: &str| {
            command(control, wire("history.read", json!({"node_id":node})), None).await.unwrap()
        };
        let relation = |row: &Value| row["provenance"].get("message").cloned();
        let mut questions = Vec::new();
        for action in [Some("accept"), Some("decline"), None] {
            let mut args = json!({"to":"human","text":"Choose what to review"});
            let mut expected = json!({"expect_reply":true});
            if action.is_some() {
                args["answer_schema"] = schema.clone();
                expected["answer_schema"] = schema.clone();
            }
            let saved = command(&control, wire("message.ask", args), Some(origin(&owner, &snapshot))).await.unwrap();
            let id = saved["message_id"].as_str().unwrap().to_owned();
            let body = read(&control, &id).await;
            assert_eq!(body["provenance"]["origin_thread_id"], thread);
            assert!(body["provenance"].get("turn_id").is_none_or(Value::is_null));
            assert_eq!(relation(&body), Some(expected.clone()));
            questions.push((id, action, expected));
        }
        step(&control, &snapshot, &attempt).await;
        finish(&control, &snapshot, &attempt).await;
        assert!(matches!(next(&control, &snapshot.thread, &snapshot.run).await.unwrap(), Next::Done));

        // Admit the questions before the answer arrives, so each answer is
        // eligible for the ordinary single-row live append.
        let prompt = send(&control, &thread).await;
        let snapshot = ready(&control, &prompt).await;
        let attempt = start(&control, &snapshot).await;
        let window = async |control: &Control, id: &str| {
            let value = command(control, wire("history.window", json!({"thread_id":thread,"node_id":id,"before":0,"after":0})), None).await.unwrap();
            assert_eq!(value["items"][0]["node_id"], id);
            value["items"][0].clone()
        };
        let mut expected_rows = Vec::new();
        for (question, action, expected) in questions {
            assert_eq!(relation(&window(&control, &question).await), Some(expected.clone()));
            let args = match action {
                Some("accept") => json!({"message_id":question,"action":"accept","answer":{"choice":"review"}}),
                Some("decline") => json!({"message_id":question,"action":"decline"}),
                None => json!({"message_id":question,"text":"Review the notes"}),
                _ => unreachable!(),
            };
            let answer = command(&control, wire("message.reply", args), None).await.unwrap();
            let node = answer["message_id"].as_str().unwrap().to_owned();
            let mut expected_answer = json!({"expect_reply":false,"reply_to":question});
            if let Some(action) = action {
                expected_answer["reply_action"] = json!(action);
            }
            let assigned = adoption::assign_mid_turn_input(&control, &snapshot, vec![node.clone()]).await.unwrap().unwrap();
            let (receipt, assigned_node) = &assigned[0];
            assert_eq!(assigned_node, &node);
            let observe = |cursor: Option<Value>| -> crate::protocol::EventsWaitArgs {
                serde_json::from_value(json!({"thread_ids":[thread],"history_thread_ids":[thread],"change_cursor":cursor,
                    "timeout_ms":if cursor.is_some() { crate::protocol::DEFAULT_WAIT_TIMEOUT_MS } else { 0 }})).unwrap()
            };
            let events = async |control: &Arc<Control>, args| control.request(Request::new(id(), Command::EventsWait(args))).await.result.unwrap();
            let cursor = events(&control, observe(None)).await["change_cursor"].clone();
            let args = observe(Some(cursor));
            let admitted = control.observe_events_wait_admission(args.clone());
            let observer = tokio::spawn({
                let control = control.clone();
                async move { events(&control, args).await }
            });
            admitted.await.unwrap();
            assert_eq!(adoption::admit_mid_turn_input(&control, &snapshot, receipt, &node).await.unwrap(), Some(true));
            let event = observer.await.unwrap();
            let live = event["changes"].as_array().unwrap().iter().find_map(|change| {
                let row = &change["history"]["row"];
                (row["node_id"] == node).then_some(row)
            }).unwrap_or_else(|| panic!("exact live answer {node} missing: {event}"));
            assert_eq!(relation(live), Some(expected_answer.clone()));
            expected_rows.extend([(question, expected), (node, expected_answer)]);
        }
        step(&control, &snapshot, &attempt).await;
        finish(&control, &snapshot, &attempt).await;
        assert!(matches!(next(&control, &snapshot.thread, &snapshot.run).await.unwrap(), Next::Done));
        let history = async |control: &Control| {
            let list = command(control, wire("history.list", json!({"thread_id":thread})), None).await.unwrap();
            for (node, expected) in &expected_rows {
                let row = list["items"].as_array().unwrap().iter().find(|row| row["node_id"] == *node).unwrap();
                assert_eq!(relation(row).as_ref(), Some(expected));
                assert_eq!(relation(&read(control, node).await).as_ref(), Some(expected));
                assert_eq!(relation(&window(control, node).await).as_ref(), Some(expected));
            }
        };
        let export = async |control: &Control| {
            let page = command(control, wire("history.export", json!({"thread_id":thread})), None).await.unwrap();
            let node = &expected_rows[1].0;
            let record = page["items"].as_array().unwrap().iter().find(|row| row["node"]["id"] == *node).unwrap();
            assert_eq!(relation(&record["node"]), None, "pre-#813 export omitted this relation");
            serde_json::to_vec(record).unwrap()
        };
        history(&control).await;
        let before_restart = export(&control).await;
        close(control, owner).await;
        let owner = DataOwner::start(Some(root.path().join("config.toml")), Some(root.path().join("data")), root.path().into()).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        history(&control).await;
        assert_eq!(export(&control).await, before_restart);
        close(control, owner).await;
    }).await.unwrap();
}
