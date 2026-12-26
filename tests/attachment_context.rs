use serde_json::json;
use shellboy::{
    attachments::{AttachmentInput, AttachmentService, ExplicitAddPlan},
    config::Config,
    control::db::Store,
    history,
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
fn request(op: &str, path: &std::path::Path) -> Request {
    Request::new(
        format!("instance.0:{op}"),
        Command::AttachmentAdd(AttachmentAddArgs {
            thread_id: Some("thread".into()),
            paths: vec![path.to_str().unwrap().into()],
            kind: AttachmentKind::File,
        }),
    )
}
async fn prepare(store: &Store, name: &str) -> (std::path::PathBuf, ExplicitAddPlan) {
    let path = store.startup_cwd.join(name);
    std::fs::write(&path, "synthetic attachment").unwrap();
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
                path: name.into(),
                kind: AttachmentKind::File,
            }],
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    (path, plan)
}
#[tokio::test]
async fn human_cli_attachment_is_anchored_to_its_own_immutable_event_once_without_a_run() {
    let (_root, store) = fixture().await;
    let (path, plan) = prepare(&store, "one.txt").await;
    let result = store
        .execute_with_plan(request("attach", &path), None, plan.clone())
        .await
        .unwrap();
    assert!(result.quiet_wake_threads.is_empty());
    // A repeated committed operation must not append another history event.
    store
        .execute_with_plan(request("attach", &path), None, plan)
        .await
        .unwrap();
    store.database.call(|db|{let(id,body):(String,String)=db.query_row("SELECT n.id,n.payload_json FROM attachment_ref a JOIN node n ON n.id=a.source_node_id",[],|r|Ok((r.get(0)?,r.get(1)?)))?;assert!(body.contains("attachment_ref")&&body.contains("external_cli"));assert_eq!(db.query_row("SELECT COUNT(*) FROM thread_path WHERE node_id=?1",[id],|r|r.get::<_,i64>(0))?,1);assert_eq!(db.query_row("SELECT COUNT(*) FROM node",[],|r|r.get::<_,i64>(0))?,1);assert_eq!(db.query_row("SELECT COUNT(*) FROM run",[],|r|r.get::<_,i64>(0))?,0);Ok(())}).await.unwrap();
    store
        .database
        .call(|db| {
            db.execute(
                "INSERT INTO app_meta VALUES('index.observed.thread','{}')",
                [],
            )?;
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
                db.query_row(
                    "SELECT COUNT(*) FROM app_meta WHERE key='index.observed.thread'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}
#[tokio::test]
async fn authenticated_cli_reference_uses_dedicated_pending_node_and_a_cwd_change_leaves_no_event()
{
    let (_root, store) = fixture().await;
    store.database.call(|db|{let tx=db.transaction()?;tx.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('run','thread','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','thread','run','running','now'); INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn'),'attempt','turn',0,0,'p','m',0,'completed','{}','now');")?;history::append_node(&tx,"thread","assistant",Some("turn"),"assistant_response",&json!({"output":[{"type":"function_call","call_id":"call","name":"shell","arguments":"{}"}],"group_id":"group"}),"now")?;tx.execute_batch("INSERT INTO output_item VALUES('attempt',0,NULL,'function_call',NULL,'completed','{}','assistant'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('group','attempt','turn','running','now'); INSERT INTO tool_call VALUES('group','call',0,'shell','{}','running','execution'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('execution','run','turn','execution','running','/','{}','UTF-8','UTF-8','closed','now');")?;tx.commit()?;Ok(())}).await.unwrap();
    let (path, plan) = prepare(&store, "one.txt").await;
    let origin = Origin {
        instance_id: "instance".into(),
        thread_id: "thread".into(),
        run_id: "run".into(),
        turn_id: "turn".into(),
        execution_id: "execution".into(),
        token: "fixture-validated".into(),
    };
    let result = store
        .execute_with_plan(request("attach", &path), Some(origin), plan)
        .await
        .unwrap();
    assert_eq!(result.quiet_wake_threads, vec!["thread"]);
    store
        .database
        .call(|db| {
            assert_ne!(
                db.query_row("SELECT source_node_id FROM attachment_ref", [], |r| r
                    .get::<_, String>(0))?,
                "assistant"
            );
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM thread_path", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            assert_eq!(
                db.query_row("SELECT status FROM attachment_delivery", [], |r| r
                    .get::<_, String>(0))?,
                "accepted"
            );
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM node", [], |r| r.get::<_, i64>(0))?,
                2
            );
            Ok(())
        })
        .await
        .unwrap();
    let (path, plan) = prepare(&store, "two.txt").await;
    let changed_cwd = store.startup_cwd.join("other");
    std::fs::create_dir(&changed_cwd).unwrap();
    store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE thread SET cwd=?1 WHERE id='thread'",
                [changed_cwd.to_str().unwrap()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let error = store
        .execute_with_plan(request("stale", &path), None, plan)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::OperationConflict);
    assert_eq!(
        error.details.unwrap()["reason"],
        "expected_attachment_selection_changed"
    );
    store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM node", [], |r| r.get::<_, i64>(0))?,
                2
            );
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM attachment_ref", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn attachment_add_accepts_a_held_plan_after_the_turn_appends() {
    let (_root, store) = fixture().await;
    store.database.call(|db| {
        db.execute_batch("INSERT INTO run(id,thread_id,state,created_at)VALUES('run','thread','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','thread','run','running','now');")?;
        Ok(())
    }).await.unwrap();
    let (path, plan) = prepare(&store, "append.txt").await;
    store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            history::append_node(
                &tx,
                "thread",
                "answer",
                Some("turn"),
                "assistant_response",
                &json!({"output":[]}),
                "now",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let result = store
        .execute_with_plan(request("after-append", &path), None, plan)
        .await
        .unwrap();
    assert_eq!(result.result[0]["delivery_status"], "accepted");
    store.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn attachment_add_refuses_unmeasured_protection_but_accepts_less_protection() {
    let (_root, store) = fixture().await;
    let (path, stale) = prepare(&store, "held.txt").await;
    let (other, plan) = prepare(&store, "new.txt").await;
    let result = store
        .execute_with_plan(request("new-protected", &other), None, plan)
        .await
        .unwrap();
    let id = result.result[0]["attachment_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (path_less, less) = prepare(&store, "less.txt").await;
    let error = store
        .execute_with_plan(request("unmeasured", &path), None, stale)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::OperationConflict);
    assert_eq!(
        error.details.unwrap()["reason"],
        "expected_attachment_selection_changed"
    );
    store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            assert!(shellboy::attachments::remove_tx(&tx, "thread", &id).unwrap());
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let result = store
        .execute_with_plan(request("less-protection", &path_less), None, less)
        .await
        .unwrap();
    assert_eq!(result.result.as_array().unwrap().len(), 1);
    store.database.shutdown().await.unwrap();
}
