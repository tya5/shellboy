//! Core diagnostic binding for the TUI terminal session.
use crossterm::event::Event;
use shellboy_tui::{terminal_guard::TerminalGuard, terminal_input};
use std::{io, time::Duration};

/// Reuse one terminal session across initialization and the normal UI.
pub struct TerminalSession {
    pub(crate) inner: shellboy_tui::terminal_session::Session,
    pub(crate) diagnostics: Option<crate::diagnostics::Diagnostics>,
}
pub(crate) fn poll_session_input(
    capabilities: &mut terminal_input::SessionInput,
    guard: &TerminalGuard,
    diagnostics: Option<&crate::diagnostics::Diagnostics>,
    wait: Duration,
) -> std::io::Result<Option<Event>> {
    capabilities.poll(wait, guard, |width| {
        if let Some(diagnostics) = diagnostics {
            record_terminal_width(diagnostics, Some(width));
        }
    })
}

impl TerminalSession {
    pub(crate) fn poll_input(&mut self, wait: Duration) -> std::io::Result<Option<Event>> {
        poll_session_input(
            &mut self.inner.capabilities,
            &self.inner._guard,
            self.diagnostics.as_ref(),
            wait,
        )
    }

    pub fn set_diagnostics(&mut self, diagnostics: crate::diagnostics::Diagnostics) {
        record_terminal_width(&diagnostics, self.width_observation());
        self.diagnostics = Some(diagnostics);
    }

    pub fn enter() -> io::Result<Self> {
        Self::enter_with_width(None)
    }

    pub fn enter_with_width(width: Option<u8>) -> io::Result<Self> {
        Self::enter_inner(None, width)
    }

    pub fn width_observation(&self) -> Option<u8> {
        self.inner.capabilities.width_observation
    }

    /// Called only for a successful new measurement, never for the cache baseline.
    pub fn on_width_observation(&mut self, observer: impl FnMut(u8) + 'static) {
        self.inner.capabilities.set_observer(Box::new(observer));
    }

    #[cfg(all(test, unix))]
    pub(crate) fn enter_with_keyboard_enhancement(
        support_override: Option<bool>,
    ) -> io::Result<Self> {
        Self::enter_inner(support_override, None)
    }

    fn enter_inner(support_override: Option<bool>, width: Option<u8>) -> io::Result<Self> {
        Ok(Self {
            inner: shellboy_tui::terminal_session::Session::enter(support_override, width)?,
            diagnostics: None,
        })
    }
}

fn record_terminal_width(diagnostics: &crate::diagnostics::Diagnostics, width: Option<u8>) {
    use crate::diagnostics::{DiagnosticEvent, DiagnosticIds};
    let event = match width {
        Some(1) => DiagnosticEvent::UiTerminalWidthOne,
        Some(2) => DiagnosticEvent::UiTerminalWidthTwo,
        _ => DiagnosticEvent::UiTerminalWidthUnknown,
    };
    diagnostics.record(event, DiagnosticIds::default());
    if width == Some(2) {
        diagnostics.record(
            DiagnosticEvent::UiTerminalWidthMismatch,
            DiagnosticIds::default(),
        );
    }
}
