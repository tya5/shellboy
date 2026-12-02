use crate::app::startup_stage::{Publisher, Unit, Work};
use rusqlite::{Connection, ffi};

const INTERVAL: i32 = 4096;

pub(crate) fn observe<T>(
    db: &mut Connection,
    publisher: Option<Publisher>,
    unit: Unit,
    operation: impl FnOnce(&mut Connection) -> T,
) -> T {
    let Some(publisher) = publisher else {
        return operation(db);
    };
    with_callback(
        db,
        unit,
        move |done| {
            publisher.sample(Work {
                unit,
                done,
                total: None,
            })
        },
        operation,
    )
}

pub(super) fn check(
    db: &mut Connection,
    path: &std::path::Path,
    publisher: Option<Publisher>,
    scope: crate::startup::CheckScope,
    operation: impl FnOnce(&mut Connection) -> Result<(), super::StorageError>,
) -> Result<Option<(crate::startup::CompletedCheck, std::time::Duration)>, super::StorageError> {
    use crate::startup::{CompletedCheck, database_identity};
    if publisher.is_none() {
        operation(db)?;
        return Ok(None);
    }
    let database = database_identity(path);
    let pages = |db: &Connection| {
        db.pragma_query_value(Some("main"), "page_count", |row| row.get::<_, i64>(0))
            .ok()
            .and_then(|n| u64::try_from(n).ok())
            .filter(|&n| n > 0)
    };
    let address = unsafe { db.handle() }.expose_provenance();
    if let (Some(publisher), Some(database), Some(page_count)) = (&publisher, database, pages(db)) {
        publisher.begin_check(database, page_count, scope);
    }
    let baseline = cache_misses(address);
    let started = std::time::Instant::now();
    observe(db, publisher, Unit::CacheMisses, operation)?;
    let elapsed = started.elapsed();
    let activity = baseline.and_then(|start| cache_misses(address)?.checked_sub(start));
    Ok(database
        .zip(activity)
        .zip(pages(db))
        .map(|((database, activity), page_count)| {
            (
                CompletedCheck {
                    scope,
                    activity,
                    page_count,
                    database,
                },
                elapsed,
            )
        }))
}

fn with_callback<T>(
    db: &mut Connection,
    unit: Unit,
    mut sample: impl FnMut(u64) + Send + 'static,
    operation: impl FnOnce(&mut Connection) -> T,
) -> T {
    // The integer crosses the callback's Send bound, not a thread boundary:
    // this hook is scoped to the exclusive borrow on the owner's SQLite thread.
    let address = unsafe { db.handle() }.expose_provenance();
    let baseline = (unit == Unit::CacheMisses)
        .then(|| cache_misses(address))
        .flatten();
    let mut ticks = 0u64;
    let mut most_misses = 0u64;
    let installed = db
        .progress_handler(
            INTERVAL,
            Some(move || {
                ticks = ticks.saturating_add(1);
                if unit == Unit::SqliteProgressCallbacks {
                    sample(ticks);
                } else if let Some(done) =
                    baseline.and_then(|start| cache_misses(address)?.checked_sub(start))
                {
                    most_misses = most_misses.max(done);
                    sample(most_misses);
                }
                false
            }),
        )
        .is_ok();
    struct Hook<'a> {
        db: &'a mut Connection,
        installed: bool,
    }
    impl Drop for Hook<'_> {
        fn drop(&mut self) {
            if self.installed {
                let _ = self.db.progress_handler(0, None::<fn() -> bool>);
            }
        }
    }
    let hook = Hook { db, installed };
    operation(hook.db)
}

fn cache_misses(address: usize) -> Option<u64> {
    let mut current = 0;
    let mut high_water = 0;
    // CACHE_MISS with reset=0 only reads pager statistics in bundled SQLite.
    // No query or rusqlite reborrow is allowed inside the progress callback.
    let rc = unsafe {
        ffi::sqlite3_db_status64(
            std::ptr::with_exposed_provenance_mut(address),
            ffi::SQLITE_DBSTATUS_CACHE_MISS,
            &mut current,
            &mut high_water,
            0,
        )
    };
    (rc == ffi::SQLITE_OK)
        .then_some(current)
        .and_then(|n| u64::try_from(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    #[test]
    fn cache_misses_advance_inside_integrity_checks() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA page_size=1024;
            CREATE TABLE parent(id INTEGER PRIMARY KEY);
            CREATE TABLE child(id INTEGER PRIMARY KEY, p INTEGER REFERENCES parent(id), payload BLOB);
            INSERT INTO parent VALUES(1);
            WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<12000)
            INSERT INTO child SELECT x, 1, zeroblob(900) FROM n;").unwrap();
        drop(db);
        for check in ["PRAGMA quick_check", "PRAGMA foreign_key_check"] {
            let mut db = Connection::open(&path).unwrap();
            db.execute_batch("PRAGMA cache_size=8; PRAGMA mmap_size=0")
                .unwrap();
            let greatest = Arc::new(AtomicU64::new(0));
            let observed = greatest.clone();
            with_callback(
                &mut db,
                Unit::CacheMisses,
                move |count| {
                    observed.fetch_max(count, Ordering::Relaxed);
                },
                |db| {
                    let mut stmt = db.prepare(check).unwrap();
                    let mut rows = stmt.query([]).unwrap();
                    while let Some(row) = rows.next().unwrap() {
                        assert_eq!(check, "PRAGMA quick_check");
                        assert_eq!(row.get::<_, String>(0).unwrap(), "ok");
                    }
                },
            );
            assert!(greatest.load(Ordering::Relaxed) > 0, "{check}");
        }
    }
}
