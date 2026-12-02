//! Operation receipt arguments and saved outcome facts.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OperationTarget {
    pub operation_id: String,
}

/// Existing `operation.get` projection; saved outcomes are operation-specific JSON.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct OperationReceiptDetails {
    pub operation_id: String,
    pub instance_id: String,
    pub created_at: String,
    pub current_instance: bool,
    pub state: String,
    pub outcome: Value,
    pub result_uncertain: bool,
    pub result_expired: bool,
    pub replay_policy: OperationReplayPolicy,
    pub targets: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downstream: Option<OperationReceiptDownstream>,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OperationReplayPolicy {
    DoNotReexecute,
    OperationExpired,
    ReturnSavedOutcome,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperationReceiptDownstream {
    Message {
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        hold_reason: Option<String>,
    },
    Compact {
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        outcome: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ended_at: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        result_uncertain: Option<bool>,
    },
}
