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
