//! Retained projection limits; window admission stays before allocation.
use super::*;
use shellboy_protocol::plain_text::MAX_LINKS;

pub(super) fn markdown(p: &mut NodePresentation) {
    let mut markdown_bytes = 0;
    for b in &mut p.blocks {
        let bytes = b
            .markdown
            .iter()
            .map(|t| {
                size_of::<MarkdownToken>()
                    + t.text.len()
                    + match &t.kind {
                        MarkdownKind::Link(s) | MarkdownKind::CodeBlock(s) => s.len(),
                        _ => 0,
                    }
            })
            .sum::<usize>();
        markdown_bytes += bytes;
        if markdown_bytes > MAX_METADATA_BYTES {
            b.markdown = Vec::new();
            p.details_omitted = true;
            p.metadata_limited = true;
        }
    }
}

pub(super) fn finish(p: &mut NodePresentation, payload: &Value) {
    finish_labeled(p, payload, None);
}

/// Finish a native extent: field labels follow the owner's saved path shapes.
pub(super) fn finish_shaped(
    p: &mut NodePresentation,
    shapes: &std::collections::HashMap<
        &str,
        &[shellboy_protocol::history_display::HistoryDisplayPathSegment],
    >,
) {
    finish_labeled(p, &Value::Null, Some(shapes));
}

fn finish_labeled(
    p: &mut NodePresentation,
    payload: &Value,
    shapes: Option<
        &std::collections::HashMap<
            &str,
            &[shellboy_protocol::history_display::HistoryDisplayPathSegment],
        >,
    >,
) {
    let mut total = 0;
    let before = p.fields.len();
    p.fields.retain(|f| {
        total += f.key.len() + f.label.len() + f.value.len() + size_of::<PresentationField>();
        total <= MAX_METADATA_BYTES
    });
    p.fields.truncate(MAX_FIELDS);
    p.links.truncate(MAX_LINKS);
    p.metadata_limited |= p.blocks.iter().any(|b| {
        matches!(b.kind, BlockKind::Prose | BlockKind::Reasoning)
            && !b.text.is_empty()
            && b.markdown.is_empty()
    }) || before != p.fields.len()
        || p.fields.len() >= MAX_FIELDS
        || p.fields.iter().any(|f| f.value_omitted)
        || p.blocks.len() >= MAX_BLOCKS
        || p.links.len() >= MAX_LINKS;
    p.details_omitted |= p.metadata_limited || p.body_omitted_chars > 0 || p.body_extent_unknown;
    fields::decorate(&mut p.fields, payload);
    if let Some(shapes) = shapes {
        for field in &mut p.fields {
            if let Some(shape) = shapes.get(field.key.as_str()) {
                field.label =
                    fields::shape_label(shape, shellboy_protocol::startup::UiLanguage::Ja);
            }
        }
    }
    // A bounded provenance cache is optional. If metadata is full, preserve all
    // canonical/legacy facts and mark the display as limited instead of cutting
    // a translated safety sentence or dropping an unrelated source field.
    if p.metadata_bytes() > MAX_METADATA_BYTES {
        p.ui_messages.clear();
    }
    p.bound_metadata();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod localized_metadata_tests {
    use super::*;
    use crate::presentation::messages::{Message, Text};

    #[test]
    fn combined_metadata_pressure_discards_optional_translation_without_cutting_source_facts() {
        let source = "自動での再実行はしません\nProvider RAW error 🙂 e\u{301}";
        let mut p = NodePresentation {
            title: "saved original".into(),
            blocks: vec![PresentationBlock {
                text: source.into(),
                kind: BlockKind::Event,
                ..Default::default()
            }],
            ..Default::default()
        };
        let source_before = p.blocks[0].clone();
        p.ui_messages.title = Some(Message::Text(Text::PreviousRecord));
        assert!(p.ui_messages.set_body(
            0,
            vec![
                Message::Text(Text::NoReplay),
                Message::Text(Text::ResultUncertain)
            ]
        ));
        p.fields = (0..MAX_FIELDS)
            .map(|n| PresentationField {
                key: format!("/padding/{n}"),
                label: String::new(),
                value: "x".repeat(600),
                display: None,
                value_omitted: false,
                omission: None,
            })
            .collect();
        // Retained-byte limits intentionally count allocation capacity. Normalize
        // the canonical fixture before cloning so both inputs have equal charges.
        for field in &mut p.fields {
            field.key.shrink_to_fit();
        }
        let mut without_translation = p.clone();
        without_translation.ui_messages = Default::default();
        finish(&mut without_translation, &serde_json::json!({}));
        finish(&mut p, &serde_json::json!({}));
        assert_eq!(
            serde_json::to_value(&p).unwrap(),
            serde_json::to_value(&without_translation).unwrap()
        );
        assert!(p.metadata_bytes() <= MAX_METADATA_BYTES);
        assert!(p.ui_messages.title.is_none());
        assert!(p.ui_messages.bodies.is_empty());
        assert!(p.metadata_limited && p.details_omitted);
        assert_eq!(p.blocks[0], source_before);
    }

    #[test]
    fn provenance_admission_is_bounded_and_never_clips_a_sentence() {
        let mut p = NodePresentation::default();
        let sentence = Message::Raw {
            text: "e\u{301}".repeat(200),
        };
        let mut accepted = 0;
        for index in 0..128 {
            if p.ui_messages.set_body(index, vec![sentence.clone()]) {
                accepted += 1;
            }
            assert!(p.ui_messages.retained_bytes() <= 8 * 1024);
        }
        assert!(accepted > 0 && accepted < 128);
        for (_, messages) in &p.ui_messages.bodies {
            assert_eq!(messages, std::slice::from_ref(&sentence));
        }
    }
}
