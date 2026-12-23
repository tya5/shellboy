use super::{
    Result, StorageError, error, normalize, sql_error, tags, thread_display_title, thread_summary,
    thread_title_projection,
};
use crate::digest::sha256_hex as hash;
use crate::protocol::{
    ArchivedFilter, ErrorCode, MAX_LIST_LIMIT, PageCursor, ThreadListArgs, ThreadListOrder,
};
use crate::shared::thread_filter::{matches_filter, title_text};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use shellboy_protocol::thread_reply::ThreadListFilters;
use shellboy_protocol::thread_reply::ThreadListPage;
use shellboy_protocol::thread_reply::ThreadSummary;
use shellboy_protocol::thread_reply::{ActiveThreadSummary, ThreadCompletion};
use std::path::Path;

fn list_scope(mode: ArchivedFilter) -> &'static str {
    match mode {
        ArchivedFilter::Exclude => "thread.list",
        ArchivedFilter::Include => "thread.list.include_archived",
        ArchivedFilter::Only => "thread.list.only_archived",
    }
}

/// Exact-ID rows have no membership or enrichment beyond this projection.
pub(super) fn is_summary_baseline(args: &ThreadListArgs) -> bool {
    args.thread_ids
        .as_ref()
        .is_some_and(|ids| !ids.is_empty() && ids.len() <= crate::protocol::MAX_EVENT_THREAD_FILTER)
        && args.root.is_none()
        && args.state.is_none()
        && !args.include_descendant_count
        && !args.include_activity
        && !args.include_availability
}

pub(super) fn event_summary(connection: &Connection, id: &str) -> Option<ActiveThreadSummary> {
    active_images(connection, &[id.to_owned()]).ok()?.pop()
}

fn active_images(connection: &Connection, ids: &[String]) -> Result<Vec<ActiveThreadSummary>> {
    let raw = thread_summary::read_ids_tx(connection, ids).map_err(StorageError::into_api_error)?;
    let membership: Vec<_> = raw.iter().map(|row| row.active).collect();
    let mut items = complete_summaries(connection, raw)?;
    enrich_summaries(connection, &ThreadListArgs::default(), &mut items)?;
    Ok(items
        .into_iter()
        .zip(membership)
        .map(|(summary, active)| ActiveThreadSummary { summary, active })
        .collect())
}

/// Discover against the canonical saved summary, then hydrate the admitted
/// IDs in one bounded batch on the same serialized writer snapshot.
pub(super) fn active_baseline(
    connection: &Connection,
    budget: &crate::storage::WriterReadBudget,
) -> Result<Option<Vec<ActiveThreadSummary>>> {
    let limit = MAX_LIST_LIMIT as usize;
    let interval = crate::storage::PROGRESS_GRANULARITY;
    let ticks = (limit as u64 + 1).min(crate::storage::BACKGROUND_STEP_BUDGET / interval);
    let candidates = budget
        .query(ticks, || {
            thread_summary::active_ids(connection, i64::from(MAX_LIST_LIMIT) + 1)
        })
        .map_err(sql_error)?;
    let Some(ids) = candidates.filter(|rows| rows.len() <= limit) else {
        return Ok(None);
    };
    let items = active_images(connection, &ids)?;
    for row in &items {
        if serde_json::to_vec(row)
            .map_err(|err| error(ErrorCode::IoFailed, err.to_string()))?
            .len()
            > crate::control::change_clock::MAX_SUMMARY_BYTES
        {
            return Ok(None);
        }
    }
    Ok(Some(items))
}

pub(crate) fn thread_list(
    connection: &Connection,
    args: &ThreadListArgs,
) -> Result<ThreadListPage> {
    let read_sequence = 0;
    if let Some(parent) = &args.parent {
        let exists = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
                [parent],
                |row| row.get::<_, bool>(0),
            )
            .map_err(sql_error)?;
        if !exists {
            return Err(error(ErrorCode::ThreadNotFound, "parent Thread not found"));
        }
    }
    if args.count_only {
        let parent = args
            .parent
            .as_deref()
            .expect("validated count has a parent");
        let state = args.state.map(crate::protocol::thread_list_state_name);
        let state_filter = state.map_or_else(
            || "?2 IS NULL".into(),
            |state| thread_summary::candidate_state_filter(state, "?2"),
        );
        let archive = child_archive_filter(args.archived);
        let total = connection
            .prepare_cached(&format!(
                "SELECT count(*) FROM thread AS candidate INDEXED BY thread_child_page
                 WHERE candidate.parent_thread_id=?1 AND candidate.deleted_at IS NULL{archive}
                 AND {state_filter}"
            ))
            .and_then(|mut query| {
                query.query_row(params![parent, state], |row| row.get::<_, i64>(0))
            })
            .map_err(sql_error)?;
        return Ok(ThreadListPage {
            total: Some(total as u64),
            availability: None,
            items: Vec::new(),
            limit: args.page_limit(),
            filters: list_filters(args, false),
            next_cursor: None,
            read_sequence,
            change_cursor: None,
            root_count: None,
            root_count_exact: None,
        });
    }
    let root = args
        .root
        .as_ref()
        .map(|root| {
            super::thread_lineage::read_roots_tx(connection, std::slice::from_ref(root))
                .map_err(StorageError::into_api_error)?
                .into_iter()
                .next()
                .filter(|raw| super::thread_lineage::membership(raw).0)
                .ok_or_else(|| error(ErrorCode::TargetUnavailable, "Root Thread is unavailable"))
        })
        .transpose()?;
    let root_ids = root
        .as_ref()
        .map(|raw| super::thread_lineage::membership(raw).1);
    let root_count = root
        .as_ref()
        .zip(root_ids.as_ref())
        .map(|(raw, ids)| (ids.len() as u64, !raw.truncated()));
    if let Some(ids) = &args.thread_ids {
        let mut ids = ids
            .iter()
            .filter(|id| root_ids.as_ref().is_none_or(|members| members.contains(id)))
            .cloned()
            .collect::<Vec<_>>();
        if let Some(state) = args.state {
            let state = crate::protocol::thread_list_state_name(state);
            let group = matches!(state, "awaiting_you" | "active_work" | "other_work");
            let mut query = connection
                .prepare_cached(&thread_summary::state_sql(group))
                .map_err(sql_error)?;
            let mut matching = Vec::with_capacity(ids.len());
            for id in ids {
                let found = query
                    .query_row([&id], |row| row.get::<_, String>(0))
                    .optional()
                    .map_err(sql_error)?;
                if found.as_deref() == Some(state) {
                    matching.push(id);
                }
            }
            ids = matching;
        }
        let (raw, availability) =
            thread_summary::read_exact_ids_tx(connection, &ids, args.include_availability)
                .map_err(StorageError::into_api_error)?;
        let items = complete_summaries(connection, raw)?;
        let mut page = observation(
            connection,
            args,
            MAX_LIST_LIMIT,
            false,
            items,
            None,
            (read_sequence, root_count),
        )?;
        page.availability = availability;
        return Ok(page);
    }
    let order = effective_order(args);
    let filter = args.query.as_deref().unwrap_or("");
    let has_query = !title_text(filter).is_empty();
    // Normalize filters before binding them to the cursor.
    let tags = tags::normalize_all(&args.tags)?;
    // Same lexical rule as saved cwds (`normalize`): `/work/proj/` and `/work/./proj` find
    // `/work/proj`; a relative path has no base here and is refused, never silently empty.
    let cwd_normalized = match args.cwd.as_deref() {
        None => None,
        Some(raw) if Path::new(raw).is_absolute() => Some(
            normalize(Path::new(raw), Path::new("/"))?
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| error(ErrorCode::InvalidArgument, "cwd must be valid UTF-8"))?,
        ),
        Some(_) => {
            return Err(error(
                ErrorCode::InvalidArgument,
                "cwd filter must be an absolute path",
            ));
        }
    };
    let cwd = cwd_normalized.as_deref();
    let mut cursor_filter = list_cursor_filter(filter, &tags, cwd);
    if args.root.is_some() || args.include_activity || args.include_descendant_count {
        cursor_filter = hash(
            serde_json::to_vec(&(
                cursor_filter,
                &args.root,
                args.include_activity,
                args.include_descendant_count,
            ))
            .expect("serializable list filters"),
        );
    }
    if let Some(name) = &args.awaiting {
        cursor_filter =
            hash(serde_json::to_vec(&(cursor_filter, name)).expect("serializable awaiting filter"));
    }
    if let Some(parent) = &args.parent {
        cursor_filter = hash(
            serde_json::to_vec(&(cursor_filter, "parent", parent))
                .expect("serializable parent filter"),
        );
    }
    if args.roots {
        cursor_filter =
            hash(serde_json::to_vec(&(cursor_filter, "roots")).expect("serializable roots filter"));
    }
    let state = args.state.map(crate::protocol::thread_list_state_name);
    let scope = match (order, state) {
        (ThreadListOrder::Updated, Some(state)) => {
            format!("{}.state_scan.{state}", list_scope(args.archived))
        }
        (ThreadListOrder::Updated, None) => list_scope(args.archived).to_owned(),
        (ThreadListOrder::Created, Some(state)) => format!(
            "thread.list.created.{}.state_scan.{state}",
            args.archived.as_str()
        ),
        (ThreadListOrder::Created, None) if args.awaiting.is_some() => {
            format!("thread.list.created.awaiting.{}", args.archived.as_str())
        }
        (ThreadListOrder::Created, None) => {
            format!("thread.list.created.{}", args.archived.as_str())
        }
    };
    let cursor = args
        .cursor
        .as_deref()
        .map(|token| PageCursor::decode(token, &scope, &cursor_filter, 0, None))
        .transpose()?;
    let watermark: i64 = match (order, &cursor) {
        _ if state.is_some() => 0,
        (ThreadListOrder::Created, _) => 0,
        (ThreadListOrder::Updated, Some(cursor)) => i64::try_from(cursor.watermark)
            .map_err(|_| error(ErrorCode::CursorExpired, "invalid thread watermark"))?,
        (ThreadListOrder::Updated, None) => connection
            .query_row("SELECT COALESCE(MAX(rowid),0) FROM thread", [], |row| {
                row.get(0)
            })
            .map_err(sql_error)?,
    };
    let key = cursor.map(|cursor| cursor.last_sort_key);
    let position = key
        .as_deref()
        .map(serde_json::from_str::<(Option<String>, String)>)
        .transpose()
        .map_err(|_| error(ErrorCode::CursorExpired, "invalid thread list position"))?;
    if order == ThreadListOrder::Updated
        && position.as_ref().is_some_and(|(time, _)| time.is_none())
    {
        return Err(error(
            ErrorCode::CursorExpired,
            "invalid thread list position",
        ));
    }
    let (mut items, continuation) = scan_page(
        connection,
        args,
        position.as_ref(),
        order,
        ScanFilter {
            cwd,
            tags: &tags,
            state,
            has_query,
            watermark: (order == ThreadListOrder::Updated && state.is_none()).then_some(watermark),
            root_ids: root_ids.as_deref(),
        },
    )?;
    let next_cursor = continuation
        .map(|position| {
            PageCursor {
                version: 1,
                scope,
                filter: cursor_filter,
                last_sort_key: serde_json::to_string(&position).unwrap(),
                watermark: watermark as u64,
                revision: 0,
                encoding: None,
            }
            .encode()
        })
        .transpose()?;
    attach_tags(connection, &mut items)?;
    observation(
        connection,
        args,
        args.page_limit(),
        has_query,
        items,
        next_cursor,
        (read_sequence, root_count),
    )
}

fn child_archive_filter(mode: ArchivedFilter) -> &'static str {
    match mode {
        ArchivedFilter::Exclude => " AND (archived_at IS NOT NULL)=0",
        ArchivedFilter::Include => "",
        ArchivedFilter::Only => " AND (archived_at IS NOT NULL)=1",
    }
}

fn observation(
    connection: &Connection,
    args: &ThreadListArgs,
    limit: u32,
    has_query: bool,
    mut items: Vec<ThreadSummary>,
    next_cursor: Option<String>,
    (read_sequence, root_count): (u64, Option<(u64, bool)>),
) -> Result<ThreadListPage> {
    enrich_summaries(connection, args, &mut items)?;
    Ok(ThreadListPage {
        total: None,
        availability: None,
        items,
        limit,
        filters: list_filters(args, has_query),
        next_cursor,
        read_sequence,
        change_cursor: None,
        root_count: root_count.map(|(count, _)| count),
        root_count_exact: root_count.map(|(_, exact)| exact),
    })
}

fn enrich_summaries(
    connection: &Connection,
    args: &ThreadListArgs,
    items: &mut [ThreadSummary],
) -> Result<()> {
    let archive = child_archive_filter(args.archived);
    let mut has_children = connection
        .prepare_cached(&format!(
            "SELECT EXISTS(SELECT 1 FROM thread INDEXED BY thread_child_page
         WHERE parent_thread_id=?1 AND deleted_at IS NULL{archive})"
        ))
        .map_err(sql_error)?;
    for item in items {
        item.has_children = has_children
            .query_row([&item.thread_id], |row| row.get(0))
            .map_err(sql_error)?;
        if args.include_descendant_count {
            let lineage = super::thread_lineage::read_roots_tx(
                connection,
                std::slice::from_ref(&item.thread_id),
            )
            .map_err(StorageError::into_api_error)?;
            if let Some(root) = lineage.first() {
                item.descendants = Some(super::thread_lineage::counts(root));
            }
        }
        if args.include_activity {
            item.activity_detail = super::thread_activity::read(connection, &item.thread_id)
                .map_err(StorageError::into_api_error)?;
            item.latest_completion = connection.query_row(
                "SELECT id,ended_at FROM run WHERE thread_id=?1 AND state='completed' AND ended_at IS NOT NULL ORDER BY created_at DESC,id DESC LIMIT 1",
                [&item.thread_id], |row| Ok(ThreadCompletion {run_id: row.get(0)?, ended_at: row.get(1)?}),
            ).optional().map_err(sql_error)?;
        }
    }
    Ok(())
}

fn list_filters(args: &ThreadListArgs, has_query: bool) -> ThreadListFilters {
    let discovery = args.thread_ids.is_none();
    ThreadListFilters {
        roots: args.roots,
        root: args.root.clone(),
        include_activity: args.include_activity,
        include_descendant_count: args.include_descendant_count,
        order: discovery.then(|| effective_order(args)),
        archived: discovery.then_some(args.archived),
        state: args.state,
        thread_ids: args.thread_ids.clone(),
        tags_omitted: !args.tags.is_empty(),
        awaiting_omitted: args.awaiting.is_some(),
        cwd_omitted: args.cwd.is_some(),
        query_omitted: has_query,
    }
}

fn effective_order(args: &ThreadListArgs) -> ThreadListOrder {
    if args.awaiting.is_some() {
        ThreadListOrder::Created
    } else {
        args.page_order()
    }
}

type ListPosition = (Option<String>, String);

struct ScanFilter<'a> {
    cwd: Option<&'a str>,
    tags: &'a [String],
    state: Option<&'a str>,
    has_query: bool,
    watermark: Option<i64>,
    root_ids: Option<&'a [String]>,
}

fn scan_page(
    connection: &Connection,
    args: &ThreadListArgs,
    position: Option<&ListPosition>,
    order: ThreadListOrder,
    filter: ScanFilter<'_>,
) -> Result<(Vec<ThreadSummary>, Option<ListPosition>)> {
    let root_json = filter
        .root_ids
        .map(|ids| serde_json::to_string(ids).expect("serializable Thread identities"));
    // Created order has already applied the indexed filters in SQL. Display-title
    // search and the roots test skip rows after the read, so they examine the
    // bounded candidate window instead of a page's worth.
    let limit = if order == ThreadListOrder::Created && !filter.has_query && !args.roots {
        args.page_limit()
    } else {
        MAX_LIST_LIMIT
    };
    let candidate_limit = i64::from(limit) + 1;
    let last_time = position.and_then(|(time, _)| time.as_deref()).unwrap_or("");
    let last_id = position.map_or("", |(_, id)| id.as_str());
    let tags_json = serde_json::to_string(filter.tags).expect("serializable tags");
    let mut binds: Vec<&dyn rusqlite::ToSql>;
    let sql = match order {
        ThreadListOrder::Updated => {
            binds = vec![&candidate_limit];
            if position.is_some() {
                binds.extend([&last_time as &dyn rusqlite::ToSql, &last_id]);
            }
            binds.extend(filter.cwd.iter().map(|cwd| cwd as &dyn rusqlite::ToSql));
            binds.extend(root_json.iter().map(|ids| ids as &dyn rusqlite::ToSql));
            thread_summary::updated_candidate_sql(
                args.archived,
                position.is_some(),
                filter.cwd.is_some(),
                root_json.is_some(),
                args.roots,
            )
        }
        ThreadListOrder::Created => {
            binds = vec![
                &last_time,
                &last_id,
                &candidate_limit,
                &filter.cwd,
                &root_json,
                &tags_json,
                &filter.state,
            ];
            if let Some(name) = &args.awaiting {
                binds.push(name);
            }
            binds.extend(
                args.parent
                    .iter()
                    .map(|parent| parent as &dyn rusqlite::ToSql),
            );
            thread_summary::created_page_sql(
                args.archived,
                position.map(|(time, _)| time),
                filter.state,
                args.awaiting.is_some(),
                args.parent.is_some(),
                args.roots,
            )
        }
    };
    let mut statement = connection.prepare_cached(&sql).map_err(sql_error)?;
    let mut rows = statement.query(binds.as_slice()).map_err(sql_error)?;
    let mut updated_probes = (order == ThreadListOrder::Updated)
        .then(|| {
            Ok::<_, rusqlite::Error>((
                connection.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM thread_tag WHERE thread_id=?1 AND tag=?2)",
                )?,
                connection.prepare_cached(&thread_summary::state_sql(matches!(
                    filter.state,
                    Some("awaiting_you" | "active_work" | "other_work")
                )))?,
            ))
        })
        .transpose()
        .map_err(sql_error)?;
    let mut awaiting_probe = args
        .awaiting
        .as_ref()
        .map(|_| {
            connection.prepare_cached(
                "SELECT count(*), min(created_at) FROM (
            SELECT created_at FROM receipt INDEXED BY receipt_named_reply_pending
            WHERE target_thread_id=?1 AND json_extract(result_json,'$.reply.state')='pending'
            AND json_extract(result_json,'$.ask_name')=?2 ORDER BY created_at LIMIT ?3
        )",
            )
        })
        .transpose()
        .map_err(sql_error)?;
    let mut accepted = Vec::new();
    let mut titles = std::collections::HashMap::new();
    let mut last_examined = None;
    let mut continuation = None;
    'candidates: for scanned in 0..=limit {
        let Some(row) = rows.next().map_err(sql_error)? else {
            break;
        };
        if scanned == limit || accepted.len() == args.page_limit() as usize {
            continuation = last_examined;
            break;
        }
        let id: String = row.get(0).map_err(sql_error)?;
        let time: Option<String> = row.get(1).map_err(sql_error)?;
        last_examined = Some((time, id.clone()));
        let rowid: i64 = row.get(4).map_err(sql_error)?;
        if filter.watermark.is_some_and(|watermark| rowid > watermark) {
            continue;
        }
        if args.roots && !row.get::<_, bool>(5).map_err(sql_error)? {
            continue;
        }
        if let Some((tag_probe, state_probe)) = &mut updated_probes {
            for tag in filter.tags {
                if !tag_probe
                    .query_row(params![id, tag], |r| r.get::<_, bool>(0))
                    .map_err(sql_error)?
                {
                    continue 'candidates;
                }
            }
            if let Some(state) = filter.state {
                let actual: String = state_probe
                    .query_row([&id], |r| r.get(0))
                    .map_err(sql_error)?;
                if actual != state {
                    continue;
                }
            }
        }
        if filter.has_query {
            let cwd: String = row.get(3).map_err(sql_error)?;
            let stored: String = row.get(2).map_err(sql_error)?;
            let title = thread_display_title(connection, &id, &stored)?;
            if !matches_filter(&id, &title, &cwd, args.query.as_deref().unwrap_or_default()) {
                continue;
            }
            titles.insert(id.clone(), title);
        }
        accepted.push(id);
    }

    // Heavy summary, observations and excerpt reads run only for admitted IDs.
    let mut by_id: std::collections::HashMap<_, _> =
        thread_summary::read_ids_tx(connection, &accepted)
            .map_err(StorageError::into_api_error)?
            .into_iter()
            .map(|raw| (raw.thread_id.clone(), raw))
            .collect();
    let mut items = Vec::with_capacity(accepted.len());
    for id in accepted {
        let raw = by_id.remove(&id).ok_or_else(|| {
            error(
                ErrorCode::InvalidState,
                "Thread disappeared during list read",
            )
        })?;
        let title = match titles.remove(&id) {
            Some(title) => title,
            None => thread_display_title(connection, &id, &raw.stored_title)?,
        };
        let mut item = complete_summary(connection, raw, title)?;
        if let Some((probe, name)) = awaiting_probe.as_mut().zip(args.awaiting.as_ref()) {
            let (count, oldest): (i64, Option<String>) = probe
                .query_row(
                    params![
                        id,
                        name,
                        (crate::protocol::MAX_HUMAN_REPLY_SUMMARY_DUTIES + 1) as i64
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(sql_error)?;
            let count = count as u64;
            item.awaiting_named_count = count;
            item.awaiting_named_count_exact = thread_summary::reply_count_exact(count);
            item.awaiting_named_oldest_at = oldest.filter(|_| item.awaiting_named_count_exact);
        }
        items.push(item);
    }
    Ok((items, continuation))
}

const EXCERPT_NODES: usize = 32;

fn thread_excerpt(connection: &Connection, thread: &str) -> Result<(String, bool)> {
    let mut suffix = connection
        .prepare_cached(
            "SELECT node_id FROM thread_path WHERE thread_id=?1 ORDER BY ordinal DESC LIMIT ?2",
        )
        .map_err(sql_error)?;
    let mut prose = connection.prepare_cached(
        "SELECT payload_json FROM node WHERE id=?1 AND kind IN ('user','user_message','message','assistant','assistant_response')"
    ).map_err(sql_error)?;
    let mut rows = suffix
        .query(params![thread, EXCERPT_NODES as i64 + 1])
        .map_err(sql_error)?;
    for _ in 0..EXCERPT_NODES {
        let Some(row) = rows.next().map_err(sql_error)? else {
            return Ok((String::new(), true));
        };
        let id: String = row.get(0).map_err(sql_error)?;
        let body: Option<String> = prose
            .query_row([id], |r| r.get(0))
            .optional()
            .map_err(sql_error)?
            .flatten();
        let Some(payload) =
            body.and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        else {
            continue;
        };
        let excerpt = crate::history::conversation_excerpt(&payload, 512);
        if !excerpt.trim().is_empty() {
            return Ok((excerpt, true));
        }
    }
    Ok((String::new(), rows.next().map_err(sql_error)?.is_none()))
}

fn complete_summary(
    connection: &Connection,
    raw: thread_summary::RawSummary,
    title: String,
) -> Result<ThreadSummary> {
    let (excerpt, excerpt_complete) = thread_excerpt(connection, &raw.thread_id)?;
    let mut summary = thread_summary::prepare(raw, title, excerpt);
    summary.excerpt_complete = excerpt_complete;
    summary.last_end_message =
        crate::thread_observation::last_end_message(connection, &summary.thread_id)?;
    summary.last_input = crate::thread_observation::last_input(connection, &summary.thread_id)?;
    Ok(summary)
}

fn attach_tags(connection: &Connection, items: &mut [ThreadSummary]) -> Result<()> {
    let ids: Vec<_> = items.iter().map(|item| item.thread_id.clone()).collect();
    let mut tagged = tags::for_threads(connection, &ids)?;
    for item in items {
        item.tags = tagged.remove(&item.thread_id).unwrap_or_default();
    }
    Ok(())
}

fn complete_summaries(
    connection: &Connection,
    raw: Vec<thread_summary::RawSummary>,
) -> Result<Vec<ThreadSummary>> {
    let mut items = Vec::with_capacity(raw.len());
    for raw in raw {
        let (title, fallback) =
            thread_title_projection(connection, &raw.thread_id, &raw.stored_title)?;
        let mut item = complete_summary(connection, raw, title)?;
        item.title_fallback = fallback;
        items.push(item);
    }
    attach_tags(connection, &mut items)?;
    Ok(items)
}

/// The cursor's filter: the text query alone when nothing else narrows the list,
/// otherwise the query plus a digest of the sorted tags and the cwd.
fn list_cursor_filter(query: &str, tags: &[String], cwd: Option<&str>) -> String {
    if tags.is_empty() && cwd.is_none() {
        return query.to_owned();
    }
    let mut sorted = tags.to_vec();
    sorted.sort();
    format!(
        "{query}\u{0}{}",
        hash(json!({"tags": sorted, "cwd": cwd}).to_string().as_bytes())
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_thread_list_returns_existing_summaries_without_paging() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at,archived_at,deleted_at) VALUES
            ('wanted','Wanted','/','','p','m','1','2',NULL),
            ('other','Other','/','','p','m','3',NULL,NULL),
            ('deleted','Deleted','/','','p','m','1',NULL,'2');
            INSERT INTO thread_tag(thread_id,tag) VALUES('wanted','saved');").unwrap();
        let ordinary = thread_list(
            &db,
            &ThreadListArgs {
                archived: ArchivedFilter::Include,
                ..Default::default()
            },
        )
        .unwrap();
        let expected = ordinary
            .items
            .iter()
            .find(|item| item.thread_id == "wanted")
            .unwrap();
        let mut ids = vec!["wanted".into(), "deleted".into()];
        ids.extend((2..crate::protocol::MAX_LIST_LIMIT).map(|i| format!("missing-{i}")));
        let exact = thread_list(
            &db,
            &ThreadListArgs {
                thread_ids: Some(ids),
                limit: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(exact.next_cursor.is_none());
        assert_eq!(
            serde_json::to_value(exact.items).unwrap(),
            json!([expected])
        );
        let empty = thread_list(
            &db,
            &ThreadListArgs {
                thread_ids: Some(Vec::new()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(empty.items.is_empty() && empty.next_cursor.is_none());
    }

    #[test]
    fn search_misses_do_not_read_summary_columns_and_continue_to_a_match() {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<450)
            INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)
            SELECT printf('t%06d',i),CASE WHEN i=250 THEN 'An exact Needle' ELSE 'Other' END,'/','','p','m','2026-11-24T00:00:00Z' FROM n;").unwrap();
        db.authorizer(Some(|context: AuthContext<'_>| match context.action {
            AuthAction::Read {
                table_name: "receipt" | "node",
                ..
            } => Authorization::Deny,
            _ => Authorization::Allow,
        }))
        .unwrap();
        let args = ThreadListArgs {
            query: Some("EXACT needle".into()),
            limit: Some(1),
            ..Default::default()
        };
        let first = thread_list(&db, &args).unwrap();
        assert!(first.items.is_empty());
        let cursor = first
            .next_cursor
            .expect("more may exist after an empty page");
        db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)
            .unwrap();
        let next = thread_list(
            &db,
            &ThreadListArgs {
                cursor: Some(cursor),
                ..args
            },
        )
        .unwrap();
        assert_eq!(next.items[0].thread_id, "t000250");
    }

    #[test]
    fn tag_pages_and_deep_cwd_pages_do_not_walk_unrelated_candidates() {
        let root = tempfile::tempdir().unwrap();
        let fixture_cwd = |name| {
            normalize(&root.path().join(name), root.path())
                .unwrap()
                .into_os_string()
                .into_string()
                .unwrap()
        };
        let work = fixture_cwd("work");
        let archive = fixture_cwd("archive");
        let measure = |growth| {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch(&format!("
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<=500+{growth})
                INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at,archived_at)
                  SELECT printf('t%06d',i),'Title','','','p','m','2026-11-24T00:00:00Z',NULL FROM n;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{growth})
                INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at,archived_at)
                  SELECT printf('z%06d',i),'Archive','','','p','m','2026-11-24T00:00:00Z','archived' FROM n;
                INSERT INTO thread_tag(thread_id,tag) SELECT id,'common' FROM thread;
                INSERT INTO thread_tag(thread_id,tag) VALUES('t000200','rare');")).unwrap();
            db.execute("UPDATE thread SET cwd=?1", [&work]).unwrap();
            let tag_args = ThreadListArgs {
                tags: vec!["common".into(), "rare".into()],
                order: Some(ThreadListOrder::Updated),
                ..Default::default()
            };
            let tag_page = thread_list(&db, &tag_args).unwrap();
            assert!(tag_page.items.is_empty() && tag_page.next_cursor.is_some());
            // Continue at the same timestamp and ID, with thousands of rows above it.
            let args = ThreadListArgs {
                cwd: Some(work.clone()),
                limit: Some(1),
                order: Some(ThreadListOrder::Updated),
                ..Default::default()
            };
            let cursor = PageCursor {
                version: 1,
                scope: list_scope(args.archived).into(),
                filter: list_cursor_filter("", &[], Some(&work)),
                last_sort_key: serde_json::to_string(&(Some("2026-11-24T00:00:00Z"), "t000201"))
                    .unwrap(),
                watermark: 100_000,
                revision: 0,
                encoding: None,
            }
            .encode()
            .unwrap();
            let page = thread_list(
                &db,
                &ThreadListArgs {
                    cursor: Some(cursor),
                    ..args
                },
            )
            .unwrap();
            assert_eq!(page.items[0].thread_id, "t000200");
            // No preceding archive scan even when there are only archived candidates in the cwd.
            db.execute(
                "UPDATE thread SET cwd=?1 WHERE archived_at IS NOT NULL",
                [&archive],
            )
            .unwrap();
            let page = thread_list(
                &db,
                &ThreadListArgs {
                    cwd: Some(archive.clone()),
                    order: Some(ThreadListOrder::Updated),
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(page.items.is_empty() && page.next_cursor.is_none());
        };
        measure(20);
        measure(5000);
    }

    #[test]
    fn excerpt_distinguishes_exhausted_history_from_an_unread_prefix() {
        let measure = |count| {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch(&format!("
                CREATE TEMP TABLE fixture AS WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{count}) SELECT i,printf('n%06d',i) id FROM n;
                INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','Title','/','','p','m','now');
                INSERT INTO node(id,kind,created_at,payload_json) SELECT id,'tool_result','now','{{}}' FROM fixture;
                INSERT INTO thread_path(thread_id,ordinal,node_id) SELECT 't',i,id FROM fixture;")).unwrap();
            let (excerpt, complete) = thread_excerpt(&db, "t").unwrap();
            assert!(excerpt.is_empty());
            assert_eq!(complete, count <= EXCERPT_NODES);
            let page = thread_list(
                &db,
                &ThreadListArgs {
                    thread_ids: Some(vec!["t".into()]),
                    ..Default::default()
                },
            )
            .unwrap();
            let row = serde_json::to_value(&page.items[0]).unwrap();
            if complete {
                assert!(row.get("excerpt_complete").is_none());
            } else {
                assert_eq!(row["excerpt_complete"], false);
            }
        };
        measure(EXCERPT_NODES);
        measure(EXCERPT_NODES + 1);
        measure(5000);
    }

    #[test]
    fn sparse_state_page_continues_without_scanning_all_threads() {
        let measure = |num_threads| {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch(&format!("
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{num_threads})
                INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT printf('t%06d',i),'Title','/','','p','m','2026-11-24T00:00:00Z' FROM n;
                INSERT INTO run(id,thread_id,state,created_at)
                SELECT 'r'||id,id,'failed',updated_at FROM thread WHERE id=printf('t%06d',{num_threads}-200);
            ")).unwrap();
            let args = ThreadListArgs {
                state: Some(crate::protocol::ThreadListState::Failed),
                order: Some(ThreadListOrder::Updated),
                archived: ArchivedFilter::Include,
                limit: Some(1),
                ..Default::default()
            };
            let first = thread_list(&db, &args).unwrap();
            assert!(first.items.is_empty());
            let cursor = first.next_cursor.expect("unexamined candidates remain");
            let second = thread_list(
                &db,
                &ThreadListArgs {
                    cursor: Some(cursor),
                    ..args
                },
            )
            .unwrap();
            assert_eq!(
                second.items[0].thread_id,
                format!("t{:06}", num_threads - 200)
            );
            let sql = thread_summary::updated_candidate_sql(
                ArchivedFilter::Include,
                true,
                false,
                false,
                false,
            );
            let mut statement = db.prepare(&sql).unwrap();
            let rows = statement
                .query_map(
                    params![
                        201,
                        "2026-11-24T00:00:00Z",
                        format!("t{:06}", num_threads - 199)
                    ],
                    |_| Ok(()),
                )
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(rows.len(), 201);
        };
        measure(450);
        measure(8000);
    }
}
