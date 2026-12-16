//! Recorded work only: no user data, child process, or external API is used.
use serde_json::{Value, json};
use shellboy::{
    config::Config, control::db::Store, protocol::*, status::StatusSnapshot, storage::DbWorker,
};
use shellboy_protocol::thread_reply::ThreadDetails;
use std::sync::Arc;

struct Fixture {
    _temp: tempfile::TempDir,
    db: DbWorker,
    store: Store,
}
impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open_with_manual_quiet(temp.path().join("fixture.db"))
            .await
            .unwrap();
        db.call(|db|{db.execute_batch("INSERT INTO thread(id,parent_thread_id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('a',NULL,'Alpha','/fixture','/fixture/AGENTS.md','current-profile','current-model','2026-10-25T08:00:00Z'),('b','a','Thread child','/fixture','/fixture/AGENTS.md','current-profile','current-model','2026-10-25T08:00:00Z'),('c',NULL,'Owned work','/fixture','/fixture/AGENTS.md','current-profile','current-model','2026-10-25T08:00:00Z');
        INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES('root','a','live','2026-10-25T07:00:00Z',NULL),('owned','c','live','2026-10-25T07:01:00Z',NULL),('unrelated','b','completed','2026-10-25T06:00:00Z','2026-10-25T07:30:00Z');
        INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('turn-root','a','root','running','2026-10-25T07:02:00Z',NULL),('turn-owned','c','owned','waiting','2026-10-25T07:03:00Z',NULL),('turn-other','b','unrelated','completed','2026-10-25T06:05:00Z','2026-10-25T07:30:00Z');
        INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('held-node',NULL,'user','2026-10-25T07:04:00Z','\"PRIVATE_BODY\"',14),('answer','turn-other','assistant','2026-10-25T07:30:00Z','\"PRIVATE_ANSWER\"',16),('applied-node','turn-other','user','2026-10-25T06:05:00Z','\"PRIVATE_BODY\"',14);
        UPDATE turn SET answer_node_id='answer' WHERE id='turn-other';
        INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,owner_thread_id)VALUES('exec','root','turn-root','exec','running','/saved-shell-cwd','{\"command\":\"FIXTURE_SHELL_LABEL\",\"env\":{\"SECRET\":\"PRIVATE_ENV\"}}','UTF-8','UTF-8','open','2026-10-25T07:05:00Z','a');
        INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,updated_at,hold_reason)VALUES('held-receipt','fixture:held','{\"token\":\"PRIVATE_TOKEN\"}','c','held-node','held','2026-10-25T07:04:00Z','2026-10-25T07:06:00Z','stopping');
        INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,updated_at)VALUES('applied-receipt','fixture:applied','{\"token\":\"PRIVATE_TOKEN\"}','b','applied-node','unrelated','turn-other','applied','2026-10-25T06:05:00Z','2026-10-25T07:30:00Z');
        INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn-root'),'attempt','turn-root',0,0,'actual-profile','actual-model',0,'inflight','{\"token\":\"PRIVATE_MANIFEST\"}','2026-10-25T07:07:00Z');
        INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('attempt-commentary','turn-root','assistant_response','2026-10-25T07:08:00Z','{\"output\":[]}',13),('attempt-final','turn-root','assistant_response','2026-10-25T07:09:00Z','{\"output\":[]}',13);
        INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('a',0,'attempt-commentary'),('a',1,'attempt-final');
        INSERT INTO output_item(attempt_id,ordinal,item_id,item_type,phase,status,payload_json,node_id)VALUES('attempt',0,'commentary-item','message','commentary','completed','{}','attempt-commentary'),('attempt',1,'final-item','message','final','completed','{}','attempt-final');
        INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at)VALUES('fixture:held','fixture','{\"token\":\"PRIVATE_TOKEN\"}','hash','completed','{\"result\":{\"message_id\":\"held-node\"}}','2026-10-25T07:04:00Z');")?;Ok(())}).await.unwrap();
        let store = Store::new(
            db.clone(),
            Arc::new(Config::default()),
            temp.path().into(),
            "fixture".into(),
        );
        Self {
            _temp: temp,
            db,
            store,
        }
    }
    async fn status(&self, args: StatusArgs) -> Result<StatusSnapshot, ApiError> {
        let request = Request {
            protocol_version: shellboy::protocol::PROTOCOL_VERSION,
            operation_id: "fixture:status".into(),
            command: Command::Status(args),
            origin: None,
        };
        self.store
            .execute(request, None)
            .await
            .map(|v| serde_json::from_value(v.result).unwrap())
    }
    async fn thread_get_projection(
        &self,
        thread: &str,
    ) -> shellboy::frontend::activity::Projection {
        let request = Request {
            protocol_version: shellboy::protocol::PROTOCOL_VERSION,
            operation_id: format!("fixture:thread-get:{thread}"),
            command: Command::ThreadGet(ThreadGetArgs {
                include_execution: false,
                thread_id: Some(thread.to_owned()),
                display: true,
            }),
            origin: None,
        };
        let details: ThreadDetails =
            serde_json::from_value(self.store.execute(request, None).await.unwrap().result)
                .unwrap();
        shellboy::frontend::activity::from_thread_activity(
            details.activity,
            shellboy::shared::startup::UiLanguage::Ja,
        )
    }
    async fn close(self) {
        self.db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn one_projection_exposes_native_ownership_models_unassigned_messages_and_safe_targets_without_writes()
 {
    let f = Fixture::new().await;
    let before =
        f.db.call(|db| {
            Ok((
                db.total_changes(),
                db.query_row("SELECT COUNT(*) FROM operation_receipt", [], |r| {
                    r.get::<_, i64>(0)
                })?,
            ))
        })
        .await
        .unwrap();
    let status = f.status(StatusArgs::default()).await.unwrap();
    assert_eq!(status.scope, "durable_only");
    assert_eq!(status.consistency, "single_sqlite_read_transaction");
    assert_eq!(status.page.items.len(), 7);
    let owned = status
        .page
        .items
        .iter()
        .find(|i| i.kind == "run" && i.id == "owned")
        .unwrap();
    assert!(owned.owner_run_id.is_none());
    assert_eq!(owned.parent_thread_id, None);
    let attempt = status
        .page
        .items
        .iter()
        .find(|i| i.kind == "attempt")
        .unwrap();
    assert_eq!(attempt.current_model, "current-model");
    assert_eq!(attempt.attempt_model.as_deref(), Some("actual-model"));
    assert_eq!(
        attempt.end_message_node_id, None,
        "intermediate response refs are not the final Turn answer"
    );
    assert_eq!(attempt.response_nodes.len(), 2);
    assert_eq!(
        attempt.response_nodes[0].phase.as_deref(),
        Some("commentary")
    );
    assert_eq!(attempt.response_nodes[0].node_id, "attempt-commentary");
    assert_eq!(attempt.response_nodes[1].phase.as_deref(), Some("final"));
    assert_eq!(attempt.response_nodes[1].node_id, "attempt-final");
    assert!(!attempt.response_nodes_truncated);
    assert!(
        status
            .page
            .items
            .iter()
            .all(|i| i.response_nodes.is_empty() || i.kind == "attempt")
    );
    let held = status
        .page
        .items
        .iter()
        .find(|i| i.kind == "message")
        .unwrap();
    assert_eq!(held.run_id, None);
    assert_eq!(held.message_id.as_deref(), Some("held-node"));
    assert!(held.reply.is_none());
    assert!(
        serde_json::to_value(held).unwrap().get("reply").is_none(),
        "unavailable reply remains omitted, not null"
    );
    let shell = status
        .page
        .items
        .iter()
        .find(|i| i.kind == "shell")
        .unwrap();
    assert_eq!(shell.owner_run_id.as_deref(), Some("root"));
    assert_eq!(shell.targets[0].command, "shell.get");
    assert_eq!(shell.targets[0].args["execution_id"], "exec");
    assert_eq!(shell.targets[1].command, "shell.read");
    assert_eq!(shell.targets[1].args["execution_id"], "exec");
    assert!(shell.operation_id.is_none());
    assert!(
        !shell
            .targets
            .iter()
            .any(|target| target.command == "operation.get")
    );
    let listed = f
        .store
        .execute(
            Request {
                protocol_version: PROTOCOL_VERSION,
                operation_id: "fixture:shell-list".into(),
                command: Command::ShellList(
                    serde_json::from_value(json!({"execution_ids":["exec"]})).unwrap(),
                ),
                origin: None,
            },
            None,
        )
        .await
        .unwrap()
        .result;
    let listed_shell = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["execution_id"] == "exec")
        .unwrap();
    let listed_excerpt = listed_shell["command_excerpt"]
        .as_str()
        .expect("shell.list publishes the fixture excerpt");
    assert_eq!(shell.command_excerpt.as_deref(), Some(listed_excerpt));
    let raw = serde_json::to_string(&status).unwrap();
    for private in [
        "PRIVATE_BODY",
        "PRIVATE_ANSWER",
        "PRIVATE_ENV",
        "PRIVATE_TOKEN",
        "PRIVATE_MANIFEST",
    ] {
        assert!(!raw.contains(private), "{private}");
    }
    let after =
        f.db.call(|db| {
            Ok((
                db.total_changes(),
                db.query_row("SELECT COUNT(*) FROM operation_receipt", [], |r| {
                    r.get::<_, i64>(0)
                })?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(before, after);
    f.close().await;
}

#[tokio::test]
async fn exact_scope_state_and_absolute_time_filters_keep_request_result_links() {
    let f = Fixture::new().await;
    let thread = f
        .status(StatusArgs {
            thread_id: Some("b".into()),
            all: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(thread.page.items.iter().all(|i| i.thread_id == "b"));
    assert!(
        thread
            .page
            .items
            .iter()
            .any(|i| i.parent_thread_id.as_deref() == Some("a") && i.owner_run_id.is_none())
    );
    let run = f
        .status(StatusArgs {
            run_id: Some("root".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(
        run.page
            .items
            .iter()
            .all(|i| i.run_id.as_deref() == Some("root"))
    );
    assert!(!run.page.items.iter().any(|i| i.id == "owned"));
    let held = f
        .status(StatusArgs {
            state: vec!["held".into()],
            since: Some("2026-10-25T16:06:00+09:00".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(held.page.items.len(), 1);
    assert_eq!(held.page.items[0].id, "held-node");
    let applied = f
        .status(StatusArgs {
            state: vec!["applied".into()],
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(applied.page.items[0].end_message_node_id.is_none());
    let bad = f
        .status(StatusArgs {
            thread_id: Some("a".into()),
            run_id: Some("owned".into()),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidArgument);
    f.close().await;
}

#[tokio::test]
async fn pagination_continues_across_state_changes_but_rejects_filter_changes() {
    let f = Fixture::new().await;
    let args = StatusArgs {
        all: true,
        limit: 2,
        ..Default::default()
    };
    let first = f.status(args.clone()).await.unwrap();
    assert_eq!(first.protocol_version, PROTOCOL_VERSION);
    assert!(first.owner_version.starts_with(env!("CARGO_PKG_VERSION")));
    assert_eq!(first.page.items.len(), 2);
    let cursor = first.page.next_cursor.clone().unwrap();
    let mut page = first;
    let mut ids = Vec::new();
    loop {
        let wire = serde_json::to_value(&page).unwrap();
        assert_eq!(
            wire.as_object().unwrap().contains_key("next_cursor"),
            page.page.next_cursor.is_some(),
            "terminal status pages omit the cursor; continued pages carry it"
        );
        assert_eq!(
            serde_json::from_value::<shellboy::status::StatusSnapshot>(wire).unwrap(),
            page,
            "an omitted terminal cursor remains readable"
        );
        ids.extend(
            page.page
                .items
                .iter()
                .map(|i| (i.kind.clone(), i.id.clone())),
        );
        let Some(cursor) = page.page.next_cursor else {
            break;
        };
        page = f
            .status(StatusArgs {
                cursor: Some(cursor),
                ..args.clone()
            })
            .await
            .unwrap();
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 10);
    let wrong = f
        .status(StatusArgs {
            cursor: Some(cursor.clone()),
            thread_id: Some("a".into()),
            ..args.clone()
        })
        .await
        .unwrap_err();
    assert_eq!(wrong.code, ErrorCode::CursorExpired);
    f.db.call(|db| {
        db.execute(
            "UPDATE shell_execution SET state='stopping' WHERE id='exec'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let continued = f
        .status(StatusArgs {
            cursor: Some(cursor),
            limit: 200,
            ..args
        })
        .await
        .unwrap();
    assert!(
        continued
            .page
            .items
            .iter()
            .any(|item| item.id == "exec" && item.state == "stopping")
    );
    f.close().await;
}

#[tokio::test]
async fn model_origin_defaults_to_own_thread_without_reinterpreting_all_as_global_scope() {
    let f = Fixture::new().await;
    let caller = Origin {
        instance_id: "fixture".into(),
        thread_id: "a".into(),
        run_id: "root".into(),
        turn_id: "turn-root".into(),
        execution_id: "exec".into(),
        token: "private".into(),
    };
    let request = Request {
        protocol_version: shellboy::protocol::PROTOCOL_VERSION,
        operation_id: "fixture:status".into(),
        command: Command::Status(StatusArgs {
            all: true,
            ..Default::default()
        }),
        origin: None,
    };
    let value = f
        .store
        .execute(request, Some(caller.clone()))
        .await
        .unwrap()
        .result;
    assert_eq!(value["filters"]["thread_id"], "a");
    assert!(
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["thread_id"] == "a")
    );
    let request = Request {
        protocol_version: shellboy::protocol::PROTOCOL_VERSION,
        operation_id: "fixture:status".into(),
        command: Command::Status(StatusArgs {
            run_id: Some("owned".into()),
            ..Default::default()
        }),
        origin: None,
    };
    let value = f.store.execute(request, Some(caller)).await.unwrap().result;
    assert!(
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["thread_id"] == "c")
    );
    assert_eq!(value["filters"]["thread_id"], Value::Null);
    f.close().await;
}

#[tokio::test]
async fn malformed_or_other_instance_cursors_are_rejected_and_large_lists_stay_bounded() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let f = Fixture::new().await;
    let first = f
        .status(StatusArgs {
            limit: 1,
            ..Default::default()
        })
        .await
        .unwrap();
    let cursor = first.page.next_cursor.unwrap();
    let mut parsed: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(cursor).unwrap()).unwrap();
    parsed["instance"] = json!("another-owner");
    let other = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&parsed).unwrap());
    assert_eq!(
        f.status(StatusArgs {
            cursor: Some(other),
            ..Default::default()
        })
        .await
        .unwrap_err()
        .code,
        ErrorCode::CursorExpired
    );
    parsed["instance"] = json!("fixture");
    parsed["last_activity"] = json!("not-a-date");
    let malformed = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&parsed).unwrap());
    assert_eq!(
        f.status(StatusArgs {
            cursor: Some(malformed),
            ..Default::default()
        })
        .await
        .unwrap_err()
        .code,
        ErrorCode::CursorExpired
    );
    f.db.call(|db|{let tx=db.transaction()?;for i in 0..210{tx.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at,stop_reason)VALUES(?1,'a','stopped','2026-10-25T07:00:00Z','2026-10-25T08:00:00Z',?2)",rusqlite::params![format!("old-{i:03}"),"x".repeat(5000)])?;}tx.execute("UPDATE thread SET title=?1 WHERE id='a'",["y".repeat(5000)])?;tx.commit()?;Ok(())}).await.unwrap();
    let result = f
        .status(StatusArgs {
            all: true,
            limit: 200,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(result.page.items.len(), 200);
    assert!(result.page.next_cursor.is_some());
    assert!(
        result
            .page
            .items
            .iter()
            .all(|i| i.thread_title.chars().count() <= 80
                && i.reason.as_ref().is_none_or(|r| r.chars().count() <= 512))
    );
    assert!(serde_json::to_vec(&result).unwrap().len() < MAX_FRAME_BYTES);
    f.close().await;
}

#[test]
fn status_request_defaults_and_bounds_are_part_of_the_wire_contract() {
    let value: Command = serde_json::from_value(json!({"command":"status","args":{}})).unwrap();
    assert!(matches!(
        value,
        Command::Status(StatusArgs { limit: 50, .. })
    ));
    for args in [
        StatusArgs {
            limit: 0,
            ..Default::default()
        },
        StatusArgs {
            limit: 201,
            ..Default::default()
        },
        StatusArgs {
            since: Some("2026-10-25T07:00:00".into()),
            ..Default::default()
        },
        StatusArgs {
            state: vec!["live".into(); 33],
            ..Default::default()
        },
    ] {
        assert_eq!(
            Command::Status(args).validate().unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
}

#[tokio::test]
async fn canonical_receipt_lookup_does_not_expose_tokens_or_mutate_state() {
    let f = Fixture::new().await;
    let before = f.db.call(|db| Ok(db.total_changes())).await.unwrap();
    let request = |id: &str| Request {
        protocol_version: PROTOCOL_VERSION,
        operation_id: "fixture:canonical-lookup".into(),
        command: Command::OperationGet(OperationTarget {
            operation_id: id.into(),
        }),
        origin: None,
    };
    let value = f
        .store
        .execute(request("fixture:held"), None)
        .await
        .unwrap()
        .result;
    assert_eq!(value["state"], "completed");
    assert!(!value.to_string().contains("PRIVATE_TOKEN"));
    assert_eq!(value["targets"]["message_id"], "held-node");
    assert_eq!(value["outcome"]["result"]["message_id"], "held-node");
    assert_eq!(
        f.store
            .execute(request("missing"), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::OperationNotFound
    );
    assert_eq!(
        f.db.call(|db| Ok(db.total_changes())).await.unwrap(),
        before
    );
    use clap::Parser;
    assert!(
        shellboy::cli::Cli::try_parse_from(["shellboy", "status", "--operation", "fixture:held"])
            .is_err()
    );
    let parsed = shellboy::cli::Cli::try_parse_from([
        "shellboy",
        "operation",
        "get",
        "--operation",
        "fixture:held",
    ])
    .unwrap();
    let command = parsed
        .into_command_with_stdin(std::path::Path::new("/fixture"), &mut tokio::io::empty())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(command,Command::OperationGet(OperationTarget{operation_id:id}) if id=="fixture:held")
    );
    f.close().await;
}

#[tokio::test]
async fn continuation_keeps_initial_birth_watermark_skips_deleted_anchor_and_reads_current_metadata()
 {
    let f = Fixture::new().await;
    let args = StatusArgs {
        all: true,
        limit: 1,
        ..Default::default()
    };
    let first = f.status(args.clone()).await.unwrap();
    // Initial top item is the applied message. Delete its source and update an
    // existing shell without changing its birth: neither invalidates paging.
    assert_eq!(first.page.items[0].id, "applied-node");
    f.db.call(|db| {
        db.execute_batch("DELETE FROM receipt WHERE id='applied-receipt';
        UPDATE shell_execution SET state='exited',exit_code=7,ended_at='2026-10-25T07:20:00Z',end_reason='user_stop' WHERE id='exec';
        UPDATE thread SET title='Renamed live metadata' WHERE id='a';
        INSERT INTO run(id,thread_id,state,created_at) VALUES('new-run','a','completed','2026-10-25T09:00:00Z');
        INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('new-turn','a','new-run','completed','2026-10-25T09:01:00Z');")?;
        Ok(())
    }).await.unwrap();
    let mut cursor = first.page.next_cursor;
    let mut remaining = Vec::new();
    while let Some(next) = cursor {
        let page = f
            .status(StatusArgs {
                cursor: Some(next),
                limit: 3,
                ..args.clone()
            })
            .await
            .unwrap();
        assert_ne!(page.fingerprint, first.fingerprint);
        assert!(page.page.items.len() <= 3);
        remaining.extend(page.page.items);
        cursor = page.page.next_cursor;
    }
    assert_eq!(remaining.len(), 9);
    assert!(
        remaining
            .iter()
            .all(|item| item.id != "new-run" && item.id != "new-turn")
    );
    let shell = remaining.iter().find(|item| item.id == "exec").unwrap();
    assert_eq!(shell.state, "exited");
    assert_eq!(shell.activity_at, "2026-10-25T07:20:00Z");
    assert_eq!(shell.thread_title, "Renamed live metadata");
    assert_eq!(shell.reason.as_deref(), Some("user_stop"));
    let fresh = f.status(StatusArgs { limit: 200, ..args }).await.unwrap();
    assert!(fresh.page.items.iter().any(|item| item.id == "new-run"));
    assert!(fresh.page.items.iter().any(|item| item.id == "new-turn"));
    f.close().await;
}

#[tokio::test]
async fn cursor_binding_covers_scope_version_kind_watermark_and_normalized_conditions() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let f = Fixture::new().await;
    let args = StatusArgs {
        all: true,
        state: vec!["live".into(), "running".into(), "live".into()],
        since: Some("2026-10-25T07:00:00Z".into()),
        limit: 1,
        ..Default::default()
    };
    let first = f.status(args.clone()).await.unwrap();
    let cursor = first.page.next_cursor.unwrap();
    let normalized = f
        .status(StatusArgs {
            state: vec!["running".into(), "live".into()],
            since: Some("2026-10-25T16:00:00+09:00".into()),
            limit: 200,
            cursor: Some(cursor.clone()),
            ..args.clone()
        })
        .await
        .unwrap();
    assert!(!normalized.page.items.is_empty());
    let parsed: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(&cursor).unwrap()).unwrap();
    for (field, value) in [
        ("scope", json!("operation")),
        ("version", json!(1)),
        ("watermark", json!("invalid")),
        ("last_activity", json!("invalid")),
        ("last", json!(["unknown_kind", "id"])),
        ("last", json!(["run", ""])),
    ] {
        let mut wrong = parsed.clone();
        wrong[field] = value;
        let token = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&wrong).unwrap());
        let error = f
            .status(StatusArgs {
                cursor: Some(token),
                ..args.clone()
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::CursorExpired, "{field}");
    }
    for changed in [
        StatusArgs {
            state: vec!["running".into()],
            ..args.clone()
        },
        StatusArgs {
            since: Some("2026-10-25T07:01:00Z".into()),
            ..args.clone()
        },
        StatusArgs {
            all: false,
            ..args.clone()
        },
        StatusArgs {
            run_id: Some("root".into()),
            ..args.clone()
        },
    ] {
        assert_eq!(
            f.status(StatusArgs {
                cursor: Some(cursor.clone()),
                ..changed
            })
            .await
            .unwrap_err()
            .code,
            ErrorCode::CursorExpired
        );
    }
    f.close().await;
}

#[tokio::test]
async fn updated_last_item_may_move_out_of_page_without_forcing_restart() {
    let f = Fixture::new().await;
    let args = StatusArgs {
        limit: 1,
        ..Default::default()
    };
    let first = f.status(args.clone()).await.unwrap();
    assert_eq!(first.page.items[0].id, "attempt");
    f.db.call(|db| { db.execute("UPDATE model_attempt SET state='completed',ended_at='2026-10-25T09:00:00Z' WHERE id='attempt'", [])?; Ok(()) }).await.unwrap();
    let continued = f
        .status(StatusArgs {
            cursor: first.page.next_cursor,
            limit: 200,
            ..args
        })
        .await
        .unwrap();
    assert_eq!(continued.page.items.len(), 6);
    assert!(continued.page.items.iter().all(|item| item.id != "attempt"));
    f.close().await;
}

#[tokio::test]
async fn maximal_valid_escaped_filters_still_produce_reusable_bounded_cursors() {
    let f = Fixture::new().await;
    let mut states = vec!["live".into()];
    states.extend((0..31).map(|index| format!("{}{index:02}", "\0".repeat(60))));
    let args = StatusArgs {
        state: states,
        limit: 1,
        ..Default::default()
    };
    Command::Status(args.clone()).validate().unwrap();
    let first = f.status(args.clone()).await.unwrap();
    let cursor = first.page.next_cursor.unwrap();
    assert!(cursor.len() <= 8192);
    let next = f
        .status(StatusArgs {
            cursor: Some(cursor),
            ..args
        })
        .await
        .unwrap();
    assert_eq!(next.page.items.len(), 1);
    assert_ne!(first.page.items[0].id, next.page.items[0].id);
    f.close().await;
}

#[tokio::test]
async fn revisit_facts_are_run_scoped_and_projected_to_active_footer() {
    let f = Fixture::new().await;
    f.db.call(|db| {
        db.execute_batch(r#"WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<5)
            INSERT INTO node(id,kind,created_at,payload_json) SELECT 'revisit-'||i,'user','2026-10-25T08:00:00Z','{}' FROM n;
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5)
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,state,created_at,result_json) SELECT 'revisit-'||i,'fixture:revisit-'||i,'null','a','revisit-'||i,'root','applied','2026-10-25T08:00:00Z','{"deliver":"complete","delivery_context":{"reason":"run_completion"}}' FROM n;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,hold_reason,created_at,result_json) VALUES('revisit-0','fixture:revisit-0','null','a','revisit-0','held','run_completion','2026-10-25T08:00:00Z','{"deliver":"complete"}');"#)?;
        Ok(())
    }).await.unwrap();
    assert_eq!(
        f.thread_get_projection("a")
            .await
            .snapshot
            .revisit
            .as_deref(),
        Some("↻5+")
    );
    let after = f.status(StatusArgs::default()).await.unwrap();
    let run = after
        .page
        .items
        .iter()
        .find(|i| i.kind == "run" && i.id == "root")
        .unwrap();
    let summary = run.revisit.as_ref().unwrap();
    assert!(summary.pending);
    assert_eq!(summary.consumed_count, 5);
    assert!(
        after
            .page
            .items
            .iter()
            .filter(|i| i.kind != "run")
            .all(|i| i.revisit.is_none())
    );
    assert!(
        !serde_json::to_string(&after)
            .unwrap()
            .contains("PRIVATE_INSTRUCTION")
    );
    f.db.call(|db| {
        db.execute("UPDATE run SET state='completed' WHERE id='root'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(
        f.thread_get_projection("a")
            .await
            .snapshot
            .revisit
            .is_none()
    );
    f.close().await;
}

#[tokio::test]
async fn shell_read_time_observations_agree_and_saved_output_does_not_change_fingerprint() {
    use shellboy::control::output::ShellOutputReader;
    let f = Fixture::new().await;
    let reader = ShellOutputReader::new(f.db.clone(), "fixture");
    let first = reader.get("exec").await.unwrap();
    let before = f.status(StatusArgs::default()).await.unwrap();
    let shell = before.page.items.iter().find(|i| i.id == "exec").unwrap();
    assert_eq!(first.started_at, shell.started_at);
    assert!(shell.elapsed_ms.is_some() && first.elapsed_ms.is_some());
    assert_eq!(first.last_output_at, None);
    f.db.call(|db| {
        db.execute_batch(
            "INSERT INTO output_chunk VALUES('exec',1,'stdout',0,X'61','2026-10-25T07:06:00Z');",
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let with_output = reader.get("exec").await.unwrap();
    let with_status = f.status(StatusArgs::default()).await.unwrap();
    let shell = with_status
        .page
        .items
        .iter()
        .find(|i| i.id == "exec")
        .unwrap();
    assert_eq!(
        with_output.last_output_at.as_deref(),
        Some("2026-10-25T07:06:00Z")
    );
    assert_eq!(with_output.last_output_at, shell.last_output_at);
    assert_eq!(with_status.fingerprint, before.fingerprint);
    assert_eq!(shell.activity_at, "2026-10-25T07:05:00Z");
    f.db.call(|db| { db.execute_batch("DELETE FROM output_chunk; UPDATE shell_execution SET state='exited',shell_json=json_set(shell_json,'$.completion',json('{\"elapsed_ms\":123}')) WHERE id='exec';")?; Ok(()) }).await.unwrap();
    let ended = reader.get("exec").await.unwrap();
    assert_eq!(ended.elapsed_ms, Some(123));
    assert_eq!(ended.last_output_at, None);
    let status = f
        .status(StatusArgs {
            all: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let shell = status.page.items.iter().find(|i| i.id == "exec").unwrap();
    assert_eq!(shell.elapsed_ms, Some(123));
    assert_eq!(shell.last_output_at, None);
    f.close().await;
}

#[tokio::test]
async fn many_shells_keep_last_output_projection_on_the_bounded_status_page() {
    let f = Fixture::new().await;
    f.db.call(|db| {
        db.execute_batch("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1000)
          INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
          SELECT printf('bulk%04d',x),'root','turn-root',printf('bulk%04d',x),'running','/','{}','UTF-8','UTF-8','closed','2026-10-25T07:05:00Z' FROM n;
          INSERT INTO output_chunk SELECT id,1,'stdout',0,X'61','2026-10-25T07:05:01Z' FROM shell_execution WHERE id LIKE 'bulk%';
          INSERT INTO output_chunk SELECT id,2,'stderr',0,X'62','2026-10-25T07:05:02Z' FROM shell_execution WHERE id LIKE 'bulk%';")?;
        Ok(())
    }).await.unwrap();
    let page = f
        .status(StatusArgs {
            state: vec!["running".into()],
            limit: 50,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page.page.items.len(), 50);
    assert!(page.page.next_cursor.is_some());
    for item in page
        .page
        .items
        .iter()
        .filter(|i| i.kind == "shell" && i.id.starts_with("bulk"))
    {
        assert_eq!(item.last_output_at.as_deref(), Some("2026-10-25T07:05:02Z"));
        assert!(item.elapsed_ms.unwrap() > 0);
    }
    f.close().await;
}

#[tokio::test]
async fn shell_stdin_observations_are_saved_facts_not_intent_or_read_time() {
    use shellboy::control::output::ShellOutputReader;
    let f = Fixture::new().await;
    let reader = ShellOutputReader::new(f.db.clone(), "fixture");
    let historical = reader.get("exec").await.unwrap();
    assert_eq!(
        historical.stdin_open, None,
        "saved start intent is not an actual pipe observation"
    );
    assert_eq!(historical.stdin_last_write_at, None);
    f.db.call(|db| {
        db.execute("UPDATE shell_execution SET stdin_state='closed',shell_json=json_set(shell_json,'$.stdin_open',json('true'),'$.stdin_last_write_at','2026-10-25T07:05:03Z') WHERE id='exec'",[])?;
        Ok(())
    }).await.unwrap();
    let recorded = reader.get("exec").await.unwrap();
    let snapshot = f.status(StatusArgs::default()).await.unwrap();
    let item = snapshot.page.items.iter().find(|i| i.id == "exec").unwrap();
    assert_eq!(
        recorded.stdin_open,
        Some(true),
        "EOF reservation does not replace the actual saved fact"
    );
    assert_eq!(recorded.stdin_open, item.stdin_open);
    assert_eq!(recorded.stdin_last_write_at, item.stdin_last_write_at);
    assert_eq!(
        recorded.stdin_last_write_at.as_deref(),
        Some("2026-10-25T07:05:03Z")
    );
    let again = reader.get("exec").await.unwrap();
    assert_eq!(again.stdin_last_write_at, recorded.stdin_last_write_at);
    f.db.call(|db| {
        db.execute(
            "UPDATE shell_execution SET state='exited' WHERE id='exec'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let ended = reader.get("exec").await.unwrap();
    assert_eq!(ended.stdin_open, Some(false));
    assert_eq!(ended.stdin_last_write_at, recorded.stdin_last_write_at);
    let all = f
        .status(StatusArgs {
            all: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let item = all.page.items.iter().find(|i| i.id == "exec").unwrap();
    assert_eq!(item.stdin_open, ended.stdin_open);
    assert_eq!(item.stdin_last_write_at, ended.stdin_last_write_at);
    f.close().await;
}
