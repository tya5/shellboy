//! Shellboy layout policy, independent of Ratatui's upstream width tables.
#[doc(hidden)]
pub use shellboy_protocol::startup::UiLanguage;
use std::sync::atomic::{AtomicU8, Ordering};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr as UpstreamWidth};

static OBSERVED: AtomicU8 = AtomicU8::new(0);
#[cfg(any(test, feature = "width-test-support"))]
thread_local! { static OVERRIDE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) }; }

pub fn set_process_terminal_width(value: Option<u8>) {
    OBSERVED.store(
        value.filter(|v| *v == 1 || *v == 2).unwrap_or(3),
        Ordering::Release,
    );
}
pub fn clear_process_terminal_width() {
    OBSERVED.store(0, Ordering::Release);
}
fn policy() -> u8 {
    #[cfg(any(test, feature = "width-test-support"))]
    let value = OVERRIDE.with(|v| v.get());
    #[cfg(not(any(test, feature = "width-test-support")))]
    let value = 0;
    if value == 0 {
        OBSERVED.load(Ordering::Acquire)
    } else {
        value
    }
}
pub fn terminal_width_observation() -> Option<u8> {
    match policy() {
        1 => Some(1),
        2 => Some(2),
        _ => None,
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(test, feature = "width-test-support"))]
pub fn set_terminal_width(value: Option<u8>) {
    OVERRIDE.with(|v| v.set(value.filter(|v| *v == 1 || *v == 2).unwrap_or(3)));
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(test, feature = "width-test-support"))]
pub fn clear_terminal_width() {
    OVERRIDE.with(|v| v.set(0));
}

pub trait UnicodeWidthStr {
    fn width(&self) -> usize;
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(any(test, feature = "width-test-support"))]
    fn width_cjk(&self) -> usize;
}
impl UnicodeWidthStr for str {
    fn width(&self) -> usize {
        let policy = policy();
        if policy == 0 {
            return UpstreamWidth::width(self);
        }
        let wide = policy >= 2;
        let ordinary = if wide {
            UpstreamWidth::width_cjk(self)
        } else {
            UpstreamWidth::width(self)
        };
        if self.contains(['\u{200d}', '\u{fe0f}', '\u{20e3}'])
            || self
                .chars()
                .any(|c| ('\u{1f3fb}'..='\u{1f3ff}').contains(&c))
        {
            let mut total: usize = 0;
            let mut previous = 0;
            for c in self.chars() {
                if matches!(c, '\u{fe0f}' | '\u{20e3}') && previous == 1 {
                    total += 1;
                }
                previous = if wide { c.width_cjk() } else { c.width() }.unwrap_or(0);
                if ('\u{1f3fb}'..='\u{1f3ff}').contains(&c) {
                    previous = previous.max(2);
                }
                total = total.saturating_add(previous);
            }
            ordinary.max(total)
        } else {
            ordinary
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(any(test, feature = "width-test-support"))]
    fn width_cjk(&self) -> usize {
        UpstreamWidth::width_cjk(self)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(test, feature = "width-test-support"))]
pub fn is_emoji_variation_base(c: char) -> bool {
    use unicode_properties::UnicodeEmoji;
    !c.is_ascii() && c.is_emoji_char()
}

/// App-owned decoration selected only from the measured terminal policy.
pub mod glyphs {
    use super::terminal_width_observation;

    #[doc(hidden)]
    #[macro_export]
    macro_rules! __width_formatted {
        ($narrow:literal, $fallback:literal $(, $($args:tt)*)?) => {{
            if $crate::text_width::glyphs::narrow() {
                format!($narrow $(, $($args)*)?)
            } else {
                format!($fallback $(, $($args)*)?)
            }
        }};
    }
    pub use crate::__width_formatted as formatted;

    #[doc(hidden)]
    #[macro_export]
    macro_rules! __width_localized {
        ($language:expr, $ja_narrow:literal, $ja_fallback:literal, $en_narrow:literal, $en_fallback:literal) => {{
            match $language {
                $crate::text_width::UiLanguage::Ja => {
                    $crate::text_width::glyphs::select($ja_narrow, $ja_fallback)
                }
                $crate::text_width::UiLanguage::En => {
                    $crate::text_width::glyphs::select($en_narrow, $en_fallback)
                }
            }
        }};
    }
    pub use crate::__width_localized as localized;

    pub fn narrow() -> bool {
        terminal_width_observation() == Some(1)
    }

    pub const HEADING: &str = "◉";
    pub const SELECTED: &str = "›";
    pub const SHELL: &str = "$";
    pub const CHILD: &str = "↳";
    pub const WAIT: &str = "⋯";
    pub const SETTINGS: &str = "⌘";
    pub const LIFECYCLE: &str = "⏻";
    pub const INDEX: &str = "⌕";
    pub const START: &str = "⟡";

    pub fn select(narrow: &'static str, fallback: &'static str) -> &'static str {
        if terminal_width_observation() == Some(1) {
            narrow
        } else {
            fallback
        }
    }
    /// Decorate only fixed, app-owned keyboard help, never interpolated values.
    pub fn controls(text: &'static str) -> String {
        if narrow() {
            text.replace(" | ", " · ")
                .replace("^v", "↑↓")
                .replace("<>", "←→")
        } else {
            text.to_owned()
        }
    }
    pub fn separator() -> &'static str {
        if terminal_width_observation() == Some(1) {
            " · "
        } else {
            " | "
        }
    }
    pub fn branch(last: bool) -> &'static str {
        match (terminal_width_observation() == Some(1), last) {
            (true, true) => "└─",
            (true, false) => "├─",
            (false, true) => "\\-",
            (false, false) => "+-",
        }
    }
    pub fn numbered_branch(last: bool, number: usize, selected: bool, kind: &str) -> String {
        let marker = if selected { select(SELECTED, ">") } else { " " };
        format!("{}[{number}]{marker}{kind} ", branch(last))
    }
    pub fn ellipsis() -> &'static str {
        if terminal_width_observation() == Some(1) {
            "…"
        } else {
            "."
        }
    }
    pub fn alert_icon(kind: tui_markdown::AlertKind) -> &'static str {
        use tui_markdown::AlertKind;
        let original = match kind {
            AlertKind::Note => "\u{2139}\u{fe0f}",
            AlertKind::Tip => "\u{1f4a1}",
            AlertKind::Important => "\u{2757}",
            AlertKind::Warning => "\u{26a0}\u{fe0f}",
            AlertKind::Caution => "\u{1f534}",
        };
        select(original, "!")
    }
    pub fn border(
        fallback: ratatui::symbols::border::Set<'static>,
    ) -> ratatui::symbols::border::Set<'static> {
        if narrow() {
            ratatui::symbols::border::PLAIN
        } else {
            fallback
        }
    }
    pub fn table_border(c: char) -> char {
        if terminal_width_observation() == Some(1) {
            return c;
        }
        match c {
            '─' => '-',
            '│' => '|',
            '┌' | '┐' | '└' | '┘' | '├' | '┤' | '┬' | '┴' | '┼' => '+',
            other => other,
        }
    }
    pub fn vertical() -> &'static str {
        if terminal_width_observation() == Some(1) {
            "│"
        } else {
            "|"
        }
    }
    pub fn arrow() -> &'static str {
        if terminal_width_observation() == Some(1) {
            "→"
        } else {
            ">"
        }
    }
    // Only app-generated labels may be passed here, never user or model text.
    pub fn decorate(text: &str) -> String {
        text.replace(" | ", separator())
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_keyboard_hints_follow_the_observed_width() {
        for (policy, expected) in [
            (Some(1), "Esc · ↑↓ · ←→"),
            (Some(2), "Esc | ^v | <>"),
            (None, "Esc | ^v | <>"),
        ] {
            set_terminal_width(policy);
            assert_eq!(glyphs::controls("Esc | ^v | <>"), expected);
        }
        clear_terminal_width();
    }

    #[test]
    fn generated_formatting_keeps_user_data_unmodified() {
        let value = "user | · → !";
        for (observed, separator) in [(Some(1), " · "), (Some(2), " | "), (None, " | ")] {
            set_terminal_width(observed);
            let shown = glyphs::formatted!("title · {value} · {}", "title | {value} | {}", 7);
            assert_eq!(shown, format!("title{separator}{value}{separator}7"));
        }
        clear_terminal_width();
    }

    #[test]
    fn branch_and_count_glyphs_fall_back_for_wide_or_unknown_terminals() {
        for observed in [Some(2), None] {
            set_terminal_width(observed);
            assert_eq!(
                glyphs::numbered_branch(false, 1, false, glyphs::SHELL),
                "+-[1] $ "
            );
            assert_eq!(
                glyphs::numbered_branch(true, 2, false, glyphs::CHILD),
                "\\-[2] ↳ "
            );
            assert_eq!(glyphs::vertical(), "|");
            assert_eq!(glyphs::formatted!("×{}", "x{}", 3), "x3");
        }
        clear_terminal_width();
    }

    #[test]
    fn selected_branch_marker_has_conservative_fallback() {
        for (width, marker) in [(Some(1), "›"), (Some(2), ">"), (None, "> ")] {
            set_terminal_width(width);
            let marker = marker.trim_end();
            assert!(
                glyphs::numbered_branch(false, 1, true, glyphs::SHELL)
                    .contains(&format!("]{marker}$"))
            );
        }
        clear_terminal_width();
    }

    #[test]
    fn glyph_separator_requires_a_measured_single_column() {
        for (observed, expected) in [(Some(1), " · "), (Some(2), " | "), (None, " | ")] {
            set_terminal_width(observed);
            assert_eq!(glyphs::separator(), expected);
            assert_eq!(UnicodeWidthStr::width(glyphs::separator()), 3);
        }
        clear_terminal_width();
    }
    #[test]
    fn measured_and_unknown_width_are_conservative() {
        set_terminal_width(Some(1));
        assert_eq!(UnicodeWidthStr::width("A·日"), 4);
        set_terminal_width(Some(2));
        assert_eq!(UnicodeWidthStr::width("A·日"), 5);
        set_terminal_width(None);
        assert_eq!(UnicodeWidthStr::width("A·日"), 5);
        assert_eq!(UnicodeWidthStr::width("👩\u{200d}💻"), 4);
        assert_eq!(UnicodeWidthStr::width("❤\u{fe0f}"), 2);
        clear_terminal_width();
    }
}
