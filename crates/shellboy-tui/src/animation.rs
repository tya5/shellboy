//! Shared display animation for the interactive and startup screens.
use crate::{rows, text_width, theme};
use ratatui::{style::Style, text::Span};
use shellboy_protocol::{activity::ActivityPhase, startup::UiLanguage};
use std::time::{Duration, Instant};

pub fn phase_column_label(phase: ActivityPhase, language: UiLanguage) -> &'static str {
    use ActivityPhase::*;
    use UiLanguage::{En, Ja};
    match (phase, language) {
        (Idle, En) => "Idle",
        (Idle, Ja) => "未実行",
        (Sending, En) => "Sending",
        (Sending, Ja) => "送信中",
        (Reflecting, En) => "Loading saved input",
        (Reflecting, Ja) => "取得中",
        (Preparing, En) => "Preparing",
        (Preparing, Ja) => "準備中",
        (AwaitingModel, En) => "Awaiting model",
        (AwaitingModel, Ja) => "応答待ち",
        (Retrying, En) => "Retrying",
        (Retrying, Ja) => "再試行",
        (Receiving, En) => "Receiving",
        (Receiving, Ja) => "受信中",
        (Tools, En) => "Running tools",
        (Tools, Ja) => "ツール中",
        (Running, En) => "Running",
        (Running, Ja) => "処理中",
        (Waiting, En) => "Waiting",
        (Waiting, Ja) => "待機中",
        (Background, En) => "Background work",
        (Background, Ja) => "背景処理",
        (Continuing, En) => "Continuing",
        (Continuing, Ja) => "継続中",
        (Stopping, En) => "Stopping",
        (Stopping, Ja) => "停止中",
        (Recovery, En) => "Recovery needed",
        (Recovery, Ja) => "復旧待ち",
        (Failed, En) => "Failed",
        (Failed, Ja) => "異常終了",
        (Stopped, En) => "Stopped",
        (Stopped, Ja) => "中断済み",
        (Completed, En) => "Completed",
        (Completed, Ja) => "完了",
    }
}

pub fn phase_label(phase: ActivityPhase, language: UiLanguage) -> &'static str {
    use ActivityPhase::*;
    use UiLanguage::{En, Ja};
    match (phase, language) {
        (Idle, En) => "Ready for input",
        (Idle, Ja) => "入力できます",
        (Sending, En) => "Accepting input",
        (Sending, Ja) => "送信受付中",
        (Reflecting, En) => "Saved / loading",
        (Reflecting, Ja) => "保存済み・取得中",
        (Preparing, En) => "Preparing",
        (Preparing, Ja) => "準備中",
        (AwaitingModel, En) => "Waiting for model",
        (AwaitingModel, Ja) => "モデル応答待ち",
        (Retrying, En) => "Retrying after a temporary error",
        (Retrying, Ja) => "一時的なエラーのため再試行中",
        (Receiving, En) => "Receiving answer",
        (Receiving, Ja) => "応答受信中",
        (Tools, En) => "Running tools",
        (Tools, Ja) => "ツール処理中",
        (Running, En) => "Running",
        (Running, Ja) => "処理中",
        (Waiting, En) => "Waiting",
        (Waiting, Ja) => "待機中",
        (Background, En) => "Answered / background work",
        (Background, Ja) => "回答済み背景処理中",
        (Continuing, En) => "Continuing",
        (Continuing, Ja) => "実行継続中",
        (Stopping, En) => "Stopping",
        (Stopping, Ja) => "停止処理中",
        (Recovery, En) => "Awaiting recovery",
        (Recovery, Ja) => "復旧待ち",
        (Failed, En) => "Failed",
        (Failed, Ja) => "異常終了",
        (Stopped, En) => "Stopped",
        (Stopped, Ja) => "中断済み",
        (Completed, En) => "Completed",
        (Completed, Ja) => "完了",
    }
}

fn phase_motion(phase: ActivityPhase) -> Motion {
    match phase {
        ActivityPhase::Retrying | ActivityPhase::Waiting | ActivityPhase::Stopping => Motion::Pulse,
        _ if phase.is_active() => Motion::Shimmer,
        _ => Motion::Still,
    }
}
pub fn phase_marker(phase: ActivityPhase) -> &'static str {
    match phase {
        ActivityPhase::Background | ActivityPhase::Continuing | ActivityPhase::Stopping => "◌",
        ActivityPhase::Completed => "✓",
        ActivityPhase::Recovery | ActivityPhase::Failed => "!",
        ActivityPhase::Stopped => text_width::glyphs::select("■", "#"),
        ActivityPhase::Idle => text_width::glyphs::select("·", "|"),
        _ => text_width::glyphs::select("●", "*"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Still,
    Shimmer,
    Pulse,
}

/// What may move in the next frame: at most one decoration per region (#90).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionDemand {
    /// Status bar: the existing shimmer/pulse of the current phase.
    pub footer: ActivityPhase,
    /// Conversation: `motion::select` found a winner.
    pub spinner: bool,
    /// Owned-work heading: the section's existing seconds origin while its
    /// heading is drawn with a palette that can change brightness. Blink
    /// flips land on the same boundaries as the section's elapsed seconds.
    pub blink: Option<Instant>,
}
impl MotionDemand {
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub fn still(footer: ActivityPhase) -> Self {
        Self {
            footer,
            spinner: false,
            blink: None,
        }
    }
    fn fast(self) -> bool {
        self.footer.is_active() || self.spinner
    }
}

/// The single display clock for every decoration: footer shimmer/pulse,
/// conversation spinner and owned-work heading blink. Fast decorations share
/// one `max_fps`-bounded (<=10fps) deadline; blink alone wakes once per
/// second on the section's seconds boundary. Time changes styles or the
/// one-column spinner glyph, never text width or layout keys.
pub struct Animation {
    origin: Instant,
    next: Option<Instant>,
    phase: ActivityPhase,
    fast: bool,
    /// The demand last scheduled while visible with motion on; drawing reads
    /// frames only from it, so motion off and hidden frames stay static.
    demand: Option<MotionDemand>,
}
impl Animation {
    pub fn new(now: Instant) -> Self {
        Self {
            origin: now,
            next: None,
            phase: ActivityPhase::Idle,
            fast: false,
            demand: None,
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Passes a supplied frame timestamp to the animation fixture"
    )]
    pub fn tick(
        &mut self,
        now: Instant,
        phase: ActivityPhase,
        visible: bool,
        max_fps: u32,
    ) -> bool {
        self.tick_demand(now, MotionDemand::still(phase), visible, max_fps, true)
    }
    /// Returns whether a frame is due. Never invalidates when nothing moves.
    pub fn tick_demand(
        &mut self,
        now: Instant,
        demand: MotionDemand,
        visible: bool,
        max_fps: u32,
        motion: bool,
    ) -> bool {
        if !visible || !motion || (!demand.fast() && demand.blink.is_none()) {
            self.next = None;
            self.phase = demand.footer;
            self.fast = false;
            self.demand = None;
            return false;
        }
        let previous = self.demand.replace(demand);
        if demand.fast() {
            let step = Duration::from_secs_f64(1.0 / f64::from(max_fps.clamp(1, 10)));
            if self.phase != demand.footer || self.next.is_none() || !self.fast {
                self.phase = demand.footer;
                self.fast = true;
                self.origin = now;
                self.next = Some(now + step);
                return true;
            }
            if self.next.is_some_and(|deadline| now >= deadline) {
                self.next = Some(now + step);
                return true;
            }
            return false;
        }
        // Quiet: only the heading blinks. Wake on the section's own second
        // boundary so blink and elapsed seconds share one frame per second.
        let origin = demand.blink.expect("quiet demand has a blink origin");
        let boundary = origin
            + Duration::from_secs(
                now.saturating_duration_since(origin)
                    .as_secs()
                    .saturating_add(1),
            );
        let restarted = self.fast
            || self.next.is_none()
            || previous.and_then(|previous| previous.blink) != Some(origin);
        self.phase = demand.footer;
        self.fast = false;
        if restarted {
            self.next = Some(boundary);
            return false;
        }
        if self.next.is_some_and(|deadline| now >= deadline) {
            self.next = Some(boundary);
            return true;
        }
        false
    }
    /// The conversation spinner glyph for this frame, if it may move.
    pub fn spinner(&self, now: Instant) -> Option<&'static str> {
        self.demand.filter(|demand| demand.spinner)?;
        let tenths = now.saturating_duration_since(self.origin).as_millis() / 100;
        Some(rows::spinner_frame(tenths as usize))
    }
    /// Whether the owned-work heading mark is in its dim half-period.
    /// At most one transition per second, on the section's seconds boundary.
    pub fn blink_dim(&self, now: Instant) -> bool {
        self.demand
            .and_then(|demand| demand.blink)
            .is_some_and(|origin| now.saturating_duration_since(origin).as_secs() % 2 == 1)
    }
    /// Footer decorations freeze with the other regions when motion is off.
    pub fn footer_moves(&self) -> bool {
        self.demand.is_some()
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Passes a supplied frame timestamp to the animation fixture"
    )]
    pub fn spans(&self, phase: ActivityPhase, base: Style, now: Instant) -> Vec<Span<'static>> {
        self.spans_localized(phase, base, now, UiLanguage::Ja)
    }
    pub fn spans_localized(
        &self,
        phase: ActivityPhase,
        base: Style,
        now: Instant,
        language: UiLanguage,
    ) -> Vec<Span<'static>> {
        let text = format!("{} {}", phase_marker(phase), phase_label(phase, language));
        let elapsed = now.saturating_duration_since(self.origin).as_secs_f64();
        let motion = if self.footer_moves() {
            phase_motion(phase)
        } else {
            Motion::Still
        };
        match motion {
            Motion::Still => vec![Span::styled(text, base)],
            Motion::Pulse => {
                let level = (1.0 + (elapsed * std::f64::consts::PI).sin()) / 2.0;
                vec![
                    Span::styled(
                        phase_marker(phase).to_owned(),
                        base.fg(theme::activity_pulse(level)),
                    ),
                    Span::styled(format!(" {}", phase_label(phase, language)), base),
                ]
            }
            Motion::Shimmer => {
                let length = text.chars().count();
                let head = ((elapsed / 1.2) * (length + 4) as f64) as usize % (length + 4);
                text.chars()
                    .enumerate()
                    .map(|(index, ch)| {
                        let distance = index.abs_diff(head);
                        Span::styled(
                            ch.to_string(),
                            base.fg(if distance <= 1 {
                                theme::EMPHASIS
                            } else if distance <= 3 {
                                theme::ACTIVITY_HIGHLIGHT
                            } else {
                                theme::ACCENT
                            }),
                        )
                    })
                    .collect()
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_display_is_bilingual_without_changing_phase_or_motion() {
        let now = crate::test_clock::std_now();
        let animation = Animation::new(now);
        for phase in [
            ActivityPhase::Idle,
            ActivityPhase::Sending,
            ActivityPhase::Reflecting,
            ActivityPhase::Preparing,
            ActivityPhase::AwaitingModel,
            ActivityPhase::Retrying,
            ActivityPhase::Receiving,
            ActivityPhase::Tools,
            ActivityPhase::Running,
            ActivityPhase::Waiting,
            ActivityPhase::Background,
            ActivityPhase::Continuing,
            ActivityPhase::Stopping,
            ActivityPhase::Recovery,
            ActivityPhase::Failed,
            ActivityPhase::Stopped,
            ActivityPhase::Completed,
        ] {
            let before = (
                crate::animation::phase_label(phase, UiLanguage::Ja),
                phase_motion(phase),
                phase.is_active(),
            );
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let shown = animation
                    .spans_localized(phase, Style::default(), now, language)
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>();
                assert!(shown.contains(phase_label(phase, language)));
            }
            assert_eq!(
                (
                    crate::animation::phase_label(phase, UiLanguage::Ja),
                    phase_motion(phase),
                    phase.is_active()
                ),
                before
            );
        }
    }
    #[test]
    fn animation_is_bounded_and_stops_without_changing_text() {
        let now = crate::test_clock::std_now();
        let mut animation = Animation::new(now);
        assert!(!animation.tick(now, ActivityPhase::Idle, true, 30));
        assert!(animation.tick(now, ActivityPhase::AwaitingModel, true, 30));
        assert!(!animation.tick(
            now + Duration::from_millis(50),
            ActivityPhase::AwaitingModel,
            true,
            30
        ));
        assert!(animation.tick(
            now + Duration::from_millis(100),
            ActivityPhase::AwaitingModel,
            true,
            30
        ));
        let a = animation.spans(ActivityPhase::AwaitingModel, Style::default(), now);
        let b = animation.spans(
            ActivityPhase::AwaitingModel,
            Style::default(),
            now + Duration::from_millis(600),
        );
        assert_eq!(
            a.iter().map(|s| s.content.as_ref()).collect::<String>(),
            b.iter().map(|s| s.content.as_ref()).collect::<String>()
        );
        assert_ne!(a, b);
        assert!(!animation.tick(
            now + Duration::from_secs(1),
            ActivityPhase::AwaitingModel,
            false,
            30
        ));
        assert!(!animation.tick(
            now + Duration::from_secs(2),
            ActivityPhase::Completed,
            true,
            30
        ));
    }
    #[test]
    fn one_clock_serves_spinner_and_blink_and_switches_to_quiet_seconds() {
        let now = crate::test_clock::std_now();
        let origin = now - Duration::from_millis(300);
        let mut animation = Animation::new(now);
        let spinner = MotionDemand {
            footer: ActivityPhase::Background,
            spinner: true,
            blink: Some(origin),
        };
        let mut frames = Vec::new();
        for tick in 0..=40u64 {
            let at = now + Duration::from_millis(tick * 25);
            if animation.tick_demand(at, spinner, true, 60, true) {
                frames.push(at);
            }
        }
        // Spinner alone (still footer) uses the same <=10fps step.
        assert_eq!(frames.len(), 11);
        assert!(
            frames
                .windows(2)
                .all(|w| w[1] - w[0] >= Duration::from_millis(100))
        );
        let glyphs = frames
            .iter()
            .filter_map(|at| animation.spinner(*at))
            .collect::<std::collections::BTreeSet<_>>();
        assert!(glyphs.len() > 1);
        // Turn ends: only the heading remains, on the origin's second boundary.
        let quiet = MotionDemand {
            spinner: false,
            ..spinner
        };
        let start = now + Duration::from_millis(1_050);
        assert!(!animation.tick_demand(start, quiet, true, 60, true));
        assert_eq!(animation.spinner(start), None);
        let mut due = Vec::new();
        for tick in 1..=200u64 {
            let at = start + Duration::from_millis(tick * 25);
            if animation.tick_demand(at, quiet, true, 60, true) {
                due.push(at.saturating_duration_since(origin).as_millis() % 1000);
            }
        }
        assert_eq!(due.len(), 5, "{due:?}");
        assert!(due.iter().all(|offset| *offset < 25), "{due:?}");
        // Nothing moving: no deadline at all.
        let idle = MotionDemand::still(ActivityPhase::Completed);
        for tick in 0..100u64 {
            assert!(!animation.tick_demand(
                start + Duration::from_secs(10 + tick),
                idle,
                true,
                60,
                true
            ));
        }
        assert!(!animation.blink_dim(start + Duration::from_secs(11)));
    }
}
