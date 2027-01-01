//! `events.wait` (#243 stage B): receipt-free long-poll over the owner's change clock,
//! plus one test per mutation family proving each commit path advances the clock.
use crate::frontend_ordered::settled as run_settled;
use crate::runtime_features::{answer, incoming, owner, proxy, send, settled, thread};
use crate::test_watchdog::watchdog;
use serde_json::{Value, json};
use shellboy::{
    control::Control,
    protocol::{
        ApiError, AttachmentAddArgs, AttachmentKind, AttachmentRemoveArgs, Command, Deliver,
        ErrorCode, EventCursor, EventsWaitArgs, MessageCancelArgs, MessageIgnoreArgs,
        MessageReplyArgs, MessageSendArgs, Request, ThreadArchiveArgs, ThreadCreateArgs,
        ThreadDeleteArgs, ThreadForkArgs, ThreadListArgs, ThreadPruneArgs, ThreadRewindArgs,
        ThreadSetArgs, ThreadTarget,
    },
};
use std::sync::Arc;

async fn raw(
    control: &Arc<Control>,
    after: Option<&str>,
    threads: &[&str],
    timeout_ms: u64,
) -> Result<Value, ApiError> {
    let response = watchdog(
        "events.wait",
        control.request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: after.map(str::to_owned),
                thread_ids: threads.iter().map(|id| (*id).to_owned()).collect(),
                timeout_ms,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
        )),
    )
    .await
    .unwrap();
    if response.ok {
        Ok(response.result.unwrap())
    } else {
        Err(response.error.unwrap())
    }
}
async fn ev(
    control: &Arc<Control>,
    after: Option<&str>,
    threads: &[&str],
    timeout_ms: u64,
) -> Value {
    raw(control, after, threads, timeout_ms).await.unwrap()
}
fn cursor(value: &Value) -> String {
    value["change_cursor"].as_str().unwrap().to_owned()
}
fn ids(value: &Value) -> Vec<String> {
    value["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["thread_id"].as_str().unwrap().to_owned())
        .collect()
}
async fn selected_history_window(control: &Arc<Control>, thread: &str) -> Value {
    command(
        control,
        Command::HistoryWindow(
            serde_json::from_value(json!({"thread_id": thread, "before": 50, "after": 0})).unwrap(),
        ),
    )
    .await
    .unwrap()
}

async fn baseline(control: &Arc<Control>) -> String {
    cursor(&ev(control, None, &[], 0).await)
}
/// Consume pending hints until a short quiet period; returns a cursor at that point.
async fn quiet(control: &Arc<Control>) -> String {
    let mut at = baseline(control).await;
    loop {
        let result = ev(control, Some(&at), &[], 300).await;
        at = cursor(&result);
        if result["status"] == "timeout" {
            return at;
        }
    }
}
/// The clock must report `thread` after `from`; waits (deadlock watchdog only).
#[track_caller]
fn advanced<'a>(
    control: &'a Arc<Control>,
    from: &'a str,
    thread: &'a str,
) -> impl std::future::Future<Output = Value> + 'a {
    let caller = std::panic::Location::caller();
    async move {
        let mut at = from.to_owned();
        loop {
            let result = ev(control, Some(&at), &[thread], 30_000).await;
            assert_ne!(
                result["status"],
                "resync_required",
                "{}:{}",
                caller.file(),
                caller.line()
            );
            assert_ne!(
                result["status"],
                "timeout",
                "no change for {thread} at {}:{}",
                caller.file(),
                caller.line()
            );
            if ids(&result).iter().any(|id| id == thread) {
                return result;
            }
            at = cursor(&result);
        }
    }
}
/// Follow hints from `from` until the saved fact (`sql` counts > 0) is visible; returns the
/// cursor reached so the next step starts exactly there. A hint must keep arriving until then; a commit with no later `changed()` ends in a failed timeout.
#[track_caller]
fn until_saved_within<'a>(
    control: &'a Arc<Control>,
    from: &'a str,
    thread: &'a str,
    sql: &'static str,
    timeout_ms: u64,
) -> impl std::future::Future<Output = String> + 'a {
    let caller = std::panic::Location::caller();
    async move {
        let mut at = from.to_owned();
        loop {
            let result = ev(control, Some(&at), &[thread], timeout_ms).await;
            assert_eq!(
                result["status"],
                "changed",
                "saved fact never announced for {thread} at {}:{}",
                caller.file(),
                caller.line()
            );
            at = cursor(&result);
            if count(control, sql, thread).await > 0 {
                return at;
            }
        }
    }
}
#[track_caller]
fn until_saved<'a>(
    control: &'a Arc<Control>,
    from: &'a str,
    thread: &'a str,
    sql: &'static str,
) -> impl std::future::Future<Output = String> + 'a {
    until_saved_within(control, from, thread, sql, 30_000)
}
async fn command(control: &Arc<Control>, command: Command) -> Result<Value, ApiError> {
    let response = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            command,
        ))
        .await;
    if response.ok {
        Ok(response.result.unwrap())
    } else {
        Err(response.error.unwrap())
    }
}
async fn count(control: &Arc<Control>, sql: &'static str, id: &str) -> i64 {
    let id = id.to_owned();
    control
        .store
        .database
        .call(move |db| Ok(db.query_row(sql, [id], |r| r.get::<_, i64>(0))?))
        .await
        .unwrap()
}
async fn text(control: &Arc<Control>, sql: &'static str, id: &str) -> String {
    let id = id.to_owned();
    control
        .store
        .database
        .call(move |db| Ok(db.query_row(sql, [id], |r| r.get::<_, String>(0))?))
        .await
        .unwrap()
}
async fn fixture() -> (
    tempfile::TempDir,
    shellboy::app::DataOwner,
    Arc<Control>,
    crate::runtime_features::ProxyInbox,
    tokio::task::JoinHandle<()>,
) {
    let root = tempfile::tempdir().unwrap();
    let (url, receive, server) = proxy().await;
    let owner = owner(root.path(), &url).await;
    let control = Control::new(&owner, root.path().into());
    (root, owner, control, receive, server)
}
async fn close(
    control: Arc<Control>,
    owner: shellboy::app::DataOwner,
    server: tokio::task::JoinHandle<()>,
) {
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn baseline_order_merge_resume_filter_and_timeout() {
    let (_root, owner, control, _receive, server) = fixture().await;
    let base = baseline(&control).await;
    let first = ev(&control, None, &[], 0).await;
    assert_eq!(first["status"], "baseline");
    assert_eq!(first["changes"], json!([]));
    assert_eq!(first["more"], false);
    let a = thread(&control).await;
    let b = thread(&control).await;
    command(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(a.clone()),
            title: Some("renamed".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap();
    let result = ev(&control, Some(&base), &[], 0).await;
    assert_eq!(result["status"], "changed");
    // b was last touched before a's rename: ascending by last change, a merged into one entry.
    assert_eq!(ids(&result), [b.clone(), a.clone()]);
    let seqs: Vec<u64> = result["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["seq"].as_u64().unwrap())
        .collect();
    assert!(seqs[0] < seqs[1]);
    assert_eq!(result["more"], false);
    // Resume: nothing new after the returned cursor; timeout 0 returns at once.
    let resumed = ev(&control, Some(&cursor(&result)), &[], 0).await;
    assert_eq!(resumed["status"], "timeout");
    assert_eq!(resumed["change_cursor"], result["change_cursor"]);
    // Filter.
    let only_b = ev(&control, Some(&base), &[&b], 0).await;
    assert_eq!(ids(&only_b), std::slice::from_ref(&b));
    let none = ev(&control, Some(&base), &["no-such-thread"], 0).await;
    assert_eq!(none["status"], "timeout");
    // A blocked poll wakes for a matching change only.
    let waiting = {
        let control = control.clone();
        let from = cursor(&result);
        let target = a.clone();
        tokio::spawn(async move { ev(&control, Some(&from), &[&target], 30_000).await })
    };
    command(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(b.clone()),
            title: Some("other".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap();
    command(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(a.clone()),
            title: Some("again".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap();
    let woken = watchdog("filtered long-poll", waiting)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(woken["status"], "changed");
    assert_eq!(ids(&woken), [a]);
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn more_pages_resume_without_a_gap_and_bad_cursors_are_rejected() {
    let (_root, owner, control, _receive, server) = fixture().await;
    let base = baseline(&control).await;
    let mut created = Vec::new();
    for _ in 0..70 {
        created.push(thread(&control).await);
    }
    let first = ev(&control, Some(&base), &[], 0).await;
    assert_eq!(first["changes"].as_array().unwrap().len(), 64);
    assert_eq!(first["more"], true);
    let second = ev(&control, Some(&cursor(&first)), &[], 0).await;
    assert_eq!(second["changes"].as_array().unwrap().len(), 6);
    assert_eq!(second["more"], false);
    let mut seen = ids(&first);
    seen.extend(ids(&second));
    assert_eq!(seen, created);
    // An unusable position differs from an invalid initial filter or oversized token.
    for bad in [
        raw(&control, Some("not-a-cursor"), &[], 0).await,
        raw(
            &control,
            Some(
                &EventCursor {
                    v: 1,
                    instance_id: control.store.instance_id.clone(),
                    seq: u64::MAX,
                }
                .encode(),
            ),
            &[],
            0,
        )
        .await,
    ] {
        assert_eq!(bad.unwrap_err().code, ErrorCode::CursorExpired);
    }
    for bad in [
        raw(&control, Some(&"x".repeat(1025)), &[], 0).await,
        raw(&control, None, &vec!["t"; 65], 0).await,
        raw(&control, None, &[""], 0).await,
    ] {
        assert_eq!(bad.unwrap_err().code, ErrorCode::InvalidArgument);
    }
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_owner_instance_requires_resync_and_the_new_cursor_continues() {
    let (_root, owner, control, _receive, server) = fixture().await;
    let stale = EventCursor {
        v: 1,
        instance_id: "previous-owner".into(),
        seq: 3,
    }
    .encode();
    let result = ev(&control, Some(&stale), &[], 30_000).await;
    assert_eq!(result["status"], "resync_required");
    thread(&control).await;
    let next = ev(&control, Some(&cursor(&result)), &[], 0).await;
    assert_eq!(next["status"], "changed");
    close(control, owner, server).await;
}

// ---- hint completeness: one test per mutation family ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn confirmed_thread_prune_advances_the_clock_for_another_native_client() {
    let (root, owner, control, _receive, proxy) = fixture().await;
    let t = thread(&control).await;
    let target = t.clone();
    owner.db.call(move |db| {
        let tx = db.transaction()?;
        tx.execute_batch("INSERT INTO node(id,kind,created_at,payload_json) VALUES ('prune-original','user','1900','{}'),('prune-summary','summary','1901','{}');
            INSERT INTO replacement VALUES('prune-replacement','prune-summary','prune-key','1','1','completed','1901');
            INSERT INTO replacement_source VALUES('prune-replacement',0,'prune-original',0,NULL);")?;
        tx.execute("INSERT INTO thread_path VALUES(?1,0,'prune-summary')", [&target])?;
        tx.execute("INSERT INTO thread_replacement(thread_id,replacement_id) VALUES(?1,'prune-replacement')", [&target])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let data = root.path().join("data");
    let native = |command| shellboy::ipc::call(&data, command, None, None);
    let prune = |marker: Option<String>| {
        Command::ThreadPrune(ThreadPruneArgs {
            thread_id: Some(t.clone()),
            before_node_id: None,
            dry_run: marker.is_none(),
            preview_marker: marker,
        })
    };
    let watch = |after, timeout_ms| {
        Command::EventsWait(EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: after,
            thread_ids: vec![t.clone()],
            timeout_ms,
            include_text: false,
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
    let preview = native(prune(None)).await.unwrap();
    assert!(preview.ok, "{:?}", preview.error);
    let preview = preview.result.unwrap();
    assert_eq!(preview["source_node_ids"], json!(["prune-original"]));
    let before = native(watch(None, 0)).await.unwrap();
    assert!(before.ok, "{:?}", before.error);
    let before = cursor(&before.result.unwrap());
    let confirmed = native(prune(Some(
        preview["preview_marker"].as_str().unwrap().into(),
    )))
    .await
    .unwrap();
    assert!(confirmed.ok, "{:?}", confirmed.error);
    assert_eq!(
        confirmed.result.unwrap()["source_node_ids"],
        json!(["prune-original"])
    );
    let seen = native(watch(Some(before), 30_000)).await.unwrap();
    assert!(seen.ok, "{:?}", seen.error);
    assert!(ids(&seen.result.unwrap()).contains(&t));
    server.shutdown().await.unwrap();
    serving.await.unwrap();
    close(control, owner, proxy).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn thread_create_set_fork_rewind_and_delete_advance_the_clock() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let before = baseline(&control).await;
    let t = thread(&control).await;
    advanced(&control, &before, &t).await;
    // Message + Turn so there is history to fork, rewind and prune.
    for n in 0..2 {
        send(&control, &t, &format!("task {n}")).await;
        incoming(&control, &mut receive)
            .await
            .reply
            .send((200, answer("done")))
            .unwrap();
        settled(&control, &t).await;
    }
    use shellboy::protocol::{ArtifactAddArgs, ArtifactListArgs, ArtifactUpdateArgs};
    let file = _root.path().join("artifact-content");
    std::fs::write(&file, "untouched").unwrap();
    let uri = file.to_string_lossy().into_owned();
    let artifact = command(
        &control,
        Command::ArtifactAdd(ArtifactAddArgs {
            thread_id: t.clone(),
            uri: uri.clone(),
            title: "Draft".into(),
            mime: None,
        }),
    )
    .await
    .unwrap();
    let artifact_id = artifact["artifact_id"].as_str().unwrap();
    let revised = command(
        &control,
        Command::ArtifactUpdate(ArtifactUpdateArgs {
            artifact_id: artifact_id.into(),
            uri: uri.clone(),
            title: Some("Revised".into()),
            mime: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(revised["version"]["version"], 2);
    let nodes: Vec<String> = {
        let t = t.clone();
        control
            .store
            .database
            .call(move |db| {
                let mut statement = db.prepare(
                    "SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal",
                )?;
                Ok(statement
                    .query_map([t], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
            .unwrap()
    };
    assert!(nodes.len() >= 4, "{nodes:?}");

    let at = quiet(&control).await;
    command(
        &control,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(t.clone()),
            title: Some("set".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    assert_eq!(
        text(&control, "SELECT title FROM thread WHERE id=?1", &t).await,
        "set"
    );

    let at = quiet(&control).await;
    let forked = command(
        &control,
        Command::ThreadFork(ThreadForkArgs {
            agents: None,
            thread_id: t.clone(),
            node_id: nodes[1].clone(),
            cwd: None,
        }),
    )
    .await
    .unwrap();
    let fork = forked["thread_id"].as_str().unwrap().to_owned();
    advanced(&control, &at, &fork).await;
    let parent_change = advanced(&control, &at, &t).await;
    assert!(ids(&parent_change).contains(&t));
    assert_eq!(
        count(&control, "SELECT count(*) FROM thread WHERE id=?1", &fork).await,
        1
    );

    let at = quiet(&control).await;
    let rewound = command(
        &control,
        Command::ThreadRewind(ThreadRewindArgs {
            thread_id: Some(t.clone()),
            node_id: nodes[1].clone(),
            exclude_node: false,
            dry_run: false,
            recovery_run_id: None,
        }),
    )
    .await
    .unwrap();
    let branch = rewound["branch_thread_id"].as_str().unwrap().to_owned();
    let scoped = |after: String| {
        Command::EventsWait(EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(after),
            thread_ids: vec![t.clone()],
            timeout_ms: 0,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            include_calls: false,
            history_thread_ids: vec![t.clone()],
            outputs_thread_ids: Vec::new(),
            history_display: true,
            named_request_recipient: None,
            named_request_fence: None,
        })
    };
    let page = command(&control, scoped(at.clone())).await.unwrap();
    let window = selected_history_window(&control, &t).await;
    assert_eq!(page["changes"][0]["history_revision"], window["revision"]);
    assert!(page["changes"][0]["history_revision"].is_u64());
    assert!(page["changes"][0].get("history").is_none());
    let resumed = command(&control, scoped(cursor(&page))).await.unwrap();
    assert!(
        resumed["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|change| change.get("history_revision").is_none()
                && change.get("history_coverage_lost").is_none())
    );

    let seen = advanced(&control, &at, &t).await;
    // Both the rewound Thread and the preserved branch are announced.
    let mut all = ids(&seen);
    let rest = ev(&control, Some(&at), &[&branch], 0).await;
    all.extend(ids(&rest));
    assert!(all.contains(&t) && all.contains(&branch), "{all:?}");

    let mut copies = std::collections::BTreeSet::from([artifact_id.to_owned()]);
    for target in [&fork, &branch] {
        let list = command(
            &control,
            Command::ArtifactList(ArtifactListArgs {
                thread_id: Some(target.clone()),
                scheme: None,
                cursor: None,
                limit: 1,
            }),
        )
        .await
        .unwrap();
        let item = &list["items"][0];
        let id = item["artifact_id"].as_str().unwrap();
        assert!(copies.insert(id.into()));
        assert_eq!(item["latest"], revised["version"]);
        assert_eq!(
            count(
                &control,
                "SELECT count(*) FROM artifact_version WHERE artifact_id=?1",
                id
            )
            .await,
            2
        );
    }
    command(
        &control,
        Command::ThreadArchive(ThreadArchiveArgs {
            thread_ids: vec![fork.clone()],
            descendants: false,
        }),
    )
    .await
    .unwrap();
    let preview = command(
        &control,
        Command::ThreadDeletePreview(ThreadDeleteArgs {
            thread_id: fork.clone(),
            descendants: false,
            preview_marker: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(preview["references"]["artifact_count"], 1);
    let at = quiet(&control).await;
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            thread_id: fork.clone(),
            descendants: false,
            preview_marker: None,
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &fork).await;
    assert_eq!(
        count(
            &control,
            "SELECT count(*) FROM artifact WHERE thread_id=?1",
            &fork
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &control,
            "SELECT count(*) FROM artifact_version WHERE artifact_id<>?1",
            "unused"
        )
        .await,
        4
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "untouched");
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn message_run_turn_and_tool_transitions_advance_the_clock_at_each_step() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let at = quiet(&control).await;
    // Message send: accepted message, Run and Turn are saved before the provider is asked.
    send(&control, &t, "use a tool").await;
    advanced(&control, &at, &t).await;
    let request1 = incoming(&control, &mut receive).await;
    assert_eq!(count(&control, "SELECT count(*) FROM turn WHERE thread_id=?1 AND state IN ('preparing','running','waiting')", &t).await, 1);

    // Tool start, then tool finish: each saved fact is announced after its commit.
    let at = quiet(&control).await;
    request1.reply.send((200, json!({"id":"r1","status":"completed","output":[{"type":"function_call","id":"i1","call_id":"c1","name":"shell","arguments":json!({"command":"sleep 1"}).to_string()}]}))).unwrap();
    let at = until_saved(&control, &at, &t, "SELECT count(*) FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE r.thread_id=?1").await;
    until_saved(&control, &at, &t, "SELECT count(*) FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE r.thread_id=?1 AND s.state NOT IN ('starting','running','stopping')").await;
    let request2 = incoming(&control, &mut receive).await;
    // Turn and Run completion.
    let at = quiet(&control).await;
    request2.reply.send((200, answer("finished"))).unwrap();
    advanced(&control, &at, &t).await;
    run_settled(&control, &t).await;
    let after = quiet(&control).await;
    assert_eq!(
        count(
            &control,
            "SELECT count(*) FROM run WHERE thread_id=?1 AND state='completed'",
            &t
        )
        .await,
        1
    );
    // Nothing further is pending.
    assert_eq!(
        ev(&control, Some(&after), &[&t], 0).await["status"],
        "timeout"
    );
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_message_cancel_and_run_stop_advance_the_clock() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    send(&control, &t, "first").await;
    let first = incoming(&control, &mut receive).await;
    let at = quiet(&control).await;
    let queued = command(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,

            human: false,
            sender_label: None,
            thread_id: Some(t.clone()),
            text: "second".into(),
            deliver: Deliver::Complete,
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    let at = quiet(&control).await;
    command(
        &control,
        Command::MessageCancel(MessageCancelArgs {
            message_ids: vec![queued["message_id"].as_str().unwrap().to_owned()],
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    let run = text(&control, "SELECT id FROM run WHERE thread_id=?1", &t).await;
    let at = quiet(&control).await;
    command(
        &control,
        Command::RunStop(shellboy::protocol::RunStopTarget::exact(run)),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    drop(first);
    settled(&control, &t).await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adopted_compaction_advances_the_clock() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    for n in 0..2 {
        send(&control, &t, &format!("task {n}")).await;
        incoming(&control, &mut receive)
            .await
            .reply
            .send((200, answer("saved answer")))
            .unwrap();
        settled(&control, &t).await;
    }
    send(&control, &t, "current task").await;
    let ordinary = incoming(&control, &mut receive).await;
    command(
        &control,
        Command::Compact(ThreadTarget {
            thread_id: Some(t.clone()),
        }),
    )
    .await
    .unwrap();
    ordinary.reply.send((200, answer("last answer"))).unwrap();
    let summary = incoming(&control, &mut receive).await;
    settled(&control, &t).await;
    let at = quiet(&control).await;
    summary
        .reply
        .send((200, answer("## goal\nSummarized")))
        .unwrap();

    let wait = |after: String, timeout_ms| {
        Command::EventsWait(EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(after),
            thread_ids: vec![t.clone()],
            timeout_ms,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            include_calls: false,
            history_thread_ids: vec![t.clone()],
            outputs_thread_ids: Vec::new(),
            history_display: true,
            named_request_recipient: None,
            named_request_fence: None,
        })
    };
    let mut cursor_before = at;
    let page = loop {
        let page = command(&control, wait(cursor_before, 30_000))
            .await
            .unwrap();
        assert_eq!(
            page["status"], "changed",
            "compaction rewrite never published"
        );
        if page["changes"][0]["history_revision"].is_u64() {
            break page;
        }
        cursor_before = cursor(&page);
    };
    let window = selected_history_window(&control, &t).await;
    assert_eq!(page["changes"][0]["history_revision"], window["revision"]);
    assert!(page["changes"][0].get("history").is_none());
    assert!(
        window["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["kind"] == "summary")
    );
    let resumed = command(&control, wait(cursor(&page), 0)).await.unwrap();
    assert!(
        resumed["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|change| change.get("history_revision").is_none()
                && change.get("history_coverage_lost").is_none())
    );
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachment_add_and_remove_advance_the_clock() {
    let (root, owner, control, _receive, server) = fixture().await;
    let t = thread(&control).await;
    let file = root.path().join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let at = quiet(&control).await;
    let added = command(
        &control,
        Command::AttachmentAdd(AttachmentAddArgs {
            thread_id: Some(t.clone()),
            paths: vec![file.to_string_lossy().into_owned()],
            kind: AttachmentKind::File,
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    let id = added.as_array().unwrap()[0]["attachment_id"]
        .as_str()
        .or(added.as_array().unwrap()[0]["id"].as_str())
        .unwrap_or_else(|| panic!("{added}"))
        .to_owned();
    let at = quiet(&control).await;
    command(
        &control,
        Command::AttachmentRemove(AttachmentRemoveArgs {
            thread_id: Some(t.clone()),
            attachment_id: id,
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn filter_of_sixty_four_returns_exactly_those_and_the_cursor_skips_other_threads() {
    let (_root, owner, control, _receive, server) = fixture().await;
    let base = baseline(&control).await;
    let mut created = Vec::new();
    for _ in 0..70 {
        created.push(thread(&control).await);
    }
    let wanted: Vec<&str> = created[..64].iter().map(String::as_str).collect();
    let result = ev(&control, Some(&base), &wanted, 0).await;
    // One entry per Thread, so a 64-ID filter can never need a second page.
    assert_eq!(ids(&result), created[..64]);
    assert_eq!(result["more"], false);
    // The cursor moved past the six unfiltered Threads: they are not reported later.
    let again = ev(&control, Some(&cursor(&result)), &[], 0).await;
    assert_eq!(again["status"], "timeout");
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_run_is_announced() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    send(&control, &t, "first").await;
    let first = incoming(&control, &mut receive).await;
    let run = text(&control, "SELECT id FROM run WHERE thread_id=?1", &t).await;
    let at = quiet(&control).await;
    command(
        &control,
        Command::RunStop(shellboy::protocol::RunStopTarget::exact(run)),
    )
    .await
    .unwrap();
    // The stop is announced without waiting for the reply grace period. `stopping` can be
    // brief, so either saved state counts: a client reading after the hint may see `stopped`.
    until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*) FROM run WHERE thread_id=?1 AND state IN ('stopping','stopped')",
    )
    .await;
    drop(first);
    close(control, owner, server).await;
}

/// The final `stopped` commit has its own hint. While a database job holds the worker no
/// commit can happen and `events.wait` still answers, so the cursor taken there is past every
/// earlier hint and before the `stopped` commit. Only a hint from after the release can end
/// the poll. If the Run already passed `stopping` before the hold, that round proves nothing
/// and another Thread tries again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopped_transition_has_its_own_hint() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let mut exercised = false;
    for _ in 0..16 {
        let t = thread(&control).await;
        send(&control, &t, "first").await;
        let first = incoming(&control, &mut receive).await;
        let run = text(&control, "SELECT id FROM run WHERE thread_id=?1", &t).await;
        command(
            &control,
            Command::RunStop(shellboy::protocol::RunStopTarget::exact(run.clone())),
        )
        .await
        .unwrap();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (entered, state) = tokio::sync::oneshot::channel();
        let hold = {
            let control = control.clone();
            tokio::spawn(async move {
                control
                    .store
                    .database
                    .call(move |db| {
                        let state: String =
                            db.query_row("SELECT state FROM run WHERE id=?1", [run], |r| r.get(0))?;
                        let holding = state == "stopping";
                        let _ = entered.send(state);
                        if holding {
                            let _ = released.recv();
                        }
                        Ok(())
                    })
                    .await
            })
        };
        if watchdog("database hold", state).await.unwrap().unwrap() == "stopping" {
            let at = quiet(&control).await;
            release.send(()).unwrap();
            until_saved(
                &control,
                &at,
                &t,
                "SELECT count(*) FROM run WHERE thread_id=?1 AND state='stopped'",
            )
            .await;
            exercised = true;
        }
        watchdog("database hold end", hold)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        drop(first);
        if exercised {
            break;
        }
    }
    assert!(exercised, "no round held a Run in stopping");
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reply_settlement_is_announced() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let sent = command(
        &control,
        Command::MessageAsk(shellboy::protocol::MessageAskArgs {
            answer_schema: None,
            to: None,
            human: false,
            sender_label: None,

            thread_id: Some(t.clone()),
            text: "please reply".into(),
            deliver: Deliver::Next,
        }),
    )
    .await
    .unwrap();
    let id = sent["message_id"].as_str().unwrap().to_owned();
    let request = incoming(&control, &mut receive).await;
    // As in tests/reply.rs: mark the message admitted so that a reply is eligible.
    {
        let id = id.clone();
        control
            .store
            .database
            .call(move |db| {
                db.execute("UPDATE receipt SET state='applied',path_admission='admitted' WHERE message_node_id=?1", [&id])?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let at = quiet(&control).await;
    command(
        &control,
        Command::MessageReply(MessageReplyArgs::Text {
            message_id: id.clone(),
            text: "the reply".into(),
            sender_label: None,
        }),
    )
    .await
    .unwrap();
    advanced(&control, &at, &t).await;
    request.reply.send((200, answer("done"))).unwrap();
    settled(&control, &t).await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recovery_wait_and_retry_are_announced() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let at = quiet(&control).await;
    send(&control, &t, "will fail").await;
    incoming(&control, &mut receive)
        .await
        .reply
        .send((500, json!({"error":{"message":"fixture server error"}})))
        .unwrap();
    let at = until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*) FROM turn WHERE thread_id=?1 AND state='recovery_wait'",
    )
    .await;
    let run = text(&control, "SELECT id FROM run WHERE thread_id=?1", &t).await;
    command(
        &control,
        Command::RunRetry(shellboy::protocol::RunRetryArgs::exact(run)),
    )
    .await
    .unwrap();
    let request = incoming(&control, &mut receive).await;
    request.reply.send((200, answer("recovered"))).unwrap();
    until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*) FROM turn WHERE thread_id=?1 AND state='completed'",
    )
    .await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_shell_exit_after_the_answer_is_announced() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let start = quiet(&control).await;
    send(&control, &t, "start background work").await;
    incoming(&control, &mut receive).await.reply.send((200, json!({"id":"r1","status":"completed","output":[{"type":"function_call","id":"i1","call_id":"c1","name":"shell","arguments":json!({"command":"sleep 1","background":true}).to_string()}]}))).unwrap();
    incoming(&control, &mut receive)
        .await
        .reply
        .send((200, answer("started")))
        .unwrap();
    // The Turn answers while the Run stays live for the owned background shell; its exit
    // later creates a second Turn (the collector's changed() announces the committed exit).
    let at = until_saved(
        &control,
        &start,
        &t,
        "SELECT count(*) FROM turn WHERE thread_id=?1 AND state='completed'",
    )
    .await;
    until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*)/2 FROM turn WHERE thread_id=?1",
    )
    .await;
    // The exit is delivered to the model as a new Turn; finish it.
    incoming(&control, &mut receive)
        .await
        .reply
        .send((200, answer("noted")))
        .unwrap();
    settled(&control, &t).await;
    close(control, owner, server).await;
}

/// F1 regression: a Turn created from queued input must be announced when `next()` commits,
/// not later at `admit_attempt`, which the provider rate gate (another Thread's 429) can delay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turn_created_from_queued_input_is_announced_while_the_rate_gate_is_held() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let a = thread(&control).await;
    let b = thread(&control).await;
    send(&control, &a, "one").await;
    let first = incoming(&control, &mut receive).await;
    command(
        &control,
        Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,

            human: false,
            sender_label: None,
            thread_id: Some(a.clone()),
            text: "queued".into(),
            deliver: Deliver::Complete,
        }),
    )
    .await
    .unwrap();
    // Another Thread's 429 holds the shared rate gate.
    let before_limit = quiet(&control).await;
    send(&control, &b, "gate").await;
    incoming(&control, &mut receive)
        .await
        .reply
        .send((429, json!({"error":{"message":"fixture rate limit"}})))
        .unwrap();
    // Wait until the 429 is processed (the gate is set before the Turn leaves running).
    until_saved(
        &control,
        &before_limit,
        &b,
        "SELECT count(*) FROM turn WHERE thread_id=?1 AND state='recovery_wait'",
    )
    .await;
    let at = quiet(&control).await;
    first.reply.send((200, answer("first answer"))).unwrap();
    // The gate holds the next request for tens of seconds; the Turn must be announced
    // at its commit, long before that (a guard against a delayed hint, not a latency promise).
    until_saved_within(
        &control,
        &at,
        &a,
        "SELECT count(*)/2 FROM turn WHERE thread_id=?1",
        5_000,
    )
    .await;
    drop(receive);
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn archive_unarchive_and_auto_unarchive_by_a_new_run_are_announced() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let archive_args = || ThreadArchiveArgs {
        thread_ids: vec![t.clone()],
        descendants: false,
    };
    let archived = "SELECT count(*) FROM thread WHERE id=?1 AND archived_at IS NOT NULL";
    let at = quiet(&control).await;
    command(&control, Command::ThreadArchive(archive_args()))
        .await
        .unwrap();
    let at = until_saved(&control, &at, &t, archived).await;
    command(&control, Command::ThreadUnarchive(archive_args()))
        .await
        .unwrap();
    until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*) FROM thread WHERE id=?1 AND archived_at IS NULL",
    )
    .await;
    // A new Run on an archived idle Thread unarchives it; the saved change is announced.
    let at = quiet(&control).await;
    command(&control, Command::ThreadArchive(archive_args()))
        .await
        .unwrap();
    let at = until_saved(&control, &at, &t, archived).await;
    send(&control, &t, "wake the archived thread").await;
    until_saved(
        &control,
        &at,
        &t,
        "SELECT count(*) FROM thread WHERE id=?1 AND archived_at IS NULL",
    )
    .await;
    incoming(&control, &mut receive)
        .await
        .reply
        .send((200, answer("ok")))
        .unwrap();
    settled(&control, &t).await;
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn owner_artifact_scheme_list_includes_archived_and_follows_current_version() {
    use shellboy::protocol::{ArtifactAddArgs, ArtifactListArgs, ArtifactUpdateArgs};
    let (_root, owner, control, receive, server) = fixture().await;
    let a = thread(&control).await;
    let b = thread(&control).await;
    let gone = thread(&control).await;
    let add = async |id: &str| {
        command(
            &control,
            Command::ArtifactAdd(ArtifactAddArgs {
                thread_id: id.into(),
                uri: "Shellboy-App:/app".into(),
                title: "App".into(),
                mime: None,
            }),
        )
        .await
        .unwrap()
    };
    let first = add(&a).await;
    add(&b).await;
    add(&gone).await;
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            thread_id: gone,
            descendants: false,
            preview_marker: None,
        }),
    )
    .await
    .unwrap();
    let list = async |scheme: &str, cursor, limit| {
        command(
            &control,
            Command::ArtifactList(ArtifactListArgs {
                thread_id: None,
                scheme: Some(scheme.into()),
                cursor,
                limit,
            }),
        )
        .await
        .unwrap()
    };
    let page = list("SHELLBOY-APP", None, 1).await;
    assert_eq!(page["filters"], json!({"scheme":"shellboy-app"}));
    let next = list(
        "shellboy-app",
        Some(page["next_cursor"].as_str().unwrap().into()),
        1,
    )
    .await;
    let rows = [&page["items"][0], &next["items"][0]];
    let mut threads = rows.map(|item| item["thread_id"].as_str().unwrap());
    threads.sort_unstable();
    let mut expected = [a.as_str(), b.as_str()];
    expected.sort_unstable();
    assert_eq!(threads, expected);
    assert!(rows.iter().all(|item| item.get("owner_title").is_none()));
    assert!(next["next_cursor"].is_null());
    command(
        &control,
        Command::ThreadArchive(ThreadArchiveArgs {
            thread_ids: vec![b.clone()],
            descendants: false,
        }),
    )
    .await
    .unwrap();
    command(
        &control,
        Command::ArtifactUpdate(ArtifactUpdateArgs {
            artifact_id: first["artifact_id"].as_str().unwrap().into(),
            uri: "file:///page".into(),
            title: None,
            mime: None,
        }),
    )
    .await
    .unwrap();
    let remaining = list("shellboy-app", None, 32).await;
    assert_eq!(remaining["items"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["items"][0]["thread_id"], b);
    assert_eq!(
        list("file", None, 32).await["items"][0]["artifact_id"],
        first["artifact_id"]
    );
    drop(receive);
    close(control, owner, server).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn coverage_continuation_refusals_distinguish_size_and_initial_selection() {
    let (_root, owner, control, _receive, server) = fixture().await;
    for (coverage, token, code) in [
        (true, "not a cursor".into(), ErrorCode::CursorExpired),
        (true, "x".repeat(4097), ErrorCode::InputLimit),
        (false, "not a cursor".into(), ErrorCode::InvalidArgument),
    ] {
        let response = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::IndexStatus(shellboy::protocol::IndexStatusArgs {
                    coverage,
                    coverage_cursor: Some(token),
                    ..Default::default()
                }),
            ))
            .await;
        assert_eq!(response.error.unwrap().code, code);
    }
    close(control, owner, server).await;
}

#[tokio::test]
async fn deleting_parent_publishes_the_surviving_child_whose_mark_is_removed() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let parent = thread(&control).await;
    send(&control, &parent, "branch point").await;
    incoming(&control, &mut receive)
        .await
        .reply
        .send((200, answer("parent continues")))
        .unwrap();
    settled(&control, &parent).await;
    let anchor = text(
        &control,
        "SELECT n.id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.kind='user' ORDER BY p.ordinal LIMIT 1",
        &parent,
    )
    .await;
    let forked = command(
        &control,
        Command::ThreadFork(ThreadForkArgs {
            agents: None,
            thread_id: parent.clone(),
            node_id: anchor.clone(),
            cwd: None,
        }),
    )
    .await
    .unwrap();
    let child = forked["thread_id"].as_str().unwrap();
    let page = async || {
        let window = command(
            &control,
            Command::HistoryWindow(shellboy::protocol::HistoryWindowArgs {
                include_placement: false,
                outstanding_operation_ids: Vec::new(),
                terminal_reply_id: None,
                include_observation: false,
                observe_node_ids: Vec::new(),
                thread_id: child.into(),
                items: true,
                ordinal: None,
                node_id: Some(anchor.clone()),
                expect_node_id: None,
                before: 0,
                after: 0,
                excerpt_chars: 0,
            }),
        )
        .await
        .unwrap();
        let ordinal = window["items"][0]["selection"]["ordinal"].as_u64().unwrap();
        command(
            &control,
            Command::ThreadBranches(shellboy::protocol::ThreadBranchesArgs {
                thread_id: Some(child.into()),
                limit: 50,
                cursor: None,
                revision: Some(window["revision"].as_u64().unwrap()),
                range: Some(shellboy::protocol::BranchMarkRange {
                    first_ordinal: ordinal,
                    last_ordinal: ordinal,
                }),
            }),
        )
        .await
        .unwrap()
    };
    let before = page().await;
    assert_eq!(before["marks"][0]["node_id"], anchor);
    assert_eq!(before["marks"][0]["role"], "fork");
    let at = baseline(&control).await;
    command(
        &control,
        Command::ThreadDelete(ThreadDeleteArgs {
            thread_id: parent.clone(),
            descendants: false,
            preview_marker: None,
        }),
    )
    .await
    .unwrap();
    let change = ev(&control, Some(&at), &[&parent, child], 0).await;
    let changed = ids(&change);
    assert!(
        changed.contains(&parent) && changed.iter().any(|id| id == child),
        "{change}"
    );
    assert_eq!(page().await["marks"], json!([]));
    close(control, owner, server).await;
}

#[tokio::test]
async fn parent_only_resume_receives_membership_hints_without_replayed_images() {
    let (_directory, owner, control, _receive, server) = fixture().await;
    let parent = thread(&control).await;
    let list = || {
        Command::ThreadList(ThreadListArgs {
            thread_ids: Some(vec![parent.clone()]),
            ..Default::default()
        })
    };
    let baseline = command(&control, list()).await.unwrap();
    assert_eq!(baseline["items"][0]["has_children"], false);
    let from = cursor(&baseline);

    let child = command(
        &control,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: Some(parent.clone()),
        }),
    )
    .await
    .unwrap();
    let page = advanced(&control, &from, &parent).await;
    assert_eq!(page["changes"][0]["thread_id"], parent);
    assert!(page["changes"][0].get("summary").is_none());
    assert_eq!(
        command(&control, list()).await.unwrap()["items"][0]["has_children"],
        true
    );
    let child = child["thread_id"].as_str().unwrap();
    let archive = || ThreadArchiveArgs {
        thread_ids: vec![child.to_owned()],
        descendants: false,
    };
    let mut at = cursor(&page);
    for (mutation, has_children) in [
        (Command::ThreadArchive(archive()), false),
        (Command::ThreadUnarchive(archive()), true),
        (
            Command::ThreadDelete(ThreadDeleteArgs {
                thread_id: child.to_owned(),
                descendants: false,
                preview_marker: None,
            }),
            false,
        ),
    ] {
        command(&control, mutation).await.unwrap();
        let change = advanced(&control, &at, &parent).await;
        assert_eq!(
            command(&control, list()).await.unwrap()["items"][0]["has_children"],
            has_children
        );
        at = cursor(&change);
    }
    close(control, owner, server).await;
}

#[tokio::test]
async fn ignored_reply_marks_stopping_sender_without_a_driver_wake() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path(), "http://127.0.0.1:1").await;
    let control = Control::new(&owner, root.path().into());
    owner.db.call(|db| {
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES
                ('sender','/','','fixture','fixture','now'),('recipient','/','','fixture','fixture','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('stopping-run','sender','stopping','now');
            INSERT INTO node(id,kind,created_at,payload_json) VALUES('ask','user','now','{}');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES
                ('ask','ask','{"kind":"model","instance_id":"owner","thread_id":"sender","run_id":"stopping-run","turn_id":"t","execution_id":"e"}','recipient','ask','applied','now','{"to_human":true,"ask_name":"fixture","reply":{"state":"pending"}}');
        "#)?;
        Ok(())
    }).await.unwrap();
    let before = baseline(&control).await;
    command(
        &control,
        Command::MessageIgnore(MessageIgnoreArgs {
            message_id: "ask".into(),
        }),
    )
    .await
    .unwrap();
    let page = ev(&control, Some(&before), &["sender"], 0).await;
    assert_eq!(ids(&page), ["sender"]);
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn active_baseline_fences_running_and_completed_membership() {
    let (_root, owner, control, mut receive, server) = fixture().await;
    let t = thread(&control).await;
    let read = || async {
        command(
            &control,
            Command::ThreadActive(shellboy::protocol::ThreadActiveArgs {}),
        )
        .await
        .unwrap()
    };
    let empty = read().await;
    assert_eq!(empty["coverage"], "complete");
    assert_eq!(empty["items"], json!([]));
    send(&control, &t, "start work").await;
    let request = incoming(&control, &mut receive).await;
    let active = read().await;
    assert_eq!(active["coverage"], "complete");
    assert_eq!(active["items"].as_array().unwrap().len(), 1);
    assert_eq!(active["items"][0]["thread_id"], t);
    assert_eq!(active["items"][0]["active"], true);
    let missed = ev(&control, Some(&cursor(&empty)), &[], 0).await;
    assert_eq!(ids(&missed).as_slice(), std::slice::from_ref(&t));
    assert!(missed["changes"][0].get("summary").is_none());
    request.reply.send((200, answer("finished"))).unwrap();
    run_settled(&control, &t).await;
    let resumed = ev(&control, Some(&cursor(&active)), &[], 0).await;
    assert_eq!(resumed["status"], "changed");
    assert_eq!(ids(&resumed).as_slice(), std::slice::from_ref(&t));
    let completed_change = &resumed["changes"][0];
    assert!(completed_change.get("summary").is_none(), "{resumed}");
    assert!(completed_change.get("active").is_none(), "{resumed}");
    assert_ne!(completed_change["active_unchanged"], true, "{resumed}");
    let complete = read().await;
    assert_eq!(complete["coverage"], "complete");
    assert_eq!(complete["items"], json!([]));
    assert_ne!(cursor(&complete), cursor(&active));
    close(control, owner, server).await;
}

#[tokio::test]
async fn active_baseline_ignores_superseded_failures_and_refuses_member_overflow() {
    let root = tempfile::tempdir().unwrap();
    let owner = owner(root.path(), "http://127.0.0.1:1").await;
    let control = Control::new(&owner, root.path().into());
    owner.db.call(|db| {
        db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<201)
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) SELECT 'historical-'||i,'/','','p','m','3' FROM n;
            INSERT INTO run(id,thread_id,state,created_at) SELECT 'failed-'||id,id,'failed','1' FROM thread;
            INSERT INTO run(id,thread_id,state,created_at) SELECT 'complete-'||id,id,'completed','2' FROM thread;")?;
        Ok(())
    }).await.unwrap();
    let read = || {
        command(
            &control,
            Command::ThreadActive(shellboy::protocol::ThreadActiveArgs {}),
        )
    };
    let empty = read().await.unwrap();
    assert_eq!(empty["coverage"], "complete");
    assert_eq!(empty["items"], json!([]));
    assert!(empty["change_cursor"].is_string());
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO run(id,thread_id,state,created_at) SELECT 'active-'||id,id,'live','3' FROM thread;")?;
        Ok(())
    }).await.unwrap();
    assert_eq!(read().await.unwrap(), json!({"coverage":"incomplete"}));
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
