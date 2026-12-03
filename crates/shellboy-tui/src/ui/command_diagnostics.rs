//! Completed UI diagnostics; never rewrite command payloads or raw errors.
use super::i18n;
use shellboy_protocol::startup::UiLanguage;
use std::fmt::Display;

pub fn catalogue_label(label: &str) -> String {
    label.replace(" · ", crate::text_width::glyphs::separator())
}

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
/// Format a CLI argument from Core's existing help facts.
pub fn argument_help(
    language: UiLanguage,
    spelling: &str,
    repeat: bool,
    takes_value: bool,
    default: Option<&str>,
) -> String {
    let sep = crate::text_width::glyphs::separator();
    match (language, repeat, takes_value, default) {
        (UiLanguage::Ja, true, _, Some(default)) => {
            format!("{spelling}（繰り返し指定）{sep}既定 {default}")
        }
        (UiLanguage::Ja, true, _, None) => format!("{spelling}（繰り返し指定）"),
        (UiLanguage::Ja, false, true, Some(default)) => {
            format!("{spelling} 値{sep}既定 {default}")
        }
        (UiLanguage::Ja, false, true, None) => format!("{spelling} 値"),
        (UiLanguage::Ja, false, false, Some(default)) => {
            format!("{spelling}（フラグ）{sep}既定 {default}")
        }
        (UiLanguage::Ja, false, false, None) => format!("{spelling}（フラグ）"),
        (UiLanguage::En, true, _, Some(default)) => {
            format!("{spelling} (repeatable; default {default})")
        }
        (UiLanguage::En, true, _, None) => format!("{spelling} (repeatable)"),
        (UiLanguage::En, false, true, Some(default)) => {
            format!("{spelling} VALUE (default {default})")
        }
        (UiLanguage::En, false, true, None) => format!("{spelling} VALUE"),
        (UiLanguage::En, false, false, Some(default)) => {
            format!("{spelling} (flag; default {default})")
        }
        (UiLanguage::En, false, false, None) => format!("{spelling} (flag)"),
    }
}

pub fn global_argument_help(
    spelling: &str,
    label: &str,
    meaning: &str,
    language: UiLanguage,
) -> String {
    let rendered = match spelling {
        "--data-dir" => Some(i18n::local!(
            language,
            "--data-dir | 所有者のデータパス: CLI指定、環境変数、TOML、OS既定の優先順です。TUIの所有者操作は現在の所有者へ固定されます。",
            "--data-dir | Owner data path: CLI, environment, TOML, then OS default. TUI owner operations use the running owner."
        )),
        "--config" => Some(i18n::local!(
            language,
            "--config | 設定ファイル: CLI指定がOS既定より優先されます。config checkはそのファイルの既定接続を確認し、実行中の所有者設定は再起動時に反映します。",
            "--config | Configuration file: CLI takes precedence over the OS default. config check inspects that file's default connection; owner settings change on restart."
        )),
        "--operation-id" => Some(i18n::local!(
            language,
            "--operation-id | この要求のoperation ID: 所有者操作の再送または照会要求の識別子です。execと独立config/docs/RAGでは使用できません。operation getの照会対象は--operationです。",
            "--operation-id | This request's operation ID: Identifies an owner-operation resend or lookup. Not available for exec or standalone config/docs/RAG; operation get uses --operation for its target."
        )),
        "--db" => Some(i18n::local!(
            language,
            "--db | 独立RAGデータベース: 明示パス、未指定は解決済みDATA_DIR/rag.dbです。所有者の会話DBとは別です。",
            "--db | Independent RAG database: An explicit path, or resolved DATA_DIR/rag.db when omitted. This is separate from the owner's conversation database."
        )),
        _ => None,
    };
    match rendered {
        Some(message) => crate::text_width::glyphs::decorate(message),
        None => {
            let sep = crate::text_width::glyphs::separator();
            match language {
                UiLanguage::Ja => format!("{spelling}{sep}{label}: {meaning}"),
                UiLanguage::En => {
                    format!("{spelling}{sep}See CLI help for this option")
                }
            }
        }
    }
}

/// Render paths selected by the Core CLI catalogue, without importing it.
pub fn operation_alias_help(
    paths: impl Iterator<Item = String>,
    language: UiLanguage,
) -> impl Iterator<Item = ratatui::text::Line<'static>> {
    paths.map(move |path| {
        ratatui::text::Line::from(match language {
            UiLanguage::Ja => format!("同じ操作の短縮形: shellboy {path}"),
            UiLanguage::En => format!("Alias for the same operation: shellboy {path}"),
        })
    })
}

use ratatui::text::Line;

fn safe(value: &str) -> String {
    crate::presentation::sanitize_plain(&value.chars().take(256).collect::<String>(), 0).0
}

pub fn config_confirmation(language: UiLanguage) -> [Line<'static>; 2] {
    [
        Line::from(i18n::local!(
            language,
            "起動時に選択した設定ファイルへ保存します。既存ファイルは上書きしません。",
            "Write to the configuration file selected at launch. Existing files are not overwritten."
        )),
        Line::from(i18n::local!(
            language,
            "現在の所有者の設定は変えません。編集した設定の反映は再起動時です。",
            "The running owner's settings do not change. Edited configuration takes effect on restart."
        )),
    ]
}

pub fn exec_confirmation(
    language: UiLanguage,
    thread_id: Option<&str>,
    repairs: u32,
    timeout: u64,
) -> [Line<'static>; 4] {
    let thread = match (language, thread_id) {
        (UiLanguage::Ja, Some(id)) => format!("既存Thread: {}", safe(id)),
        (UiLanguage::En, Some(id)) => format!("Existing Thread: {}", safe(id)),
        (_, None) => i18n::local!(
            language,
            "既存Thread: なし（新規作成）",
            "Existing Thread: none; create a new Thread"
        )
        .into(),
    };
    let sep = crate::text_width::glyphs::separator();
    let limits = match language {
        UiLanguage::Ja => format!("追加修復: 最大{repairs}回{sep}全体期限{timeout}ms"),
        UiLanguage::En => {
            format!("Additional repairs: at most {repairs}; total deadline: {timeout} ms")
        }
    };
    [
        Line::from(thread),
        Line::from(limits),
        Line::from(i18n::local!(
            language,
            "モデルAPIとtoolの費用・副作用が発生する場合があります。修復は完了済み作用を巻き戻しません。",
            "Model API calls and tools may incur costs or side effects. Repairs do not undo completed effects."
        )),
        Line::from(i18n::local!(
            language,
            "期限や表示を閉じる操作だけでは対象Runを停止しません。受付IDは結果に個別に示します。",
            "The deadline or closing this screen does not stop the target Run. Its receipt ID is shown separately in the result."
        )),
    ]
}

pub fn rag_confirmation(
    lines: &mut Vec<Line<'static>>,
    language: UiLanguage,
    database_path: Option<&std::path::Path>,
    semantic: bool,
) {
    let database = match (language, database_path) {
        (UiLanguage::Ja, Some(path)) => format!("独立RAG DB: {}", safe(&path.to_string_lossy())),
        (UiLanguage::En, Some(path)) => {
            format!("Independent RAG DB: {}", safe(&path.to_string_lossy()))
        }
        (_, None) => i18n::local!(
            language,
            "独立RAG DB: 起動時data-dir/rag.db",
            "Independent RAG DB: launch data-dir/rag.db"
        )
        .into(),
    };
    lines.push(Line::from(database));
    if semantic {
        lines.push(Line::from(i18n::local!(
            language,
            "semantic索引は埋め込みAPIを使用し、費用が発生する場合があります。",
            "Semantic indexing uses the embedding API and may incur costs."
        )));
    }
    lines.push(Line::from(i18n::local!(language,
                "資料ファイル自体は削除しません。登録・索引の変更は独立RAG DBへ保存します。",
                "Source documents are not deleted. Registration and index changes are saved in the independent RAG database.")));
}

pub fn confirmation_footer(language: UiLanguage) -> [Line<'static>; 3] {
    [
        Line::from(""),
        Line::from(i18n::local!(
            language,
            "相対パスはTUI起動場所を基準とします。設定・data-dirは起動時の選択を使います。",
            "Relative paths use the TUI launch directory. Configuration and data-dir are the selections made at launch."
        )),
        Line::from(i18n::local!(
            language,
            "Yで要求します。N/Escで入力内容を保ったまま戻ります。受付済みの処理は画面を閉じても取り消しません。",
            "Y submits the request. N/Esc returns with inputs intact. Closing the screen does not cancel accepted work."
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn argument_help_preserves_spelling_and_default_bytes() {
        for (repeat, takes_value, default, en, ja) in [
            (
                true,
                true,
                Some("A/B"),
                "--field (repeatable; default A/B)",
                "--field（繰り返し指定）{sep}既定 A/B",
            ),
            (false, true, None, "--field VALUE", "--field 値"),
            (
                false,
                false,
                Some("false"),
                "--field (flag; default false)",
                "--field（フラグ）{sep}既定 false",
            ),
        ] {
            assert_eq!(
                argument_help(UiLanguage::En, "--field", repeat, takes_value, default),
                en
            );
            assert_eq!(
                argument_help(UiLanguage::Ja, "--field", repeat, takes_value, default),
                ja.replace("{sep}", crate::text_width::glyphs::separator())
            );
        }
    }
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
