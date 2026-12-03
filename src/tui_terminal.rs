//! Core diagnostic binding for the TUI terminal session.
use crossterm::event::Event;
use shellboy_tui::{terminal_guard::TerminalGuard, terminal_input};
use std::{io, time::Duration};

/// Production binding for Core capabilities used by the TUI.
pub struct Native {
    _private: (),
}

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
            diagnostics.record_terminal_width(Some(width));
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
        diagnostics.record_terminal_width(self.width_observation());
        self.diagnostics = Some(diagnostics);
    }

    /// Run the interactive UI on the session entered by composition.
    pub fn run(
        &mut self,
        config: &crate::config::Config,
        actions: impl Into<
            shellboy_tui::action_channel::ActionSender<crate::client_operation::ClientOperation>,
        >,
        updates: std::sync::mpsc::Receiver<
            shellboy_tui::ui_update::UiUpdate<
                crate::protocol::ApiError,
                crate::shared::content_filter::ContentFilterFacts,
            >,
        >,
        termination: Option<&dyn shellboy_tui::terminal_session::TerminationPort>,
    ) -> io::Result<shellboy_tui::terminal_session::UiExitReason> {
        shellboy_tui::ui::run_in_session::<Native>(
            &mut self.inner,
            self.diagnostics.as_ref(),
            config,
            actions.into(),
            updates,
            termination,
        )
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
