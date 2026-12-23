//! Re-parenting (#222 stage 2): `thread set --parent`. Only the parent column and
//! `revision` change; live Runs keep their stored owner; both parents and the moved
//! Thread are reported as changed; cycles and unbounded chains are refused.
use serde_json::{Value, json};
use shellboy::{config::Config, control::db::Store, protocol::*, storage::DbWorker};
use shellboy_protocol::thread_reply::ThreadListPage;
use std::sync::Arc;
use tempfile::TempDir;

async fn store() -> (TempDir, Store) {
    let directory = tempfile::tempdir().unwrap();
    let database = DbWorker::open_with_manual_quiet(directory.path().join("db"))
        .await
        .unwrap();
    let config = Config::parse(
        r#"
        default_connection="test"
        default_model="fixture"
        [connections.test]
        base_url="http://127.0.0.1:1/v1"
        default_effort="custom"
    "#,
    )
    .unwrap();
    let cwd = directory.path().join("project");
    (
        directory,
        Store::new(database, Arc::new(config), cwd, "instance".into()),
    )
}
fn request(command: Command) -> Request {
    Request::new(format!("instance.0:{}", uuid::Uuid::new_v4()), command)
}
async fn run(store: &Store, command: Command) -> Result<Value, ApiError> {
    store
        .execute(request(command), None)
        .await
        .map(|result| result.result)
}
async fn create(store: &Store, parent: Option<&str>) -> String {
    let value = run(
        store,
        Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: parent.map(str::to_owned),
        }),
    )
    .await
    .unwrap();
    value["thread_id"].as_str().unwrap().to_owned()
}
fn set_parent(thread: &str, parent: &str) -> Command {
    Command::ThreadSet(Box::new(ThreadSetArgs {
        thread_id: Some(thread.into()),
        parent_thread_id: Some(parent.into()),
        ..Default::default()
    }))
}
async fn parent_of(store: &Store, id: &str) -> Option<String> {
    let id = id.to_owned();
    store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT parent_thread_id FROM thread WHERE id=?1",
                [id],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap()
}
async fn text(store: &Store, id: &str, sql: &'static str) -> String {
    let id = id.to_owned();
    store
        .database
        .call(move |db| Ok(db.query_row(sql, [id], |row| row.get::<_, String>(0))?))
        .await
        .unwrap()
}
async fn revision(store: &Store, id: &str) -> i64 {
    text(
        store,
        id,
        "SELECT CAST(revision AS TEXT) FROM thread WHERE id=?1",
    )
    .await
    .parse()
    .unwrap()
}
fn send(thread: &str, text: &str) -> Command {
    Command::MessageSend(MessageSendArgs {
        max_model_requests: None,
        resume_recovery: false,

        human: false,
        sender_label: None,
        deliver: Deliver::Next,
        thread_id: Some(thread.into()),
        text: text.into(),
    })
}
fn origin(thread: &str, run: &str, turn: &str) -> Origin {
    Origin {
        instance_id: "instance".into(),
        thread_id: thread.into(),
        run_id: run.into(),
        turn_id: turn.into(),
        execution_id: "execution-fixture".into(),
        token: "fixture-token".into(),
    }
}

#[tokio::test]
async fn move_and_detach_change_only_the_parent_and_never_updated_at() {
    let (_dir, store) = store().await;
    let (a, b, t) = (
        create(&store, None).await,
        create(&store, None).await,
        create(&store, None).await,
    );
    let stamp = "2026-11-01T00:00:00Z";
    store
        .database
        .call({
            let t = t.clone();
            move |db| {
                db.execute(
                    "UPDATE thread SET updated_at=?2 WHERE id=?1",
                    [t, stamp.into()],
                )?;
                Ok(())
            }
        })
        .await
        .unwrap();
    let before = revision(&store, &t).await;
    let attached = store
        .execute(request(set_parent(&t, &a)), None)
        .await
        .unwrap();
    assert_eq!(attached.changed_threads, [t.clone(), a.clone()]);
    assert_eq!(attached.result["parent_thread_id"], json!(a));
    assert_eq!(
        attached.result["parent_change"]["previous_parent_id"],
        Value::Null
    );
    assert_eq!(attached.result["parent_change"]["live_run_id"], Value::Null);
    assert!(attached.quiet_wake_threads.is_empty());
    assert_eq!(parent_of(&store, &t).await.as_deref(), Some(a.as_str()));
    assert_eq!(revision(&store, &t).await, before + 1);
    assert_eq!(
        text(&store, &t, "SELECT updated_at FROM thread WHERE id=?1").await,
        stamp,
        "organization does not move the list position"
    );
    // Old parent, new parent and the moved Thread are all reported.
    let moved = store
        .execute(request(set_parent(&t, &b)), None)
        .await
        .unwrap();
    assert_eq!(moved.changed_threads, [t.clone(), a.clone(), b.clone()]);
    assert_eq!(
        moved.result["parent_change"]["previous_parent_id"],
        json!(a)
    );
    // Same parent again: nothing to publish, nothing recorded.
    let events = |store: &Store| {
        let t = t.clone();
        let db = store.database.clone();
        async move {
            db.call(move |db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.kind')='thread_parent'",
                    [t],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(events(&store).await, 2);
    let same = store
        .execute(request(set_parent(&t, &b)), None)
        .await
        .unwrap();
    assert!(same.changed_threads.is_empty());
    assert_eq!(events(&store).await, 2);
    // An empty string detaches.
    let detached = store
        .execute(request(set_parent(&t, "")), None)
        .await
        .unwrap();
    assert_eq!(detached.changed_threads, [t.clone(), b.clone()]);
    assert!(parent_of(&store, &t).await.is_none());
    assert_eq!(detached.result["parent_thread_id"], Value::Null);
    assert_eq!(
        text(&store, &t, "SELECT updated_at FROM thread WHERE id=?1").await,
        stamp
    );
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn the_same_operation_id_replays_without_a_second_move() {
    let (_dir, store) = store().await;
    let (a, t) = (create(&store, None).await, create(&store, None).await);
    let op = request(set_parent(&t, &a));
    let first = store.execute(op.clone(), None).await.unwrap();
    let revision_after = revision(&store, &t).await;
    // Another move in between must not be undone or redone by the replay.
    let other = create(&store, None).await;
    run(&store, set_parent(&t, &other)).await.unwrap();
    let replay = store.execute(op, None).await.unwrap();
    assert_eq!(replay.result, first.result);
    assert!(replay.changed_threads.is_empty());
    assert_eq!(parent_of(&store, &t).await.as_deref(), Some(other.as_str()));
    assert_eq!(revision(&store, &t).await, revision_after + 1);
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn cycles_missing_and_deleted_parents_are_refused_without_a_change() {
    let (_dir, store) = store().await;
    let a = create(&store, None).await;
    let b = create(&store, Some(&a)).await;
    let c = create(&store, Some(&b)).await;
    for (thread, parent) in [(&a, &a), (&a, &b), (&a, &c), (&b, &c)] {
        let error = run(&store, set_parent(thread, parent)).await.unwrap_err();
        assert_eq!(
            error.code,
            ErrorCode::InvalidState,
            "{thread} under {parent}"
        );
    }
    assert!(parent_of(&store, &a).await.is_none());
    assert_eq!(parent_of(&store, &b).await.as_deref(), Some(a.as_str()));
    let missing = run(&store, set_parent(&c, "no-such-thread"))
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::ThreadNotFound);
    let gone = create(&store, None).await;
    run(
        &store,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: gone.clone(),
            descendants: false,
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        run(&store, set_parent(&c, &gone)).await.unwrap_err().code,
        ErrorCode::ThreadNotFound
    );
    assert_eq!(
        run(&store, set_parent("no-such-thread", &a))
            .await
            .unwrap_err()
            .code,
        ErrorCode::ThreadNotFound
    );
    // Valid moves inside the tree still work: a subtree can move as a unit.
    let d = create(&store, None).await;
    run(&store, set_parent(&b, &d)).await.unwrap();
    assert_eq!(parent_of(&store, &c).await.as_deref(), Some(b.as_str()));
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reparent_rejects_a_stored_ancestor_cycle_without_moving_the_thread() {
    let (_dir, store) = store().await;
    let top = create(&store, None).await;
    // A cycle already stored above the new parent (corrupt data) cannot loop the write.
    store
        .database
        .call(|db| {
            for (id, parent) in [("loop-a", None), ("loop-b", Some("loop-a"))] {
                db.execute(
                    "INSERT INTO thread(id,parent_thread_id,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,?2,'/','','test','fixture','now')",
                    rusqlite::params![id, parent],
                )?;
            }
            db.execute("UPDATE thread SET parent_thread_id='loop-b' WHERE id='loop-a'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let looped = run(&store, set_parent(&top, "loop-a")).await.unwrap_err();
    assert_eq!(looped.code, ErrorCode::InputLimit);
    assert!(parent_of(&store, &top).await.is_none());
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn moving_a_live_thread_changes_organization_without_run_ownership() {
    let (_dir, store) = store().await;
    let (old, new) = (create(&store, None).await, create(&store, None).await);
    let child = create(&store, Some(&old)).await;
    let started = |thread: &str| {
        let command = send(thread, "work");
        let store = &store;
        async move { run(store, command).await.unwrap() }
    };
    let old_run = started(&old).await;
    let new_run = started(&new).await;
    let old_origin = origin(
        &old,
        old_run["run_id"].as_str().unwrap(),
        old_run["turn_id"].as_str().unwrap(),
    );
    let new_origin = origin(
        &new,
        new_run["run_id"].as_str().unwrap(),
        new_run["turn_id"].as_str().unwrap(),
    );
    // The old parent delegates: the child's Run is owned by the old parent's Run.
    let delegated = store
        .execute(request(send(&child, "delegated")), Some(old_origin.clone()))
        .await
        .unwrap()
        .result;
    let child_run = delegated["run_id"].as_str().unwrap().to_owned();
    // Move the busy child: allowed, and the live Run is reported with its old owner.
    let moved = store
        .execute(request(set_parent(&child, &new)), None)
        .await
        .unwrap();
    assert_eq!(
        moved.changed_threads,
        [child.clone(), old.clone(), new.clone()]
    );
    assert_eq!(
        moved.result["parent_change"]["live_run_id"],
        json!(child_run)
    );
    assert!(
        moved.result["parent_change"]
            .get("live_run_owner_run_id")
            .is_none()
    );
    // The new parent may send while the old live Run keeps its stored owner.
    let accepted = store
        .execute(request(send(&child, "from new")), Some(new_origin.clone()))
        .await
        .unwrap();
    assert_eq!(accepted.result["assignment"], json!("existing_turn"));
    // Stopping the old owner's Run cascades to the child Run it still owns, although the
    // child no longer has it as parent.
    let stopped = store
        .execute(
            request(Command::RunStop(shellboy::protocol::RunStopTarget::exact(
                old_run["run_id"].as_str().unwrap().into(),
            ))),
            Some(old_origin.clone()),
        )
        .await
        .unwrap();
    assert!(
        !stopped.stop_runs.contains(&child_run),
        "stop must not cascade through old or current Thread parentage: {:?}",
        stopped.stop_runs
    );
    // Once the Run has ended, the new parent's send starts a Run it owns.
    store
        .database
        .call({
            let run = child_run.clone();
            move |db| {
                db.execute(
                    "UPDATE turn SET state='stopped',ended_at='now' WHERE run_id=?1",
                    [&run],
                )?;
                db.execute(
                    "UPDATE run SET state='stopped',ended_at='now' WHERE id=?1",
                    [&run],
                )?;
                Ok(())
            }
        })
        .await
        .unwrap();
    let next = store
        .execute(request(send(&child, "from new")), Some(new_origin))
        .await
        .unwrap()
        .result;
    assert_eq!(next["assignment"], json!("new_run"));
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_pending_reply_is_delivered_to_its_sender_after_the_recipient_moves() {
    let (_dir, store) = store().await;
    let (sender, other) = (create(&store, None).await, create(&store, None).await);
    let recipient = create(&store, Some(&sender)).await;
    let started = run(&store, send(&sender, "work")).await.unwrap();
    let from = origin(
        &sender,
        started["run_id"].as_str().unwrap(),
        started["turn_id"].as_str().unwrap(),
    );
    let asked = store
        .execute(
            request(Command::MessageAsk(shellboy::protocol::MessageAskArgs {
                answer_schema: None,
                to: None,
                human: false,
                sender_label: None,

                deliver: Deliver::Next,
                thread_id: Some(recipient.clone()),
                text: "answer please".into(),
            })),
            Some(from),
        )
        .await
        .unwrap()
        .result;
    let message_id = asked["message_id"].as_str().unwrap().to_owned();
    run(&store, set_parent(&recipient, &other)).await.unwrap();
    let pending = run(
        &store,
        Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: message_id.clone(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(pending["reply"]["state"], json!("pending"));
    assert_eq!(pending["thread_id"], json!(recipient));
    // The recipient's input is applied and the sender's Run has ended; the reply is
    // addressed by the receipt's recorded sender, not by the (changed) parent.
    store
        .database
        .call({
            let (message_id, sender_run) = (
                message_id.clone(),
                started["run_id"].as_str().unwrap().to_owned(),
            );
            move |db| {
                db.execute("UPDATE receipt SET state='applied',path_admission='admitted' WHERE message_node_id=?1", [&message_id])?;
                db.execute("UPDATE run SET state='completed',ended_at='now' WHERE id=?1", [&sender_run])?;
                db.execute("UPDATE turn SET state='completed',ended_at='now' WHERE run_id=?1", [&sender_run])?;
                Ok(())
            }
        })
        .await
        .unwrap();
    let reply = run(
        &store,
        Command::MessageReply(MessageReplyArgs::Text {
            message_id: message_id.clone(),
            text: "the answer".into(),
            sender_label: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(reply["delivery"]["thread_id"], json!(sender), "{reply}");
    assert_eq!(reply["delivery"]["assignment"], json!("new_run"));
    let answered = run(
        &store,
        Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: message_id.clone(),
        }),
    )
    .await
    .unwrap();
    assert_ne!(answered["reply"]["state"], json!("pending"), "{answered}");
    let other_inputs: i64 = {
        let other = other.clone();
        store
            .database
            .call(move |db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM receipt WHERE target_thread_id=?1",
                    [other],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap()
    };
    assert_eq!(other_inputs, 0, "the new parent received nothing");
    store.database.shutdown().await.unwrap();
}

async fn selected_threads(store: &Store, root: &str) -> i64 {
    run(
        store,
        Command::UsageGet(UsageGetArgs {
            thread_id: Some(root.into()),
            include_children: true,
            ..Default::default()
        }),
    )
    .await
    .unwrap()["selected_threads"]
        .as_i64()
        .unwrap()
}

#[tokio::test]
async fn usage_with_children_and_guarded_delete_follow_the_current_tree() {
    let (_dir, store) = store().await;
    let (a, b) = (create(&store, None).await, create(&store, None).await);
    let child = create(&store, Some(&a)).await;
    assert_eq!(selected_threads(&store, &a).await, 2);
    assert_eq!(selected_threads(&store, &b).await, 1);
    // A delete preview of the old subtree goes stale when the child moves away.
    let preview = run(
        &store,
        Command::ThreadDeletePreview(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: a.clone(),
            descendants: true,
        }),
    )
    .await
    .unwrap();
    let marker: DeletionPreviewMarker =
        serde_json::from_value(preview["preview_marker"].clone()).unwrap();
    run(&store, set_parent(&child, &b)).await.unwrap();
    assert_eq!(selected_threads(&store, &a).await, 1);
    assert_eq!(selected_threads(&store, &b).await, 2);
    let stale = run(
        &store,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: Some(marker),
            thread_id: a.clone(),
            descendants: true,
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(stale.code, ErrorCode::PreviewStale);
    // Without a marker, deleting the old subtree leaves the moved child.
    run(
        &store,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: a.clone(),
            descendants: true,
        }),
    )
    .await
    .unwrap();
    assert_eq!(parent_of(&store, &child).await.as_deref(), Some(b.as_str()));
    store.database.shutdown().await.unwrap();
}

async fn thread_parent_events(store: &Store, id: &str) -> i64 {
    let id = id.to_owned();
    store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT count(*) FROM event WHERE target_thread_id=?1 AND json_extract(payload_ref_json,'$.kind')='thread_parent'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn combined_fields_apply_together_and_any_failure_rolls_the_move_back() {
    let (_dir, store) = store().await;
    let (a, child) = (create(&store, None).await, create(&store, None).await);
    let both = run(
        &store,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(child.clone()),
            parent_thread_id: Some(a.clone()),
            title: Some("renamed".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap();
    assert_eq!(both["title"], json!("renamed"));
    assert_eq!(parent_of(&store, &child).await.as_deref(), Some(a.as_str()));
    let revision_before = revision(&store, &child).await;
    // Invalid input is refused before any write.
    let invalid = run(
        &store,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(child.clone()),
            parent_thread_id: Some(String::new()),
            auto_compact_at: Some("-5".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidArgument);
    // A failure after the move has been applied inside the transaction rolls it back.
    let events_before = thread_parent_events(&store, &child).await;
    let failed = run(
        &store,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some(child.clone()),
            parent_thread_id: Some(String::new()),
            connection: Some("not-configured".into()),
            ..Default::default()
        })),
    )
    .await
    .unwrap_err();
    assert_eq!(failed.code, ErrorCode::ConfigInvalid);
    assert_eq!(parent_of(&store, &child).await.as_deref(), Some(a.as_str()));
    assert_eq!(revision(&store, &child).await, revision_before);
    assert_eq!(thread_parent_events(&store, &child).await, events_before);
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn thread_list_count_only_counts_direct_children_by_archive_mode() {
    use clap::Parser;
    let (directory, store) = store().await;
    let parent = create(&store, None).await;
    let _first = create(&store, Some(&parent)).await;
    let second = create(&store, Some(&parent)).await;
    let _grandchild = create(&store, Some(&second)).await;
    let archived = create(&store, Some(&parent)).await;
    run(
        &store,
        Command::ThreadArchive(ThreadArchiveArgs {
            thread_ids: vec![archived],
            descendants: false,
        }),
    )
    .await
    .unwrap();

    for (filters, total) in [
        (&[][..], 2),
        (&["--archived", "include"][..], 3),
        (&["--archived", "only"][..], 1),
    ] {
        let argv = [
            "shellboy",
            "thread",
            "list",
            "--parent",
            &parent,
            "--count-only",
        ];
        let cli =
            shellboy::cli::Cli::try_parse_from(argv.into_iter().chain(filters.iter().copied()))
                .unwrap();
        let command = cli.into_command(directory.path()).await.unwrap().unwrap();
        let Command::ThreadList(args) = &command else {
            panic!("expected thread.list")
        };
        let encoded = serde_json::to_value(args).unwrap();
        assert!(encoded.get("limit").is_none());
        assert!(encoded.get("order").is_none());
        let value = run(&store, command).await.unwrap();
        assert_eq!(value["total"], total);
        assert_eq!(value["items"], json!([]));
        assert!(value.get("next_cursor").is_none());
    }
    for (flag, value) in [("--limit", "50"), ("--order", "created")] {
        assert!(
            shellboy::cli::Cli::try_parse_from([
                "shellboy",
                "thread",
                "list",
                "--parent",
                &parent,
                "--count-only",
                flag,
                value,
            ])
            .is_err()
        );
    }
    let error = run(
        &store,
        Command::ThreadList(ThreadListArgs {
            parent: Some(parent),
            count_only: true,
            query: Some("work".into()),
            ..Default::default()
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn thread_list_pages_direct_children_of_current_parent() {
    let (directory, store) = store().await;
    let parent = create(&store, None).await;
    let older = create(&store, Some(&parent)).await;
    let other = create(&store, None).await;
    let moved = create(&store, Some(&other)).await;
    let newer = create(&store, Some(&parent)).await;
    let _grandchild = create(&store, Some(&newer)).await;
    let archived = create(&store, Some(&parent)).await;
    let archived_grandchild = create(&store, Some(&moved)).await;
    run(&store, set_parent(&moved, &parent)).await.unwrap();
    run(
        &store,
        Command::ThreadArchive(ThreadArchiveArgs {
            thread_ids: vec![archived.clone(), archived_grandchild],
            descendants: false,
        }),
    )
    .await
    .unwrap();

    use clap::Parser;
    let cli = shellboy::cli::Cli::try_parse_from([
        "shellboy", "thread", "list", "--parent", &parent, "--limit", "1",
    ])
    .unwrap();
    let Some(Command::ThreadList(args)) = cli.into_command(directory.path()).await.unwrap() else {
        panic!("expected thread.list");
    };
    let list = |args| async {
        run(&store, Command::ThreadList(args))
            .await
            .map(|value| serde_json::from_value::<ThreadListPage>(value).unwrap())
    };
    let visible = [&older, &newer, &moved];
    let unrestricted = list(ThreadListArgs::default()).await.unwrap();
    let expected = unrestricted
        .items
        .into_iter()
        .map(|item| item.thread_id)
        .filter(|id| visible.contains(&id))
        .collect::<Vec<_>>();
    assert_eq!(expected.len(), visible.len());
    let mut cursor = None;
    for id in expected {
        let page = list(ThreadListArgs {
            cursor,
            ..args.clone()
        })
        .await
        .unwrap();
        assert_eq!(
            page.items
                .iter()
                .map(|item| &item.thread_id)
                .collect::<Vec<_>>(),
            [&id]
        );
        assert_eq!(
            page.items[0].parent_thread_id.as_deref(),
            Some(parent.as_str())
        );
        cursor = page.next_cursor;
        if let Some(token) = &cursor {
            let error = list(ThreadListArgs {
                parent: Some(other.clone()),
                cursor: Some(token.clone()),
                ..args.clone()
            })
            .await
            .unwrap_err();
            assert_eq!(error.code, ErrorCode::CursorExpired);
        }
    }
    assert!(cursor.is_none());
    let only_archived = list(ThreadListArgs {
        archived: ArchivedFilter::Only,
        ..args.clone()
    })
    .await
    .unwrap();
    assert_eq!(
        only_archived
            .items
            .iter()
            .map(|item| &item.thread_id)
            .collect::<Vec<_>>(),
        [&archived]
    );
    for unsupported in [
        ThreadListArgs {
            order: Some(ThreadListOrder::Updated),
            ..args.clone()
        },
        ThreadListArgs {
            cwd: Some(directory.path().to_string_lossy().into_owned()),
            ..args.clone()
        },
    ] {
        assert_eq!(
            list(unsupported).await.unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
    for (archived, moved_has_children) in [
        (ArchivedFilter::Exclude, false),
        (ArchivedFilter::Include, true),
    ] {
        let page = list(ThreadListArgs {
            archived,
            limit: Some(DEFAULT_LIST_LIMIT),
            ..args.clone()
        })
        .await
        .unwrap();
        let has_children = |id: &str| {
            page.items
                .iter()
                .find(|item| item.thread_id == id)
                .unwrap()
                .has_children
        };
        assert!(!has_children(&older));
        assert!(has_children(&newer));
        assert_eq!(has_children(&moved), moved_has_children);
    }
    let missing = list(ThreadListArgs {
        parent: Some("missing-parent".into()),
        ..Default::default()
    })
    .await
    .unwrap_err();
    assert_eq!(missing.code, ErrorCode::ThreadNotFound);
}

#[tokio::test]
async fn thread_list_roots_places_rows_from_saved_facts_in_each_archive_selection() {
    use clap::Parser;
    let (directory, store) = store().await;
    // An old parent with newer descendants, and a plain independent root.
    let old_root = create(&store, None).await;
    let child = create(&store, Some(&old_root)).await;
    let grandchild = create(&store, Some(&child)).await;
    let plain = create(&store, None).await;
    // A live child of an archived parent.
    let archived_parent = create(&store, None).await;
    let live_child = create(&store, Some(&archived_parent)).await;
    // An archived child of a live parent.
    let live_parent = create(&store, None).await;
    let archived_child = create(&store, Some(&live_parent)).await;
    // A live child of a deleted parent.
    let deleted_parent = create(&store, None).await;
    let orphan = create(&store, Some(&deleted_parent)).await;
    run(
        &store,
        Command::ThreadArchive(ThreadArchiveArgs {
            thread_ids: vec![archived_parent.clone(), archived_child.clone()],
            descendants: false,
        }),
    )
    .await
    .unwrap();
    run(
        &store,
        Command::ThreadDelete(ThreadDeleteArgs {
            preview_marker: None,
            thread_id: deleted_parent.clone(),
            descendants: false,
        }),
    )
    .await
    .unwrap();

    let list = |args| async {
        run(&store, Command::ThreadList(args))
            .await
            .map(|value| serde_json::from_value::<ThreadListPage>(value).unwrap())
    };
    let ids = |page: &ThreadListPage| {
        page.items
            .iter()
            .map(|item| item.thread_id.clone())
            .collect::<Vec<_>>()
    };
    let cases = [
        (
            ArchivedFilter::Exclude,
            vec![&old_root, &plain, &live_child, &live_parent, &orphan],
            vec![&child, &grandchild],
        ),
        (
            ArchivedFilter::Only,
            vec![&archived_parent, &archived_child],
            vec![],
        ),
        (
            ArchivedFilter::Include,
            vec![&old_root, &plain, &archived_parent, &live_parent, &orphan],
            vec![&child, &grandchild, &live_child, &archived_child],
        ),
    ];
    for order in [ThreadListOrder::Created, ThreadListOrder::Updated] {
        for (archived, roots, nested) in &cases {
            let base = ThreadListArgs {
                archived: *archived,
                order: Some(order),
                ..Default::default()
            };
            // The unfiltered read fixes the order; roots is that order minus the nested rows.
            let everything = ids(&list(base.clone()).await.unwrap());
            assert_eq!(everything.len(), roots.len() + nested.len());
            let expected = everything
                .iter()
                .filter(|id| roots.contains(id))
                .cloned()
                .collect::<Vec<_>>();
            let whole = list(ThreadListArgs {
                roots: true,
                ..base.clone()
            })
            .await
            .unwrap();
            assert_eq!(ids(&whole), expected, "{archived:?} {order:?}");
            assert!(whole.next_cursor.is_none());
            // The cursor walks every root exactly once with one row per page.
            let mut walked = Vec::new();
            let mut cursor = None;
            loop {
                let page = list(ThreadListArgs {
                    roots: true,
                    limit: Some(1),
                    cursor,
                    ..base.clone()
                })
                .await
                .unwrap();
                assert!(page.items.len() <= 1);
                walked.extend(ids(&page));
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            assert_eq!(walked, expected, "{archived:?} {order:?} walk");
            // A roots cursor belongs to the roots read.
            let first = list(ThreadListArgs {
                roots: true,
                limit: Some(1),
                ..base.clone()
            })
            .await
            .unwrap();
            if let Some(token) = first.next_cursor {
                let error = list(ThreadListArgs {
                    limit: Some(1),
                    cursor: Some(token),
                    ..base.clone()
                })
                .await
                .unwrap_err();
                assert_eq!(error.code, ErrorCode::CursorExpired);
            }
        }
    }

    // Each nested row is reached from its parent's `--parent` read with the same selection.
    for (archived, parent, nested) in [
        (ArchivedFilter::Exclude, &old_root, &child),
        (ArchivedFilter::Exclude, &child, &grandchild),
        (ArchivedFilter::Include, &archived_parent, &live_child),
        (ArchivedFilter::Include, &live_parent, &archived_child),
        (ArchivedFilter::Only, &live_parent, &archived_child),
    ] {
        let children = list(ThreadListArgs {
            parent: Some(parent.clone()),
            archived,
            ..Default::default()
        })
        .await
        .unwrap();
        assert!(ids(&children).contains(nested), "{nested} under {parent}");
    }
    // `has_children` follows the same selection as the rows.
    let exclude = list(ThreadListArgs {
        roots: true,
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(exclude.filters.roots);
    assert!(!list(ThreadListArgs::default()).await.unwrap().filters.roots);
    let has_children = |id: &str| {
        exclude
            .items
            .iter()
            .find(|item| item.thread_id == id)
            .unwrap()
            .has_children
    };
    assert!(has_children(&old_root));
    assert!(!has_children(&live_parent));
    assert!(!has_children(&plain));

    // Row filters apply to the row itself: a tagged child under an untagged parent is not
    // listed, because it is not a root, and its parent does not match.
    run(
        &store,
        Command::ThreadTag(ThreadTagArgs {
            thread_ids: vec![child.clone(), plain.clone()],
            add: vec!["keep".into()],
            remove: Vec::new(),
        }),
    )
    .await
    .unwrap();
    for order in [ThreadListOrder::Created, ThreadListOrder::Updated] {
        let tagged = list(ThreadListArgs {
            roots: true,
            tags: vec!["keep".into()],
            order: Some(order),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(ids(&tagged), std::slice::from_ref(&plain), "{order:?}");
        let flat = list(ThreadListArgs {
            tags: vec!["keep".into()],
            order: Some(order),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(flat.items.len(), 2, "{order:?}");
    }

    // Combinations the filter does not define are refused with the input error.
    for refused in [
        ThreadListArgs {
            roots: true,
            parent: Some(old_root.clone()),
            ..Default::default()
        },
        ThreadListArgs {
            roots: true,
            parent: Some(old_root.clone()),
            count_only: true,
            ..Default::default()
        },
        ThreadListArgs {
            roots: true,
            thread_ids: Some(vec![old_root.clone()]),
            ..Default::default()
        },
    ] {
        assert_eq!(
            list(refused).await.unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
    assert!(
        shellboy::cli::Cli::try_parse_from([
            "shellboy", "thread", "list", "--roots", "--parent", &old_root,
        ])
        .is_err()
    );
    assert!(
        shellboy::cli::Cli::try_parse_from([
            "shellboy",
            "thread",
            "list",
            "--roots",
            "--parent",
            &old_root,
            "--count-only",
        ])
        .is_err()
    );
    // The CLI flag is the wire argument, omitted when absent.
    for (argv, roots) in [
        (&["shellboy", "thread", "list", "--roots"][..], true),
        (&["shellboy", "thread", "list"][..], false),
    ] {
        let cli = shellboy::cli::Cli::try_parse_from(argv).unwrap();
        let Some(Command::ThreadList(args)) = cli.into_command(directory.path()).await.unwrap()
        else {
            panic!("expected thread.list");
        };
        assert_eq!(args.roots, roots);
        assert_eq!(
            serde_json::to_value(&args).unwrap().get("roots").is_some(),
            roots
        );
    }
}

/// Rows with explicit times, so the order and the walk are exact.
async fn insert_rows(store: &Store, rows: String) {
    store
        .database
        .call(move |db| {
            db.execute_batch(&rows)?;
            Ok(())
        })
        .await
        .unwrap();
}

const THREAD: &str =
    "thread(id,cwd,agents_path,profile_id,model_id,updated_at,created_at,parent_thread_id)";

async fn roots_pages(store: &Store, order: ThreadListOrder, limit: u32) -> Vec<Vec<String>> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = run(
            store,
            Command::ThreadList(ThreadListArgs {
                roots: true,
                limit: Some(limit),
                order: Some(order),
                cursor,
                ..Default::default()
            }),
        )
        .await
        .map(|value| serde_json::from_value::<ThreadListPage>(value).unwrap())
        .unwrap();
        pages.push(page.items.into_iter().map(|item| item.thread_id).collect());
        cursor = page.next_cursor;
        if cursor.is_none() {
            return pages;
        }
    }
}

#[tokio::test]
async fn thread_list_roots_examine_a_bounded_window_across_a_long_run_of_children() {
    let (_directory, store) = store().await;
    let children = 2 * MAX_LIST_LIMIT + 50;
    insert_rows(
        &store,
        format!(
            "INSERT INTO {THREAD} VALUES('newer','/','','p','m','9000','9000',NULL),('older','/','','p','m','0010','0010',NULL);
             WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<{children})
             INSERT INTO {THREAD} SELECT printf('k%04d',x),'/','','p','m',printf('%04d',100+x),printf('%04d',100+x),'older' FROM n;"
        ),
    )
    .await;
    for order in [ThreadListOrder::Created, ThreadListOrder::Updated] {
        // The first root, then one window of skipped children per page, then the older root:
        // a page examines at most one window and continues from the last row it examined.
        let pages = roots_pages(&store, order, 1).await;
        let shape: Vec<_> = pages.iter().map(Vec::len).collect();
        assert_eq!(shape, [1, 0, 0, 1], "{order:?}");
        assert_eq!(pages[0], ["newer"]);
        assert_eq!(pages[3], ["older"]);
    }
}

#[tokio::test]
async fn thread_list_roots_follow_an_archive_or_a_move_between_pages() {
    for scenario in ["archive", "detach", "move"] {
        let (_directory, store) = store().await;
        insert_rows(
            &store,
            format!(
                "INSERT INTO {THREAD} VALUES('r1','/','','p','m','9','9',NULL),('r2','/','','p','m','8','8',NULL),
                 ('p','/','','p','m','7','7',NULL),('c','/','','p','m','6','6','p'),
                 ('r3','/','','p','m','5','5',NULL);"
            ),
        )
        .await;
        let page = |cursor: Option<String>| {
            let store = &store;
            async move {
                run(
                    store,
                    Command::ThreadList(ThreadListArgs {
                        roots: true,
                        limit: Some(1),
                        cursor,
                        ..Default::default()
                    }),
                )
                .await
                .map(|value| serde_json::from_value::<ThreadListPage>(value).unwrap())
                .unwrap()
            }
        };
        let first = page(None).await;
        assert_eq!(first.items[0].thread_id, "r1");
        // The parent changes after the walk passed r1 and before it reaches the rest.
        match scenario {
            "archive" => {
                run(
                    &store,
                    Command::ThreadArchive(ThreadArchiveArgs {
                        thread_ids: vec!["p".into()],
                        descendants: false,
                    }),
                )
                .await
                .unwrap();
            }
            "detach" => {
                run(&store, set_parent("c", "")).await.unwrap();
            }
            _ => {
                run(&store, set_parent("r2", "r3")).await.unwrap();
            }
        }
        let mut walked = vec!["r1".to_owned()];
        let mut cursor = first.next_cursor;
        while cursor.is_some() {
            let next = page(cursor).await;
            walked.extend(next.items.into_iter().map(|item| item.thread_id));
            cursor = next.next_cursor;
        }
        // Each page re-reads saved facts: the child of an archived parent and a detached child
        // appear; a root moved under a live parent is not a root any more.
        let expected: &[&str] = match scenario {
            "archive" => &["r1", "r2", "c", "r3"],
            "detach" => &["r1", "r2", "p", "c", "r3"],
            _ => &["r1", "p", "r3"],
        };
        assert_eq!(walked, expected, "{scenario}");
    }
}

#[tokio::test]
async fn thread_list_roots_keep_a_root_at_the_window_edge_with_a_page_limit_above_one() {
    let (_directory, store) = store().await;
    // Newest first: 199 children, a root as the 200th examined row, a child as the 201st,
    // then the children's parent.
    let window = MAX_LIST_LIMIT - 1;
    insert_rows(
        &store,
        format!(
            "INSERT INTO {THREAD} VALUES('p','/','','p','m','0010','0010',NULL),('edge','/','','p','m','4000','4000',NULL),('last','/','','p','m','3900','3900','p');
             WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<{window})
             INSERT INTO {THREAD} SELECT printf('k%03d',x),'/','','p','m',printf('%04d',5000-x),printf('%04d',5000-x),'p' FROM n;"
        ),
    )
    .await;
    for order in [ThreadListOrder::Created, ThreadListOrder::Updated] {
        // The first page stops at the window edge with the root it found and a cursor from
        // the last examined row; the next page starts after it, so the root appears once.
        let pages = roots_pages(&store, order, 5).await;
        assert_eq!(pages, [vec!["edge"], vec!["p"]], "{order:?}");
    }
}
