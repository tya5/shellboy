//! The database owns registration order and the one-time TOML copy receipt.
use super::Registration;
use crate::storage::StorageError;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::PathBuf;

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
pub struct MoveReceipt(pub(crate) String, pub(crate) String);

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct MoveNotice {
    key: String,
    config_path: PathBuf,
    state: MoveState,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum MoveState {
    MovedRemoveFromConfig,
    ChangedAfterMove,
}

fn digest(value: &toml::Value) -> String {
    crate::digest::sha256_hex(value.to_string())
}

impl MoveReceipt {
    pub(crate) fn notice(
        &self,
        path: &std::path::Path,
        retired: &RetiredDocs,
    ) -> Option<MoveNotice> {
        let value = retired.sources.as_ref()?;
        Some(MoveNotice {
            key: "docs.sources".into(),
            config_path: path.into(),
            state: if path.to_str() == Some(self.0.as_str()) && digest(value) == self.1 {
                MoveState::MovedRemoveFromConfig
            } else {
                MoveState::ChangedAfterMove
            },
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
        return Ok(MoveReceipt(path, hash));
    }
    let hash = retired
        .sources
        .as_ref()
        .map_or_else(|| crate::digest::sha256_hex(b""), digest);
    let config_error = |message: &str| {
        crate::protocol::ApiError::new(crate::protocol::ErrorCode::ConfigInvalid, message)
    };
    let entries: Vec<Registration> = retired
        .sources
        .map(toml::Value::try_into)
        .transpose()
        .map_err(|_| config_error("Invalid legacy docs.sources registrations"))?
        .unwrap_or_default();
    super::sources::validate_registrations(&entries).map_err(config_error)?;
    let path = path.to_string_lossy().into_owned();
    for entry in entries {
        let path = entry.path.to_str().expect("validated path");
        transaction.execute(
            "INSERT INTO docs_source(name,path) VALUES (?1,?2) ON CONFLICT(name) DO NOTHING",
            params![entry.name, path],
        )?;
    }
    transaction.execute(
        "INSERT INTO docs_source_move(singleton,config_path,content_hash) VALUES (1,?1,?2)",
        params![path, hash],
    )?;
    before_commit()?;
    transaction.commit()?;
    Ok(MoveReceipt(path, hash))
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
            .execute_batch("CREATE TABLE schema_migration(version INTEGER, name TEXT)")
            .unwrap();
        database
            .execute_batch(include_str!("../../migrations/next_docs_registry.sql"))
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
                        db.execute(
                            "INSERT INTO docs_source(name,path) VALUES(?1,?2)",
                            params![name, saved],
                        )?;
                    }
                    (false, Some(_)) => {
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
