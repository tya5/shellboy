//! WAL readers must not turn a clean writer close into a save failure.
use rusqlite::{Connection, OpenFlags};
use shellboy::storage::DbWorker;

#[tokio::test]
async fn shutdown_with_an_old_read_snapshot_preserves_committed_wal() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("fixture.db");
    let db = DbWorker::open_with_manual_quiet(&path).await.unwrap();
    db.call(|writer| {
        writer.execute(
            "INSERT INTO app_meta VALUES('checkpoint-fixture','old')",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let old: String = reader
        .query_row(
            "SELECT value FROM app_meta WHERE key='checkpoint-fixture'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(old, "old");
    db.call(|writer| {
        writer.execute(
            "UPDATE app_meta SET value='committed' WHERE key='checkpoint-fixture'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    // The old snapshot prevents TRUNCATE, but the committed WAL is still durable.
    let result = db.shutdown().await;
    let reader_value: String = reader
        .query_row(
            "SELECT value FROM app_meta WHERE key='checkpoint-fixture'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reader_value, "old");
    reader.execute_batch("ROLLBACK").unwrap();
    reader.close().unwrap();
    result.expect("a reader's checkpoint contention is not a save failure");
    let reopened = DbWorker::open_with_manual_quiet(&path).await.unwrap();
    reopened
        .call(|writer| {
            let value: String = writer.query_row(
                "SELECT value FROM app_meta WHERE key='checkpoint-fixture'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(value, "committed");
            Ok(())
        })
        .await
        .unwrap();
    reopened.shutdown().await.unwrap();
}
