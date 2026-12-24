//! The last stderr bytes of an agent handler, kept for the failure of the Turn
//! its exit ends (#733). One task per handler, one `watch` holding the result;
//! nothing here is persisted except what the Turn's failure details copy.
use crate::shell::{OutputStream, ShellEvent};
use tokio::sync::{mpsc, watch};

/// The most stderr bytes kept per handler. Older bytes are dropped.
pub(super) const TAIL_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StderrTail {
    pub(super) text: String,
    /// Older output was dropped to stay inside [`TAIL_BYTES`].
    pub(super) truncated: bool,
}

pub(super) type TailReceiver = watch::Receiver<Option<StderrTail>>;

/// Drains the handler's output events (stdout is dropped). The tail is
/// published once the events end, which happens after the handler's completion
/// because the pipe readers are finished or aborted before it is published, so a
/// reader that has seen the completion and then awaits the tail misses no chunk.
pub(super) fn collect(mut events: mpsc::Receiver<ShellEvent>) -> TailReceiver {
    let (publish, tail) = watch::channel(None);
    tokio::spawn(async move {
        let mut ring = Ring::default();
        while let Some(event) = events.recv().await {
            if let ShellEvent::Output(chunk) = event
                && chunk.stream == OutputStream::Stderr
            {
                ring.push(&chunk.bytes);
            }
        }
        publish.send_replace(Some(ring.finish()));
    });
    tail
}

/// The finished tail, or `None` when the collecting task ended without one.
pub(super) async fn finished(tail: &mut TailReceiver) -> Option<StderrTail> {
    tail.wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|tail| tail.clone())
}

#[derive(Default)]
struct Ring {
    bytes: Vec<u8>,
    dropped: bool,
}

impl Ring {
    fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);
        if self.bytes.len() > TAIL_BYTES {
            let excess = self.bytes.len() - TAIL_BYTES;
            self.bytes.drain(..excess);
            self.dropped = true;
        }
    }

    fn finish(self) -> StderrTail {
        let mut bytes = self.bytes.as_slice();
        if self.dropped {
            // The cut may land inside a UTF-8 sequence.
            while bytes.first().is_some_and(|byte| byte & 0xC0 == 0x80) {
                bytes = &bytes[1..];
            }
        }
        let text = String::from_utf8_lossy(bytes);
        let mut text = text.trim_end();
        if self.dropped
            && let Some((_, rest)) = text.split_once('\n')
        {
            // Keep whole lines when the cut fell inside one.
            text = rest;
        }
        StderrTail {
            text: text.to_owned(),
            truncated: self.dropped,
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    fn tail_of(chunks: &[&[u8]]) -> StderrTail {
        let mut ring = Ring::default();
        for chunk in chunks {
            ring.push(chunk);
        }
        ring.finish()
    }

    #[test]
    fn short_output_is_kept_whole_without_the_trailing_newline() {
        let tail = tail_of(&[b"first\n", b"second\n"]);
        assert_eq!(tail.text, "first\nsecond");
        assert!(!tail.truncated);
    }

    #[test]
    fn no_output_is_an_empty_tail() {
        let tail = tail_of(&[]);
        assert_eq!(tail.text, "");
        assert!(!tail.truncated);
    }

    #[test]
    fn output_over_the_bound_keeps_only_whole_trailing_lines() {
        let old = "old line\n".repeat(2000);
        let tail = tail_of(&[old.as_bytes(), b"the last line\n"]);
        assert!(tail.truncated);
        assert!(tail.text.len() < TAIL_BYTES);
        assert!(tail.text.ends_with("old line\nthe last line"));
        assert!(
            tail.text
                .lines()
                .all(|line| line == "old line" || line == "the last line")
        );
    }

    #[test]
    fn a_single_line_over_the_bound_keeps_its_end() {
        let long = "x".repeat(3 * TAIL_BYTES);
        let tail = tail_of(&[long.as_bytes(), b"END"]);
        assert!(tail.truncated);
        assert_eq!(tail.text.len(), TAIL_BYTES);
        assert!(tail.text.ends_with("xxxEND"));
    }

    #[test]
    fn a_cut_inside_a_multibyte_character_leaves_no_replacement_character() {
        let long = "€".repeat(TAIL_BYTES);
        let tail = tail_of(&[long.as_bytes()]);
        assert!(tail.truncated);
        assert!(!tail.text.contains('\u{FFFD}'));
        assert!(tail.text.chars().all(|c| c == '€'));
    }
}
