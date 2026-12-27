//! Retained History layout data and its cache keys.
use crate::{
    history_items::{ItemKey, RowSource, key_bytes, region_bytes},
    presentation::line_storage_bytes,
    theme,
};
use ratatui::text::Line;
use shellboy_protocol::startup::UiLanguage;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

// Cache keys contain revisions rather than copies or hashes of retained source
// bodies. Normal input/status drawing therefore does no history-body scan.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HistoryLayoutKey {
    pub language: UiLanguage,
    pub clock_offset_seconds: i32,
    pub terminal_width: Option<u8>,
    pub view: String,
    pub thread: Option<String>,
    pub history_revision: u64,
    pub selection_revision: u64,
    pub anchor: Option<String>,
    pub expanded: Vec<String>,
    pub items_revision: u64,
    pub focused_item: Option<ItemKey>,
    pub describe_calls: bool,
    pub palette: theme::Palette,
    pub width: u16,
}
pub struct HistoryLayout {
    pub text: String,
    pub styled: Vec<Line<'static>>,
    pub lines: usize,
    pub targets: Vec<Arc<str>>,
    pub sources: Vec<RowSource>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RenderUnitKey {
    pub thread: Option<String>,
    pub language: UiLanguage,
    pub clock_offset_seconds: i32,
    pub terminal_width: Option<u8>,
    pub start: usize,
    pub end: usize,
    pub width: u16,
    pub stamps: Vec<([u8; 32], usize, usize)>,
    pub expanded: Vec<bool>,
    pub preceding_links: Vec<Arc<str>>,
    pub item: Option<ItemKey>,
    pub block_index: usize,
    pub item_revision: u64,
    pub focused: bool,
    pub describe_calls: bool,
    pub dependency: Option<usize>,
    pub palette: theme::Palette,
}
impl RenderUnitKey {
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.thread.as_ref().map_or(0, String::capacity)
            + self.stamps.capacity() * std::mem::size_of::<([u8; 32], usize, usize)>()
            + self.item.as_ref().map_or(0, key_bytes)
            + self.expanded.capacity()
            + self.preceding_links.capacity() * std::mem::size_of::<Arc<str>>()
            + self
                .preceding_links
                .iter()
                .map(|link| link.len())
                .sum::<usize>()
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayoutKey {
    History(HistoryLayoutKey),
    Unit(RenderUnitKey),
}
struct LayoutEntry {
    value: Arc<HistoryLayout>,
    bytes: usize,
    touched: Instant,
}
impl LayoutEntry {
    fn pinned(&self, frame: Option<Instant>) -> bool {
        frame.is_some_and(|frame| self.touched >= frame)
    }
}
impl HistoryLayoutKey {
    pub fn bytes(&self) -> usize {
        self.view.capacity()
            + self.thread.as_ref().map_or(0, String::capacity)
            + self.focused_item.as_ref().map_or(0, key_bytes)
            + self.anchor.as_ref().map_or(0, String::capacity)
            + self.expanded.capacity() * std::mem::size_of::<String>()
            + self.expanded.iter().map(String::capacity).sum::<usize>()
    }
}

#[derive(Default)]
pub struct LayoutStorage {
    bytes: usize,
    entries: BTreeMap<LayoutKey, LayoutEntry>,
}
impl LayoutStorage {
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }
    pub fn evict_oldest(&mut self, frame: Instant) -> bool {
        let Some(key) = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.pinned(Some(frame)))
            .min_by_key(|(_, entry)| entry.touched)
            .map(|(key, _)| key.clone())
        else {
            return false;
        };
        self.bytes -= self.entries.remove(&key).unwrap().bytes;
        true
    }
    pub fn accounting(&self, frame: Option<Instant>) -> (usize, usize) {
        let pinned = self
            .entries
            .values()
            .filter(|entry| entry.pinned(frame))
            .map(|entry| entry.bytes)
            .sum::<usize>();
        (self.bytes - pinned, pinned)
    }
    fn lookup(&mut self, key: &LayoutKey) -> Option<&Arc<HistoryLayout>> {
        let entry = self.entries.get_mut(key)?;
        entry.touched = Instant::now();
        Some(&entry.value)
    }
    fn admit(&mut self, key: LayoutKey, value: Arc<HistoryLayout>, bytes: usize, budget: usize) {
        if bytes > budget || budget == 0 {
            return;
        }
        if let Some(old) = self.entries.insert(
            key,
            LayoutEntry {
                value,
                bytes,
                touched: Instant::now(),
            },
        ) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
    }
    pub fn remove_deleted(&mut self, threads: &BTreeSet<String>, views: &BTreeSet<String>) {
        let bytes = &mut self.bytes;
        self.entries.retain(|key, entry| {
            let thread = match key {
                LayoutKey::History(key) => &key.thread,
                LayoutKey::Unit(key) => &key.thread,
            };
            let remove = thread.as_ref().is_some_and(|id| threads.contains(id))
                || matches!(key, LayoutKey::History(key) if views.contains(&key.view));
            if remove {
                *bytes -= entry.bytes;
            }
            !remove
        });
    }
    pub fn discard_old_revision(&mut self, key: &HistoryLayoutKey) {
        let bytes = &mut self.bytes;
        self.entries.retain(|old, entry| {
            if matches!(old, LayoutKey::History(old) if old.view == key.view
                && (old.history_revision != key.history_revision || old.items_revision != key.items_revision)) {
                *bytes -= entry.bytes;
                false
            } else { true }
        });
    }
    pub fn history(&mut self, key: &LayoutKey) -> Option<Arc<HistoryLayout>> {
        self.lookup(key).cloned()
    }
    pub fn get(&mut self, key: &HistoryLayoutKey) -> Option<Arc<HistoryLayout>> {
        self.history(&LayoutKey::History(key.clone()))
    }
    pub fn insert(&mut self, key: HistoryLayoutKey, value: Arc<HistoryLayout>, budget: usize) {
        let bytes = key.bytes();
        self.insert_history(LayoutKey::History(key), value, bytes, budget);
    }
    pub fn insert_history(
        &mut self,
        key: LayoutKey,
        value: Arc<HistoryLayout>,
        key_bytes: usize,
        budget: usize,
    ) {
        let bytes = key_bytes
            + value.text.capacity()
            + line_storage_bytes(&value.styled)
            + value.targets.capacity() * std::mem::size_of::<Arc<str>>()
            + value.targets.iter().map(|url| url.len()).sum::<usize>()
            + value.sources.capacity() * std::mem::size_of::<RowSource>()
            + region_bytes(&value.sources)
            + std::mem::size_of::<HistoryLayout>()
            + std::mem::size_of::<LayoutKey>()
            + std::mem::size_of::<LayoutEntry>()
            + 128;
        self.admit(key, value, bytes, budget);
    }
}
