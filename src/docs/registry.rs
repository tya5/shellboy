//! The database owns registration order and the one-time TOML copy receipt.
use super::Registration;
use crate::storage::StorageError;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::PathBuf;

// Every legacy TOML row spends at least four syntax bytes in addition to its
// decoded name and path. JSON needs at most six bytes per input byte and at
// most 24 structural bytes per row, so this also caps the list wire payload.
const REGISTRY_BUDGET: u64 = crate::config_edit::MAX_FILE_BYTES;
const ROW_OVERHEAD: u64 = 4;

fn charge(name: &str, path: &str) -> u64 {
    (name.len() + path.len()) as u64 + ROW_OVERHEAD
}

fn used(db: &Connection) -> Result<u64, StorageError> {
    Ok(db.query_row(
        "SELECT coalesce(sum(length(CAST(name AS BLOB)) + length(CAST(path AS BLOB)) + ?1),0) FROM docs_source",
        [ROW_OVERHEAD as i64], |row| row.get::<_, i64>(0),
    )? as u64)
}

fn limit_error(actual: u64) -> crate::protocol::ApiError {
    crate::protocol::ApiError::new(
        crate::protocol::ErrorCode::InputLimit,
        "Docs source registry exceeds its byte budget",
    )
    .details(serde_json::json!({"actual_bytes": actual, "limit_bytes": REGISTRY_BUDGET}))
}

pub(crate) fn list(db: &Connection) -> Result<Vec<Registration>, StorageError> {
    let mut query = db.prepare("SELECT name,path FROM docs_source ORDER BY position")?;
    Ok(query
        .query_map([], |row| {
            Ok(Registration {
                name: row.get(0)?,
                path: PathBuf::from(row.get::<_, String>(1)?),
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn receipt(db: &Connection) -> Result<Option<(String, String)>, StorageError> {
    Ok(db
        .query_row(
            "SELECT config_path,content_hash FROM docs_source_move WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetiredDocs {
    pub(crate) sources: Option<toml::Value>,
}

#[derive(Clone, Debug)]
pub struct MoveReceipt(MoveOutcome);

#[derive(Clone, Debug)]
enum MoveOutcome {
    Committed { path: String, hash: String },
    InvalidLegacy,
    OverBudget,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct MoveNotice {
    key: String,
    config_path: PathBuf,
    state: MoveState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MoveState {
    MovedRemoveFromConfig,
    ChangedAfterMove,
    NotAppliedOverBudget,
    NotAppliedInvalidLegacy,
}

fn digest(value: &toml::Value) -> String {
    crate::digest::sha256_hex(value.to_string())
}

impl MoveReceipt {
    pub(crate) fn notice(&self, path: &std::path::Path, value: &toml::Value) -> Option<MoveNotice> {
        match &self.0 {
            MoveOutcome::Committed {
                path: original,
                hash,
            } => Some(MoveNotice {
                key: "docs.sources".into(),
                config_path: path.into(),
                state: if path.to_string_lossy() == original.as_str() && digest(value) == *hash {
                    MoveState::MovedRemoveFromConfig
                } else {
                    MoveState::ChangedAfterMove
                },
                limit_bytes: None,
            }),
            _ => self.not_applied_notice(path),
        }
    }

    pub(crate) fn not_applied_notice(&self, path: &std::path::Path) -> Option<MoveNotice> {
        let (state, limit_bytes) = match self.0 {
            MoveOutcome::InvalidLegacy => (MoveState::NotAppliedInvalidLegacy, None),
            MoveOutcome::OverBudget => (MoveState::NotAppliedOverBudget, Some(REGISTRY_BUDGET)),
            MoveOutcome::Committed { .. } => return None,
        };
        Some(MoveNotice {
            key: "docs.sources".into(),
            config_path: path.into(),
            state,
            limit_bytes,
        })
    }
}

pub(crate) fn startup(
    db: &mut Connection,
    path: &std::path::Path,
    retired: RetiredDocs,
) -> Result<MoveReceipt, StorageError> {
    startup_transaction(db, path, retired, || Ok(()))
}

fn startup_transaction(
    db: &mut Connection,
    path: &std::path::Path,
    retired: RetiredDocs,
    before_commit: impl FnOnce() -> Result<(), StorageError>,
) -> Result<MoveReceipt, StorageError> {
    let transaction = db.transaction()?;
    if let Some((path, hash)) = receipt(&transaction)? {
        return Ok(MoveReceipt(MoveOutcome::Committed { path, hash }));
    }
    let hash = retired
        .sources
        .as_ref()
        .map_or_else(|| crate::digest::sha256_hex(b""), digest);
    let entries: Vec<Registration> = match retired.sources.map(toml::Value::try_into).transpose() {
        Ok(entries) => entries.unwrap_or_default(),
        Err(_) => return Ok(MoveReceipt(MoveOutcome::InvalidLegacy)),
    };
    if super::sources::validate_registrations(&entries).is_err() {
        return Ok(MoveReceipt(MoveOutcome::InvalidLegacy));
    }
    let path = path.to_string_lossy().into_owned();
    let mut total = used(&transaction)?;
    for entry in entries {
        let path = entry.path.to_str().expect("validated path");
        let row_bytes = charge(&entry.name, path);
        if row_bytes > REGISTRY_BUDGET {
            return Ok(MoveReceipt(MoveOutcome::OverBudget));
        }
        if transaction.execute(
            "INSERT INTO docs_source(name,path) VALUES (?1,?2) ON CONFLICT(name) DO NOTHING",
            params![entry.name, path],
        )? != 0
        {
            total += row_bytes;
            if total > REGISTRY_BUDGET {
                // Roll back the whole import and leave no receipt for the next startup.
                return Ok(MoveReceipt(MoveOutcome::OverBudget));
            }
        }
    }
    transaction.execute(
        "INSERT INTO docs_source_move(singleton,config_path,content_hash) VALUES (1,?1,?2)",
        params![path, hash],
    )?;
    before_commit()?;
    transaction.commit()?;
    Ok(MoveReceipt(MoveOutcome::Committed { path, hash }))
}

pub(crate) fn prepare_path(path: PathBuf) -> Result<PathBuf, crate::protocol::ApiError> {
    use crate::protocol::{ApiError, ErrorCode};
    let path = std::fs::canonicalize(path)
        .map_err(|_| ApiError::new(ErrorCode::TargetUnavailable, "Docs folder is unavailable"))?;
    if !path.is_dir() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Docs source must be a folder",
        ));
    }
    if path.to_str().is_none_or(|path| path.len() > 4096) {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "Docs source paths must be UTF-8 and at most 4096 bytes",
        ));
    }
    Ok(path)
}

pub(crate) fn command(
    db: &Connection,
    command: super::SourceCommand,
) -> Result<serde_json::Value, StorageError> {
    use super::SourceCommand::*;
    use crate::protocol::{ApiError, ErrorCode};
    use serde_json::json;
    if matches!(command, List) {
        return Ok(json!({"items":list(db)?}));
    }
    let name = match &command {
        Add { name, .. } | Update { name, .. } | Remove { name } | Get { name } => name,
        List => unreachable!(),
    };
    if !super::sources::valid_name(name) {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Invalid or reserved docs source name",
        )
        .into());
    }
    let existing: Option<String> = db
        .query_row(
            "SELECT path FROM docs_source WHERE name=?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    let missing = || ApiError::new(ErrorCode::TargetUnavailable, "Unknown docs source");
    match &command {
        Get { .. } => Ok(
            json!({"source": Registration { name:name.clone(),path: existing.ok_or_else(missing)?.into() }}),
        ),
        Remove { .. } => {
            let path = existing.ok_or_else(missing)?;
            db.execute("DELETE FROM docs_source WHERE name=?1", [name])?;
            Ok(
                json!({"source":Registration{name:name.clone(),path:path.into()},"removed":true,"written":true}),
            )
        }
        Add { path, .. } | Update { path, .. } => {
            let add = matches!(command, Add { .. });
            let saved = path.to_str().expect("validated path");
            let written = existing.as_deref() != Some(saved);
            if written {
                match (add, existing) {
                    (true, Some(_)) => {
                        return Err(ApiError::new(
                            ErrorCode::OperationConflict,
                            "The source already has a different path; use docs source update",
                        )
                        .into());
                    }
                    (false, None) => return Err(missing().into()),
                    (true, None) => {
                        admit(db, name, saved, None)?;
                        db.execute(
                            "INSERT INTO docs_source(name,path) VALUES(?1,?2)",
                            params![name, saved],
                        )?;
                    }
                    (false, Some(previous)) => {
                        admit(db, name, saved, Some(&previous))?;
                        db.execute(
                            "UPDATE docs_source SET path=?2 WHERE name=?1",
                            params![name, saved],
                        )?;
                    }
                }
            }
            Ok(
                json!({"source":Registration{name:name.clone(),path:path.clone()},"written":written}),
            )
        }
        List => unreachable!(),
    }
}

fn admit(
    db: &Connection,
    name: &str,
    path: &str,
    previous: Option<&str>,
) -> Result<(), StorageError> {
    let actual = used(db)? - previous.map_or(0, |path| charge(name, path)) + charge(name, path);
    if actual > REGISTRY_BUDGET {
        return Err(limit_error(actual).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_copy_rolls_back_rows_and_receipt_and_committed_copy_is_not_replayed() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("owner.db");
        let open = || Connection::open(&file).unwrap();
        let mut database = open();
        database
            .execute_batch(include_str!("../storage/current.sql"))
            .unwrap();
        let entries = [Registration {
            name: "guide".into(),
            path: root.path().into(),
        }];
        let retired = || RetiredDocs {
            sources: Some(toml::Value::try_from(entries.as_slice()).unwrap()),
        };
        let config = root.path().join("config.toml");
        let failure = startup_transaction(&mut database, &config, retired(), || {
            Err(StorageError::Closed)
        });
        assert!(matches!(failure, Err(StorageError::Closed)));
        drop(database);
        let mut database = open();
        assert!(list(&database).unwrap().is_empty());
        assert!(receipt(&database).unwrap().is_none());
        startup(&mut database, &config, retired()).unwrap();
        assert_eq!(list(&database).unwrap(), entries);
        command(
            &database,
            super::super::SourceCommand::Remove {
                name: "guide".into(),
            },
        )
        .unwrap();
        drop(database);
        let mut database = open();
        startup_transaction(
            &mut database,
            &root.path().join("different.toml"),
            retired(),
            || panic!("reimported"),
        )
        .unwrap();
        assert!(list(&database).unwrap().is_empty());
        assert!(receipt(&database).unwrap().is_some());
    }

    #[test]
    fn registry_budget_refuses_add_and_update_without_hiding_exact_reads() {
        use super::super::SourceCommand::{Add, Get, Update};
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../storage/current.sql"))
            .unwrap();
        let path = PathBuf::from("a");
        command(
            &db,
            Add {
                name: "guide".into(),
                path: path.clone(),
            },
        )
        .unwrap();
        let name = "x".repeat((REGISTRY_BUDGET - charge("guide", "a") - charge("", "a")) as usize);
        command(&db, Add { name, path }).unwrap();
        for operation in [
            Add {
                name: "another".into(),
                path: "a".into(),
            },
            Update {
                name: "guide".into(),
                path: "ab".into(),
            },
        ] {
            let Err(StorageError::Operation(error)) = command(&db, operation) else {
                panic!("oversized write was not refused")
            };
            assert_eq!(error.code, crate::protocol::ErrorCode::InputLimit);
        }
        assert_eq!(
            command(
                &db,
                Get {
                    name: "guide".into()
                }
            )
            .unwrap()["source"]["path"],
            "a"
        );
    }

    #[test]
    fn oversized_legacy_registry_starts_without_import_and_can_be_trimmed() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../storage/current.sql"))
            .unwrap();
        let small = Registration {
            name: "guide".into(),
            path: root.path().into(),
        };
        let large = Registration {
            name: "x".repeat(REGISTRY_BUDGET as usize),
            path: root.path().into(),
        };
        let legacy = |rows: &[Registration]| RetiredDocs {
            sources: Some(toml::Value::try_from(rows).unwrap()),
        };
        let result = startup(&mut db, &config, legacy(&[small.clone(), large])).unwrap();
        assert_eq!(
            result.not_applied_notice(&config).unwrap().state,
            MoveState::NotAppliedOverBudget
        );
        assert!(list(&db).unwrap().is_empty());
        assert!(receipt(&db).unwrap().is_none());
        startup(&mut db, &config, legacy(std::slice::from_ref(&small))).unwrap();
        assert_eq!(list(&db).unwrap(), [small]);
    }
}
