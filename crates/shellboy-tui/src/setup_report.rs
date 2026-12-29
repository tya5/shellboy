//! Presentation of existing credential-free setup facts.
use serde::{Deserialize, Serialize};
use shellboy_protocol::startup::UiLanguage;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetupReport {
    pub config_path: Option<String>,
    pub config_file_present: bool,
    pub data_dir: Option<String>,
    pub missing: Vec<String>,
    pub credential_env: Option<String>,
    pub credential_set: Option<bool>,
    pub precedence: String,
    pub next: String,
}

impl SetupReport {
    pub fn render(&self, language: UiLanguage, example: Option<&str>) -> String {
        let mut facts = Vec::new();
        if self.missing.iter().any(|m| m.starts_with("connection")) {
            facts.push(
                crate::i18n::local!(language, "接続が未設定です", "Connection is not configured")
                    .to_owned(),
            );
        }
        if self.missing.iter().any(|m| m.starts_with("model")) {
            facts.push(
                crate::i18n::local!(language, "モデルが未設定です", "Model is not configured")
                    .to_owned(),
            );
        }
        if self.missing.iter().any(|m| m.starts_with("base_url")) {
            facts.push(
                crate::i18n::local!(
                    language,
                    "base_url が雛形のままです。接続先の API root に変更してください",
                    "base_url still uses the template value; replace it with the provider API root"
                )
                .to_owned(),
            );
        }
        if self.credential_set == Some(false) && self.credential_env.is_none() {
            facts.push(
                crate::i18n::local!(
                    language,
                    "API key が未設定です（api_key_header は指定済みですが、環境変数も保存キーもありません）",
                    "No API key: api_key_header is set, but there is no api_key_env variable and no stored key"
                )
                .to_owned(),
            );
        } else if self.credential_set == Some(false) {
            let name = self.credential_env.as_deref().unwrap_or_default();
            facts.push(match language {
                UiLanguage::Ja => {
                    format!("API key の環境変数 {name} が未設定または空です（値は表示しません）")
                }
                UiLanguage::En => format!(
                    "API key environment variable {name} is missing or empty (value is not shown)"
                ),
            });
        }
        if facts.is_empty() {
            facts.push(
                crate::i18n::local!(
                    language,
                    "設定を確認してください",
                    "Review the configuration"
                )
                .to_owned(),
            );
        }
        let path = self.config_path.as_deref().unwrap_or(crate::i18n::local!(
            language,
            "--config で指定した設定ファイル",
            "configuration file selected with --config"
        ));
        let mut text = format!(
            "{}: {}\n{}: {path}\n",
            crate::i18n::local!(language, "設定が必要です", "Configuration required"),
            facts.join(crate::text_width::glyphs::separator()),
            crate::i18n::local!(language, "設定ファイル", "Configuration file"),
        );
        if !self.config_file_present {
            text.push_str(crate::i18n::local!(
                language,
                "設定ファイルは読み込まれていません。\n",
                "Configuration file has not been loaded.\n"
            ));
        }
        if let Some(example) = example {
            text.push_str(example);
            text.push('\n');
        }
        let next = match language {
            UiLanguage::En => crate::text_width::glyphs::select(
                "Use the same --config: run shellboy config init → edit the selected file (set the variable named by api_key_env if the endpoint needs a key; otherwise remove api_key_env) → run shellboy config check → restart Core.\n",
                "Use the same --config: run shellboy config init > edit the selected file (set the variable named by api_key_env if the endpoint needs a key; otherwise remove api_key_env) > run shellboy config check > restart Core.\n",
            ),
            UiLanguage::Ja => crate::text_width::glyphs::select(
                "同じ --config を指定して config init → 設定ファイルを編集（キーが必要なら api_key_env で指定した環境変数に設定、不要なら api_key_env を削除） → config check → Core を再起動してください。\n",
                "同じ --config を指定して config init > 設定ファイルを編集（キーが必要なら api_key_env で指定した環境変数に設定、不要なら api_key_env を削除） > config check > Core を再起動してください。\n",
            ),
        };
        text.push_str(next);
        match language {
            UiLanguage::En => {
                text.push_str("shellboy config init / shellboy config check\n");
                text.push_str("Guide: shellboy docs get --id shellboy/configuration\nPrecedence: ");
                text.push_str(&self.precedence);
            }
            UiLanguage::Ja => text.push_str(
                "shellboy config init / shellboy config check\nガイド: shellboy docs get --id shellboy/configuration\n優先: --config > OS既定 / --data-dir > SHELLBOY_DATA_DIR > TOML > OS既定",
            ),
        }
        text
    }
}
