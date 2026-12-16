//! OS termination observation shared by Unix serve and the interactive terminal.
use crate::diagnostics::{Diagnostics, ShutdownBoundary, ShutdownScope, ShutdownStage};
use std::{
    io,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{sync::Notify, task::JoinHandle};
use tokio_util::sync::CancellationToken;

const LOST: u32 = 4;
const EXPLICIT_SEEN: u32 = 8;
const EXPLICIT_FORCE: u32 = 16;
#[cfg(unix)]
const FORCE_SELECTED: u32 = 32;
#[cfg(unix)]
const SERVE_FINISHED: u32 = 64;
#[cfg(windows)]
const GRACE: Duration = Duration::from_secs(4);
#[cfg(not(windows))]
const GRACE: Duration = Duration::from_secs(5);
#[derive(Clone, Copy)]
#[repr(u8)]
enum Source {
    Term = 1,
    Hup = 2,
    ConsoleClose = 3,
    ConsoleLogoff = 4,
    ConsoleShutdown = 5,
    #[cfg(unix)]
    Interrupt = 6,
}
impl Source {
    fn decode(value: u32) -> Option<Self> {
        match value as u8 {
            1 => Some(Self::Term),
            2 => Some(Self::Hup),
            3 => Some(Self::ConsoleClose),
            4 => Some(Self::ConsoleLogoff),
            5 => Some(Self::ConsoleShutdown),
            #[cfg(unix)]
            6 => Some(Self::Interrupt),
            _ => None,
        }
    }
    fn explicit(self) -> bool {
        match self {
            Self::Term => true,
            #[cfg(unix)]
            Self::Interrupt => true,
            _ => false,
        }
    }
    fn stage(self) -> ShutdownStage {
        match self {
            Self::Term => ShutdownStage::SignalTerm,
            Self::Hup => ShutdownStage::SignalHup,
            Self::ConsoleClose => ShutdownStage::ConsoleClose,
            Self::ConsoleLogoff => ShutdownStage::ConsoleLogoff,
            Self::ConsoleShutdown => ShutdownStage::ConsoleShutdown,
            #[cfg(unix)]
            Self::Interrupt => ShutdownStage::SignalInterrupt,
        }
    }
}
#[cfg(all(test, unix))]
struct ServeFixture {
    grace: CancellationToken,
}

struct Shared {
    // low two bits: observed OS signal count (saturates at 2); bit2: terminal
    // lost; bytes1/2: first/second OS source. One atomic snapshot prevents races.
    state: AtomicU32,
    #[cfg(all(test, unix))]
    accepted: OnceLock<tokio::sync::mpsc::UnboundedSender<Source>>,
    #[cfg(all(test, unix))]
    force_decision: OnceLock<fn(bool)>,
    #[cfg(all(test, unix))]
    drive_grace: OnceLock<CancellationToken>,
    forced: AtomicBool,
    logged: AtomicU8,
    notify: Notify,
    #[cfg(unix)]
    stop_requested: CancellationToken,
    done: CancellationToken,
    diagnostics: OnceLock<Diagnostics>,
    shell: OnceLock<crate::shell::ShellSupervisor>,
    #[cfg(all(test, unix))]
    fixture: OnceLock<ServeFixture>,
    grace_ms: AtomicU64,
    started: Instant,
}
impl Shared {
    fn new() -> Self {
        Self {
            state: AtomicU32::new(0),
            #[cfg(all(test, unix))]
            accepted: OnceLock::new(),
            #[cfg(all(test, unix))]
            force_decision: OnceLock::new(),
            #[cfg(all(test, unix))]
            drive_grace: OnceLock::new(),
            forced: AtomicBool::new(false),
            logged: AtomicU8::new(0),
            notify: Notify::new(),
            #[cfg(unix)]
            stop_requested: CancellationToken::new(),
            done: CancellationToken::new(),
            diagnostics: OnceLock::new(),
            shell: OnceLock::new(),
            #[cfg(all(test, unix))]
            fixture: OnceLock::new(),
            grace_ms: AtomicU64::new(GRACE.as_millis() as u64),
            started: Instant::now(),
        }
    }
    fn signal(&self, source: Source) {
        let _previous = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                let count = old & 3;
                let mut next = if count == 0 {
                    (old & !3) | 1 | ((source as u32) << 8)
                } else if count == 1 {
                    (old & !3) | 2 | ((source as u32) << 16)
                } else {
                    old
                };
                // One terminal close can deliver HUP from both the kernel and
                // its parent shell. Only a second explicit stop escalates.
                if source.explicit() {
                    if old & EXPLICIT_SEEN != 0 {
                        next |= EXPLICIT_FORCE;
                    }
                    next |= EXPLICIT_SEEN;
                }
                Some(next)
            });
        #[cfg(all(test, unix))]
        if self.fixture.get().is_some() && _previous.is_ok_and(|old| old & 3 == 0) {
            eprintln!("serve-stop-accepted");
        } else if self.fixture.get().is_some()
            && matches!(source, Source::Hup)
            && _previous.is_ok_and(|old| old & 3 == 1)
        {
            eprintln!("serve-followup-hup-accepted");
        }
        #[cfg(unix)]
        self.stop_requested.cancel();
        #[cfg(all(test, unix))]
        if let Some(accepted) = self.accepted.get() {
            let _ = accepted.send(source);
        }
        self.notify.notify_one();
    }
    fn lost(&self) {
        self.state.fetch_or(LOST, Ordering::AcqRel);
        #[cfg(unix)]
        self.stop_requested.cancel();
        self.notify.notify_one();
    }
    fn requested(&self) -> bool {
        self.state.load(Ordering::Acquire) & 7 != 0
    }
    fn record(&self, bit: u8, stage: ShutdownStage) {
        let Some(diagnostics) = self.diagnostics.get() else {
            return;
        };
        if self.logged.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            diagnostics.record_shutdown(
                ShutdownScope::Signal,
                stage,
                ShutdownBoundary::Begin,
                u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    }
    fn flush(&self) {
        let state = self.state.load(Ordering::Acquire);
        if state & LOST != 0 {
            self.record(1, ShutdownStage::TerminalLost);
        }
        if state & 3 >= 1
            && let Some(source) = Source::decode(state >> 8)
        {
            self.record(2, source.stage());
        }
        if state & 3 >= 2
            && let Some(source) = Source::decode(state >> 16)
        {
            self.record(4, source.stage());
        }
    }
    async fn force(&self, deadline: bool) {
        #[cfg(unix)]
        if self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state & SERVE_FINISHED == 0).then_some(state | FORCE_SELECTED)
            })
            .is_err()
        {
            return;
        }
        #[cfg(all(test, unix))]
        if self.fixture.get().is_some() {
            eprintln!(
                "signal-force-{}",
                if deadline { "deadline" } else { "explicit" }
            );
        }
        #[cfg(all(test, unix))]
        if let Some(decision) = self.force_decision.get() {
            decision(deadline);
        }
        self.flush();
        self.record(
            8,
            if deadline {
                ShutdownStage::SignalDeadline
            } else {
                ShutdownStage::SignalForce
            },
        );
        self.kill_native_groups();
        self.forced.store(true, Ordering::Release);
        self.notify.notify_waiters();
        tokio::select! {biased;_=self.done.cancelled()=>{},_=tokio::time::sleep(Duration::from_millis(100))=>{self.kill_native_groups();std::process::exit(1)}}
    }
    fn kill_native_groups(&self) {
        if let Some(shell) = self.shell.get() {
            shell.force_kill_live();
        }
    }
}
#[cfg(unix)]
use crate::os_signals::OsSignals;
#[cfg(unix)]
impl From<crate::os_signals::Signal> for Source {
    fn from(signal: crate::os_signals::Signal) -> Self {
        match signal {
            crate::os_signals::Signal::Term => Self::Term,
            crate::os_signals::Signal::Hup => Self::Hup,
            crate::os_signals::Signal::Interrupt => Self::Interrupt,
        }
    }
}
#[cfg(not(unix))]
struct OsSignals;
#[cfg(not(unix))]
impl OsSignals {
    fn new() -> io::Result<Self> {
        Ok(Self)
    }
    async fn recv(&mut self) -> Source {
        std::future::pending().await
    }
}
/// One owner invocation; CLI subcommands do not install process signal handlers.
pub struct Termination {
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}
impl Termination {
    pub fn install(runtime: &tokio::runtime::Handle) -> io::Result<Self> {
        Self::install_observer(runtime, false)
    }
    #[cfg(unix)]
    pub(crate) fn install_serve(runtime: &tokio::runtime::Handle) -> io::Result<Self> {
        Self::install_observer(runtime, true)
    }
    fn install_observer(
        runtime: &tokio::runtime::Handle,
        #[cfg_attr(not(unix), allow(unused_variables))] interrupt: bool,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::new());
        let mut os = {
            let _entered = runtime.enter();
            #[cfg(unix)]
            let signals = OsSignals::new(interrupt)?;
            #[cfg(not(unix))]
            let signals = OsSignals::new()?;
            signals
        };
        #[cfg(windows)]
        windows::install(shared.clone())?;
        let observed = shared.clone();
        let task=runtime.spawn(async move {
            let mut shutdown_started=None;
            loop {
                observed.flush();
                if observed.state.load(Ordering::Acquire)&EXPLICIT_FORCE!=0 {observed.force(false).await;break;}
                if shutdown_started.is_none() && observed.requested() {shutdown_started=Some(tokio::time::Instant::now());}
                tokio::select! {biased;
                    _=observed.done.cancelled()=>break,
                    _=async {
                        if let Some(start)=shutdown_started {
                            #[cfg(all(test, unix))]
                            if let Some(fixture) = observed.fixture.get() {
                                fixture.grace.cancelled().await;
                                return;
                            }
                            #[cfg(all(test, unix))]
                            if let Some(grace) = observed.drive_grace.get() {
                                grace.cancelled().await;
                                return;
                            }
                            loop {
                                let grace=Duration::from_millis(observed.grace_ms.load(Ordering::Acquire));
                                let remaining=grace.saturating_sub(start.elapsed());
                                if remaining.is_zero(){break;}
                                // Finite chunks avoid Instant overflow for very
                                // large valid configured durations.
                                tokio::time::sleep(remaining.min(Duration::from_secs(3600))).await;
                            }
                        } else {std::future::pending::<()>().await}
                    }=>{observed.force(true).await;break;},
                    source=os.recv()=> {
                #[cfg(unix)]
                let source = source.into();
                observed.signal(source);
            },
                    _=observed.notify.notified()=>{},
                }
            }
        });
        Ok(Self { shared, task })
    }
    #[cfg(unix)]
    pub(crate) async fn stop_requested(&self) {
        self.shared.stop_requested.cancelled().await;
    }
    // A stopped frame and a forced exit are mutually exclusive, even when
    // ordinary cleanup finishes concurrently with the observer's decision.
    #[cfg(unix)]
    pub(crate) fn finish_serve(&self) -> bool {
        if self
            .shared
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state & (FORCE_SELECTED | EXPLICIT_FORCE) == 0).then_some(state | SERVE_FINISHED)
            })
            .is_err()
        {
            return false;
        }
        self.complete();
        true
    }
    #[cfg(all(test, unix))]
    pub(crate) fn serve_fixture_frames(&self) -> CancellationToken {
        let grace = CancellationToken::new();
        assert!(
            self.shared
                .fixture
                .set(ServeFixture {
                    grace: grace.clone(),
                })
                .is_ok()
        );
        grace
    }
    #[cfg(all(test, unix))]
    pub(crate) async fn require_graceful_serve_disposition(&mut self) {
        (&mut self.task).await.expect("serve observer completed");
        assert_eq!(
            self.shared.state.load(Ordering::Acquire) & (SERVE_FINISHED | FORCE_SELECTED),
            SERVE_FINISHED
        );
        eprintln!("serve-observer-completed-without-force");
    }
    pub fn requested(&self) -> bool {
        self.shared.requested()
    }
    pub fn forced(&self) -> bool {
        self.shared.forced.load(Ordering::Acquire)
    }
    pub fn terminal_lost(&self) {
        self.shared.lost();
    }
    pub fn bind_diagnostics(&self, diagnostics: Diagnostics) {
        let _ = self.shared.diagnostics.set(diagnostics);
        self.shared.notify.notify_one();
    }
    pub fn bind_shell(&self, shell: crate::shell::ShellSupervisor) {
        let _ = self.shared.shell.set(shell);
    }
    pub fn configure_shutdown(&self, config: &crate::config::Config) {
        #[cfg(unix)]
        {
            // Native TERM grace, bounded direct reap and pipe drain, plus the
            // existing shutdown grace for collection/persistence. Group probes
            // add at most250ms. Do not truncate a configured native stop grace.
            let millis = config
                .io
                .term_grace_ms
                .saturating_add(config.io.drain_timeout_ms.saturating_mul(2))
                .saturating_add(config.io.shutdown_grace_ms)
                .saturating_add(250)
                .max(GRACE.as_millis() as u64);
            self.shared.grace_ms.store(millis, Ordering::Release);
            self.shared.notify.notify_one();
        }
        #[cfg(not(unix))]
        let _ = config; // Native Windows close callbacks retain their OS4s cap.
    }
    pub fn force_cleanup(&self) {
        self.shared.kill_native_groups();
    }
    pub fn complete(&self) {
        self.shared.done.cancel();
        #[cfg(windows)]
        windows::complete();
    }
}
impl Drop for Termination {
    fn drop(&mut self) {
        self.complete();
        self.task.abort();
        #[cfg(windows)]
        windows::uninstall();
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::sync::atomic::AtomicPtr;
    use windows_sys::Win32::System::{
        Console::{
            CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler,
        },
        Threading::{CreateEventW, SetEvent, WaitForSingleObject},
    };
    static STATE: OnceLock<Arc<Shared>> = OnceLock::new();
    // One completion handle lives until process exit so a native callback can
    // never race handle destruction. The OS releases it when the owner exits.
    static COMPLETE: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
    unsafe extern "system" fn handler(event: u32) -> i32 {
        let source = match event {
            CTRL_CLOSE_EVENT => Source::ConsoleClose,
            CTRL_LOGOFF_EVENT => Source::ConsoleLogoff,
            CTRL_SHUTDOWN_EVENT => Source::ConsoleShutdown,
            _ => return 0,
        };
        let Some(state) = STATE.get() else {
            return 0;
        };
        state.signal(source);
        let event = COMPLETE.load(Ordering::Acquire);
        if !event.is_null() {
            unsafe {
                WaitForSingleObject(event, 4000);
            }
        }
        1
    }
    pub(super) fn install(state: Arc<Shared>) -> io::Result<()> {
        STATE.set(state).map_err(|_| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "owner console handler already installed",
            )
        })?;
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        COMPLETE.store(event, Ordering::Release);
        if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub(super) fn complete() {
        let event = COMPLETE.load(Ordering::Acquire);
        if !event.is_null() {
            unsafe {
                SetEvent(event);
            }
        }
    }
    pub(super) fn uninstall() {
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 0);
        }
    }
}
impl shellboy_tui::terminal_session::TerminationPort for Termination {
    fn requested(&self) -> bool {
        Self::requested(self)
    }

    fn forced(&self) -> bool {
        Self::forced(self)
    }

    fn terminal_lost(&self) {
        Self::terminal_lost(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    #[ignore = "isolated native signal observer fixture"]
    fn signal_observer_child() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut observer = Termination::install(runtime.handle()).unwrap();
        let (send, mut accepted) = tokio::sync::mpsc::unbounded_channel();
        assert!(observer.shared.accepted.set(send).is_ok());
        assert!(observer.shared.force_decision.set(force_frame).is_ok());
        let grace = install_driven_grace(&observer);
        eprintln!("signal-observer-ready");
        runtime.block_on(async {
            match accepted.recv().await.unwrap() {
                Source::Hup => {
                    eprintln!("signal-hup-accepted");
                    assert!(observer.requested());
                    let mut release = [0];
                    std::io::Read::read_exact(&mut std::io::stdin(), &mut release).unwrap();
                    assert_eq!(release, [1]);
                    observer.complete();
                    (&mut observer.task)
                        .await
                        .expect("observer completed graceful HUP");
                    assert!(!observer.forced());
                }
                Source::Term => {
                    eprintln!("signal-term-accepted");
                    let mut release = [0];
                    std::io::Read::read_exact(&mut std::io::stdin(), &mut release).unwrap();
                    assert_eq!(release, [1]);
                    grace.cancel();
                    std::future::pending().await
                }
                _ => panic!("unexpected native signal"),
            }
        });
    }

    #[cfg(unix)]
    async fn signal_disposition(signal: libc::c_int, repeat: bool) -> std::process::ExitStatus {
        use std::process::Stdio;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tui_termination::tests::signal_observer_child",
                "--ignored",
                "--nocapture",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut grace_input = child.stdin.take().unwrap();
        let mut frames = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
        crate::test_watchdog::watchdog("isolated native signal disposition", async {
            assert_eq!(
                frames.next_line().await.unwrap().as_deref(),
                Some("signal-observer-ready")
            );
            assert_eq!(unsafe { libc::kill(child.id().unwrap() as i32, signal) }, 0);
            if signal == libc::SIGHUP {
                assert_eq!(
                    frames.next_line().await.unwrap().as_deref(),
                    Some("signal-hup-accepted")
                );
                grace_input.write_all(&[1]).await.unwrap();
            }
            if signal == libc::SIGTERM {
                assert_eq!(
                    frames.next_line().await.unwrap().as_deref(),
                    Some("signal-term-accepted")
                );
                if repeat {
                    assert_eq!(unsafe { libc::kill(child.id().unwrap() as i32, signal) }, 0);
                } else {
                    grace_input.write_all(&[1]).await.unwrap();
                }
                let expected = if repeat {
                    "signal-force-explicit"
                } else {
                    "signal-force-deadline"
                };
                assert_eq!(frames.next_line().await.unwrap().as_deref(), Some(expected));
            }
            child.wait().await.unwrap()
        })
        .await
        .unwrap()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn accepted_hup_allows_graceful_completion() {
        assert!(signal_disposition(libc::SIGHUP, false).await.success());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn one_signal_deadline_is_enforced_even_when_the_main_thread_is_stalled() {
        assert_eq!(
            signal_disposition(libc::SIGTERM, false).await.code(),
            Some(1)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn repeated_term_chooses_explicit_force() {
        assert_eq!(
            signal_disposition(libc::SIGTERM, true).await.code(),
            Some(1)
        );
    }

    #[test]
    fn duplicate_hup_after_term_does_not_force_shutdown() {
        let signals = Shared::new();
        signals.signal(Source::Term);
        signals.signal(Source::Hup);
        signals.signal(Source::Hup);
        assert!(signals.requested());
        assert_eq!(signals.state.load(Ordering::Acquire) & EXPLICIT_FORCE, 0);
    }

    #[test]
    fn terminal_loss_is_not_a_second_os_signal_and_notifications_are_bounded() {
        let state = Shared::new();
        state.lost();
        assert!(state.requested());
        state.signal(Source::Hup);
        assert_eq!(state.state.load(Ordering::Acquire) & 3, 1);
        state.signal(Source::Term);
        assert_eq!(state.state.load(Ordering::Acquire) & 3, 2);
        for _ in 0..100 {
            state.signal(Source::Hup);
        }
        assert_eq!(state.state.load(Ordering::Acquire) & 3, 2);
        assert_eq!(state.state.load(Ordering::Acquire) & EXPLICIT_FORCE, 0);
        state.signal(Source::Term);
        assert_ne!(state.state.load(Ordering::Acquire) & EXPLICIT_FORCE, 0);
    }
}

#[cfg(all(test, unix))]
#[path = "owner_native_force_tests.rs"]
mod native_force;

#[cfg(all(test, unix))]
fn force_frame(deadline: bool) {
    let decision = if deadline { "deadline" } else { "explicit" };
    eprintln!("signal-force-{decision}");
}

#[cfg(all(test, unix))]
fn install_driven_grace(observer: &Termination) -> CancellationToken {
    let grace = CancellationToken::new();
    assert!(observer.shared.drive_grace.set(grace.clone()).is_ok());
    grace
}
