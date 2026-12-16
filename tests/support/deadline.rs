use std::{panic::Location, time::Duration};

pub const WATCHDOG: Duration = Duration::from_secs(60);

/// Synchronous fixtures use the same deadlock budget, never a speed assertion.
#[allow(dead_code)]
#[derive(Clone)]
pub struct Deadline {
    #[allow(
        clippy::disallowed_types,
        reason = "Absolute start of the shared hang watchdog"
    )]
    started: std::time::Instant,
    budget: Duration,
    waiting_for: &'static str,
}
#[allow(dead_code)]
impl Deadline {
    pub fn new(waiting_for: &'static str) -> Self {
        Self::with_budget(waiting_for, WATCHDOG)
    }
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Samples the start of the single watchdog budget"
    )]
    pub fn with_budget(waiting_for: &'static str, budget: Duration) -> Self {
        Self {
            started: std::time::Instant::now(),
            budget,
            waiting_for,
        }
    }
    /// Pass the same safety budget to APIs that require an absolute deadline.
    #[allow(
        clippy::disallowed_types,
        reason = "Passes the existing watchdog deadline to fixture I/O"
    )]
    pub fn at(&self) -> std::time::Instant {
        self.started + self.budget
    }
    /// Wait for the next fixture event within this one shared safety budget.
    #[track_caller]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Bounds the event receive by the remaining shared watchdog budget"
    )]
    pub fn receive<T>(
        &self,
        receiver: &std::sync::mpsc::Receiver<T>,
    ) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
        let result = receiver.recv_timeout(
            self.at()
                .saturating_duration_since(std::time::Instant::now()),
        );
        if result.is_err() {
            eprintln!(
                "test watchdog/channel closed: waiting for {} at {}",
                self.waiting_for,
                Location::caller()
            );
        }
        result
    }
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Checks expiration of the shared hang watchdog, not product latency"
    )]
    pub fn remaining(&self) -> Duration {
        self.at()
            .saturating_duration_since(std::time::Instant::now())
    }
    pub fn expired(&self) -> bool {
        self.remaining().is_zero()
    }
    #[track_caller]
    pub fn check(&self) {
        assert!(
            !self.expired(),
            "test watchdog: waiting for {}",
            self.waiting_for
        );
    }
}
