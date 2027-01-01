//! Positional read of a Thread's selected path (#268). Every statement is a
//! primary-key or unique-index seek plus a bounded range: the cost follows the
//! window, never the path length.
use super::*;

/// `thread_path` ordinals are contiguous from 0 in every production writer
/// (append is MAX+1, path adoption rewrites 0..n, fork copies a prefix), so
/// `total` is one past the last ordinal. It is read as a seek, not counted.
pub fn window(
    connection: &Connection,
    args: &crate::protocol::HistoryWindowArgs,
) -> Result<shellboy_protocol::history_reply::HistoryWindow, ApiError> {
    window_projected(connection, args, None)
}

impl super::SelectedAppend {
    pub(crate) fn image(
        &self,
        db: &Connection,
        thread: &str,
        node: &str,
        display: bool,
    ) -> Option<shellboy_protocol::history_reply::SelectedHistoryImage> {
        use shellboy_protocol::history_reply::SelectedHistoryImage;
        let revision = self.base_revision.checked_add(1)?;
        let total = self.ordinal.checked_add(1)?;
        let mut cut = window_projected(
            db,
            &crate::protocol::HistoryWindowArgs {
                thread_id: thread.into(),
                items: !display,
                excerpt_chars: if display {
                    0
                } else {
                    crate::protocol::MAX_HISTORY_EXCERPT_CHARS
                },
                before: 0,
                after: 0,
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                include_placement: false,
                terminal_reply_id: None,
                outstanding_operation_ids: Vec::new(),
                include_observation: false,
                observe_node_ids: Vec::new(),
            },
            Some((revision, total)),
        )
        .ok()?;
        let row = cut.items.pop().filter(|row| row.node_id == node)?;
        let display = if display {
            Some(
                super::display_source::selected_extent(
                    db,
                    &row,
                    crate::protocol::HistoryDisplayPosition::Tail,
                )
                .ok()??,
            )
        } else {
            let items = row.item_projection.as_ref()?.items.as_ref()?;
            if items.iter().any(|item| {
                matches!(
                    item,
                    shellboy_protocol::history_reply::HistoryItem::Unavailable { .. }
                )
            }) {
                return None;
            }
            None
        };
        Some(SelectedHistoryImage {
            base_revision: self.base_revision,
            revision,
            total,
            predecessor_node_id: self.predecessor_node_id.clone(),
            row,
            display,
        })
    }
}

/// Return only unambiguous saved attempt bindings for the caller's bounded
/// selected assistant-response nodes. An imported split or ambiguous binding
/// does not identify an attempt that the client can adopt.
pub(crate) fn committed_attempt_bindings<'a>(
    db: &Connection,
    nodes: impl IntoIterator<Item = &'a str>,
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut query = db.prepare_cached(
        "SELECT DISTINCT o.attempt_id FROM output_item o
         WHERE o.node_id=?1 AND NOT EXISTS (
             SELECT 1 FROM output_item other
             WHERE other.attempt_id=o.attempt_id AND other.node_id IS NOT NULL
               AND other.node_id<>o.node_id
         ) ORDER BY o.attempt_id LIMIT 2",
    )?;
    let mut bindings = Vec::new();
    for node_id in nodes {
        let mut rows = query.query([node_id])?;
        if let Some(row) = rows.next()? {
            let attempt = row.get(0)?;
            if rows.next()?.is_none() {
                bindings.push((attempt, node_id.to_owned()));
            }
        }
    }
    Ok(bindings)
}

pub(super) fn frame_limit() -> ApiError {
    ApiError::new(
        ErrorCode::InputLimit,
        "Selected window exceeds the frame limit; request a smaller window",
    )
}

struct ItemWindowRow {
    node_id: String,
    kind: String,
    deleted_reason: Option<String>,
    ordinal: u64,
    payload_bytes: i64,
    cwd: Option<String>,
}

fn unavailable_node_item(
    node_id: &str,
    reason: crate::protocol::HistoryItemUnavailableReason,
) -> shellboy_protocol::history_reply::HistoryItem {
    shellboy_protocol::history_reply::HistoryItem::Unavailable {
        item_identity: serde_json::to_string(&(node_id, ""))
            .expect("node/item identity serializes"),
        reason,
    }
}

fn unavailable_projection(
    node_id: &str,
    reason: crate::protocol::HistoryItemUnavailableReason,
) -> shellboy_protocol::history_reply::HistoryNodeItems {
    shellboy_protocol::history_reply::HistoryNodeItems {
        items: Some(vec![unavailable_node_item(node_id, reason)]),
        items_unavailable_reason: None,
    }
}

fn response_budget_projection() -> shellboy_protocol::history_reply::HistoryNodeItems {
    shellboy_protocol::history_reply::HistoryNodeItems {
        items: None,
        items_unavailable_reason: Some(
            crate::protocol::HistoryItemUnavailableReason::ResponseBudget,
        ),
    }
}

/// Opt-in item projection. Metadata is scanned first; payload JSON is fetched
/// only for a node whose stored UTF-8 byte count admits it under the source cap.
fn window_projected(
    connection: &Connection,
    args: &crate::protocol::HistoryWindowArgs,
    committed_cut: Option<(u64, u64)>,
) -> Result<shellboy_protocol::history_reply::HistoryWindow, ApiError> {
    use crate::history::items;
    use crate::protocol::HistoryItemUnavailableReason as Unavailable;
    let invalid = |message| ApiError::new(ErrorCode::InvalidArgument, message);
    if args.ordinal.is_some() && args.node_id.is_some() {
        return Err(invalid("give at most one of ordinal and node_id"));
    }
    if args.expect_node_id.is_some() && args.ordinal.is_none() {
        return Err(invalid("expect_node_id needs ordinal"));
    }
    if u64::from(args.before) + u64::from(args.after) + 1 > u64::from(MAX_LIST_LIMIT) {
        return Err(invalid("before + after + 1 must be at most 200"));
    }
    if args.excerpt_chars > crate::protocol::MAX_HISTORY_EXCERPT_CHARS {
        return Err(invalid("excerpt-chars must be in 0..=4096"));
    }

    // Reuse the caller's existing read transaction. Public HistoryWindow is
    // dispatched inside the inspection transaction; a nested BEGIN on the same
    // SQLite connection fails and would also split the caller's snapshot.
    let snapshot = connection;
    let (revision, total, current_cwd) = if let Some((revision, total)) = committed_cut {
        let cwd = snapshot
            .query_row(
                "SELECT cwd FROM thread WHERE id=?1 AND deleted_at IS NULL",
                [&args.thread_id],
                |row| row.get(0),
            )
            .map_err(sql_error)?;
        (revision, total, cwd)
    } else {
        let (revision, current_cwd): (u64, String) = snapshot
            .query_row(
                "SELECT selection_revision,cwd FROM thread WHERE id=?1 AND deleted_at IS NULL",
                [&args.thread_id],
                |row| Ok((row.get::<_, i64>(0)? as u64, row.get(1)?)),
            )
            .optional()
            .map_err(sql_error)?
            .ok_or_else(|| ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"))?;
        let total: u64 = snapshot
            .query_row(TOTAL_SQL, [&args.thread_id], |row| {
                row.get::<_, i64>(0).map(|n| n as u64)
            })
            .optional()
            .map_err(sql_error)?
            .unwrap_or(0);
        (revision, total, current_cwd)
    };
    let stale = |reason: &str| {
        ApiError::new(ErrorCode::CursorExpired, reason)
            .details(serde_json::json!({"revision": revision, "total": total}))
    };
    let anchor = if let Some(node_id) = &args.node_id {
        snapshot
            .query_row(NODE_SQL, params![args.thread_id, node_id], |row| {
                row.get::<_, i64>(0).map(|n| n as u64)
            })
            .optional()
            .map_err(sql_error)?
            .ok_or_else(|| stale("node is not on the selected path"))?
    } else if let Some(ordinal) = args.ordinal {
        let node: Option<String> = snapshot
            .query_row(
                ORDINAL_SQL,
                params![args.thread_id, ordinal as i64],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_error)?;
        let node = node.ok_or_else(|| stale("position is past the end of the selected path"))?;
        if args
            .expect_node_id
            .as_ref()
            .is_some_and(|expected| *expected != node)
        {
            return Err(stale("selected path changed at this position"));
        }
        ordinal
    } else if total == 0 {
        return Ok(shellboy_protocol::history_reply::HistoryWindow {
            thread_id: args.thread_id.clone(),
            revision,
            total,
            items: Vec::new(),
            change_cursor: None,
            observation: None,
        });
    } else {
        total - 1
    };
    let low = anchor.saturating_sub(u64::from(args.before));
    let high = anchor.saturating_add(u64::from(args.after));
    let rows: Vec<ItemWindowRow> = {
        let mut statement = snapshot.prepare_cached(WINDOW_SQL).map_err(sql_error)?;
        let mapped = statement
            .query_map(
                params![args.thread_id, low as i64, high.min(i64::MAX as u64) as i64,],
                |row| {
                    Ok(ItemWindowRow {
                        node_id: row.get(0)?,
                        kind: row.get(1)?,
                        deleted_reason: row.get(2)?,
                        ordinal: row.get::<_, i64>(3)? as u64,
                        payload_bytes: row.get(4)?,
                        cwd: row.get(5)?,
                    })
                },
            )
            .map_err(sql_error)?;
        let mut admitted = Vec::new();
        let mut cwd_bytes = 0usize;
        for row in mapped {
            let row = row.map_err(sql_error)?;
            if let Some(cwd) = &row.cwd {
                cwd_bytes += cwd.len();
                if cwd_bytes > crate::protocol::MAX_FRAME_BYTES {
                    return Err(frame_limit());
                }
            }
            admitted.push(row);
        }
        admitted
    };

    let mut response_projection_bytes = 0usize;
    let mut response_budget_exhausted = false;
    let mut window_items = Vec::with_capacity(rows.len());
    for row in rows {
        let links = window_links::scan(snapshot, &row.node_id)?;
        let provenance =
            super::relations::projected_provenance(snapshot, &row.node_id, Some(&args.thread_id))?;
        if !args.items {
            let (body, payload_chars) = if args.excerpt_chars > 0 && row.deleted_reason.is_none() {
                load_admitted_payload(snapshot, &row.node_id, row.payload_bytes)?
                    .map_or((None, None), |(body, chars)| (Some(body), Some(chars)))
            } else {
                (None, None)
            };
            let source_omitted = row.payload_bytes as u64 > items::NODE_SOURCE_BYTES as u64
                && row.deleted_reason.is_none();
            let excerpt_reason = if source_omitted {
                Some("excerpt exceeds source budget; use history read".into())
            } else {
                row.deleted_reason
            };
            let mut snippet = list::history_snippet_with_items(
                snapshot,
                list::AdmittedSnippet {
                    thread_id: &args.thread_id,
                    current_cwd: &current_cwd,
                    cwd: row.cwd,
                    node_id: row.node_id,
                    kind: row.kind,
                    deleted_reason: excerpt_reason,
                    ordinal: row.ordinal,
                    payload_chars,
                    body: body.as_ref(),
                    excerpt_chars: args.excerpt_chars,
                    item_projection: None,
                    links,
                    provenance,
                },
            )?;
            if source_omitted {
                snippet.excerpt_omitted = true;
                snippet.excerpt_truncated = false;
            }
            window_items.push(snippet);
            continue;
        }
        let mut body: Option<serde_json::Value> = None;
        let mut payload_chars = None;
        let legacy_admission = is_legacy_admission_node(&row.node_id, &row.kind);
        // Its descriptor is the whole record: there is no text to admit, only an excerpt if asked.
        let textless = matches!(
            provenance.notification,
            Some(crate::protocol::NotificationDescriptor::AgentSessionStartedFresh { .. })
        );
        if textless
            && args.excerpt_chars > 0
            && let Some((payload, chars)) =
                load_admitted_payload(snapshot, &row.node_id, row.payload_bytes)?
        {
            body = Some(payload);
            payload_chars = Some(chars);
        }
        let item_projection = if legacy_admission || textless {
            shellboy_protocol::history_reply::HistoryNodeItems {
                items: Some(Vec::new()),
                items_unavailable_reason: None,
            }
        } else if response_budget_exhausted {
            response_budget_projection()
        } else if row.deleted_reason.is_some() {
            unavailable_projection(&row.node_id, Unavailable::Pruned)
        } else if row.payload_bytes <= 0 {
            unavailable_projection(&row.node_id, Unavailable::Legacy)
        } else if row.payload_bytes as u64 > items::NODE_SOURCE_BYTES as u64 {
            unavailable_projection(&row.node_id, Unavailable::SourceBudget)
        } else {
            let Some((payload, chars)) =
                load_admitted_payload(snapshot, &row.node_id, row.payload_bytes)?
            else {
                window_items.push(list::history_snippet_with_items(
                    snapshot,
                    list::AdmittedSnippet {
                        thread_id: &args.thread_id,
                        current_cwd: &current_cwd,
                        cwd: row.cwd,
                        node_id: row.node_id.clone(),
                        kind: row.kind,
                        deleted_reason: row.deleted_reason,
                        ordinal: row.ordinal,
                        payload_chars: None,
                        body: None,
                        excerpt_chars: args.excerpt_chars,
                        item_projection: Some(unavailable_projection(
                            &row.node_id,
                            Unavailable::Legacy,
                        )),
                        links,
                        provenance,
                    },
                )?);
                continue;
            };
            payload_chars = Some(chars);
            let projected = items::project(&row.node_id, &row.kind, &payload, &links.rows);
            let projection_bytes = items::projection_bytes(&projected);
            if response_projection_bytes.saturating_add(projection_bytes)
                > items::RESPONSE_TEXT_BYTES
            {
                response_budget_exhausted = true;
                response_budget_projection()
            } else {
                response_projection_bytes += projection_bytes;
                body = Some(payload);
                window_items.push(list::history_snippet_with_items(
                    snapshot,
                    list::AdmittedSnippet {
                        thread_id: &args.thread_id,
                        current_cwd: &current_cwd,
                        cwd: row.cwd,
                        node_id: row.node_id,
                        kind: row.kind,
                        deleted_reason: row.deleted_reason,
                        ordinal: row.ordinal,
                        payload_chars,
                        body: body.as_ref(),
                        excerpt_chars: args.excerpt_chars,
                        item_projection: Some(shellboy_protocol::history_reply::HistoryNodeItems {
                            items: Some(projected),
                            items_unavailable_reason: None,
                        }),
                        links,
                        provenance,
                    },
                )?);
                continue;
            }
        };
        window_items.push(list::history_snippet_with_items(
            snapshot,
            list::AdmittedSnippet {
                thread_id: &args.thread_id,
                current_cwd: &current_cwd,
                cwd: row.cwd,
                node_id: row.node_id,
                kind: if legacy_admission {
                    "model_context".into()
                } else {
                    row.kind
                },
                deleted_reason: row.deleted_reason,
                ordinal: row.ordinal,
                payload_chars,
                body: body.as_ref(),
                excerpt_chars: args.excerpt_chars,
                item_projection: Some(item_projection),
                links,
                provenance,
            },
        )?);
    }
    Ok(shellboy_protocol::history_reply::HistoryWindow {
        thread_id: args.thread_id.clone(),
        revision,
        total,
        items: window_items,
        change_cursor: None,
        observation: None,
    })
}

pub(super) fn load_admitted_payload(
    db: &Connection,
    node_id: &str,
    payload_bytes: i64,
) -> Result<Option<(Value, u64)>, ApiError> {
    if !(1..=items::NODE_SOURCE_BYTES as i64).contains(&payload_bytes) {
        return Ok(None);
    }
    db.query_row(
        ITEM_PAYLOAD_SQL,
        params![node_id, payload_bytes, items::NODE_SOURCE_BYTES as i64],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64)),
    )
    .optional()
    .map_err(sql_error)?
    .map(|(body, chars)| {
        serde_json::from_str(&body)
            .map(|body| (body, chars))
            .map_err(|_| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "stored history payload is malformed",
                )
            })
    })
    .transpose()
}

pub(crate) const TOTAL_SQL: &str =
    "SELECT ordinal+1 FROM thread_path WHERE thread_id=?1 ORDER BY ordinal DESC LIMIT 1";
pub(crate) const NODE_SQL: &str =
    "SELECT ordinal FROM thread_path WHERE thread_id=?1 AND node_id=?2";
pub(crate) const ORDINAL_SQL: &str =
    "SELECT node_id FROM thread_path WHERE thread_id=?1 AND ordinal=?2";
const WINDOW_SQL: &str = "SELECT n.id,n.kind,n.deleted_reason,p.ordinal,n.payload_bytes,n.cwd FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND p.ordinal>=?2 AND p.ordinal<=?3 ORDER BY p.ordinal";
const ITEM_PAYLOAD_SQL: &str = "SELECT payload_json,length(payload_json) FROM node WHERE id=?1 AND payload_bytes=?2 AND payload_bytes>0 AND payload_bytes<=?3 AND deleted_reason IS NULL AND payload_json IS NOT NULL";

/// Integration-test hook: the statements whose plans the cost tests inspect.
#[doc(hidden)]
pub const STATEMENTS_FOR_TESTS: [&str; 4] = [TOTAL_SQL, NODE_SQL, ORDINAL_SQL, WINDOW_SQL];

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod items_source_guard_tests {
    use super::*;
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn fixture(text: String) -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/p','/p/AGENTS.md','fixture','model','now')",
            [],
        ).unwrap();
        let payload =
            json!({"output":[{"type":"message","content":[{"type":"output_text","text":text}]}]});
        let tx = db.transaction().unwrap();
        crate::history::append_node(&tx, "t", "n", None, "assistant_response", &payload, "now")
            .unwrap();
        tx.commit().unwrap();
        db
    }

    fn payload_read_counter(db: &Connection) -> Arc<AtomicUsize> {
        let reads = Arc::new(AtomicUsize::new(0));
        let observed = reads.clone();
        db.authorizer(Some(move |context: AuthContext<'_>| {
            if let AuthAction::Read {
                table_name,
                column_name,
            } = context.action
                && table_name == "node"
                && column_name == "payload_json"
            {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            Authorization::Allow
        }))
        .unwrap();
        reads
    }

    fn args(items: bool) -> crate::protocol::HistoryWindowArgs {
        crate::protocol::HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            include_observation: false,
            observe_node_ids: Vec::new(),
            thread_id: "t".into(),
            items,
            ordinal: Some(0),
            node_id: None,
            expect_node_id: Some("n".into()),
            before: 0,
            after: 0,
            excerpt_chars: 32,
        }
    }

    #[test]
    fn items_false_retains_legacy_payload_read_and_projection() {
        let db = fixture("hello".into());
        let reads = payload_read_counter(&db);
        let output = window(&db, &args(false)).unwrap();
        assert_eq!(output.items[0].excerpt, "hello");
        assert!(output.items[0].item_projection.is_none());
        assert!(
            reads.load(Ordering::Relaxed) >= 1,
            "legacy path reads its selected payload"
        );
    }

    #[test]
    fn window_bounds_non_item_excerpt_source_before_reading_payload() {
        let db = fixture("x".repeat(crate::history::items::NODE_SOURCE_BYTES + 1));
        let reads = payload_read_counter(&db);
        let output = window(&db, &args(false)).unwrap();
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        assert!(
            output.items[0]
                .excerpt
                .starts_with("[excerpt exceeds source budget")
        );
        assert!(output.items[0].payload_chars.is_none());
    }

    #[test]
    fn items_true_reuses_the_caller_transaction_without_nested_begin() {
        let db = fixture("caller transaction".into());
        let tx = db.unchecked_transaction().unwrap();
        let result = window(&tx, &args(true)).expect("window must reuse caller-owned transaction");
        assert_eq!(result.items.len(), 1);
        assert!(
            result.items[0]
                .item_projection
                .as_ref()
                .unwrap()
                .items
                .is_some()
        );
        tx.commit().unwrap();
    }

    #[test]
    fn items_true_gates_payload_column_on_trusted_utf8_source_bytes() {
        let db = fixture("界".repeat(ITEM_TEXT_BYTES_FOR_TEST));
        let (stored_bytes, sqlite_text_chars): (i64, i64) = db
            .query_row(
                "SELECT payload_bytes,length(payload_json) FROM node WHERE id='n'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(stored_bytes as usize <= crate::history::items::NODE_SOURCE_BYTES);
        assert!(
            stored_bytes > sqlite_text_chars,
            "payload_bytes counts UTF-8 bytes; SQLite length(TEXT) counts characters"
        );
        let reads = payload_read_counter(&db);
        let output = window(&db, &args(true)).unwrap();
        assert!(
            reads.load(Ordering::Relaxed) >= 1,
            "admitted source payload is selected after metadata admission"
        );
        assert_eq!(
            output.items[0]
                .item_projection
                .as_ref()
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .len(),
            1
        );

        let db = fixture("界".repeat((crate::history::items::NODE_SOURCE_BYTES / 3) + 64));
        let stored_bytes: i64 = db
            .query_row("SELECT payload_bytes FROM node WHERE id='n'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(stored_bytes as usize > crate::history::items::NODE_SOURCE_BYTES);
        let reads = payload_read_counter(&db);
        let output = window(&db, &args(true)).unwrap();
        assert_eq!(
            reads.load(Ordering::Relaxed),
            0,
            "oversize payload_json must not be read or materialized"
        );
        let projection = output.items[0].item_projection.as_ref().unwrap();
        assert_eq!(
            projection.items.as_ref().unwrap()[0],
            unavailable_node_item(
                "n",
                crate::protocol::HistoryItemUnavailableReason::SourceBudget
            )
        );
        assert!(!output.items[0].excerpt.contains("界"));

        let db = fixture("legacy-secret".into());
        db.execute("UPDATE node SET payload_bytes=0 WHERE id='n'", [])
            .unwrap();
        let reads = payload_read_counter(&db);
        let output = window(&db, &args(true)).unwrap();
        assert_eq!(
            reads.load(Ordering::Relaxed),
            0,
            "untrusted zero byte metadata never falls back to raw payload"
        );
        let projection = output.items[0].item_projection.as_ref().unwrap();
        assert_eq!(
            projection.items.as_ref().unwrap()[0],
            unavailable_node_item("n", crate::protocol::HistoryItemUnavailableReason::Legacy)
        );
    }

    const ITEM_TEXT_BYTES_FOR_TEST: usize = 96;

    /// #823: each row is (payload, creating Turn, import origin) -> the descriptor's wire form.
    #[test]
    fn a_saved_session_start_is_named_by_its_descriptor_and_nothing_else_is() {
        const SAVED: &str =
            r#"{"kind":"agent_session_started_fresh","start":"fresh","cause":"no_saved"}"#;
        let window_of = |payload: &str, turn: Option<&str>, import: Option<&str>| {
            let db = fixture("before".into());
            db.execute_batch("INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','completed','now');").unwrap();
            db.execute("UPDATE node SET kind='event',payload_json=?1,payload_bytes=octet_length(?1),turn_id=?2,import_origin_json=?3 WHERE id='n'", rusqlite::params![payload, turn, import]).unwrap();
            let plain = window(&db, &args(false)).unwrap().items.remove(0);
            let row = window(&db, &args(true)).unwrap().items.remove(0);
            assert_eq!(
                (&row.excerpt, row.excerpt_omitted, row.payload_chars),
                (&plain.excerpt, false, plain.payload_chars)
            );
            row
        };
        for (payload, wire) in [
            (
                SAVED,
                json!({"kind":"agent_session_started_fresh","start":"fresh"}),
            ),
            (
                r#"{"kind":"agent_session_started_fresh","start":"handoff","cause":"not_found"}"#,
                json!({"kind":"agent_session_started_fresh","start":"handoff"}),
            ),
            (
                r#"{"kind":"agent_session_started_fresh"}"#,
                json!({"kind":"agent_session_started_fresh"}),
            ),
        ] {
            let row = window_of(payload, Some("u"), None);
            assert_eq!(
                serde_json::to_value(row.provenance.notification).unwrap(),
                wire
            );
            assert_eq!(row.item_projection.unwrap().items, Some(Vec::new()));
        }
        for (payload, turn, import) in [
            (
                r#"{"kind":"agent_session_started_fresh","start":"resumed","cause":"no_saved"}"#,
                Some("u"),
                None,
            ),
            (
                r#"{"kind":"agent_session_started_fresh","start":"fresh","cause":"future"}"#,
                Some("u"),
                None,
            ),
            (
                r#"{"kind":"agent_session_started_fresh","start":"fresh","session":"private"}"#,
                Some("u"),
                None,
            ),
            (r#"{"kind":"recovery_resumed"}"#, Some("u"), None),
            (SAVED, None, None),
            (SAVED, Some("u"), Some("[]")),
        ] {
            let row = window_of(payload, turn, import);
            assert_eq!(row.provenance.notification, None, "{payload}");
            assert_eq!(
                row.item_projection.unwrap().items.unwrap(),
                [unavailable_node_item(
                    "n",
                    crate::protocol::HistoryItemUnavailableReason::Legacy
                )],
                "{payload}"
            );
        }
    }
}
