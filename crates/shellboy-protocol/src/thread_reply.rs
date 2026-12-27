//! Typed Thread browsing replies; owner queries and mutations remain in Core.
use crate::{
    activity::ActivityPhase,
    command_args::{ArchivedFilter, ThreadListOrder, ThreadListState},
    execution::ExecutionContext,
    history_reply::{RevisitSummary, RunWaitReason},
    record, states,
    states::{AttemptState, RunState, ThreadActivityErrorKind, TurnState},
    wire_defaults::{default_true, is_false, is_true},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

states!(ThreadAvailability { Available => "available", Deleted => "deleted", Missing => "missing" });

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadTitleFallback {
    Limited,
    Untitled,
    NotSent,
}
impl ThreadTitleFallback {
    pub fn default_title(self) -> &'static str {
        match self {
            Self::Limited => "Untitled (original text is outside the captured range)",
            Self::Untitled => "Untitled",
            Self::NotSent => "Not sent",
        }
    }
}

record!(ThreadListFilters {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] roots: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] root: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_descendant_count: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_activity: bool,
    #[serde(skip_serializing_if = "Option::is_none")] order: Option<ThreadListOrder>,
    #[serde(skip_serializing_if = "Option::is_none")] archived: Option<ArchivedFilter>,
    #[serde(skip_serializing_if = "Option::is_none")] state: Option<ThreadListState>,
    #[serde(skip_serializing_if = "Option::is_none")] thread_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] tags_omitted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] awaiting_omitted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] cwd_omitted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] query_omitted: bool,
});
record!(ThreadAvailabilityEntry {
    thread_id: String,
    availability: ThreadAvailability
});
record!(ThreadListPage {
    #[serde(default, skip_serializing_if = "Option::is_none")] total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] availability: Option<Vec<ThreadAvailabilityEntry>>,
    items: Vec<ThreadSummary>,
    limit: u32,
    filters: ThreadListFilters,
    #[serde(skip_serializing_if = "Option::is_none")] next_cursor: Option<String>,
    read_sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] change_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] root_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] root_count_exact: Option<bool>,
});

record!(ThreadCompletion {
    run_id: String,
    ended_at: String,
});

record!(ThreadDescendants {
    total: u64,
    by_state: std::collections::BTreeMap<ThreadListState, u64>,
    capped: bool,
    cycle: bool,
});
record!(ThreadSummary {
    detail_revision: u64,
    has_children: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title_fallback: Option<ThreadTitleFallback>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    title_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] descendants: Option<ThreadDescendants>,
    #[serde(default, skip_serializing_if = "Option::is_none")] activity_detail: Option<ThreadActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")] latest_completion: Option<ThreadCompletion>, #[serde(default)] awaiting_reply: u64, #[serde(default)] awaiting_thread_replies: u64, awaiting_replies: u64, awaiting_replies_count_exact: bool, awaiting_thread_count_exact: bool, awaiting_named_count_exact: bool, #[schemars(description = "Pending replies for the selected name (human by default): exact through 16; 17 with exact=false means 17 or more.")] awaiting_named_count: u64, #[serde(default, skip_serializing_if = "Option::is_none")] awaiting_named_oldest_at: Option<String>, awaiting_thread_count: u64, #[serde(default)] last_end_message: Option<Value>, #[serde(default)] last_input: Option<Value>, activity: ActivityPhase, thread_id: String, title: String, cwd: String, #[serde(default, skip_serializing_if = "Option::is_none")] parent_thread_id: Option<String>, state: String, latest_run_stop_reason: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] revisit: Option<RevisitSummary>, updated_at: String, created_at: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] archived_at: Option<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] tags: Vec<String>, excerpt: String, #[serde(default = "default_true", skip_serializing_if = "is_true")] #[schemars(description = "False if the excerpt scan ended before reaching older selected history.")] excerpt_complete: bool });

record!(ActiveThreadSummary {
    #[serde(flatten)]
    summary: ThreadSummary,
    active: bool,
});

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "coverage", rename_all = "snake_case")]
pub enum ActiveThreadBaseline {
    Complete {
        items: Vec<ActiveThreadSummary>,
        change_cursor: String,
    },
    Incomplete,
}

// The selected Thread's latest Run, its latest Turn and that Turn's latest
// attempt, as one owner projection (the history.window activity IDs come from
// the same read). Counts stop at 128; `capped` means "128 or more".
record!(ThreadActivity {
    run: ThreadActivityRun,
    #[serde(default, skip_serializing_if = "Option::is_none")] turn: Option<ThreadActivityTurn>,
    #[serde(default, skip_serializing_if = "Option::is_none")] current_attempt: Option<ThreadActivityAttempt>,
    #[serde(default, skip_serializing_if = "Option::is_none")] automatic_compaction: Option<ThreadActivityCompaction>
});
record!(ThreadActivityRun {
    run_id: String,
    state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")] stop_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] ended_at: Option<String>,
    #[schemars(description = "Starting, running or stopping shells owned by this Run, at most 128.")] owned_shells: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] revisit: Option<RevisitSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")] waiting_reason: Option<RunWaitReason>
});
record!(ThreadActivityTurn {
    turn_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] answer_node_id: Option<String>,
    generation: i64,
    state: TurnState,
    #[serde(default, skip_serializing_if = "Option::is_none")] recovery_reason: Option<String>,
    tools: ThreadActivityTools,
    #[serde(default, skip_serializing_if = "Option::is_none")] recovery_counts: Option<ThreadActivityRecoveryCounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")] context_reduction: Option<ThreadActivityReduction>
});
record!(ThreadActivityTools {
    #[serde(default, skip_serializing_if = "Option::is_none")] running_since: Option<String>,
    spawned: u64,
    results: u64,
    cancelled: u64,
    capped: bool
});
// Present whenever the Turn has a saved recovery reason.
record!(ThreadActivityRecoveryCounts {
    receipts: u64,
    results: u64,
    active_shells: u64,
    uncollected_shells: u64,
    capped: bool
});
record!(ThreadActivityReduction {
    before_characters: u64,
    after_characters: u64,
    spilled_groups: u64,
    omitted_items: u64
});
// Generation-scoped facts (retry, attachments, error) are present only when the
// attempt belongs to the Turn's current generation.
record!(ThreadActivityAttempt {
    attempt_id: String,
    state: AttemptState,
    #[serde(default, skip_serializing_if = "Option::is_none")] started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] automatic_retry: Option<ThreadActivityRetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")] retry_exhausted: Option<ThreadActivityRetryExhausted>,
    #[serde(default, skip_serializing_if = "Option::is_none")] error_kind: Option<ThreadActivityErrorKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")] error_message: Option<String>,
    attachment_unavailable: bool,
    attachment_unsupported: bool,
    attachment_check_limited: bool
});
record!(ThreadActivityRetry {
    number: u64,
    limit: u64,
    delay_ms: u64,
    partial_response_discarded: bool,
    #[serde(default = "crate::activity::default_possible_duplicate_charge")]
    possible_duplicate_charge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] reason: Option<String>
});
record!(ThreadActivityRetryExhausted {
    retries: u32,
    limit: u32
});
// The Turn's saved recovery reason is exactly this attempt's model error.
record!(ThreadActivityCompaction {
    input_tokens: u64,
    threshold: u64,
    started_at: String
});

// Archive mutations return changed IDs, not an acceptance acknowledgement.
// Unknown response fields remain open and lossless, including explicit nulls.
record!(ThreadArchiveResult {
    archived: Vec<String>, already: Vec<String>, not_found: Vec<String>, descendants: bool,
    #[serde(flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ThreadUnarchiveResult {
    unarchived: Vec<String>, already: Vec<String>, not_found: Vec<String>, descendants: bool,
    #[serde(flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});

record!(ThreadDisplayCoverage {
    #[serde(default, skip_serializing_if = "Option::is_none")] title: Option<ThreadTitleFallback>,
    #[serde(default, skip_serializing_if = "is_false")] recovery_limited: bool,
});

record!(PendingReplyCount {
    count: u64,
    exact: bool
});
impl Default for PendingReplyCount {
    fn default() -> Self {
        Self {
            count: 0,
            exact: true,
        }
    }
}
record!(AwaitingOwnAsk {
    message_id: String,
    blocking_message_id: String
});
record!(
    #[derive(Default)]
    PendingReplyCounts {
        owed_by: PendingReplyCount,
        asked_by: PendingReplyCount,
        #[serde(default, skip_serializing_if = "Vec::is_empty")] awaiting_own_ask: Vec<AwaitingOwnAsk>
    }
);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstructionWarningReason {
    NotFound,
    PermissionDenied,
    IoFailed,
    NotRegularFile,
    InputLimit,
    InvalidUtf8,
}
record!(InstructionWarning {
    path: std::path::PathBuf,
    reason: InstructionWarningReason,
    #[serde(default, skip_serializing_if = "Option::is_none")] launch_provided: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] hint: Option<String>
});
record!(ThreadDetails { #[serde(default)] detail_revision: u64, #[serde(default, skip_serializing_if = "Option::is_none")] display_coverage: Option<ThreadDisplayCoverage>, #[serde(default, skip_serializing_if = "Vec::is_empty")] instruction_warnings: Vec<InstructionWarning>, #[serde(default, skip_serializing_if = "Option::is_none")] instruction_sources: Option<Value>, #[serde(default)] auto_compact_at: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] effective_auto_compact_at: Option<u64>, #[serde(default)] auto_compact_target_percent: Option<u64>, #[serde(default)] summary_max_chars: Option<u64>, #[serde(default,skip_serializing_if="Option::is_none")] effective_auto_compact_target_percent: Option<u64>, #[serde(default,skip_serializing_if="Option::is_none")] effective_summary_max_chars: Option<u64>, #[serde(default)] max_tokens: Option<u64>, #[serde(default)] spill: Option<bool>, #[serde(default = "default_true")] effective_spill: bool, #[serde(default,skip_serializing_if="Option::is_none")] effective_max_tokens: Option<u64>, #[serde(default)] pending_replies: PendingReplyCounts, #[serde(default)] last_end_message: Option<Value>, #[serde(default)] last_input: Option<Value>, #[serde(default,skip_serializing_if="Option::is_none")] last_compaction:Option<Value>, summarizing: bool, #[serde(default, skip_serializing_if = "Option::is_none")] activity: Option<ThreadActivity>, agents_path: String, #[serde(default, skip_serializing_if = "Option::is_none")] context_usage: Option<Value>, #[serde(default, skip_serializing_if = "Option::is_none")] agent_context: Option<crate::agent::ContextOccupancy>, #[serde(default, skip_serializing_if = "Option::is_none")] last_reported_selection: Option<crate::agent::ReportedSelection>, #[serde(default, skip_serializing_if = "Option::is_none")] context: Option<ExecutionContext>, thread_id: String, title: String, cwd: String, connection: String, model: String, #[serde(default, skip_serializing_if = "Option::is_none")] effort: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] parent_thread_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] run_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String>, shells_count: u64, #[serde(default, skip_serializing_if = "Option::is_none")] archived_at: Option<String>, #[serde(default, skip_serializing_if = "Vec::is_empty")] tags: Vec<String>, #[serde(default, skip_serializing_if = "Option::is_none")] recovery_reason: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] parent_change: Option<ParentChange> });

// Present only in the result of a `thread set --parent-thread` that moved the Thread: where it was and which live Run still answers to its previous owner (#222).
record!(ParentChange { #[serde(default)] previous_parent_id: Option<String>, #[serde(default)] live_run_id: Option<String> });

record!(MessageCancelItem { message_id: String, outcome: crate::states::MessageCancelOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")] reply_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] archive_draft_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] archive_order: Option<u32>
});
record!(MessageCancelResult { items: Vec<MessageCancelItem> });

/// A resumable owner record list. Readers own selection and cursor issuance;
/// this envelope owns the public page fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordPage<T, F> {
    pub items: Vec<T>,
    pub limit: u32,
    pub filters: F,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}
impl<T, F> RecordPage<T, F> {
    pub fn new(limit: u32, filters: F, items: Vec<T>, next_cursor: Option<String>) -> Self {
        Self {
            items,
            limit,
            filters,
            next_cursor,
        }
    }
}

record!(ModelListResult {
    connection: String,
    models: Vec<String>,
    /// The agent's own name for a model value, only for values it gave a name for (#739).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")] names: std::collections::BTreeMap<String, String>,
    api: String,
    unavailable_features: Vec<String>
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

record!(ThreadDeleteResult {
    accepted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    deleted_thread_ids: Vec<String>,
});
