//! Historical failure evidence for a saved resume observation, never a live target.
use crate::{
    history_node::UiNode,
    presentation::{BlockKind, PresentationField},
};

/// Saved failure reason as shown: a sanitized 256-character excerpt plus the
/// F6 value. The window observation carries only the bounded excerpt.
struct Reason {
    excerpt: String,
    truncated: bool,
    detail: String,
}

struct Saved {
    count: u64,
    attempt: String,
    reason: Option<Reason>,
    source: Option<String>,
}

/// Apply the selected window's recovery facts to the nodes they name.
pub fn apply_window(
    nodes: &mut [UiNode],
    recovery: &[shellboy_protocol::history_reply::HistoryWindowRecovery],
    language: shellboy_protocol::startup::UiLanguage,
) {
    for saved in recovery {
        let Some(node) = nodes.iter_mut().find(|node| node.node_id == saved.node_id) else {
            continue;
        };
        let reason = saved.reason.as_ref().map(|reason| Reason {
            excerpt: reason.excerpt.clone(),
            truncated: reason.truncated,
            detail: format!(
                "{}: {}{}",
                reason.kind,
                reason.excerpt,
                if reason.truncated { "…" } else { "" }
            ),
        });
        present(
            &mut node.presentation,
            Saved {
                count: saved.failure_count,
                attempt: saved.latest_attempt_id.clone(),
                reason,
                source: saved.source_node_id.clone(),
            },
            language,
        );
    }
}

fn present(
    presentation: &mut crate::presentation::NodePresentation,
    saved: Saved,
    language: shellboy_protocol::startup::UiLanguage,
) {
    let note = match language {
        shellboy_protocol::startup::UiLanguage::Ja => {
            format!("再開前にこの応答処理で記録したモデル失敗{}件", saved.count)
        }
        shellboy_protocol::startup::UiLanguage::En => {
            format!("{} model failures recorded before resume", saved.count)
        }
    };
    presentation.title = match language {
        shellboy_protocol::startup::UiLanguage::Ja => format!("復旧再開 · {note}"),
        shellboy_protocol::startup::UiLanguage::En => format!("Resume · {note}"),
    };
    if let Some(block) = presentation
        .blocks
        .iter_mut()
        .find(|block| block.kind == BlockKind::Event)
    {
        block.text = saved
            .reason
            .as_ref()
            .map(|reason| {
                let excerpt = &reason.excerpt;
                // Point only at what F6 can open: its source node holds the
                // full saved reason; without one, the excerpt is all we show.
                let suffix = match (reason.truncated, saved.source.is_some()) {
                    (false, _) => "",
                    (true, false) => "…",
                    (true, true) => match language {
                        shellboy_protocol::startup::UiLanguage::Ja => {
                            "… · 全文はF6 詳細の直近の失敗原文"
                        }
                        shellboy_protocol::startup::UiLanguage::En => {
                            "… · Full text: F6 Details, source node for latest failure"
                        }
                    },
                };
                match language {
                    shellboy_protocol::startup::UiLanguage::Ja => {
                        format!("直近の保存理由: {excerpt}{suffix}")
                    }
                    shellboy_protocol::startup::UiLanguage::En => {
                        format!("Most recent saved reason: {excerpt}{suffix}")
                    }
                }
            })
            .unwrap_or_else(|| match language {
                shellboy_protocol::startup::UiLanguage::Ja => {
                    "直近の理由は保存記録で確認してください".into()
                }
                shellboy_protocol::startup::UiLanguage::En => {
                    "See the saved record for the most recent reason".into()
                }
            });
        block.source_exact = false;
    }
    // These explicitly named projection fields are DB references, not JSON
    // pointers into the immutable event's raw body. Copy preserves full values.
    let mut field = |key: &str, label: &str, value: String| {
        presentation.fields.push(PresentationField {
            value_omitted: false,
            omission: None,
            key: format!("/saved_model_failures/{key}"),
            label: label.into(),
            value,
            display: None,
        })
    };
    let (count_label, attempt_label, reason_label, source_label) = match language {
        shellboy_protocol::startup::UiLanguage::Ja => (
            "再開前の保存済みモデル失敗",
            "直近の失敗のAttempt ID",
            "直近の保存理由",
            "直近の失敗原文",
        ),
        shellboy_protocol::startup::UiLanguage::En => (
            "Saved model failures before resume",
            "Latest failed attempt ID",
            "Latest saved reason",
            "Source node for latest failure",
        ),
    };
    field("count", count_label, saved.count.to_string());
    field("attempt_id", attempt_label, saved.attempt);
    if let Some(reason) = saved.reason {
        field("error/message", reason_label, reason.detail);
    }
    if let Some(source) = saved.source {
        field("source_node_id", source_label, source);
    }
    presentation.bound_metadata();
}
