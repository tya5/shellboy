//! Saved attempt usage for F6; never infer the attempt from the latest Turn.
use crate::history_node::UiNode;
use crate::presentation::PresentationField;

use crate::presentation::fields::{
    ATTEMPT_CACHED_TOKENS as FIELD, ATTEMPT_ID as ATTEMPT, ATTEMPT_INPUT_BYTES as BYTES,
    ATTEMPT_INPUT_TOKENS as TOKENS, NOT_RECORDED, NOT_REPORTED, NOT_REPORTED_AMBIGUOUS,
    NOT_REPORTED_NO_REQUEST,
};

pub fn cached_tokens(count: Option<u64>) -> String {
    count
        .map(|n| n.to_string())
        .unwrap_or_else(|| NOT_REPORTED.into())
}

fn field(key: &str, value: String) -> PresentationField {
    PresentationField {
        value_omitted: false,
        omission: None,
        display: None,
        key: key.into(),
        label: crate::presentation::fields::attempt_label(
            key,
            shellboy_protocol::startup::UiLanguage::Ja,
        )
        .expect("request size field")
        .into(),
        value,
    }
}

/// Values stay language-neutral (counts, saved JSON, fixed unknown markers);
/// F6 renders and localizes them. Bytes and tokens are separate facts.
pub fn apply_window(
    nodes: &mut [UiNode],
    usage: &[shellboy_protocol::history_reply::HistoryWindowUsage],
) {
    for observation in usage {
        let Some(node) = nodes
            .iter_mut()
            .find(|node| node.node_id == observation.node_id)
        else {
            continue;
        };
        let (attempt, tokens, cached, bytes) = match observation.sources.as_slice() {
            [source] => (
                Some(source.attempt_id.clone()),
                cached_tokens(source.input_tokens),
                cached_tokens(source.cached_tokens),
                source.input_bytes.as_ref().map_or_else(
                    || NOT_RECORDED.into(),
                    |bytes| {
                        serde_json::json!({
                        "unit": "utf8_bytes", "total": bytes.total, "categories": bytes.categories,
                    }).to_string()
                    },
                ),
            ),
            [] => (
                None,
                NOT_REPORTED_NO_REQUEST.into(),
                NOT_REPORTED_NO_REQUEST.into(),
                NOT_RECORDED.into(),
            ),
            _ => (
                None,
                NOT_REPORTED_AMBIGUOUS.into(),
                NOT_REPORTED_AMBIGUOUS.into(),
                NOT_RECORDED.into(),
            ),
        };
        let presentation = &mut node.presentation;
        presentation
            .fields
            .retain(|field| !matches!(field.key.as_str(), FIELD | ATTEMPT | TOKENS | BYTES));
        let mut added = vec![
            field(BYTES, bytes),
            field(TOKENS, tokens),
            field(FIELD, cached),
        ];
        if let Some(attempt) = attempt {
            added.push(field(ATTEMPT, attempt));
        }
        presentation.fields.splice(0..0, added);
        if presentation.fields.len() > crate::presentation::MAX_FIELDS {
            presentation.metadata_limited = true;
            presentation.details_omitted = true;
        }
        presentation
            .fields
            .truncate(crate::presentation::MAX_FIELDS);
        presentation.bound_metadata();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[test]
fn cached_usage_never_turns_missing_or_invalid_counts_into_zero() {
    assert_eq!(cached_tokens(None), "未報告");
    for count in [0, 12345, i64::MAX as u64] {
        assert_eq!(cached_tokens(Some(count)), count.to_string());
    }
}
