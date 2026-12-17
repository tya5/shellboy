//! Pure composer display and cursor projection; canonical input stays unchanged.
use crate::text_width::UnicodeWidthStr;
use crate::theme;
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use shellboy_protocol::draft::{self, DraftSnapshot};
use shellboy_protocol::startup::UiLanguage;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub fn available_newline_keys(keys: &[String], keyboard_enhancement_enabled: bool) -> Vec<String> {
    keys.iter()
        .filter(|key| keyboard_enhancement_enabled || !is_shift_enter_binding(key.as_str()))
        .cloned()
        .collect()
}

fn is_shift_enter_binding(binding: &str) -> bool {
    let mut parts = binding.split('+').map(str::trim);
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(modifier), Some(key), None)
            if modifier.eq_ignore_ascii_case("shift") && key.eq_ignore_ascii_case("enter")
    )
}

#[cfg(test)]
mod keyboard_enhancement_tests {
    use super::available_newline_keys;

    #[test]
    fn unsupported_terminal_hides_shift_enter_but_keeps_ctrl_j() {
        let configured = vec!["Ctrl+J".to_owned(), "Shift+Enter".to_owned()];
        assert_eq!(
            available_newline_keys(&configured, false),
            vec!["Ctrl+J".to_owned()]
        );
        assert_eq!(available_newline_keys(&configured, true), configured);
    }
}

/// Display representation and byte cursor; folded text remains intact in DraftSnapshot.
pub struct Display {
    pub text: String,
    pub cursor: usize,
    chips: Vec<Range<usize>>,
}
pub fn draft_display(draft: &DraftSnapshot) -> (String, usize) {
    let display = display(draft, UiLanguage::En);
    (display.text, display.cursor)
}
fn paste_chip(language: UiLanguage, id: u64, lines: usize, chars: usize) -> String {
    match language {
        UiLanguage::Ja => crate::text_width::glyphs::formatted!(
            "[貼付け{id} · {lines}行/{chars}字]",
            "[貼付け{id} | {lines}行/{chars}字]"
        ),
        UiLanguage::En => match (lines == 1, chars == 1) {
            (true, true) => crate::text_width::glyphs::formatted!(
                "[Paste {id} · 1 line/1 char]",
                "[Paste {id} | 1 line/1 char]"
            ),
            (true, false) => crate::text_width::glyphs::formatted!(
                "[Paste {id} · 1 line/{chars} chars]",
                "[Paste {id} | 1 line/{chars} chars]"
            ),
            (false, true) => crate::text_width::glyphs::formatted!(
                "[Paste {id} · {lines} lines/1 char]",
                "[Paste {id} | {lines} lines/1 char]"
            ),
            (false, false) => crate::text_width::glyphs::formatted!(
                "[Paste {id} · {lines} lines/{chars} chars]",
                "[Paste {id} | {lines} lines/{chars} chars]"
            ),
        },
    }
}
fn attachment_chip(language: UiLanguage, image: bool, name: &str) -> String {
    match (language, image) {
        (UiLanguage::Ja, true) => format!("[画像: {name}]"),
        (UiLanguage::Ja, false) => format!("[添付: {name}]"),
        (UiLanguage::En, true) => format!("[Image: {name}]"),
        (UiLanguage::En, false) => format!("[Attachment: {name}]"),
    }
}
pub fn display(draft: &DraftSnapshot, language: UiLanguage) -> Display {
    let mut chips = Vec::new();
    let mut text = String::new();
    let mut source = 0;
    let mut cursor = 0;
    let mut replacements: Vec<_> = draft
        .folds
        .iter()
        .filter(|f| !f.expanded)
        .map(|fold| {
            let content = draft.text.get(fold.start..fold.end).unwrap_or("");
            (
                fold.start,
                fold.end,
                paste_chip(
                    language,
                    fold.id,
                    content.lines().count(),
                    content.chars().count(),
                ),
            )
        })
        .collect();
    replacements.extend(draft.attachments.iter().filter_map(|a| {
        let start = a.position?;
        if !draft
            .text
            .get(start..)
            .is_some_and(|s| s.starts_with(draft::MARKER))
        {
            return None;
        }
        // A managed attachment has no client path; its chip shows the file
        // name Core recorded, and its ID only when none was given.
        let name = match (&a.path, &a.name) {
            (Some(path), _) => path.file_name().unwrap_or_default().to_string_lossy(),
            (None, Some(name)) => name.as_str().into(),
            (None, None) => a.id.as_str().into(),
        };
        Some((
            start,
            start + draft::MARKER.len(),
            attachment_chip(language, a.kind == "image", &name),
        ))
    }));
    replacements.sort_by_key(|r| r.0);
    for (start, end, placeholder) in replacements {
        if start < source || end > draft.text.len() {
            continue;
        }
        text.push_str(&draft.text[source..start]);
        if draft.cursor >= source && draft.cursor <= start {
            cursor = text.len() - (start - draft.cursor);
        }
        let chip_start = text.len();
        text.push_str(&placeholder);
        chips.push(chip_start..text.len());
        if draft.cursor > start && draft.cursor <= end {
            cursor = text.len();
        }
        source = end;
    }
    text.push_str(&draft.text[source..]);
    if draft.cursor >= source {
        cursor = text.len() - (draft.text.len() - draft.cursor);
    }
    Display {
        text,
        cursor,
        chips,
    }
}
pub fn cursor_position(text: &str, byte_cursor: usize, width: u16) -> (u16, u16) {
    let metrics = measure(text, byte_cursor, width);
    (
        metrics.cursor.0.min(u16::MAX as usize) as u16,
        metrics.cursor.1.min(u16::MAX as usize) as u16,
    )
}

pub struct Metrics {
    pub rows: usize,
    pub cursor: (usize, usize),
}
// The same walk supplies geometry and visible text; a full row followed by an
// explicit newline advances once, while the end-of-input caret owns a blank row.
fn walk(
    text: &str,
    width: u16,
    mut glyph: impl FnMut(usize, &str, usize, usize),
) -> (usize, usize) {
    let width = usize::from(width.max(1));
    let (mut x, mut y) = (0, 0);
    for (byte, value) in text.grapheme_indices(true) {
        if matches!(value, "\n" | "\r\n" | "\r") {
            glyph(byte, value, x, y);
            x = 0;
            y += 1;
            continue;
        }
        let cells = value.width().min(width);
        if x + cells > width {
            x = 0;
            y += 1;
        }
        glyph(byte, value, x, y);
        x += cells;
    }
    (x, y)
}
pub fn measure(text: &str, cursor: usize, width: u16) -> Metrics {
    let width = usize::from(width.max(1));
    let cursor = cursor.min(text.len());
    let mut position = None;
    let end = walk(
        text,
        width.min(u16::MAX as usize) as u16,
        |byte, glyph, x, y| {
            if position.is_none() && cursor <= byte {
                position = Some(if x == width { (0, y + 1) } else { (x, y) });
            } else if position.is_none() && cursor < byte + glyph.len() {
                let after = if matches!(glyph, "\n" | "\r\n" | "\r") {
                    (0, y + 1)
                } else {
                    (x + glyph.width().min(width), y)
                };
                position = Some(if after.0 == width {
                    (0, after.1 + 1)
                } else {
                    after
                });
            }
        },
    );
    let end = if end.0 == width { (0, end.1 + 1) } else { end };
    Metrics {
        rows: end.1 + 1,
        cursor: position.unwrap_or(end),
    }
}
pub fn visible(display: &Display, width: u16, start: usize, height: u16) -> Vec<Line<'static>> {
    let mut lines = vec![Line::default(); usize::from(height)];
    let mut chip = 0;
    walk(&display.text, width, |byte, glyph, _, row| {
        while display
            .chips
            .get(chip)
            .is_some_and(|range| range.end <= byte)
        {
            chip += 1;
        }
        if matches!(glyph, "\n" | "\r\n" | "\r")
            || row < start
            || row >= start.saturating_add(usize::from(height))
        {
            return;
        }
        let style = if display
            .chips
            .get(chip)
            .is_some_and(|range| range.contains(&byte))
        {
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let spans = &mut lines[row - start].spans;
        if let Some(last) = spans.last_mut().filter(|last| last.style == style) {
            last.content.to_mut().push_str(glyph);
        } else {
            spans.push(Span::styled(glyph.to_owned(), style));
        }
    });
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_counts_are_complete_zero_one_and_many_messages() {
        for (lines, chars, en) in [
            (0, 0, "[Paste 7 | 0 lines/0 chars]"),
            (1, 1, "[Paste 7 | 1 line/1 char]"),
            (1, 2, "[Paste 7 | 1 line/2 chars]"),
            (2, 1, "[Paste 7 | 2 lines/1 char]"),
            (2, 42, "[Paste 7 | 2 lines/42 chars]"),
        ] {
            assert_eq!(paste_chip(UiLanguage::En, 7, lines, chars), en);
            assert_eq!(
                paste_chip(UiLanguage::Ja, 7, lines, chars),
                format!("[貼付け7 | {lines}行/{chars}字]")
            );
        }
    }

    #[test]
    fn a_managed_image_chip_shows_its_recorded_file_name_not_its_id() {
        let mut draft = DraftSnapshot {
            text: draft::MARKER.to_owned(),
            ..Default::default()
        };
        draft
            .attachments
            .push(shellboy_protocol::draft::UiAttachment {
                id: "4f1c-ref-id".into(),
                path: None,
                name: Some("clipboard.png".into()),
                kind: "image".into(),
                state: "ready".into(),
                position: Some(0),
            });
        assert_eq!(draft_display(&draft).0, "[Image: clipboard.png]");
    }
}
