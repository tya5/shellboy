use serde_json::Value;
use shellboy::{app::DataOwner, control::Control, ipc::LocalServer, protocol::PROTOCOL_VERSION};
use std::process::Command;

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_owner_selection_overrides_inherited_route() {
    use shellboy::{app::Endpoint, protocol::Response};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let first = DataOwner::start(
        Some(config.clone()),
        Some(root.path().join("first")),
        root.path().into(),
    )
    .await
    .unwrap();
    let second = DataOwner::start(
        Some(config),
        Some(root.path().join("second")),
        root.path().into(),
    )
    .await
    .unwrap();
    let selected_config = root.path().join("second.toml");
    std::fs::write(&selected_config, "data_dir = 'second'\n").unwrap();
    let missing_config = root.path().join("missing.toml");
    let list = &["thread", "list"][..];
    for (data, config, stale, hide_endpoint, expected, args) in [
        (None, None, false, true, "first", list),
        (None, None, true, true, "stale", list),
        (
            Some(&first.loaded.data_dir),
            None,
            false,
            true,
            "no published endpoint",
            list,
        ),
        (
            Some(&first.loaded.data_dir),
            None,
            true,
            false,
            "first",
            list,
        ),
        (
            Some(&second.loaded.data_dir),
            None,
            false,
            false,
            "second",
            list,
        ),
        (None, Some(&selected_config), false, false, "second", list),
        (
            Some(&first.loaded.data_dir),
            Some(&selected_config),
            false,
            false,
            "first",
            list,
        ),
        (
            None,
            Some(&selected_config),
            false,
            false,
            "second",
            &["docs", "list"],
        ),
        (
            None,
            Some(&selected_config),
            false,
            false,
            "second",
            &["docs", "index", "--all", "--dry-run"],
        ),
        (
            None,
            Some(&missing_config),
            false,
            false,
            "bundled",
            &["docs", "list", "--source", "shellboy"],
        ),
    ] {
        let (send, a) = tokio::sync::mpsc::channel(4);
        let first_server = LocalServer::bind(&first, send).await.unwrap();
        let (send, b) = tokio::sync::mpsc::channel(4);
        let second_server = LocalServer::bind(&second, send).await.unwrap();
        let endpoint: Endpoint = serde_json::from_slice(
            &std::fs::read(first.loaded.data_dir.join("endpoint.json")).unwrap(),
        )
        .unwrap();
        if hide_endpoint {
            std::fs::remove_file(first.loaded.data_dir.join("endpoint.json")).unwrap();
        }
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
        if let Some(data) = data {
            child.arg("--data-dir").arg(data);
        }
        if let Some(config) = config {
            child.arg("--config").arg(config);
        }
        child
            .args(args)
            .current_dir(root.path())
            .kill_on_drop(true)
            .env_remove("SHELLBOY_ORIGIN_TOKEN")
            .env("SHELLBOY_DATA_DIR", &first.loaded.data_dir)
            .env("SHELLBOY_SOCKET", &endpoint.address)
            .env(
                "SHELLBOY_INSTANCE_ID",
                if stale {
                    "wrong-instance"
                } else {
                    &endpoint.instance_id
                },
            );
        let run = async {
            let output = child.output().await.unwrap();
            let (first_done, second_done) =
                tokio::join!(first_server.shutdown(), second_server.shutdown());
            first_done.unwrap();
            second_done.unwrap();
            output
        };
        let observe =
            async |mut requests: tokio::sync::mpsc::Receiver<shellboy::ipc::Invocation>, owner| {
                // Keep receiving until the listener and all connection tasks release their senders.
                let mut received = false;
                while let Some(request) = requests.recv().await {
                    assert_eq!(owner, expected, "unexpected dispatch for {args:?}");
                    received = true;
                    let result = if args[0] == "docs" {
                        assert_eq!(request.request.command.name(), "docs.source.list");
                        serde_json::json!({"items":[]})
                    } else {
                        serde_json::json!({"owner":owner})
                    };
                    request
                        .reply
                        .send(Response::success(request.request.operation_id, result))
                        .unwrap();
                }
                assert_eq!(received, owner == expected, "fixture dispatch for {args:?}");
            };
        let (output, (), ()) =
            crate::test_watchdog::watchdog("owner selection fixture completes", async {
                tokio::join!(run, observe(a, "first"), observe(b, "second"))
            })
            .await
            .expect("owner selection fixture did not complete");
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        match expected {
            "stale" | "no published endpoint" => {
                assert!(!output.status.success(), "{value}");
                let code = if expected == "stale" {
                    "protocol_mismatch"
                } else {
                    "app_not_running"
                };
                assert_eq!(value["error"]["code"], code);
            }
            _ => {
                assert!(output.status.success(), "{value}");
                if args[0] == "thread" {
                    assert_eq!(value["result"]["owner"], expected);
                }
            }
        }
    }
    first.shutdown().await.unwrap();
    second.shutdown().await.unwrap();
}

#[test]
fn chat_owner_resolution_error_uses_stderr_and_input_exit() {
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--config")
        .arg(root.path().join("missing.toml"))
        .arg("chat")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(!output.stderr.is_empty());
}

#[test]
fn exec_owner_resolution_error_keeps_input_outcome() {
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--config")
        .arg(root.path().join("missing.toml"))
        .args(["exec", "--schema", "schema.json", "fixture input"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let diagnostics: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diagnostics["command"], "exec");
    assert_eq!(diagnostics["status"], "input_error");
    assert!(!diagnostics["message"].as_str().unwrap().is_empty());
    assert!(diagnostics.get("error").is_none());
}

#[test]
fn process_help_version_and_errors_use_expected_exit_and_output() {
    let binary = env!("CARGO_BIN_EXE_shellboy");
    for flag in ["--help", "--version"] {
        let output = Command::new(binary).arg(flag).output().unwrap();
        assert!(output.status.success());
        assert!(!output.stdout.is_empty());
        if flag == "--version" {
            let display = String::from_utf8(output.stdout).unwrap();
            let values: Vec<_> = display
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-' && c != '+')
                .collect();
            assert!(values.contains(&env!("CARGO_PKG_VERSION")));
            assert!(
                values
                    .iter()
                    .any(|value| value.parse::<u32>() == Ok(PROTOCOL_VERSION))
            );
        }
    }
    let output = Command::new(binary).arg("does-not-exist").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "invalid_argument");
    assert!(value.get("operation_id").is_none());
    assert_eq!(value["ok"], false);
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(binary)
        .arg("--data-dir")
        .arg(root.path())
        .args(["thread", "list"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "app_not_running");
    assert!(value.get("operation_id").is_none());
    let output = Command::new(binary)
        .arg("--data-dir")
        .arg(root.path())
        .args([
            "--operation-id",
            "known-instance:provided",
            "thread",
            "list",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["operation_id"], "known-instance:provided");
    assert_eq!(value["error"]["code"], "app_not_running");
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[test]
fn cli_contract_discovery_is_local() {
    let root = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(root.path())
            .args(args)
            .output()
            .unwrap()
    };
    let contract = shellboy::cli::CLI_CONTRACT_VERSION;
    let output = run(&["protocol", "cli-contract"]);
    assert!(output.status.success());
    assert_eq!(output.stdout, format!("{contract}\n").as_bytes());
    assert!(output.stderr.is_empty());
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[test]
fn rejected_invocation_keeps_its_diagnostic_family() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("owner");
    let dir = data.to_str().unwrap();
    let prefixes: [&[&str]; 4] = [
        &["--unknown-leading-option", "--data-dir", dir],
        &["--require-cli-contract", "--data-dir", dir],
        &["--data-dir", dir, "--"],
        &[
            "--data-dir",
            dir,
            "--operation-id",
            "exec",
            "--unknown-leading-option",
        ],
    ];
    for prefix in prefixes {
        for (command, code) in [("exec", 2), ("serve", 1), ("thread", 1)] {
            let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .args(prefix)
                .args([command, "status"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(code), "{prefix:?} {command}");
            let (body, unused) = if command == "thread" {
                (output.stdout, output.stderr)
            } else {
                (output.stderr, output.stdout)
            };
            assert!(unused.is_empty(), "{prefix:?} {command}");
            let diagnostics: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(diagnostics["error"]["code"], "invalid_argument");
            if command == "exec" {
                assert_eq!(diagnostics["status"], "input_error");
            } else {
                assert_eq!(diagnostics["ok"], false);
            }
            assert!(!data.exists());
        }
    }
}

#[test]
fn noninteractive_cli_without_subcommand_reports_no_arguments() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["error"]["code"], "invalid_state");
    let message = response["error"]["message"].as_str().unwrap();
    assert!(message.contains("No subcommand was given"), "{message}");
    assert!(message.ends_with("Arguments received: none"), "{message}");
}

async fn cli(directory: &std::path::Path, args: &[&str]) -> (bool, Value) {
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--data-dir")
        .arg(directory)
        .args(args)
        .output()
        .await
        .unwrap();
    (
        output.status.success(),
        serde_json::from_slice(&output.stdout).unwrap(),
    )
}

const CLI_OWNER_CONFIG: &str = "default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[connections.fixture]\nbase_url=\"http://127.0.0.1:9/v1\"\n";

#[tokio::test]
async fn cli_contract_guard_refuses_before_thread_creation() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, CLI_OWNER_CONFIG).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));
    let directory = &owner.loaded.data_dir;
    let contract = shellboy::cli::CLI_CONTRACT_VERSION;
    let other = contract.wrapping_add(1);
    let (ok, malformed) = cli(
        directory,
        &["--require-cli-contract", "unknown", "thread", "create"],
    )
    .await;
    assert!(!ok);
    assert_eq!(malformed["error"]["code"], "invalid_argument");
    let (ok, refused) = cli(
        directory,
        &[
            "--require-cli-contract",
            &other.to_string(),
            "thread",
            "create",
        ],
    )
    .await;
    assert!(!ok);
    assert_eq!(refused["ok"], false);
    assert!(refused.get("operation_id").is_none());
    assert_eq!(refused["error"]["code"], "invalid_argument");
    assert_eq!(refused["error"]["details"]["required_cli_contract"], other);
    assert_eq!(
        refused["error"]["details"]["current_cli_contract"],
        contract
    );
    assert_eq!(
        refused["error"]["details"]["request_may_have_been_applied"],
        false
    );
    let (ok, empty) = cli(directory, &["thread", "list"]).await;
    assert!(ok, "{empty}");
    assert_eq!(empty["result"]["items"], serde_json::json!([]));
    let (ok, created) = cli(
        directory,
        &[
            "thread",
            "create",
            "--require-cli-contract",
            &contract.to_string(),
        ],
    )
    .await;
    assert!(ok, "{created}");
    assert!(created["result"]["thread_id"].is_string());
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn actual_cli_connects_to_owner_and_durable_retransmission_does_not_create_twice() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, CLI_OWNER_CONFIG).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));
    let operation = format!("{}:cli-fixture", owner.operation_epoch.current());
    let (ok, first) = cli(
        &owner.loaded.data_dir,
        &["--operation-id", &operation, "thread", "create"],
    )
    .await;
    assert!(ok, "{first}");
    let (ok, repeat) = cli(
        &owner.loaded.data_dir,
        &["--operation-id", &operation, "thread", "create"],
    )
    .await;
    assert!(ok);
    assert_eq!(first, repeat);
    let (ok, conflict) = cli(
        &owner.loaded.data_dir,
        &[
            "--operation-id",
            &operation,
            "thread",
            "create",
            "--model",
            "changed",
        ],
    )
    .await;
    assert!(!ok);
    assert_eq!(conflict["error"]["code"], "operation_conflict");
    let (ok, list) = cli(&owner.loaded.data_dir, &["thread", "list"]).await;
    assert!(ok);
    assert_eq!(list["result"]["items"].as_array().unwrap().len(), 1);
    let thread = first["result"]["thread_id"].as_str().unwrap();
    let (ok, accepted) = cli(
        &owner.loaded.data_dir,
        &[
            "message",
            "send",
            "--thread",
            thread,
            "--text",
            "persisted despite missing model connection",
        ],
    )
    .await;
    assert!(ok, "{accepted}");
    assert_eq!(accepted["result"]["delivery_status"], "accepted");
    let message = accepted["result"]["message_id"].as_str().unwrap();
    let (ok, saved) = cli(
        &owner.loaded.data_dir,
        &["message", "get", "--message", message],
    )
    .await;
    assert!(ok, "{saved}");
    assert_eq!(saved["result"]["message_id"], message);
    // Cost inspection must also work before an embedding profile exists. The
    // real CLI/RPC path returns finite counts, without authorizing paid work.
    async fn index_state(control: &Control) -> (i64, i64, i64) {
        control
            .store
            .database
            .call(|db| {
                Ok((
                    db.query_row("SELECT COUNT(*) FROM embedding_job", [], |row| row.get(0))?,
                    db.query_row("SELECT COUNT(*) FROM index_space", [], |row| row.get(0))?,
                    db.query_row(
                        "SELECT COUNT(*) FROM app_meta WHERE key LIKE 'index.%'",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .await
            .unwrap()
    }
    // The runnable driver independently records index context. Observe that
    // saved boundary before measuring preview's non-mutation contract.
    let mut changes = control.subscribe();
    let observed_key = format!("index.observed.{thread}");
    crate::test_watchdog::watchdog(
        "driver index context saved before preview baseline",
        async {
            loop {
                let key = observed_key.clone();
                let saved = control
                    .store
                    .database
                    .call(move |db| {
                        db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)",
                            [key],
                            |row| row.get::<_, bool>(0),
                        )
                        .map_err(Into::into)
                    })
                    .await
                    .unwrap();
                if saved {
                    break;
                }
                changes.recv().await.unwrap();
            }
        },
    )
    .await
    .unwrap();
    let index_before = index_state(&control).await;
    assert_eq!(index_before, (0, 0, 1));
    let preview_operation = format!("{}:cost-preview", owner.operation_epoch.current());
    let preview_args = [
        "--operation-id",
        &preview_operation,
        "index",
        "preview",
        "--source",
        message,
    ];
    let (ok, preview) = cli(&owner.loaded.data_dir, &preview_args).await;
    assert!(ok, "{preview}");
    assert_eq!(preview["result"]["sources"], 1);
    assert!(preview["result"]["characters"].as_u64().unwrap() > 0);
    assert!(preview["result"]["segments"].as_u64().unwrap() > 0);
    let (ok, preview_replay) = cli(&owner.loaded.data_dir, &preview_args).await;
    assert!(ok, "{preview_replay}");
    assert_eq!(preview_replay, preview);
    assert_eq!(index_state(&control).await, index_before);
    // Saturate only a temporary owner's receipt budget. The real CLI must still
    // resolve the receipt-free observation path. Pressure may expire saved
    // terminal outcomes, but retransmission must never create the Thread again.
    let instance = owner.instance_id.clone();
    control.store.database.call(move |db| {
        db.execute("INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,created_at,reserved_bytes) VALUES(?1,?2,'null','fixture','pending','2026-10-25',268435456)", rusqlite::params![format!("{instance}:saturated-fixture"),instance])?;
        Ok(())
    }).await.unwrap();
    let (ok, refused) = cli(&owner.loaded.data_dir, &["thread", "create"]).await;
    assert!(!ok);
    assert_eq!(refused["error"]["code"], "storage_limit");
    let (ok, lookup) = cli(
        &owner.loaded.data_dir,
        &["operation", "get", "--operation", &operation],
    )
    .await;
    assert!(ok, "{lookup}");
    assert_eq!(lookup["result"]["state"], "completed");
    assert_eq!(lookup["result"]["result_expired"], true);
    assert_eq!(lookup["result"]["replay_policy"], "operation_expired");
    assert_eq!(
        lookup["result"]["outcome"]["error"]["code"],
        "operation_expired"
    );
    let (ok, canonical) = cli(
        &owner.loaded.data_dir,
        &["operation", "get", "--operation", &operation],
    )
    .await;
    assert!(ok, "{canonical}");
    assert_eq!(lookup["result"], canonical["result"]);
    let (ok, status) = cli(&owner.loaded.data_dir, &["status"]).await;
    assert!(ok, "{status}");
    assert_eq!(
        status["result"]["receipt_budget"]["full_result_admission_blocked"],
        true
    );
    let (ok, replay) = cli(
        &owner.loaded.data_dir,
        &["--operation-id", &operation, "thread", "create"],
    )
    .await;
    assert!(!ok, "{replay}");
    assert_eq!(replay["error"]["code"], "operation_expired");
    let (ok, list) = cli(&owner.loaded.data_dir, &["thread", "list"]).await;
    assert!(ok, "{list}");
    assert_eq!(list["result"]["items"].as_array().unwrap().len(), 1);
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
}

#[test]
fn parser_errors_identify_known_arguments_without_echoing_rejected_values() {
    let binary = env!("CARGO_BIN_EXE_shellboy");
    for (args, kind, argument) in [
        (
            vec!["history", "list", "--limit", "PRIVATE_REJECTED_VALUE"],
            "ValueValidation",
            Some("--limit"),
        ),
        (
            vec!["shell", "get"],
            "MissingRequiredArgument",
            Some("--execution"),
        ),
        (
            vec!["PRIVATE_REJECTED_SUBCOMMAND"],
            "InvalidSubcommand",
            None,
        ),
    ] {
        let output = Command::new(binary).args(args).output().unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(!text.contains("PRIVATE_REJECTED"), "{text}");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["error"]["code"], "invalid_argument");
        assert_eq!(value["error"]["details"]["parser_kind"], kind, "{value}");
        assert!(value.get("operation_id").is_none());
        assert!(value["error"]["details"].get("next_operation").is_none());
        assert!(
            value["error"]["hint"].as_str().unwrap().contains("Usage:"),
            "{value}"
        );
        if let Some(argument) = argument {
            assert!(
                value["error"]["details"]["arguments"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == argument),
                "{value}"
            );
        }
        assert!(value.get("operation_id").is_none());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_message_get_reports_exact_named_recipient_with_reply_state() {
    use serde_json::json;
    use shellboy::protocol::{Command, Deliver, MessageAskArgs, Origin, Request};
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));

    async fn cli(owner: &DataOwner, args: &[&str]) -> Value {
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(&owner.loaded.data_dir)
            .args(args)
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let mut response: Value = serde_json::from_slice(&output.stdout).unwrap();
        response["result"].take()
    }

    let thread = cli(&owner, &["thread", "create"]).await;
    let thread_id = thread["thread_id"].as_str().unwrap();
    // Admit through the real Store with a synthetic model origin. Only the
    // observation is under test; no model request or live shell is needed.
    let origin = Origin {
        instance_id: owner.instance_id.clone(),
        thread_id: thread_id.into(),
        run_id: "fixture-run".into(),
        turn_id: "fixture-turn".into(),
        execution_id: "fixture-shell".into(),
        token: "synthetic".into(),
    };
    let mut ids = Vec::new();
    for to in [Some("bridge-bob"), None, Some("still-pending")] {
        let name = to.unwrap_or("human");
        let accepted = control
            .store
            .execute(
                Request::new(
                    format!(
                        "{}:{}",
                        owner.operation_epoch.current(),
                        uuid::Uuid::new_v4()
                    ),
                    Command::MessageAsk(MessageAskArgs {
                        answer_schema: None,
                        thread_id: None,
                        to: to.map(str::to_owned),
                        text: "synthetic named ask".into(),
                        deliver: Deliver::Next,
                        human: false,
                        sender_label: None,
                    }),
                ),
                Some(origin.clone()),
            )
            .await
            .unwrap()
            .result;
        let id = accepted["message_id"].as_str().unwrap();
        let detail = cli(&owner, &["message", "get", "--message", id]).await;
        assert_eq!(detail["message_id"], id);
        assert_eq!(detail["named_recipient"], name);
        assert_eq!(detail["reply"]["state"], "pending");
        ids.push(id.to_owned());
    }
    let [ref replied, ref ignored, ref pending] = ids[..] else {
        unreachable!();
    };
    let reply = cli(
        &owner,
        &[
            "message",
            "reply",
            "--message",
            replied,
            "--text",
            "Synthetic answer",
        ],
    )
    .await;
    cli(&owner, &["message", "ignore", "--message", ignored]).await;

    let reply_condition = |id: &str| json!({"type":"reply_received", "message_id":id});
    let batch = json!([
        reply_condition(pending),
        reply_condition(ignored),
        reply_condition(replied)
    ]);
    let mut wait = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--data-dir")
        .arg(&owner.loaded.data_dir)
        .args(["wait", "--conditions-stdin", "--timeout-ms", "0"])
        .env_remove("SHELLBOY_SOCKET")
        .env_remove("SHELLBOY_INSTANCE")
        .env_remove("SHELLBOY_ORIGIN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = wait.stdin.take().unwrap();
    stdin
        .write_all(&serde_json::to_vec(&batch).unwrap())
        .await
        .unwrap();
    drop(stdin);
    let output = wait.wait_with_output().await.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    let result = &response["result"];
    assert_eq!(result["status"], "satisfied");
    let matched = result["matched"].as_array().unwrap();
    assert_eq!(matched.len(), 2);
    let matched_ids: std::collections::BTreeSet<_> = matched
        .iter()
        .map(|condition| {
            assert_eq!(condition["type"], "reply_received");
            condition["message_id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(matched_ids, [ignored.as_str(), replied.as_str()].into());

    let mut by_id = std::collections::BTreeMap::new();
    for condition in result["snapshot"]["conditions"].as_array().unwrap() {
        let id = condition["message_id"].as_str().unwrap();
        assert!(
            by_id.insert(id, condition).is_none(),
            "duplicate Ask ID {id}"
        );
    }
    assert_eq!(by_id.len(), 3);
    assert_eq!(by_id[pending.as_str()]["state"], "pending");
    assert_eq!(by_id[ignored.as_str()]["state"], "ignored");
    assert_eq!(by_id[replied.as_str()]["state"], "replied");
    assert!(reply["message_id"].is_string());
    assert_eq!(
        by_id[replied.as_str()]["reply_node_id"],
        reply["message_id"]
    );

    let directed = cli(
        &owner,
        &[
            "message",
            "ask",
            "--thread",
            thread_id,
            "--text",
            "Thread request",
        ],
    )
    .await;
    let directed_id = directed["message_id"].as_str().unwrap();
    let detail = cli(&owner, &["message", "get", "--message", directed_id]).await;
    assert_eq!(detail["message_id"], directed_id);
    assert!(detail.get("named_recipient").is_none());

    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cross_data_directory_sender_label_survives_but_model_origin_is_stripped() {
    cross_data_directory_sender_label("send").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_ask_records_the_sender_label_and_opens_a_reply_duty() {
    cross_data_directory_sender_label("ask").await;
}

async fn cross_data_directory_sender_label(verb: &str) {
    use shellboy::protocol::*;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("receiving")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let created = control
        .store
        .execute(
            Request::new(
                format!("{}:create", owner.operation_epoch.current()),
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    model: None,
                    cwd: None,
                    effort: None,
                    parent_thread_id: None,
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    let thread = created["thread_id"].as_str().unwrap().to_owned();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let store = control.store.clone();
    let responder = tokio::spawn(async move {
        let invocation = receive.recv().await.unwrap();
        assert!(
            invocation.request.origin.is_none(),
            "cross-owner credentials must be removed by CLI"
        );
        let id = invocation.request.operation_id.clone();
        let result = store
            .execute(invocation.request, None)
            .await
            .unwrap()
            .result;
        invocation
            .reply
            .send(Response::success(id, result.clone()))
            .unwrap();
        result
    });
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--data-dir")
        .arg(&owner.loaded.data_dir)
        .args([
            "message",
            verb,
            "--thread",
            &thread,
            "--sender-label",
            "other owner: leader",
            "--text",
            "synthetic cross-owner input",
        ])
        .env("SHELLBOY_DATA_DIR", root.path().join("sending"))
        .env("SHELLBOY_INSTANCE_ID", "other-instance")
        .env("SHELLBOY_THREAD_ID", "other-thread")
        .env("SHELLBOY_RUN_ID", "other-run")
        .env("SHELLBOY_TURN_ID", "other-turn")
        .env("SHELLBOY_EXECUTION_ID", "other-shell")
        .env("SHELLBOY_ORIGIN_TOKEN", "PRIVATE_CROSS_OWNER_TOKEN")
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let accepted = responder.await.unwrap();
    assert_eq!(
        accepted["expect_reply"].as_bool().unwrap_or(false),
        verb == "ask"
    );
    let detail = control
        .store
        .execute(
            Request::new(
                "observe-cross-owner",
                Command::MessageGet(MessageTarget {
                    source_thread_id: None,
                    message_id: accepted["message_id"].as_str().unwrap().into(),
                }),
            ),
            None,
        )
        .await
        .unwrap()
        .result;
    assert_eq!(
        detail["sender"],
        serde_json::json!({"kind":"external_cli","label":"other owner: leader"})
    );
    assert!(!detail.to_string().contains("PRIVATE_CROSS_OWNER_TOKEN"));
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn headless_startup_errors_stay_on_stderr_without_opening_an_inherited_owner() {
    crate::test_watchdog::watchdog("headless startup error subprocesses", async {
        let root = tempfile::tempdir().unwrap();
        for args in [
            vec!["serve"],
            vec!["serve", "--data-dir="],
            vec!["serve", "--unknown-headless-option"],
        ] {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .args(args)
                .current_dir(root.path())
                .env("SHELLBOY_DATA_DIR", root.path().join("inherited"))
                .output()
                .await
                .unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert_eq!(text.lines().count(), 1, "{text}");
            let error: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(error["error"]["code"], "invalid_argument");
            assert!(!root.path().join("inherited").exists());
            assert!(!root.path().join("child").exists());
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn headless_ready_accepts_cli_after_stdin_eof_and_rejects_duplicate_owner() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    crate::test_watchdog::watchdog("headless ready, EOF and lock subprocesses", async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root.path().join("child");
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args([
                "--operation-id",
                "ignored",
                "serve",
                "--data-dir",
                "child",
                "--config",
            ])
            .arg(&config)
            .current_dir(root.path())
            .env("SHELLBOY_DATA_DIR", root.path().join("parent"))
            .env("SHELLBOY_SOCKET", "/not-the-child-owner.socket")
            .env("SHELLBOY_INSTANCE_ID", "parent-instance")
            .env("SHELLBOY_THREAD_ID", "parent-thread")
            .env("SHELLBOY_RUN_ID", "parent-run")
            .env("SHELLBOY_TURN_ID", "parent-turn")
            .env("SHELLBOY_EXECUTION_ID", "parent-execution")
            .env("SHELLBOY_ORIGIN_TOKEN", "parent-token")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let mut starting_line = String::new();
        assert!(stdout.read_line(&mut starting_line).await.unwrap() > 0);
        let starting: Value = serde_json::from_str(&starting_line).unwrap();
        let mut ready_line = String::new();
        assert!(stdout.read_line(&mut ready_line).await.unwrap() > 0);
        let ready: Value = serde_json::from_str(&ready_line).unwrap();
        assert_eq!(ready["event"], "ready");
        assert_eq!(ready["state"], "ready");
        let reported_data = std::path::Path::new(ready["data_dir"].as_str().unwrap());
        assert!(
            reported_data.is_absolute(),
            "readiness must name an absolute directory"
        );
        assert_eq!(
            reported_data.canonicalize().unwrap(),
            data.canonicalize().unwrap(),
            "readiness must identify the actual child directory, not its parent"
        );
        assert_ne!(ready["instance_id"], "parent-instance");
        assert_eq!(starting["event"], "starting");
        assert_eq!(starting["protocol_version"], ready["protocol_version"]);
        assert_eq!(starting["instance_id"], ready["instance_id"]);
        assert_eq!(starting["data_dir"], ready["data_dir"]);
        let record = shellboy::app::startup_stage::read_progress(&data)
            .await
            .unwrap();
        assert_eq!(starting["instance_id"], record.instance_id.to_string());
        assert_eq!(
            ready["protocol_version"],
            shellboy::protocol::PROTOCOL_VERSION
        );
        let profile = shellboy::config::Config::load_with_overrides(
            Some(&config),
            Some(&data),
            root.path(),
            &shellboy::config::PathEnvironment::current(),
        )
        .unwrap();
        for _ in 0..2 {
            let attached = shellboy::serve::attach_or_start(
                &profile,
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(attached.instance_id, ready["instance_id"].as_str().unwrap());
        }
        for _ in 0..2 {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .arg("--data-dir")
                .arg(&data)
                .args(["thread", "list"])
                .env_remove("SHELLBOY_DATA_DIR")
                .output()
                .await
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["ok"], true);
            assert!(
                child.try_wait().unwrap().is_none(),
                "EOF must not stop owner"
            );
        }
        let duplicate = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"])
            .arg(&data)
            .arg("--config")
            .arg(&config)
            .output()
            .await
            .unwrap();
        assert!(!duplicate.status.success());
        assert!(duplicate.stdout.is_empty());
        let refusal: Value = serde_json::from_slice(&duplicate.stderr).unwrap();
        assert_eq!(refusal["error"]["details"]["reason"], "owner_lock_held");
        let pid = child.id().unwrap();
        let command = std::path::Path::new(env!("CARGO_BIN_EXE_shellboy"))
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        let recorded = &refusal["error"]["details"]["last_recorded_owner"];
        assert_eq!(recorded["pid"], pid);
        assert_eq!(recorded["command"], format!("{command} serve"));
        assert_eq!(recorded["core_version"], env!("CARGO_PKG_VERSION"));
        assert!(
            recorded["started_at"]
                .as_str()
                .is_some_and(|ts| !ts.is_empty())
        );
        #[cfg(windows)]
        {
            let legacy = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(data.join("owner.lock"))
                .unwrap();
            assert_eq!(
                fs2::FileExt::try_lock_exclusive(&legacy)
                    .unwrap_err()
                    .raw_os_error(),
                fs2::lock_contended_error().raw_os_error()
            );
        }
        let empty_data = root.path().join("empty");
        let _holder = shellboy::app::OwnerLock::acquire(&empty_data).unwrap();
        let empty = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"])
            .arg(&empty_data)
            .arg("--config")
            .arg(&config)
            .output()
            .await
            .unwrap();
        assert!(!empty.status.success());
        let empty: Value = serde_json::from_slice(&empty.stderr).unwrap();
        assert_eq!(empty["error"]["details"]["reason"], "owner_lock_held");
        assert!(
            empty["error"]["details"]
                .get("last_recorded_owner")
                .is_none()
        );
        #[cfg(windows)]
        {
            drop(_holder);
            let legacy = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(empty_data.join("owner.lock"))
                .unwrap();
            fs2::FileExt::try_lock_exclusive(&legacy).unwrap();
            let refusal = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .args(["serve", "--data-dir"])
                .arg(&empty_data)
                .arg("--config")
                .arg(&config)
                .output()
                .await
                .unwrap();
            assert!(!refusal.status.success());
            let refusal: Value = serde_json::from_slice(&refusal.stderr).unwrap();
            assert_eq!(refusal["error"]["details"]["reason"], "owner_lock_held");
        }
        let refusal_data =
            std::path::Path::new(refusal["error"]["details"]["data_dir"].as_str().unwrap());
        assert!(refusal_data.is_absolute());
        assert_eq!(
            refusal_data.canonicalize().unwrap(),
            reported_data.canonicalize().unwrap(),
        );
        assert_eq!(
            std::path::Path::new(refusal["error"]["details"]["startup_log"].as_str().unwrap()),
            refusal_data.join("logs/shellboy.log"),
        );
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        // Acquire exclusion without starting a session: the previous observation survives.
        let _successor = shellboy::app::OwnerLock::acquire(&data).unwrap();
        let stale = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"])
            .arg(&data)
            .arg("--config")
            .arg(&config)
            .output()
            .await
            .unwrap();
        assert!(!stale.status.success());
        let stale: Value = serde_json::from_slice(&stale.stderr).unwrap();
        let details = &stale["error"]["details"];
        assert_eq!(details["reason"], "owner_lock_held");
        assert_eq!(&details["last_recorded_owner"], recorded);
        let mut tail = String::new();
        stdout.read_to_string(&mut tail).await.unwrap();
        assert!(tail.is_empty(), "no unsolicited stdout after ready: {tail}");
        let mut errors = String::new();
        stderr.read_to_string(&mut errors).await.unwrap();
        assert!(errors.is_empty(), "{errors}");
        let record = root.path().join("stdout.jsonl");
        std::fs::write(&record, &ready_line).unwrap();
        assert_eq!(std::fs::read_to_string(record).unwrap().lines().count(), 1);
        assert!(!root.path().join("parent").exists());
        let db = rusqlite::Connection::open_with_flags(
            data.join("shellboy.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        for table in ["operation_receipt", "model_attempt"] {
            assert_eq!(
                db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
    })
    .await
    .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn headless_console_break_closes_owner_cleanly() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;
    use windows_sys::Win32::System::{
        Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent},
        Threading::{CREATE_NEW_CONSOLE, CREATE_NEW_PROCESS_GROUP},
    };

    const ISOLATED_CONSOLE: &str = "SHELLBOY_TEST_ISOLATED_CONSOLE";
    let Some(root) = std::env::var_os(ISOLATED_CONSOLE) else {
        let root = tempfile::tempdir().unwrap();
        // The helper and owner share a new console, never the test runner's console.
        let output = crate::test_watchdog::watchdog(
            "Windows console fixture",
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "cli_process::headless_console_break_closes_owner_cleanly",
                ])
                .env(ISOLATED_CONSOLE, root.path())
                .creation_flags(CREATE_NEW_CONSOLE)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            output.status.success(),
            "isolated console fixture failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let data = root.path().join("data");
        assert!(!data.join("endpoint.json").exists());
        let log = data.join("logs/shellboy.log");
        let before = std::fs::read_to_string(&log).unwrap();
        let startup_stages = |log: &str| {
            log.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .filter_map(|record| record["startup_stage"]["stage"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        assert!(
            startup_stages(&before)
                .iter()
                .any(|s| s == "database_quick_check")
        );
        crate::test_watchdog::watchdog("reopen after Ctrl+Break", async {
            let reopened = DataOwner::start(
                Some(root.path().join("config.toml")),
                Some(data),
                root.path().into(),
            )
            .await
            .unwrap();
            reopened.shutdown().await.unwrap();
        })
        .await
        .unwrap();
        let after = std::fs::read_to_string(log).unwrap();
        let stages = startup_stages(after.strip_prefix(&before).unwrap());
        assert!(stages.iter().any(|s| s == "database_validate"));
        assert!(
            !stages.iter().any(|s| s == "database_quick_check"),
            "{stages:?}"
        );
        return;
    };

    crate::test_watchdog::watchdog("Ctrl+Break owner shutdown", async {
        let root = std::path::PathBuf::from(root);
        let data = root.join("data");
        let config = root.join("config.toml");
        std::fs::write(&config, "").unwrap();
        let mut owner = Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"])
            .arg(&data)
            .arg("--config")
            .arg(&config)
            .env_remove(ISOLATED_CONSOLE)
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(owner.stdout.take().unwrap());
        let ready = crate::serve_stdout::wait_for_serve_ready(&mut stdout).await;
        let mut lines = stdout.lines();
        let group = owner.id().unwrap();
        // CREATE_NEW_PROCESS_GROUP makes the owner's PID the group ID.
        assert_ne!(
            unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) },
            0,
            "{}",
            std::io::Error::last_os_error()
        );
        let stopped: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(stopped["event"], "stopped");
        assert_eq!(stopped["state"], "stopped");
        assert_eq!(stopped["ok"], true);
        assert_eq!(stopped["instance_id"], ready["instance_id"]);
        assert!(owner.wait().await.unwrap().success());
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn attach_reports_lock_contention_when_the_selected_owner_never_answers() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let profile = shellboy::config::Config::load_with_overrides(
        Some(&config),
        Some(&root.path().join("data")),
        root.path(),
        &shellboy::config::PathEnvironment::current(),
    )
    .unwrap();
    let _lock = shellboy::app::OwnerLock::acquire(&profile.data_dir).unwrap();
    let error =
        shellboy::serve::attach_or_start(&profile, &tokio_util::sync::CancellationToken::new())
            .await
            .err()
            .expect("the selected lock has no listening owner");
    assert_eq!(error.details.unwrap()["reason"], "owner_lock_held");
}

#[cfg(unix)]
#[tokio::test]
async fn headless_non_utf8_data_directory_is_a_startup_error_not_a_json_panic() {
    use std::os::unix::ffi::OsStringExt;
    crate::test_watchdog::watchdog("headless non-UTF-8 startup", async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root
            .path()
            .join(std::ffi::OsString::from_vec(vec![b'd', 255]));
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"])
            .arg(&data)
            .arg("--config")
            .arg(config)
            .output()
            .await
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        let error: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(error["ok"], false);
        assert!(!data.join("endpoint.json").exists());
        if data.exists() {
            assert!(shellboy::app::OwnerLock::acquire(&data).is_ok());
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn headless_failed_starting_write_does_not_begin_session() {
    crate::test_watchdog::watchdog(
        "headless failed starting output leaves the session untouched",
        async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, "").unwrap();
            let data = root.path().join("child");
            // Invalid stdout handles can silently discard writes; use a real broken pipe.
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .args(["serve", "--data-dir"])
                .arg(&data)
                .arg("--config")
                .arg(config)
                .stdout(std::process::Stdio::from(writer))
                .kill_on_drop(true)
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
                .wait_with_output()
                .await
                .unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
            let text = String::from_utf8(output.stderr).unwrap();
            assert_eq!(text.lines().count(), 1, "{text}");
            let error: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(error["ok"], false);
            assert_eq!(error["error"]["code"], "io_failed");
            assert!(!data.join("endpoint.json").exists());
            assert!(!data.join("startup-progress.json").exists());
            assert!(!data.join("shellboy.db").exists());
            let _lock = shellboy::app::OwnerLock::acquire(&data).unwrap();
        },
    )
    .await
    .unwrap();
}
#[tokio::test]
async fn storage_check_offline_checks_and_refuses_live_owner() {
    let root = tempfile::tempdir().unwrap();
    let db = shellboy::storage::DbWorker::open_with_manual_quiet(root.path().join("shellboy.db"))
        .await
        .unwrap();
    db.shutdown().await.unwrap();
    let run = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(root.path())
            .args(["storage", "check"])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let lock = shellboy::app::OwnerLock::acquire(root.path()).unwrap();
    let output = run();
    assert!(!output.status.success());
    drop(lock);
    let db = rusqlite::Connection::open(root.path().join("shellboy.db")).unwrap();
    db.execute_batch("PRAGMA ignore_check_constraints=ON; INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at) VALUES('bad','fixture','{}','hash','failed','malformed','now'); PRAGMA ignore_check_constraints=OFF;").unwrap();
    drop(db);
    let output = run();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("integrity_check"));
}

#[tokio::test]
async fn storage_vacuum_cli_previews_runs_and_refuses_live_owner() {
    let root = tempfile::tempdir().unwrap();
    let db = shellboy::storage::DbWorker::open_with_manual_quiet(root.path().join("shellboy.db"))
        .await
        .unwrap();
    db.shutdown().await.unwrap();
    let run = |extra: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(root.path())
            .args(["storage", "vacuum"])
            .args(extra)
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.success(), value)
    };
    let (ok, preview) = run(&["--dry-run"]);
    assert!(ok, "{preview}");
    assert_eq!(preview["result"]["dry_run"], true);
    assert_eq!(preview["result"]["sufficient_space"], true);
    let (ok, done) = run(&[]);
    assert!(ok, "{done}");
    assert_eq!(done["result"]["quick_check"], "ok");
    let lock = shellboy::app::OwnerLock::acquire(root.path()).unwrap();
    let (ok, refused) = run(&[]);
    assert!(!ok);
    assert_eq!(refused["error"]["code"], "invalid_state");
    drop(lock);
}

#[test]
fn storage_clear_logs_refuses_lock_and_reports_each_failed_path() {
    use std::path::Path;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    let data_dir = root.path().join("data");
    std::fs::write(&config, "").unwrap();
    let lock = shellboy::app::OwnerLock::acquire(&data_dir).unwrap();
    let logs = data_dir.join("logs");
    let current = logs.join("shellboy.log");
    let rotated = logs.join("shellboy.log.1");
    let invalid = logs.join("shellboy.log.2");
    let unrelated = logs.join("shellboy.log.01");
    std::fs::write(&current, "live").unwrap();
    std::fs::write(&rotated, "old").unwrap();
    std::fs::create_dir(&invalid).unwrap();
    std::fs::write(&unrelated, "unrelated").unwrap();
    let run = |flags: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--config")
            .arg(&config)
            .arg("--data-dir")
            .arg(&data_dir)
            .args(["storage", "clear"])
            .args(flags)
            .output()
            .unwrap();
        (
            output.status.success(),
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        )
    };
    let (success, refused) = run(&["--logs"]);
    assert!(!success);
    assert_eq!(refused["error"]["details"]["reason"], "owner_lock_held");
    assert!(rotated.is_file());
    drop(lock);
    assert!(!run(&[]).0, "removal requires an explicit --logs selection");
    assert!(rotated.is_file());
    let (success, partial) = run(&["--logs"]);
    assert!(!success);
    assert_eq!(partial["error"]["code"], "io_failed");
    let details = &partial["error"]["details"];
    assert!(Path::new(details["removed"][0].as_str().unwrap()).ends_with("logs/shellboy.log.1"));
    assert!(
        Path::new(details["failures"][0]["path"].as_str().unwrap())
            .ends_with("logs/shellboy.log.2")
    );
    assert!(
        !details["failures"][0]["reason"]
            .as_str()
            .unwrap()
            .is_empty()
    );
    assert!(!rotated.exists());
    assert!(invalid.is_dir());
    assert_eq!(std::fs::read_to_string(current).unwrap(), "live");
    assert!(unrelated.is_file());
    std::fs::remove_dir(invalid).unwrap();
    let (success, done) = run(&["--logs"]);
    assert!(success, "{done}");
}

#[cfg(target_os = "linux")]
#[test]
fn storage_clear_logs_refuses_unreportable_path_before_unlink() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let data_dir = root.path().join(OsStr::from_bytes(b"data-\xff"));
    let logs = data_dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let rotation = logs.join("shellboy.log.1");
    std::fs::write(&rotation, "keep").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--config")
        .arg(config)
        .arg("--data-dir")
        .arg(data_dir)
        .args(["storage", "clear", "--logs"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["error"]["code"], "invalid_argument");
    assert_eq!(std::fs::read_to_string(rotation).unwrap(), "keep");
}

#[test]
fn storage_clear_endpoint_temps_refuses_live_owner_and_preserves_non_temporaries() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "data_dir = 'profile'\n").unwrap();
    let profile = root.path().join("profile");
    let lock = shellboy::app::OwnerLock::acquire(&profile).unwrap();
    let temp = profile.join(format!("endpoint-{}.tmp", uuid::Uuid::new_v4()));
    let final_endpoint = profile.join("endpoint.json");
    let unrelated = profile.join("endpoint-other.tmp");
    for path in [&temp, &final_endpoint, &unrelated] {
        std::fs::write(path, "fixture").unwrap();
    }
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .env_remove("SHELLBOY_DATA_DIR")
            .arg("--config")
            .arg(&config)
            .args(["storage", "clear", "endpoint-temps"])
            .output()
            .unwrap();
        (
            output.status.success(),
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        )
    };
    let (success, reply) = run();
    assert!(!success);
    assert_eq!(reply["error"]["details"]["reason"], "owner_lock_held");
    assert!(temp.is_file());
    drop(lock);
    let (success, reply) = run();
    assert!(success, "{reply}");
    assert!(!temp.exists());
    for path in [&final_endpoint, &unrelated] {
        assert_eq!(std::fs::read_to_string(path).unwrap(), "fixture");
    }
    assert!(profile.join("owner.lock").is_file());
}

#[test]
fn protocol_schema_is_standalone_and_matches_the_generated_contract() {
    let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .args(["--operation-id", "not-applicable", "protocol", "schema"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let schema: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        schema["protocol_version"],
        shellboy::protocol::PROTOCOL_VERSION
    );
    assert!(schema["definitions"]["Request"].is_object());
    assert!(schema["definitions"]["Response"].is_object());
}

#[tokio::test]
async fn cli_status_reports_running_owner_paths_not_client_paths() {
    crate::test_watchdog::watchdog("owner status paths over CLI and native IPC", async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let config = root.join("owner.toml");
        std::fs::write(&config, "").unwrap();
        let client = root.join("client");
        std::fs::create_dir(&client).unwrap();
        let owner = DataOwner::start(
            Some("owner.toml".into()),
            Some("owner-data".into()),
            root.into(),
        )
        .await
        .unwrap();
        let data_dir = root.join("owner-data");
        #[cfg(windows)]
        let data_dir = std::fs::canonicalize(data_dir).unwrap();
        let control = Control::new(&owner, root.into());
        let (send, receive) = tokio::sync::mpsc::channel(16);
        let server = LocalServer::bind(&owner, send).await.unwrap();
        let serving = tokio::spawn(control.clone().serve(receive));
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .env_clear()
            .current_dir(client)
            .arg("--data-dir")
            .arg(&data_dir)
            .args(["--config", "client.toml", "status"])
            .kill_on_drop(true)
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let reply: shellboy::protocol::Response<Value> =
            serde_json::from_slice(&output.stdout).unwrap();
        assert!(reply.ok, "{:?}", reply.error);
        let status: shellboy::status::StatusSnapshot =
            serde_json::from_value(reply.result.unwrap()).unwrap();
        assert_eq!(status.instance_id, owner.instance_id);
        assert_eq!(status.data_dir.as_deref(), data_dir.to_str());
        assert_eq!(status.config_path.as_deref(), config.to_str());
        assert!(data_dir.is_absolute() && config.is_absolute());
        server.shutdown().await.unwrap();
        serving.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_thread_ids_resolve_unique_prefixes_and_reject_ambiguous_or_missing_targets() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(
        &config,
        "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n",
    )
    .unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));
    let cli = |args: Vec<String>| {
        let directory = owner.loaded.data_dir.clone();
        async move {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .arg("--data-dir")
                .arg(directory)
                .args(args)
                .output()
                .await
                .unwrap();
            let value: Value = serde_json::from_slice(&output.stdout).unwrap();
            (output.status.success(), value)
        }
    };

    let (ok, created) = cli(vec!["thread".into(), "create".into()]).await;
    assert!(ok, "{created}");
    let full_id = created["result"]["thread_id"].as_str().unwrap().to_owned();
    let prefix = full_id[..8].to_owned();
    let (ok, by_prefix) = cli(vec![
        "thread".into(),
        "get".into(),
        "--thread".into(),
        prefix,
    ])
    .await;
    assert!(ok, "{by_prefix}");
    assert_eq!(by_prefix["result"]["thread_id"], full_id);
    let (ok, by_full_id) = cli(vec![
        "thread".into(),
        "get".into(),
        "--thread".into(),
        full_id.clone(),
    ])
    .await;
    assert!(ok, "{by_full_id}");
    assert_eq!(by_full_id["result"]["thread_id"], full_id);

    owner.db.call(|db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('aaaaaaaa-0000-4000-8000-000000000001','/','/a','fixture','fixture','0'),('aaaaaaaa-0000-4000-8000-000000000002','/','/a','fixture','fixture','0')", [])?;
        Ok(())
    }).await.unwrap();
    let (ok, ambiguous) = cli(vec![
        "thread".into(),
        "get".into(),
        "--thread".into(),
        "aaaaaaaa".into(),
    ])
    .await;
    assert!(!ok);
    assert_eq!(ambiguous["error"]["code"], "invalid_argument");
    assert_eq!(ambiguous["error"]["details"]["reason"], "ambiguous");
    assert_eq!(
        ambiguous["error"]["details"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let (ok, missing) = cli(vec![
        "thread".into(),
        "get".into(),
        "--thread".into(),
        "deadbeef".into(),
    ])
    .await;
    assert!(!ok);
    assert_eq!(missing["error"]["code"], "not_found");

    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
}

async fn cli_prefix_failure(directory: &std::path::Path, args: &[&str]) -> Value {
    let output = crate::test_watchdog::watchdog(
        "CLI prefix rejection",
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .kill_on_drop(true)
            .arg("--data-dir")
            .arg(directory)
            .args(args)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test]
async fn chat_ambiguity_uses_the_same_typed_cli_envelope_as_message_get() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let (send, mut incoming) = tokio::sync::mpsc::channel::<shellboy::ipc::Invocation>(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    // Different namespaces have different candidates; the same typed envelope
    // from a synthetic dispatcher proves both boundaries preserve every field.
    let task = tokio::spawn(async move {
        use shellboy::protocol::{ApiError, Command, ErrorCode, IdKind, Response};
        for expected in [IdKind::Thread, IdKind::Message] {
            let invocation = incoming.recv().await.unwrap();
            let Command::IdResolve(args) = invocation.request.command else {
                panic!("target dispatched instead of prefix preflight");
            };
            assert_eq!(args.kind, expected);
            assert_eq!(args.prefix, "aaaaaaaa");
            invocation.reply.send(Response::failure(invocation.request.operation_id,
                ApiError::new(ErrorCode::InvalidArgument, "ID prefix is ambiguous")
                    .hint("Pass more characters")
                    .details(serde_json::json!({"reason":"ambiguous","candidates":["aaaaaaaa-0000-4000-8000-000000000001","aaaaaaaa-0000-4000-8000-000000000002"]})),
            )).unwrap();
        }
    });
    let chat = cli_prefix_failure(&owner.loaded.data_dir, &["chat", "--thread", "aaaaaaaa"]).await;
    let get = cli_prefix_failure(
        &owner.loaded.data_dir,
        &["message", "get", "--message", "aaaaaaaa"],
    )
    .await;
    assert_eq!(chat, get);
    assert_eq!(
        chat["error"]["details"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    task.await.unwrap();
    server.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn chat_missing_capability_uses_the_same_typed_cli_envelope_as_message_get() {
    use shellboy::{
        ipc::{Hello, Welcome},
        protocol::{PROTOCOL_VERSION, read_frame, write_frame},
    };
    let root = tempfile::tempdir().unwrap();
    let address = root.path().join("s");
    let listener = tokio::net::UnixListener::bind(&address).unwrap();
    std::fs::write(root.path().join("endpoint.json"), serde_json::to_vec(&serde_json::json!({
        "transport":"unix", "address": address, "instance_id":"fixture", "protocol_version":PROTOCOL_VERSION,
    })).unwrap()).unwrap();
    let task = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_frame::<_, Hello>(&mut stream).await.unwrap().unwrap();
            write_frame(
                &mut stream,
                &Welcome {
                    owner_version: None,
                    protocol_version: PROTOCOL_VERSION,
                    instance_id: "fixture".into(),
                    operation_epoch: "fixture.0".into(),
                    capabilities: vec![],
                },
            )
            .await
            .unwrap();
            assert!(read_frame::<_, Value>(&mut stream).await.unwrap().is_none());
        }
    });
    let chat = cli_prefix_failure(root.path(), &["chat", "--thread", "aaaaaaaa"]).await;
    let get = cli_prefix_failure(root.path(), &["message", "get", "--message", "aaaaaaaa"]).await;
    assert_eq!(chat, get);
    assert_eq!(
        chat["error"]["details"]["required_capability"],
        "id.resolve"
    );
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_export_streams_saved_sources_and_tombstone() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let thread = "aaaaaaaa-0000-4000-8000-000000000001";
    let raw = r#"{ "encrypted_content": "keep\\u0020me", "number": 1.0 }"#;
    owner.db.call(move |db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,'/','/a','fixture','fixture','now')",[thread])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,deleted_reason) VALUES
            ('one','reasoning','now',?1,NULL),('two','user','now','{}',NULL),
            ('three','user','now','{}',NULL),('collected','reasoning','now',NULL,'pruned_unreachable'),
            ('summary','summary','now','{}',NULL),('external','user','now','{}',NULL)",[raw])?;
        db.execute("INSERT INTO thread_path VALUES(?1,0,'summary')",[thread])?;
        db.execute_batch("INSERT INTO replacement VALUES('rep','summary','k','f','p','pruned','now');
            INSERT INTO replacement_source VALUES('rep',0,'one',0,NULL),('rep',1,'two',0,NULL),('rep',2,'three',0,NULL),('rep',3,'collected',0,NULL);
            INSERT INTO replacement VALUES('rep-second','summary','k2','f','p','completed','now');
            INSERT INTO replacement_source VALUES('rep-second',7,'collected',0,NULL),('rep-second',12,'one',0,NULL);
            INSERT INTO edge VALUES('one','two'),('two','collected'),('external','collected');")?;
        db.execute("INSERT INTO thread_replacement(thread_id,replacement_id) VALUES(?1,'rep')",[thread])?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));
    let path = root.path().join("export.jsonl");
    let output = crate::test_watchdog::watchdog(
        "CLI export",
        tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .kill_on_drop(true)
            .env_remove("SHELLBOY_SOCKET")
            .arg("--data-dir")
            .arg(&owner.loaded.data_dir)
            .args(["thread", "export", "--thread", thread, "--out"])
            .arg(&path)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    let bytes = std::fs::read(path).unwrap();
    let lines: Vec<_> = bytes.split_inclusive(|&b| b == b'\n').collect();
    let records: Vec<Value> = lines
        .iter()
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(records.len(), 7);
    assert_eq!(records[0]["thread"]["thread_id"], thread);
    assert!(records[0]["change_position"].is_u64());
    for (record, id) in records[1..4].iter().zip(["one", "two", "three"]) {
        assert_eq!(record["role"], "replaced_source");
        assert_eq!(record["node"]["id"], id);
    }
    let internal = |id: &str| serde_json::json!({"id":id,"scope":"internal"});
    assert_eq!(records[1]["node"]["payload_json"], raw);
    assert_eq!(
        records[2]["relations"]["previous"],
        serde_json::json!([internal("one")])
    );
    let tombstone = &records[4];
    assert_eq!(tombstone["type"], "tombstone");
    assert_eq!(tombstone["node"]["id"], "collected");
    assert_eq!(tombstone["node"]["provenance"]["kind"], "reasoning");
    assert!(tombstone["node"].get("payload_json").is_none());
    assert_eq!(tombstone["role"], "replaced_source");
    assert_eq!(tombstone["reason"], "pruned_unreachable");
    assert_eq!(
        tombstone["relations"]["previous"],
        serde_json::json!([{"id":"external","scope":"external"}, internal("two")])
    );
    assert_eq!(
        tombstone["relations"]["replaced_by"],
        serde_json::json!([
            {"group_id":"rep","ordinal":3,"output":internal("summary")},
            {"group_id":"rep-second","ordinal":7,"output":internal("summary")}
        ])
    );
    let source = |ordinal, id| serde_json::json!({"ordinal":ordinal,"node":internal(id)});
    assert_eq!(records[5]["role"], "current");
    assert_eq!(records[5]["node"]["current_ordinal"], 0);
    assert_eq!(
        records[5]["relations"]["replacement_groups"],
        serde_json::json!([
            {"id":"rep","state":"pruned","sources":[source(0,"one"),source(1,"two"),source(2,"three"),source(3,"collected")]},
            {"id":"rep-second","state":"completed","sources":[source(7,"collected"),source(12,"one")]}
        ])
    );
    let trailer = &records[6];
    assert_eq!(trailer["lines"], 6);
    assert_eq!(trailer["change_position"], records[0]["change_position"]);
    let mut body = lines[..6].concat();
    let digest = |body: &[u8]| {
        Sha256::digest(body)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    assert_eq!(trailer["sha256"], digest(&body));
    body[1] ^= 1;
    assert_ne!(trailer["sha256"], digest(&body));
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_import_validates_and_atomically_round_trips_saved_history() {
    use crate::runtime_features::{
        answer, incoming_ordinary, owner, proxy, request, send, settled,
    };
    use shellboy::protocol::{
        Command, CompactPreviewArgs, ContextEditAction, ContextEditArgs, OperationTarget,
    };
    let root = tempfile::tempdir().unwrap();
    let (url, mut provider, proxy_task) = proxy().await;
    let owner = owner(root.path(), &url).await;
    std::fs::write(root.path().join("AGENTS.md"), "import fixture").unwrap();
    let source = "aaaaaaaa-0000-4000-8000-000000000002";
    let saved = r#"{ "reasoning_epoch":0, "output":[{"type":"reasoning","encrypted_content":"opaque-secret"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"retained reply"}]}] }"#;
    owner.db.call(move |db| {
        db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,'/','/a','fixture','fixture','now')", [source])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,deleted_reason) VALUES('original','assistant','now',?1,NULL),('old','message','now',NULL,'pruned_unreachable')",[saved])?;
        db.execute_batch(r#"
          INSERT INTO node(id,kind,created_at,payload_json) VALUES
            ('summary','summary','now','{"summary_format":"context-trim-v1","context_trim":{},"item":{"role":"developer","content":[{"type":"input_text","text":"selected summary"}]}}'),
            ('anchored','summary','now','{"context_trim":{"first_node_id":"anchored-source","original_order":["anchored-source","original"],"retained_node_ids":["original"]},"item":{"role":"developer","content":[{"type":"input_text","text":"anchored context notice"}]}}'),
            ('anchored-source','message','now','{"role":"user","content":[{"type":"input_text","text":"anchored original"}]}'),
            ('inner','summary','now','{"item":{"role":"developer","content":[{"type":"input_text","text":"nested source"}]}}'),
            ('call','assistant','now','{"group_id":"imported-group","reasoning_epoch":0,"output":[{"type":"reasoning","id":"bare-opaque","encrypted_content":"spill-secret"},{"type":"function_call","name":"shell","call_id":"import-call","arguments":"{}"}]}'),
            ('result','tool_result','now','{"group_id":"imported-group","item":{"type":"function_call_output","call_id":"import-call","output":"tool-result"}}');
          INSERT INTO replacement VALUES('original-group','inner','source-key','f','p','pruned','now'),('top-group','summary','top-key','f','p','completed','now'),('anchored-group','anchored','anchor-key','f','p','completed','now');
          INSERT INTO replacement_source VALUES('original-group',7,'old',0,NULL),('top-group',0,'inner',0,NULL),('top-group',1,'call',0,NULL),('top-group',2,'result',0,NULL),('anchored-group',0,'anchored-source',0,NULL);
          INSERT INTO edge VALUES('old','inner'),('inner','summary'),('call','summary'),('result','summary'),('summary','anchored'),('anchored-source','anchored'),('anchored','original');
        "#)?;
        db.execute("INSERT INTO thread_path VALUES(?1,0,'summary'),(?1,1,'anchored'),(?1,2,'original')",[source])?;
        db.execute("INSERT INTO thread_replacement(thread_id,replacement_id) VALUES(?1,'original-group'),(?1,'top-group'),(?1,'anchored-group')",[source])?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (ipc_send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, ipc_send).await.unwrap();
    let task = tokio::spawn(control.clone().serve(receive));
    let file = root.path().join("archive.jsonl");
    let data_dir = &owner.loaded.data_dir;
    let invoke = |args: Vec<String>| async move {
        let output = crate::test_watchdog::watchdog(
            "Thread import CLI",
            tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .kill_on_drop(true)
                .env_remove("SHELLBOY_SOCKET")
                .arg("--data-dir")
                .arg(data_dir)
                .arg("thread")
                .args(args)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        serde_json::from_slice::<Value>(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {output:?}"))
    };
    let export = |thread: &str| {
        vec![
            "export".into(),
            "--thread".into(),
            thread.into(),
            "--out".into(),
            file.to_string_lossy().into_owned(),
        ]
    };
    let import = || {
        vec![
            "import".into(),
            "--in".into(),
            file.to_string_lossy().into_owned(),
        ]
    };
    assert_eq!(invoke(export(source)).await["ok"], true);
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[1] ^= 1;
    std::fs::write(&file, &bytes).unwrap();
    let rejected = invoke(import()).await;
    assert_eq!(rejected["error"]["code"], "invalid_argument", "{rejected}");
    std::fs::write(&file, vec![b'x'; shellboy::protocol::MAX_FRAME_BYTES + 1]).unwrap();
    let rejected = invoke(import()).await;
    assert_eq!(rejected["error"]["code"], "input_limit", "{rejected}");
    let untouched = owner
        .db
        .call(|db| {
            Ok(db.query_row("SELECT count(*) FROM thread", [], |row| {
                row.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(untouched, 1);
    assert_eq!(invoke(export(source)).await["ok"], true);
    let response = invoke(import()).await;
    assert_eq!(response["ok"], true, "{response}");
    let imported = response["result"]["thread_id"].as_str().unwrap().to_owned();
    assert_ne!(source, imported);
    assert_eq!(invoke(export(&imported)).await["ok"], true);
    let response = invoke(import()).await;
    assert_eq!(response["ok"], true, "{response}");
    let second = response["result"]["thread_id"].as_str().unwrap().to_owned();
    let witness_thread = second.clone();
    let (marker, anchored) = owner.db.call(move |db| {
        let second = witness_thread;
        let row = db.query_row("SELECT n.id,n.payload_json,n.turn_id,n.import_origin_json,t.reasoning_epoch FROM thread_path p JOIN thread t ON t.id=p.thread_id JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND p.ordinal=2", [&second], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?)))?;
        assert_ne!(row.0, "original");
        assert_eq!(row.1,saved);
        assert!(row.2.is_none());
        assert_eq!(row.4, 0);
        let origins: Value = serde_json::from_str(&row.3).unwrap();
        assert_eq!(origins.as_array().unwrap().len(),2);
        assert_eq!(origins[0]["source_thread_id"], source);
        assert_eq!(origins[1]["source_thread_id"], imported);
        let graph = db.query_row("SELECT r.id,s.ordinal,n.id,n.deleted_reason FROM thread_replacement tr JOIN replacement r ON r.id=tr.replacement_id JOIN replacement_source s ON s.replacement_id=r.id JOIN node n ON n.id=s.source_node_id JOIN edge e ON e.src=n.id AND e.dst=r.output_node_id WHERE tr.thread_id=?1 AND r.state='pruned'",[&second],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
        assert_ne!(graph.0,"original-group");
        assert_eq!(graph.1,7);
        assert_ne!(graph.2,"old");
        assert_eq!(graph.3,"pruned_unreachable");
        assert_eq!(db.query_row("SELECT (SELECT count(*) FROM run)+(SELECT count(*) FROM turn)",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(db.query_row("SELECT count(*) FROM thread WHERE id=?1",[source],|r|r.get::<_, i64>(0))?,1);
        Ok(db.query_row("SELECT a.node_id,b.node_id FROM thread_path a JOIN thread_path b ON b.thread_id=a.thread_id AND b.ordinal=1 WHERE a.thread_id=?1 AND a.ordinal=0", [&second], |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?)
    }).await.unwrap();
    let preview = request(
        &control,
        Command::CompactPreview(Box::new(CompactPreviewArgs {
            thread_id: Some(second.clone()),
            action: Some(ContextEditAction::Summary),
            from_node_id: Some(marker.clone()),
            to_node_id: Some(marker.clone()),
            ..Default::default()
        })),
    )
    .await;
    assert!(!preview.is_null());
    send(&control, &second, "new imported turn").await;
    let outbound = incoming_ordinary(&control, &mut provider).await;
    let input = outbound.body["input"].to_string();
    for text in ["selected summary", "retained reply", "new imported turn"] {
        assert!(input.contains(text), "{input}");
    }
    for text in [
        "opaque-secret",
        "spill-secret",
        "tool-result",
        "nested source",
    ] {
        assert!(!input.contains(text), "{input}");
    }
    outbound
        .reply
        .send((200, answer("ordinary imported answer")))
        .unwrap();
    settled(&control, &second).await;
    for (target, source_local) in [(anchored.clone(), true), (marker, false)] {
        let mut events = control.subscribe();
        let restore = request(
            &control,
            Command::ContextEdit(ContextEditArgs::for_range(
                ContextEditAction::Restore,
                Some(second.clone()),
                Some(target),
                None,
            )),
        )
        .await;
        let operation_id = restore["operation_id"].as_str().unwrap().to_owned();
        crate::test_watchdog::watchdog("imported marker restore", async {
            loop {
                let status = request(
                    &control,
                    Command::OperationGet(OperationTarget {
                        operation_id: operation_id.clone(),
                    }),
                )
                .await;
                match status["downstream"]["state"].as_str() {
                    Some("completed") => {
                        assert!(!source_local, "{status}");
                        break;
                    }
                    Some("failed") => {
                        assert!(source_local, "{status}");
                        assert!(
                            status["downstream"]["outcome"]["error"]["message"]
                                .as_str()
                                .unwrap()
                                .contains("imported marker with source-local anchors"),
                            "{status}"
                        );
                        break;
                    }
                    _ => match events.recv().await {
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(error) => panic!("{error}"),
                    },
                }
            }
        })
        .await
        .unwrap();
    }
    let witness_thread = second.clone();
    assert!(
        owner
            .db
            .call(move |db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id=?2)",
                [&witness_thread, &anchored],
                |r| r.get::<_, bool>(0)
            )?))
            .await
            .unwrap()
    );
    let config = std::sync::Arc::new(owner.loaded.config.clone());
    let spill = shellboy::compaction::Compactor::new(owner.db.clone(), config)
        .spill(&second, true)
        .await
        .unwrap();
    assert!(spill.spilled_groups > 0);
    send(&control, &second, "continue after spill").await;
    let outbound = incoming_ordinary(&control, &mut provider).await;
    let input = outbound.body["input"].to_string();
    for text in ["nested source", "import-call", "continue after spill"] {
        assert!(input.contains(text), "{input}");
    }
    for text in ["bare-opaque", "opaque-secret", "spill-secret"] {
        assert!(!input.contains(text), "{input}");
    }
    outbound
        .reply
        .send((200, answer("ordinary spilled answer")))
        .unwrap();
    settled(&control, &second).await;
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    task.await.unwrap();
    proxy_task.abort();
}

#[tokio::test]
async fn artifact_cli_round_trip_through_owner_changes_and_restart() {
    async fn start(
        root: &std::path::Path,
    ) -> (
        DataOwner,
        std::sync::Arc<Control>,
        LocalServer,
        tokio::task::JoinHandle<()>,
    ) {
        let owner = DataOwner::start(
            Some(root.join("config.toml")),
            Some(root.join("data")),
            root.into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.into());
        let (send, receive) = tokio::sync::mpsc::channel(8);
        let local = LocalServer::bind(&owner, send).await.unwrap();
        let serving = tokio::spawn(control.clone().serve(receive));
        (owner, control, local, serving)
    }
    async fn cli(owner: &DataOwner, args: &[&str]) -> Value {
        let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(&owner.loaded.data_dir)
            .current_dir(owner.loaded.data_dir.parent().unwrap().join("cli-cwd"))
            .env_remove("SHELLBOY_SOCKET")
            .env_remove("SHELLBOY_INSTANCE_ID")
            .args(args)
            .output()
            .await
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].clone()
    }
    async fn hint(owner: &DataOwner, thread: &str, after: Option<&str>) -> String {
        let mut args = vec!["events", "wait", "--thread", thread, "--timeout-ms", "0"];
        if let Some(after) = after {
            args.extend(["--change-cursor", after]);
        }
        let result = cli(owner, &args).await;
        if after.is_some() {
            assert_eq!(result["changes"][0]["thread_id"], thread);
        }
        result["change_cursor"].as_str().unwrap().into()
    }
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let cwd = root.path().join("cli-cwd");
    std::fs::create_dir(&cwd).unwrap();
    #[cfg(unix)]
    let cwd = cwd.canonicalize().unwrap();
    let (owner, control, local, serving) = start(root.path()).await;
    let created = cli(&owner, &["thread", "create"]).await;
    let thread = created["thread_id"].as_str().unwrap();
    let at = hint(&owner, thread, None).await;
    let uri = "missing/../output.txt";
    let absolute = cwd.join(uri);
    let added = cli(
        &owner,
        &[
            "artifact",
            "add",
            "--thread",
            thread,
            "--uri",
            uri,
            "--title",
            "Draft",
            "--mime",
            "text/plain",
        ],
    )
    .await;
    let id = added["artifact_id"].as_str().unwrap();
    let at = hint(&owner, thread, Some(&at)).await;
    let list = cli(&owner, &["artifact", "list", "--thread", thread]).await;
    assert_eq!(
        list["items"][0]["latest"]["uri"],
        absolute.to_str().unwrap()
    );
    assert_eq!(list["limit"], 50);
    let expanded = cli(
        &owner,
        &["artifact", "list", "--thread", thread, "--limit", "200"],
    )
    .await;
    assert_eq!(expanded["limit"], 200);
    let history = cli(&owner, &["artifact", "get", "--artifact", id]).await;
    assert_eq!(history["versions"]["limit"], 50);
    let expanded = cli(
        &owner,
        &["artifact", "get", "--artifact", id, "--limit", "200"],
    )
    .await;
    assert_eq!(expanded["versions"]["limit"], 200);
    let v1 = cli(
        &owner,
        &["artifact", "get", "--artifact", id, "--version", "1"],
    )
    .await;
    assert_eq!(v1["version"]["mime"], "text/plain");
    let relative = "versions/../next.txt";
    let resolved = cli(
        &owner,
        &["artifact", "update", "--artifact", id, "--uri", relative],
    )
    .await;
    assert_eq!(
        resolved["version"]["uri"],
        cwd.join(relative).to_str().unwrap()
    );
    let next = "new+client:opaque value/%2F";
    let unix = "/already/../absolute";
    for uri in [
        unix,
        r"C:\missing\..\output.txt",
        r"\\server\share\output.txt",
        "https://example.test/a%2Fb",
        next,
    ] {
        let updated = cli(
            &owner,
            &["artifact", "update", "--artifact", id, "--uri", uri],
        )
        .await;
        assert_eq!(updated["version"]["uri"], uri);
    }
    hint(&owner, thread, Some(&at)).await;
    local.shutdown().await.unwrap();
    serving.abort();
    let _ = serving.await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let (owner, control, local, serving) = start(root.path()).await;
    let latest = cli(
        &owner,
        &["artifact", "get", "--artifact", id, "--limit", "1"],
    )
    .await;
    assert_eq!(latest["latest"]["uri"], next);
    assert_eq!(latest["latest"]["title"], "Draft");
    assert_eq!(latest["latest"]["mime"], "text/plain");
    let cursor = latest["versions"]["next_cursor"].as_str().unwrap();
    let older = cli(
        &owner,
        &["artifact", "get", "--artifact", id, "--cursor", cursor],
    )
    .await;
    assert_eq!(older["versions"]["items"][0]["version"], 6);
    let saved = cli(
        &owner,
        &["artifact", "get", "--artifact", id, "--version", "1"],
    )
    .await;
    assert_eq!(saved["version"], v1["version"]);
    let at = hint(&owner, thread, None).await;
    cli(&owner, &["artifact", "remove", "--artifact", id]).await;
    hint(&owner, thread, Some(&at)).await;
    assert_eq!(
        cli(&owner, &["artifact", "list", "--thread", thread]).await["items"],
        serde_json::json!([])
    );
    local.shutdown().await.unwrap();
    serving.abort();
    let _ = serving.await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn artifact_metadata_keeps_cli_paths_and_owner_paging() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("config.toml"), "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let cwd = root.path().join("cli-cwd");
    std::fs::create_dir(&cwd).unwrap();
    let owner = DataOwner::start(
        Some(root.path().join("config.toml")),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(8);
    let local = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let cli = async |args: &[&str]| -> (bool, Value) {
        let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(&owner.loaded.data_dir)
            .current_dir(&cwd)
            .env_remove("SHELLBOY_SOCKET")
            .env_remove("SHELLBOY_INSTANCE_ID")
            .args(args)
            .output()
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.success(), value)
    };
    let ok = async |args: &[&str]| -> Value {
        let (success, value) = cli(args).await;
        assert!(success, "{value}");
        value["result"].clone()
    };
    let created = ok(&["thread", "create"]).await;
    let thread = created["thread_id"].as_str().unwrap();
    let added = ok(&[
        "artifact",
        "add",
        "--thread",
        thread,
        "--uri",
        "shellboy-app:./kanban",
        "--title",
        "Kanban",
    ])
    .await;
    let id = added["artifact_id"].as_str().unwrap();
    let uri = added["version"]["uri"].as_str().unwrap();
    let folder = uri.strip_prefix("shellboy-app:").unwrap();
    assert!(std::path::Path::new(folder).is_absolute(), "{uri}");
    let listed = ok(&["artifact", "list", "--thread", thread]).await;
    assert_eq!(listed["items"][0]["latest"]["uri"], uri);
    assert!(listed["items"][0].get("owner_title").is_none());
    let owner_id = thread.to_owned();
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE thread SET title='App owner' WHERE id=?1",
                [&owner_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let scoped = ok(&[
        "artifact",
        "list",
        "--scheme",
        "shellboy-app",
        "--thread",
        thread,
    ])
    .await;
    assert_eq!(scoped["items"][0]["artifact_id"], id);
    assert_eq!(scoped["items"][0]["owner_title"], "App owner");

    let actual_cwd = std::path::Path::new(folder).parent().unwrap();
    let undotted = ok(&[
        "artifact",
        "add",
        "--thread",
        thread,
        "--uri",
        "shellboy-app:kanban",
        "--title",
        "Kanban",
    ])
    .await;
    assert_eq!(undotted["version"]["uri"], uri);
    let dotted = ok(&[
        "artifact",
        "add",
        "--thread",
        thread,
        "--uri",
        "a/./b",
        "--title",
        "Not created",
    ])
    .await;
    let undotted_file = ok(&[
        "artifact",
        "add",
        "--thread",
        thread,
        "--uri",
        "a/b",
        "--title",
        "Undotted file",
    ])
    .await;
    assert_eq!(dotted["version"]["uri"], undotted_file["version"]["uri"]);
    let parent = ok(&[
        "artifact",
        "add",
        "--thread",
        thread,
        "--uri",
        "a/../b",
        "--title",
        "Parent retained",
    ])
    .await;
    assert_eq!(
        parent["version"]["uri"],
        actual_cwd.join("a/../b").to_str().unwrap()
    );
    #[cfg(unix)]
    for path in ["notes.txt", "notes.txt/", "./notes.txt/"] {
        let added = ok(&[
            "artifact",
            "add",
            "--thread",
            thread,
            "--uri",
            path,
            "--title",
            "Trailing separator fixture",
        ])
        .await;
        let stored = actual_cwd.join(path.trim_start_matches("./"));
        assert_eq!(added["version"]["uri"], stored.to_str().unwrap());
    }
    ok(&[
        "artifact",
        "update",
        "--artifact",
        id,
        "--uri",
        "shellboy-app:kanban",
    ])
    .await;
    ok(&[
        "artifact",
        "remove",
        "--artifact",
        undotted["artifact_id"].as_str().unwrap(),
    ])
    .await;
    let second_thread = ok(&["thread", "create"]).await;
    let second_thread = second_thread["thread_id"].as_str().unwrap();
    let second_app = ok(&[
        "artifact",
        "add",
        "--thread",
        second_thread,
        "--uri",
        "shellboy-app:kanban",
        "--title",
        "Newer app",
    ])
    .await;
    let first = ok(&[
        "artifact",
        "list",
        "--scheme",
        "shellboy-app",
        "--limit",
        "1",
    ])
    .await;
    let second_id = second_app["artifact_id"].as_str().unwrap();
    let (first_id, first_thread, next_id, next_thread) = if first["items"][0]["artifact_id"] == id {
        (id, thread, second_id, second_thread)
    } else {
        (second_id, second_thread, id, thread)
    };
    assert_eq!(first["items"][0]["artifact_id"], first_id);
    assert_eq!(first["items"][0]["thread_id"], first_thread);
    assert!(first["items"][0].get("owner_title").is_none());
    let cursor = first["next_cursor"].as_str().unwrap();
    ok(&["thread", "archive", "--thread", next_thread]).await;
    ok(&[
        "artifact",
        "update",
        "--artifact",
        next_id,
        "--uri",
        "shellboy-app:kanban",
    ])
    .await;
    let second = ok(&[
        "artifact",
        "list",
        "--scheme",
        "shellboy-app",
        "--limit",
        "1",
        "--cursor",
        cursor,
    ])
    .await;
    assert_eq!(second["items"][0]["artifact_id"], next_id);
    assert_eq!(second["items"][0]["thread_id"], next_thread);
    assert!(second["next_cursor"].is_null());
    let all = ok(&["artifact", "list"]).await;
    let rows = all["items"].as_array().unwrap();
    for expected in [id, second_id] {
        assert!(rows.iter().any(|item| item["artifact_id"] == expected));
    }
    local.shutdown().await.unwrap();
    serving.abort();
    let _ = serving.await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[test]
fn schedule_add_refuses_retired_positional_command_with_help() {
    for words in [
        vec![
            "schedule",
            "add",
            "--in",
            "10m",
            "--",
            "sh",
            "-c",
            "echo hello",
        ],
        vec![
            "--config=PRIVATE_CONFIG",
            "schedule",
            "--data-dir",
            "PRIVATE_DIRECTORY",
            "add",
            "--in",
            "10m",
            "sh",
            "--description",
            "PRIVATE_DESCRIPTION",
            "-c",
            "echo hello",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(words)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["error"]["code"], "invalid_argument");
        let message = response["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(r#"["sh", "-c", "echo hello"]"#),
            "{response}"
        );
        assert!(message.contains("--command '...'"), "{response}");
        assert!(!message.contains("PRIVATE_"), "{response}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn schedule_add_command_round_trips_and_runs_nested_shellboy_send() {
    use std::{path::Path, process::Stdio};
    use tokio::io::BufReader;

    async fn cli(data: &Path, args: &[&str]) -> Value {
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(data)
            .args(args)
            .output()
            .await
            .unwrap();
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            output.status.success() && response["ok"] == true,
            "{response}"
        );
        response["result"].clone()
    }

    crate::test_watchdog::watchdog("schedule CLI nested shellboy send", async {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[connections.fixture]\nbase_url=\"http://127.0.0.1:1/v1\"\n[shell]\nkind=\"bash\"\n").unwrap();
        let mut owner = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .args(["serve", "--data-dir"]).arg(&data).arg("--config").arg(config)
            .current_dir(root.path()).stdin(Stdio::null()).stdout(Stdio::piped())
            .kill_on_drop(true).spawn().unwrap();
        let mut stdout = BufReader::new(owner.stdout.take().unwrap());
        crate::serve_stdout::wait_for_serve_ready(&mut stdout).await;
        let thread = cli(&data, &["thread", "create"]).await;
        let thread = thread["thread_id"].as_str().unwrap();
        let command = r#"sh -c 'shellboy message send --thread "$SHELLBOY_THREAD_ID" --text "Review is needed"'"#;
        let listed = cli(&data, &["schedule", "add", "--thread", thread, "--in", "10m", "--command", command]).await;
        let list = cli(&data, &["schedule", "list", "--thread", thread]).await;
        let items = list["items"].as_array().expect("schedule items");
        let item = items.iter().find(|item| item["schedule_id"] == listed["schedule_id"]).unwrap();
        assert_eq!(item["command"], command);
        let baseline = cli(&data, &["events", "wait", "--thread", thread]).await;
        let mut cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        cli(&data, &["schedule", "add", "--thread", thread, "--in", "1s", "--command", command]).await;
        let execution = loop {
            let list = cli(&data, &["shell", "list", "--thread", thread]).await;
            if let Some(item) = list["items"].as_array().unwrap().first() {
                break item["execution_id"].as_str().unwrap().to_owned();
            }
            let changed = cli(&data, &["events", "wait", "--thread", thread, "--change-cursor", &cursor, "--timeout-ms", "10000"]).await;
            assert_eq!(changed["status"], "changed", "{changed}");
            cursor = changed["change_cursor"].as_str().unwrap().to_owned();
        };
        let condition = serde_json::json!([{"type":"shell_ended", "execution_id":execution}]).to_string();
        let settled = cli(&data, &["wait", "--conditions-json", &condition, "--timeout-ms", "10000"]).await;
        assert_eq!(settled["status"], "satisfied", "{settled}");
        let saved = &settled["snapshot"]["conditions"][0];
        assert_eq!(saved["execution_id"], execution);
        assert_eq!(saved["state"], "exited");
        let read = cli(&data, &["shell", "read", "--execution", &execution]).await;
        assert_eq!(saved["exit_code"], 0, "{saved}: {read}");
        assert_eq!(saved["output_tail"]["text"], read["text"]);
        let shell_output = serde_json::json!([{"type":"shell_output", "execution_id":execution, "cursor":read["cursor"]}]);
        let observed = cli(&data, &["wait", "--conditions-json", &shell_output.to_string(), "--timeout-ms", "0"]).await;
        assert_eq!(observed["status"], "satisfied", "{observed}");
        assert_eq!(observed["matched"], shell_output);
        assert!(observed.get("cursor").is_none());
        assert!(observed.get("settlement_cursor").is_none());

        let sent: Value = serde_json::from_str(read["text"].as_str().unwrap()).unwrap();
        assert_eq!(sent["ok"], true, "{sent}");
        assert_eq!(sent["result"]["thread_id"], thread, "{sent}");
        cli(&data, &["shutdown"]).await;
        assert!(owner.wait().await.unwrap().success());
    }).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn named_service_endpoints_follow_the_exact_execution() {
    use shellboy::{
        ipc,
        protocol::{
            Command, ErrorCode, ExecutionTarget, ServiceAddArgs, ServiceEndpointArgs,
            ServiceSetArgs, ServiceTarget, ThreadTarget,
        },
    };
    use std::{
        io::Read,
        os::unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
        path::PathBuf,
    };
    fn publication_pipe(path: &std::path::Path) -> tokio::io::unix::AsyncFd<std::fs::File> {
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .unwrap();
        // The owned, nonblocking file keeps the same descriptor until deregistration.
        unsafe { tokio::io::unix::AsyncFd::register(file) }.unwrap()
    }
    async fn publication(pipe: &tokio::io::unix::AsyncFd<std::fs::File>) -> PathBuf {
        crate::test_watchdog::watchdog("fixture publication signal", async {
            loop {
                let mut ready = pipe.readable().await.unwrap();
                let mut bytes = [0; 1024];
                if let Ok(read) = ready.try_io(|fd| fd.get_ref().read(&mut bytes)) {
                    let line = std::str::from_utf8(&bytes[..read.unwrap()]).unwrap();
                    return PathBuf::from(line.strip_suffix('\n').unwrap());
                }
            }
        })
        .await
        .unwrap()
    }
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let retired = data.join(format!(
        "service-endpoint-{}-{}.json",
        uuid::Uuid::new_v4(),
        uuid::Uuid::new_v4()
    ));
    let unrelated = data.join("service-endpoint-not-a-publication.json");
    std::fs::write(&retired, b"retired publication fixture").unwrap();
    std::fs::write(&unrelated, b"not a publication").unwrap();
    let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    assert!(!retired.exists());
    assert!(unrelated.is_file());
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(8);
    let local = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let rpc = async |command| ipc::call(&data, command, None, None).await.unwrap();
    let ok = async |command| {
        let reply = rpc(command).await;
        assert!(reply.ok, "{:?}", reply.error);
        reply.result.unwrap()
    };
    let create = async || {
        ok(
            serde_json::from_value(serde_json::json!({"command":"thread.create","args":{}}))
                .unwrap(),
        )
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = create().await;
    let second = create().await;
    let fifo = root.path().join("publication");
    let pipe = publication_pipe(&fifo);
    let fifo = fifo.to_str().unwrap().replace('\'', "'\"'\"'");
    let add = |thread: &str, name: &str, port: u16| {
        Command::ServiceAdd(ServiceAddArgs {
            thread_id: Some(thread.into()),
            name: Some(name.into()),
            cwd: None,
            description: None,
            command: format!(
                r#"file="$SHELLBOY_SERVICE_ENDPOINT_FILE"; test -f "$file" || exit 17; token=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n'); printf '{{"port":{port},"token":"%s"}}' "$token" > "$file"; printf '%s\n' "$file" > '{fifo}'; exec sleep 600"#
            ),
        })
    };
    let id = |result: Value| result["service_id"].as_str().unwrap().to_owned();
    let a = id(ok(add(&first, "tracker", 32101)).await);
    let first_file = publication(&pipe).await;
    let b = id(ok(add(&second, "tracker", 32102)).await);
    let second_file = publication(&pipe).await;
    let other = id(ok(add(&first, "other", 32103)).await);
    let other_file = publication(&pipe).await;
    let target = |id: &str| ServiceTarget {
        service_id: id.into(),
    };
    let exact = |id: &str| {
        Command::ServiceEndpoint(ServiceEndpointArgs {
            service_id: Some(id.into()),
            thread_id: None,
            name: None,
        })
    };
    let named = |thread: &str| {
        Command::ServiceEndpoint(ServiceEndpointArgs {
            service_id: None,
            thread_id: Some(thread.into()),
            name: Some("tracker".into()),
        })
    };
    let conflict = rpc(add(&first, "tracker", 32104)).await.error.unwrap();
    assert_eq!(
        conflict.code,
        shellboy::protocol::ErrorCode::OperationConflict
    );
    let invalid = ipc::call(&data, add(&first, "INVALID!", 32104), None, None)
        .await
        .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidArgument);
    assert_eq!(conflict.details.unwrap()["reason"], "service_name_conflict");
    let set = |id: &str, name: &str| {
        Command::ServiceSet(ServiceSetArgs {
            service_id: id.into(),
            name: name.into(),
        })
    };
    let conflict = rpc(set(&other, "tracker")).await.error.unwrap();
    assert_eq!(
        conflict.code,
        shellboy::protocol::ErrorCode::OperationConflict
    );
    assert_eq!(conflict.details.unwrap()["reason"], "service_name_conflict");
    assert_eq!(ok(set(&other, "")).await["name"], Value::Null);
    assert_eq!(
        ok(Command::ServiceGet(target(&other))).await["name"],
        Value::Null
    );
    assert_eq!(ok(set(&other, "renamed")).await["name"], "renamed");
    let observe = async |thread: &str, id: &str, file: &std::path::Path, expected_port| {
        // The child can signal before the owner commits the spawned transition.
        let mut changed = control.subscribe();
        let list =
            crate::test_watchdog::watchdog("owner registers the signalled execution", async {
                loop {
                    let list = ok(Command::ServiceList(ThreadTarget {
                        thread_id: Some(thread.into()),
                    }))
                    .await;
                    let mut selected = list["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|item| item["name"] == "tracker");
                    let item = selected.next().unwrap();
                    assert!(selected.next().is_none());
                    assert_eq!(item["service_id"], id);
                    match item["latest"]["state"].as_str() {
                        Some("running") => break list,
                        Some("starting") => {
                            changed.recv().await.unwrap();
                        }
                        state => panic!("unexpected fixture state: {state:?}"),
                    }
                }
            })
            .await
            .unwrap();
        let endpoint = ok(exact(id)).await;
        let metadata = std::fs::metadata(file).unwrap();
        assert_eq!(metadata.mode() & 0o777, 0o600);
        assert_eq!(metadata.uid(), unsafe { libc::geteuid() });
        assert_eq!(endpoint["port"], expected_port);
        assert!(
            serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap() == endpoint
        );
        let token = endpoint["token"].as_str().unwrap();
        assert!(!list.to_string().contains(token));
        token.to_owned()
    };
    let first_token = observe(&first, &a, &first_file, 32101).await;
    observe(&second, &b, &second_file, 32102).await;
    assert_ne!(first_file, second_file);
    // A contender cannot run recovery against the active owner's publications.
    assert!(
        DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .is_err()
    );
    assert!(first_file.is_file());
    assert!(second_file.is_file());
    assert_eq!(ok(named(&first)).await["port"], 32101);
    assert_eq!(ok(named(&second)).await["port"], 32102);
    let binary = env!("CARGO_BIN_EXE_shellboy").replace('\'', "'\"'\"'");
    let probe = id(ok(Command::ServiceAdd(ServiceAddArgs {
        thread_id: Some(second.clone()), name: None, cwd: None, description: None,
        command: format!(r#"printf '%s\n' "$SHELLBOY_SERVICE_ENDPOINT_FILE" > '{fifo}'; test "$SHELLBOY_THREAD_ID" = '{second}' || exit 2; result=$('{binary}' service endpoint --thread '{first}' --name tracker) || exit 3; case "$result" in *32101*) echo hub-ok;; *) exit 4;; esac"#),
    })).await);
    let _probe_signal = publication(&pipe).await;
    let service = ok(Command::ServiceGet(target(&probe))).await;
    let execution = service["latest"]["execution_id"].as_str().unwrap();
    let wait = serde_json::from_value(serde_json::json!({"command":"wait", "args":{"conditions":[{"type":"shell_ended","execution_id":execution}],"timeout_ms":30000}})).unwrap();
    let settled = crate::test_watchdog::watchdog("Thread B's exact shell settles", ok(wait))
        .await
        .unwrap();
    assert_eq!(settled["status"], "satisfied");
    let service = ok(Command::ServiceGet(target(&probe))).await;
    assert_eq!(service["latest"]["execution_id"], execution);
    assert_eq!(service["latest"]["exit_code"], 0);
    assert!(
        service["latest"]["output_tail"]
            .as_str()
            .unwrap()
            .contains("hub-ok")
    );
    ok(Command::ServiceStop(target(&a))).await;
    assert!(!first_file.exists());
    let stopped = rpc(exact(&a)).await.error.unwrap();
    assert_eq!(stopped.code, ErrorCode::InvalidState);
    assert_eq!(stopped.details.unwrap()["reason"], "service_not_running");
    assert_eq!(ok(exact(&b)).await["port"], 32102);
    ok(Command::ServiceStart(target(&a))).await;
    let restarted = publication(&pipe).await;
    let restarted_token = observe(&first, &a, &restarted, 32101).await;
    assert_ne!(first_file, restarted);
    assert!(first_token != restarted_token);
    ok(Command::ServiceRemove(target(&a))).await;
    assert!(!restarted.exists());
    assert_eq!(
        rpc(exact(&a)).await.error.unwrap().code,
        ErrorCode::TargetUnavailable
    );
    ok(Command::ServiceStop(target(&b))).await;
    assert!(!second_file.exists());
    // A directory at the publication path forces unlink to fail without using real secrets.
    std::fs::remove_file(&other_file).unwrap();
    std::fs::create_dir(&other_file).unwrap();
    let service = ok(Command::ServiceGet(target(&other))).await;
    let ended = service["latest"]["execution_id"].as_str().unwrap();
    crate::test_watchdog::watchdog(
        "service stop settles despite retirement failure",
        ok(Command::ServiceStop(target(&other))),
    )
    .await
    .unwrap();
    let wait = serde_json::from_value(serde_json::json!({"command":"wait", "args":{"conditions":[{"type":"shell_ended","execution_id":ended}],"timeout_ms":30000}})).unwrap();
    assert_eq!(ok(wait).await["status"], "satisfied");
    let saved = ok(Command::ShellGet(ExecutionTarget {
        execution_id: ended.into(),
    }))
    .await;
    assert_eq!(saved["state"], "stopped");
    assert_eq!(
        saved["settlement_detail"],
        "service_endpoint_retirement_failed"
    );
    assert_eq!(
        rpc(exact(&other)).await.error.unwrap().details.unwrap()["reason"],
        "service_not_running"
    );
    // The old obstruction remains; its failure must not fence the new execution.
    ok(Command::ServiceStart(target(&other))).await;
    let replacement = publication(&pipe).await;
    assert_ne!(replacement, other_file);
    assert_eq!(ok(exact(&other)).await["port"], 32103);
    ok(Command::ServiceRemove(target(&other))).await;
    assert!(!replacement.exists());
    assert!(other_file.is_dir());
    std::fs::remove_dir(&other_file).unwrap();
    local.shutdown().await.unwrap();
    serving.abort();
    let _ = serving.await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn wait_cursor_families_are_distinct_over_public_cli() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
    let data = root.path().join("data");
    let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let (send, receive) = tokio::sync::mpsc::channel(8);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    async fn cli(data: &std::path::Path, args: &[&str]) -> (bool, Value) {
        let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(data)
            .env_remove("SHELLBOY_SOCKET")
            .env_remove("SHELLBOY_INSTANCE_ID")
            .args(args)
            .output()
            .await
            .unwrap();
        (
            out.status.success(),
            serde_json::from_slice(&out.stdout).unwrap_or(Value::Null),
        )
    }
    let (ok, created) = cli(&data, &["thread", "create"]).await;
    assert!(ok, "{created}");
    let conditions = serde_json::json!([{"type":"thread_settled","thread_ids":[created["result"]["thread_id"]],"states":["completed"]}]).to_string();
    let event_args = ["events", "wait", "--timeout-ms", "0"];
    let wait_args = [
        "wait",
        "--conditions-json",
        &conditions,
        "--timeout-ms",
        "0",
    ];
    let (ok, baseline) = cli(&data, &event_args).await;
    assert!(ok, "{baseline}");
    assert_eq!(baseline["result"]["status"], "baseline");
    let change = baseline["result"]["change_cursor"].as_str().unwrap();
    let (ok, settled) = cli(&data, &wait_args).await;
    assert!(ok, "{settled}");
    let settlement = settled["result"]["settlement_cursor"].as_str().unwrap();
    assert!(baseline["result"].get("cursor").is_none());
    assert!(settled["result"].get("cursor").is_none());
    for (base, flag, good, wrong) in [
        (event_args.as_slice(), "--change-cursor", change, settlement),
        (
            wait_args.as_slice(),
            "--settlement-cursor",
            settlement,
            change,
        ),
    ] {
        let (ok, continued) = cli(&data, &[base, &[flag, good]].concat()).await;
        assert!(ok, "{continued}");
        let (ok, refused) = cli(&data, &[base, &[flag, wrong]].concat()).await;
        assert!(!ok, "{refused}");
        assert_eq!(refused["error"]["code"], "cursor_expired", "{refused}");
        assert!(!cli(&data, &[base, &["--after", good]].concat()).await.0);
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    serving.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn schedule_and_service_add_report_a_missing_parent_thread() {
    use shellboy::protocol::{Command, ErrorCode, Request};

    let root = tempfile::tempdir().unwrap();
    let owner = crate::runtime_features::owner(root.path(), "http://127.0.0.1:1/v1").await;
    let control = Control::new(&owner, root.path().into());
    for (command, args) in [
        ("schedule.add", serde_json::json!({"in_seconds": 60})),
        ("service.add", serde_json::json!({})),
    ] {
        let mut args = args;
        args["thread_id"] = "missing-thread".into();
        args["command"] = "exit 0".into();
        let command: Command =
            serde_json::from_value(serde_json::json!({"command":command,"args":args})).unwrap();
        let response = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                command,
            ))
            .await;
        assert_eq!(response.error.unwrap().code, ErrorCode::ThreadNotFound);
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

mod launch_inputs {
    use super::Value;
    use serde_json::json;
    use std::{path::Path, process::Stdio};
    use tokio::io::BufReader;

    async fn start(
        mut command: tokio::process::Command,
    ) -> (
        tokio::process::Child,
        (Value, BufReader<tokio::process::ChildStdout>),
    ) {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let ready = crate::serve_stdout::wait_for_serve_ready(&mut stdout).await;
        // Keep the reader open until shutdown: serve emits a final row.
        (child, (ready, stdout))
    }

    fn command(root: &Path, data: &Path, args: &[&str]) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
        command
            .kill_on_drop(true)
            .env_clear()
            .current_dir(root)
            .arg("--data-dir")
            .arg(data)
            .arg("--config")
            .arg(root.join("config.toml"))
            .args(args);
        command
    }

    async fn ok(root: &Path, data: &Path, args: &[&str]) -> Value {
        eprintln!("launch witness: {args:?}");
        let out = command(root, data, args).output().await.unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"].clone()
    }

    fn write_migrated_docs_fixture(root: &Path, config: &Path) -> String {
        let saved = format!(
            "# preserved\n[[docs.sources]]\nname='saved'\npath={}\n",
            toml::Value::String(root.to_str().unwrap().into())
        );
        std::fs::write(config, &saved).unwrap();
        saved
    }

    #[tokio::test]
    async fn launch_docs_source_collisions_refuse_startup() {
        crate::test_watchdog::watchdog("launch Docs collision refusals", async {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let data = root.join("data");
            let config = root.join("config.toml");
            write_migrated_docs_fixture(root, &config);
            for (flags, reason) in [
                (vec!["--docs-source", "shellboy=."], "bundled_docs_source"),
                (
                    vec!["--docs-source", "temp=.", "--docs-source", "temp=."],
                    "duplicate_launch_docs_source",
                ),
                (vec!["--docs-source", "saved=."], "persisted_docs_source"),
            ] {
                let out = command(root, &data, &["serve"])
                    .args(flags)
                    .output()
                    .await
                    .unwrap();
                assert!(!out.status.success());
                for line in std::str::from_utf8(&out.stdout).unwrap().lines() {
                    let event: Value = serde_json::from_str(line).unwrap();
                    assert_ne!(event["event"], "ready", "no readiness after refusal");
                }
                let error: Value = serde_json::from_slice(&out.stderr).unwrap();
                assert_eq!(error["error"]["code"], "operation_conflict");
                assert_eq!(error["error"]["details"]["reason"], reason);
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn launch_inputs_are_read_only_and_disappear_on_restart() {
        crate::test_watchdog::watchdog("launch declaration lifecycle", async {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let data = root.join("data");
            let config = root.join("config.toml");
            let file = root.join("instruction.md");
            std::fs::write(&file, "launch instruction\n").unwrap();
            let saved = write_migrated_docs_fixture(root, &config);
            let (mut child, (ready, _stdout)) = start(command(
                root,
                &data,
                &[
                    "serve",
                    "--instructions",
                    file.to_str().unwrap(),
                    "--docs-source",
                    "temp=.",
                ],
            ))
            .await;
            let status = ok(root, &data, &["status"]).await;
            assert_eq!(status["instance_id"], ready["instance_id"]);
            assert_eq!(status["launch_inputs"]["instruction_count"], 1);
            assert!(status["launch_inputs"].get("instructions").is_none());
            assert_eq!(status["launch_inputs"]["docs_sources"][0]["name"], "temp");
            let (success, docs) = crate::docs_cli::docs(root, &data, &["source", "list"]).await;
            assert!(success, "{docs}");
            assert_eq!(docs["result"]["items"][0]["name"], "saved");
            assert_eq!(docs["result"]["items"][1]["name"], "temp");
            assert_eq!(docs["result"]["items"][1]["read_only"], true);
            let (success, hit) =
                crate::docs_cli::docs(root, &data, &["get", "--id", "temp/instruction.md"]).await;
            assert!(success, "{hit}");
            let (success, refused) = crate::docs_cli::docs(
                root,
                &data,
                &["source", "add", "--name", "temp", "--path", "."],
            )
            .await;
            assert!(!success, "{refused}");
            assert_eq!(
                refused["error"]["details"]["reason"],
                "active_launch_docs_source"
            );
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
            let (mut child, (_ready, _stdout)) = start(command(root, &data, &["serve"])).await;
            assert!(
                ok(root, &data, &["status"])
                    .await
                    .get("launch_inputs")
                    .is_none()
            );
            let (success, docs) = crate::docs_cli::docs(root, &data, &["source", "list"]).await;
            assert!(success, "{docs}");
            assert_eq!(docs["result"]["items"].as_array().unwrap().len(), 1);
            assert_eq!(docs["result"]["items"][0]["name"], "saved");
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
            assert_eq!(std::fs::read_to_string(config).unwrap(), saved);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn layer_read_pages_core_loaded_project_body_over_ipc_and_cli() {
        crate::test_watchdog::watchdog("configured instruction body paging", async {
            use shellboy::protocol::{Command, LayerReadArgs, LayerReadResult};
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let data = root.join("data");
            std::fs::write(root.join("config.toml"), "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
            let agents = root.join("AGENTS.md");
            let bytes = 1_400_000;
            // Mixed UTF-8 and escaped text spanning two response frames.
            let mut body = "\0\u{001f}\\\"\u{00e9}\u{00e9}".repeat(bytes / 8);
            assert_eq!(body.len(), bytes);
            std::fs::write(&agents, &body).unwrap();
            let (mut child, (_ready, _stdout)) = start(command(root, &data, &["serve"])).await;
            let created = ok(
                root,
                &data,
                &["thread", "create", "--cwd", root.to_str().unwrap(), "--agents", agents.to_str().unwrap()],
            )
            .await;
            let thread = created["thread_id"].as_str().unwrap();
            let mut args = LayerReadArgs {
                thread_id: Some(thread.to_owned()),
                owner: None,
                id: "agents".into(),
                launch_provided: false,
                registration_id: None,
                expected_path: agents.to_str().unwrap().into(),
                cursor: None,
            };
            let call = |args| shellboy::ipc::call(&data, Command::LayerRead(args), None, None);
            let mut offset = 0;
            use sha2::{Digest, Sha256};
            let hash: String = Sha256::digest(body.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
            loop {
                let reply = call(args.clone()).await.unwrap();
                assert!(reply.ok, "{:?}", reply.error);
                let page: LayerReadResult = serde_json::from_value(reply.result.unwrap()).unwrap();
                assert_eq!(
                    (page.offset, page.bytes, &page.hash),
                    (offset, bytes, &hash)
                );
                let end = offset + page.text.len();
                assert_eq!(page.text, body[offset..end]);
                offset = end;
                let Some(next) = page.next_cursor else {
                    break;
                };
                assert_eq!(next.offset, offset);
                assert_eq!(next.hash, hash);
                args.cursor = Some(next);
            }
            assert_eq!(offset, bytes);
            assert!(args.cursor.is_some(), "must use more than one IPC frame");
            let out = command(
                root,
                &data,
                &[
                    "layer",
                    "read",
                    "--thread",
                    thread,
                    "--id",
                    "agents",
                    "--expected-path",
                    agents.to_str().unwrap(),
                ],
            )
            .output()
            .await
            .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.stdout, body.as_bytes());
            assert!(out.stderr.is_empty());

            #[cfg(unix)]
            {
                let published = data.join("endpoint.json");
                let endpoint_bytes = std::fs::read(&published).unwrap();
                let endpoint: Value = serde_json::from_slice(&endpoint_bytes).unwrap();
                std::fs::remove_file(&published).unwrap();
                let routed = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                    .current_dir(root)
                    .args(["layer", "read", "--thread", thread, "--id", "agents", "--expected-path", agents.to_str().unwrap()])
                    .env_remove("SHELLBOY_ORIGIN_TOKEN")
                    .env("SHELLBOY_DATA_DIR", &data)
                    .env("SHELLBOY_SOCKET", endpoint["address"].as_str().unwrap())
                    .env("SHELLBOY_INSTANCE_ID", endpoint["instance_id"].as_str().unwrap())
                    .output().await.unwrap();
                std::fs::write(&published, endpoint_bytes).unwrap();
                assert!(routed.status.success(), "{}", String::from_utf8_lossy(&routed.stderr));
                assert_eq!(routed.stdout, body.as_bytes());
            }

            body.replace_range(..1, "x");
            std::fs::write(&agents, &body).unwrap();
            let stale = call(args.clone()).await.unwrap();
            assert_eq!(
                stale.error.unwrap().code,
                shellboy::protocol::ErrorCode::OperationConflict
            );
            args.cursor = None;
            std::fs::write(&agents, [0xff]).unwrap();
            assert_eq!(call(args.clone()).await.unwrap().error.unwrap().code, shellboy::protocol::ErrorCode::IoFailed);
            std::fs::remove_file(&agents).unwrap();
            assert_eq!(
                call(args).await.unwrap().error.unwrap().code,
                shellboy::protocol::ErrorCode::NotFound
            );
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn layer_read_binds_saved_identity_and_distinguishes_launch_sources() {
        crate::test_watchdog::watchdog("exact instruction declaration read", async {
            use shellboy::protocol::{Command, ErrorCode, LayerReadArgs};
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let data = root.join("data");
            std::fs::write(root.join("config.toml"), "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n").unwrap();
            let saved = root.join("saved.md");
            let launch = root.join("launch.md");
            let unrelated = root.join("unrelated.md");
            for (path, text) in [
                (&saved, "current \u{96ea}\r\n"),
                (&launch, "launch"),
                (&unrelated, "not declared"),
            ] {
                std::fs::write(path, text).unwrap();
            }
            let (mut child, (_ready, _stdout)) = start(command(
                root,
                &data,
                &["serve", "--instructions", launch.to_str().unwrap()],
            ))
            .await;
            let list = ok(root, &data, &["layer", "list", "--global"]).await;
            let launched = &list["items"][0];
            let add = [
                "layer",
                "add",
                "--global",
                "--id",
                "saved",
                "--file",
                saved.to_str().unwrap(),
            ];
            let entry = ok(root, &data, &add).await;
            let registration_id = entry["layer"]["registration_id"]
                .as_str()
                .unwrap()
                .to_owned();
            let key = LayerReadArgs {
                thread_id: None,
                owner: None,
                id: "saved".into(),
                launch_provided: false,
                registration_id: Some(registration_id.clone()),
                expected_path: saved.to_str().unwrap().into(),
                cursor: None,
            };
            let call = |args| shellboy::ipc::call(&data, Command::LayerRead(args), None, None);
            assert_eq!(
                call(key.clone()).await.unwrap().result.unwrap()["text"],
                "current \u{96ea}\r\n"
            );
            let mut mismatch = key.clone();
            mismatch.expected_path = unrelated.to_str().unwrap().into();
            assert_eq!(
                call(mismatch).await.unwrap().error.unwrap().code,
                ErrorCode::OperationConflict
            );
            let created = ok(root, &data, &["thread", "create"]).await;
            let mut wrong_scope = key.clone();
            wrong_scope.thread_id = Some(created["thread_id"].as_str().unwrap().into());
            assert_eq!(
                call(wrong_scope).await.unwrap().error.unwrap().code,
                ErrorCode::NotFound
            );
            let registered_launch = LayerReadArgs {
                id: launched["id"].as_str().unwrap().into(),
                owner: Some(launched["owner"].as_str().unwrap().into()),
                expected_path: launch.to_str().unwrap().into(),
                launch_provided: true,
                registration_id: None,
                ..key.clone()
            };
            assert_eq!(
                call(registered_launch).await.unwrap().result.unwrap()["text"],
                "launch"
            );
            std::fs::write(&saved, "a".repeat(8192)).unwrap();
            assert_eq!(
                call(key.clone()).await.unwrap().result.unwrap()["bytes"],
                8192
            );
            std::fs::write(&saved, "a".repeat(8193)).unwrap();
            let over = call(key.clone()).await.unwrap().error.unwrap();
            assert_eq!(over.code, ErrorCode::InputLimit);
            assert_eq!(over.details.unwrap()["reason"], "input_limit");
            std::fs::remove_file(&saved).unwrap();
            std::fs::create_dir(&saved).unwrap();
            assert_eq!(
                call(key.clone())
                    .await
                    .unwrap()
                    .error
                    .unwrap()
                    .details
                    .unwrap()["reason"],
                "not_regular_file"
            );
            std::fs::remove_dir(&saved).unwrap();
            std::fs::write(&saved, "replacement").unwrap();
            ok(
                root,
                &data,
                &[
                    "layer",
                    "remove",
                    "--global",
                    "--id",
                    "saved",
                    "--registration",
                    &registration_id,
                ],
            )
            .await;
            assert_eq!(
                call(key.clone()).await.unwrap().error.unwrap().code,
                ErrorCode::NotFound
            );
            ok(root, &data, &add).await;
            assert_eq!(
                call(key.clone()).await.unwrap().error.unwrap().code,
                ErrorCode::OperationConflict
            );
            let literal = ok(
                root,
                &data,
                &[
                    "layer",
                    "add",
                    "--global",
                    "--id",
                    "literal",
                    "--text",
                    "literal body",
                ],
            )
            .await;
            let literal = LayerReadArgs {
                id: "literal".into(),
                registration_id: Some(literal["layer"]["registration_id"].as_str().unwrap().into()),
                ..key
            };
            assert_eq!(
                call(literal).await.unwrap().error.unwrap().code,
                ErrorCode::InvalidArgument
            );
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn launch_instruction_order_and_saved_provenance_survive_restart() {
        crate::test_watchdog::watchdog("launch instruction capture and replay", async {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            let data = root.join("data");
            let config = root.join("config.toml");
            let moved = root.join("moved.md");
            let ordinary = root.join("ordinary.md");
            std::fs::write(&moved, "moved layer witness").unwrap();
            std::fs::write(&ordinary, "ordinary layer witness").unwrap();
            let (url, mut provider, proxy) = crate::runtime_features::proxy().await;
            let saved = format!(
                "# preserved\ndefault_connection='fixture'\ndefault_model='fixture'\nextra_instructions=[{}]\n[connections.fixture]\nbase_url={url:?}\nresponse_max_retries=0\n",
                toml::Value::String(moved.to_str().unwrap().into()),
            );
            std::fs::write(&config, &saved).unwrap();
            let file = root.join("instruction.md");
            std::fs::write(&file, "launch instructions\n").unwrap();
            let missing = root.join("missing.md");
            let assert_capture = |details: &Value| {
                let extra = details["instruction_sources"]["extra"].as_array().unwrap();
                let launch_file = extra.iter().find(|entry| entry["path"] == json!(file)).unwrap();
                assert_eq!(launch_file["launch_provided"], true);
                let ordinary_file = extra.iter().find(|entry| entry["path"] == json!(ordinary)).unwrap();
                assert_eq!(ordinary_file["owner"], "launch");
                assert!(ordinary_file.get("launch_provided").is_none());
                let warning = details["instruction_warnings"].as_array().unwrap().iter()
                    .find(|warning| warning["path"] == json!(missing)).unwrap();
                assert_eq!(warning["reason"], "not_found");
                assert_eq!(warning["launch_provided"], true);
            };
            let mut owner = command(
                root,
                &data,
                &[
                    "serve",
                    "--instructions",
                    file.to_str().unwrap(),
                    "--instructions",
                    missing.to_str().unwrap(),
                ],
            );
            // Winsock can expand %SystemRoot% when loading its provider DLL.
            #[cfg(windows)]
            owner.env(
                "SystemRoot",
                std::env::var_os("SystemRoot").expect("Windows test host has SystemRoot"),
            );
            // Clearing the environment does not disable OS proxy discovery.
            owner.env("NO_PROXY", "127.0.0.1");
            let (mut child, (_ready, _stdout)) = start(owner).await;
            ok(root, &data, &[
                "layer", "add", "--global", "--id", "ordinary", "--owner", "launch",
                "--file", ordinary.to_str().unwrap(),
            ]).await;
            let mut cursor = None;
            let mut launch_id = None;
            for (path, launched) in [(&moved, false), (&file, true), (&missing, true), (&ordinary, false)] {
                let mut args = vec!["layer", "list", "--global", "--limit", "1"];
                if let Some(cursor) = cursor.as_deref() { args.extend(["--cursor", cursor]); }
                let page = ok(root, &data, &args).await;
                let entry = &page["items"][0];
                assert_eq!(entry["source"]["path"], json!(path));
                assert_eq!(entry["launch_provided"] == true, launched);
                assert_eq!(entry["read_only"], launched);
                if path == &file { launch_id = entry["id"].as_str().map(str::to_owned); }
                cursor = page["next_cursor"].as_str().map(str::to_owned);
            }
            assert!(cursor.is_none());
            let created = ok(root, &data, &["thread", "create"]).await;
            let thread = created["thread_id"].as_str().unwrap();
            ok(root, &data, &["message", "send", "--thread", thread, "--text", "launch order witness"]).await;
            eprintln!("launch witness: waiting for the provider request");
            let conditions = json!([{"type":"thread_settled","thread_ids":[thread],"states":["recovery_wait","failed","stopped"]}]).to_string();
            let wait_args = ["wait", "--conditions-json", &conditions, "--timeout-ms", "600000"];
            let call = tokio::select! {
                call = provider.recv() => call.expect("loopback provider closed without a request"),
                result = ok(root, &data, &wait_args) => {
                    let status = ok(root, &data, &["status", "--thread", thread, "--all"]).await;
                    panic!("Turn did not reach the loopback provider: {result}; scoped status: {status}");
                }
            };
            let developer = call.body["input"].as_array().unwrap().iter()
                .filter(|item| item["role"] == "developer")
                .filter_map(|item| item["content"][0]["text"].as_str())
                .collect::<Vec<_>>().join("\n");
            let positions = ["moved layer witness", "launch instructions", "ordinary layer witness"]
                .map(|marker| developer.find(marker).unwrap_or_else(|| panic!("missing {marker}: {developer}")));
            assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
            call.reply.send((200, crate::runtime_features::answer("done"))).unwrap();
            let details = ok(root, &data, &["thread", "get", "--thread", thread]).await;
            assert_capture(&details);
            let status = ok(root, &data, &["status", "--all"]).await;
            let run = status["items"].as_array().unwrap().iter()
                .find(|item| item["kind"] == "run" && item["thread_id"] == thread).unwrap();
            assert_eq!(run["instruction_warning_count"], 1);
            assert!(run.get("instruction_warnings").is_none());
            let launch_id = launch_id.unwrap();
            ok(root, &data, &["layer", "update", "--global", "--owner", "launch", "--id", &launch_id, "--enabled", "false"]).await;
            let another = ok(root, &data, &["thread", "create"]).await;
            let another = another["thread_id"].as_str().unwrap();
            ok(root, &data, &["message", "send", "--thread", another, "--text", "disabled launch witness"]).await;
            let next = provider.recv().await.expect("loopback provider closed without the second request");
            let developer = next.body["input"].as_array().unwrap().iter()
                .filter(|item| item["role"] == "developer")
                .filter_map(|item| item["content"][0]["text"].as_str())
                .collect::<Vec<_>>().join("\n");
            assert!(developer.contains("ordinary layer witness"));
            assert!(!developer.contains("launch instructions"));
            next.reply.send((200, crate::runtime_features::answer("done"))).unwrap();
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
            let (mut child, (_ready, _stdout)) = start(command(root, &data, &["serve"])).await;
            let listed = ok(root, &data, &["layer", "list", "--global"]).await;
            let retained = listed["items"].as_array().unwrap().iter()
                .map(|entry| entry["source"]["path"].clone()).collect::<Vec<_>>();
            assert_eq!(retained, [json!(moved), json!(ordinary)]);
            let historical = ok(root, &data, &["thread", "get", "--thread", thread]).await;
            assert_capture(&historical);
            proxy.abort();
            ok(root, &data, &["shutdown"]).await;
            assert!(child.wait().await.unwrap().success());
            assert_eq!(std::fs::read_to_string(config).unwrap(), saved);
        }).await.unwrap();
    }
}

#[tokio::test]
async fn cli_delete_set_previews_and_deletes_only_the_confirmed_threads() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(
        &config,
        "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n",
    )
    .unwrap();
    let data = root.path().join("data");
    let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.start().await.unwrap();
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let cli = async |args: &[&str], success: bool| {
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .kill_on_drop(true)
            .env_clear()
            .current_dir(root.path())
            .arg("--config")
            .arg(&config)
            .arg("--data-dir")
            .arg(&data)
            .args(args)
            .output()
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), success, "{args:?}: {value}");
        assert_eq!(value["ok"], success, "{args:?}: {value}");
        value
    };
    let create = async |args: &[&str]| {
        cli(args, true).await["result"]["thread_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    crate::test_watchdog::watchdog("exact-set deletion through the CLI", async {
        let a = create(&["thread", "create"]).await;
        let b = create(&["thread", "create"]).await;
        let child = create(&["thread", "create", "--parent-thread", &a]).await;
        let sorted_ids = |items: &Value, field: Option<&str>| {
            let mut ids: Vec<_> = items
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    field
                        .map_or(item, |key| &item[key])
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect();
            ids.sort_unstable();
            ids
        };
        let mut selected = [a.clone(), b.clone()];
        selected.sort_unstable();
        let preview = cli(&["thread", "delete-set", "--preview", &b, &a], true).await;
        let result = &preview["result"];
        assert_eq!(sorted_ids(&result["thread_ids"], None), selected);
        assert_eq!(sorted_ids(&result["targets"], Some("thread_id")), selected);
        assert_eq!(result["deletable_now"], true);
        let marker = result["preview_marker"].to_string();
        let prefix = cli(&["thread", "delete-set", "--preview", &a[..8]], false).await;
        assert_eq!(prefix["error"]["code"], "thread_not_found");
        let duplicate = cli(&["thread", "delete-set", "--preview", &a, &a], false).await;
        assert_eq!(duplicate["error"]["code"], "invalid_argument");
        let stale = cli(
            &["thread", "delete-set", "--confirm", &marker, &a, &child],
            false,
        )
        .await;
        assert_eq!(stale["error"]["code"], "preview_stale");
        let existing = cli(&["thread", "list"], true).await;
        let mut all = [a.clone(), b.clone(), child.clone()];
        all.sort_unstable();
        assert_eq!(
            sorted_ids(&existing["result"]["items"], Some("thread_id")),
            all
        );
        let confirmed = cli(
            &["thread", "delete-set", "--confirm", &marker, &a, &b],
            true,
        )
        .await;
        assert_eq!(confirmed["result"]["accepted"], true);
        let remaining = cli(&["thread", "list"], true).await;
        let threads = remaining["result"]["items"].as_array().unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0]["thread_id"], child);
    })
    .await
    .unwrap();
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    serving.await.unwrap();
}

#[test]
fn welcome_banner_matches_the_binary_product_version() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    let version = std::str::from_utf8(&output.stdout).unwrap();
    let (product, _) = version.split_once(" (protocol ").unwrap();
    assert_eq!(shellboy_tui::welcome::version_banner().content, product);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handler_connect_relays_native_envelopes_in_order() {
    use shellboy::protocol::{ApiError, Command, ErrorCode, Request, Response};
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let (send, mut incoming) = tokio::sync::mpsc::channel(4);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let endpoint: shellboy::app::Endpoint = serde_json::from_slice(
        &std::fs::read(owner.loaded.data_dir.join("endpoint.json")).unwrap(),
    )
    .unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .args(["handler", "connect"])
        .env("SHELLBOY_DATA_DIR", &owner.loaded.data_dir)
        .env("SHELLBOY_INSTANCE_ID", &endpoint.instance_id)
        .env_remove("SHELLBOY_SOCKET")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    let expected = Request::new(
        "relay-append",
        Command::AgentTurnAppend(shellboy_protocol::agent::AppendArgs {
            handler: shellboy_protocol::agent::HandlerKey {
                connection: "fixture".into(),
                token: uuid::Uuid::new_v4().to_string(),
            },
            attempt_id: uuid::Uuid::new_v4().to_string(),
            update: shellboy_protocol::agent::Update::Text {
                delta: "one\ntwo".into(),
            },
        }),
    );
    let mut qualified = expected.clone();
    qualified.operation_id = format!("{}:relay-append", owner.operation_epoch.current());
    let mut stale = expected.clone();
    stale.operation_id = format!("{}.previous:relay-append", endpoint.instance_id);
    let Command::AgentTurnAppend(append) = &expected.command else {
        unreachable!()
    };
    // The listener admits only a live handler slot's requests (#738).
    let slot = owner.handler_slot_fixture(&append.handler.token);
    let nonce = uuid::Uuid::new_v4().to_string();
    let uncertain = Request::new(
        "lost-launch",
        Command::AgentProcessIssue(shellboy_protocol::agent::ProcessIssueArgs {
            handler: append.handler.clone(),
            attempt_id: append.attempt_id.clone(),
            launch_id: nonce.clone(),
        }),
    );
    let epoch = owner.operation_epoch.current();
    let issued_operation = format!("{epoch}:lost-launch");
    let issued_launch = format!("{epoch}:{nonce}");
    let mut wrong_version = expected.clone();
    wrong_version.protocol_version += 1;
    wrong_version.operation_id = "version-check".into();
    let peer = async {
        let item: shellboy::ipc::Invocation = incoming.recv().await.unwrap();
        assert_eq!(item.request, qualified);
        item.reply
            .send(Response::success(
                qualified.operation_id.clone(),
                serde_json::json!({"kind":"accepted"}),
            ))
            .unwrap();
        let item = incoming.recv().await.unwrap();
        assert_eq!(item.request, qualified);
        item.reply
            .send(Response::success(
                qualified.operation_id.clone(),
                serde_json::json!({"kind":"accepted"}),
            ))
            .unwrap();
        let item = incoming.recv().await.unwrap();
        assert_eq!(item.request, stale);
        item.reply
            .send(Response::failure(
                stale.operation_id.clone(),
                ApiError::new(ErrorCode::OperationExpired, "fixture stale epoch"),
            ))
            .unwrap();
        let item = incoming.recv().await.unwrap();
        let mut sent = uncertain.clone();
        sent.operation_id.clone_from(&issued_operation);
        let Command::AgentProcessIssue(args) = &mut sent.command else {
            unreachable!()
        };
        args.launch_id.clone_from(&issued_launch);
        assert_eq!(item.request, sent);
        // The native exchange must reject a response not correlated to the sent ID.
        item.reply
            .send(Response::success(
                "another-operation",
                serde_json::json!({}),
            ))
            .unwrap();
    };
    let handler = async {
        let write = async |input: &mut tokio::process::ChildStdin, request: &Request| {
            input
                .write_all(&serde_json::to_vec(request).unwrap())
                .await
                .unwrap();
            input.write_all(b"\n").await.unwrap();
        };
        input.write_all(b"{\n").await.unwrap();
        write(&mut input, &wrong_version).await;
        write(&mut input, &expected).await;
        let mut read = async || -> Response<Value> {
            serde_json::from_str(&replies.next_line().await.unwrap().unwrap()).unwrap()
        };
        assert_eq!(read().await.error.unwrap().code, ErrorCode::InvalidArgument);
        let version = read().await;
        assert_eq!(version.operation_id, "version-check");
        let error = version.error.unwrap();
        assert_eq!(error.code, ErrorCode::ProtocolMismatch);
        let details = error.details.unwrap();
        assert_eq!(details["operation_id"], "version-check");
        assert_eq!(details["request_may_have_been_applied"], false);
        let accepted = read().await;
        assert!(accepted.ok, "{:?}", accepted.error);
        assert_eq!(accepted.result.as_ref().unwrap()["kind"], "accepted");
        let mut replay = expected.clone();
        replay.operation_id = accepted.operation_id.clone();
        write(&mut input, &replay).await;
        assert_eq!(read().await, accepted);
        write(&mut input, &stale).await;
        write(&mut input, &uncertain).await;
        drop(input);
        let refused = read().await;
        assert_eq!(refused.operation_id, stale.operation_id);
        assert_eq!(refused.error.unwrap().code, ErrorCode::OperationExpired);
        let lost = read().await;
        assert_eq!(lost.operation_id, issued_operation);
        let error = lost.error.unwrap();
        let details = error.details.unwrap();
        assert_eq!(details["operation_id"], issued_operation);
        assert_eq!(details["launch_id"], issued_launch);
        assert_eq!(details["request_may_have_been_applied"], true);
        assert!(replies.next_line().await.unwrap().is_none());
        assert!(child.wait().await.unwrap().success());
    };
    crate::test_watchdog::watchdog("handler relay completes", async {
        tokio::join!(peer, handler);
    })
    .await
    .expect("handler relay did not complete");
    drop(slot);
    server.shutdown().await.unwrap();
    assert!(incoming.recv().await.is_none(), "unexpected relay request");
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn file_read_pages_are_bounded_and_identity_checked_by_the_native_owner() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use shellboy::protocol::{Command as Wire, FilePage, FileReadArgs, MAX_FRAME_BYTES};
    use std::{io::Write, process::Stdio};
    use tokio::io::BufReader;

    crate::test_watchdog::watchdog("native file.read pages", async {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let config = root.path().join("config.toml");
        std::fs::write(&config, CLI_OWNER_CONFIG).unwrap();
        let cli = || {
            let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
            cmd.env_clear()
                .kill_on_drop(true)
                .current_dir(root.path())
                .arg("--data-dir")
                .arg(&data)
                .arg("--config")
                .arg(&config);
            cmd
        };
        let mut owner = cli()
            .arg("serve")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(owner.stdout.take().unwrap());
        crate::serve_stdout::wait_for_serve_ready(&mut stdout).await;

        let work = root.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let path = work.join("bytes.bin");
        let bytes: Vec<_> = (0..MAX_FRAME_BYTES + 1).map(|i| (i % 251) as u8).collect();
        let tail = b"\x00\xffend";
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(&bytes).unwrap();
        file.write_all(tail).unwrap();
        drop(file);
        let created = cli()
            .args(["thread", "create", "--cwd"])
            .arg(&work)
            .output()
            .await
            .unwrap();
        assert!(created.status.success(), "{created:?}");
        let created: Value = serde_json::from_slice(&created.stdout).unwrap();
        let thread = created["result"]["thread_id"].as_str().unwrap();
        let first = cli()
            .args(["file", "read", "bytes.bin", "--thread", thread])
            .output()
            .await
            .unwrap();
        assert!(first.status.success(), "{}", first.status);
        let response: shellboy::protocol::Response<Value> =
            serde_json::from_slice(&first.stdout).unwrap();
        let page: FilePage = serde_json::from_value(response.result.unwrap()).unwrap();
        assert_eq!(page.identity.size, (bytes.len() + tail.len()) as u64);
        let next = page.next_offset.unwrap() as usize;
        assert!(next < bytes.len());
        assert_eq!(STANDARD.decode(&page.bytes_base64).unwrap(), bytes[..next]);

        let args = FileReadArgs {
            path: path.to_str().unwrap().to_owned(),
            offset: page.next_offset.unwrap(),
            expected: Some(page.identity.clone()),
        };
        let call = |args| shellboy::ipc::call(&data, Wire::FileRead(args), None, None);
        let expected_tail = [&bytes[next..], tail].concat();
        let mut decoded = Vec::new();
        let mut continuation = args.clone();
        loop {
            let reply = call(continuation.clone()).await.unwrap();
            let page: FilePage = serde_json::from_value(reply.result.unwrap()).unwrap();
            assert_eq!(page.identity, args.expected.clone().unwrap());
            decoded.extend(STANDARD.decode(page.bytes_base64).unwrap());
            assert!(decoded.len() <= expected_tail.len());
            let Some(offset) = page.next_offset else {
                break;
            };
            assert!(offset > continuation.offset);
            assert_eq!(offset, (next + decoded.len()) as u64);
            continuation.offset = offset;
        }
        assert_eq!(decoded, expected_tail);

        // Replacement has the same size. The path now names a different file.
        let replacement = work.join("replacement");
        std::fs::File::create(&replacement)
            .unwrap()
            .set_len(page.identity.size)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        let conflict = call(args.clone()).await.unwrap().error.unwrap();
        assert_eq!(
            conflict.code,
            shellboy::protocol::ErrorCode::OperationConflict
        );
        assert_eq!(conflict.details.unwrap()["reason"], "file_changed");
        let refusal = call(FileReadArgs {
            path: work.to_str().unwrap().into(),
            offset: 0,
            expected: None,
        })
        .await
        .unwrap()
        .error
        .unwrap();
        assert_eq!(
            refusal.code,
            shellboy::protocol::ErrorCode::TargetUnavailable
        );
        let invalid = call(FileReadArgs {
            expected: None,
            ..args
        })
        .await
        .unwrap_err();
        assert_eq!(invalid.code, shellboy::protocol::ErrorCode::InvalidArgument);

        assert!(
            cli()
                .arg("shutdown")
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert!(owner.wait().await.unwrap().success());
    })
    .await
    .unwrap();
}

#[test]
fn agent_auth_label_check_child() {
    use shellboy::protocol::Command;
    use shellboy_protocol::agent::{
        AuthState, Capabilities, CheckFinishArgs, CheckReport, HandlerKey, WaitArgs,
    };
    let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
        return;
    };
    let connection = std::env::var("SHELLBOY_AGENT_CONNECTION").unwrap();
    let auth_label = match connection.as_str() {
        "labeled" => Some("Fixture API Route".into()),
        "unlabeled" => None,
        other => panic!("unexpected connection {other}"),
    };
    let handler = HandlerKey { connection, token };
    let data = std::path::PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let check = shellboy::ipc::call(
                &data,
                Command::AgentTurnWait(WaitArgs {
                    input: false,
                    handler: handler.clone(),
                    attempt_id: None,
                }),
                None,
                None,
            )
            .await
            .unwrap()
            .result
            .unwrap();
            assert_eq!(check["stage"], "handshake");
            let receipt = shellboy::ipc::call(
                &data,
                Command::AgentCheckFinish(CheckFinishArgs {
                    handler,
                    check_id: check["check_id"].as_str().unwrap().into(),
                    report: CheckReport::Handshake {
                        launchable: true,
                        protocol_supported: true,
                        auth: AuthState::SignedIn,
                        auth_label,
                        capabilities: Capabilities::default(),
                        launch_failure: None,
                    },
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert_eq!(receipt.result.unwrap()["kind"], "reported");
        });
}

#[tokio::test]
async fn connection_test_prints_optional_agent_auth_label() {
    crate::test_watchdog::watchdog("agent auth label in connection test", async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let data = root.path().join("data");
        let argv = serde_json::to_string(&[
            std::env::current_exe().unwrap().to_str().unwrap(), "--exact", "cli_process::agent_auth_label_check_child",
        ]).unwrap();
        std::fs::write(&config, format!("default_connection='labeled'\ndefault_model='synthetic'\n[connections.labeled]\nkind='agent'\nhandler.command={argv}\n[connections.unlabeled]\nkind='agent'\nhandler.command={argv}\n")).unwrap();
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        for (connection, label) in [("labeled", Some("Fixture API Route")), ("unlabeled", None)] {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
                .kill_on_drop(true)
                .arg("--data-dir").arg(&data)
                .args(["connection", "test", "--connection", connection])
                .output().await.unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
            let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
            let result = &printed["result"];
            assert_eq!(result["disposition"], "reported");
            assert_eq!(result["auth"], "signed_in");
            assert_eq!(result.get("auth_label"), label.map(Value::from).as_ref());
        }
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }).await.unwrap();
}
