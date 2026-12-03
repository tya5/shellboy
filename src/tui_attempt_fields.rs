use serde_json::Value;
use shellboy_tui::presentation::fields::{
    ATTEMPT_CACHED_TOKENS, ATTEMPT_INPUT_BYTES, ATTEMPT_INPUT_TOKENS, NOT_RECORDED, NOT_REPORTED,
    NOT_REPORTED_AMBIGUOUS, NOT_REPORTED_NO_REQUEST,
};

/// The displayed value of a request size field. Bytes and tokens are shown
/// separately as measured or reported; neither is ever derived from the other.
pub(crate) fn attempt_value(
    key: &str,
    value: &str,
    language: crate::shared::startup::UiLanguage,
) -> Option<String> {
    use crate::shared::startup::UiLanguage::En;
    let unknown = |text: &str| -> Option<String> {
        Some(
            match (text, language) {
                (NOT_RECORDED, En) => "Not recorded",
                (NOT_REPORTED, En) => "Not reported",
                (NOT_REPORTED_NO_REQUEST, En) => "Not reported (no request record)",
                (NOT_REPORTED_AMBIGUOUS, En) => "Not reported (request not uniquely matched)",
                (text, _) if text.parse::<u64>().is_ok() => return None,
                (text, _) => text,
            }
            .to_owned(),
        )
    };
    match key {
        ATTEMPT_INPUT_BYTES => {
            let Some(bytes) = serde_json::from_str::<Value>(value)
                .ok()
                .and_then(|saved| crate::shared::wire_bytes::InputBytes::from_value(&saved))
            else {
                return unknown(value);
            };
            Some(input_bytes_text(&bytes, language))
        }
        ATTEMPT_INPUT_TOKENS | ATTEMPT_CACHED_TOKENS => match value.parse::<u64>() {
            Ok(count) => Some(digits(count)),
            Err(_) => unknown(value),
        },
        _ => None,
    }
}

/// `合計 5,452 / システム 1,491 / ...`: the total, then every nonzero source.
pub(crate) fn input_bytes_text(
    bytes: &crate::shared::wire_bytes::InputBytes,
    language: crate::shared::startup::UiLanguage,
) -> String {
    use crate::shared::startup::UiLanguage::{En, Ja};
    use crate::shared::wire_bytes::Category::*;
    let mut parts = vec![format!(
        "{} {}",
        match language {
            Ja => "合計",
            En => "Total",
        },
        digits(bytes.total)
    )];
    for category in crate::shared::wire_bytes::Category::ALL {
        let count = bytes.get(category);
        if count == 0 {
            continue;
        }
        let name = match (category, language) {
            (System, Ja) => "システム",
            (System, En) => "System",
            (Instructions, Ja) => "指示",
            (Instructions, En) => "Instructions",
            (Context, Ja) => "Shellboy context",
            (Context, En) => "Shellboy context",
            (User, Ja) => "利用者",
            (User, En) => "User",
            (Assistant, Ja) => "モデルの発言",
            (Assistant, En) => "Assistant",
            (Reasoning, Ja) => "推論",
            (Reasoning, En) => "Reasoning",
            (ToolCall, Ja) => "ツール呼出し",
            (ToolCall, En) => "Tool calls",
            (ToolResult, Ja) => "ツール結果",
            (ToolResult, En) => "Tool results",
            (SpillPlaceholder, Ja) => "spill参照",
            (SpillPlaceholder, En) => "Spill placeholders",
            (Summary, Ja) => "要約",
            (Summary, En) => "Summary",
            (Notice, Ja) => "通知・イベント",
            (Notice, En) => "Notices",
            (Attachment, Ja) => "添付",
            (Attachment, En) => "Attachments",
            (Other, Ja) => "その他",
            (Other, En) => "Other",
        };
        parts.push(format!("{name} {}", digits(count)));
    }
    parts.join(" / ")
}

/// A count with ASCII thousands separators.
fn digits(count: u64) -> String {
    let text = count.to_string();
    let mut out = String::with_capacity(text.len() + text.len() / 3);
    for (index, ch) in text.chars().enumerate() {
        if index > 0 && (text.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
