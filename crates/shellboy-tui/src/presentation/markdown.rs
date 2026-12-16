//! Canonical Markdown code boundaries shared by rendering and copy.
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

pub fn markdown_options() -> Options {
    // Keep in lockstep with tui-markdown 0.3.12 renderer/mod.rs.
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT
        | Options::ENABLE_MATH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
        | Options::ENABLE_GFM
}

// Ephemeral parser facts for rendering and copy; source offsets stay in bytes.
pub struct CodeBlockSource {
    pub text: String,
    end: usize,
    content_end: usize,
}
impl CodeBlockSource {
    pub fn is_complete(&self, source_len: usize, source_complete: bool) -> bool {
        source_complete || self.end < source_len || self.end > self.content_end
    }
}

pub fn markdown_code_blocks(source: &str) -> impl Iterator<Item = CodeBlockSource> + '_ {
    let mut body = None;
    let mut content_end = 0;
    Parser::new_ext(source, markdown_options())
        .into_offset_iter()
        .filter_map(move |(event, range)| match event {
            Event::Start(Tag::CodeBlock(_)) => {
                body = Some(String::new());
                // For an empty fenced block, the opener itself is not evidence
                // of a closing delimiter beyond the final content position.
                content_end = source[range.start..range.end]
                    .find('\n')
                    .map_or(range.end, |at| range.start + at + 1);
                None
            }
            Event::Text(text) => {
                if let Some(body) = &mut body {
                    body.push_str(&text);
                    content_end = content_end.max(range.end);
                }
                None
            }
            Event::End(pulldown_cmark::TagEnd::CodeBlock) => {
                body.take().map(|text| CodeBlockSource {
                    text,
                    end: range.end,
                    content_end,
                })
            }
            _ => None,
        })
}

pub fn fenced_code_block(text: &str, index: usize) -> Option<String> {
    source_code_block(text, index, true)
}

fn source_code_block(text: &str, index: usize, source_complete: bool) -> Option<String> {
    markdown_code_blocks(text)
        .nth(index)
        .filter(|block| block.is_complete(text.len(), source_complete))
        .map(|block| block.text)
}

use shellboy_protocol::startup::UiLanguage;

pub const CHOOSE_CODE_KEY: &str = "b";

pub fn caption(index: usize, syntax: &str) -> String {
    caption_in(index, syntax, UiLanguage::En)
}
pub fn caption_in(index: usize, syntax: &str, language: UiLanguage) -> String {
    let sep = crate::text_width::glyphs::separator();
    let key = CHOOSE_CODE_KEY;
    let number = index + 1;
    match (language, syntax.is_empty()) {
        (UiLanguage::Ja, true) => format!("[{number}] コピー{sep}{key}で番号を選ぶ"),
        (UiLanguage::Ja, false) => format!("[{number}] コピー{sep}{key}で番号を選ぶ{sep}{syntax}"),
        (UiLanguage::En, true) => format!("[{number}] Copy{sep}{key} Choose number"),
        (UiLanguage::En, false) => format!("[{number}] Copy{sep}{key} Choose number{sep}{syntax}"),
    }
}

/// One line of visible Markdown text, bounded by graphemes and terminal cells.
/// The ellipsis is included in both limits. Never split a combining sequence.
pub fn plain_preview(text: &str, width: usize) -> String {
    use crate::text_width::UnicodeWidthStr;
    use unicode_segmentation::UnicodeSegmentation;

    if width == 0 {
        return String::new();
    }
    // Preserve standalone CR as a word boundary before removing terminal escapes.
    let safe = shellboy_protocol::plain_text::sanitize_plain(&text.replace('\r', "\n"), 0).0;
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut plain = String::new();
    for event in Parser::new_ext(&safe, options) {
        match event {
            Event::Text(text) | Event::Code(text) => plain.push_str(&text),
            Event::SoftBreak | Event::HardBreak | Event::Rule => plain.push(' '),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::TableCell
                | TagEnd::TableRow,
            ) => plain.push(' '),
            _ => {}
        }
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let graphemes: Vec<_> = plain.graphemes(true).collect();
    if graphemes.len() <= 80 && plain.width() <= width {
        return plain;
    }
    let mut preview = String::new();
    let mut cells = 0;
    for grapheme in graphemes.into_iter().take(79) {
        let next = grapheme.width();
        if cells + next + 1 > width {
            break;
        }
        preview.push_str(grapheme);
        cells += next;
    }
    preview.push_str(crate::text_width::glyphs::ellipsis());
    preview
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod code_copy_tests {
    use super::source_code_block;

    #[test]
    fn incomplete_pages_never_copy_a_block_that_can_continue() {
        for text in [
            "```",
            "```rust\n",
            "```rust\nx",
            "```rust\nx\n``",
            "    code\n",
        ] {
            assert!(source_code_block(text, 0, false).is_none(), "{text:?}");
            assert!(
                source_code_block(text, 0, true).is_some(),
                "complete source {text:?}"
            );
        }
    }

    #[test]
    fn explicit_closing_and_container_ends_remain_copyable_on_partial_pages() {
        for (text, expected) in [
            ("```\n```", ""),
            ("```rust\nx\n```", "x\n"),
            ("```\r\nx\r\n```", "x\n"),
            ("- item\n\n    ```\n    nested\n    ```", "nested\n"),
            ("> ```\n> quoted\n> ```", "quoted\n"),
            ("> ```\n> quoted\n\nprose", "quoted\n"),
            ("    indented\n\nprose", "indented\n"),
        ] {
            assert_eq!(
                source_code_block(text, 0, false).as_deref(),
                Some(expected),
                "{text:?}"
            );
        }
    }
}
