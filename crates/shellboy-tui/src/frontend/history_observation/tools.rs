use crate::{
    history_node::UiNode,
    presentation::{BlockKind, ToolReasonKind},
};
use shellboy_protocol::history_reply::HistoryWindowToolCall;

/// Clear current observations but keep the saved group that selects each call.
pub fn reset_observations(nodes: &mut [UiNode]) {
    for tool in nodes
        .iter_mut()
        .flat_map(|node| &mut node.presentation.blocks)
        .filter_map(|block| block.tool.as_mut())
    {
        tool.clear_observation();
        tool.call_node_id = None;
        tool.result_node_id = None;
    }
}

pub fn apply_window(
    nodes: &mut [UiNode],
    facts: &shellboy_protocol::history_reply::HistoryWindowTools,
) {
    crate::notice_projection::apply(nodes, &facts.notices);
    apply_calls(nodes, &facts.calls, &facts.limited_node_ids, true);
    // The saved payload group only selects the exact call; like the former
    // readers, a group is shown only when the owner confirmed that call.
    for node in nodes {
        for tool in node
            .presentation
            .blocks
            .iter_mut()
            .filter_map(|block| block.tool.as_mut())
        {
            if !facts.calls.iter().any(|call| {
                call.node_id == node.node_id
                    && call.call_id == tool.call_id
                    && tool.group_id.as_deref() == Some(call.group_id.as_str())
            }) {
                tool.group_id = None;
            }
        }
    }
}

fn apply_calls(
    nodes: &mut [UiNode],
    calls: &[HistoryWindowToolCall],
    limited_node_ids: &[String],
    require_group_match: bool,
) {
    for source in calls {
        let Some(node) = nodes.iter_mut().find(|node| node.node_id == source.node_id) else {
            continue;
        };
        let spilled = node.presentation.kind == crate::presentation::PresentationKind::Spill;
        for block in &mut node.presentation.blocks {
            let Some(tool) = &mut block.tool else {
                continue;
            };
            if tool.call_id != source.call_id
                || (require_group_match
                    && tool
                        .group_id
                        .as_ref()
                        .is_some_and(|group| group != &source.group_id))
            {
                continue;
            }
            tool.ordinal = Some(source.ordinal);
            tool.group_id = Some(source.group_id.clone());
            tool.call_node_id = source.call_node_id.clone();
            tool.result_node_id = source.result_node_id.clone();
            if spilled {
                // The visible, openable owner is the spill; originals stay
                // reachable through its source references.
                tool.call_node_id = Some(source.node_id.clone());
                tool.result_node_id = Some(source.node_id.clone());
            }
            if let Some(elapsed) = source.elapsed_ms {
                tool.elapsed_ms = Some(elapsed);
            }
            if source.shell_state.is_some() {
                tool.execution_id = source.execution_id.clone();
            }
            if tool.status == "cancelled"
                && tool.reason_kind == ToolReasonKind::PriorCallInterrupted
            {
                match ToolReasonKind::from_saved(source.prior_reason.as_deref().unwrap_or("")) {
                    ToolReasonKind::HumanBackgrounded => {
                        tool.reason = "先行する呼出しを利用者が背景へ移したため未実行".into()
                    }
                    ToolReasonKind::AdditionalInput => {
                        tool.reason = "追加の指示で先行する呼出しが背景へ移ったため未実行".into()
                    }
                    _ => {}
                }
            }
            tool.description =
                shellboy_protocol::tool_description::label(source.description.as_deref());
            if tool.command.is_empty() {
                tool.command =
                    crate::presentation::sanitize_plain(source.command.as_deref().unwrap_or(""), 0)
                        .0;
            }
            tool.current_state = source.shell_state.as_deref().map(|state| match state {
                "running" if source.released => "background_current".into(),
                "running" => "running_current".into(),
                other => other.into(),
            });
            tool.current_exit_code = source.shell_exit_code;
            tool.output_revision = source.output_revision;
            tool.started_at = source.started_at.clone();
            tool.elapsed_observation = source
                .started_at
                .as_deref()
                .and_then(|saved| chrono::DateTime::parse_from_rfc3339(saved).ok())
                .map(|start| {
                    let ms = chrono::Utc::now()
                        .signed_duration_since(start)
                        .num_milliseconds()
                        .max(0) as u64;
                    (
                        std::time::Duration::from_millis(ms),
                        std::time::Instant::now(),
                    )
                });
            tool.background = source.background
                || (source.released && source.shell_state.as_deref() == Some("running"));
            if block.kind == BlockKind::ToolCall {
                // A call has no saved shell-result code. The linked terminal
                // result means "result available"; its current code is separate.
                tool.status = if source.result_state == "exited" {
                    "completed".into()
                } else {
                    source.result_state.clone()
                };
            }
        }
    }
    for node in nodes {
        if limited_node_ids.iter().any(|id| id == &node.node_id) {
            node.presentation.metadata_limited = true;
            node.presentation.details_omitted = true;
        }
        node.presentation.bound_metadata();
    }
}
