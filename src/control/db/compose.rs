//! Owner-side durable compose state. Call within the command's receipt transaction.
use super::{error, sql_error};
use crate::shared::draft::{DraftSnapshot, UiAttachment};
use crate::{
    control::submission_retention,
    history::{self, ThreadScope},
    protocol::{
        DraftGetArgs, DraftListArgs, DraftListFilters, DraftListKind, DraftListPage, DraftRecord,
        DraftSaveArgs, ErrorCode, PageCursor, RecordPage,
    },
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use shellboy_protocol::draft::DraftAnchorRefusal;
use std::path::PathBuf;

pub(super) fn save(
    tx: &Transaction<'_>,
    args: &DraftSaveArgs,
    draft_bytes: u64,
    now: &str,
) -> super::Result<Option<DraftAnchorRefusal>> {
    let DraftSaveArgs {
        thread_id: thread,
        expected_source_message,
        expected_thread_revision,
        draft,
        anchor,
        follow_tail,
    } = args;
    let revision = history::selection_revision(tx, thread, ThreadScope::Live)
        .optional()
        .map_err(sql_error)?
        .ok_or_else(|| {
            error(
                ErrorCode::TargetUnavailable,
                "Draft Thread is not available",
            )
        })?;
    if expected_thread_revision
        .is_some_and(|expected| u64::try_from(revision).ok() != Some(expected))
    {
        return Err(crate::protocol::ApiError::precondition_changed(
            "thread_revision",
            Some(serde_json::json!(revision)),
            "Selected history changed",
        ));
    }
    if let Some(message) = expected_source_message {
        let present: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM thread_path p JOIN node n ON n.id=p.node_id
             WHERE p.thread_id=?1 AND n.id=?2 AND n.deleted_reason IS NULL
               AND n.kind IN ('user','user_message','message') AND json_extract(n.payload_json,'$.role')='user')",
            params![thread, message], |row| row.get(0),
        ).map_err(sql_error)?;
        if !present {
            return Err(crate::protocol::ApiError::precondition_changed(
                "source_message",
                Some(Value::Null),
                "Original user request is unavailable",
            ));
        }
    }
    let anchor_expired = match (follow_tail, anchor.node_id.as_deref()) {
        (false, Some(node)) => tx
            .query_row(
                history::SELECTED_NODE_ORDINAL_SQL,
                params![thread, node],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(sql_error)?
            .is_none(),
        _ => false,
    };
    crate::draft::validate_positions(draft, draft_bytes)?;
    let revision = i64::try_from(draft.revision)
        .map_err(|_| error(ErrorCode::InvalidArgument, "Draft revision is out of range"))?;
    let offset = i64::try_from(anchor.char_offset)
        .map_err(|_| error(ErrorCode::InvalidArgument, "Anchor offset is out of range"))?;
    let body = serde_json::to_string(draft)
        .map_err(|_| error(ErrorCode::InvalidArgument, "Draft cannot be encoded"))?;
    if body.len() > crate::protocol::MAX_FRAME_BYTES {
        return Err(error(
            ErrorCode::InputLimit,
            "Draft exceeds the input budget",
        ));
    }
    let saved: Option<(Option<String>, i64, String)> = tx
        .query_row(
            "SELECT thread_id,revision,state FROM draft WHERE id=?1",
            [&draft.draft_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(sql_error)?;
    if saved.is_some_and(|(owner, old_revision, state)| {
        owner.as_deref() != Some(thread.as_str()) || old_revision > revision || state != "editing"
    }) {
        return Err(error(
            ErrorCode::OperationConflict,
            "Draft revision changed",
        ));
    }
    let fence = submission_retention::fence("?1", "?3", "?2");
    let updated = tx
        .execute(
            &format!(
                "INSERT INTO draft(id,thread_id,revision,body_json,state,updated_at)
                 SELECT ?1,?2,?3,?4,'editing',?5 WHERE NOT {fence}
                 ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,
                    body_json=excluded.body_json,updated_at=excluded.updated_at"
            ),
            params![draft.draft_id, thread, revision, body, now],
        )
        .map_err(sql_error)?;
    if updated == 0 {
        return Err(error(
            ErrorCode::OperationConflict,
            "Draft revision was already submitted",
        )
        .details(serde_json::json!({"reason":"draft_revision_submitted"})));
    }
    if anchor_expired {
        return Ok(Some(DraftAnchorRefusal::CursorExpired));
    }
    tx.execute(
        "INSERT INTO view_state(thread_id,anchor_node_id,anchor_offset,follow_tail)
         VALUES(?1,?2,?3,?4) ON CONFLICT(thread_id) DO UPDATE SET
         anchor_node_id=excluded.anchor_node_id,anchor_offset=excluded.anchor_offset,
         follow_tail=excluded.follow_tail",
        params![thread, anchor.node_id, offset, follow_tail],
    )
    .map_err(sql_error)?;
    Ok(None)
}

pub(super) fn get(
    tx: &Transaction<'_>,
    args: &DraftGetArgs,
) -> super::Result<crate::protocol::DraftState> {
    if let Some(operation) = &args.operation_id {
        let record = tx
            .query_row(
                &format!(
                    "{SUBMITTED} AND client_operation_id=?1 AND (?2 IS NULL OR target_thread_id=?2)"
                ),
                params![operation, args.thread_id],
                submitted_row,
            )
            .optional()
            .map_err(sql_error)?
            .map(|(_, _, record)| record)
            .ok_or_else(|| error(ErrorCode::TargetUnavailable, "Submitted draft not found"))?;
        let DraftRecord::Submitted { thread_id, .. } = &record else {
            unreachable!()
        };
        let selection_revision = live_selection(tx, thread_id)?;
        return Ok(crate::protocol::DraftState {
            selection_revision,
            draft: None,
            view: None,
            record: Some(record),
        });
    }
    let thread = args
        .thread_id
        .as_deref()
        .ok_or_else(|| error(ErrorCode::InvalidArgument, "Missing draft Thread"))?;
    let selection_revision = live_selection(tx, thread)?;
    let fence = submission_retention::fence("current.id", "current.revision", "?1");
    let body: Option<String> = tx.query_row(
        &format!("SELECT body_json FROM draft current WHERE state='editing' AND thread_id=?1 AND NOT {fence} ORDER BY updated_at DESC,id DESC LIMIT 1"),
        [thread],
        |row| row.get(0),
    ).optional().map_err(sql_error)?;
    let draft = body
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| error(ErrorCode::InvalidState, "Saved draft is malformed"))?;
    let view = tx
        .query_row(
            "SELECT anchor_node_id,anchor_offset,follow_tail FROM view_state WHERE thread_id=?1",
            [thread],
            |row| {
                Ok(crate::protocol::DraftView {
                    anchor: crate::shared::draft::ViewAnchor {
                        node_id: row.get(0)?,
                        char_offset: usize::try_from(row.get::<_, i64>(1)?)
                            .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, -1))?,
                    },
                    follow_tail: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(sql_error)?;
    Ok(crate::protocol::DraftState {
        selection_revision,
        draft,
        view,
        record: None,
    })
}

fn live_selection(tx: &Transaction<'_>, thread: &str) -> super::Result<u64> {
    history::selection_revision(tx, thread, ThreadScope::Live)
        .optional()
        .map_err(sql_error)?
        .map(|revision| revision as u64)
        .ok_or_else(|| {
            error(
                ErrorCode::TargetUnavailable,
                "Draft Thread is not available",
            )
        })
}

// Acceptance writes one body-free binding into the operation's receipt in the
// same transaction as the submitted copy, and the receipt outlives the copy's
// collection. The unique client_operation_id makes it the only record source.
const SUBMITTED: &str = "SELECT created_at,client_operation_id,
       json_extract(result_json,'$.draft_submission.source_draft_id'),
       json_extract(result_json,'$.draft_submission.source_revision'),
       message_node_id,target_thread_id
  FROM receipt WHERE json_extract(result_json,'$.draft_submission.operation_id')=client_operation_id
   AND json_extract(result_json,'$.draft_submission.message_id')=message_node_id";

type DraftRow = (String, String, DraftRecord);
fn submitted_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DraftRow> {
    let operation_id: String = row.get(1)?;
    let revision: i64 = row.get(3)?;
    let source_revision = u64::try_from(revision)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(3, revision))?;
    Ok((
        row.get(0)?,
        operation_id.clone(),
        DraftRecord::Submitted {
            draft_id: super::DraftSubmission::id_for_operation(&operation_id),
            thread_id: row.get(5)?,
            operation_id,
            source_draft_id: row.get(2)?,
            source_revision,
            message_id: row.get(4)?,
        },
    ))
}

pub(super) fn list(tx: &Transaction<'_>, args: &DraftListArgs) -> super::Result<DraftListPage> {
    let filters = DraftListFilters {
        thread_id: args.thread_id.clone(),
        kind: args.kind,
    };
    if let (DraftListKind::Submitted, Some(thread)) = (args.kind, &args.thread_id) {
        history::selection_revision(tx, thread, ThreadScope::Live)
            .optional()
            .map_err(sql_error)?
            .ok_or_else(|| {
                error(
                    ErrorCode::TargetUnavailable,
                    "Draft Thread is not available",
                )
            })?;
    }
    let scope = "draft.list";
    let filter = serde_json::to_string(&filters).expect("draft list filter is serializable");
    let boundary: Option<(String, String)> = args
        .cursor
        .as_deref()
        .map(|token| {
            let cursor = PageCursor::decode_live(token, scope, &filter, 0, None)?;
            serde_json::from_str(&cursor.last_sort_key)
                .map_err(|_| error(ErrorCode::CursorExpired, "Invalid draft list cursor"))
        })
        .transpose()?;
    let (time, key) = boundary.unzip();
    let count = i64::from(args.limit) + 1;
    let mut rows = (|| -> rusqlite::Result<Vec<DraftRow>> {
        match args.kind {
            DraftListKind::Restorable => {
                let fence = submission_retention::fence(
                    "json_extract(current.body_json,'$._submission.source_draft_id')",
                    "json_extract(current.body_json,'$._submission.source_revision')",
                    "COALESCE(current.thread_id,?1)",
                );
                tx.prepare(&format!("SELECT updated_at,id,json_extract(body_json,'$.kind'),json_extract(body_json,'$.source_message_id'),substr(json_extract(body_json,'$.text'),1,80) FROM draft current WHERE state IN ('archived','submitting') AND (thread_id IS NULL OR (thread_id=?1 AND EXISTS(SELECT 1 FROM thread t WHERE t.id=current.thread_id AND t.deleted_at IS NULL))) AND (state<>'submitting' OR NOT {fence}) AND (?2 IS NULL OR (updated_at,id)<(?2,?3)) ORDER BY updated_at DESC,id DESC LIMIT ?4"))?
                    .query_map(params![args.thread_id,time,key,count], |row| {
                        let id: String = row.get(1)?;
                        let record = if row.get::<_, Option<String>>(2)?.as_deref() == Some("cancelled_message") {
                            DraftRecord::Cancelled { draft_id: id.clone(), source_message_id: row.get(3)? }
                        } else {
                            DraftRecord::Unconfirmed { draft_id: id.clone(), excerpt: row.get::<_, Option<String>>(4)?.unwrap_or_default() }
                        };
                        Ok((row.get(0)?,id,record))
                    })?.collect()
            }
            DraftListKind::Submitted => {
                tx.prepare(&format!("{SUBMITTED} AND target_thread_id=?1 AND (?2 IS NULL OR (created_at,client_operation_id)<(?2,?3)) ORDER BY created_at DESC,client_operation_id DESC LIMIT ?4"))?
                    .query_map(params![args.thread_id,time,key,count], submitted_row)?.collect()
            }
        }
    })().map_err(sql_error)?;
    let next_cursor = if rows.len() > args.limit as usize {
        rows.pop();
        let (time, id, _) = rows.last().expect("validated positive page limit");
        Some(
            PageCursor {
                version: 2,
                scope: scope.into(),
                filter,
                last_sort_key: serde_json::to_string(&(time, id))
                    .expect("draft list key is serializable"),
                watermark: 0,
                revision: 0,
                encoding: None,
            }
            .encode()?,
        )
    } else {
        None
    };
    Ok(RecordPage::new(
        args.limit,
        filters,
        rows.into_iter().map(|(_, _, record)| record).collect(),
        next_cursor,
    ))
}

pub(super) fn restore_archive(
    tx: &Transaction<'_>,
    id: &str,
    draft_bytes: u64,
) -> super::Result<crate::shared::draft::DraftSnapshot> {
    let submission_fence = crate::control::submission_retention::fence(
        "json_extract(current.body_json,'$._submission.source_draft_id')",
        "json_extract(current.body_json,'$._submission.source_revision')",
        "current.thread_id",
    );
    let value=tx.query_row(&format!("SELECT body_json FROM draft current WHERE id=?1 AND state IN ('archived','submitting') AND (current.thread_id IS NULL OR EXISTS(SELECT 1 FROM thread t WHERE t.id=current.thread_id AND t.deleted_at IS NULL)) AND (state<>'submitting' OR NOT {submission_fence})"),[id],|r|r.get::<_,String>(0)).optional().map_err(sql_error)?.ok_or_else(||error(ErrorCode::TargetUnavailable,"Restorable draft not found"))?;
    let value: Value = serde_json::from_str(&value)
        .map_err(|_| error(ErrorCode::InvalidState, "Archived draft is malformed"))?;
    let snapshot = if value["kind"] == "cancelled_message" {
        let source = value["source_message_id"]
            .as_str()
            .ok_or_else(|| error(ErrorCode::InvalidState, "Archived source is missing"))?;
        let (text, attachments) = restore_source(tx, source, draft_bytes)?;
        let operation = value["source_operation_id"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let frozen=tx.query_row("SELECT body_json FROM draft WHERE state='submitted' AND json_extract(body_json,'$._submission.operation_id')=?1 LIMIT 1",[operation],|row|row.get::<_,String>(0)).optional().map_err(sql_error)?;
        let mut snapshot = frozen
            .and_then(|body| serde_json::from_str::<DraftSnapshot>(&body).ok())
            .filter(|snapshot| snapshot.text == text)
            .unwrap_or_default();
        snapshot.text = text;
        snapshot.cursor = snapshot.text.len();
        snapshot.attachments = attachments;
        snapshot.edit = None;
        snapshot.literal_paste = true;
        snapshot
    } else {
        serde_json::from_value::<DraftSnapshot>(value)
            .map_err(|_| error(ErrorCode::InvalidState, "Frozen draft is malformed"))?
    };
    crate::draft::validate_positions(&snapshot, draft_bytes)?;
    crate::draft::decode(&snapshot.text, snapshot.attachments.clone())?;
    Ok(snapshot)
}

fn restore_source(
    tx: &Transaction<'_>,
    node_id: &str,
    limit: u64,
) -> super::Result<(String, Vec<UiAttachment>)> {
    let body: Option<Option<String>> = tx
        .query_row(
            "SELECT payload_json FROM node WHERE id=?1",
            [&node_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_error)?;
    let Some(Some(body)) = body else {
        return Err(error(
            ErrorCode::OutputExpired,
            "Saved request source expired; its pending snapshot cannot be reconstructed",
        ));
    };
    let payload: Value = serde_json::from_str(&body)
        .map_err(|_| error(ErrorCode::InvalidState, "Saved request is malformed"))?;
    let attachments=tx.prepare("SELECT id,CASE WHEN ownership='external' THEN absolute_path END,input_kind FROM attachment_ref WHERE source_node_id=?1 ORDER BY id").map_err(sql_error)?.query_map([node_id],|r|Ok(UiAttachment{id:r.get(0)?,path:r.get::<_,Option<String>>(1)?.map(PathBuf::from),kind:r.get(2)?,state:"saved source; revalidated on send".into(),position:None})).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
    let (text, attachments) = crate::draft::restore(&payload, attachments, false)?;
    if text.len() as u64 > limit {
        return Err(error(
            ErrorCode::InputLimit,
            "Saved request exceeds current draft limit; no text was truncated",
        ));
    }
    Ok((text, attachments))
}
