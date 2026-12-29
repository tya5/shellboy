//! Durable reply facts and outcome notices, inside the caller's transaction.
use super::{
    db::{ReplyIntent, SendContent},
    thread_execution::Effects as ExecutionEffects,
    wait::wakes::Key,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// The one reply-duty state rule (#433). An open duty is still owed:
/// `pending`, or `awaiting_own_ask` while the owing Thread waits for an answer
/// to an ask it sent after the duty was admitted. Every other state
/// (`replied`, `ignored`, `cancelled`, `recipient_deleted`) is terminal and never
/// reopens. Blocking, reply, cancel, deletion and Run-end settlement all use this
/// rule. The SQL form is textually identical to the partial-index predicates of
/// migration `0067_open_reply_duties`, so SQLite can prove index use.
macro_rules! open_reply {
    ($alias:literal) => {
        concat!(
            "json_extract(",
            $alias,
            "result_json,'$.reply.state') IN ('pending','awaiting_own_ask')"
        )
    };
}
pub(crate) use open_reply;

/// Read-only input selection guard for a candidate receipt aliased as `r`.
macro_rules! excludes_deleted_asker {
    () => {
        concat!("NOT (COALESCE(", $crate::control::reply::open_reply!("r."), ",0) AND json_extract(r.sender_json,'$.kind') IS 'model' AND EXISTS(SELECT 1 FROM thread s WHERE s.id=json_extract(r.sender_json,'$.thread_id') AND s.deleted_at IS NOT NULL))")
    };
}
pub(super) use excludes_deleted_asker;

/// The durable reply owner, never the receipt's original assignment.
macro_rules! duty_run {
    () => {
        "json_extract(result_json,'$.reply.owner_run_id')"
    };
}

pub(crate) fn is_open(state: Option<&str>) -> bool {
    matches!(state, Some("pending" | "awaiting_own_ask"))
}

pub(crate) fn model_thread_identity(
    sender: &shellboy_protocol::sender::MessageSender,
) -> Option<&str> {
    (sender.kind == shellboy_protocol::sender::SenderKind::Model)
        .then_some(sender.thread_id.as_deref())
        .flatten()
        .filter(|id| !id.is_empty())
}

/// Open asks a model Thread sent (?1), on their directional partial index. The
/// rewind preview reads the same projection.
macro_rules! asked_by {
    () => {
        "json_extract(r.sender_json,'$.thread_id')=?1 AND json_extract(r.sender_json,'$.kind')='model'"
    };
}
pub(crate) const OPEN_ASKED_FROM: &str = concat!(
    "FROM receipt r INDEXED BY receipt_pending_asked WHERE ",
    open_reply!("r."),
    " AND ",
    asked_by!()
);

fn pending_direction<'a>(
    owed_by: Option<&'a str>,
    asked_by: Option<&'a str>,
    to: Option<&'a str>,
) -> (&'static str, &'static str, &'a str) {
    if let Some(thread) = owed_by {
        (
            "receipt_pending_owed",
            "r.target_thread_id=?1 AND json_extract(r.result_json,'$.ask_name') IS NULL",
            thread,
        )
    } else if let Some(thread) = asked_by {
        ("receipt_pending_asked", asked_by!(), thread)
    } else if let Some(name) = to {
        (
            "receipt_pending_to",
            "json_extract(r.result_json,'$.ask_name')=?1",
            name,
        )
    } else {
        ("receipt_pending_by_time", "?1=''", "")
    }
}

fn count_sql(index: &str, predicate: &str) -> String {
    format!(
        "SELECT COUNT(*) FROM (SELECT 1 FROM receipt r INDEXED BY {index} WHERE {} AND {predicate} LIMIT ?2)",
        open_reply!("r.")
    )
}

fn list_sql(index: &str, state: &str, predicate: &str) -> String {
    format!(
        "SELECT {INBOX_COLUMNS} FROM receipt r INDEXED BY {index} LEFT JOIN node n ON n.id=r.message_node_id WHERE {state} AND {predicate} AND (r.created_at,r.id)>(?2,?3) ORDER BY r.created_at,r.id LIMIT ?4",
    )
}

pub(super) const INBOX_COLUMNS: &str = "r.created_at,r.id,r.message_node_id,r.target_thread_id,json_extract(r.result_json,'$.ask_name'),r.sender_json,n.payload_json,json_extract(r.result_json,'$.reply'),json_extract(r.result_json,'$.answer_schema')";

pub(super) fn inbox_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, Value)> {
    let time: String = row.get(0)?;
    let id: String = row.get(1)?;
    let thread: String = row.get(3)?;
    let name: Option<String> = row.get(4)?;
    let named = name.is_some();
    let sender = crate::protocol::sender::from_saved(Some(&row.get::<_, String>(5)?));
    let payload: Option<String> = row.get(6)?;
    let excerpt = payload
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .map(|v| crate::history::conversation_excerpt(&v, 512))
        .unwrap_or_default();
    let mut item = json!({"message_id":row.get::<_,String>(2)?,"created_at":time,"asked_by":model_thread_identity(&sender),"sender":sender,"recipient":match name {Some(name)=>json!({"kind":"name","name":name}),None=>json!({"kind":"thread","thread_id":thread})},"reply":row.get::<_,Option<String>>(7)?.and_then(|v|serde_json::from_str::<Value>(&v).ok()),"excerpt":crate::plain_text::sanitize_plain(excerpt.lines().next().unwrap_or(""),0).0});
    if let Some(schema) = row
        .get::<_, Option<String>>(8)?
        .and_then(|v| serde_json::from_str::<serde_json::Map<String, Value>>(&v).ok())
    {
        item["answer_schema"] = json!(schema);
    }
    if named {
        item["thread_id"] = json!(thread);
        item["order_key"] = json!([time, id]);
    }
    Ok((time, id, item))
}

/// Open duties this Thread owes that wait on its own ask, on the owed-direction index.
const AWAITING_OWED: &str = concat!(
    "SELECT r.message_node_id,json_extract(r.result_json,'$.reply.blocking_message_id') FROM receipt r INDEXED BY receipt_pending_owed WHERE r.target_thread_id=?1 AND json_extract(r.result_json,'$.ask_name') IS NULL AND ",
    open_reply!("r."),
    " AND json_extract(r.result_json,'$.reply.state')='awaiting_own_ask' ORDER BY r.created_at,r.id LIMIT ?2"
);

pub(super) fn pending_counts(
    db: &Connection,
    thread: &str,
) -> rusqlite::Result<shellboy_protocol::thread_reply::PendingReplyCounts> {
    let count = |owed_by, asked_by| {
        let (index, predicate, key) = pending_direction(owed_by, asked_by, None);
        let sql = count_sql(index, predicate);
        let cap = crate::protocol::MAX_PENDING_REPLY_DUTIES as i64;
        let count = db.query_row(&sql, params![key, cap + 1], |row| row.get::<_, i64>(0))?;
        Ok::<_, rusqlite::Error>(shellboy_protocol::thread_reply::PendingReplyCount {
            count: count as u64,
            exact: count <= cap,
        })
    };
    let waiting_on_own_ask = db
        .prepare(AWAITING_OWED)?
        .query_map(
            params![thread, crate::protocol::MAX_PENDING_REPLY_DUTIES as i64],
            |row| {
                Ok(shellboy_protocol::thread_reply::AwaitingOwnAsk {
                    message_id: row.get(0)?,
                    blocking_message_id: row.get(1)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(shellboy_protocol::thread_reply::PendingReplyCounts {
        owed_by: count(Some(thread), None)?,
        asked_by: count(None, Some(thread))?,
        awaiting_own_ask: waiting_on_own_ask,
    })
}

pub(super) fn named_recipients(
    db: &Connection,
    args: &crate::protocol::MessageRecipientsArgs,
) -> Result<crate::protocol::MessageRecipientsPage, crate::protocol::ApiError> {
    use crate::protocol::{NamedRecipient, NoListFilters, PageCursor, RecordPage};
    use shellboy_protocol::thread_reply::PendingReplyCount;
    const SCOPE: &str = "message.recipients";
    const NEXT: &str = concat!(
        "SELECT json_extract(r.result_json,'$.ask_name') FROM receipt r INDEXED BY receipt_pending_to WHERE ",
        open_reply!("r."),
        " AND json_extract(r.result_json,'$.ask_name')>?1 ORDER BY json_extract(r.result_json,'$.ask_name') LIMIT 1"
    );
    let mut after = match &args.cursor {
        Some(token) => PageCursor::decode_live(token, SCOPE, "", 0, None)?.last_sort_key,
        None => String::new(),
    };
    let (index, predicate, _) = pending_direction(None, None, Some(""));
    let cap = crate::protocol::MAX_PENDING_REPLY_DUTIES as i64;
    let mut read = || -> rusqlite::Result<(Vec<NamedRecipient>, bool)> {
        let mut next = db.prepare(NEXT)?;
        let mut count = db.prepare(&count_sql(index, predicate))?;
        let mut items = Vec::new();
        // Seek past each name instead of scanning all asks in that name's range.
        for _ in 0..args.limit {
            let Some(name) = next
                .query_row([&after], |row| row.get::<_, String>(0))
                .optional()?
            else {
                return Ok((items, false));
            };
            let pending: i64 = count.query_row(params![name, cap + 1], |row| row.get(0))?;
            after.clone_from(&name);
            items.push(NamedRecipient {
                name,
                pending: PendingReplyCount {
                    count: pending as u64,
                    exact: pending <= cap,
                },
            });
        }
        let more = next.query_row([&after], |_| Ok(())).optional()?.is_some();
        Ok((items, more))
    };
    let (items, more) = read().map_err(|error| crate::app::storage_error(error.into()))?;
    let next_cursor = more
        .then(|| {
            PageCursor {
                version: 2,
                scope: SCOPE.into(),
                filter: String::new(),
                last_sort_key: after,
                watermark: 0,
                revision: 0,
                encoding: None,
            }
            .encode()
        })
        .transpose()?;
    Ok(RecordPage::new(
        args.limit,
        NoListFilters {},
        items,
        next_cursor,
    ))
}

pub(super) fn list_asks(
    db: &Connection,
    args: &crate::protocol::MessageListArgs,
) -> Result<crate::protocol::MessageListPage, crate::protocol::ApiError> {
    use crate::protocol::{
        ApiError, ErrorCode, MessageListFilters, MessageListPage, MessageListReplyState, PageCursor,
    };
    let reply_state = args.reply_state.unwrap_or(MessageListReplyState::Awaiting);
    let owed_by = args.owed_by_thread_id.as_deref();
    let asked_by = args.asked_by_thread_id.as_deref();
    let to = args.to.as_deref();
    let scope = "message.list.reply_state";
    const SENDER_FILTER: &str = " AND json_extract(r.sender_json,'$.thread_id')=?5 AND json_extract(r.sender_json,'$.kind')='model'";
    let (index, predicate, key, extra, value) = if reply_state == MessageListReplyState::Awaiting {
        let (index, predicate, key) = pending_direction(owed_by, asked_by, to);
        let (extra, value) = match (owed_by, asked_by, to) {
            (Some(_), Some(sender), None) => (SENDER_FILTER, Some(sender)),
            (None, Some(_), Some(recipient)) => (
                " AND json_extract(r.result_json,'$.ask_name')=?5",
                Some(recipient),
            ),
            _ => ("", None),
        };
        (index, predicate, key, extra, value)
    } else {
        let (index, predicate, key) = if let Some(thread) = owed_by {
            (
                "receipt_terminal_reply_thread",
                "r.target_thread_id=?1 AND json_extract(r.result_json,'$.ask_name') IS NULL",
                thread,
            )
        } else {
            (
                "receipt_terminal_reply_name",
                "json_extract(r.result_json,'$.ask_name')=?1",
                to.expect("validated terminal list has a named inbox when no Thread is selected"),
            )
        };
        (
            index,
            predicate,
            key,
            if asked_by.is_some() {
                SENDER_FILTER
            } else {
                ""
            },
            asked_by,
        )
    };
    // Repeat the partial-index predicate so SQLite can use the terminal seek.
    let state = match reply_state {
        MessageListReplyState::Awaiting => open_reply!("r.").to_owned(),
        terminal => {
            let saved = match terminal {
                MessageListReplyState::Withdrawn => "cancelled",
                _ => terminal.as_str(),
            };
            format!(
                "json_extract(r.result_json,'$.reply.state') IN ('replied','cancelled','ignored') AND json_extract(r.result_json,'$.reply.state')='{saved}'"
            )
        }
    };
    let filter = json!([reply_state, owed_by, asked_by, to]).to_string();
    let (time, id): (String, String) = if let Some(token) = &args.cursor {
        let cursor = PageCursor::decode_live(token, scope, &filter, 0, None)?;
        serde_json::from_str(&cursor.last_sort_key)
            .map_err(|_| ApiError::new(ErrorCode::CursorExpired, "invalid reply list cursor"))?
    } else {
        (String::new(), String::new())
    };
    let sql = list_sql(index, &state, &format!("{predicate}{extra}"));
    let read = || -> rusqlite::Result<Vec<_>> {
        let mut stmt = db.prepare(&sql)?;
        let limit = i64::from(args.limit) + 1;
        let mut params: Vec<&dyn rusqlite::ToSql> = vec![&key, &time, &id, &limit];
        if let Some(value) = &value {
            params.push(value);
        }
        stmt.query_map(params.as_slice(), inbox_row)?.collect()
    };
    let mut rows = read().map_err(|error| crate::app::storage_error(error.into()))?;
    let next_cursor = if rows.len() > args.limit as usize {
        rows.pop();
        let (time, id, _) = rows.last().expect("nonempty page");
        Some(
            PageCursor {
                version: 2,
                scope: scope.into(),
                filter,
                last_sort_key: json!([time, id]).to_string(),
                watermark: 0,
                revision: 0,
                encoding: None,
            }
            .encode()?,
        )
    } else {
        None
    };
    Ok(MessageListPage {
        limit: args.limit,
        filters: MessageListFilters {
            reply_state: args.reply_state,
            owed_by_thread_id: args.owed_by_thread_id.clone(),
            asked_by_thread_id: args.asked_by_thread_id.clone(),
            to_omitted: args.to.is_some(),
        },
        items: rows.into_iter().map(|(_, _, item)| item).collect(),
        next_cursor,
        change_cursor: None,
    })
}

pub(crate) fn pending_duty_ids(
    db: &Connection,
    caller: Option<&crate::protocol::Origin>,
) -> rusqlite::Result<Vec<String>> {
    let Some(origin) = caller else {
        return Ok(Vec::new());
    };
    db.prepare(concat!("SELECT r.message_node_id FROM receipt r INDEXED BY receipt_reply_pending
        JOIN node n ON n.id=r.message_node_id
        WHERE r.target_thread_id=?1 AND ", open_reply!("r."), "
          AND json_extract(r.result_json,'$.ask_name') IS NULL
          AND json_extract(r.result_json,'$.to_human') IS NOT 1
          AND NOT (json_extract(r.sender_json,'$.kind') IS 'model' AND json_extract(r.sender_json,'$.thread_id') IS ?1)
        ORDER BY r.created_at,r.rowid LIMIT ?2"))?
        .query_map(params![origin.thread_id, crate::protocol::MAX_PENDING_REPLY_DUTIES as i64], |row| row.get(0))?
        .collect()
}

fn cancelled_notice_tx(
    db: &Connection,
    thread: &str,
    message: &str,
    at: &str,
) -> rusqlite::Result<()> {
    db.execute(
            "INSERT OR IGNORE INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at) VALUES(?1,'context_changed','{\"kind\":\"shellboy\"}',?2,?3,?4)",
            params![format!("reply-cancelled-{message}"), thread, json!({"kind":"reply_cancelled","message_id":message}).to_string(), at],
        )?;
    Ok(())
}

pub(crate) fn cancel_reply_tx(
    db: &Connection,
    thread: &str,
    message: &str,
    at: &str,
    actor: &Value,
    admitted: bool,
    (committed, execution): (&mut Vec<String>, &mut ExecutionEffects),
) -> rusqlite::Result<bool> {
    let changed = db.execute(concat!("UPDATE receipt SET result_json=json_set(result_json,'$.reply',json(?2)),updated_at=?3 WHERE message_node_id=?1 AND ", open_reply!("")),params![message,json!({"state":"cancelled","at":at,"cancelled_by":actor,"cancel_reason":"sender"}).to_string(),at])?;
    if changed == 1 {
        let sender: String = db.query_row(
            "SELECT sender_json FROM receipt WHERE message_node_id=?1",
            [message],
            |r| r.get(0),
        )?;
        outcome_tx(db, message, &sender, "cancelled", at, committed, execution)?;
    }
    if changed == 1 && admitted {
        // Leave the current selected path and inflight manifest intact. The
        // ordinary event admission path presents this notice without waking a Run.
        cancelled_notice_tx(db, thread, message, at)?;
    }
    if changed == 1 {
        db.execute(
            "UPDATE thread SET revision=revision+1,updated_at=?2 WHERE id=?1",
            params![thread, at],
        )?;
    }
    Ok(changed == 1)
}

fn ignore_tx(
    db: &Connection,
    message: &str,
    sender: &str,
    at: &str,
    keys: &mut Vec<Key>,
    wakes: &mut Vec<String>,
    (committed, execution): (&mut Vec<String>, &mut ExecutionEffects),
) -> rusqlite::Result<bool> {
    let recipient: Option<String> = db.query_row("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','ignored','$.reply.at',?2),updated_at=?2 WHERE message_node_id=?1 AND json_extract(result_json,'$.reply.state')='pending' RETURNING target_thread_id",params![message,at], |row| row.get(0)).optional()?;
    let Some(recipient) = recipient else {
        return Ok(false);
    };
    committed.push(recipient);
    keys.push(Key::Reply(message.to_owned()));
    if let Some(thread) = outcome_tx(db, message, sender, "ignored", at, committed, execution)? {
        wakes.push(thread);
    }
    Ok(true)
}

impl super::db::Store {
    pub(super) fn ignore_reply(
        &self,
        tx: &rusqlite::Transaction<'_>,
        message: &str,
        at: &str,
    ) -> Result<super::db::MutationResult, crate::protocol::ApiError> {
        use crate::protocol::*;
        let sql = |e: rusqlite::Error| crate::app::storage_error(e.into());
        let row = tx.query_row(
            "SELECT target_thread_id,state,sender_json,COALESCE(json_extract(result_json,'$.to_human'),0),json_extract(result_json,'$.ask_name'),json_extract(result_json,'$.reply.state') FROM receipt WHERE message_node_id=?1",
            [message],
            |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,Option<String>>(5)?)),
        ).optional().map_err(sql)?;
        let Some((thread, delivery, sender, named, name, reply)) = row else {
            return Err(ApiError::new(
                ErrorCode::TargetUnavailable,
                "message not found",
            ));
        };
        let Some(reply) = reply else {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "message does not expect a reply",
            ));
        };
        if !named || name.is_none() {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "Thread-recipient Asks are ignored only by the Thread reply-duty rule",
            ));
        }
        if !is_open(Some(&reply)) {
            return Err(
                ApiError::new(ErrorCode::InvalidState, "reply is already terminal")
                    .details(json!({"reply_state":reply})),
            );
        }
        if delivery != "applied" {
            return Err(
                ApiError::new(ErrorCode::InvalidState, "message has not been applied")
                    .details(json!({"delivery_status":delivery})),
            );
        }
        let mut result = super::db::MutationResult::value(MessageIgnored {
            message_id: message.into(),
            at: at.into(),
        })?;
        if !ignore_tx(
            tx,
            message,
            &sender,
            at,
            &mut result.wait_keys,
            &mut result.quiet_wake_threads,
            (&mut result.changed_threads, &mut result.execution_threads),
        )
        .map_err(sql)?
        {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "reply state changed",
            ));
        }
        result
            .named_requests
            .record(super::named_requests::Effect::from_identity(
                message,
                named,
                name.as_deref(),
                shellboy_protocol::event_reply::NamedRequestDisposition::Ignored,
            ));
        tx.execute(
            "UPDATE thread SET revision=revision+1,updated_at=?2 WHERE id=?1",
            params![thread, at],
        )
        .map_err(sql)?;
        tx.execute(
            "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
            [],
        )
        .map_err(sql)?;
        Ok(result)
    }

    pub(super) fn reply(
        &self,
        tx: &rusqlite::Transaction<'_>,
        args: &crate::protocol::MessageReplyArgs,
        caller: Option<&crate::protocol::Origin>,
        operation: &str,
        at: &str,
    ) -> Result<super::db::MutationResult, crate::protocol::ApiError> {
        use crate::protocol::*;
        let (message_id, sender_label) = args.identity();
        let sql = |e: rusqlite::Error| crate::app::storage_error(e.into());
        let row = tx
            .query_row(
                concat!(
                    "SELECT target_thread_id,state,turn_id,result_json,sender_json,",
                    duty_run!(),
                    " FROM receipt WHERE message_node_id=?1"
                ),
                [message_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(sql)?;
        let unavailable = || {
            pending_duty_ids(tx, caller)
                .map(|ids| {
                    ApiError::new(
                        ErrorCode::TargetUnavailable,
                        "message not found or not owed by this Thread",
                    )
                    .details(json!({"pending_duty_ids": ids}))
                })
                .map_err(sql)
        };
        let Some(row) = row else {
            return Err(unavailable()?);
        };
        let saved: Value = row
            .3
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({}));
        let sender = crate::protocol::sender::from_saved(Some(&row.4));
        let target = model_thread_identity(&sender);
        if let Some(origin) = caller {
            if target == Some(origin.thread_id.as_str()) {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "cannot reply to a request you sent",
                )
                .hint("To withdraw your request, use message cancel"));
            }
            if origin.thread_id != row.0
                || saved["to_human"] == true
                || saved["ask_name"].is_string()
            {
                return Err(unavailable()?);
            }
        }
        if saved["expect_reply"] != true {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "message does not expect a reply",
            ));
        }
        if !is_open(saved["reply"]["state"].as_str()) {
            let mut details = json!({"reply_state":saved["reply"]["state"]});
            if saved["reply"]["state"] == "cancelled" && saved["reply"]["cancel_reason"] == "sender"
            {
                details["reason"] = json!("withdrawn");
            }
            return Err(
                ApiError::new(ErrorCode::InvalidState, "reply is already terminal")
                    .details(details),
            );
        }
        if row.1 != "applied" {
            return Err(
                ApiError::new(ErrorCode::InvalidState, "message has not been applied")
                    .details(json!({"delivery_status":row.1})),
            );
        }
        if let Some(origin) = caller
            && row.5.as_deref().is_some_and(|owner| owner != origin.run_id)
        {
            return Err(unavailable()?);
        }
        let schema = saved.get("answer_schema");
        let (text, outcome) = match (schema, args) {
            (None, MessageReplyArgs::Text { text, .. }) => (text.clone(), None),
            (Some(schema), MessageReplyArgs::Typed(TypedMessageReply::Accept { answer, .. })) => {
                let schema = schema.as_object().ok_or_else(|| {
                    ApiError::new(ErrorCode::InvalidState, "Saved answer schema is invalid")
                })?;
                crate::typed_ask::validate_answer(schema, answer)?;
                (
                    serde_json::to_string(answer).map_err(|_| {
                        ApiError::new(ErrorCode::InvalidState, "Cannot encode typed answer")
                    })?,
                    Some(("accept", Some(answer))),
                )
            }
            (Some(_), MessageReplyArgs::Typed(TypedMessageReply::Decline { .. })) => {
                ("Typed request declined.".into(), Some(("decline", None)))
            }
            (Some(_), _) => {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "Typed Ask requires a JSON answer or decline",
                )
                .hint("Use message reply --json, --json-stdin, or --decline"));
            }
            (None, _) => {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "This Ask requires a free-text reply",
                ));
            }
        };
        if text.len() as u64 > self.config.limits.draft_bytes {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "reply exceeds draft byte limit",
            ));
        }
        let by = match saved["ask_name"].as_str() {
            Some("human") => {
                crate::protocol::sender::recorded(None, sender_label.map(str::to_owned), true)
            }
            Some(name) => crate::protocol::sender::named_reply(name),
            None if saved["to_human"] == true => {
                crate::protocol::sender::recorded(None, sender_label.map(str::to_owned), true)
            }
            None if caller.is_none() => {
                crate::protocol::sender::recorded(None, sender_label.map(str::to_owned), false)
            }
            None => crate::protocol::sender::recorded(caller, None, false),
        };
        if let Some(sender_thread) = target
            && tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NOT NULL)",
                    [sender_thread],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(sql)?
        {
            let receipt: String = tx
                .query_row(
                    "SELECT id FROM receipt WHERE message_node_id=?1",
                    [message_id],
                    |r| r.get(0),
                )
                .map_err(sql)?;
            let mut keys = Vec::new();
            let mut changed_threads = Vec::new();
            let mut named_requests = super::named_requests::Batch::default();
            deleted_sender_receipt_tx(
                tx,
                &receipt,
                at,
                &mut keys,
                &mut changed_threads,
                &mut named_requests,
            )
            .map_err(sql)?;
            tx.execute(
                "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
                [],
            )
            .map_err(sql)?;
            return Ok(super::db::MutationResult {
                wait_keys: keys,
                changed_threads,
                named_requests,
                committed_error: Some(
                    ApiError::new(ErrorCode::InvalidState, "reply sender Thread was deleted")
                        .details(json!({"reason":"sender_deleted","reply_state":"cancelled"})),
                ),
                ..Default::default()
            });
        }
        let target = match target {
            Some(target)
                if tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
                        [target],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(sql)? =>
            {
                Some(target)
            }
            _ => None,
        };
        let (mut result, node, delivery) = if let Some(target) = target {
            let result = self.send_content(
                tx,
                &MessageSendArgs {
                    max_model_requests: None,
                    // Preserve reply assignment independently of its recorded sender.
                    human: caller.is_none(),
                    resume_recovery: saved["to_human"] == true && caller.is_none(),
                    sender_label: None,
                    thread_id: Some(target.into()),
                    text: text.clone(),
                    deliver: Deliver::Next,
                },
                caller,
                operation,
                at,
                SendContent {
                    reply: ReplyIntent::None,
                    elements: vec![json!({"type":"input_text","text":text})],
                    sender: by.clone(),
                },
            )?;
            let node = result.result["message_id"]
                .as_str()
                .ok_or_else(|| ApiError::new(ErrorCode::InvalidState, "missing reply node"))?
                .to_owned();
            tx.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply_to',?2) WHERE message_node_id=?1",params![node,message_id]).map_err(sql)?;
            let delivery = Some(result.result.clone());
            (result, node, delivery)
        } else {
            let node = uuid::Uuid::new_v4().to_string();
            let body =
                json!({"role":"user","content":[{"type":"input_text","text":text}]}).to_string();
            tx.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES(?1,?2,'user',?3,?4,?5,?6)",params![node,row.2,at,body,body.len() as i64,crate::digest::sha256_hex(body.as_bytes())]).map_err(sql)?;
            self.index
                .authorize_new_tx(tx, std::slice::from_ref(&node))?;
            (super::db::MutationResult::value(json!({}))?, node, None)
        };
        let mut reply = json!({"state":"replied","at":at,"node_id":node,"by":by});
        if let Some((action, answer)) = outcome {
            reply["action"] = json!(action);
            if let Some(answer) = answer {
                reply["answer"] = json!(answer);
            }
        }
        let changed = tx.execute(concat!("UPDATE receipt SET result_json=json_set(result_json,'$.reply',json(?2)),updated_at=?3 WHERE message_node_id=?1 AND ", open_reply!("")),params![message_id,reply.to_string(),at]).map_err(sql)?;
        if changed != 1 {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "reply state changed",
            ));
        }
        result
            .named_requests
            .record(super::named_requests::Effect::from_saved(
                message_id,
                &saved,
                shellboy_protocol::event_reply::NamedRequestDisposition::Replied,
            ));
        if let Some(asker) = target {
            // The answer was just delivered to the asker's live Run (or a new one).
            reopen_awaiting_tx(tx, message_id, asker, at).map_err(sql)?;
        }
        tx.execute(
            "UPDATE thread SET revision=revision+1,updated_at=?2 WHERE id=?1",
            params![row.0, at],
        )
        .map_err(sql)?;
        tx.execute(
            "UPDATE app_meta SET value=CAST(value AS INTEGER)+1 WHERE key='root_revision'",
            [],
        )
        .map_err(sql)?;
        if !result.changed_threads.contains(&row.0) {
            result.changed_threads.push(row.0);
        }
        result
            .wait_keys
            .push(super::wait::wakes::Key::Reply(message_id.to_owned()));
        result.result = json!({"reply_to":message_id,"message_id":node});
        if let Some(delivery) = delivery {
            result.result["delivery"] = delivery;
        }
        Ok(result)
    }
}

/// Pending applied duties owned by one Run (see `duty_run!`).
const RUN_DUTIES: &str = concat!(
    "SELECT message_node_id,sender_json,result_json FROM receipt INDEXED BY receipt_reply_pending WHERE target_thread_id=?2 AND ",
    open_reply!(""),
    " AND ",
    duty_run!(),
    "=?1 AND state='applied' AND json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.to_human') IS NOT 1 ORDER BY rowid"
);

#[derive(Default)]
pub(super) struct RecoveryNotices {
    pub auto_retry: bool,
    pub changed: Vec<String>,
    pub wake: Vec<String>,
    pub execution: ExecutionEffects,
}

impl RecoveryNotices {
    pub(super) fn record(
        &mut self,
        tx: &Connection,
        thread: &str,
        run: &str,
        turn: &str,
        generation: i64,
        reason: &Value,
    ) -> rusqlite::Result<()> {
        let live: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM run r JOIN turn u ON u.run_id=r.id WHERE r.id=?1 AND r.state='live' AND u.id=?2 AND u.interrupt_requested_at IS NULL)", params![run,turn], |r| r.get(0))?;
        if !live || (self.auto_retry && super::usage_limit_retry::eligible_reset(reason).is_some())
        {
            return Ok(());
        }
        let mut askers = std::collections::BTreeMap::<String, Vec<String>>::new();
        let mut stmt = tx.prepare(RUN_DUTIES)?;
        let mut rows = stmt.query(params![run, thread])?;
        while let Some(row) = rows.next()? {
            let sender = crate::protocol::sender::from_saved(Some(&row.get::<_, String>(1)?));
            if sender.kind == shellboy_protocol::sender::SenderKind::Model
                && let Some(asker) = sender.thread_id
            {
                askers.entry(asker).or_default().push(row.get(0)?);
            }
        }
        let at = reason["details"]["last_failure_at"]
            .as_str()
            .expect("saved failure time");
        for (asker, messages) in askers {
            if tx.execute(
                "UPDATE thread SET revision=revision+1 WHERE id=?1 AND deleted_at IS NULL",
                [&asker],
            )? == 0
            {
                continue;
            }
            let id = format!("reply-recovery-{turn}-{generation}-{asker}");
            let payload = json!({"kind":"reply_recovery_wait","observed_at":at,"change":{
                "message_ids":messages,"thread_id":thread,"run_id":run,"turn_id":turn,"generation":generation
            }});
            tx.execute("INSERT INTO event(id,target_thread_id,kind,payload_ref_json,created_at,source_json) VALUES(?1,?2,'context_changed',?3,?4,'{}')", params![id,asker,payload.to_string(),at])?;
            let current: Option<(String,bool)> = tx.query_row("SELECT r.id,r.state='live' AND NOT EXISTS(SELECT 1 FROM turn u WHERE u.run_id=r.id AND u.state='recovery_wait') FROM run r WHERE r.thread_id=?1 AND r.state IN ('live','stopping')", [&asker], |r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let target = match current {
                Some((run, true)) => Some(run),
                Some((_, false)) => None,
                None => {
                    let (run, _, parent) = super::db::start_run_tx(
                        tx,
                        &asker,
                        json!({"kind":"shellboy"}),
                        &at,
                        None,
                        None,
                        Some(&id),
                    )?;
                    self.changed.extend(parent);
                    self.execution.record(asker.clone());
                    Some(run)
                }
            };
            if let Some(target) = target {
                tx.execute(
                    "INSERT INTO delivery(event_id,recipient_id,state) VALUES(?1,?2,'pending')",
                    params![id, target],
                )?;
                self.wake.push(asker.clone());
            }
            self.changed.push(asker);
        }
        Ok(())
    }
}

/// The Thread's first open ask whose saved send time follows the duty's saved
/// admission time, on the asked-direction index.
const LATER_OWN_ASK: &str = concat!(
    "SELECT q.message_node_id FROM receipt q INDEXED BY receipt_pending_asked WHERE json_extract(q.sender_json,'$.thread_id')=?1 AND json_extract(q.sender_json,'$.kind')='model' AND ",
    open_reply!("q."),
    " AND q.created_at>?2 ORDER BY q.created_at,q.id LIMIT 1"
);

/// Called only after ordinary completion gates, in the completion transaction.
pub(crate) fn complete_tx(
    db: &Connection,
    thread: &str,
    run: &str,
    at: &str,
) -> rusqlite::Result<Option<String>> {
    let rows = db
        .prepare(RUN_DUTIES)?
        .query_map(params![run, thread], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    if !rows.is_empty() {
        db.execute(
            "UPDATE thread SET revision=revision+1 WHERE id=?1",
            [thread],
        )?;
    }
    let mut pending = Vec::new();
    for (message, sender, saved) in rows {
        let value: Value = serde_json::from_str(&saved)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let reply = &value["reply"];
        // Only saved admission evidence orders an ask after the duty; a duty
        // admitted before this evidence was saved is never blocked.
        let blocking: Option<String> = match reply["admitted_at"].as_str() {
            Some(admitted) => db
                .query_row(LATER_OWN_ASK, params![thread, admitted], |row| row.get(0))
                .optional()?,
            None => None,
        };
        if let Some(blocking) = blocking {
            db.execute("UPDATE receipt SET result_json=json_set(json_remove(result_json,'$.reply.owner_run_id'),'$.reply.state','awaiting_own_ask','$.reply.blocking_message_id',?2),updated_at=?3 WHERE message_node_id=?1 AND json_extract(result_json,'$.reply.state')='pending'",params![message,blocking,at])?;
            continue;
        }
        // A reopened duty already had its one wake: the answer or outcome of
        // the ask it awaited.
        if reply.get("reminded_at").is_none() && reply.get("reopened_after").is_none() {
            db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply.reminded_at',?2,'$.reply.reminded_run_id',?3),updated_at=?2 WHERE message_node_id=?1 AND json_extract(result_json,'$.reply.state')='pending'",params![message,at,run])?;
            pending.push(json!({"message_id":message,"sender":crate::protocol::sender::from_saved(Some(&sender))}));
        }
    }
    if pending.is_empty() {
        return Ok(None);
    }
    let event = format!("reply-reminder-{}", uuid::Uuid::new_v4());
    let payload = json!({"kind":"reply_reminder","messages":pending});
    db.execute("INSERT INTO event(id,target_thread_id,target_run_id,kind,payload_ref_json,created_at,source_json) VALUES(?1,?2,?3,'reply_reminder',?4,?5,'{}')",params![event,thread,run,payload.to_string(),at])?;
    db.execute(
        "INSERT INTO delivery(event_id,recipient_id,state) VALUES(?1,?2,'pending')",
        params![event, run],
    )?;
    Ok(Some(event))
}

/// Terminal recipient Runs cannot fulfill the pending duties they own; settle
/// each once. A duty awaiting its own ask is not owned by any Run until reopened.
pub(crate) fn terminal_tx(
    db: &Connection,
    run: &str,
    at: &str,
    keys: &mut Vec<Key>,
    (committed, execution): (&mut Vec<String>, &mut ExecutionEffects),
) -> rusqlite::Result<Vec<String>> {
    let mut wakes = Vec::new();
    let thread: Option<String> = db
        .query_row(
            "SELECT thread_id FROM run WHERE id=?1 AND state IN ('completed','stopped','failed')",
            [run],
            |r| r.get(0),
        )
        .optional()?;
    let Some(thread) = thread else {
        return Ok(wakes);
    };
    let rows = db
        .prepare(RUN_DUTIES)?
        .query_map(params![run, thread], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (message, sender) in rows {
        ignore_tx(
            db,
            &message,
            &sender,
            at,
            keys,
            &mut wakes,
            (committed, execution),
        )?;
    }
    Ok(wakes)
}

/// Resume from an indexed pending-receipt position, not a post-filter LIMIT.
/// Cursor loss is safe: pending duties are durable and startup starts a new sweep.
pub(crate) type PendingCursor = (String, i64);
pub(crate) struct OutcomeBatch {
    pub cursor: Option<PendingCursor>,
    pub wakes: Vec<String>,
    pub committed: Vec<String>,
    pub examined: usize,
    pub execution: ExecutionEffects,
    pub keys: Vec<Key>,
}
const SWEEP_COLUMNS: &str = concat!(
    "SELECT target_thread_id,rowid,message_node_id,sender_json,",
    duty_run!(),
    ",state,json_extract(result_json,'$.to_human'),json_extract(result_json,'$.reply.state') FROM receipt INDEXED BY receipt_reply_pending WHERE "
);
const SWEEP_IN_THREAD: &str = concat!(
    "target_thread_id=?1 AND rowid>?2 AND ",
    open_reply!(""),
    " ORDER BY rowid LIMIT 128"
);
const SWEEP_LATER_THREADS: &str = concat!(
    "target_thread_id>?1 AND ",
    open_reply!(""),
    " ORDER BY target_thread_id,rowid LIMIT ?2"
);
pub(crate) fn terminal_batch_tx(
    db: &Connection,
    after: Option<PendingCursor>,
    at: &str,
) -> rusqlite::Result<OutcomeBatch> {
    let mut rows = Vec::new();
    if let Some((thread, rowid)) = &after {
        let mut stmt = db.prepare(&format!("{SWEEP_COLUMNS}{SWEEP_IN_THREAD}"))?;
        rows.extend(
            stmt.query_map(params![thread, rowid], pending_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    if rows.len() < 128 {
        let mut stmt = db.prepare(&format!("{SWEEP_COLUMNS}{SWEEP_LATER_THREADS}"))?;
        rows.extend(
            stmt.query_map(
                params![
                    after.as_ref().map(|p| p.0.as_str()).unwrap_or(""),
                    (128 - rows.len()) as i64
                ],
                pending_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    let examined = rows.len();
    let cursor = if examined == 128 {
        rows.last().map(|r| (r.0.clone(), r.1))
    } else {
        None
    };
    let mut wakes = Vec::new();
    let mut keys = Vec::new();
    let mut committed = Vec::new();
    let mut execution = ExecutionEffects::default();
    for (_, _, message, sender, run, state, human, reply) in rows {
        // Only an owned pending duty can be settled; one awaiting its own ask
        // stays open whatever happened to the Run that delivered it.
        if state != "applied" || human == Some(1) || reply != "pending" {
            continue;
        }
        let terminal:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM run WHERE id=?1 AND state IN ('completed','stopped','failed'))",[run],|r|r.get(0))?;
        if terminal {
            ignore_tx(
                db,
                &message,
                &sender,
                at,
                &mut keys,
                &mut wakes,
                (&mut committed, &mut execution),
            )?;
        }
    }
    Ok(OutcomeBatch {
        cursor,
        wakes,
        committed,
        examined,
        execution,
        keys,
    })
}
type PendingRow = (
    String,
    i64,
    String,
    String,
    Option<String>,
    String,
    Option<i64>,
    String,
);
fn pending_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PendingRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

pub(crate) fn cancellation_wakes_tx(
    db: &Connection,
    messages: &[String],
) -> rusqlite::Result<Vec<String>> {
    let mut wakes = Vec::new();
    for message in messages {
        let thread:Option<String>=db.query_row("SELECT e.target_thread_id FROM event e JOIN delivery d ON d.event_id=e.id JOIN run r ON r.id=d.recipient_id WHERE e.id=?1 AND d.state='pending' AND r.state='live'",[format!("reply-outcome-{message}")],|r|r.get(0)).optional()?;
        if let Some(thread) = thread
            && !wakes.contains(&thread)
        {
            wakes.push(thread);
        }
    }
    Ok(wakes)
}

/// The asker Thread's ask just became terminal and this transaction saved its
/// answer or outcome for the asker. Every duty the Thread awaited on that ask is
/// owed again (`reply.reopened_after` names the ask) but has no owner Run until
/// a Run admits that answer or outcome (`admit_tx`), so no Run's end or
/// stop settles it before then. The duty keeps its delivery Run and Turn.
const REOPEN_AWAITING: &str = concat!(
    "UPDATE receipt INDEXED BY receipt_pending_owed SET result_json=json_set(json_remove(result_json,'$.reply.blocking_message_id','$.reply.owner_run_id'),'$.reply.state','pending','$.reply.reopened_after',?1),updated_at=?3 WHERE target_thread_id=?2 AND json_extract(result_json,'$.ask_name') IS NULL AND ",
    open_reply!(""),
    " AND json_extract(result_json,'$.reply.state')='awaiting_own_ask' AND json_extract(result_json,'$.reply.blocking_message_id')=?1"
);
fn reopen_awaiting_tx(db: &Connection, ask: &str, asker: &str, at: &str) -> rusqlite::Result<()> {
    db.execute(REOPEN_AWAITING, params![ask, asker, at])?;
    Ok(())
}

pub(super) enum AdmissionEvidence<'a> {
    FirstMessages(&'a [String]),
    LinkedNotification(&'a str),
}

/// Claim only from this context append. Assignment, offers and old links do not
/// confer reply authority.
pub(super) fn admit_tx(
    tx: &rusqlite::Transaction<'_>,
    thread: &str,
    source: Option<super::message_delivery::AdmittingRun<'_>>,
    evidence: AdmissionEvidence<'_>,
    at: &str,
) -> Result<(), crate::storage::StorageError> {
    let Some(source) = source else {
        return Ok(());
    };
    super::message_delivery::verify_admitting_run(tx, thread, source)?;
    let mut claim = tx.prepare_cached(concat!(
        "UPDATE receipt INDEXED BY receipt_reply_pending SET result_json=json_set(result_json,'$.reply.owner_run_id',?2),updated_at=?3 WHERE target_thread_id=?1 AND ",
        open_reply!(""),
        " AND json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.ask_name') IS NULL AND ",
        duty_run!(), " IS NULL AND json_extract(result_json,'$.reply.reopened_after')=?4"
    ))?;
    match evidence {
        AdmissionEvidence::FirstMessages(nodes) => {
            let mut assign = tx.prepare_cached(concat!(
                "UPDATE receipt SET result_json=json_set(result_json,'$.reply.admitted_at',?3,'$.reply.owner_run_id',?4) WHERE message_node_id=?1 AND target_thread_id=?2 AND json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.to_human') IS NOT 1 AND json_extract(result_json,'$.ask_name') IS NULL AND ",
                duty_run!(), " IS NULL AND json_extract(result_json,'$.reply.reopened_after') IS NULL"
            ))?;
            let mut answer = tx.prepare_cached("SELECT json_extract(result_json,'$.reply_to') FROM receipt WHERE message_node_id=?1 AND target_thread_id=?2")?;
            for node in nodes {
                assign.execute(params![node, thread, at, source.run])?;
                if let Some(blocker) = answer
                    .query_row(params![node, thread], |r| r.get::<_, Option<String>>(0))
                    .optional()?
                    .flatten()
                {
                    claim.execute(params![thread, source.run, at, blocker])?;
                }
            }
        }
        AdmissionEvidence::LinkedNotification(event) => {
            if let Some(blocker) = event
                .strip_prefix("reply-outcome-")
                .filter(|id| !id.is_empty())
            {
                claim.execute(params![thread, source.run, at, blocker])?;
            }
        }
    }
    Ok(())
}

/// Outcome notices no Run has admitted yet, offered to a Turn that is already
/// runnable (never a wake), like untargeted context observations.
const OFFER_UNADMITTED_OUTCOMES: &str = "INSERT OR IGNORE INTO delivery(event_id,recipient_id,state) SELECT e.id,?2,'pending' FROM event e INDEXED BY reply_outcome_unadmitted WHERE e.target_thread_id=?1 AND e.kind='reply_outcome' AND e.target_run_id IS NULL AND NOT EXISTS(SELECT 1 FROM delivery d WHERE d.event_id=e.id AND d.state='processed')";
pub(crate) fn offer_unadmitted_outcomes_tx(
    db: &Connection,
    thread: &str,
    run: &str,
) -> rusqlite::Result<()> {
    db.execute(OFFER_UNADMITTED_OUTCOMES, params![thread, run])?;
    Ok(())
}

fn outcome_tx(
    db: &Connection,
    message: &str,
    raw_sender: &str,
    state: &str,
    at: &str,
    committed: &mut Vec<String>,
    execution: &mut ExecutionEffects,
) -> rusqlite::Result<Option<String>> {
    let sender = crate::protocol::sender::from_saved(Some(raw_sender));
    if sender.kind != shellboy_protocol::sender::SenderKind::Model {
        return Ok(None);
    }
    let Some(thread) = sender.thread_id else {
        return Ok(None);
    };
    let live: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
        [&thread],
        |r| r.get(0),
    )?;
    if !live {
        return Ok(None);
    }
    let run: Option<String> = db
        .query_row(
            "SELECT id FROM run WHERE thread_id=?1 AND state='live'",
            [&thread],
            |r| r.get(0),
        )
        .optional()?;
    let id = format!("reply-outcome-{message}");
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM event WHERE id=?1)",
        [&id],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(None);
    }
    db.execute(
        "UPDATE thread SET revision=revision+1 WHERE id=?1",
        [&thread],
    )?;
    let payload = json!({"kind":"reply_outcome","message_id":message,"state":state});
    let run = match run {
        Some(run) => Some(run),
        None => {
            let stopping: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM run WHERE thread_id=?1 AND state='stopping')",
                [&thread],
                |r| r.get(0),
            )?;
            if stopping {
                None
            } else {
                let (run, _, parent) = super::db::start_run_tx(
                    db,
                    &thread,
                    json!({"kind":"shellboy"}),
                    at,
                    None,
                    None,
                    None,
                )?;
                execution.record(thread.clone());
                committed.extend(parent);
                Some(run)
            }
        }
    };
    // The notice belongs to the Thread until a Run admits it (#433): it stays
    // untargeted, and the delivery below only wakes the receiving Run. If that
    // Run stops first, the Thread's next runnable Turn admits it.
    db.execute("INSERT INTO event(id,target_thread_id,target_run_id,kind,payload_ref_json,created_at,source_json) VALUES(?1,?2,NULL,'reply_outcome',?3,?4,'{}')",params![id,thread,payload.to_string(),at])?;
    reopen_awaiting_tx(db, message, &thread, at)?;
    if let Some(run) = &run {
        db.execute(
            "INSERT INTO delivery(event_id,recipient_id,state) VALUES(?1,?2,'pending')",
            params![id, run],
        )?;
    }
    committed.push(thread.clone());
    Ok(run.map(|_| thread))
}

// Thread deletion handles at most this many receipts synchronously. The
// durable history-GC receipt cursor handles any remaining pending replies.
const DELETED_RECIPIENT_REPLIES: &str = concat!(
    "SELECT message_node_id,sender_json,result_json FROM receipt INDEXED BY receipt_reply_pending WHERE target_thread_id=?1 AND ",
    open_reply!(""),
    " ORDER BY created_at,rowid LIMIT ?2"
);

pub(crate) fn deleted_threads_tx(
    db: &Connection,
    targets: &[String],
    at: &str,
    keys: &mut Vec<Key>,
    (committed, execution): (&mut Vec<String>, &mut ExecutionEffects),
    named_requests: &mut super::named_requests::Batch,
) -> rusqlite::Result<Vec<String>> {
    let mut wakes = std::collections::BTreeSet::new();
    let mut budget = crate::protocol::MAX_SYNC_DELETION_REPLY_DUTIES as usize;
    let mut query = db.prepare(DELETED_RECIPIENT_REPLIES)?;
    for target in targets {
        if budget == 0 {
            break;
        }
        let rows = query
            .query_map(params![target, budget as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        budget = budget.saturating_sub(rows.len());
        for (message, sender, saved) in rows {
            if db.execute(concat!("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','recipient_deleted','$.reply.at',?2),updated_at=?2 WHERE message_node_id=?1 AND ", open_reply!("")),params![message,at])? == 1 {
                keys.push(Key::Reply(message.clone()));
                let saved: Value = serde_json::from_str(&saved)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
                named_requests.record(super::named_requests::Effect::from_saved(&message, &saved, shellboy_protocol::event_reply::NamedRequestDisposition::RecipientDeleted));
                if saved["to_human"] != true
                    && let Some(thread) = outcome_tx(db, &message, &sender, "recipient_deleted", at, committed, execution)?
                { wakes.insert(thread); }
                db.execute("UPDATE thread SET revision=revision+1 WHERE id=?1", [target])?;
            }
        }
    }
    Ok(wakes.into_iter().collect())
}

/// Durable history-GC continuation for a reply whose recipient Thread was
/// deleted. Called for one receipt in a fixed-size GC transaction; the caller's
/// rowid cursor makes a crash/restart resume after this outcome commit.
pub(crate) fn deleted_recipient_receipt_tx(
    db: &Connection,
    receipt: &str,
    at: &str,
    keys: &mut Vec<Key>,
    (committed, execution): (&mut Vec<String>, &mut ExecutionEffects),
    named_requests: &mut super::named_requests::Batch,
) -> rusqlite::Result<Option<String>> {
    let row: Option<(String, String, String, String, String)> = db.query_row(
        concat!("SELECT r.message_node_id,r.sender_json,r.target_thread_id,COALESCE(r.result_json,'{}'),r.path_admission FROM receipt r JOIN thread t ON t.id=r.target_thread_id WHERE r.id=?1 AND ", open_reply!("r."), " AND t.deleted_at IS NOT NULL"),
        [receipt],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    ).optional()?;
    let Some((message, sender, target, saved, admission)) = row else {
        return Ok(None);
    };
    let mut wake = None;
    if db.execute(concat!("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','recipient_deleted','$.reply.at',?2),updated_at=?2 WHERE id=?1 AND ", open_reply!("")), params![receipt, at])? == 1 {
        keys.push(Key::Reply(message.clone()));
        let saved: Value = serde_json::from_str(&saved)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        named_requests.record(super::named_requests::Effect::from_saved(&message, &saved, shellboy_protocol::event_reply::NamedRequestDisposition::RecipientDeleted));
        if saved["to_human"] != true {
            // outcome_tx stores the sender event and delivery atomically with
            // this receipt transition; dispatch occurs only after this commits.
            wake = outcome_tx(db, &message, &sender, "recipient_deleted", at, committed, execution)?;
        } else if admission == "admitted" {
            cancelled_notice_tx(db, &target, &message, at)?;
        }
        db.execute("UPDATE thread SET revision=revision+1 WHERE id=?1", [target])?;
    }
    Ok(wake)
}

/// Handback never settles a reply duty; it only reads a saved cancellation.
macro_rules! returned_deleted_ask {
    ($state:literal, $reason:literal) => {
        (
            concat!("CASE WHEN ", $crate::control::reply::returned_deleted_ask!(@condition), " THEN 'cancelled' ELSE ", $state, " END"),
            concat!("CASE WHEN ", $crate::control::reply::returned_deleted_ask!(@condition), " THEN 'sender_deleted' ELSE ", $reason, " END"),
        )
    };
    (@condition) => { "(path_admission='unadmitted' AND json_extract(result_json,'$.reply.cancel_reason')='sender_deleted')" };
}
pub(super) use returned_deleted_ask;

/// Settle deleted askers before selecting this receiver's input, not just when
/// the background receipt cursor reaches it. The seek visits only open duties.
pub(super) fn deleted_senders_before_admission_tx(
    db: &Connection,
    thread: &str,
    at: &str,
    keys: &mut Vec<Key>,
    committed: &mut Vec<String>,
    named: &mut super::named_requests::Batch,
) -> rusqlite::Result<()> {
    let ids = db.prepare(concat!(
        "SELECT r.id FROM receipt r INDEXED BY receipt_reply_pending JOIN thread s ON s.id=json_extract(r.sender_json,'$.thread_id') AND s.deleted_at IS NOT NULL WHERE r.target_thread_id=?1 AND r.path_admission='unadmitted' AND json_extract(r.sender_json,'$.kind')='model' AND ",
        open_reply!("r.")
    ))?.query_map([thread], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for receipt in ids {
        deleted_sender_receipt_tx(db, &receipt, at, keys, committed, named)?;
    }
    Ok(())
}

/// Called once per row in the finite, at-most-128-row history-GC receipt batch.
pub(crate) fn deleted_sender_receipt_tx(
    db: &Connection,
    receipt: &str,
    at: &str,
    keys: &mut Vec<Key>,
    committed: &mut Vec<String>,
    named_requests: &mut super::named_requests::Batch,
) -> rusqlite::Result<()> {
    struct DeletedSender {
        message: String,
        target: String,
        sender: String,
        admission: String,
        named_recipient: Option<String>,
        operation: String,
        handed_off: bool,
    }
    let row = db.query_row(
        concat!("SELECT r.message_node_id,r.target_thread_id,s.id,r.path_admission,CASE WHEN json_extract(r.result_json,'$.to_human')=1 AND json_type(r.result_json,'$.ask_name')='text' THEN json_extract(r.result_json,'$.ask_name') END,r.client_operation_id,r.state='accepted' AND json_extract(r.result_json,'$.delivery_context.reason') IS 'mid_turn_input' FROM receipt r JOIN thread s ON s.id=json_extract(r.sender_json,'$.thread_id') AND s.deleted_at IS NOT NULL WHERE r.id=?1 AND ", open_reply!("r."), " AND json_extract(r.sender_json,'$.kind')='model' AND EXISTS(SELECT 1 FROM thread t WHERE t.id=r.target_thread_id AND t.deleted_at IS NULL)"),
        [receipt], |r|Ok(DeletedSender {message:r.get(0)?,target:r.get(1)?,sender:r.get(2)?,admission:r.get(3)?,named_recipient:r.get(4)?,operation:r.get(5)?,handed_off:r.get(6)?}),
    ).optional()?;
    let Some(row) = row else {
        return Ok(());
    };
    let actor = json!({"kind":"thread_deletion","thread_id":row.sender});
    let mut cancelled =
        json!({"state":"cancelled","at":at,"cancelled_by":actor,"cancel_reason":"sender_deleted"});
    if row.admission == "unadmitted" && row.handed_off {
        cancelled["cancelled_before_admission"] = json!(true);
    }
    db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply',json(?2)),updated_at=?3 WHERE id=?1",params![receipt,cancelled.to_string(),at])?;
    named_requests.record(super::named_requests::Effect::from_identity(
        &row.message,
        true,
        row.named_recipient.as_deref(),
        shellboy_protocol::event_reply::NamedRequestDisposition::Cancelled,
    ));
    if row.admission == "admitted" {
        cancelled_notice_tx(db, &row.target, &row.message, at)?;
    }
    keys.push(Key::Reply(row.message));
    let withdrawn = row.admission == "unadmitted" && !row.handed_off && db.execute(
        "UPDATE receipt SET state='cancelled',hold_reason='sender_deleted',updated_at=?2 WHERE id=?1 AND (state IN ('held','accepted') OR (state='applied' AND json_extract(result_json,'$.to_human')=1))",
        params![receipt,at],
    )? == 1;
    if withdrawn {
        super::submission_retention::collect_operation(db, &row.operation)?;
        keys.push(Key::CallerInput(row.target.clone()));
    }
    db.execute(
        "UPDATE thread SET revision=revision+1 WHERE id=?1",
        [&row.target],
    )?;
    committed.push(row.target);
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admitted_messages_replay_receipt_facts_without_notice_nodes() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','','p','m','0'); INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','0'); INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','running','0');").unwrap();
        let senders = [
            json!({"kind":"model","instance_id":"fixture-instance","thread_id":"fixture-origin","run_id":"fixture-run","turn_id":"fixture-turn","execution_id":"fixture-execution","label":"fixture-request"}),
            json!({"kind":"external_cli","label":"fixture-other"}),
            json!({"kind":"external_cli","label":"fixture-answer"}),
        ];
        for ((id, facts), sender) in [
            ("request", json!({"expect_reply":true})),
            ("other", json!({})),
            ("answer", json!({"reply_to":"request"})),
        ]
        .into_iter()
        .zip(&senders)
        {
            let body =
                json!({"role":"user","content":[{"type":"input_text","text":id}]}).to_string();
            let sender = sender.to_string();
            db.execute("INSERT INTO node(id,kind,turn_id,created_at,payload_json,payload_bytes) VALUES(?1,'user','u','0',?2,length(?2))",params![id,body]).unwrap();
            let mut facts = facts;
            facts["message_id"] = json!(id);
            facts["thread_id"] = json!("t");
            facts["delivery_status"] = json!("accepted");
            facts["assignment"] = json!("pending");
            if id == "request" {
                facts["reply"] = json!({"state":"pending"});
            }
            db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES(?1,?1,?2,'t',?1,'accepted','0',?3)",params![id,sender,facts.to_string()]).unwrap();
        }
        let tx = db.transaction().unwrap();
        let ids = ["request".into(), "other".into(), "answer".into()];
        super::super::message_delivery::append_admitted_tx(&tx, "t", 0, None, &ids, "now").unwrap();
        let count: u32 = tx
            .query_row("SELECT count(*) FROM thread_path", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            count, 3,
            "admission must append only the three received bodies"
        );
        for (id, kind) in [
            ("event-reply-admission-request", "event"),
            ("event-reply-admission-other", "message"),
        ] {
            let body = json!({"role":"developer","content":[{"type":"input_text","text":"old duplicate"}]});
            crate::history::append_node(&tx, "t", id, Some("u"), kind, &body, "now").unwrap();
        }
        let notification = json!({"kind":"shell_ended","execution_id":"fixture-shell","state":"exited","exit_code":0});
        tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at,semantic_json) VALUES('shell-finished','context_changed','{}','t','{}','now',?1)", [notification.to_string()]).unwrap();
        let notice = json!({"event_id":"shell-finished","role":"developer","content":[{"type":"input_text","text":"fixture shell finished"}]});
        crate::history::append_node(
            &tx,
            "t",
            "event-shell-finished",
            Some("u"),
            "event",
            &notice,
            "now",
        )
        .unwrap();
        tx.execute("UPDATE node SET notification_event_id='shell-finished' WHERE id='event-shell-finished'", []).unwrap();
        let cache = super::super::replay::ReplayCache::new(1024 * 1024);
        let wire = cache.load_and_commit(tx, "t").unwrap().materialize();
        assert_eq!(wire, cache.load(&db, "t").unwrap().materialize());
        assert_eq!(
            wire,
            super::super::replay::load_uncached(&db, "t", None, 0)
                .unwrap()
                .materialize()
        );
        let text: Vec<_> = wire
            .iter()
            .map(|item| item["content"][0]["text"].as_str().unwrap())
            .collect();
        assert_eq!(text.len(), 7);
        assert!(text[0].contains("shellboy message reply --message request"));
        assert_eq!(text[1], "request");
        assert!(text[2].contains("fixture-other"));
        assert_eq!(text[3], "other");
        assert!(text[4].contains("request"));
        assert_eq!(text[5], "answer");
        assert_eq!(text[6], "fixture shell finished");
        let args = |items| crate::protocol::HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            include_observation: false,
            observe_node_ids: Vec::new(),
            thread_id: "t".into(),
            items,
            ordinal: Some(0),
            node_id: None,
            expect_node_id: None,
            before: 0,
            after: 5,
            excerpt_chars: 32,
        };
        assert_eq!(
            crate::history::window(&db, &args(false))
                .unwrap()
                .items
                .len(),
            6
        );
        let out = serde_json::to_value(crate::history::window(&db, &args(true)).unwrap()).unwrap();
        assert_eq!(
            out["items"][0]["provenance"]["message"]["expect_reply"],
            true
        );
        assert_eq!(
            out["items"][2]["provenance"]["message"]["reply_to"],
            "request"
        );
        for (i, (id, sender)) in ["request", "other", "answer"]
            .into_iter()
            .zip(senders)
            .enumerate()
        {
            let row = &out["items"][i];
            assert_eq!(row["node_id"], id);
            assert_eq!(row["provenance"]["sender"], sender, "sender for {id}");
        }
        let real = &out["items"][5];
        assert_eq!(real["node_id"], "event-shell-finished");
        assert_eq!(real["kind"], "event");
        assert_eq!(real["provenance"]["notification"], notification);
        assert_eq!(real["items"][0]["text"], "fixture shell finished");
        for i in [3, 4] {
            assert_eq!(out["items"][i]["items"], json!([]));
        }
    }

    #[test]
    fn rolled_back_terminal_settlement_is_not_visible_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic.db");
        let mut db = Connection::open(&path).unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
                VALUES('target','/','','p','m','0');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','target','completed','0');
            INSERT INTO node(id,kind,payload_json,created_at) VALUES('message','user','{}','0');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,state,path_admission,created_at,result_json)
                VALUES('message','message','{"kind":"human"}','target','message','r','applied','admitted','0','{"expect_reply":true,"reply":{"state":"pending","owner_run_id":"r"}}');
        "#).unwrap();
        assert_eq!(named_reply_state(&db, "message"), "pending");
        let tx = db.transaction().unwrap();
        terminal_batch_tx(&tx, None, "1").unwrap();
        assert_eq!(named_reply_state(&tx, "message"), "ignored");
        tx.rollback().unwrap();
        drop(db);
        let db = Connection::open(&path).unwrap();
        assert_eq!(named_reply_state(&db, "message"), "pending");
    }

    #[test]
    fn terminal_outcomes_wake_completed_sender_once_but_recovery_wait_keeps_pending() {
        for state in [
            "completed",
            "stopped",
            "failed",
            "recovery_wait",
            "cancelled",
        ] {
            let mut db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('s','/','','p','m','0'),('t','/','','p','m','0');
                INSERT INTO run(id,thread_id,state,created_at) VALUES('sender','s','completed','0'),('recipient','t','live','0');
                INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('recipient-turn','t','recipient','running','0');
                INSERT INTO node(id,kind,created_at,payload_json) VALUES('request','user','0','{}');
                INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,path_admission,created_at,result_json) VALUES('request','request','{\"kind\":\"model\",\"thread_id\":\"s\"}','t','request','recipient','recipient-turn','applied','admitted','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\",\"owner_run_id\":\"recipient\"}}');").unwrap();
            let sender = json!({"kind":"model","instance_id":"fixture","thread_id":"s","run_id":"sender","turn_id":"sender-turn","execution_id":"sender-shell"});
            db.execute(
                "UPDATE receipt SET sender_json=?1 WHERE id='request'",
                [sender.to_string()],
            )
            .unwrap();
            let tx = db.transaction().unwrap();
            if state == "recovery_wait" {
                tx.execute(
                    "UPDATE turn SET state='recovery_wait' WHERE id='recipient-turn'",
                    [],
                )
                .unwrap();
            } else if state != "cancelled" {
                tx.execute(
                    "UPDATE run SET state=?1,ended_at='1' WHERE id='recipient'",
                    [state],
                )
                .unwrap();
            }
            let wakes = if state == "cancelled" {
                assert!(
                    cancel_reply_tx(
                        &tx,
                        "t",
                        "request",
                        "1",
                        &json!({"kind":"human"}),
                        true,
                        (&mut Vec::new(), &mut ExecutionEffects::default())
                    )
                    .unwrap()
                );
                cancellation_wakes_tx(&tx, &["request".into()]).unwrap()
            } else {
                terminal_tx(
                    &tx,
                    "recipient",
                    "1",
                    &mut Vec::new(),
                    (&mut Vec::new(), &mut ExecutionEffects::default()),
                )
                .unwrap()
            };
            let expected = if state == "recovery_wait" {
                "pending"
            } else if state == "cancelled" {
                "cancelled"
            } else {
                "ignored"
            };
            assert_eq!(named_reply_state(&tx, "request"), expected);
            assert_eq!(
                wakes,
                if state == "recovery_wait" {
                    vec![]
                } else {
                    vec![String::from("s")]
                },
                "{state}"
            );
            if state != "recovery_wait" {
                assert_eq!(tx.query_row("SELECT count(*) FROM delivery d JOIN event e ON e.id=d.event_id JOIN run r ON r.id=d.recipient_id JOIN turn u ON u.run_id=r.id WHERE e.target_thread_id='s' AND d.state='pending' AND r.state='live' AND u.state='preparing'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
                assert!(
                    terminal_tx(
                        &tx,
                        "recipient",
                        "2",
                        &mut Vec::new(),
                        (&mut Vec::new(), &mut ExecutionEffects::default())
                    )
                    .unwrap()
                    .is_empty()
                );
                assert!(
                    !cancel_reply_tx(
                        &tx,
                        "t",
                        "request",
                        "2",
                        &json!({"kind":"human"}),
                        true,
                        (&mut Vec::new(), &mut ExecutionEffects::default())
                    )
                    .unwrap()
                );
            }
            tx.commit().unwrap();
        }
    }

    fn named_reply_state(db: &Connection, message: &str) -> String {
        crate::control::db::message_details(db, message)
            .unwrap()
            .reply
            .as_ref()
            .and_then(|reply| reply["state"].as_str())
            .unwrap_or("none")
            .to_owned()
    }

    #[test]
    fn all_existing_question_reply_terminal_writers_preserve_canonical_terminal_facts() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at,deleted_at) VALUES('bulk-target','','','p','m','now','now'),('gc-target','','','p','m','now','now'),('live-target','','','p','m','now',NULL),('deleted-sender','','','p','m','now','now');").unwrap();
        let add = |message: &str, target: &str, sender: &str| {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'assistant','now','{}')",[message]).unwrap();
            db.execute(r#"INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json)VALUES(?1,?1,?2,?3,?1,'applied','unadmitted','now','{"to_human":true,"reply":{"state":"pending"}}')"#,rusqlite::params![message,sender,target]).unwrap();
        };
        add(
            "bulk-question",
            "bulk-target",
            &json!({"kind":"model","thread_id":"sender"}).to_string(),
        );
        add(
            "gc-question",
            "gc-target",
            &json!({"kind":"model","thread_id":"sender"}).to_string(),
        );
        add(
            "sender-question",
            "live-target",
            &json!({"kind":"model","thread_id":"deleted-sender"}).to_string(),
        );
        add("cancel-question", "live-target", r#"{"kind":"human"}"#);
        let tx = db.transaction().unwrap();
        deleted_threads_tx(
            &tx,
            &["bulk-target".into()],
            "now",
            &mut Vec::new(),
            (&mut Vec::new(), &mut ExecutionEffects::default()),
            &mut Default::default(),
        )
        .unwrap();
        deleted_recipient_receipt_tx(
            &tx,
            "gc-question",
            "now",
            &mut Vec::new(),
            (&mut Vec::new(), &mut ExecutionEffects::default()),
            &mut Default::default(),
        )
        .unwrap();
        deleted_sender_receipt_tx(
            &tx,
            "sender-question",
            "now",
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Default::default(),
        )
        .unwrap();
        assert!(
            cancel_reply_tx(
                &tx,
                "live-target",
                "cancel-question",
                "now",
                &json!({"kind":"human"}),
                false,
                (&mut Vec::new(), &mut ExecutionEffects::default()),
            )
            .unwrap()
        );
        tx.commit().unwrap();
        for message in [
            "bulk-question",
            "gc-question",
            "sender-question",
            "cancel-question",
        ] {
            let reply = named_reply_state(&db, message);
            let admission: String = db
                .query_row(
                    "SELECT path_admission FROM receipt WHERE message_node_id=?1",
                    [message],
                    |row| row.get(0),
                )
                .unwrap();
            let expected = match message {
                "bulk-question" | "gc-question" => "recipient_deleted",
                "sender-question" | "cancel-question" => "cancelled",
                _ => unreachable!(),
            };
            assert_eq!(reply, expected, "{message}");
            assert_eq!(
                admission, "unadmitted",
                "terminal reply does not create path admission for {message}"
            );
        }
    }

    #[test]
    fn path_admission_remains_transactional_without_notice_events() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','0'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','0'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','running','0');").unwrap();
        for name in ["a", "b"] {
            db.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES(?1,'u','user','0','{\"role\":\"user\",\"content\":[]}')",[name]).unwrap();
            db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,result_json)VALUES(?1,?1,'{\"kind\":\"external_cli\"}','t',?1,'r','u','accepted','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\"}}')",[name]).unwrap();
        }
        let tx = db.transaction().unwrap();
        super::super::message_delivery::append_admitted_tx(
            &tx,
            "t",
            0,
            None,
            &["a".into(), "b".into()],
            "now",
        )
        .unwrap();
        let path = tx
            .prepare("SELECT node_id FROM thread_path ORDER BY ordinal")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(path, ["a", "b"]);
        super::super::message_delivery::mark_admitted_tx(
            &tx,
            "t",
            &["a".into(), "b".into()],
            "now",
        )
        .unwrap();
        assert_eq!(
            tx.query_row(
                "SELECT count(*) FROM receipt WHERE path_admission='admitted'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
            2
        );
        assert_eq!(
            tx.query_row("SELECT count(*) FROM event", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            0
        );
        tx.rollback().unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM event", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM receipt WHERE path_admission='admitted'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod typed_ask_page_tests {
    use super::*;

    #[tokio::test]
    async fn typed_ask_listing_pages_keep_answers_and_schemas() {
        let schema = json!({"type":"object","properties":{"n":{"type":"string"}}});
        let answer = json!({"n":"saved answer"});
        use crate::protocol::{Command, Origin, Request};
        let root = tempfile::tempdir().unwrap();
        let db = crate::storage::DbWorker::open(root.path().join("asks.db"))
            .await
            .unwrap();
        db.call(|db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('sender','/','/a','p','m','0')", [])?;
            Ok(())
        }).await.unwrap();
        let store = crate::control::db::Store::new(
            db,
            std::sync::Arc::new(crate::config::Config::default()),
            root.path().into(),
            "fixture".into(),
        );
        let origin = Origin {
            instance_id: "fixture".into(),
            thread_id: "sender".into(),
            run_id: "run".into(),
            turn_id: "turn".into(),
            execution_id: "shell".into(),
            token: "synthetic".into(),
        };
        let request = |command: &str, args: Value| {
            Request::new(
                format!("fixture.0:{}", uuid::Uuid::new_v4()),
                serde_json::from_value::<Command>(json!({"command":command,"args":args})).unwrap(),
            )
        };
        for _ in 0..2 {
            let ask = store
                .execute(
                    request(
                        "message.ask",
                        json!({"to":"human","text":"x".repeat(512),"answer_schema":schema}),
                    ),
                    Some(origin.clone()),
                )
                .await
                .unwrap()
                .result;
            store
                .execute(
                    request(
                        "message.reply",
                        json!({"message_id":ask["message_id"],"action":"accept","answer":answer}),
                    ),
                    None,
                )
                .await
                .unwrap();
        }
        let list = request(
            "message.list",
            json!({"to":"human","reply_state":"replied","limit":1}),
        );
        let page = store.execute(list, None).await.unwrap().result;
        assert!(
            page["next_cursor"]
                .as_str()
                .is_some_and(|cursor| !cursor.is_empty())
        );
        let next = request(
            "message.list",
            json!({"to":"human","reply_state":"replied","limit":1,"cursor":page["next_cursor"]}),
        );
        let next = store.execute(next, None).await.unwrap().result;
        let first = &page["items"][0];
        let second = &next["items"][0];
        assert_ne!(first["message_id"], second["message_id"]);
        for row in [first, second] {
            assert_eq!(row["answer_schema"], schema);
            assert_eq!(row["reply"]["answer"], answer);
        }
        store.database.shutdown().await.unwrap();
    }
}
