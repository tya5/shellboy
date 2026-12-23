//! Local handler IPC. The launch token is not a Thread execution origin.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HandlerKey {
    pub connection: String,
    pub token: String,
}

impl std::fmt::Debug for HandlerKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandlerKey").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitArgs {
    pub handler: HandlerKey,
    /// Observe only this claimed attempt; never accept fresh work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<String>,
    /// With `attempt_id`: also return the Thread's held messages when the
    /// session declared `mid_turn_input` (#730). A handler turns this off for
    /// the rest of the attempt after a steer fails, so send order holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub input: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessIssueArgs {
    pub handler: HandlerKey,
    pub attempt_id: String,
    /// Stable owner operation-epoch ID with a canonical UUID nonce for this launch.
    pub launch_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProcessRetireArgs {
    pub handler: HandlerKey,
    pub launch_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppendArgs {
    pub handler: HandlerKey,
    pub attempt_id: String,
    pub update: Update,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Update {
    Session {
        session: SessionUpdate,
        /// What the new process's own ACP `initialize` declared (#721).
        capabilities: SessionCapabilities,
    },
    Text {
        delta: String,
    },
    ToolCall {
        call_id: String,
        name: String,
        arguments: String,
    },
    ToolApproval {
        call_id: String,
        decision: PolicyDecision,
    },
    ToolResult {
        call_id: String,
        output: String,
    },
    /// The handler gave these held messages to the agent's running prompt
    /// (#730). A send-order prefix of the Thread's held messages, by message
    /// ID; Core then joins them to this Turn.
    Input {
        message_ids: Vec<String>,
    },
}

/// Only the facts a Turn handler's own ACP `initialize` gives for the process
/// that opened the session (#721). Connection-level facts (models, cwd change)
/// come from the connection check's [`Capabilities`] alone; nothing here is a
/// placeholder for them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionCapabilities {
    /// ACP `agentCapabilities.loadSession`: the agent can load this session
    /// again after its process ends.
    pub load_session: bool,
    /// The handler can give a message to this session's running prompt (#730).
    /// Absent means it cannot: messages wait for the next Turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mid_turn_input: bool,
}

/// The handler's observation of how it opened the granted session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "start", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionUpdate {
    Loaded {
        id: String,
    },
    Fresh {
        id: String,
    },
    Handoff {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ResumeUnavailable>,
    },
}

impl SessionUpdate {
    pub fn id(&self) -> &str {
        match self {
            Self::Loaded { id } | Self::Fresh { id } | Self::Handoff { id, .. } => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResumeUnavailable {
    NotFound,
}

/// An automatic handler policy observation, not authorization from Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecision {
    Allowed,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishArgs {
    pub handler: HandlerKey,
    pub attempt_id: String,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<AgentFailureReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<AttemptUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_selection: Option<ReportedSelection>,
    /// The agent still has background work that can start a cycle of its own
    /// after this Turn (#713). Core keeps the Run live while this is true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background_pending: bool,
}

/// A change of the agent's pending background work between Turns (#713).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackgroundReportArgs {
    pub handler: HandlerKey,
    pub pending: bool,
}

/// The agent started a cycle on its own; ask Core for a Turn in the live Run (#713).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnStartArgs {
    pub handler: HandlerKey,
}

/// Last values reported by the agent for this attempt, not the requested values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportedSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// A classified agent failure; handlers omit this when they cannot classify it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentFailureReason {
    NotSignedIn,
    SelectionRefused,
    SessionResumeFailed,
    AgentExited,
    Refused,
    /// The handler cannot give the granted input to this agent.
    InputUnsupported,
    /// The agent ended the prompt with a stop reason that is not a completion.
    AgentStopped {
        stop_reason: AgentStopReason,
    },
    /// The agent answered the prompt with a JSON-RPC error. Only its code is kept.
    AgentError {
        code: i64,
    },
    /// The agent's plan or quota limit ended the prompt (#737). `resets_at` is the
    /// agent-reported reset as Unix seconds UTC; the handler omits it when the agent
    /// gave none as data. Core never reads it from text and never guesses one.
    UsageLimit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<i64>,
    },
}

/// The agent's own reason for ending a prompt unfinished.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStopReason {
    MaxTokens,
    MaxTurnRequests,
    Refusal,
}

/// Reported counters for this attempt only, never cumulative session totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttemptUsage {
    /// Total input tokens, including the cached (cache-read) and
    /// cache-creation tokens below; not the uncached remainder.
    pub input_tokens: Option<u64>,
    /// Output tokens, including `reasoning_tokens`.
    pub output_tokens: Option<u64>,
    /// Input tokens read from a prompt cache; a part of `input_tokens`.
    pub cached_tokens: Option<u64>,
    /// Input tokens written to a prompt cache; a part of `input_tokens`.
    pub cache_creation_tokens: Option<u64>,
    /// Reasoning tokens; a part of `output_tokens`.
    pub reasoning_tokens: Option<u64>,
    /// The total the agent reported. Core does not compute or repair it.
    pub total_tokens: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckFinishArgs {
    pub handler: HandlerKey,
    pub check_id: String,
    pub report: CheckReport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckStage {
    Handshake,
    Reply,
}

/// Launch failure facts contain no command line or process output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LaunchFailure {
    NotFound,
    NotExecutable,
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "stage", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckReport {
    Handshake {
        launchable: bool,
        protocol_supported: bool,
        auth: AuthState,
        /// Opaque, display-only label from the handler at check time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth_label: Option<String>,
        capabilities: Capabilities,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch_failure: Option<LaunchFailure>,
    },
    Reply {
        received_reply: bool,
    },
}

impl CheckReport {
    pub fn stage(&self) -> CheckStage {
        match self {
            Self::Handshake { .. } => CheckStage::Handshake,
            Self::Reply { .. } => CheckStage::Reply,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AuthState {
    SignedIn,
    NotSignedIn,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Capabilities {
    pub cwd_change: bool,
    pub resume: bool,
    pub rewind: bool,
    pub branch: bool,
    pub model_options: bool,
    /// Selectable model IDs for this connection, in handler preference order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}
