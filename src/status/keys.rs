//! Saved-time keys: the same bytes as the v3 cursor key. Each status table has
//! chained VIRTUAL columns per saved time (`status_<source|secondary>_text`,
//! `_sec`, `_nano`, `_key`) and `status_activity_key`; the schema owns their
//! computation and the test reads the key bytes from real rows.

pub(super) const INVALID: &str = "x'ffffffffffffffffffffffff'";

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    // Since, ended-after and the cursor position are Rust keys; the page seek
    // compares them with these SQL keys, so both must be the same bytes. The
    // keys are read from the columns a written row really carries.
    #[test]
    fn saved_time_keys_match_the_cursor_key_bytes() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        let invalid = vec![0xff; 12];
        for (index, saved) in [
            "2026-11-24T00:00:00Z",
            "2026-11-24t00:00:00z",
            "2026-11-24 00:00:00Z",
            "2026-11-23T19:00:00.000000001-05:00",
            "2026-11-24T00:00:00.5+09:30",
            "2026-11-24T00:00:00.123456789123+00:00",
            "2026-11-24T00:00:00\u{2212}05:00",
            "2016-12-31T23:59:60.25Z",
            "1969-12-31T23:59:59.999999999Z",
            "0001-01-01T00:00:00+00:01",
            "9999-12-31T23:59:59-23:59",
            "2026-11-24T24:00:00Z",
            "2026-02-30T00:00:00Z",
            "2026-11-24T00:00:00",
            "2026-11-24T00:00:00.Z",
            "2026-11-24T00:00:00+24:00",
            "2026-11-24T00:00:00+05:60",
            "2026\u{2212}11-24T00:00:00Z",
            "2026-11-24T00:00:00Z\0",
            "not a time",
            "",
        ]
        .into_iter()
        .enumerate()
        {
            db.execute(
                "INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES(?1,?1,'completed',?2,?2)",
                rusqlite::params![format!("run-{index}"), saved],
            )
            .unwrap();
            let (source, secondary): (Vec<u8>, Vec<u8>) = db
                .query_row(
                    "SELECT status_source_key,status_secondary_key FROM run WHERE id=?1",
                    [format!("run-{index}")],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            let rust = super::super::stamp(saved)
                .map(super::super::time_key)
                .unwrap_or_else(|_| invalid.clone());
            assert_eq!(source, rust, "{saved:?}");
            assert_eq!(secondary, rust, "{saved:?}");
        }
        db.execute(
            "INSERT INTO run(id,thread_id,state,created_at) VALUES('open','open','live','2026-11-24T00:00:00Z')",
            [],
        )
        .unwrap();
        let absent: Vec<u8> = db
            .query_row(
                "SELECT status_secondary_key FROM run WHERE id='open'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(absent.is_empty());
    }
}
