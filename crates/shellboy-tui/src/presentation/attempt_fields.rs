use super::fields::{
    ATTEMPT_CACHED_TOKENS, ATTEMPT_INPUT_BYTES, ATTEMPT_INPUT_TOKENS, NOT_RECORDED, NOT_REPORTED,
    NOT_REPORTED_AMBIGUOUS, NOT_REPORTED_NO_REQUEST,
};

/// The displayed value of a request size field. Bytes and tokens are shown
/// separately as measured or reported; neither is ever derived from the other.
pub(crate) fn attempt_value(
    key: &str,
    value: &str,
    language: shellboy_protocol::startup::UiLanguage,
    input_bytes: impl FnOnce(&str) -> Option<(u64, [u64; 13])>,
) -> Option<String> {
    use shellboy_protocol::startup::UiLanguage::En;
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
            let Some((total, counts)) = input_bytes(value) else {
                return unknown(value);
            };
            Some(input_bytes_text(total, counts, language))
        }
        ATTEMPT_INPUT_TOKENS | ATTEMPT_CACHED_TOKENS => match value.parse::<u64>() {
            Ok(count) => Some(digits(count)),
            Err(_) => unknown(value),
        },
        _ => None,
    }
}

/// `合計 5,452 / システム 1,491 / ...`: the total, then every nonzero source.
fn input_bytes_text(
    total: u64,
    counts: [u64; 13],
    language: shellboy_protocol::startup::UiLanguage,
) -> String {
    use shellboy_protocol::startup::UiLanguage::{En, Ja};
    let mut parts = vec![format!(
        "{} {}",
        match language {
            Ja => "合計",
            En => "Total",
        },
        digits(total)
    )];
    for (category, count) in counts.into_iter().enumerate() {
        if count == 0 {
            continue;
        }
        let name = match (category, language) {
            (0, Ja) => "システム",
            (0, En) => "System",
            (1, Ja) => "指示",
            (1, En) => "Instructions",
            (2, Ja) => "Shellboy context",
            (2, En) => "Shellboy context",
            (3, Ja) => "利用者",
            (3, En) => "User",
            (4, Ja) => "モデルの発言",
            (4, En) => "Assistant",
            (5, Ja) => "推論",
            (5, En) => "Reasoning",
            (6, Ja) => "ツール呼出し",
            (6, En) => "Tool calls",
            (7, Ja) => "ツール結果",
            (7, En) => "Tool results",
            (8, Ja) => "spill参照",
            (8, En) => "Spill placeholders",
            (9, Ja) => "要約",
            (9, En) => "Summary",
            (10, Ja) => "通知・イベント",
            (10, En) => "Notices",
            (11, Ja) => "添付",
            (11, En) => "Attachments",
            (12, Ja) => "その他",
            (12, En) => "Other",
            _ => unreachable!("fixed request byte categories"),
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_tokens_keep_the_unknown_request_reason() {
        let actual = attempt_value(
            ATTEMPT_CACHED_TOKENS,
            NOT_REPORTED_NO_REQUEST,
            shellboy_protocol::startup::UiLanguage::En,
            |_| unreachable!("provider tokens do not parse a byte measurement"),
        );
        assert_eq!(actual.as_deref(), Some("Not reported (no request record)"));
    }
}
