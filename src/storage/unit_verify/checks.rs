use super::{StorageError, Table, ident, invalid};
use rusqlite::{Connection, ToSql, params_from_iter, types::Value};

// CHECK is a keyword only outside comments and quoted identifiers/literals.
// Keep source offsets so nested expressions are evaluated by SQLite itself.
fn tokens(sql: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let bytes = sql.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        loop {
            let start = i;
            let ch = *bytes.get(i)?;
            i += 1;
            match ch {
                b if b.is_ascii_whitespace() => continue,
                b'-' if bytes.get(i) == Some(&b'-') => {
                    i += sql.as_bytes()[i..]
                        .iter()
                        .position(|&b| b == b'\n')
                        .unwrap_or(bytes.len() - i);
                    continue;
                }
                b'/' if bytes.get(i) == Some(&b'*') => {
                    i += bytes[i + 1..]
                        .windows(2)
                        .position(|w| w == b"*/")
                        .map_or(bytes.len() - i, |n| n + 3);
                    continue;
                }
                b'\'' | b'"' | b'`' | b'[' => {
                    let end = if ch == b'[' { b']' } else { ch };
                    while let Some(&b) = bytes.get(i) {
                        i += 1;
                        if b == end {
                            if ch != b'[' && bytes.get(i) == Some(&end) {
                                i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                }
                b if name_byte(b) => {
                    while bytes.get(i).is_some_and(|&b| name_byte(b)) {
                        i += 1;
                    }
                }
                _ => {}
            }
            return Some((start, i));
        }
    })
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || !b.is_ascii()
}

fn expressions(sql: &str) -> Result<Vec<&str>, StorageError> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut stream = tokens(sql).peekable();
    while let Some((start, end)) = stream.next() {
        match &sql[start..end] {
            "(" => depth += 1,
            ")" => depth -= 1,
            key if depth == 1 && key.eq_ignore_ascii_case("check") => {
                let Some((open, body)) = stream.peek().copied() else {
                    continue;
                };
                if &sql[open..body] != "(" {
                    continue;
                }
                stream.next();
                let mut nesting = 1;
                for (start, end) in stream.by_ref() {
                    match &sql[start..end] {
                        "(" => nesting += 1,
                        ")" => nesting -= 1,
                        _ => {}
                    }
                    if nesting == 0 {
                        out.push(&sql[body..start]);
                        break;
                    }
                }
                if nesting != 0 {
                    return Err(invalid("incomplete CHECK expression"));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

pub(super) fn verify(
    db: &Connection,
    table: &Table,
    access: &str,
    predicate: &str,
    values: &[&dyn ToSql],
) -> Result<(), StorageError> {
    let ddl: String = db.query_row(
        "SELECT sql FROM main.sqlite_schema WHERE type='table' AND name=?1",
        [&table.name],
        |r| r.get(0),
    )?;
    let checks = expressions(&ddl)?;
    if checks.is_empty() {
        return Ok(());
    }
    let name = ident(&table.name);
    let mut candidates = db.prepare(&format!(
        "SELECT {} FROM {name} {access} WHERE {predicate}",
        table.projection()
    ))?;
    // Like SQLite CHECK, NULL passes; NOT preserves SQLite's numeric truth rules.
    let bad = checks
        .iter()
        .map(|expr| format!("NOT ({expr}\n)"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut base = db.prepare(&format!(
        "SELECT ({bad}) IS TRUE FROM {name} NOT INDEXED WHERE {}",
        table.locator(1)
    ))?;
    let mut rows = candidates.query(values)?;
    while let Some(row) = rows.next()? {
        let key = (0..table.identity().len())
            .map(|i| row.get(i))
            .collect::<rusqlite::Result<Vec<Value>>>()?;
        if base.query_row(params_from_iter(&key), |r| r.get(0))? {
            return Err(invalid(format_args!(
                "CHECK constraint violation in {}",
                table.name
            )));
        }
    }
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_nested_named_and_column_checks_without_quoted_false_positives() {
        let checks = expressions("CREATE TABLE t (\"CHECK\" TEXT DEFAULT 'CHECK(0)',
            n TEXT CONSTRAINT named CHECK /* CHECK(0) */ (n IS NULL OR length(replace(n, ')', '(')) > 0),
            CHECK (typeof(n) <> 'a''CHECK(0)') -- CHECK(0)
            )").unwrap();
        assert_eq!(
            checks,
            [
                "n IS NULL OR length(replace(n, ')', '(')) > 0",
                "typeof(n) <> 'a''CHECK(0)'"
            ]
        );
    }

    #[test]
    fn checks_only_surviving_base_rows_and_preserves_null_semantics() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE witness(v TEXT CHECK(json_valid(v) OR v IS NULL), n CHECK(n));
            PRAGMA ignore_check_constraints=ON;
            INSERT INTO witness(rowid,v,n) VALUES(255,NULL,NULL),(256,'invalid',1),(512,'{}','abc');
            PRAGMA ignore_check_constraints=OFF;",
        )
        .unwrap();
        let table = Table::read(&db, "witness").unwrap();
        table.check_bucket(&db, 0).unwrap();
        assert!(
            table
                .check_bucket(&db, 1)
                .unwrap_err()
                .to_string()
                .contains("CHECK constraint violation")
        );
        assert!(
            table
                .check_bucket(&db, 2)
                .unwrap_err()
                .to_string()
                .contains("CHECK constraint violation")
        );
        table.check_bucket(&db, 3).unwrap();
    }
}
