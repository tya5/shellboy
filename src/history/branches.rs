//! `thread branches` (#237): the branch tree of a Thread, read from existing facts.
//!
//! Branches are Threads. A branch is a child Thread made by fork, `/edit` or
//! `thread rewind` that shares a path prefix with its parent. The family is
//! walked through `thread.parent_thread_id`; a child's divergence point (the
//! last node its selected path still shares with its parent's) is the
//! writer-maintained `thread_divergence` row ([`super::divergence`]), which the
//! listing reads. Page marks read the settled divergences in the requested ordinal range.
//!
//! Bounds (all documented in the CLI reference):
//! - ancestors followed upward: [`ANCESTOR_LIMIT`];
//! - Threads in one family: [`FAMILY_LIMIT`] (the ancestor chain always stays);
//! - items per page: 1..=200 (default 50);
//! - last-request search: [`SCAN_ROWS`] path rows back from the tip;
//!
//! The writer's bisection assumes the paths agree up to the divergence and disagree after it.
//! A wrong point is possible only when a stretch of disagreement is followed by
//! ordinals that agree again, which needs a replacement that keeps later ordinals
//! in place (for example both paths separately compacted the same range into
//! stretches of equal length). A one-sided compaction shifts later ordinals, so
//! they stay different.
use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use super::sql_error;
use crate::protocol::{
    ApiError, BranchMarkRange, ErrorCode, MAX_LIST_LIMIT, PageCursor, RecordPage,
    ThreadBranchesArgs, ThreadScopeFilter,
};

/// Ancestors followed upward from the requested Thread.
pub const ANCESTOR_LIMIT: usize = 32;
/// Threads listed in one family (ancestor chain first, then breadth first).
pub const FAMILY_LIMIT: usize = 256;
/// Characters kept in a request excerpt.
pub const EXCERPT_CHARS: usize = 160;
/// Path rows searched back from a tip for its last request.
pub const SCAN_ROWS: i64 = 256;
/// Request payloads larger than this are not parsed for an excerpt.
const PAYLOAD_BYTES: i64 = 65_536;
const SCOPE: &str = "thread.branches";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Excerpt {
    pub node_id: String,
    /// None when the payload is collected, malformed or over the parse bound.
    pub text: Option<String>,
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Divergence {
    pub parent_selection_revision: u64,
    pub node_id: String,
    /// Position of the last shared node in both selected paths.
    pub ordinal: i64,
    pub request: Option<Excerpt>,
    /// The parent has nodes after the divergence point.
    pub parent_continues: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Tip {
    pub node_id: String,
    pub at: String,
    pub last_request: Option<Excerpt>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Size {
    pub path_nodes: i64,
    /// Nodes after the divergence point; absent for a family root.
    pub nodes_after_divergence: Option<i64>,
    /// Payload bytes are not summed: that is unbounded for long Threads.
    pub bytes: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct BranchItem {
    pub selection_revision: u64,
    pub thread_id: String,
    pub title: Option<String>,
    pub parent_thread_id: Option<String>,
    /// Persisted creation path; unknown for roots and pre-migration branches.
    pub branch_kind: &'static str,
    pub depth: u32,
    /// `current` (the requested Thread), `ancestor`, or `branch`.
    pub state: &'static str,
    pub running: bool,
    /// The Thread holds a pruned replacement: those originals are gone.
    pub pruned_originals: bool,
    pub divergence: Option<Divergence>,
    /// Why a child has no divergence point.
    pub divergence_unknown: Option<&'static str>,
    pub tip: Option<Tip>,
    pub size: Size,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct BranchListResult {
    #[serde(flatten)]
    page: RecordPage<BranchItem, ThreadScopeFilter>,
    thread_id: String,
    root_thread_id: String,
    family_threads: usize,
    family_truncated: bool,
    ancestors_truncated: bool,
    root_parent_unavailable: bool,
    limits: Value,
}

struct Member {
    id: String,
    title: String,
    parent: Option<(String, u64)>,
    selection_revision: u64,
    branch_kind: Option<String>,
    depth: u32,
}
struct Family {
    root_parent_unavailable: bool,
    chain: Vec<String>,
    members: Vec<Member>,
    ancestors_truncated: bool,
    family_truncated: bool,
}

fn not_found() -> ApiError {
    ApiError::new(ErrorCode::ThreadNotFound, "Thread not found")
}
type LiveThread = (String, Option<String>, Option<String>, u64);

fn live_thread(db: &Connection, id: &str) -> Result<Option<LiveThread>, ApiError> {
    db.prepare_cached(
        "SELECT title,parent_thread_id,branch_kind,selection_revision FROM thread WHERE id=?1 AND deleted_at IS NULL",
    )
    .map_err(sql_error)?
    .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? as u64)))
    .optional()
    .map_err(sql_error)
}
type ChildThread = (String, String, Option<String>, u64);

fn children(db: &Connection, parent: &str, limit: usize) -> Result<Vec<ChildThread>, ApiError> {
    db.prepare_cached("SELECT id,title,branch_kind,selection_revision FROM thread WHERE parent_thread_id=?1 AND deleted_at IS NULL ORDER BY id LIMIT ?2")
        .map_err(sql_error)?
        .query_map(params![parent, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? as u64)))
        .map_err(sql_error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql_error)
}

fn family(db: &Connection, thread: &str) -> Result<Family, ApiError> {
    let (title, mut parent, branch_kind, revision) =
        live_thread(db, thread)?.ok_or_else(not_found)?;
    // Upward: stop at a missing or deleted parent (the Thread then roots its own family).
    let mut upward = vec![(thread.to_owned(), title, branch_kind, revision)];
    let mut seen: HashSet<String> = HashSet::from([thread.to_owned()]);
    let mut ancestors_truncated = false;
    let mut root_parent_unavailable = false;
    while let Some(parent_id) = parent.take() {
        if upward.len() > ANCESTOR_LIMIT {
            ancestors_truncated = true;
            break;
        }
        match live_thread(db, &parent_id)? {
            Some((title, next, kind, revision)) if seen.insert(parent_id.clone()) => {
                upward.push((parent_id, title, kind, revision));
                parent = next;
            }
            _ => root_parent_unavailable = true,
        }
    }
    upward.reverse();
    let chain: Vec<String> = upward.iter().map(|(id, ..)| id.clone()).collect();
    let mut members: Vec<Member> = upward
        .iter()
        .enumerate()
        .map(|(depth, (id, title, branch_kind, revision))| Member {
            parent: depth
                .checked_sub(1)
                .map(|i| (chain[i].clone(), upward[i].3)),
            id: id.clone(),
            title: title.clone(),
            branch_kind: branch_kind.clone(),
            selection_revision: *revision,
            depth: depth as u32,
        })
        .collect();
    let mut included: HashSet<String> = chain.iter().cloned().collect();
    let mut family_truncated = false;
    let mut cursor = 0;
    // Breadth first from the chain; a child of a chain member keeps its parent's depth + 1.
    while cursor < members.len() {
        let member = &members[cursor];
        let (id, depth, parent_revision) =
            (member.id.clone(), member.depth, member.selection_revision);
        cursor += 1;
        let room = FAMILY_LIMIT.saturating_sub(members.len());
        let found = children(db, &id, room + 1)?;
        for (index, (child, title, branch_kind, revision)) in found.into_iter().enumerate() {
            if included.contains(&child) {
                continue;
            }
            if index >= room {
                family_truncated = true;
                break;
            }
            included.insert(child.clone());
            members.push(Member {
                id: child,
                title,
                parent: Some((id.clone(), parent_revision)),
                selection_revision: revision,
                branch_kind,
                depth: depth + 1,
            });
        }
    }
    Ok(Family {
        root_parent_unavailable,
        chain,
        members,
        ancestors_truncated,
        family_truncated,
    })
}

fn path_len(db: &Connection, thread: &str) -> Result<i64, ApiError> {
    super::divergence::path_len(db, thread).map_err(sql_error)
}
fn node_at(db: &Connection, thread: &str, ordinal: i64) -> Result<Option<String>, ApiError> {
    super::divergence::node_at(db, thread, ordinal).map_err(sql_error)
}
fn excerpt_of(node_id: String, payload: Option<String>) -> Excerpt {
    let text = payload
        .and_then(|body| serde_json::from_str::<Value>(&body).ok())
        .map(|payload| super::conversation_excerpt(&payload, EXCERPT_CHARS + 1))
        .map(|text| crate::plain_text::sanitize_plain(&text, 0).0)
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
    let truncated = text
        .as_ref()
        .is_some_and(|t| t.chars().count() > EXCERPT_CHARS);
    Excerpt {
        node_id,
        text: text.map(|t| t.chars().take(EXCERPT_CHARS).collect()),
        truncated,
    }
}
// The scan probes only the user-request key, never a node row: a row holds its
// payload inline, so reading kind from it costs a page read per (large) row.
const LAST_REQUEST: &str = "SELECT p.node_id FROM thread_path p WHERE p.thread_id=?1 AND p.ordinal<=?2 AND p.ordinal>?3 AND EXISTS(SELECT 1 FROM node n INDEXED BY node_user_request WHERE n.id=p.node_id AND n.kind='user') ORDER BY p.ordinal DESC LIMIT 1";
// Only the one found request row is read.
const REQUEST_PAYLOAD: &str =
    "SELECT CASE WHEN payload_bytes<=?2 THEN payload_json END FROM node WHERE id=?1";
// The link owner answers by Thread: one seek into its pruned links.
const PRUNED: &str = "SELECT EXISTS(SELECT 1 FROM thread_replacement INDEXED BY thread_replacement_pruned WHERE thread_id=?1 AND pruned=1)";

/// The last user request at or before `upto`, searched `SCAN_ROWS` rows back.
fn last_request(db: &Connection, thread: &str, upto: i64) -> Result<Option<Excerpt>, ApiError> {
    let id: Option<String> = db
        .prepare_cached(LAST_REQUEST)
        .map_err(sql_error)?
        .query_row(params![thread, upto, upto - SCAN_ROWS], |r| r.get(0))
        .optional()
        .map_err(sql_error)?;
    let Some(id) = id else {
        return Ok(None);
    };
    let payload: Option<String> = db
        .prepare_cached(REQUEST_PAYLOAD)
        .map_err(sql_error)?
        .query_row(params![id, PAYLOAD_BYTES], |r| r.get(0))
        .map_err(sql_error)?;
    Ok(Some(excerpt_of(id, payload)))
}
fn exists(db: &Connection, sql: &str, thread: &str) -> Result<bool, ApiError> {
    db.prepare_cached(sql)
        .map_err(sql_error)?
        .query_row([thread], |r| r.get(0))
        .map_err(sql_error)
}

/// Where a child leaves its parent: lookups only, no payload is read.
struct Point {
    parent_selection_revision: u64,
    node_id: String,
    ordinal: i64,
    parent_continues: bool,
}
type Located = (Option<Point>, Option<&'static str>);
/// The divergence is the writer-maintained relation row (`super::divergence`).
fn locate(db: &Connection, member: &Member) -> Result<Located, ApiError> {
    let Some((parent, parent_selection_revision)) = &member.parent else {
        return Ok((None, None));
    };
    let row: Option<(String, i64)> = db
        .prepare_cached(
            "SELECT node_id,ordinal FROM thread_divergence WHERE thread_id=?1 AND parent_thread_id=?2",
        )
        .map_err(sql_error)?
        .query_row(params![member.id, parent], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(sql_error)?;
    let Some((node_id, ordinal)) = row else {
        return Ok((None, Some("no_shared_prefix")));
    };
    Ok((
        Some(Point {
            parent_selection_revision: *parent_selection_revision,
            node_id,
            ordinal,
            parent_continues: path_len(db, parent)? > ordinal + 1,
        }),
        None,
    ))
}

fn item(
    db: &Connection,
    member: &Member,
    requested: &str,
    chain: &[String],
) -> Result<BranchItem, ApiError> {
    let length = path_len(db, &member.id)?;
    let tip = if length > 0 {
        let tip_node = node_at(db, &member.id, length - 1)?;
        match tip_node {
            Some(node_id) => {
                let at: String = db
                    .prepare_cached("SELECT created_at FROM node WHERE id=?1")
                    .map_err(sql_error)?
                    .query_row([&node_id], |r| r.get(0))
                    .map_err(sql_error)?;
                Some(Tip {
                    last_request: last_request(db, &member.id, length - 1)?,
                    node_id,
                    at,
                })
            }
            None => None,
        }
    } else {
        None
    };
    let (point, unknown) = locate(db, member)?;
    let divergence = match point {
        Some(point) => Some(Divergence {
            parent_selection_revision: point.parent_selection_revision,
            request: last_request(db, &member.id, point.ordinal)?,
            node_id: point.node_id,
            ordinal: point.ordinal,
            parent_continues: point.parent_continues,
        }),
        None => None,
    };
    Ok(BranchItem {
        selection_revision: member.selection_revision,
        thread_id: member.id.clone(),
        title: (!member.title.trim().is_empty()).then(|| member.title.clone()),
        parent_thread_id: member.parent.as_ref().map(|(id, _)| id.clone()),
        branch_kind: match member.branch_kind.as_deref() {
            Some("fork") => "fork",
            Some("rewind") => "rewind",
            _ => "unknown",
        },
        depth: member.depth,
        state: if member.id == requested {
            "current"
        } else if chain.contains(&member.id) {
            "ancestor"
        } else {
            "branch"
        },
        running: exists(
            db,
            "SELECT EXISTS(SELECT 1 FROM run WHERE thread_id=?1 AND state IN ('live','stopping'))",
            &member.id,
        )?,
        pruned_originals: exists(db, PRUNED, &member.id)?,
        size: Size {
            path_nodes: length,
            nodes_after_divergence: divergence.as_ref().map(|d| length - d.ordinal - 1),
            bytes: None,
        },
        divergence,
        divergence_unknown: unknown,
        tip,
    })
}

/// Identity of the listed tree: the ordered (Thread, parent) pairs and the
/// truncation flags. A cursor is valid exactly while this is unchanged, so
/// appends in any Thread (which bump `root_revision`) do not expire it.
fn fingerprint(family: &Family) -> u64 {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for member in &family.members {
        hasher.update(member.id.as_bytes());
        hasher.update([0]);
        hasher.update(
            member
                .parent
                .as_ref()
                .map_or("", |(id, _)| id.as_str())
                .as_bytes(),
        );
        hasher.update([1]);
    }
    hasher.update([
        family.family_truncated as u8,
        family.ancestors_truncated as u8,
    ]);
    let digest = hasher.finalize();
    u64::from_le_bytes(digest[..8].try_into().expect("8 bytes"))
}

/// `thread branches`: one page of the family tree plus its bounds.
pub fn branches(
    db: &Transaction<'_>,
    requested: &str,
    args: &ThreadBranchesArgs,
    operation: &str,
) -> Result<Value, ApiError> {
    if args.limit == 0 || args.limit > MAX_LIST_LIMIT {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "branch limit must be in 1..=200",
        ));
    }
    if let (Some(range), Some(revision)) = (&args.range, args.revision) {
        return page_marks(db, requested, revision, range, operation);
    }
    let family = family(db, requested)?;
    let revision = fingerprint(&family);
    let filter = serde_json::to_string(&(requested, "branches")).map_err(|_| expired())?;
    let offset = match &args.cursor {
        Some(token) => {
            let cursor = PageCursor::decode(token, SCOPE, &filter, revision, None)?;
            cursor
                .last_sort_key
                .parse::<usize>()
                .map_err(|_| expired())?
        }
        None => 0,
    };
    if offset > family.members.len() {
        return Err(expired());
    }
    let end = (offset + args.limit as usize).min(family.members.len());
    let items = family.members[offset..end]
        .iter()
        .map(|member| item(db, member, requested, &family.chain))
        .collect::<Result<Vec<_>, _>>()?;
    let next_cursor = if end < family.members.len() {
        Some(
            PageCursor {
                version: 1,
                scope: SCOPE.into(),
                filter,
                last_sort_key: end.to_string(),
                watermark: 0,
                revision,
                encoding: None,
            }
            .encode()?,
        )
    } else {
        None
    };
    let page = RecordPage::new(
        args.limit,
        ThreadScopeFilter {
            thread_id: requested.into(),
        },
        items,
        next_cursor,
    );
    serde_json::to_value(BranchListResult {
        page,
        thread_id: requested.into(),
        root_thread_id: family.chain[0].clone(),
        family_threads: family.members.len(),
        family_truncated: family.family_truncated,
        ancestors_truncated: family.ancestors_truncated,
        root_parent_unavailable: family.root_parent_unavailable,
        limits: serde_json::json!({
            "family_threads": FAMILY_LIMIT,
            "ancestors": ANCESTOR_LIMIT,
            "request_scan_rows": SCAN_ROWS,
            "excerpt_chars": EXCERPT_CHARS,
            "bytes": "not_measured",
        }),
    })
    .map_err(|_| ApiError::new(ErrorCode::InvalidState, "branches are not serializable"))
}
#[derive(Serialize, JsonSchema)]
pub(crate) struct PageMark {
    ordinal: u64,
    node_id: String,
    /// Threads that leave the viewed path at this node.
    alternatives_count: u32,
    /// `fork`: the viewed Thread itself leaves its parent here (direct children
    /// may too); `child`: only direct children of the viewed Thread do.
    role: &'static str,
}

/// Marks in the requested History range, or the current revision if stale.
#[derive(Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum PageMarks {
    Current {
        thread_id: String,
        revision: u64,
        /// Exact anchors in ascending path order.
        marks: Vec<PageMark>,
    },
    Stale {
        thread_id: String,
        revision: u64,
    },
}

fn page_marks(
    db: &Connection,
    thread: &str,
    expected_revision: u64,
    range: &BranchMarkRange,
    operation: &str,
) -> Result<Value, ApiError> {
    use super::message_budget::encoded_len;
    use crate::protocol::{MAX_FRAME_BYTES, Response};

    let (_, _, _, revision) = live_thread(db, thread)?.ok_or_else(not_found)?;
    let mut result = if revision != expected_revision {
        PageMarks::Stale {
            thread_id: thread.into(),
            revision,
        }
    } else {
        PageMarks::Current {
            thread_id: thread.into(),
            revision,
            marks: Vec::new(),
        }
    };
    let overflow = || {
        ApiError::new(
            ErrorCode::InputLimit,
            "Branch marks exceed the reply frame limit",
        )
    };
    let mut remaining = MAX_FRAME_BYTES
        .checked_sub(encoded_len(&Response::success(operation, &result))?)
        .ok_or_else(overflow)?;
    if let PageMarks::Current { marks, .. } = &mut result
        && let Ok(first) = i64::try_from(range.first_ordinal)
    {
        // No stored ordinal can be above SQLite's integer domain.
        let last = i64::try_from(range.last_ordinal).unwrap_or(i64::MAX);
        let mut own = db
            .prepare_cached(
                "SELECT ordinal,node_id FROM thread_divergence
             WHERE thread_id=?1 AND ordinal BETWEEN ?2 AND ?3",
            )
            .map_err(sql_error)?
            .query_row(params![thread, first, last], |r| {
                Ok(PageMark {
                    ordinal: r.get::<_, i64>(0)? as u64,
                    node_id: r.get(1)?,
                    alternatives_count: 1,
                    role: "fork",
                })
            })
            .optional()
            .map_err(sql_error)?;
        let mut admit = |mark: PageMark| -> Result<(), ApiError> {
            let charge = encoded_len(&mark)? + usize::from(!marks.is_empty());
            remaining = remaining.checked_sub(charge).ok_or_else(overflow)?;
            marks.push(mark);
            Ok(())
        };
        // Child divergences at the same ordinal share the exact parent-path
        // anchor. Group on the index order so SQLite can yield one mark at a time.
        let mut statement = db
            .prepare_cached(
                "SELECT ordinal,node_id,COUNT(*) FROM thread_divergence
             WHERE parent_thread_id=?1 AND ordinal BETWEEN ?2 AND ?3
             GROUP BY ordinal ORDER BY ordinal",
            )
            .map_err(sql_error)?;
        let mut rows = statement
            .query(params![thread, first, last])
            .map_err(sql_error)?;
        while let Some(row) = rows.next().map_err(sql_error)? {
            let ordinal = row.get::<_, i64>(0).map_err(sql_error)? as u64;
            if own.as_ref().is_some_and(|mark| mark.ordinal < ordinal) {
                admit(own.take().unwrap())?;
            }
            let count: u32 = row.get(2).map_err(sql_error)?;
            if own.as_ref().is_some_and(|mark| mark.ordinal == ordinal) {
                let mut mark = own.take().unwrap();
                mark.alternatives_count += count;
                admit(mark)?;
            } else {
                admit(PageMark {
                    ordinal,
                    node_id: row.get(1).map_err(sql_error)?,
                    alternatives_count: count,
                    role: "child",
                })?;
            }
        }
        if let Some(own) = own {
            admit(own)?;
        }
    }
    serde_json::to_value(result)
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "branch marks are not serializable"))
}

fn expired() -> ApiError {
    ApiError::new(
        ErrorCode::CursorExpired,
        "branch page position is unavailable",
    )
}

/// One alternative at a divergence point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alternative {
    pub thread_id: String,
    pub excerpt: Option<String>,
}
/// The alternatives meeting at one node of the viewed Thread's path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub anchor_node_id: String,
    pub alternatives: Vec<Alternative>,
    /// The alternative the viewed Thread follows here.
    pub current: usize,
}

/// Threads one History observation hydrates for its inline markers: the work
/// bound the observation already had when it read a family of at most
/// [`FAMILY_LIMIT`] members. Each costs one bounded last-request search and at
/// most `EXCERPT_CHARS` characters in the frame.
pub const INLINE_MARKER_THREADS: usize = FAMILY_LIMIT;

/// Inline markers for the nodes of `thread`'s path that appear in `nodes`.
///
/// One marker per anchor, because the presentation keeps one: the group of the
/// nearest lineage member (the viewed Thread first, then its ancestors) that
/// has children leaving its path there. That group is admitted whole or not
/// at all: its size is the stored count at its (owner, node) key, read before
/// any member is enumerated, and if it does not fit the remaining
/// [`INLINE_MARKER_THREADS`] the anchor has no marker; a farther owner's group
/// is never shown in its place. Markers are optional facts, so the ordinary
/// rows never depend on them; the uncapped membership stays with
/// `thread branches`.
pub fn markers(db: &Connection, thread: &str, nodes: &[String]) -> Result<Vec<Marker>, ApiError> {
    live_thread(db, thread)?.ok_or_else(not_found)?;
    // The viewed lineage, nearest first: the viewed Thread and its live
    // ancestors (a missing or deleted parent or a cycle ends it).
    let mut chain = vec![thread.to_owned()];
    while chain.len() <= ANCESTOR_LIMIT {
        let (_, parent, _, _) =
            live_thread(db, chain.last().expect("non-empty"))?.expect("a chain member is live");
        match parent {
            Some(parent) if !chain.contains(&parent) && live_thread(db, &parent)?.is_some() => {
                chain.push(parent)
            }
            _ => break,
        }
    }
    let mut stored = db
        .prepare_cached("SELECT children FROM branch_mark WHERE thread_id=?1 AND node_id=?2")
        .map_err(sql_error)?;
    let mut leaving = db
        .prepare_cached(
            "SELECT thread_id,ordinal FROM thread_divergence WHERE parent_thread_id=?1 AND node_id=?2 ORDER BY thread_id",
        )
        .map_err(sql_error)?;
    let tip_request = |id: &str| -> Result<Option<String>, ApiError> {
        let length = path_len(db, id)?;
        Ok(if length > 0 {
            last_request(db, id, length - 1)?.and_then(|excerpt| excerpt.text)
        } else {
            None
        })
    };
    let mut viewed_request = None;
    let mut admitted = 0usize;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for node in nodes {
        if !seen.insert(node.as_str()) {
            continue;
        }
        // The winner: the nearest lineage member with children leaving here.
        let mut winner = None;
        for owner in &chain {
            let children: Option<i64> = stored
                .query_row(params![owner, node], |r| r.get(0))
                .optional()
                .map_err(sql_error)?;
            if let Some(children) = children.filter(|children| *children > 0) {
                winner = Some((owner, children as usize + 1));
                break;
            }
        }
        let Some((owner, size)) = winner else {
            continue;
        };
        if admitted + size > INLINE_MARKER_THREADS {
            continue;
        }
        admitted += size;
        let children = leaving
            .query_map(params![owner, node], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(sql_error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sql_error)?;
        let Some(ordinal) = children.first().map(|(_, ordinal)| *ordinal) else {
            continue;
        };
        let mut ids = vec![owner.clone()];
        ids.extend(children.into_iter().map(|(child, _)| child));
        // Write order of each alternative's first node after the divergence point.
        let mut keyed = Vec::new();
        for id in ids {
            let first: Option<String> = match node_at(db, &id, ordinal + 1)? {
                Some(next) => db
                    .query_row("SELECT created_at FROM node WHERE id=?1", [next], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(sql_error)?,
                None => None,
            };
            // An alternative that ends at the point sorts first.
            keyed.push((first.unwrap_or_default(), id));
        }
        keyed.sort();
        // The deepest lineage member among the alternatives is the one followed.
        let current = keyed
            .iter()
            .enumerate()
            .filter_map(|(i, (_, id))| chain.iter().position(|c| c == id).map(|depth| (depth, i)))
            .min()
            .map(|(_, i)| i)
            .expect("the owner is a lineage member");
        let mut alternatives = Vec::new();
        for (position, (_, id)) in keyed.iter().enumerate() {
            // The followed alternative shows the viewed Thread's own last request.
            let excerpt = if position == current {
                if viewed_request.is_none() {
                    viewed_request = Some(tip_request(thread)?);
                }
                viewed_request.clone().flatten()
            } else {
                tip_request(id)?
            };
            alternatives.push(Alternative {
                thread_id: id.clone(),
                excerpt,
            });
        }
        out.push(Marker {
            anchor_node_id: node.clone(),
            alternatives,
            current,
        });
    }
    Ok(out)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests;
