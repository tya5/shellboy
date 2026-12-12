use shellboy::{
    config::{
        Config, PathEnvironment, resolve_cli_data_dir, resolve_config_path, resolve_data_dir,
    },
    protocol::{ApiError, ErrorCode},
};
use std::path::{Path, PathBuf};

/// Qualify explicit intent against the inherited route before dispatch. A
/// connection command still does not adopt settings from the selected file.
pub fn resolve(
    data_dir: Option<&Path>,
    config: Option<&Path>,
    cwd: &Path,
) -> Result<PathBuf, ApiError> {
    let mut env = PathEnvironment::current();
    let config_error = |error: shellboy::config::ConfigError| {
        ApiError::new(ErrorCode::ConfigInvalid, error.to_string())
    };
    let destination = resolve_cli_data_dir(data_dir, &env, cwd).map_err(config_error)?;
    if data_dir.is_none() && config.is_none() {
        return Ok(destination);
    }
    let socket = std::env::var_os("SHELLBOY_SOCKET").filter(|value| !value.is_empty());
    let instance = std::env::var_os("SHELLBOY_INSTANCE_ID").filter(|value| !value.is_empty());
    if socket.is_none() && instance.is_none() {
        return Ok(destination);
    }

    let inherited = env.data_dir.take().map(|dir| cwd.join(dir));
    let (selected, flag) = match (data_dir, config) {
        (None, Some(config)) => {
            let path = resolve_config_path(Some(config), cwd, &env).map_err(config_error)?;
            let source = std::fs::read_to_string(&path).map_err(|error| {
                ApiError::new(
                    ErrorCode::ConfigInvalid,
                    format!("Cannot read --config {}: {error}", path.display()),
                )
            })?;
            let config = Config::parse(&source).map_err(config_error)?;
            let Some(dir) = config.data_dir.as_deref() else {
                return Ok(destination);
            };
            let selected =
                resolve_data_dir(None, &env, Some(dir), cwd, path.parent().unwrap_or(cwd))
                    .map_err(config_error)?;
            (selected, "--config")
        }
        _ => (destination.clone(), "--data-dir"),
    };
    if inherited.as_ref() == Some(&selected) {
        return Ok(destination);
    }

    let inherited = inherited.as_deref().map(Path::to_string_lossy);
    let socket = socket.as_deref().map(std::ffi::OsStr::to_string_lossy);
    let instance = instance.as_deref().map(std::ffi::OsStr::to_string_lossy);
    let inherited_name = inherited
        .as_deref()
        .or(socket.as_deref())
        .or(instance.as_deref())
        .unwrap_or_default();
    Err(ApiError::new(
        ErrorCode::InvalidArgument,
        format!(
            "{flag} selects owner {}, but inherited routing names owner {inherited_name}",
            selected.display()
        ),
    )
    .details(serde_json::json!({
        "reason": "owner_selection_mismatch",
        "explicit_flag": flag,
        "explicit_data_dir": selected.to_string_lossy(),
        "inherited_data_dir": inherited,
        "inherited_socket": socket,
        "inherited_instance_id": instance,
        "request_may_have_been_applied": false,
    })))
}
