//! Bounded human-facing received-record list projection.
use super::*;

use shellboy_protocol::{
    Command,
    command_args::HistoryReceivedArgs,
    history_reply::{HistoryReceivedPage, HistoryReceivedRow},
};

pub(super) async fn read<H: Host>(
    owner: &crate::selected_history::Owner<'_, H>,
    language: UiLanguage,
    thread: String,
    cursor: Option<String>,
) -> Result<(String, Vec<crate::presentation::PresentationField>), H::Error> {
    let continued = cursor.is_some();
    let page: HistoryReceivedPage = owner
        .call(Command::HistoryReceived(HistoryReceivedArgs {
            thread_id: thread.clone(),
            cursor,
        }))
        .await?;
    H::projection_work(move || {
        let title = title(
            language,
            page.items.len(),
            continued || page.next_cursor.is_some(),
        );
        let mut fields = Vec::new();
        if continued {
            fields.push(crate::presentation::PresentationField {
                key: "/received/cursor/".into(),
                label: i18n::local!(language, "最初から", "Start over").into(),
                value: thread.clone(),
                ..Default::default()
            });
        }
        for HistoryReceivedRow {
            node_id,
            turn_id,
            at,
            kind,
            state,
            request,
            request_limited,
            excerpt,
            excerpt_limited,
        } in page.items
        {
            let limited_request = request_limited.then(|| {
                i18n::local!(language, "依頼本文は表示上限外", "Request preview omitted").into()
            });
            let limited_excerpt = excerpt_limited.then(|| {
                i18n::local!(language, "応答本文は表示上限外", "Response preview omitted").into()
            });
            fields.push(crate::presentation::PresentationField {
                key: format!("/received/source/{node_id}"),
                label: crate::text_width::glyphs::formatted!(
                    "{} · {} · Turn {}",
                    "{} | {} | Turn {}",
                    crate::presentation::fields::local_time(&at).unwrap_or_else(|| {
                        i18n::local!(language, "時刻不明", "Time unknown").into()
                    }),
                    classification(language, &kind, &state),
                    turn_id.chars().take(8).collect::<String>(),
                ),
                display: Some(display(
                    language,
                    &request.or(limited_request),
                    excerpt.or(limited_excerpt).as_deref(),
                )),
                value: node_id,
                ..Default::default()
            });
        }
        if let Some(token) = page.next_cursor {
            fields.push(crate::presentation::PresentationField {
                key: format!("/received/cursor/{token}"),
                label: i18n::local!(language, "続き", "More").into(),
                value: thread,
                ..Default::default()
            });
        }
        (title, fields)
    })
    .await
}

fn title(language: UiLanguage, count: usize, partial: bool) -> String {
    let separator = crate::text_width::glyphs::separator();
    let plus = if partial { "+" } else { "" };
    match language {
        UiLanguage::Ja => {
            format!("受信記録{separator}{count}{plus}件{separator}Enter 原文 / Esc 閉じる")
        }
        UiLanguage::En => {
            let records = if count == 1 && !partial {
                "record"
            } else {
                "records"
            };
            format!(
                "Received records{separator}{count}{plus} {records}{separator}Enter Original / Esc Close"
            )
        }
    }
}

fn classification(language: UiLanguage, kind: &str, state: &str) -> &'static str {
    if kind == "model_stream_observation" {
        return i18n::local!(language, "差分・最終確定済み", "Delta; finalized");
    }
    match state {
        "recovery_wait" => i18n::local!(language, "復旧待ち", "Awaiting recovery"),
        "completed" => i18n::local!(language, "保存済み・回復後", "Saved; recovered"),
        "stopped" | "failed" => i18n::local!(language, "保存済み・中断", "Saved; interrupted"),
        "preparing" | "running" | "waiting" => {
            i18n::local!(language, "保存済み・処理中", "Saved; in progress")
        }
        _ => i18n::local!(language, "保存済み・状態不明", "Saved; state unknown"),
    }
}

fn display(language: UiLanguage, request: &Option<String>, excerpt: Option<&str>) -> String {
    let single_line = |text: &str| {
        crate::presentation::sanitize_plain(text, 0)
            .0
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let request = request
        .as_deref()
        .map(single_line)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| i18n::local!(language, "依頼本文なし", "No request text").into());
    let excerpt = excerpt.map(single_line).filter(|text| !text.is_empty());
    // The request remains the primary identifier even for paid empty receipts.
    excerpt
        .map_or_else(
            || request.clone(),
            |text| {
                let separator = crate::text_width::glyphs::separator();
                match language {
                    UiLanguage::Ja => format!("{request}{separator}受信: {text}"),
                    UiLanguage::En => format!("{request}{separator}Received: {text}"),
                }
            },
        )
        .chars()
        .take(80)
        .collect()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_and_japanese_labels_keep_user_text_and_plural_counts() {
        for (total, expected) in [
            (0, "0 records"),
            (1, "1 record"),
            (2, "2 records"),
            (35, "35 records"),
        ] {
            assert!(title(UiLanguage::En, total, false).contains(expected));
            assert!(title(UiLanguage::Ja, total, false).contains(&format!("{total}件")));
        }
        for state in [
            "recovery_wait",
            "completed",
            "stopped",
            "failed",
            "preparing",
            "running",
            "waiting",
            "unknown",
        ] {
            assert_ne!(
                classification(UiLanguage::En, "incomplete_response", state),
                classification(UiLanguage::Ja, "incomplete_response", state)
            );
        }
        assert_eq!(
            classification(UiLanguage::En, "model_stream_observation", "completed"),
            "Delta; finalized"
        );
        for (kind, state, expected) in [
            ("incomplete_response", "recovery_wait", "復旧待ち"),
            ("incomplete_response", "completed", "保存済み・回復後"),
            ("incomplete_response", "stopped", "保存済み・中断"),
            ("incomplete_response", "unknown", "保存済み・状態不明"),
            (
                "model_stream_observation",
                "completed",
                "差分・最終確定済み",
            ),
        ] {
            assert_eq!(classification(UiLanguage::Ja, kind, state), expected);
        }
        assert_eq!(display(UiLanguage::Ja, &None, None), "依頼本文なし");
        assert!(
            display(
                UiLanguage::Ja,
                &Some("first request".into()),
                Some("received a")
            )
            .starts_with("first request")
        );
        assert_eq!(display(UiLanguage::En, &None, None), "No request text");
        let shown = display(UiLanguage::En, &Some("依頼".into()), Some("応答"));
        assert!(shown.contains("依頼") && shown.contains("応答") && shown.contains("Received:"));
    }

    #[test]
    fn row_text_strips_terminal_controls_and_collapses_lines() {
        let request = Some("\u{1b}[31m依頼\u{1b}[0m\n\t次行\u{7}".into());
        let shown = display(UiLanguage::Ja, &request, Some("\u{1b}[2J回答\r\n続き"));
        assert_eq!(shown, "依頼 次行 | 受信: 回答 続き");
        assert!(!shown.chars().any(char::is_control));
        assert_eq!(
            display(UiLanguage::Ja, &Some(" \n\t".into()), Some("")),
            "依頼本文なし"
        );
    }
}
