//! Selected-path list filters, cursor binding and row projection.
use super::*;
use crate::protocol::{HistoryListValidation, NotificationDescriptor};
use sha2::{Digest, Sha256};

pub fn list_nodes(
    connection: &Connection,
    args: &HistoryListArgs,
) -> Result<HistoryListPage, ApiError> {
    list_nodes_for_operation(connection, args, "")
}

pub(super) fn list_nodes_for_operation(
    connection: &Connection,
    args: &HistoryListArgs,
    operation: &str,
) -> Result<HistoryListPage, ApiError> {
    let invalid = |message| ApiError::new(ErrorCode::InvalidArgument, message);
    if args.limit == 0 || args.limit > MAX_LIST_LIMIT {
        return Err(invalid("history limit must be in 1..=200"));
    }
    if args.run_id.as_deref().is_some_and(str::is_empty) {
        return Err(invalid("run_id must not be empty"));
    }
    args.validate_excerpt()?;
    args.validate_state()?;
    let since = args.parsed_since()?;
    let (revision, current_cwd): (u64, String) = connection
        .query_row(
            "SELECT selection_revision,cwd FROM thread WHERE id=?1 AND deleted_at IS NULL",
            [&args.thread_id],
            |row| Ok((row.get::<_, i64>(0)? as u64, row.get(1)?)),
        )
        .optional()
        .map_err(sql_error)?
        .ok_or_else(|| ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"))?;
    let count: u64 = connection
        .query_row(
            "SELECT count(*) FROM thread_path WHERE thread_id=?1",
            [&args.thread_id],
            |row| row.get::<_, i64>(0).map(|n| n as u64),
        )
        .map_err(sql_error)?;
    let filter = list_filter(connection, args, since.as_ref())?;
    let (start, watermark) = list_position(args, &filter, revision, count)?;
    let filters = HistoryListFilters {
        thread_id: args.thread_id.clone(),
        run_id: args.run_id.clone(),
        since: since
            .as_ref()
            .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339()),
        shell_state: args.shell_state.clone(),
        excerpt_chars: args.excerpt_chars,
    };
    let cursor = |next: u64| {
        PageCursor {
            version: 1,
            scope: "history.list".into(),
            filter: filter.clone(),
            last_sort_key: next.to_string(),
            watermark,
            revision,
            encoding: None,
        }
        .encode()
    };
    let envelope_bytes = |next_cursor| {
        let empty = HistoryListPage::new(args.limit, filters.clone(), Vec::new(), next_cursor);
        super::message_budget::encoded_len(&crate::protocol::Response::success(operation, empty))
    };
    let base = envelope_bytes(None)?;
    let mut used = base;
    let mut charges = Vec::new();
    let relation = EXECUTION_RELATION.replace("?1", "n.id");
    let sql = format!(
        "SELECT n.id,n.kind,CASE WHEN ?6=0 THEN NULL ELSE n.payload_json END,n.deleted_reason,p.ordinal,n.created_at,length(n.payload_json),n.cwd FROM thread_path p JOIN node n ON n.id=p.node_id LEFT JOIN turn u ON u.id=n.turn_id WHERE p.thread_id=?1 AND p.ordinal>=?2 AND p.ordinal<?3 AND (?4 IS NULL OR u.run_id=?4) AND (?5 IS NULL OR EXISTS(SELECT 1 {relation} AND s.state=?5)) ORDER BY p.ordinal"
    );
    let mut statement = connection.prepare(&sql).map_err(sql_error)?;
    let mut rows = statement
        .query(params![
            args.thread_id,
            start as i64,
            watermark as i64,
            args.run_id,
            args.shell_state,
            args.excerpt_chars
        ])
        .map_err(sql_error)?;
    let mut items = Vec::new();
    let mut unadmitted = None;
    while let Some(row) = rows.next().map_err(sql_error)? {
        if let Some(since) = &since {
            let created: String = row.get(5).map_err(sql_error)?;
            let created = crate::protocol::rfc3339(&created, || {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Stored node creation time is not RFC3339",
                )
            })?;
            if created < *since {
                continue;
            }
        }
        if items.len() == args.limit as usize {
            unadmitted = Some(row.get::<_, i64>(4).map_err(sql_error)? as u64);
            break;
        }
        let (mut item, ordinal) = history_snippet(
            connection,
            row,
            &args.thread_id,
            &current_cwd,
            args.excerpt_chars,
        )?;
        let message = item.provenance.message.take();
        let notification = item.provenance.notification.take();
        let charge = super::message_budget::encoded_len(&item)? + usize::from(!items.is_empty());
        item.provenance.message = message;
        item.provenance.notification = notification;
        if used + charge > crate::protocol::MAX_FRAME_BYTES {
            unadmitted = Some(ordinal);
            break;
        }
        used += charge;
        items.push(item);
        charges.push((ordinal, charge));
    }
    let next_cursor = if let Some(mut next) = unadmitted {
        loop {
            let token = cursor(next)?;
            if !items.is_empty()
                && used - base + envelope_bytes(Some(token.clone()))?
                    <= crate::protocol::MAX_FRAME_BYTES
            {
                break Some(token);
            }
            let Some((ordinal, charge)) = charges.pop() else {
                return Err(ApiError::new(
                    ErrorCode::InputLimit,
                    "History row exceeds the frame limit",
                ));
            };
            items.pop();
            used -= charge;
            next = ordinal;
        }
    } else {
        None
    };
    Ok(RecordPage::new(args.limit, filters, items, next_cursor))
}

fn list_filter(
    connection: &Connection,
    args: &HistoryListArgs,
    since: Option<&chrono::DateTime<chrono::FixedOffset>>,
) -> Result<String, ApiError> {
    let invalid = |message| ApiError::new(ErrorCode::InvalidArgument, message);
    // Shell states can change without a selected-path revision. Bind filtered
    // cursors to those saved states, never to a stale receipt's old projection.
    let state_fingerprint = if args.shell_state.is_some() {
        let mut digest = Sha256::new();
        let mut statement=connection.prepare(concat!("SELECT s.id,s.state FROM shell_execution s JOIN tool_call c ON c.operation_id=s.id JOIN tool_group g ON g.id=c.group_id JOIN turn u ON u.id=g.turn_id AND u.run_id=s.owner_run_id AND u.id=s.turn_id WHERE EXISTS(SELECT 1 FROM output_item o JOIN thread_path p ON p.node_id=o.node_id WHERE o.attempt_id=g.attempt_id AND p.thread_id=?1 AND ", crate::history::tool_request_item!("o"), ") OR EXISTS(SELECT 1 FROM tool_result tr JOIN thread_path p ON p.node_id=tr.node_id WHERE tr.group_id=c.group_id AND tr.call_id=c.call_id AND p.thread_id=?1) ORDER BY s.id")).map_err(sql_error)?;
        let mut rows = statement.query([&args.thread_id]).map_err(sql_error)?;
        while let Some(row) = rows.next().map_err(sql_error)? {
            digest.update(row.get::<_, String>(0).map_err(sql_error)?.as_bytes());
            digest.update([0]);
            digest.update(row.get::<_, String>(1).map_err(sql_error)?.as_bytes());
            digest.update([0]);
        }
        Some(
            digest
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
        )
    } else {
        None
    };
    let filter = if args.run_id.is_none() && args.since.is_none() && args.shell_state.is_none() {
        args.thread_id.clone()
    } else {
        serde_json::to_string(&(
            args.thread_id.as_str(),
            &args.run_id,
            since.map(|t| t.to_rfc3339()),
            &args.shell_state,
            state_fingerprint,
        ))
        .map_err(|_| invalid("Cannot encode history filters"))?
    };
    if args.excerpt_chars == crate::protocol::DEFAULT_HISTORY_EXCERPT_CHARS {
        Ok(filter)
    } else {
        serde_json::to_string(&(filter, "excerpt_chars", args.excerpt_chars))
            .map_err(|_| invalid("Cannot encode history excerpt limit"))
    }
}
fn list_position(
    args: &HistoryListArgs,
    filter: &str,
    revision: u64,
    count: u64,
) -> Result<(u64, u64), ApiError> {
    let (start, watermark) = if let Some(token) = &args.cursor {
        let cursor = PageCursor::decode(token, "history.list", filter, revision, None)?;
        (
            cursor
                .last_sort_key
                .parse::<u64>()
                .map_err(|_| ApiError::new(ErrorCode::CursorExpired, "invalid history position"))?,
            cursor.watermark,
        )
    } else {
        (0, count)
    };
    if start > watermark || watermark > count {
        return Err(ApiError::new(
            ErrorCode::CursorExpired,
            "invalid history watermark",
        ));
    }
    Ok((start, watermark))
}
pub(super) fn history_snippet(
    connection: &Connection,
    row: &rusqlite::Row<'_>,
    thread_id: &str,
    current_cwd: &str,
    excerpt_chars: u32,
) -> Result<(HistorySnippet, u64), ApiError> {
    let node_id: String = row.get(0).map_err(sql_error)?;
    let body: Option<String> = row.get(2).map_err(sql_error)?;
    let payload = body
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()
        .map_err(|_| {
            ApiError::new(
                ErrorCode::InvalidState,
                "stored history payload is malformed",
            )
        })?;
    let deleted_reason: Option<String> = row.get(3).map_err(sql_error)?;
    let (excerpt, excerpt_omitted, excerpt_truncated) =
        project_excerpt(payload.as_ref(), deleted_reason.as_deref(), excerpt_chars);
    let ordinal = row.get::<_, i64>(4).map_err(sql_error)? as u64;
    let (executions, execution_count) = execution_links(connection, &node_id)?;
    let item = HistorySnippet {
        cwd: row.get(7).map_err(sql_error)?,
        item_projection: None,
        spill_tools: if row.get::<_, String>(1).map_err(sql_error)? == "spill" {
            Some(super::spill_tools::load(connection, &node_id)?)
        } else {
            None
        },
        payload_chars: row
            .get::<_, Option<i64>>(6)
            .map_err(sql_error)?
            .map(|n| n as u64),
        provenance: super::relations::projected_provenance(connection, &node_id, Some(thread_id))?,
        context: crate::context::for_node(connection, &node_id)?,
        selection: HistorySelection {
            thread_id: thread_id.into(),
            ordinal,
            current_cwd: current_cwd.into(),
        },
        executions_truncated: execution_count > executions.len() as u64,
        execution_count,
        execution_count_exact: Some(true),
        executions,
        node_id,
        kind: row.get(1).map_err(sql_error)?,
        excerpt,
        excerpt_omitted,
        excerpt_truncated,
    };
    Ok((item, ordinal))
}

/// Build a history-window snippet from metadata and a payload admitted by the
/// caller's source-byte guard. This path never fetches the stored payload itself.
pub(super) struct AdmittedSnippet<'a> {
    pub thread_id: &'a str,
    pub current_cwd: &'a str,
    pub cwd: Option<String>,
    pub node_id: String,
    pub kind: String,
    pub deleted_reason: Option<String>,
    pub ordinal: u64,
    pub payload_chars: Option<u64>,
    pub body: Option<&'a Value>,
    pub excerpt_chars: u32,
    pub item_projection: Option<shellboy_protocol::history_reply::HistoryNodeItems>,
    pub links: window_links::Links,
}

pub(super) fn history_snippet_with_items(
    connection: &Connection,
    admitted: AdmittedSnippet<'_>,
) -> Result<HistorySnippet, ApiError> {
    let AdmittedSnippet {
        thread_id,
        current_cwd,
        cwd,
        node_id,
        kind,
        deleted_reason,
        ordinal,
        payload_chars,
        body,
        excerpt_chars,
        item_projection,
        links,
    } = admitted;
    let (excerpt, excerpt_omitted, excerpt_truncated) =
        project_excerpt(body, deleted_reason.as_deref(), excerpt_chars);
    let spill_tools = if kind == "spill" {
        Some(super::spill_tools::load(connection, &node_id)?)
    } else {
        None
    };
    let executions_truncated = !links.exact || links.count > links.rows.len() as u64;
    let provenance = super::relations::projected_provenance(connection, &node_id, Some(thread_id))?;
    // This record has no text, so nothing of it is unavailable once it is named.
    let item_projection = item_projection.map(|mut projection| {
        if let (Some(items), Some(NotificationDescriptor::AgentSessionStartedFresh { .. })) =
            (&mut projection.items, &provenance.notification)
        {
            items.clear();
        }
        projection
    });
    Ok(HistorySnippet {
        cwd,
        item_projection,
        spill_tools,
        payload_chars,
        provenance,
        context: crate::context::for_node(connection, &node_id)?,
        selection: HistorySelection {
            thread_id: thread_id.into(),
            ordinal,
            current_cwd: current_cwd.into(),
        },
        executions_truncated,
        execution_count: links.count,
        execution_count_exact: Some(links.exact),
        executions: links.rows,
        node_id,
        kind,
        excerpt,
        excerpt_omitted,
        excerpt_truncated,
    })
}

pub(super) fn project_excerpt(
    body: Option<&Value>,
    deleted_reason: Option<&str>,
    limit: u32,
) -> (String, bool, bool) {
    if limit == 0 {
        return (String::new(), true, false);
    }
    let omitted = body.is_none() && deleted_reason.is_none();
    let text = match body {
        Some(body) => text_of_payload(body),
        None => format!("[{}]", deleted_reason.unwrap_or("body unavailable")),
    };
    let mut chars = text.chars();
    let excerpt = chars.by_ref().take(limit as usize).collect();
    let truncated = chars.next().is_some() && !omitted;
    (excerpt, omitted, truncated)
}
