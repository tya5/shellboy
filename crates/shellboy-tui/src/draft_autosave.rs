//! Signatures and ordered dirty IDs for the existing bounded draft autosave.
use crate::ui_update::UiUpdate;
use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

#[derive(Clone, PartialEq, Eq)]
pub struct Signature {
    pub draft_id: String,
    pub revision: u64,
    pub cursor: usize,
    pub anchor: ViewAnchor,
    pub follow: bool,
}
impl Signature {
    pub fn of(draft: &DraftSnapshot, anchor: &ViewAnchor, follow: bool) -> Self {
        Self {
            draft_id: draft.draft_id.clone(),
            revision: draft.revision,
            cursor: draft.cursor,
            anchor: anchor.clone(),
            follow,
        }
    }
}
#[derive(Default)]
pub struct Autosave {
    dirty: VecDeque<String>,
    queued: HashSet<String>,
    admitted: BTreeMap<String, Signature>,
    committed: BTreeMap<String, Signature>,
}
impl Autosave {
    pub fn forget_views(&mut self, keys: &BTreeSet<String>) {
        self.dirty.retain(|key| !keys.contains(key));
        self.queued.retain(|key| !keys.contains(key));
        self.admitted.retain(|key, _| !keys.contains(key));
        self.committed.retain(|key, _| !keys.contains(key));
    }
    pub fn settled(&mut self, key: String, stamp: Signature) {
        // An accepted draft settles the attempted navigation, even when that
        // anchor is retired rather than written. It does not settle later edits.
        self.committed.insert(key, stamp);
    }
    pub fn committed(&self, key: &str, stamp: &Signature) -> bool {
        self.committed.get(key) == Some(stamp)
    }
    pub fn pop_dirty(&mut self) -> Option<String> {
        let key = self.dirty.pop_front()?;
        self.queued.remove(&key);
        Some(key)
    }
    pub fn clear_admitted(&mut self, key: &str) {
        self.admitted.remove(key);
    }
    pub fn needs_save(&self, key: &str, stamp: &Signature) -> bool {
        self.admitted.get(key) != Some(stamp)
    }
    pub fn admit(&mut self, key: String, stamp: Signature) {
        self.admitted.insert(key, stamp);
    }
    pub fn cache_bytes(&self, key: &str) -> usize {
        let stamps: usize = [self.admitted.get(key), self.committed.get(key)]
            .into_iter()
            .flatten()
            .map(|stamp| {
                std::mem::size_of::<(String, Signature)>()
                    + 4 * std::mem::size_of::<usize>()
                    + key.len()
                    + stamp.draft_id.capacity()
                    + stamp.anchor.node_id.as_ref().map_or(0, String::capacity)
            })
            .sum();
        // Queued keys are owned once by the set and once by the deque.
        stamps
            + usize::from(self.queued.contains(key))
                * (2 * (std::mem::size_of::<String>() + key.len())
                    + 2 * std::mem::size_of::<usize>())
    }
    pub fn pending(&self) -> bool {
        !self.dirty.is_empty()
    }
    pub fn touch(&mut self, key: &str) {
        if self.queued.insert(key.to_owned()) {
            self.dirty.push_back(key.to_owned());
        }
    }
}
pub fn touched_draft<E, F>(update: &UiUpdate<E, F>) -> Option<&str> {
    match update {
        UiUpdate::SavedMessage { draft_id, .. }
        | UiUpdate::SavedMessagePending { draft_id, .. }
        | UiUpdate::AgentsSelected { draft_id, .. }
        | UiUpdate::Receipt { draft_id, .. }
        | UiUpdate::ClipboardPasteSettled {
            draft_id,
            attachment: Some(_),
            ..
        }
        | UiUpdate::RestoredSnapshot { draft_id, .. } => Some(draft_id.as_str()),
        UiUpdate::DraftRecovery { target, .. } => Some(target.draft_id.as_str()),
        UiUpdate::CommandOutcome { submission, .. } => Some(submission.draft_id.as_str()),
        _ => None,
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_touches_keep_one_entry_and_do_not_jump_the_queue() {
        let mut autosave = Autosave::default();
        autosave.touch("first");
        autosave.touch("second");
        for _ in 0..1000 {
            autosave.touch("first");
        }
        assert_eq!(autosave.pop_dirty().as_deref(), Some("first"));
        assert_eq!(autosave.pop_dirty().as_deref(), Some("second"));
        assert_eq!(autosave.pop_dirty(), None);
    }
}
