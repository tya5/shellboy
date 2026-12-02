//! Run, Turn, and shell execution wire records.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunTarget {
    pub run_id: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunListArgs {
    pub run_ids: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExpectedTurn {
    pub turn_id: String,
    pub generation: u64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExpectedRunSelection {
    pub thread_id: String,
    pub turn: Option<ExpectedTurn>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunRetryArgs {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_turn: Option<ExpectedTurn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_selection: Option<ExpectedRunSelection>,
}
impl RunRetryArgs {
    pub fn exact(run_id: String) -> Self {
        Self {
            run_id,
            expected_turn: None,
            expected_selection: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum RunStopTarget {
    Run {
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_selection: Option<ExpectedRunSelection>,
    },
    Thread {
        thread_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_turn: Option<ExpectedTurn>,
    },
}
impl RunStopTarget {
    pub fn exact(run_id: String) -> Self {
        Self::Run {
            run_id,
            expected_selection: None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnTarget {
    pub turn_id: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnListArgs {
    pub turn_ids: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionTarget {
    pub execution_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ShellBackgroundResult {
    pub execution_id: String,
    pub requested: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TurnInterruptResult {
    pub thread_id: String,
    pub run_id: String,
    pub turn_id: String,
    pub requested: bool,
    pub already_requested: bool,
    pub state: TurnInterruptState,
    pub interrupt_requested_at: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TurnInterruptState {
    InterruptRequested,
}
