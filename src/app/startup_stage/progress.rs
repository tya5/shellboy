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
        state.record.previous_stage_ms = self.0.previous.stage(stage);
        state.record.previous_migration_ms =
            migration.and_then(|m| self.0.previous.migration(m.version));
        refresh_estimate(&mut state);
        if previous_stage != stage || state.last_write.elapsed() >= THROTTLE {
            self.write(&mut state);
        }
    }

    pub(crate) fn sample(&self, work: Work) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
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

fn refresh_estimate(state: &mut State) {
    let (fraction, remaining) = if let Some(migration) = state.record.migration {
        // The current migration has not committed; versions are not equal-cost.
        estimate(
            u64::from(migration.current - 1),
            Some(u64::from(migration.total)),
            None,
        )
    } else if let Some(work) = state.record.settlement {
        estimate(
            work.done,
            work.total,
            state.settlement_started.map(|at| at.elapsed()),
        )
    } else {
        (None, None)
    };
    state.record.estimated_fraction_done = fraction;
    state.record.estimated_remaining_ms = remaining;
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
        .filter(|elapsed| *elapsed >= THROTTLE && done >= 2)
        .and_then(|elapsed| {
            u64::try_from(
                elapsed.as_millis().saturating_mul((total - done).into()) / u128::from(done),
            )
            .ok()
        });
    (fraction, remaining)
}

fn publish(directory: &Path, record: &Record) {
    publish_json(directory, FILE, "startup-progress.tmp", MAX_BYTES, record);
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
        (record.version == 1
            && !record.instance_id.is_nil()
            && record.stage_started_at_ms > 0
            && record.last_progress_at_ms >= record.stage_started_at_ms
            && record.interruption == record.stage.into()
            && record.migration.is_none_or(|m| {
                record.stage == StartupStage::DatabaseMigration
                    && (1..=m.total).contains(&m.current)
                    && m.version > 0
            })
            && record
                .work
                .is_none_or(|w| w.unit != Unit::StagedCaptureThreads && w.total.is_none())
            && record.settlement.is_none_or(|w| {
                record.stage == StartupStage::InterruptedWork
                    && w.unit == Unit::StagedCaptureThreads
                    && w.total.is_some_and(|total| w.done <= total)
            })
            && record.estimated_fraction_done.is_none_or(|value| {
                (0.0..=1.0).contains(&value)
                    && (record.migration.is_some()
                        || record
                            .settlement
                            .is_some_and(|w| w.total.is_some_and(|n| n > 0)))
            })
            && record.estimated_remaining_ms.is_none_or(|_| {
                record.estimated_fraction_done.is_some()
                    && record.settlement.is_some_and(|w| w.done >= 2)
            }))
        .then_some(record)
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

    #[test]
    fn no_estimates_from_unknown_or_mismatched_totals() {
        let elapsed = Some(Duration::from_secs(4));
        assert_eq!(estimate(2, None, elapsed), (None, None));
        assert_eq!(estimate(3, Some(2), elapsed), (None, None));
        assert_eq!(estimate(2, Some(4), None), (Some(0.5), None));
        assert_eq!(estimate(2, Some(4), elapsed), (Some(0.5), Some(4000)));
    }
}
