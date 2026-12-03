//! Display-only projection and cache witness for saved History nodes.
use crate::{
    history_node::UiNode,
    presentation::{EventClass, PresentationKind},
};
use shellboy_protocol::startup::UiLanguage;

pub const ROLE: &str = "received_response";

fn received_title(language: UiLanguage, observation: bool) -> String {
    match language {
        UiLanguage::Ja => {
            if observation {
                crate::text_width::glyphs::formatted!(
                    "ストリーム差分 · 最終応答は確定済み · /received 一覧",
                    "ストリーム差分 | 最終応答は確定済み | /received 一覧"
                )
            } else {
                crate::text_width::glyphs::formatted!(
                    "途中で切れた応答（保存済み・会話には含めない） · /received 一覧",
                    "途中で切れた応答（保存済み・会話には含めない） | /received 一覧"
                )
            }
        }
        UiLanguage::En => {
            if observation {
                crate::text_width::glyphs::formatted!(
                    "{} · {} · {}",
                    "{} | {} | {}",
                    "Stream difference",
                    "final response confirmed",
                    "/received list"
                )
            } else {
                crate::text_width::glyphs::formatted!(
                    "{} · {}",
                    "{} | {}",
                    "Interrupted response (saved; not part of the conversation)",
                    "/received list"
                )
            }
        }
    }
}

pub fn project(
    kind: &str,
    mut node: UiNode,
    width: u16,
    omitted: bool,
    recovery_wait: bool,
    language: UiLanguage,
) -> UiNode {
    let mut p = crate::presentation::project_stream_window(
        &node.text,
        node.base_char_offset,
        &node.reasoning_ranges,
        width,
    );
    let observation = kind == "model_stream_observation";
    p.kind = if observation || !recovery_wait {
        PresentationKind::Event
    } else {
        PresentationKind::Interrupted
    };
    p.event_class = if observation || !recovery_wait {
        EventClass::Change
    } else {
        EventClass::Attention
    };
    p.title = received_title(language, observation);
    p.ui_messages.title = Some(crate::presentation::messages::Message::Text(
        if observation {
            crate::presentation::messages::Text::StreamDifference
        } else {
            crate::presentation::messages::Text::ReceivedResponse
        },
    ));
    p.provisional_stream = false;
    for block in &mut p.blocks {
        block.source_exact = false;
    }
    p.body_extent_unknown = omitted;
    p.fields.push(crate::presentation::PresentationField {
        key: "/source_node_id".into(),
        label: match language {
            UiLanguage::Ja => "保存原文",
            UiLanguage::En => "Saved source",
        }
        .into(),
        value: node.node_id.clone(),
        ..Default::default()
    });
    node.role = ROLE.into();
    node.presentation = p;
    seal_node(&mut node);
    node
}

/// A display cache witness, not persisted identity or provenance. Streaming
/// serialization hashes borrowed strings without allocating a JSON body copy.
pub fn seal_node(node: &mut UiNode) {
    use sha2::{Digest, Sha256};
    struct Hasher(Sha256);
    impl std::io::Write for Hasher {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    node.presentation.projection_stamp = None;
    let mut hasher = Hasher(Sha256::new());
    if serde_json::to_writer(&mut hasher, &*node).is_err() {
        return;
    }
    if serde_json::to_writer(
        &mut hasher,
        &(
            node.presentation.created_at.as_deref(),
            node.presentation.input_source,
            node.presentation.input_sender_label.as_deref(),
            node.presentation.reply_state,
            node.presentation.reply_excerpt.as_deref(),
            // Display-only compaction facts (#230) and branch markers (#237) are skipped by serde.
            format!(
                "{:?}{:?}{:?}",
                node.presentation.compaction_note,
                node.presentation.ui_messages.title,
                node.presentation.branch_marker
            ),
        ),
    )
    .is_err()
    {
        return;
    }
    for block in &node.presentation.blocks {
        if let Some(tool) = &block.tool
            && serde_json::to_writer(
                &mut hasher,
                &(
                    &tool.group_id,
                    &tool.call_node_id,
                    &tool.result_node_id,
                    tool.output_revision,
                ),
            )
            .is_err()
        {
            return;
        }
    }
    // Rendered lines are derived deterministically from the serialized blocks,
    // but serde intentionally omits them: width/omission are additional inputs.
    for block in &node.presentation.blocks {
        if serde_json::to_writer(
            &mut hasher,
            &block
                .rendered
                .as_ref()
                .map(|rendered| (rendered.width, rendered.omitted)),
        )
        .is_err()
        {
            return;
        }
    }
    if serde_json::to_writer(&mut hasher, &node.presentation.provisional_stream).is_err() {
        return;
    }
    node.presentation.projection_stamp = Some(hasher.0.finalize().into());
}
