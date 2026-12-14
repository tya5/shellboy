//! Read-only selection projection and revision-qualified runtime pin admission.
use super::*;
use std::collections::HashMap;

struct SelectionRow {
    id: String,
    path: String,
    kind: String,
    protected: bool,
    state: String,
    reason: Option<String>,
    managed: Option<String>,
    source_node_id: Option<String>,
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
        })
    }
}
struct SourceProjection {
    in_path: bool,
    pending_delivery: bool,
    pending_human: bool,
    reclaimed: bool,
    // Loaded only if a selected reference actually uses this source.
    slots: Option<HashMap<String, Option<SourceSlot>>>,
}

struct SourceSlot {
    index: usize,
    hash: Option<Value>,
}

fn decode_slots(
    payload: Option<String>,
    cancel: &CancellationToken,
) -> Result<HashMap<String, Option<SourceSlot>>, StorageError> {
    if cancel.is_cancelled() {
        return Err(cancelled().into());
    }
    let payload: Value =
        serde_json::from_str(payload.as_deref().unwrap_or("null")).map_err(|e| {
            StorageError::InvalidInput(format!("Invalid attachment source payload: {e}"))
        })?;
    let mut slots = HashMap::new();
    for (index, part) in payload["content"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if cancel.is_cancelled() {
            return Err(cancelled().into());
        }
        if part["type"] == "attachment_ref"
            && let Some(id) = part["attachment_id"].as_str()
        {
            // Keep corruption scoped to the selected ID, as before.
            slots
                .entry(id.to_owned())
                .and_modify(|slot| *slot = None)
                .or_insert_with(|| {
                    Some(SourceSlot {
                        index,
                        hash: part.get("content_hash").cloned(),
                    })
                });
        }
    }
    Ok(slots)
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
        "SELECT a.id,a.absolute_path,a.input_kind,s.protected,s.state,s.reason,m.id,a.source_node_id
         FROM attachment_selection s
         JOIN attachment_ref a ON a.id=s.attachment_id
         LEFT JOIN managed_file m ON m.absolute_path=a.absolute_path
         WHERE s.thread_id=?1
         ORDER BY s.selected_order,a.id",
    )?;
    let mut source_query = tx.prepare(
        "SELECT EXISTS(SELECT 1 FROM thread_path p WHERE p.thread_id=?1 AND p.node_id=?2),
                EXISTS(SELECT 1 FROM attachment_delivery d WHERE d.node_id=?2 AND d.thread_id=?1 AND d.status<>'applied'),
                EXISTS(SELECT 1 FROM receipt r JOIN node n ON n.id=r.message_node_id
                       WHERE r.target_thread_id=?1 AND r.message_node_id=?2 AND r.state IN ('accepted','held') AND n.kind='user'),
                EXISTS(SELECT 1 FROM node n WHERE n.id=?2 AND (n.payload_json IS NULL OR n.deleted_reason IS NOT NULL))",
    )?;
    let mut payload_query = tx.prepare("SELECT payload_json FROM node WHERE id=?1")?;
    let mut sources = HashMap::new();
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
        } = row?;
        let source_node_id = source_node_id.ok_or_else(|| {
            StorageError::InvalidInput(format!("Attachment {id} source is missing"))
        })?;
        let source = match sources.entry(source_node_id.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                source_query.query_row(params![thread, source_node_id], |row| {
                    Ok(SourceProjection {
                        in_path: row.get(0)?,
                        pending_delivery: row.get(1)?,
                        pending_human: row.get(2)?,
                        reclaimed: row.get(3)?,
                        slots: None,
                    })
                })?,
            ),
        };
        let detached = !source.in_path && reason.as_deref() == Some("context_replacement");
        if source.pending_delivery
            || (!source.in_path && state != "active" && !detached)
            || (detached && state == "excluded" && source.reclaimed)
        {
            continue;
        }
        if detached {
            if detached_count >= DEFAULT_LIST_LIMIT {
                continue;
            }
            detached_count += 1;
        }
        if source.slots.is_none() {
            let payload = payload_query
                .query_row([&source_node_id], |row| row.get::<_, Option<String>>(0))
                .optional()?
                .flatten();
            source.slots = Some(decode_slots(payload, cancel)?);
        }
        let slot = source
            .slots
            .as_ref()
            .unwrap()
            .get(&id)
            .and_then(Option::as_ref)
            .ok_or_else(|| {
                StorageError::InvalidInput(format!(
                    "Attachment {id} must have exactly one ordered source reference"
                ))
            })?;
        if !source.in_path && !detached {
            if source.pending_human {
                continue;
            }
            return Err(StorageError::InvalidInput(format!(
                "Attachment {id} source is outside the selected path"
            )));
        }
        let (attach_hash, unreadable_at_attach) = match &slot.hash {
            Some(Value::String(hash)) => (Some(hash.clone()), false),
            Some(Value::Null) => (None, true),
            None => (None, false), // no successful send was available at migration
            Some(_) => {
                return Err(StorageError::InvalidInput(
                    "Invalid attachment content hash".into(),
                ));
            }
        };
        let source_element_index = slot.index;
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
