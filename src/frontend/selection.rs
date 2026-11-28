//! Frontend observation context, separate from UI views and durable Thread state.
use super::{ApiError, UiUpdate, UpdateTarget, activity, status, update};
use crate::ui::ToolObservation;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;
#[derive(Default)]
pub(super) struct Selection {
    pub(super) generations: HashMap<String, u64>,
    pub(super) active_thread: Option<String>,
    pub(super) active_draft: Option<String>,
    pub(super) progress_running: bool,
    pub(super) progress_epoch: u64,
    pub(super) pause_notification_epoch: u64,
    pub(super) cancel: CancellationToken,
    pub(super) tool_scope: Option<ToolObservation>,
    refresh_not_before: Option<tokio::time::Instant>,
    // Only the selected projection's bounded child rows are dependencies.
}
impl Selection {
    pub(super) fn refresh_ready(&self, thread: &str, now: tokio::time::Instant) -> bool {
        self.active_thread.as_deref() != Some(thread)
            || self.refresh_not_before.is_none_or(|due| now >= due)
    }
    pub(super) fn periodic_refresh_thread(
        &self,
        refreshing: &std::collections::HashSet<String>,
    ) -> Option<String> {
        self.active_thread
            .as_ref()
            .filter(|thread| self.progress_running && !refreshing.contains(*thread))
            .cloned()
    }
    pub(super) fn refresh_started(&mut self, thread: &str, now: tokio::time::Instant) {
        if self.active_thread.as_deref() == Some(thread) {
            self.refresh_not_before = Some(now + std::time::Duration::from_millis(500));
        }
    }
    pub(super) fn refresh_deadline(
        &self,
        dirty: &std::collections::HashSet<String>,
        refreshing: &std::collections::HashSet<String>,
    ) -> Option<tokio::time::Instant> {
        let thread = self.active_thread.as_ref()?;
        if !dirty.contains(thread) || refreshing.contains(thread) {
            return None;
        }
        self.refresh_not_before
    }
    pub(super) fn observe_tools(
        &mut self,
        thread: &str,
        generation: u64,
        mut scope: ToolObservation,
    ) -> Result<bool, ApiError> {
        if self.active_thread.as_deref() != Some(thread)
            || self.generations.get(thread) != Some(&generation)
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
        if self.tool_scope.as_ref().is_some_and(|old| {
            old.revision > scope.revision
                || (old.revision == scope.revision && old.view_revision == scope.view_revision)
        }) {
            return Ok(false);
        }
        scope.nodes = scope
            .nodes
            .iter()
            .filter_map(crate::ui::UiNode::tool_stub)
            .collect();
        self.tool_scope = Some(scope);
        Ok(true)
    }
    pub(super) fn clear_tools(&mut self, thread: &str, generation: u64) {
        if self.active_thread.as_deref() == Some(thread)
            && self.generations.get(thread) == Some(&generation)
        {
            self.tool_scope = None;
        }
    }
    fn refresh(&mut self) {
        self.progress_epoch = self.progress_epoch.wrapping_add(1);
        self.progress_running = true;
    }
    fn replace_token(&mut self) {
        self.tool_scope = None;
        self.refresh_not_before = None;
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
    }
    pub(super) fn activate_draft(&mut self, draft: String) {
        self.progress_epoch = self.progress_epoch.wrapping_add(1);
        self.replace_token();
        self.active_draft = Some(draft);
        self.active_thread = None;
        self.progress_running = false;
    }
    pub(super) fn select_thread(&mut self, thread: String, generation: u64) {
        self.refresh();
        self.replace_token();
        self.active_thread = Some(thread.clone());
        self.active_draft = None;
        self.generations.insert(thread, generation);
    }
    pub(super) fn sent(&mut self, thread: &str, draft: &str) {
        if self.active_draft.as_deref() == Some(draft) {
            self.active_thread = Some(thread.to_owned());
            self.refresh();
        }
        self.generations.entry(thread.to_owned()).or_insert(0);
    }
    pub(super) fn retire_generations(&mut self, in_use: impl Fn(&str) -> bool) {
        self.generations
            .retain(|thread, _| self.active_thread.as_deref() == Some(thread) || in_use(thread));
    }
    pub(super) fn changed(&mut self, thread: &str) {
        if self.active_thread.as_deref() == Some(thread) {
            self.refresh();
        }
    }
    pub(super) fn note_pause_notification(&mut self) {
        self.pause_notification_epoch = self.pause_notification_epoch.wrapping_add(1);
    }
    pub(super) async fn handle_initial_activity(
        &mut self,
        updates: &impl UpdateTarget,
        dirty_threads: &mut std::collections::HashSet<String>,
        (thread, generation, epoch, pause_epoch): (String, u64, u64, u64),
        result: Result<activity::Projection, ApiError>,
    ) {
        if self.pause_notification_epoch == pause_epoch {
            self.publish_activity(updates, thread, generation, epoch, result)
                .await;
        } else if self.accepts(&thread, generation, epoch) {
            dirty_threads.insert(thread);
        }
    }
    pub(super) fn accepts(&self, thread: &str, generation: u64, epoch: u64) -> bool {
        self.active_thread.as_deref() == Some(thread)
            && epoch == self.progress_epoch
            && self.generations.get(thread) == Some(&generation)
    }
    pub(super) async fn publish_activity(
        &mut self,
        updates: &impl UpdateTarget,
        thread: String,
        generation: u64,
        epoch: u64,
        result: Result<activity::Projection, ApiError>,
    ) {
        if !self.accepts(&thread, generation, epoch) {
            return;
        }
        match result {
            Ok(projection) => {
                self.progress_running = projection.poll_running;
                update(updates, projection.progress_update(&thread)).await;
                update(
                    updates,
                    projection.into_activity_update(&thread, generation, epoch),
                )
                .await;
            }
            Err(error) => {
                self.progress_running = false;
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
}

#[cfg(test)]
mod refresh_scope_tests {
    use super::*;
    use crate::{
        presentation::{BlockKind, PresentationBlock, ToolPresentation},
        ui::UiNode,
    };
    #[test]
    fn finished_observation_retires_generation_without_admitting_stale_results() {
        let mut selection = Selection::default();
        selection.select_thread("in-flight".into(), 1);
        for generation in 2..100 {
            selection.select_thread(format!("visited-{generation}"), generation);
            selection.retire_generations(|thread| thread == "in-flight");
            assert_eq!(selection.generations.len(), 2);
            assert!(!selection.accepts("in-flight", 1, selection.progress_epoch));
        }
        selection.retire_generations(|_| false);
        assert!(!selection.generations.contains_key("in-flight"));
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
                presentation: crate::presentation::NodePresentation {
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
        selected
            .handle_initial_activity(
                &updates,
                &mut dirty,
                ("a".into(), 1, old_epoch, pause_epoch),
                error(),
            )
            .await;
        assert!(incoming.try_recv().is_err());
        assert!(dirty.is_empty());
        selected.note_pause_notification();
        selected
            .handle_initial_activity(
                &updates,
                &mut dirty,
                ("b".into(), 2, epoch, pause_epoch),
                error(),
            )
            .await;
        assert!(incoming.try_recv().is_err());
        assert_eq!(dirty, std::collections::HashSet::from(["b".to_owned()]));
        let current_pause = selected.pause_notification_epoch;
        selected
            .handle_initial_activity(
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
        selected
            .publish_activity(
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
        assert!(selected.observe_tools("t", 1, scope(5, 3)).unwrap());
        let saved = &selected.tool_scope.as_ref().unwrap().nodes[0];
        assert!(saved.text.is_empty() && saved.presentation.blocks[0].text.is_empty());
        assert_eq!(
            saved.presentation.blocks[0].tool.as_ref().unwrap().call_id,
            "saved-call"
        );
        assert!(!selected.observe_tools("t", 1, scope(4, 3)).unwrap());
        assert!(!selected.observe_tools("t", 1, scope(5, 3)).unwrap());
        assert!(!selected.observe_tools("other", 1, scope(6, 4)).unwrap());
        assert!(!selected.observe_tools("t", 2, scope(6, 4)).unwrap());
        let mut huge = scope(6, 4);
        huge.nodes = vec![huge.nodes[0].clone(); 129];
        assert!(selected.observe_tools("t", 1, huge).is_err());
        assert_eq!(selected.tool_scope.as_ref().unwrap().revision, 5);
        selected.clear_tools("other", 1);
        assert!(selected.tool_scope.is_some());
        selected.clear_tools("t", 1);
        assert!(selected.tool_scope.is_none());
        selected.observe_tools("t", 1, scope(7, 4)).unwrap();
        selected.activate_draft("draft".into());
        assert!(selected.tool_scope.is_none());
    }
}
