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
    before_commit: impl FnOnce(&Connection) -> Result<(), StorageError>,
) -> Result<(MoveReceipt, MoveReceipt), StorageError> {
    let tx = db.transaction()?;
    let docs = registry::prepare_move(&tx, selected, docs)?;
    let instructions = move_legacy::prepare_move(&tx, selected, instructions)?;
    let docs = registry::contribute_move(&tx, docs)?;
    let instructions = move_legacy::contribute_move(&tx, instructions)?;
    before_commit(&tx)?;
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
                |_| {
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
        let tx = db.transaction().unwrap();
        tx.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        tx.commit().unwrap();
        assert!(matches!(
            start(&mut db, &selected, true),
            Err(StorageError::Closed)
        ));
        drop(db);
        let mut db = open();
        let instructions = root.path().join("instructions.md");
        let guide = |db: &Connection| {
            registry::list(db)
                .unwrap()
                .into_iter()
                .find(|row| row.name == "guide")
        };
        let layer = |db: &Connection| {
            crate::control::scoped_layers(db, None)
                .unwrap()
                .into_iter()
                .find(|layer| {
                    layer.source
                        == crate::instructions::LayerSource::File {
                            path: instructions.clone(),
                        }
                })
        };
        assert!(guide(&db).is_none());
        assert!(layer(&db).is_none());
        start(&mut db, &selected, false).unwrap();
        assert_eq!(guide(&db).unwrap().path, root.path());
        let id = layer(&db).unwrap().id;
        registry::command(
            &db,
            crate::docs::SourceCommand::Remove {
                name: "guide".into(),
                expected_path: None,
            },
        )
        .unwrap();
        db.execute(
            "DELETE FROM instruction_layer WHERE thread_id IS NULL AND owner='user' AND id=?1",
            [id],
        )
        .unwrap();
        drop(db);
        let mut db = open();
        start(&mut db, &root.path().join("different.toml"), false).unwrap();
        assert!(guide(&db).is_none());
        assert!(layer(&db).is_none());
    }

    #[test]
    fn docs_collision_defers_only_docs_and_an_exact_match_is_covered() {
        use crate::docs::SourceCommand;
        let root = tempfile::tempdir().unwrap();
        let selected = root.path().join("config.toml");
        let path = root.path().join("legacy");
        let current = root.path().join("current");
        let extra = root.path().join("extra");
        let instructions = root.path().join("instructions.md");
        let docs: toml::Value = toml::Value::try_from([
            crate::docs::Registration {
                name: "extra".into(),
                path: extra.clone(),
            },
            crate::docs::Registration {
                name: "guide".into(),
                path: path.clone(),
            },
        ])
        .unwrap();
        let start = |db: &mut Connection| {
            copy(
                db,
                &selected,
                RetiredDocs {
                    sources: Some(docs.clone()),
                },
                Some(toml::Value::try_from([&instructions]).unwrap()),
                |_| Ok(()),
            )
            .unwrap()
        };
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!(concat!(
            env!("SHELLBOY_SCHEMA_DIR"),
            "/current.sql"
        )))
        .unwrap();
        registry::command(
            &db,
            SourceCommand::Add {
                name: "guide".into(),
                path: current.clone(),
            },
        )
        .unwrap();
        let (receipt, _) = start(&mut db);
        let state = |receipt: MoveReceipt| {
            serde_json::to_value(receipt.notice("docs.sources", &selected, &docs)).unwrap()["state"]
                .clone()
        };
        assert_eq!(state(receipt), "not_applied_conflict");
        let rows = |db: &Connection| {
            registry::list(db)
                .unwrap()
                .into_iter()
                .map(|row| (row.name, row.path))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&db), [("guide".into(), current)]);
        let layers = crate::control::scoped_layers(&db, None).unwrap();
        assert_eq!(
            layers[0].source,
            crate::instructions::LayerSource::File {
                path: instructions.clone()
            }
        );
        registry::command(
            &db,
            SourceCommand::Update {
                name: "guide".into(),
                path: path.clone(),
            },
        )
        .unwrap();
        let (receipt, _) = start(&mut db);
        assert_eq!(state(receipt), "moved_remove_from_config");
        assert_eq!(rows(&db), [("guide".into(), path), ("extra".into(), extra)]);
    }
}
