//! Typed selected History replies; construction and admission remain in Core.
use crate::{
    command_args::{HistoryRecallAnchor, ShellReadOwner},
    execution::ExecutionContext,
    history_display::HistoryDisplayPage,
    notification::NotificationDescriptor,
    record,
    sender::MessageSender,
    states,
    states::{DeliveryStatus, HistoryItemUnavailableReason},
    wire_defaults::is_false,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Items carry their own `selection.ordinal`. `total` is one past the last
// ordinal; `revision` is the Thread's selected-path revision (it also advances
// on append, which keeps every earlier position valid).
record!(HistoryWindow { thread_id: String, revision: u64, total: u64, items: Vec<HistorySnippet>,
    #[serde(default, skip_serializing_if = "Option::is_none")] change_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] observation: Option<HistoryWindowObservation>
});
// A bounded selected-tail change. Coverage belongs to the whole unit, not
// to any individual projected item in the row.
record!(SelectedHistoryImage {
    base_revision: u64,
    revision: u64,
    total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    predecessor_node_id: Option<String>,
    row: HistorySnippet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<SelectedHistoryDisplay>,
});
record!(SelectedHistoryDisplay {
    text: String,
    projection: HistoryDisplayPage,
});
record!(HistoryWindowResult {
    #[serde(flatten)] window: HistoryWindow,
    #[serde(default, skip_serializing_if = "Option::is_none")] placement: Option<HistoryWindowPlacement>
});
// Mirrors Studio's own-send capacity; one position result per outstanding send.
pub const OWN_SEND_CAPACITY: usize = 8;
record!(HistoryWindowPlacement {
    instance_id: String,
    read_sequence: u64,
    #[serde(skip_serializing_if = "Option::is_none")] live: Option<LiveReplyPlacement>,
    #[serde(skip_serializing_if = "Option::is_none")] terminal: Option<HistoryReplyTerminal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] outstanding_inputs: Vec<OutstandingInputPlacement>
});
record!(HistoryReplyTerminal {
    reply_id: String,
    #[serde(flatten)]
    state: HistoryReplyTerminalState
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HistoryReplyTerminalState {
    Saved { position: Option<ReplyPosition> },
    NotKept,
}
record!(OutstandingInputPlacement {
    client_operation_id: String,
    // Null records that the operation has no position on this selected path.
    position: Option<SelectedInputPosition>
});
record!(SelectedInputPosition {
    node_id: String,
    ordinal: u64
});
record!(LiveReplyPlacement {
    reply_id: String,
    position: ReplyPosition
});
states!(SelectedDisplayCoverage {
    Complete => "complete", FrameLimited => "frame_limited"
});
record!(ConversationObservation {
    #[serde(default, skip_serializing_if = "Option::is_none")] tail_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] display: Option<Vec<SelectedHistoryDisplay>>,
    #[serde(default, skip_serializing_if = "Option::is_none")] display_coverage: Option<SelectedDisplayCoverage>,
    instance_id: String,
    read_sequence: u64,
    window: HistoryWindow,
    #[serde(skip_serializing_if = "Option::is_none")] live: Option<LiveReply>,
    #[serde(skip_serializing_if = "Option::is_none")] painted: Option<ReplyDisposition>
});
record!(ReplyPosition {
    revision: u64,
    ordinal: u64
});
record!(LiveReply {
    reply_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] input_through_node_id: Option<String>,
    start: u64, end: u64, text: String
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ReplyDisposition {
    Live,
    Saved { ordinal: u64, window_matches: bool },
    NotKept,
    Unavailable,
}
record!(HistoryWindowObservation {
    read_sequence: u64,
    observed_at: String,
    pending: HistoryWindowPending,
    committed_attempts: Vec<HistoryWindowCommittedAttempt>,
    ended_turn_ids: Vec<String>,
    activity: HistoryWindowActivity,
    tools: HistoryWindowTools,
    recovery: Vec<HistoryWindowRecovery>,
    usage: Vec<HistoryWindowUsage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pinned_sources: Vec<HistoryWindowSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    received: Vec<HistoryWindowReceived>,
    received_root_revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    branches: Vec<HistoryWindowBranch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    compactions: Vec<HistoryWindowCompaction>,
});
record!(HistoryWindowCompaction {
    node_id: String,
    facts: crate::compaction_marker::MarkerFacts,
});
record!(HistoryWindowBranch {
    anchor_node_id: String,
    current: usize,
    alternatives: Vec<HistoryWindowBranchAlternative>,
});
record!(HistoryWindowBranchAlternative {
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    excerpt: Option<String>,
});
record!(HistoryWindowReceived {
    source_revision: i64,
    node_id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")] after_node_id: Option<String>,
    recovery_wait: bool
});
record!(HistoryWindowSource {
    node_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] created_at: Option<String>,
    relationship: crate::input_source::InputSource,
    sender: MessageSender,
    #[serde(skip_serializing_if = "Option::is_none")] reply_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] reply_excerpt: Option<String>
});
record!(HistoryWindowTools {
    calls: Vec<HistoryWindowToolCall>,
    limited_node_ids: Vec<String>,
    notices: Vec<HistoryWindowNotice>
});
// A saved `shell_ended` notification node joined to its exact execution, call
// and result. `source_node_id` is absent when the result is missing or reclaimed.
record!(HistoryWindowNotice {
    node_id: String,
    execution_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")] execution_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] background: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")] description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] group_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] source_node_id: Option<String>
});
record!(HistoryWindowToolCall {
    node_id: String, group_id: String, call_id: String, ordinal: u32,
    result_state: String, released: bool, background: bool,
    #[serde(skip_serializing_if = "Option::is_none")] command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] shell_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] shell_exit_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")] execution_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] shell_owner: Option<ShellReadOwner>,
    #[serde(skip_serializing_if = "Option::is_none")] call_node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] result_node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] prior_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] output_revision: Option<(u64, bool)>,
    #[serde(default, skip_serializing_if = "Option::is_none")] retention_generation: Option<u64>,
    #[serde(default, skip_serializing_if = "is_false")] has_output: bool
});
record!(HistoryWindowRecovery {
    node_id: String, failure_count: u64, latest_attempt_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] source_node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] reason: Option<HistoryWindowRecoveryReason>
});
record!(HistoryWindowRecoveryReason {
    kind: String,
    excerpt: String,
    truncated: bool
});
record!(HistoryWindowUsage { node_id: String, sources: Vec<HistoryWindowUsageSource> });
record!(HistoryWindowUsageSource {
    attempt_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] cached_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")] input_bytes: Option<HistoryWindowInputBytes>
});
record!(HistoryWindowInputBytes { total: u64, categories: std::collections::BTreeMap<String, u64> });
record!(HistoryPendingCut {
    read_sequence: u64,
    pending: HistoryWindowPending
});
record!(HistoryWindowPending { items: Vec<HistoryWindowPendingMessage>, total: u64, total_exact: bool });
record!(HistoryWindowPendingMessage {
    message_id: String, operation_id: String, delivery_status: DeliveryStatus,
    sender: MessageSender,
    expect_reply: bool,
    admission_uncertain: bool,
    completion_scheduled: bool,
    created_at: String,
    excerpt: String,
    excerpt_truncated: bool,
    attachment_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")] held_by: Option<MessageHeldBy>
});
record!(HistoryWindowCommittedAttempt {
    attempt_id: String,
    node_id: String
});
record!(#[derive(Default)] HistoryWindowActivity {
    #[serde(skip_serializing_if = "Option::is_none")] run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] attempt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] waiting_reason: Option<RunWaitReason>
});

states!(MessageReplyAction { Accept => "accept", Decline => "decline" });

record!(MessageProvenance {
    expect_reply: bool,
    #[serde(default, skip_serializing_if="Option::is_none")] reply_to: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")] reply_action: Option<MessageReplyAction>,
    #[serde(default, skip_serializing_if="Option::is_none")] answer_schema: Option<serde_json::Map<String, Value>>
});
record!(NodeProvenance {
    #[serde(default, skip_serializing_if = "Option::is_none")] output_limit: Option<AttemptOutputLimit>,
    #[serde(default, skip_serializing_if="Option::is_none")] notification: Option<NotificationDescriptor>,
    #[serde(default, skip_serializing_if="Option::is_none")] message: Option<MessageProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")] sender: Option<MessageSender>,
    /// Operation that created this user node, when uniquely proven by its receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")] client_operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] attempt_id: Option<String>,
    kind: String,
    created_at: String,
    source_revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] origin_thread_id: Option<String>
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutputLimitSource {
    ThreadOverride,
    Connection,
    Default,
    ExtraBody,
}
record!(AttemptOutputLimit {
    stop: bool,
    sent_max_tokens: Option<u64>,
    source: Option<OutputLimitSource>,
    connection: String
});

record!(RevisitSummary {
    pending: bool,
    consumed_count: u64
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageHeldBy {
    ForegroundShell { execution_id: String },
    ResponseGeneration,
    RunCompletion,
    RecoveryWait,
    Stopping,
    PreviousInstanceInterrupted,
    TerminalBeforePathAdmission,
    UncertainPathAdmission,
    Unknown,
}

#[derive(Eq, Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunWaitReason {
    pub kind: String,
    pub operation_id: String,
    pub action: String,
    pub accepted_at: String,
    pub operation_count: u64,
}

record!(HistoryExecutionLink {
    group_id: String, call_id: String, call_ordinal: u64, call_state: String,
    execution_id: String, state: String, cwd: String, command_excerpt: String,
    command_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] request_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] result_node_id: Option<String>
});
record!(HistorySelection {
    thread_id: String,
    ordinal: u64,
    current_cwd: String
});
record!(SpillToolSource {
    call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] execution_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] original_node_id: Option<String>
});
record!(SpillToolSources { status: String, items: Vec<SpillToolSource>, truncated: bool });
// Optional flattened projection: absent for legacy reads, explicit null on response budget.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryNodeItems {
    pub items: Option<Vec<HistoryItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items_unavailable_reason: Option<HistoryItemUnavailableReason>,
}
impl<'de> Deserialize<'de> for HistoryNodeItems {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let items = value
            .get("items")
            .ok_or_else(|| serde::de::Error::custom("items projection absent"))?;
        let reason = value.get("items_unavailable_reason");
        if items.is_null() {
            if reason != Some(&serde_json::json!("response_budget")) {
                return Err(serde::de::Error::custom(
                    "null items requires response_budget",
                ));
            }
            Ok(Self {
                items: None,
                items_unavailable_reason: Some(HistoryItemUnavailableReason::ResponseBudget),
            })
        } else {
            if reason.is_some() {
                return Err(serde::de::Error::custom(
                    "array items cannot carry a node failure reason",
                ));
            }
            Ok(Self {
                items: Some(
                    serde_json::from_value(items.clone()).map_err(serde::de::Error::custom)?,
                ),
                items_unavailable_reason: None,
            })
        }
    }
}
impl JsonSchema for HistoryNodeItems {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "HistoryNodeItems".into()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let array = generator.subschema_for::<Vec<HistoryItem>>();
        // Flattened Option absence must be a distinct branch from an explicit null projection.
        serde_json::json!({"oneOf":[
            {"type":"object","not":{"anyOf":[{"required":["items"]},{"required":["items_unavailable_reason"]}]}},
            {"type":"object","required":["items"],"properties":{"items":array},"not":{"required":["items_unavailable_reason"]}},
            {"type":"object","required":["items","items_unavailable_reason"],"properties":{"items":{"type":"null"},"items_unavailable_reason":{"const":"response_budget"}}}
        ]}).try_into().expect("static item projection schema")
    }
}
/// Availability of a single exact structural tool field, never body completeness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolFieldAvailability {
    Available,
    Missing,
    Invalid,
    FieldBudget,
    NotApplicable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolDetailAvailability {
    ExecutionLinked,
    Unavailable,
}
record!(ToolDescriptor {
    #[serde(default, skip_serializing_if = "Option::is_none")] call_id: Option<String>,
    call_id_state: ToolFieldAvailability,
    #[serde(default, skip_serializing_if = "Option::is_none")] name: Option<String>,
    name_state: ToolFieldAvailability
});
// Display facts of a delegated (external agent) call, read from its saved arguments
// when the item is built (#729). Each field is absent when the arguments lack it.
record!(ToolCallDisplay {
    /// The call's `description`, bounded like a native shell description.
    #[serde(default, skip_serializing_if = "Option::is_none")] description: Option<String>,
    /// The first of `command`, `file_path`, `pattern`, `url`, `query`, bounded like a
    /// native shell `command_excerpt`.
    #[serde(default, skip_serializing_if = "Option::is_none")] argument_excerpt: Option<String>
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryItem {
    Text {
        item_identity: String,
        text: String,
        text_complete: bool,
    },
    ReasoningText {
        item_identity: String,
        text: String,
        text_complete: bool,
    },
    ToolCall {
        item_identity: String,
        execution_ids: Vec<String>,
        descriptor: ToolDescriptor,
        detail_availability: ToolDetailAvailability,
        /// Only on delegated Turns' calls; native calls take theirs from execution links.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<ToolCallDisplay>,
    },
    ToolResult {
        item_identity: String,
        execution_ids: Vec<String>,
        descriptor: ToolDescriptor,
        /// Handler policy on this exact call, independent of execution detail.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        policy_decision: Option<crate::agent::PolicyDecision>,
        detail_availability: ToolDetailAvailability,
    },
    ReasoningUnavailable {
        item_identity: String,
    },
    Attachment {
        item_identity: String,
        attachment_id: String,
    },
    Unavailable {
        item_identity: String,
        reason: HistoryItemUnavailableReason,
    },
}
record!(HistorySnippet {
    #[serde(default, skip_serializing_if = "Option::is_none")] cwd: Option<String>,
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")] item_projection: Option<HistoryNodeItems>,
    #[serde(default, skip_serializing_if = "Option::is_none")] spill_tools: Option<SpillToolSources>,
    #[serde(default)] payload_chars: Option<u64>,
    node_id: String,
    kind: String,
    excerpt: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] excerpt_omitted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] excerpt_truncated: bool,
    provenance: NodeProvenance,
    context: ExecutionContext,
    selection: HistorySelection,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] executions: Vec<HistoryExecutionLink>,
    execution_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] execution_count_exact: Option<bool>,
    executions_truncated: bool
});

record!(HistoryBody { #[serde(default, skip_serializing_if = "Option::is_none")] cwd: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] display: Option<HistoryDisplayPage>, context: ExecutionContext, provenance: NodeProvenance, node_id: String, #[serde(default, skip_serializing_if = "Option::is_none")] fingerprint: Option<String>, kind: String, text: String, source_node_ids: Vec<String>, previous_node_ids: Vec<String>, next_node_ids: Vec<String>, #[serde(default, skip_serializing_if = "Option::is_none")] next_cursor: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] tombstone_reason: Option<String> });

record!(HistoryRecalledInput {
    ordinal: u64,
    node_id: String,
    text: String
});
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HistoryRecallResult {
    Found {
        input: HistoryRecalledInput,
    },
    NotInWindow {
        boundary: HistoryRecallAnchor,
        revision: u64,
    },
    End,
}

states!(HistoryNodeAvailability {
    Available => "available", Tombstoned => "tombstoned", ThreadDeleted => "thread_deleted"
});
record!(HistoryNodeSelection {
    read_sequence: u64, observed_at: String, items: Vec<HistoryNodeObservation>
});
record!(HistoryNodeObservation {
    #[serde(skip_serializing_if = "Option::is_none")] excerpt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] excerpt_truncated: Option<bool>,
    node_id: String, availability: HistoryNodeAvailability, source_revision: Option<i64>,
    tools: Vec<HistoryWindowToolCall>, tools_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")] notice: Option<HistoryWindowNotice>
});

record!(MessageSource {
    message_id: String,
    thread_id: String,
    selection_revision: u64,
    text: String,
    attachments: Vec<crate::draft::UiAttachment>,
});

record!(HistoryReceivedPage { items: Vec<HistoryReceivedRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")] next_cursor: Option<String>
});
record!(HistoryReceivedRow { node_id: String, turn_id: String, kind: String, at: String,
    state: String, request: Option<String>, request_limited: bool, excerpt: Option<String>, excerpt_limited: bool
});
