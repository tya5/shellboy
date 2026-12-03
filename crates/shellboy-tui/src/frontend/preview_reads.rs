//! Untimed, bounded preview preparation in the existing frontend read workers.
use shellboy_protocol::startup::UiLanguage;
use shellboy_tui::{
    history_items::Preview,
    selected_preview::{Source, tool_preview},
};

pub(super) async fn load<H: shellboy_tui::host::Host>(
    owner: shellboy_tui::selected_history::Owner<'_, H>,
    source: Source<'_>,
    limit: usize,
    language: UiLanguage,
) -> Result<Preview, String> {
    let page = shellboy_tui::selected_preview::load(owner, source, limit)
        .await
        .map_err(|error| error.to_string())?;
    Ok(tool_preview(page, language))
}

#[cfg(test)]
mod cancelled_reader_tests {
    use shellboy_tui::history_items::{ItemKey, ItemState};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };
    use tokio::{
        sync::{Notify, Semaphore, oneshot},
        task::JoinSet,
    };
    #[tokio::test(start_paused = true)]
    async fn pending_reader_survives_virtual_delay_but_close_releases_its_slot_and_reopen_is_fresh()
    {
        let slots = Arc::new(Semaphore::new(1));
        let mut workers = JoinSet::new();
        let mut items = ItemState::default();
        let key = ItemKey::Node("one".into());
        let gate = Arc::new(Notify::new());
        let done = Arc::new(AtomicBool::new(false));
        items.request(&key, "outcome");
        let token = items.preview_cancel(&key).unwrap();
        let (entered, wait) = oneshot::channel();
        let (release, completed) = (gate.clone(), done.clone());
        assert!(crate::tui_runner::admission::spawn_read(
            &mut workers,
            &slots,
            &token,
            async move {
                entered.send(()).unwrap();
                release.notified().await;
                completed.store(true, Ordering::SeqCst);
            }
        ));
        wait.await.unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(!done.load(Ordering::SeqCst));
        assert_eq!(slots.available_permits(), 0);
        items.cancel_request(&key);
        workers.join_next().await.unwrap().unwrap();
        assert_eq!(slots.available_permits(), 1);
        assert!(!done.load(Ordering::SeqCst));
        items.request(&key, "outcome");
        let token = items.preview_cancel(&key).unwrap();
        let (release, completed) = (gate.clone(), done.clone());
        assert!(crate::tui_runner::admission::spawn_read(
            &mut workers,
            &slots,
            &token,
            async move {
                release.notified().await;
                completed.store(true, Ordering::SeqCst);
            }
        ));
        gate.notify_one();
        workers.join_next().await.unwrap().unwrap();
        assert!(done.load(Ordering::SeqCst));
        assert_eq!(slots.available_permits(), 1);
    }
}

#[cfg(test)]
mod terminal_refresh_tests {
    use crate::{
        shared::startup::UiLanguage, tui_host::selected_owner, tui_runner::history_reader,
    };
    #[tokio::test]
    async fn native_failed_metadata_refreshes_do_not_mint_observation_notices() {
        let (_root, owner, control, server) = crate::tui_runner::control_tests::fixture().await;
        owner
            .db
            .call(|db| {
                crate::control::test_support::seed_failed_history_tool(db)?;
                Ok(())
            })
            .await
            .unwrap();
        let native = selected_owner(&control);
        let mut stamp = None;
        for _ in 0..3 {
            let page = history_reader::read_page(
                UiLanguage::Ja,
                &native,
                80,
                &[],
                history_reader::window_args(
                    "thread",
                    history_reader::Anchor::Node("no-raw-node".into()),
                    0,
                    0,
                    Vec::new(),
                ),
                None,
                |items| 0..items.len(),
                |_| None,
            )
            .await
            .unwrap();
            let [node] = page.nodes.as_slice() else {
                panic!("the exact selected tool result must be present");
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
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
