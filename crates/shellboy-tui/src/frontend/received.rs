//! Read-only display of saved failed responses; never a model replay source.
use super::*;
use shellboy_protocol::history_reply::HistoryWindowObservation;
use shellboy_protocol::startup::UiLanguage;
mod list;

pub(super) struct Prepared {
    pub(super) nodes: Vec<(String, UiNode)>,
    pub(super) selection_revision: u64,
    pub(super) root_revision: u64,
}

pub(super) async fn read_native<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    page: &history_reader::Page,
    width: u16,
    language: UiLanguage,
) -> Result<Prepared, H::Error> {
    read_observation(
        owner,
        &page.observation,
        page.info.revision,
        width,
        language,
    )
    .await
}

async fn read_observation<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    observation: &HistoryWindowObservation,
    selection_revision: u64,
    width: u16,
    language: UiLanguage,
) -> Result<Prepared, H::Error> {
    let mut nodes = Vec::new();
    for notice in observation.received.iter().rev() {
        let Some(after) = &notice.after_node_id else {
            continue;
        };
        let mut display = owner
            .display(&notice.node_id, None, HistoryDisplayPosition::Tail)
            .await?;
        if display.kind != notice.kind || display.source_revision != notice.source_revision {
            return Err(H::error(
                ErrorCode::CursorExpired,
                "Received notice changed during read",
            ));
        }
        display.received_recovery_wait = notice.recovery_wait;
        let mut node = display.into_ui_node(notice.node_id.clone(), width, language);
        node.presentation.read_revision = observation.read_sequence;
        nodes.push((after.clone(), node));
    }
    Ok(Prepared {
        nodes,
        selection_revision,
        root_revision: observation.received_root_revision,
    })
}

pub(super) async fn list<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    language: UiLanguage,
    thread: String,
    cursor: Option<String>,
) -> Result<(String, Vec<crate::presentation::PresentationField>), H::Error> {
    list::read(owner, language, thread, cursor).await
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::{EventClass, PresentationKind};
    use crate::received_projection::{ROLE, project};

    #[test]
    fn received_labels_follow_ui_language_without_changing_source_facts() {
        let cases = [
            (
                UiLanguage::Ja,
                "incomplete_response",
                "途中で切れた応答（保存済み・会話には含めない） · /received 一覧",
                "途中で切れた応答（保存済み・会話には含めない） | /received 一覧",
                "保存原文",
                PresentationKind::Interrupted,
                EventClass::Attention,
            ),
            (
                UiLanguage::En,
                "incomplete_response",
                "Interrupted response (saved; not part of the conversation) · /received list",
                "Interrupted response (saved; not part of the conversation) | /received list",
                "Saved source",
                PresentationKind::Interrupted,
                EventClass::Attention,
            ),
            (
                UiLanguage::Ja,
                "model_stream_observation",
                "ストリーム差分 · 最終応答は確定済み · /received 一覧",
                "ストリーム差分 | 最終応答は確定済み | /received 一覧",
                "保存原文",
                PresentationKind::Event,
                EventClass::Change,
            ),
            (
                UiLanguage::En,
                "model_stream_observation",
                "Stream difference · final response confirmed · /received list",
                "Stream difference | final response confirmed | /received list",
                "Saved source",
                PresentationKind::Event,
                EventClass::Change,
            ),
        ];

        for (language, kind, dot_title, bar_title, label, expected_kind, expected_class) in cases {
            let node = project(
                kind,
                UiNode {
                    node_id: "source-node".into(),
                    text: "saved raw response".into(),
                    ..Default::default()
                },
                80,
                false,
                true,
                language,
            );

            assert!(
                node.presentation.title == dot_title || node.presentation.title == bar_title,
                "unexpected title for {language:?}: {}",
                node.presentation.title
            );
            assert_eq!(node.presentation.kind, expected_kind);
            assert_eq!(node.presentation.event_class, expected_class);
            assert_eq!(node.role, ROLE);
            assert_eq!(node.node_id, "source-node");
            assert_eq!(node.text, "saved raw response");
            let source_field = node
                .presentation
                .fields
                .iter()
                .find(|field| field.key == "/source_node_id")
                .expect("received source reference is retained");
            assert_eq!(source_field.label, label);
            assert_eq!(source_field.value, "source-node");
        }
    }
    #[test]
    fn received_response_titles_have_selected_language_copy_without_rewriting_saved_text() {
        for (kind, expected) in [
            (
                "incomplete_response",
                crate::presentation::messages::Text::ReceivedResponse,
            ),
            (
                "model_stream_observation",
                crate::presentation::messages::Text::StreamDifference,
            ),
        ] {
            let node = project(
                kind,
                UiNode {
                    node_id: "saved-response".into(),
                    text: "RAW_RESPONSE".into(),
                    ..Default::default()
                },
                80,
                false,
                true,
                UiLanguage::Ja,
            );
            let message = node.presentation.ui_messages.title.unwrap();
            assert_eq!(
                message,
                crate::presentation::messages::Message::Text(expected)
            );
            let english = message.render(shellboy_protocol::startup::UiLanguage::En);
            assert!(english.is_ascii(), "{english}");
            assert!(english.contains("/received list"));
            assert_eq!(node.text, "RAW_RESPONSE");
        }
    }
}
