//! Local operation vocabulary; no source reads or clock-dependent hint formatting.
use crate::i18n::local;
use shellboy_protocol::startup::UiLanguage;

pub fn readonly_key(mut key: crossterm::event::KeyEvent) -> crossterm::event::KeyEvent {
    use crossterm::event::{KeyCode, KeyModifiers};
    if !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && let KeyCode::Char(ch) = key.code
    {
        key.code = KeyCode::Char(ch.to_ascii_lowercase());
    }
    key
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Help,
    Commands,
    History,
    Threads,
    Send,
    Newline,
    Interrupt,
    Stop,
    Toggle,
    FollowNotice,
    Original,
    Copy,
    Code,
    CopyBody,
    Back,
    SelectionBack,
    LongCopy,
    Move,
    NextPage,
    FirstPage,
    Fields,
    Operations,
    Choose,
    Complete,
    NextField,
    Display,
    Execute,
    Submit,
    Refresh,
    /// On a selected request in the history view (#246).
    Rewind,
    /// Right after a rewind: open the removed branch (#246).
    Undo,
}
impl Action {
    // Bindings remain input identities, independent of translated descriptions.
    fn static_binding(self, language: UiLanguage) -> &'static str {
        match self {
            Self::Help => "F1",
            Self::Commands => "/",
            Self::History => "Tab",
            Self::Threads => "Ctrl+T",
            Self::Send | Self::Newline => "",
            Self::Interrupt | Self::Back => "Esc",
            Self::Stop => "Ctrl+C",
            Self::Toggle => "Enter/Space",
            Self::FollowNotice => "Enter",
            Self::Original => "o",
            Self::Copy => "c",
            Self::Code => crate::markdown::CHOOSE_CODE_KEY,
            Self::CopyBody => "0",
            Self::SelectionBack => "F2/Esc",
            Self::LongCopy => local!(language, "会話の履歴で c", "History c"),
            Self::Move => "^v",
            Self::NextPage => "n",
            Self::FirstPage => "p",
            Self::Fields => "v",
            Self::Operations => "a",
            Self::Choose | Self::Display | Self::Execute | Self::Submit => "Enter",
            Self::Complete | Self::NextField => "Tab",
            Self::Refresh | Self::Rewind => "r",
            Self::Undo => "Alt+U",
        }
    }
    pub fn spec(self) -> (&'static str, &'static str) {
        (
            self.static_binding(UiLanguage::Ja),
            self.short_label(UiLanguage::Ja),
        )
    }
    pub fn description(self, language: UiLanguage) -> &'static str {
        match self {
            Self::Help => local!(language, "操作ガイド", "Open the operation guide"),
            Self::Commands => crate::text_width::glyphs::localized!(
                language,
                "コマンド候補を表示。↑↓で選び、Tabで補完",
                "コマンド候補を表示。^vで選び、Tabで補完",
                "Show commands; select with ↑↓ and complete with Tab",
                "Show commands; select with ^v and complete with Tab"
            ),
            Self::History => local!(language, "履歴", "History"),
            Self::Threads => local!(language, "会話", "Threads"),
            Self::Send => local!(
                language,
                "次の区切りでメッセージを渡す",
                "Deliver the message at the next boundary"
            ),
            Self::Newline => local!(
                language,
                "入力中に改行する",
                "Insert a newline in the draft"
            ),
            Self::Interrupt => local!(
                language,
                "現在のTurnを中断する（Runと背景の停止はCtrl+C）",
                "Interrupt the current Turn; Ctrl+C stops the Run and its background work"
            ),
            Self::Stop => local!(
                language,
                "Runと所有する背景の作業を停止する",
                "Stop the Run and its background work"
            ),
            Self::Toggle => local!(language, "開閉", "Toggle"),
            Self::FollowNotice => local!(language, "参照先", "Source"),
            Self::Original => local!(language, "原文", "Original"),
            Self::Copy => local!(language, "コピー", "Copy"),
            Self::Code => local!(
                language,
                "保存された原文のコードの塊を番号で選んでコピーする",
                "Select and copy a numbered code block from the saved original"
            ),
            Self::CopyBody => local!(language, "本文全体", "Full text"),
            Self::Back | Self::SelectionBack => local!(language, "戻る", "Back"),
            Self::LongCopy => local!(language, "長い回答のコピー", "Copy a long answer"),
            Self::Move | Self::Choose => local!(language, "選択", "Select"),
            Self::NextPage => local!(language, "次page", "Next page"),
            Self::FirstPage => local!(language, "先頭再取得", "Reload first page"),
            Self::Fields => local!(language, "要点/内部項目", "Summary / fields"),
            Self::Operations => local!(language, "操作", "Actions"),
            Self::Complete => local!(language, "補完", "Complete"),
            Self::NextField => local!(language, "次の項目", "Next field"),
            Self::Display => local!(language, "表示", "Show"),
            Self::Execute => local!(language, "実行", "Run"),
            Self::Submit => local!(language, "送信", "Send"),
            Self::Refresh => local!(language, "再取得", "Refresh"),
            Self::Rewind => local!(
                language,
                "選択した依頼の手前まで会話を戻す（確認あり。外れた部分は枝として残る）",
                "Rewind the conversation to just before the selected request (confirms first; the removed part stays as a branch)"
            ),
            Self::Undo => local!(
                language,
                "直前の巻き戻しを元に戻す（切り取った枝を開く）",
                "Undo the last rewind (opens the removed branch)"
            ),
        }
    }
    fn short_label(self, language: UiLanguage) -> &'static str {
        match self {
            Self::Help => local!(language, "操作ガイド", "Open the operation guide"),
            Self::Commands => local!(language, "コマンド", "Commands"),
            Self::History => local!(language, "履歴", "History"),
            Self::Threads => local!(language, "会話", "Threads"),
            Self::Send | Self::Submit => local!(language, "送信", "Send"),
            Self::Newline => local!(language, "改行", "Newline"),
            Self::Interrupt => local!(language, "中断", "Interrupt"),
            Self::Stop => local!(language, "停止", "Stop"),
            Self::Toggle => local!(language, "開閉", "Toggle"),
            Self::FollowNotice => local!(language, "参照先", "Source"),
            Self::Original => local!(language, "原文", "Original"),
            Self::Copy => local!(language, "コピー", "Copy"),
            Self::Code => local!(language, "コードをコピー", "Copy code"),
            Self::CopyBody => local!(language, "本文全体", "Full text"),
            Self::Back | Self::SelectionBack => local!(language, "戻る", "Back"),
            Self::LongCopy => local!(language, "長い回答のコピー", "Copy a long answer"),
            Self::Move | Self::Choose => local!(language, "選択", "Select"),
            Self::NextPage => local!(language, "次page", "Next page"),
            Self::FirstPage => local!(language, "先頭再取得", "Reload first page"),
            Self::Fields => local!(language, "要点/内部項目", "Summary / fields"),
            Self::Operations => local!(language, "操作", "Actions"),
            Self::Complete => local!(language, "補完", "Complete"),
            Self::NextField => local!(language, "次の項目", "Next field"),
            Self::Display => local!(language, "表示", "Show"),
            Self::Execute => local!(language, "実行", "Run"),
            Self::Refresh => local!(language, "再取得", "Refresh"),
            Self::Rewind => local!(language, "巻き戻し", "Rewind"),
            Self::Undo => local!(language, "元に戻す", "Undo rewind"),
        }
    }
    pub fn binding(self, language: UiLanguage, send_key: &str, newline_keys: &[String]) -> String {
        match self {
            Self::Send => send_key.to_owned(),
            Self::Newline => newline_keys.join("/"),
            _ => self.static_binding(language).into(),
        }
    }
    pub fn matches(self, code: crossterm::event::KeyCode) -> bool {
        let binding = self.spec().0;
        binding.len() == 1 && code == crossterm::event::KeyCode::Char(binding.as_bytes()[0] as char)
    }
    pub fn label(self, language: UiLanguage, send_key: &str, newline_keys: &[String]) -> String {
        if self == Self::Help {
            "F1".into()
        } else {
            let binding = if self == Self::Move {
                crate::text_width::glyphs::select("↑↓", "^v").to_owned()
            } else {
                self.binding(language, send_key, newline_keys)
            };
            format!("{} {}", binding, self.short_label(language))
        }
    }
}
