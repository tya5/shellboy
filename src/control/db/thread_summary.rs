//! Shared owned saved-summary facts; titles and excerpts remain caller policy.
use crate::{protocol::*, storage::StorageError};
use rusqlite::{Connection, Row};
use shellboy_protocol::thread_reply::ThreadAvailability;
use shellboy_protocol::thread_reply::ThreadAvailabilityEntry;
use shellboy_protocol::thread_reply::ThreadSummary;

/// Aliases t/latest/u/a are shared by summary and bounded lineage readers.
pub(crate) const ACTIVITY_COLUMNS: &str = "latest.state,u.state,
    EXISTS(SELECT 1 FROM shell_execution WHERE owner_run_id=latest.id AND state IN ('starting','running','stopping')),
    a.state,CASE WHEN a.state='failed' AND a.generation=u.generation AND json_valid(a.error_json)
      THEN CASE WHEN octet_length(json_extract(a.error_json,'$.automatic_retry'))<=256 THEN json_extract(a.error_json,'$.automatic_retry') END END,
    CASE WHEN latest.state='live' AND u.state='running' AND COALESCE(a.state,'')<>'inflight'
      THEN EXISTS(SELECT 1 FROM tool_group WHERE turn_id=u.id AND state='running') ELSE 0 END";
pub(crate) const RUN_TURN_JOINS: &str = "LEFT JOIN run latest ON latest.id=(
    SELECT r.id FROM run r WHERE r.thread_id=t.id ORDER BY r.created_at DESC,r.id DESC LIMIT 1)
LEFT JOIN turn u ON u.id=(SELECT id FROM turn WHERE run_id=latest.id ORDER BY created_at DESC,id DESC LIMIT 1)";
fn activity_joins() -> String {
    format!(
        "{RUN_TURN_JOINS}
LEFT JOIN model_attempt a ON a.rowid=(SELECT rowid FROM model_attempt WHERE turn_id=u.id AND kind='conversation'
    AND latest.state='live' AND u.state='running' ORDER BY rowid DESC LIMIT 1)"
    )
}
pub(super) const CURRENT_STATE: &str = "COALESCE(u.state,latest.state,'idle')";

// Activity refinements (model, retry, tools, owned shells) never change
// membership. Both discovery and the saved projection use this expression.
const NAMED_DUTIES: &str = "FROM receipt q INDEXED BY receipt_human_reply_pending
    WHERE q.target_thread_id=t.id AND json_extract(q.result_json,'$.reply.state')='pending'
      AND json_extract(q.result_json,'$.to_human')=1";

fn active_expression() -> String {
    format!(
        "CASE WHEN latest.state IN ('stopping','failed') THEN 1
        WHEN latest.state='live' AND u.state IS NOT 'stopped' THEN 1
        ELSE EXISTS(SELECT 1 {NAMED_DUTIES}) END"
    )
}

pub(super) fn active_ids(db: &Connection, limit: i64) -> rusqlite::Result<Vec<String>> {
    let sql = format!(
        "SELECT t.id FROM thread t {RUN_TURN_JOINS}
        WHERE t.deleted_at IS NULL AND ({}) LIMIT ?1",
        active_expression()
    );
    db.prepare_cached(&sql)?
        .query_map([limit], |row| row.get(0))?
        .collect()
}

fn columns_from(source: &str, title: &str, extra_columns: &str) -> String {
    let activity_joins = activity_joins();
    let active = active_expression();
    let sample_limit = crate::protocol::MAX_HUMAN_REPLY_SUMMARY_DUTIES + 1;
    let limit = crate::protocol::MAX_HUMAN_REPLY_SUMMARY_DUTIES;
    let (revisit_pending, revisit_delivered) =
        crate::control::revisit::summary_sql("t.id", "latest.id");
    // Owed duties: both open reply states (#433).
    let open = crate::control::reply::open_reply!("q.");
    format!(
        "SELECT t.id,{title},t.cwd,t.parent_thread_id,t.updated_at,
    {CURRENT_STATE}, latest.stop_reason,latest.id,{ACTIVITY_COLUMNS},
    {revisit_pending},{revisit_delivered},
    u.id,u.generation,t.archived_at,
    (SELECT count(*) FROM (SELECT 1 FROM receipt q INDEXED BY receipt_reply_pending WHERE q.target_thread_id=t.id AND {open} LIMIT {sample_limit})),
    (SELECT count(*) FROM (SELECT 1 FROM receipt q INDEXED BY receipt_other_reply_pending WHERE q.target_thread_id=t.id AND {open} AND COALESCE(json_extract(q.result_json,'$.to_human'),0)<>1 LIMIT {sample_limit})),
    (SELECT count(*) FROM (SELECT 1 {NAMED_DUTIES} LIMIT {sample_limit})),
    CASE WHEN (SELECT count(*) FROM (SELECT 1 {NAMED_DUTIES} LIMIT {sample_limit}))<={limit} THEN (SELECT min(q.created_at) FROM (SELECT r.created_at FROM receipt r INDEXED BY receipt_human_reply_pending WHERE r.target_thread_id=t.id AND json_extract(r.result_json,'$.reply.state')='pending' AND json_extract(r.result_json,'$.to_human')=1 ORDER BY r.created_at LIMIT {sample_limit}) q) END, t.created_at,t.detail_revision,{active} AS active_membership{extra_columns}
FROM {source} {activity_joins}
"
    )
}

#[derive(Clone)]
pub(crate) struct RawActivity {
    run: Option<String>,
    turn: Option<String>,
    owned: bool,
    attempt: Option<String>,
    retry: Option<String>,
    tools: bool,
}
pub(crate) fn decode_activity(row: &Row<'_>, offset: usize) -> rusqlite::Result<RawActivity> {
    Ok(RawActivity {
        run: row.get(offset)?,
        turn: row.get(offset + 1)?,
        owned: row.get(offset + 2)?,
        attempt: row.get(offset + 3)?,
        retry: row.get(offset + 4)?,
        tools: row.get(offset + 5)?,
    })
}
pub(crate) fn prepare_activity(raw: &RawActivity) -> shellboy_protocol::activity::ActivityPhase {
    let retrying = raw
        .retry
        .as_deref()
        .and_then(|body| {
            serde_json::from_str::<shellboy_protocol::activity::AutomaticRetrySnapshot>(body).ok()
        })
        .is_some_and(|retry| retry.number > 0 && retry.number <= retry.limit);
    crate::activity::classify(
        raw.run.as_deref(),
        raw.turn.as_deref(),
        raw.owned,
        raw.attempt.as_deref() == Some("inflight"),
        retrying,
        raw.tools,
    )
}
/// Native-state category only: no JSON, presentation formatting or extra reads.
/// Inflight/retry/tool/ownership refinements do not alter Watch eligibility.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn coarse_activity(raw: &RawActivity) -> shellboy_protocol::activity::ActivityPhase {
    crate::activity::classify(
        raw.run.as_deref(),
        raw.turn.as_deref(),
        false,
        false,
        false,
        false,
    )
}

#[derive(Clone)]
pub(crate) struct RawSummary {
    detail_revision: u64,
    pub(super) active: bool,
    pub(crate) thread_id: String,
    pub(crate) stored_title: String,
    pub(super) cwd: String,
    pub(crate) parent_thread_id: Option<String>,
    pub(super) updated_at: String,
    created_at: Option<String>,
    pub(super) state: String,
    stop_reason: Option<String>,
    pub(crate) activity: RawActivity,
    #[cfg(test)]
    pub(crate) identity: SummaryIdentity,
    revisit_pending: bool,
    revisit_delivered: u64,
    pub(crate) archived_at: Option<String>,
    pub(crate) awaiting_reply: u64,
    pub(crate) awaiting_reply_exact: bool,
    pub(crate) awaiting_thread_replies: u64,
    pub(crate) awaiting_named_oldest_at: Option<String>,
    pub(crate) awaiting_replies: u64,
}

/// Saved identities used by the browser metadata tests.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[derive(Clone)]
#[cfg(test)]
pub(crate) struct SummaryIdentity {
    pub run_id: Option<String>,
    pub turn_id: Option<String>,
    pub turn_generation: Option<u64>,
}

/// `--roots`: a selected output column, not a row filter, so the read stays in the
/// bounded candidate window. It is true when the row is the top of its subtree
/// inside the archive selection: a parent that is deleted or outside the selection
/// does not hold its child. A parentless row binds `parent.id` to NULL, matches
/// nothing and costs no probe.
fn roots_column(mode: ArchivedFilter, row: &str) -> String {
    let in_selection = match mode {
        ArchivedFilter::Exclude => " AND parent.archived_at IS NULL",
        ArchivedFilter::Only => " AND parent.archived_at IS NOT NULL",
        ArchivedFilter::Include => "",
    };
    format!(
        ",NOT EXISTS (SELECT 1 FROM thread AS parent
          WHERE parent.id={row}.parent_thread_id AND parent.deleted_at IS NULL{in_selection})"
    )
}

/// Seek directly to the next key in the requested cwd/archive partition.
pub(super) fn updated_candidate_sql(
    mode: ArchivedFilter,
    after: bool,
    cwd: bool,
    rooted: bool,
    roots: bool,
) -> String {
    let (index, archive) = match (mode, cwd) {
        (ArchivedFilter::Exclude, false) => ("threads_visible_updated", " AND archived_at IS NULL"),
        (ArchivedFilter::Only, false) => {
            ("threads_archived_updated", " AND archived_at IS NOT NULL")
        }
        (ArchivedFilter::Include, false) => ("threads_updated_seek", ""),
        (ArchivedFilter::Exclude, true) => {
            ("threads_visible_cwd_updated", " AND archived_at IS NULL")
        }
        (ArchivedFilter::Only, true) => (
            "threads_archived_cwd_updated",
            " AND archived_at IS NOT NULL",
        ),
        (ArchivedFilter::Include, true) => ("threads_cwd_updated", ""),
    };
    let range = if after {
        " AND (thread.updated_at,thread.id)<(?2,?3)"
    } else {
        ""
    };
    let root_bind = 2 + usize::from(after) * 2 + usize::from(cwd);
    let cwd = match (after, cwd) {
        (true, true) => " AND cwd=?4",
        (false, true) => " AND cwd=?2",
        (_, false) => "",
    };
    let source = if rooted {
        format!(
            "json_each(?{root_bind}) AS root_members CROSS JOIN thread ON thread.id=root_members.value"
        )
    } else {
        format!("thread INDEXED BY {index}")
    };
    let roots = if roots {
        roots_column(mode, "thread")
    } else {
        String::new()
    };
    format!(
        "SELECT thread.id,updated_at,title,cwd,thread.rowid{roots} FROM {source}
        WHERE deleted_at IS NULL{archive}{cwd}{range} ORDER BY thread.updated_at DESC,thread.id DESC LIMIT ?1"
    )
}

pub(super) fn state_group_expression() -> String {
    format!(
        "CASE
        WHEN {CURRENT_STATE} IN ('recovery_wait','failed') THEN {CURRENT_STATE}
        WHEN EXISTS(SELECT 1 FROM receipt q INDEXED BY receipt_human_reply_pending
          WHERE q.target_thread_id=t.id AND json_extract(q.result_json,'$.reply.state')='pending'
          AND json_extract(q.result_json,'$.to_human')=1) THEN 'awaiting_you'
        WHEN latest.state IN ('live','stopping') THEN 'active_work'
        ELSE 'other_work' END"
    )
}

pub(super) fn state_sql(group: bool) -> String {
    state_select(group, "?1")
}

fn state_select(group: bool, id: &str) -> String {
    let state = if group {
        state_group_expression()
    } else {
        CURRENT_STATE.into()
    };
    format!("SELECT {state} FROM thread t {RUN_TURN_JOINS} WHERE t.id={id}")
}

pub(super) fn candidate_state_filter(state: &str, parameter: &str) -> String {
    let group = matches!(state, "awaiting_you" | "active_work" | "other_work");
    format!("({})={parameter}", state_select(group, "candidate.id"))
}

/// Each archive partition and nullable-key segment offers at most one page to
/// the merge. Only those bounded IDs can reach the summary joins.
pub(super) fn created_page_sql(
    mode: ArchivedFilter,
    after: Option<&Option<String>>,
    state: Option<&str>,
    awaiting: bool,
    parent: bool,
    roots: bool,
) -> String {
    let state_filter = match state {
        None => "?7 IS NULL".to_owned(),
        Some(state) => candidate_state_filter(state, "?7"),
    };
    let awaiting_filter = if awaiting {
        "AND EXISTS (
           SELECT 1 FROM receipt INDEXED BY receipt_named_reply_pending
           WHERE target_thread_id=candidate.id AND json_extract(result_json,'$.reply.state')='pending'
             AND json_extract(result_json,'$.ask_name')=?8
         )"
    } else {
        ""
    };
    let (index, parent_filter) = if parent {
        let bind = 8 + usize::from(awaiting);
        (
            "thread_child_page",
            format!("AND candidate.parent_thread_id=?{bind}"),
        )
    } else {
        ("threads_created", String::new())
    };
    let roots_column = if roots {
        roots_column(mode, "thread")
    } else {
        String::new()
    };
    let filters = format!(
        "AND (?4 IS NULL OR candidate.cwd=?4)
         AND (?5 IS NULL OR candidate.id IN (SELECT value FROM json_each(?5)))
         AND NOT EXISTS (
           SELECT 1 FROM json_each(?6) AS required
           WHERE NOT EXISTS (SELECT 1 FROM thread_tag WHERE thread_id=candidate.id AND tag=required.value)
         )
         {awaiting_filter} {parent_filter} AND {state_filter}"
    );
    let partitions: &[u8] = match mode {
        ArchivedFilter::Exclude => &[0],
        ArchivedFilter::Only => &[1],
        ArchivedFilter::Include => &[0, 1],
    };
    let ranges: &[&str] = match after {
        None => &[""],
        Some(Some(_)) => &[
            "AND created_at=?1 AND id < ?2",
            "AND created_at < ?1",
            "AND created_at IS NULL",
        ],
        Some(None) => &["AND created_at IS NULL AND id < ?2"],
    };
    let legs: Vec<_> = partitions
        .iter()
        .flat_map(|archived| {
            let filters = &filters;
            ranges.iter().map(move |range| {
                format!(
                    "SELECT * FROM (SELECT id,created_at FROM thread AS candidate INDEXED BY {index}
             WHERE deleted_at IS NULL AND (archived_at IS NOT NULL)={archived} {range} {filters}
             ORDER BY created_at DESC,id DESC LIMIT ?3)"
                )
            })
        })
        .collect();
    format!(
        "WITH candidates AS ({}), page AS MATERIALIZED (
            SELECT id,created_at FROM candidates ORDER BY created_at DESC,id DESC LIMIT ?3
         ) SELECT thread.id,page.created_at,thread.title,thread.cwd,thread.rowid{roots_column}
         FROM page CROSS JOIN thread ON thread.id=page.id
         ORDER BY page.created_at DESC,page.id DESC",
        legs.join(" UNION ALL ")
    )
}

pub(crate) fn decode(row: &Row<'_>) -> rusqlite::Result<RawSummary> {
    Ok(RawSummary {
        detail_revision: row.get::<_, i64>(24)? as u64,
        active: row.get(25)?,
        thread_id: row.get(0)?,
        stored_title: row.get(1)?,
        cwd: row.get(2)?,
        parent_thread_id: row.get(3)?,
        updated_at: row.get(4)?,
        created_at: row.get(23)?,
        state: row.get(5)?,
        stop_reason: row.get(6)?,
        activity: decode_activity(row, 8)?,
        #[cfg(test)]
        identity: SummaryIdentity {
            run_id: row.get(7)?,
            turn_id: row.get(16)?,
            turn_generation: row
                .get::<_, Option<i64>>(17)?
                .and_then(|value| u64::try_from(value).ok()),
        },
        revisit_pending: row.get(14)?,
        revisit_delivered: row.get::<_, i64>(15)?.unsigned_abs(),
        archived_at: row.get(18)?,
        awaiting_replies: row.get::<_, i64>(19)?.max(0) as u64,
        awaiting_reply: row.get::<_, i64>(21)?.max(0) as u64,
        awaiting_reply_exact: reply_count_exact(row.get::<_, i64>(21)?.max(0) as u64),
        awaiting_thread_replies: row.get::<_, i64>(20)?.max(0) as u64,
        awaiting_named_oldest_at: row.get(22)?,
    })
}
pub(super) fn reply_count_exact(count: u64) -> bool {
    count <= MAX_HUMAN_REPLY_SUMMARY_DUTIES
}

pub(crate) fn prepare(raw: RawSummary, mut title: String, excerpt: String) -> ThreadSummary {
    let title_truncated = title.len() > crate::thread_header::TITLE_BYTES;
    if title_truncated {
        title.truncate(title.floor_char_boundary(crate::thread_header::TITLE_BYTES));
    }
    ThreadSummary {
        detail_revision: raw.detail_revision,
        has_children: false,
        title_fallback: None,
        descendants: None,
        title_truncated,
        activity_detail: None,
        latest_completion: None,
        awaiting_reply: if raw.awaiting_reply_exact {
            raw.awaiting_reply
        } else {
            0
        },
        awaiting_thread_replies: raw.awaiting_thread_replies,
        awaiting_replies: raw.awaiting_replies,
        awaiting_replies_count_exact: reply_count_exact(raw.awaiting_replies),
        awaiting_thread_count_exact: reply_count_exact(raw.awaiting_thread_replies),
        awaiting_named_count: if raw.awaiting_reply_exact {
            raw.awaiting_reply
        } else {
            MAX_HUMAN_REPLY_SUMMARY_DUTIES + 1
        },
        awaiting_named_count_exact: raw.awaiting_reply_exact,
        awaiting_named_oldest_at: raw.awaiting_named_oldest_at,
        awaiting_thread_count: raw.awaiting_thread_replies,
        last_end_message: None,
        last_input: None,
        activity: prepare_activity(&raw.activity),
        thread_id: raw.thread_id,
        title,
        cwd: raw.cwd,
        parent_thread_id: raw.parent_thread_id,
        state: raw.state,
        latest_run_stop_reason: raw.stop_reason,
        revisit: crate::control::revisit::summary(raw.revisit_pending, raw.revisit_delivered),
        updated_at: raw.updated_at,
        created_at: raw.created_at,
        archived_at: raw.archived_at,
        tags: Vec::new(),
        excerpt,
        excerpt_complete: true,
    }
}
pub(crate) fn read_ids_tx(
    db: &Connection,
    ids: &[String],
) -> Result<Vec<RawSummary>, StorageError> {
    read_exact_ids_tx(db, ids, false).map(|(rows, _)| rows)
}

pub(super) fn read_exact_ids_tx(
    db: &Connection,
    ids: &[String],
    include_availability: bool,
) -> Result<(Vec<RawSummary>, Option<Vec<ThreadAvailabilityEntry>>), StorageError> {
    if ids.len() > crate::protocol::MAX_LIST_LIMIT as usize {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "Thread summary scope exceeds one page",
        )
        .into());
    }
    let mut summaries = Vec::new();
    let mut availability = include_availability.then(Vec::new);
    if ids.is_empty() {
        return Ok((summaries, availability));
    }
    let encoded = serde_json::to_string(ids).expect("Thread IDs serialize");
    if let Some(entries) = &mut availability {
        // Probe each requested ID once. Decode summary facts only for live rows.
        let sql = columns_from(
            "json_each(?1) requested LEFT JOIN thread t ON t.id=requested.value",
            "CASE WHEN t.deleted_at IS NULL THEN t.title END",
            ", requested.value AS requested_id, t.deleted_at IS NOT NULL AS is_deleted",
        );
        let mut query = db.prepare(&format!("{sql}ORDER BY requested.key"))?;
        let mut rows = query.query([encoded])?;
        while let Some(row) = rows.next()? {
            let status = if row.get::<_, Option<String>>(0)?.is_none() {
                ThreadAvailability::Missing
            } else if row.get::<_, bool>("is_deleted")? {
                ThreadAvailability::Deleted
            } else {
                summaries.push(decode(row)?);
                ThreadAvailability::Available
            };
            entries.push(ThreadAvailabilityEntry {
                thread_id: row.get("requested_id")?,
                availability: status,
            });
        }
    } else {
        summaries = db
            .prepare(&ids_summary_sql())?
            .query_map([encoded], decode)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }
    Ok((summaries, availability))
}

fn ids_summary_sql() -> String {
    let sql = columns_from(
        "(SELECT DISTINCT value AS id FROM json_each(?1)) requested CROSS JOIN thread t ON t.id=requested.id",
        "t.title",
        "",
    );
    format!("{sql}WHERE t.deleted_at IS NULL")
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use shellboy_protocol::history_reply::RevisitSummary;
    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','Stored title','/work','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','recovery_wait','now');").unwrap();
        db
    }
    #[test]
    fn summary_reads_the_latest_run_without_walking_older_runs() {
        let measure = |count| {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch(&format!("
                INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','now');
                INSERT INTO run(id,thread_id,state,created_at) VALUES('latest','t','failed','2');
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{count})
                INSERT INTO run(id,thread_id,state,created_at) SELECT 'old'||i,'t','completed','1' FROM n;")).unwrap();
            let mut statement = db.prepare(&ids_summary_sql()).unwrap();
            let row = statement.query_row([r#"["t"]"#], decode).unwrap();
            assert_eq!(row.identity.run_id.as_deref(), Some("latest"));
            assert_eq!(row.state, "failed");
        };
        measure(20);
        measure(5000);
    }

    #[test]
    fn exact_id_batch_is_one_statement_with_saved_activity_and_revisit_messages() {
        let db = fixture();
        db.execute_batch("INSERT INTO node(id,kind,created_at,payload_json)VALUES('m1','user','now','{}'),('m2','user','now','{}'),('m3','user','now','{}');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,hold_reason,result_json)VALUES
            ('a','a','null','t','m1','r','u','applied','now',NULL,'{\"deliver\":\"complete\",\"delivery_context\":{\"reason\":\"run_completion\"}}'),
            ('b','b','null','t','m2','r','u','applied','now',NULL,'{\"deliver\":\"complete\"}'),
            ('c','c','null','t','m3',NULL,NULL,'held','now','run_completion','{\"deliver\":\"complete\"}');").unwrap();
        let rows = read_ids_tx(&db, &["t".into(), "missing".into(), "t".into()]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].identity.run_id.as_deref(), Some("r"));
        assert_eq!(rows[0].identity.turn_id.as_deref(), Some("u"));
        assert_eq!(rows[0].identity.turn_generation, Some(0));
        let summary = prepare(
            rows.into_iter().next().unwrap(),
            "Stored title".into(),
            String::new(),
        );
        assert_eq!(
            summary.activity,
            shellboy_protocol::activity::ActivityPhase::Recovery
        );
        assert_eq!(
            summary.revisit,
            Some(RevisitSummary {
                pending: true,
                consumed_count: 1
            })
        );
        assert_eq!(
            summary.revisit,
            crate::control::revisit::summary_for_run(&db, "r").unwrap()
        );
        db.execute_batch("DELETE FROM receipt").unwrap();
        let raw = read_ids_tx(&db, &["t".into()]).unwrap().pop().unwrap();
        assert!(
            prepare(raw, "title".into(), String::new())
                .revisit
                .is_none()
        );
    }
    #[test]
    fn reply_counts_ignore_the_opposite_category() {
        for to_human in [0, 1] {
            let db = fixture();
            let add = |low, high| {
                db.execute_batch(&format!(r#"
                WITH RECURSIVE n(i) AS (VALUES({low}) UNION ALL SELECT i+1 FROM n WHERE i<{high})
                INSERT INTO node(id,kind,created_at,payload_json) SELECT 'q'||i,'user','0','{{}}' FROM n;
                INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)
                SELECT 'r'||id,'r'||id,'{{}}','t',id,'applied','0',json_object('to_human',{to_human},'reply',json_object('state','pending'))
                FROM node WHERE id GLOB 'q*' AND CAST(substr(id,2) AS INTEGER) BETWEEN {low} AND {high};
            "#)).unwrap()
            };
            let measure = || {
                let query = format!("{}WHERE t.id='t'", columns_from("thread t", "t.title", ""));
                let mut statement = db.prepare(&query).unwrap();
                let raw = statement.query_row([], decode).unwrap();
                prepare(raw, "title".into(), String::new())
            };
            add(1, 20);
            measure();
            add(21, 5000);
            let row = measure();
            assert_eq!(
                (row.awaiting_replies, row.awaiting_replies_count_exact),
                (17, false)
            );
            if to_human == 1 {
                assert_eq!(
                    (row.awaiting_thread_count, row.awaiting_thread_count_exact),
                    (0, true)
                );
            } else {
                assert_eq!(
                    (row.awaiting_thread_count, row.awaiting_thread_count_exact),
                    (17, false)
                );
                assert_eq!(
                    (row.awaiting_named_count, row.awaiting_named_count_exact),
                    (0, true)
                );
            }
        }
    }

    #[test]
    fn summary_counts_human_pending_reply_duties() {
        let db = fixture();
        db.execute_batch("INSERT INTO node(id,kind,created_at,payload_json) VALUES('question','assistant','0','{}'),('thread-request','user','0','{}'); INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES('r','o','{}','t','question','applied','0','{\"to_human\":true,\"reply\":{\"state\":\"pending\"}}'),('r2','o2','{}','t','thread-request','applied','0','{\"to_human\":false,\"reply\":{\"state\":\"pending\"}}');").unwrap();
        let raw = read_ids_tx(&db, &["t".into()]).unwrap().pop().unwrap();
        let summary = prepare(raw, "title".into(), String::new());
        assert_eq!(summary.awaiting_replies, 2);
        assert_eq!(summary.awaiting_reply, 1);
        assert_eq!(summary.awaiting_thread_replies, 1);
        assert_eq!(summary.awaiting_named_count, 1);
        assert_eq!(summary.awaiting_thread_count, 1);
        assert!(summary.awaiting_named_count_exact);
    }

    #[test]
    fn human_count_is_a_bounded_lower_bound_and_oldest_is_minimum_created_at() {
        let db = fixture();
        for (n, at) in (0..18).zip((0..18).rev()) {
            let node = format!("q{n}");
            let receipt = format!("r{n}");
            db.execute(
                "INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'assistant',?2,'{}')",
                rusqlite::params![node, at],
            )
            .unwrap();
            db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES(?1,?1,'{}','t',?2,'applied',?3,'{\"to_human\":true,\"reply\":{\"state\":\"pending\"}}')",rusqlite::params![receipt,node,at]).unwrap();
        }
        let raw = read_ids_tx(&db, &["t".into()]).unwrap().pop().unwrap();
        let summary = prepare(raw, "t".into(), String::new());
        assert_eq!(summary.awaiting_named_count, 17);
        assert!(!summary.awaiting_named_count_exact);
        assert!(
            summary.awaiting_named_oldest_at.is_none(),
            "17+ must not publish a non-exact minimum"
        );
        db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','completed') WHERE id='r0'",[]).unwrap();
        let raw = read_ids_tx(&db, &["t".into()]).unwrap().pop().unwrap();
        let summary = prepare(raw, "t".into(), String::new());
        assert_eq!(summary.awaiting_named_count, 17);
        assert!(!summary.awaiting_named_count_exact);
    }

    #[test]
    fn exact_oldest_uses_min_timestamp_not_receipt_arrival_order() {
        let db = fixture();
        for (id, at) in [("late", "2026-01-01"), ("early", "2020-01-01")] {
            let node = format!("q-{id}");
            db.execute(
                "INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'assistant',?2,'{}')",
                rusqlite::params![node, at],
            )
            .unwrap();
            db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES(?1,?1,'{}','t',?2,'applied',?3,'{\"to_human\":true,\"reply\":{\"state\":\"pending\"}}')",rusqlite::params![id,node,at]).unwrap();
        }
        let raw = read_ids_tx(&db, &["t".into()]).unwrap().pop().unwrap();
        let summary = prepare(raw, "t".into(), String::new());
        assert!(summary.awaiting_named_count_exact);
        assert_eq!(
            summary.awaiting_named_oldest_at.as_deref(),
            Some("2020-01-01")
        );
    }
}
