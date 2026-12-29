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
    /// The agent's latest context occupancy, from its own `usage_update` (#745). Absent
    /// when the agent reported none; Core keeps the previous pair then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextOccupancy>,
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

/// One selectable value of an agent option as the agent reported it (#739). Both strings
/// are opaque to Core: `value` is what the agent accepts, `name` is its own label for it
/// (for example `opus` and `Opus 5.6`). The handler omits a name that does not fit the
/// bounds; Core never derives one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentOption {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// At most this many options in one list; each string is at most 256 bytes.
pub const MAX_AGENT_OPTIONS: usize = 128;

impl AgentOption {
    /// A nonblank string of at most 256 bytes without control characters.
    pub fn fits(text: &str) -> bool {
        !text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control)
    }

    /// Distinct values, bounded in count and size, each name absent or fitting.
    pub fn list_fits(options: &[AgentOption]) -> bool {
        let mut seen = std::collections::HashSet::new();
        options.len() <= MAX_AGENT_OPTIONS
            && options.iter().all(|option| {
                Self::fits(&option.value)
                    && option.name.as_deref().is_none_or(Self::fits)
                    && seen.insert(option.value.as_str())
            })
    }
}

/// Which selection the agent did not accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SelectionField {
    Model,
    Effort,
}

/// The agent's own context occupancy (#745): ACP `usage_update`'s `used` and `size`, in
/// tokens as the agent reported them. Core stores the latest pair with the native session
/// it belongs to; it is not billed usage and Core never estimates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextOccupancy {
    pub used: u64,
    pub size: u64,
}

/// Last values reported by the agent for this attempt, not the requested values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportedSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The agent's own name for `model` at the time it reported (#739); an alias such as
    /// `opus` stands for different versions over time, and this is the only record of
    /// which one answered. Present only with `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// A classified agent failure; handlers omit this when they cannot classify it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentFailureReason {
    NotSignedIn,
    /// The agent's live session did not offer the selected value (#734, #739). `accepted`
    /// is what that session offered for `field`, as it reported it. Empty means only that
    /// this form carries no list: the handler's report had none, or this is an attempt-end
    /// event or the Thread's execution image, which never carry it; `turn get` and
    /// `run get` hold the complete list. It never means "nothing is accepted".
    SelectionRefused {
        field: SelectionField,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        accepted: Vec<AgentOption>,
    },
    /// Saved by older handlers; new handlers use `StartFailed` for a load failure.
    SessionResumeFailed,
    /// The handler knows that this Turn's prompt was not given to the agent.
    StartFailed {
        step: AgentStartStep,
        cause: AgentStartCause,
    },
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

impl AgentFailureReason {
    /// The form an attempt-end event carries: the saved reason without the accepted
    /// options, which stay on the Turn's own record and keep events small.
    pub fn event_form(&self) -> Self {
        match self {
            Self::SelectionRefused { field, .. } => Self::SelectionRefused {
                field: *field,
                accepted: Vec::new(),
            },
            other => other.clone(),
        }
    }
}

/// The step at which startup failed, before the prompt was given to the agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStartStep {
    Program,
    Handshake,
    NewSession,
    LoadSession,
    Option,
    Prompt,
}

/// A bounded startup fact, never the agent's text or local configuration values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentStartCause {
    OsError {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
    },
    /// The child ended on its own, not as a result of cleanup.
    Exited(AgentStartExit),
    Closed,
    AgentError {
        code: i64,
    },
    InvalidReply,
    UnsupportedVersion,
    InvalidSetup,
}

/// An exit has at most one status fact. An empty object means no detail is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum AgentStartExit {
    Code { code: i32 },
    Signal { signal: i32 },
    Unknown {},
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
    /// Selectable models for this connection as the agent reported them (value and its
    /// own name), in handler preference order. The connection check is the only writer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<AgentOption>,
}
