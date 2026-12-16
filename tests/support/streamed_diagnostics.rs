use super::shellboy::app::DataOwner;

pub(super) async fn streamed_fixture<T, R>(
    malformed_final: bool,
    observe: impl FnOnce(&DataOwner) -> T,
    read: impl FnOnce(T) -> R,
) -> (R, String, String, String) {
    use super::shellboy::{control::Control, protocol::*};
    use serde_json::{Value, json};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, format!("default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://{}/v1'\n", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut buffer = [0; 4096];
        let split = loop {
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(at) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                break at + 4;
            }
            assert!(bytes.len() < 65536);
        };
        let length: usize = std::str::from_utf8(&bytes[..split])
            .unwrap()
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(|n| n.trim().parse().unwrap())
            })
            .unwrap();
        while bytes.len() < split + length {
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
        }
        let done = json!({"id":"same-item","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"PRIVATE_ITEM_DONE_BODY","annotations":[]}]});
        let mut final_item = done.clone();
        final_item["content"][0]["text"] = if malformed_final {
            json!(42)
        } else {
            json!("PRIVATE_FINAL_BODY")
        };
        let events = [
            json!({"type":"response.output_text.delta","delta":"PRIVATE_STREAM_DELTA"}),
            json!({"type":"response.reasoning_summary_text.delta","delta":"PRIVATE_REASONING_DELTA"}),
            json!({"type":"response.output_item.done","output_index":0,"item":done}),
            json!({"type":"response.completed","response":{"id":"response-fixture","status":"completed","output":[final_item]}}),
        ];
        let body = events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect::<String>();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(body.as_bytes()).await.unwrap();
    });
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let witness = observe(&owner);
    let control = Control::new(&owner, root.path().into());
    let create = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
        ))
        .await;
    assert!(create.ok, "{:?}", create.error);
    let thread = create.result.unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let sent = control
        .request(Request::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::MessageSend(MessageSendArgs {
                max_model_requests: None,
                resume_recovery: false,
                human: false,
                sender_label: None,
                deliver: Deliver::Next,
                thread_id: Some(thread.clone()),
                text: "PRIVATE_HUMAN_MESSAGE".into(),
            }),
        ))
        .await;
    assert!(sent.ok, "{:?}", sent.error);
    let accepted: MessageAccepted = serde_json::from_value(sent.result.unwrap()).unwrap();
    let turn = accepted.turn_id.unwrap();
    let wait = crate::test_watchdog::watchdog(
        "streamed Turn settles",
        control.request(Request::new(
            control.store.operation_epoch.mint(),
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::TurnCompleted {
                    turn_id: turn.clone(),
                }],
                timeout_ms: 60_000,
            }),
        )),
    )
    .await
    .unwrap();
    assert!(wait.ok, "{:?}", wait.error);
    let state = if malformed_final {
        "recovery_wait"
    } else {
        "completed"
    };
    let target = turn.clone();
    let attempt: String = control.store.database.call(move |db| {
        Ok(db.query_row(
            "SELECT a.id FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE t.id=?1 AND t.state=?2",
            [target.as_str(), state], |row| row.get(0),
        )?)
    }).await.unwrap();
    crate::test_watchdog::watchdog("tests/diagnostics.rs: streamed_fixture", server)
        .await
        .unwrap()
        .unwrap();
    let audit_turn = turn.clone();
    let audit_attempt = attempt.clone();
    control.store.database.call(move |db| {
        let kind = if malformed_final { "incomplete_response" } else { "model_stream_observation" };
        let payload: String = db.query_row("SELECT payload_json FROM node WHERE turn_id=?1 AND kind=?2", [&audit_turn, kind], |row| row.get(0))?;
        let audit: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(audit["attempt_id"], audit_attempt);
        assert_eq!(audit["partial_text"], "PRIVATE_STREAM_DELTA");
        assert_eq!(audit["partial_reasoning"], "PRIVATE_REASONING_DELTA");
        assert_eq!(audit["completed_items"]["0"]["content"][0]["text"], "PRIVATE_ITEM_DONE_BODY");
        if malformed_final {
            assert_eq!(audit["raw_response"]["output"][0]["content"][0]["text"], 42);
            let saved_error: String = db.query_row("SELECT error_json FROM model_attempt WHERE id=?1", [&audit_attempt], |row| row.get(0))?;
            assert_eq!(serde_json::from_str::<Value>(&saved_error).unwrap(), audit, "attempt and original node must share the same witness-bearing body");
        } else {
            assert_eq!(audit["classification"], "stream_difference");
            assert_eq!(audit["differences"], json!([{"output_index":0,"field":"text"}]));
            assert_eq!(audit["delta_differences"], json!(["text", "reasoning_content"]));
            assert_eq!(audit["total_differences"], 3);
            assert_eq!(audit["raw_response"]["output"][0]["content"][0]["text"], "PRIVATE_FINAL_BODY");
            let attempt_state: String = db.query_row("SELECT state FROM model_attempt WHERE id=?1", [&audit_attempt], |row| row.get(0))?;
            assert_eq!(attempt_state, "completed");
            let selected_observations: i64 = db.query_row("SELECT count(*) FROM thread_path p JOIN node n ON n.id=p.node_id WHERE n.turn_id=?1 AND n.kind='model_stream_observation'", [&audit_turn], |row| row.get(0))?;
            assert_eq!(selected_observations, 0, "audit observations are not replay input");
            let answer: String = db.query_row("SELECT payload_json FROM node WHERE turn_id=?1 AND kind='assistant_response'", [&audit_turn], |row| row.get(0))?;
            assert!(answer.contains("PRIVATE_FINAL_BODY"));
            assert!(!answer.contains("PRIVATE_ITEM_DONE_BODY"));
        }
        Ok(())
    }).await.unwrap();
    control.shutdown().await.unwrap();
    let facts = read(witness);
    owner.shutdown().await.unwrap();
    (facts, thread, turn, attempt)
}
