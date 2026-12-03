//! Terminal resources shared by startup and the interactive screen.
use crate::{terminal_guard::TerminalGuard, terminal_input, terminal_links, text_width};
use crossterm::{
    event::{DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{self, EnterAlternateScreen},
};
use ratatui::Terminal;
use std::io::{self, Write};

pub struct Session {
    pub terminal: Terminal<terminal_links::HyperlinkBackend<io::Stdout>>,
    pub link_snapshot: std::rc::Rc<std::cell::RefCell<terminal_links::LinkSnapshot>>,
    pub _guard: TerminalGuard,
    pub capabilities: terminal_input::SessionInput,
}

impl Session {
    pub fn enter(support_override: Option<bool>, width: Option<u8>) -> io::Result<Self> {
        let guard = TerminalGuard::new(text_width::clear_process_terminal_width);
        terminal::enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableMouseCapture
        )?;
        let supported = support_override.unwrap_or(false);
        let keyboard_enhancement_enabled = if supported {
            match guard.push_keyboard_enhancement() {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::Unsupported => false,
                Err(error) => return Err(error),
            }
        } else {
            false
        };
        let link_snapshot = std::rc::Rc::new(std::cell::RefCell::new(
            terminal_links::LinkSnapshot::default(),
        ));
        let terminal = Terminal::new(terminal_links::HyperlinkBackend::new(
            io::stdout(),
            std::rc::Rc::clone(&link_snapshot),
        ))?;
        let capabilities = terminal_input::SessionInput::new(width, keyboard_enhancement_enabled)?;
        text_width::set_process_terminal_width(width);
        Ok(Self {
            terminal,
            link_snapshot,
            _guard: guard,
            capabilities,
        })
    }
}

/// The terminal loop observes shutdown; the host owns OS registration and cleanup.
pub trait TerminationPort {
    fn requested(&self) -> bool;
    fn forced(&self) -> bool;
    fn terminal_lost(&self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiExitReason {
    Normal,
    Forced,
}

pub fn write_requests(
    output: &mut impl Write,
    requests: impl IntoIterator<Item = Vec<u8>>,
) -> io::Result<()> {
    for bytes in requests {
        output.write_all(&bytes)?;
        output.flush()?;
    }
    Ok(())
}

pub fn set_mouse_capture(output: &mut impl Write, enabled: bool) -> io::Result<()> {
    if enabled {
        execute!(output, EnableMouseCapture)
    } else {
        execute!(output, DisableMouseCapture)
    }
}

pub fn output_closed(error: &io::Error) -> bool {
    let closed = error.kind() == io::ErrorKind::BrokenPipe;
    #[cfg(unix)]
    let closed = closed || error.raw_os_error() == Some(libc::EIO);
    closed
}
