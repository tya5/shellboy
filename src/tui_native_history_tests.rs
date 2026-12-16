//! Core-backed selected History parity and generation fixtures.
mod tests {
    use crate::protocol::{ErrorCode, HistoryDisplayPosition, HistoryDisplaySelection};
    use crate::tui_host::SelectedOwner;
    use shellboy_protocol::history_display::HistoryDisplayRange;
    use shellboy_tui::history_observation::apply_observation;

    /// The saved-payload projection the TUI used before native extents: the
    /// parity oracle for the owner's display reads.
    struct SavedNode {
        id: String,
        kind: String,
        payload: Option<String>,
        reason: Option<String>,
        received_recovery_wait: bool,
        output_limited: bool,
    }
    impl SavedNode {
        fn into_ui_node(
            self,
            offset: Option<usize>,
            width: u16,
            language: shellboy_protocol::startup::UiLanguage,
        ) -> shellboy_tui::history_node::UiNode {
            use shellboy_tui::history_node::UiNode;
            if crate::history::is_legacy_admission_node(&self.id, &self.kind) {
                return UiNode {
                    node_id: self.id,
                    role: "context".into(),
                    ..UiNode::default()
                };
            }
            let (payload, text, mut reasoning_ranges) = crate::history::display_source::decode(
                &self.kind,
                self.payload.as_deref(),
                self.reason.as_deref(),
            );
            let offset = offset.map(|offset| offset.min(text.chars().count()));
            if self.kind == "reasoning" && !text.is_empty() {
                reasoning_ranges = vec![(0, text.chars().count())];
            }
            let (extent, total_chars) = crate::history::display_source::extent(&text, offset);
            let base_char_offset = text[..extent.start].chars().count();
            let text = text[extent].to_owned();
            let window_end = base_char_offset + text.chars().count();
            reasoning_ranges.retain(|range| range.1 > base_char_offset && range.0 < window_end);
            if matches!(
                self.kind.as_str(),
                "incomplete_response" | "model_stream_observation"
            ) {
                return shellboy_tui::received_projection::project(
                    &self.kind,
                    UiNode {
                        node_id: self.id,
                        text,
                        base_char_offset,
                        total_chars,
                        reasoning_ranges,
                        ..Default::default()
                    },
                    width,
                    false,
                    self.received_recovery_wait,
                    language,
                );
            }
            let mut presentation =
                shellboy_tui::presentation::project(&self.kind, &payload, &text, base_char_offset);
            presentation.output_limited = self.output_limited;
            shellboy_tui::presentation::render_markdown(&mut presentation, width.max(1));
            UiNode {
                presentation,
                node_id: self.id,
                role: shellboy_tui::history_extent::node_role(&self.kind).into(),
                text,
                base_char_offset,
                total_chars,
                reasoning_ranges,
            }
        }
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test]
    async fn native_display_hydrates_the_exact_window_until_selection_changes() {
        use crate::{app::DataOwner, control::Control, ipc::LocalServer};
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let data = DataOwner::start(None, Some(data_dir.clone()), root.path().into())
            .await
            .unwrap();
        let text = "\u{754c}".repeat(4500);
        let saved = text.clone();
        data.db.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','test','/','','p','m','2026-01-01T00:00:00Z')", [])?;
            crate::history::append_node(&tx,"t","thought",None,"reasoning",&json!({"text": saved}),"2026-01-01T00:00:00Z")?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let control = Control::new(&data, root.path().into());
        let (sender, receiver) = tokio::sync::mpsc::channel(16);
        let server = LocalServer::bind(&data, sender).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receiver));
        control.start().await.unwrap();
        let owner = SelectedOwner::new(&data_dir, &control.store.instance_id);
        let window = owner
            .selected(
                serde_json::from_value(json!({"thread_id":"t"})).unwrap(),
                None,
                |items| 0..items.len(),
                |_| HistoryDisplayPosition::Tail,
            )
            .await
            .unwrap();
        assert_eq!(window.observation.pending.total, 0);
        assert_eq!(window.nodes.len(), 1);
        let node = &window.nodes[0].source.node_id;
        let observed = owner
            .window(serde_json::from_value(json!({"thread_id":"t"})).unwrap())
            .await
            .unwrap();
        assert_eq!(observed.total, 1);
        let selected = HistoryDisplaySelection {
            thread_id: observed.thread_id,
        };
        let extent = &window.nodes[0].display;
        assert_eq!(extent.text, text);
        let projection = extent.project();
        assert_eq!(projection.blocks.len(), 1);
        assert_eq!(
            projection.blocks[0].kind,
            shellboy_tui::presentation::BlockKind::Reasoning
        );
        assert_eq!(projection.blocks[0].text, text);
        assert_eq!(
            (
                projection.blocks[0].source_start,
                projection.blocks[0].source_end
            ),
            (0, 4500)
        );
        assert_eq!(extent.outline.blocks.len(), 1);
        assert_eq!(
            extent.outline.blocks[0].role,
            shellboy_protocol::history_display::HistoryDisplayRole::Reasoning
        );
        assert_eq!(
            extent.outline.blocks[0].range,
            HistoryDisplayRange {
                start: 0,
                end: 4500
            }
        );
        assert_eq!(
            extent.reasoning,
            [HistoryDisplayRange {
                start: 0,
                end: 4500
            }]
        );

        data.db
            .call(|db| {
                let tx = db.transaction()?;
                crate::history::append_node(
                    &tx,
                    "t",
                    "later",
                    None,
                    "user",
                    &json!({"text":"later"}),
                    "2026-01-01T00:00:01Z",
                )?;
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap();
        // An append does not displace an earlier node from the selected path.
        owner
            .display(node, Some(selected.clone()), HistoryDisplayPosition::Tail)
            .await
            .unwrap();
        let wrong_owner = SelectedOwner::new(&data_dir, "different-instance");
        let refused = wrong_owner
            .display(node, Some(selected), HistoryDisplayPosition::Tail)
            .await;
        assert!(matches!(refused, Err(error) if error.code == ErrorCode::ProtocolMismatch));
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        drop(control);
        data.shutdown().await.unwrap();
    }

    /// Screen parity: every saved node kind the conversation shows projects to the
    /// same UI node from the owner's positioned extent as from its saved payload.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test]
    async fn native_display_projects_the_same_ui_nodes_as_saved_payloads() {
        use crate::{app::DataOwner, control::Control, ipc::LocalServer};
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let data = DataOwner::start(None, Some(data_dir.clone()), root.path().into())
            .await
            .unwrap();
        let envelope =
            json!({"event_id":"ended","kind":"shell_ended","payload":{"execution_id":"exec"}});
        let spill_args = json!({"command":"git status","description":"状態を確認"}).to_string();
        let mut long = String::new();
        for section in 0..400 {
            long.push_str(&format!("## Section {section}\n\nParagraph with [link {section}](https://example.test/{section}) and *emphasis*.\n\n```rust\nfn section_{section}() {{}}\n```\n\n"));
        }
        let nodes = vec![
            (
                "user",
                "user",
                json!({"role":"user","content":[{"type":"input_text","text":"hello **world** [x](https://example.test/x)"}]}),
            ),
            (
                "answer",
                "assistant_response",
                json!({"text":"# Title\n\nSome *markdown* with [link](https://example.test/a)\n\n```rust\nfn x() {}\n```\n"}),
            ),
            (
                "call",
                "assistant_response",
                json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"c1","arguments":json!({"command":"ls -la","description":"一覧"}).to_string()}]}),
            ),
            (
                "result",
                "tool_result",
                json!({"group_id":"g","item":{"type":"function_call_output","call_id":"c1","output":json!({"status":"exited","exit_code":0,"output":"a\nb"}).to_string()}}),
            ),
            ("thought", "reasoning", json!({"text":"thinking about it"})),
            (
                "event",
                "event",
                json!({"event_id":"ended","role":"developer","content":[{"type":"input_text","text":format!("Shellboy event v1: {envelope}")}]}),
            ),
            (
                "spill",
                "spill",
                json!({"output":[
                {"type":"function_call","name":"shell","call_id":"c","arguments":spill_args},
                {"type":"function_call_output","call_id":"c","output":json!({"omitted":true,"call_id":"c","status":"exited","exit_code":7,"execution_id":"e","original_node_id":"r"}).to_string()}
            ],"spill_version":1,"source_node_ids":["a","r"]}),
            ),
            (
                "trim",
                "spill",
                json!({"text":"same visible notice","context_trim":{"omitted_nodes":3,"first_node_id":"a","last_node_id":"b","reason":"limit"}}),
            ),
            (
                "summary",
                "summary",
                json!({"text":"summary body","source_node_ids":["a","b"]}),
            ),
            (
                "received",
                "incomplete_response",
                json!({"attempt_id":"x","partial_text":"partial answer","partial_reasoning":"partial thought"}),
            ),
            (
                "interrupted",
                "interruption_context",
                json!({"text":"interrupted context"}),
            ),
            (
                "reclaimed",
                "assistant_response",
                json!({"text":"will be reclaimed"}),
            ),
            ("long", "assistant_response", json!({"text":long})),
        ];
        let saved = nodes.clone();
        data.db
            .call(move |db| {
                let tx = db.transaction()?;
                tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','test','/','','p','m','2026-01-01T00:00:00Z')", [])?;
                for (id, kind, payload) in &saved {
                    crate::history::append_node(&tx, "t", id, None, kind, payload, "2026-01-01T00:00:00Z")?;
                }
                tx.execute("UPDATE node SET payload_json=NULL,deleted_reason='gc' WHERE id='reclaimed'", [])?;
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap();
        let control = Control::new(&data, root.path().into());
        let (sender, receiver) = tokio::sync::mpsc::channel(16);
        let server = LocalServer::bind(&data, sender).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receiver));
        control.start().await.unwrap();
        let owner = SelectedOwner::new(&data_dir, &control.store.instance_id);
        let language = shellboy_protocol::startup::UiLanguage::En;
        let saved_node = |id: &str| {
            let id = id.to_owned();
            data.db.call(move |db| {
                Ok(db.query_row(
                    "SELECT kind,payload_json,deleted_reason,output_limit_attempt_id IS NOT NULL FROM node WHERE id=?1",
                    [&id],
                    |row| {
                        Ok(SavedNode {
                            id: id.clone(),
                            kind: row.get(0)?,
                            payload: row.get(1)?,
                            reason: row.get(2)?,
                            received_recovery_wait: false,
                            output_limited: row.get(3)?,
                        })
                    },
                )?)
            })
        };
        let mut positions = nodes.iter().map(|(id, ..)| (*id, None)).collect::<Vec<_>>();
        positions.extend([
            ("long", Some(40_000)),
            ("long", Some(3)),
            ("answer", Some(4)),
        ]);
        let mut mismatches = Vec::new();
        for (id, offset) in positions {
            let mut expected = [saved_node(id)
                .await
                .unwrap()
                .into_ui_node(offset, 80, language)];
            // Without owner facts a saved payload group is not shown.
            for tool in expected[0]
                .presentation
                .blocks
                .iter_mut()
                .filter_map(|block| block.tool.as_mut())
            {
                tool.group_id = None;
            }
            let position = offset.map_or(HistoryDisplayPosition::Tail, |offset| {
                HistoryDisplayPosition::Absolute {
                    offset: offset as u64,
                }
            });
            let mut native = [owner
                .display(id, None, position)
                .await
                .unwrap()
                .into_ui_node(id.into(), 80, language)];
            shellboy_tui::history_observation::tools::apply_window(&mut native, &no_tools());
            let (native, expected) = (comparable(&native[0]), comparable(&expected[0]));
            if native != expected {
                mismatches.push(format!(
                    "{id} at {offset:?}: {}",
                    difference(&native, &expected)
                ));
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:#?}");
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        drop(control);
        data.shutdown().await.unwrap();
    }

    /// The selected window's owner facts annotate the same saved tool, notice,
    /// recovery and usage rows as the frontend's former transaction readers.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test]
    async fn native_window_facts_annotate_like_saved_source_readers() {
        use crate::{app::DataOwner, control::Control, ipc::LocalServer};
        use serde_json::json;

        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("data");
        let data = DataOwner::start(None, Some(data_dir.clone()), root.path().into())
            .await
            .unwrap();
        let ended =
            json!({"event_id":"ended","kind":"shell_ended","payload":{"execution_id":"exec"}});
        let resume = json!({"event_id":"resume","kind":"context_changed","payload":{"kind":"recovery_resumed","change":{"run_id":"r","turn_id":"u"}}});
        let nodes = vec![
            (
                "call",
                "assistant_response",
                json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"c1","arguments":json!({"command":"ls -la","description":"一覧"}).to_string()}]}),
            ),
            (
                "result",
                "tool_result",
                json!({"group_id":"g","item":{"type":"function_call_output","call_id":"c1","output":json!({"status":"exited","exit_code":0,"output":"a\nb"}).to_string()}}),
            ),
            (
                "ended-event",
                "event",
                json!({"event_id":"ended","role":"developer","content":[{"type":"input_text","text":format!("Shellboy event v1: {ended}")}]}),
            ),
            (
                "resume-event",
                "event",
                json!({"event_id":"resume","role":"developer","content":[{"type":"input_text","text":format!("Shellboy event v1: {resume}")}]}),
            ),
            (
                "answer",
                "assistant_response",
                json!({"text":"final answer"}),
            ),
        ];
        let saved = nodes.clone();
        data.db.call(move |db| {
            let tx = db.transaction()?;
            tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','test','/','','p','m','2026-01-01T00:00:00Z');
                INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:09Z');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:09Z');
                INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at,ended_at)VALUES('conversation','t','00000000-0000-4000-8000-00000000000a','u',0,0,'p','m',0,'completed','{}','{\"input_tokens\":140,\"input_tokens_details\":{\"cached_tokens\":17}}','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z');
                INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','00000000-0000-4000-8000-00000000000a','u','completed','2026-01-01T00:00:00Z');
                INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,exit_code,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('exec','r','u','exec','exited',0,'/','{}','UTF-8','UTF-8','closed','2026-01-01T00:00:00Z');
                INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','c1',0,'shell','{\"command\":\"ls -la\",\"description\":\"一覧\",\"background\":true}','completed','exec');")?;
            tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('ended','shell_ended','{}','t',?1,'2026-01-01T00:00:02Z')", [json!({"execution_id":"exec"}).to_string()])?;
            tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('resume','context_changed','{}','t',?1,'2026-01-01T00:00:03Z')", [json!({"kind":"recovery_resumed","change":{"run_id":"r","turn_id":"u"}}).to_string()])?;
            let failure = json!({"error":crate::model::ModelError::new("provider","saved failure")}).to_string();
            tx.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at,ended_at)VALUES('conversation','t','00000000-0000-4000-8000-0000000000ff','u',0,0,'p','m',0,'failed','{}',?1,'2026-01-01T00:00:00Z','2026-01-01T00:00:01Z')", [failure])?;
            for (id, kind, payload) in &saved {
                crate::history::append_node(&tx, "t", id, Some("u"), kind, payload, "2026-01-01T00:00:02Z")?;
            }
            tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c1','result','exited')", [])?;
            tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES('00000000-0000-4000-8000-00000000000a',0,'message','completed','{}','answer')", [])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let control = Control::new(&data, root.path().into());
        let (sender, receiver) = tokio::sync::mpsc::channel(16);
        let server = LocalServer::bind(&data, sender).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receiver));
        control.start().await.unwrap();
        let owner = SelectedOwner::new(&data_dir, &control.store.instance_id);
        let language = shellboy_protocol::startup::UiLanguage::En;
        let window = owner
            .selected(
                serde_json::from_value(json!({"thread_id":"t","excerpt_chars":0})).unwrap(),
                None,
                |items| 0..items.len(),
                |_| HistoryDisplayPosition::Tail,
            )
            .await
            .unwrap();
        assert_eq!(
            window.observation.tools.notices.len(),
            1,
            "{:?}",
            window.observation.tools.notices
        );
        let mut native = window
            .nodes
            .into_iter()
            .map(|node| node.display.into_ui_node(node.source.node_id, 80, language))
            .collect::<Vec<_>>();
        apply_observation(&mut native, &window.observation, language);

        // The saved tool, notice, recovery and usage rows annotate the nodes.
        let call = native
            .iter()
            .find(|node| node.node_id == "call")
            .and_then(|node| node.presentation.blocks[0].tool.clone())
            .unwrap();
        assert_eq!(call.status, "completed");
        assert_eq!(call.group_id.as_deref(), Some("g"));
        assert_eq!(call.execution_id.as_deref(), Some("exec"));
        assert_eq!(call.result_node_id.as_deref(), Some("result"));
        assert!(call.background);
        let answer = native.iter().find(|node| node.node_id == "answer").unwrap();
        assert!(answer.presentation.fields.iter().any(|field| field.key
            == shellboy_tui::presentation::fields::ATTEMPT_CACHED_TOKENS
            && field.value == "17"));
        let notice = native
            .iter()
            .find(|node| node.node_id == "ended-event")
            .unwrap();
        assert!(notice.presentation.ui_messages.notice.is_some());
        let resumed = native
            .iter()
            .find(|node| node.node_id == "resume-event")
            .unwrap();
        assert!(resumed.presentation.title.starts_with("Resume"));
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        drop(control);
        data.shutdown().await.unwrap();
    }

    fn no_tools() -> shellboy_protocol::history_reply::HistoryWindowTools {
        shellboy_protocol::history_reply::HistoryWindowTools {
            calls: Vec::new(),
            limited_node_ids: Vec::new(),
            notices: Vec::new(),
        }
    }

    /// Wall-clock elapsed observations differ between two reads by design;
    /// every other projected fact, field labels included, must match.
    fn comparable(node: &shellboy_tui::history_node::UiNode) -> shellboy_tui::history_node::UiNode {
        let mut node = node.clone();
        for tool in node
            .presentation
            .blocks
            .iter_mut()
            .filter_map(|block| block.tool.as_mut())
        {
            tool.elapsed_observation = None;
        }
        node
    }

    /// Name the differing parts so a parity failure reports every gap at once.
    fn difference(
        native: &shellboy_tui::history_node::UiNode,
        expected: &shellboy_tui::history_node::UiNode,
    ) -> String {
        let (n, e) = (&native.presentation, &expected.presentation);
        let mut parts = Vec::new();
        let mut check = |name: &str, same: bool| {
            if !same {
                parts.push(name.to_owned());
            }
        };
        check("role", native.role == expected.role);
        check("text", native.text == expected.text);
        check(
            "coordinates",
            (native.base_char_offset, native.total_chars)
                == (expected.base_char_offset, expected.total_chars),
        );
        check(
            "reasoning",
            native.reasoning_ranges == expected.reasoning_ranges,
        );
        check("kind/title", (&n.kind, &n.title) == (&e.kind, &e.title));
        check("ui_messages", n.ui_messages == e.ui_messages);
        check("blocks", n.blocks == e.blocks);
        let keyed = |p: &shellboy_tui::presentation::NodePresentation| {
            p.fields
                .iter()
                .map(|f| {
                    (
                        f.key.clone(),
                        f.value.clone(),
                        f.value_omitted,
                        f.display.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        check("field values", keyed(n) == keyed(e));
        let labels = |p: &shellboy_tui::presentation::NodePresentation| {
            p.fields.iter().map(|f| f.label.clone()).collect::<Vec<_>>()
        };
        check("field labels", labels(n) == labels(e));
        check("links", n.links == e.links);
        check(
            "limits",
            (
                n.metadata_limited,
                n.details_omitted,
                n.body_omitted_chars,
                n.body_extent_unknown,
            ) == (
                e.metadata_limited,
                e.details_omitted,
                e.body_omitted_chars,
                e.body_extent_unknown,
            ),
        );
        let rest = |p: &shellboy_tui::presentation::NodePresentation| {
            let mut p = p.clone();
            p.blocks.clear();
            p.fields.clear();
            p.links.clear();
            p.ui_messages = Default::default();
            p.title.clear();
            p
        };
        check("other", rest(n) == rest(e));
        if parts.iter().any(|part| part == "blocks") {
            parts.push(format!(
                "native blocks {:?} expected {:?}",
                n.blocks
                    .iter()
                    .map(|b| (
                        b.kind.clone(),
                        b.source_start,
                        b.source_end,
                        b.tool.is_some()
                    ))
                    .collect::<Vec<_>>(),
                e.blocks
                    .iter()
                    .map(|b| (
                        b.kind.clone(),
                        b.source_start,
                        b.source_end,
                        b.tool.is_some()
                    ))
                    .collect::<Vec<_>>()
            ));
        }
        if parts.iter().any(|part| part == "links") {
            parts.push(format!("native links {:?} expected {:?}", n.links, e.links));
        }
        if parts.iter().any(|part| part == "blocks") {
            for (a, b) in n.blocks.iter().zip(&e.blocks) {
                if a != b {
                    parts.push(format!("native block {a:?} expected {b:?}"));
                }
            }
        }
        if parts.iter().any(|part| part == "field values") {
            let (a, b) = (keyed(n), keyed(e));
            parts.push(format!(
                "native-only {:?} expected-only {:?}",
                a.iter()
                    .filter(|f| !b.contains(f))
                    .take(6)
                    .collect::<Vec<_>>(),
                b.iter()
                    .filter(|f| !a.contains(f))
                    .take(6)
                    .collect::<Vec<_>>()
            ));
        }
        if parts.iter().any(|part| part == "kind/title") {
            parts.push(format!(
                "native {:?} {:?} expected {:?} {:?}",
                n.kind, n.title, e.kind, e.title
            ));
        }
        parts.join("; ")
    }
}

mod refresh_observation {
    use crate::{app::DataOwner, control::Control, protocol::Command, storage::StorageError};
    use rusqlite::Connection;
    use serde_json::json;
    use shellboy_tui::{history_node::UiNode, history_observation::tools, presentation};

    fn items(window: &shellboy_protocol::history_reply::HistoryWindow) -> Vec<(String, String)> {
        window
            .items
            .iter()
            .map(|item| (item.node_id.clone(), item.kind.clone()))
            .collect()
    }

    fn shellboy_fixture_input(
        tx: &rusqlite::Transaction<'_>,
        id: &str,
        admitted: bool,
    ) -> Result<(), StorageError> {
        let payload = json!({"role":"user","content":[{"type":"input_text","text":id}]});
        if admitted {
            crate::history::append_node(tx, "t", id, Some("u"), "user", &payload, id)?;
        } else {
            tx.execute(
                "INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'user',?1,?2)",
                rusqlite::params![id, payload.to_string()],
            )?;
        }
        tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,path_admission)VALUES(?1,?1,'{\"kind\":\"external_cli\",\"label\":\"human\"}','t',?1,'r','u',?2,?1,?3)",rusqlite::params![id,if admitted {"applied"}else{"held"},if admitted {"admitted"}else{"unadmitted"}])?;
        Ok(())
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn native_window_facts_keep_the_selected_transaction_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','before','/','','p','m','now');
                INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','now','now');
                INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','now','now');
                INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='u'),'a','u',0,0,'p','m',0,'completed',json_object('adoption',json_object('outcome','adopted')),'{\"input_tokens\":140,\"output_tokens\":20,\"input_tokens_details\":{\"cached_tokens\":120}}','now');
                INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','u','completed','now');
                INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g','call',0,'shell','{\"command\":\"printf saved\"}','completed');")?;
            shellboy_fixture_input(&tx,"input",true)?;
            let call=json!({"group_id":"g","item":{"type":"function_call","call_id":"call","name":"shell","arguments":"{\"command\":\"printf saved\"}"}});
            crate::history::append_node(&tx,"t","call-source",Some("u"),"assistant_response",&call,"now")?;
            let result=json!({"group_id":"g","item":{"type":"function_call_output","call_id":"call","output":json!({"status":"exited","exit_code":0,"output":"saved successful output"}).to_string()}});
            crate::history::append_node(&tx,"t","result-source",Some("u"),"tool_result",&result,"now")?;
            tx.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','call','result-source','exited')",[])?;
            shellboy_fixture_input(&tx,"queued",false)?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let observed_window = |db: &Connection| {
            crate::history::window(
                db,
                &serde_json::from_value(json!({"thread_id":"t", "include_observation":true}))
                    .unwrap(),
            )
        };
        // Pin the selected path before a separate writer changes a tool result.
        // The display facts must still come from that WAL view.
        let mut read = Connection::open(owner.db.path()).unwrap();
        let tx = read.transaction().unwrap();
        let window = observed_window(&tx).unwrap();
        owner
            .db
            .call(|db| {
                db.execute(
                    "UPDATE tool_result SET status='failed' WHERE node_id='result-source'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let old =
            crate::history::window_facts::read_window_facts(&tx, &items(&window), &[]).unwrap();
        assert!(
            old.tools
                .calls
                .iter()
                .any(|call| call.node_id == "result-source"
                    && call.group_id == "g"
                    && call.call_id == "call"
                    && call.result_state == "exited")
        );
        tx.commit().unwrap();
        let later = observed_window(&read).unwrap();
        assert_eq!(later.revision, window.revision);
        let fresh =
            crate::history::window_facts::read_window_facts(&read, &items(&later), &[]).unwrap();
        assert!(
            fresh
                .tools
                .calls
                .iter()
                .any(|call| call.node_id == "result-source"
                    && call.group_id == "g"
                    && call.call_id == "call"
                    && call.result_state == "failed")
        );
        let block = |group: &str| presentation::PresentationBlock {
            kind: presentation::BlockKind::ToolCall,
            tool: Some(presentation::ToolPresentation {
                call_id: "call".into(),
                group_id: Some(group.into()),
                status: "requested".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let node = UiNode {
            node_id: "call-source".into(),
            presentation: presentation::NodePresentation {
                blocks: vec![block("g"), block("different-group")],
                ..Default::default()
            },
            ..Default::default()
        };
        for (facts, state) in [(&old.tools, "completed"), (&fresh.tools, "failed")] {
            let mut nodes = [node.clone()];
            tools::apply_window(&mut nodes, facts);
            let blocks = &nodes[0].presentation.blocks;
            assert_eq!(blocks[0].tool.as_ref().unwrap().status, state);
            assert_eq!(blocks[1].tool.as_ref().unwrap().status, "requested");
        }
        drop(read);
        owner.shutdown().await.unwrap();
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn native_window_observation_does_not_require_writer_admission() {
        let root = tempfile::tempdir().unwrap();
        let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
            .await
            .unwrap();
        owner.db.call(|db| {
            let tx=db.transaction()?;
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','paired saved name','/','','p','m','2026-01-01T00:00:00Z')",[])?;
            tx.execute_batch("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('r','t','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z'); INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z');")?;
            tx.execute_batch("INSERT INTO thread(id,parent_thread_id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t-child','t','unowned descendant','/','','p','m','2026-01-01T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r-child','t-child','live','2026-01-01T00:00:00Z');")?;
            shellboy_fixture_input(&tx,"held-paired",false)?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, dispatcher) = tokio::sync::mpsc::channel(16);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(dispatcher));
        // The first native request initializes Control via the writer. Hold
        // the writer only after readiness, as the embedded launcher does.
        control.start().await.unwrap();
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let pending = owner
            .db
            .try_call(move |_| {
                let _ = entered.send(());
                let _ = blocked.recv();
                Ok(())
            })
            .unwrap();
        crate::test_watchdog::watchdog("E readonly observation", ready)
            .await
            .unwrap()
            .unwrap();
        let native_window = crate::test_watchdog::watchdog(
            "native selected observation bypasses the writer",
            crate::ipc::call_selected_operation(
                &owner.loaded.data_dir,
                &control.store.instance_id,
                Command::HistoryWindow(
                    serde_json::from_value(json!({
                        "thread_id": "t", "include_observation": true,
                    }))
                    .unwrap(),
                ),
                None,
            ),
        )
        .await;
        drop(release);
        pending.receive().await.unwrap();
        let response = native_window.unwrap().unwrap();
        assert!(response.ok, "{:?}", response.error);
        let window: shellboy_protocol::history_reply::HistoryWindow =
            serde_json::from_value(response.result.unwrap()).unwrap();
        assert_eq!(window.thread_id, "t");
        let observation = window.observation.expect("opted-in observation");
        assert_eq!(observation.pending.total, 1);
        assert!(observation.pending.total_exact);
        assert_eq!(observation.pending.items[0].message_id, "held-paired");
        assert_eq!(observation.pending.items[0].created_at, "held-paired");
        assert_eq!(observation.pending.items[0].excerpt, "held-paired");
        assert!(!observation.pending.items[0].excerpt_truncated);
        assert_eq!(observation.pending.items[0].attachment_count, 0);
        let row = &observation.pending.items[0];
        assert_eq!(
            row.sender.kind,
            shellboy_protocol::sender::SenderKind::ExternalCli
        );
        assert_eq!(row.sender.label.as_deref(), Some("human"));
        assert!(!row.expect_reply && !row.admission_uncertain && !row.completion_scheduled);
        assert_eq!(
            observation.pending.items[0].held_by,
            Some(shellboy_protocol::history_reply::MessageHeldBy::Unknown)
        );
        assert_eq!(observation.activity.run_id.as_deref(), Some("r"));
        assert_eq!(observation.activity.turn_id.as_deref(), Some("u"));
        assert!(observation.committed_attempts.is_empty());
        owner.db.call(|db| {
            db.execute("UPDATE receipt SET path_admission='unknown',result_json='{\"deliver\":\"complete\",\"reply\":{\"state\":\"pending\"},\"delivery_context\":{\"reason\":\"run_completion\"}}' WHERE message_node_id='held-paired'", [])?;
            Ok(())
        }).await.unwrap();
        let response = crate::ipc::call_selected_operation(
            &owner.loaded.data_dir,
            &control.store.instance_id,
            Command::HistoryWindow(
                serde_json::from_value(json!({"thread_id": "t", "include_observation": true}))
                    .unwrap(),
            ),
            None,
        )
        .await
        .unwrap();
        let window: shellboy_protocol::history_reply::HistoryWindow =
            serde_json::from_value(response.result.unwrap()).unwrap();
        let row = &window.observation.unwrap().pending.items[0];
        assert!(row.expect_reply && row.admission_uncertain && row.completion_scheduled);
        // Saved hold reasons Core verified are typed holds, not `unknown`.
        for (reason, held_by) in [
            (
                "terminal_before_path_admission",
                shellboy_protocol::history_reply::MessageHeldBy::TerminalBeforePathAdmission,
            ),
            (
                "previous_instance_interrupted",
                shellboy_protocol::history_reply::MessageHeldBy::PreviousInstanceInterrupted,
            ),
            (
                "stopping",
                shellboy_protocol::history_reply::MessageHeldBy::Stopping,
            ),
        ] {
            owner
                .db
                .call(move |db| {
                    db.execute(
                        "UPDATE receipt SET hold_reason=?1 WHERE message_node_id='held-paired'",
                        [reason],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
            let response = crate::ipc::call_selected_operation(
                &owner.loaded.data_dir,
                &control.store.instance_id,
                Command::HistoryWindow(
                    serde_json::from_value(json!({"thread_id": "t", "include_observation": true}))
                        .unwrap(),
                ),
                None,
            )
            .await
            .unwrap();
            let window: shellboy_protocol::history_reply::HistoryWindow =
                serde_json::from_value(response.result.unwrap()).unwrap();
            assert_eq!(
                window.observation.unwrap().pending.items[0].held_by,
                Some(held_by)
            );
        }

        server.shutdown().await.unwrap();
        dispatcher.await.unwrap();
        drop(control);
        owner.shutdown().await.unwrap();
    }
}
