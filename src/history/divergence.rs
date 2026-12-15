//! The branch divergence relation (#669): for each Thread with a live parent,
//! the last node its selected path shares with the parent's. Writers settle it
//! in the transaction that changes a path, a parent or a deletion, together
//! with the exact mark at each (viewed Thread, node) key, so readers (the
//! listing, the marker detail and the page marks) never search paths.
//!
//! A tail append never moves a last shared node: the shared prefix is unchanged
//! and node IDs are new, so appends need no settlement.
use rusqlite::{Connection, OptionalExtension, params};

pub(crate) fn path_len(db: &Connection, thread: &str) -> rusqlite::Result<i64> {
    db.prepare_cached("SELECT COALESCE(MAX(ordinal)+1,0) FROM thread_path WHERE thread_id=?1")?
        .query_row([thread], |r| r.get(0))
}

pub(crate) fn node_at(
    db: &Connection,
    thread: &str,
    ordinal: i64,
) -> rusqlite::Result<Option<String>> {
    db.prepare_cached("SELECT node_id FROM thread_path WHERE thread_id=?1 AND ordinal=?2")?
        .query_row(params![thread, ordinal], |r| r.get(0))
        .optional()
}

/// Ordinal of the last node both paths share, by bisection over point
/// lookups. It assumes the paths agree up to the divergence and disagree
/// after it; a separately compacted equal-length stretch can break that.
fn shared_end(db: &Connection, child: &str, parent: &str) -> rusqlite::Result<Option<i64>> {
    let common = path_len(db, child)?.min(path_len(db, parent)?);
    if common == 0 {
        return Ok(None);
    }
    let same = |ordinal: i64| -> rusqlite::Result<bool> {
        Ok(matches!(
            (node_at(db, child, ordinal)?, node_at(db, parent, ordinal)?),
            (Some(a), Some(b)) if a == b
        ))
    };
    if !same(0)? {
        return Ok(None);
    }
    let (mut low, mut high) = (0, common - 1);
    while low < high {
        let middle = (low + high + 1) / 2;
        if same(middle)? {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Ok(Some(low))
}

/// Adjust the stored mark at the (viewed Thread, node) key: `children`
/// counts direct children leaving the viewed path there, `own` is 1 when the
/// viewed Thread itself leaves its parent there. A zero mark has no row.
fn mark(
    db: &Connection,
    thread: &str,
    node: &str,
    children: i64,
    own: i64,
) -> rusqlite::Result<()> {
    db.prepare_cached(
        "INSERT INTO branch_mark(thread_id,node_id,children,own) VALUES(?1,?2,?3,?4) ON CONFLICT(thread_id,node_id) DO UPDATE SET children=children+?3,own=own+?4",
    )?
    .execute(params![thread, node, children, own])?;
    db.prepare_cached(
        "DELETE FROM branch_mark WHERE thread_id=?1 AND node_id=?2 AND children=0 AND own=0",
    )?
    .execute(params![thread, node])?;
    Ok(())
}

/// Remove one Thread's divergence row and its two mark contributions.
fn remove(db: &Connection, thread: &str) -> rusqlite::Result<()> {
    let row: Option<(String, String)> = db
        .prepare_cached(
            "SELECT parent_thread_id,node_id FROM thread_divergence WHERE thread_id=?1",
        )?
        .query_row([thread], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    if let Some((parent, node)) = row {
        mark(db, &parent, &node, -1, 0)?;
        mark(db, thread, &node, 0, -1)?;
        db.prepare_cached("DELETE FROM thread_divergence WHERE thread_id=?1")?
            .execute([thread])?;
    }
    Ok(())
}

/// Re-derive one Thread's row against its current live parent, with the
/// marks it contributes at (parent, node) and (thread, node).
pub(crate) fn record(db: &Connection, thread: &str) -> rusqlite::Result<()> {
    remove(db, thread)?;
    let parent: Option<String> = db
        .prepare_cached(
            "SELECT t.parent_thread_id FROM thread t JOIN thread p ON p.id=t.parent_thread_id AND p.deleted_at IS NULL WHERE t.id=?1 AND t.deleted_at IS NULL AND t.parent_thread_id<>t.id",
        )?
        .query_row([thread], |r| r.get(0))
        .optional()?;
    let Some(parent) = parent else {
        return Ok(());
    };
    let Some(ordinal) = shared_end(db, thread, &parent)? else {
        return Ok(());
    };
    let node = node_at(db, thread, ordinal)?.expect("a shared ordinal is on the path");
    db.prepare_cached(
        "INSERT INTO thread_divergence(thread_id,parent_thread_id,node_id,ordinal) VALUES(?1,?2,?3,?4)",
    )?
    .execute(params![thread, parent, node, ordinal])?;
    mark(db, &parent, &node, 1, 0)?;
    mark(db, thread, &node, 0, 1)
}

/// Settle after `thread`'s path or parent changed: its own row and the rows
/// of its direct children, whose shared prefix with it may have moved.
pub(crate) fn settle(db: &Connection, thread: &str) -> rusqlite::Result<()> {
    record(db, thread)?;
    let children = db
        .prepare_cached(
            "SELECT id FROM thread WHERE parent_thread_id=?1 AND deleted_at IS NULL AND id<>?1",
        )?
        .query_map([thread], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for child in children {
        record(db, &child)?;
    }
    Ok(())
}

/// A deleted Thread leaves no divergence, and its children root their own
/// families.
pub(crate) fn forget(db: &Connection, thread: &str) -> rusqlite::Result<()> {
    remove(db, thread)?;
    let children = db
        .prepare_cached("SELECT thread_id FROM thread_divergence WHERE parent_thread_id=?1")?
        .query_map([thread], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for child in children {
        remove(db, &child)?;
    }
    Ok(())
}
