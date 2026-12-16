//! Bounded selected-owner tool preview reads and display-only tail normalization.
use crate::{host::Host, selected_history::Owner};
use shellboy_protocol::{
    Command,
    command_args::{HistoryWindowArgs, ShellReadArgs},
    shell_reply::{OutputStream, ShellOutput},
    startup::UiLanguage,
    states::ErrorCode,
};

pub struct Source<'a> {
    pub thread: &'a str,
    pub node: &'a str,
    pub group: Option<&'a str>,
    pub call: &'a str,
}

pub async fn load<H: Host>(
    owner: Owner<'_, H>,
    source: Source<'_>,
    limit: usize,
) -> Result<PreviewPage, H::Error> {
    let window = owner
        .window(HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            thread_id: source.thread.to_owned(),
            include_observation: true,
            observe_node_ids: vec![source.node.to_owned()],
            items: false,
            ordinal: None,
            node_id: None,
            expect_node_id: None,
            before: 0,
            after: 0,
            excerpt_chars: 0,
        })
        .await?;
    let observation = window
        .observation
        .ok_or_else(|| H::error(ErrorCode::IoFailed, "Missing selected observation"))?;
    let unavailable = || {
        H::error(
            ErrorCode::TargetUnavailable,
            "Saved tool output is unavailable",
        )
    };
    let mut matches = observation.tools.calls.iter().filter(|call| {
        call.node_id == source.node
            && call.call_id == source.call
            && source.group.is_none_or(|group| group == call.group_id)
    });
    let call = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or_else(unavailable)?;
    let execution = call.execution_id.as_deref().ok_or_else(unavailable)?;
    let output: ShellOutput = owner
        .call(Command::ShellRead(ShellReadArgs {
            execution_id: execution.to_owned(),
            expected_owner: Some(call.shell_owner.clone().ok_or_else(unavailable)?),
            tail: true,
            segments: true,
            cursor: None,
            encoding: None,
            limit_bytes: limit as u32,
        }))
        .await?;
    let terminal = matches!(
        call.shell_state.as_deref(),
        Some("exited" | "failed" | "stopped")
    );
    from_native_tail::<H>(execution, output, limit, terminal)
}

pub struct PreviewPage {
    pub stdout: String,
    pub stderr: String,
    pub skipped: bool,
    pub decode_uncertain: bool,
    pub decode_errors: bool,
    pub terminal: bool,
    pub output_complete: bool,
}

/// Preview-only terminal current-line overwrite. The input has already been
/// byte-bounded; no terminal execution or unbounded scrollback is involved.
fn normalize(text: &str, budget: usize) -> String {
    let mut out = String::new();
    let mut line = Vec::new();
    let mut column = 0;
    // Strip terminal control sequences per CR-delimited segment so invisible
    // ANSI bytes cannot consume display columns during overwrite handling.
    for (part, raw) in text.split('\r').enumerate() {
        if part != 0 {
            column = 0;
        }
        let (safe, _) = shellboy_protocol::plain_text::sanitize_plain(raw, 0);
        for ch in safe.chars() {
            match ch {
                '\n' => {
                    out.extend(line.drain(..));
                    out.push('\n');
                    column = 0;
                }
                '\u{00ad}'
                | '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}' => {}
                _ => {
                    if column < line.len() {
                        line[column] = ch;
                    } else {
                        line.push(ch);
                    }
                    column += 1;
                }
            }
        }
    }
    out.extend(line);
    let (mut text, _) = shellboy_protocol::plain_text::sanitize_plain(&out, 0);
    if text.len() > budget {
        let start = text.ceil_char_boundary(text.len() - budget);
        text.drain(..start);
    }
    text
}

pub fn normalize_page(page: &mut PreviewPage, budget: usize) {
    // Reserve stderr first, with all decoded text sharing one total allowance.
    page.stderr = normalize(&page.stderr, budget);
    page.stdout = normalize(&page.stdout, budget.saturating_sub(page.stderr.len()));
}

fn from_native_tail<H: Host>(
    execution: &str,
    output: ShellOutput,
    limit: usize,
    terminal: bool,
) -> Result<PreviewPage, H::Error> {
    let invalid = || H::error(ErrorCode::IoFailed, "Invalid shell tail response");
    if output.execution_id != execution || output.raw_bytes > limit as u64 {
        return Err(invalid());
    }
    let mut page = PreviewPage {
        stdout: String::new(),
        stderr: String::new(),
        skipped: output.tail_skipped,
        decode_uncertain: output.decode_uncertain,
        decode_errors: output.decode_errors,
        terminal,
        output_complete: output.output_complete,
    };
    let mut end = 0;
    for segment in output.segments {
        let start = segment.start_byte as usize;
        if start != end {
            return Err(invalid());
        }
        end = segment.end_byte as usize;
        let text = output.text.get(start..end).ok_or_else(invalid)?;
        match segment.stream {
            OutputStream::Stdout => page.stdout.push_str(text),
            OutputStream::Stderr => page.stderr.push_str(text),
        }
    }
    if end != output.text.len() {
        return Err(invalid());
    }
    normalize_page(&mut page, limit);
    Ok(page)
}

#[derive(Clone, Debug)]
pub struct LiveOutputPreview {
    pub stdout: String,
    pub stderr: String,
    pub decode_uncertain: bool,
    pub skipped: bool,
    pub complete: bool,
}

pub(crate) async fn live_output<H: Host>(
    owner: &Owner<'_, H>,
    thread: &str,
    execution: &str,
) -> Result<LiveOutputPreview, String>
where
    H::Error: std::fmt::Display,
{
    use shellboy_protocol::{
        command_args::ShellReadOwner, execution::ExecutionTarget, shell_reply::ShellDetails,
        states::ShellState,
    };
    const LIMIT: usize = 4096;
    let shell: ShellDetails = owner
        .call(Command::ShellGet(ExecutionTarget {
            execution_id: execution.to_owned(),
        }))
        .await
        .map_err(|error| error.to_string())?;
    let run_id = shell
        .run_id
        .filter(|_| shell.execution_id == *execution && shell.thread_id.as_deref() == Some(thread))
        .ok_or_else(|| {
            "Live output preview is unavailable for the selected execution".to_owned()
        })?;
    let output: ShellOutput = owner
        .call(Command::ShellRead(ShellReadArgs {
            execution_id: execution.to_owned(),
            expected_owner: Some(ShellReadOwner {
                thread_id: thread.to_owned(),
                run_id,
            }),
            tail: true,
            segments: true,
            cursor: None,
            encoding: None,
            limit_bytes: LIMIT as u32,
        }))
        .await
        .map_err(|error| error.to_string())?;
    let terminal = matches!(
        shell.state,
        ShellState::Exited | ShellState::Failed | ShellState::Stopped
    );
    let page = from_native_tail::<H>(execution, output, LIMIT, terminal)
        .map_err(|error| error.to_string())?;
    Ok(LiveOutputPreview {
        stdout: page.stdout,
        stderr: page.stderr,
        decode_uncertain: page.decode_uncertain || page.decode_errors,
        skipped: page.skipped,
        complete: page.terminal && page.output_complete,
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn carriage_return_preview_keeps_current_line_and_removes_invisible_controls() {
        assert_eq!(
            normalize("10%\r20%\r100%\nnext\rLAST\u{202e}", 2048),
            "100%\nLAST"
        );
        assert_eq!(normalize("prefix😀tail", 5), "tail");
        assert_eq!(
            normalize("\u{1b}[31m10%\r\u{1b}[32m20%\u{1b}[0m", 2048),
            "20%"
        );
        assert_eq!(normalize("long\nsecond", 0), "");
    }
}

// Called only inside the existing bounded presentation worker. Chrono Local
// may consult OS timezone files, including on a cache refresh.

pub fn tool_preview(page: PreviewPage, language: UiLanguage) -> crate::history_items::Preview {
    tool_preview_at(page, chrono::Utc::now(), language)
}

fn tool_preview_at(
    page: PreviewPage,
    observed_at: chrono::DateTime<chrono::Utc>,
    language: UiLanguage,
) -> crate::history_items::Preview {
    use crate::presentation::{BlockKind, OutputStream, PresentationBlock};
    let mut notices = Vec::new();
    if page.skipped {
        notices.push(crate::i18n::local!(
            language,
            "前方を省略した末尾抜粋です。全文は原文から取得できます",
            "Tail excerpt; earlier output is omitted. Read the original for full text."
        ));
    }
    if page.decode_uncertain {
        notices.push(crate::i18n::local!(
            language,
            "末尾からの文字変換は不確実です。原文を参照してください",
            "Tail decoding is uncertain. Consult the original."
        ));
    }
    if page.decode_errors {
        notices.push(crate::i18n::local!(
            language,
            "文字変換エラーがあります",
            "Decoding errors are present."
        ));
    }
    if !page.output_complete {
        notices.push(if page.terminal {
            crate::i18n::local!(
                language,
                "未回収の出力があります",
                "Some output is uncollected."
            )
        } else {
            crate::i18n::local!(
                language,
                "実行中の出力スナップショットです",
                "Output snapshot of a running process."
            )
        });
    }
    let blocks = [
        (page.stdout, OutputStream::Stdout),
        (page.stderr, OutputStream::Stderr),
    ]
    .into_iter()
    .filter(|(text, _)| !text.is_empty())
    .map(|(text, stream)| PresentationBlock {
        kind: BlockKind::ToolResult,
        stream: Some(stream),
        text,
        // Display tails cannot claim canonical node character offsets.
        source_exact: false,
        ..Default::default()
    })
    .collect();
    crate::history_items::Preview {
        blocks,
        refresh_error: None,
        // Store the observation label once in the existing budgeted payload.
        // Paint/cache hits must not advance a snapshot's apparent read time.
        notice: Some(crate::ui_diagnostics::preview_notice(
            language,
            observed_at,
            &notices,
        )),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tool_preview_tests {
    use super::*;
    use crate::presentation::OutputStream;

    #[test]
    fn complete_preview_still_identifies_observation_time_and_refresh() {
        let preview = tool_preview_at(
            PreviewPage {
                stdout: "complete".into(),
                stderr: String::new(),
                skipped: false,
                decode_uncertain: false,
                decode_errors: false,
                terminal: true,
                output_complete: true,
            },
            chrono::DateTime::parse_from_rfc3339("2026-10-30T04:05:06Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
            UiLanguage::Ja,
        );
        assert_eq!(
            preview.notice.as_deref(),
            Some("取得 2026-10-30 04:05:06 UTC | 閉じて開くと再取得")
        );
    }

    #[test]
    fn inline_tail_keeps_streams_distinct_and_discloses_only_known_limits() {
        let page = PreviewPage {
            stdout: "last stdout".into(),
            stderr: "last stderr".into(),
            skipped: true,
            decode_uncertain: true,
            decode_errors: false,
            terminal: true,
            output_complete: false,
        };
        let observed_at = chrono::DateTime::parse_from_rfc3339("2026-10-30T04:05:06Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let preview = tool_preview_at(page, observed_at, UiLanguage::Ja);
        assert_eq!(preview.blocks.len(), 2);
        assert_eq!(preview.blocks[0].stream, Some(OutputStream::Stdout));
        assert_eq!(preview.blocks[1].stream, Some(OutputStream::Stderr));
        assert_eq!(preview.blocks[0].text, "last stdout");
        assert!(
            preview
                .blocks
                .iter()
                .all(|block| !block.source_exact && block.markdown.is_empty())
        );
        let notice = preview.notice.unwrap();
        assert!(notice.contains("取得 2026-10-30 04:05:06 UTC"));
        assert!(notice.contains("閉じて開くと再取得"));
        assert!(
            notice.contains("末尾抜粋") && notice.contains("不確実") && notice.contains("未回収")
        );
        assert!(!notice.contains("行") && !notice.contains("文字変換エラー"));
    }
}
