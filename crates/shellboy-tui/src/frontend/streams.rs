//! Display-only tails. Original node text/items and CLI raw reads remain immutable.
use crate::received_projection::seal_node;
use crate::{history_node::UiNode, host::Host};

pub(super) async fn seal_nodes<H: Host>(nodes: &mut [UiNode]) -> Result<(), H::Error> {
    let owned = nodes.iter_mut().map(std::mem::take).collect::<Vec<_>>();
    let sealed = H::projection_work(move || {
        let mut owned = owned;
        for node in &mut owned {
            seal_node(node);
        }
        owned
    })
    .await?;
    for (target, node) in nodes.iter_mut().zip(sealed) {
        *target = node;
    }
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod stamp_tests {
    use super::UiNode;
    use serde_json::json;

    #[test]
    fn display_identity_metadata_changes_projection_stamp_without_changing_source() {
        let mut node = UiNode {
            node_id: "n".into(),
            ..Default::default()
        };
        super::seal_node(&mut node);
        let before = node.presentation.projection_stamp;
        node.presentation.created_at = Some("now".into());
        super::seal_node(&mut node);
        assert_ne!(before, node.presentation.projection_stamp);
        let before = node.presentation.projection_stamp;
        node.presentation.input_sender_label = Some("self-reported".into());
        super::seal_node(&mut node);
        assert_ne!(before, node.presentation.projection_stamp);
    }

    #[test]
    fn a_refresh_that_changes_only_the_note_or_marker_changes_the_render_stamp() {
        let mut node = UiNode {
            node_id: "resp2".into(),
            presentation: crate::presentation::project(
                "assistant_response",
                &json!({"output":[]}),
                "",
                0,
            ),
            ..Default::default()
        };
        super::seal_node(&mut node);
        let plain = node.presentation.projection_stamp;
        assert!(plain.is_some());
        let facts = shellboy_protocol::compaction_marker::MarkerFacts::from_event(
            &json!({"kind":"automatic_reduction","state":"no_target","metrics":{}}),
        )
        .unwrap();
        node.presentation.compaction_note = Some(facts.clone());
        super::seal_node(&mut node);
        let noted = node.presentation.projection_stamp;
        assert_ne!(plain, noted);
        node.presentation.compaction_note = None;
        node.presentation.ui_messages.title = Some(
            crate::presentation::messages::Message::CompactionMarker(facts),
        );
        super::seal_node(&mut node);
        assert_ne!(plain, node.presentation.projection_stamp);
        assert_ne!(noted, node.presentation.projection_stamp);
    }
}
