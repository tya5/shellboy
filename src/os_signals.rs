//! OS signal reception, independent of terminal UI policy.
use std::io;
#[cfg(windows)]
use tokio::signal::windows;

#[cfg(unix)]
pub(crate) enum Signal {
    Term,
    Hup,
    Interrupt,
}

#[cfg(unix)]
pub(crate) struct OsSignals {
    term: tokio::signal::unix::Signal,
    hup: tokio::signal::unix::Signal,
    interrupt: Option<tokio::signal::unix::Signal>,
}
#[cfg(unix)]
impl OsSignals {
    pub(crate) fn new(interrupt: bool) -> io::Result<Self> {
        Ok(Self {
            term: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?,
            hup: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?,
            interrupt: interrupt
                .then(|| tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()))
                .transpose()?,
        })
    }
    pub(crate) async fn recv(&mut self) -> Signal {
        tokio::select! {
            Some(()) = self.term.recv() => Signal::Term,
            Some(()) = self.hup.recv() => Signal::Hup,
            Some(()) = async {
                match &mut self.interrupt {
                    Some(interrupt) => interrupt.recv().await,
                    None => std::future::pending().await,
                }
            } => Signal::Interrupt,
            else => std::future::pending().await,
        }
    }
}

#[cfg(windows)]
pub(crate) struct OsSignals {
    console_break: windows::CtrlBreak,
    close: windows::CtrlClose,
    logoff: windows::CtrlLogoff,
    shutdown: windows::CtrlShutdown,
}
#[cfg(windows)]
impl OsSignals {
    fn new() -> io::Result<Self> {
        Ok(Self {
            console_break: windows::ctrl_break()?,
            close: windows::ctrl_close()?,
            logoff: windows::ctrl_logoff()?,
            shutdown: windows::ctrl_shutdown()?,
        })
    }
    async fn recv(&mut self) {
        tokio::select! {
            Some(()) = self.console_break.recv() => {},
            Some(()) = self.close.recv() => {},
            Some(()) = self.logoff.recv() => {},
            Some(()) = self.shutdown.recv() => {},
            else => std::future::pending::<()>().await,
        }
    }
}

/// Windows serve retains its Tokio Ctrl+C/Ctrl+Break behavior without the TUI hook.
#[cfg(windows)]
pub(crate) struct ServeSignals {
    common: OsSignals,
    interrupt: windows::CtrlC,
}
#[cfg(windows)]
impl ServeSignals {
    pub(crate) fn new() -> io::Result<Self> {
        Ok(Self {
            common: OsSignals::new()?,
            interrupt: windows::ctrl_c()?,
        })
    }
    pub(crate) async fn recv(&mut self) {
        tokio::select! {
            _ = self.common.recv() => {},
            Some(()) = self.interrupt.recv() => {},
            else => std::future::pending::<()>().await,
        }
    }
}
