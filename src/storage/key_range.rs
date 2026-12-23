//! The one owner of `app_meta` key-prefix reads (#740).
//!
//! `key LIKE 'stem.%'` cannot seek the `app_meta` primary key: LIKE is
//! case-insensitive and the column is BINARY, so SQLite scans every row,
//! including the `summary.*` history, which grows with every conversation.
//! Keys under a stem are written as `stem.` + suffix, so the byte range
//! [`stem.`, `stem/`) ('/' is '.' + 1) selects exactly them and seeks the key.
//! Unlike LIKE, `%` and `_` in the stem are matched literally.
//! `scripts/app_meta_range_policy.py` rejects new LIKE prefix reads.

/// `[start, end)` of every key that begins with `stem.`; bind it as
/// `key>=?a AND key<?b`.
pub(crate) fn key_range(stem: &str) -> (String, String) {
    (format!("{stem}."), format!("{stem}/"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::key_range;

    #[test]
    fn range_selects_exactly_the_keys_under_the_stem_and_seeks_the_key() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE app_meta(key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL)",
        )
        .unwrap();
        let stem = "index.bootstrap.Pro_f%il:日本";
        let keys = [
            format!("{stem}."),
            format!("{stem}.a"),
            format!("{stem}.%_Z"),
            format!("{stem}.a.b"),
            stem.to_owned(),
            format!("{stem}/"),
            format!("{stem}x.a"),
            format!("{stem}-.a"),
            "index.bootstrap.pro_f%il:日本.a".to_owned(),
            "index.bootstrap.ProXfYYil:日本.a".to_owned(),
            "summary.part.x".to_owned(),
        ];
        for key in &keys {
            db.execute("INSERT INTO app_meta VALUES(?1,'v')", [key])
                .unwrap();
        }
        let sql = "SELECT key FROM app_meta WHERE key>=?1 AND key<?2 ORDER BY key";
        let ranged: Vec<String> = db
            .prepare(sql)
            .unwrap()
            .query_map(key_range(stem), |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let prefix = format!("{stem}.");
        let mut exact: Vec<String> = keys
            .iter()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect();
        exact.sort();
        assert_eq!(ranged, exact);
        let plan: String = db
            .query_row(
                &format!("EXPLAIN QUERY PLAN {sql}"),
                key_range(stem),
                |row| row.get(3),
            )
            .unwrap();
        assert!(plan.starts_with("SEARCH app_meta USING"), "{plan}");
    }
}
