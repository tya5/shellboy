//! Complete localized recovery messages; provider facts are never translated.
use crate::i18n;
use serde_json::Value;
use shellboy_protocol::{plain_text::sanitize_plain, startup::UiLanguage};

pub fn unknown(language: UiLanguage) -> &'static str {
    i18n::local!(language, "不明", "Unknown")
}

type Verdict<'a> = (&'a str, Option<&'a Value>);

fn display(value: Option<&Value>, language: UiLanguage) -> String {
    value.map_or_else(|| unknown(language).into(), Value::to_string)
}

pub fn summary<'a>(
    reason: Option<&Value>,
    facts: impl Iterator<Item = Verdict<'a>> + Clone,
    language: UiLanguage,
) -> String {
    let reason = display(reason, language);
    let verdicts = if facts.clone().next().is_none() {
        unknown(language).to_owned()
    } else {
        let filtered: Vec<_> = facts
            .clone()
            .filter(|(path, value)| {
                path.ends_with("/filtered") && value.and_then(Value::as_bool) == Some(true)
            })
            .collect();
        let selected: Vec<_> = if filtered.is_empty() {
            facts.take(2).collect()
        } else {
            filtered.into_iter().take(2).collect()
        };
        selected
            .into_iter()
            .map(|(path, value)| {
                // A shortened path here is display-only; full paths remain in details.
                let path = path.rsplitn(3, '/').take(2).collect::<Vec<_>>();
                let name = path.into_iter().rev().collect::<Vec<_>>().join("/");
                format!("{name}={}", display(value, language))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let text = match language {
        UiLanguage::Ja => format!("incomplete_details.reason={reason} | 判定: {verdicts}"),
        UiLanguage::En => format!("incomplete_details.reason={reason} | Verdicts: {verdicts}"),
    };
    sanitize_plain(&text, 0).0
}

pub fn compact_actions(language: UiLanguage) -> &'static str {
    i18n::local!(
        language,
        "判定は変わる可能性 | /detach | 既存ファイル: shell cp / curl",
        "Verdict may differ | /detach | Existing files: shell cp / curl"
    )
}

pub fn details<'a>(
    reason: Option<&Value>,
    facts: impl Iterator<Item = Verdict<'a>> + Clone,
    limited: bool,
    is_content_filter: bool,
    language: UiLanguage,
) -> Vec<String> {
    let mut lines = vec![summary(reason, facts.clone(), language)];
    if facts.clone().next().is_none() {
        lines.push(format!("content_filter_results: {}", unknown(language)));
    }
    lines.extend(facts.map(|(path, value)| format!("{path}={}", display(value, language))));
    if limited {
        lines.push(
            i18n::local!(
                language,
                "表示上限により判定の一部を省略しています。保存原文を確認してください。",
                "Some verdict facts are limited. Inspect the saved original response."
            )
            .into(),
        );
    }
    if is_content_filter {
        lines.push(i18n::local!(language,
            "providerのフィルターで応答が止まりました。/retryで再試行できます（判定は毎回同じとは限りません）。",
            "The provider filter stopped the response. Use /retry to try again (verdicts may differ).").into());
        lines.push(i18n::local!(language,
            "指示を言い換えて再開するか、関連するツール出力や添付を外してください（添付は/detach）。",
            "Rephrase instructions and resume, or remove relevant tool output or attachments (/detach for attachments).").into());
        lines.push(i18n::local!(language,
            "既存ファイルの複写が目的なら、モデルに本文を出力させず、shellのcpやcurlで複写する方法もあります。",
            "When copying existing files, shell cp or curl can copy them without having the model emit their body.").into());
    }
    lines
        .into_iter()
        .map(|line| sanitize_plain(&line, 0).0)
        .collect()
}

pub fn field(lines: Vec<String>, language: UiLanguage) -> super::PresentationField {
    super::PresentationField {
        key: String::new(),
        label: i18n::local!(
            language,
            "providerの判定と次の手",
            "Provider verdicts and next steps"
        )
        .into(),
        value: lines.join("\n"),
        ..Default::default()
    }
}
