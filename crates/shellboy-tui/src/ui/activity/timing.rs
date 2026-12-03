//! UI phase anchors only; no scheduler, persistence or I/O.
use crate::{
    activity_model::{ActivitySnapshot, FooterText},
    presentation::messages::Message,
};
use shellboy_protocol::{activity::ActivityPhase, startup::UiLanguage};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct PhaseClock {
    key: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        ActivityPhase,
    ),
    anchor: Option<String>,
    at: Instant,
    committed_at: Instant,
    base: Option<Duration>,
    observed: bool,
}
impl PhaseClock {
    pub fn retained_bytes(&self) -> usize {
        [&self.key.0, &self.key.1, &self.key.2]
            .into_iter()
            .flatten()
            .map(String::capacity)
            .sum()
    }

    pub fn for_phase<F>(
        snapshot: &ActivitySnapshot<F>,
        receive: Option<(Instant, bool)>,
        phase: ActivityPhase,
        previous: Option<Self>,
        at: Instant,
    ) -> Option<Self> {
        if !phase.is_active() {
            return None;
        }
        let attempt = (phase != ActivityPhase::Tools)
            .then(|| snapshot.attempt_id.clone())
            .flatten();
        let key = (
            snapshot.run_id.clone(),
            snapshot.turn_id.clone(),
            attempt,
            if phase == ActivityPhase::Tools {
                None
            } else {
                snapshot.timing.generation
            },
            phase,
        );
        let anchor = if matches!(phase, ActivityPhase::Preparing | ActivityPhase::Running) {
            snapshot
                .automatic_compaction
                .as_ref()
                .map(|auto| auto.started_at.clone())
        } else {
            None
        }
        .or_else(|| match phase {
            ActivityPhase::AwaitingModel => snapshot.timing.attempt_started_at.clone(),
            ActivityPhase::Tools => snapshot.timing.tool_started_at.clone(),
            _ => None,
        });
        if let Some(mut previous) = previous
            && previous.key == key
            && previous.anchor == anchor
            && !(phase == ActivityPhase::Receiving
                && previous.base.is_none()
                && receive.is_some_and(|(_, received)| received))
        {
            previous.commit(at);
            return Some(previous);
        }
        let observed = anchor.is_none();
        let (at, base) = if phase == ActivityPhase::Receiving {
            let first = receive.map_or(at, |(first, _)| first);
            (
                first,
                receive
                    .filter(|(_, received)| *received)
                    .map(|_| Duration::ZERO),
            )
        } else if let Some(saved) = &anchor {
            let base = chrono::DateTime::parse_from_rfc3339(saved)
                .ok()
                .zip(snapshot.timing.wall_at)
                .and_then(|(start, wall)| wall.signed_duration_since(start).to_std().ok());
            (at, base)
        } else {
            (at, Some(Duration::ZERO))
        };
        Some(Self {
            key,
            anchor,
            at,
            committed_at: at,
            base,
            observed,
        })
    }
    pub fn commit(&mut self, at: Instant) {
        self.committed_at = self.committed_at.max(at);
    }
    pub fn note_localized(&self, now: Instant, language: UiLanguage) -> String {
        let now = now.max(self.committed_at);
        match self.base {
            Some(base) => {
                let elapsed = Message::Elapsed {
                    ms: base
                        .saturating_add(now.saturating_duration_since(self.at))
                        .as_secs()
                        .saturating_mul(1000),
                    decimal: false,
                }
                .render(language);
                match (language, self.observed) {
                    (UiLanguage::En, true) => format!("Observed {elapsed}"),
                    (UiLanguage::Ja, true) => format!("観測 {elapsed}"),
                    (_, false) => elapsed,
                }
            }
            None => FooterText::UnknownAge.localized(language).into(),
        }
    }
}
