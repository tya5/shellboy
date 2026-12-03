//! Bounded current metadata for saved notifications; never reads raw output.
use crate::{
    history_node::UiNode,
    presentation::{
        PresentationField, PresentationKind,
        messages::{Message, Text},
    },
};

pub const PREFIX: &str = "/ui_notice/";

// Named frontend copy keys for #35; never identity or lifecycle evidence.
enum NoticeText {
    SourceUnavailable,
    CallUnavailable,
    CommandUnrecorded,
    BackgroundRequested,
    BackgroundNotRequested,
    BackgroundUnknown,
}
impl NoticeText {
    fn text(self) -> &'static str {
        match self {
            Self::SourceUnavailable => "元の結果を参照できません",
            Self::CallUnavailable => "呼出し情報を参照できません",
            Self::CommandUnrecorded => "コマンド未記録",
            Self::BackgroundRequested => "背景指定あり",
            Self::BackgroundNotRequested => "背景指定なし",
            Self::BackgroundUnknown => "背景指定未記録",
        }
    }
}

use shellboy_protocol::{history_reply::HistoryWindowNotice, tool_description};

fn clean(text: &str) -> String {
    crate::presentation::sanitize_plain(text, 0)
        .0
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn field(key: &str, value: String) -> PresentationField {
    PresentationField {
        key: format!("{PREFIX}{key}"),
        label: key.into(),
        value,
        ..Default::default()
    }
}

pub fn apply(nodes: &mut [UiNode], facts: &[HistoryWindowNotice]) {
    for node in nodes
        .iter_mut()
        .filter(|n| n.presentation.kind == PresentationKind::Event)
    {
        node.presentation
            .fields
            .retain(|f| !f.key.starts_with(PREFIX));
        node.presentation.ui_messages.notice = None;
        node.presentation.ui_messages.source_error = None;
        let Some(fact) = facts.iter().find(|f| f.node_id == node.node_id) else {
            continue;
        };
        let mut fields = Vec::new();
        let caption = {
            if let Some(description) = tool_description::label(fact.description.as_deref()) {
                fields.push(field("description", description));
            }
            if let Some(execution) = &fact.execution_id {
                fields.push(field("execution_id", execution.clone()));
            }
            if fact.source_node_id.is_none() {
                fields.push(field(
                    "source_error",
                    NoticeText::SourceUnavailable.text().into(),
                ));
            }
            if let (Some(group), Some(call), Some(source)) =
                (&fact.group_id, &fact.call_id, &fact.source_node_id)
            {
                fields.push(field("group_id", group.clone()));
                fields.push(field("call_id", call.clone()));
                fields.push(field("source_node", source.clone()));
            }
            if !fact.execution_available || fact.group_id.is_none() {
                NoticeText::CallUnavailable.text().into()
            } else {
                let command = fact
                    .command
                    .as_deref()
                    .map(clean)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| NoticeText::CommandUnrecorded.text().into());
                let background = match fact.background {
                    Some(true) => NoticeText::BackgroundRequested.text(),
                    Some(false) => NoticeText::BackgroundNotRequested.text(),
                    None => NoticeText::BackgroundUnknown.text(),
                };
                crate::text_width::glyphs::formatted!(
                    "{command} · {background}",
                    "{command} | {background}"
                )
            }
        };
        fields.push(field(
            "title",
            crate::text_width::glyphs::formatted!(
                "{} · {caption}",
                "{} | {caption}",
                node.presentation.title
            ),
        ));
        let remaining = crate::presentation::MAX_FIELDS.saturating_sub(fields.len());
        if node.presentation.fields.len() > remaining {
            node.presentation.fields.truncate(remaining);
            node.presentation.metadata_limited = true;
        }
        node.presentation.fields.extend(fields);
        let source_error = fact
            .source_node_id
            .is_none()
            .then_some(Text::NoticeSourceUnavailable);
        let notice = if !fact.execution_available || fact.group_id.is_none() {
            Message::Text(Text::NoticeCallUnavailable)
        } else {
            Message::CommandNotice {
                command: fact.command.as_deref().map(clean).filter(|s| !s.is_empty()),
                background: fact.background,
            }
        };
        node.presentation
            .ui_messages
            .set_notice(notice, source_error);
        node.presentation.bound_metadata();
    }
}
