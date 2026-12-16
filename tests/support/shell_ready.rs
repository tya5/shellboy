//! Read a newline-terminated readiness frame from one fixture shell's committed stdout.
use rusqlite::Connection;

pub(crate) fn frame(
    db: &Connection,
    thread: &str,
    prefix: &str,
) -> rusqlite::Result<Option<String>> {
    // Each fixture Thread owns exactly one running shell. Reject ambiguity.
    let mut executions = db.prepare(
        "SELECT s.id FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE r.thread_id=?1 AND s.state='running'",
    )?;
    let mut rows = executions.query([thread])?;
    let Some(execution) = rows
        .next()?
        .map(|row| row.get::<_, String>(0))
        .transpose()?
    else {
        return Ok(None);
    };
    assert!(
        rows.next()?.is_none(),
        "fixture has two running shells in {thread}"
    );
    let mut statement = db.prepare(
        "SELECT o.bytes FROM output_chunk o WHERE o.execution_id=?1 AND o.stream='stdout' ORDER BY o.sequence",
    )?;
    let stdout = statement
        .query_map([execution], |row| row.get::<_, Vec<u8>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .concat();
    Ok(stdout
        .split_inclusive(|byte| *byte == b'\n')
        .filter_map(|line| line.strip_suffix(b"\n"))
        .filter_map(|line| line.strip_prefix(prefix.as_bytes()))
        .next()
        .map(|line| std::str::from_utf8(line).unwrap().to_owned()))
}
