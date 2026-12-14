//! Saved-time keys: the same bytes as the v3 cursor key. Each status table has
//! chained VIRTUAL columns per saved time (`status_<source|secondary>_text`,
//! `_sec`, `_nano`, `_key`) and `status_activity_key`; this module writes their
//! expression text and the tests hold the schema and the migration to it.

pub(super) const INVALID: &str = "x'ffffffffffffffffffffffff'";

/// The columns that make one saved time's cursor key, in dependency order as
/// `(name, type, expression)`. Each column computes one step once per written
/// row: the normalized text, its seconds and nanoseconds as chrono reads it,
/// then the key bytes. Pasting the steps into one expression instead evaluated
/// the normalization about a hundred times per row and made every write on the
/// status tables tens of times slower.
#[cfg(test)]
pub(super) fn columns(prefix: &str, raw: &str) -> [(String, &'static str, String); 4] {
    let (text, sec, nano, key) = (
        format!("status_{prefix}_text"),
        format!("status_{prefix}_sec"),
        format!("status_{prefix}_nano"),
        format!("status_{prefix}_key"),
    );
    // Chrono also accepts a space separator and U+2212 for the offset sign.
    let normalized = format!(
        "(substr({raw},1,10)||replace(substr({raw},11,1),' ','T')||replace(substr({raw},12),char(8722),'-'))"
    );
    let signed_bit = "-9223372036854775808";
    // The NUL check reads the saved text: concatenation may drop the byte.
    let key_expression = format!(
        "CASE WHEN {raw} IS NULL THEN x'' WHEN instr(substr({raw},1,19),char(8722))<>0 OR instr({raw},char(0))<>0 OR {sec}={signed_bit} THEN {INVALID} ELSE unhex(printf('%016llx%08x',({sec}|{signed_bit})&~({sec}&{signed_bit}),{nano})) END"
    );
    [
        (text.clone(), "TEXT", normalized),
        (sec.clone(), "INTEGER", crate::readback::seconds(&text)),
        (nano, "INTEGER", crate::readback::nanos(&text)),
        (key, "BLOB", key_expression),
    ]
}

#[cfg(test)]
mod tests {
    use super::columns;

    const TABLES: [(&str, &str, &str); 5] = [
        ("model_attempt", "started_at", "ended_at"),
        ("receipt", "created_at", "NULLIF(updated_at,'')"),
        ("run", "created_at", "ended_at"),
        ("shell_execution", "started_at", "ended_at"),
        ("turn", "created_at", "ended_at"),
    ];

    fn definition((name, kind, expression): &(String, &str, String)) -> String {
        format!("{name} {kind} GENERATED ALWAYS AS ({expression}) VIRTUAL")
    }

    // Since, ended-after and the cursor position are Rust keys; the page seek
    // compares them with these SQL keys, so both must be the same bytes. The
    // keys are read from the columns a written row really carries.
    #[test]
    fn saved_time_keys_match_the_cursor_key_bytes() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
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

    // The migration and current.sql must carry exactly the text written above.
    #[test]
    fn status_key_columns_use_the_saved_time_key() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        let migration = include_str!("../../migrations/next_status_candidate_indexes.sql");
        for (table, source, secondary) in TABLES {
            let schema: String = db
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            let all = columns("source", source)
                .into_iter()
                .chain(columns("secondary", secondary))
                .map(|column| definition(&column))
                .chain([
                    "status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL"
                        .to_owned(),
                ]);
            for column in all {
                assert!(
                    schema.contains(&column),
                    "{table}: current.sql lacks {}",
                    &column[..40]
                );
                let alter = format!("ALTER TABLE {table} ADD COLUMN {column};");
                assert!(
                    migration.lines().any(|line| line == alter),
                    "{table}: the migration lacks {}",
                    &column[..40]
                );
            }
        }
    }
}
