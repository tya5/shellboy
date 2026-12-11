//! Exercise the actual history handler and exact final Response, not just the ledger helper.
use super::*;

#[tokio::test]
async fn notification_provenance_survives_history_reads_and_replay() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('recipient','/','','fixture','fixture','2026-01-01T00:00:00Z');")?;Ok(())
    }).await.unwrap();
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO run(id,thread_id,state,created_at) VALUES('nr','recipient','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('nt','recipient','nr','completed','now'); INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,semantic_json,created_at) VALUES('ne','context_changed','{}','recipient','{}','{\"kind\":\"turn_started\"}','now');")?;
        let tx=db.transaction()?;
        crate::history::append_node(&tx,"recipient","nn",Some("nt"),"event",&json!({"role":"developer","content":[{"type":"input_text","text":"unchanged-body"}]}),"now")?;
        tx.execute("UPDATE node SET notification_event_id='ne' WHERE id='nn'",[])?;tx.commit()?;Ok(())
    }).await.unwrap();
    for raw in [
        json!({"command":"history.read","args":{"node_id":"nn"}}),
        json!({"command":"history.list","args":{"thread_id":"recipient"}}),
        json!({"command":"history.window","args":{"thread_id":"recipient","items":true}}),
    ] {
        let discriminator = raw["command"]
            .as_str()
            .unwrap()
            .as_bytes()
            .last()
            .copied()
            .unwrap() as char;
        let command: Command = serde_json::from_value(raw).unwrap();
        let (baseline, _) = control
            .evaluate(
                Request::new(
                    format!("{}:{discriminator}", owner.operation_epoch.current()),
                    command.clone(),
                ),
                CancellationToken::new(),
            )
            .await;
        assert!(baseline.ok);
        let path = if baseline
            .result
            .as_ref()
            .unwrap()
            .get("provenance")
            .is_some()
        {
            "/provenance"
        } else {
            "/items/0/provenance"
        };
        assert!(
            baseline
                .result
                .as_ref()
                .unwrap()
                .pointer(path)
                .unwrap()
                .get("notification")
                .is_some()
        );
        let expected = baseline.result;
        let (replayed, _) = control
            .evaluate(
                Request::new(
                    format!("{}:{discriminator}", owner.operation_epoch.current()),
                    command,
                ),
                CancellationToken::new(),
            )
            .await;
        assert!(replayed.ok);
        assert_eq!(
            replayed.result.as_ref().unwrap().pointer(path),
            expected.as_ref().unwrap().pointer(path)
        );
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_read_keeps_summary_parts_text_and_cursor_at_exact_frame_boundary() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('recipient','/','','fixture','fixture','now');")?;
        let tx = db.transaction()?;
        let payload = json!({"summary_part_keys":["fixture-part","missing-part"]});
        crate::history::append_node(&tx, "recipient", "summary", None, "summary", &payload, "now")?;
        let part = json!({"text":"retained part body beyond the first page","sources":[],"stage":"map"});
        tx.execute("INSERT INTO app_meta(key,value) VALUES('fixture-part',?1)", [part.to_string()])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let command: Command = serde_json::from_value(
        json!({"command":"history.read","args":{"node_id":"summary","parts":true,"limit_bytes":32}}),
    )
    .unwrap();
    let short = format!("{}:parts", owner.operation_epoch.current());
    let (baseline, _) = control
        .evaluate(
            Request::new(short.clone(), command.clone()),
            CancellationToken::new(),
        )
        .await;
    assert!(baseline.ok, "{:?}", baseline.error);
    let result = baseline.result.as_ref().unwrap();
    assert_eq!(result["text"], "--- part fixture-part ---\nretain");
    assert!(result["next_cursor"].as_str().is_some());
    assert_eq!(result["parts"]["items"][0]["state"], "retained");
    assert_eq!(result["parts"]["items"][1]["state"], "not_retained");
    let more = crate::protocol::MAX_FRAME_BYTES - serde_json::to_vec(&baseline).unwrap().len();
    assert!(!command.requires_receipt());
    // Distinct, equally sized operation IDs test two fresh observations at the same frame limit.
    for fill in ["x", "y"] {
        let request = Request::new(format!("{short}{}", fill.repeat(more)), command.clone());
        request.validate().unwrap();
        assert!(serde_json::to_vec(&request).unwrap().len() <= crate::protocol::MAX_FRAME_BYTES);
        let (response, _) = control.evaluate(request, CancellationToken::new()).await;
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.result.as_ref(), Some(result));
        assert_eq!(
            serde_json::to_vec(&response).unwrap().len(),
            crate::protocol::MAX_FRAME_BYTES
        );
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
