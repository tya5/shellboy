use std::path::PathBuf;

/// Attachment placeholder in a saved draft. Ownership is recorded separately.
pub const MARKER: &str = "\u{fffc}";

#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct UiAttachment {
    /// For a managed attachment, the ID Core returned for its own upload
    /// (`draft.image` commit) or saved managed attachment (`message.get` edit
    /// source); Core resolves the file from it (#718).
    pub id: String,
    /// A client-named file (CLI, local terminal). Absent for a managed
    /// attachment: a client never names Core's managed file by path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Display-only file name of a managed attachment, copied from Core's
    /// attachment record. Never opened or resolved; `id` names the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub kind: String,
    pub state: String,
    /// Byte position of the owned marker. Metadata awaiting marker placement
    /// uses explicit null; a sendable draft must contain a concrete position.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    pub position: Option<usize>,
}
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct PasteFold {
    pub id: u64,
    pub start: usize,
    pub end: usize,
    pub expanded: bool,
}
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct EditRequestTarget {
    pub thread_id: String,
    pub node_id: String,
    pub run_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredSource {
    pub message_id: String,
    pub selection_revision: u64,
}

#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct DraftSnapshot {
    pub draft_id: String,
    pub revision: u64,
    pub text: String,
    pub cursor: usize,
    pub attachments: Vec<UiAttachment>,
    pub folds: Vec<PasteFold>,
    pub literal_paste: bool,
    /// Contiguous manually entered prefix in bytes; never restored from storage.
    #[serde(skip)]
    pub typed_prefix: usize,
    /// Client-only fence for reconstructed input until its first durable save.
    #[serde(skip)]
    pub restored_source: Option<RestoredSource>,
    #[serde(default)]
    pub edit: Option<EditRequestTarget>,
}
impl Default for DraftSnapshot {
    fn default() -> Self {
        Self {
            draft_id: uuid::Uuid::new_v4().to_string(),
            revision: 0,
            text: String::new(),
            cursor: 0,
            attachments: Vec::new(),
            folds: Vec::new(),
            literal_paste: false,
            typed_prefix: 0,
            restored_source: None,
            edit: None,
        }
    }
}
#[derive(
    Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct ViewAnchor {
    pub node_id: Option<String>,
    pub char_offset: usize,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DraftAnchorRefusal {
    CursorExpired,
}

use crate::{command_args::DraftListKind, record, thread_reply::RecordPage};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
record!(DraftListFilters { thread_id: Option<String>, kind: DraftListKind });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DraftRecord {
    Cancelled {
        draft_id: String,
        source_message_id: Option<String>,
    },
    Unconfirmed {
        draft_id: String,
        excerpt: String,
    },
    Submitted {
        draft_id: String,
        thread_id: String,
        operation_id: String,
        source_draft_id: String,
        source_revision: u64,
        message_id: String,
    },
}
pub type DraftListPage = RecordPage<DraftRecord, DraftListFilters>;
record!(DraftState {
    selection_revision: u64,
    draft: Option<DraftSnapshot>,
    view: Option<DraftView>,
    #[serde(default, skip_serializing_if = "Option::is_none")] record: Option<DraftRecord>,
});
record!(DraftView {
    anchor: ViewAnchor,
    follow_tail: bool
});
