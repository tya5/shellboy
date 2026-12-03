//! Local operation vocabulary; no source reads or clock-dependent hint formatting.
use crate::{key_vocabulary::Action, text_width::UnicodeWidthStr};
use shellboy_protocol::startup::UiLanguage;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterVerb {
    Display,
    Execute,
    Send,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    Empty,
    EmptyUndo,
    Typing,
    Running,
    History,
    HistoryRequest,
    HistoryNotice,
    HistoryNoticeGroup,
    LiveWork,
    HeldInput,
    Selection,
    Completion,
    Details,
    Fields,
    Original { next: bool },
    OriginalPending,
    CodeChoices,
    CodePending,
    CodeBody,
    Help,
    Popup,
    Management,
    Form(EnterVerb),
    Confirmation,
    Shutdown,
}
impl Context {
    fn actions(self) -> &'static [Action] {
        use Action::*;
        match self {
            Self::Empty => &[Commands, History, Threads],
            Self::EmptyUndo => &[Undo, Commands, History, Threads],
            Self::Typing => &[Send, Newline],
            Self::Running => &[Interrupt, Stop],
            Self::History => &[Copy, Code, Original],
            Self::HistoryRequest => &[Rewind, Copy, Code, Original],
            Self::HistoryNotice => &[FollowNotice, Copy, Original],
            Self::HistoryNoticeGroup => &[Toggle, Copy, Original],
            Self::LiveWork => &[Toggle, Back],
            Self::HeldInput => &[Original, Back],
            Self::Selection => &[SelectionBack, LongCopy],
            Self::Completion => &[Move, Complete, Back],
            Self::Details => &[Original, Copy, Back],
            Self::Fields => &[Original, Copy, Fields],
            Self::Original { next: true } => &[Copy, NextPage, FirstPage],
            Self::Original { next: false } => &[Copy, FirstPage, Back],
            Self::OriginalPending => &[FirstPage, Back],
            Self::CodeChoices => &[Move, Copy, Back],
            Self::CodePending => &[Back],
            Self::CodeBody => &[CopyBody, Back],
            Self::Help => &[Back],
            Self::Popup => &[Move, Choose, Back],
            Self::Management => &[Operations, Back],
            Self::Form(EnterVerb::Display) => &[NextField, Display, Back],
            Self::Form(EnterVerb::Execute) => &[NextField, Execute, Back],
            Self::Form(EnterVerb::Send) => &[NextField, Submit, Back],
            Self::Confirmation | Self::Shutdown => &[],
        }
    }
}

fn detail_footer(context: Context) -> &'static str {
    use std::sync::LazyLock;
    fn build(narrow: bool) -> [String; 5] {
        use Action::*;
        [
            vec![Refresh, Original, Copy, Operations],
            vec![Refresh, Original, Copy, Fields, Operations],
            vec![Copy, NextPage, FirstPage, Original],
            vec![Copy, FirstPage, Original],
            vec![FirstPage, Original],
        ]
        .map(|actions| {
            let (header, separator) = if narrow {
                ("Esc 戻る · ↑↓/PgUp/PgDn 移動", " · ")
            } else {
                ("Esc 戻る | ^v/PgUp/PgDn 移動", " | ")
            };
            format!(
                "{header}\n{}",
                actions
                    .iter()
                    .map(|a| a.label(UiLanguage::Ja, "", &[]))
                    .collect::<Vec<_>>()
                    .join(separator)
            )
        })
    }
    static NARROW: LazyLock<[String; 5]> = LazyLock::new(|| build(true));
    static FALLBACK: LazyLock<[String; 5]> = LazyLock::new(|| build(false));
    let footers = if crate::text_width::glyphs::narrow() {
        &*NARROW
    } else {
        &*FALLBACK
    };
    &footers[match context {
        Context::Fields => 1,
        Context::Original { next: true } => 2,
        Context::Original { next: false } => 3,
        Context::OriginalPending => 4,
        _ => 0,
    }]
}

pub fn detail_footer_for(context: Context, language: UiLanguage) -> &'static str {
    if language == UiLanguage::Ja {
        return detail_footer(context);
    }
    match context {
        Context::Fields => crate::text_width::glyphs::select(
            "Esc Back · ↑↓/PgUp/PgDn Move\nr Refresh · o Original · c Copy · v Fields · a Actions",
            "Esc Back | ^v/PgUp/PgDn Move\nr Refresh | o Original | c Copy | v Fields | a Actions",
        ),
        Context::Original { next: true } => crate::text_width::glyphs::select(
            "Esc Back · ↑↓/PgUp/PgDn Move\nc Copy · n Next page · p First page · o Original",
            "Esc Back | ^v/PgUp/PgDn Move\nc Copy | n Next page | p First page | o Original",
        ),
        Context::Original { next: false } => crate::text_width::glyphs::select(
            "Esc Back · ↑↓/PgUp/PgDn Move\nc Copy · p First page · o Original",
            "Esc Back | ^v/PgUp/PgDn Move\nc Copy | p First page | o Original",
        ),
        Context::OriginalPending => crate::text_width::glyphs::select(
            "Esc Back · ↑↓/PgUp/PgDn Move\np First page · o Original",
            "Esc Back | ^v/PgUp/PgDn Move\np First page | o Original",
        ),
        _ => crate::text_width::glyphs::select(
            "Esc Back · ↑↓/PgUp/PgDn Move\nr Refresh · o Original · c Copy · a Actions",
            "Esc Back | ^v/PgUp/PgDn Move\nr Refresh | o Original | c Copy | a Actions",
        ),
    }
}

#[derive(Default)]
pub struct Cache(RefCell<Option<Entry>>);
struct Entry {
    context: Context,
    width: u16,
    send: String,
    newline: Vec<String>,
    language: UiLanguage,
    variable_width: Option<u8>,
    text: String,
}
impl Cache {
    pub fn text(
        &self,
        context: Context,
        width: u16,
        language: UiLanguage,
        send: &str,
        newline: &[String],
    ) -> std::cell::Ref<'_, str> {
        let mut entry = self.0.borrow_mut();
        if !entry.as_ref().is_some_and(|e| {
            e.context == context
                && e.width == width
                && e.send == send
                && e.newline == newline
                && e.language == language
                && e.variable_width == crate::text_width::terminal_width_observation()
        }) {
            let mut labels = context
                .actions()
                .iter()
                .map(|a| a.label(language, send, newline))
                .collect::<Vec<_>>();
            let text = if matches!(context, Context::Confirmation | Context::Shutdown) {
                String::new()
            } else {
                loop {
                    let text = labels
                        .iter()
                        .map(String::as_str)
                        .chain(["F1"])
                        .collect::<Vec<_>>()
                        .join(crate::text_width::glyphs::separator());
                    if text.width() <= usize::from(width) {
                        break text;
                    }
                    if labels.pop().is_none() {
                        break String::new();
                    }
                }
            };
            *entry = Some(Entry {
                context,
                width,
                send: send.into(),
                newline: newline.to_vec(),
                language,
                variable_width: crate::text_width::terminal_width_observation(),
                text,
            });
        }
        drop(entry);
        std::cell::Ref::map(self.0.borrow(), |e| e.as_ref().unwrap().text.as_str())
    }
}
