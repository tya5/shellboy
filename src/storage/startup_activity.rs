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
    let activity = Activity::new(db, unit);
    with_callback(db, activity, report(publisher, unit), operation)
}

fn report(publisher: Publisher, unit: Unit) -> impl FnMut(u64) + Send + 'static {
    move |done| {
        publisher.sample(Work {
            unit,
            done,
            total: None,
        })
    }
}

pub(super) fn check(
    db: &mut Connection,
    path: &std::path::Path,
    publisher: Option<Publisher>,
    scope: crate::startup::CheckScope,
    operation: impl FnOnce(&mut Connection) -> Result<(), super::StorageError>,
) -> Result<Option<crate::startup::CompletedCheck>, super::StorageError> {
    use crate::startup::{CompletedCheck, database_identity};
    let Some(publisher) = publisher else {
        operation(db)?;
        return Ok(None);
    };
    let observation = database_identity(path).and_then(|database| {
        let page_count = db
            .pragma_query_value(Some("main"), "page_count", |row| row.get::<_, i64>(0))
            .ok()
            .and_then(|n| u64::try_from(n).ok())
            .filter(|&n| n > 0)?;
        Some((database, page_count))
    });
    let unit = Unit::CacheMisses;
    let activity = Activity::new(db, unit);
    let (result, elapsed) = with_callback(db, activity, report(publisher.clone(), unit), |db| {
        let scan_started = std::time::Instant::now();
        if let Some((database, page_count)) = observation
            && let Some(prior) = publisher.history().check(scope, database)
        {
            publisher.begin_check(prior, page_count, scan_started);
        }
        let result = operation(db);
        (result, scan_started.elapsed())
    });
    result?;
    Ok(observation.and_then(|(database, page_count)| {
        Some(CompletedCheck {
            scope,
            activity: activity.misses()?,
            scan_elapsed_ms: elapsed.as_millis().try_into().unwrap_or(u64::MAX),
            page_count,
            database,
        })
    }))
}

#[derive(Clone, Copy)]
enum Activity {
    Vdbe,
    CacheMisses {
        address: usize,
        baseline: Option<u64>,
    },
}

impl Activity {
    fn new(db: &Connection, unit: Unit) -> Self {
        if unit == Unit::CacheMisses {
            // The integer crosses the callback's Send bound, not a thread boundary.
            let address = unsafe { db.handle() }.expose_provenance();
            Self::CacheMisses {
                address,
                baseline: cache_misses(address),
            }
        } else {
            Self::Vdbe
        }
    }

    fn misses(self) -> Option<u64> {
        let Self::CacheMisses {
            address,
            baseline: Some(start),
        } = self
        else {
            return None;
        };
        cache_misses(address)?.checked_sub(start)
    }
}

fn with_callback<T>(
    db: &mut Connection,
    activity: Activity,
    mut sample: impl FnMut(u64) + Send + 'static,
    operation: impl FnOnce(&mut Connection) -> T,
) -> T {
    let mut ticks = 0u64;
    let mut most_misses = 0u64;
    let installed = db
        .progress_handler(
            INTERVAL,
            Some(move || {
                match activity {
                    Activity::Vdbe => {
                        ticks = ticks.saturating_add(1);
                        sample(ticks);
                    }
                    Activity::CacheMisses { .. } => {
                        if let Some(done) = activity.misses() {
                            most_misses = most_misses.max(done);
                            sample(most_misses);
                        }
                    }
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
            let activity = Activity::new(&db, Unit::CacheMisses);
            with_callback(
                &mut db,
                activity,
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
