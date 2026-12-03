//! Typed shell output replies. Execution and capture remain in Core.
use crate::{record, wire_defaults::is_false};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutputStream {
    Stdout,
    Stderr,
}

record!(ShellOutputSegment {
    stream: OutputStream,
    start_byte: u32,
    end_byte: u32,
});
record!(ShellOutput {
    execution_id: String,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    segments: Vec<ShellOutputSegment>,
    encoding: String,
    cursor: String,
    raw_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oldest_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stdout_start_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stderr_start_offset: Option<u64>,
    output_complete: bool,
    decode_errors: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    tail_skipped: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    decode_uncertain: bool,
});
