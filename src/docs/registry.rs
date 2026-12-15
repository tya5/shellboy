//! The database owns registration order and the one-time TOML copy receipt.
use super::Registration;
use crate::{
    config::retired::{MoveReceipt, PreparedMove, digest},
    protocol::ApiError,
    storage::StorageError,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::PathBuf;

// Every legacy TOML row spends at least four syntax bytes in addition to its
// decoded name and path. JSON needs at most six bytes per input byte and at
// most 24 structural bytes per row, so this also caps the list wire payload.
const REGISTRY_BUDGET: u64 = crate::config_edit::MAX_FILE_BYTES;
const ROW_OVERHEAD: u64 = 4;
// Persisted List rows are bounded by 6 MiB above. Independently cap the
// encoded launch array at 1 MiB, including brackets, for owner-wide status.
const STATUS_LAUNCH_DOCS_BYTES: u64 = REGISTRY_BUDGET;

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
    byte_limit(actual, REGISTRY_BUDGET)
}

fn byte_limit(actual: u64, limit: u64) -> crate::protocol::ApiError {
    crate::protocol::ApiError::new(
        crate::protocol::ErrorCode::InputLimit,
        "Docs source registry exceeds its byte budget",
    )
    .details(serde_json::json!({"actual_bytes": actual, "limit_bytes": limit}))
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

pub(crate) fn prepare_move(
    transaction: &rusqlite::Transaction<'_>,
    path: &std::path::Path,
    retired: RetiredDocs,
) -> Result<PreparedMove<Vec<Registration>>, StorageError> {
    if let Some((path, hash)) = receipt(transaction)? {
        return Ok(PreparedMove::Settled(MoveReceipt::committed(path, hash)));
    }
    let hash = retired
        .sources
        .as_ref()
        .map_or_else(|| crate::digest::sha256_hex(b""), digest);
    let entries: Vec<Registration> = match retired.sources.map(toml::Value::try_into).transpose() {
        Ok(entries) => entries.unwrap_or_default(),
        Err(_) => return Ok(PreparedMove::Settled(MoveReceipt::invalid_legacy())),
    };
    if super::sources::validate_registrations(&entries).is_err() {
        return Ok(PreparedMove::Settled(MoveReceipt::invalid_legacy()));
    }
    let path = path.to_string_lossy().into_owned();
    // Refusal must leave this registry untouched without aborting the other move.
    let mut total = used(transaction)?;
    let mut admitted = Vec::new();
    let mut existing = transaction.prepare_cached("SELECT path FROM docs_source WHERE name=?1")?;
    for entry in entries {
        let path = entry.path.to_str().expect("validated path");
        match existing
            .query_row([&entry.name], |row| row.get::<_, String>(0))
            .optional()?
        {
            Some(current) if current == path => continue,
            Some(_) => return Ok(PreparedMove::Settled(MoveReceipt::conflict())),
            None => {}
        }
        total += charge(&entry.name, path);
        if total > REGISTRY_BUDGET {
            return Ok(PreparedMove::Settled(MoveReceipt::over_budget(
                REGISTRY_BUDGET,
            )));
        }
        admitted.push(entry);
    }
    Ok(PreparedMove::Pending {
        path,
        hash,
        rows: admitted,
    })
}

pub(crate) fn contribute_move(
    transaction: &rusqlite::Transaction<'_>,
    prepared: PreparedMove<Vec<Registration>>,
) -> Result<MoveReceipt, StorageError> {
    prepared.contribute(|path, hash, rows| {
        for entry in rows {
            transaction.execute(
                "INSERT INTO docs_source(name,path) VALUES (?1,?2)",
                params![entry.name, entry.path.to_str().expect("validated path")],
            )?;
        }
        transaction.execute(
            "INSERT INTO docs_source_move(singleton,config_path,content_hash) VALUES (1,?1,?2)",
            params![path, hash],
        )?;
        Ok(())
    })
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

fn launch_collision(name: &str, reason: &str) -> crate::protocol::ApiError {
    use crate::protocol::{ApiError, ErrorCode};
    ApiError::new(
        ErrorCode::OperationConflict,
        "Launch Docs source name is already reserved",
    )
    .hint("Choose a different name for --docs-source")
    .details(serde_json::json!({"name": name, "reason": reason}))
}

pub(crate) fn entry(row: Registration, launch: bool) -> crate::protocol::DocsSourceEntry {
    crate::protocol::DocsSourceEntry {
        name: row.name,
        path: row.path,
        launch_provided: launch.then_some(true),
        read_only: launch.then_some(true),
    }
}

pub(crate) fn prepare_launch(
    values: Vec<String>,
    cwd: &std::path::Path,
) -> Result<Vec<Registration>, crate::protocol::ApiError> {
    use crate::protocol::{ApiError, ErrorCode};
    let mut names = std::collections::HashSet::new();
    let mut rows = Vec::new();
    let mut total = 0;
    for value in &values {
        let (name, path) = value
            .split_once('=')
            .filter(|(_, path)| !path.is_empty())
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidArgument,
                    "Use --docs-source NAME=PATH with a nonempty folder path",
                )
            })?;
        if name == "shellboy" {
            return Err(launch_collision(name, "bundled_docs_source"));
        }
        if !super::sources::valid_name(name) {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "Invalid Docs source name",
            ));
        }
        if !names.insert(name) {
            return Err(launch_collision(name, "duplicate_launch_docs_source"));
        }
        let path = prepare_path(cwd.join(path))?;
        let row = Registration {
            name: name.into(),
            path,
        };
        total += launch_wire_charge(&row);
        // One byte per row accounts for commas plus the opening bracket.
        if total + 1 > STATUS_LAUNCH_DOCS_BYTES {
            return Err(byte_limit(total + 1, STATUS_LAUNCH_DOCS_BYTES));
        }
        rows.push(row);
    }
    Ok(rows)
}

fn launch_wire_charge(row: &Registration) -> u64 {
    // Count the same entry consumed by both wire projections, plus a delimiter.
    serde_json::to_vec(&entry(row.clone(), true))
        .expect("validated Docs entry")
        .len() as u64
        + 1
}

pub(crate) fn reserve_launch(db: &Connection, launch: &[Registration]) -> Result<(), StorageError> {
    if launch.is_empty() {
        return Ok(());
    }
    let mut exists = db.prepare_cached("SELECT EXISTS(SELECT 1 FROM docs_source WHERE name=?1)")?;
    for row in launch {
        if exists.query_row([&row.name], |row| row.get::<_, bool>(0))? {
            return Err(launch_collision(&row.name, "persisted_docs_source").into());
        }
    }
    Ok(())
}

pub(crate) enum SavedAction {
    Get,
    Remove { expected_path: Option<String> },
    Write { path: PathBuf, add: bool },
}

pub(crate) enum Resolution {
    Immediate(Result<serde_json::Value, ApiError>),
    Database(DatabaseRequest),
}

pub(crate) enum DatabaseRequest {
    List,
    Saved { name: String, action: SavedAction },
}

pub(crate) fn resolve(launch: &[Registration], command: super::SourceCommand) -> Resolution {
    use super::SourceCommand::*;
    use crate::protocol::ErrorCode;
    let (name, action) = match command {
        List => return Resolution::Database(DatabaseRequest::List),
        Get { name } => (name, SavedAction::Get),
        Remove {
            name,
            expected_path,
        } => (name, SavedAction::Remove { expected_path }),
        Add { name, path } => (name, SavedAction::Write { path, add: true }),
        Update { name, path } => (name, SavedAction::Write { path, add: false }),
    };
    if let Some(row) = launch.iter().find(|row| row.name == name) {
        return Resolution::Immediate(if matches!(action, SavedAction::Get) {
            Ok(serde_json::json!({"source": entry(row.clone(), true)}))
        } else {
            Err(launch_collision(&name, "active_launch_docs_source"))
        });
    }
    if !super::sources::valid_name(&name) {
        return Resolution::Immediate(Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "Invalid or reserved docs source name",
        )));
    }
    Resolution::Database(DatabaseRequest::Saved { name, action })
}

pub(crate) fn execute(
    db: &Connection,
    launch: &[Registration],
    request: DatabaseRequest,
) -> Result<(serde_json::Value, bool), StorageError> {
    use crate::protocol::{DocsSourceListResult, ErrorCode};
    use serde_json::json;
    let (name, action) = match request {
        DatabaseRequest::List => {
            let items = list(db)?
                .into_iter()
                .map(|row| entry(row, false))
                .chain(launch.iter().cloned().map(|row| entry(row, true)))
                .collect();
            return Ok((json!(DocsSourceListResult { items }), false));
        }
        DatabaseRequest::Saved { name, action } => (name, action),
    };
    let name = &name;
    if let SavedAction::Remove { expected_path } = &action {
        return remove(db, name, expected_path.as_deref());
    }
    let existing = saved_path(db, name)?;
    match action {
        SavedAction::Get => Ok((
            json!({"source": Registration { name:name.clone(),path: existing.ok_or_else(missing)?.into() }}),
            false,
        )),
        SavedAction::Remove { .. } => unreachable!(),
        SavedAction::Write { path, add } => {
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
            Ok((
                json!({"source":Registration{name:name.clone(),path:path.clone()},"written":written}),
                written,
            ))
        }
    }
}

#[cfg(test)]
pub(crate) fn command(
    db: &Connection,
    command: super::SourceCommand,
) -> Result<serde_json::Value, StorageError> {
    match resolve(&[], command) {
        Resolution::Immediate(reply) => reply.map_err(Into::into),
        Resolution::Database(request) => execute(db, &[], request).map(|(value, _)| value),
    }
}

fn saved_path(db: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT path FROM docs_source WHERE name=?1",
        [name],
        |row| row.get(0),
    )
    .optional()
}

fn missing() -> crate::protocol::ApiError {
    crate::protocol::ApiError::new(
        crate::protocol::ErrorCode::TargetUnavailable,
        "Unknown docs source",
    )
}

fn remove(
    db: &Connection,
    name: &str,
    expected: Option<&str>,
) -> Result<(serde_json::Value, bool), StorageError> {
    use crate::protocol::{DocsSourceRemoveResult, DocsSourceRemoveState};
    let tx = db.unchecked_transaction()?;
    let path = saved_path(&tx, name)?.ok_or_else(missing)?;
    let removed = expected.is_none_or(|expected| expected == path);
    if removed {
        tx.execute("DELETE FROM docs_source WHERE name=?1", [name])?;
    }
    tx.commit()?;
    Ok((
        serde_json::json!(DocsSourceRemoveResult {
            source: Registration {
                name: name.into(),
                path: path.into()
            },
            removed,
            written: removed,
            state: (!removed).then_some(DocsSourceRemoveState::Changed),
        }),
        removed,
    ))
}

fn admit(
    db: &Connection,
    name: &str,
    path: &str,
    previous: Option<&str>,
) -> Result<(), StorageError> {
    let persisted = used(db)? - previous.map_or(0, |path| charge(name, path)) + charge(name, path);
    if persisted > REGISTRY_BUDGET {
        return Err(limit_error(persisted).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_persisted_registry_accepts_launch() {
        use super::super::SourceCommand::{Add, Update};
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!(concat!(
            env!("SHELLBOY_SCHEMA_DIR"),
            "/current.sql"
        )))
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let launch = prepare_launch(vec!["launch=.".into()], root.path()).unwrap();
        let name = "a".repeat(REGISTRY_BUDGET as usize - 6);
        command(
            &db,
            Add {
                name: name.clone(),
                path: "a".into(),
            },
        )
        .unwrap();
        reserve_launch(&db, &launch).unwrap();
        command(
            &db,
            Update {
                name: name.clone(),
                path: "ab".into(),
            },
        )
        .unwrap();
        reserve_launch(&db, &launch).unwrap();
        let (reply, _) = execute(&db, &launch, DatabaseRequest::List).unwrap();
        assert_eq!(reply["items"][0]["name"], name);
        assert_eq!(reply["items"][0]["path"], "ab");
        assert_eq!(reply["items"][1]["name"], "launch");
        assert_eq!(reply["items"][1]["read_only"], true);
    }

    #[test]
    fn registry_budget_refuses_add_and_update_without_hiding_exact_reads() {
        use super::super::SourceCommand::{Add, Get, Update};
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!(concat!(
            env!("SHELLBOY_SCHEMA_DIR"),
            "/current.sql"
        )))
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
                },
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
        db.execute_batch(include_str!(concat!(
            env!("SHELLBOY_SCHEMA_DIR"),
            "/current.sql"
        )))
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
        let import = |db: &mut Connection, rows: &[Registration]| {
            let tx = db.transaction().unwrap();
            let prepared = prepare_move(&tx, &config, legacy(rows)).unwrap();
            let receipt = contribute_move(&tx, prepared).unwrap();
            tx.commit().unwrap();
            receipt
        };
        let result = import(&mut db, &[small.clone(), large]);
        assert_eq!(
            serde_json::to_value(result.not_applied_notice("docs.sources", &config)).unwrap()["state"],
            "not_applied_over_budget"
        );
        assert!(list(&db).unwrap().is_empty());
        assert!(receipt(&db).unwrap().is_none());
        import(&mut db, std::slice::from_ref(&small));
        assert_eq!(list(&db).unwrap(), [small]);
    }
}
