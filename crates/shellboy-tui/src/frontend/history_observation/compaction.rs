//! Render selected compaction facts already read by the owner.
use crate::{
    history_node::UiNode,
    presentation::{PresentationKind, messages::Message},
};
use shellboy_protocol::history_reply::HistoryWindowCompaction;

pub fn apply(nodes: &mut [UiNode], markers: &[HistoryWindowCompaction]) {
    for marker in markers {
        let Some(node) = nodes.iter_mut().find(|node| node.node_id == marker.node_id) else {
            continue;
        };
        if node.presentation.kind == PresentationKind::Summary {
            node.presentation.title = crate::presentation::compaction_marker::render(
                &marker.facts,
                shellboy_protocol::startup::UiLanguage::Ja,
            );
            node.presentation.ui_messages.title =
                Some(Message::CompactionMarker(marker.facts.clone()));
        } else if !marker.facts.has_summary {
            node.presentation.compaction_note = Some(marker.facts.clone());
        }
    }
}
