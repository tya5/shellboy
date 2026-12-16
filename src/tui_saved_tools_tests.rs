use crate::control::Control;
use crate::history::window_facts::tools::*;
use crate::protocol::ApiError;
use shellboy_tui::history_observation::tools::apply_window;
mod batch_tests;
use crate::app::DataOwner;
use serde_json::json;
use shellboy_tui::history_node::UiNode;
use shellboy_tui::presentation;
use shellboy_tui::presentation::BlockKind;

/// The native install path: the owner's window readers, then client apply.
async fn enrich(control: &Control, nodes: &mut [UiNode]) -> Result<(), ApiError> {
    crate::tui_saved_window_fixture::apply_saved(
        control,
        nodes,
        shellboy_protocol::startup::UiLanguage::Ja,
    )
    .await
}

fn apply(nodes: &mut [UiNode], facts: &ToolFacts) {
    apply_window(
        nodes,
        &shellboy_protocol::history_reply::HistoryWindowTools {
            calls: facts.sources.clone(),
            limited_node_ids: facts.truncated_nodes.clone(),
            notices: facts.notices.clone(),
        },
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn repeated_call_ids_in_other_groups_cannot_replace_a_cancelled_calls_source() {
    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let payload = json!({"group_id":"g","item":{"type":"function_call_output","call_id":"same","output":json!({"status":"cancelled","reason":"Run stopped before this call"}).to_string()}});
    let saved = payload.to_string();
    control.store.database.call(move|db|{
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now'); INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed','{}','now'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','now'),('other','a','u','completed','now'); INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('other','same',0,'shell','{\"command\":\"WRONG GROUP\"}','completed'),('g','same',2,'shell','{\"command\":\"printf 正しい🦀\"}','completed');")?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES('result','tool_result','now',?1,length(?1))",[saved])?;
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','same','result','cancelled')",[])?;
        Ok(())
    }).await.unwrap();
    let text = crate::history::text_of_payload(&payload);
    let mut nodes = vec![UiNode {
        node_id: "result".into(),
        role: "tool".into(),
        text: text.clone(),
        base_char_offset: 0,
        total_chars: text.chars().count(),
        reasoning_ranges: vec![],
        presentation: presentation::project("tool_result", &payload, &text, 0),
    }];
    enrich(&control, &mut nodes).await.unwrap();
    let tool = nodes[0].presentation.blocks[0].tool.as_ref().unwrap();
    assert_eq!(tool.ordinal, Some(2));
    assert_eq!(tool.command, "printf 正しい🦀");
    assert_eq!(tool.status, "cancelled");
    assert!(
        tool.execution_id.is_none(),
        "cancelled/unadmitted calls have no invented shell identity"
    );
    assert_eq!(tool.reason, "作業停止のため取消");
    assert_eq!(nodes[0].text, text);
    assert_eq!(nodes[0].presentation.blocks[0].source_start, 0);
    // Missing/deleted source is not borrowed from another group with the same ID.
    nodes[0].node_id = "missing".into();
    nodes[0].presentation = presentation::project("tool_result", &payload, &text, 0);
    enrich(&control, &mut nodes).await.unwrap();
    let tool = nodes[0].presentation.blocks[0].tool.as_ref().unwrap();
    assert_eq!(tool.ordinal, None);
    assert!(tool.command.is_empty());
    assert!(tool.heading_ja().contains("原文参照"));
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn call_and_background_result_share_current_exit_facts_and_failed_reads_clear_them() {
    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let call = json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"c","arguments":json!({"command":"printf fixture"}).to_string()}]});
    let result = json!({"group_id":"g","item":{"type":"function_call_output","call_id":"c","output":json!({"status":"running","execution_id":"e","reason":"human_backgrounded"}).to_string()}});
    let payloads = [call.to_string(), result.to_string()];
    control.store.database.call(move |db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now'); INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed','{}','now'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','now'); INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','c',1,'shell','{\"command\":\"printf fixture\"}','completed','e'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,exit_code)VALUES('e','r','u','op','exited','/','{}','UTF-8','UTF-8','closed','now',7);")?;
        for (id, kind, body) in [("call", "assistant_response", &payloads[0]), ("result", "tool_result", &payloads[1])] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'now',?3,length(?3))", rusqlite::params![id,kind,body])?;
        }
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c','result','running')",[])?;
        Ok(())
    }).await.unwrap();
    let mut nodes = [call, result]
        .into_iter()
        .zip([("call", "assistant_response"), ("result", "tool_result")])
        .map(|(payload, (id, kind))| {
            let text = crate::history::text_of_payload(&payload);
            UiNode {
                node_id: id.into(),
                role: kind.into(),
                text: text.clone(),
                base_char_offset: 0,
                total_chars: text.chars().count(),
                reasoning_ranges: vec![],
                presentation: presentation::project(kind, &payload, &text, 0),
            }
        })
        .collect::<Vec<_>>();
    let original = nodes
        .iter()
        .map(|node| node.text.clone())
        .collect::<Vec<_>>();
    for code in [Some(7), Some(0), None, Some(7)] {
        control
            .store
            .database
            .call(move |db| {
                db.execute(
                    "UPDATE shell_execution SET exit_code=?1 WHERE id='e'",
                    [code],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        enrich(&control, &mut nodes).await.unwrap();
        for node in &nodes {
            let tool = node.presentation.blocks[0].tool.as_ref().unwrap();
            assert_eq!(tool.ordinal, Some(1));
            assert_eq!(tool.command, "printf fixture");
            assert!(
                tool.execution_id.is_some(),
                "call/result correlation has the actual shell identity"
            );
            assert_eq!(tool.current_state.as_deref(), Some("exited"));
            assert_eq!(tool.current_exit_code, code);
            assert_eq!(
                tool.exit_code, None,
                "saved background return has no terminal code"
            );
            assert!(tool.heading_ja().starts_with(match code {
                Some(0) => "✓ #2 printf fixture",
                Some(_) => "✗ #2 printf fixture",
                None => "◌ #2 printf fixture",
            }));
            assert!(tool.heading_ja().contains("返却時 背景継続"));
        }
    }
    let terminal_call = json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"terminal","arguments":json!({"command":"printf terminal"}).to_string()}]});
    let terminal_result = json!({"group_id":"g","item":{"type":"function_call_output","call_id":"terminal","output":json!({"status":"exited","exit_code":7}).to_string()}});
    let saved = [terminal_call.to_string(), terminal_result.to_string()];
    control.store.database.call(move|db| {
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','terminal',2,'shell','{\"command\":\"printf terminal\"}','completed','e-terminal')",[])?;
        db.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,exit_code)VALUES('e-terminal','r','u','terminal-op','exited','/','{}','UTF-8','UTF-8','closed','now',7)",[])?;
        for (id,kind,body) in [("terminal-call","assistant_response",&saved[0]),("terminal-result","tool_result",&saved[1])] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'now',?3,length(?3))",rusqlite::params![id,kind,body])?;
        }
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','terminal','terminal-result','exited')",[])?;
        Ok(())
    }).await.unwrap();
    let text = crate::history::text_of_payload(&terminal_call);
    let mut terminal_nodes = vec![UiNode {
        node_id: "terminal-call".into(),
        role: "assistant".into(),
        text: text.clone(),
        base_char_offset: 0,
        total_chars: text.chars().count(),
        reasoning_ranges: vec![],
        presentation: presentation::project("assistant_response", &terminal_call, &text, 0),
    }];
    enrich(&control, &mut terminal_nodes).await.unwrap();
    let call = terminal_nodes[0].presentation.blocks[0]
        .tool
        .as_ref()
        .unwrap();
    assert_eq!(call.status, "completed");
    assert_eq!(call.exit_code, None);
    assert!(
        call.heading_ja()
            .starts_with("✗ #3 printf terminal | 終了 7")
    );
    assert!(
        !call.heading_ja().contains("返却時"),
        "a call carries no saved result code"
    );
    // A real DB read failure must clear the last observation before returning;
    // the UI separately labels this failed refresh as currently unconfirmed.
    control
        .store
        .database
        .call(|db| {
            db.execute_batch("ALTER TABLE tool_call RENAME TO hidden_tool_call")?;
            Ok(())
        })
        .await
        .unwrap();
    let failure = enrich(&control, &mut nodes).await;
    control
        .store
        .database
        .call(|db| {
            db.execute_batch("ALTER TABLE hidden_tool_call RENAME TO tool_call")?;
            Ok(())
        })
        .await
        .unwrap();
    // A native install is all or nothing: a failed read changes no node, and
    // the UI separately labels that refresh as unconfirmed.
    assert!(failure.is_err());
    for (node, text) in nodes.iter().zip(original) {
        assert_eq!(node.text, text);
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

fn connection_fixture() -> rusqlite::Connection {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','','p','m','now');
        INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now');
        INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now');
        INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed','{}','now');
        INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','now'),('other','a','u','completed','now');").unwrap();
    for n in 0..129 {
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g',?1,?2,'shell',?3,'completed')",rusqlite::params![format!("call-{n}"),n,json!({"command":format!("printf \u{1b}[31mcommand-{n}")}).to_string()]).unwrap();
    }
    db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('other','call-0',0,'shell','{\"command\":\"OTHER\"}','completed')",[]).unwrap();
    let direct =
        |call: &str| json!({"group_id":"g","item":{"type":"function_call","call_id":call}});
    let whole = json!({"group_id":"g","output":(0..129).map(|n|json!({"type":"function_call","call_id":format!("call-{n}")})).collect::<Vec<_>>()});
    for (id, kind, payload) in [
        ("direct-0", "assistant_response", direct("call-0")),
        ("direct-1", "assistant_response", direct("call-1")),
        ("whole", "assistant_response", whole),
        (
            "message",
            "assistant_response",
            json!({"group_id":"g","item":{"type":"message","content":[]}}),
        ),
        (
            "unproven",
            "assistant_response",
            json!({"item":{"type":"function_call","call_id":"call-0"}}),
        ),
        (
            "forged-result",
            "tool_result",
            json!({"group_id":"g","item":{"type":"function_call_output","call_id":"call-0"}}),
        ),
    ] {
        db.execute(
            "INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES(?1,'u',?2,'now',?3)",
            rusqlite::params![id, kind, payload.to_string()],
        )
        .unwrap();
    }
    db
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn preprojection_direct_nodes_are_exact_and_owned_facts_apply_by_node_identity() {
    let db = connection_fixture();
    let facts = read_nodes_tx(&db, &["direct-0".into(), "direct-1".into()]).unwrap();
    assert_eq!(
        facts.sources().len(),
        2,
        "per-item nodes must not expand all129 group calls"
    );
    assert_eq!(facts.sources()[0].call_id, "call-0");
    assert_eq!(facts.sources()[1].call_id, "call-1");
    assert!(
        facts.sources()[0]
            .command
            .as_deref()
            .unwrap()
            .contains('\u{1b}'),
        "DB facts are raw; display sanitization occurs later"
    );
    drop(db);
    let mut nodes = [("direct-1", "call-1"), ("direct-0", "call-0")]
        .into_iter()
        .map(|(node, call)| UiNode {
            node_id: node.into(),
            presentation: presentation::NodePresentation {
                blocks: vec![presentation::PresentationBlock {
                    kind: BlockKind::ToolCall,
                    tool: Some(presentation::ToolPresentation {
                        call_id: call.into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        })
        .collect::<Vec<_>>();
    apply(&mut nodes, &facts);
    for (node, ordinal) in nodes.iter().zip([1, 0]) {
        let tool = node.presentation.blocks[0].tool.as_ref().unwrap();
        assert_eq!(tool.ordinal, Some(ordinal));
        assert_eq!(tool.group_id.as_deref(), Some("g"));
        assert!(!tool.command.contains('\u{1b}'));
        assert!(tool.command.contains(&format!("command-{ordinal}")));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn whole_response_candidate_range_is_bounded_and_uncertain_sources_stay_local() {
    let db = connection_fixture();
    let facts = read_nodes_tx(&db, &["whole".into()]).unwrap();
    assert_eq!(facts.sources().len(), 128);
    assert_eq!(facts.truncated_nodes, ["whole"]);
    assert!(
        facts
            .sources()
            .iter()
            .all(|source| source.node_id == "whole" && source.group_id == "g")
    );
    let mut nodes = vec![UiNode {
        node_id: "whole".into(),
        ..Default::default()
    }];
    apply(&mut nodes, &facts);
    assert!(nodes[0].presentation.metadata_limited && nodes[0].presentation.details_omitted);
    let uncertain = read_nodes_tx(
        &db,
        &["unproven".into(), "message".into(), "forged-result".into()],
    )
    .unwrap();
    assert!(
        uncertain.sources().is_empty(),
        "no global call-ID fallback or invented result relation"
    );
    assert_eq!(
        read_nodes_tx(&db, &vec!["direct-0".into(); 129])
            .err()
            .unwrap()
            .into_api_error()
            .code,
        crate::protocol::ErrorCode::InputLimit
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn disjoint_tool_fact_sets_merge_without_repeating_node_call_identity() {
    let db = connection_fixture();
    let mut facts = read_nodes_tx(&db, &["direct-0".into()]).unwrap();
    facts.append(read_nodes_tx(&db, &["direct-1".into()]).unwrap());
    facts.append(read_nodes_tx(&db, &["direct-0".into()]).unwrap());
    assert_eq!(facts.sources().len(), 2);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn spilled_group_resolves_the_saved_call_through_its_source_results() {
    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    let args = json!({"command":"git status","description":"状態を確認"}).to_string();
    let spill = json!({"output":[
        {"type":"function_call","name":"shell","call_id":"c","arguments":args},
        {"type":"function_call_output","call_id":"c","output":json!({"omitted":true,"call_id":"c","status":"exited","exit_code":0,"execution_id":"e","original_node_id":"result"}).to_string()}
    ],"spill_version":1,"source_node_ids":["call","result"]});
    let saved = spill.to_string();
    let call = json!({"group_id":"g","output":[]}).to_string();
    let result = json!({"group_id":"g","item":{"type":"function_call_output","call_id":"c","output":json!({"status":"exited","exit_code":0}).to_string()}}).to_string();
    control.store.database.call(move |db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now'); INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed','{}','now'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','now'); INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','c',0,'shell','{\"command\":\"git status\",\"description\":\"状態を確認\"}','completed','e'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,exit_code)VALUES('e','r','u','op','exited','/','{\"completion\":{\"elapsed_ms\":400}}','UTF-8','UTF-8','closed','now',0);")?;
        for (id, kind, body) in [("call","assistant_response",&call),("result","tool_result",&result),("spill","spill",&saved)] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'now',?3,length(?3))", rusqlite::params![id,kind,body])?;
        }
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c','result','exited')",[])?;
        let facts = read_nodes_tx(db, &["spill".into()])?;
        assert_eq!(facts.sources().len(), 1);
        assert_eq!(facts.sources()[0].group_id, "g");
        Ok(())
    }).await.unwrap();
    let text = crate::history::text_of_payload(&spill);
    let mut nodes = vec![UiNode {
        node_id: "spill".into(),
        role: "spill".into(),
        text: text.clone(),
        base_char_offset: 0,
        total_chars: text.chars().count(),
        reasoning_ranges: vec![],
        presentation: presentation::project("spill", &spill, &text, 0),
    }];
    enrich(&control, &mut nodes).await.unwrap();
    let tools = nodes[0]
        .presentation
        .blocks
        .iter()
        .filter_map(|block| block.tool.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 2, "call and result blocks");
    for tool in tools {
        assert_eq!(tool.group_id.as_deref(), Some("g"));
        assert_eq!(tool.description.as_deref(), Some("状態を確認"));
        assert_eq!(tool.elapsed_ms, Some(400));
        assert_eq!(tool.result_node_id.as_deref(), Some("spill"));
    }
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

use crate::history::window_facts::tools::SOURCE_SQL;

/// Resolve a saved source relation, never an execution borrowed by call ID alone.
pub(crate) async fn preview_source(
    control: &Control,
    node: &str,
    group: Option<&str>,
    call: &str,
) -> Result<Option<String>, ApiError> {
    let (node, group, call) = (node.to_owned(), group.map(str::to_owned), call.to_owned());
    control
        .store
        .database
        .call(move |db| {
            use rusqlite::OptionalExtension;
            let source: Option<(String, Option<String>, Option<String>)> = db
                .query_row(SOURCE_SQL, rusqlite::params![node, call], |row| {
                    Ok((row.get(5)?, row.get(7)?, row.get(3)?))
                })
                .optional()?;
            let unavailable = || {
                crate::storage::StorageError::from(ApiError::new(
                    crate::protocol::ErrorCode::TargetUnavailable,
                    "Saved tool source is unavailable",
                ))
            };
            let Some((saved_group, execution, shell_state)) = source else {
                return Err(unavailable());
            };
            if group.as_deref().is_some_and(|group| group != saved_group) {
                return Err(unavailable());
            }
            if execution.is_some() && shell_state.is_none() {
                return Err(unavailable());
            }
            Ok(execution)
        })
        .await
        .map_err(|error| error.into_api_error())
}

mod identity_tests {
    use super::*;
    use crate::app::DataOwner;
    use serde_json::json;
    use shellboy_tui::presentation;

    async fn enrich(control: &Control, nodes: &mut [UiNode]) -> Result<(), ApiError> {
        crate::tui_saved_window_fixture::apply_saved(
            control,
            nodes,
            shellboy_protocol::startup::UiLanguage::Ja,
        )
        .await
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test]
    async fn saved_group_and_node_relations_resolve_repeated_calls_without_global_fallback() {
        let root = tempfile::tempdir().unwrap();
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.store.database.call(|db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now');")?;
            for group in ["g","other"] {
                let attempt=format!("attempt-{group}");
                let call_node=format!("call-{group}");
                db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),?1,'u',0,0,'p','m',0,'completed','{}','now')",[&attempt])?;
                db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES(?1,?2,'u','completed','now')",rusqlite::params![group,attempt])?;
                db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES(?1,'u','assistant_response','now',?2)",rusqlite::params![call_node,json!({"group_id":group}).to_string()])?;
                db.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES(?1,0,'function_call','completed',?2,?3)",rusqlite::params![attempt,json!({"call_id":"same"}).to_string(),call_node])?;
                db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES(?1,'same',0,'shell','{}','completed')",[group])?;
            }
            db.execute_batch("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('exec','r','u','exec','exited','/','{\"completion\":{\"elapsed_ms\":123}}','UTF-8','UTF-8','closed','now'); UPDATE tool_call SET operation_id='exec' WHERE group_id='g'; INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES('result','u','tool_result','now','{\"group_id\":\"g\",\"item\":{\"type\":\"function_call_output\",\"call_id\":\"same\",\"output\":\"{\\\"status\\\":\\\"exited\\\"}\"}}'); INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','same','result','exited');")?;
            Ok(())
        }).await.unwrap();
        assert_eq!(
            preview_source(&control, "call-g", Some("g"), "same")
                .await
                .unwrap()
                .as_deref(),
            Some("exec")
        );
        assert_eq!(
            preview_source(&control, "result", Some("g"), "same")
                .await
                .unwrap()
                .as_deref(),
            Some("exec")
        );
        assert!(
            preview_source(&control, "call-other", Some("other"), "same")
                .await
                .unwrap()
                .is_none()
        );
        for (node, group, call) in [
            ("call-g", "other", "same"),
            ("missing", "g", "same"),
            ("result", "g", "missing"),
        ] {
            assert_eq!(
                preview_source(&control, node, Some(group), call)
                    .await
                    .unwrap_err()
                    .code,
                crate::protocol::ErrorCode::TargetUnavailable
            );
        }
        let payload = json!({"group_id":"g","item":{"type":"function_call_output","call_id":"same","output":"{\"status\":\"exited\"}"}});
        let text = crate::history::text_of_payload(&payload);
        let mut nodes = vec![UiNode {
            node_id: "result".into(),
            role: "tool".into(),
            text: text.clone(),
            total_chars: text.chars().count(),
            presentation: presentation::project("tool_result", &payload, &text, 0),
            ..Default::default()
        }];
        enrich(&control, &mut nodes).await.unwrap();
        let tool = nodes[0]
            .presentation
            .blocks
            .iter()
            .find_map(|block| block.tool.as_ref())
            .unwrap();
        assert_eq!(tool.group_id.as_deref(), Some("g"));
        assert_eq!(tool.call_node_id.as_deref(), Some("call-g"));
        assert_eq!(tool.result_node_id.as_deref(), Some("result"));
        assert_eq!(tool.elapsed_ms, Some(123));
        let serialized = serde_json::to_value(tool).unwrap();
        for field in [
            "group_id",
            "call_node_id",
            "result_node_id",
            "started_at",
            "background",
            "elapsed_observation",
        ] {
            assert!(serialized.get(field).is_none());
        }
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
