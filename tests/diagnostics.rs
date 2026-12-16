use shellboy::{
    config::Logging,
    diagnostics::{DiagnosticEvent, DiagnosticIds, Diagnostics},
};

#[tokio::test]
async fn diagnostic_rotation_is_bounded_and_records_only_structured_context() {
    let root = tempfile::tempdir().unwrap();
    let diagnostics = Diagnostics::start(
        root.path().join("logs"),
        Logging {
            file_bytes: 512,
            files: 3,
        },
    );
    for i in 0..100 {
        diagnostics.record(
            DiagnosticEvent::ModelFailure,
            DiagnosticIds {
                thread_id: Some(format!("thread-{i}")),
                ..Default::default()
            },
        );
    }
    diagnostics.shutdown().await;
    assert!(!diagnostics.has_failed());
    let mut files = 0;
    for entry in std::fs::read_dir(root.path().join("logs")).unwrap() {
        let entry = entry.unwrap();
        files += 1;
        assert!(entry.metadata().unwrap().len() <= 512);
        for line in std::fs::read_to_string(entry.path()).unwrap().lines() {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(value["event"], "model_failure");
            assert!(value.get("message").is_none());
            assert!(value.get("body").is_none());
        }
    }
    assert!(files <= 3);
}

#[tokio::test]
async fn log_save_failure_and_saturated_queue_do_not_block_application_admission() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("not-a-directory");
    std::fs::write(&path, "keep").unwrap();
    let diagnostics = Diagnostics::start(
        path,
        Logging {
            file_bytes: 1024,
            files: 1,
        },
    );
    for _ in 0..1000 {
        diagnostics.record(DiagnosticEvent::Startup, DiagnosticIds::default());
    }
    diagnostics.shutdown().await;
    assert!(diagnostics.has_failed());
    assert!(diagnostics.pending_dropped() > 0);
    assert_eq!(
        std::fs::read_to_string(root.path().join("not-a-directory")).unwrap(),
        "keep"
    );
}

#[tokio::test]
async fn stream_differences_log_only_typed_fields_and_attempt_without_failure_classification() {
    use shellboy::model::{OutputMismatch, OutputMismatchField};
    let root = tempfile::tempdir().unwrap();
    let diagnostics = Diagnostics::start(
        root.path().into(),
        Logging {
            file_bytes: 4096,
            files: 1,
        },
    );
    for (index, field) in [
        OutputMismatchField::Text,
        OutputMismatchField::Arguments,
        OutputMismatchField::Metadata,
    ]
    .into_iter()
    .enumerate()
    {
        diagnostics.record_model_stream_difference(
            DiagnosticIds {
                thread_id: Some("thread-1".into()),
                run_id: Some("run-1".into()),
                turn_id: Some("turn-1".into()),
                ..Default::default()
            },
            &format!("attempt-\n{index}"),
            &OutputMismatch {
                output_index: index as u64,
                field,
            },
        );
    }
    diagnostics.shutdown().await;
    assert!(!diagnostics.has_failed());
    let log = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
    assert!(!log.contains("PRIVATE_"));
    let rows = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 3);
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row["event"], "model_stream_difference");
        assert!(row.get("failure").is_none());
        assert_eq!(row["ids"]["thread_id"], "thread-1");
        assert_eq!(row["ids"]["run_id"], "run-1");
        assert_eq!(row["ids"]["turn_id"], "turn-1");
        assert_eq!(
            row["stream_difference"],
            serde_json::json!({"reason":"stream_difference", "attempt_id":format!("attempt-{index}"),"output_index":index,"field":(["text","arguments","metadata"][index])})
        );
    }
}

#[tokio::test]
async fn unknown_model_categories_and_provider_text_never_become_diagnostic_values() {
    use shellboy::model::ModelError;
    let root = tempfile::tempdir().unwrap();
    let diagnostics = Diagnostics::start(
        root.path().into(),
        Logging {
            file_bytes: 4096,
            files: 1,
        },
    );
    for kind in ["transport", "provider", "PRIVATE_UNKNOWN_KIND"] {
        let mut error = ModelError::new(kind, "PRIVATE_MESSAGE".repeat(10000));
        error.provider_code = Some("PRIVATE_PROVIDER_CODE".into());
        diagnostics.record_model_failure(DiagnosticIds::default(), &"a".repeat(512), &error);
    }
    diagnostics.record(DiagnosticEvent::ModelFailure, DiagnosticIds::default());
    diagnostics.shutdown().await;
    assert!(!diagnostics.has_failed());
    let log = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
    assert!(!log.contains("PRIVATE_"));
    let rows = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 4);
    for (row, reason) in rows
        .iter()
        .take(3)
        .zip(["transport", "provider", "unknown"])
    {
        assert_eq!(
            row["failure"],
            serde_json::json!({"reason":reason,"attempt_id":"a".repeat(128)})
        );
    }
    assert_eq!(rows[3]["failure"], serde_json::json!({"reason":"recovery"}));
}

extern crate shellboy;
#[path = "support/streamed_diagnostics.rs"]
mod streamed;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn valid_final_difference_preserves_both_sources() {
    streamed::streamed_fixture(false, |_| ()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_final_recovers_with_its_saved_attempt() {
    streamed::streamed_fixture(true, |_| ()).await;
}

#[tokio::test]
async fn message_send_trace_links_milestones_without_logging_message_content() {
    use shellboy::diagnostics::{MessageSendStage, MessageSendTrace};
    let root = tempfile::tempdir().unwrap();
    let diagnostics = Diagnostics::start(
        root.path().into(),
        Logging {
            file_bytes: 8192,
            files: 1,
        },
    );
    for stage in [
        MessageSendStage::Queued,
        MessageSendStage::Processing,
        MessageSendStage::Saved,
    ] {
        diagnostics.record_message_send(
            DiagnosticIds {
                thread_id: Some("thread-1".into()),
                ..Default::default()
            },
            MessageSendTrace {
                stage,
                draft_id: "draft-1".into(),
                revision: 42,
                operation_id: "instance:operation-1".into(),
                message_id: matches!(stage, MessageSendStage::Saved).then(|| "message-1".into()),
            },
        );
    }
    diagnostics.shutdown().await;
    assert!(!diagnostics.has_failed());
    let content = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
    let records: Vec<serde_json::Value> = content
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 3);
    for (record, stage) in records.iter().zip(["queued", "processing", "saved"]) {
        assert_eq!(record["event"], "message_send");
        assert_eq!(record["ids"]["thread_id"], "thread-1");
        assert_eq!(record["send"]["stage"], stage);
        assert_eq!(record["send"]["draft_id"], "draft-1");
        assert_eq!(record["send"]["revision"], 42);
        assert_eq!(record["send"]["operation_id"], "instance:operation-1");
        assert!(record.get("failure").is_none());
        assert!(record.get("body").is_none());
        assert!(record.get("text").is_none());
        assert!(record["at"].as_str().is_some());
    }
    assert!(records[0]["send"].get("message_id").is_none());
    assert_eq!(records[2]["send"]["message_id"], "message-1");
}

#[tokio::test]
async fn rejected_send_trace_is_bounded_and_has_a_fixed_stage() {
    use shellboy::diagnostics::{MessageSendStage, MessageSendTrace};
    let root = tempfile::tempdir().unwrap();
    let diagnostics = Diagnostics::start(
        root.path().into(),
        Logging {
            file_bytes: 4096,
            files: 1,
        },
    );
    diagnostics.record_message_send(
        DiagnosticIds::default(),
        MessageSendTrace {
            stage: MessageSendStage::Failed,
            draft_id: format!("draft\n{}", "x".repeat(300)),
            revision: u64::MAX,
            operation_id: "instance:\noperation".into(),
            message_id: Some("message\t1".into()),
        },
    );
    diagnostics.shutdown().await;
    let content = std::fs::read_to_string(root.path().join("shellboy.log")).unwrap();
    let records: Vec<serde_json::Value> = content
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let [record] = records.as_slice() else {
        panic!("expected one failed-send trace, got {}", records.len());
    };
    assert_eq!(record["send"]["stage"], "failed");
    assert_eq!(record["send"]["draft_id"].as_str().unwrap().len(), 128);
    assert_eq!(record["send"]["operation_id"], "instance:operation");
    assert_eq!(record["send"]["message_id"], "message1");
}
