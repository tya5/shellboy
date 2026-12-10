//! Frontend observation context, separate from UI views and durable Thread state.
use crate::history_node::UiNode;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct ToolObservation {
    pub revision: u64,
    pub view_revision: u64,
    pub anchor: Option<shellboy_protocol::draft::ViewAnchor>,
    pub nodes: Vec<UiNode>,
}
#[derive(Default)]
pub struct Selection {
    pub generations: HashMap<String, u64>,
    pub active_thread: Option<String>,
    pub active_draft: Option<String>,
    pub progress_running: bool,
    pub progress_epoch: u64,
    pub pause_notification_epoch: u64,
    pub cancel: CancellationToken,
    pub tool_scope: Option<ToolObservation>,
    refresh_not_before: Option<tokio::time::Instant>,
    // Only the selected projection's bounded child rows are dependencies.
}
impl Selection {
    pub fn observe_tools(
        &mut self,
        thread: &str,
        generation: u64,
        mut scope: ToolObservation,
    ) -> Result<bool, &'static str> {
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
            return Err("Paused tool scope exceeds its bounded source allowance");
        }
        if self.tool_scope.as_ref().is_some_and(|old| {
            old.revision > scope.revision
                || (old.revision == scope.revision && old.view_revision == scope.view_revision)
        }) {
            return Ok(false);
        }
        scope.nodes = scope.nodes.iter().filter_map(UiNode::tool_stub).collect();
        self.tool_scope = Some(scope);
        Ok(true)
    }

    pub fn refresh_ready(&self, thread: &str, now: tokio::time::Instant) -> bool {
        self.active_thread.as_deref() != Some(thread)
            || self.refresh_not_before.is_none_or(|due| now >= due)
    }
    pub fn periodic_refresh_thread(
        &self,
        refreshing: &std::collections::HashSet<String>,
    ) -> Option<String> {
        self.active_thread
            .as_ref()
            .filter(|thread| self.progress_running && !refreshing.contains(*thread))
            .cloned()
    }
    pub fn refresh_started(&mut self, thread: &str, now: tokio::time::Instant) {
        if self.active_thread.as_deref() == Some(thread) {
            self.refresh_not_before = Some(now + std::time::Duration::from_millis(500));
        }
    }
    pub fn refresh_deadline(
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
    pub fn clear_tools(&mut self, thread: &str, generation: u64) {
        if self.active_thread.as_deref() == Some(thread)
            && self.generations.get(thread) == Some(&generation)
        {
            self.tool_scope = None;
        }
    }
    fn refresh(&mut self) {
        self.progress_epoch = self.progress_epoch.wrapping_add(1);
        // A new activity epoch needs a fresh projection before periodic polling.
        // The selection or saved change already requests its own observation.
        self.progress_running = false;
    }
    fn replace_token(&mut self) {
        self.tool_scope = None;
        self.refresh_not_before = None;
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
    }
    pub fn activate_draft(&mut self, draft: String) {
        self.progress_epoch = self.progress_epoch.wrapping_add(1);
        self.replace_token();
        self.active_draft = Some(draft);
        self.active_thread = None;
        self.progress_running = false;
    }
    pub fn select_thread(&mut self, thread: String, generation: u64) {
        self.refresh();
        self.replace_token();
        self.active_thread = Some(thread.clone());
        self.active_draft = None;
        self.generations.insert(thread, generation);
    }
    pub fn sent(&mut self, thread: &str, draft: &str) {
        if self.active_draft.as_deref() == Some(draft) {
            self.active_thread = Some(thread.to_owned());
            self.refresh();
        }
        self.generations.entry(thread.to_owned()).or_insert(0);
    }
    pub fn retire_generations(&mut self, in_use: impl Fn(&str) -> bool) {
        self.generations
            .retain(|thread, _| self.active_thread.as_deref() == Some(thread) || in_use(thread));
    }
    pub fn changed(&mut self, thread: &str) {
        if self.active_thread.as_deref() == Some(thread) {
            self.refresh();
        }
    }
    pub fn note_pause_notification(&mut self) {
        self.pause_notification_epoch = self.pause_notification_epoch.wrapping_add(1);
    }
    pub fn accepts(&self, thread: &str, generation: u64, epoch: u64) -> bool {
        self.active_thread.as_deref() == Some(thread)
            && epoch == self.progress_epoch
            && self.generations.get(thread) == Some(&generation)
    }
}
