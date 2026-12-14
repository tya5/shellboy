//! Saved-time keys: the same bytes as the v3 cursor key. Each status table has
//! VIRTUAL columns `status_source_key`, `status_secondary_key` and
//! `status_activity_key`; this module writes their expression text and the
//! tests hold the schema to it.

pub(super) const INVALID: &str = "x'ffffffffffffffffffffffff'";

#[cfg(test)]
fn time(column: &str) -> String {
    // Chrono also accepts a space separator and U+2212 for the offset sign.
    // The NUL check reads the saved text: concatenation may drop the byte.
    let normalized = format!(
        "(substr({column},1,10)||replace(substr({column},11,1),' ','T')||replace(substr({column},12),char(8722),'-'))"
    );
    let sec = crate::readback::seconds(&normalized);
    let nano = crate::readback::nanos(&normalized);
    let signed_bit = "-9223372036854775808";
    format!(
        "(CASE WHEN {column} IS NULL THEN x'' WHEN instr(substr({column},1,19),char(8722))<>0 OR instr({column},char(0))<>0 OR ({sec})={signed_bit} THEN {INVALID} ELSE unhex(printf('%016llx%08x',(({sec})|{signed_bit})&~(({sec})&{signed_bit}),({nano}))) END)"
    )
}

#[cfg(test)]
mod tests {
    // Since, ended-after and the cursor position are Rust keys; the page seek
    // compares them with these SQL keys, so both must be the same bytes.
    #[test]
    fn saved_time_keys_match_the_cursor_key_bytes() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let query = format!("SELECT {}", super::time("?1"));
        let invalid = vec![0xff; 12];
        for saved in [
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
        ] {
            let sql: Vec<u8> = db.query_row(&query, [saved], |row| row.get(0)).unwrap();
            let rust = super::super::stamp(saved)
                .map(super::super::time_key)
                .unwrap_or_else(|_| invalid.clone());
            assert_eq!(sql, rust, "{saved:?}");
        }
        let absent: Vec<u8> = db
            .query_row(&query, [rusqlite::types::Null], |row| row.get(0))
            .unwrap();
        assert!(absent.is_empty());
    }

    // The migration and current.sql must carry exactly the text written above.
    #[test]
    fn status_key_columns_use_the_saved_time_key() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        for (table, source, secondary) in [
            ("model_attempt", "started_at", "ended_at"),
            ("receipt", "created_at", "NULLIF(updated_at,'')"),
            ("run", "created_at", "ended_at"),
            ("shell_execution", "started_at", "ended_at"),
            ("turn", "created_at", "ended_at"),
        ] {
            let schema: String = db
                .query_row(
                    "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            for column in [
                format!("status_source_key BLOB GENERATED ALWAYS AS {} VIRTUAL", super::time(source)),
                format!("status_secondary_key BLOB GENERATED ALWAYS AS {} VIRTUAL", super::time(secondary)),
                "status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL".into(),
            ] {
                assert!(schema.contains(&column), "{table}: {}", &column[..40]);
            }
        }
    }
}
