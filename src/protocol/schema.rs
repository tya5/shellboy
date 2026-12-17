//! Compose the public schema from leaf wire facts and Core-owned projections.
use super::*;

/// JSON Schema document for the stable RPC envelope and its generated wire types.
fn operation_result_schemas(
    generator: &mut schemars::generate::SchemaGenerator,
) -> serde_json::Value {
    let mut results = serde_json::Map::new();
    macro_rules! opaque {
        ($name:literal) => {
            results.insert($name.to_owned(), serde_json::Value::Bool(true));
        };
    }
    macro_rules! result {
        ($name:literal, $ty:ty) => {
            results.insert(
                $name.to_owned(),
                serde_json::to_value(generator.root_schema_for::<$ty>())
                    .expect("schema serializes"),
            );
        };
    }
    result!("draft.image", DraftImageResult);
    result!("owner.shutdown", Accepted);
    result!("draft.save", DraftSaveResult);
    result!("draft.get", DraftState);
    result!("draft.list", DraftListPage);
    result!("draft.restore", crate::shared::draft::DraftSnapshot);
    result!("draft.submit", MessageAccepted);
    result!("status", StatusResult);
    result!("model.list", ModelListResult);
    result!("thread.list", ThreadListPage);
    result!(
        "thread.active",
        shellboy_protocol::thread_reply::ActiveThreadBaseline
    );
    result!("history.export", HistoryExportPage);
    #[derive(schemars::JsonSchema)]
    #[serde(untagged)]
    #[allow(dead_code)] // Schema-only union; dispatch returns the selected typed projection.
    enum ThreadGetResult {
        Details(Box<ThreadDetails>),
        Execution(shellboy_protocol::event_reply::ThreadExecutionBaseline),
    }
    result!("thread.get", ThreadGetResult);
    result!("thread.size", ThreadSizeResult);
    result!("layer.add", LayerResult);
    result!("layer.list", Page<Value>);
    result!("layer.get", LayerResult);
    result!("layer.read", LayerReadResult);
    result!("layer.update", LayerResult);
    result!("layer.remove", LayerResult);
    #[derive(schemars::JsonSchema)]
    #[serde(untagged)]
    #[allow(dead_code)] // Schema-only union: `range` selects the page marks form.
    enum ThreadBranchesResult {
        Family(Box<crate::history::branches::BranchListResult>),
        PageMarks(crate::history::branches::PageMarks),
    }
    result!("thread.branches", ThreadBranchesResult);
    result!("usage.get", UsageGetResult);
    result!("compact.list", CompactListResult);
    result!("shell.list", ShellListResult);
    opaque!("thread.create");
    result!("thread.import", ThreadImportResult);
    opaque!("thread.fork");
    result!("thread.delete", ThreadDeleteResult);
    opaque!("thread.delete_preview");
    opaque!("thread.delete_set_preview");
    result!("thread.delete_set", Accepted);
    opaque!("thread.prune");
    opaque!("thread.rewind");
    result!("thread.archive", ThreadArchiveResult);
    result!("thread.unarchive", ThreadUnarchiveResult);
    opaque!("thread.tag");
    result!("thread.tags", RecordPage<String, NoListFilters>);
    result!("artifact.add", ArtifactSelected);
    result!("artifact.update", ArtifactSelected);
    result!("artifact.list", RecordPage<ArtifactSummary, ArtifactListFilter>);
    result!("artifact.get", ArtifactGetResult);
    result!("artifact.remove", Accepted);
    opaque!("service.get");
    opaque!("service.set");
    result!("service.endpoint", ServiceEndpoint);
    opaque!("schedule.add");
    opaque!("schedule.list");
    opaque!("service.add");
    opaque!("service.list");
    opaque!("service.start");
    opaque!("service.stop");
    opaque!("service.remove");
    opaque!("schedule.set");
    opaque!("schedule.enable");
    opaque!("schedule.disable");
    opaque!("schedule.remove");
    opaque!("service.add");
    opaque!("service.list");
    opaque!("service.start");
    opaque!("service.stop");
    opaque!("service.remove");

    result!("thread.cwds", RecordPage<String, NoListFilters>);
    result!("thread.set", ThreadDetails);
    result!("id.resolve", IdResolveResult);
    result!("message.ask", MessageAccepted);
    result!("message.reply", MessageReplied);
    result!("message.ignore", MessageIgnored);
    result!("message.send", MessageAccepted);
    result!("message.get", MessageGetResult);
    result!("message.list", MessageListPage);
    result!("message.pending", MessagePendingResult);
    result!("message.recipients", MessageRecipientsPage);
    result!("message.cancel", MessageCancelResult);
    result!("operation.get", OperationReceiptDetails);
    result!("operation.cancel", OperationCancelResult);
    result!("run.get", RunDetails);
    result!("run.list", RunListResult);
    opaque!("run.retry");
    opaque!("run.stop");
    result!("turn.get", TurnDetails);
    result!("turn.list", TurnListResult);
    result!("turn.interrupt", TurnInterruptResult);
    result!("wait", WaitResult);
    result!("events.wait", EventsWaitResult);
    result!(
        "outputs.window",
        shellboy_protocol::outputs_reply::OutputsWindow
    );
    opaque!("agent.turn.wait");
    opaque!("agent.turn.append");
    opaque!("agent.turn.finish");
    opaque!("agent.turn.start");
    opaque!("agent.background.report");
    opaque!("agent.check.finish");
    result!("agent.process.issue", shellboy_protocol::origin::Origin);
    opaque!("agent.process.retire");
    result!("history.list", HistoryListPage);
    result!(
        "history.window",
        shellboy_protocol::history_reply::HistoryWindowResult
    );
    result!(
        "history.pending_cohort",
        shellboy_protocol::history_reply::HistoryPendingCut
    );
    result!(
        "conversation.observe",
        shellboy_protocol::history_reply::ConversationObservation
    );
    result!("history.recall", HistoryRecallResult);
    result!("history.received", HistoryReceivedPage);
    result!("file.read", FilePage);
    result!("history.read", HistoryReadResult);
    result!("history.search", Page<SearchMatch>);
    result!("history.relations", RelationListPage);
    result!("shell.get", ShellDetails);
    result!("shell.read", ShellOutput);
    result!("shell.write", ShellWriteResult);
    result!("shell.eof", Accepted);
    result!("shell.background", ShellBackgroundResult);
    result!("shell.stop", ShellStopResult);
    result!("attachment.add", Vec<AttachmentDetails>);
    result!("attachment.list", RecordPage<AttachmentDetails, ThreadScopeFilter>);
    result!("attachment.reload", AttachmentReloadResult);
    result!("attachment.remove", AttachmentRemoveResult);
    opaque!("compact.preview");
    opaque!("compact");
    opaque!("context.add");
    opaque!("context.edit");
    opaque!("context.get");
    opaque!("context.list");
    opaque!("context.remove");
    opaque!("context.set");
    result!("index.status", IndexStatus);
    opaque!("index.preview");
    opaque!("index.backfill");
    opaque!("index.retry");
    opaque!("index.rebuild");
    result!("index.probe", IndexProbeObservation);
    result!("index.shrink", IndexShrinkStatus);
    opaque!("index.remove");
    result!("storage.status", StorageStatus);
    opaque!("storage.collect");
    result!("config.get", ConfigGetResult);
    result!("docs.source.list", DocsSourceListResult);
    result!("docs.source.get", DocsSourceGetResult);
    result!("docs.source.add", DocsSourceAddResult);
    result!("docs.source.update", DocsSourceAddResult);
    result!("docs.source.remove", DocsSourceRemoveResult);
    result!("config.set", ConfigSetResult);
    result!("config.adopt", ConfigSetResult);
    result!("credentials.set", CredentialsSetResult);
    result!("credentials.clear", CredentialsClearResult);
    opaque!("connection.test");
    serde_json::Value::Object(results)
}

pub fn schema_json() -> String {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.definitions_path = "/definitions".into();
    let mut generator = settings.into_generator();
    let mut definitions = serde_json::Map::new();
    macro_rules! add_root {
        ($name:literal, $ty:ty) => {
            definitions.insert(
                $name.to_owned(),
                serde_json::to_value(generator.root_schema_for::<$ty>())
                    .expect("schema serializes"),
            );
        };
    }
    let command_schema = generator.root_schema_for::<Command>();
    let command_schema_value = serde_json::to_value(&command_schema).expect("schema serializes");
    definitions.insert("Command".into(), command_schema_value.clone());
    let mut request_options = command_schema_value
        .as_object()
        .and_then(|object| object.get("oneOf"))
        .and_then(serde_json::Value::as_array)
        .expect("command is an adjacently tagged enum")
        .clone();
    for option in &mut request_options {
        let variant = option
            .as_object_mut()
            .expect("command variant is an object");
        let properties = variant
            .get_mut("properties")
            .and_then(serde_json::Value::as_object_mut)
            .expect("command variant has properties");
        properties.insert(
            "protocol_version".into(),
            serde_json::json!({"type":"integer","format":"uint32","minimum":0}),
        );
        properties.insert(
            "operation_id".into(),
            serde_json::json!({"type":"string","minLength":1}),
        );
        properties.insert("origin".into(), serde_json::Value::Bool(true));
        variant.insert(
            "additionalProperties".into(),
            serde_json::Value::Bool(false),
        );
        let required = variant
            .get_mut("required")
            .and_then(serde_json::Value::as_array_mut)
            .expect("command variant has required fields");
        required.extend(
            ["protocol_version", "operation_id"]
                .into_iter()
                .map(serde_json::Value::from),
        );
        required.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        required.dedup();
    }
    let request = serde_json::json!({"oneOf": request_options});
    definitions.insert("Request".into(), request);
    add_root!("Response", Response<Value>);
    let response = definitions.get_mut("Response").expect("response schema");
    response["properties"]["operation_id"]["minLength"] = 1.into();
    response["if"] = serde_json::json!({"not":{"required":["operation_id"]}});
    response["then"] = serde_json::json!({
        "required":["error"], "not":{"required":["result"]},
        "properties":{
            "ok":{"const":false},
            "error":{"type":"object","required":["code","details"],"properties":{
                "code":{"const":"invalid_argument"},
                "details":{"type":"object","required":["field","limit_bytes"],"properties":{
                    "field":{"const":"operation_id"},"limit_bytes":{"const":MAX_OPAQUE_TOKEN_BYTES}
                }}
            }}
        }
    });
    definitions.insert("Command".into(), command_schema_value);
    add_root!("Error", ApiError);
    add_root!("Origin", Origin);
    add_root!("PageCursor", PageCursor);
    add_root!("EventCursor", EventCursor);
    add_root!("EventsWaitResult", EventsWaitResult);
    add_root!("Hello", crate::ipc::Hello);
    add_root!("Welcome", crate::ipc::Welcome);
    add_root!("HelloReply", crate::ipc::HelloReply);
    add_root!("Endpoint", crate::app::Endpoint);
    add_root!("Accepted", Accepted);
    add_root!("ModelListResult", ModelListResult);
    add_root!("MessageAccepted", MessageAccepted);
    add_root!("MessageCancelResult", MessageCancelResult);
    add_root!("Page", ThreadListPage);
    add_root!("ThreadSummary", ThreadSummary);
    add_root!("ThreadDetails", ThreadDetails);
    add_root!("ThreadActivity", ThreadActivity);
    add_root!("MessageDetails", MessageDetails);
    add_root!("RunDetails", RunDetails);
    add_root!("TurnDetails", TurnDetails);
    add_root!("WaitResult", WaitResult);
    add_root!("HistorySnippet", HistorySnippet);
    add_root!("HistoryWindow", HistoryWindow);
    add_root!("HistoryRecallResult", HistoryRecallResult);
    add_root!("HistoryBody", HistoryBody);
    add_root!("SearchMatch", SearchMatch);
    add_root!("RelationItem", RelationItem);
    add_root!("ShellDetails", ShellDetails);
    add_root!("ShellOutput", ShellOutput);
    add_root!("ShellWriteStatus", ShellWriteStatus);
    add_root!("ShellWriteResult", ShellWriteResult);
    add_root!("AttachmentDetails", AttachmentDetails);
    add_root!("IndexStatus", IndexStatus);
    add_root!("IndexProbeObservation", IndexProbeObservation);
    add_root!("IndexShrinkStatus", IndexShrinkStatus);
    add_root!("StorageStatus", StorageStatus);
    add_root!("StatusSnapshot", crate::status::StatusSnapshot);
    add_root!("WorkItem", crate::status::WorkItem);
    add_root!("ResponseNodeRef", crate::status::ResponseNodeRef);
    add_root!("StatusFilters", crate::status::StatusFilters);
    add_root!("StatusTarget", StatusTarget);
    add_root!("StatusReply", StatusReply);
    add_root!("ReceiptBudget", ReceiptBudget);
    add_root!("StatusResult", StatusResult);
    add_root!("StatusMemoryResult", StatusMemoryResult);
    add_root!("StatusMemoryProcess", StatusMemoryProcess);
    add_root!("StatusMemoryCache", StatusMemoryCache);
    add_root!("StatusMemoryMetric", StatusMemoryMetric);
    add_root!("ShellListItem", ShellListItem);
    add_root!("ShellWait", ShellWait);
    add_root!("ShellListResult", ShellListResult);
    add_root!("TimeWindowResult", TimeWindowResult);
    add_root!("UsageNumber", UsageNumber);
    add_root!("UsageAttemptTotals", UsageAttemptTotals);
    add_root!("UsageAttemptPeriod", UsageAttemptPeriod);
    add_root!("UsageCoverage", UsageCoverage);
    add_root!("UsageTiming", UsageTiming);
    add_root!("UsageActiveAttempt", UsageActiveAttempt);
    add_root!("UsageActive", UsageActive);
    add_root!("CompactionUsageResult", CompactionUsageResult);
    add_root!("UsageAggregateResult", UsageAggregateResult);
    add_root!("PromptCacheDiagnostics", PromptCacheDiagnostics);
    add_root!("UsageAttemptPayload", UsageAttemptPayload);
    add_root!("UsageInputTokenDetails", UsageInputTokenDetails);
    add_root!("UsageOutputTokenDetails", UsageOutputTokenDetails);
    add_root!("UsageInputBytes", UsageInputBytes);
    add_root!("UsageAttemptResult", UsageAttemptResult);
    add_root!("UsageBreakdownCoverage", UsageBreakdownCoverage);
    add_root!("UsageBreakdownCache", UsageBreakdownCache);
    add_root!("UsageBreakdownItem", UsageBreakdownItem);
    add_root!("UsageBreakdownResult", UsageBreakdownResult);
    add_root!("UsageGetResult", UsageGetResult);
    add_root!("ConfigLoadedView", ConfigLoadedView);
    add_root!("ConfigFileView", ConfigFileView);
    add_root!("ConfigCredentialsFileView", ConfigCredentialsFileView);
    add_root!("ConfigRestartView", ConfigRestartView);
    add_root!("ConfigGetResult", ConfigGetResult);
    add_root!("OperationStability", crate::shared::operations::Stability);
    let operation_results = operation_result_schemas(&mut generator);
    for (name, schema) in generator.take_definitions(false) {
        definitions.entry(name).or_insert(schema);
    }
    // Every fragment shares the document root, so keep referenced definitions there.
    fn remove_nested_definitions(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(object) => {
                object.remove("definitions");
                for child in object.values_mut() {
                    remove_nested_definitions(child);
                }
            }
            serde_json::Value::Array(items) => {
                for child in items {
                    remove_nested_definitions(child);
                }
            }
            _ => {}
        }
    }
    for schema in definitions.values_mut() {
        remove_nested_definitions(schema);
    }
    let mut operation_results = operation_results;
    remove_nested_definitions(&mut operation_results);
    let document = serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": format!("https://shellboy.dev/schema/protocol-v{PROTOCOL_VERSION}.json"),
        "title": format!("Shellboy local RPC protocol v{PROTOCOL_VERSION}"),
        "protocol_version": PROTOCOL_VERSION,
        "capabilities": PROTOCOL_CAPABILITIES,
        "operation_results": operation_results,
        "operation_stability": crate::cli_catalogue::experimental_operations(),
        "opaque_result_note": "A true operation schema means the result is opaque JSON, not yet represented by a stable Rust result record.",
        "definitions": definitions
    });
    serde_json::to_string_pretty(&document).expect("schema document serializes")
}
