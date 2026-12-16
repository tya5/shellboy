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

impl Migration {
    pub(crate) fn new(version: i64, current: i64, total: i64) -> Option<Self> {
        let value = Self {
            version: version.try_into().ok()?,
            current: current.try_into().ok()?,
            total: total.try_into().ok()?,
        };
        (total <= crate::storage::SCHEMA_VERSION && value.valid()).then_some(value)
    }

    fn valid(self) -> bool {
        self.version > 0 && (1..=self.total).contains(&self.current)
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForeignKeys {
    None,
    Scoped,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub quick_check_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_migrations: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreign_keys: Option<ForeignKeys>,
    pub interrupted_work: bool,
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
    pub plan: Option<Plan>,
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
    instance_id: uuid::Uuid,
    stage: StartupStage,
    stage_started_at_ms: i64,
    last_progress_at_ms: i64,
    plan: Plan,
    migration: Option<Migration>,
    work: Option<Work>,
    captures: CapturePass,
    check: Option<CheckEstimate>,
    last_write: Instant,
}

enum CapturePass {
    NotStarted,
    Measuring { started: Instant, work: Work },
    Finished(Work),
}

impl State {
    fn snapshot(&self, previous: &crate::startup::PriorDurations) -> Record {
        let (settlement, settlement_elapsed_ms) = match self.captures {
            CapturePass::NotStarted => (None, None),
            CapturePass::Measuring { started, work } => (Some(work), Some(elapsed_ms(started))),
            CapturePass::Finished(work) => (Some(work), None),
        };
        let mut record = Record {
            version: 1,
            instance_id: self.instance_id,
            stage: self.stage,
            stage_started_at_ms: self.stage_started_at_ms,
            last_progress_at_ms: self.last_progress_at_ms,
            interruption: self.stage.into(),
            plan: Some(self.plan),
            migration: self.migration,
            work: self.work,
            settlement,
            previous_stage_ms: previous.stage(self.stage),
            previous_migration_ms: self.migration.and_then(|m| previous.migration(m.version)),
            estimated_fraction_done: None,
            estimated_remaining_ms: None,
            estimate_source: None,
            check_inputs: self
                .check
                .as_ref()
                .filter(|_| self.work.is_some())
                .map(|check| CheckInputs {
                    elapsed_ms: elapsed_ms(check.started),
                    ..check.inputs
                }),
            settlement_elapsed_ms,
        };
        (
            record.estimated_fraction_done,
            record.estimated_remaining_ms,
            record.estimate_source,
        ) = record.estimates();
        record
    }
}

impl Publisher {
    pub(crate) fn new(
        lock: Arc<super::super::OwnerLock>,
        directory: PathBuf,
        instance_id: uuid::Uuid,
        clean_shutdown: bool,
    ) -> Self {
        let now = chrono::Utc::now().timestamp_millis();
        let previous = crate::startup::prior_durations(&directory);
        let mut state = State {
            instance_id,
            stage: StartupStage::Database,
            stage_started_at_ms: now,
            last_progress_at_ms: now,
            plan: Plan {
                quick_check_required: !clean_shutdown,
                pending_migrations: None,
                foreign_keys: None,
                interrupted_work: true,
            },
            migration: None,
            work: None,
            captures: CapturePass::NotStarted,
            check: None,
            last_write: Instant::now(),
        };
        publish(&directory, &state.snapshot(&previous));
        state.last_write = Instant::now();
        Self(Arc::new(Shared {
            _lock: lock,
            directory,
            previous,
            state: Mutex::new(state),
        }))
    }

    pub(crate) fn pending_migrations(&self, count: u32) {
        self.update_plan(|plan| plan.pending_migrations = Some(count));
    }

    pub(crate) fn foreign_keys(&self, scope: ForeignKeys) {
        self.update_plan(|plan| plan.foreign_keys = Some(scope));
    }

    fn update_plan(&self, update: impl FnOnce(&mut Plan)) {
        if let Ok(mut state) = self.0.state.lock() {
            update(&mut state.plan);
            // Newly known facts do not represent measured progress.
            self.write(&mut state);
        }
    }

    pub(crate) fn stage(&self, stage: StartupStage, migration: Option<Migration>) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        let changed = state.stage != stage;
        if !changed && state.migration == migration {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        if changed {
            state.stage_started_at_ms = now;
            state.work = None;
            state.captures = CapturePass::NotStarted;
            state.check = None;
        }
        state.last_progress_at_ms = state.last_progress_at_ms.max(now);
        state.stage = stage;
        state.migration = migration;
        if changed || state.last_write.elapsed() >= THROTTLE {
            self.write(&mut state);
        }
    }

    pub(crate) fn history(&self) -> &crate::startup::PriorDurations {
        &self.0.previous
    }

    pub(crate) fn begin_check(
        &self,
        prior: crate::startup::CompletedCheck,
        page_count: u64,
        started: Instant,
    ) {
        if let Ok(mut state) = self.0.state.lock() {
            state.check = Some(CheckEstimate {
                inputs: CheckInputs {
                    prior_activity: prior.activity,
                    prior_ms: prior.scan_elapsed_ms,
                    prior_pages: prior.page_count,
                    current_pages: page_count,
                    elapsed_ms: 0,
                },
                started,
            });
        }
    }

    pub(crate) fn sample(&self, work: Work) {
        let Ok(mut state) = self.0.state.lock() else {
            return;
        };
        if !accepts_work(state.stage, work) {
            return;
        }
        let previous = if work.unit == Unit::StagedCaptureThreads {
            match &mut state.captures {
                CapturePass::NotStarted => {
                    state.captures = CapturePass::Measuring {
                        started: Instant::now(),
                        work,
                    };
                    None
                }
                CapturePass::Measuring { work: prior, .. } => Some(std::mem::replace(prior, work)),
                CapturePass::Finished(_) => return,
            }
        } else {
            state.work.replace(work)
        };
        if previous.is_none_or(|prior| prior.unit != work.unit || work.done > prior.done) {
            state.last_progress_at_ms = state
                .last_progress_at_ms
                .max(chrono::Utc::now().timestamp_millis());
        }
        if state.last_write.elapsed() >= THROTTLE {
            self.write(&mut state);
        }
    }

    pub(crate) fn captures_finished(&self) {
        if let Ok(mut state) = self.0.state.lock()
            && let CapturePass::Measuring { work, .. } = state.captures
        {
            state.captures = CapturePass::Finished(work);
        }
    }

    fn write(&self, state: &mut State) {
        publish(&self.0.directory, &state.snapshot(&self.0.previous));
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
        } else if let (Some(work), Some(elapsed)) = (self.settlement, self.settlement_elapsed_ms)
            && work.total.is_some_and(|total| work.done < total)
        {
            let (fraction, remaining) =
                estimate(work.done, work.total, Some(Duration::from_millis(elapsed)));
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
            && self
                .migration
                .is_none_or(|m| self.stage == StartupStage::DatabaseMigration && m.valid())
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_record_with_all_fields_at_maximum_fits() {
        // Use maximal field widths, including combinations within each group
        // that are wider than any record the publisher can actually emit.
        let work = Work {
            unit: Unit::SqliteProgressCallbacks,
            done: u64::MAX,
            total: Some(u64::MAX),
        };
        let mut record = Record {
            version: u8::MAX,
            instance_id: uuid::Uuid::from_u128(u128::MAX),
            stage: StartupStage::DatabaseForeignKeys,
            stage_started_at_ms: i64::MIN,
            last_progress_at_ms: i64::MIN,
            interruption: Interruption::ResumeCommittedMigrations,
            plan: Some(Plan {
                quick_check_required: false,
                pending_migrations: Some(u32::MAX),
                foreign_keys: Some(ForeignKeys::Scoped),
                interrupted_work: false,
            }),
            migration: Some(Migration {
                version: u32::MAX,
                current: u32::MAX,
                total: u32::MAX,
            }),
            work: Some(work),
            settlement: Some(work),
            previous_stage_ms: Some(u64::MAX),
            previous_migration_ms: Some(u64::MAX),
            estimated_fraction_done: None,
            estimated_remaining_ms: Some(u64::MAX),
            estimate_source: Some(EstimateSource::LastCheck),
            check_inputs: Some(CheckInputs {
                prior_activity: u64::MAX,
                prior_ms: u64::MAX,
                prior_pages: u64::MAX,
                current_pages: u64::MAX,
                elapsed_ms: u64::MAX,
            }),
            settlement_elapsed_ms: Some(u64::MAX),
        };
        // Migration records may have both migration fields, but check inputs
        // require cache-miss work, exclusive to the two check stages.
        let check_inputs = record.check_inputs.take();
        let fraction_bytes = r#","estimated_fraction_done":"#.len() + 32;
        let migration_bytes = serde_json::to_vec(&record).unwrap().len() + fraction_bytes;
        // Every other stage can be overbounded by including check inputs but
        // neither migration field. Bound the float separately with 32 bytes.
        record.check_inputs = check_inputs;
        record.migration = None;
        record.previous_migration_ms = None;
        let other_bytes = serde_json::to_vec(&record).unwrap().len() + fraction_bytes;
        assert!(
            migration_bytes <= MAX_BYTES,
            "migration: {migration_bytes} bytes exceeds {MAX_BYTES}"
        );
        assert!(
            other_bytes <= MAX_BYTES,
            "other stages: {other_bytes} bytes exceeds {MAX_BYTES}"
        );
    }

    #[tokio::test]
    async fn startup_plan_publication_is_additive_and_does_not_advance_progress() {
        // An existing reader's baseline projection has no plan member.
        #[derive(Deserialize)]
        struct ExistingReader {
            version: u8,
            instance_id: uuid::Uuid,
            stage: StartupStage,
        }
        let directory = tempfile::tempdir().unwrap();
        let lock = super::super::super::OwnerLock::acquire(directory.path()).unwrap();
        let id = uuid::Uuid::new_v4();
        let publisher = Publisher::new(lock, directory.path().into(), id, false);
        let path = directory.path().join(FILE);
        let initial = read_progress(directory.path()).await.unwrap();
        assert_eq!(
            initial.plan,
            Some(Plan {
                quick_check_required: true,
                pending_migrations: None,
                foreign_keys: None,
                interrupted_work: true
            })
        );
        publisher.pending_migrations(0);
        let counted = read_progress(directory.path()).await.unwrap();
        assert_eq!(counted.plan.unwrap().pending_migrations, Some(0));
        assert_eq!(counted.plan.unwrap().foreign_keys, None);
        publisher.foreign_keys(ForeignKeys::None);
        let latest = read_progress(directory.path()).await.unwrap();
        assert_eq!(latest.plan.unwrap().foreign_keys, Some(ForeignKeys::None));
        assert_eq!(latest.stage, initial.stage);
        assert_eq!(latest.stage_started_at_ms, initial.stage_started_at_ms);
        assert_eq!(latest.last_progress_at_ms, initial.last_progress_at_ms);
        let bytes = std::fs::read(&path).unwrap();
        let old: ExistingReader = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            (old.version, old.instance_id, old.stage),
            (1, id, StartupStage::Database)
        );
        let mut prior: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        prior.as_object_mut().unwrap().remove("plan");
        std::fs::write(path, serde_json::to_vec(&prior).unwrap()).unwrap();
        assert!(
            read_progress(directory.path())
                .await
                .unwrap()
                .plan
                .is_none()
        );
    }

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
        let publisher = Publisher::new(lock, directory.path().into(), uuid::Uuid::new_v4(), false);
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

    #[tokio::test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies the capture and check activity samples to the progress projection"
    )]
    async fn quick_check_activity_is_published_when_the_throttle_allows_it() {
        let directory = tempfile::tempdir().unwrap();
        let lock = super::super::super::OwnerLock::acquire(directory.path()).unwrap();
        let publisher = Publisher::new(lock, directory.path().into(), uuid::Uuid::new_v4(), false);
        publisher.stage(StartupStage::DatabaseQuickCheck, None);
        assert!(
            read_progress(directory.path())
                .await
                .unwrap()
                .work
                .is_none()
        );

        publisher.0.state.lock().unwrap().last_write = Instant::now() - THROTTLE;
        let work = Work {
            unit: Unit::CacheMisses,
            done: 17,
            total: None,
        };
        publisher.sample(work);
        let record = read_progress(directory.path()).await.unwrap();
        assert_eq!(record.stage, StartupStage::DatabaseQuickCheck);
        assert_eq!(record.work, Some(work));
    }

    #[tokio::test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies the capture and check activity samples to the progress projection"
    )]
    async fn capture_completion_retains_count_but_not_a_settlement_estimate() {
        let directory = tempfile::tempdir().unwrap();
        let lock = super::super::super::OwnerLock::acquire(directory.path()).unwrap();
        let publisher = Publisher::new(lock, directory.path().into(), uuid::Uuid::new_v4(), false);
        publisher.stage(StartupStage::InterruptedWork, None);
        assert!(
            read_progress(directory.path())
                .await
                .unwrap()
                .settlement
                .is_none()
        );

        let work = Work {
            unit: Unit::StagedCaptureThreads,
            done: 2,
            total: Some(3),
        };
        let allow_write = || {
            publisher.0.state.lock().unwrap().last_write = Instant::now() - THROTTLE;
        };
        allow_write();
        publisher.sample(work);
        let measuring = read_progress(directory.path()).await.unwrap();
        assert_eq!(measuring.settlement, Some(work));
        assert_eq!(measuring.estimated_fraction_done, Some(2.0 / 3.0));

        let final_count = Work { done: 3, ..work };
        allow_write();
        publisher.sample(final_count);
        assert!(
            read_progress(directory.path())
                .await
                .unwrap()
                .estimated_fraction_done
                .is_none()
        );
        let path = directory.path().join(FILE);
        let before = std::fs::read(&path).unwrap();
        publisher.captures_finished();
        assert_eq!(std::fs::read(path).unwrap(), before);
        allow_write();
        publisher.sample(Work {
            unit: Unit::SqliteProgressCallbacks,
            done: 1,
            total: None,
        });
        let finished = read_progress(directory.path()).await.unwrap();
        assert_eq!(finished.stage, StartupStage::InterruptedWork);
        assert_eq!(finished.settlement, Some(final_count));
        assert!(finished.settlement_elapsed_ms.is_none());
        assert!(finished.estimated_fraction_done.is_none());
        assert!(finished.estimated_remaining_ms.is_none());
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
