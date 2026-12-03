//! Retained History layout data and its cache keys.
use crate::{
    history_items::{ItemKey, RowSource, key_bytes},
    theme,
};
use ratatui::text::Line;
use shellboy_protocol::startup::UiLanguage;
use std::{sync::Arc, time::Instant};

// Cache keys contain revisions rather than copies or hashes of retained source
// bodies. Normal input/status drawing therefore does no history-body scan.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct HistoryLayoutKey {
    pub language: UiLanguage,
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
pub struct LayoutEntry {
    pub value: Arc<HistoryLayout>,
    pub bytes: usize,
    pub touched: Instant,
}
impl LayoutEntry {
    pub fn pinned(&self, frame: Option<Instant>) -> bool {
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
