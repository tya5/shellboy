//! Fill `thread_divergence` once for existing Threads (#669). Cost: per Thread
//! with a live parent, two path-length seeks, a first-node compare and a
//! bisection of about 2*log2(path length) point lookups; no payload is read.
use crate::storage::StorageError;
use rusqlite::Transaction;

pub(super) fn backfill(tx: &Transaction<'_>) -> Result<(), StorageError> {
    let threads = tx
        .prepare(
            "SELECT t.id FROM thread t JOIN thread p ON p.id=t.parent_thread_id AND p.deleted_at IS NULL WHERE t.deleted_at IS NULL",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for thread in threads {
        crate::history::divergence::record(tx, &thread)?;
    }
    Ok(())
}
