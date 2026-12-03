use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AttachmentReloadResult {
    pub thread_id: String,
    pub selection_revision: i64,
    pub attachments: Vec<AttachmentManifest>,
    pub notices: Vec<String>,
    pub would_exclude: Vec<String>,
    pub sent: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct AttachmentManifest {
    pub attachment_id: String,
    pub source_node_id: String,
    pub source_element_index: usize,
    pub api_item_index: Option<usize>,
    pub api_content_index: Option<usize>,
    pub api_content_count: usize,
    pub first_inclusion: bool,
    pub previous_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omission_reason: Option<OmissionReason>,
    pub path: PathBuf,
    pub kind: String,
    pub state: String,
    pub raw_size: Option<u64>,
    pub content_hash: Option<String>,
    pub mime_type: Option<String>,
    pub changed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OmissionReason {
    Spilled,
    AttachmentChanged,
    AttachmentUnavailable,
}
