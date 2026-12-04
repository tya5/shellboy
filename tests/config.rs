use shellboy::config::*;
use std::path::{Path, PathBuf};
fn abs(path: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("C:{path}"))
    } else {
        PathBuf::from(path)
    }
}
fn env(platform: Platform) -> PathEnvironment {
    PathEnvironment {
        platform,
        home: Some(abs("/home/test")),
        xdg_config_home: None,
        xdg_data_home: None,
        appdata: Some(abs("/appdata")),
        localappdata: Some(abs("/localappdata")),
        data_dir: None,
    }
}
#[test]
fn unconfigured_defaults_are_valid_and_do_not_invent_models() {
    let c = Config::parse("").unwrap();
    assert!(c.default_connection.is_none());
    assert!(c.default_model.is_none());
    assert!(c.connections.is_empty());
    assert!(c.embedding.model.is_none());
    assert_eq!(c.retention.tool_raw_bytes, 1_073_741_824);
    assert_eq!(c.retention.clipboard_bytes, 268_435_456);
    assert_eq!(c.cache.body_bytes, 33_554_432);
    assert_eq!(c.indexing.retry_delays_ms, [1000, 4000]);
    assert_eq!(c.ui.send_key, "Enter");
}
#[test]
fn removed_shell_unknown_argument_policy_is_rejected_as_an_unknown_key() {
    assert!(Config::parse("[shell]\nunknown_arguments = 'strict'").is_err());
}
#[test]
fn live_work_rows_are_bounded_without_clamping() {
    assert_eq!(Config::parse("").unwrap().ui.live_work_rows, 3);
    for limit in [1, 3, 10] {
        let config = Config::parse(&format!("[ui]\nlive_work_rows = {limit}\n")).unwrap();
        assert_eq!(config.ui.live_work_rows, limit);
    }
    for limit in [0, 11] {
        let error = Config::parse(&format!("[ui]\nlive_work_rows = {limit}\n")).unwrap_err();
        assert!(error.to_string().contains("ui.live_work_rows"));
    }
}
#[test]
fn full_contract_and_partial_nested_defaults() {
    let c = Config::parse(
        r#"
data_dir = "state"
default_connection = "proxy"
default_model = "arbitrary-new-model"
[connections.proxy]
base_url = "https://proxy.example/v1/"
api_key_env = "SHELLBOY_API_KEY"
default_effort = "future-effort"
headers = { "X-Proxy" = "fixture" }
[embedding]
connection = "proxy"
model = "embed-fixture"
[shell]
kind = "bash"
executable = "bin/bash"
env = { LANG = "C.UTF-8" }
[retention]
tool_raw_days = 30
[limits]
attachment_file_bytes = 1024
attachment_request_bytes = 2048
[cache]
body_bytes = 0
[io]
output_buffer_bytes = 100
output_batch_bytes = 100
[workers]
attachment = 1
[indexing]
retries = 0
retry_delays_ms = []
[ui]
send_key = "Ctrl+Enter"
newline_keys = ["Enter"]
copy_backend = "osc52"
[logging]
files = 1
"#,
    )
    .unwrap();
    assert_eq!(c.retention.tool_raw_days, 30);
    assert_eq!(c.retention.clipboard_days, 7);
    assert_eq!(c.cache.body_bytes, 0);
    assert_eq!(c.cache.layout_bytes, 16 * 1024 * 1024);
    let connection = &c.connections["proxy"].http().unwrap();
    assert_eq!(
        connection
            .endpoint(ApiEndpoint::Responses)
            .unwrap()
            .as_str(),
        "https://proxy.example/v1/responses"
    );
    assert_eq!(
        connection
            .endpoint(ApiEndpoint::Embeddings)
            .unwrap()
            .as_str(),
        "https://proxy.example/v1/embeddings"
    );
}
#[test]
fn every_section_rejects_unknown_keys_and_wrong_types() {
    for source in [
        "bogus = true",
        "[connections.x]\nbase_url='https://example.com'\nbogus=1",
        "[embedding]\nbogus=1",
        "[shell]\nbogus=1",
        "[retention]\nbogus=1",
        "[limits]\nbogus=1",
        "[cache]\nbogus=1",
        "[io]\nbogus=1",
        "[workers]\nbogus=1",
        "[indexing]\nbogus=1",
        "[ui]\nbogus=1",
        "[logging]\nbogus=1",
        "[compaction]\nconcurrency=1",
        "[limits]\ndraft_bytes='1 MiB'",
        "[cache]\nbody_bytes=-1",
    ] {
        assert!(Config::parse(source).is_err(), "accepted {source}");
    }
}
#[test]
fn invariants_are_rejected_without_clamping() {
    for source in [
        "[retention]\ntool_raw_days=0",
        "[limits]\nattachment_file_bytes=100\nattachment_request_bytes=99",
        "[limits]\ndata_warning_bytes=100\ndata_max_bytes=100",
        "[limits]\ndisk_free_min_bytes=0",
        "[io]\noutput_batch_bytes=10\noutput_buffer_bytes=9",
        "[indexing]\nretries=1",
        "[indexing]\nretry_delays_ms=[0,1]",
        "[workers]\nattachment=0",
        "[ui]\nmax_fps=0",
        "[logging]\nfiles=0",
        "[ui]\nnewline_keys=['Enter']",
        "[ui]\nsend_key='not a key'",
        "default_connection='missing'",
        "default_model=''",
        "[embedding]\nmodel='half-configured'",
        "[shell]\nexecutable=''",
        "data_dir=''",
    ] {
        assert!(Config::parse(source).is_err(), "accepted {source}");
    }
}
#[test]
fn bad_urls_and_header_ambiguity_fail() {
    for url in [
        "ftp://example.com",
        "relative",
        "https://user:password@example.com/v1",
        "https://example.com/v1/responses",
        "https://example.com/v1/embeddings/",
        "https://example.com/v1?token=secret",
        "https://example.com/#fragment",
    ] {
        let source = format!("[connections.proxy]\nbase_url='{url}'");
        assert!(Config::parse(&source).is_err(), "accepted {url}");
    }
    for headers in ["{authorization='secret'}", "{Authorization='secret'}"] {
        assert!(Config::parse(&format!("[connections.proxy]\nbase_url='https://example.com'\napi_key_env='KEY'\nheaders={headers}")).is_err());
    }
    assert!(
        Config::parse(
            "[connections.proxy]\nbase_url='https://example.com'\nheaders={ Test='a', test='b' }"
        )
        .is_err()
    );
}
#[test]
fn secrets_are_resolved_lazily_and_debug_is_redacted() {
    let c = Config::parse("[connections.proxy]\nbase_url='https://example.com'\napi_key_env='KEY'\nheaders={ 'X-Private'='private-fixed-value' }").unwrap();
    let connection = &c.connections["proxy"].http().unwrap();
    assert!(connection.credentials(|_| None).is_err());
    assert!(connection.credentials(|_| Some(String::new())).is_err());
    let credentials = connection
        .credentials(|name| {
            assert_eq!(name, "KEY");
            Some("private-env-value".into())
        })
        .unwrap();
    assert_eq!(
        credentials.headers()["Authorization"],
        "Bearer private-env-value"
    );
    let debug = format!("{c:?} {credentials:?}");
    assert!(!debug.contains("private-fixed-value"));
    assert!(!debug.contains("private-env-value"));
    let parse_error =
        Config::parse("[connections.proxy]\nheaders={ private='secret-diagnostic-value'\n")
            .unwrap_err()
            .to_string();
    assert!(!parse_error.contains("secret-diagnostic-value"));
}
#[test]
fn platform_paths_and_precedence_are_deterministic() {
    let mut linux = env(Platform::Linux);
    assert_eq!(
        linux.default_config_path().unwrap(),
        abs("/home/test/.config/shellboy/config.toml")
    );
    assert_eq!(
        linux.default_data_dir().unwrap(),
        abs("/home/test/.local/share/shellboy")
    );
    linux.xdg_config_home = Some(abs("/config"));
    linux.xdg_data_home = Some(abs("/data"));
    assert_eq!(
        linux.default_config_path().unwrap(),
        abs("/config/shellboy/config.toml")
    );
    assert_eq!(linux.default_data_dir().unwrap(), abs("/data/shellboy"));
    linux.data_dir = Some("env-state".into());
    let cwd_path = abs("/startup");
    let cwd = cwd_path.as_path();
    let parent_path = abs("/settings");
    let config_parent = parent_path.as_path();
    assert_eq!(
        resolve_data_dir(
            Some(Path::new("cli")),
            &linux,
            Some(Path::new("toml")),
            cwd,
            config_parent
        )
        .unwrap(),
        cwd.join("cli")
    );
    assert_eq!(
        resolve_data_dir(None, &linux, Some(Path::new("toml")), cwd, config_parent).unwrap(),
        cwd.join("env-state")
    );
    linux.data_dir = None;
    assert_eq!(
        resolve_data_dir(None, &linux, Some(Path::new("toml")), cwd, config_parent).unwrap(),
        config_parent.join("toml")
    );
    assert_eq!(
        resolve_cli_data_dir(None, &linux, cwd).unwrap(),
        abs("/data/shellboy")
    );
    assert_eq!(
        env(Platform::Macos).default_data_dir().unwrap(),
        abs("/home/test/Library/Application Support/shellboy/data")
    );
    assert_eq!(
        env(Platform::Windows).default_config_path().unwrap(),
        abs("/appdata").join("shellboy").join("config.toml")
    );
    assert_eq!(
        env(Platform::Windows).default_data_dir().unwrap(),
        abs("/localappdata").join("shellboy").join("data")
    );
    linux.xdg_data_home = Some("relative".into());
    assert!(linux.default_data_dir().is_err());
}
#[test]
fn config_loading_distinguishes_default_missing_explicit_missing_and_errors() {
    let temp = tempfile::tempdir().unwrap();
    let mut environment = env(Platform::Linux);
    environment.xdg_config_home = Some(temp.path().join("config"));
    environment.xdg_data_home = Some(temp.path().join("data"));
    let loaded = Config::load_with_env(None, temp.path(), &environment).unwrap();
    assert!(loaded.config_path.is_none());
    assert!(
        Config::load_with_env(Some(Path::new("missing.toml")), temp.path(), &environment).is_err()
    );
    std::fs::create_dir_all(temp.path().join("settings")).unwrap();
    std::fs::write(
        temp.path().join("settings/custom.toml"),
        "data_dir='state'\n[shell]\nexecutable='bin/bash'",
    )
    .unwrap();
    let loaded = Config::load_with_env(
        Some(Path::new("settings/custom.toml")),
        temp.path(),
        &environment,
    )
    .unwrap();
    assert_eq!(loaded.data_dir, temp.path().join("settings/state"));
    assert_eq!(
        loaded.config.shell.executable.unwrap(),
        temp.path().join("settings/bin/bash")
    );
    let overridden = Config::load_with_overrides(
        Some(Path::new("settings/custom.toml")),
        Some(Path::new("cli-state")),
        temp.path(),
        &environment,
    )
    .unwrap();
    assert_eq!(overridden.data_dir, temp.path().join("cli-state"));
    std::fs::create_dir_all(temp.path().join("config/shellboy")).unwrap();
    std::fs::write(
        temp.path().join("config/shellboy/config.toml"),
        "unknown = 1",
    )
    .unwrap();
    assert!(Config::load_with_env(None, temp.path(), &environment).is_err());
}

#[test]
fn worker_counts_exceeding_pool_and_shutdown_permits_fail_before_startup() {
    let too_many = tokio::sync::Semaphore::MAX_PERMITS.min(u32::MAX as usize) + 1;
    for (section, key) in [("workers", "attachment"), ("workers", "control_file")] {
        let source = format!("[{section}]\n{key}={too_many}\n");
        let error = Config::parse(&source).unwrap_err().to_string();
        assert!(error.contains(&format!("{section}.{key}")), "{error}");
        assert!(error.contains("permit range"), "{error}");
    }
}

#[test]
fn every_positive_field_and_zero_allowed_section_keeps_the_existing_contract() {
    for (section, fields) in [
        (
            "retention",
            &[
                "tool_raw_days",
                "tool_raw_bytes",
                "clipboard_days",
                "clipboard_bytes",
            ][..],
        ),
        (
            "limits",
            &[
                "attachment_file_bytes",
                "attachment_request_bytes",
                "shell_raw_bytes",
                "tool_excerpt_bytes",
                "shell_stdin_bytes",
                "draft_bytes",
                "data_warning_bytes",
                "data_max_bytes",
                "disk_free_min_bytes",
            ][..],
        ),
        (
            "io",
            &[
                "file_prepare_timeout_ms",
                "shell_write_timeout_ms",
                "term_grace_ms",
                "drain_timeout_ms",
                "self_reply_grace_ms",
                "shutdown_grace_ms",
                "output_buffer_bytes",
                "output_batch_bytes",
                "output_batch_ms",
            ][..],
        ),
        ("workers", &["attachment", "control_file"][..]),
        (
            "indexing",
            &["concurrency", "split_chars", "common_failure_pause_count"][..],
        ),
        (
            "ui",
            &["max_fps", "paste_fold_chars", "paste_fold_lines"][..],
        ),
        ("logging", &["file_bytes", "files"][..]),
    ] {
        for field in fields {
            let error = Config::parse(&format!("[{section}]\n{field}=0\n")).unwrap_err();
            assert!(matches!(error, ConfigError::Invalid { key, message }
                if key == format!("{section}.{field}") && message == "must be a positive integer"));
        }
    }
    Config::parse("[cache]\nbody_bytes=0\nlayout_bytes=0\nhistory_bytes=0\nattachment_base64_bytes=0\n[indexing]\nretries=0\nretry_delays_ms=[]\n").unwrap();
}

#[test]
fn validation_phases_preserve_first_error_and_do_not_echo_secret_values() {
    let too_many = tokio::sync::Semaphore::MAX_PERMITS.min(u32::MAX as usize) + 1;
    for (source, key) in [
        ("[limits]\nattachment_file_bytes=0\n[io]\nfile_prepare_timeout_ms=0\n".into(), "limits.attachment_file_bytes"),
        ("[limits]\nattachment_file_bytes=50\nattachment_request_bytes=40\n[io]\nfile_prepare_timeout_ms=0\n".into(), "io.file_prepare_timeout_ms"),
        (format!("[workers]\nattachment={too_many}\n[indexing]\nconcurrency=0\n"), "indexing.concurrency"),
        (format!("[workers]\nattachment={too_many}\n[ui]\nmax_fps=0\n"), "workers.attachment"),
        ("[limits]\nattachment_file_bytes=50\nattachment_request_bytes=40\n[connections.bad]\nbase_url='https://user:PRIVATE_PASSWORD@example.test/v1'\n".into(), "limits.attachment_file_bytes"),
        ("[connections.bad]\nbase_url='https://user:PRIVATE_PASSWORD@example.test/v1'\ndefault_effort=''\napi_key_env='BAD-NAME'\n".into(), "connections.bad.base_url"),
        ("[connections.bad]\nbase_url='https://example.test/v1'\ndefault_effort=''\napi_key_env='BAD-NAME'\n".into(), "connections.bad.default_effort"),
        ("[connections.bad]\nbase_url='https://example.test/v1'\napi_key_env='BAD-NAME'\nheaders={Authorization='PRIVATE_HEADER'}\n".into(), "connections.bad.api_key_env"),
        ("default_connection='missing'\n[shell.env]\n'BAD-NAME'='PRIVATE_ENV'\n".into(), "default_connection"),
        ("data_dir=''\n[shell]\nexecutable=''\n".into(), "data_dir"),
        ("data_dir=''\n[shell.env]\n'BAD-NAME'='PRIVATE_ENV'\n".into(), "shell.env"),
    ] {
        let error = Config::parse(&source).unwrap_err();
        let text = error.to_string();
        assert!(matches!(error, ConfigError::Invalid { key: found, .. } if found == key), "{key}: {text}");
        assert!(!text.contains("PRIVATE_"));
    }
}

#[test]
fn tls_verification_defaults_to_enabled_and_is_connection_local() {
    assert!(Connection::default().ssl_verify);
    let direct: Connection = toml::from_str("base_url='https://example.test/v1'").unwrap();
    assert!(direct.ssl_verify);
    let config = Config::parse(
        "[connections.omitted]\nbase_url='https://example.test/v1'\n\
         [connections.verified]\nbase_url='https://example.test/v1'\nssl_verify=true\n\
         [connections.unverified]\nbase_url='https://example.test/v1'\nssl_verify=false\n",
    )
    .unwrap();
    assert!(config.connections["omitted"].http().unwrap().ssl_verify);
    assert!(config.connections["verified"].http().unwrap().ssl_verify);
    assert!(!config.connections["unverified"].http().unwrap().ssl_verify);
    let diagnostic = format!("{:?}", config.connections["unverified"].http().unwrap());
    assert!(diagnostic.contains("ssl_verify: false"));
    assert!(!diagnostic.contains("https://example.test"));
}

#[test]
fn tls_verification_rejects_non_boolean_values() {
    for value in ["'false'", "'true'", "0", "1", "[]", "{}"] {
        let source = format!(
            "[connections.proxy]\nbase_url='https://example.test/v1'\nssl_verify={value}\n"
        );
        assert!(Config::parse(&source).is_err(), "accepted {value}");
    }
}

#[test]
fn http_timeouts_have_defaults_and_independent_connection_overrides() {
    let defaults = Connection::default();
    assert_eq!(defaults.response_header_timeout_ms, 120_000);
    assert_eq!(defaults.stream_idle_timeout_ms, 600_000);
    assert_eq!(defaults.request_timeout_ms, 60_000);
    let direct: Connection = toml::from_str("base_url='https://example.test/v1'").unwrap();
    assert_eq!(direct.stream_idle_timeout_ms, 600_000);
    assert_eq!(direct.request_timeout_ms, 60_000);
    let config = Config::parse(
        "[connections.defaulted]\nbase_url='https://example.test/v1'\n\
         [connections.unlimited]\nbase_url='https://example.test/v1'\nstream_idle_timeout_ms=0\nrequest_timeout_ms=1000\n\
         [connections.long_running]\nbase_url='https://example.test/v1'\nstream_idle_timeout_ms=1800000\nrequest_timeout_ms=120000\n",
    )
    .unwrap();
    assert_eq!(
        config.connections["defaulted"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        600_000
    );
    assert_eq!(
        config.connections["defaulted"]
            .http()
            .unwrap()
            .request_timeout_ms,
        60_000
    );
    assert_eq!(
        config.connections["unlimited"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        0
    );
    assert_eq!(
        config.connections["unlimited"]
            .http()
            .unwrap()
            .request_timeout_ms,
        1_000
    );
    assert_eq!(
        config.connections["long_running"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        1_800_000
    );
    assert_eq!(
        config.connections["long_running"]
            .http()
            .unwrap()
            .request_timeout_ms,
        120_000
    );
    let debug = format!("{:?}", config.connections["unlimited"].http().unwrap());
    assert!(debug.contains("stream_idle_timeout_ms: 0"));
    assert!(debug.contains("request_timeout_ms: 1000"));
    assert!(!debug.contains("https://example.test"));
}

#[test]
fn http_timeouts_reject_invalid_values_without_clamping() {
    for key in [
        "response_header_timeout_ms",
        "stream_idle_timeout_ms",
        "request_timeout_ms",
    ] {
        for value in [
            "-1",
            "'60000'",
            "1.5",
            "true",
            "[]",
            "{}",
            "18446744073709551616",
        ] {
            let source =
                format!("[connections.proxy]\nbase_url='https://example.test/v1'\n{key}={value}\n");
            assert!(Config::parse(&source).is_err(), "accepted {key}={value}");
        }
    }
    for value in [0, 1, 999] {
        let source = format!(
            "[connections.proxy]\nbase_url='https://example.test/v1'\nrequest_timeout_ms={value}\n"
        );
        let error = Config::parse(&source).unwrap_err();
        assert!(
            matches!(error, ConfigError::Invalid { key, .. } if key == "connections.proxy.request_timeout_ms")
        );
    }
    let config = Config::parse("[connections.proxy]\nbase_url='https://example.test/v1'\nstream_idle_timeout_ms=1\nrequest_timeout_ms=1000\n").unwrap();
    assert_eq!(
        config.connections["proxy"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        1
    );
}

#[test]
fn response_retries_have_defaults_and_independent_connection_overrides() {
    let defaults = Connection::default();
    assert_eq!(defaults.response_max_retries, 8);
    assert_eq!(defaults.response_retry_max_delay_ms, 60_000);
    let direct: Connection = toml::from_str("base_url='https://example.test/v1'").unwrap();
    assert_eq!(direct.response_max_retries, 8);
    assert_eq!(direct.response_retry_max_delay_ms, 60_000);
    let config = Config::parse(
        "[connections.defaulted]\nbase_url='https://example.test/v1'\n\
         [connections.disabled]\nbase_url='https://example.test/v1'\nresponse_max_retries=0\nresponse_retry_max_delay_ms=1\n\
         [connections.maximum]\nbase_url='https://example.test/v1'\nresponse_max_retries=20\nresponse_retry_max_delay_ms=300000\n",
    )
    .unwrap();
    assert_eq!(
        config.connections["defaulted"]
            .http()
            .unwrap()
            .response_max_retries,
        8
    );
    assert_eq!(
        config.connections["defaulted"]
            .http()
            .unwrap()
            .response_retry_max_delay_ms,
        60_000
    );
    assert_eq!(
        config.connections["disabled"]
            .http()
            .unwrap()
            .response_max_retries,
        0
    );
    assert_eq!(
        config.connections["disabled"]
            .http()
            .unwrap()
            .response_retry_max_delay_ms,
        1
    );
    assert_eq!(
        config.connections["maximum"]
            .http()
            .unwrap()
            .response_max_retries,
        20
    );
    assert_eq!(
        config.connections["maximum"]
            .http()
            .unwrap()
            .response_retry_max_delay_ms,
        300_000
    );
    assert_eq!(
        config.connections["maximum"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        600_000
    );
    assert_eq!(
        config.connections["maximum"]
            .http()
            .unwrap()
            .request_timeout_ms,
        60_000
    );
    let debug = format!("{:?}", config.connections["maximum"].http().unwrap());
    assert!(debug.contains("response_max_retries: 20"));
    assert!(debug.contains("response_retry_max_delay_ms: 300000"));
    assert!(!debug.contains("https://example.test"));
}

#[test]
fn response_retries_reject_invalid_values_without_clamping() {
    for key in ["response_max_retries", "response_retry_max_delay_ms"] {
        for value in [
            "-1",
            "'2'",
            "1.5",
            "true",
            "[]",
            "{}",
            "18446744073709551616",
        ] {
            let source =
                format!("[connections.proxy]\nbase_url='https://example.test/v1'\n{key}={value}\n");
            assert!(Config::parse(&source).is_err(), "accepted {key}={value}");
        }
    }
    for (key, value) in [
        ("response_max_retries", 21_u64),
        ("response_max_retries", 4_294_967_296),
        ("response_retry_max_delay_ms", 0),
        ("response_retry_max_delay_ms", 300_001),
    ] {
        let source =
            format!("[connections.proxy]\nbase_url='https://example.test/v1'\n{key}={value}\n");
        let error = Config::parse(&source).unwrap_err();
        assert!(
            matches!(error, ConfigError::Invalid { key: ref actual, .. } if actual == &format!("connections.proxy.{key}")),
            "unexpected error for {key}={value}: {error}"
        );
    }
}

#[test]
fn removed_response_retry_partial_is_an_unknown_connection_key() {
    for value in [true, false] {
        let source = format!(
            "[connections.proxy]\nbase_url='https://example.test/v1'\nresponse_retry_partial={value}\n"
        );
        let error = Config::parse(&source).unwrap_err();
        assert!(
            matches!(
                error,
                ConfigError::Invalid { ref message, .. }
                    if message.starts_with("unknown field")
                        && message.contains("response_retry_partial")
            ),
            "unexpected diagnostic for {value}: {error}"
        );
    }
}

#[test]
fn ui_bell_is_a_strict_default_on_boolean() {
    assert!(Config::default().ui.bell);
    assert!(Config::parse("").unwrap().ui.bell);
    assert!(!Config::parse("[ui]\nbell=false\n").unwrap().ui.bell);
    for value in ["'false'", "0", "1", "[]", "{}"] {
        assert!(Config::parse(&format!("[ui]\nbell={value}\n")).is_err());
    }
}

#[test]
fn thread_session_settings_have_independent_defaults_and_boolean_overrides() {
    let rust_defaults = Connection::default();
    assert!(rust_defaults.session_header);
    assert!(!rust_defaults.prompt_cache_key);
    let serde_defaults: Connection = toml::from_str("base_url='https://example.test/v1'").unwrap();
    assert!(serde_defaults.session_header);
    assert!(!serde_defaults.prompt_cache_key);
    let config = Config::parse(
        "[connections.defaulted]\nbase_url='https://example.test/v1'\n\
         [connections.enabled]\nbase_url='https://example.test/v1'\nsession_header=true\nprompt_cache_key=true\n\
         [connections.disabled]\nbase_url='https://example.test/v1'\nsession_header=false\nprompt_cache_key=false\n",
    ).unwrap();
    assert!(
        config.connections["defaulted"]
            .http()
            .unwrap()
            .session_header
    );
    assert!(
        !config.connections["defaulted"]
            .http()
            .unwrap()
            .prompt_cache_key
    );
    assert!(config.connections["enabled"].http().unwrap().session_header);
    assert!(
        config.connections["enabled"]
            .http()
            .unwrap()
            .prompt_cache_key
    );
    assert!(
        !config.connections["disabled"]
            .http()
            .unwrap()
            .session_header
    );
    assert!(
        !config.connections["disabled"]
            .http()
            .unwrap()
            .prompt_cache_key
    );
    let debug = format!("{:?}", config.connections["defaulted"].http().unwrap());
    assert!(debug.contains("session_header: true"));
    assert!(debug.contains("prompt_cache_key: false"));
    assert!(!debug.contains("https://example.test"));
}

#[test]
fn session_header_names_default_and_validate_like_extra_headers() {
    assert_eq!(
        Connection::default().session_header_names,
        ["X-Shellboy-Session-Id", "x-litellm-session-id"]
    );
    let config = connection_with("session_header_names = ['x-other-session']").unwrap();
    assert_eq!(
        config.connections["proxy"]
            .http()
            .unwrap()
            .session_header_names,
        ["x-other-session"]
    );
    // An empty list sends nothing and is valid.
    assert!(connection_with("session_header_names = []").is_ok());
    // The legacy default name may sit next to a static header of that name.
    assert!(connection_with("headers = { 'x-shellboy-session-id' = 'v' }").is_ok());
    for name in [
        "",
        "name:bad",
        "Authorization",
        "proxy-authorization",
        "Cookie",
        "Host",
        "Content-Type",
        "Content-Length",
        "Accept",
        "Connection",
        "Transfer-Encoding",
        "anthropic-version",
        "X-Api-Key",
        "x-secret-thing",
        "My-Token",
        &"x".repeat(257),
    ] {
        let source = format!("session_header_names = ['x-ok', \"{name}\"]");
        let error = connection_with(&source).unwrap_err().to_string();
        assert!(error.contains("session_header_names"), "{name}: {error}");
    }
    for extra in [
        "session_header_names = ['a-id', 'A-ID']",
        "headers = { 'X-Litellm-Session-Id' = 'v' }",
        "extra_headers = { 'X-LITELLM-SESSION-ID' = 'v' }",
        "api_key_env = 'K'\napi_key_header = 'x-litellm-session-id'",
    ] {
        let error = connection_with(extra).unwrap_err().to_string();
        assert!(error.contains("session_header_names"), "{extra}: {error}");
    }
    // Overriding the list or disabling the header resolves a collision.
    assert!(
        connection_with(
            "session_header_names = ['X-Shellboy-Session-Id']\nheaders = { 'x-litellm-session-id' = 'v' }"
        )
        .is_ok()
    );
    assert!(
        connection_with("session_header = false\nheaders = { 'x-litellm-session-id' = 'v' }")
            .is_ok()
    );
    assert!(connection_with("session_header_names = 'x'").is_err());
}

#[test]
fn thread_session_settings_reject_non_boolean_values() {
    for key in ["session_header", "prompt_cache_key"] {
        for value in ["'true'", "'false'", "0", "1", "1.5", "[]", "{}"] {
            let source =
                format!("[connections.proxy]\nbase_url='https://example.test/v1'\n{key}={value}\n");
            assert!(Config::parse(&source).is_err(), "accepted {key}={value}");
        }
    }
}

#[test]
fn failure_reduction_setting_and_removed_hint_are_strict() {
    assert!(Connection::default().auto_trim_on_disconnect);
    let config = Config::parse(
        "[connections.proxy]\nbase_url='https://example.test/v1'\nauto_trim_on_disconnect=false\n",
    )
    .unwrap();
    assert!(
        !config.connections["proxy"]
            .http()
            .unwrap()
            .auto_trim_on_disconnect
    );
    for value in ["1", "75000", "0", "'75000'", "true"] {
        assert!(Config::parse(&format!("[connections.proxy]\nbase_url='https://example.test/v1'\ncompact_hint_tokens={value}\n")).is_err());
    }
}

#[test]
fn obsolete_history_read_budget_is_rejected_instead_of_silently_ignored() {
    assert!(
        toml::from_str::<shellboy::config::Config>("[limits]\nhistory_read_bytes=65536\n").is_err()
    );
}

#[test]
fn response_header_timeout_is_independent_positive_and_debuggable() {
    let config = Config::parse("[connections.proxy]\nbase_url='https://example.test/v1'\nresponse_header_timeout_ms=1234\nstream_idle_timeout_ms=0\n").unwrap();
    assert_eq!(
        config.connections["proxy"]
            .http()
            .unwrap()
            .response_header_timeout_ms,
        1234
    );
    assert_eq!(
        config.connections["proxy"]
            .http()
            .unwrap()
            .stream_idle_timeout_ms,
        0
    );
    assert!(
        format!("{:?}", config.connections["proxy"].http().unwrap())
            .contains("response_header_timeout_ms: 1234")
    );
    let error = Config::parse(
        "[connections.proxy]\nbase_url='https://example.test/v1'\nresponse_header_timeout_ms=0\n",
    )
    .unwrap_err();
    assert!(
        matches!(error,ConfigError::Invalid{key,..} if key=="connections.proxy.response_header_timeout_ms")
    );
}

#[test]
fn embedding_batch_caps_preserve_singleton_defaults_and_reject_invalid_bounds() {
    let config = Config::parse("").unwrap();
    assert_eq!(config.embedding.batch_max_inputs, 1);
    assert_eq!(config.embedding.batch_max_chars, 64000);
    for body in [
        "[embedding]\nbatch_max_inputs=0",
        "[embedding]\nbatch_max_inputs=129",
        "[embedding]\nbatch_max_chars=0",
        "[embedding]\nbatch_max_chars=1048577",
        "[embedding]\nbatch_max_inputs=2\nbatch_max_chars=1",
    ] {
        assert!(Config::parse(body).is_err(), "{body}");
    }
    assert!(Config::parse("[embedding]\nbatch_max_inputs=128\nbatch_max_chars=1048576").is_ok());
}

#[test]
fn compaction_summary_absolute_limit_uses_builtin_or_connection_value() {
    for (settings, expected) in [("", 20_000), ("summary_max_chars=7000", 7_000)] {
        let c = connection_with(settings).unwrap();
        let effective = SummarySettings::resolve(
            None,
            None,
            c.connections
                .get("proxy")
                .and_then(shellboy::config::ConnectionKind::http),
            None,
        );
        assert_eq!(effective.output_characters, expected);
    }
    for value in ["0", "-1"] {
        assert!(connection_with(&format!("summary_max_chars={value}")).is_err());
    }
}

#[test]
fn removed_global_compaction_keys_are_rejected_with_migration_guidance() {
    for key in ["auto_at_tokens=0", "summary_max_chars=12000"] {
        let error = Config::parse(&format!("[compaction]\n{key}")).unwrap_err();
        assert!(matches!(error, ConfigError::Invalid { key, .. } if key == "compaction"));
    }
    for body in [
        "[compaction]\nsummary_map_max_requests=2",
        "[compaction]\nsummary_reduce_max_requests=3",
        "[compaction]\nsegment_chars=32000",
        "[compaction]\nreduce_rounds=6",
        "[connections.proxy]\nbase_url='https://example.com'\nsegment_chars=32000",
        "[connections.proxy]\nbase_url='https://example.com'\nreduce_rounds=6",
        "[compaction]\nunknown_summary_setting=1",
        "[compaction]\nsummary_max_percent=2.5",
    ] {
        assert!(Config::parse(body).is_err(), "{body}");
    }
}

#[test]
fn proactive_compaction_threshold_defaults_on_and_connections_override_it() {
    let default = connection_with("").unwrap();
    assert_eq!(
        auto_at_tokens_for(
            None,
            default
                .connections
                .get("proxy")
                .and_then(shellboy::config::ConnectionKind::http)
        ),
        200_000
    );
    let c = connection_with("auto_at_tokens=50000").unwrap();
    assert_eq!(
        auto_at_tokens_for(
            None,
            c.connections
                .get("proxy")
                .and_then(shellboy::config::ConnectionKind::http)
        ),
        50_000
    );
    let c = connection_with("auto_at_tokens=0").unwrap();
    assert_eq!(
        auto_at_tokens_for(
            None,
            c.connections
                .get("proxy")
                .and_then(shellboy::config::ConnectionKind::http)
        ),
        0
    );
    // A Thread override wins over the connection value; 0 disables for that Thread only (#229).
    let c = connection_with("auto_at_tokens=50000").unwrap();
    let connection = c
        .connections
        .get("proxy")
        .and_then(shellboy::config::ConnectionKind::http);
    assert_eq!(auto_at_tokens_for(Some(1_000), connection), 1_000);
    assert_eq!(auto_at_tokens_for(Some(0), connection), 0);
    assert_eq!(auto_at_tokens_for(None, connection), 50_000);
    for value in ["-1", "1.5", "'x'"] {
        assert!(connection_with(&format!("auto_at_tokens={value}")).is_err());
    }
}

fn connection_with(extra: &str) -> Result<Config, ConfigError> {
    Config::parse(&format!(
        "[connections.proxy]\nbase_url='https://example.com'\n{extra}"
    ))
}
#[test]
fn extra_body_and_headers_are_stored_without_interpretation() {
    let config = connection_with(
        "extra_body = { thinking = { type = 'enabled', budget_tokens = 2048 }, temperature = 0.25, tags = ['a', 1, true] }\nextra_headers = { 'X-Beta-Feature' = 'alpha,beta' }",
    )
    .unwrap();
    let connection = &config.connections["proxy"].http().unwrap();
    assert_eq!(connection.extra_body["thinking"]["budget_tokens"], 2048);
    assert_eq!(connection.extra_body["tags"][1], 1);
    assert_eq!(
        serde_json::to_value(&connection.extra_headers["X-Beta-Feature"]).unwrap(),
        serde_json::json!("alpha,beta")
    );
    let digest = connection.extra_digest().unwrap();
    assert_eq!(digest.len(), 64);
    // Only a hash is exposed; Debug never prints contents.
    let debug = format!("{connection:?}");
    assert!(!debug.contains("budget_tokens") && !debug.contains("alpha"));
    assert!(
        connection_with("").unwrap().connections["proxy"]
            .http()
            .unwrap()
            .extra_digest()
            .is_none()
    );
    let other = connection_with("extra_body = { temperature = 0.5 }").unwrap();
    assert_ne!(
        other.connections["proxy"]
            .http()
            .unwrap()
            .extra_digest()
            .unwrap(),
        digest
    );
}
#[test]
fn extra_body_rejects_fields_shellboy_owns_per_dialect() {
    for (api, field) in [
        ("responses", "model"),
        ("responses", "input"),
        ("responses", "tools"),
        ("responses", "stream"),
        ("responses", "store"),
        ("responses", "include"),
        ("responses", "reasoning"),
        ("responses", "previous_response_id"),
        ("responses", "prompt_cache_key"),
        ("chat_completions", "model"),
        ("chat_completions", "messages"),
        ("chat_completions", "tools"),
        ("chat_completions", "stream"),
        ("chat_completions", "stream_options"),
        ("chat_completions", "reasoning_effort"),
        ("anthropic_messages", "output_config"),
    ] {
        let error = connection_with(&format!("api='{api}'\nextra_body = {{ {field} = 1 }}"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("connections.proxy.extra_body"),
            "{api} {field}: {error}"
        );
    }
    // A name reserved for one dialect is ordinary for the other.
    connection_with("api='chat_completions'\nextra_body = { reasoning = 1, input = 2 }").unwrap();
    connection_with("api='responses'\nextra_body = { messages = 1, reasoning_effort = 'x' }")
        .unwrap();
}
#[test]
fn extra_body_is_bounded_and_must_be_json() {
    let big = "x".repeat(70 * 1024);
    assert!(connection_with(&format!("extra_body = {{ blob = '{big}' }}")).is_err());
    assert!(connection_with("extra_body = { when = 1979-05-27T07:32:00Z }").is_err());
    assert!(connection_with("extra_body = { nested = { when = 1979-05-27 } }").is_err());
    assert!(connection_with("extra_body = 'text'").is_err());
}
#[test]
fn extra_headers_reject_credentials_transport_fields_and_duplicates() {
    for name in [
        "Authorization",
        "proxy-authorization",
        "Cookie",
        "Host",
        "Content-Type",
        "Content-Length",
        "Accept",
        "X-Shellboy-Session-Id",
        "X-Api-Key",
        "x-secret-thing",
        "My-Token",
    ] {
        let error = connection_with(&format!("extra_headers = {{ '{name}' = 'v' }}"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("connections.proxy.extra_headers"),
            "{name}: {error}"
        );
    }
    assert!(connection_with("extra_headers = { 'Bad Name' = 'v' }").is_err());
    assert!(connection_with("extra_headers = { 'X-A' = \"a\\nb\" }").is_err());
    assert!(
        connection_with("headers = { X-Same = 'a' }\nextra_headers = { x-same = 'b' }").is_err()
    );
    assert!(connection_with("extra_headers = { 'X-A' = 'a', 'x-a' = 'b' }").is_err());
    let many: Vec<String> = (0..33).map(|i| format!("'X-H{i}' = 'v'")).collect();
    assert!(connection_with(&format!("extra_headers = {{ {} }}", many.join(", "))).is_err());
}

#[test]
fn context_role_defaults_to_developer_and_accepts_only_known_values() {
    assert_eq!(Connection::default().context_role, ContextRole::Developer);
    assert_eq!(
        connection_with("").unwrap().connections["proxy"]
            .http()
            .unwrap()
            .context_role,
        ContextRole::Developer
    );
    assert_eq!(
        connection_with("context_role='user'").unwrap().connections["proxy"]
            .http()
            .unwrap()
            .context_role,
        ContextRole::User
    );
    for bad in ["'system'", "'assistant'", "true", "''"] {
        assert!(
            connection_with(&format!("context_role={bad}")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn environment_credentials_can_use_any_dialect_with_an_explicit_raw_header() {
    for (api, header) in [
        ("responses", "api-key"),
        ("chat_completions", "X-Owner"),
        ("anthropic_messages", "x-api-key"),
        ("responses", "Authorization"),
    ] {
        let config = Config::parse(&format!("[connections.test]\napi='{api}'\nbase_url='https://example.test/v1'\napi_key_env='TEST_HEADER_KEY'\napi_key_header='{header}'\n")).unwrap();
        let credentials = config.connections["test"]
            .http()
            .unwrap()
            .credentials(|name| {
                assert_eq!(name, "TEST_HEADER_KEY");
                Some("fixture-raw-key".into())
            })
            .unwrap();
        assert_eq!(credentials.headers().len(), 1);
        assert_eq!(credentials.headers()[header], "fixture-raw-key");
        assert!(!format!("{config:?} {credentials:?}").contains("fixture-raw-key"));
    }
}

#[test]
fn environment_credential_headers_validate_names_and_require_a_variable() {
    for header in [
        "",
        "not a header",
        "name:bad",
        "x\r\nheader",
        "Host",
        "Content-Length",
        "Content-Type",
        "Accept",
        "Connection",
        "Transfer-Encoding",
        "X-Shellboy-Session-Id",
        "anthropic-version",
        &"x".repeat(257),
    ] {
        let mut config = Config::default();
        config.connections.insert(
            "test".into(),
            shellboy::config::Connection {
                base_url: "https://example.test/v1".into(),
                api_key_env: Some("KEY".into()),
                api_key_header: Some(header.into()),
                ..Default::default()
            }
            .into(),
        );
        assert!(config.validate().is_err(), "accepted header {header:?}");
    }
    // A header without a variable is valid (#269): a stored key can use it.
    assert!(
        Config::parse(
            "[connections.test]\nbase_url='https://example.test/v1'\napi_key_header='x-api-key'\n"
        )
        .is_ok()
    );
    // It is still defined once.
    assert!(
        Config::parse(
            "[connections.test]\nbase_url='https://example.test/v1'\napi_key_header='x-api-key'\nheaders={'X-Api-Key'='dup'}\n"
        )
        .is_err()
    );
}

#[test]
fn environment_credential_headers_cannot_collide_or_bypass_extra_header_checks() {
    for entry in [
        "headers={'x-owner'='literal'}",
        "extra_headers={'X-OWNER'='literal'}",
        "extra_headers={'Authorization'='literal'}",
        "extra_headers={'api-key'='literal'}",
    ] {
        let source = format!(
            "[connections.test]\nbase_url='https://example.test/v1'\napi_key_env='KEY'\napi_key_header='X-Owner'\n{entry}\n"
        );
        assert!(
            Config::parse(&source).is_err(),
            "accepted collision {entry}"
        );
    }
    let config = Config::parse("[connections.test]\nbase_url='https://example.test/v1'\napi_key_env='KEY'\napi_key_header='X-Owner'\nextra_headers={'X-Beta'='safe'}\n").unwrap();
    let connection = &config.connections["test"].http().unwrap();
    assert!(connection.credentials(|_| None).is_err());
    assert!(
        connection
            .credentials(|_| Some("\r\nPRIVATE-KEY".into()))
            .is_err()
    );
    assert!(connection.credentials(|_| Some(" ".into())).is_err());
}

#[test]
fn cache_diagnostics_are_strict_opt_in_responses_only_and_reserve_dynamic_options() {
    assert!(!Connection::default().prompt_cache_diagnostics);
    let defaults: Connection = toml::from_str("base_url='http://127.0.0.1:1/v1'").unwrap();
    assert!(!defaults.prompt_cache_diagnostics);
    for value in ["false", "true"] {
        let config=Config::parse(&format!("[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\nprompt_cache_diagnostics={value}\n")).unwrap();
        assert_eq!(
            config.connections["fixture"]
                .http()
                .unwrap()
                .prompt_cache_diagnostics,
            value == "true"
        );
    }
    for value in ["1", "'true'", "[]"] {
        assert!(Config::parse(&format!("[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\nprompt_cache_diagnostics={value}\n")).is_err());
    }
    for extra in [
        "api='chat_completions'",
        "api='anthropic_messages'",
        "prompt_caching=false",
    ] {
        assert!(Config::parse(&format!("[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\nprompt_cache_diagnostics=true\n{extra}\n")).is_err());
    }
    assert!(Config::parse("[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n[connections.fixture.extra_body]\nprompt_cache_options={comparison_response_id='not-adopted'}\n").is_err());
}

#[test]
fn clean_redraw_is_a_strict_startup_boolean() {
    assert!(!Config::default().ui.clean_redraw);
    assert!(!Config::parse("").unwrap().ui.clean_redraw);
    for value in [false, true] {
        let config = Config::parse(&format!("[ui]\nclean_redraw={value}\n")).unwrap();
        assert_eq!(config.ui.clean_redraw, value);
    }
    for value in ["'true'", "1", "[]", "{}"] {
        assert!(Config::parse(&format!("[ui]\nclean_redraw={value}\n")).is_err());
    }
    assert!(Config::parse("[ui]\nclean_redarw=true\n").is_err());
}

#[test]
fn held_input_rows_have_independent_strict_bounds() {
    assert_eq!(Config::parse("").unwrap().ui.held_input_rows, 3);
    assert_eq!(Config::parse("").unwrap().ui.awaiting_human_rows, 1);
    for limit in [1, 3, 10] {
        let config = Config::parse(&format!(
            "[ui]\nheld_input_rows = {limit}\nlive_work_rows = 2\n"
        ))
        .unwrap();
        assert_eq!(config.ui.held_input_rows, limit);
        assert_eq!(config.ui.live_work_rows, 2);
        let human = Config::parse(&format!("[ui]\nawaiting_human_rows={limit}\n")).unwrap();
        assert_eq!(human.ui.awaiting_human_rows, limit);
    }
    for invalid in ["0", "11", "-1", "true", "\"3\""] {
        assert!(Config::parse(&format!("[ui]\nheld_input_rows = {invalid}\n")).is_err());
        assert!(Config::parse(&format!("[ui]\nawaiting_human_rows={invalid}\n")).is_err());
    }
}

#[test]
fn indexing_auto_kinds_default_to_user_summary_and_assistant_response_and_reject_unknown_kinds() {
    let config = Config::parse("").unwrap();
    assert_eq!(
        config.indexing.auto_kinds,
        ["user", "summary", "assistant_response"]
    );
    let config =
        Config::parse("[indexing]\nauto_kinds=[\"user\",\"summary\",\"tool_result\"]\n").unwrap();
    assert!(
        config.indexing.auto_includes("tool_result") && !config.indexing.auto_includes("spill")
    );
    assert!(
        Config::parse("[indexing]\nauto_kinds=[]\n")
            .unwrap()
            .indexing
            .auto_kinds
            .is_empty()
    );
    let error = Config::parse("[indexing]\nauto_kinds=[\"tool_output\"]\n").unwrap_err();
    assert!(matches!(error, ConfigError::Invalid { key, .. } if key == "indexing.auto_kinds"));
}

#[test]
fn indexing_concurrency_has_an_upper_bound_because_startup_spawns_each_worker() {
    assert!(Config::parse("[indexing]\nconcurrency=64\n").is_ok());
    for value in ["65", "4294967295"] {
        let source = format!("[indexing]\nconcurrency={value}\n");
        let error = Config::parse(&source).unwrap_err().to_string();
        assert!(error.contains("indexing.concurrency"), "{error}");
        assert!(error.contains("1..=64"), "{error}");
    }
}

#[test]
fn disk_free_minimum_defaults_and_old_data_limits_still_load() {
    let defaults = Config::parse("").unwrap();
    assert_eq!(defaults.limits.data_warning_bytes, 40 << 30);
    assert_eq!(defaults.limits.data_max_bytes, 50 << 30);
    assert_eq!(defaults.limits.disk_free_min_bytes, 5 << 30);
    // Configs written for the former 8/10 GiB defaults keep their values.
    let old = Config::parse("[limits]\ndata_warning_bytes=8589934592\ndata_max_bytes=10737418240")
        .unwrap();
    assert_eq!(old.limits.data_max_bytes, 10 << 30);
    assert_eq!(old.limits.disk_free_min_bytes, 5 << 30);
    // A small disk can lower the minimum; no relation to the data limits is imposed.
    let small = Config::parse("[limits]\ndisk_free_min_bytes=1048576").unwrap();
    assert_eq!(small.limits.disk_free_min_bytes, 1 << 20);
    assert!(
        Config::parse("[limits]\ndisk_free_min_bytes=1\ndata_warning_bytes=2\ndata_max_bytes=3")
            .is_ok()
    );
    assert!(Config::parse("[limits]\ndata_warning_bytes=100\ndata_max_bytes=100").is_err());
}

#[test]
fn connection_spill_is_an_optional_native_boolean_without_a_global_key() {
    let absent =
        Config::parse("[connections.proxy]\nbase_url='https://example.test/v1'\n").unwrap();
    assert_eq!(absent.connections["proxy"].http().unwrap().spill, None);
    for value in [true, false] {
        let config = Config::parse(&format!(
            "[connections.proxy]\nbase_url='https://example.test/v1'\nspill={value}\n"
        ))
        .unwrap();
        assert_eq!(
            config.connections["proxy"].http().unwrap().spill,
            Some(value)
        );
    }
    assert!(
        Config::parse("[connections.proxy]\nbase_url='https://example.test/v1'\nspill='off'\n")
            .is_err()
    );
    assert!(Config::parse("[compaction]\nspill=false\n").is_err());
}

#[test]
fn environment_backed_values_validate_without_environment_and_do_not_reinterpret_json() {
    let parsed = connection_with("extra_body = { original = { env = 'OLD_LITERAL' } }\nextra_body_env = { added = { env = 'BODY_FIXTURE' } }\nheaders = { X-Tenant = { env = 'HEADER_FIXTURE' } }").unwrap();
    let connection = &parsed.connections["proxy"].http().unwrap();
    assert_eq!(
        connection.extra_body["original"],
        serde_json::json!({"env":"OLD_LITERAL"})
    );
    assert!(connection.extra_digest().is_some());
    assert!(connection_with("extra_body = { added = 'literal' }\nextra_body_env = { added = { env = 'BODY_FIXTURE' } }").is_err());
    assert!(connection_with("headers = { X-Tenant = { env = 'NO-DASH' } }").is_err());
    assert!(
        connection_with("extra_headers = { X-Tenant = { env = 'VALID', other = true } }").is_err()
    );
}
