//! Selected event reply declarations. Cursor validation and saved event production stay in Core.
use crate::{history_reply::AttemptOutputLimit, record, states};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

states!(EventsWaitStatus {
    Baseline => "baseline", Changed => "changed", Text => "text", Timeout => "timeout", ResyncRequired => "resync_required"
});

// Full execution state of one existing Thread, not a transition or an Active summary.
record!(ThreadExecution {
    thread_id: String,
    run_id: Option<String>,
    turn_id: Option<String>,
    recovering: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] recovery_reason: Option<String>
});

record!(ThreadExecutionBaseline {
    execution: ThreadExecution,
    change_cursor: String
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ThreadExecutionChange {
    Current { execution: ThreadExecution },
    Gap { thread_id: String },
}

record!(PendingHoldDisposition {
    message_id: String,
    held_by: Option<crate::history_reply::MessageHeldBy>
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "coverage", rename_all = "snake_case")]
pub enum PendingHoldUpdate {
    Complete {
        read_sequence: u64,
        items: Vec<PendingHoldDisposition>,
    },
    Lost {
        coalesced: bool,
    },
}

record!(EventChange {
    thread_id: String,
    seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outputs: Option<crate::outputs_reply::OutputsChange>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    history_coverage_lost: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_hold: Option<PendingHoldUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_facts_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    active_unchanged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<crate::thread_reply::ActiveThreadSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history: Option<crate::history_reply::SelectedHistoryImage>
});
// Committed shell output after the cursor: the execution's latest output position only.
// `output_at` is that batch's saved receipt time (`shell.get` `last_output_at`, RFC 3339).
// Read the output itself with `shell.read` or `wait`.
record!(EventOutput {
    thread_id: String,
    execution_id: String,
    output_at: String,
    seq: u64
});
record!(EventShellPlacementChange {
    thread_id: String,
    execution_id: String,
    seq: u64
});
record!(EventRecoveryTransition {
    thread_id: String,
    seq: u64
});
// Unsaved answer text (#243 E3). `offset` counts Unicode scalar values in the attempt's
// full model stream, including omitted reasoning deltas; it restarts with each attempt.
record!(EventTextDelta {
    offset: u64,
    reasoning: bool,
    text: String
});
record!(EventLiveText {
    thread_id: String,
    attempt_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] reply_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] position: Option<crate::history_reply::ReplyPosition>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] position_superseded: bool,
    input_through_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input_operation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    receive_age_ms: Option<u64>,
    gap: bool,
    deltas: Vec<EventTextDelta>
});
// The calls external agents run now (#820): a live fact, never saved.
record!(EventOpenCall {
    /// Core's own; it only tells two calls apart.
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<crate::history_reply::ToolCallDisplay>,
    /// When Core received the call (RFC 3339).
    received_at: String
});
fn is_zero(count: &u64) -> bool {
    *count == 0
}
record!(EventOpenCalls {
    thread_id: String,
    attempt_id: String,
    /// Oldest first.
    calls: Vec<EventOpenCall>,
    /// Further open calls of this Thread that did not fit.
    #[serde(default, skip_serializing_if = "is_zero")]
    omitted: u64
});
record!(EventReasoningActivity {
    thread_id: String,
    attempt_id: String,
    elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    received_bytes: Option<u64>
});
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventAttemptOutcome {
    Adopted,
    NotAdopted,
}
record!(EventAttemptEnd {
    thread_id: String,
    attempt_id: String,
    outcome: EventAttemptOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")] reply_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] agent_failure_reason: Option<crate::agent::AgentFailureReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")] output_limit: Option<AttemptOutputLimit>,
    seq: u64
});
states!(NamedRequestDisposition {
    Pending => "pending", Replied => "replied", Ignored => "ignored",
    Cancelled => "cancelled", RecipientDeleted => "recipient_deleted"
});

record!(NamedRequestFact {
    recipient: String,
    message_id: String,
    disposition: NamedRequestDisposition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    row: Option<serde_json::Value>
});

record!(NamedRequestChanges {
    gap: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    facts: Vec<NamedRequestFact>
});

states!(NamedFencePosition { Before => "before", At => "at", After => "after" });
states!(NamedFenceCoverage {
    Covered => "covered", ApplyUnit => "apply_unit", Gap => "gap", NotReached => "not_reached"
});

record!(NamedRequestFenceResult {
    position: NamedFencePosition,
    coverage: NamedFenceCoverage
});

record!(EventsWaitResult { #[serde(default, skip_serializing_if="Option::is_none")] execution_change: Option<ThreadExecutionChange>, #[serde(default, skip_serializing_if="Option::is_none")] named_request_fence: Option<NamedRequestFenceResult>, #[serde(default, skip_serializing_if="Option::is_none")] named_request_unit_cursor: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] named_request_changes: Option<NamedRequestChanges>, status: EventsWaitStatus, change_cursor: String, changes: Vec<EventChange>, more: bool, config_changed: bool, index_changed: bool, retention_changed: bool, #[serde(default, skip_serializing_if="Vec::is_empty")] recovery_transitions: Vec<EventRecoveryTransition>, #[serde(default, skip_serializing_if="Vec::is_empty")] shell_placement_changes: Vec<EventShellPlacementChange>, #[serde(default, skip_serializing_if="Option::is_none")] live_text: Option<Vec<EventLiveText>>, #[serde(default, skip_serializing_if="Option::is_none")] attempt_ends: Option<Vec<EventAttemptEnd>>, #[serde(default, skip_serializing_if="Option::is_none")] output: Option<Vec<EventOutput>>, #[serde(default)] reasoning_activity: Vec<EventReasoningActivity>,
    /// Complete for the asked Threads at `change_cursor`, oldest first; absent when not
    /// asked for and on a page with `more`.
    #[serde(default, skip_serializing_if = "Option::is_none")] open_calls: Option<Vec<EventOpenCalls>>,
    /// A Thread with open calls did not fit `open_calls`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] open_calls_incomplete: bool
});
