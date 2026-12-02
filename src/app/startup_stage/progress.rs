//! Best-effort local startup observation; never an owner liveness signal.
use super::{StartupStage, bounded_open, publish_json};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(super) const FILE: &str = "startup-progress.json";
const MAX_BYTES: usize = 1024;
const THROTTLE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interruption {
    Retry,
    ReleaseLockAndRetry,
    ReopenDatabase,
    ReapplyPragmas,
    ResumeCommittedMigrations,
    RestartReadOnlyCheck,
    RollBackSettlement,
    ResumeControlRecovery,
    RebindEndpoint,
    UncleanClose,
}
impl From<StartupStage> for Interruption {
    fn from(stage: StartupStage) -> Self {
        match stage {
            StartupStage::Configuration | StartupStage::DatabaseValidate => Self::Retry,
            StartupStage::OwnerLock => Self::ReleaseLockAndRetry,
            StartupStage::Database => Self::ReopenDatabase,
            StartupStage::DatabasePragmas => Self::ReapplyPragmas,
            StartupStage::DatabaseMigration => Self::ResumeCommittedMigrations,
            StartupStage::DatabaseForeignKeys | StartupStage::DatabaseQuickCheck => {
                Self::RestartReadOnlyCheck
            }
            StartupStage::InterruptedWork => Self::RollBackSettlement,
            StartupStage::Control => Self::ResumeControlRecovery,
            StartupStage::Endpoint => Self::RebindEndpoint,
            StartupStage::Closing => Self::UncleanClose,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    CacheMisses,
    SqliteProgressCallbacks,
    StagedCaptureThreads,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub unit: Unit,
    pub done: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Migration {
    pub version: u32,
    pub current: u32,
    pub total: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EstimateSource {
    #[serde(rename = "last_check")]
    LastCheck,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct CheckInputs {
    prior_activity: u64,
    prior_ms: u64,
    prior_pages: u64,
    current_pages: u64,
    elapsed_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub version: u8,
    pub instance_id: uuid::Uuid,
    pub stage: StartupStage,
    pub stage_started_at_ms: i64,
    pub last_progress_at_ms: i64,
    pub interruption: Interruption,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration: Option<Migration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settlement: Option<Work>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_stage_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_migration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_fraction_done: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_remaining_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimate_source: Option<EstimateSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    check_inputs: Option<CheckInputs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settlement_elapsed_ms: Option<u64>,
}

#[derive(Clone)]
pub(crate) struct Publisher(Arc<Shared>);
struct Shared {
    _lock: Arc<super::super::OwnerLock>,
    directory: PathBuf,
    previous: crate::startup::PriorDurations,
    state: Mutex<State>,
}
struct State {
    record: Record,
    last_write: Instant,
    settlement_started: Option<Instant>,
    check: Option<CheckEstimate>,
}

impl Publisher {
    pub(crate) fn new(
        lock: Arc<super::super::OwnerLock>,
        directory: PathBuf,
        instance_id: uuid::Uuid,
    ) -> Self {
        let stage = StartupStage::Database;
        let now = chrono::Utc::now().timestamp_millis();
        let previous = crate::startup::prior_durations(&directory);
        let record = Record {
            version: 1,
            instance_id,
            stage,
            stage_started_at_ms: now,
            last_progress_at_ms: now,
            interruption: stage.into(),
            migration: None,
            work: None,
            settlement: None,
            previous_stage_ms: previous.stage(stage),
            previous_migration_ms: None,
            estimated_fraction_done: None,
            estimated_remaining_ms: None,
            estimate_source: None,
            check_inputs: None,
            settlement_elapsed_ms: None,
        };
        publish(&directory, &record);
        Self(Arc::new(Shared {
            _lock: lock,
            directory,
            previous,
            state: Mutex::new(State {
                record,
                last_write: Instant::now(),
                settlement_started: None,
                check: None,
            }),
        }))
    }

    pub(crate) fn stage(&self, stage: StartupStage, migration: Option<Migration>) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        let previous_stage = state.record.stage;
        if previous_stage == stage && state.record.migration == migration {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        if previous_stage != stage {
            state.record.stage_started_at_ms = now;
            state.record.work = None;
        }
        state.record.last_progress_at_ms = state.record.last_progress_at_ms.max(now);
        state.record.stage = stage;
        state.record.interruption = stage.into();
        state.record.migration = migration;
        state.record.settlement = None;
        state.settlement_started = None;
        state.check = None;
        state.record.previous_stage_ms = self.0.previous.stage(stage);
        state.record.previous_migration_ms =
            migration.and_then(|m| self.0.previous.migration(m.version));
        refresh_estimate(&mut state);
        if previous_stage != stage || state.last_write.elapsed() >= THROTTLE {
            self.write(&mut state);
        }
    }

    pub(crate) fn begin_check(
        &self,
        database: crate::startup::DatabaseIdentity,
        page_count: u64,
        scope: crate::startup::CheckScope,
    ) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        if let Some((prior, prior_ms)) = self.0.previous.check(scope)
            && prior.database == database
            && prior.page_count > 0
            && page_count > 0
        {
            state.check = Some(CheckEstimate {
                inputs: CheckInputs {
                    prior_activity: prior.activity,
                    prior_ms,
                    prior_pages: prior.page_count,
                    current_pages: page_count,
                    elapsed_ms: 0,
                },
                started: Instant::now(),
            });
        }
    }

    pub(crate) fn sample(&self, work: Work) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        if !accepts_work(state.record.stage, work) {
            return;
        }
        let previous = if work.unit == Unit::StagedCaptureThreads {
            if state.settlement_started.is_none() {
                state.settlement_started = Some(Instant::now());
            }
            state.record.settlement.replace(work)
        } else {
            state.record.work.replace(work)
        };
        if previous.is_none_or(|prior| prior.unit != work.unit || work.done > prior.done) {
            state.record.last_progress_at_ms = state
                .record
                .last_progress_at_ms
                .max(chrono::Utc::now().timestamp_millis());
        }
        if state.last_write.elapsed() >= THROTTLE {
            refresh_estimate(&mut state);
            self.write(&mut state);
        }
    }

    pub(crate) fn captures_finished(&self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.settlement_started = None;
            state.record.estimated_remaining_ms = None;
        }
    }

    fn write(&self, state: &mut State) {
        publish(&self.0.directory, &state.record);
        state.last_write = Instant::now();
    }
}

struct CheckEstimate {
    inputs: CheckInputs,
    started: Instant,
}
impl CheckInputs {
    fn estimate(&self, activity: u64) -> (Option<f64>, Option<u64>) {
        let done = u128::from(activity) * u128::from(self.prior_pages);
        let total = u128::from(self.prior_activity) * u128::from(self.current_pages);
        if done >= total {
            return (None, None);
        }
        let fraction = done as f64 / total as f64;
        let remaining = if enough_progress(activity, Duration::from_millis(self.elapsed_ms)) {
            let scaled_ms = u128::from(self.prior_ms) * u128::from(self.current_pages)
                / u128::from(self.prior_pages);
            scaled_ms
                .checked_sub(u128::from(self.elapsed_ms))
                .and_then(|ms| u64::try_from(ms).ok())
                .filter(|&ms| ms > 0)
        } else {
            None
        };
        ((fraction < 1.0).then_some(fraction), remaining)
    }
}

fn elapsed_ms(at: Instant) -> u64 {
    u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn refresh_estimate(state: &mut State) {
    state.record.check_inputs = state
        .check
        .as_ref()
        .filter(|_| state.record.work.is_some())
        .map(|check| CheckInputs {
            elapsed_ms: elapsed_ms(check.started),
            ..check.inputs
        });
    state.record.settlement_elapsed_ms = state.settlement_started.map(elapsed_ms);
    let (fraction, remaining, source) = state.record.estimates();
    state.record.estimated_fraction_done = fraction;
    state.record.estimated_remaining_ms = remaining;
    state.record.estimate_source = source;
}

impl Record {
    fn estimates(&self) -> (Option<f64>, Option<u64>, Option<EstimateSource>) {
        if let (Some(check), Some(work)) = (&self.check_inputs, self.work) {
            let (fraction, remaining) = check.estimate(work.done);
            (
                fraction,
                remaining,
                (fraction.is_some() || remaining.is_some()).then_some(EstimateSource::LastCheck),
            )
        } else if let Some(migration) = self.migration {
            // The current migration has not committed; versions are not equal-cost.
            let (fraction, _) = estimate(
                u64::from(migration.current.saturating_sub(1)),
                Some(u64::from(migration.total)),
                None,
            );
            (fraction, None, None)
        } else if let Some(work) = self.settlement {
            let (fraction, remaining) = estimate(
                work.done,
                work.total,
                self.settlement_elapsed_ms.map(Duration::from_millis),
            );
            (fraction, remaining, None)
        } else {
            (None, None, None)
        }
    }

    fn valid(&self) -> bool {
        self.version == 1
            && !self.instance_id.is_nil()
            && self.stage_started_at_ms > 0
            && self.last_progress_at_ms >= self.stage_started_at_ms
            && self.interruption == self.stage.into()
            && self.migration.is_none_or(|m| {
                self.stage == StartupStage::DatabaseMigration
                    && (1..=m.total).contains(&m.current)
                    && m.version > 0
            })
            && (self.previous_migration_ms.is_none() || self.migration.is_some())
            && self.work.is_none_or(|work| {
                work.unit != Unit::StagedCaptureThreads && accepts_work(self.stage, work)
            })
            && self.settlement.is_none_or(|work| {
                work.unit == Unit::StagedCaptureThreads && accepts_work(self.stage, work)
            })
            && (self.settlement_elapsed_ms.is_none() || self.settlement.is_some())
            && self.check_inputs.as_ref().is_none_or(|check| {
                self.work.is_some_and(|work| work.unit == Unit::CacheMisses)
                    && check.prior_pages > 0
                    && check.current_pages > 0
            })
            && {
                let (fraction, remaining, source) = self.estimates();
                // Permit a one-ULP JSON roundtrip difference, not an invented fraction.
                let fraction_matches = match (fraction, self.estimated_fraction_done) {
                    (Some(expected), Some(actual)) => {
                        actual.is_finite()
                            && (0.0..=1.0).contains(&actual)
                            && (source.is_none() || actual < 1.0)
                            && expected.to_bits().abs_diff(actual.to_bits()) <= 1
                    }
                    (None, None) => true,
                    _ => false,
                };
                fraction_matches
                    && self.estimated_remaining_ms == remaining
                    && self.estimate_source == source
            }
    }
}

fn accepts_work(stage: StartupStage, work: Work) -> bool {
    match work.unit {
        Unit::CacheMisses => {
            matches!(
                stage,
                StartupStage::DatabaseForeignKeys | StartupStage::DatabaseQuickCheck
            ) && work.total.is_none()
        }
        Unit::SqliteProgressCallbacks => {
            matches!(
                stage,
                StartupStage::DatabaseMigration | StartupStage::InterruptedWork
            ) && work.total.is_none()
        }
        Unit::StagedCaptureThreads => {
            stage == StartupStage::InterruptedWork
                && work
                    .total
                    .is_some_and(|total| total > 0 && work.done <= total)
        }
    }
}

fn enough_progress(done: u64, elapsed: Duration) -> bool {
    done >= 2 && elapsed >= THROTTLE
}

fn estimate(
    done: u64,
    total: Option<u64>,
    elapsed: Option<Duration>,
) -> (Option<f64>, Option<u64>) {
    let Some(total) = total.filter(|&total| total > 0 && done <= total) else {
        return (None, None);
    };
    let fraction = Some(done as f64 / total as f64);
    let remaining = elapsed
        .filter(|&elapsed| enough_progress(done, elapsed))
        .and_then(|elapsed| {
            u64::try_from(
                elapsed.as_millis().saturating_mul((total - done).into()) / u128::from(done),
            )
            .ok()
        });
    (fraction, remaining)
}

fn publish(directory: &Path, record: &Record) {
    if record.valid() {
        publish_json(directory, FILE, "startup-progress.tmp", MAX_BYTES, record);
    }
}

pub async fn read_progress(directory: &Path) -> Option<Record> {
    let path = directory.join(FILE);
    tokio::task::spawn_blocking(move || {
        let file = bounded_open(&path, MAX_BYTES as u64)?;
        let mut bytes = Vec::new();
        file.take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_BYTES {
            return None;
        }
        let record: Record = serde_json::from_slice(&bytes).ok()?;
        record.valid().then_some(record)
    })
    .await
    .ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn malformed_and_oversized_records_are_unknown() {
        let directory = tempfile::tempdir().unwrap();
        assert!(read_progress(directory.path()).await.is_none());
        let path = directory.path().join(FILE);
        for bytes in [b"{\"version\":1}".to_vec(), vec![b' '; MAX_BYTES + 1]] {
            std::fs::write(&path, bytes).unwrap();
            assert!(read_progress(directory.path()).await.is_none());
        }
    }

    #[tokio::test]
    async fn reader_rejects_incompatible_work_and_invented_fraction() {
        let directory = tempfile::tempdir().unwrap();
        let lock = super::super::super::OwnerLock::acquire(directory.path()).unwrap();
        let publisher = Publisher::new(lock, directory.path().into(), uuid::Uuid::new_v4());
        let path = directory.path().join(FILE);
        publisher.stage(StartupStage::Endpoint, None);
        let mut record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        record["work"] = serde_json::json!({"unit":"cache_misses","done":10});
        std::fs::write(&path, record.to_string()).unwrap();
        assert!(read_progress(directory.path()).await.is_none());

        publisher.stage(
            StartupStage::DatabaseMigration,
            Some(Migration {
                version: 84,
                current: 2,
                total: 4,
            }),
        );
        assert_eq!(
            read_progress(directory.path())
                .await
                .unwrap()
                .estimated_fraction_done,
            Some(0.25)
        );
        let mut record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        record["estimated_fraction_done"] = serde_json::json!(0.75);
        std::fs::write(&path, record.to_string()).unwrap();
        assert!(read_progress(directory.path()).await.is_none());
    }

    #[test]
    fn last_check_estimate_waits_for_progress_and_omits_exhausted_baselines() {
        let mut estimate = CheckInputs {
            prior_activity: 100,
            prior_ms: 4000,
            prior_pages: 20,
            current_pages: 40,
            elapsed_ms: 999,
        };
        assert_eq!(estimate.estimate(50), (Some(0.25), None));
        estimate.elapsed_ms = 2000;
        assert_eq!(estimate.estimate(0), (Some(0.0), None));
        assert_eq!(estimate.estimate(1), (Some(0.005), None));
        assert_eq!(estimate.estimate(50), (Some(0.25), Some(6000)));
        assert_eq!(estimate.estimate(200), (None, None));
        assert_eq!(estimate.estimate(300), (None, None));
        estimate.elapsed_ms = 8000;
        assert_eq!(estimate.estimate(50), (Some(0.25), None));
        estimate.elapsed_ms = 9000;
        assert_eq!(estimate.estimate(50), (Some(0.25), None));
        estimate.prior_activity = 0;
        assert_eq!(estimate.estimate(0), (None, None));
    }

    #[test]
    fn no_estimates_from_unknown_or_mismatched_totals() {
        let elapsed = Some(Duration::from_secs(4));
        assert_eq!(estimate(2, None, elapsed), (None, None));
        assert_eq!(estimate(3, Some(2), elapsed), (None, None));
        assert_eq!(estimate(2, Some(4), None), (Some(0.5), None));
        assert_eq!(estimate(2, Some(4), elapsed), (Some(0.5), Some(4000)));
    }
}
