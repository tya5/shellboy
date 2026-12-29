//! Attachment acceptance is separate from immutable selected-path adoption.
use rusqlite::params;
use serde_json::{Value, json};
use shellboy::{
    attachments::{AttachmentInput, AttachmentService, ExplicitAddPlan, PlannedAttachment},
    config::Config,
    control::{
        attachment_delivery::{apply_pending_tx, has_pending_tx, hold_run_tx},
        db::Store,
    },
    protocol::*,
    storage::DbWorker,
};
use std::sync::Arc;
async fn fixture() -> (tempfile::TempDir, Store) {
    let root = tempfile::tempdir().unwrap();
    let db = DbWorker::open_with_manual_quiet(root.path().join("db"))
        .await
        .unwrap();
    let config=Config::parse("default_connection=\"p\"\ndefault_model=\"m\"\n[connections.p]\nbase_url=\"http://127.0.0.1:9/v1\"\n").unwrap();
    let cwd = root.path().to_string_lossy().into_owned();
    db.call(move|db|{db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread',?1,?1,'p','m','now')",[cwd])?;Ok(())}).await.unwrap();
    let store = Store::new(db, Arc::new(config), root.path().into(), "instance".into());
    (root, store)
}
async fn plan(store: &Store) -> (std::path::PathBuf, ExplicitAddPlan) {
    let path = store.startup_cwd.join("a.txt");
    std::fs::write(&path, b"a").unwrap();
    let service = AttachmentService::new(
        store.database.clone(),
        &store.config,
        store.startup_cwd.clone(),
        store.instance_id.clone(),
    );
    let plan = service
        .plan_explicit_add(
            "thread",
            vec![AttachmentInput {
                path: path.clone(),
                kind: AttachmentKind::File,
            }],
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    (path, plan)
}
async fn accept(store: &Store, op: &str) -> Value {
    let (path, plan) = plan(store).await;
    store
        .execute_with_plan(
            Request::new(
                format!("instance.0:{op}"),
                Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some("thread".into()),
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
async fn apply(store: &Store) -> usize {
    store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            let n = apply_pending_tx(&tx, "thread", "later").unwrap();
            tx.commit()?;
            Ok(n)
        })
        .await
        .unwrap()
}
#[tokio::test]
async fn pending_attachment_waits_for_complete_tool_group_and_never_creates_human_receipt() {
    let (_root, store) = fixture().await;
    store.database.call(|db|{db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('run','thread','live','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','thread','run','running','now');INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn'),'attempt','turn',0,0,'p','m',0,'completed','{}','now');INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('group','attempt','turn','running','now');")?;Ok(())}).await.unwrap();
    let result = accept(&store, "pending").await;
    let source = result[0]["source_node_id"].as_str().unwrap().to_owned();
    assert_eq!(result[0]["delivery_status"], "accepted");
    assert_eq!(apply(&store).await, 0);
    let source2 = source.clone();
    store
        .database
        .call(move |db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM receipt", [], |r| r.get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM thread_path", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            let payload: String = db.query_row(
                "SELECT payload_json FROM node WHERE id=?1",
                [source2],
                |r| r.get(0),
            )?;
            let payload: Value = serde_json::from_str(&payload).unwrap();
            assert_eq!(payload["role"], "user");
            assert!(
                payload["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("auxiliary attachment operation")
            );
            assert_eq!(payload["content"][1]["type"], "attachment_ref");
            db.execute("UPDATE tool_group SET state='completed'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(apply(&store).await, 1);
    assert_eq!(apply(&store).await, 0);
    let replay = accept(&store, "pending").await;
    assert_eq!(replay, result);
    store
        .database
        .call(move |db| {
            assert_eq!(
                db.query_row("SELECT node_id FROM thread_path", [], |r| r
                    .get::<_, String>(0))?,
                source
            );
            assert_eq!(
                db.query_row("SELECT status FROM attachment_delivery", [], |r| r
                    .get::<_, String>(0))?,
                "applied"
            );
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}
#[tokio::test]
async fn recovery_and_stopping_hold_and_fork_does_not_copy_unapplied_attachment() {
    let (_root, store) = fixture().await;
    store.database.call(|db|{db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('run','thread','live','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','thread','run','recovery_wait','now');")?;let tx=db.transaction()?;shellboy::history::append_node(&tx,"thread","base",None,"user",&json!({"role":"user","content":[{"type":"input_text","text":"base"}]}),"now")?;tx.commit()?;Ok(())}).await.unwrap();
    let accepted = accept(&store, "held").await;
    assert_eq!(accepted[0]["delivery_status"], "held");
    assert_eq!(apply(&store).await, 0);
    store
        .execute(
            Request::new(
                "instance.0:fork",
                Command::ThreadFork(ThreadForkArgs {
                    agents: None,
                    thread_id: "thread".into(),
                    node_id: "base".into(),
                    cwd: None,
                }),
            ),
            None,
        )
        .await
        .unwrap();
    store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM attachment_selection WHERE thread_id<>'thread'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            db.execute("UPDATE run SET state='stopping'", [])?;
            db.execute("UPDATE turn SET state='stopped'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(apply(&store).await, 0);
    store
        .database
        .call(|db| {
            db.execute("UPDATE run SET state='live'", [])?;
            db.execute("UPDATE turn SET state='preparing'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(apply(&store).await, 1);
    store.database.shutdown().await.unwrap();
}
#[tokio::test]
async fn draft_source_exists_with_ordered_refs_in_same_acceptance_transaction() {
    let (_root, store) = fixture().await;
    let result = store
        .send_draft(
            "instance.0:draft".into(),
            ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            },
            Some("thread".into()),
            "before image".into(),
            vec![PlannedAttachment {
                path: store.startup_cwd.join("draft.txt"),
                kind: AttachmentKind::File,
                observed_bytes: Some(1),
                content_hash: None,
                managed_id: None,
            }],
            Some(0),
        )
        .await
        .unwrap();
    let message = result.result["message_id"].as_str().unwrap().to_owned();
    store.database.call(move|db|{let(source,body):(String,String)=db.query_row("SELECT a.source_node_id,n.payload_json FROM attachment_ref a JOIN node n ON n.id=a.source_node_id",[],|r|Ok((r.get(0)?,r.get(1)?)))?;assert_eq!(source,message);let payload:Value=serde_json::from_str(&body).unwrap();assert_eq!(payload["content"][0]["text"],"before image");assert_eq!(payload["content"][1]["type"],"attachment_ref");assert_eq!(db.query_row("SELECT count(*) FROM attachment_ref WHERE source_node_id IS NULL",[],|r|r.get::<_,i64>(0))?,0);let bytes:i64=db.query_row("SELECT payload_bytes FROM node WHERE id=?1",params![message],|r|r.get(0))?;assert_eq!(bytes,body.len()as i64);Ok(())}).await.unwrap();
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn stopping_holds_existing_acceptance_and_thread_deletion_cancels_without_adopting() {
    let (_root, store) = fixture().await;
    store.database.call(|db|{db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('run','thread','live','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','thread','run','running','now');")?;Ok(())}).await.unwrap();
    let accepted = accept(&store, "before-stop").await;
    assert_eq!(accepted[0]["delivery_status"], "accepted");
    store
        .execute(
            Request::new(
                "instance.0:stop",
                Command::RunStop(shellboy::protocol::RunStopTarget::exact("run".into())),
            ),
            None,
        )
        .await
        .unwrap();
    store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT status FROM attachment_delivery", [], |r| r
                    .get::<_, String>(0))?,
                "held"
            );
            db.execute("UPDATE run SET state='stopped'", [])?;
            db.execute("UPDATE turn SET state='stopped'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    store
        .execute(
            Request::new(
                "instance.0:delete",
                Command::ThreadDelete(ThreadDeleteArgs {
                    preview_marker: None,
                    thread_id: "thread".into(),
                    descendants: false,
                }),
            ),
            None,
        )
        .await
        .unwrap();
    store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT status FROM attachment_delivery", [], |r| r
                    .get::<_, String>(0))?,
                "cancelled"
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM receipt", [], |r| r.get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM thread_path", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn foreign_shell_origin_waits_for_its_own_group_even_when_target_is_idle() {
    let (_root, store) = fixture().await;
    store.database.call(|db|{db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('origin','/','/AGENTS.md','p','m','now');INSERT INTO run(id,thread_id,state,created_at)VALUES('origin-run','origin','live','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('origin-turn','origin','origin-run','running','now');INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='origin-turn'),'origin-attempt','origin-turn',0,0,'p','m',0,'completed','{}','now');INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('origin-group','origin-attempt','origin-turn','running','now');INSERT INTO tool_call VALUES('origin-group','call',0,'shell','{}','running','origin-execution');INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('origin-execution','origin-run','origin-turn','origin-execution','running','/','{}','UTF-8','UTF-8','closed','now');")?;Ok(())}).await.unwrap();
    let origin = Origin {
        instance_id: "instance".into(),
        thread_id: "origin".into(),
        run_id: "origin-run".into(),
        turn_id: "origin-turn".into(),
        execution_id: "origin-execution".into(),
        token: "fixture".into(),
    };
    let (path, plan) = plan(&store).await;
    let accepted = store
        .execute_with_plan(
            Request::new(
                "instance.0:cross",
                Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some("thread".into()),
                    paths: vec![path.to_str().unwrap().into()],
                    kind: AttachmentKind::File,
                }),
            ),
            Some(origin),
            plan,
        )
        .await
        .unwrap();
    assert_eq!(accepted.result[0]["delivery_status"], "accepted");
    assert_eq!(apply(&store).await, 0);
    let later = accept(&store, "later-external").await;
    assert_eq!(later[0]["delivery_status"], "accepted");
    assert_eq!(
        apply(&store).await,
        0,
        "a later operation must not overtake a blocked origin"
    );
    store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM thread_path WHERE thread_id='thread'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            db.execute(
                "UPDATE tool_group SET state='completed' WHERE id='origin-group'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(apply(&store).await, 2);
    let expected = vec![
        accepted.result[0]["source_node_id"]
            .as_str()
            .unwrap()
            .to_owned(),
        later[0]["source_node_id"].as_str().unwrap().to_owned(),
    ];
    store
        .database
        .call(move |db| {
            let path = db
                .prepare(
                    "SELECT node_id FROM thread_path WHERE thread_id='thread' ORDER BY ordinal",
                )?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(path, expected);
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn idle_attachment_cannot_overtake_an_earlier_message() {
    let (_root, store) = fixture().await;
    let before = store
        .execute(
            Request::new(
                "instance.0:before",
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some("thread".into()),
                    text: "before attachment".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let attachment = accept(&store, "middle").await;
    let after = store
        .execute(
            Request::new(
                "instance.0:after",
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some("thread".into()),
                    text: "after attachment".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(attachment[0]["delivery_status"], "accepted");
    assert_eq!(apply(&store).await, 0);
    let history = store
        .execute(
            Request::new(
                "instance.0:history",
                Command::HistoryWindow(
                    serde_json::from_value(
                        json!({"thread_id":"thread","items":true,"before":16,"after":0}),
                    )
                    .unwrap(),
                ),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(history["total"], 0);
    for (operation, receipt) in [("get-before", before), ("get-after", after)] {
        let details = store
            .execute(
                Request::new(
                    format!("instance.0:{operation}"),
                    Command::MessageGet(MessageTarget {
                        message_id: receipt["message_id"].as_str().unwrap().into(),
                        source_thread_id: None,
                    }),
                ),
                None,
            )
            .await
            .unwrap()
            .result;
        assert_eq!(details["delivery_status"], "accepted");
    }
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn stopped_run_held_attachment_does_not_move_to_or_block_a_new_run() {
    let (_root, store) = fixture().await;
    let initial = store
        .execute(
            Request::new(
                "instance.0:initial",
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some("thread".into()),
                    text: "initial".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let attachment = accept(&store, "old-run").await;
    let run = initial["run_id"].as_str().unwrap().to_owned();
    store
        .execute(
            Request::new(
                "instance.0:stop-old",
                Command::RunStop(shellboy::protocol::RunStopTarget::exact(run.clone())),
            ),
            None,
        )
        .await
        .unwrap();
    store
        .database
        .call(move |db| {
            db.execute("UPDATE run SET state='stopped' WHERE id=?1", [&run])?;
            db.execute("UPDATE turn SET state='stopped' WHERE run_id=?1", [run])?;
            Ok(())
        })
        .await
        .unwrap();
    let next = store
        .execute(
            Request::new(
                "instance.0:new-run",
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some("thread".into()),
                    text: "new instruction".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_ne!(initial["run_id"], next["run_id"]);
    assert_eq!(apply(&store).await, 0);
    let source = attachment[0]["source_node_id"].as_str().unwrap().to_owned();
    store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            assert!(!has_pending_tx(&tx, "thread").unwrap());
            assert_eq!(
                tx.query_row(
                    "SELECT status FROM attachment_delivery WHERE node_id=?1",
                    [&source],
                    |r| r.get::<_, String>(0)
                )?,
                "held"
            );
            assert_eq!(
                tx.query_row(
                    "SELECT count(*) FROM thread_path WHERE node_id=?1",
                    [source],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn terminated_foreign_origin_incomplete_group_does_not_block_live_target() {
    let (_root, store) = fixture().await;
    store
        .execute(
            Request::new(
                "instance.0:target-start",
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some("thread".into()),
                    text: "target".into(),
                }),
            ),
            None,
        )
        .await
        .unwrap();
    store.database.call(|db|{db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('origin','/','/AGENTS.md','p','m','now');INSERT INTO run(id,thread_id,state,created_at)VALUES('origin-run','origin','live','now');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('origin-turn','origin','origin-run','running','now');INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='origin-turn'),'origin-attempt','origin-turn',0,0,'p','m',0,'completed','{}','now');INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('origin-group','origin-attempt','origin-turn','running','now');INSERT INTO tool_call VALUES('origin-group','call',0,'shell','{}','running','origin-execution');INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('origin-execution','origin-run','origin-turn','origin-execution','running','/','{}','UTF-8','UTF-8','closed','now');")?;Ok(())}).await.unwrap();
    let origin = Origin {
        instance_id: "instance".into(),
        thread_id: "origin".into(),
        run_id: "origin-run".into(),
        turn_id: "origin-turn".into(),
        execution_id: "origin-execution".into(),
        token: "fixture".into(),
    };
    let (path, plan) = plan(&store).await;
    store
        .execute_with_plan(
            Request::new(
                "instance.0:foreign-will-stop",
                Command::AttachmentAdd(AttachmentAddArgs {
                    thread_id: Some("thread".into()),
                    paths: vec![path.to_str().unwrap().into()],
                    kind: AttachmentKind::File,
                }),
            ),
            Some(origin),
            plan,
        )
        .await
        .unwrap();
    store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            assert!(has_pending_tx(&tx, "thread").unwrap());
            hold_run_tx(&tx, "origin-run").unwrap();
            tx.execute("UPDATE run SET state='stopped' WHERE id='origin-run'", [])?;
            tx.execute("UPDATE turn SET state='stopped' WHERE id='origin-turn'", [])?;
            assert!(!has_pending_tx(&tx, "thread").unwrap());
            assert_eq!(apply_pending_tx(&tx, "thread", "later").unwrap(), 0);
            assert_eq!(
                tx.query_row("SELECT status FROM attachment_delivery", [], |r| r
                    .get::<_, String>(0))?,
                "held"
            );
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}
