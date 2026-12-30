use super::*;
use crate::app::DataOwner;

fn args(thread: &str, after: Option<String>) -> WaitArgs {
    WaitArgs {
        conditions: vec![WaitCondition::ThreadSettled {
            thread_ids: vec![thread.into()],
            states: vec![
                "completed".into(),
                "recovery_wait".into(),
                "stopped".into(),
                "failed".into(),
            ],
        }],
        timeout_ms: 0,
        settlement_cursor: after,
    }
}
async fn open(root: &std::path::Path) -> DataOwner {
    let path = root.join("config.toml");
    std::fs::write(&path, "").unwrap();
    DataOwner::start(Some(path), Some(root.join("data")), root.into())
        .await
        .unwrap()
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovery_resume_and_new_run_between_waits_survive_an_owner_restart() {
    crate::test_watchdog::watchdog("Thread wait durable cursor and owner restart",async {
        let root=tempfile::tempdir().unwrap();let owner=open(root.path()).await;let control=Control::new(&owner,root.path().into());
        owner.db.call(|db|{
            db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','t','/','/a','p','m','now')",[])?;Ok(())
        }).await.unwrap();
        let first=observe(control.clone(),"first".into(),args("t",None),None,CancellationToken::new()).await.unwrap();
        assert_eq!(first["status"],"timeout");let cursor=first["settlement_cursor"].as_str().unwrap().to_owned();
        owner.db.call(|db|{
            let tx=db.transaction()?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('old','t','completed','2000','2001')",[])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES('active','t','live','2002')",[])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','active','running','2002')",[])?;
            assert!(crate::control::state::recover_turn_tx(&tx,"t","active","u",0,&ApiError::new(ErrorCode::IoFailed,"fixture"))?);
            assert!(crate::control::state::resume_recovery_turn_tx(&tx,("t","active","u",0),(false,false,&mut Default::default()),"2003")?);
            tx.commit()?;Ok(())
        }).await.unwrap();
        let result=observe(control.clone(),"next".into(),args("t",Some(cursor)),None,CancellationToken::new()).await.unwrap();
        assert_eq!(result["status"],"satisfied");assert_eq!(result["snapshot"]["changes"].as_array().unwrap().len(),2);
        assert!(result["snapshot"]["changes"].as_array().unwrap().iter().any(|c|c["state"]=="recovery_wait"));
        let cursor=result["settlement_cursor"].as_str().unwrap().to_owned();
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
        let owner=open(root.path()).await;let control=Control::new(&owner,root.path().into());
        let result=observe(control.clone(),"after-restart".into(),args("t",Some(cursor)),None,CancellationToken::new()).await.unwrap();
        assert_eq!(result["status"],"satisfied");assert!(result["snapshot"]["changes"].as_array().unwrap().iter().any(|c|c["state"]=="stopped"));
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn registered_thread_wait_retains_its_baseline_when_completion_is_followed_by_a_new_run() {
    crate::test_watchdog::watchdog("registered Thread wait and transient completion",async {
        let root=tempfile::tempdir().unwrap();let owner=open(root.path()).await;let control=Control::new(&owner,root.path().into());
        owner.db.call(|db|{
            db.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('parent','parent','/','/a','p','m','now'),('child','child','/','/a','p','m','now');INSERT INTO run(id,thread_id,state,created_at)VALUES('parent-run','parent','live','2000');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('parent-turn','parent','parent-run','running','2000');INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('caller','parent-run','parent-turn','op','running','/','{}','UTF-8','UTF-8','open','2000');")?;
            Ok(())
        }).await.unwrap();
        let mut events=control.subscribe();
        let watcher=control.clone();
        let origin=Origin {instance_id:owner.instance_id.clone(),thread_id:"parent".into(),run_id:"parent-run".into(),turn_id:"parent-turn".into(),execution_id:"caller".into(),token:"fixture".into()};
        let mut query=args("child",None);query.timeout_ms=crate::test_watchdog::WATCHDOG.as_millis() as u64;
        let waiting=tokio::spawn(observe(watcher,"registered".into(),query,Some(origin),CancellationToken::new()));
        // The existing Changed publication follows pending-save and graph registration.
        loop {
            match events.recv().await {
                Ok(crate::control::EngineEvent::Changed{thread_id,..}) if thread_id=="parent"=>break,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{},
                Err(error)=>panic!("registration notification lost: {error}"),
            }
        }
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute_batch("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('finished','child','completed','2001','2002');INSERT INTO run(id,thread_id,state,created_at)VALUES('new-live','child','live','2003');")?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        control.waits.keyed.publish([wakes::Key::ThreadSettled("child".into())]);
        let result=waiting.await.unwrap().unwrap();
        assert_eq!(result["status"],"satisfied");assert_eq!(result["snapshot"]["changes"][0]["run_id"],"finished");
        owner.db.call(|db|{assert_eq!(db.query_row("SELECT state FROM run WHERE id='new-live'",[],|r|r.get::<_,String>(0))?,"live");Ok(())}).await.unwrap();
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn thread_target_accepts_ancestor_observation_without_cycle_policy() {
    crate::test_watchdog::watchdog("Thread wait ownership cycles",async {
        let root=tempfile::tempdir().unwrap();let owner=open(root.path()).await;let control=Control::new(&owner,root.path().into());
        owner.db.call(|db| {
            db.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('p','p','/','/a','p','m','now'),('c','c','/','/a','p','m','now');INSERT INTO run(id,thread_id,state,created_at)VALUES('pr','p','live','0');INSERT INTO run(id,thread_id,state,created_at) VALUES('cr','c','live','0');INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('cu','c','cr','running','0');INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('cs','cr','cu','op','running','/','{}','UTF-8','UTF-8','open','0');")?;Ok(())
        }).await.unwrap();
        let origin=Origin {instance_id:owner.instance_id.clone(),thread_id:"c".into(),run_id:"cr".into(),turn_id:"cu".into(),execution_id:"cs".into(),token:"fixture".into()};
        let result=observe(control.clone(),"ancestor-wait".into(),args("p",None),Some(origin),CancellationToken::new()).await.unwrap();
        assert_eq!(result["status"],"timeout");
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn cancelling_a_thread_observation_keeps_its_target_live_and_removes_pending_metadata() {
    crate::test_watchdog::watchdog("cancelled Thread observation cleanup",async {
        let root=tempfile::tempdir().unwrap();let owner=open(root.path()).await;let control=Control::new(&owner,root.path().into());
        owner.db.call(|db|{db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','now');INSERT INTO run(id,thread_id,state,created_at)VALUES('live','t','live','now');")?;Ok(())}).await.unwrap();
        let stop = CancellationToken::new();
        let mut query = args("t", None);
        query.timeout_ms = crate::test_watchdog::WATCHDOG.as_millis() as u64;
        let [committed] = control.observe_wait_registrations(["cancelled-thread-wait".into()]);
        let waiting = tokio::spawn(observe(control.clone(), "cancelled-thread-wait".into(), query, None, stop.clone()));
        committed.await.unwrap();
        stop.cancel();
        let result = waiting.await.unwrap().unwrap();
        assert_eq!(result["status"], "interrupted");
        let cursor = result["settlement_cursor"].as_str().unwrap().to_owned();
        let continued = observe(control.clone(), "continue-thread-wait".into(), args("t", Some(cursor)), None, CancellationToken::new()).await.unwrap();
        assert_eq!(continued["status"], "timeout");
        assert!(continued["settlement_cursor"].is_string());
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn reply_waiters_share_one_terminal_fact_and_leave_no_pending_records() {
    crate::test_watchdog::watchdog("multiple reply waiters", async {
        let root = tempfile::tempdir().unwrap();
        let owner = open(root.path()).await;
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('recipient','/','/a','p','m','0'); INSERT INTO node(id,kind,created_at,payload_json)VALUES('reply-request','user','0','{}'); INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)VALUES('reply-request','reply-request','{}','recipient','reply-request','held','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\"}}');")?;
            Ok(())
        }).await.unwrap();
        let query = WaitArgs {
            conditions: vec![WaitCondition::ReplyReceived { message_id: "reply-request".into() }],
            timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
            settlement_cursor: None,
        };
        let registrations = control.observe_wait_registrations(["reply-wait-one".into(), "reply-wait-two".into()]);
        let first = tokio::spawn(observe(control.clone(), "reply-wait-one".into(), query.clone(), None, CancellationToken::new()));
        let second = tokio::spawn(observe(control.clone(), "reply-wait-two".into(), query, None, CancellationToken::new()));
        for registered in registrations {
            registered.await.unwrap();
        }
        owner.db.call(|db| {
            db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply',json('{\"state\":\"cancelled\",\"at\":\"1\"}')) WHERE message_node_id='reply-request'", [])?;
            Ok(())
        }).await.unwrap();
        control.waits.keyed.publish([wakes::Key::Reply("reply-request".into())]);
        for waiter in [first, second] {
            let result = waiter.await.unwrap().unwrap();
            assert_eq!(result["status"], "satisfied");
            assert_eq!(result["snapshot"]["conditions"][0]["state"], "cancelled");
        }
        owner.db.call(|db| {
            assert_eq!(db.query_row("SELECT count(*) FROM app_meta WHERE key IN ('wait.pending.reply-wait-one','wait.pending.reply-wait-two')", [], |r| r.get::<_,i64>(0))?, 0);
            Ok(())
        }).await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn runtime_thread_delete_wakes_parked_thread_and_reply_waits() {
    use crate::protocol::{Command, PROTOCOL_VERSION, Request, ThreadDeleteArgs};

    crate::test_watchdog::watchdog("runtime deletion wakes registered waits", async {
        let root = tempfile::tempdir().unwrap();
        let owner = open(root.path()).await;
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('recipient','/','/a','p','m','0');
                INSERT INTO node(id,kind,created_at,payload_json)VALUES('message','user','0','{}');
                INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)
                VALUES('receipt','send','{}','recipient','message','held','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\"}}');")?;
            Ok(())
        }).await.unwrap();
        let timeout_ms = 2 * crate::test_watchdog::WATCHDOG.as_millis() as u64;
        let mut thread_query = args("recipient", None);
        thread_query.timeout_ms = timeout_ms;
        let [thread_commit, reply_commit, delivery_commit] = control.observe_wait_registrations(["thread-wait", "reply-wait", "delivery-wait"].map(str::to_owned));
        let thread_wait = tokio::spawn(observe(control.clone(), "thread-wait".into(), thread_query, None, CancellationToken::new()));
        thread_commit.await.unwrap();
        let reply_wait = tokio::spawn(observe(control.clone(), "reply-wait".into(), WaitArgs {
            conditions: vec![WaitCondition::ReplyReceived { message_id: "message".into() }],
            timeout_ms,
            settlement_cursor: None,
        }, None, CancellationToken::new()));
        reply_commit.await.unwrap();
        let delivery_wait = tokio::spawn(observe(control.clone(), "delivery-wait".into(), WaitArgs {
            conditions: vec![WaitCondition::MessageDelivered { message_id: "message".into() }],
            timeout_ms,
            settlement_cursor: None,
        }, None, CancellationToken::new()));
        delivery_commit.await.unwrap();
        let response = control.request(Request {
            protocol_version: PROTOCOL_VERSION,
            operation_id: format!("{}:delete-recipient", owner.operation_epoch.current()),
            command: Command::ThreadDelete(ThreadDeleteArgs { thread_id: "recipient".into(), descendants: false, preview_marker: None }),
            origin: None,
        }).await;
        assert!(response.ok, "{:?}", response.error);
        let (thread_result, reply_result, delivery_result) = tokio::join!(thread_wait, reply_wait, delivery_wait);
        let delivery = delivery_result.unwrap().unwrap();
        assert_eq!(delivery["status"], "unavailable");
        assert_eq!(delivery["matched"], json!([]));
        assert_eq!(thread_result.unwrap().unwrap()["status"], "unavailable");
        let reply = reply_result.unwrap().unwrap();
        assert_eq!(reply["status"], "satisfied");
        assert_eq!(reply["snapshot"]["conditions"][0]["state"], "recipient_deleted");
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }).await.unwrap();
}
