//! Shared client-side streaming encoder for the documented Thread JSONL format.
pub use crate::states::{HistoryExportReferenceScope, HistoryExportRole};
use crate::{
    Command,
    command_args::{HistoryExportArgs, ThreadGetArgs},
    history_reply::NodeProvenance,
    record,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::future::Future;

record!(HistoryExportPage {items: Vec<HistoryExportRecord>, next_cursor: Option<String>, change_position: u64});
record!(HistoryExportNode {id: String, order: i64, current_ordinal: Option<i64>, #[serde(skip_serializing_if = "Option::is_none")] payload_json: Option<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] import_origins: Vec<ImportOrigin>, provenance: NodeProvenance});
record!(ImportOrigin {
    source_thread_id: String,
    source_node_id: String,
    source_provenance: NodeProvenance,
    source_graph: HistoryExportRelations
});
record!(HistoryExportRelations {previous: Vec<HistoryExportReference>, next: Vec<HistoryExportReference>, replacement_groups: Vec<HistoryExportGroup>, replaced_by: Vec<HistoryExportMembership>});
record!(HistoryExportReference {
    id: String,
    scope: HistoryExportReferenceScope
});
record!(HistoryExportGroup {id: String, state: String, sources: Vec<HistoryExportSource>});
record!(HistoryExportSource {
    ordinal: i64,
    node: HistoryExportReference
});
record!(HistoryExportMembership {
    group_id: String,
    ordinal: i64,
    output: HistoryExportReference
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HistoryExportRecord {
    Node {
        role: HistoryExportRole,
        node: Box<HistoryExportNode>,
        relations: HistoryExportRelations,
        owner_thread_id: Option<String>,
    },
    Tombstone {
        role: HistoryExportRole,
        node: Box<HistoryExportNode>,
        relations: HistoryExportRelations,
        owner_thread_id: Option<String>,
        reason: String,
    },
}

#[derive(Debug)]
pub enum ExportError<Owner, Sink> {
    Owner(Owner),
    InvalidPage(serde_json::Error),
    Encode(serde_json::Error),
    Sink(Sink),
}

#[derive(Debug, Serialize)]
pub struct Trailer {
    #[serde(rename = "type")]
    kind: &'static str,
    pub lines: u64,
    pub sha256: String,
    pub change_position: u64,
}

/// The call port returns a successful owner's result, or a transport/owner error.
/// The sink accepts one LF-terminated record at a time and is awaited before
/// another record or page is requested. Only a successful trailer is complete.
pub async fn stream<Call, CallFuture, Owner, Emit, EmitFuture, Sink>(
    thread_id: String,
    exported_at: impl FnOnce() -> String,
    core_protocol: u32,
    mut call: Call,
    mut emit: Emit,
) -> Result<Trailer, ExportError<Owner, Sink>>
where
    Call: FnMut(Command) -> CallFuture,
    CallFuture: Future<Output = Result<Value, Owner>>,
    Emit: FnMut(Vec<u8>) -> EmitFuture,
    EmitFuture: Future<Output = Result<(), Sink>>,
{
    let thread = call(Command::ThreadGet(ThreadGetArgs {
        include_execution: false,
        thread_id: Some(thread_id.clone()),
        display: false,
    }))
    .await
    .map_err(ExportError::Owner)?;
    let mut args = HistoryExportArgs {
        thread_id,
        cursor: None,
        limit: 32,
    };
    let mut page: HistoryExportPage = serde_json::from_value(
        call(Command::HistoryExport(args.clone()))
            .await
            .map_err(ExportError::Owner)?,
    )
    .map_err(ExportError::InvalidPage)?;
    let mut hash = Sha256::new();
    let mut lines = 0;
    let mut emit_data = |mut bytes: Vec<u8>| {
        bytes.push(b'\n');
        hash.update(&bytes);
        lines += 1;
        emit(bytes)
    };
    let header = json!({"type":"header","format":"shellboy-thread-export","version":1,"thread":thread,
        "exported_at":exported_at(),"core_protocol":core_protocol,"change_position":page.change_position});
    emit_data(serde_json::to_vec(&header).map_err(ExportError::Encode)?)
        .await
        .map_err(ExportError::Sink)?;
    loop {
        for record in page.items {
            emit_data(serde_json::to_vec(&record).map_err(ExportError::Encode)?)
                .await
                .map_err(ExportError::Sink)?;
        }
        let Some(next) = page.next_cursor else { break };
        args.cursor = Some(next);
        page = serde_json::from_value(
            call(Command::HistoryExport(args.clone()))
                .await
                .map_err(ExportError::Owner)?,
        )
        .map_err(ExportError::InvalidPage)?;
    }
    let trailer = Trailer {
        kind: "trailer",
        lines,
        change_position: page.change_position,
        sha256: hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    };
    let mut bytes = serde_json::to_vec(&trailer).map_err(ExportError::Encode)?;
    bytes.push(b'\n');
    emit(bytes).await.map_err(ExportError::Sink)?;
    Ok(trailer)
}
