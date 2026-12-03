//! Copies legacy TOML paths into the persisted global instruction prefix.
use super::LayerSource;
use crate::{
    config::retired::{MoveReceipt, PreparedMove, digest},
    storage::StorageError,
};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub(crate) enum PrefixEntry {
    Existing(String),
    New(PathBuf),
}

pub(crate) fn prepare_move(
    tx: &Transaction<'_>,
    path: &Path,
    legacy: Option<toml::Value>,
) -> Result<PreparedMove<Vec<PrefixEntry>>, StorageError> {
    if let Some((path, hash)) = tx
        .query_row(
            "SELECT config_path,content_hash FROM instruction_move WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
    {
        return Ok(PreparedMove::Settled(MoveReceipt::committed(path, hash)));
    }
    let hash = legacy
        .as_ref()
        .map_or_else(|| crate::digest::sha256_hex(b""), digest);
    const LEGACY_LIST_CAPACITY: usize = 8;
    let paths: Vec<PathBuf> = match legacy.map(toml::Value::try_into).transpose() {
        Ok(paths) => paths.unwrap_or_default(),
        Err(_) => return Ok(PreparedMove::Settled(MoveReceipt::invalid_legacy())),
    };
    if paths.len() > LEGACY_LIST_CAPACITY || paths.iter().any(|path| !super::valid_file_path(path))
    {
        return Ok(PreparedMove::Settled(MoveReceipt::invalid_legacy()));
    }
    let mut remaining: HashMap<_, Option<String>> = paths.iter().map(|path| (path, None)).collect();
    if !remaining.is_empty() {
        // If the user declared the same file more than once, reuse the first
        // such layer in registry order without changing the others.
        let mut query = tx.prepare("SELECT id,json_extract(source_json,'$.path') FROM instruction_layer WHERE thread_id IS NULL AND owner='user' AND json_extract(source_json,'$.kind')='file' ORDER BY layer_order,id")?;
        let mut rows = query.query([])?;
        let mut unmatched = remaining.len();
        while unmatched != 0
            && let Some(row) = rows.next()?
        {
            let existing = PathBuf::from(row.get::<_, String>(1)?);
            if let Some(id @ None) = remaining.get_mut(&existing) {
                *id = Some(row.get(0)?);
                unmatched -= 1;
            }
        }
    }
    let rows = paths
        .iter()
        .filter_map(|path| {
            remaining.remove(path).map(|entry| {
                entry.map_or_else(|| PrefixEntry::New(path.clone()), PrefixEntry::Existing)
            })
        })
        .collect();
    let path = path.to_string_lossy().into_owned();
    Ok(PreparedMove::Pending { path, hash, rows })
}

pub(crate) fn contribute_move(
    tx: &Transaction<'_>,
    prepared: PreparedMove<Vec<PrefixEntry>>,
) -> Result<MoveReceipt, StorageError> {
    prepared.contribute(|path, hash, rows| {
        for (order, entry) in rows.into_iter().enumerate() {
            match entry {
                PrefixEntry::Existing(id) => {
                    tx.execute("UPDATE instruction_layer SET moved_prefix=1,layer_order=?1 WHERE thread_id IS NULL AND owner='user' AND id=?2", params![order as i64, id])?;
                }
                PrefixEntry::New(path) => {
                    let registration = uuid::Uuid::new_v4().to_string();
                    let id = format!("moved-{registration}");
                    let source = serde_json::to_string(&LayerSource::File { path }).expect("validated path encodes");
                    tx.execute("INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json,moved_prefix) VALUES(NULL,'user',?1,?2,?3,?4,1)", params![id, registration, order as i64, source])?;
                }
            }
        }
        tx.execute("INSERT INTO instruction_move(singleton,config_path,content_hash) VALUES(1,?1,?2)", params![path, hash])?;
        Ok(())
    })
}
