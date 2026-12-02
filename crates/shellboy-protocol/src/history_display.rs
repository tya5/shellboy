//! Typed, positioned History display facts. The owner supplies their values.
pub mod fields;
pub mod summary;

use crate::states::HistoryDisplayOmission;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayRange {
    pub start: u64,
    pub end: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryDisplayRole {
    Plain,
    Prose,
    Reasoning,
    ToolCall,
    ToolResult,
    Event,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryDisplayNode {
    Ordinary,
    Reclaimed {
        reason: HistoryDisplayText,
    },
    HiddenAdmission,
    Received,
    Spill {
        source_node_ids: Vec<String>,
    },
    Trim {
        omitted_nodes: Option<u64>,
        reason: Option<HistoryDisplayText>,
        first_node_id: Option<String>,
        last_node_id: Option<String>,
    },
    Summary {
        source_node_ids: Vec<String>,
        structured: bool,
    },
    Interruption,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayText {
    pub text: String,
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayTool {
    pub call_id: Option<String>,
    pub ordinal: Option<u32>,
    pub group_id: Option<String>,
    pub execution_id: Option<String>,
    pub command: Option<HistoryDisplayText>,
    pub description: Option<HistoryDisplayText>,
    pub status: Option<HistoryDisplayText>,
    pub exit_code: Option<i64>,
}
/// One step of a field path through the saved payload. `count` follows a
/// step whose value is a collection, so a client can name items and counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryDisplayPathSegment {
    Key { key: String },
    Index { index: u64 },
    Count,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayField {
    pub path: String,
    pub value: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omitted: Option<HistoryDisplayOmission>,
    pub shape: Vec<HistoryDisplayPathSegment>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayLink {
    pub range: HistoryDisplayRange,
    pub url: String,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayBlock {
    pub range: HistoryDisplayRange,
    pub role: HistoryDisplayRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<HistoryDisplayTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_kind: Option<HistoryDisplayText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<HistoryDisplayField>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayOutline {
    pub node: HistoryDisplayNode,
    pub blocks: Vec<HistoryDisplayBlock>,
    pub fields: Vec<HistoryDisplayField>,
    pub links: Vec<HistoryDisplayLink>,
    pub limited: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDisplayPage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<HistoryDisplayOutline>,
    pub extent: HistoryDisplayRange,
    pub page: HistoryDisplayRange,
    pub total_chars: u64,
    pub reasoning: Vec<HistoryDisplayRange>,
    pub output_limited: bool,
    pub received_recovery_wait: bool,
}
