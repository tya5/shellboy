//! Typed index status replies; all index policy remains in the owner.
use crate::{
    command_args::IndexArgs,
    record,
    states::{IndexUnverifiedReason, PauseReason},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IndexRecoveryState {
    Running,
    Failed,
}

record!(IndexStatus { #[serde(default)] auto_history: bool, auto_kinds: Vec<String>, #[serde(default)] held_auto_history: u64, #[serde(default, skip_serializing_if = "Option::is_none")] space_id: Option<String>, pending: u64, running: u64, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Absent when the request set `inventory` to false.")] done: Option<u64>, failed: u64, paused: bool, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Startup index recovery state; absent after successful recovery.")] recovery: Option<IndexRecoveryState>, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Owner classification of the saved index pause; absent when no pause is saved.")] pause_kind: Option<PauseReason>, #[serde(default, skip_serializing_if = "Option::is_none")] reason: Option<String>, paused_at: Option<String>, pause_id: Option<String>, spaces: Vec<IndexSpaceStatus>, spaces_total: u64, spaces_truncated: bool, probes: Vec<IndexProbeObservation>, #[serde(default, skip_serializing_if = "Option::is_none")] shrink: Option<IndexShrinkStatus>, #[serde(default, skip_serializing_if = "Option::is_none")] retained_vector_payload_bytes: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] coverage_window: Option<IndexCoverageWindow> });
record!(
    /// Current per-source coverage for one bounded window of the selected scope.
    /// Windows are separate reads, not one snapshot: never sum them into a
    /// global total. Counts are lower bounds unless `window_complete`.
    IndexCoverageWindow { read_at: String, #[schemars(description = "The normalized selection this window covers; repeat it with `next_cursor`.")] selection: IndexArgs, #[serde(default, skip_serializing_if = "Option::is_none")] selected_space: Option<String>, coverage: IndexCoverageCounts, evaluated_sources: u64, inspected_memberships: u64, #[serde(default, skip_serializing_if = "Vec::is_empty")] unverified_sources: Vec<IndexUnverifiedSource>, window_complete: bool, scope_exhausted: bool, #[serde(default, skip_serializing_if = "Option::is_none")] next_cursor: Option<String> });
record!(
    #[derive(Default)]
    IndexCoverageCounts {
        eligible_sources: u64,
        unavailable_sources: u64,
        not_indexable_sources: u64,
        not_indexed_sources: u64,
        partially_indexed_sources: u64,
        fully_indexed_sources: u64,
        coverage_unverified_sources: u64,
        done_segments: u64,
        pending_segments: u64,
        failed_segments: u64,
        stale_segments: u64
    }
);
record!(IndexUnverifiedSource {
    source_id: String,
    reason: IndexUnverifiedReason
});
record!(IndexSpaceStatus { space_id: String, connection: String, model: String, dimension: usize, requested_dimensions: Option<usize>, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Absent when the request set `inventory` to false.")] segments: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] #[schemars(description = "Absent when the request set `inventory` to false.")] vector_payload_bytes: Option<u64>, state: String, selected: bool, #[serde(default, skip_serializing_if = "Option::is_none")] int8_scale: Option<f64>, #[serde(default, skip_serializing_if = "Option::is_none")] retained_remove_with: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] partial: Option<bool> });
record!(IndexShrinkStatus { requeue_agreed: bool, source_space: String, target_space: Option<String>, phase: String, source_segments: u64, target_segments: u64, started_at: String, error: Option<Value> });
record!(IndexProbeObservation { connection: String, model: String, requested_dimensions: Option<usize>, dimension: Option<usize>, checked_at: String, success: bool, error: Option<Value> });
