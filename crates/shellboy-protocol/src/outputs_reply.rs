//! Saved Outputs rows and their ordered change units.
use crate::{command_args::AttachmentKind, record};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

record!(ArtifactVersion { version: i64, uri: String, title: String, mime: Option<String>, created_at: String });
record!(ArtifactSummary {
    artifact_id: String,
    thread_id: String,
    created_at: String,
    updated_at: String,
    latest: ArtifactVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")] owner_title: Option<String>
});
record!(AttachmentDetails { source_node_id: String, delivery_status: String, attachment_id: String, thread_id: String, path: String, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Optional display label; use path for I/O and reattachment.")] display_path: Option<String>, kind: AttachmentKind, selected: bool, managed: bool, #[serde(default, skip_serializing_if = "Option::is_none")] unavailable_reason: Option<String> });

record!(SavedOutputAttachment {
    #[serde(flatten)]
    row: AttachmentDetails,
    selected_order: i64
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactOutputChange {
    Upsert { item: ArtifactSummary },
    Remove { artifact_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AttachmentOutputChange {
    Upsert {
        item: SavedOutputAttachment,
        in_prefix: bool,
    },
    Remove {
        attachment_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "coverage", rename_all = "snake_case")]
pub enum OutputsChange {
    Complete {
        artifacts: Vec<ArtifactOutputChange>,
        attachments: Vec<AttachmentOutputChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachment_window: Option<OutputsPrefix>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachment_prefix_len: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifacts_truncated: Option<bool>,
    },
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutputsPrefix {
    Complete,
    RowLimit,
    ByteLimit,
    FirstRowTooLarge,
}

pub const OUTPUTS_WINDOW_LIMIT: u32 = crate::DEFAULT_LIST_LIMIT;

record!(OutputsWindow {
    thread_id: String,
    artifacts: Vec<ArtifactSummary>,
    attachments: Vec<SavedOutputAttachment>,
    attachment_window: OutputsPrefix,
    artifacts_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] artifact_next_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] attachment_next_cursor: Option<String>,
    change_cursor: String
});
