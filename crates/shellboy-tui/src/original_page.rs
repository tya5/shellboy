use crate::{
    i18n::local,
    presentation::{PresentationField, sanitize_plain},
};
use ratatui::text::Line;
use shellboy_protocol::{
    history_reply::HistoryBody,
    sender::{MessageSender, SenderKind},
    startup::UiLanguage,
};

fn safe(text: &str) -> String {
    sanitize_plain(text, 0).0
}

pub fn original_page_lines_for(body: &HistoryBody, language: UiLanguage) -> Vec<Line<'static>> {
    let sep = crate::text_width::glyphs::separator();
    let mut lines = Vec::new();
    lines.push(Line::from(format!(
        "{}{sep}{}",
        safe(&body.kind),
        safe(&body.node_id)
    )));
    if let Some(sender) = &body.provenance.sender {
        lines.extend(sender_lines_for(sender, language));
    }

    if let Some(reason) = &body.tombstone_reason {
        let reason = safe(reason);
        lines.push(Line::from(match language {
            UiLanguage::Ja => format!("原文回収済み: {reason}"),
            UiLanguage::En => format!("Original reclaimed: {reason}"),
        }));
    }
    lines.extend(
        safe(&body.text)
            .lines()
            .map(|line| Line::from(line.to_owned())),
    );
    let previous = body.previous_node_ids.join(", ");
    let next = body.next_node_ids.join(", ");
    let sources = body.source_node_ids.join(", ");
    let references = match language {
        UiLanguage::Ja => format!("前 {previous} / 後 {next} / 出典 {sources}"),
        UiLanguage::En => format!("Previous {previous} / Next {next} / Sources {sources}"),
    };
    lines.push(Line::from(safe(&references)));
    for line in &mut lines {
        crate::presentation::expand_tabs(line);
    }
    lines
}
pub fn sender_lines_for(sender: &MessageSender, language: UiLanguage) -> Vec<Line<'static>> {
    sender_fields_for(sender, language)
        .into_iter()
        .map(|field| {
            let label = field.label;
            let value = safe(&field.value);
            Line::from(match language {
                UiLanguage::Ja => format!("{label}：{value}"),
                UiLanguage::En => format!("{label}: {value}"),
            })
        })
        .collect()
}
pub fn sender_fields_for(sender: &MessageSender, language: UiLanguage) -> Vec<PresentationField> {
    let kind = match sender.kind {
        SenderKind::Model => "model (verified Origin)",
        SenderKind::ExternalCli => "external_cli",
        SenderKind::Human => "human",
        SenderKind::Unknown => "unknown",
    };
    let mut fields = vec![(
        "sender.kind",
        local!(language, "送り手", "Sender"),
        kind.to_owned(),
    )];
    if sender.kind == SenderKind::Unknown {
        fields.push((
            "sender.evidence",
            local!(language, "送り手の記録", "Sender evidence"),
            local!(
                language,
                "古い記録など、送り手を確認できる記録がありません",
                "No record is available to verify the sender, for example in older history."
            )
            .into(),
        ));
    }
    for (key, value) in [
        ("instance_id", &sender.instance_id),
        ("thread_id", &sender.thread_id),
        ("run_id", &sender.run_id),
        ("turn_id", &sender.turn_id),
        ("execution_id", &sender.execution_id),
    ] {
        if let Some(value) = value {
            fields.push((key, key, value.clone()));
        }
    }
    if let Some(label) = &sender.label {
        fields.push((
            "sender.label",
            local!(language, "名乗り", "Sender label"),
            label.clone(),
        ));
    }
    fields
        .into_iter()
        .map(|(key, label, value)| PresentationField {
            key: if key.starts_with("sender.") {
                key.into()
            } else {
                format!("sender.{key}")
            },
            label: if key.ends_with("_id") {
                match language {
                    UiLanguage::Ja => format!("送り手 {label}"),
                    UiLanguage::En => format!("Sender {label}"),
                }
            } else {
                label.into()
            },
            value,
            display: None,
            value_omitted: false,
            omission: None,
        })
        .collect()
}
