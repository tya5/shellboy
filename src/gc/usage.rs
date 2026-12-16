//! Logical byte accounting and physical storage observations.
use super::{Result, sql_error};
use crate::protocol::{ApiError, ErrorCode};
use rusqlite::Connection;
use std::path::Path;

#[derive(Default)]
pub(super) struct Logical {
    pub(super) history: u64,
    pub(super) raw: u64,
    pub(super) index: u64,
    pub(super) managed: u64,
    pub(super) reusable: u64,
}
impl Logical {
    pub(super) fn total(&self) -> u64 {
        self.history
            .saturating_add(self.raw)
            .saturating_add(self.index)
            .saturating_add(self.managed)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn sum(db: &Connection, sql: &str) -> Result<u64> {
    db.query_row(sql, [], |row| row.get::<_, i64>(0))
        .map(|value| value as u64)
        .map_err(sql_error)
}
/// O(1): exact byte counters maintained by schema22 triggers in the same
/// transaction as every counted write (storage design #171).
pub(super) fn logical_usage(db: &Connection) -> Result<Logical> {
    let mut counters = db
        .prepare_cached("SELECT category,logical_bytes FROM quota_counter WHERE category IN ('logical.history','logical.raw','logical.managed','logical.index')")
        .map_err(sql_error)?;
    let mut logical = Logical::default();
    let rows = counters
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(sql_error)?;
    let mut seen = 0;
    for row in rows {
        let (category, bytes) = row.map_err(sql_error)?;
        let bytes = u64::try_from(bytes).unwrap_or(0);
        seen += 1;
        match category.as_str() {
            "logical.history" => logical.history = bytes,
            "logical.raw" => logical.raw = bytes,
            "logical.managed" => logical.managed = bytes,
            _ => logical.index = bytes,
        }
    }
    if seen != 4 {
        return Err(ApiError::new(
            ErrorCode::SaveFailed,
            "Logical usage counters are missing; the schema22 migration did not complete",
        ));
    }
    let free: u64 = db
        .query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0))
        .map_err(sql_error)? as u64;
    let page: u64 = db
        .query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0))
        .map_err(sql_error)? as u64;
    logical.reusable = free.saturating_mul(page);
    Ok(logical)
}

/// The raw output total alone, for capacity-driven raw retention.
pub(super) fn raw_total(db: &Connection) -> Result<u64> {
    db.query_row(
        "SELECT logical_bytes FROM quota_counter WHERE category='logical.raw'",
        [],
        |row| row.get::<_, i64>(0),
    )
    .map(|bytes| u64::try_from(bytes).unwrap_or(0))
    .map_err(sql_error)
}

pub(super) struct Physical {
    pub db: u64,
    pub wal: u64,
    pub managed: u64,
    pub logs: u64,
    pub rotated_logs: u64,
    pub free: Option<u64>,
}

pub(super) fn physical_usage(directory: &Path) -> Result<Physical> {
    fn size(path: &Path) -> Result<u64> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) => Ok(meta.len()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(ApiError::new(ErrorCode::IoFailed, error.to_string())),
        }
    }
    fn files(path: &Path) -> Result<u64> {
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(ApiError::new(ErrorCode::IoFailed, error.to_string())),
        };
        let mut total = 0u64;
        for entry in entries {
            let entry =
                entry.map_err(|error| ApiError::new(ErrorCode::IoFailed, error.to_string()))?;
            let meta = std::fs::symlink_metadata(entry.path())
                .map_err(|error| ApiError::new(ErrorCode::IoFailed, error.to_string()))?;
            if !meta.is_dir() {
                total = total.saturating_add(meta.len());
            }
        }
        Ok(total)
    }
    let logs_dir = directory.join("logs");
    Ok(Physical {
        db: size(&directory.join("shellboy.db"))?,
        wal: size(&directory.join("shellboy.db-wal"))?,
        managed: files(&directory.join("managed/clipboard"))?
            .saturating_add(files(&directory.join("tmp"))?),
        logs: files(&logs_dir)?,
        rotated_logs: crate::storage::logs::rotated_bytes(&logs_dir)?,
        free: super::disk::volume_free(directory),
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn linked_logs_keep_total_without_counting_rotations() {
        let root = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        std::fs::write(target.path().join("shellboy.log.1"), "old").unwrap();
        std::os::unix::fs::symlink(target.path(), root.path().join("logs")).unwrap();
        let usage = physical_usage(root.path()).unwrap();
        assert_eq!(usage.logs, 3);
        assert_eq!(usage.rotated_logs, 0);
    }

    const HISTORY_REFERENCE_QUERIES: &[&str] = &[
        "SELECT COALESCE(SUM(COALESCE(octet_length(token),0)+COALESCE(octet_length(reason),0)+COALESCE(octet_length(trigger_json),0)+COALESCE(octet_length(closed_spill),0)+COALESCE(octet_length(active_spill),0)+COALESCE(octet_length(closed_summary),0)+COALESCE(octet_length(active_summary),0)+COALESCE(octet_length(failure_json),0)+COALESCE(octet_length(outcome),0)+COALESCE(octet_length(result_json),0)+COALESCE(octet_length(ended_at),0)),0) FROM automatic_compaction",
        "SELECT COALESCE(SUM(length(CAST(payload_json AS BLOB))),0) FROM node",
        "SELECT COALESCE(SUM(length(CAST(payload_json AS BLOB))),0) FROM output_item",
        "SELECT COALESCE(SUM(length(CAST(body AS BLOB))),0) FROM instruction_snapshot",
        "SELECT COALESCE(SUM(length(CAST(body_json AS BLOB))),0) FROM draft",
        "SELECT COALESCE(SUM(COALESCE(length(CAST(input_manifest_json AS BLOB)),0)+COALESCE(length(CAST(error_json AS BLOB)),0)+COALESCE(length(CAST(usage_json AS BLOB)),0)),0) FROM model_attempt",
        "SELECT COALESCE(SUM(length(CAST(payload_ref_json AS BLOB))+length(CAST(source_json AS BLOB))),0) FROM event",
        "SELECT COALESCE(SUM(length(CAST(sender_json AS BLOB))+COALESCE(length(CAST(result_json AS BLOB)),0)),0) FROM receipt",
        "SELECT COALESCE(SUM(length(CAST(origin_json AS BLOB))+COALESCE(length(CAST(result_ref_json AS BLOB)),0)),0) FROM operation_receipt",
        "SELECT COALESCE(SUM(length(CAST(arguments_json AS BLOB))),0) FROM tool_call",
        "SELECT COALESCE(SUM(length(CAST(value AS BLOB))),0) FROM app_meta WHERE key LIKE 'summary.part.%' OR key LIKE 'wait.pending.%' OR key LIKE 'compact.result.%' OR key LIKE 'revisit.%'",
        "SELECT COALESCE(SUM(octet_length(owner)+octet_length(id)+octet_length(registration_id)+octet_length(source_json)),0) FROM instruction_layer",
    ];
    const INDEX_REFERENCE_QUERIES: &[&str] = &[
        "SELECT COALESCE(SUM(s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END)),0) FROM embedding_chunk c JOIN index_space s ON s.id=c.space_id",
        "SELECT COALESCE(SUM(length(CAST(value AS BLOB))),0) FROM app_meta WHERE key LIKE 'index.%'",
    ];

    fn current_schema() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        initialize_current(&db);
        db
    }

    fn initialize_current(db: &Connection) {
        crate::storage::bootstrap_current(db).unwrap();
        // Deliberately isolate accounting from FK graph setup; real GC/Store
        // integration tests exercise the enabled-FK mutation paths separately.
        db.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    }

    fn layer_source(text: &str) -> String {
        serde_json::to_string(&crate::instructions::LayerSource::Text { text: text.into() })
            .unwrap()
    }

    fn seed(db: &Connection) {
        db.execute("INSERT INTO instruction_layer(owner,id,registration_id,layer_order,source_json) VALUES('user','fixture','first',0,?1)", [layer_source("日本語")]).unwrap();
        db.execute_batch(r#"
INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES('n','message','now','{"text":"日本語🌿"}',999);
INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id)VALUES('a',0,'message','completed','{"text":"audit 日本語"}','n');
INSERT INTO instruction_snapshot(id,source_path,content_hash,body,created_at)VALUES('i','/fixture','hash','instructions 日本語'||char(0)||'tail','now');
INSERT INTO draft(id,revision,body_json,state,updated_at)VALUES('d',0,'{"text":"draft 🌿"}','editing','now');
INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,usage_json,started_at)VALUES('conversation','t','a','u',0,0,'p','m',0,'completed','["日本語"]',NULL,'{"tokens":2}','now');
INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at)VALUES('e','fixture','{"source":"日本語"}','t','{"payload":"🌿"}','now');
INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)VALUES('r','client','{"sender":"🌿"}','t','n','accepted','now',NULL);
INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at,reserved_bytes)VALUES('o','instance','{"origin":"日本語"}','hash','pending','{"result":"🌿"}','now',1048576);
INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g','c',0,'shell','{"command":"echo 日本語"}','completed');
INSERT INTO output_chunk VALUES('x',0,'stdout',0,x'00ff80fe','now');
INSERT INTO managed_file(id,absolute_path,state,raw_size,created_at)VALUES('ready','/ready','ready',17,'now'),('deleting','/deleting','deleting',19,'now'),('deleted','/deleted','deleted',999,'now'),('creating','/creating','creating',NULL,'now'),('failed','/failed','failed',23,'now');
INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name) VALUES('s1','p','m',3,'v','active','vec1'),('s2','p','m',7,'v','inactive','vec2'),('empty','p','m',9223372036854775807,'v','candidate','empty_vec');
INSERT INTO embedding_chunk VALUES('c1','j1','s1','n',0,0,1,'hash',1),('c2','j2','s1','n',0,1,2,'hash',2),('c3','j3','s2','n',0,0,1,'hash',1);
INSERT INTO app_meta(key,value)VALUES('summary.part.fixture','summary 日本語'),('wait.pending.fixture','wait 🌿'),('compact.result.fixture','compact 日本語'),('revisit.fixture','revisit 日本語'),('index.preview.fixture','preview 🌿'),('index.input.fixture','input 日本語'),('index.bootstrap.bad','broken JSON'),('unrelated.fixture','large uncounted 日本語');
"#).unwrap();
    }

    fn assert_reference(db: &Connection) {
        let actual = logical_usage(db).unwrap();
        let measure = |queries: &[&str]| queries.iter().map(|q| sum(db, q).unwrap()).sum::<u64>();
        assert_eq!(actual.history, measure(HISTORY_REFERENCE_QUERIES));
        assert_eq!(
            actual.raw,
            measure(&["SELECT COALESCE(SUM(length(bytes)),0) FROM output_chunk"])
        );
        assert_eq!(
            actual.managed,
            measure(&["SELECT COALESCE(SUM(raw_size),0) FROM managed_file WHERE state<>'deleted'"])
        );
        assert_eq!(actual.index, measure(INDEX_REFERENCE_QUERIES));
    }

    #[test]
    fn byte_indexes_match_reference_payload_measurements_after_mutation_and_rollback() {
        let mut db = current_schema();
        seed(&db);
        let payload: i64 = db
            .query_row(
                "SELECT length(CAST(payload_json AS BLOB)) FROM node",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(
            payload, 999,
            "fixture must not assume payload_bytes is authoritative"
        );
        assert_reference(&db);
        let before = logical_usage(&db).unwrap().total();
        {
            let tx = db.transaction().unwrap();
            tx.execute(
                "UPDATE instruction_layer SET source_json=?1, registration_id='replacement'",
                [layer_source("changed")],
            )
            .unwrap();
            tx.execute_batch("UPDATE node SET payload_json=NULL,payload_bytes=0; UPDATE output_item SET payload_json='{\"type\":\"tombstone\"}'; DELETE FROM output_chunk; UPDATE managed_file SET state='deleted'; UPDATE model_attempt SET error_json='{\"error\":\"日本語\"}'; UPDATE operation_receipt SET result_ref_json=NULL,reserved_bytes=0; DELETE FROM app_meta WHERE key LIKE 'index.%'; UPDATE index_space SET dimension=11 WHERE id='s1'; DELETE FROM embedding_chunk WHERE id='c3';").unwrap();
            assert_reference(&tx);
            assert_ne!(logical_usage(&tx).unwrap().total(), before);
            tx.rollback().unwrap();
        }
        assert_reference(&db);
        assert_eq!(logical_usage(&db).unwrap().total(), before);
        db.execute_batch("DELETE FROM node; DELETE FROM output_item; DELETE FROM instruction_snapshot; DELETE FROM instruction_layer; DELETE FROM draft; DELETE FROM model_attempt; DELETE FROM event; DELETE FROM receipt; DELETE FROM operation_receipt; DELETE FROM tool_call; DELETE FROM output_chunk; DELETE FROM managed_file; DELETE FROM embedding_chunk; DELETE FROM index_space; DELETE FROM app_meta;").unwrap();
        assert_reference(&db);
        assert_eq!(logical_usage(&db).unwrap().total(), 0);
    }
}
