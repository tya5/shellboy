//! Read-only selection projection and revision-qualified runtime pin admission.
use super::*;

struct SelectionRow {
    id: String,
    path: String,
    kind: String,
    protected: bool,
    state: String,
    reason: Option<String>,
    managed: Option<String>,
    source_node_id: Option<String>,
    payload: Option<String>,
}
impl SelectionRow {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            path: row.get(1)?,
            kind: row.get(2)?,
            protected: row.get(3)?,
            state: row.get(4)?,
            reason: row.get(5)?,
            managed: row.get(6)?,
            source_node_id: row.get(7)?,
            payload: row.get(8)?,
        })
    }
}
pub(super) struct SelectionSnapshot {
    pub(super) revision: i64,
    pub(super) selected: Vec<Selected>,
}
pub(super) fn snapshot_selection_tx(
    tx: &Transaction<'_>,
    thread: &str,
    expected_revision: Option<i64>,
    cancel: &CancellationToken,
) -> Result<SelectionSnapshot, StorageError> {
    let revision =
        crate::history::selection_revision(tx, thread, crate::history::ThreadScope::Live)
            .optional()?
            .ok_or_else(|| {
                StorageError::from(ApiError::new(
                    ErrorCode::ThreadNotFound,
                    "Attachment target Thread was not found or was deleted",
                ))
            })?;
    if expected_revision.is_some_and(|expected| expected != revision) {
        return Err(StorageError::from(stale()));
    }
    let mut statement = tx.prepare(
        "SELECT a.id,a.absolute_path,a.input_kind,s.protected,s.state,s.reason,m.id,a.source_node_id,n.payload_json
         FROM attachment_selection s
         JOIN attachment_ref a ON a.id=s.attachment_id
         LEFT JOIN managed_file m ON m.absolute_path=a.absolute_path
         LEFT JOIN node n ON n.id=a.source_node_id
         WHERE s.thread_id=?1
           AND NOT (s.state='excluded' AND COALESCE(s.reason,'')='context_replacement'
                    AND NOT EXISTS(SELECT 1 FROM thread_path p WHERE p.thread_id=s.thread_id AND p.node_id=a.source_node_id)
                    AND n.id IS NOT NULL AND (n.payload_json IS NULL OR n.deleted_reason IS NOT NULL))
           AND NOT EXISTS(SELECT 1 FROM attachment_delivery d WHERE d.node_id=a.source_node_id AND d.thread_id=s.thread_id AND d.status<>'applied')
         ORDER BY s.selected_order,a.id",
    )?;
    let mut selected = Vec::new();
    let mut detached_count = 0;
    for row in statement.query_map([thread], SelectionRow::from_row)? {
        if cancel.is_cancelled() {
            return Err(cancelled().into());
        }
        let SelectionRow {
            id,
            path,
            kind,
            protected,
            state,
            reason,
            managed,
            source_node_id,
            payload,
        } = row?;
        let source_node_id = source_node_id.ok_or_else(|| {
            StorageError::InvalidInput(format!("Attachment {id} source is missing"))
        })?;
        let in_path: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id=?2)",
            params![thread, source_node_id],
            |r| r.get(0),
        )?;
        // Preserve pending context-replacement notices, but do not validate or
        // replay older exclusions whose source is no longer on this path.
        if !in_path && state != "active" && reason.as_deref() != Some("context_replacement") {
            continue;
        }
        let detached = !in_path && reason.as_deref() == Some("context_replacement");
        if detached {
            if detached_count >= DEFAULT_LIST_LIMIT {
                continue;
            }
            detached_count += 1;
        }
        let payload: Value =
            serde_json::from_str(payload.as_deref().unwrap_or("null")).map_err(|e| {
                StorageError::InvalidInput(format!("Invalid attachment source payload: {e}"))
            })?;
        let mut position = None;
        for (index, part) in payload
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if cancel.is_cancelled() {
                return Err(cancelled().into());
            }
            if part.get("type").and_then(Value::as_str) == Some("attachment_ref")
                && part.get("attachment_id").and_then(Value::as_str) == Some(id.as_str())
                && position.replace((index, part)).is_some()
            {
                return Err(StorageError::InvalidInput(format!(
                    "Attachment {id} must have exactly one ordered source reference"
                )));
            }
        }
        let (source_element_index, part) = position.ok_or_else(|| {
            StorageError::InvalidInput(format!(
                "Attachment {id} must have exactly one ordered source reference"
            ))
        })?;
        if !in_path && !detached {
            let pending_human:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE r.target_thread_id=?1 AND r.message_node_id=?2 AND r.state IN ('accepted','held') AND n.kind='user')",params![thread,source_node_id],|r|r.get(0))?;
            if pending_human {
                continue;
            }
            return Err(StorageError::InvalidInput(format!(
                "Attachment {id} source is outside the selected path"
            )));
        }
        let (attach_hash, unreadable_at_attach) = match part.get("content_hash") {
            Some(Value::String(hash)) => (Some(hash.clone()), false),
            Some(Value::Null) => (None, true),
            None => (None, false), // no successful send was available at migration
            Some(_) => {
                return Err(StorageError::InvalidInput(
                    "Invalid attachment content hash".into(),
                ));
            }
        };
        let active = state == "active";
        selected.push(Selected {
            id,
            managed_id: managed,
            source_node_id,
            source_element_index,
            path: PathBuf::from(path),
            kind: if kind == "image" {
                AttachmentKind::Image
            } else {
                AttachmentKind::File
            },
            protected,
            active,
            reason,
            attach_hash,
            unreadable_at_attach,
            detached,
        });
    }
    drop(statement);
    Ok(SelectionSnapshot { revision, selected })
}

pub(super) fn pin_managed_tx(
    tx: &Transaction<'_>,
    thread: &str,
    instance: &str,
    revision: i64,
    pins: &str,
    managed: &str,
) -> Result<(), StorageError> {
    if crate::history::selection_revision(tx, thread, crate::history::ThreadScope::Live)
        .optional()?
        != Some(revision)
    {
        return Err(stale().into());
    }
    if tx.execute(
        "INSERT INTO runtime_pin(id,instance_id,resource_kind,resource_id,generation,created_at)
         SELECT ?1,?2,'managed_file',id,?4,?5 FROM managed_file WHERE id=?3 AND state='ready'",
        params![
            crate::runtime_pin::pin_id(pins, 0),
            instance,
            managed,
            revision,
            now()
        ],
    )? != 1
    {
        return Err(ApiError::new(
            ErrorCode::InvalidState,
            "Managed attachment is not ready; retry after preparation or remove it",
        )
        .into());
    }
    Ok(())
}
