use super::{StorageError, Table, ident, invalid};
use rusqlite::{Connection, Statement, ToSql, params_from_iter, types::Value};

// Split only the CREATE INDEX key list; preserve expression and WHERE text so
// SQLite recognizes the same expression and partial-index predicate on seeks.
fn index_parts(sql: &str) -> Option<(Vec<&str>, &str)> {
    let mut quote = None;
    let mut depth = 0_u32;
    let mut start = 0;
    let mut terms = Vec::new();
    for (at, ch) in sql.char_indices() {
        if let Some(end) = quote {
            if ch == end {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => quote = Some(ch),
            '[' => quote = Some(']'),
            '(' => {
                if depth == 0 {
                    start = at + 1;
                }
                depth += 1;
            }
            ',' if depth == 1 => {
                terms.push(sql[start..at].trim());
                start = at + 1;
            }
            ')' if depth == 1 => {
                terms.push(sql[start..at].trim());
                let suffix = sql[at + 1..].trim().trim_end_matches(';').trim();
                return if suffix.is_empty() {
                    Some((terms, ""))
                } else if suffix.get(..5)?.eq_ignore_ascii_case("where") {
                    Some((terms, suffix.get(5..)?.trim()))
                } else {
                    None
                };
            }
            ')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

fn no_order(term: &str) -> &str {
    term.rsplit_once(char::is_whitespace)
        .filter(|(_, tail)| tail.eq_ignore_ascii_case("asc") || tail.eq_ignore_ascii_case("desc"))
        .map_or(term, |(expr, _)| expr.trim_end())
}

pub(super) struct Index {
    name: String,
    expressions: Vec<String>,
    predicate: String,
}

impl Index {
    pub(super) fn read(db: &Connection, table: &Table) -> Result<Vec<Self>, StorageError> {
        let mut list = db.prepare_cached(
            "SELECT i.name, i.partial, s.sql FROM pragma_index_list(?1) i
             LEFT JOIN sqlite_schema s ON s.type='index' AND s.name=i.name
             WHERE ?2 OR i.origin<>'pk' ORDER BY i.name",
        )?;
        let mut entries = list.query(rusqlite::params![table.name, table.rowid_table])?;
        let mut out = Vec::new();
        while let Some(row) = entries.next()? {
            let name: String = row.get(0)?;
            let partial: bool = row.get(1)?;
            let sql: Option<String> = row.get(2)?;
            let (terms, predicate) = match &sql {
                None if !partial => (Vec::new(), ""),
                Some(sql) => {
                    index_parts(sql).ok_or_else(|| invalid("unrecognized index definition"))?
                }
                _ => return Err(invalid("missing partial index definition")),
            };
            if partial == predicate.is_empty() {
                return Err(invalid("inconsistent partial index definition"));
            }
            let mut info = db.prepare_cached(
                "SELECT seqno,name,coll FROM pragma_index_xinfo(?1) WHERE key=1 ORDER BY seqno",
            )?;
            let mut rows = info.query([&name])?;
            let mut expressions = Vec::new();
            while let Some(row) = rows.next()? {
                let col: Option<String> = row.get(1)?;
                let coll: String = row.get(2)?;
                let expr = match col {
                    Some(col) => ident(&col),
                    None => {
                        let ordinal = usize::try_from(row.get::<_, i64>(0)?)
                            .map_err(|_| invalid("invalid index expression ordinal"))?;
                        no_order(
                            terms
                                .get(ordinal)
                                .ok_or_else(|| invalid("missing index expression"))?,
                        )
                        .to_owned()
                    }
                };
                expressions.push(format!("({expr}) COLLATE {}", ident(&coll)));
            }
            if expressions.is_empty() || (sql.is_some() && expressions.len() != terms.len()) {
                return Err(invalid("index keys disagree with definition"));
            }
            out.push(Self {
                name,
                expressions,
                predicate: predicate.to_owned(),
            });
        }
        Ok(out)
    }

    fn restriction(&self) -> String {
        if self.predicate.is_empty() {
            String::new()
        } else {
            format!(" AND ({})", self.predicate)
        }
    }

    fn probe_sql(&self, table: &Table) -> String {
        let keys = self
            .expressions
            .iter()
            .enumerate()
            .map(|(i, e)| format!("{e} IS ?{}", i + 1));
        let scope = table.locator(self.expressions.len() + 1);
        format!(
            "SELECT 1 FROM {} INDEXED BY {} WHERE {} AND {scope}{} LIMIT 2",
            ident(&table.name),
            ident(&self.name),
            keys.collect::<Vec<_>>().join(" AND "),
            self.restriction()
        )
    }

    fn prepare_probe<'db>(
        &self,
        db: &'db Connection,
        table: &Table,
    ) -> Result<Statement<'db>, StorageError> {
        let sql = self.probe_sql(table);
        // Forced index alone does not forbid a full index scan. Confirm SQLite
        // can seek the complete key before reading. Unique indexes may test
        // the locator after the unique-key lookup.
        let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let mut rows = plan.query(params_from_iter(std::iter::repeat_n(
            rusqlite::types::Null,
            self.expressions.len() + table.identity().len(),
        )))?;
        let detail: String = rows
            .next()?
            .ok_or_else(|| invalid("missing index probe plan"))?
            .get(3)?;
        if !detail.starts_with("SEARCH ") || detail.matches("=?").count() < self.expressions.len() {
            return Err(invalid(format_args!(
                "unbounded index probe on {}",
                self.name
            )));
        }
        Ok(db.prepare(&sql)?)
    }

    pub(super) fn verify(
        &self,
        db: &Connection,
        table: &Table,
        access: &str,
        predicate: &str,
        values: &[&dyn ToSql],
    ) -> Result<(), StorageError> {
        let table_name = ident(&table.name);
        let identity = table.projection();
        let mut candidates = db.prepare(&format!(
            "SELECT {identity} FROM {table_name} {access} WHERE {predicate}"
        ))?;
        // Evaluate eligibility and key values on the base row. Putting the
        // partial predicate in the candidate range could use corrupt index keys.
        let projection = self.expressions.join(",");
        let mut base = db.prepare(&format!(
            "SELECT {projection} FROM {table_name} NOT INDEXED WHERE {}{}",
            table.locator(1),
            self.restriction()
        ))?;
        let mut probe = self.prepare_probe(db, table)?;
        let mut rows = candidates.query(values)?;
        while let Some(row) = rows.next()? {
            let identity = (0..table.identity().len())
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            let mut found = base.query(params_from_iter(&identity))?;
            let Some(row) = found.next()? else {
                continue;
            };
            let expressions = (0..self.expressions.len())
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<Vec<Value>>>()?;
            let mut matches = probe.query(params_from_iter(expressions.iter().chain(&identity)))?;
            if matches.next()?.is_none() || matches.next()?.is_some() {
                return Err(invalid(format_args!(
                    "index {} disagrees with its base row",
                    self.name
                )));
            }
        }
        Ok(())
    }
}
