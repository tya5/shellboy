//! Apply typed selected History facts without accessing the owner or raw body.
pub mod compaction;
pub mod recovery;
pub mod tools;
pub mod usage;
use crate::history_node::UiNode;
use shellboy_protocol::history_reply::HistoryWindowObservation;

/// Mutable selected-window facts from the same owner transaction as the window.
pub fn apply_observation(
    nodes: &mut [UiNode],
    observation: &HistoryWindowObservation,
    language: shellboy_protocol::startup::UiLanguage,
) {
    tools::apply_window(nodes, &observation.tools);
    recovery::apply_window(nodes, &observation.recovery, language);
    usage::apply_window(nodes, &observation.usage);
    crate::source_projection::apply_pinned(nodes, &observation.pinned_sources);
    compaction::apply(nodes, &observation.compactions);
    for marker in &observation.branches {
        if marker.current < marker.alternatives.len()
            && let Some(node) = nodes
                .iter_mut()
                .find(|node| node.node_id == marker.anchor_node_id)
        {
            node.presentation.branch_marker =
                Some(crate::presentation::branch_marker::BranchMarker::from_facts(marker));
        }
    }
}
