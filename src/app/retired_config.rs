//! Owner startup commits both retired-key contributions together.
use crate::{
    config::retired::MoveReceipt,
    docs::registry::{self, RetiredDocs},
    instructions::move_legacy,
    storage::StorageError,
};
use rusqlite::Connection;
use std::path::Path;

pub(super) fn copy(
    db: &mut Connection,
    selected: &Path,
    docs: RetiredDocs,
    instructions: Option<toml::Value>,
    before_commit: impl FnOnce() -> Result<(), StorageError>,
) -> Result<(MoveReceipt, MoveReceipt), StorageError> {
    let tx = db.transaction()?;
    let docs = registry::prepare_move(&tx, selected, docs)?;
    let instructions = move_legacy::prepare_move(&tx, selected, instructions)?;
    let docs = registry::contribute_move(&tx, docs)?;
    let instructions = move_legacy::contribute_move(&tx, instructions)?;
    before_commit()?;
    tx.commit()?;
    Ok((docs, instructions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_failpoint_rolls_back_both_moves_and_committed_receipts_prevent_replay() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("owner.db");
        let selected = root.path().join("config.toml");
        let config: toml::Table = toml::from_str(&format!(
            "extra_instructions = [{}]\n[[docs.sources]]\nname = 'guide'\npath = {}\n",
            toml::Value::String(root.path().join("instructions.md").to_str().unwrap().into()),
            toml::Value::String(root.path().to_str().unwrap().into()),
        ))
        .unwrap();
        let start = |db: &mut Connection, path: &Path, fail: bool| {
            copy(
                db,
                path,
                config["docs"].clone().try_into().unwrap(),
                Some(config["extra_instructions"].clone()),
                || {
                    if fail {
                        Err(StorageError::Closed)
                    } else {
                        Ok(())
                    }
                },
            )
        };
        let open = || Connection::open(&file).unwrap();
        let mut db = open();
        db.execute_batch(include_str!("../storage/current.sql"))
            .unwrap();
        assert!(matches!(
            start(&mut db, &selected, true),
            Err(StorageError::Closed)
        ));
        drop(db);
        let mut db = open();
        let counts = |db: &Connection| {
            db.query_row(
            "SELECT (SELECT count(*) FROM docs_source), (SELECT count(*) FROM docs_source_move), (SELECT count(*) FROM instruction_layer), (SELECT count(*) FROM instruction_move)",
            [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?)),
        ).unwrap()
        };
        assert_eq!(counts(&db), (0, 0, 0, 0));
        start(&mut db, &selected, false).unwrap();
        assert_eq!(counts(&db), (1, 1, 1, 1));
        db.execute_batch("DELETE FROM docs_source; DELETE FROM instruction_layer;")
            .unwrap();
        drop(db);
        let mut db = open();
        start(&mut db, &root.path().join("different.toml"), false).unwrap();
        assert_eq!(counts(&db), (0, 1, 0, 1));
    }
}
