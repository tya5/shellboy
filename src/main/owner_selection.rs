use shellboy::{
    config::{
        Config, PathEnvironment, resolve_cli_data_dir, resolve_config_path, resolve_data_dir,
    },
    ipc::Client,
    protocol::{ApiError, ErrorCode},
};
use std::path::Path;

/// Read an explicit config only for its data directory, not live settings.
pub fn resolve(
    data_dir: Option<&Path>,
    config: Option<&Path>,
    cwd: &Path,
) -> Result<Client, ApiError> {
    let mut env = PathEnvironment::current();
    let config_error = |error: shellboy::config::ConfigError| {
        ApiError::new(ErrorCode::ConfigInvalid, error.to_string())
    };
    let Some(config) = config.filter(|_| data_dir.is_none()) else {
        let data = resolve_cli_data_dir(data_dir, &env, cwd).map_err(config_error)?;
        return Ok(if data_dir.is_some() {
            Client::published(data)
        } else {
            Client::inherited(data)
        });
    };
    env.data_dir = None;
    let path = resolve_config_path(Some(config), cwd, &env).map_err(config_error)?;
    let source = std::fs::read_to_string(&path).map_err(|error| {
        ApiError::new(
            ErrorCode::ConfigInvalid,
            format!("Cannot read --config {}: {error}", path.display()),
        )
    })?;
    let config = Config::parse(&source).map_err(config_error)?;
    resolve_data_dir(
        None,
        &env,
        config.data_dir.as_deref(),
        cwd,
        path.parent().unwrap_or(cwd),
    )
    .map(Client::published)
    .map_err(config_error)
}
