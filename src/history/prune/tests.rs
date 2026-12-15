use crate::protocol::{Command, Request, ThreadPruneArgs};

#[tokio::test]
async fn confirmed_thread_prune_is_recovered_by_owner_startup_after_crash() {
    use std::{path::PathBuf, process::Stdio};
    use tokio::io::{AsyncBufReadExt, BufReader};

    const CHILD_DATA: &str = "SHELLBOY_TEST_PRUNE_CRASH_DATA";
    if let Some(root) = std::env::var_os(CHILD_DATA).map(PathBuf::from) {
        let owner = crate::app::DataOwner::start(
            Some(root.join("config.toml")),
            Some(root.clone()),
            root.clone(),
        )
        .await
        .unwrap();
        let control = crate::control::Control::new(&owner, root);
        // Hold only the existing maintenance requester, not the writer used by confirmation.
        let _hold = control.gc.hold().await;
        control.start().await.unwrap();
        let send = |preview_marker: Option<String>| {
            control.request(Request::new(
                owner.operation_epoch.mint(),
                Command::ThreadPrune(ThreadPruneArgs {
                    thread_id: Some("live".into()),
                    before_node_id: Some("tail".into()),
                    dry_run: preview_marker.is_none(),
                    preview_marker,
                }),
            ))
        };
        let preview = send(None).await;
        assert!(preview.ok, "{:?}", preview.error);
        let preview = preview.result.unwrap();
        let confirm = send(Some(preview["preview_marker"].as_str().unwrap().into())).await;
        assert!(confirm.ok, "{:?}", confirm.error);
        println!(
            "prune-confirmed:{}",
            confirm.result.unwrap()["gc_job_id"].as_str().unwrap()
        );
        std::future::pending::<()>().await;
        return;
    }
    crate::test_watchdog::watchdog("prune crash and ordinary startup recovery", async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let db = crate::storage::DbWorker::open(root.join("shellboy.db")).await.unwrap();
        db.call(|db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('live','/','','p','m','now');
            INSERT INTO node(id,kind,created_at,payload_json) VALUES('original','user','1900','{}'),('summary','summary','1901','{}'),('tail','user','1902','{}');
            INSERT INTO thread_path VALUES('live',0,'summary'),('live',1,'tail');
            INSERT INTO replacement VALUES('r','summary','key','1','1','completed','now');
            INSERT INTO replacement_source VALUES('r',0,'original',0,NULL);
            INSERT INTO thread_replacement(thread_id,replacement_id) VALUES('live','r');")?;
            Ok(())
        }).await.unwrap();
        db.shutdown().await.unwrap();
        let config = root.join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
        let mut first = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "history::prune::tests::confirmed_thread_prune_is_recovered_by_owner_startup_after_crash", "--nocapture"])
            .env(CHILD_DATA, root).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let mut lines = BufReader::new(first.stdout.take().unwrap()).lines();
        let job = loop {
            let line = lines.next_line().await.unwrap().expect("confirmation child exited before its receipt");
            if let Some((_, job)) = line.split_once("prune-confirmed:") { break job.to_owned(); }
        };
        first.kill().await.unwrap();
        assert!(!first.wait().await.unwrap().success());
        let owner = crate::app::DataOwner::start(Some(config), Some(root.to_owned()), root.to_owned()).await.unwrap();
        let job = owner.db.call(move |db| {
            let state: String = db.query_row("SELECT state FROM gc_job WHERE id=?1", [&job], |r| r.get(0))?;
            assert_eq!(state, "pending");
            Ok(job)
        }).await.unwrap();
        let control = crate::control::Control::new(&owner, root.to_owned());
        let mut completion = control.gc.subscribe_history_diagnostics();
        control.start().await.unwrap();
        completion.wait_for(|state| state.as_ref().is_some_and(|d| d.completed.is_some())).await.unwrap();
        owner.db.call(move |db| {
            let observed = db.query_row("SELECT state,(SELECT count(*) FROM node WHERE id='original' AND payload_json IS NOT NULL) FROM gc_job WHERE id=?1", [&job], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            assert_eq!(observed, ("done".into(), 0));
            // The prune survives the crash as the Branches fact for the Thread.
            let tx = db.unchecked_transaction()?;
            let args = crate::protocol::ThreadBranchesArgs { thread_id: None, limit: 50, cursor: None, revision: None, range: None };
            let family = crate::history::branches::branches(&tx, "live", &args, "branches").unwrap();
            assert_eq!(family["items"][0]["pruned_originals"], true, "{family}");
            Ok(())
        }).await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }).await.expect("crash and ordinary startup maintenance complete");
}
