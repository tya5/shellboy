//! Terminal byte decoding and capability reply filtering.
#[path = "ui/capability_probe.rs"]
mod capability_probe;
#[path = "ui/terminal_input/parse.rs"]
mod parse;
pub use capability_probe::Capability;
use capability_probe::{Kind, Reply, ReplyFilter};
use crossterm::event::{Event, KeyboardEnhancementFlags};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
enum InternalEvent {
    Event(Event),
    CursorPosition(u16, u16),
    KeyboardEnhancementFlags(KeyboardEnhancementFlags),
    PrimaryDeviceAttributes,
}

pub struct Decoder {
    filter: ReplyFilter,
    bytes: Vec<u8>,
    events: VecDeque<Event>,
    pub width: Capability<u8>,
    pub keyboard: Capability<bool>,
    pub attributes: Capability<bool>,
    cursor: Vec<u16>,
}
impl Default for Decoder {
    fn default() -> Self {
        Self {
            filter: ReplyFilter::default(),
            bytes: Vec::new(),
            events: VecDeque::new(),
            width: Capability::Unmeasured,
            keyboard: Capability::Unmeasured,
            attributes: Capability::Unmeasured,
            cursor: Vec::with_capacity(2),
        }
    }
}
impl Decoder {
    pub fn queries(&mut self, measure_width: bool) -> &'static [u8] {
        self.filter.expect(Kind::Keyboard);
        self.filter.expect(Kind::DeviceAttributes);
        if measure_width {
            self.filter.expect(Kind::Cursor);
            self.filter.expect(Kind::Cursor);
            // Match CPR on row 11, away from the row-1 modified F3 sequence.
            b"\x1b[?u\x1b[c\x1b7\x1b[11;1H\xc2\xb7\x1b[6n\xc2\xb7\x1b[6n\x1b[2K\x1b8"
        } else {
            b"\x1b[?u\x1b[c"
        }
    }
    fn reply(&mut self, reply: Reply) {
        match reply.kind {
            Kind::Keyboard => self.keyboard = Capability::Measured(true),
            Kind::DeviceAttributes => self.attributes = Capability::Measured(true),
            Kind::Cursor => {
                self.cursor.push(reply.values[1]);
                if self.cursor.len() == 2 {
                    self.width = match self.cursor.as_slice() {
                        [2, 3] => Capability::Measured(1),
                        [3, 5] => Capability::Measured(2),
                        _ => Capability::Unmeasured,
                    };
                }
            }
        }
    }
    pub fn pop_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut input = Vec::with_capacity(bytes.len());
        let mut replies = Vec::new();
        self.filter.feed(bytes, &mut input, &mut replies);
        for reply in replies {
            self.reply(reply);
        }
        self.decode(&input);
    }
    fn decode(&mut self, input: &[u8]) {
        for byte in input {
            // A new Escape cannot extend a lone Escape into one key: preserve
            // both presses. CSI, Alt and paste buffers remain parser-owned.
            if *byte == 0x1b && self.bytes == b"\x1b" {
                self.events
                    .push_back(Event::Key(crossterm::event::KeyCode::Esc.into()));
                self.bytes.clear();
            }
            self.bytes.push(*byte);
            match parse::parse_event(&self.bytes, true) {
                Ok(Some(InternalEvent::Event(event))) => {
                    self.events.push_back(event);
                    self.bytes.clear();
                }
                Ok(Some(_)) | Err(_) => self.bytes.clear(),
                Ok(None) => {}
            }
        }
    }
    pub fn finish_escape(&mut self) {
        // Only a lone Escape is ambiguous with a key. Never time out a partial
        // capability reply and expose its tail as user input.
        let mut input = Vec::new();
        if self.filter.lone_escape() {
            self.filter.flush_input(&mut input);
            self.decode(&input);
        }
        if self.bytes == b"\x1b" {
            self.events
                .push_back(Event::Key(crossterm::event::KeyCode::Esc.into()));
            self.bytes.clear();
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn typed(decoder: &mut Decoder) -> String {
        decoder
            .events
            .drain(..)
            .map(|event| match event {
                Event::Key(KeyEvent {
                    code: KeyCode::Char(c),
                    ..
                }) => c,
                other => panic!("unexpected input: {other:?}"),
            })
            .collect()
    }
    #[test]
    fn consecutive_escapes_survive_every_read_and_idle_boundary() {
        for queries in [None, Some(false), Some(true)] {
            for count in [2, 3] {
                let bytes = vec![0x1b; count];
                for boundaries in 0..(1 << (count - 1)) {
                    for idle_boundaries in 0..(1 << (count - 1)) {
                        let mut decoder = Decoder::default();
                        if let Some(width) = queries {
                            decoder.queries(width);
                        }
                        let mut start = 0;
                        for end in 1..=count {
                            if end == count || boundaries & (1 << (end - 1)) != 0 {
                                decoder.feed(&bytes[start..end]);
                                start = end;
                                if end < count && idle_boundaries & (1 << (end - 1)) != 0 {
                                    decoder.finish_escape();
                                }
                            }
                        }
                        decoder.finish_escape();
                        assert_eq!(
                            decoder.events.drain(..).collect::<Vec<_>>(),
                            vec![Event::Key(KeyCode::Esc.into()); count],
                            "queries={queries:?}, count={count}, reads={boundaries}, idle={idle_boundaries}"
                        );
                        assert!(decoder.bytes.is_empty());
                        assert!(!decoder.filter.lone_escape());
                        decoder.feed(b"x");
                        assert_eq!(typed(&mut decoder), "x");
                        if queries.is_some() {
                            decoder.feed(b"\x1b[?1");
                            decoder.finish_escape();
                            assert!(decoder.events.is_empty());
                            decoder.feed(b"u");
                            assert!(decoder.events.is_empty());
                            assert_eq!(decoder.keyboard, Capability::Measured(true));
                        } else {
                            decoder.feed(b"\x1b[?1u");
                            assert_eq!(decoder.keyboard, Capability::Unmeasured);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn consecutive_escapes_inside_paste_remain_paste() {
        let bytes = b"\x1b[200~a\x1b\x1b\x1b[b\x1b[201~";
        for queries in [None, Some(false), Some(true)] {
            for chunk in 1..=bytes.len() {
                let mut decoder = Decoder::default();
                if let Some(width) = queries {
                    decoder.queries(width);
                }
                for part in bytes.chunks(chunk) {
                    decoder.feed(part);
                }
                decoder.finish_escape();
                assert_eq!(
                    decoder.events.drain(..).collect::<Vec<_>>(),
                    [Event::Paste("a\x1b\x1b\x1b[b".into())]
                );
                assert!(decoder.bytes.is_empty());
                // Once the opener is recognized, idle inside paste cannot turn
                // its Escape bytes into standalone keys either.
                decoder.feed(b"\x1b[200~");
                for part in b"a\x1b\x1b\x1b[b\x1b[201~".chunks(chunk) {
                    decoder.feed(part);
                    decoder.finish_escape();
                }
                assert_eq!(
                    decoder.events.drain(..).collect::<Vec<_>>(),
                    [Event::Paste("a\x1b\x1b\x1b[b".into())]
                );
            }
        }
    }

    #[test]
    fn silent_queries_leave_capabilities_unknown_and_typing_available() {
        let mut decoder = Decoder::default();
        assert!(!decoder.queries(true).is_empty());
        decoder.feed(b"hello");
        assert_eq!(typed(&mut decoder), "hello");
        assert_eq!(decoder.width, Capability::Unmeasured);
        assert_eq!(decoder.keyboard, Capability::Unmeasured);
        assert_eq!(decoder.attributes, Capability::Unmeasured);
    }
    #[test]
    fn keyboard_flags_never_wait_for_device_attributes() {
        let mut decoder = Decoder::default();
        decoder.queries(true);
        for fragment in b"a\x1b[?1ub\x1b[11;2Rc\x1b[11;3Rd".chunks(1) {
            decoder.feed(fragment);
        }
        assert_eq!(typed(&mut decoder), "abcd");
        assert_eq!(decoder.width, Capability::Measured(1));
        assert_eq!(decoder.keyboard, Capability::Measured(true));
        assert_eq!(decoder.attributes, Capability::Unmeasured);
        decoder.feed(b"later\x1b[?1;2c");
        assert_eq!(typed(&mut decoder), "later");
        assert_eq!(decoder.attributes, Capability::Measured(true));
    }
    #[test]
    fn paste_uses_existing_lossy_utf8_and_never_consumes_query_replies() {
        let mut decoder = Decoder::default();
        decoder.queries(true);
        for fragment in b"\x1b[200~\xff\x1b[?1u\x1b[11;2R\x1b[201~".chunks(2) {
            decoder.feed(fragment);
        }
        assert_eq!(
            decoder.events.pop_front(),
            Some(Event::Paste("\u{fffd}\x1b[?1u\x1b[11;2R".into()))
        );
        assert_eq!(decoder.keyboard, Capability::Unmeasured);
        assert_eq!(decoder.width, Capability::Unmeasured);
    }
    #[test]
    fn partial_reply_survives_idle_without_releasing_its_tail_as_keys() {
        let mut decoder = Decoder::default();
        decoder.queries(true);
        decoder.feed(b"\x1b[11;");
        decoder.finish_escape();
        assert!(decoder.events.is_empty());
        decoder.feed(b"3R\x1b[11;5Rz");
        assert_eq!(decoder.width, Capability::Measured(2));
        assert_eq!(typed(&mut decoder), "z");
    }
    #[test]
    fn escape_alt_arrows_and_queued_events_are_not_discarded() {
        let mut decoder = Decoder::default();
        decoder.feed(b"\x1b");
        decoder.finish_escape();
        assert_eq!(
            decoder.events.pop_front(),
            Some(Event::Key(KeyCode::Esc.into()))
        );
        decoder.feed(b"\x1bx\x1b[A");
        assert_eq!(
            decoder.events.pop_front(),
            Some(Event::Key(KeyEvent::new(
                KeyCode::Char('x'),
                KeyModifiers::ALT
            )))
        );
        assert_eq!(
            decoder.events.pop_front(),
            Some(Event::Key(KeyCode::Up.into()))
        );
    }
    #[test]
    fn shifted_f3_is_not_a_cursor_report() {
        let mut decoder = Decoder::default();
        decoder.queries(true);
        decoder.feed(b"\x1b[1;2R");
        assert_eq!(
            decoder.events.pop_front(),
            Some(Event::Key(KeyEvent::new(
                KeyCode::F(3),
                KeyModifiers::SHIFT
            )))
        );
        assert_eq!(decoder.width, Capability::Unmeasured);
        decoder.feed(b"\x1b[11;2R\x1b[11;3R");
        assert_eq!(decoder.width, Capability::Measured(1));
    }

    #[test]
    fn inconsistent_measurement_is_not_a_guess() {
        let mut decoder = Decoder::default();
        decoder.queries(true);
        decoder.feed(b"\x1b[11;2R\x1b[11;5R");
        assert_eq!(decoder.width, Capability::Unmeasured);
    }
}
