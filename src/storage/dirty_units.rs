//! Transaction-local marks are owned by the recovery dirty-unit migration.
use rusqlite::{Connection, Result};

pub(super) fn pending(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM recovery_dirty_unit)",
        [],
        |r| r.get(0),
    )
}

pub(super) fn retire(db: &Connection) -> Result<usize> {
    db.execute("DELETE FROM recovery_dirty_unit", [])
}

// Standalone VACUUM can operate on a database that has not been migrated yet.
pub(super) fn installed(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='recovery_dirty_unit')",
        [],
        |r| r.get(0),
    )
}

pub(super) fn retire_after_vacuum(db: &Connection) -> Result<usize> {
    if installed(db)? { retire(db) } else { Ok(0) }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_dirty_units_map_every_persistent_writable_table() {
        let db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        let mut catalog = db.prepare("SELECT name, wr FROM pragma_table_list WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*' AND name<>'recovery_dirty_unit'").unwrap();
        let tables = catalog
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
            .unwrap();
        for table in tables {
            let (table, without_rowid) = table.unwrap();
            let mut columns = db
                .prepare("SELECT name, pk FROM pragma_table_xinfo(?1)")
                .unwrap();
            let columns = columns
                .query_map([&table], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap();
            let mut direct = db
                .prepare(r#"SELECT "from" FROM pragma_foreign_key_list(?1) WHERE "table"='thread'"#)
                .unwrap();
            let direct = direct
                .query_map([&table], |r| r.get::<_, String>(0))
                .unwrap()
                .collect::<Result<std::collections::BTreeSet<_>>>()
                .unwrap();
            let thread_columns = columns
                .iter()
                .filter(|(col, _)| {
                    direct.contains(col)
                        || col == "thread_id"
                        || col.ends_with("_thread_id")
                        || (table == "thread" && col == "id")
                })
                .collect::<Vec<_>>();
            let mut leading = db
                .prepare(
                    r#"SELECT x.name FROM pragma_index_list(?1) i
                   JOIN pragma_index_xinfo(i.name) x
                   WHERE i.partial=0 AND x.seqno=0 AND x.key=1"#,
                )
                .unwrap();
            let leading = leading
                .query_map([&table], |r| r.get::<_, Option<String>>(0))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap();
            let thread_mapped = !thread_columns.is_empty()
                && thread_columns
                    .iter()
                    .all(|(col, _)| leading.iter().flatten().any(|key| key == col));
            for (op, aliases) in [
                ("insert", &["NEW"][..]),
                ("update", &["OLD", "NEW"][..]),
                ("delete", &["OLD"][..]),
            ] {
                let sql: String = db.query_row("SELECT sql FROM sqlite_schema WHERE type='trigger' AND tbl_name=?1 AND name=?2", rusqlite::params![table, format!("recovery_dirty_{table}_{op}")], |row| row.get(0)).unwrap_or_else(|e| panic!("missing {op} mapping for {table}: {e}"));
                assert!(sql.contains(&format!("AFTER {} ON {table}", op.to_uppercase())));
                assert!(sql.contains("ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING"));
                if !thread_mapped {
                    assert!(
                        !sql.contains("SELECT 'thread',"),
                        "{table} {op} has no complete leading index for every direct key"
                    );
                }
                for alias in aliases {
                    for (col, _) in thread_columns.iter().filter(|_| thread_mapped) {
                        assert!(
                            sql.contains(&format!("SELECT 'thread', {alias}.{col}, 0, ''")),
                            "{table} {op} {alias}.{col}"
                        );
                    }
                    let fallback = if !without_rowid {
                        format!(
                            "SELECT 'bucket', '{table}', {alias}.rowid / 256 - ({alias}.rowid % 256 < 0)"
                        )
                    } else if let Some((pk, _)) = columns.iter().find(|(_, pk)| *pk == 1) {
                        format!("SELECT 'prefix', '{table}', 0, CAST({alias}.{pk} AS TEXT)")
                    } else {
                        panic!("no recovery-unit mapping for {table}")
                    };
                    assert!(sql.contains(&fallback), "{table} {op} {alias} fallback");
                }
            }
        }
    }

    #[test]
    fn recovery_dirty_units_follow_autocommit_moves_and_transaction_rollback() {
        let mut db = Connection::open_in_memory().unwrap();
        super::super::bootstrap_current(&db).unwrap();
        db.execute(
            "INSERT INTO app_meta(rowid,key,value) VALUES(-1,'fixture','old')",
            [],
        )
        .unwrap();
        retire(&db).unwrap();
        {
            let tx = db.transaction().unwrap();
            tx.execute(
                "UPDATE app_meta SET rowid=256,value='rolled back' WHERE key='fixture'",
                [],
            )
            .unwrap();
            assert!(pending(&tx).unwrap());
            tx.rollback().unwrap();
        }
        assert!(!pending(&db).unwrap());
        db.execute(
            "INSERT OR REPLACE INTO app_meta(rowid,key,value) VALUES(256,'fixture','new')",
            [],
        )
        .unwrap();
        let mut stmt = db.prepare("SELECT bucket FROM recovery_dirty_unit WHERE kind='bucket' AND scope='app_meta' ORDER BY bucket").unwrap();
        assert_eq!(
            stmt.query_map([], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<Result<Vec<_>>>()
                .unwrap(),
            [-1, 1]
        );
    }
}
