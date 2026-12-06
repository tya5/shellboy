//! Stateless pages of an owner-readable regular file.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileIdentity {
    pub volume: String,
    pub file: String,
    pub size: u64,
    pub modified_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileReadArgs {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub expected: Option<FileIdentity>,
}

crate::record!(FilePage {
    identity: FileIdentity,
    kind: FileKind,
    bytes_base64: String,
    next_offset: Option<u64>,
});

crate::states!(FileKind { Regular => "regular" });
