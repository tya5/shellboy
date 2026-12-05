//! Presentation of an observed startup stage; no polling or owner access.
use crate::{
    i18n,
    terminal_links::{LinkSnapshot, SharedLinkSnapshot},
    theme,
};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use shellboy_protocol::startup::{MotionMode, StartupStage, UiLanguage};
use tokio_util::sync::CancellationToken;

use crate::animation::{Animation, MotionDemand};
use shellboy_protocol::{activity::ActivityPhase, startup::StartupProgress};
use std::time::Instant;

type Signature = (
    StartupStage,
    UiLanguage,
    u64,
    Option<(u32, u32)>,
    bool,
    usize,
    bool,
    bool,
    bool,
);

/// The existing startup frame clock and last published display facts.
pub struct Frames {
    start: Instant,
    animation: Animation,
    drawn: Option<Signature>,
}
impl Frames {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            animation: Animation::new(start),
            drawn: None,
        }
    }
    pub fn refresh(
        &mut self,
        session: &mut crate::terminal_session::Session,
        progress: StartupProgress,
        mut screen: Paint<'_>,
        palette: impl Fn() -> theme::Palette,
    ) -> std::io::Result<()> {
        screen.language = progress.language;
        screen.motion = progress.motion;
        screen.elapsed_seconds = self.start.elapsed().as_secs();
        screen.migration = progress.migration;
        let (blink_dim, tick) = self.advance(progress, palette(), screen.error.is_some());
        screen.blink_dim = blink_dim;
        self.draw_if_changed(session, progress.stage, tick, screen, palette)
    }
    pub fn observe_input(&mut self, capabilities_changed: bool, event: Option<&Event>) {
        if capabilities_changed || matches!(event, Some(Event::Resize(..))) {
            self.drawn = None;
        }
    }
    fn advance(
        &mut self,
        progress: StartupProgress,
        palette: theme::Palette,
        failed: bool,
    ) -> (bool, usize) {
        let now = Instant::now();
        let demand = MotionDemand {
            footer: ActivityPhase::Idle,
            spinner: true,
            blink: progress
                .migration
                .and_then(|_| palette.live_work_dim().map(|_| self.start)),
        };
        self.animation
            .tick_demand(now, demand, true, 10, progress.motion == MotionMode::On);
        let tick = if failed || progress.motion == MotionMode::Off {
            0
        } else {
            (self.start.elapsed().as_millis() / 100) as usize
        };

        (self.animation.blink_dim(now), tick)
    }
    fn draw_if_changed(
        &mut self,
        session: &mut crate::terminal_session::Session,
        stage: StartupStage,
        tick: usize,
        screen: Paint<'_>,
        palette: impl FnOnce() -> theme::Palette,
    ) -> std::io::Result<()> {
        let signature = signature(stage, tick, &screen);
        if self.drawn != Some(signature) {
            let snapshot = &session.link_snapshot;
            session
                .terminal
                .draw(|frame| render(frame, screen, stage, tick, palette, snapshot))?;
            self.drawn = Some(signature);
        }
        Ok(())
    }
}
fn signature(stage: StartupStage, tick: usize, screen: &Paint<'_>) -> Signature {
    (
        stage,
        screen.language,
        screen.elapsed_seconds,
        screen.migration,
        screen.blink_dim,
        tick,
        screen.stopping,
        screen.ignored_input,
        screen.error.is_some(),
    )
}

pub struct Paint<'a> {
    pub language: UiLanguage,
    pub motion: MotionMode,
    pub elapsed_seconds: u64,
    pub migration: Option<(u32, u32)>,
    pub blink_dim: bool,
    pub stopping: bool,
    pub ignored_input: bool,
    pub error: Option<(&'a str, Option<&'a str>)>,
}

pub fn stage_text(stage: StartupStage, language: UiLanguage) -> &'static str {
    match stage {
        StartupStage::Configuration => i18n::local!(
            language,
            "設定・保存先を確認しています",
            "Checking configuration and storage"
        ),
        StartupStage::OwnerLock => i18n::local!(
            language,
            "保存先の所有権を確認しています",
            "Checking storage ownership"
        ),
        StartupStage::Database => i18n::local!(
            language,
            "DBの確認・更新を進めています",
            "Checking and updating the database"
        ),
        StartupStage::DatabasePragmas => i18n::local!(
            language,
            "DBの設定を確認しています",
            "Checking database settings"
        ),
        StartupStage::DatabaseMigration => i18n::local!(
            language,
            "DBの確認・更新を進めています",
            "Checking and updating the database"
        ),
        StartupStage::DatabaseValidate => i18n::local!(
            language,
            "DBの構造を確認しています",
            "Validating database schema"
        ),
        StartupStage::DatabaseForeignKeys => i18n::local!(
            language,
            "DBの参照を確認しています",
            "Checking database references"
        ),
        StartupStage::DatabaseQuickCheck => i18n::local!(
            language,
            "DBの整合性を確認しています",
            "Checking database integrity"
        ),
        StartupStage::InterruptedWork => i18n::local!(
            language,
            "前回中断した処理を整理しています",
            "Recovering interrupted work"
        ),
        StartupStage::Control => i18n::local!(
            language,
            "実行環境を準備しています",
            "Preparing the runtime"
        ),
        StartupStage::Endpoint => {
            i18n::local!(language, "接続口を準備しています", "Preparing the endpoint")
        }
        StartupStage::Closing => i18n::local!(
            language,
            "保存処理と Core の終了を待っています",
            "Waiting for Core to finish saving and shut down"
        ),
    }
}
pub fn draw(
    frame: &mut Frame<'_>,
    screen: Paint<'_>,
    stage: StartupStage,
    tick: usize,
    palette: impl FnOnce() -> theme::Palette,
) {
    let language = screen.language;
    let area = frame.area();
    frame.render_widget(Paragraph::new(""), area);
    let zones = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .margin(2)
        .split(area);
    let heading = if screen.error.is_some() {
        i18n::local!(language, "起動できませんでした", "Startup failed")
    } else if screen.stopping {
        i18n::local!(language, "終了待ち", "Waiting for shutdown")
    } else {
        i18n::local!(language, "起動中", "Starting")
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            heading,
            Style::default().fg(theme::EMPHASIS),
        ))),
        zones[0],
    );
    let text = if let Some((message, hint)) = screen.error {
        shellboy_protocol::plain_text::sanitize_plain(
            &format!("{message}\n{}", hint.unwrap_or("")),
            0,
        )
        .0
    } else {
        let tick = if screen.motion == MotionMode::Off {
            0
        } else {
            tick
        };
        let ascii = crate::rows::SPINNER_CANDIDATES[2];
        let spinner = crate::text_width::glyphs::select(
            crate::rows::spinner_frame(tick),
            ascii[tick % ascii.len()],
        );
        let elapsed = screen.elapsed_seconds;
        let time = match language {
            UiLanguage::Ja => format!("経過 {elapsed}秒"),
            UiLanguage::En => format!("Elapsed {elapsed}s"),
        };
        format!("{spinner} {}  {time}", stage_text(stage, language))
    };
    let mut lines = vec![Line::from(text)];
    if screen.error.is_none()
        && let Some((current, total)) = screen.migration
    {
        use crate::text_width::UnicodeWidthStr;
        let label = match language {
            UiLanguage::Ja => format!("構造の更新 {current} / {total} 段"),
            UiLanguage::En => format!("Schema update {current} / {total}"),
        };
        let narrow = crate::text_width::glyphs::narrow();
        let needed = if narrow {
            (total as usize).saturating_mul(2).saturating_sub(1)
        } else {
            total as usize + 2
        };
        let mut line = Vec::new();
        if needed + 2 + label.as_str().width() <= zones[1].width as usize {
            if narrow {
                let palette = palette();
                for step in 1..=total {
                    if step > 1 {
                        line.push(Span::raw(" "));
                    }
                    let symbol = if step < current {
                        "●"
                    } else if step == current {
                        "◐"
                    } else {
                        "○"
                    };
                    let style = if step == current && screen.blink_dim {
                        palette.live_work_dim().unwrap_or_default()
                    } else {
                        palette.live_work()
                    };
                    line.push(Span::styled(symbol, style));
                }
            } else {
                let mut marks = String::from("[");
                for step in 1..=total {
                    marks.push(if step < current {
                        '#'
                    } else if step == current {
                        '>'
                    } else {
                        '-'
                    });
                }
                marks.push(']');
                line.push(Span::raw(marks));
            }
            line.push(Span::raw("  "));
        }
        line.push(Span::raw(label));
        lines.push(Line::from(line));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), zones[1]);
    let footer = if screen.error.is_some() {
        i18n::local!(language, "Enter / Esc 閉じる", "Enter / Esc Close")
    } else if screen.stopping {
        i18n::local!(
            language,
            "開始済み処理を中断せず、安全な終了を待っています",
            "Waiting for safe shutdown; started work is not interrupted"
        )
    } else if screen.ignored_input {
        crate::text_width::glyphs::select(
            i18n::local!(
                language,
                "起動完了まで入力できません · Esc / Ctrl+C / Ctrl+Q 終了",
                "Input disabled during startup · Esc / Ctrl+C / Ctrl+Q Quit"
            ),
            i18n::local!(
                language,
                "起動完了まで入力できません | Esc / Ctrl+C / Ctrl+Q 終了",
                "Input disabled during startup | Esc / Ctrl+C / Ctrl+Q Quit"
            ),
        )
    } else {
        i18n::local!(
            language,
            "Esc / Ctrl+C / Ctrl+Q 終了",
            "Esc / Ctrl+C / Ctrl+Q Quit"
        )
    };
    frame.render_widget(Paragraph::new(footer).wrap(Wrap { trim: false }), zones[2]);
}

/// True when an already-failed startup screen should close.
pub fn event(
    event: Event,
    cancel: &CancellationToken,
    failed: bool,
    stopping: &mut bool,
    ignored_input: &mut bool,
) -> bool {
    if matches!(event, Event::Paste(_)) {
        *ignored_input = true;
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
        || (modifiers.contains(KeyModifiers::CONTROL) && matches!(code, KeyCode::Char('c' | 'q')));
    if failed {
        return quit || code == KeyCode::Enter;
    }
    if quit {
        *stopping = true;
        cancel.cancel();
    } else {
        *ignored_input = true;
    }
    false
}

/// Publish the painted startup buffer without carrying over interactive links.
pub fn render(
    frame: &mut Frame<'_>,
    screen: Paint<'_>,
    stage: StartupStage,
    tick: usize,
    palette: impl FnOnce() -> theme::Palette,
    snapshot: &SharedLinkSnapshot,
) {
    draw(frame, screen, stage, tick, palette);
    *snapshot.borrow_mut() = LinkSnapshot {
        buffer: frame.buffer_mut().clone(),
        regions: vec![],
        repaint_rows: None.into(),
    };
}
