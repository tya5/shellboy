//! Untimed, bounded preview preparation in the existing frontend read workers.
use crate::{protocol::*, shared::startup::UiLanguage};

pub(super) struct Source<'a> {
    pub thread: &'a str,
    pub node: &'a str,
    pub group: Option<&'a str>,
    pub call: &'a str,
}

pub(super) async fn load(
    owner: super::native_history::Owner<'_>,
    source: Source<'_>,
    limit: usize,
    language: UiLanguage,
) -> Result<crate::ui::ToolPreview, String> {
    let result = async {
        let window = owner
            .window(HistoryWindowArgs {
                thread_id: source.thread.to_owned(),
                include_observation: true,
                observe_node_ids: vec![source.node.to_owned()],
                items: false,
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                before: 0,
                after: 0,
                excerpt_chars: 0,
            })
            .await?;
        let observation = window
            .observation
            .ok_or_else(|| ApiError::new(ErrorCode::IoFailed, "Missing selected observation"))?;
        let unavailable = || {
            ApiError::new(
                ErrorCode::TargetUnavailable,
                "Saved tool output is unavailable",
            )
        };
        let mut matches = observation.tools.calls.iter().filter(|call| {
            call.node_id == source.node
                && call.call_id == source.call
                && source.group.is_none_or(|group| group == call.group_id)
        });
        let call = matches
            .next()
            .filter(|_| matches.next().is_none())
            .ok_or_else(unavailable)?;
        let execution = call.execution_id.as_deref().ok_or_else(unavailable)?;
        let output: ShellOutput = owner
            .call(Command::ShellRead(ShellReadArgs {
                execution_id: execution.to_owned(),
                expected_owner: Some(call.shell_owner.clone().ok_or_else(unavailable)?),
                tail: true,
                segments: true,
                cursor: None,
                encoding: None,
                limit_bytes: limit as u32,
            }))
            .await?;
        let terminal = matches!(
            call.shell_state.as_deref(),
            Some("exited" | "failed" | "stopped")
        );
        let page = super::streams::from_native_tail(execution, output, limit, terminal)?;
        Ok::<_, ApiError>(super::tool_preview(page, language))
    }
    .await;
    result.map_err(|error| error.to_string())
}

#[cfg(test)]
mod cancelled_reader_tests {
    use crate::ui::{ItemKey, PreviewItemState};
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
        let mut items = PreviewItemState::default();
        let key = ItemKey::Node("one".into());
        let gate = Arc::new(Notify::new());
        let done = Arc::new(AtomicBool::new(false));
        items.request(&key, "outcome");
        let token = items.preview_cancel(&key).unwrap();
        let (entered, wait) = oneshot::channel();
        let (release, completed) = (gate.clone(), done.clone());
        assert!(crate::frontend::admission::spawn_read(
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
        assert!(crate::frontend::admission::spawn_read(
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
        frontend::{history_reader, selected_owner},
        shared::startup::UiLanguage,
    };
    #[tokio::test]
    async fn native_failed_metadata_refreshes_do_not_mint_observation_notices() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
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
