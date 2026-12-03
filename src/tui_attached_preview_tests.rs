use crate::tui_attached_fixture::{
    finish_bridge, fixture, fixture_with_language, run_attached_fixture,
};
use shellboy_tui::{action_channel, ui_action::UiAction, ui_update::UiUpdate};

#[tokio::test]
async fn native_failed_metadata_refreshes_do_not_mint_observation_notices() {
    let (root, owner, control, server) = fixture_with_language("ja").await;
    let selection_revision = owner
        .db
        .call(|db| {
            crate::control::test_support::seed_failed_history_tool(db)?;
            Ok(
                crate::history::selection_revision(db, "thread", crate::history::ThreadScope::Live)?
                    as u64,
            )
        })
        .await
        .unwrap();
    let (send, receive) = action_channel::channel(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut stamp = None;
    for view_revision in 1..=3 {
        send.try_send(UiAction::LoadHistoryWindow {
            thread_id: "thread".into(),
            generation: 0,
            view_revision,
            ordinal: 0,
            char_offset: 0,
            from_end: false,
            selection_revision,
        })
        .unwrap();
        let nodes = crate::test_watchdog::watchdog("exact failed tool history window", async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    if let UiUpdate::HistoryWindow {
                        thread_id,
                        generation: 0,
                        view_revision: observed,
                        nodes,
                        ..
                    } = update
                        && thread_id == "thread"
                        && observed == view_revision
                    {
                        return nodes;
                    }
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let [node] = nodes.as_slice() else {
            panic!("the exact selected tool result must be present")
        };
        assert_eq!(node.node_id, "no-raw-node");
        assert!(node.presentation.blocks.iter().any(|block| {
            block
                .tool
                .as_ref()
                .is_some_and(|tool| tool.requires_attention())
        }));
        assert!(
            !node
                .presentation
                .fields
                .iter()
                .any(|field| field.key.starts_with("/ui_raw_stream_preview"))
        );
        if let Some(previous) = stamp {
            assert_eq!(node.presentation.projection_stamp, Some(previous));
        }
        stamp = node.presentation.projection_stamp;
    }
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test]
async fn missing_history_targets_are_local_errors_and_do_not_stop_other_runs() {
    let (root, owner, control, server) = fixture_with_language("en").await;
    // A continuation names saved positions: page before ordinal 10 of 11.
    let revision = owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            for ordinal in 0..11 {
                crate::history::append_node(
                    &tx,
                    "thread",
                    &format!("page-{ordinal}"),
                    None,
                    "user",
                    &serde_json::json!({"role":"user","content":[{"type":"input_text","text":"page"}]}),
                    "now",
                )?;
            }
            tx.commit()?;
            Ok(
                crate::history::selection_revision(db, "thread", crate::history::ThreadScope::Live)?
                    as u64,
            )
        })
        .await
        .unwrap();
    let cursor = crate::protocol::PageCursor {
        version: 1,
        scope: "ui_history".into(),
        filter: "thread".into(),
        last_sort_key: "10".into(),
        watermark: 0,
        revision,
        encoding: None,
    }
    .encode()
    .unwrap();
    let database = owner.db.clone();
    let (send, receive) = action_channel::channel(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    send.try_send(UiAction::LoadHistory {
        thread_id: "thread".into(),
        generation: 7,
        before_cursor: Some(cursor.clone()),
    })
    .unwrap();
    crate::test_watchdog::watchdog("selected continuation before deletion", async {
        loop {
            while let Ok(update) = incoming.try_recv() {
                if matches!(update, UiUpdate::History {thread_id, generation: 7, append: true, ..} if thread_id == "thread") {
                    return;
                }
            }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    for (case, target) in ["missing", "thread"].into_iter().enumerate() {
        if target == "thread" {
            database
                .call(|db| {
                    db.execute("UPDATE thread SET deleted_at='now' WHERE id='thread'", [])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        let generation = 10 + case as u64 * 4;
        for (generation, action, view) in [
            (
                generation,
                UiAction::LoadHistory {
                    thread_id: target.into(),
                    generation,
                    before_cursor: None,
                },
                None,
            ),
            (
                generation + 1,
                UiAction::LoadHistory {
                    thread_id: target.into(),
                    generation: generation + 1,
                    before_cursor: Some(cursor.clone()),
                },
                None,
            ),
            (
                generation + 2,
                UiAction::RebaseHistory {
                    thread_id: target.into(),
                    generation: generation + 2,
                    view_revision: 1,
                    anchor: Default::default(),
                },
                Some(1),
            ),
            (
                generation + 3,
                UiAction::LoadHistoryWindow {
                    thread_id: target.into(),
                    generation: generation + 3,
                    view_revision: 2,
                    ordinal: 0,
                    char_offset: 0,
                    from_end: false,
                    selection_revision: 0,
                },
                Some(2),
            ),
        ] {
            send.try_send(action).unwrap();
            crate::test_watchdog::watchdog("missing target through attached History", async {
                loop {
                    while let Ok(update) = incoming.try_recv() {
                        match update {
                            UiUpdate::LoadFailed {
                                thread_id,
                                generation: observed,
                                view_revision,
                                message,
                            } if thread_id == target && observed == generation => {
                                assert_eq!(view_revision, view);
                                assert_eq!(message, "The selected Thread is no longer available");
                                return;
                            }
                            UiUpdate::HistoryInvalidated {
                                thread_id,
                                generation: observed,
                                ..
                            } if thread_id == target && observed == generation => {
                                panic!("a missing Thread must not be reported as a stale cursor");
                            }
                            _ => {}
                        }
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        }
    }
    let state = database
        .call(|db| {
            Ok(db.query_row(
                "SELECT state FROM run WHERE id='independent-run'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(state, "live");
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test]
async fn native_preview_is_scoped_answer_only_and_instance_fenced() {
    let (_root, owner, control, server) = fixture().await;
    let data_dir = &owner.loaded.data_dir;
    let instance = &control.store.instance_id;
    let selected = control.fixture_live_text("thread");
    let hidden = control.fixture_live_text("independent");
    assert!(hidden.record(0, "hidden answer", false));
    assert!(selected.record(0, "synthetic reasoning", true));
    assert!(selected.record(19, "visible answer", false));
    selected.received(std::time::Instant::now());
    let page = shellboy_tui::selected_events::wait_scoped::<crate::tui_terminal::Native>(
        data_dir,
        instance,
        None,
        false,
        Some("thread".into()),
    )
    .await
    .unwrap();
    let attempts = page.live_text.unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].thread_id, "thread");
    assert_eq!(attempts[0].attempt_id, "fixture-attempt");
    assert!(attempts[0].receive_age_ms.is_some());
    assert_eq!(attempts[0].deltas.len(), 1);
    assert_eq!(attempts[0].deltas[0].text, "visible answer");
    let error = shellboy_tui::selected_events::wait_scoped::<crate::tui_terminal::Native>(
        data_dir,
        "wrong-owner",
        None,
        false,
        Some("thread".into()),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, crate::protocol::ErrorCode::ProtocolMismatch);
    drop(selected);
    drop(hidden);
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

// Prepared fixture rows satisfy the same indexed admission read as a real frame.
async fn install_preview_attempt(control: &crate::control::Control) {
    control.store.database.call(|db| {
        db.execute("UPDATE turn SET state='running' WHERE id='target-run'", [])?;
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation','thread','fixture-attempt','target-run',0,0,'fixture','fixture-model',0,'inflight','{}','2026-11-24T00:00:00Z')", [])?;
        Ok(())
    }).await.unwrap();
}

#[tokio::test]
async fn native_preview_resync_without_replacement_retires_displayed_suffix() {
    preview_gap(false).await;
}

#[tokio::test]
async fn native_empty_answer_gap_keeps_the_next_live_suffix_marked_incomplete() {
    preview_gap(true).await;
}

async fn preview_gap(still_live: bool) {
    let (root, owner, control, server) = fixture().await;
    install_preview_attempt(&control).await;
    let live = control.fixture_live_text("thread");
    use shellboy_tui::ui::UiState;

    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let (send, receive) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    for action in ui.select_thread("thread".into()) {
        send.try_send(action).unwrap();
    }
    crate::test_watchdog::watchdog("native preview resync without replacement", async {
        // This attempt has an empty selected input. Adopt that saved tail
        // before emitting the single provisional frame.
        loop {
            if let Ok(update) = incoming.try_recv() {
                let tail = matches!(&update, UiUpdate::History {
                    thread_id, generation, append: false, total_nodes: 0, ..
                } if thread_id == "thread" && *generation == ui.view().generation);
                ui.apply(update);
                if tail && ui.view().turn_id.as_deref() == Some("target-run") {
                    break;
                }
            } else {
                tokio::task::yield_now().await;
            }
        }
        assert!(live.record(0, "provisional suffix", false));
        while !ui
            .view()
            .nodes()
            .iter()
            .any(|node| node.text == "provisional suffix")
        {
            while let Ok(update) = incoming.try_recv() {
                ui.apply(update);
            }
            tokio::task::yield_now().await;
        }
        let live = if still_live {
            // A single oversized reasoning delta evicts the earlier answer.
            // The owner omits all retained reasoning from the native page.
            let reasoning = "r".repeat(128 * 1024);
            assert!(live.record("provisional suffix".len() as u64, &reasoning, true));
            Some(live)
        } else {
            drop(live);
            control.expire_saved_event_cursor_for_test();
            None
        };
        loop {
            if let Ok(update) = incoming.try_recv() {
                let gap = matches!(&update, UiUpdate::PreviewGap { thread_id, generation }
                    if thread_id == "thread" && *generation == ui.view().generation);
                ui.apply(update);
                if gap {
                    assert!(
                        !ui.view()
                            .nodes()
                            .iter()
                            .any(|node| node.node_id == "fixture-attempt")
                    );
                    break;
                }
            } else {
                tokio::task::yield_now().await;
            }
        }
        if let Some(live) = live {
            assert!(live.record(
                ("provisional suffix".len() + 128 * 1024) as u64,
                "later answer",
                false
            ));
            loop {
                if let Ok(update) = incoming.try_recv() {
                    ui.apply(update);
                    if let Some(node) = ui
                        .view()
                        .nodes()
                        .iter()
                        .find(|node| node.text == "later answer")
                    {
                        assert_eq!(node.node_id, "fixture-attempt");
                        assert!(
                            node.presentation.body_extent_unknown,
                            "missing answer prefix must stay unknown"
                        );
                        break;
                    }
                } else {
                    tokio::task::yield_now().await;
                }
            }
            control.fixture_end_live_text("thread");
            loop {
                if let Ok(update) = incoming.try_recv() {
                    let ended = matches!(&update, UiUpdate::PreviewEnded { attempts, .. }
                        if attempts.iter().any(|attempt| attempt == "fixture-attempt"));
                    ui.apply(update);
                    if ended {
                        assert!(
                            !ui.view()
                                .nodes()
                                .iter()
                                .any(|node| node.node_id == "fixture-attempt")
                        );
                        break;
                    }
                } else {
                    tokio::task::yield_now().await;
                }
            }
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offwindow_sources_are_bounded_and_unavailable_is_not_an_empty_link_list() {
    use crate::{app::DataOwner, control::Control};
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, requests) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(requests));
    owner.db.call(|db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/a','p','m','now')", [])?;
        let call=json!({"text":"[call source](https://example.test/call)"}).to_string();
        let result=json!({"item":{"type":"function_call_output","call_id":"call","output":json!({"status":"exited","exit_code":0,"output":"https://example.test/result"}).to_string()}}).to_string();
        for (id,kind,payload) in [("call","assistant_response",call),("result","tool_result",result),("large","assistant_response",json!({"text":"x".repeat(100_000)}).to_string())] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'now',?3,length(CAST(?3 AS BLOB)))",rusqlite::params![id,kind,payload])?;
        }
        db.execute("INSERT INTO node(id,kind,created_at,deleted_reason)VALUES('deleted','tool_result','now','gc')",[])?;
        Ok(())
    }).await.unwrap();
    let (send, receive) = action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut request = 0;
    let mut links = |node_ids| {
        request += 1;
        attached_links(&send, &incoming, request, node_ids)
    };
    let snapshot = links(vec!["call".into(), "result".into()]).await.unwrap();
    assert_eq!(snapshot.sources.len(), 2);
    let urls = snapshot
        .sources
        .iter()
        .flat_map(|source| &source.links)
        .collect::<Vec<_>>();
    assert!(
        urls.iter()
            .any(|link| link.url == "https://example.test/call")
    );
    assert!(
        urls.iter()
            .any(|link| link.url == "https://example.test/result")
    );
    for ids in [vec![], vec!["call".into(); 3], vec!["x".repeat(257)]] {
        assert_eq!(
            links(ids).await.unwrap_err(),
            "Detail source requires one or two bounded node IDs"
        );
    }
    // Positioned display pages have no whole-payload limit: a large source
    // is available; reclaimed and absent sources are not.
    let large = links(vec!["call".into(), "large".into()]).await.unwrap();
    assert!(large.sources[1].unavailable_reason.is_none());
    for id in ["deleted", "absent"] {
        let snapshot = links(vec!["call".into(), id.into()]).await.unwrap();
        assert_eq!(snapshot.sources[0].node_id, "call");
        assert!(snapshot.sources[0].unavailable_reason.is_none());
        let unavailable = &snapshot.sources[1];
        assert_eq!(unavailable.node_id, id);
        assert!(unavailable.unavailable_reason.is_some());
        assert!(unavailable.fields.is_empty() && unavailable.links.is_empty());
    }
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

async fn attached_links(
    send: &action_channel::ActionSender<crate::client_operation::ClientOperation>,
    incoming: &std::sync::mpsc::Receiver<
        UiUpdate<crate::protocol::ApiError, crate::shared::content_filter::ContentFilterFacts>,
    >,
    request: u64,
    node_ids: Vec<String>,
) -> Result<shellboy_tui::ui_update::DetailSourceSnapshot, String> {
    send.try_send(UiAction::LoadDetailLinks {
        thread_id: "t".into(),
        generation: 1,
        request_id: request,
        node_ids,
    })
    .unwrap();
    crate::test_watchdog::watchdog("attached detail links", async {
        loop {
            while let Ok(update) = incoming.try_recv() {
                if let UiUpdate::DetailLinks {
                    thread_id,
                    generation: 1,
                    request_id,
                    result,
                } = update
                    && thread_id == "t"
                    && request_id == request
                {
                    return result;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}
