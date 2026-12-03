use crate::tui_attached_fixture::{finish_bridge, fixture_with_language, run_attached_fixture};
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
