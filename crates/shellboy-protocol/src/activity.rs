//! Activity facts and their shared bounded CLI and TUI labels.
#[derive(
    serde::Serialize,
    serde::Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ActivityPhase {
    #[default]
    Idle,
    Sending,
    Reflecting,
    Preparing,
    AwaitingModel,
    Retrying,
    Receiving,
    Tools,
    Running,
    Waiting,
    Background,
    Continuing,
    Stopping,
    Recovery,
    Failed,
    Stopped,
    Completed,
}
impl ActivityPhase {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Sending
                | Self::Reflecting
                | Self::Preparing
                | Self::AwaitingModel
                | Self::Receiving
                | Self::Tools
                | Self::Running
                | Self::Retrying
                | Self::Waiting
                | Self::Stopping
        )
    }
}

/// Counts recorded by the failed attempt before a finite retry wait.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct AutomaticRetrySnapshot {
    pub number: u64,
    pub limit: u64,
    pub delay_ms: u64,
    pub partial_response_discarded: bool,
    #[serde(default = "default_possible_duplicate_charge")]
    pub possible_duplicate_charge: bool,
    pub reason: Option<String>,
}

// A saved retry without a charge fact must not promise that sending was safe.
pub(crate) fn default_possible_duplicate_charge() -> bool {
    true
}
