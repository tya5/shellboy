//! One-shot initialization screen. No file/DB operations or worker waits.
use super::TerminalSession;
#[cfg(test)]
use super::i18n;
use crate::shared::startup::UiLanguage;
use crate::{
    protocol::{ApiError, ErrorCode},
    shared::startup::StartupStage,
};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Frame;
use shellboy_tui::startup_paint;
#[cfg(test)]
use startup_paint::stage_text;
use std::{
    io,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Screen {
    language: UiLanguage,
    motion: crate::shared::startup::MotionMode,
    elapsed_seconds: u64,
    migration: Option<(u32, u32)>,
    blink_dim: bool,
    stopping: bool,
    ignored_input: bool,
    error: Option<ApiError>,
}
impl Screen {
    fn event(&mut self, event: Event, cancel: &CancellationToken) -> bool {
        if matches!(event, Event::Paste(_)) {
            self.ignored_input = true;
            return false;
        }
        let Event::Key(KeyEvent {
            code,
            modifiers,
            kind,
            ..
        }) = event
        else {
            return false;
        };
        if kind == KeyEventKind::Release {
            return false;
        }
        let quit = code == KeyCode::Esc
            || (modifiers.contains(KeyModifiers::CONTROL)
                && matches!(code, KeyCode::Char('c' | 'q')));
        if self.error.is_some() {
            return quit || code == KeyCode::Enter;
        }
        if quit {
            self.stopping = true;
            cancel.cancel();
        } else {
            self.ignored_input = true;
        }
        false
    }
}
fn draw(frame: &mut Frame<'_>, screen: &Screen, stage: StartupStage, tick: usize) {
    startup_paint::draw(
        frame,
        startup_paint::Paint {
            language: screen.language,
            motion: screen.motion,
            elapsed_seconds: screen.elapsed_seconds,
            migration: screen.migration,
            blink_dim: screen.blink_dim,
            stopping: screen.stopping,
            ignored_input: screen.ignored_input,
            error: screen
                .error
                .as_ref()
                .map(|error| (error.message.as_str(), error.hint.as_deref())),
        },
        stage,
        tick,
        || super::detect_palette(crate::config::PaletteMode::Dark),
    );
}
fn render(
    frame: &mut Frame<'_>,
    screen: &Screen,
    stage: StartupStage,
    tick: usize,
    snapshot: &crate::terminal_links::SharedLinkSnapshot,
) {
    draw(frame, screen, stage, tick);
    *snapshot.borrow_mut() = crate::terminal_links::LinkSnapshot {
        buffer: frame.buffer_mut().clone(),
        regions: vec![],
        repaint_rows: None.into(),
    };
}

/// Poll only bounded observations; completion and cleanup stay on async workers.
pub fn wait<T>(
    session: &mut TerminalSession,
    stages: &watch::Receiver<crate::shared::startup::StartupProgress>,
    result: &Receiver<Result<Option<T>, ApiError>>,
    cancel: &CancellationToken,
) -> io::Result<Result<Option<T>, ApiError>> {
    wait_inner(session, stages, result, cancel, None, Instant::now())
}
pub fn wait_with_termination<T>(
    session: &mut TerminalSession,
    stages: &watch::Receiver<crate::shared::startup::StartupProgress>,
    result: &Receiver<Result<Option<T>, ApiError>>,
    cancel: &CancellationToken,
    termination: &crate::tui_termination::Termination,
    start: Instant,
) -> io::Result<Result<Option<T>, ApiError>> {
    wait_inner(session, stages, result, cancel, Some(termination), start)
}
fn wait_inner<T>(
    session: &mut TerminalSession,
    stages: &watch::Receiver<crate::shared::startup::StartupProgress>,
    result: &Receiver<Result<Option<T>, ApiError>>,
    cancel: &CancellationToken,
    termination: Option<&crate::tui_termination::Termination>,
    start: Instant,
) -> io::Result<Result<Option<T>, ApiError>> {
    let mut detached = false;
    let mut screen = Screen {
        stopping: cancel.is_cancelled(),
        ..Default::default()
    };
    let mut drawn = None;
    let mut animation = super::activity::Animation::new(start);
    let mut ready = None;
    loop {
        if let Some(termination) = termination {
            if termination.forced() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "forced OS termination",
                ));
            }
            if termination.requested() {
                cancel.cancel();
                screen.stopping = true;
            }
        }
        if screen.error.is_none() && ready.is_none() {
            match result.try_recv() {
                Ok(Ok(value)) => ready = Some(value),
                Ok(Err(error)) => screen.error = Some(error),
                Err(TryRecvError::Disconnected) => {
                    screen.error = Some(ApiError::new(
                        ErrorCode::IoFailed,
                        "Initialization adapter stopped without a result",
                    ))
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        // Owner readiness is independent of capability-response arrival.
        if ready.is_some() {
            return Ok(Ok(ready.take().expect("ready result")));
        }
        if termination.is_some_and(crate::tui_termination::Termination::requested)
            && screen.error.is_some()
        {
            return Ok(Err(screen.error.take().unwrap()));
        }
        if detached {
            if screen.error.is_some() {
                return Ok(Err(screen.error.take().unwrap()));
            }
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }
        let rendered = (|| -> io::Result<bool> {
            super::terminal_input::check_terminal()?;
            let progress = *stages.borrow();
            screen.language = progress.language;
            screen.motion = progress.motion;
            screen.elapsed_seconds = start.elapsed().as_secs();
            screen.migration = progress.migration;
            let palette = super::detect_palette(crate::config::PaletteMode::Dark);
            let now = Instant::now();
            let demand = super::activity::MotionDemand {
                footer: shellboy_protocol::activity::ActivityPhase::Idle,
                spinner: true,
                blink: progress
                    .migration
                    .and_then(|_| palette.live_work_dim().map(|_| start)),
            };
            animation.tick_demand(
                now,
                demand,
                true,
                10,
                screen.motion == crate::shared::startup::MotionMode::On,
            );
            screen.blink_dim = animation.blink_dim(now);
            let stage = progress.stage;
            let tick = if screen.error.is_some()
                || screen.motion == crate::shared::startup::MotionMode::Off
            {
                0
            } else {
                (start.elapsed().as_millis() / 100) as usize
            };
            let signature = (
                stage,
                screen.language,
                screen.elapsed_seconds,
                screen.migration,
                screen.blink_dim,
                tick,
                screen.stopping,
                screen.ignored_input,
                screen.error.is_some(),
            );
            if drawn != Some(signature) {
                let snapshot = &session.inner.link_snapshot;
                session
                    .inner
                    .terminal
                    .draw(|frame| render(frame, &screen, stage, tick, snapshot))?;
                drawn = Some(signature);
            }
            let event = session.poll_input(Duration::from_millis(25))?;
            if session.inner.capabilities.take_changed() {
                drawn = None;
            }
            if let Some(event) = event {
                if matches!(event, Event::Resize(..)) {
                    drawn = None;
                }
                if screen.event(event, cancel) {
                    return Ok(true);
                }
            }
            Ok(false)
        })();
        match rendered {
            Ok(true) => return Ok(Err(screen.error.take().expect("failure acknowledgement"))),
            Ok(false) => {}
            Err(error) => {
                if let Some(termination) = termination {
                    termination.terminal_lost();
                    cancel.cancel();
                    screen.stopping = true;
                    detached = true;
                } else {
                    return Err(error);
                }
            }
        }
    }
}

/// Post-TUI stderr diagnostics stay English regardless of the configured UI locale.
pub fn terminal_error(error: impl std::fmt::Display) -> String {
    format!("Terminal error: {error}")
}
pub fn shutdown_error(error: impl std::fmt::Display) -> String {
    format!("Shutdown error: {error}")
}
pub fn runtime_adapter_failed() -> &'static str {
    "Runtime adapter failed"
}
pub fn forced_exit_notice() -> &'static str {
    "Forced exit: conversation saving and owned process cleanup may be incomplete. Restart to inspect interrupted work."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_spinner_and_footer_follow_measured_width() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        use ratatui::{Terminal, backend::TestBackend};
        for (policy, dots, separator) in [
            (Some(1), "⠹", " · "),
            (Some(2), "-", " | "),
            (None, "-", " | "),
        ] {
            text_width::set_terminal_width(policy);
            for width in [80, 120] {
                let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
                let screen = Screen {
                    ignored_input: true,
                    ..Default::default()
                };
                terminal
                    .draw(|frame| draw(frame, &screen, StartupStage::Database, 2))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                let mut rows = Vec::new();
                for y in 0..20 {
                    let mut row = String::new();
                    let mut x = 0;
                    while x < width {
                        let symbol = buffer[(x, y)].symbol();
                        row.push_str(symbol);
                        x += symbol.width().max(1) as u16;
                    }
                    assert!(
                        row.width() <= usize::from(width),
                        "{policy:?} {width}: {row}"
                    );
                    rows.push(row);
                }
                let shown = rows.join("\n");
                assert!(shown.contains(dots), "{policy:?}: {shown}");
                assert!(shown.contains(separator), "{policy:?}: {shown}");
                assert!(shown.contains(stage_text(StartupStage::Database, screen.language)));
            }
        }
        text_width::clear_terminal_width();
    }
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn spinner_frames_keep_the_stage_at_the_same_column() {
        use crate::ui::text_width;
        for policy in [Some(1), Some(2), None] {
            text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let screen = Screen {
                    language,
                    ..Default::default()
                };
                let first = stage_text(StartupStage::Database, language)
                    .chars()
                    .next()
                    .unwrap()
                    .to_string();
                let mut positions = Vec::new();
                for tick in 0..20 {
                    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
                    terminal
                        .draw(|frame| draw(frame, &screen, StartupStage::Database, tick))
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let pos = (0..buffer.area.height)
                        .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
                        .find(|&(x, y)| buffer[(x, y)].symbol() == first)
                        .unwrap();
                    positions.push(pos);
                }
                assert!(
                    positions.iter().all(|position| *position == positions[0]),
                    "{policy:?} {language:?}: {positions:?}"
                );
            }
        }
        text_width::clear_terminal_width();
    }
    #[test]
    fn motion_off_freezes_the_same_spinner_for_all_frames() {
        for policy in [Some(1), None] {
            crate::ui::text_width::set_terminal_width(policy);
            let screen = Screen {
                motion: crate::shared::startup::MotionMode::Off,
                ..Default::default()
            };
            let mut snapshots = Vec::new();
            for tick in 0..20 {
                let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
                terminal
                    .draw(|frame| draw(frame, &screen, StartupStage::Database, tick))
                    .unwrap();
                snapshots.push(terminal.backend().buffer().clone());
            }
            assert!(snapshots.iter().all(|buffer| *buffer == snapshots[0]));
        }
        crate::ui::text_width::clear_terminal_width();
    }
    #[test]
    fn migration_markers_and_elapsed_use_real_counts_and_fit_width() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        fn visible(buffer: &ratatui::buffer::Buffer) -> String {
            let mut text = String::new();
            for y in 0..buffer.area.height {
                let mut x = 0;
                while x < buffer.area.width {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += symbol.width().max(1) as u16;
                }
                text.push('\n');
            }
            text
        }
        for (policy, expected) in [(Some(1), "● ● ◐ ○ ○"), (None, "[##>--]")] {
            text_width::set_terminal_width(policy);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let screen = Screen {
                    language,
                    migration: Some((3, 5)),
                    elapsed_seconds: 12,
                    ..Default::default()
                };
                let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
                terminal
                    .draw(|frame| draw(frame, &screen, StartupStage::Database, 2))
                    .unwrap();
                let shown = visible(terminal.backend().buffer());
                assert!(shown.contains(expected), "{shown}");
                assert!(
                    shown.contains(if language == UiLanguage::Ja {
                        "経過 12秒"
                    } else {
                        "Elapsed 12s"
                    }),
                    "{shown}"
                );
                let mut small = Terminal::new(TestBackend::new(27, 20)).unwrap();
                small
                    .draw(|frame| draw(frame, &screen, StartupStage::Database, 2))
                    .unwrap();
                let shown = small
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                assert!(!shown.contains(expected), "{shown}");
            }
        }
        text_width::clear_terminal_width();
    }
    #[test]
    fn localized_startup_screens_preserve_controls_raw_errors_and_width() {
        for policy in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(policy);
            for width in [80, 120] {
                for language in [UiLanguage::En, UiLanguage::Ja] {
                    for stage in [
                        StartupStage::Configuration,
                        StartupStage::OwnerLock,
                        StartupStage::Database,
                        StartupStage::InterruptedWork,
                        StartupStage::Control,
                        StartupStage::Endpoint,
                        StartupStage::Closing,
                    ] {
                        for mode in 0..4 {
                            let screen = Screen {
                                language,
                                motion: crate::shared::startup::MotionMode::On,
                                elapsed_seconds: 0,
                                migration: None,
                                blink_dim: false,
                                stopping: mode == 2,
                                ignored_input: mode == 1,
                                error: (mode == 3).then(|| {
                                    ApiError::new(ErrorCode::IoFailed, "RAW_PROVIDER_ID_42")
                                        .hint("RAW_HINT_42")
                                }),
                            };
                            let before = screen
                                .error
                                .as_ref()
                                .map(|error| serde_json::to_value(error).unwrap());
                            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
                            terminal
                                .draw(|frame| draw(frame, &screen, stage, 0))
                                .unwrap();
                            let buffer = terminal.backend().buffer();
                            i18n::assert_invariant_ui_symbols(buffer, policy);
                            use crate::ui::text_width::UnicodeWidthStr;
                            let mut text = String::new();
                            for y in 0..buffer.area.height {
                                let mut x = 0;
                                while x < width {
                                    let symbol = buffer[(x, y)].symbol();
                                    text.push_str(symbol);
                                    x += symbol.width().max(1) as u16;
                                }
                                text.push('\n');
                            }
                            let heading = if mode == 3 {
                                i18n::local!(language, "起動できませんでした", "Startup failed")
                            } else if mode == 2 {
                                i18n::local!(language, "終了待ち", "Waiting for shutdown")
                            } else {
                                i18n::local!(language, "起動中", "Starting")
                            };
                            assert!(
                                text.contains(heading),
                                "{language:?} {width} {stage:?} {mode}"
                            );
                            if mode == 3 {
                                assert!(text.contains("RAW_PROVIDER_ID_42"));
                                assert!(text.contains("RAW_HINT_42"));
                                assert!(text.contains("Enter / Esc"));
                            } else if mode == 2 {
                                assert!(text.contains(i18n::local!(
                                    language,
                                    "安全な終了を待っています",
                                    "Waiting for safe shutdown"
                                )));
                            } else {
                                assert!(text.contains(stage_text(stage, language)));
                                assert!(text.contains("Ctrl+Q"));
                            }
                            assert_eq!(
                                before,
                                screen
                                    .error
                                    .as_ref()
                                    .map(|error| serde_json::to_value(error).unwrap())
                            );
                        }
                    }
                }
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }
    #[test]
    fn input_is_not_admitted_and_quit_only_requests_safe_finalization() {
        let token = CancellationToken::new();
        let mut screen = Screen::default();
        assert!(!screen.event(key(KeyCode::Char('x'), KeyModifiers::NONE), &token));
        assert!(!screen.event(Event::Paste("/send secret fixture".into()), &token));
        assert!(screen.ignored_input);
        assert!(!token.is_cancelled());
        assert!(!screen.event(key(KeyCode::Char('q'), KeyModifiers::CONTROL), &token));
        assert!(token.is_cancelled());
        assert!(screen.stopping);
        assert!(
            !screen.event(key(KeyCode::Esc, KeyModifiers::NONE), &token),
            "quit is not a completed cleanup"
        );
        screen.error = Some(ApiError::new(
            ErrorCode::ConfigInvalid,
            "fixture invalid configuration",
        ));
        assert!(screen.event(key(KeyCode::Enter, KeyModifiers::NONE), &token));
    }
    #[test]
    fn startup_frames_publish_current_wide_cells_and_clear_previous_links() {
        let snapshot = std::rc::Rc::new(std::cell::RefCell::new(
            crate::terminal_links::LinkSnapshot {
                regions: vec![crate::terminal_links::LinkRegion {
                    x: 2,
                    y: 2,
                    width: 4,
                    url: "https://example.invalid/stale".into(),
                }],
                ..Default::default()
            },
        ));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut screen = Screen {
            language: UiLanguage::Ja,
            ..Default::default()
        };
        terminal
            .draw(|frame| render(frame, &screen, StartupStage::Database, 0, &snapshot))
            .unwrap();
        assert_eq!(snapshot.borrow().buffer[(6, 2)].symbol(), "中");
        assert!(snapshot.borrow().regions.is_empty());
        screen.error = Some(ApiError::new(ErrorCode::ConfigInvalid, "fixture"));
        terminal
            .draw(|frame| render(frame, &screen, StartupStage::Configuration, 0, &snapshot))
            .unwrap();
        assert_eq!(snapshot.borrow().buffer[(6, 2)].symbol(), "で");
        assert_eq!(
            snapshot.borrow().buffer.area,
            terminal.backend().buffer().area
        );
    }

    #[test]
    fn startup_wait_failure_and_cleanup_fit_small_and_large_test_terminals() {
        for (width, height) in [(35, 12), (120, 40)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut screen = Screen {
                language: UiLanguage::Ja,
                ..Default::default()
            };
            terminal
                .draw(|frame| draw(frame, &screen, StartupStage::Database, 0))
                .unwrap();
            let cells = |terminal: &Terminal<TestBackend>| {
                terminal
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>()
                    .replace(' ', "")
            };
            assert!(cells(&terminal).contains("起動中"));
            assert!(cells(&terminal).contains("DBの確認"));
            screen.stopping = true;
            terminal
                .draw(|frame| draw(frame, &screen, StartupStage::Closing, 0))
                .unwrap();
            assert!(cells(&terminal).contains("終了待ち"));
            screen.error = Some(ApiError::new(ErrorCode::ConfigInvalid, "SYNTHETIC_FAILURE"));
            terminal
                .draw(|frame| draw(frame, &screen, StartupStage::Configuration, 0))
                .unwrap();
            assert!(cells(&terminal).contains("起動できませんでした"));
            assert!(cells(&terminal).contains("SYNTHETIC_FAILURE"));
        }
    }
}

#[cfg(test)]
mod stderr_review_tests {
    use super::*;
    #[test]
    fn post_tui_stderr_diagnostics_are_english_and_keep_raw_errors() {
        let raw = "RAW provider error 原文";
        assert_eq!(terminal_error(raw), format!("Terminal error: {raw}"));
        assert_eq!(shutdown_error(raw), format!("Shutdown error: {raw}"));
        assert_eq!(runtime_adapter_failed(), "Runtime adapter failed");
        assert_eq!(
            forced_exit_notice(),
            "Forced exit: conversation saving and owned process cleanup may be incomplete. Restart to inspect interrupted work."
        );
        assert!(forced_exit_notice().is_ascii());
    }
}
