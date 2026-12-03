//! Project exact saved source metadata onto a bounded History node.
use crate::history_node::UiNode;
use shellboy_protocol::history_reply::HistoryWindowSource;

pub fn apply_reply(node: &mut UiNode, state: Option<&str>, excerpt: Option<&str>) {
    use crate::presentation::ReplyState;
    node.presentation.reply_state = match state {
        Some("pending") => Some(ReplyState::Pending),
        Some("replied") => Some(ReplyState::Replied),
        Some("ignored") => Some(ReplyState::Ignored),
        Some("cancelled") => Some(ReplyState::Cancelled),
        Some("recipient_deleted") => Some(ReplyState::RecipientDeleted),
        _ => None,
    };
    node.presentation.reply_excerpt = excerpt.map(|v| {
        crate::presentation::sanitize_plain(v, 0)
            .0
            .replace(['\n', '\r'], " ")
            .chars()
            .take(512)
            .collect()
    });
    node.presentation.bound_metadata();
}

pub fn apply_pinned(nodes: &mut [UiNode], facts: &[HistoryWindowSource]) {
    for node in nodes {
        let Some(fact) = facts.iter().find(|fact| fact.node_id == node.node_id) else {
            continue;
        };
        node.presentation.created_at.clone_from(&fact.created_at);
        node.presentation.input_source = fact.relationship;
        node.presentation.input_sender_label = fact
            .sender
            .label
            .clone()
            .filter(|label| !label.trim().is_empty());
        apply_reply(
            node,
            fact.reply_state.as_deref(),
            fact.reply_excerpt.as_deref(),
        );
    }
}
