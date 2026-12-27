//! Display facts and a local animation clock. No lifecycle writes, I/O or tasks.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "activity/timing_tests.rs"]
mod timing_tests;
use crate::activity_clock::PhaseClock;
use crate::animation::phase_label;
use crate::presentation::messages::Message;
use shellboy_protocol::startup::UiLanguage;
use std::time::{Duration, Instant};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::activity_model::AutomaticCompactionSnapshot;
use crate::activity_model::FooterText;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::activity_model::retry_label;
use shellboy_protocol::activity::ActivityPhase;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use shellboy_protocol::activity::AutomaticRetrySnapshot;
pub(crate) fn count_label(count: u64, capped: bool, language: UiLanguage) -> String {
    match (language, capped) {
        (UiLanguage::En, true) => format!("at least {count}"),
        (UiLanguage::En, false) => count.to_string(),
        (UiLanguage::Ja, true) => format!("{count}件以上"),
        (UiLanguage::Ja, false) => format!("{count}件"),
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct ActivityView<F> {
    pub snapshot: Option<crate::activity_model::ActivitySnapshot<F>>,
    epoch: Option<u64>,
    received_attempt: Option<String>,
    receive: Option<ReceiveObservation>,
    early_receive: Option<ReceiveObservation>,
    clock: Option<ObservedClock>,
    phase_clock: Option<PhaseClock>,
    request_clock: Option<PhaseClock>,
}
impl<F: PartialEq> ActivityView<F> {
    pub(super) fn retained_bytes(&self, filter_bytes: impl Fn(&F) -> usize) -> usize {
        use super::view::{opt_string_bytes, string_vec_bytes};
        opt_string_bytes(&self.received_attempt)
            + [&self.receive, &self.early_receive]
                .into_iter()
                .flatten()
                .map(|observed| observed.attempt.capacity())
                .sum::<usize>()
            + self
                .phase_clock
                .as_ref()
                .map_or(0, PhaseClock::retained_bytes)
            + self
                .request_clock
                .as_ref()
                .map_or(0, PhaseClock::retained_bytes)
            + self.snapshot.as_ref().map_or(0, |s| {
                [
                    &s.revisit,
                    &s.run_id,
                    &s.turn_id,
                    &s.attempt_id,
                    &s.timing.attempt_started_at,
                    &s.timing.tool_started_at,
                ]
                .into_iter()
                .map(opt_string_bytes)
                .sum::<usize>()
                    + s.live_work
                        .as_ref()
                        .map_or(0, crate::live_work_model::LiveWorkSnapshot::retained_bytes)
                    + s.automatic_compaction
                        .as_ref()
                        .map_or(0, |c| c.started_at.capacity())
                    + s.recovery.as_ref().map_or(0, |r| {
                        r.message.capacity()
                            + r.auth
                                .as_ref()
                                .map_or(0, |auth| opt_string_bytes(&auth.connection))
                            + string_vec_bytes(&r.guidance)
                            + opt_string_bytes(&r.stop_reason)
                            + r.content_filter.as_ref().map_or(0, &filter_bytes)
                    })
            })
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    pub fn accept(
        &mut self,
        epoch: u64,
        snapshot: crate::activity_model::ActivitySnapshot<F>,
    ) -> bool {
        self.accept_at(epoch, snapshot, crate::test_clock::std_now())
    }
    pub fn accept_at(
        &mut self,
        epoch: u64,
        snapshot: crate::activity_model::ActivitySnapshot<F>,
        at: Instant,
    ) -> bool {
        if self.epoch.is_some_and(|current| epoch < current) {
            return false;
        }
        self.epoch = Some(epoch);
        if self.snapshot.as_ref().is_none_or(|previous| {
            previous.run_id != snapshot.run_id || previous.turn_id != snapshot.turn_id
        }) {
            self.clock = None;
        }
        if snapshot.turn_in_progress && snapshot.run_id.is_some() && snapshot.turn_id.is_some() {
            self.clock
                .get_or_insert_with(|| ObservedClock::new(at))
                .observe(at, true);
        } else if let Some(clock) = &mut self.clock {
            clock.observe(at, false);
        }
        let may_be_pre_inflight = matches!(
            snapshot.phase,
            ActivityPhase::AwaitingModel | ActivityPhase::Preparing | ActivityPhase::Running
        );
        if !may_be_pre_inflight && snapshot.attempt_id == self.received_attempt {
            self.received_attempt = None;
        }
        if snapshot.phase == ActivityPhase::AwaitingModel {
            if self
                .early_receive
                .as_ref()
                .is_some_and(|r| Some(&r.attempt) == snapshot.attempt_id.as_ref())
            {
                self.receive = self.early_receive.take();
                self.received_attempt = snapshot.attempt_id.clone();
            }
            if let Some(attempt) = &snapshot.attempt_id {
                if self
                    .receive
                    .as_ref()
                    .is_none_or(|receive| receive.attempt != *attempt)
                {
                    self.receive = Some(ReceiveObservation {
                        attempt: attempt.clone(),
                        observed_at: at,
                        first_at: at,
                        received: false,
                    });
                }
            } else {
                self.receive = None;
            }
        } else if !may_be_pre_inflight
            && self
                .receive
                .as_ref()
                .is_some_and(|r| snapshot.attempt_id.as_deref() == Some(&r.attempt))
        {
            self.receive = None;
        }
        let changed = self.snapshot.as_ref() != Some(&snapshot);
        self.snapshot = Some(snapshot);
        self.refresh_phase_clocks(at);
        changed
    }
    pub fn unavailable_at(&mut self, epoch: u64, at: Instant) -> bool {
        if self.epoch.is_some_and(|current| epoch < current) {
            return false;
        }
        self.epoch = Some(epoch);
        self.phase_clock = None;
        self.request_clock = None;
        self.early_receive = None;
        let had_receive = self.receive.take().is_some();
        if let Some(clock) = &mut self.clock {
            let running = clock.running;
            clock.observe(at, false);
            running || had_receive
        } else {
            had_receive
        }
    }
    pub fn advance_clock(&mut self, at: Instant) {
        if let Some(age) = &mut self.phase_clock {
            age.commit(at);
        }
        if let Some(age) = &mut self.request_clock {
            age.commit(at);
        }

        if let Some(clock) = &mut self.clock
            && clock.running
        {
            clock.observe(at, true);
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub fn displayed_elapsed_ms(&self) -> Option<u64> {
        self.clock
            .as_ref()
            .map(|clock| clock.elapsed.as_millis().min(u64::MAX as u128) as u64)
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    pub fn elapsed_ms(&self, at: Instant) -> Option<u64> {
        self.clock
            .as_ref()
            .map(|clock| clock.elapsed_at(at).as_millis().min(u64::MAX as u128) as u64)
    }
    pub fn stream(&mut self, attempt: &str) {
        self.receive_at(attempt, Instant::now());
    }

    /// Headers and any body bytes are liveness observations, not assistant text.
    /// Keep one candidate when an observation precedes its saved projection.
    pub fn receive_at(&mut self, attempt: &str, at: Instant) -> bool {
        if let Some(snapshot) = &self.snapshot {
            if matches!(
                snapshot.phase,
                ActivityPhase::AwaitingModel | ActivityPhase::Preparing | ActivityPhase::Running
            ) {
                if snapshot.attempt_id.is_some() && snapshot.attempt_id.as_deref() != Some(attempt)
                {
                    // Retain one candidate without demoting the currently observed attempt.
                    match &mut self.early_receive {
                        Some(r) if r.attempt == attempt => {
                            r.first_at = r.first_at.min(at);
                            r.observed_at = r.observed_at.max(at);
                        }
                        Some(r) if r.observed_at > at => {}
                        _ => {
                            self.early_receive = Some(ReceiveObservation {
                                attempt: attempt.into(),
                                first_at: at,
                                observed_at: at,
                                received: true,
                            })
                        }
                    }
                    return false;
                }
            } else if snapshot.attempt_id.as_deref() == Some(attempt) {
                return false;
            }
        }
        let was_visible = self.receive_gap_note(at).is_some();
        match &mut self.receive {
            Some(receive) if receive.attempt == attempt => {
                receive.observed_at = receive.observed_at.max(at);
                if !receive.received {
                    receive.first_at = at;
                }
                receive.received = true;
            }
            _ => {
                self.receive = Some(ReceiveObservation {
                    attempt: attempt.into(),
                    observed_at: at,
                    first_at: at,
                    received: true,
                })
            }
        }
        let before = self.phase();
        let before_secondary = self.secondary_phase();
        self.received_attempt = Some(attempt.into());
        self.refresh_phase_clocks(at);
        was_visible || before != self.phase() || before_secondary != self.secondary_phase()
    }

    fn refresh_phase_clocks(&mut self, at: Instant) {
        let phase = self.phase();
        let receive = self.receive.as_ref().map(|r| (r.first_at, r.received));
        let previous = self.phase_clock.take();
        let request = self.request_clock.take();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        self.phase_clock = PhaseClock::for_phase(snapshot, receive, phase, previous, at);
        if snapshot.phase == ActivityPhase::AwaitingModel {
            let phase =
                if snapshot.attempt_id.is_some() && self.received_attempt == snapshot.attempt_id {
                    ActivityPhase::Receiving
                } else {
                    ActivityPhase::AwaitingModel
                };
            self.request_clock = PhaseClock::for_phase(snapshot, receive, phase, request, at);
        }
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    pub fn phase_time_note(&self, at: Instant) -> Option<String> {
        self.phase_time_note_localized(at, UiLanguage::Ja)
    }
    pub fn phase_time_note_localized(&self, at: Instant, language: UiLanguage) -> Option<String> {
        self.phase_clock
            .as_ref()
            .map(|clock| clock.note_localized(at, language))
    }
    pub fn secondary_phase(&self) -> Option<ActivityPhase> {
        let s = self.snapshot.as_ref()?;
        (self.phase() == ActivityPhase::Tools && s.phase == ActivityPhase::AwaitingModel).then(
            || {
                if s.attempt_id.is_some() && self.received_attempt == s.attempt_id {
                    ActivityPhase::Receiving
                } else {
                    ActivityPhase::AwaitingModel
                }
            },
        )
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    pub fn secondary_note(&self, at: Instant) -> Option<String> {
        self.secondary_note_localized(at, UiLanguage::Ja)
    }
    pub fn secondary_note_localized(&self, at: Instant, language: UiLanguage) -> Option<String> {
        let phase = self.secondary_phase()?;
        Some(crate::ui::text_width::glyphs::formatted!(
            "{} · {}",
            "{} | {}",
            phase_label(phase, language),
            self.request_clock.as_ref().map_or_else(
                || FooterText::UnknownAge.localized(language).to_owned(),
                |clock| clock.note_localized(at, language)
            )
        ))
    }

    pub fn receive_gap_note(&self, now: Instant) -> Option<String> {
        self.receive_gap_note_localized(now, UiLanguage::Ja)
    }
    pub fn receive_gap_note_localized(&self, now: Instant, language: UiLanguage) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let receive = self.receive.as_ref()?;
        if snapshot.phase != ActivityPhase::AwaitingModel
            || snapshot.attempt_id.as_deref() != Some(receive.attempt.as_str())
        {
            return None;
        }
        let seconds = now.saturating_duration_since(receive.observed_at).as_secs();
        if seconds < 30 {
            return None;
        }
        let elapsed = Message::Elapsed {
            ms: seconds.saturating_mul(1000),
            decimal: false,
        }
        .render(language);
        Some(match (language, receive.received) {
            (UiLanguage::En, true) => format!("{elapsed} since last receive"),
            (UiLanguage::En, false) => {
                format!("Waiting to receive for {elapsed} (observed on this screen)")
            }
            (UiLanguage::Ja, true) => format!("最後の受信から{elapsed}"),
            (UiLanguage::Ja, false) => format!("受信待ち{elapsed}（画面の観測開始から）"),
        })
    }

    pub fn phase(&self) -> ActivityPhase {
        let Some(snapshot) = &self.snapshot else {
            return ActivityPhase::Idle;
        };
        if snapshot.tool_running
            && matches!(
                snapshot.phase,
                ActivityPhase::AwaitingModel
                    | ActivityPhase::Running
                    | ActivityPhase::Retrying
                    | ActivityPhase::Tools
            )
        {
            return ActivityPhase::Tools;
        }
        if snapshot.phase == ActivityPhase::AwaitingModel
            && snapshot.attempt_id.is_some()
            && snapshot.attempt_id == self.received_attempt
        {
            ActivityPhase::Receiving
        } else {
            snapshot.phase
        }
    }
}

/// One visible attempt only; timestamps are monotonic UI observations.
#[derive(Clone, Debug)]
struct ReceiveObservation {
    attempt: String,
    observed_at: Instant,
    first_at: Instant,
    received: bool,
}

/// One local observation interval accumulator, never a persisted Turn duration.
#[derive(Clone, Debug)]
struct ObservedClock {
    elapsed: Duration,
    observed_at: Instant,
    running: bool,
}
impl ObservedClock {
    fn new(at: Instant) -> Self {
        Self {
            elapsed: Duration::ZERO,
            observed_at: at,
            running: false,
        }
    }
    fn observe(&mut self, at: Instant, running: bool) {
        let at = at.max(self.observed_at);
        if self.running {
            self.elapsed = self
                .elapsed
                .saturating_add(at.duration_since(self.observed_at));
        }
        self.observed_at = at;
        self.running = running;
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn elapsed_at(&self, at: Instant) -> Duration {
        self.elapsed.saturating_add(if self.running {
            at.saturating_duration_since(self.observed_at)
        } else {
            Duration::ZERO
        })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_compaction_labels_use_the_shared_separator() {
        use crate::ui::text_width;
        let activity = AutomaticCompactionSnapshot {
            input_tokens: 203000,
            threshold: 200000,
            started_at: "2026-11-02T10:00:00Z".into(),
        };
        for (policy, separator) in [(Some(1), " · "), (Some(2), " | "), (None, " | ")] {
            text_width::set_terminal_width(policy);
            assert_eq!(
                activity.label_localized(UiLanguage::Ja),
                format!("自動圧縮中{separator}入力 203000 / 閾値 200000")
            );
            assert_eq!(
                activity.label_localized(UiLanguage::En),
                format!("Auto-compacting{separator}Input 203000 / threshold 200000")
            );
        }
        text_width::clear_terminal_width();
    }

    #[test]
    fn missing_end_time_keeps_legacy_japanese_and_has_english_display() {
        let label = FooterText::EndedUnknown;
        assert_eq!(label.key(), "ui.activity.ended_unknown");
        assert_eq!(label.text(), crate::presentation::TIME_TEXT[3].1);
        assert_eq!(label.localized(UiLanguage::Ja), label.text());
        assert_eq!(label.localized(UiLanguage::En), "End time unavailable");
    }

    #[test]
    fn activity_markers_and_retry_text_follow_measured_width() {
        use crate::animation::phase_marker;
        use crate::ui::text_width::{self, UnicodeWidthStr};
        let retry = AutomaticRetrySnapshot {
            number: 1,
            limit: 3,
            delay_ms: 1500,
            partial_response_discarded: true,
            possible_duplicate_charge: true,
            reason: None,
        };
        for (policy, stopped, idle, active, separator) in [
            (Some(1), "■", "·", "●", " · "),
            (Some(2), "#", "|", "*", " | "),
            (None, "#", "|", "*", " | "),
        ] {
            text_width::set_terminal_width(policy);
            assert_eq!(phase_marker(ActivityPhase::Stopped), stopped);
            assert_eq!(phase_marker(ActivityPhase::Idle), idle);
            assert_eq!(phase_marker(ActivityPhase::Running), active);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let text = retry_label(&retry, language);
                let separators = if language == UiLanguage::Ja { 3 } else { 2 };
                assert_eq!(
                    text.matches(separator).count(),
                    separators,
                    "{policy:?} {language:?}: {text}"
                );
                assert!(text.contains("1/3"), "{text}");
                assert!(text.width() <= 120, "{text}");
            }
        }
        text_width::clear_terminal_width();
    }
    fn awaiting(
        attempt: &str,
    ) -> crate::activity_model::ActivitySnapshot<crate::ui::test_host::FilterFacts> {
        crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            run_id: Some("run".into()),
            turn_id: Some("turn".into()),
            attempt_id: Some(attempt.into()),
            phase: ActivityPhase::AwaitingModel,
            turn_in_progress: true,
            ..Default::default()
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn receive_gap_tracks_headers_and_bytes_without_inventing_text_progress() {
        let at = crate::test_clock::std_now();
        let mut view = ActivityView::default();
        view.accept_at(1, awaiting("a"), at);
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(29)), None);
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(30))
                .as_deref(),
            Some("受信待ち30秒（画面の観測開始から）")
        );
        // Header arrival, then keepalive/comment/partial-frame bytes use the
        // same transport observation; neither is an assistant text delta.
        assert!(view.receive_at("a", at + Duration::from_secs(31)));
        // #85: header/body liveness changes transport phase, not text progress.
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(60)), None);
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(61))
                .as_deref(),
            Some("最後の受信から30秒")
        );
        assert!(view.receive_at("a", at + Duration::from_secs(62)));
        view.receive_at("a", at + Duration::from_secs(12));
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(91)),
            None,
            "late delivery cannot reverse the last receipt"
        );
        view.stream("a");
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(92))
                .as_deref(),
            Some("最後の受信から30秒")
        );
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn receive_gap_is_attempt_scoped_and_resets_on_terminal_or_lost_observation() {
        let at = crate::test_clock::std_now();
        let mut view = ActivityView::default();
        // Transport headers may race the saved inflight projection.
        view.receive_at("a", at);
        view.accept_at(1, awaiting("a"), at + Duration::from_secs(10));
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(30))
                .as_deref(),
            Some("最後の受信から30秒")
        );
        assert!(!view.receive_at("old", at + Duration::from_secs(31)));
        view.accept_at(2, awaiting("b"), at + Duration::from_secs(40));
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(69)), None);
        view.receive_at("a", at + Duration::from_secs(70));
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(70))
                .as_deref(),
            Some("受信待ち30秒（画面の観測開始から）")
        );
        assert!(!view.accept_at(1, awaiting("a"), at + Duration::from_secs(75)));
        view.unavailable_at(2, at + Duration::from_secs(80));
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(999)), None);
        view.accept_at(3, awaiting("b"), at + Duration::from_secs(1000));
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(1029)), None);
        view.accept_at(
            4,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Completed,
                ..awaiting("b")
            },
            at + Duration::from_secs(1030),
        );
        view.receive_at("b", at + Duration::from_secs(1040));
        assert_eq!(view.receive_gap_note(at + Duration::from_secs(9999)), None);
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn retry_wait_clears_receive_gap_and_new_attempt_restarts_observation() {
        let at = crate::test_clock::std_now();
        let mut view = ActivityView::default();
        view.accept_at(1, awaiting("first"), at);
        view.receive_at("first", at);
        assert!(
            view.receive_gap_note(at + Duration::from_secs(40))
                .is_some()
        );
        let retry = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            phase: ActivityPhase::Retrying,
            automatic_retry: Some(AutomaticRetrySnapshot {
                number: 1,
                limit: 2,
                ..Default::default()
            }),
            ..awaiting("first")
        };
        view.accept_at(2, retry, at + Duration::from_secs(41));
        assert_eq!(view.phase(), ActivityPhase::Retrying);
        assert!(
            view.receive_gap_note(at + Duration::from_secs(500))
                .is_none()
        );
        assert!(!view.receive_at("first", at + Duration::from_secs(42)));
        view.stream("first");
        assert_eq!(view.phase(), ActivityPhase::Retrying);
        view.accept_at(3, awaiting("next"), at + Duration::from_secs(43));
        assert_eq!(view.phase(), ActivityPhase::AwaitingModel);
        assert!(!view.receive_at("first", at + Duration::from_secs(44)));
        assert!(
            view.receive_gap_note(at + Duration::from_secs(72))
                .is_none()
        );
        assert_eq!(
            view.receive_gap_note(at + Duration::from_secs(73))
                .as_deref(),
            Some("受信待ち30秒（画面の観測開始から）")
        );
        view.accept_at(
            4,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Completed,
                turn_in_progress: false,
                ..awaiting("next")
            },
            at + Duration::from_secs(74),
        );
        assert_eq!(view.phase(), ActivityPhase::Completed);
        assert!(!view.phase().is_active());
        assert!(
            view.receive_gap_note(at + Duration::from_secs(900))
                .is_none()
        );
        assert!(!view.accept_at(2, awaiting("first"), at + Duration::from_secs(901)));
        assert_eq!(view.phase(), ActivityPhase::Completed);
    }

    #[test]
    fn first_chunk_before_a_new_attempt_projection_is_not_lost() {
        let mut view = ActivityView::default();
        view.accept(
            1,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Completed,
                ..Default::default()
            },
        );
        view.stream("new-attempt");
        assert_eq!(view.phase(), ActivityPhase::Completed);
        view.accept(
            2,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::AwaitingModel,
                attempt_id: Some("new-attempt".into()),
                ..Default::default()
            },
        );
        assert_eq!(view.phase(), ActivityPhase::Receiving);
    }
    #[test]
    fn only_the_current_inflight_attempt_can_be_receiving() {
        let mut view = ActivityView::default();
        let snapshot = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            attempt_id: Some("attempt".into()),
            phase: ActivityPhase::AwaitingModel,
            ..Default::default()
        };
        assert!(view.accept(4, snapshot.clone()));
        view.stream("old");
        assert_eq!(view.phase(), ActivityPhase::AwaitingModel);
        view.stream("attempt");
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        view.stream("old");
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        assert!(!view.accept(4, snapshot));
        assert_eq!(view.phase(), ActivityPhase::Receiving);
        view.accept(
            5,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Completed,
                ..Default::default()
            },
        );
        view.stream("attempt");
        assert_eq!(view.phase(), ActivityPhase::Completed);
        assert!(!view.accept(
            3,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Running,
                ..Default::default()
            }
        ));
        assert_eq!(view.phase(), ActivityPhase::Completed);
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn turn_observation_clock_pauses_without_inventing_unobserved_or_restart_time() {
        let at = crate::test_clock::std_now();
        let active = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            run_id: Some("r".into()),
            turn_id: Some("u".into()),
            phase: ActivityPhase::Running,
            turn_in_progress: true,
            ..Default::default()
        };
        let mut view = ActivityView::default();
        view.accept_at(1, active.clone(), at);
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(133)),
            Some(133_000)
        );
        let recovery = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            phase: ActivityPhase::Recovery,
            turn_in_progress: false,
            ..active.clone()
        };
        view.accept_at(1, recovery, at + Duration::from_secs(133));
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(999)),
            Some(133_000)
        );
        assert!(!view.accept_at(0, active.clone(), at + Duration::from_secs(999)));
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(1000)),
            Some(133_000)
        );
        view.accept_at(2, active.clone(), at + Duration::from_secs(2000));
        view.unavailable_at(2, at + Duration::from_secs(2007));
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(9000)),
            Some(140_000)
        );
        let background =
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                phase: ActivityPhase::Background,
                turn_in_progress: false,
                ..active.clone()
            };
        view.accept_at(2, background.clone(), at + Duration::from_secs(9000));
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(10_000)),
            Some(140_000)
        );
        let mut restarted = ActivityView::default();
        restarted.accept_at(2, background, at);
        assert_eq!(restarted.elapsed_ms(at + Duration::from_secs(100)), None);
        view.accept_at(
            3,
            crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                turn_id: Some("new".into()),
                ..active
            },
            at + Duration::from_secs(10_000),
        );
        assert_eq!(
            view.elapsed_ms(at + Duration::from_secs(10_001)),
            Some(1000)
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn delayed_observation_timestamps_never_double_count_or_reverse_time() {
        let at = crate::test_clock::std_now();
        let active = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            run_id: Some("r".into()),
            turn_id: Some("u".into()),
            phase: ActivityPhase::Running,
            turn_in_progress: true,
            ..Default::default()
        };
        let mut view = ActivityView::default();
        view.accept_at(1, active.clone(), at);
        view.accept_at(1, active.clone(), at + Duration::from_secs(10));
        view.accept_at(1, active, at + Duration::from_secs(2));
        assert_eq!(view.elapsed_ms(at + Duration::from_secs(10)), Some(10_000));
        assert_eq!(view.elapsed_ms(at + Duration::from_secs(12)), Some(12_000));
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies or projects activity samples whose age and phase are driven by fixture data"
    )]
    fn late_resume_after_observation_loss_cannot_count_the_same_interval_twice() {
        let at = crate::test_clock::std_now();
        let active = crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
            run_id: Some("r".into()),
            turn_id: Some("u".into()),
            phase: ActivityPhase::Running,
            turn_in_progress: true,
            ..Default::default()
        };
        let mut view = ActivityView::default();
        view.accept_at(1, active.clone(), at);
        view.unavailable_at(1, at + Duration::from_secs(10));
        view.accept_at(1, active, at + Duration::from_secs(2));
        assert_eq!(view.elapsed_ms(at + Duration::from_secs(12)), Some(12_000));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "activity/i18n_tests.rs"]
mod i18n_tests;
