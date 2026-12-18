//! Read-only verification of persisted recovery units before owner admission.
use super::StorageError;
use rusqlite::{Connection, ToSql, params};

mod checks;
mod indexes;

const ROWID_BUCKET_WIDTH: i64 = 256;

fn invalid(detail: impl std::fmt::Display) -> StorageError {
    StorageError::Schema(format!("dirty-unit verification: {detail}"))
}

fn rowid_bounds(bucket: i64) -> Result<(i64, i64), StorageError> {
    let lo = bucket
        .checked_mul(ROWID_BUCKET_WIDTH)
        .ok_or_else(|| invalid("rowid bucket outside the SQLite rowid range"))?;
    // An inclusive endpoint also represents the final bucket ending at i64::MAX.
    Ok((lo, lo + (ROWID_BUCKET_WIDTH - 1)))
}

fn verify_node_bucket(db: &Connection, lo: i64, hi: i64) -> Result<(), StorageError> {
    let mut statement = db.prepare_cached(
        "SELECT payload_json,body_hash FROM node NOT INDEXED
         WHERE rowid BETWEEN ?1 AND ?2 AND payload_json IS NOT NULL AND body_hash IS NOT NULL",
    )?;
    let mut rows = statement.query(params![lo, hi])?;
    while let Some(row) = rows.next()? {
        // Legacy nodes may have no hash; collected nodes may retain their old
        // hash after deleting the body. Neither yields a comparable pair.
        let body = row
            .get_ref(0)?
            .as_str()
            .map_err(|_| invalid("non-text node payload"))?;
        let hash = row
            .get_ref(1)?
            .as_str()
            .map_err(|_| invalid("non-text node hash"))?;
        if crate::digest::sha256_hex(body.as_bytes()) != hash {
            return Err(invalid("node body_hash mismatch"));
        }
    }
    Ok(())
}

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

struct Table {
    name: String,
    primary_key: Vec<String>,
    rowid_table: bool,
}

impl Table {
    fn read(db: &Connection, name: &str) -> Result<Self, StorageError> {
        let rowid_table = db.query_row(
            "SELECT wr=0 FROM pragma_table_list WHERE schema='main' AND type='table'
             AND name=?1 AND name NOT GLOB 'sqlite_*' AND name<>'recovery_dirty_unit'",
            [name],
            |r| r.get(0),
        )?;
        let mut stmt =
            db.prepare_cached("SELECT name FROM pragma_table_xinfo(?1) WHERE pk>0 ORDER BY pk")?;
        let primary_key = stmt
            .query_map([name], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self {
            name: name.to_owned(),
            primary_key,
            rowid_table,
        })
    }

    fn identity(&self) -> Vec<&str> {
        if self.rowid_table {
            vec!["rowid"]
        } else {
            self.primary_key.iter().map(String::as_str).collect()
        }
    }

    fn projection(&self) -> String {
        self.identity()
            .into_iter()
            .map(ident)
            .collect::<Vec<_>>()
            .join(",")
    }

    fn locator(&self, first: usize) -> String {
        self.identity()
            .into_iter()
            .enumerate()
            .map(|(i, key)| format!("{}=?{}", ident(key), first + i))
            .collect::<Vec<_>>()
            .join(" AND ")
    }

    fn verify_range(
        &self,
        db: &Connection,
        access: &str,
        predicate: &str,
        args: &[&dyn ToSql],
    ) -> Result<(), StorageError> {
        checks::verify(db, self, access, predicate, args)?;
        verify_foreign_keys(db, &self.name, access, predicate, args)?;
        for index in indexes::Index::read(db, self)? {
            index.verify(db, self, access, predicate, args)?;
        }
        Ok(())
    }

    fn thread_keys(&self, db: &Connection) -> Result<Vec<(String, Vec<String>)>, StorageError> {
        let mut stmt = db.prepare_cached(
            r#"
            SELECT c.name FROM pragma_table_xinfo(?1) c
            WHERE c.name='thread_id' OR c.name GLOB '*_thread_id'
               OR (?1='thread' AND c.name='id')
               OR EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1) f
                          WHERE f."table"='thread' AND f."from"=c.name)
            ORDER BY c.cid"#,
        )?;
        let columns = stmt
            .query_map([&self.name], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut indexes = db.prepare_cached(
            r#"
            SELECT i.name FROM pragma_index_list(?1) i
            JOIN pragma_index_xinfo(i.name) x
            WHERE i.partial=0 AND x.seqno=0 AND x.key=1 AND x.name=?2
            ORDER BY i.name"#,
        )?;
        let mut result = Vec::with_capacity(columns.len());
        for column in columns {
            let paths = indexes
                .query_map(params![self.name, column], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if paths.is_empty() {
                // Step (b) maps the entire table to rowid or PK-prefix units.
                return Ok(Vec::new());
            }
            result.push((column, paths));
        }
        Ok(result)
    }

    fn check_thread_key(
        &self,
        db: &Connection,
        thread: &str,
        column: &str,
        indexes: &[String],
    ) -> Result<(), StorageError> {
        use rusqlite::types::Value;
        let identity = if self.rowid_table {
            vec!["rowid".to_owned()]
        } else {
            self.primary_key.clone()
        };
        if identity.is_empty() {
            return Err(invalid("missing physical row identity"));
        }
        let table = ident(&self.name);
        let column = ident(column);
        let projection = identity
            .iter()
            .map(|c| ident(c))
            .collect::<Vec<_>>()
            .join(",");
        let locator = identity
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{}=?{}", ident(c), i + 2))
            .collect::<Vec<_>>()
            .join(" AND ");
        let constraint = format!("{locator} AND {column}=?1");
        let mut base = db.prepare(&format!(
            "SELECT 1 FROM {table} NOT INDEXED WHERE {constraint}"
        ))?;
        let range = |index: &str| {
            format!(
                "SELECT {projection} FROM {table} INDEXED BY {} WHERE {column}=?1 ORDER BY {projection}",
                ident(index),
            )
        };
        let key = |row: &rusqlite::Row<'_>| {
            (0..identity.len())
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<Vec<Value>>>()
        };
        for (path, index) in indexes.iter().enumerate() {
            let mut list = db.prepare(&range(index))?;
            let mut reference = if path == 0 {
                None
            } else {
                Some(db.prepare(&range(&indexes[0]))?)
            };
            let mut reference_rows = reference
                .as_mut()
                .map(|stmt| stmt.query([thread]))
                .transpose()?;
            let mut rows = list.query([thread])?;
            while let Some(row) = rows.next()? {
                let identity = key(row)?;
                if let Some(reference) = &mut reference_rows
                    && reference.next()?.map(key).transpose()?.as_ref() != Some(&identity)
                {
                    return Err(invalid(format_args!(
                        "{} Thread indexes disagree",
                        self.name
                    )));
                }
                let scope = Value::Text(thread.to_owned());
                if !base.exists(rusqlite::params_from_iter(
                    std::iter::once(&scope).chain(&identity),
                ))? {
                    return Err(invalid(format_args!(
                        "{} Thread index disagrees with its base row",
                        self.name
                    )));
                }
            }
            if let Some(reference) = &mut reference_rows
                && reference.next()?.is_some()
            {
                return Err(invalid(format_args!(
                    "{} Thread indexes disagree",
                    self.name
                )));
            }
        }
        self.verify_range(
            db,
            &format!("INDEXED BY {}", ident(&indexes[0])),
            &format!("{column}=?1"),
            &[&thread],
        )
    }

    fn check_bucket(&self, db: &Connection, bucket: i64) -> Result<(), StorageError> {
        if !self.rowid_table {
            return Err(invalid("bucket refers to a WITHOUT ROWID table"));
        }
        let (lo, hi) = rowid_bounds(bucket)?;
        self.verify_range(db, "NOT INDEXED", "rowid BETWEEN ?1 AND ?2", &[&lo, &hi])?;
        if self.name == "node" {
            verify_node_bucket(db, lo, hi)?;
        }
        Ok(())
    }

    fn check_prefix(&self, db: &Connection, prefix: &str) -> Result<(), StorageError> {
        if self.rowid_table {
            return Err(invalid("primary-key prefix refers to a rowid table"));
        }
        let lead = self
            .primary_key
            .first()
            .ok_or_else(|| invalid("missing primary-key prefix"))?;
        let predicate = format!("{}=?1", ident(lead));
        self.verify_range(db, "NOT INDEXED", &predicate, &[&prefix])
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Coverage {
    Scoped,
    NeedsWholeCheck,
}

pub(super) fn verify(db: &Connection) -> Result<Coverage, StorageError> {
    let mut coverage = Coverage::Scoped;
    let mut table_exists = db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name=?1)",
    )?;
    let mut marks = db.prepare("SELECT kind,scope,bucket,prefix FROM recovery_dirty_unit")?;
    let mut rows = marks.query([])?;
    let mut thread_tables = None;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let scope: String = row.get(1)?;
        let bucket: i64 = row.get(2)?;
        let prefix: String = row.get(3)?;
        match kind.as_str() {
            "thread" if bucket == 0 && prefix.is_empty() && !scope.is_empty() => {
                if thread_tables.is_none() {
                    let mut catalog = db.prepare(
                        "SELECT name FROM pragma_table_list WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*' AND name<>'recovery_dirty_unit' ORDER BY name",
                    )?;
                    let tables = catalog.query_map([], |r| r.get::<_, String>(0))?;
                    let mut mapped = Vec::new();
                    for table in tables {
                        let table = Table::read(db, &table?)?;
                        let keys = table.thread_keys(db)?;
                        if !keys.is_empty() {
                            mapped.push((table, keys));
                        }
                    }
                    thread_tables = Some(mapped);
                }
                for (table, keys) in thread_tables.as_ref().expect("Thread catalog loaded") {
                    for (column, indexes) in keys {
                        table.check_thread_key(db, &scope, column, indexes)?;
                    }
                }
            }
            "bucket" if !scope.is_empty() && prefix.is_empty() => {
                rowid_bounds(bucket)?;
                if table_exists.query_row([&scope], |r| r.get(0))? {
                    Table::read(db, &scope)?.check_bucket(db, bucket)?;
                } else {
                    coverage = Coverage::NeedsWholeCheck;
                }
            }
            "prefix" if !scope.is_empty() && bucket == 0 => {
                if table_exists.query_row([&scope], |r| r.get(0))? {
                    Table::read(db, &scope)?.check_prefix(db, &prefix)?;
                } else {
                    coverage = Coverage::NeedsWholeCheck;
                }
            }
            // No current Core table has an approved whole-table unit.
            _ => return Err(invalid("invalid or unmapped recovery unit")),
        }
    }
    Ok(coverage)
}

struct ForeignKey {
    parent: String,
    columns: Vec<(String, String)>,
}

fn foreign_keys(db: &Connection, table: &str) -> Result<Vec<ForeignKey>, StorageError> {
    let mut stmt = db.prepare_cached(
        r#"SELECT id, seq, "table", "from", "to" FROM pragma_foreign_key_list(?1) ORDER BY id,seq"#,
    )?;
    let mut rows = stmt.query([table])?;
    let mut keys = Vec::<ForeignKey>::new();
    let mut last_id = None;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        let seq = row.get::<_, i64>(1)?;
        let parent: String = row.get(2)?;
        let child: String = row.get(3)?;
        let column = match row.get::<_, Option<String>>(4)? {
            Some(column) if !column.is_empty() => column,
            _ => db.query_row(
                "SELECT name FROM pragma_table_xinfo(?1) WHERE pk=?2",
                params![parent, seq + 1],
                |r| r.get(0),
            )?,
        };
        if last_id != Some(id) {
            keys.push(ForeignKey {
                parent,
                columns: Vec::new(),
            });
            last_id = Some(id);
        }
        keys.last_mut()
            .expect("key opened")
            .columns
            .push((child, column));
    }
    Ok(keys)
}

// source_predicate belongs to a verified access path, never to persisted input.
fn verify_foreign_keys(
    db: &Connection,
    table: &str,
    access: &str,
    source_predicate: &str,
    values: &[&dyn rusqlite::ToSql],
) -> Result<(), StorageError> {
    use rusqlite::types::Value;
    for key in foreign_keys(db, table)? {
        let child_columns = key
            .columns
            .iter()
            .map(|(child, _)| ident(child))
            .collect::<Vec<_>>()
            .join(",");
        let parent_predicate = key
            .columns
            .iter()
            .enumerate()
            .map(|(i, (_, parent))| format!("{}=?{}", ident(parent), i + 1))
            .collect::<Vec<_>>()
            .join(" AND ");
        let mut child = db.prepare(&format!(
            "SELECT {child_columns} FROM {} {access} WHERE {source_predicate}",
            ident(table)
        ))?;
        let mut parent = db.prepare(&format!(
            "SELECT 1 FROM {} WHERE {parent_predicate} LIMIT 1",
            ident(&key.parent)
        ))?;
        let mut rows = child.query(values)?;
        while let Some(row) = rows.next()? {
            let key_values = (0..key.columns.len())
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            // MATCH SIMPLE ignores the entire key if any child component is NULL.
            if key_values.iter().all(|v| !matches!(v, Value::Null))
                && !parent.exists(rusqlite::params_from_iter(&key_values))?
            {
                return Err(invalid(format_args!("foreign key mismatch in {table}")));
            }
        }
    }
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_schema_has_bounded_index_probes() {
        let db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        let mut catalog = db.prepare("SELECT name FROM pragma_table_list WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*' AND name<>'recovery_dirty_unit'").unwrap();
        let mut count = 0;
        for name in catalog.query_map([], |r| r.get::<_, String>(0)).unwrap() {
            let table = Table::read(&db, &name.unwrap()).unwrap();
            for index in indexes::Index::read(&db, &table).unwrap() {
                index.verify(&db, &table, "NOT INDEXED", "0", &[]).unwrap();
                count += 1;
            }
        }
        assert!(count > 0);
    }

    #[test]
    fn expression_partial_probe_detects_a_missing_scoped_entry() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE witness(id INTEGER PRIMARY KEY, body TEXT, active INTEGER);
            INSERT INTO witness VALUES(1,'body',1),(256,'next',0);
            CREATE INDEX scoped_expression ON witness(length(body), id) WHERE active=0;",
        )
        .unwrap();
        let check = |lo: i64, hi: i64| {
            let table = Table::read(&db, "witness").unwrap();
            table.verify_range(&db, "NOT INDEXED", "rowid BETWEEN ?1 AND ?2", &[&lo, &hi])
        };
        check(0, 255).unwrap(); // first row is ineligible for the genuine partial index
        check(256, 511).unwrap();
        // Fault injection: retain the index B-tree but make an uncovered row
        // eligible. No production write is allowed to change an index this way.
        db.execute_batch("PRAGMA writable_schema=ON;
            UPDATE sqlite_schema SET sql='CREATE INDEX scoped_expression ON witness(length(body), id) WHERE active=1'
             WHERE name='scoped_expression';
            PRAGMA schema_version=99;
            PRAGMA writable_schema=OFF;").unwrap();
        check(256, 511).unwrap();
        assert!(
            check(0, 255)
                .unwrap_err()
                .to_string()
                .contains("index scoped_expression disagrees")
        );
    }

    #[test]
    fn thread_ranges_verify_path_links_and_allow_deleted_threads() {
        let db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF;
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/a','p','m','now');
            INSERT INTO node(id,kind,created_at) VALUES('n','user','now');
            INSERT INTO thread_path VALUES('t',0,'n');").unwrap();
        verify(&db).unwrap();
        db.execute(
            "UPDATE thread_path SET node_id='missing' WHERE thread_id='t'",
            [],
        )
        .unwrap();
        assert!(
            verify(&db)
                .unwrap_err()
                .to_string()
                .contains("foreign key mismatch in thread_path")
        );
        db.execute_batch("DELETE FROM thread_path; DELETE FROM thread;")
            .unwrap();
        verify(&db).unwrap();
    }

    #[test]
    fn primary_key_prefix_verifies_only_one_artifacts_versions() {
        let db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF;
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/a','p','m','now');
            INSERT INTO artifact(id,thread_id,created_at,updated_at) VALUES('present','t','now','now');
            INSERT INTO artifact_version(artifact_id,version,uri,title,created_at)
            VALUES('present',1,'file:///a','A','now'),('missing',1,'file:///b','B','now');").unwrap();
        let table = Table::read(&db, "artifact_version").unwrap();
        table.check_prefix(&db, "present").unwrap();
        table.check_prefix(&db, "removed").unwrap();
        assert!(
            table
                .check_prefix(&db, "missing")
                .unwrap_err()
                .to_string()
                .contains("foreign key mismatch")
        );
    }

    #[tokio::test]
    async fn scoped_verifier_leaves_a_quiet_bucket_out_of_the_next_dirty_window() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let writer = super::super::DbWorker::open_with_manual_quiet(&path)
            .await
            .unwrap();
        writer
            .call(|db| {
                // Inject a hash mismatch in the old window. A real quiet checkpoint
                // retires its mark; the next write affects only the adjacent bucket.
                db.execute(
                    "INSERT INTO node(rowid,id,kind,created_at,payload_json,body_hash)
                        VALUES(255,'old','user','now','{}','mismatch')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(writer.quiet_test(true).await.is_some());
        writer
            .call(|db| {
                assert!(!super::super::dirty_units::pending(db)?);
                db.execute(
                    "INSERT INTO node(rowid,id,kind,created_at,payload_json,body_hash)
                        VALUES(256,'new','user','now','{}',?1)",
                    [crate::digest::sha256_hex(b"{}")],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        writer.shutdown().await.unwrap();
        let db =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let marks = db
            .prepare("SELECT bucket FROM recovery_dirty_unit WHERE kind='bucket' AND scope='node'")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(marks, [1]);
        verify(&db).unwrap();
        // Prove the unaffected defect is still present, not repaired by the checkpoint.
        assert!(
            verify_node_bucket(&db, 0, 255)
                .unwrap_err()
                .to_string()
                .contains("node body_hash mismatch")
        );
    }

    #[tokio::test]
    async fn unclean_start_refuses_a_dirty_hash_mismatch() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let db = super::super::DbWorker::open_with_manual_quiet(&path)
            .await
            .unwrap();
        db.call(|db| {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash) VALUES('n','user','now','{}','mismatch')",[])?;
            Ok(())
        }).await.unwrap();
        db.shutdown().await.unwrap();
        let error = match super::super::DbWorker::open(&path).await {
            Err(e) => e,
            Ok(_) => panic!("unclean owner admitted a dirty hash mismatch"),
        };
        assert!(error.to_string().contains("node body_hash mismatch"));
        assert_eq!(
            error.into_api_error().hint.as_deref(),
            Some("Check storage capacity and permissions; existing data was preserved")
        );
    }

    #[test]
    fn rowid_bounds_cover_signed_extremes_without_overflow() {
        assert_eq!(rowid_bounds(-1).unwrap(), (-256, -1));
        assert_eq!(rowid_bounds(0).unwrap(), (0, 255));
        assert_eq!(rowid_bounds(i64::MIN / 256).unwrap().0, i64::MIN);
        assert_eq!(rowid_bounds(i64::MAX / 256).unwrap().1, i64::MAX);
        assert!(rowid_bounds(i64::MAX / 256 + 1).is_err());
        assert!(rowid_bounds(i64::MIN / 256 - 1).is_err());
    }

    #[test]
    fn foreign_key_verification_scopes_composite_keys() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=OFF;
             CREATE TABLE parent(a TEXT COLLATE NOCASE, b INTEGER, PRIMARY KEY(a,b));
             CREATE TABLE child(a TEXT, b TEXT, FOREIGN KEY(a,b) REFERENCES parent);
             INSERT INTO parent VALUES('abc',4);
             INSERT INTO child(rowid,a,b) VALUES(255,'ABC','04'),(256,'absent','4'),(257,NULL,'4');",
        ).unwrap();
        let check = |lo: i64, hi: i64| {
            verify_foreign_keys(
                &db,
                "child",
                "NOT INDEXED",
                "rowid BETWEEN ?1 AND ?2",
                &[&lo, &hi],
            )
        };
        check(0, 255).unwrap();
        assert!(check(256, 511).is_err());
        check(257, 511).unwrap();
    }

    #[test]
    fn node_hash_verification_only_reads_the_selected_bucket() {
        let db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        let hash = crate::digest::sha256_hex(b"{}");
        db.execute(
            "INSERT INTO node(rowid,id,kind,created_at,payload_json,body_hash) VALUES
             (255,'valid','user','now','{}',?1),
             (256,'damaged','user','now','{}','wrong'),
             (257,'old','user','now','{}',NULL),
             (258,'collected','user','now',NULL,?1)",
            [&hash],
        )
        .unwrap();
        let (lo, hi) = rowid_bounds(0).unwrap();
        verify_node_bucket(&db, lo, hi).unwrap();
        let (lo, hi) = rowid_bounds(1).unwrap();
        let error = verify_node_bucket(&db, lo, hi).unwrap_err();
        assert!(error.to_string().contains("node body_hash mismatch"));
        db.execute("DELETE FROM node WHERE rowid=256", []).unwrap();
        verify_node_bucket(&db, lo, hi).unwrap();
        let (lo, hi) = rowid_bounds(2).unwrap();
        verify_node_bucket(&db, lo, hi).unwrap();
    }
}
