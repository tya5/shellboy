use super::*;

args!(ThreadGetArgs {
    #[serde(default)] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")] display: bool,
    #[serde(default, skip_serializing_if = "is_false")] include_execution: bool
});
args!(ThreadSizeArgs { thread_id: String });
args!(ThreadSizeBytes {
    own_bytes: u64,
    shared_bytes: u64
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ThreadSizeResult {
    Measured {
        thread_id: String,
        measured_at: String,
        history: ThreadSizeBytes,
        raw: ThreadSizeBytes,
        managed: ThreadSizeBytes,
    },
    Cancelled {
        thread_id: String,
    },
}
args!(ThreadTarget { #[serde(default)] thread_id: Option<String> });
args!(ThreadImportArgs { document: String });
args!(ThreadCreateArgs { #[serde(default, skip_serializing_if = "Option::is_none")] agents: Option<String>, #[serde(default)] connection: Option<String>, #[serde(default)] cwd: Option<String>, #[serde(default)] model: Option<String>, #[serde(default)] effort: Option<String>, #[serde(default)] parent_thread_id: Option<String> });
args!(ThreadForkArgs { #[serde(default, skip_serializing_if = "Option::is_none")] agents: Option<String>, thread_id: String, node_id: String, #[serde(default)] cwd: Option<String> });
args!(DeletionPreviewMarker {
    thread_count: u32,
    ids_hash: String
});
args!(ThreadDeleteArgs {
    thread_id: String,
    #[serde(default)]
    descendants: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview_marker: Option<DeletionPreviewMarker>
});
args!(ThreadDeleteSetCommitArgs { thread_ids: Vec<String>, preview_marker: DeletionPreviewMarker });
args!(ThreadDeleteSetArgs { thread_ids: Vec<String> });
args!(ThreadPruneArgs {
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview_marker: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    dry_run: bool
});
// The family listing and the revision-checked mark page are distinct modes.
fn thread_branches_modes(schema: &mut schemars::Schema) {
    schema.insert(
        "oneOf".into(),
        serde_json::json!([
            {"properties": {"range": {"type": "null"}, "revision": {"type": "null"}}},
            {
                "required": ["range", "revision"],
                "properties": {"range": {"type": "object"}, "revision": {"type": "integer"}, "cursor": {"type": "null"}}
            }
        ]),
    );
}
args!(BranchMarkRange {
    first_ordinal: u64,
    last_ordinal: u64
});
args!(#[schemars(transform = thread_branches_modes)] ThreadBranchesArgs {
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default = "list_limit")]
    limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
    /// Selection revision from the History window, required with range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
    /// One inclusive ordinal range for the represented viewport.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<BranchMarkRange>
});
// Explicit Thread IDs to archive or unarchive; empty means the calling Thread (#222).
args!(ThreadArchiveArgs {
    #[serde(default)]
    thread_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    descendants: bool
});
// Tags to add to and remove from explicit Threads; empty IDs mean the calling Thread (#222 stage 3).
args!(ThreadTagArgs {
    #[serde(default)]
    thread_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    remove: Vec<String>
});
args!(ThreadTagsArgs {
    #[serde(default = "list_limit")]
    limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>
});
// Distinct saved cwds of non-deleted Threads (archived included) in byte order, paged; no counts.
args!(ThreadCwdsArgs {
    #[serde(default = "list_limit")]
    limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>
});
args!(ThreadRewindArgs {
    #[serde(default)]
    thread_id: Option<String>,
    node_id: String,
    #[serde(default, skip_serializing_if = "is_false")]
    exclude_node: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    dry_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery_run_id: Option<String>
});
args!(#[derive(Default)] ThreadSetArgs { #[serde(default, skip_serializing_if = "std::ops::Not::not")] agent_session_reset: bool, #[serde(default, skip_serializing_if = "Option::is_none")] agents: Option<String>, #[serde(default)] connection: Option<String>, #[serde(default)] thread_id: Option<String>, #[serde(default)] cwd: Option<String>, #[serde(default)] model: Option<String>, #[serde(default)] effort: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] title: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] auto_compact_at: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] auto_compact_target_percent: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] summary_max_chars: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] max_tokens: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] spill: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] parent_thread_id: Option<String> });
// Count mode distinguishes an omitted paging option from a supplied one.
fn present_page_option<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

args!(ThreadListArgs { #[serde(default, skip_serializing_if = "std::ops::Not::not")] count_only: bool, #[serde(default, skip_serializing_if = "Option::is_none")] parent: Option<String>, #[serde(default, skip_serializing_if = "std::ops::Not::not")] roots: bool, #[serde(default, skip_serializing_if = "Option::is_none")] root: Option<String>, #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_descendant_count: bool, #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_activity: bool, #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_availability: bool, #[serde(default, skip_serializing_if = "Option::is_none")] state: Option<ThreadListState>, #[serde(default, skip_serializing_if = "Option::is_none")] thread_ids: Option<Vec<String>>, #[serde(default, deserialize_with = "present_page_option", skip_serializing_if = "Option::is_none")] #[schemars(with = "ThreadListOrder")] order: Option<ThreadListOrder>, #[serde(default, deserialize_with = "present_page_option", skip_serializing_if = "Option::is_none")] #[schemars(with = "u32")] limit: Option<u32>, #[serde(default)] cursor: Option<String>, #[serde(default)] query: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] awaiting: Option<String>, #[serde(default, skip_serializing_if = "ArchivedFilter::is_exclude")] archived: ArchivedFilter, #[serde(default, skip_serializing_if = "Vec::is_empty")] tags: Vec<String>, #[serde(default, skip_serializing_if = "Option::is_none")] cwd: Option<String> });
args!(#[derive(Eq)] DraftExternalSend {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sender_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_model_requests: Option<std::num::NonZeroU32>,
    #[serde(default, skip_serializing_if = "is_false")]
    resume_recovery: bool,
});
args!(DraftSubmitArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external_send: Option<DraftExternalSend>,
    thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_thread_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_source_message: Option<String>,
    create: ThreadCreateArgs,
    draft: Box<crate::draft::DraftSnapshot>,
    #[serde(default)] #[schemars(with = "NewDelivery")] deliver: Deliver,
});
args!(DraftImageArgs {
    instance_id: String,
    draft_id: String,
    action: DraftImageAction
});
args!(DraftGetArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] operation_id: Option<String>,
});
args!(DraftListArgs {
    #[serde(default)] thread_id: Option<String>,
    #[serde(default)] kind: DraftListKind,
    #[serde(default = "list_limit")] limit: u32,
    #[serde(default)] cursor: Option<String>,
});
args!(DraftRestoreArgs { archive_id: String });
args!(DraftSaveArgs {
    thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_source_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_thread_revision: Option<u64>,
    draft: Box<crate::draft::DraftSnapshot>,
    anchor: crate::draft::ViewAnchor,
    follow_tail: bool,
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum DraftImageAction {
    Limits,
    Begin {
        encoded_bytes: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<AttachmentKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
    },
    Append {
        upload_id: String,
        offset: u64,
        base64: String,
    },
    Commit {
        upload_id: String,
    },
    Release {
        attachment_id: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DraftListKind {
    #[default]
    Restorable,
    Submitted,
}

/// Which Threads `thread list` returns with respect to archiving (#222).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArchivedFilter {
    #[default]
    Exclude,
    Include,
    Only,
}

/// Thread list ordering: created (newest first) by default and always with awaiting; updated is available explicitly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadListOrder {
    Updated,
    #[default]
    Created,
}

/// The current state reported by a Thread list row, not its activity phase.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ThreadListState {
    Idle,
    Live,
    Stopping,
    Preparing,
    Running,
    Waiting,
    RecoveryWait,
    Completed,
    Stopped,
    Failed,
    AwaitingYou,
    ActiveWork,
    OtherWork,
}

impl ThreadSetArgs {
    pub fn summary_settings(
        thread_id: String,
        target_percent: Option<String>,
        summary_max_chars: Option<String>,
    ) -> Self {
        Self {
            thread_id: Some(thread_id),
            auto_compact_target_percent: target_percent,
            summary_max_chars,
            ..Default::default()
        }
    }
}

impl ArchivedFilter {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exclude => "exclude",
            Self::Include => "include",
            Self::Only => "only",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Exclude, Self::Include, Self::Only]
            .into_iter()
            .find(|mode| mode.as_str() == value)
    }
    pub fn is_exclude(&self) -> bool {
        *self == Self::Exclude
    }
}

impl ThreadListArgs {
    pub fn page_order(&self) -> ThreadListOrder {
        self.order.unwrap_or_default()
    }

    pub fn page_limit(&self) -> u32 {
        self.limit.unwrap_or_else(list_limit)
    }
}

impl Default for ThreadListArgs {
    fn default() -> Self {
        Self {
            count_only: false,
            parent: None,
            roots: false,
            root: None,
            include_descendant_count: false,
            include_activity: false,
            include_availability: false,
            thread_ids: None,
            state: None,
            order: None,
            limit: None,
            cursor: None,
            query: None,
            awaiting: None,
            archived: ArchivedFilter::Exclude,
            tags: Vec::new(),
            cwd: None,
        }
    }
}
