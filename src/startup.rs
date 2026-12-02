//! Read-only summary of the owner's bounded startup-stage diagnostic log.
use crate::{
    config::{Config, PathEnvironment},
    diagnostics::StartupStageName,
    protocol::PROTOCOL_VERSION,
    shared::startup::StartupStage,
};
use clap::Args;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    ops::ControlFlow,
    path::{Path, PathBuf},
};

const MAX_READ_BYTES: usize = 16 * 1024 * 1024;
const MAX_LOG_FILES: usize = 64;
const MAX_LAST: usize = 20;

#[derive(Debug, Clone, Args)]
pub struct StartupOptions {
    /// Number of recent launches to return (1..=20; default 5).
    #[arg(long, default_value_t = 5, value_parser = parse_last)]
    pub last: usize,
}

fn parse_last(value: &str) -> Result<usize, String> {
    let value = value
        .parse::<usize>()
        .map_err(|_| "expected a number from 1 to 20".to_owned())?;
    if (1..=MAX_LAST).contains(&value) {
        Ok(value)
    } else {
        Err("expected a number from 1 to 20".to_owned())
    }
}

#[derive(Debug, Serialize)]
struct Stage {
    at: String,
    stage: StartupStage,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    migration_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    app_version: Option<String>,
}
#[derive(Debug, Default, Serialize)]
struct Launch {
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at: Option<String>,
    stages: Vec<Stage>,
    total_elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    migration_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    app_version: Option<String>,
    version_increased: Option<bool>,
    incomplete: bool,
}
#[derive(Debug)]
struct Record {
    at: String,
    stage: StartupStage,
    elapsed_ms: u64,
    migration_version: Option<u32>,
    app_version: Option<String>,
    completed_check: Option<CompletedCheck>,
    instance_id: Option<uuid::Uuid>,
}

/// Resolve the regular CLI config/data-dir precedence and read logs off the caller thread.
pub async fn execute(
    options: StartupOptions,
    config: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    cwd: &Path,
) -> Value {
    let cwd = cwd.to_path_buf();
    let result = tokio::task::spawn_blocking(move || {
        let loaded = Config::load_with_overrides(
            config.as_deref(),
            data_dir.as_deref(),
            &cwd,
            &PathEnvironment::current(),
        )
        .map_err(|_| ("config_invalid", "Cannot resolve startup data directory"))?;
        summarize(&loaded.data_dir, options.last)
            .map_err(|_| ("io_failed", "Cannot read startup diagnostics"))
    })
    .await
    .unwrap_or(Err(("io_failed", "Startup inspection worker failed")));
    match result {
        Ok(result) => json!({"protocol_version":PROTOCOL_VERSION,"ok":true,"result":result}),
        Err((code, message)) => {
            json!({"protocol_version":PROTOCOL_VERSION,"ok":false,"error":{"code":code,"message":message}})
        }
    }
}

fn summarize(data_dir: &Path, last: usize) -> std::io::Result<Value> {
    let scan_limit = last.saturating_add(1);
    let mut hit_read_limit = false;
    let mut invalid_line_seen = false;
    let mut current_launch: Vec<Record> = Vec::new();
    let mut launches_newest_first = Vec::new();

    let scan = scan_logs(
        &data_dir.join("logs"),
        ScanBounds {
            files: MAX_LOG_FILES,
            total_bytes: MAX_READ_BYTES,
            file_bytes: MAX_READ_BYTES,
            line_bytes: MAX_READ_BYTES,
        },
        |path| File::open(path).map(Some),
        |event| {
            match event {
                ScanEvent::Row(record) => {
                    let start = record.stage == StartupStage::Configuration;
                    current_launch.push(record);
                    if start {
                        current_launch.reverse();
                        launches_newest_first
                            .push(build_launch(std::mem::take(&mut current_launch)));
                        if launches_newest_first.len() >= scan_limit {
                            return ControlFlow::Break(Ok(()));
                        }
                    }
                }
                ScanEvent::InvalidLine => invalid_line_seen = true,
                ScanEvent::ReadLimit => hit_read_limit = true,
                ScanEvent::Gap(Some(error)) => return ControlFlow::Break(Err(error)),
                ScanEvent::Gap(None) => {}
            }
            ControlFlow::Continue(())
        },
    );
    if let ControlFlow::Break(result) = scan {
        result?;
    }

    if !current_launch.is_empty() && launches_newest_first.len() < scan_limit {
        current_launch.reverse();
        launches_newest_first.push(build_launch(std::mem::take(&mut current_launch)));
    }
    launches_newest_first.reverse();
    for index in 1..launches_newest_first.len() {
        let previous = launches_newest_first[index - 1].app_version.as_deref();
        let current = launches_newest_first[index].app_version.as_deref();
        launches_newest_first[index].version_increased = previous
            .zip(current)
            .and_then(|(a, b)| version_increased(a, b));
    }
    if launches_newest_first.len() > last {
        launches_newest_first.remove(0);
    }
    let records_may_be_missing = true;
    Ok(json!({
        "launches": launches_newest_first,
        "records_may_be_missing": records_may_be_missing,
        "read_limit_reached": hit_read_limit,
        "invalid_lines_seen": invalid_line_seen,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CheckScope {
    Quick,
    ForeignKeysFull,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct CompletedCheck {
    pub scope: CheckScope,
    pub activity: u64,
    pub scan_elapsed_ms: u64,
    pub page_count: u64,
    pub database: DatabaseIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DatabaseIdentity {
    volume: u64,
    file: u64,
    created: std::time::Duration,
}

pub(crate) fn database_identity(path: &Path) -> Option<DatabaseIdentity> {
    // On Unix, never open/close an auxiliary descriptor to a database that
    // SQLite has open: closing it could release process-wide record locks.
    #[cfg(unix)]
    let metadata = std::fs::symlink_metadata(path).ok()?;
    #[cfg(windows)]
    let handle = crate::app::startup_stage::bounded_open(path, u64::MAX)?;
    #[cfg(windows)]
    let metadata = handle.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    // Reusable inode/file-index alone cannot establish the same generation.
    let created = metadata
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    if created.is_zero() {
        return None;
    }
    #[cfg(unix)]
    let (volume, file) = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    };
    #[cfg(windows)]
    let (volume, file) = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The file remains open for this metadata-only call.
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return None;
        }
        let info = unsafe { info.assume_init() };
        (
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        )
    };
    (file != 0).then_some(DatabaseIdentity {
        volume,
        file,
        created,
    })
}

/// Check samples are separate from timings that require a successful bind.
#[derive(Default)]
pub(crate) struct PriorDurations {
    stages: StageTotals,
    migrations: BTreeMap<u32, u64>,
    checks: [Option<CompletedCheck>; 2],
}

type StageTotals = Vec<(StartupStage, u64)>;

impl CheckScope {
    fn slot(self) -> usize {
        match self {
            Self::ForeignKeysFull => 0,
            Self::Quick => 1,
        }
    }
    fn stage(self) -> StartupStage {
        match self {
            Self::ForeignKeysFull => StartupStage::DatabaseForeignKeys,
            Self::Quick => StartupStage::DatabaseQuickCheck,
        }
    }
}

impl PriorDurations {
    pub(crate) fn stage(&self, stage: StartupStage) -> Option<u64> {
        self.stages
            .iter()
            .find_map(|&(key, ms)| (key == stage).then_some(ms))
    }
    pub(crate) fn check(
        &self,
        scope: CheckScope,
        database: DatabaseIdentity,
    ) -> Option<CompletedCheck> {
        self.checks[scope.slot()].filter(|sample| sample.database == database)
    }
    pub(crate) fn migration(&self, version: u32) -> Option<u64> {
        self.migrations.get(&version).copied()
    }
}

const REQUIRED_STAGES: &[StartupStage] = &[
    StartupStage::Configuration,
    StartupStage::OwnerLock,
    StartupStage::Database,
    StartupStage::InterruptedWork,
    StartupStage::Control,
    StartupStage::Endpoint,
];

struct LaunchTimings {
    instance: uuid::Uuid,
    stages: StageTotals,
    migrations: BTreeMap<u32, u64>,
}

pub(crate) fn prior_durations(data_dir: &Path) -> PriorDurations {
    read_prior(data_dir, database_identity(&data_dir.join("shellboy.db")))
}

fn read_prior(data_dir: &Path, database: Option<DatabaseIdentity>) -> PriorDurations {
    const FILE_BYTES: usize = 5 * 1024 * 1024;
    const FILES: usize = 3;
    let mut result = PriorDurations::default();
    let mut launch: Option<LaunchTimings> = None;
    let _: ControlFlow<()> = scan_logs(
        &data_dir.join("logs"),
        ScanBounds {
            files: FILES,
            total_bytes: FILE_BYTES * FILES,
            file_bytes: FILE_BYTES,
            line_bytes: 4096,
        },
        |path| Ok(crate::app::startup_stage::bounded_open(path, u64::MAX)),
        |event| {
            let row = match event {
                ScanEvent::Row(row) => row,
                ScanEvent::ReadLimit => return ControlFlow::Continue(()),
                ScanEvent::Gap(_) | ScanEvent::InvalidLine => {
                    launch = None;
                    return ControlFlow::Continue(());
                }
            };
            if let Some(sample) = row.completed_check
                && Some(sample.database) == database
                && sample.page_count > 0
                && sample.scope.stage() == row.stage
            {
                result.checks[sample.scope.slot()].get_or_insert(sample);
            }
            if row.stage == StartupStage::Endpoint {
                launch = row.instance_id.map(|instance| LaunchTimings {
                    instance,
                    stages: Vec::new(),
                    migrations: BTreeMap::new(),
                });
            }
            let Some(timings) = launch.as_mut() else {
                return ControlFlow::Continue(());
            };
            if row.instance_id != Some(timings.instance) {
                launch = None;
                return ControlFlow::Continue(());
            }
            if let Some((_, ms)) = timings
                .stages
                .iter_mut()
                .find(|(stage, _)| *stage == row.stage)
            {
                *ms = ms.saturating_add(row.elapsed_ms);
            } else {
                timings.stages.push((row.stage, row.elapsed_ms));
            }
            if row.stage == StartupStage::DatabaseMigration
                && let Some(version) = row.migration_version
            {
                timings.migrations.insert(version, row.elapsed_ms);
            }
            if row.stage == StartupStage::Configuration {
                let Some(timings) = launch.take() else {
                    return ControlFlow::Continue(());
                };
                if REQUIRED_STAGES
                    .iter()
                    .all(|stage| timings.stages.iter().any(|(key, _)| key == stage))
                {
                    if result.stages.is_empty() {
                        result.stages = timings.stages;
                    }
                    for (version, ms) in timings.migrations {
                        result.migrations.entry(version).or_insert(ms);
                    }
                }
            }
            ControlFlow::Continue(())
        },
    );
    result
}

struct ScanBounds {
    files: usize,
    total_bytes: usize,
    file_bytes: usize,
    line_bytes: usize,
}

enum ScanEvent {
    Row(Record),
    Gap(Option<std::io::Error>),
    ReadLimit,
    InvalidLine,
}

/// Traverse newest-first. A truncated older edge is emitted after its intact rows.
fn scan_logs<B>(
    directory: &Path,
    bounds: ScanBounds,
    mut open: impl FnMut(&Path) -> std::io::Result<Option<File>>,
    mut emit: impl FnMut(ScanEvent) -> ControlFlow<B>,
) -> ControlFlow<B> {
    let mut budget = bounds.total_bytes;
    let mut limit_reported = false;
    for index in 0..bounds.files {
        if budget == 0 {
            if !limit_reported {
                emit(ScanEvent::ReadLimit)?;
            }
            break;
        }
        let path = if index == 0 {
            directory.join("shellboy.log")
        } else {
            directory.join(format!("shellboy.log.{index}"))
        };
        let file = match open(&path) {
            Ok(Some(file)) => file,
            Ok(None) => {
                emit(ScanEvent::Gap(None))?;
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                emit(ScanEvent::Gap(None))?;
                continue;
            }
            Err(error) => {
                emit(ScanEvent::Gap(Some(error)))?;
                continue;
            }
        };
        let (bytes, used, truncated) = match read_tail(file, budget.min(bounds.file_bytes)) {
            Ok(tail) => tail,
            Err(error) => {
                emit(ScanEvent::Gap(Some(error)))?;
                continue;
            }
        };
        budget -= used;
        if truncated && !limit_reported {
            emit(ScanEvent::ReadLimit)?;
            limit_reported = true;
        }
        for line in bytes
            .rsplit(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            if line.len() > bounds.line_bytes {
                emit(ScanEvent::InvalidLine)?;
            } else {
                match parse_record(line) {
                    Ok(LogRow::Stage(row)) => emit(ScanEvent::Row(row))?,
                    Ok(LogRow::Diagnostic) => {}
                    Err(()) => emit(ScanEvent::InvalidLine)?,
                }
            }
        }
        if truncated {
            emit(ScanEvent::Gap(None))?;
        }
    }
    ControlFlow::Continue(())
}

fn read_tail(mut file: File, budget: usize) -> std::io::Result<(Vec<u8>, usize, bool)> {
    let length = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
    let count = length.min(budget);
    if count == 0 {
        return Ok((Vec::new(), 0, false));
    }
    let truncated = count < length;
    file.seek(SeekFrom::End(-(count as i64)))?;
    let mut bytes = Vec::with_capacity(count);
    file.take(count as u64).read_to_end(&mut bytes)?;
    if bytes.len() != count {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "startup log changed while reading",
        ));
    }
    if truncated {
        if let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') {
            bytes.drain(..=newline);
        } else {
            bytes.clear();
        }
    }
    Ok((bytes, count, truncated))
}

enum LogRow {
    Stage(Record),
    Diagnostic,
}

fn parse_record(line: &[u8]) -> Result<LogRow, ()> {
    let value: Value = serde_json::from_slice(line).map_err(|_| ())?;
    let Some(stage_value) = value.get("startup_stage") else {
        return if value.get("event").and_then(Value::as_str) == Some("startup_stage") {
            Err(())
        } else {
            Ok(LogRow::Diagnostic)
        };
    };
    let at = value.get("at").and_then(Value::as_str).ok_or(())?;
    chrono::DateTime::parse_from_rfc3339(at).map_err(|_| ())?;
    let details = stage_value.as_object().ok_or(())?;
    let elapsed_ms = details
        .get("elapsed_ms")
        .and_then(Value::as_u64)
        .ok_or(())?;
    let name = details.get("stage").ok_or(())?;
    let stage = match StartupStageName::deserialize(name).map_err(|_| ())? {
        StartupStageName::Stage(stage) => stage,
        StartupStageName::Recovery(_) => return Ok(LogRow::Diagnostic),
    };
    let app_version = details
        .get("app_version")
        .and_then(Value::as_str)
        .and_then(validated_app_version);
    let migration_version = details
        .get("migration_version")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    let completed_check = details
        .get("completed_check")
        .and_then(|value| serde_json::from_value(value.clone()).ok());
    let instance_id = details
        .get("instance_id")
        .and_then(Value::as_str)
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .filter(|id| !id.is_nil());
    Ok(LogRow::Stage(Record {
        completed_check,
        instance_id,
        at: at.to_owned(),
        stage,
        elapsed_ms,
        migration_version,
        app_version,
    }))
}

fn validated_app_version(value: &str) -> Option<String> {
    if value.len() > 64 || !value.is_ascii() {
        return None;
    }
    Version::parse(value).ok()?;
    Some(value.to_owned())
}

fn version_increased(previous: &str, current: &str) -> Option<bool> {
    let previous = Version::parse(previous).ok()?;
    let current = Version::parse(current).ok()?;
    Some(current.cmp_precedence(&previous) == Ordering::Greater)
}

fn build_launch(records: Vec<Record>) -> Launch {
    let started_at = records
        .iter()
        .find(|record| record.stage == StartupStage::Configuration)
        .map(|record| record.at.clone());
    let migration_version = records
        .iter()
        .filter_map(|record| record.migration_version)
        .max();
    let app_version = records.iter().find_map(|record| record.app_version.clone());
    let total_elapsed_ms = records
        .iter()
        .fold(0u64, |sum, record| sum.saturating_add(record.elapsed_ms));
    let incomplete = REQUIRED_STAGES
        .iter()
        .any(|required| !records.iter().any(|record| record.stage == *required));
    let stages = records
        .into_iter()
        .map(|record| Stage {
            at: record.at,
            stage: record.stage,
            elapsed_ms: record.elapsed_ms,
            migration_version: record.migration_version,
            app_version: record.app_version,
        })
        .collect();
    Launch {
        started_at,
        stages,
        total_elapsed_ms,
        migration_version,
        app_version,
        version_increased: None,
        incomplete,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn newest_completed_check_matches_generation_and_scope_without_a_ready_endpoint() {
        use crate::shared::startup::StartupStage::DatabaseQuickCheck;
        use CheckScope::{ForeignKeysFull, Quick};
        let root = tempdir().unwrap();
        let directory = root.path().join("logs");
        fs::create_dir_all(&directory).unwrap();
        let database = DatabaseIdentity {
            volume: 3,
            file: 17,
            created: std::time::Duration::from_secs(42),
        };
        let row = |stage, scope, duration, activity, database| {
            let mut row: Value =
                serde_json::from_str(&line("2026-12-02T00:00:00Z", stage, duration + 1000, None))
                    .unwrap();
            row["startup_stage"]["completed_check"] = json!(CompletedCheck {
                scope,
                activity,
                scan_elapsed_ms: duration,
                page_count: 900,
                database
            });
            row.to_string() + "\n"
        };
        let other = DatabaseIdentity {
            file: 18,
            ..database
        };
        fs::write(
            directory.join("shellboy.log.1"),
            row("database_quick_check", Quick, 10, 100, database),
        )
        .unwrap();
        let mut current = row("database_quick_check", Quick, 20, 150, database);
        current.push_str(&row(
            "database_foreign_keys",
            ForeignKeysFull,
            30,
            200,
            database,
        ));
        let mut scoped: Value = serde_json::from_str(&row(
            "database_foreign_keys",
            ForeignKeysFull,
            32,
            4,
            database,
        ))
        .unwrap();
        scoped["startup_stage"]["completed_check"]["scope"] = json!("foreign_keys_scoped");
        current.push_str(&(scoped.to_string() + "\n"));
        current.push_str(&row(
            "database_quick_check",
            ForeignKeysFull,
            33,
            201,
            database,
        ));
        let mut replaced = database;
        replaced.created += std::time::Duration::from_nanos(1);
        current.push_str(&row("database_quick_check", Quick, 34, 202, replaced));
        let mut legacy: Value =
            serde_json::from_str(&row("database_quick_check", Quick, 35, 203, database)).unwrap();
        legacy["startup_stage"]["completed_check"]["database"] = json!({
            "volume": database.volume, "file": database.file, "created_ms": null
        });
        current.push_str(&(legacy.to_string() + "\n"));
        current.push_str(&row("database_quick_check", Quick, 40, 300, other));
        current.push_str(&line(
            "2026-12-02T00:00:00Z",
            "database_quick_check",
            99,
            None,
        ));
        fs::write(directory.join("shellboy.log"), current).unwrap();
        let prior = read_prior(root.path(), Some(database));
        let quick = prior.check(Quick, database).unwrap();
        assert_eq!(
            (quick.activity, quick.page_count, quick.scan_elapsed_ms),
            (150, 900, 20)
        );
        let foreign_keys = prior.check(ForeignKeysFull, database).unwrap();
        assert_eq!(
            (foreign_keys.activity, foreign_keys.scan_elapsed_ms),
            (200, 30)
        );
        assert!(prior.check(Quick, replaced).is_none());
        let unknown = read_prior(root.path(), None);
        assert!(unknown.check(Quick, database).is_none());
        assert!(unknown.check(ForeignKeysFull, database).is_none());
        assert_eq!(prior.stage(DatabaseQuickCheck), None);
    }

    #[test]
    fn prior_durations_do_not_join_different_launches_or_bridge_a_missing_rotation() {
        use crate::shared::startup::StartupStage::Database;
        let root = tempdir().unwrap();
        let directory = root.path().join("logs");
        fs::create_dir_all(&directory).unwrap();
        let early = [
            "configuration",
            "owner_lock",
            "database",
            "interrupted_work",
        ];
        let late = ["control", "endpoint"];
        let rows = |stages: &[&str], id| {
            stages
                .iter()
                .map(|stage| {
                    let mut row: Value =
                        serde_json::from_str(&line("2026-12-02T00:00:00Z", stage, 1, None))
                            .unwrap();
                    row["startup_stage"]["instance_id"] = json!(id);
                    row.to_string() + "\n"
                })
                .collect::<String>()
        };
        let instance = uuid::Uuid::new_v4();
        fs::write(directory.join("shellboy.log"), rows(&late, instance)).unwrap();
        fs::write(directory.join("shellboy.log.2"), rows(&early, instance)).unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), None);
        fs::write(
            directory.join("shellboy.log.1"),
            rows(&early, uuid::Uuid::new_v4()),
        )
        .unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), None);
        fs::write(directory.join("shellboy.log.1"), rows(&early, instance)).unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), Some(1));
        let corrupt = rows(&early, instance) + "not a JSON row\n";
        fs::write(directory.join("shellboy.log.1"), corrupt).unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), None);
        // The older edge of this rotation is cut. Its intact recent rows
        // cannot complete a launch using the preceding rotation.
        let cut_prefix = "x".repeat(5 * 1024 * 1024) + "\n";
        fs::write(
            directory.join("shellboy.log.1"),
            format!("{cut_prefix}{}", rows(&["interrupted_work"], instance)),
        )
        .unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), None);
        fs::write(
            directory.join("shellboy.log.1"),
            format!("{cut_prefix}{}", rows(&early, instance)),
        )
        .unwrap();
        assert_eq!(prior_durations(root.path()).stage(Database), Some(1));
    }

    #[tokio::test]
    async fn recovery_diagnostics_do_not_break_or_inflate_a_completed_launch() {
        use crate::diagnostics::{Diagnostics, RecoveryStage, RecoveryTimings};
        use StartupStage::{Database, InterruptedWork};
        let root = tempdir().unwrap();
        let directory = root.path().join("logs");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("shellboy.log");
        let instance = uuid::Uuid::new_v4();
        let at = "2026-12-02T00:00:00Z";
        let stages = |names: &[&str]| {
            names
                .iter()
                .map(|name| {
                    let mut row: Value = serde_json::from_str(&line(at, name, 7, None)).unwrap();
                    row["startup_stage"]["instance_id"] = json!(instance);
                    row.to_string() + "\n"
                })
                .collect::<String>()
        };
        let before = stages(&["configuration", "owner_lock", "database"]);
        let after = stages(&["interrupted_work", "control", "endpoint"]);
        let diagnostics = Diagnostics::start(directory, crate::config::Logging::default());
        let mut timings = RecoveryTimings::default();
        timings.add(
            RecoveryStage::Capture,
            std::time::Duration::from_millis(100),
        );
        timings.record(&diagnostics);
        diagnostics.shutdown().await;
        let generated = fs::read_to_string(&path).unwrap();
        let recovery = generated
            .lines()
            .find(|row| {
                serde_json::from_str::<Value>(row).unwrap()["startup_stage"]["elapsed_ms"] == 100
            })
            .unwrap();
        fs::write(&path, format!("{before}{recovery}\n{after}")).unwrap();
        let prior = read_prior(root.path(), None);
        assert_eq!(prior.stage(Database), Some(7));
        assert_eq!(prior.stage(InterruptedWork), Some(7));
        let summary = summarize(root.path(), 1).unwrap();
        assert_eq!(summary["invalid_lines_seen"], false);
        assert_eq!(summary["launches"][0]["total_elapsed_ms"], 42);

        let mut malformed: Value = serde_json::from_str(recovery).unwrap();
        malformed["startup_stage"]["elapsed_ms"] = json!("invalid");
        for bad in [malformed.to_string(), line(at, "unknown_stage", 100, None)] {
            fs::write(&path, format!("{before}{bad}\n{after}")).unwrap();
            assert_eq!(read_prior(root.path(), None).stage(Database), None);
            assert_eq!(
                summarize(root.path(), 1).unwrap()["invalid_lines_seen"],
                true
            );
        }
    }

    #[test]
    fn prior_stage_durations_exclude_aborted_launches_and_keep_previous_migration() {
        use crate::shared::startup::StartupStage;
        let root = tempdir().unwrap();
        let directory = root.path().join("logs");
        fs::create_dir_all(&directory).unwrap();
        let at = "2026-12-02T00:00:00Z";
        let complete = |quick, migration| {
            let mut rows = vec![
                line(at, "configuration", 1, None),
                line(at, "owner_lock", 2, None),
                line(at, "database", 3, None),
            ];
            if migration {
                rows.push(line(at, "database_migration", 31, Some(84)));
            }
            rows.extend([
                line(at, "database_quick_check", quick, None),
                line(at, "interrupted_work", 4, None),
                line(at, "control", 5, None),
                line(at, "endpoint", 6, None),
            ]);
            let instance = uuid::Uuid::new_v4();
            rows.into_iter()
                .map(|row| {
                    let mut row: Value = serde_json::from_str(&row).unwrap();
                    row["startup_stage"]["instance_id"] = json!(instance);
                    row.to_string() + "\n"
                })
                .collect::<String>()
        };
        fs::write(directory.join("shellboy.log.1"), complete(10, true)).unwrap();
        let aborted = line(at, "configuration", 1, None)
            + "\n"
            + &line(at, "database_quick_check", 90, None)
            + "\n";
        fs::write(
            directory.join("shellboy.log"),
            complete(20, false) + &aborted,
        )
        .unwrap();
        let prior = prior_durations(root.path());
        assert_eq!(prior.stage(StartupStage::DatabaseQuickCheck), Some(20));
        assert_eq!(prior.migration(84), Some(31));
        assert_eq!(prior.migration(85), None);
    }

    fn line(at: &str, stage: &str, elapsed: u64, migration_version: Option<u32>) -> String {
        line_with_app_version(at, stage, elapsed, migration_version, "0.7.2")
    }

    fn line_with_app_version(
        at: &str,
        stage: &str,
        elapsed: u64,
        migration_version: Option<u32>,
        app_version: &str,
    ) -> String {
        let mut row = json!({"at":at,"event":"startup_stage","startup_stage":{"stage":stage,"elapsed_ms":elapsed,"app_version":app_version}});
        if let Some(version) = migration_version {
            row["startup_stage"]["migration_version"] = json!(version);
        }
        row.to_string()
    }

    #[test]
    fn groups_launches_detects_migration_and_never_surfaces_other_fields() {
        let root = tempdir().unwrap();
        let logs = root.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        let rows = [
            line("2026-01-01T00:00:00Z", "configuration", 2, None).replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:00Z", "owner_lock", 0, None).replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:00Z", "database", 0, None).replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:01Z", "database_migration", 9, Some(24))
                .replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:01Z", "interrupted_work", 0, None).replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:01Z", "control", 0, None).replace("0.7.2", "0.7.1"),
            line("2026-01-01T00:00:02Z", "endpoint", 1, None).replace("0.7.2", "0.7.1"),
            line("2026-02-01T00:00:00Z", "configuration", 3, None),
            line("2026-02-01T00:00:00Z", "owner_lock", 0, None),
            line("2026-02-01T00:00:00Z", "database", 0, None),
            line("2026-02-01T00:00:01Z", "database_migration", 12, Some(25)),
            line("2026-02-01T00:00:01Z", "interrupted_work", 0, None),
            line("2026-02-01T00:00:01Z", "control", 0, None),
            line("2026-02-01T00:00:02Z", "endpoint", 2, None),
        ];
        fs::write(logs.join("shellboy.log"), rows.join("\n") + "\n").unwrap();
        let result = summarize(root.path(), 5).unwrap();
        assert_eq!(result["launches"].as_array().unwrap().len(), 2);
        assert_eq!(result["launches"][0]["migration_version"], 24);
        assert_eq!(result["launches"][1]["migration_version"], 25);
        assert_eq!(result["launches"][0]["version_increased"], Value::Null);
        assert_eq!(result["launches"][1]["version_increased"], true);
        let newest_only = summarize(root.path(), 1).unwrap();
        assert_eq!(newest_only["launches"].as_array().unwrap().len(), 1);
        assert_eq!(newest_only["launches"][0]["version_increased"], true);
        assert_eq!(result["launches"][0]["total_elapsed_ms"], 12);
        assert_eq!(result["launches"][1]["incomplete"], false);
        assert!(result["launches"][0].get("ids").is_none());
    }

    #[test]
    fn compares_prereleases_and_ignores_build_metadata_per_semver() {
        let root = tempdir().unwrap();
        let logs = root.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        let rows = [
            // Input: 0.7.2-rc.1 -> 0.7.2; final release is a version increase.
            line_with_app_version(
                "2026-01-01T00:00:00Z",
                "configuration",
                1,
                None,
                "0.7.2-rc.1",
            ),
            line_with_app_version("2026-01-01T00:00:01Z", "configuration", 1, None, "0.7.2"),
            // Reverse direction is not an increase.
            line_with_app_version(
                "2026-01-01T00:00:02Z",
                "configuration",
                1,
                None,
                "0.7.2-rc.1",
            ),
            // Build metadata does not affect SemVer precedence.
            line_with_app_version(
                "2026-01-01T00:00:03Z",
                "configuration",
                1,
                None,
                "0.7.2+ci.1",
            ),
            line_with_app_version(
                "2026-01-01T00:00:04Z",
                "configuration",
                1,
                None,
                "0.7.2+ci.2",
            ),
        ];
        fs::write(logs.join("shellboy.log"), rows.join("\n") + "\n").unwrap();

        let launches = summarize(root.path(), 5).unwrap();
        let launches = launches["launches"].as_array().unwrap();
        assert_eq!(launches[1]["version_increased"], true);
        assert_eq!(launches[2]["version_increased"], false);
        assert_eq!(launches[4]["version_increased"], false);
    }

    #[test]
    fn spans_rotated_files_and_marks_missing_and_corrupt_data() {
        let root = tempdir().unwrap();
        let logs = root.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("shellboy.log.1"),
            line("2026-03-01T00:00:00Z", "configuration", 4, None) + "\n{bad json\n",
        )
        .unwrap();
        fs::write(
            logs.join("shellboy.log"),
            line("2026-03-01T00:00:01Z", "endpoint", 5, None) + "\n",
        )
        .unwrap();
        let result = summarize(root.path(), 5).unwrap();
        assert_eq!(result["launches"].as_array().unwrap().len(), 1);
        assert_eq!(result["launches"][0]["total_elapsed_ms"], 9);
        assert_eq!(result["invalid_lines_seen"], true);
        assert_eq!(result["records_may_be_missing"], true);
    }

    #[test]
    fn incomplete_launch_is_not_completed_with_zero_stages_and_missing_log_is_empty() {
        let root = tempdir().unwrap();
        let logs = root.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("shellboy.log"),
            line("2026-04-01T00:00:00Z", "configuration", 7, None)
                + "\n"
                + &line("2026-04-01T00:00:01Z", "endpoint", 1, None)
                + "\n",
        )
        .unwrap();
        let result = summarize(root.path(), 5).unwrap();
        assert_eq!(result["launches"][0]["total_elapsed_ms"], 8);
        assert_eq!(result["launches"][0]["incomplete"], true);
        fs::remove_file(logs.join("shellboy.log")).unwrap();
        assert_eq!(
            summarize(root.path(), 5).unwrap()["launches"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn startup_stage_field_is_authoritative_and_malformed_startup_event_is_flagged() {
        let without_event = json!({"at":"2026-01-01T00:00:00Z","startup_stage":{"stage":"configuration","elapsed_ms":1}});
        assert!(matches!(
            parse_record(&serde_json::to_vec(&without_event).unwrap()),
            Ok(LogRow::Stage(_))
        ));
        let malformed = json!({"event":"startup_stage","at":"2026-01-01T00:00:00Z"});
        assert!(parse_record(&serde_json::to_vec(&malformed).unwrap()).is_err());
    }

    #[test]
    fn malformed_application_version_is_never_echoed() {
        assert!(validated_app_version("0.7.2").is_some());
        assert!(validated_app_version("0.7.2-beta.1").is_some());
        assert!(validated_app_version("secret-header-value").is_none());
    }

    #[test]
    fn bounded_tail_marks_cutoff_and_discards_partial_first_line() {
        let root = tempdir().unwrap();
        let file = root.path().join("log");
        fs::write(&file, "old-record\nnew-record\n").unwrap();
        let (bytes, used, truncated) = read_tail(File::open(file).unwrap(), 12).unwrap();
        assert_eq!(used, 12);
        assert!(truncated);
        assert_eq!(bytes, b"new-record\n");
    }
}
