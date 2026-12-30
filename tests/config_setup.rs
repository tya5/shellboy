use clap::Parser;
use serde_json::Value;
use shellboy::config_setup::{MINIMAL, TEMPLATE, report};
use shellboy::shared::startup::UiLanguage;
use std::{path::Path, process::Command};

fn command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_shellboy"));
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("SHELLBOY_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home.join("Roaming"))
        .env("LOCALAPPDATA", home.join("Local"))
        .env("XDG_CONFIG_HOME", home.join("xdg-config"))
        .env("XDG_DATA_HOME", home.join("xdg-data"))
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .env("NO_PROXY", "*")
        .env("no_proxy", "*");
    command
}
fn run(command: &mut Command) -> (bool, Value, String) {
    let output = command.output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let json = serde_json::from_str(&stdout).unwrap_or_else(|_| {
        panic!(
            "not JSON: {stdout} / {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.success(), json, stdout)
}
#[cfg(not(windows))]
fn launch_arguments(next: &str) -> Vec<String> {
    shlex::split(next).unwrap()
}

#[cfg(windows)]
fn launch_arguments(next: &str) -> Vec<String> {
    // Let PowerShell parse its command; a local function captures argv without
    // opening a TUI or starting an owner.
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); function shellboy { ConvertTo-Json -Compress -InputObject (@('shellboy') + $args) }; & ([scriptblock]::Create($env:SHELLBOY_TEST_LAUNCH))",
        ])
        .env("SHELLBOY_TEST_LAUNCH", next)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn drain_connections(listener: std::net::TcpListener) -> usize {
    listener.set_nonblocking(true).unwrap();
    let mut count = 0;
    loop {
        match listener.accept() {
            Ok(_) => count += 1,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => panic!("cannot inspect completed mock connections: {error}"),
        }
    }
}
fn expected_path(home: &Path) -> std::path::PathBuf {
    if cfg!(windows) {
        home.join("Roaming").join("shellboy").join("config.toml")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/shellboy/config.toml")
    } else {
        home.join("xdg-config/shellboy/config.toml")
    }
}
fn configuration(url: &str, key: bool) -> String {
    format!(
        "default_connection='fixture'\ndefault_model='fixture-model'\n[connections.fixture]\nbase_url='{url}'\n{}",
        if key {
            "api_key_env='SHELLBOY_SETUP_TEST_KEY'\n"
        } else {
            ""
        }
    )
}

#[test]
fn native_default_missing_path_init_and_non_overwrite_use_only_temporary_home() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let expected = expected_path(home);
    let (ok, value, text) = run(command(home).args(["config", "check"]));
    assert!(!ok, "{text}");
    assert_eq!(
        value["error"]["details"]["setup"]["config_path"],
        expected.to_str().unwrap()
    );
    assert!(text.contains("connection") && text.contains("model"));
    assert!(!expected.exists());
    if cfg!(target_os = "linux") {
        let (ok, value, _) = run(command(home)
            .env_remove("XDG_CONFIG_HOME")
            .args(["config", "check"]));
        assert!(!ok);
        assert_eq!(
            value["error"]["details"]["setup"]["config_path"],
            home.join(".config/shellboy/config.toml").to_str().unwrap()
        );
    }
    let (ok, init, _) = run(command(home).args(["config", "init"]));
    assert!(ok && init["result"]["created"] == true);
    assert_eq!(init["result"]["config_path"], expected.to_str().unwrap());
    assert_eq!(std::fs::read_to_string(&expected).unwrap(), TEMPLATE);
    std::fs::write(&expected, "sentinel existing configuration").unwrap();
    let (ok, value, _) = run(command(home).args(["config", "init"]));
    assert!(ok && value["result"]["created"] == false);
    assert_eq!(
        std::fs::read_to_string(&expected).unwrap(),
        "sentinel existing configuration"
    );
    let explicit = home.join("explicit").join("nested.toml");
    let (ok, value, _) = run(command(home)
        .arg("--config")
        .arg("explicit/nested.toml")
        .args(["config", "init"]));
    assert!(ok);
    assert_eq!(
        std::path::Path::new(value["result"]["config_path"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        explicit.canonicalize().unwrap()
    );
    assert!(!home.join("Local/shellboy/data").exists());
    assert!(
        !home
            .join("Library/Application Support/shellboy/data")
            .exists()
    );
    assert!(!home.join("xdg-data/shellboy").exists());
}

#[test]
fn check_separates_bad_toml_url_missing_file_defaults_and_empty_key_without_values() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    for (source, expected) in [
        ("compact_hint_tokens=1".to_owned(), "compact_hint_tokens"),
        ("".to_owned(), "connection"),
        (
            "default_connection='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'"
                .into(),
            "model",
        ),
        (
            configuration("http://127.0.0.1:1/v1/responses", false),
            "https://proxy.example/v1",
        ),
        (
            configuration("http://127.0.0.1:1/v1/models", false),
            "https://proxy.example/v1",
        ),
        (
            configuration("http://127.0.0.1:1/v1", true),
            "SHELLBOY_SETUP_TEST_KEY",
        ),
    ] {
        std::fs::write(&path, source).unwrap();
        let (ok, value, text) = run(command(root.path())
            .arg("--config")
            .arg(&path)
            .args(["config", "check"])
            .env("SHELLBOY_SETUP_TEST_KEY", "  "));
        assert!(!ok && text.contains(expected), "{text}");
        let details = &value["error"]["details"];
        assert!(
            details["config_path"] == path.to_str().unwrap()
                || details["setup"]["config_path"] == path.to_str().unwrap(),
            "{text}"
        );
    }
    let missing = root.path().join("absent.toml");
    let (ok, _, text) = run(command(root.path())
        .arg("--config")
        .arg(&missing)
        .args(["config", "check"]));
    assert!(!ok && text.contains("cannot read configuration"));
    assert!(!missing.exists());
    let (ok, _, text) = run(command(root.path())
        .arg("--config")
        .arg(root.path())
        .args(["config", "check"]));
    assert!(!ok && text.contains("cannot read configuration"));
    std::fs::write(&path, "[connections.fixture]\nheaders={Authorization='PRIVATE-TOML-SENTINEL'}\ncompact_hint_tokens=1\n").unwrap();
    let (_, _, text) = run(command(root.path())
        .arg("--config")
        .arg(&path)
        .args(["config", "check"]));
    assert!(!text.contains("PRIVATE-TOML-SENTINEL"));
}

const AGENT_CONNECTION: &str =
    "[connections.local_agent]\nkind='agent'\nhandler.command=['unavailable-fixture-handler']\n";

#[test]
fn agent_default_check_is_local_even_with_a_global_model() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("agent.toml");
    let data = root.path().join("unused-data");
    for extra in ["", "default_model='http-model'\n"] {
        std::fs::write(
            &path,
            format!("default_connection='local_agent'\n{extra}{AGENT_CONNECTION}"),
        )
        .unwrap();
        let (ok, value, _) = run(command(root.path())
            .arg("--config")
            .arg(&path)
            .arg("--data-dir")
            .arg(&data)
            .args(["config", "check"]));
        assert!(ok, "{value}");
        let result = &value["result"];
        assert_eq!(result["connection"], "local_agent");
        assert_eq!(result["api"], "agent");
        assert_eq!(result["setup"]["missing"], serde_json::json!([]));
        assert_eq!(result.get("request"), Some(&Value::Null));
        assert_eq!(result.get("model"), Some(&Value::Null));
        assert!(!data.exists());
    }
}

#[tokio::test]
async fn agent_threads_start_without_an_http_model_and_can_clear_selection() {
    use shellboy::{app::DataOwner, control::Control, protocol::*};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    for (case, config, agent) in [
        (
            "agent-only",
            format!("default_connection='local_agent'\n{AGENT_CONNECTION}"),
            None,
        ),
        (
            "mixed",
            format!(
                "{}{AGENT_CONNECTION}",
                configuration("http://127.0.0.1:9/v1", false)
            ),
            Some("local_agent"),
        ),
    ] {
        std::fs::write(&path, config).unwrap();
        let owner = DataOwner::start(
            Some(path.clone()),
            Some(root.path().join(case)),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.start().await.unwrap();
        let request = |command| Request::new(owner.operation_epoch.mint(), command);
        let create = |connection: Option<&str>, model: Option<&str>, parent_thread_id| {
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: connection.map(str::to_owned),
                cwd: None,
                model: model.map(str::to_owned),
                effort: None,
                parent_thread_id,
            })
        };
        let parent = if agent.is_some() {
            let http = control
                .request(request(create(None, None, None)))
                .await
                .result
                .unwrap();
            assert_eq!(http["model"], "fixture-model");
            let thread = http["thread_id"].as_str().unwrap().to_owned();
            let refuse = control
                .request(request(Command::ThreadSet(Box::new(ThreadSetArgs {
                    thread_id: Some(thread.clone()),
                    model: Some(String::new()),
                    ..Default::default()
                }))))
                .await;
            assert_eq!(refuse.error.unwrap().code, ErrorCode::InvalidArgument);
            let unchanged = control
                .request(request(Command::ThreadGet(ThreadGetArgs {
                    include_execution: false,
                    thread_id: Some(thread.clone()),
                    display: false,
                })))
                .await
                .result
                .unwrap();
            assert_eq!(unchanged["model"], "fixture-model");
            Some(thread)
        } else {
            None
        };
        let created = control
            .request(request(create(agent, None, parent)))
            .await
            .result
            .unwrap();
        assert_eq!(created["connection"], "local_agent");
        assert_eq!(created["model"], "");
        if agent.is_some() {
            let thread_id = created["thread_id"].as_str().unwrap().to_owned();
            let switched = control
                .request(request(Command::ThreadSet(Box::new(ThreadSetArgs {
                    thread_id: Some(thread_id.clone()),
                    connection: Some("fixture".into()),
                    ..Default::default()
                }))))
                .await;
            let error = switched.error.unwrap();
            assert_eq!(error.code, ErrorCode::InvalidArgument);
            assert!(error.hint.is_some());
            let unchanged = control
                .request(request(Command::ThreadGet(ThreadGetArgs {
                    include_execution: false,
                    thread_id: Some(thread_id),
                    display: false,
                })))
                .await
                .result
                .unwrap();
            assert_eq!(unchanged["connection"], "local_agent");
            assert_eq!(unchanged["model"], "");
            let child = control
                .request(request(create(
                    Some("fixture"),
                    None,
                    Some(created["thread_id"].as_str().unwrap().to_owned()),
                )))
                .await;
            assert!(child.ok, "{child:?}");
            let child = child.result.unwrap();
            assert_eq!(child["connection"], "fixture");
            assert_eq!(child["model"], "fixture-model");
        }
        // Simulate a saved selection (no handler launch is needed to edit an opaque ID).
        let selected = control
            .request(request(create(agent, Some("saved-agent-id"), None)))
            .await
            .result
            .unwrap();
        assert_eq!(selected["model"], "saved-agent-id");
        let thread_id = selected["thread_id"].as_str().unwrap().to_owned();
        let cleared = control
            .request(request(Command::ThreadSet(Box::new(ThreadSetArgs {
                thread_id: Some(thread_id.clone()),
                model: Some(String::new()),
                ..Default::default()
            }))))
            .await;
        assert!(cleared.ok, "{cleared:?}");
        assert_eq!(cleared.result.unwrap()["model"], "");
        let saved = control
            .request(request(Command::ThreadGet(ThreadGetArgs {
                include_execution: false,
                thread_id: Some(thread_id),
                display: false,
            })))
            .await
            .result
            .unwrap();
        assert_eq!(saved["model"], "");
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_only_gets_catalog_and_preserves_status_and_base_root_hint_without_secrets() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    let key = "PRIVATE-API-KEY-SENTINEL";
    for (status, body, key_enabled, advertised) in [
        (200, r#"{"data":[{"id":"fixture-model"}]}"#, true, true),
        (200, r#"{"data":[{"id":"fixture-model"}]}"#, false, true),
        (
            200,
            r#"{"data":[{"id":"PRIVATE-API-KEY-SENTINEL"}]}"#,
            true,
            false,
        ),
        (404, "PRIVATE-API-KEY-SENTINEL", true, false),
        (401, "PRIVATE-API-KEY-SENTINEL", true, false),
        (200, "not JSON PRIVATE-API-KEY-SENTINEL", true, false),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = crate::test_watchdog::watchdog("tests/config_setup.rs: check_only_gets_catalog_and_preserves_status_and_base_root_hint_without_secrets", listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let mut buffer = [0; 1024];
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0 && request.len() < 16384);
                request.extend_from_slice(&buffer[..n]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(
                request.starts_with("GET /v1/models HTTP/1.1\r\n"),
                "unexpected request method/path"
            );
            assert_eq!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer private-api-key-sentinel"),
                key_enabled
            );
            let reply = format!(
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
            drop(stream);
            listener
        });
        std::fs::write(
            &path,
            format!(
                "{}\n[indexing]\nauto_history=false\n[ui]\nclean_redraw={key_enabled}\n",
                configuration(&format!("http://{address}/v1"), key_enabled)
            ),
        )
        .unwrap();
        let home = root.path().to_path_buf();
        let file = path.clone();
        let data = root
            .path()
            .join("owner's \u{2018}\u{2019}\u{201a}\u{201b} \u{96ea} data");
        let owner = if status == 200 && advertised && key_enabled {
            Some(
                shellboy::app::DataOwner::start(
                    Some(path.clone()),
                    Some(data.clone()),
                    root.path().into(),
                )
                .await
                .unwrap(),
            )
        } else {
            None
        };
        let passed_data = data.clone();
        let (ok, value, text) = tokio::task::spawn_blocking(move || {
            run(command(&home)
                .arg("--config")
                .arg(file)
                .arg("--data-dir")
                .arg(passed_data)
                .args(["config", "check"])
                .env("SHELLBOY_SETUP_TEST_KEY", key))
        })
        .await
        .unwrap();
        assert_eq!(ok, status == 200 && body.starts_with('{'), "{text}");
        if ok {
            assert_eq!(value["result"]["auto_history"], false);
            assert!(value["result"].get("compaction").is_none());
        }
        if advertised {
            let setup = &value["result"]["setup"];
            assert_eq!(value["result"]["model_advertised"], true);
            assert_eq!(setup["missing"], serde_json::json!([]));
            let next = setup["next"].as_str().unwrap();
            let next = if owner.is_some() {
                let shutdown = next
                    .split_once("run ")
                    .unwrap()
                    .1
                    .split_once(", then")
                    .unwrap()
                    .0;
                let cli = shellboy::cli::Cli::try_parse_from(launch_arguments(shutdown)).unwrap();
                assert_eq!(cli.data_dir.as_deref(), Some(data.as_path()));
                assert!(matches!(
                    cli.command,
                    Some(shellboy::cli::CliCommand::Shutdown)
                ));
                next.split_once("Next: ").unwrap().1
            } else {
                next
            };
            let argv = launch_arguments(next);
            assert_eq!(argv.first().map(String::as_str), Some("shellboy"));
            let launch = shellboy::cli::Cli::try_parse_from(argv).unwrap();
            assert!(launch.command.is_none());
            assert_eq!(launch.config.as_deref(), Some(path.as_path()));
            assert_eq!(launch.data_dir.as_deref(), Some(data.as_path()));
        }
        if ok && !advertised {
            assert_eq!(value["result"]["model_advertised"], false);
            assert_eq!(value["result"]["warnings"].as_array().unwrap().len(), 1);
        }
        assert!(!text.contains(key), "credential value leaked");
        if status != 200 {
            assert_eq!(value["error"]["details"]["http_status"], status);
        }
        if status == 404 {
            assert!(text.contains("https://proxy.example/v1") && text.contains("/responses"));
        }
        let listener = crate::test_watchdog::watchdog("tests/config_setup.rs: check_only_gets_catalog_and_preserves_status_and_base_root_hint_without_secrets", server)
            .await
            .unwrap()
            .unwrap()
            .into_std()
            .unwrap();
        let connections = 1 + drain_connections(listener);
        assert_eq!(
            connections, 1,
            "extra connections after the completed command"
        );
        if let Some(owner) = owner {
            owner.shutdown().await.unwrap();
        }
    }
    // A bound, non-listening TCP port can time out on macOS rather than
    // refuse. Own a listening endpoint and reset the catalog request instead.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let reset = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut line = [0; b"GET /v1/models HTTP/1.1\r\n".len()];
        stream.read_exact(&mut line).await.unwrap();
        assert_eq!(&line, b"GET /v1/models HTTP/1.1\r\n");
        stream.set_zero_linger().unwrap();
    };
    std::fs::write(&path, configuration(&format!("http://{address}/v1"), false)).unwrap();
    let home = root.path().to_path_buf();
    let check = tokio::task::spawn_blocking(move || {
        run(command(&home)
            .arg("--config")
            .arg(path)
            .args(["config", "check"]))
    });
    let (report, ()) =
        crate::test_watchdog::watchdog("catalog reset", async { tokio::join!(check, reset) })
            .await
            .unwrap();
    let (ok, value, text) = report.unwrap();
    assert!(
        !ok && value["error"]["details"]["failure_kind"] == "transport",
        "{text}"
    );
}

#[test]
fn setup_report_is_pure_and_shipped_template_does_not_select_a_connection() {
    use shellboy::{config::Config, config_setup};
    assert!(Config::default().indexing.auto_history);
    assert!(
        !Config::parse("[indexing]\nauto_history=false")
            .unwrap()
            .indexing
            .auto_history
    );
    assert!(Config::parse("[indexing]\nauto_history='off'").is_err());
    let config = Config::parse(MINIMAL).unwrap();
    let full = Config::parse(TEMPLATE).unwrap();
    assert_eq!(full.ui.language, shellboy::shared::startup::UiLanguage::En);
    assert!(full.connections.is_empty());
    assert!(full.default_connection.is_none());
    let missing = report(
        &config,
        Some("proxy"),
        config.default_model.as_deref(),
        |_| false,
    );
    assert_eq!(missing.credential_env.as_deref(), Some("SHELLBOY_API_KEY"));
    assert_eq!(missing.credential_set, Some(false));
    assert!(
        missing
            .render(UiLanguage::Ja, Some(MINIMAL))
            .contains("SHELLBOY_API_KEY")
    );
    assert!(
        missing
            .missing
            .iter()
            .any(|fact| fact.starts_with("base_url"))
    );
    assert!(missing.missing.iter().any(|fact| fact.starts_with("model")));
    let mut configured = config.clone();
    configured.default_model = Some("fixture-model".into());
    configured.connections.get_mut("proxy").unwrap().base_url = "http://127.0.0.1:1/v1".into();
    let ready = report(
        &configured,
        Some("proxy"),
        configured.default_model.as_deref(),
        |_| true,
    );
    assert!(ready.missing.is_empty());
    let mut no_auth = configured.clone();
    no_auth.connections.get_mut("proxy").unwrap().api_key_env = None;
    assert!(
        report(&no_auth, Some("proxy"), Some("local-model"), |_| false)
            .missing
            .is_empty()
    );
    assert!(config_setup::PRECEDENCE.contains("SHELLBOY_DATA_DIR"));
    assert!(Config::parse("source='not a TOML option'").is_err());
}

#[cfg(unix)]
#[test]
fn init_never_follows_existing_or_dangling_symlinks() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("absent");
    let path = root.path().join("config.toml");
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let (ok, value, _) = run(command(root.path())
        .arg("--config")
        .arg(&path)
        .args(["config", "init"]));
    assert!(ok && value["result"]["created"] == false);
    assert!(!target.exists());
}

#[tokio::test]
async fn first_send_failure_has_source_and_missing_details_and_localized_next_actions() {
    use shellboy::{
        config::{Config, ConfigSource},
        control::db::Store,
        protocol::ThreadCreateArgs,
        shared::startup::UiLanguage,
        storage::DbWorker,
    };
    use std::sync::Arc;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("selected/config.toml");
    let mut config = Config {
        source: Some(ConfigSource {
            path: path.clone(),
            present: false,
            content_hash: None,
        }),
        ..Config::default()
    };
    config.ui.language = UiLanguage::Ja;
    let db = DbWorker::open_with_manual_quiet(root.path().join("fixture.db"))
        .await
        .unwrap();
    let store = Store::new(db, Arc::new(config), root.path().into(), "fixture".into());
    let args = ThreadCreateArgs {
        agents: None,
        connection: None,
        cwd: None,
        model: None,
        effort: None,
        parent_thread_id: None,
    };
    let error = store
        .send_new_thread(
            format!("fixture.0:{}", uuid::Uuid::new_v4()),
            args,
            "test only".into(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.details.as_ref().unwrap()["setup"]["config_path"],
        path.to_str().unwrap()
    );
    let notice = shellboy::config_setup::tui_error(&error);
    for required in [
        "接続が未設定",
        "モデルが未設定",
        path.to_str().unwrap(),
        "config init",
        "config check",
    ] {
        assert!(notice.contains(required), "{notice}");
    }
    store.database.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_key_recovery_has_setup_details_and_never_opens_an_http_connection() {
    use shellboy::{app::DataOwner, control::Control, protocol::*};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let key_name = format!("SHELLBOY_SETUP_ABSENT_{}", uuid::Uuid::new_v4().simple());
    let mut config_text = configuration(&format!("http://{address}/v1"), true)
        .replace("SHELLBOY_SETUP_TEST_KEY", &key_name);
    config_text.push_str(
        r#"
[ui]
language = 'ja'
"#,
    );
    std::fs::write(&path, config_text).unwrap();
    let owner = DataOwner::start(
        Some(path.clone()),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.start().await.unwrap();
    let request = |command| {
        Request::new(
            format!(
                "{}:{}",
                owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            command,
        )
    };
    let reply = control
        .request(request(Command::ThreadCreate(ThreadCreateArgs {
            agents: None,
            connection: None,
            cwd: None,
            model: None,
            effort: None,
            parent_thread_id: None,
        })))
        .await;
    assert!(reply.ok, "{reply:?}");
    let thread = reply.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut changes = control.subscribe();
    let sent = control
        .request(request(Command::MessageSend(MessageSendArgs {
            max_model_requests: None,
            resume_recovery: false,

            human: false,
            sender_label: None,
            deliver: Deliver::Next,
            thread_id: Some(thread.clone()),
            text: "fixture only".into(),
        })))
        .await;
    assert!(sent.ok, "{sent:?}");
    let reason = crate::test_watchdog::watchdog("tests/config_setup.rs: missing_key_recovery_has_setup_details_and_never_opens_an_http_connection", async {
        loop {
            let reply = control
                .request(request(Command::ThreadGet(shellboy::protocol::ThreadGetArgs { include_execution: false,
                    thread_id: Some(thread.clone()), display: false, })))
                .await;
            let value = reply.result.unwrap();
            if let Some(reason) = value["recovery_reason"].as_str() {
                break serde_json::from_str::<ApiError>(reason).unwrap();
            }
            match changes.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("state notification closed: {error}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        reason.details.as_ref().unwrap()["setup"]["config_path"],
        path.to_str().unwrap()
    );
    assert!(reason.message.contains(&key_name));
    let hint = reason.hint.as_deref().unwrap();
    assert!(hint.contains("credentials set") && hint.contains("started"));
    let next = hint
        .split_once("run ")
        .unwrap()
        .1
        .split_once(", then")
        .unwrap()
        .0;
    let shutdown = shellboy::cli::Cli::try_parse_from(launch_arguments(next)).unwrap();
    assert_eq!(shutdown.data_dir.unwrap(), root.path().join("data"));
    assert!(matches!(
        shutdown.command,
        Some(shellboy::cli::CliCommand::Shutdown)
    ));
    let notice = shellboy::config_setup::tui_error(&reason);
    assert!(
        notice.contains(&key_name) && notice.contains("起動時") && notice.contains("shutdown"),
        "{notice}"
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let listener = listener.into_std().unwrap();
    let connections = drain_connections(listener);
    assert_eq!(connections, 0, "connections after all owned work ended");
}

#[cfg(unix)]
#[test]
fn non_unicode_setup_paths_return_json_before_io_and_diagnostics_cannot_panic() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let root = tempfile::tempdir().unwrap();
    let invalid = root.path().join(OsStr::from_bytes(b"bad-\xff.toml"));
    let (ok, value, _) = run(command(root.path())
        .arg("--config")
        .arg(&invalid)
        .args(["config", "init"]));
    assert!(!ok && value["error"]["code"] == "invalid_argument");
    assert!(!invalid.exists());
    let file = root.path().join("config.toml");
    std::fs::write(&file, "").unwrap();
    let (ok, value, _) = run(command(root.path())
        .arg("--config")
        .arg(&file)
        .arg("--data-dir")
        .arg(&invalid)
        .args(["config", "check"]));
    assert!(!ok && value["error"]["details"]["setup"]["data_dir"].is_string());
    assert!(!invalid.exists());
}

#[test]
fn config_check_rejects_invalid_summary_limit_before_any_catalog_request() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("config.toml");
    std::fs::write(
        &path,
        format!(
            "{}\n[compaction]\nsummary_max_chars=0\n",
            configuration("http://127.0.0.1:1/v1", false)
        ),
    )
    .unwrap();
    let (ok, value, _) = run(command(root.path())
        .arg("--config")
        .arg(path)
        .args(["config", "check"]));
    assert!(!ok);
    assert_eq!(value["error"]["code"], "config_invalid");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("compaction")
    );
}

#[test]
fn clean_redraw_config_check_rejects_non_boolean_before_network() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("fixture.toml");
    std::fs::write(&path, "[ui]\nclean_redraw='true'\n").unwrap();
    let (ok, _, text) = run(command(root.path())
        .arg("--config")
        .arg(&path)
        .args(["config", "check"]));
    assert!(!ok && text.contains("clean_redraw"), "{text}");
    assert!(!root.path().join("xdg-data").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shipped_connection_blocks_pass_config_check() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let mut names = Vec::new();
    for block in TEMPLATE.split("\n\n") {
        let lines: Vec<_> = block
            .lines()
            .filter_map(|line| line.strip_prefix("# "))
            .filter(|line| line.starts_with('[') || line.contains(" = "))
            .collect();
        let Some(name) = lines
            .iter()
            .find_map(|line| line.strip_prefix("[connections.")?.strip_suffix(']'))
        else {
            continue;
        };
        names.push(name);
        let raw = lines.join("\n");
        let parsed = shellboy::config::Config::parse(&raw).unwrap();
        let connection = &parsed.connections[name];
        let path = root.path().join("block.toml");
        let mut candidate = raw.replace("REPLACE_WITH_MODEL_ID", "fixture-model");
        let server = if connection.agent.is_none() {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            candidate = candidate.replace(
                &connection.base_url,
                &format!("http://{}/v1", listener.local_addr().unwrap()),
            );
            Some(tokio::spawn(async move {
                let (mut stream, _) =
                    crate::test_watchdog::watchdog("template catalog request", listener.accept())
                        .await
                        .unwrap()
                        .unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 16 * 1024);
                    request.push(stream.read_u8().await.unwrap());
                }
                assert!(request.starts_with(b"GET /v1/models HTTP/1.1\r\n"));
                let body = r#"{"data":[{"id":"fixture-model"}]}"#;
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }))
        } else {
            None
        };
        std::fs::write(&path, candidate).unwrap();
        let home = root.path().to_owned();
        let key = connection.api_key_env.clone();
        let (ok, response, text) = tokio::task::spawn_blocking(move || {
            let mut cmd = command(&home);
            if let Some(key) = key {
                cmd.env(key, "fixture-key");
            }
            run(cmd.arg("--config").arg(path).args(["config", "check"]))
        })
        .await
        .unwrap();
        assert!(ok, "{name}: {text}");
        assert_eq!(response["result"]["connection"], name);
        if let Some(server) = server {
            server.await.unwrap();
        }
    }
    assert_eq!(
        names,
        [
            "openai",
            "anthropic",
            "openrouter",
            "ollama",
            "lmstudio",
            "agent"
        ]
    );
}
