//! Instruction layer wire arguments and replies.
use crate::origin::OriginIdentity;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayerArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayerListArgs {
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default = "list_limit")]
    pub limit: u32,
    #[serde(default)]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LayerMutationOutcome {
    Changed,
    Unchanged,
}

impl From<bool> for LayerMutationOutcome {
    fn from(changed: bool) -> Self {
        if changed {
            Self::Changed
        } else {
            Self::Unchanged
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<LayerMutationOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_by: Option<OriginIdentity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayerReadArgs {
    pub thread_id: Option<String>,
    pub owner: Option<String>,
    pub id: String,
    #[serde(default)]
    pub launch_provided: bool,
    pub registration_id: Option<String>,
    pub expected_path: String,
    pub cursor: Option<LayerReadCursor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayerReadCursor {
    pub offset: usize,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerReadResult {
    pub text: String,
    pub offset: usize,
    pub bytes: usize,
    pub hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<LayerReadCursor>,
}

fn list_limit() -> u32 {
    crate::DEFAULT_LIST_LIMIT
}
