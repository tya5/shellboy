//! One display-only vocabulary for conversation row marks and boundaries.
use crate::theme;
use ratatui::style::Color;
use shellboy_protocol::startup::UiLanguage;

pub const NOTICE_SOURCE_OUTSIDE_WINDOW: &str =
    "元のtool行は表示範囲外です | F6で保存済み参照を確認";
pub const NOTICE_SOURCE_OUTSIDE_WINDOW_EN: &str =
    "Original tool row is outside the window | F6 opens saved references";
pub fn notice_source_outside_window(language: UiLanguage) -> &'static str {
    match language {
        UiLanguage::Ja => NOTICE_SOURCE_OUTSIDE_WINDOW,
        UiLanguage::En => NOTICE_SOURCE_OUTSIDE_WINDOW_EN,
    }
}

pub const EXTERNAL_MARK_CANDIDATES: [&str; 3] = ["⤷", "⇥", "⤳"];

/// Conversation spinner shapes (#90). Every frame is one column wide even
/// under CJK width rules, so a frame swap never changes wrap, selection or
/// scroll geometry. The user picks the shape from real PTY samples; until
/// then the braille candidate is the default. With motion off, or for rows
/// that do not win the conversation's single motion slot, the static
/// `RowKind` mark (`⏵`, `▸`) is drawn instead.
pub const SPINNER_CANDIDATES: [&[&str]; 3] = [
    &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
    &["◴", "◷", "◶", "◵"],
    &["|", "/", "-", "\\"],
];
pub const SPINNER_FRAMES: &[&str] = SPINNER_CANDIDATES[0];

pub fn spinner_frame(index: usize) -> &'static str {
    SPINNER_FRAMES[index % SPINNER_FRAMES.len()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Human,
    External,
    Parent,
    SelfModel,
    OtherModel,
    Revisit,
    Assistant,
    ToolCall,
    Running,
    Unknown,
    Success,
    Failure,
    Cancelled,
    Notice,
    Summary,
    Spill,
    LiveWork,
}
impl RowKind {
    pub const ALL: [Self; 17] = [
        Self::Human,
        Self::External,
        Self::Parent,
        Self::SelfModel,
        Self::OtherModel,
        Self::Revisit,
        Self::Assistant,
        Self::ToolCall,
        Self::Running,
        Self::Unknown,
        Self::Success,
        Self::Failure,
        Self::Cancelled,
        Self::Notice,
        Self::Summary,
        Self::Spill,
        Self::LiveWork,
    ];
    /// Symbols are Unicode East Asian Width=N (not ambiguous-width glyphs).
    pub fn spec(self) -> (&'static str, &'static str, Color) {
        match self {
            Self::Human => ("›", "利用者", theme::USER_MARKER),
            Self::External => (EXTERNAL_MARK_CANDIDATES[1], "外から", theme::USER_MARKER),
            Self::Parent => ("↳", "親", theme::USER_MARKER),
            Self::SelfModel => ("↺", "自分", theme::USER_MARKER),
            Self::OtherModel => ("↳", "モデル", theme::USER_MARKER),
            Self::Revisit => ("↻", "再訪", theme::USER_MARKER),
            Self::Assistant => ("▸", "回答", theme::ASSISTANT_MARKER),
            Self::ToolCall => ("▹", "呼出し", theme::TOOL),
            Self::Running => ("⏵", "実行中", theme::TOOL),
            Self::Unknown => ("◌", "観測不明", theme::MUTED),
            Self::Success => ("✓", "終了", theme::TOOL),
            Self::Failure => ("✗", "失敗", theme::ATTENTION),
            Self::Cancelled => ("⊘", "取消・未開始", theme::ATTENTION),
            Self::Notice => ("⁂", "通知", theme::TEXT),
            Self::Summary => ("⬦", "要約", theme::REPLACEMENT),
            Self::Spill => (">", "退避", theme::REPLACEMENT),
            Self::LiveWork => ("◉", "抱えている作業", theme::TOOL),
        }
    }
    pub fn metadata_color(self, palette: theme::Palette) -> Color {
        if palette.plain() {
            return theme::MUTED;
        }
        match self {
            Self::Failure | Self::Cancelled => self.spec().2,
            _ => palette.muted(),
        }
    }
    pub fn mark(self) -> &'static str {
        self.spec().0
    }
}

pub fn tool_kind(state: &str, failed: bool) -> RowKind {
    match state {
        "cancelled" | "not_started" | "interrupted" | "stopped" => RowKind::Cancelled,
        _ if failed => RowKind::Failure,
        "exited" | "completed" | "succeeded" => RowKind::Success,
        "starting" | "running" | "running_current" | "background_current" | "stopping" => {
            RowKind::Running
        }
        "requested" | "pending" => RowKind::ToolCall,
        _ => RowKind::Unknown,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowGroup {
    Input,
    Body,
    Tool,
    Notice,
    Replacement,
}
/// One unselectable blank between unlike groups; consecutive tools stay dense.
pub fn blank_between(before: RowGroup, after: RowGroup) -> bool {
    before != after || matches!(before, RowGroup::Body | RowGroup::Input)
}
