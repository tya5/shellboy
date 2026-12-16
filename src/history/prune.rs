//! Explicit release of a Thread's hold on originals of adopted replacements (#235).
//!
//! `thread prune` only marks: it sets `replacement.state='pruned'` and enqueues
//! an ordinary history `gc_job`. The reachability rules in
//! [`super::reachability`] then stop counting this Thread's Turn ownership and
//! the pruned replacement's provenance for the sources, and the existing GC
//! reclaims whatever no other root holds. No table, worker or queue is added.
use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::protocol::{ApiError, ErrorCode};

/// Distinct source nodes (and replacements) one prune may cover.
pub(crate) const CLOSURE_LIMIT: usize = 65_536;
// Independently bound qualification, including repeated visits to the same closure.
const QUALIFICATION_LIMIT: usize = 262_144;
/// Tombstone reason recorded by GC for a node whose only holder was pruned.
pub(crate) const PRUNED_REASON: &str = "pruned_unreachable";

fn sql_error(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, format!("prune database operation failed: {error}"))
}

#[derive(serde::Serialize)]
struct Candidate {
    id: String,
    output: String,
    spill: bool,
    nested: bool,
    sources: Vec<String>,
}

#[derive(serde::Serialize)]
struct Original {
    bytes: i64,
    revision: i64,
    created_at: String,
    retained_marker: bool,
}

pub fn prune_thread(
    tx: &Transaction<'_>,
    thread: &str,
    before: Option<&str>,
    confirm: Option<&str>,
    operation_id: &str,
) -> Result<Value, ApiError> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
            [thread],
            |r| r.get(0),
        )
        .map_err(sql_error)?;
    if !exists {
        return Err(ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"));
    }
    let keys = crate::compaction::CompactionKeys::new(thread);
    let busy: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM run WHERE thread_id=?1 AND state IN ('live','stopping'))
                OR EXISTS(SELECT 1 FROM receipt WHERE target_thread_id=?1 AND state IN ('accepted','held'))
                OR EXISTS(SELECT 1 FROM app_meta WHERE key IN (?2,?3))",
        params![thread, keys.pending(), crate::compaction::CompactionKeys::new(thread).inflight()], |r| r.get(0),
    ).map_err(sql_error)?;
    if busy {
        return Err(ApiError::new(
            if confirm.is_some() {
                ErrorCode::PreviewStale
            } else {
                ErrorCode::InvalidState
            },
            "Thread has unsettled work; wait for it to settle and preview again",
        ));
    }
    let boundary = before
        .map(|before| {
            tx.query_row(
                "SELECT ordinal FROM thread_path WHERE thread_id=?1 AND node_id=?2",
                params![thread, before],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(sql_error)?
            .ok_or_else(|| {
                ApiError::new(
                    if confirm.is_some() {
                        ErrorCode::PreviewStale
                    } else {
                        ErrorCode::InvalidArgument
                    },
                    "--before must be on the current selected path; request a fresh preview",
                )
            })
        })
        .transpose()?;
    let mut remaining_work = QUALIFICATION_LIMIT;
    let (mut level, already_pruned) = {
        // Drive from the selected ordinal range. LEFT JOIN emits a chargeable
        // row even when a path node has no replacement or registration.
        let mut statement = tx.prepare_cached(
            "SELECT p.node_id,r.id,r.state,tr.thread_id IS NOT NULL,n.kind='spill'
             FROM thread_path p INDEXED BY sqlite_autoindex_thread_path_1
             LEFT JOIN replacement r INDEXED BY replacement_output_node ON r.output_node_id=p.node_id
             LEFT JOIN thread_replacement tr ON tr.thread_id=p.thread_id AND tr.replacement_id=r.id
             CROSS JOIN node n ON n.id=p.node_id
             WHERE p.thread_id=?1 AND p.ordinal<COALESCE(?2,9223372036854775807)"
        ).map_err(sql_error)?;
        let mut rows = statement
            .query(params![thread, boundary])
            .map_err(sql_error)?;
        let mut level: Vec<(String, String, bool)> = Vec::new();
        let mut already_pruned = 0u64;
        while let Some(row) = rows.next().map_err(sql_error)? {
            remaining_work = remaining_work.checked_sub(1).ok_or_else(too_large)?;
            if !row.get::<_, bool>(3).map_err(sql_error)? {
                continue;
            }
            match row.get::<_, String>(2).map_err(sql_error)?.as_str() {
                "pruned" => already_pruned += 1,
                "completed" => {
                    if level.len() == CLOSURE_LIMIT {
                        return Err(too_large());
                    }
                    level.push((
                        row.get(1).map_err(sql_error)?,
                        row.get(0).map_err(sql_error)?,
                        row.get(4).map_err(sql_error)?,
                    ));
                }
                _ => {}
            }
        }
        (level, already_pruned)
    };
    let mut visited: HashSet<String> = HashSet::new();
    let mut chosen: Vec<Candidate> = Vec::new();
    let (mut shared_summaries, mut shared_spills) = (0u64, 0u64);
    let mut nested = false;
    let mut facts = HashMap::<String, Original>::new();
    let mut edges = CLOSURE_LIMIT;
    while !level.is_empty() {
        level.retain(|(id, _, _)| visited.insert(id.clone()));
        if visited.len() > CLOSURE_LIMIT {
            return Err(too_large());
        }
        let mut next: Vec<(String, String, bool)> = Vec::new();
        for (id, output, spill) in level {
            if held_by_other_live_thread(tx, thread, &id, &output, &mut remaining_work)? {
                if spill {
                    shared_spills += 1;
                } else {
                    shared_summaries += 1;
                }
                continue;
            }
            // Facts and closure in one pass; the limit trips as sources arrive.
            let rows = {
                let mut statement = tx.prepare_cached("SELECT n.id,COALESCE(octet_length(n.payload_json),0),n.payload_revision,n.created_at,
                    n.kind IN ('summary','spill'),n.kind='spill'
                    FROM replacement_source s CROSS JOIN node n ON n.id=s.source_node_id WHERE s.replacement_id=?1 LIMIT ?2").map_err(sql_error)?;
                statement
                    .query_map(params![id, (edges + 1) as i64], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            Original {
                                bytes: r.get(1)?,
                                revision: r.get(2)?,
                                created_at: r.get(3)?,
                                retained_marker: false,
                            },
                            r.get::<_, bool>(4)?,
                            r.get::<_, bool>(5)?,
                        ))
                    })
                    .map_err(sql_error)?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(sql_error)?
            };
            edges = edges.checked_sub(rows.len()).ok_or_else(too_large)?;
            let mut sources = Vec::with_capacity(rows.len());
            let mut lookup = tx
                .prepare_cached(
                    "SELECT r.id,r.state,tr.thread_id IS NOT NULL
                 FROM replacement r INDEXED BY replacement_output_node
                 LEFT JOIN thread_replacement tr ON tr.thread_id=?2 AND tr.replacement_id=r.id
                 WHERE r.output_node_id=?1",
                )
                .map_err(sql_error)?;
            for (source, mut fact, marker_kind, spill) in rows {
                let mut candidates = lookup.query(params![source, thread]).map_err(sql_error)?;
                while let Some(row) = candidates.next().map_err(sql_error)? {
                    remaining_work = remaining_work.checked_sub(1).ok_or_else(too_large)?;
                    if !row.get::<_, bool>(2).map_err(sql_error)? {
                        continue;
                    }
                    fact.retained_marker |= marker_kind;
                    if row.get::<_, String>(1).map_err(sql_error)? == "completed" {
                        if next.len() == CLOSURE_LIMIT {
                            return Err(too_large());
                        }
                        next.push((row.get(0).map_err(sql_error)?, source.clone(), spill));
                    }
                }
                facts.insert(source.clone(), fact);
                sources.push(source);
            }
            sources.sort_unstable();
            chosen.push(Candidate {
                id,
                output,
                spill,
                nested,
                sources,
            });
        }
        nested = true;
        level = next;
    }

    // Keep stable indices while the selected overlay only shrinks.
    let mut by_output = HashMap::<&str, Vec<usize>>::new();
    let mut by_source = HashMap::<&str, Vec<usize>>::new();
    let mut ids = HashSet::new();
    for (index, unit) in chosen.iter().enumerate() {
        charge(&mut remaining_work, 1 + unit.sources.len())?;
        by_output.entry(&unit.output).or_default().push(index);
        ids.insert(unit.id.as_str());
        for source in &unit.sources {
            by_source.entry(source).or_default().push(index);
        }
    }
    let mut adjacency = vec![Vec::new(); chosen.len()];
    for (index, unit) in chosen.iter().enumerate() {
        charge(&mut remaining_work, 1 + unit.sources.len())?;
        for source in &unit.sources {
            if let Some(children) = by_output.get(source.as_str()) {
                charge(&mut remaining_work, children.len())?;
                adjacency[index].extend_from_slice(children);
            }
        }
    }
    let mut live = vec![true; chosen.len()];
    let mut counts: BTreeMap<_, _> = by_source
        .iter()
        .map(|(&source, owners)| (source, owners.len()))
        .collect();
    let mut selected_sources: HashSet<_> = counts.keys().copied().collect();
    let mut kept = HashSet::new();
    loop {
        charge(&mut remaining_work, counts.len())?;
        let protected = super::reachability::preview_prune_roots(
            tx,
            counts
                .keys()
                .copied()
                .filter(|id| !facts[*id].retained_marker),
            &ids,
            &selected_sources,
            thread,
            &mut remaining_work,
        )
        .map_err(sql_error)?
        .ok_or_else(too_large)?;
        if protected.is_empty() {
            break;
        }
        let mut drop_units = HashSet::new();
        for source in protected {
            let owners = &by_source[source.as_str()];
            charge(&mut remaining_work, owners.len())?;
            drop_units.extend(owners.iter().copied().filter(|&index| live[index]));
            kept.insert(source);
        }
        let mut frontier = Vec::new();
        for (index, unit) in chosen.iter().enumerate() {
            charge(&mut remaining_work, 1)?;
            if live[index] && !unit.nested && !drop_units.contains(&index) {
                frontier.push(index);
            }
        }
        let mut reachable = HashSet::new();
        while let Some(index) = frontier.pop() {
            charge(&mut remaining_work, 1)?;
            if !live[index] || drop_units.contains(&index) || !reachable.insert(index) {
                continue;
            }
            charge(&mut remaining_work, adjacency[index].len())?;
            frontier.extend_from_slice(&adjacency[index]);
        }
        for (index, unit) in chosen.iter().enumerate() {
            charge(&mut remaining_work, 1)?;
            if live[index] && !reachable.contains(&index) {
                charge(&mut remaining_work, unit.sources.len())?;
                live[index] = false;
                ids.remove(unit.id.as_str());
                for source in &unit.sources {
                    let count = counts.get_mut(source.as_str()).expect("active source");
                    *count -= 1;
                    if *count == 0 {
                        counts.remove(source.as_str());
                        selected_sources.remove(source.as_str());
                    }
                }
            }
        }
    }
    let kept_units = live.iter().filter(|&&active| !active).count();
    chosen = chosen
        .into_iter()
        .zip(live)
        .filter_map(|(unit, active)| active.then_some(unit))
        .collect();
    chosen.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    let originals: BTreeMap<_, _> = chosen
        .iter()
        .flat_map(|c| &c.sources)
        .filter(|id| !facts[*id].retained_marker)
        .map(|id| (id, &facts[id]))
        .collect();
    let payload_bytes: i64 = originals.values().map(|f| f.bytes).sum();
    let summaries = chosen.iter().filter(|c| !c.spill).count();
    let spills = chosen.iter().filter(|c| c.spill).count();
    let nested_count = chosen.iter().filter(|c| c.nested).count();
    let ids: std::collections::BTreeSet<_> = chosen.iter().map(|c| c.id.as_str()).collect();
    let mut result = json!({
        "thread_id":thread, "before_node_id":before,
        "replacements":{"summaries":summaries,"spills":spills,"nested":nested_count},
        "shared_replacements_kept":{"summaries":shared_summaries,"spills":shared_spills},
        "protected_replacements_kept":kept_units,"protected_source_nodes_kept":kept.len(),
        "already_pruned_replacements":already_pruned,
        "source_nodes":originals.len(),"source_node_ids":originals.keys().collect::<Vec<_>>(),
        "source_time_span":{
            "first":originals.values().map(|f| &f.created_at).min(),
            "last":originals.values().map(|f| &f.created_at).max(),
        },
        "releasable_payload_bytes":payload_bytes,
        "spill_retrieval_lost":spills != 0,
        "lost":["summary_restore","original_search","partial_summary_cache","rewind_into_range"],
    });
    let revision =
        super::selection_revision(tx, thread, super::ThreadScope::Live).map_err(sql_error)?;
    let marker = crate::digest::sha256_hex(
        serde_json::to_string(&(
            "shellboy.thread.prune.v1",
            revision,
            &result,
            &chosen,
            &originals,
        ))
        .expect("prune plan encodes"),
    );
    if confirm.is_some_and(|expected| expected != marker) {
        return Err(ApiError::new(
            ErrorCode::PreviewStale,
            "Thread prune range changed; request a fresh preview",
        ));
    }
    result["dry_run"] = json!(confirm.is_none());
    result["preview_marker"] = json!(marker);
    // Size the actual success envelope before changing any durable state.
    let job = (confirm.is_some() && !ids.is_empty()).then(|| uuid::Uuid::new_v4().to_string());
    result["gc_job_id"] = json!(job);
    crate::protocol::encode_frame(&crate::protocol::Response::success(operation_id, &result))
        .map_err(|_| too_large())?;
    if let Some(job) = job {
        let ids: Vec<_> = ids.into_iter().collect();
        for chunk in ids.chunks(1000) {
            tx.execute(
                "UPDATE replacement SET state='pruned' WHERE state='completed' AND id IN (SELECT value FROM json_each(?1))",
                [serde_json::to_string(chunk).expect("ids serialize")],
            )
            .map_err(sql_error)?;
            // Every Thread linking a pruned replacement now holds pruned originals.
            tx.execute(
                "UPDATE thread_replacement SET pruned=1 WHERE pruned=0 AND replacement_id IN (SELECT r.id FROM replacement r JOIN json_each(?1) j ON j.value=r.id WHERE r.state='pruned')",
                [serde_json::to_string(chunk).expect("ids serialize")],
            )
            .map_err(sql_error)?;
        }
        tx.execute(
            "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
            [],
        )
        .map_err(sql_error)?;
        let revision: i64 = tx
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'",
                [],
                |r| r.get(0),
            )
            .map_err(sql_error)?;
        tx.execute(
            "INSERT INTO gc_job(id,kind,root_revision,cursor_json,state) VALUES(?1,'history',?2,?3,'pending')",
            params![
                job,
                revision,
                json!({"pruned_thread_id":thread,"replacements":chosen.len()}).to_string()
            ],
        )
        .map_err(sql_error)?;
    }
    Ok(result)
}

fn charge(budget: &mut usize, amount: usize) -> Result<(), ApiError> {
    *budget = budget.checked_sub(amount).ok_or_else(too_large)?;
    Ok(())
}

fn too_large() -> ApiError {
    ApiError::new(
        ErrorCode::InputLimit,
        "prune exceeds the bounded plan or reply size; pass an earlier --before",
    )
}

/// Charge each indexed registration or path row before testing whether it holds the unit.
fn held_by_other_live_thread(
    tx: &Transaction<'_>,
    thread: &str,
    replacement: &str,
    output: &str,
    budget: &mut usize,
) -> Result<bool, ApiError> {
    for (sql, id) in [
        (
            "SELECT h.thread_id,t.deleted_at IS NULL FROM thread_replacement h INDEXED BY thread_replacement_reverse CROSS JOIN thread t ON t.id=h.thread_id WHERE h.replacement_id=?1",
            replacement,
        ),
        (
            "SELECT h.thread_id,t.deleted_at IS NULL FROM thread_path h INDEXED BY thread_path_node CROSS JOIN thread t ON t.id=h.thread_id WHERE h.node_id=?1",
            output,
        ),
    ] {
        let mut statement = tx.prepare_cached(sql).map_err(sql_error)?;
        let mut rows = statement.query([id]).map_err(sql_error)?;
        while let Some(row) = rows.next().map_err(sql_error)? {
            *budget = budget.checked_sub(1).ok_or_else(too_large)?;
            if row.get::<_, String>(0).map_err(sql_error)? != thread
                && row.get::<_, bool>(1).map_err(sql_error)?
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests;
