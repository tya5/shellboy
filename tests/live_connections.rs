//! Stage C uses synthetic owners and HTTP request/reply barriers, never timing sleeps.
use crate::runtime_features::{answer, incoming, owner, proxy, request, send, settled, thread};
use serde_json::{Value, json};
use shellboy::{
    control::Control,
    protocol::{
        Command, ConfigChange, ConfigGetArgs, ConfigSetArgs, CredentialsSetArgs, ErrorCode,
        EventsWaitArgs, IndexArgs, LayerArgs, LayerListArgs, Request, ThreadCreateArgs,
    },
};
use std::sync::Arc;

fn change(field: &str, value: Value) -> ConfigChange {
    ConfigChange {
        field: field.into(),
        value: Some(value),
    }
}
async fn edit(control: &Arc<Control>, changes: Vec<ConfigChange>) -> Value {
    let got = request(control, Command::ConfigGet(ConfigGetArgs {})).await;
    request(
        control,
        Command::ConfigSet(ConfigSetArgs {
            expected_hash: Some(got["file"]["content_hash"].as_str().unwrap().into()),
            changes,
        }),
    )
    .await
}
async fn named_thread(control: &Arc<Control>, name: &str) -> String {
    request(
        control,
        Command::ThreadCreate(ThreadCreateArgs {
            connection: Some(name.into()),
            model: Some("fixture".into()),
            agents: None,
            cwd: None,
            effort: None,
            parent_thread_id: None,
        }),
    )
    .await["thread_id"]
        .as_str()
        .unwrap()
        .into()
}
// A completed Turn may still belong to a live Run until the driver's final boundary.
// Subscribe before observing SQL so a fast Run-end notification cannot be lost.
async fn completed_run(control: &Arc<Control>, thread: &str) {
    settled(control, thread).await;
    let mut events = control.subscribe();
    loop {
        let target = thread.to_owned();
        let complete = control.store.database.call(move |db| Ok(db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM run WHERE thread_id=?1 AND state IN ('live','stopping'))",
            [target], |r|r.get::<_,bool>(0))?)).await.unwrap();
        if complete {
            return;
        }
        match events.recv().await {
            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(error) => panic!("Run completion stream closed: {error}"),
        }
    }
}
async fn recovery(control: &Arc<Control>, thread: &str) -> Value {
    settled(control, thread).await;
    let target = thread.to_owned();
    control.store.database.call(move |db| {
        let (state, reason): (String, String) = db.query_row(
            "SELECT state,recovery_reason_json FROM turn WHERE thread_id=?1 ORDER BY rowid DESC LIMIT 1",
            [target], |row| Ok((row.get(0)?, row.get(1)?)))?;
        assert_eq!(state, "recovery_wait");
        Ok(serde_json::from_str(&reason).unwrap())
    }).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_swap_during_request_and_defaults_apply_without_restart() {
    crate::test_watchdog::watchdog("live connections swap", async {
        let root = tempfile::tempdir().unwrap();
        let (old_url, mut old_receive, old_server) = proxy().await;
        let (new_url, mut new_receive, new_server) = proxy().await;
        let owner = owner(root.path(), &old_url).await;
        let control = Control::new(&owner, root.path().into());
        let existing = thread(&control).await;
        send(&control, &existing, "old request").await;
        let pending = incoming(&control, &mut old_receive).await;
        let changed = edit(
            &control,
            vec![
                change("connections.fixture.base_url", json!(new_url)),
                change("connections.next", json!({"base_url":new_url})),
                change("default_connection", json!("next")),
                change("default_model", json!("new-model")),
            ],
        )
        .await;
        assert_eq!(changed["restart_required"], false);
        assert_eq!(changed["applied_to_running_owner"], true);
        for entry in changed["changes"].as_array().unwrap() {
            assert_eq!(entry["restart_required"], false, "{entry}");
            assert_eq!(entry["applied_to_running_owner"], true, "{entry}");
        }
        pending
            .reply
            .send((200, answer("old client completed")))
            .unwrap();
        completed_run(&control, &existing).await;
        // The existing Thread keeps its chosen model, but its next POST uses the new endpoint.
        send(&control, &existing, "new request").await;
        let next = incoming(&control, &mut new_receive).await;
        assert_eq!(next.body["model"], "fixture");
        assert!(next.body.to_string().contains("old client completed"));
        next.reply
            .send((200, answer("new client completed")))
            .unwrap();
        completed_run(&control, &existing).await;
        let fresh = thread(&control).await;
        send(&control, &fresh, "new defaults").await;
        let next = incoming(&control, &mut new_receive).await;
        assert_eq!(next.body["model"], "new-model");
        next.reply
            .send((200, answer("new defaults completed")))
            .unwrap();
        completed_run(&control, &fresh).await;
        let got = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        assert_eq!(got["loaded"]["values"]["default_connection"], "next");
        assert_eq!(got["loaded"]["values"]["default_model"], "new-model");
        assert_eq!(
            got["loaded"]["values"]["connections"]["fixture"]["base_url"],
            new_url
        );
        assert_eq!(got["differing_fields"], json!([]));
        assert_eq!(got["restart"]["all_fields_require_restart"], false);
        // Byte hashes still honestly distinguish the startup file from its edited bytes.
        assert_eq!(got["differs"], true);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        old_server.abort();
        new_server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_removal_during_run_preserves_response_and_recovers_without_panic() {
    crate::test_watchdog::watchdog("live connections removal", async {
        for status in [200, 500] {
            let root = tempfile::tempdir().unwrap();
            let (url, mut receive, server) = proxy().await;
            let owner = owner(root.path(), &url).await;
            let control = Control::new(&owner, root.path().into());
            edit(&control, vec![change("connections.transient", json!({"base_url":url,"response_max_retries":1,"response_retry_max_delay_ms":10}))]).await;
            let target = named_thread(&control, "transient").await;
            send(&control, &target, "preserved input").await;
            let pending = incoming(&control, &mut receive).await;
            edit(&control, vec![ConfigChange { field:"connections.transient".into(), value:None }]).await;
            pending.reply.send((status, if status == 200 { answer("preserved response") }
                else { json!({"error":{"message":"synthetic server failure"}}) })).unwrap();
            if status == 500 {
                // The Run retains both its client and retry policy despite removal.
                let retry = incoming(&control, &mut receive).await;
                retry.reply.send((200, answer("retained Run client completed"))).unwrap();
            }
            completed_run(&control, &target).await;
            let id = target.clone();
            let state: String = control.store.database.call(move |db| Ok(db.query_row(
                "SELECT state FROM turn WHERE thread_id=?1 ORDER BY rowid DESC LIMIT 1", [id], |r|r.get(0))?)).await.unwrap();
            assert_eq!(state, "completed");
            send(&control, &target, "new Run needs explicit recovery").await;
            assert_eq!(recovery(&control, &target).await["code"], "config_invalid");
            let id = target.clone();
            let (attempts, retained): (i64, bool) = control.store.database.call(move |db| Ok((
                db.query_row("SELECT count(*) FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE t.thread_id=?1", [&id], |r|r.get(0))?,
                db.query_row("SELECT EXISTS(SELECT 1 FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.payload_json LIKE '%preserved input%')", [&id], |r|r.get(0))?
            ))).await.unwrap();
            assert_eq!(attempts, if status == 500 { 2 } else { 1 }, "only the original Run can send");
            assert!(retained);
            assert!(receive.try_recv().is_err());
            control.shutdown().await.unwrap(); owner.shutdown().await.unwrap(); server.abort();
        }
    }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_config_and_credentials_writes_are_serialized() {
    crate::test_watchdog::watchdog("live connections credentials", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, server) = proxy().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        let got = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        let set_config = request(
            &control,
            Command::ConfigSet(ConfigSetArgs {
                expected_hash: Some(got["file"]["content_hash"].as_str().unwrap().into()),
                changes: vec![
                    change("default_model", json!("concurrent-model")),
                    change(
                        "connections.fixture.headers",
                        json!({"X-Synthetic":"updated"}),
                    ),
                ],
            }),
        );
        let set_key = request(
            &control,
            Command::CredentialsSet(CredentialsSetArgs {
                connection: "fixture".into(),
                value: "synthetic-stage-c-key".into(),
            }),
        );
        let (written, key) = tokio::join!(set_config, set_key);
        assert_eq!(written["restart_required"], false);
        assert!(!key.to_string().contains("synthetic-stage-c-key"));
        let got = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        assert_eq!(got["loaded"]["credential_source"]["fixture"], "stored");
        assert_eq!(got["loaded"]["values"]["default_model"], "concurrent-model");
        assert_eq!(got["differing_fields"], json!([]));
        let target = thread(&control).await;
        send(&control, &target, "after both writes").await;
        let next = incoming(&control, &mut receive).await;
        assert_eq!(next.body["model"], "concurrent-model");
        next.reply
            .send((200, answer("concurrent writes complete")))
            .unwrap();
        completed_run(&control, &target).await;
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_default_deletion_is_rejected_before_writing() {
    crate::test_watchdog::watchdog("live connections default deletion", async {
        let root = tempfile::tempdir().unwrap();
        let owner = owner(root.path(), "http://127.0.0.1:1/v1").await;
        let control = Control::new(&owner, root.path().into());
        let got = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        let bytes = std::fs::read(root.path().join("config.toml")).unwrap();
        let response = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::ConfigSet(ConfigSetArgs {
                    expected_hash: Some(got["file"]["content_hash"].as_str().unwrap().into()),
                    changes: vec![
                        ConfigChange {
                            field: "default_connection".into(),
                            value: None,
                        },
                        ConfigChange {
                            field: "connections.fixture".into(),
                            value: None,
                        },
                    ],
                }),
            ))
            .await;
        let error = response.error.unwrap();
        assert_eq!(error.code, ErrorCode::ConfigInvalid);
        assert_eq!(error.details.unwrap()["written"], false);
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            bytes
        );
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_catalog_removal_keeps_its_start_generation() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::oneshot,
    };
    crate::test_watchdog::watchdog("live catalog generation", async {
        let root = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let (started, admitted) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
                assert!(head.len() < 16 * 1024);
            }
            assert!(String::from_utf8(head).unwrap().starts_with("GET /v1/models "));
            started.send(()).unwrap();
            released.await.unwrap();
            let body = r#"{"data":[{"id":"catalog-model"}]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        });
        let owner = owner(root.path(), "http://127.0.0.1:1/v1").await;
        let control = Control::new(&owner, root.path().into());
        edit(&control, vec![change("connections.catalog", json!({"base_url":url,"api":"chat_completions"}))]).await;
        let pending_control = control.clone();
        let pending = tokio::spawn(async move {
            request(&pending_control, Command::ModelList(shellboy::protocol::ModelListArgs {
                connection:Some("catalog".into()), thread_id:None,
            })).await
        });
        admitted.await.unwrap();
        edit(&control,vec![ConfigChange {field:"connections.catalog".into(),value:None}]).await;
        release.send(()).unwrap();
        let result = pending.await.unwrap();
        assert_eq!(result["connection"],"catalog");
        assert_eq!(result["api"],"chat_completions");
        assert_eq!(result["models"],json!(["catalog-model"]));
        let missing=control.request(Request::new(format!("{}:{}",control.store.operation_epoch.current(),uuid::Uuid::new_v4()),
            Command::ModelList(shellboy::protocol::ModelListArgs {connection:Some("catalog".into()),thread_id:None}))).await;
        assert_eq!(missing.error.unwrap().code,ErrorCode::ConfigInvalid);
        server.await.unwrap();
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();
    }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_run_keeps_endpoint_body_and_retry_policy_across_tool_loop() {
    crate::test_watchdog::watchdog("live Run generation", async {
        let root = tempfile::tempdir().unwrap();
        let (old_url, mut old_receive, old_server) = proxy().await;
        let (new_url, mut new_receive, new_server) = proxy().await;
        let owner = owner(root.path(), &old_url).await;
        let control = Control::new(&owner, root.path().into());
        edit(
            &control,
            vec![
                change("connections.fixture.response_max_retries", json!(1)),
                change(
                    "connections.fixture.extra_body",
                    json!({"synthetic_generation":"old"}),
                ),
            ],
        )
        .await;
        let target = thread(&control).await;
        send(&control, &target, "keep one Run generation").await;
        let first = incoming(&control, &mut old_receive).await;
        assert_eq!(first.body["synthetic_generation"], "old");
        edit(
            &control,
            vec![
                change("connections.fixture.base_url", json!(new_url)),
                change(
                    "connections.fixture.extra_body",
                    json!({"synthetic_generation":"new"}),
                ),
                change("connections.fixture.response_max_retries", json!(0)),
            ],
        )
        .await;
        first
            .reply
            .send((
                200,
                json!({"id":"tool-generation","status":"completed","output":[{
                    "type":"function_call","call_id":"generation-tool","name":"shell",
                    "arguments":json!({"command":"echo synthetic-generation-tool"}).to_string()
                }]}),
            ))
            .unwrap();
        let continued = incoming(&control, &mut old_receive).await;
        assert_eq!(continued.body["synthetic_generation"], "old");
        assert!(
            continued
                .body
                .to_string()
                .contains("synthetic-generation-tool")
        );
        continued
            .reply
            .send((500, json!({"error":{"message":"synthetic retry"}})))
            .unwrap();
        let retry = incoming(&control, &mut old_receive).await;
        assert_eq!(retry.body["synthetic_generation"], "old");
        retry.reply.send((200, answer("old Run finished"))).unwrap();
        completed_run(&control, &target).await;
        assert!(new_receive.try_recv().is_err());
        send(&control, &target, "new Run gets new generation").await;
        let fresh = incoming(&control, &mut new_receive).await;
        assert_eq!(fresh.body["synthetic_generation"], "new");
        fresh.reply.send((200, answer("new Run finished"))).unwrap();
        completed_run(&control, &target).await;
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        old_server.abort();
        new_server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_connections_run_pins_proactive_threshold_and_summary_endpoint() {
    crate::test_watchdog::watchdog("live Run summary generation", async {
        let root=tempfile::tempdir().unwrap();
        let (old_url,mut old_receive,old_server)=proxy().await;
        let (new_url,mut new_receive,new_server)=proxy().await;
        let owner=owner(root.path(),&old_url).await;
        let control=Control::new(&owner,root.path().into());
        edit(&control,vec![change("connections.fixture.auto_at_tokens",json!(100)),
            change("connections.fixture.extra_body",json!({"synthetic_generation":"old"}))]).await;
        let target=thread(&control).await;
        for _ in 0..2 {
            send(&control,&target,"seed summary history").await;
            let mut done=answer("saved prefix");
            done["usage"]=json!({"input_tokens":50,"output_tokens":1});
            incoming(&control,&mut old_receive).await.reply.send((200,done)).unwrap();
            completed_run(&control,&target).await;
        }
        send(&control,&target,"tool before proactive summary").await;
        let pending=incoming(&control,&mut old_receive).await;
        edit(&control,vec![change("connections.fixture.base_url",json!(new_url)),
            change("connections.fixture.auto_at_tokens",json!(0)),
            change("connections.fixture.extra_body",json!({"synthetic_generation":"new"}))]).await;
        pending.reply.send((200,json!({"id":"summary-trigger","status":"completed",
            "usage":{"input_tokens":150,"output_tokens":1},"output":[{"type":"function_call",
                "call_id":"summary-tool","name":"shell","arguments":json!({"command":"echo synthetic-summary-tool"}).to_string()}]}))).unwrap();
        let mut summaries=0;
        let mut run_completed=false;
        for _ in 0..6 {
            let next=incoming(&control,&mut old_receive).await;
            assert_eq!(next.body["synthetic_generation"],"old");
            if next.body["tools"]==json!([]) {
                summaries+=1;
                next.reply.send((200,answer("Synthetic summary. User instructions to keep: none."))).unwrap();
            } else {
                // The pinned Summary is background work and may arrive after the
                // current Run's final Ordinary response has already completed.
                let mut done=answer("old Run complete");done["usage"]=json!({"input_tokens":10,"output_tokens":1});
                next.reply.send((200,done)).unwrap();
                completed_run(&control,&target).await;
                run_completed=true;
                break;
            }
        }
        if summaries==0 {
            let late=incoming(&control,&mut old_receive).await;
            assert_eq!(late.body["synthetic_generation"],"old");
            assert_eq!(late.body["tools"],json!([]),"the already-admitted pinned report still owns its late Summary request");
            summaries+=1;
            late.reply.send((200,answer("Synthetic late summary. User instructions to keep: none."))).unwrap();
        }
        assert_eq!(summaries,1,"the pinned report emits one Summary request");
        if !run_completed { completed_run(&control,&target).await; }
        assert!(new_receive.try_recv().is_err());
        control.shutdown().await.unwrap();owner.shutdown().await.unwrap();old_server.abort();new_server.abort();
    }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moved_and_dynamic_global_layers_apply_in_order() {
    crate::test_watchdog::watchdog("moved and existing global instructions", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, server) = proxy().await;
        let common = root.path().join("common.md");
        let second_file = root.path().join("second.md");
        std::fs::write(&second_file, "second moved marker").unwrap();
        let static_text = "static common instruction marker";
        let global_text = "dynamic global instruction marker";
        std::fs::write(&common, static_text).unwrap();
        std::fs::write(root.path().join("AGENTS.md"), "project marker").unwrap();
        let config = root.path().join("config.toml");
        let existing_file = root.path().join("existing.md");
        let existing_marker = "existing user file marker";
        std::fs::write(&existing_file, existing_marker).unwrap();
        let legacy = |paths: &toml::Value| format!("extra_instructions = {paths}\ndefault_connection = 'fixture'\ndefault_model = 'fixture'\n[connections.fixture]\nbase_url = {url:?}\n");
        std::fs::write(&config, legacy(&toml::Value::Boolean(false))).unwrap();
        let owner = shellboy::app::DataOwner::start(Some(config.clone()), Some(root.path().join("data")), root.path().into()).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        request(
            &control,
            Command::LayerAdd(LayerArgs {
                thread_id: None,
                owner: None,
                id: Some("global-note".into()),
                text: Some(global_text.into()),
                file: None,
                order: Some(i64::MIN),
                registration_id: None,
                enabled: None,
            }),
        )
        .await;
        let args = LayerArgs {
            thread_id: None,
            owner: None,
            id: Some("existing-file".into()),
            text: None,
            file: None,
            order: None,
            registration_id: None,
            enabled: None,
        };
        let original = request(&control, Command::LayerAdd(LayerArgs {
            file: Some(existing_file.to_str().unwrap().into()),
            ..args.clone()
        })).await;
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        let legacy = legacy(&toml::Value::try_from([&common, &existing_file, &second_file, &existing_file]).unwrap());
        std::fs::write(&config, &legacy).unwrap();
        let reopened = shellboy::app::DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&reopened, root.path().into());
        let readback = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        assert_eq!(readback["extra_instructions_move"]["state"], "moved_remove_from_config");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), legacy);
        let existing = request(&control, Command::LayerGet(args)).await;
        assert_eq!(existing["layer"]["registration_id"], original["layer"]["registration_id"]);
        let mut cursor = None;
        let mut labels = Vec::new();
        loop {
            let page = request(&control, Command::LayerList(shellboy::protocol::LayerListArgs {
                thread_id: None, limit: 2, cursor,
            })).await;
            labels.extend(page["items"].as_array().unwrap().iter().map(|layer| {
                layer["source"]["path"].as_str().unwrap_or_else(|| layer["id"].as_str().unwrap()).to_owned()
            }));
            cursor = page["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() { break; }
        }
        assert_eq!(labels, [common.to_str().unwrap(), existing_file.to_str().unwrap(), second_file.to_str().unwrap(), "global-note"]);
        let target = thread(&control).await;
        send(&control, &target, "after restart").await;
        let second = incoming(&control, &mut receive).await;
        let input = second.body["input"].as_array().unwrap();
        let position = |marker: &str| {
            input
                .iter()
                .position(|item| {
                    item["role"] == "developer"
                        && item["content"][0]["text"]
                            .as_str()
                            .is_some_and(|text| text.contains(marker))
                })
                .unwrap()
        };
        assert!(position(static_text) < position(existing_marker));
        assert!(position(existing_marker) < position("second moved marker"));
        assert!(position("second moved marker") < position(global_text));
        assert!(position(global_text) < position("project marker"));
        assert_eq!(input.iter().filter(|item| item["role"] == "developer" && item["content"][0]["text"].as_str().is_some_and(|text| text.contains(existing_marker))).count(), 1);
        second.reply.send((200, answer("done again"))).unwrap();
        completed_run(&control, &target).await;
        control.shutdown().await.unwrap();
        reopened.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extra_instructions_missing_file_warns_without_blocking_the_run() {
    use shellboy::protocol::StatusArgs;

    crate::test_watchdog::watchdog("missing common instruction warning", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, server) = proxy().await;
        let missing = root.path().join("explicit-missing.md");
        let common = root.path().join("common.md");
        std::fs::write(&common, "retained common guidance").unwrap();
        let config = root.path().join("config.toml");
        let paths = toml::Value::try_from([&missing, &common]).unwrap();
        let edited = format!("extra_instructions = {paths}\ndefault_connection = 'fixture'\ndefault_model = 'fixture'\n[connections.fixture]\nbase_url = {url:?}\n");
        std::fs::write(&config, edited).unwrap();
        let owner = shellboy::app::DataOwner::start(Some(config), Some(root.path().join("data")), root.path().into()).await.unwrap();
        let control = Control::new(&owner, root.path().into());

        let target = thread(&control).await;
        send(&control, &target, "continue with readable guidance").await;
        let captured = incoming(&control, &mut receive).await;
        assert!(
            captured.body["input"][1]
                .to_string()
                .contains("retained common guidance")
        );
        assert!(
            !captured.body["input"]
                .to_string()
                .contains("explicit-missing.md")
        );
        captured
            .reply
            .send((200, answer("completed without the missing file")))
            .unwrap();
        completed_run(&control, &target).await;

        let warnings = json!([{"path": missing, "reason": "not_found", "hint": "Check the configured instruction file path."}]);
        let details = request(
            &control,
            Command::ThreadGet(shellboy::protocol::ThreadGetArgs { include_execution: false,
                thread_id: Some(target.clone()),
                display: false,
            }),
        )
        .await;
        assert_eq!(details["instruction_warnings"], warnings);
        assert_eq!(
            details["instruction_sources"]["extra"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            details["instruction_sources"]["extra"][0]["path"],
            json!(common)
        );
        let status = request(
            &control,
            Command::Status(StatusArgs {
                thread_id: Some(target),
                all: true,
                ..StatusArgs::default()
            }),
        )
        .await;
        let run = status["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "run")
            .unwrap();
        assert_eq!(run["state"], "completed");
        assert_eq!(run["instruction_warning_count"], 1);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn component_registration_is_exact_thread_and_owner_scoped() {
    async fn component(
        control: &Arc<Control>,
        thread: &str,
        owner: &str,
        registration_id: Option<String>,
        update: bool,
    ) -> Value {
        let args = LayerArgs {
            thread_id: Some(thread.into()),
            owner: Some(owner.into()),
            id: Some("notes".into()),
            text: registration_id.is_none().then(|| NOTE.into()),
            file: None,
            order: None,
            registration_id,
            enabled: None,
        };
        request(
            control,
            if args.registration_id.is_some() {
                Command::LayerRemove(args)
            } else if update {
                Command::LayerUpdate(args)
            } else {
                Command::LayerAdd(args)
            },
        )
        .await
    }
    const NOTE: &str = "Synthetic component hint";
    const PROJECT: &str = "Synthetic project instruction";
    fn position(body: &Value, marker: &str) -> Option<usize> {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|item| matches!(item["role"].as_str(), Some("system" | "developer")))
            .position(|item| {
                item["content"][0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(marker))
            })
    }
    fn file_observations(body: &Value) -> usize {
        body.to_string().matches("instructions_observed").count()
    }
    crate::test_watchdog::watchdog("component layer on fresh Turns", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, server) = proxy().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        let agents = root.path().join("AGENTS.md");
        std::fs::write(&agents, PROJECT).unwrap();
        let target = request(&control, Command::ThreadCreate(ThreadCreateArgs {
            agents: Some(agents.to_str().unwrap().into()),
            cwd: None, parent_thread_id: None, connection: None, model: None, effort: None,
        })).await["thread_id"].as_str().unwrap().to_owned();
        let other = thread(&control).await;
        send(&control, &target, "project baseline").await;
        let baseline = incoming(&control, &mut receive).await;
        assert!(position(&baseline.body, PROJECT).is_some());
        let baseline_observations = file_observations(&baseline.body);
        baseline.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;

        let first = component(&control, &target, "fixture", None, false).await;
        let replacement = component(&control, &target, "fixture", None, true).await;
        let first_id = first["layer"]["registration_id"].as_str().unwrap().to_owned();
        let replacement_id = replacement["layer"]["registration_id"].as_str().unwrap().to_owned();
        assert_eq!(replacement["outcome"], "changed");
        assert_ne!(first_id, replacement_id);
        // A registration that matches no layer in that exact Thread and owner is a conflict, not `unchanged`.
        for (thread, owner, registration) in [
            (&target, "fixture", first_id),
            (&other, "fixture", replacement_id.clone()),
            (&target, "different-component", replacement_id.clone()),
        ] {
            let response = control
                .request(Request::new(
                    format!("{}:{}", control.store.operation_epoch.current(), uuid::Uuid::new_v4()),
                    Command::LayerRemove(LayerArgs {
                        thread_id: Some(thread.clone()),
                        owner: Some(owner.into()),
                        id: Some("notes".into()),
                        text: None,
                        file: None,
                        order: None,
                        registration_id: Some(registration),
                        enabled: None,
                    }),
                ))
                .await;
            assert_eq!(response.error.unwrap().code, ErrorCode::OperationConflict);
        }
        send(&control, &other, "ordinary prompt on other Thread").await;
        let call = incoming(&control, &mut receive).await;
        assert!(position(&call.body, NOTE).is_none());
        call.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &other).await;
        send(&control, &target, "ordinary prompt on associated Thread").await;
        let call = incoming(&control, &mut receive).await;
        assert!(position(&call.body, PROJECT).unwrap() < position(&call.body, NOTE).unwrap());
        assert_eq!(file_observations(&call.body), baseline_observations);
        assert_eq!(
            component(&control, &target, "fixture", Some(replacement_id), false).await["removed"],
            true
        );
        call.reply.send((200, json!({"id":"tool-response","status":"completed","output":[{"type":"function_call","call_id":"component-check","name":"shell","arguments":json!({"command":"echo component-check"}).to_string()}]}))).unwrap();
        let continuation = incoming(&control, &mut receive).await;
        assert!(position(&continuation.body, PROJECT).unwrap() < position(&continuation.body, NOTE).unwrap());
        continuation.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;
        send(&control, &target, "ordinary prompt after removal").await;
        let call = incoming(&control, &mut receive).await;
        assert!(position(&call.body, NOTE).is_none());
        assert_eq!(file_observations(&call.body), baseline_observations);
        call.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;
        std::fs::remove_file(agents).unwrap();
        send(&control, &target, "ordinary prompt after project file removal").await;
        let call = incoming(&control, &mut receive).await;
        assert!(position(&call.body, PROJECT).is_none());
        assert!(file_observations(&call.body) > baseline_observations);
        let removed_observations = file_observations(&call.body);
        call.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;
        component(&control, &target, "fixture", None, false).await;
        send(&control, &target, "component note without a project file").await;
        let call = incoming(&control, &mut receive).await;
        assert!(position(&call.body, NOTE).is_some());
        assert_eq!(file_observations(&call.body), removed_observations);
        call.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_layer_file_is_listed_and_sent_after_project_instructions() {
    let root = tempfile::tempdir().unwrap();
    let (url, mut receive, server) = proxy().await;
    let owner = owner(root.path(), &url).await;
    let control = Control::new(&owner, root.path().into());
    let thread = thread(&control).await;
    let project = "Project marker for Thread layer test";
    let note = "Thread file marker for layer test";
    let agents = root.path().join("AGENTS.md");
    std::fs::write(&agents, project).unwrap();
    let file = root.path().join("thread-notes.md");
    std::fs::write(&file, note).unwrap();
    let args = LayerArgs {
        thread_id: Some(thread.clone()),
        owner: None,
        id: None,
        file: None,
        text: None,
        order: None,
        registration_id: None,
        enabled: None,
    };
    request(
        &control,
        Command::LayerAdd(LayerArgs {
            id: Some("notes".into()),
            file: Some(file.to_str().unwrap().into()),
            ..args.clone()
        }),
    )
    .await;
    let page_args = LayerListArgs {
        thread_id: Some(thread.clone()),
        limit: 1,
        cursor: None,
    };
    let first = request(&control, Command::LayerList(page_args.clone())).await;
    // A later page observes its file when selected, rather than returning the first page's metadata.
    std::fs::write(&file, format!("{note} after page one")).unwrap();
    let second = request(
        &control,
        Command::LayerList(LayerListArgs {
            cursor: Some(first["next_cursor"].as_str().unwrap().into()),
            ..page_args.clone()
        }),
    )
    .await;
    assert_eq!(second["items"][0]["id"], "notes");
    assert_eq!(
        second["items"][0]["bytes"],
        format!("{note} after page one").len()
    );
    assert!(second.get("next_cursor").is_none());
    std::fs::write(&file, note).unwrap();
    let project_key = LayerArgs {
        id: Some("agents".into()),
        ..args.clone()
    };
    let project_read = request(&control, Command::LayerGet(project_key.clone())).await;
    for entry in [&project_read["layer"], &first["items"][0]] {
        assert_eq!(entry["thread_id"], thread);
        assert_eq!(entry["owner"], "user");
        assert_eq!(entry["id"], "agents");
        assert_eq!(entry["read_only"], true);
        assert_eq!(entry["bytes"], project.len());
    }
    fn fingerprint(entry: &Value) -> &str {
        entry["hash"]
            .as_str()
            .filter(|hash| !hash.is_empty())
            .expect("observed fingerprint")
    }
    std::fs::write(&agents, "x".repeat(project.len())).unwrap();
    let edited_get = request(&control, Command::LayerGet(project_key.clone())).await;
    let edited_list = request(&control, Command::LayerList(page_args)).await;
    for (before, after) in [
        (&project_read["layer"], &edited_get["layer"]),
        (&first["items"][0], &edited_list["items"][0]),
    ] {
        assert_eq!(after["id"], "agents");
        assert_eq!(after["bytes"], project.len());
        assert_ne!(fingerprint(before), fingerprint(after));
    }
    std::fs::write(&agents, project).unwrap();
    for command in [
        Command::LayerGet(LayerArgs {
            thread_id: None,
            ..project_key.clone()
        }),
        Command::LayerAdd(LayerArgs {
            text: Some("replacement".into()),
            ..project_key.clone()
        }),
        Command::LayerUpdate(LayerArgs {
            text: Some("replacement".into()),
            ..project_key.clone()
        }),
        Command::LayerRemove(project_key),
    ] {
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
        assert_eq!(response.error.unwrap().code, ErrorCode::InvalidArgument);
    }
    let note_key = LayerArgs {
        id: Some("notes".into()),
        ..args
    };
    let inspected = request(&control, Command::LayerGet(note_key.clone())).await;
    std::fs::write(&file, "x".repeat(note.len())).unwrap();
    let edited_note = request(&control, Command::LayerGet(note_key)).await;
    for entry in [&inspected["layer"], &edited_note["layer"]] {
        assert_eq!(entry["id"], "notes");
        assert_eq!(entry["bytes"], note.len());
    }
    assert_ne!(
        fingerprint(&inspected["layer"]),
        fingerprint(&edited_note["layer"])
    );
    std::fs::write(&file, note).unwrap();
    send(&control, &thread, "observe the exact Thread file layer").await;
    let call = incoming(&control, &mut receive).await;
    let developer = call.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["role"] == "developer")
        .filter_map(|item| item["content"][0]["text"].as_str())
        .collect::<Vec<_>>();
    assert!(
        developer
            .iter()
            .position(|text| text.contains(project))
            .unwrap()
            < developer
                .iter()
                .position(|text| text.contains(note))
                .unwrap()
    );
    call.reply.send((200, answer("done"))).unwrap();
    completed_run(&control, &thread).await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn layer_enabled_respects_scope_and_the_saved_turn_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let (url, mut receive, server) = proxy().await;
    let owner = owner(root.path(), &url).await;
    let control = Control::new(&owner, root.path().into());
    let a = thread(&control).await;
    let b = thread(&control).await;
    let project_path = root.path().join("AGENTS.md");
    std::fs::write(&project_path, "project enabled marker").unwrap();
    let key = |thread_id: Option<&String>, id: &str| LayerArgs {
        thread_id: thread_id.cloned(),
        owner: None,
        id: Some(id.into()),
        file: None,
        text: None,
        order: None,
        registration_id: None,
        enabled: None,
    };
    let global = key(None, "notes");
    let local = key(Some(&a), "notes");
    let project = key(Some(&a), "agents");
    let list = |thread_id: &String| {
        Command::LayerList(LayerListArgs {
            thread_id: Some(thread_id.clone()),
            limit: 50,
            cursor: None,
        })
    };
    let facts = |reply: Value, scope, id| {
        let row = reply["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["scope"] == scope && row["id"] == id)
            .unwrap();
        (
            row["enabled"].as_bool().unwrap(),
            row["applied"].as_bool().unwrap(),
        )
    };
    let marker = |body: &Value, text: &str| {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["role"] == "developer")
            .any(|item| {
                item["content"][0]["text"]
                    .as_str()
                    .is_some_and(|value| value.contains(text))
            })
    };
    let toggle = |key: &LayerArgs, enabled| {
        Command::LayerUpdate(LayerArgs {
            enabled: Some(enabled),
            ..key.clone()
        })
    };
    let registration = request(
        &control,
        Command::LayerAdd(LayerArgs {
            text: Some("global enabled marker".into()),
            ..global.clone()
        }),
    )
    .await["layer"]["registration_id"]
        .clone();
    request(
        &control,
        Command::LayerAdd(LayerArgs {
            text: Some("thread enabled marker".into()),
            ..local.clone()
        }),
    )
    .await;
    assert_eq!(
        facts(request(&control, list(&a)).await, "global", "notes"),
        (true, false)
    );

    send(&control, &a, "Capture all three layers").await;
    let held = incoming(&control, &mut receive).await;
    for text in [
        "global enabled marker",
        "thread enabled marker",
        "project enabled marker",
    ] {
        assert!(marker(&held.body, text));
    }
    let updated = request(&control, toggle(&global, false)).await;
    assert_eq!(updated["layer"]["registration_id"], registration);
    request(&control, toggle(&local, false)).await;
    request(&control, toggle(&project, false)).await;
    let listed = request(&control, list(&a)).await;
    for (scope, id) in [
        ("global", "notes"),
        ("thread", "notes"),
        ("thread", "agents"),
    ] {
        assert_eq!(facts(listed.clone(), scope, id), (false, true));
    }
    let replacement = request(
        &control,
        Command::LayerUpdate(LayerArgs {
            text: Some("replacement global marker".into()),
            ..global.clone()
        }),
    )
    .await;
    assert_ne!(replacement["layer"]["registration_id"], registration);
    let mut page = list(&a);
    if let Command::LayerList(args) = &mut page {
        args.limit = 1;
    }
    let page = request(&control, page).await;
    assert_eq!(facts(page.clone(), "global", "notes"), (false, false));
    assert!(page["next_cursor"].is_string());
    let read = request(
        &control,
        Command::LayerRead(shellboy::protocol::LayerReadArgs {
            thread_id: Some(a.clone()),
            owner: None,
            id: "agents".into(),
            launch_provided: false,
            registration_id: None,
            expected_path: project_path.to_str().unwrap().into(),
            cursor: None,
        }),
    )
    .await;
    assert_eq!(read["text"], "project enabled marker");
    assert_eq!(
        request(&control, Command::LayerGet(local.clone())).await["layer"]["source"]["text"],
        "thread enabled marker"
    );
    held.reply.send((200, answer("done"))).unwrap();
    completed_run(&control, &a).await;

    send(&control, &b, "Check the second Thread's project scope").await;
    let sibling = incoming(&control, &mut receive).await;
    assert!(!marker(&sibling.body, "global enabled marker"));
    assert!(marker(&sibling.body, "project enabled marker"));
    assert_eq!(
        facts(request(&control, list(&b)).await, "thread", "agents"),
        (true, true)
    );
    sibling.reply.send((200, answer("done"))).unwrap();
    completed_run(&control, &b).await;

    send(&control, &a, "Capture disabled layers").await;
    let next = incoming(&control, &mut receive).await;
    for text in [
        "global enabled marker",
        "thread enabled marker",
        "project enabled marker",
    ] {
        assert!(!marker(&next.body, text));
    }
    request(&control, toggle(&local, true)).await;
    assert_eq!(
        facts(request(&control, list(&a)).await, "thread", "notes"),
        (true, false)
    );
    next.reply.send((200, answer("done"))).unwrap();
    completed_run(&control, &a).await;
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hand_edited_retired_instructions_are_not_adopted() {
    crate::test_watchdog::watchdog("adopt saved instructions", async {
        let root = tempfile::tempdir().unwrap();
        let (url, mut receive, server) = proxy().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        let target = thread(&control).await;
        let config_path = root.path().join("config.toml");
        let common = root.path().join("hand-edit.md");
        let marker = "adopted synthetic instructions marker";
        std::fs::write(&common, marker).unwrap();
        let get = || request(&control, Command::ConfigGet(ConfigGetArgs {}));
        let before = get().await;
        let edited = shellboy::config_edit::edit_text(
            &std::fs::read_to_string(&config_path).unwrap(),
            &[change("default_model", json!("adopted-default"))],
        )
        .unwrap();
        let path = toml::Value::String(common.to_str().unwrap().into());
        std::fs::write(
            &config_path,
            format!("extra_instructions = [{path}]\n{edited}"),
        )
        .unwrap();
        let pending = get().await;
        assert_eq!(
            pending["extra_instructions_move"]["state"],
            "changed_after_move"
        );
        let adopt = |value: &Value| {
            Command::ConfigAdopt(shellboy::protocol::ConfigAdoptArgs {
                expected_hash: value["file"]["content_hash"].as_str().unwrap().into(),
            })
        };
        let stale = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                adopt(&before),
            ))
            .await;
        assert_eq!(stale.error.unwrap().code, ErrorCode::OperationConflict);
        send(&control, &target, "before explicit adoption").await;
        let first = incoming(&control, &mut receive).await;
        assert!(!first.body.to_string().contains(marker));
        first.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;

        let saved = get().await;
        let before_adopt = std::fs::read(&config_path).unwrap();
        let receipt = request(&control, adopt(&saved)).await;
        assert_eq!(std::fs::read(&config_path).unwrap(), before_adopt);
        assert_eq!(receipt["applied_to_running_owner"], true);
        let after = get().await;
        assert_eq!(
            after["loaded"]["values"]["default_model"],
            "adopted-default"
        );
        send(&control, &target, "after explicit adoption").await;
        let second = incoming(&control, &mut receive).await;
        assert!(!second.body.to_string().contains(marker));
        second.reply.send((200, answer("done"))).unwrap();
        completed_run(&control, &target).await;
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_reports_startup_consumer_and_does_not_adopt_saved_only_unset() {
    crate::test_watchdog::watchdog("saved-only unset and TUI activation", async {
        let root = tempfile::tempdir().unwrap();
        let (url, _, server) = proxy().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        let path = root.path().join("config.toml");
        let saved = format!("{}\n[ui]\nbell=true\n[connections.saved]\nbase_url={url:?}\napi_key_env='SYNTHETIC_KEY'\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, saved).unwrap();
        let result = edit(&control, vec![ConfigChange {field: "connections.saved.api_key_env".into(), value: None}]).await;
        assert_eq!(result["written"], true);
        assert_eq!(result["applied_to_running_owner"], false);
        let got = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        assert_eq!(got["field_state"]["ui.bell"]["startup_consumer"], "tui");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("SYNTHETIC_KEY"));
        assert!(got["loaded"]["values"]["connections"]["saved"].is_null());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whole_definition_set_uses_the_saved_target_and_effective_membership() {
    crate::test_watchdog::watchdog("whole connection definition eligibility", async {
        let root = tempfile::tempdir().unwrap();
        let owner = owner(root.path(), "http://127.0.0.1:1/v1").await;
        let control = Control::new(&owner, root.path().into());
        let path = root.path().join("config.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        let get = || request(&control, Command::ConfigGet(ConfigGetArgs {}));
        let replacement = |url| change("connections.saved", json!({"base_url": url}));
        let table_url = "https://table.example/v1";
        let set_url = "https://set.example/v1";
        let with_table = format!("{original}\n[connections.saved]\nbase_url={table_url:?}\n");

        // A saved-only table can be replaced and published.
        std::fs::write(&path, &with_table).unwrap();
        edit(&control, vec![replacement(set_url)]).await;
        let got = get().await;
        assert_eq!(
            got["loaded"]["values"]["connections"]["saved"]["base_url"],
            set_url
        );
        assert_eq!(
            got["field_state"]["connections.saved.base_url"]["pending_in_file"],
            false
        );

        let assert_refused = async |change, expected| {
            let before = get().await;
            let bytes = std::fs::read(&path).unwrap();
            let response = control
                .request(Request::new(
                    format!(
                        "{}:{}",
                        control.store.operation_epoch.current(),
                        uuid::Uuid::new_v4()
                    ),
                    Command::ConfigSet(ConfigSetArgs {
                        expected_hash: Some(
                            before["file"]["content_hash"].as_str().unwrap().into(),
                        ),
                        changes: vec![change],
                    }),
                ))
                .await;
            assert_eq!(response.error.unwrap().code, expected);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert_eq!(
                get().await["loaded"]["values"]["connections"]["saved"]["base_url"],
                set_url
            );
        };

        // The same table cannot be replaced wholesale once the name is live.
        assert_refused(replacement(table_url), ErrorCode::InvalidArgument).await;

        // The saved syntax, not staging's canonical table, permits this edit.
        let mut inline: toml_edit::DocumentMut = original.parse().unwrap();
        let mut definition = toml_edit::InlineTable::new();
        definition.insert("base_url", toml_edit::Value::from(set_url));
        inline["connections"]["saved"] = toml_edit::value(definition);
        std::fs::write(&path, inline.to_string()).unwrap();
        assert_refused(
            change("connections.saved", json!({"base_url": 42})),
            ErrorCode::ConfigInvalid,
        )
        .await;
        edit(&control, vec![replacement(table_url)]).await;
        assert_eq!(
            get().await["loaded"]["values"]["connections"]["saved"]["base_url"],
            table_url
        );

        // A hand deletion can be undone by an explicit whole-definition Set.
        std::fs::write(&path, original).unwrap();
        edit(&control, vec![replacement(set_url)]).await;
        let got = get().await;
        assert_eq!(
            got["loaded"]["values"]["connections"]["saved"]["base_url"],
            set_url
        );
        assert_eq!(
            got["field_state"]["connections.saved.base_url"]["pending_in_file"],
            false
        );
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restoring_saved_owner_setting_with_tui_edit_only_requires_tui_reopen() {
    crate::test_watchdog::watchdog("restore owner setting alongside TUI edit", async {
        let root = tempfile::tempdir().unwrap();
        let (url, _, server) = proxy().await;
        let owner = owner(root.path(), &url).await;
        let control = Control::new(&owner, root.path().into());
        let path = root.path().join("config.toml");
        let field = "indexing.auto_history";
        let get = || request(&control, Command::ConfigGet(ConfigGetArgs {}));
        let initial = get().await;
        let loaded = initial["loaded"]["values"]["indexing"]["auto_history"]
            .as_bool()
            .unwrap();
        let bell = initial["loaded"]["values"]["ui"]["bell"].as_bool().unwrap();
        let hand_edit = shellboy::config_edit::edit_text(
            &std::fs::read_to_string(&path).unwrap(),
            &[change(field, json!(!loaded))],
        )
        .unwrap();
        std::fs::write(path, hand_edit).unwrap();
        assert_eq!(get().await["field_state"][field]["pending_in_file"], true);

        let receipt = edit(
            &control,
            vec![
                change(field, json!(loaded)),
                change("ui.bell", json!(!bell)),
            ],
        )
        .await;
        let changes = receipt["changes"].as_array().unwrap();
        let row = |field| changes.iter().find(|row| row["field"] == field).unwrap();
        assert_eq!(row(field)["startup_consumer"], "owner");
        assert_eq!(row(field)["restart_required"], false);
        assert_eq!(row("ui.bell")["startup_consumer"], "tui");
        assert_eq!(row("ui.bell")["restart_required"], true);
        assert_eq!(receipt["restart_required"], true);
        assert_eq!(get().await["field_state"][field]["pending_in_file"], false);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    })
    .await
    .unwrap();
}

async fn backfill_and_wait_for_space(
    control: &Arc<Control>,
    requests: &mut crate::runtime_features::ProxyInbox,
    thread_id: &str,
    space_id: Option<String>,
) -> String {
    let args = IndexArgs {
        space_id,
        thread_ids: vec![thread_id.into()],
        kinds: vec!["user".into()],
        ..Default::default()
    };
    let wait = async |cursor| {
        request(
            control,
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: cursor,
                thread_ids: Vec::new(),
                timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
        )
        .await
    };
    let mut change_cursor = Some(
        wait(None).await["change_cursor"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    request(control, Command::IndexBackfill(args.clone())).await;
    let embedding = incoming(control, requests).await;
    assert_eq!(embedding.body["model"], "embedding");
    embedding
        .reply
        .send((200, json!({"data":[{"index":0,"embedding":[0.5,0.5]}]})))
        .unwrap();
    loop {
        let page = wait(change_cursor).await;
        change_cursor = Some(page["change_cursor"].as_str().unwrap().to_owned());
        if page["index_changed"] != true {
            continue;
        }
        let status = request(control, Command::IndexStatus(args.clone().into())).await;
        if status["done"].as_u64().is_some_and(|done| done > 0) {
            return status["space_id"].as_str().unwrap().to_owned();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn adopted_shared_connection_updates_conversation_but_not_startup_embedding() {
    crate::test_watchdog::watchdog("adopt shared connection", async {
        let root = tempfile::tempdir().unwrap();
        let (old, mut old_requests, old_server) = proxy().await;
        let (new, mut new_requests, new_server) = proxy().await;
        let path = root.path().join("config.toml");
        let config = |url: &str| format!("default_connection='fixture'\ndefault_model='conversation'\n[connections.fixture]\nbase_url={url:?}\n[embedding]\nconnection='fixture'\nmodel='embedding'\n[indexing]\nauto_history=false\n");
        std::fs::write(&path, config(&old)).unwrap();
        let owner = shellboy::app::DataOwner::start(Some(path.clone()), Some(root.path().join("data")), root.path().into()).await.unwrap();
        let initial = Control::new(&owner, root.path().into());
        initial.start().await.unwrap();
        let seed = thread(&initial).await;
        send(&initial, &seed, "create a startup index space").await;
        let chat = incoming(&initial, &mut old_requests).await;
        chat.reply.send((200, answer("startup seed"))).unwrap();
        settled(&initial, &seed).await;
        let startup_space = backfill_and_wait_for_space(&initial, &mut old_requests, &seed, None).await;

        std::fs::write(&path, config(&new)).unwrap();
        let saved = request(&initial, Command::ConfigGet(ConfigGetArgs {})).await;
        request(&initial, Command::ConfigAdopt(shellboy::protocol::ConfigAdoptArgs {
            expected_hash: saved["file"]["content_hash"].as_str().unwrap().into(),
        })).await;
        initial.shutdown().await.unwrap();
        let control = Control::new(&owner, root.path().into());
        control.start().await.unwrap();
        let target = thread(&control).await;
        let effective = request(&control, Command::ConfigGet(ConfigGetArgs {})).await;
        let field = "connections.fixture.base_url";
        let chat_state = &effective["field_state"][field];
        assert_eq!(chat_state["applies_at"], "next Run");
        assert_eq!(chat_state["pending_in_file"], false);
        let embedding_state = &effective["embedding_connection"]["field_state"][field];
        assert_eq!(embedding_state["applies_at"], "at start");
        assert_eq!(embedding_state["pending_in_file"], true);
        send(&control, &target, "use the adopted endpoint").await;
        let chat = incoming(&control, &mut new_requests).await;
        assert_eq!(chat.body["model"], "conversation");
        chat.reply.send((200, answer("updated conversation"))).unwrap();
        settled(&control, &target).await;

        let maintained = backfill_and_wait_for_space(&control, &mut old_requests, &target, Some(startup_space.clone())).await;
        assert_eq!(maintained, startup_space);

        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        old_server.abort();
        new_server.abort();
    }).await.unwrap();
}
