//! Bounded selected-owner tool preview reads and display-only tail normalization.
use crate::{host::Host, selected_history::Owner};
use shellboy_protocol::{
    Command,
    command_args::{HistoryWindowArgs, ShellReadArgs},
    shell_reply::{OutputStream, ShellOutput},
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

pub fn from_native_tail<H: Host>(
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
