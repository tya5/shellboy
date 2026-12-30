//! Standalone setup and shared, credential-free first-run diagnostics.
use crate::{
    config::{Config, PathEnvironment},
    model::http::HttpModelClient,
    protocol::{ApiError, ErrorCode},
    shared::startup::UiLanguage,
};
use clap::Subcommand;
use serde_json::{Value, json};
use shellboy_tui::setup_report::SetupReport;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Subcommand)]
pub enum ConfigCommand {
    /// Write config.example.toml at the selected path; never overwrite.
    Init,
    /// Check configuration; GET the catalog for a model connection only.
    Check,
}

pub const TEMPLATE: &str = include_str!("../config.example.toml");
pub const MINIMAL: &str = "default_connection = \"proxy\"\ndefault_model = \"REPLACE_WITH_MODEL_ID\"\n[connections.proxy]\nbase_url = \"https://proxy.example/v1\"\napi_key_env = \"SHELLBOY_API_KEY\"";
pub const ROOT_HINT: &str = "Use the API root, e.g. https://proxy.example/v1, not https://proxy.example/v1/responses; Shellboy appends /models for checks and /responses or /chat/completions for conversations according to api. Check the proxy's API-root path.";
pub const PRECEDENCE: &str = "config: --config > OS default; data-dir: --data-dir > SHELLBOY_DATA_DIR > TOML data_dir > OS default";
pub const NEXT: &str = "shellboy config init -> uncomment and fill in one connection block; if it uses api_key_env, set that variable -> shellboy config check -> start Shellboy (restart it if it is running); guide: shellboy docs get --id shellboy/configuration (use the same --config/--data-dir options)";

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
    let is_agent = connection.is_some_and(|connection| connection.agent.is_some());
    let connection = connection.filter(|connection| connection.agent.is_none());
    if !is_agent
        && model.is_none_or(|model| model.trim().is_empty() || model == "REPLACE_WITH_MODEL_ID")
    {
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
        let mut setup = report(config, connection, model, credential_set);
        if let Some(advice) = owner_credential_advice(&error, &setup, UiLanguage::En) {
            setup.next = advice;
        }
        error.hint = Some(setup.next.clone());
        let details = error.details.get_or_insert_with(|| json!({}));
        *details = with_setup_ui_language(config, std::mem::take(details));
        if let Some(details) = details.as_object_mut() {
            details.insert("setup".into(), json!(setup));
        }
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

fn owner_credential_advice(
    error: &ApiError,
    setup: &SetupReport,
    language: UiLanguage,
) -> Option<String> {
    if error.code != ErrorCode::ModelAuth || setup.credential_set != Some(false) {
        return None;
    }
    let name = setup.credential_env.as_deref()?;
    let data = setup.data_dir.as_deref()?;
    let shutdown = shutdown_command(data);
    let store = format!(
        "shellboy --data-dir {} credentials set --connection NAME",
        quote_path(data)
    );
    Some(match language {
        UiLanguage::En => format!(
            "{name} was missing or empty in the environment the owner started with. To use an environment key, run {shutdown}, then start Shellboy from the terminal that has the key. To continue without a restart, pipe the key to {store}, replacing NAME with the connection name."
        ),
        UiLanguage::Ja => format!(
            "オーナー起動時の環境では {name} が未設定または空でした。環境変数を使う場合は {shutdown} を実行し、キーを設定した端末から Shellboy を起動してください。再起動せずに続けるには、NAME を接続名に置き換え、キーを標準入力で {store} に渡してください。"
        ),
    })
}

pub fn tui_error(error: &ApiError) -> String {
    tui_error_presentation(error).0
}

fn tui_error_presentation(error: &ApiError) -> (String, bool) {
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
            || (error.message.clone(), false),
            |report| {
                let message = owner_credential_advice(error, &report, language)
                    .unwrap_or_else(|| report.render(language, None));
                (message, true)
            },
        )
}

pub(crate) fn tui_error_details(error: &ApiError) -> String {
    let (message, presents_setup) = tui_error_presentation(error);
    let separator = "\n";
    let mut shown = format!("{message}{separator}{:?}", error.code);
    if let Some(hint) = &error.hint
        && !presents_setup
    {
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
    let explicit_config = path.is_some();
    let explicit_data = data.is_some();
    let cwd = cwd.to_path_buf();
    let selected = selected_path(path.as_deref(), &cwd, &PathEnvironment::current())?;
    if matches!(command, ConfigCommand::Init) {
        return tokio::task::spawn_blocking(move || init(&selected))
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
    let data_dir = loaded.data_dir;
    let running = tokio::task::spawn_blocking(move || {
        matches!(crate::serve::profile_is_unowned(&data_dir), Ok(false))
            .then(|| shutdown_command(&data_dir.to_string_lossy()))
    })
    .await
    .ok()
    .flatten();
    let advise_running = |setup: &mut SetupReport| {
        if let Some(shutdown) = &running {
            setup.next = format!(
                "This data directory is in use. This check uses the current command's environment, not the running owner's. If the owner needs a changed environment key, run {shutdown}, then start Shellboy again. Next: {}",
                setup.next
            );
        }
    };
    let config = loaded.config;
    let mut setup = report(
        &config,
        config.default_connection.as_deref(),
        config.default_model.as_deref(),
        credential_set,
    );
    if !setup.missing.is_empty() || !setup.config_file_present {
        advise_running(&mut setup);
        return Err(ApiError::new(
            ErrorCode::ConfigInvalid,
            "Configuration is incomplete; inspect details.setup.missing",
        )
        .hint(setup.next.clone())
        .details(with_setup_ui_language(
            &config,
            json!({"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"setup":setup}),
        )));
    }
    let name = config
        .default_connection
        .as_deref()
        .expect("reported connection");
    let connection = &config.connections[name];
    if connection.agent.is_some() {
        setup.next = format!(
            "Start Core with this configuration, then run shellboy connection test --connection {name} for a prompt-free handshake check."
        );
        advise_running(&mut setup);
        return Ok(json!({
            "setup":setup,"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,
            "connection":name,"api":"agent","model":null,"request":null,
            "message":"Agent configuration checked locally; no handler was started"
        }));
    }
    let client =
        HttpModelClient::for_connection(name, connection.clone()).map_err(|_| {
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
        let mut setup = setup.clone();
        advise_running(&mut setup);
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
        setup.next = "shellboy".into();
        for (flag, value) in [
            (
                "--config",
                setup.config_path.as_deref().filter(|_| explicit_config),
            ),
            (
                "--data-dir",
                setup.data_dir.as_deref().filter(|_| explicit_data),
            ),
        ] {
            if let Some(value) = value {
                let quoted = quote_path(value);
                setup.next.push_str(&format!(" {flag} {quoted}"));
            }
        }
        vec![]
    } else {
        vec![
            "Configured model is not advertised by the catalog; this does not prove it is unusable. A proxy wildcard or alias may accept it.",
        ]
    };
    advise_running(&mut setup);
    Ok(
        json!({"setup":setup,"auto_history":config.indexing.auto_history,"auto_kinds":config.indexing.auto_kinds,"connection":name,"api":config.connections[name].api.as_str(),"unavailable_features":crate::model::dialect::unavailable_features(config.connections[name].api),"model":model,"model_advertised":advertised,"warnings":warnings,"model_count":models.len(),"request":"GET model catalog only","message":"Configuration and model catalog checked; no conversation request sent"}),
    )
}

fn shutdown_command(data: &str) -> String {
    format!("shellboy --data-dir {} shutdown", quote_path(data))
}

fn quote_path(value: &str) -> String {
    if cfg!(windows) {
        quote_powershell_path(value)
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn quote_powershell_path(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if matches!(ch, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(ch);
        }
        quoted.push(ch);
    }
    quoted.push('\'');
    quoted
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
        json!({"config_path":path,"created":true,"message":"Configuration template created","precedence":PRECEDENCE,"next":NEXT}),
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    #[test]
    fn powershell_path_doubles_every_single_quote_delimiter() {
        assert_eq!(
            quote_powershell_path("owner's \u{2018}\u{2019}\u{201a}\u{201b} \u{96ea}"),
            "'owner''s \u{2018}\u{2018}\u{2019}\u{2019}\u{201a}\u{201a}\u{201b}\u{201b} \u{96ea}'",
        );
    }

    #[test]
    fn tui_error_details_include_hint_and_operation_id_but_not_unrelated_metadata() {
        let reason = "The owner connection closed before the reply arrived";
        let hint = "Look up the saved receipt before sending again";
        let id = "owner:fixture";
        let error = super::ApiError::new(crate::protocol::ErrorCode::IoFailed, reason)
            .hint(hint)
            .details(
                serde_json::json!({"operation_id": id, "private": "unrelated error metadata"}),
            );
        let details = super::tui_error_details(&error);
        for part in [reason, "IoFailed", hint, id] {
            assert!(details.contains(part), "missing {part}: {details}");
        }
        assert!(!details.contains("unrelated error metadata"));
    }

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
