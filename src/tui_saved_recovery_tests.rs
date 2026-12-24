//! Owner-backed tests for saved recovery observations.
use crate::{history::window_facts::recovery::*, protocol::ErrorCode};
use shellboy_tui::history_node::UiNode;
use shellboy_tui::history_observation::recovery::apply_window;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::DataOwner, control::Control};
    use serde_json::json;
    use shellboy_tui::presentation;

    fn requests(nodes: &[UiNode]) -> Vec<(usize, String)> {
        nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                node.presentation.kind == shellboy_tui::presentation::PresentationKind::Event
            })
            .map(|(index, node)| (index, node.node_id.clone()))
            .collect()
    }

    /// Saved evidence as the window observation carries it, then applied.
    fn apply(
        nodes: &mut [UiNode],
        evidence: Vec<Evidence>,
        language: shellboy_protocol::startup::UiLanguage,
    ) {
        let items = nodes
            .iter()
            .map(|node| (node.node_id.clone(), "event".to_owned()))
            .collect::<Vec<_>>();
        let window = evidence
            .into_iter()
            .map(|fact| fact.into_window(&items))
            .collect::<Vec<_>>();
        apply_window(nodes, &window, language);
    }

    async fn enrich_language(
        control: &Control,
        nodes: &mut [UiNode],
        language: shellboy_protocol::startup::UiLanguage,
    ) -> Result<(), crate::protocol::ApiError> {
        crate::tui_saved_window_fixture::apply_saved(control, nodes, language).await
    }

    async fn enrich(
        control: &Control,
        nodes: &mut [UiNode],
    ) -> Result<(), crate::protocol::ApiError> {
        enrich_language(control, nodes, control.store.config.ui.language).await
    }

    #[tokio::test]
    async fn saved_resume_history_excludes_later_other_turn_and_current_recovery_targets() {
        let root = tempfile::tempdir().unwrap();
        // `enrich` reads the owner's configured language; without a pinned file the
        // owner would read the machine's own config and the expected text would follow it.
        let config = root.path().join("config.toml");
        std::fs::write(&config, "[ui]\nlanguage=\"en\"\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let envelope = json!({"event_id":"resume","kind":"context_changed","payload":{"kind":"recovery_resumed","change":{"run_id":"r","turn_id":"u"}}});
        let payload = json!({"event_id":"resume","role":"developer","content":[{"type":"input_text","text":format!("Shellboy event v1: {envelope}")}]});
        let saved = payload.to_string();
        let latest = json!({"error":{"kind":"provider","message":"保存済み二回目🦀","status":500}})
            .to_string();
        let latest_source = latest.clone();
        control.store.database.call(move|db|{
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','2026-10-25T00:00:00Z'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','2026-10-25T00:00:00Z'),('other','t','r','recovery_wait','2026-10-25T00:00:10Z');")?;
            for (id,turn,at) in [("first","u","01"),("second","u","02"),("later","u","04"),("unrelated","other","01")] {
                db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at,ended_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id=?2),?1,?2,0,0,'p','m',0,'incomplete','{}',?3,'2026-10-25T00:00:00Z',?4)",rusqlite::params![id,turn,latest,format!("2026-10-25T00:00:{at}Z")])?;
            }
            db.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('resume','context_changed','{}','t',?1,'2026-10-25T00:00:03Z')",[json!({"kind":"recovery_resumed","change":{"run_id":"r","turn_id":"u"}}).to_string()])?;
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES('saved-resume','event','now',?1,length(?1))",[saved])?;
            db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('failure-source','u','incomplete_response','now',?1,length(?1))",[latest_source])?;
            Ok(())
        }).await.unwrap();
        let text = crate::history::text_of_payload(&payload);
        let mut nodes = vec![UiNode {
            node_id: "saved-resume".into(),
            role: "shellboy".into(),
            text: text.clone(),
            base_char_offset: 0,
            total_chars: text.chars().count(),
            reasoning_ranges: vec![],
            presentation: presentation::project("event", &payload, &text, 0),
        }];
        let requested = requests(&nodes);
        let evidence = control
            .store
            .database
            .call(move |db| read_tx(db, &requested))
            .await
            .unwrap();
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].count, 2);
        assert!(
            evidence[0]
                .error_json
                .as_ref()
                .unwrap()
                .contains("保存済み二回目🦀")
        );
        let mut english_nodes = nodes.clone();
        apply(
            &mut english_nodes,
            evidence.clone(),
            shellboy_protocol::startup::UiLanguage::En,
        );
        let english = &english_nodes[0].presentation;
        assert_eq!(
            english.title,
            "Resume · 2 model failures recorded before resume"
        );
        assert_eq!(
            english.blocks[0].text, "Most recent saved reason: 保存済み二回目🦀",
            "provider-authored reason remains source text"
        );
        assert!(english.fields.iter().any(|field| {
            field.key.ends_with("attempt_id") && field.label == "Latest failed attempt ID"
        }));
        let mut long_evidence = evidence.clone();
        long_evidence[0].error_json = Some(
            serde_json::json!({"error": crate::model::ModelError::new("provider", "x".repeat(300))})
                .to_string(),
        );
        assert!(long_evidence[0].source.is_some());
        apply(
            &mut english_nodes,
            long_evidence.clone(),
            shellboy_protocol::startup::UiLanguage::En,
        );
        assert!(
            english_nodes[0].presentation.blocks[0]
                .text
                .ends_with("… · Full text: F6 Details, source node for latest failure")
        );
        // Without a source node the screen claims nothing beyond the excerpt.
        long_evidence[0].source = None;
        let mut unsourced = nodes.clone();
        apply(
            &mut unsourced,
            long_evidence,
            shellboy_protocol::startup::UiLanguage::En,
        );
        let shown = &unsourced[0].presentation.blocks[0].text;
        assert!(shown.ends_with('…') && !shown.contains("F6"), "{shown}");
        apply(
            &mut nodes,
            evidence,
            shellboy_protocol::startup::UiLanguage::Ja,
        );
        assert_eq!(nodes[0].text, text);
        let p = &nodes[0].presentation;
        assert_eq!(
            p.title,
            "復旧再開 · 再開前にこの応答処理で記録したモデル失敗2件"
        );
        assert_eq!(p.blocks[0].text, "直近の保存理由: 保存済み二回目🦀");
        assert!(
            p.fields
                .iter()
                .any(|f| f.key.ends_with("attempt_id") && f.value == "second")
        );
        assert!(
            p.fields
                .iter()
                .any(|f| f.key.ends_with("source_node_id") && f.value == "failure-source")
        );
        assert!(
            p.fields.iter().any(
                |f| f.key.ends_with("error/message") && f.value == "provider: 保存済み二回目🦀"
            )
        );
        assert!(
            p.requires_attention(),
            "past failures remain visible outside routine event grouping"
        );
        let original = control
            .store
            .database
            .call(|db| {
                Ok((
                    db.query_row(
                        "SELECT error_json FROM model_attempt WHERE id='second'",
                        [],
                        |r| r.get::<_, String>(0),
                    )?,
                    db.query_row(
                        "SELECT payload_json FROM node WHERE id='failure-source'",
                        [],
                        |r| r.get::<_, String>(0),
                    )?,
                    db.query_row(
                        "SELECT payload_json FROM node WHERE id='saved-resume'",
                        [],
                        |r| r.get::<_, String>(0),
                    )?,
                ))
            })
            .await
            .unwrap();
        let expected =
            json!({"error":{"kind":"provider","message":"保存済み二回目🦀","status":500}})
                .to_string();
        assert_eq!(original, (expected.clone(), expected, payload.to_string()));
        // A typed message may itself contain this literal text. Never strip it.
        control.store.database.call(|db| {
            db.execute("UPDATE model_attempt SET error_json=?1 WHERE id='second'", [json!({"error":{"kind":"provider","message":"provider: literal saved reason","status":500}}).to_string()])?;
            Ok(())
        }).await.unwrap();
        nodes[0].presentation = presentation::project("event", &payload, &text, 0);
        enrich(&control, &mut nodes).await.unwrap();
        assert_eq!(
            nodes[0].presentation.blocks[0].text,
            "Most recent saved reason: provider: literal saved reason"
        );
        assert!(
            nodes[0]
                .presentation
                .fields
                .iter()
                .any(|field| field.key.ends_with("error/message")
                    && field.value == "provider: provider: literal saved reason")
        );
        let mut english_nodes = nodes.clone();
        enrich_language(
            &control,
            &mut english_nodes,
            shellboy_protocol::startup::UiLanguage::En,
        )
        .await
        .unwrap();
        assert_eq!(
            english_nodes[0].presentation.blocks[0].text,
            "Most recent saved reason: provider: literal saved reason"
        );
        // Missing saved facts do not fabricate a reason or a recovery count.
        control
            .store
            .database
            .call(|db| {
                db.execute("DELETE FROM model_attempt", [])?;
                Ok(())
            })
            .await
            .unwrap();
        nodes[0].presentation = presentation::project("event", &payload, &text, 0);
        enrich(&control, &mut nodes).await.unwrap();
        assert_eq!(nodes[0].presentation.title, "復旧再開");
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod batch_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[tokio::test]
async fn recovery_projection_uses_saved_failure_and_freezes_time_without_guessing_the_stage() {
    let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let native = crate::tui_host::selected_owner(&control);
    let read = || async {
        let details = native.thread_header("thread").await.unwrap();
        crate::frontend::activity::prepare(details.activity)
    };
    control.store.database.call(|db| {
        let reason = serde_json::json!({"code":"io_failed","message":"provider: fixture failure","details":{"attempt_id":"a"}});
        let model = serde_json::json!({"error":{"kind":"provider","message":"fixture failure","status":500}});
        db.execute("UPDATE turn SET created_at='2026-10-25T00:00:00Z',recovery_reason_json=?1 WHERE id='target-run'",[reason.to_string()])?;
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at,ended_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'a','target-run',0,0,'fixture','fixture-model',0,'incomplete','{}',?1,'2026-10-25T00:00:00Z','2026-10-25T00:00:02Z')",[model.to_string()])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES('pending','message','now','{}',2),('result','tool_result','now','{}',2)",[])?;
        db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at) VALUES('pending','op','{}','thread','pending','target-run','target-run','held','now')",[])?;
        db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','target-run','completed','now')",[])?;
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g','c',0,'shell','{}','completed')",[])?;
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c','result','completed')",[])?;
        Ok(())
    }).await.unwrap();
    let projection = read().await;
    assert_eq!(
        projection.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Recovery
    );
    assert!(!projection.snapshot.turn_in_progress);
    let recovery = projection.snapshot.recovery.unwrap();
    assert_eq!(recovery.stage, "モデル要求");
    assert_eq!(recovery.message, "fixture failure");
    assert_eq!(recovery.pending_messages, 1);
    assert_eq!(recovery.saved_tool_results, 1);
    control.store.database.call(|db| {
        db.execute("UPDATE model_attempt SET error_json=json_set(error_json,'$.error.provider_code','context_length_exceeded') WHERE id='a'",[])?;
        Ok(())
    }).await.unwrap();
    let context_projection = read().await;
    assert_eq!(
        context_projection.snapshot.recovery.unwrap().stage,
        "モデル要求（入力容量超過）"
    );
    // An automatic reduction may fail after a model attempt was marked failed.
    // Matching error text alone is not proof that recovery was caused by it.
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE model_attempt SET state='failed' WHERE id='a'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let ambiguous = read().await;
    assert!(
        ambiguous
            .snapshot
            .recovery
            .unwrap()
            .stage
            .contains("記録なし")
    );
    // The saved attempt belongs to a previous generation; it cannot explain
    // failure timing or stage in the new generation.
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE model_attempt SET state='incomplete' WHERE id='a'",
                [],
            )?;
            db.execute("UPDATE turn SET generation=1 WHERE id='target-run'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let projection = read().await;
    assert!(!projection.snapshot.turn_in_progress);
    assert!(
        projection
            .snapshot
            .recovery
            .as_ref()
            .unwrap()
            .stage
            .contains("記録なし")
    );
    control.store.database.call(|db| {
        db.execute("UPDATE run SET state='stopped',stop_reason='explicit_stop' WHERE id='target-run'",[])?;
        db.execute("UPDATE turn SET state='stopped',ended_at='2026-10-25T00:00:03Z' WHERE id='target-run'",[])?;
        Ok(())
    }).await.unwrap();
    let projection = read().await;
    assert_eq!(
        projection.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Stopped
    );
    assert!(
        projection
            .snapshot
            .recovery
            .as_ref()
            .is_some_and(|r| r.resolved),
        "#85: explicit saved stop resolves the active recovery footer, not its historical evidence"
    );
    let stop = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row(
                "SELECT stop_reason FROM run WHERE id='target-run'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(stop, "explicit_stop");
    // Startup saves a generic interruption reason for every interrupted Turn;
    // it is not proof of a previous recovery_wait state.
    control.store.database.call(|db| {
        db.execute("UPDATE turn SET recovery_reason_json=?1 WHERE id='target-run'",[serde_json::json!({"reason":"previous_instance_interrupted","result_uncertain":true}).to_string()])?;
        Ok(())
    }).await.unwrap();
    let interrupted = read().await;
    assert_eq!(
        interrupted.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Stopped
    );
    assert!(interrupted.snapshot.recovery.is_none());
    // A real recovery_wait still has a recovery entry when a legacy/unknown
    // reason cannot establish a more specific stage or cause.
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE run SET state='live',stop_reason=NULL WHERE id='target-run'",
                [],
            )?;
            db.execute(
                "UPDATE turn SET state='recovery_wait' WHERE id='target-run'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let unknown = read().await;
    assert!(
        unknown
            .snapshot
            .recovery
            .unwrap()
            .stage
            .contains("記録なし")
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
