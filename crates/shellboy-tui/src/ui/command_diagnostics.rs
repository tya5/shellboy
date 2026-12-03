//! Completed UI diagnostics; never rewrite command payloads or raw errors.
use super::i18n;
use shellboy_protocol::startup::UiLanguage;
use std::fmt::Display;

pub fn model_settings(
    language: UiLanguage,
    connection: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> String {
    let missing = i18n::local!(language, "未設定", "not configured");
    let connection = connection.unwrap_or(missing);
    let model = model.unwrap_or(missing);
    let effort = effort
        .filter(|value| !value.is_empty())
        .unwrap_or(i18n::local!(language, "未指定", "not specified"));
    match language {
        UiLanguage::Ja => format!(
            "接続: {connection}\nモデル: {model}\n推論強度: {effort}\n\n/models  一覧からモデルを選ぶ\n/model 接続名 モデル名  名前を指定して変更\n/effort 値  推論強度を変更\n/effort none  推論強度の指定を解除"
        ),
        UiLanguage::En => format!(
            "Connection: {connection}\nModel: {model}\nReasoning effort: {effort}\n\n/models  Choose a model from the list\n/model <connection> <model>  Change by name\n/effort <value>  Change reasoning effort\n/effort none  Clear the reasoning effort override"
        ),
    }
}
pub fn agents_path(language: UiLanguage, path: impl Display) -> String {
    match language {
        UiLanguage::Ja => format!("{path}\n\n変更するには /agents パス"),
        UiLanguage::En => format!("{path}\n\nTo change, use /agents <path>"),
    }
}
pub fn cwd_path(language: UiLanguage, path: impl Display) -> String {
    match language {
        UiLanguage::Ja => format!("{path}\n\n変更するには /cwd パス"),
        UiLanguage::En => format!("{path}\n\nTo change, use /cwd <path>"),
    }
}
pub fn agents_failure(language: UiLanguage, error: impl Display) -> String {
    match language {
        UiLanguage::Ja => format!("AGENTS参照を選択できません: {error}"),
        UiLanguage::En => format!("Cannot select AGENTS reference: {error}"),
    }
}
pub fn refresh_failure(language: UiLanguage, message: &str) -> String {
    match language {
        UiLanguage::En => {
            crate::text_width::glyphs::formatted!(
                "Refresh failed · Previous observation: {message}",
                "Refresh failed | Previous observation: {message}"
            )
        }
        UiLanguage::Ja => crate::text_width::glyphs::formatted!(
            "更新失敗 · 前回の観測値: {message}",
            "更新失敗 | 前回の観測値: {message}"
        ),
    }
}

pub fn failed_operation(
    language: UiLanguage,
    restore_revision: Option<u64>,
    error: &str,
) -> String {
    let separator = crate::text_width::glyphs::separator();
    match (language, restore_revision) {
        (UiLanguage::Ja, None) => {
            format!("操作は失敗しました{separator}入力を復元しました: {error}")
        }
        (UiLanguage::En, None) => format!("Operation failed{separator}Input restored: {error}"),
        (UiLanguage::Ja, Some(revision)) => format!(
            "操作は失敗しました{separator}現在の入力を保持{separator}/restore {revision} で元の操作を復元: {error}"
        ),
        (UiLanguage::En, Some(revision)) => format!(
            "Operation failed{separator}Current input kept{separator}/restore {revision} restores the original operation: {error}"
        ),
    }
}
/// Render paths selected by the Core CLI catalogue, without importing it.
pub fn operation_alias_help<H: crate::host::Host>(
    id: H::OperationId,
    language: UiLanguage,
) -> impl Iterator<Item = ratatui::text::Line<'static>> {
    H::alias_paths(id).map(move |path| {
        ratatui::text::Line::from(match language {
            UiLanguage::Ja => format!("同じ操作の短縮形: shellboy {path}"),
            UiLanguage::En => format!("Alias for the same operation: shellboy {path}"),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_arguments_are_not_translated_or_rewritten() {
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let raw = "原文 /id-42 C:\\data\"value\"";
            assert!(
                model_settings(language, Some(raw), Some(raw), Some(raw))
                    .matches(raw)
                    .count()
                    == 3
            );
            assert!(agents_path(language, raw).starts_with(raw));
            assert!(cwd_path(language, raw).starts_with(raw));
            assert!(agents_failure(language, raw).ends_with(raw));
            assert!(refresh_failure(language, raw).ends_with(raw));
            for revision in [None, Some(0), Some(1), Some(2), Some(u64::MAX)] {
                let rendered = failed_operation(language, revision, raw);
                assert!(rendered.ends_with(raw));
                if let Some(revision) = revision {
                    assert!(rendered.contains(&format!("/restore {revision}")));
                }
            }
        }
        assert!(model_settings(UiLanguage::En, None, None, Some("")).contains("not specified"));
        assert!(model_settings(UiLanguage::Ja, None, None, None).contains("未指定"));
    }
}
