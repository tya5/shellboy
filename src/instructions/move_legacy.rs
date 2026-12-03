//! Copies legacy TOML paths into the persisted global instruction prefix.
use super::LayerSource;
use crate::{
    config::retired::{MoveReceipt, digest},
    storage::StorageError,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(crate) fn startup(
    db: &mut Connection,
    path: &Path,
    legacy: Option<toml::Value>,
) -> Result<MoveReceipt, StorageError> {
    copy(db, path, legacy, || Ok(()))
}

fn copy(
    db: &mut Connection,
    path: &Path,
    legacy: Option<toml::Value>,
    before_commit: impl FnOnce() -> Result<(), StorageError>,
) -> Result<MoveReceipt, StorageError> {
    let tx = db.transaction()?;
    if let Some((path, hash)) = tx
        .query_row(
            "SELECT config_path,content_hash FROM instruction_move WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
    {
        return Ok(MoveReceipt::committed(path, hash));
    }
    let hash = legacy
        .as_ref()
        .map_or_else(|| crate::digest::sha256_hex(b""), digest);
    let paths: Vec<PathBuf> = match legacy.map(toml::Value::try_into).transpose() {
        Ok(paths) => paths.unwrap_or_default(),
        Err(_) => return Ok(MoveReceipt::invalid_legacy()),
    };
    if paths.len() > 8
        || paths
            .iter()
            .any(|path| !path.is_absolute() || path.to_str().is_none_or(|text| text.len() > 4096))
    {
        return Ok(MoveReceipt::invalid_legacy());
    }
    let mut seen = HashSet::new();
    for (order, path) in paths.into_iter().enumerate() {
        if !seen.insert(path.clone()) {
            continue;
        }
        let registration = uuid::Uuid::new_v4().to_string();
        let id = format!("moved-{registration}");
        let source =
            serde_json::to_string(&LayerSource::File { path }).expect("validated path encodes");
        tx.execute("INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json,moved_prefix) VALUES(NULL,'user',?1,?2,?3,?4,1)", params![id, registration, order as i64, source])?;
    }
    let path = path.to_string_lossy().into_owned();
    tx.execute(
        "INSERT INTO instruction_move(singleton,config_path,content_hash) VALUES(1,?1,?2)",
        params![path, hash],
    )?;
    before_commit()?;
    tx.commit()?;
    Ok(MoveReceipt::committed(path, hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_instruction_copy_rolls_back_and_never_replays_a_committed_move() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("owner.db");
        let path = root.path().join("config.toml");
        let legacy = || {
            Some(
                toml::Value::try_from([root.path().join("a.md"), root.path().join("b.md")])
                    .unwrap(),
            )
        };
        let mut db = Connection::open(&file).unwrap();
        db.execute_batch(include_str!("../storage/current.sql"))
            .unwrap();
        assert!(matches!(
            copy(&mut db, &path, legacy(), || Err(StorageError::Closed)),
            Err(StorageError::Closed)
        ));
        drop(db);
        let mut db = Connection::open(&file).unwrap();
        let count = |db: &Connection, table| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(count(&db, "instruction_layer"), 0);
        assert_eq!(count(&db, "instruction_move"), 0);
        startup(&mut db, &path, legacy()).unwrap();
        assert_eq!(count(&db, "instruction_layer"), 2);
        db.execute("DELETE FROM instruction_layer", []).unwrap();
        drop(db);
        let mut db = Connection::open(&file).unwrap();
        copy(&mut db, &root.path().join("other.toml"), legacy(), || {
            panic!("copied twice")
        })
        .unwrap();
        assert_eq!(count(&db, "instruction_layer"), 0);
    }
}
