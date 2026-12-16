//! Coalesced change signals for background maintenance requesters (#171).
//!
//! Producers mark a kind after their commit. The maintenance requester takes
//! the marked set and runs only those kinds until each reports no progress,
//! then waits for the next mark or a data-derived deadline. There is no
//! periodic timer. Startup marks every kind once; an explicit
//! `storage collect` marks every storage kind; and `require_capacity`
//! marks every storage kind when it observes the logical cap, so a missed
//! producer signal cannot let storage grow past the cap unnoticed.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Work {
    /// Operation receipts: pressure from reservations near the limit.
    Receipts = 1 << 0,
    /// Raw shell output: a terminal execution saved output.
    Raw = 1 << 1,
    /// History reachability: a Thread was deleted.
    History = 1 << 2,
    /// Submitted draft copies: a submission was admitted or cancelled.
    Drafts = 1 << 3,
    /// Summary cache parts whose sources were deleted.
    SummaryCache = 1 << 4,
    /// Index vectors of deleted sources.
    IndexSources = 1 << 5,
    /// Inactive index spaces: a space was deactivated.
    InactiveSpaces = 1 << 6,
    /// Managed clipboard images: an image was saved or released.
    Managed = 1 << 7,
    /// Ended Runs whose own deliveries and shell events are retained (#170):
    /// processed per Run through indexed lookups, from `Signals::run_ended`.
    EndedRuns = 1 << 8,
    /// The full event-retention sweep for rows that predate this owner:
    /// startup, explicit `storage collect`, or an ended-Run queue overflow.
    EventBacklog = 1 << 9,
    /// Durable pending replies are rechecked after terminal commits and startup.
    ReplyOutcomes = 1 << 10,
    Schedule = 1 << 11,
    UsageLimitRetry = 1 << 12,
    /// Bounded cleanup of superseded, collected schedule/service executions.
    RawMarkers = 1 << 13,
    /// Runtime pins whose lease ended, and `creating` images of finished saves (#450).
    Pins = 1 << 14,
}

impl Work {
    pub const ALL: [Work; 15] = [
        Work::Receipts,
        Work::Raw,
        Work::History,
        Work::Drafts,
        Work::SummaryCache,
        Work::IndexSources,
        Work::InactiveSpaces,
        Work::Managed,
        Work::EndedRuns,
        Work::EventBacklog,
        Work::ReplyOutcomes,
        Work::Schedule,
        Work::UsageLimitRetry,
        Work::RawMarkers,
        Work::Pins,
    ];
    /// Source deletion makes derived data eligible as well.
    pub const DELETION: [Work; 3] = [Work::History, Work::SummaryCache, Work::IndexSources];
}

/// The set of kinds taken by one maintenance pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkSet(u32);
impl WorkSet {
    pub const fn from_works(works: &[Work]) -> Self {
        let mut set = Self(0);
        let mut i = 0;
        while i < works.len() {
            set.0 |= works[i] as u32;
            i += 1;
        }
        set
    }
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
    pub fn contains(self, work: Work) -> bool {
        self.0 & work as u32 != 0
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub fn insert(&mut self, work: Work) {
        self.0 |= work as u32;
    }
}

/// Ended Runs remembered for targeted retention. Beyond this, a full
/// backlog sweep replaces the per-Run work (bounded memory, no loss).
pub const ENDED_RUNS_CAPACITY: usize = 1024;

/// One coalescing bit per kind plus one wake permit, and the bounded queue of
/// ended Run ids. Bounded by `Work` and `ENDED_RUNS_CAPACITY`.
#[derive(Debug)]
pub struct Signals {
    dirty: AtomicU32,
    notify: Notify,
    ended_runs: std::sync::Mutex<std::collections::VecDeque<String>>,
    ended_runs_overflow: AtomicBool,
    /// Every mark since the last `take_seen`, never consumed by the loop.
    #[cfg(test)]
    seen: AtomicU32,
}

impl Default for Signals {
    /// Startup recomputation: every kind starts marked once.
    fn default() -> Self {
        let signals = Self {
            dirty: AtomicU32::new(0),
            notify: Notify::new(),
            ended_runs: std::sync::Mutex::default(),
            ended_runs_overflow: AtomicBool::new(false),
            #[cfg(test)]
            seen: AtomicU32::new(0),
        };
        signals.mark_all(&Work::ALL);
        signals
    }
}

impl Signals {
    /// Call only after the producing transaction committed.
    pub fn mark(&self, work: Work) {
        self.mark_all(&[work]);
    }
    pub fn mark_all(&self, works: &[Work]) {
        let bits = works.iter().fold(0, |bits, work| bits | *work as u32);
        #[cfg(test)]
        self.seen.fetch_or(bits, Ordering::AcqRel);
        self.dirty.fetch_or(bits, Ordering::AcqRel);
        self.notify.notify_one();
    }
    /// Producer tests: marks since the previous call, even if a running
    /// maintenance loop already took them.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub fn take_seen(&self) -> WorkSet {
        WorkSet(self.seen.swap(0, Ordering::AcqRel))
    }
    /// Call after a Run's terminal state committed: its own deliveries and
    /// shell events become eligible for targeted retention.
    pub fn run_ended(&self, run: &str) {
        self.mark(Work::ReplyOutcomes);
        let overflow = {
            let mut runs = self.ended_runs.lock().expect("ended runs");
            if runs.iter().any(|known| known == run) {
                false
            } else if runs.len() < ENDED_RUNS_CAPACITY {
                runs.push_back(run.to_owned());
                false
            } else {
                true
            }
        };
        if overflow {
            self.remember_ended_runs_overflow();
            self.mark(Work::EventBacklog);
        } else {
            self.mark(Work::EndedRuns);
        }
    }
    /// Ended Runs to process now; the caller re-queues the unfinished ones.
    pub fn take_ended_runs(&self) -> Vec<String> {
        self.ended_runs
            .lock()
            .expect("ended runs")
            .drain(..)
            .collect()
    }
    /// Re-queue Runs whose retention was deferred, ahead of newer ones.
    pub fn requeue_ended_runs(&self, runs: Vec<String>) {
        if runs.is_empty() {
            return;
        }
        self.restore_ended_runs(runs);
        self.mark(Work::EndedRuns);
    }
    /// Retain the unfinished IDs without synthesizing a retry mark.
    pub(crate) fn restore_ended_runs(&self, runs: Vec<String>) {
        let overflow = {
            let mut queue = self.ended_runs.lock().expect("ended runs");
            for run in runs.into_iter().rev() {
                if !queue.contains(&run) {
                    queue.push_front(run);
                }
            }
            let overflow = queue.len() > ENDED_RUNS_CAPACITY;
            queue.truncate(ENDED_RUNS_CAPACITY);
            overflow
        };
        if overflow {
            self.remember_ended_runs_overflow();
        }
    }
    fn remember_ended_runs_overflow(&self) {
        self.ended_runs_overflow.store(true, Ordering::Release);
    }
    pub(crate) fn claim_ended_runs_overflow(&self, eligible: bool) -> EndedRunsOverflow<'_> {
        EndedRunsOverflow {
            signals: self,
            pending: eligible && self.ended_runs_overflow.swap(false, Ordering::AcqRel),
        }
    }
    /// Take every marked kind; later marks are kept for the next pass.
    pub fn take(&self) -> WorkSet {
        WorkSet(self.dirty.swap(0, Ordering::AcqRel))
    }
    /// Put back kinds whose pass ended early (deferred or stopped).
    pub fn restore(&self, set: WorkSet) {
        if !set.is_empty() {
            self.dirty.fetch_or(set.0, Ordering::AcqRel);
        }
    }
    pub fn pending(&self) -> WorkSet {
        WorkSet(self.dirty.load(Ordering::Acquire))
    }
    /// Resolves after a mark; a mark before the wait is not lost (one permit).
    pub async fn changed(&self) {
        self.notify.notified().await;
    }
}

/// An independently triggered pass owns the overflow until the sweep completes.
pub(crate) struct EndedRunsOverflow<'a> {
    signals: &'a Signals,
    pub(crate) pending: bool,
}
impl Drop for EndedRunsOverflow<'_> {
    fn drop(&mut self) {
        if self.pending {
            self.signals.remember_ended_runs_overflow();
        }
    }
}

/// Time from now until a SQLite Julian-day instant; zero when already due.
pub fn until_julian(due: f64) -> std::time::Duration {
    let unix = (due - 2_440_587.5) * 86_400.0;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    std::time::Duration::try_from_secs_f64((unix - now).max(0.0))
        .unwrap_or(std::time::Duration::MAX)
}

/// Time from now until a UTC instant; zero when already due.
pub fn until(due: chrono::DateTime<chrono::Utc>) -> std::time::Duration {
    (due - chrono::Utc::now()).to_std().unwrap_or_default()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn marks_coalesce_and_survive_until_taken() {
        let signals = Signals::default();
        signals.take();
        assert!(signals.take().is_empty());
        signals.mark(Work::Raw);
        signals.mark(Work::Raw);
        signals.mark(Work::Managed);
        // The permit from before the wait is kept.
        signals.changed().await;
        let set = signals.take();
        assert!(set.contains(Work::Raw) && set.contains(Work::Managed));
        assert!(!set.contains(Work::History));
        signals.restore(set);
        assert_eq!(signals.pending(), set);
    }

    #[test]
    fn ended_runs_are_bounded_and_overflow_falls_back_to_the_backlog_sweep() {
        let signals = Signals::default();
        signals.take();
        for n in 0..ENDED_RUNS_CAPACITY {
            signals.run_ended(&format!("r{n}"));
        }
        signals.run_ended("r0");
        assert_eq!(signals.take(), {
            let mut set = WorkSet::default();
            set.insert(Work::EndedRuns);
            set.insert(Work::ReplyOutcomes);
            set
        });
        signals.run_ended("overflow");
        let work = signals.take();
        assert!(work.contains(Work::EventBacklog));
        // An aborted sweep returns the fact without restoring the wake.
        assert!(
            signals
                .claim_ended_runs_overflow(work.contains(Work::EventBacklog))
                .pending
        );
        assert!(signals.take().is_empty());
        let runs = signals.take_ended_runs();
        assert_eq!(runs.len(), ENDED_RUNS_CAPACITY);
        assert!(signals.take_ended_runs().is_empty());
        signals.run_ended("later");
        let work = signals.take();
        assert!(work.contains(Work::EndedRuns));
        assert!(!work.contains(Work::EventBacklog));
        {
            let mut sweep = signals.claim_ended_runs_overflow(work.contains(Work::EndedRuns));
            assert!(sweep.pending);
            sweep.pending = false;
        }
        assert!(!signals.claim_ended_runs_overflow(true).pending);
    }

    #[tokio::test]
    async fn restoring_failed_ended_runs_retains_overflow_without_a_mark_or_wake() {
        use futures_util::FutureExt;

        let signals = Signals::default();
        for n in 0..ENDED_RUNS_CAPACITY {
            signals.run_ended(&format!("r{n}"));
        }
        signals.take();
        signals.changed().await;
        signals.restore_ended_runs(vec!["unfinished".into()]);
        assert!(signals.take().is_empty());
        assert!(signals.changed().now_or_never().is_none());
        assert!(!signals.claim_ended_runs_overflow(false).pending);
        assert!(signals.claim_ended_runs_overflow(true).pending);
        signals.claim_ended_runs_overflow(true).pending = false;
        assert!(!signals.claim_ended_runs_overflow(true).pending);
    }

    #[test]
    fn startup_marks_every_kind_once() {
        let signals = Signals::default();
        let set = signals.take();
        assert!(Work::ALL.iter().all(|w| set.contains(*w)));
    }
}
