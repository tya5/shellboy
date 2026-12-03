//! Map the bounded descendant view request to the existing UI action.
use crate::client_operation::ClientOperation;
use crate::shared::startup::UiLanguage;
use shellboy_tui::thread_patch::safe_watch_text as safe;
use shellboy_tui::ui_action::UiAction;
pub(super) use shellboy_tui::watch::phase_label;
pub use shellboy_tui::watch::{
    BrowserMode, CompletionIdentity, PreparedWatchDetail, VisibleWatchScope, WatchActionKind,
    WatchActionTarget, WatchAge, WatchAgeOrigin, WatchCategory, WatchDetail, WatchPageInfo,
    WatchReader, WatchRow, WatchState, WatchSummary,
};
use std::collections::BTreeMap;

pub use shellboy_tui::selected_lineage::DescendantCount;
#[derive(Default)]
pub(super) struct DescendantView {
    generation: u64,
    roots: Vec<String>,
    read_sequence: u64,
    counts: BTreeMap<String, DescendantCount>,
    error: Option<String>,
}
impl DescendantView {
    pub fn observe(&mut self, mut roots: Vec<String>) -> Option<UiAction<ClientOperation>> {
        roots.sort();
        roots.dedup();
        roots.truncate(2);
        if self.roots == roots {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.read_sequence = 0;
        self.error = None;
        self.counts.retain(|root, _| roots.contains(root));
        self.roots = roots.clone();
        Some(UiAction::ObserveDescendants {
            generation: self.generation,
            roots,
        })
    }
    pub fn accept(
        &mut self,
        generation: u64,
        sequence: u64,
        counts: Vec<DescendantCount>,
        error: Option<String>,
    ) -> bool {
        if generation != self.generation
            || sequence < self.read_sequence
            || counts.len() > 2
            || counts.iter().any(|count| !self.roots.contains(&count.root))
        {
            return false;
        }
        let error = error.map(|text| safe(&text, 512));
        let mut next = BTreeMap::new();
        for root in &self.roots {
            let count = counts
                .iter()
                .find(|count| &count.root == root)
                .cloned()
                .or_else(|| error.as_ref().and_then(|_| self.counts.get(root).cloned()))
                .unwrap_or_else(|| DescendantCount {
                    root: root.clone(),
                    available: false,
                    active: 0,
                    recovery: 0,
                    truncated: false,
                    cycle: false,
                });
            next.insert(root.clone(), count);
        }
        self.read_sequence = sequence;
        let changed = self.counts != next || self.error != error;
        self.counts = next;
        self.error = error;
        changed
    }
    pub(super) fn label_in(&self, root: &str, language: UiLanguage) -> Option<String> {
        let count = self.get(root)?;
        if self.error.is_some() {
            return Some(shellboy_tui::watch::failed_descendant_label(
                count, language,
            ));
        }
        count.label_in(language)
    }
    pub fn get(&self, root: &str) -> Option<&DescendantCount> {
        self.counts.get(root)
    }
}
