//! Standalone setup and shared, credential-free first-run diagnostics.
use crate::{
    config::{Config, PathEnvironment},
    model::http::HttpModelClient,
    protocol::{ApiError, ErrorCode},
    shared::startup::UiLanguage,
};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Subcommand)]
pub enum ConfigCommand {
    /// Write config.example.toml at the selected path; never overwrite.
    Init,
    /// Read configuration and GET the model catalog; no chat requests or owner.
    Check,
    /// Atomically replace the retired common-instruction key in the local configuration.
    MigrateInstructions,
}

pub const TEMPLATE: &str = include_str!("../config.example.toml");
pub const MINIMAL: &str = "default_connection = \"proxy\"\ndefault_model = \"REPLACE_WITH_MODEL_ID\"\n[connections.proxy]\nbase_url = \"https://proxy.example/v1\"\napi_key_env = \"SHELLBOY_API_KEY\"";
pub const ROOT_HINT: &str = "Use the API root, e.g. https://proxy.example/v1, not https://proxy.example/v1/responses; Shellboy appends /models for checks and /responses or /chat/completions for conversations according to api. Check the proxy's API-root path.";
pub const PRECEDENCE: &str = "config: --config > OS default; data-dir: --data-dir > SHELLBOY_DATA_DIR > TOML data_dir > OS default";
pub const NEXT: &str = "shellboy config init -> edit the selected file and set its api_key_env variable -> shellboy config check -> restart shellboy; guide: shellboy docs get --id shellboy/configuration (use the same --config/--data-dir options)";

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

pub fn credential_set(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| !value.trim().is_empty())
}

pub fn report(
    config: &Config,
    connection: Option<&str>,
    model: Option<&str>,
    env: impl Fn(&str) -> bool,
) -> SetupReport {
    let config = &config.current();
    let mut missing = Vec::new();
    let connection_name = connection;
    let connection = connection.and_then(|name| config.connections.get(name));
    if connection.is_none() {
        missing.push("connection (default_connection or Thread connection)".into());
    }
    if model.is_none_or(|model| model.trim().is_empty() || model == "REPLACE_WITH_MODEL_ID") {
        missing.push("model (default_model or Thread model)".into());
    }
    if connection.is_some_and(|connection| {
        connection.base_url.trim_end_matches('/') == "https://proxy.example/v1"
    }) {
        missing.push("base_url (replace the template API root)".into());
    }
    let credential_env = connection.and_then(|connection| connection.api_key_env.clone());
    // A stored key (#269) satisfies the connection even when its variable is unset.
    let stored = connection_name.is_some_and(|name| config.stored_keys.contains(name));
    let credential_set = credential_env
        .as_deref()
        .map(|name| env(name) || stored)
        // A header-only connection (no variable) is complete only with a stored key.
        .or_else(|| {
            connection
                .is_some_and(|c| c.api_key_header.is_some())
                .then_some(stored)
        });
    if credential_set == Some(false) {
        missing.push(match credential_env.as_deref() {
            Some(name) => format!("API key environment variable {name} (missing or empty)"),
            None => "API key (api_key_header is set, but there is no api_key_env variable and no stored key)".into(),
        });
    }
    SetupReport {
        config_path: config
            .source
            .as_ref()
            .map(|source| source.path.to_string_lossy().into_owned()),
        config_file_present: config.source.as_ref().is_some_and(|source| source.present),
        data_dir: config
            .data_dir
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        missing,
        credential_env,
        credential_set,
        precedence: PRECEDENCE.into(),
        next: NEXT.into(),
    }
}

impl SetupReport {
    pub fn render(&self, language: UiLanguage, example: bool) -> String {
        let mut facts = Vec::new();
        if self.missing.iter().any(|m| m.starts_with("connection")) {
            facts.push(
                crate::ui::i18n::local!(
                    language,
                    "接続が未設定です",
                    "Connection is not configured"
                )
                .to_owned(),
            );
        }
        if self.missing.iter().any(|m| m.starts_with("model")) {
            facts.push(
                crate::ui::i18n::local!(language, "モデルが未設定です", "Model is not configured")
                    .to_owned(),
            );
        }
        if self.missing.iter().any(|m| m.starts_with("base_url")) {
            facts.push(
                crate::ui::i18n::local!(
                    language,
                    "base_url が雛形のままです。接続先の API root に変更してください",
                    "base_url still uses the template value; replace it with the provider API root"
                )
                .to_owned(),
            );
        }
        if self.credential_set == Some(false) && self.credential_env.is_none() {
            facts.push(
                crate::ui::i18n::local!(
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
                crate::ui::i18n::local!(
                    language,
                    "設定を確認してください",
                    "Review the configuration"
                )
                .to_owned(),
            );
        }
        let path = self
            .config_path
            .as_deref()
            .unwrap_or(crate::ui::i18n::local!(
                language,
                "--config で指定した設定ファイル",
                "configuration file selected with --config"
            ));
        let mut text = format!(
            "{}: {}\n{}: {path}\n",
            crate::ui::i18n::local!(language, "設定が必要です", "Configuration required"),
            facts.join(crate::ui::text_width::glyphs::separator()),
            crate::ui::i18n::local!(language, "設定ファイル", "Configuration file"),
        );
        if !self.config_file_present {
            text.push_str(crate::ui::i18n::local!(
                language,
                "設定ファイルは読み込まれていません。\n",
                "Configuration file has not been loaded.\n"
            ));
        }
        if example {
            text.push_str(MINIMAL);
            text.push('\n');
        }
        let next = match language {
            UiLanguage::En => crate::ui::text_width::glyphs::select(
                "Use the same --config: run shellboy config init → edit the selected file and set api_key_env → run shellboy config check → restart the owner.\n",
                "Use the same --config: run shellboy config init > edit the selected file and set api_key_env > run shellboy config check > restart the owner.\n",
            ),
            UiLanguage::Ja => crate::ui::text_width::glyphs::select(
                "同じ --config を指定して config init → 設定を編集・環境変数を設定 → config check → owner を再起動してください。\n",
                "同じ --config を指定して config init > 設定を編集・環境変数を設定 > config check > owner を再起動してください。\n",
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

pub fn enrich(
    config: &Config,
    connection: Option<&str>,
    model: Option<&str>,
    mut error: ApiError,
) -> ApiError {
    if error.code == ErrorCode::ConfigInvalid
        || error.details.as_ref().is_some_and(|details| {
            matches!(
                details["failure_kind"].as_str(),
                Some("config_invalid" | "config_missing")
            )
        })
    {
        let setup = report(config, connection, model, credential_set);
        let details = error.details.get_or_insert_with(|| json!({}));
        *details = with_setup_ui_language(config, std::mem::take(details));
        if let Some(details) = details.as_object_mut() {
            details.insert("setup".into(), json!(setup));
        }
        error.hint = Some(NEXT.into());
    }
    error
}

fn with_setup_ui_language(config: &Config, mut details: Value) -> Value {
    if let Some(details) = details.as_object_mut() {
        details.insert(
            "setup_ui_language".into(),
            json!(match config.ui.language {
                UiLanguage::En => "en",
                UiLanguage::Ja => "ja",
            }),
        );
    }
    details
}

pub fn tui_error(error: &ApiError) -> String {
    let language = error
        .details
        .as_ref()
        .and_then(|details| details.get("setup_ui_language"))
        .and_then(Value::as_str)
        .map(|language| match language {
            "ja" => UiLanguage::Ja,
            _ => UiLanguage::En,
        })
        .unwrap_or_default();
    error
        .details
        .as_ref()
        .and_then(|details| details.get("setup"))
        .and_then(|value| serde_json::from_value::<SetupReport>(value.clone()).ok())
        .map_or_else(
            || error.message.clone(),
            |report| report.render(language, false),
        )
}

pub(crate) fn tui_error_details(error: &ApiError) -> String {
    let message = tui_error(error);
    let separator = "\n";
    let mut shown = format!("{message}{separator}{:?}", error.code);
    if let Some(hint) = &error.hint {
        shown.push_str(separator);
        shown.push_str(hint);
    }
    if let Some(id) = error
        .details
        .as_ref()
        .and_then(|details| details["operation_id"].as_str())
    {
        shown.push_str(separator);
        shown.push_str("operation_id: ");
        shown.push_str(id);
    }
    shown
}
pub fn selected_path(
    path: Option<&Path>,
    cwd: &Path,
    env: &PathEnvironment,
) -> Result<PathBuf, ApiError> {
    let path = crate::config::resolve_config_path(path, cwd, env)
        .map_err(|error| ApiError::new(ErrorCode::ConfigInvalid, error.to_string()))?;
    if path.to_str().is_none() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Configuration path must be Unicode",
        )
        .details(json!({"field":"config_path"})));
    }
    Ok(path)
}

pub async fn execute(
    command: ConfigCommand,
    path: Option<PathBuf>,
    data: Option<PathBuf>,
    cwd: &Path,
) -> Result<Value, ApiError> {
    let cwd = cwd.to_path_buf();
    let selected = selected_path(path.as_deref(), &cwd, &PathEnvironment::current())?;
    if matches!(command, ConfigCommand::Init) {
        return tokio::task::spawn_blocking(move || init(&selected))
            .await
            .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Configuration file worker failed"))?;
    }
    if matches!(command, ConfigCommand::MigrateInstructions) {
        return tokio::task::spawn_blocking(move || {
            crate::config_edit::migrate_instruction_layers(
                &selected,
                data.as_deref(),
                &cwd,
                &PathEnvironment::current(),
            )
        })
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Configuration file worker failed"))?;
    }
    let error_path = selected.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        Config::load_with_overrides(
            path.as_deref(),
            data.as_deref(),
            &cwd,
            &PathEnvironment::current(),
        )
    })
    .await
    .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Configuration file worker failed"))?
    .map_err(|error| {
        ApiError::new(ErrorCode::ConfigInvalid, error.to_string())
            .hint(format!("{ROOT_HINT} {NEXT}"))
            .details(json!({"config_path":error_path,"precedence":PRECEDENCE}))
    })?;
    let config = loaded.config;
    let setup = report(
        &config,
        config.default_connection.as_deref(),
        config.default_model.as_deref(),
        credential_set,
    );
    if !setup.missing.is_empty() || !setup.config_file_present {
        return Err(ApiError::new(
            ErrorCode::ConfigInvalid,
            "Configuration is incomplete; inspect details.setup.missing",
        )
        .hint(NEXT)
        .details(with_setup_ui_language(
            &config,
            json!({"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"setup":setup}),
        )));
    }
    let name = config
        .default_connection
        .as_deref()
        .expect("reported connection");
    let client =
        HttpModelClient::for_connection(name, config.connections[name].clone()).map_err(|_| {
            ApiError::new(
                ErrorCode::ConfigInvalid,
                "Cannot prepare model catalog client",
            )
            .details(with_setup_ui_language(
                &config,
                json!({"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"setup":setup}),
            ))
        })?;
    let models = client.models(CancellationToken::new()).await.map_err(|error| {
        let message = match error.status { Some(status) => format!("Model catalog request failed: HTTP {status}"), None => format!("Model catalog request failed ({})", error.kind) };
        ApiError::new(ErrorCode::IoFailed, message)
            .hint(if error.status == Some(404) { ROOT_HINT } else { "Check the configured endpoint, credential environment variable and network; no conversation request was sent" })
            .details(with_setup_ui_language(
                &config,
                json!({"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"setup":setup,"http_status":error.status,"failure_kind":error.kind,"request":"GET model catalog only"}),
            ))
    })?;
    let model = config.default_model.as_deref().expect("reported model");
    let advertised = models.iter().any(|candidate| candidate == model);
    let warnings = if advertised {
        vec![]
    } else {
        vec![
            "Configured model is not advertised by the catalog; this does not prove it is unusable. A proxy wildcard or alias may accept it.",
        ]
    };
    Ok(
        json!({"setup":setup,"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"connection":name,"api":config.connections[name].api.as_str(),"unavailable_features":config.connections[name].api.unavailable_features(),"model":model,"model_advertised":advertised,"compaction":config.compaction,"warnings":warnings,"model_count":models.len(),"request":"GET model catalog only","message":"Configuration and model catalog checked; no conversation request sent"}),
    )
}

#[test]
fn instruction_migration_preserves_references_and_repeats() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let config = root.join("config.toml");
    let common = root.join("common.md");
    let studio = root.join("studio/agent-pointer.md");
    let original = format!(
        "extra_instructions = {}\n",
        json!([&common, &studio, &common])
    );
    std::fs::write(&config, &original).unwrap();
    assert!(Config::parse(&original).is_err());
    let migrate = || {
        crate::config_edit::migrate_instruction_layers(
            &config,
            Some(root),
            root,
            &PathEnvironment::current(),
        )
        .unwrap()
    };
    assert_eq!(migrate()["written"], true);
    let rewritten = std::fs::read_to_string(&config).unwrap();
    let parsed = Config::parse(&rewritten).unwrap();
    let actual: Vec<_> = parsed
        .instruction_layers
        .iter()
        .map(|layer| {
            let crate::instructions::LayerSource::Full { path } = &layer.source;
            (layer.id.as_str(), layer.order, path)
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("user.migrated-0", 0, &common),
            ("studio.agent-guide", 1, &studio),
            ("user.migrated-2", 2, &common)
        ]
    );
    assert_eq!(migrate()["written"], false);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), rewritten);
}

fn init(path: &Path) -> Result<Value, ApiError> {
    init_with_write(path, |file| {
        file.write_all(TEMPLATE.as_bytes())
            .and_then(|_| file.sync_all())
    })
}

fn init_with_write(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<Value, ApiError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| {
            ApiError::new(ErrorCode::IoFailed, "Cannot create configuration directory")
                .details(json!({"config_path":path}))
        })?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(
                json!({"config_path":path,"created":false,"message":"Configuration path already exists; not overwritten","precedence":PRECEDENCE,"next":NEXT}),
            );
        }
        Err(_) => {
            return Err(ApiError::new(
                ErrorCode::IoFailed,
                "Cannot create configuration file; nothing overwritten",
            )
            .details(json!({"config_path":path})));
        }
    };
    let result = write(&mut file);
    drop(file); // Close before cleanup, including on Windows.
    if result.is_err() {
        let retained = std::fs::remove_file(path)
            .err()
            .is_some_and(|error| error.kind() != std::io::ErrorKind::NotFound);
        return Err(ApiError::new(ErrorCode::IoFailed, "Cannot finish configuration template")
            .hint("If incomplete_file_retained is true, remove the incomplete file after resolving its filesystem error, then rerun config init")
            .details(json!({"config_path":path,"incomplete_file_retained":retained})));
    }
    Ok(
        json!({"config_path":path,"created":true,"message":"Template created; edit the endpoint/model and set api_key_env in your environment, not in this file","precedence":PRECEDENCE,"next":NEXT}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_template_write_is_removed_and_init_can_retry_without_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let error = init_with_write(&path, |file| {
            file.write_all(b"default_")?;
            Err(std::io::Error::other("synthetic write failure"))
        })
        .unwrap_err();
        assert_eq!(error.details.unwrap()["incomplete_file_retained"], false);
        assert!(!path.exists());
        assert_eq!(init(&path).unwrap()["created"], true);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TEMPLATE);
        assert_eq!(
            init_with_write(&path, |_| panic!("must not write existing file")).unwrap()["created"],
            false
        );
    }

    #[test]
    fn setup_diagnostic_uses_selected_language_and_keeps_wire_copy_english() {
        for (language, language_code, expected, opposite) in [
            (
                UiLanguage::En,
                "en",
                "Configuration required:",
                "設定が必要です:",
            ),
            (
                UiLanguage::Ja,
                "ja",
                "設定が必要です:",
                "Configuration required:",
            ),
        ] {
            let mut config = Config::default();
            config.ui.language = language;
            let error = enrich(
                &config,
                None,
                None,
                ApiError::new(ErrorCode::ConfigInvalid, "Configuration is invalid"),
            );
            let rendered = tui_error(&error);
            assert!(rendered.starts_with(expected));
            assert!(!rendered.contains(opposite));
            assert_eq!(
                error.details.as_ref().unwrap()["setup_ui_language"].as_str(),
                Some(language_code)
            );
            assert_eq!(error.message, "Configuration is invalid");
            assert_eq!(error.hint.as_deref(), Some(NEXT));
            assert_eq!(
                error.details.as_ref().unwrap()["setup"]["precedence"].as_str(),
                Some(PRECEDENCE)
            );
        }
    }
}
