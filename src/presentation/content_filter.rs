//! Core adapters for localized content-filter presentation.
use crate::{shared::content_filter::ContentFilterFacts, shared::startup::UiLanguage};
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use render::unknown;
use serde_json::Value;
use shellboy_tui::presentation::content_filter as render;

pub(crate) fn reason(facts: &ContentFilterFacts) -> Option<&Value> {
    facts
        .reason_recorded
        .then(|| facts.reason.as_ref().unwrap_or(&Value::Null))
}

pub(crate) fn verdicts(
    facts: &ContentFilterFacts,
) -> impl Iterator<Item = (&str, Option<&Value>)> + Clone {
    facts.facts.iter().map(|fact| {
        (
            fact.path.as_str(),
            fact.recorded
                .then(|| fact.value.as_ref().unwrap_or(&Value::Null)),
        )
    })
}

pub fn summary(facts: &ContentFilterFacts, language: UiLanguage) -> String {
    render::summary(reason(facts), verdicts(facts), language)
}

pub fn details(facts: &ContentFilterFacts, language: UiLanguage) -> Vec<String> {
    render::details(
        reason(facts),
        verdicts(facts),
        facts.limited,
        facts.is_content_filter(),
        language,
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_languages_keep_provider_names_values_and_unknown_evidence() {
        let facts = ContentFilterFacts::from_response(&json!({
            "incomplete_details":{"reason":"content_filter"},
            "content_filter_results":{"protected_material_code":{"filtered":true,"detected":true}}
        }));
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let text = details(&facts, language).join("\n");
            assert!(text.contains("protected_material_code/filtered=true"));
            assert!(text.contains("protected_material_code/detected=true"));
            assert!(text.contains(&format!(
                "protected_material_code/severity={}",
                unknown(language)
            )));
            for command in ["/retry", "/detach", "shell", "cp", "curl"] {
                assert!(text.contains(command));
            }
            let missing = details(&ContentFilterFacts::default(), language).join("\n");
            assert!(missing.contains(unknown(language)));
            assert!(!missing.contains("provider filter stopped"));
        }
    }
}

pub(crate) fn saved_facts(root: &Value) -> Option<ContentFilterFacts> {
    let reason = root.get("recovery_hint")?;
    let error: crate::protocol::ApiError = match reason.as_str() {
        Some(text) => serde_json::from_str(text),
        None => serde_json::from_value(reason.clone()),
    }
    .ok()?;
    serde_json::from_value(error.details?.get("content_filter")?.clone()).ok()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod readback_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn display_projection_never_changes_raw_hint_copied_bytes_or_pointer() {
        let facts = ContentFilterFacts::from_response(&json!({
            "incomplete_details":{"reason":"content_filter"},
            "content_filter_results":{"protected_material_code":{"filtered":true}}
        }));
        let hint = serde_json::to_string(
            &crate::protocol::ApiError::new(
                crate::protocol::ErrorCode::IoFailed,
                "unchanged provider diagnostic",
            )
            .details(json!({"content_filter":facts})),
        )
        .unwrap();
        let source = json!({"recovery_hint":hint});
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let mut fields = vec![
                shellboy_protocol::history_display::fields::PresentationField {
                    key: "/recovery_hint".into(),
                    value: hint.clone(),
                    ..Default::default()
                },
            ];
            let facts = saved_facts(&source).unwrap();
            fields.push(render::field(details(&facts, language), language));
            assert_eq!(fields.len(), 2);
            assert_eq!(fields[0].key, "/recovery_hint");
            assert_eq!(fields[0].value.as_bytes(), hint.as_bytes());
            assert!(
                fields[1].key.is_empty(),
                "generated advice is not a raw JSON pointer"
            );
            assert!(
                fields[1]
                    .displayed()
                    .contains("protected_material_code/filtered=true")
            );
            assert!(fields[1].displayed().contains(unknown(language)));
            for expected in ["/retry", "/detach", "cp", "curl"] {
                assert!(fields[1].displayed().contains(expected));
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod summary_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn explicitly_filtered_category_precedes_unfiltered_opaque_verdicts() {
        let facts = ContentFilterFacts::from_response(
            &json!({"incomplete_details":{"reason":"content_filter"},"content_filter_results":{
                "aaa_unfiltered":{"filtered":false,"severity":"future-low"},
                "protected_material_code":{"filtered":true,"detected":true}
            }}),
        );
        for language in [UiLanguage::Ja, UiLanguage::En] {
            let text = summary(&facts, language);
            assert!(text.contains("protected_material_code/filtered=true"));
            assert!(!text.contains("aaa_unfiltered"));
            assert!(
                details(&facts, language)
                    .join("\n")
                    .contains("aaa_unfiltered/severity=\"future-low\"")
            );
        }
    }
}
