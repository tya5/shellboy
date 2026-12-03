//! Typed shell output replies. Execution and capture remain in Core.
use crate::{command_args::WaitCondition, record, states::ShellState, wire_defaults::is_false};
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

// Optional shell fields describe unknown/live lifecycle facts and the internal
// output-reader snapshot, which deliberately does not load command ownership.
// They are not an older-owner protocol compatibility contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShellSettlementDetail {
    ServiceEndpointRetirementFailed,
}

/// Why the Windows supervisor could not obtain the process exit status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShellProcessExitFailure {
    ProcessWaitError,
    ExitUnconfirmedAfterCancellation,
}

// A wait this shell is running now: the owner's live registration of the
// operation matches its saved pending record. Absent when no such wait exists;
// a shell running several waits reports the earliest accepted one.
record!(ShellWait {
    operation_id: String,
    accepted_at: String,
    timeout_ms: u64,
    condition_count: u32,
    first_condition: WaitCondition
});
record!(ShellDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")] process_exit_failure: Option<ShellProcessExitFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")] settlement_detail: Option<ShellSettlementDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")] foreground: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] wait: Option<ShellWait>,
    execution_id: String, run_id: Option<String>, state: ShellState, output_complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] schedule_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] started_at: Option<String>,
    #[serde(default)] last_output_at: Option<String>,
    #[serde(default)] stdin_open: Option<bool>,
    #[serde(default)] stdin_last_write_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] forced: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] exit_signal: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] group_cleanup_confirmed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String>
});
