//! Complete UI messages; dynamic values belong to the message, not fragments.
#[doc(hidden)]
pub use shellboy_protocol::startup::UiLanguage;

#[doc(hidden)]
#[macro_export]
macro_rules! __tui_local {
    ($language:expr, $ja:literal, $en:literal) => {
        match $language {
            $crate::i18n::UiLanguage::Ja => $ja,
            $crate::i18n::UiLanguage::En => $en,
        }
    };
}
pub use crate::__tui_local as local;

#[derive(Clone, Copy, Debug)]
pub enum Message {
    ForceQuitTitle,
    ForceQuitContext,
    ForceQuitBody,
    ForceQuitFooter,
    TerminalWidthHeading,
    TerminalWidth {
        observed: Option<u8>,
    },
    #[allow(dead_code)]
    DeletedConversations {
        count: usize,
    },
}

impl Message {
    pub fn render(self, language: UiLanguage) -> String {
        match (language, self) {
            (UiLanguage::En, Self::ForceQuitTitle) => "Confirm force quit".into(),
            (UiLanguage::Ja, Self::ForceQuitTitle) => "強制終了の確認".into(),
            (UiLanguage::En, Self::ForceQuitContext) => "Review the consequences".into(),
            (UiLanguage::Ja, Self::ForceQuitContext) => "影響を確認してください".into(),
            (UiLanguage::En, Self::ForceQuitBody) => "Force quit?\nSaving and cleanup may be incomplete. The process will exit and recover on the next start.".into(),
            (UiLanguage::Ja, Self::ForceQuitBody) => "強制終了しますか？\n保存や回収が未完了の可能性があります。プロセスを終了し、次回起動で復旧します。".into(),
            (UiLanguage::En, Self::ForceQuitFooter) => "N / Esc Back | Y Force quit\nUp / Down / PgUp / PgDn Scroll".into(),
            (UiLanguage::Ja, Self::ForceQuitFooter) => "N / Esc 戻る | Y 強制終了\n上下キー / PgUp / PgDn 閲覧".into(),
            (UiLanguage::En, Self::TerminalWidthHeading) => "Terminal display".into(),
            (UiLanguage::Ja, Self::TerminalWidthHeading) => "端末の表示".into(),
            (UiLanguage::En, Self::TerminalWidth { observed: Some(1) }) => "Ambiguous character width: 1 column (measured).".into(),
            (UiLanguage::En, Self::TerminalWidth { observed: Some(2) }) => "Ambiguous character width: 2 columns (measured); differs from Ratatui default (1).".into(),
            (UiLanguage::En, Self::TerminalWidth { .. }) => "Ambiguous character width: unknown; reserving 2 columns.".into(),
            (UiLanguage::Ja, Self::TerminalWidth { observed: Some(1) }) => "曖昧な文字の幅: 1列（測定済み）".into(),
            (UiLanguage::Ja, Self::TerminalWidth { observed: Some(2) }) => "曖昧な文字の幅: 2列（測定済み、Ratatui既定値1列と不一致）".into(),
            (UiLanguage::Ja, Self::TerminalWidth { .. }) => "曖昧な文字の幅: 不明（2列を確保）".into(),
            (UiLanguage::En, Self::DeletedConversations { count: 1 }) => "Deleted 1 conversation".into(),
            (UiLanguage::En, Self::DeletedConversations { count }) => format!("Deleted {count} conversations"),
            (UiLanguage::Ja, Self::DeletedConversations { count }) => format!("{count} 件の会話を削除しました"),
        }
    }
}

/// Use on synthetic UI-only fixtures, not on cells containing user/model text.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(test, feature = "width-test-support"))]
pub fn assert_invariant_ui_symbols(buffer: &ratatui::buffer::Buffer, policy: Option<u8>) {
    use unicode_width::UnicodeWidthChar;
    // Only the five pre-#139 Markdown alert icons are accepted, and only
    // under the measured-narrow policy. The renderer checks their real width.
    crate::text_width::set_terminal_width(Some(1));
    let alerts = [
        tui_markdown::AlertKind::Note,
        tui_markdown::AlertKind::Tip,
        tui_markdown::AlertKind::Important,
        tui_markdown::AlertKind::Warning,
        tui_markdown::AlertKind::Caution,
    ]
    .map(crate::text_width::glyphs::alert_icon);
    crate::text_width::set_terminal_width(policy);
    for cell in &buffer.content {
        if policy == Some(1) && alerts.contains(&cell.symbol()) {
            continue;
        }
        for value in cell.symbol().chars() {
            assert!(
                !matches!(value, '\u{fe0f}' | '\u{200d}')
                    && !('\u{1f000}'..='\u{1faff}').contains(&value)
                    && !crate::text_width::is_emoji_variation_base(value),
                "emoji in generated UI symbol {value:?}"
            );
            crate::text_width::set_terminal_width(Some(1));
            let narrow = value.width();
            crate::text_width::set_terminal_width(Some(2));
            let wide = value.width_cjk();
            assert!(
                narrow == wide
                    || (policy == Some(1) && "·├└─│→…↑↓←┌┐┘┤┬┴┼●■█—–×≥┊".contains(value)),
                "ambiguous UI symbol {value:?} under {policy:?}"
            );
        }
    }
    crate::text_width::set_terminal_width(policy);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_variation_bases_are_rejected_without_rejecting_ascii_digits() {
        assert!(crate::text_width::is_emoji_variation_base('\u{21aa}'));
        assert!(crate::text_width::is_emoji_variation_base('\u{2764}'));
        assert!(crate::text_width::is_emoji_variation_base('\u{231a}'));
        assert!(!crate::text_width::is_emoji_variation_base('1'));
        assert!(!crate::text_width::is_emoji_variation_base('▸'));
    }

    #[test]
    fn measured_symbol_check_rejects_unsafe_variable_widths() {
        use ratatui::{buffer::Buffer, layout::Rect};
        let mut buffer = Buffer::empty(Rect::new(0, 0, 1, 1));
        buffer[(0, 0)].set_symbol("·");
        super::assert_invariant_ui_symbols(&buffer, Some(1));
        for observed in [Some(2), None] {
            let rejected =
                std::panic::catch_unwind(|| super::assert_invariant_ui_symbols(&buffer, observed));
            assert!(rejected.is_err());
        }
        buffer[(0, 0)].set_symbol("§");
        assert!(
            std::panic::catch_unwind(|| super::assert_invariant_ui_symbols(&buffer, Some(1)))
                .is_err()
        );
        crate::text_width::clear_terminal_width();
    }
    #[test]
    fn only_original_alert_icons_are_allowed_when_narrow() {
        use ratatui::{buffer::Buffer, layout::Rect};
        crate::text_width::set_terminal_width(Some(1));
        let icons = [
            tui_markdown::AlertKind::Note,
            tui_markdown::AlertKind::Tip,
            tui_markdown::AlertKind::Important,
            tui_markdown::AlertKind::Warning,
            tui_markdown::AlertKind::Caution,
        ]
        .map(crate::text_width::glyphs::alert_icon);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 1, 1));
        for icon in icons {
            buffer[(0, 0)].set_symbol(icon);
            super::assert_invariant_ui_symbols(&buffer, Some(1));
            for observed in [Some(2), None] {
                assert!(
                    std::panic::catch_unwind(|| super::assert_invariant_ui_symbols(
                        &buffer, observed
                    ))
                    .is_err()
                );
            }
        }
        buffer[(0, 0)].set_symbol("😀");
        assert!(
            std::panic::catch_unwind(|| super::assert_invariant_ui_symbols(&buffer, Some(1)))
                .is_err()
        );
        crate::text_width::clear_terminal_width();
    }

    #[test]
    fn fixed_messages_select_the_explicit_language() {
        assert_eq!(local!(UiLanguage::Ja, "日本語", "English"), "日本語");
        assert_eq!(local!(UiLanguage::En, "日本語", "English"), "English");
    }

    #[test]
    fn complete_messages_handle_zero_one_and_many() {
        assert_eq!(
            Message::DeletedConversations { count: 0 }.render(UiLanguage::En),
            "Deleted 0 conversations"
        );
        assert_eq!(
            Message::DeletedConversations { count: 1 }.render(UiLanguage::En),
            "Deleted 1 conversation"
        );
        assert_eq!(
            Message::DeletedConversations { count: 2 }.render(UiLanguage::En),
            "Deleted 2 conversations"
        );
        assert_eq!(
            Message::DeletedConversations { count: 1 }.render(UiLanguage::Ja),
            "1 件の会話を削除しました"
        );
    }
}
