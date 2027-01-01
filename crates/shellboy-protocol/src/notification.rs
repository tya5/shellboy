//! Closed notification facts; optional history attachment is qualified separately.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NotificationDescriptor {
    TurnStarted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_operation_id: Option<String>,
    },
    RecoveryResumed,
    ReplyRecoveryWait {
        thread_id: String,
    },
    ThreadSettingsChanged {
        changed_fields: Vec<NotificationSetting>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_background_ended: Option<bool>,
    },
    InstructionsObserved {
        observation: InstructionObservation,
    },
    ShellEnded {
        execution_id: String,
        state: NotificationTerminal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
    /// `start` is absent when the saved record does not say which start it was.
    AgentSessionStartedFresh {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<NotificationSessionStart>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSessionStart {
    /// The first agent session of the Thread.
    Fresh,
    /// A new session that does not hold what the agent knew before.
    Handoff,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSetting {
    Cwd,
    Connection,
    Model,
    Effort,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstructionObservation {
    FirstSeen,
    Updated,
    Removed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationTerminal {
    Exited,
    Failed,
    Stopped,
}
