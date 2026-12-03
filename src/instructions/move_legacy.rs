//! Copies legacy TOML paths into the persisted global instruction prefix.
use super::LayerSource;
use crate::{
    config::retired::{MoveReceipt, PreparedMove, digest},
    storage::StorageError,
};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(crate) fn prepare_move(
    tx: &Transaction<'_>,
    path: &Path,
    legacy: Option<toml::Value>,
) -> Result<PreparedMove<Vec<LayerSource>>, StorageError> {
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
    // Keep the existing user's identity and position. Only unmatched paths
    // are copied into the prefix; the hash covers the whole legacy list.
    let mut remaining: HashSet<_> = paths.iter().collect();
    if !remaining.is_empty() {
        let mut query = tx.prepare("SELECT json_extract(source_json,'$.path') FROM instruction_layer WHERE thread_id IS NULL AND owner='user' AND json_extract(source_json,'$.kind')='file'")?;
        let mut rows = query.query([])?;
        while !remaining.is_empty()
            && let Some(row) = rows.next()?
        {
            let existing = PathBuf::from(row.get::<_, String>(0)?);
            remaining.remove(&existing);
        }
    }
    let rows = paths
        .iter()
        .filter(|path| remaining.remove(*path))
        .map(|path| LayerSource::File { path: path.clone() })
        .collect();
    let path = path.to_string_lossy().into_owned();
    Ok(PreparedMove::Pending { path, hash, rows })
}

pub(crate) fn contribute_move(
    tx: &Transaction<'_>,
    prepared: PreparedMove<Vec<LayerSource>>,
) -> Result<MoveReceipt, StorageError> {
    prepared.contribute(|path, hash, rows| {
        for (order, source) in rows.into_iter().enumerate() {
            let registration = uuid::Uuid::new_v4().to_string();
            let id = format!("moved-{registration}");
            let source = serde_json::to_string(&source).expect("validated path encodes");
            tx.execute("INSERT INTO instruction_layer(thread_id,owner,id,registration_id,layer_order,source_json,moved_prefix) VALUES(NULL,'user',?1,?2,?3,?4,1)", params![id, registration, order as i64, source])?;
        }
        tx.execute("INSERT INTO instruction_move(singleton,config_path,content_hash) VALUES(1,?1,?2)", params![path, hash])?;
        Ok(())
    })
}
