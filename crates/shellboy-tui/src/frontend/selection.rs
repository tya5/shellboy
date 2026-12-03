use super::{ApiError, UpdateTarget, activity, status, update};
pub(super) use shellboy_tui::selection::Selection;
use shellboy_tui::selection::ToolObservation;
use shellboy_tui::ui_update::UiUpdate;

pub(super) fn observe_tools(
    selection: &mut Selection,
    thread: &str,
    generation: u64,
    mut scope: ToolObservation,
) -> Result<bool, ApiError> {
    if selection.active_thread.as_deref() != Some(thread)
        || selection.generations.get(thread) != Some(&generation)
    {
        return Ok(false);
    }
    if scope.nodes.len() > 128
        || scope
            .nodes
            .iter()
            .any(|node| node.node_id.is_empty() || node.node_id.len() > 256)
    {
        return Err(ApiError::new(
            crate::protocol::ErrorCode::InputLimit,
            "Paused tool scope exceeds its bounded source allowance",
        ));
    }
    if selection.tool_scope.as_ref().is_some_and(|old| {
        old.revision > scope.revision
            || (old.revision == scope.revision && old.view_revision == scope.view_revision)
    }) {
        return Ok(false);
    }
    scope.nodes = scope
        .nodes
        .iter()
        .filter_map(shellboy_tui::history_node::UiNode::tool_stub)
        .collect();
    selection.tool_scope = Some(scope);
    Ok(true)
}
pub(super) async fn handle_initial_activity(
    selection: &mut Selection,
    updates: &impl UpdateTarget,
    dirty_threads: &mut std::collections::HashSet<String>,
    (thread, generation, epoch, pause_epoch): (String, u64, u64, u64),
    result: Result<activity::Projection, ApiError>,
) {
    if selection.pause_notification_epoch == pause_epoch {
        publish_activity(selection, updates, thread, generation, epoch, result).await;
    } else if selection.accepts(&thread, generation, epoch) {
        dirty_threads.insert(thread);
    }
}
pub(super) async fn publish_activity(
    selection: &mut Selection,
    updates: &impl UpdateTarget,
    thread: String,
    generation: u64,
    epoch: u64,
    result: Result<activity::Projection, ApiError>,
) {
    if !selection.accepts(&thread, generation, epoch) {
        return;
    }
    match result {
        Ok(projection) => {
            selection.progress_running = projection.poll_running;
            update(updates, projection.progress_update(&thread)).await;
            update(
                updates,
                projection.into_activity_update(&thread, generation, epoch),
            )
            .await;
        }
        Err(error) => {
            selection.progress_running = false;
            update(
                updates,
                UiUpdate::ActivityUnavailable {
                    thread_id: thread.clone(),
                    generation,
                    epoch,
                },
            )
            .await;
            status(updates, Some(thread), error).await;
        }
    }
}

#[cfg(test)]
mod refresh_scope_tests {
    use super::*;
    use shellboy_tui::history_node::UiNode;
    use shellboy_tui::presentation::{BlockKind, PresentationBlock, ToolPresentation};
    #[test]
    fn finished_observation_retires_generation_without_admitting_stale_results() {
        let mut selection = Selection::default();
        selection.select_thread("in-flight".into(), 1);
        for generation in 2..100 {
            selection.select_thread(format!("visited-{generation}"), generation);
            selection.retire_generations(|thread| thread == "in-flight");
            assert!(!selection.accepts("in-flight", 1, selection.progress_epoch));
        }
        selection.retire_generations(|_| false);
        selection.select_thread("in-flight".into(), 100);
        assert!(!selection.accepts("in-flight", 1, selection.progress_epoch));
        assert!(selection.accepts("in-flight", 100, selection.progress_epoch));
    }

    fn scope(revision: u64, view_revision: u64) -> ToolObservation {
        ToolObservation {
            revision,
            view_revision,
            nodes: vec![UiNode {
                node_id: "call".into(),
                role: "assistant".into(),
                text: "BODY_MUST_NOT_BE_RETAINED".into(),
                total_chars: 25,
                presentation: shellboy_tui::presentation::NodePresentation {
                    blocks: vec![PresentationBlock {
                        kind: BlockKind::ToolCall,
                        text: "raw block".into(),
                        tool: Some(ToolPresentation {
                            call_id: "saved-call".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            }],
        }
    }
    #[tokio::test]
    async fn initial_activity_handler_rejects_results_from_an_old_selection_or_pause() {
        let mut selected = Selection::default();
        selected.select_thread("a".into(), 1);
        let old_epoch = selected.progress_epoch;
        let pause_epoch = selected.pause_notification_epoch;
        selected.select_thread("b".into(), 2);
        let epoch = selected.progress_epoch;
        let (updates, incoming) = std::sync::mpsc::sync_channel(4);
        let mut dirty = std::collections::HashSet::new();
        let error = || {
            Err(ApiError::new(
                crate::protocol::ErrorCode::IoFailed,
                "synthetic read failure",
            ))
        };
        handle_initial_activity(
            &mut selected,
            &updates,
            &mut dirty,
            ("a".into(), 1, old_epoch, pause_epoch),
            error(),
        )
        .await;
        assert!(incoming.try_recv().is_err());
        assert!(dirty.is_empty());
        selected.note_pause_notification();
        handle_initial_activity(
            &mut selected,
            &updates,
            &mut dirty,
            ("b".into(), 2, epoch, pause_epoch),
            error(),
        )
        .await;
        assert!(incoming.try_recv().is_err());
        assert_eq!(dirty, std::collections::HashSet::from(["b".to_owned()]));
        let current_pause = selected.pause_notification_epoch;
        handle_initial_activity(
            &mut selected,
            &updates,
            &mut dirty,
            ("b".into(), 2, epoch, current_pause),
            error(),
        )
        .await;
        assert!(
            matches!(incoming.try_recv().unwrap(), UiUpdate::ActivityUnavailable {thread_id, generation:2, ..} if thread_id == "b")
        );
    }

    #[tokio::test]
    async fn nonterminal_activity_read_failure_publishes_unavailable_and_status() {
        let mut selected = Selection::default();
        selected.select_thread("t".into(), 7);
        let epoch = selected.progress_epoch;
        let (updates, incoming) = std::sync::mpsc::sync_channel(4);
        publish_activity(
            &mut selected,
            &updates,
            "t".into(),
            7,
            epoch,
            Err(ApiError::new(
                crate::protocol::ErrorCode::IoFailed,
                "synthetic observation failure",
            )),
        )
        .await;
        match incoming.try_recv().unwrap() {
            UiUpdate::ActivityUnavailable {
                thread_id,
                generation,
                epoch: actual_epoch,
            } => assert_eq!(
                (thread_id.as_str(), generation, actual_epoch),
                ("t", 7, epoch)
            ),
            update => panic!("expected nonterminal ActivityUnavailable, got {update:?}"),
        }
        match incoming.try_recv().unwrap() {
            UiUpdate::Status { thread_id, text } => {
                assert_eq!(thread_id.as_deref(), Some("t"));
                assert!(text.contains("synthetic observation failure"));
            }
            update => panic!("expected scoped status after observation loss, got {update:?}"),
        }
        assert!(!selected.progress_running);
    }

    #[test]
    fn periodic_ticks_during_an_idle_changed_read_do_not_queue_a_second_observation() {
        let mut selected = Selection::default();
        selected.select_thread("t".into(), 1);
        selected.changed("t");
        let epoch = selected.progress_epoch;
        let mut refreshing = std::collections::HashSet::from(["t".to_owned()]);
        let mut dirty = std::collections::HashSet::new();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("periodic-poll-witness.jsonl");
        let mut witness = std::fs::File::create(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        use std::io::Write;
        for tick in 0..8 {
            if let Some(thread) = selected.periodic_refresh_thread(&refreshing) {
                dirty.insert(thread);
            }
            writeln!(
                witness,
                "{}",
                serde_json::json!({"tick":tick,"dirty_threads":dirty.len()})
            )
            .unwrap();
        }
        assert!(
            dirty.is_empty(),
            "a progress tick is not another saved Changed event"
        );
        assert!(selected.accepts("t", 1, epoch));
        selected.progress_running = false; // The admitted snapshot has idle activity.
        refreshing.remove("t");
        assert!(selected.periodic_refresh_thread(&refreshing).is_none());
        assert!(
            dirty.is_empty(),
            "idle completion must not leave a queued second read"
        );
        writeln!(
            witness,
            "{}",
            serde_json::json!({"event":"idle_complete","dirty_threads":dirty.len()})
        )
        .unwrap();
        drop(witness);
        assert_eq!(std::fs::read_to_string(path).unwrap().lines().count(), 9);
    }
    #[test]
    fn real_changed_during_a_read_still_invalidates_old_activity_and_gets_another_read() {
        let mut selected = Selection::default();
        selected.select_thread("t".into(), 1);
        let old_epoch = selected.progress_epoch;
        let mut refreshing = std::collections::HashSet::from(["t".to_owned()]);
        selected.changed("t");
        let dirty = std::collections::HashSet::from(["t".to_owned()]);
        assert!(!selected.accepts("t", 1, old_epoch));
        assert!(selected.periodic_refresh_thread(&refreshing).is_none());
        assert!(
            dirty.contains("t"),
            "real Changed remains dirty independently of ticks"
        );
        refreshing.clear();
        assert_eq!(
            selected.periodic_refresh_thread(&refreshing).as_deref(),
            Some("t")
        );
    }
    #[test]
    fn changed_bursts_share_one_start_deadline_and_switch_resets_it() {
        let mut selected = Selection::default();
        selected.select_thread("t".into(), 1);
        let start = tokio::time::Instant::now();
        assert!(selected.refresh_ready("t", start));
        selected.refresh_started("t", start);
        for _ in 0..100 {
            selected.changed("t");
        }
        let dirty = std::collections::HashSet::from(["t".into()]);
        assert_eq!(
            selected.refresh_deadline(&dirty, &Default::default()),
            Some(start + std::time::Duration::from_millis(500))
        );
        assert!(!selected.refresh_ready("t", start + std::time::Duration::from_millis(499)));
        assert!(selected.refresh_ready("t", start + std::time::Duration::from_millis(500)));
        assert!(selected.refresh_ready("hidden", start));
        assert!(
            selected
                .refresh_deadline(&dirty, &std::collections::HashSet::from(["t".into()]))
                .is_none()
        );
        selected.select_thread("new".into(), 2);
        assert!(selected.refresh_ready("new", start));
        assert!(
            selected
                .refresh_deadline(&dirty, &Default::default())
                .is_none()
        );
    }
    #[test]
    fn tool_scope_is_bounded_metadata_only_and_old_or_foreign_registrations_do_not_replace_it() {
        let mut selected = Selection::default();
        selected.select_thread("t".into(), 1);
        assert!(observe_tools(&mut selected, "t", 1, scope(5, 3)).unwrap());
        let saved = &selected.tool_scope.as_ref().unwrap().nodes[0];
        assert!(saved.text.is_empty() && saved.presentation.blocks[0].text.is_empty());
        assert_eq!(
            saved.presentation.blocks[0].tool.as_ref().unwrap().call_id,
            "saved-call"
        );
        assert!(!observe_tools(&mut selected, "t", 1, scope(4, 3)).unwrap());
        assert!(!observe_tools(&mut selected, "t", 1, scope(5, 3)).unwrap());
        assert!(!observe_tools(&mut selected, "other", 1, scope(6, 4)).unwrap());
        assert!(!observe_tools(&mut selected, "t", 2, scope(6, 4)).unwrap());
        let mut huge = scope(6, 4);
        huge.nodes = vec![huge.nodes[0].clone(); 129];
        assert!(observe_tools(&mut selected, "t", 1, huge).is_err());
        assert_eq!(selected.tool_scope.as_ref().unwrap().revision, 5);
        selected.clear_tools("other", 1);
        assert!(selected.tool_scope.is_some());
        selected.clear_tools("t", 1);
        assert!(selected.tool_scope.is_none());
        observe_tools(&mut selected, "t", 1, scope(7, 4)).unwrap();
        selected.activate_draft("draft".into());
        assert!(selected.tool_scope.is_none());
    }
}
