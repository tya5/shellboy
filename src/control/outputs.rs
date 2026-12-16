//! Bounded, transaction-local Outputs effects. Bodies are projected from the committed cut.
use crate::protocol::MAX_EVENT_CHANGES;
use rusqlite::Connection;
use shellboy_protocol::outputs_reply::{
    ArtifactOutputChange, AttachmentOutputChange, OUTPUTS_WINDOW_LIMIT, OutputsChange,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Debug, Default)]
struct Keys {
    artifacts: BTreeSet<String>,
    attachments: BTreeSet<String>,
    lost: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Batch(BTreeMap<String, Keys>, pub(super) Option<Vec<u64>>);

impl Batch {
    pub(super) fn for_retention(
        db: &Connection,
        audience: HashSet<String>,
        paths: &HashSet<String>,
    ) -> rusqlite::Result<Self> {
        let mut result = Self::default();
        if audience.is_empty() || paths.is_empty() {
            return Ok(result);
        }
        let mut stmt = db.prepare(
            "SELECT s.attachment_id, a.absolute_path
             FROM attachment_selection s INDEXED BY attachment_page_order
             CROSS JOIN attachment_ref a ON a.id=s.attachment_id
             WHERE s.thread_id=?1 ORDER BY s.selected_order,s.attachment_id LIMIT ?2",
        )?;
        for thread in audience {
            let rows = stmt.query_map(
                rusqlite::params![thread, (MAX_EVENT_CHANGES + 1) as i64],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )?;
            for (index, row) in rows.enumerate() {
                if index == MAX_EVENT_CHANGES {
                    result.lose(&thread);
                    break;
                }
                let (id, path) = row?;
                if paths.contains(&path) {
                    result.attachment(&thread, id);
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn source(
        &mut self,
        db: &Connection,
        thread: &str,
        source: &str,
    ) -> rusqlite::Result<()> {
        if self.0.get(thread).is_some_and(|keys| keys.lost) {
            return Ok(());
        }
        let mut stmt = db.prepare(
            "SELECT a.id FROM attachment_ref a INDEXED BY attachment_source
             CROSS JOIN attachment_selection s ON s.thread_id=?1 AND s.attachment_id=a.id
             WHERE a.source_node_id=?2 LIMIT ?3",
        )?;
        let ids = stmt.query_map(
            rusqlite::params![thread, source, (MAX_EVENT_CHANGES + 1) as i64],
            |row| row.get(0),
        )?;
        for id in ids {
            self.attachment(thread, id?);
        }
        Ok(())
    }

    pub(super) fn artifact(&mut self, thread: &str, id: String) {
        self.record(thread, id, true);
    }

    pub(crate) fn attachment(&mut self, thread: &str, id: String) {
        self.record(thread, id, false);
    }

    fn record(&mut self, thread: &str, id: String, artifact: bool) {
        let keys = self.0.entry(thread.into()).or_default();
        if keys.lost {
            return;
        }
        if artifact {
            keys.artifacts.insert(id);
        } else {
            keys.attachments.insert(id);
        }
        if keys.artifacts.len() + keys.attachments.len() > MAX_EVENT_CHANGES {
            *keys = Keys {
                lost: true,
                ..Keys::default()
            };
        }
    }

    pub(crate) fn lose(&mut self, thread: &str) {
        self.0.insert(
            thread.into(),
            Keys {
                lost: true,
                ..Keys::default()
            },
        );
    }

    pub(super) fn threads(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub(super) fn offer(&self, db: &Connection, thread: &str) -> Option<OutputsChange> {
        let keys = self.0.get(thread)?;
        Some(project(db, thread, keys).unwrap_or(OutputsChange::Lost))
    }
}

fn project(db: &Connection, thread: &str, keys: &Keys) -> Option<OutputsChange> {
    if keys.lost {
        return None;
    }
    let mut artifacts = Vec::new();
    for id in &keys.artifacts {
        artifacts.push(match crate::artifacts::output_item(db, thread, id).ok()? {
            Some(item) => ArtifactOutputChange::Upsert { item },
            None => ArtifactOutputChange::Remove {
                artifact_id: id.clone(),
            },
        });
    }
    let mut exact = crate::attachments::output_items(db, thread, &keys.attachments)
        .ok()?
        .into_iter()
        .map(|item| (item.row.attachment_id.clone(), item))
        .collect::<BTreeMap<_, _>>();
    let mut attachments = Vec::new();
    for id in &keys.attachments {
        attachments.push(match exact.remove(id) {
            Some(item) => AttachmentOutputChange::Upsert { item },
            None => AttachmentOutputChange::Remove {
                attachment_id: id.clone(),
            },
        });
    }
    // With k possibly displaced rows, unchanged entrants can only be among the
    // final k rows of the committed first window. Re-sending an unchanged row is
    // harmless; do not guess a tombstone for a row displaced by sort order.
    if !keys.artifacts.is_empty() {
        let rows = crate::artifacts::outputs_window(db, thread, OUTPUTS_WINDOW_LIMIT).ok()?;
        let start = rows.len().saturating_sub(keys.artifacts.len());
        artifacts.extend(rows.into_iter().skip(start).filter_map(|item| {
            (!keys.artifacts.contains(&item.artifact_id))
                .then_some(ArtifactOutputChange::Upsert { item })
        }));
    }
    let removed = attachments
        .iter()
        .filter(|change| matches!(change, AttachmentOutputChange::Remove { .. }))
        .count();
    if removed != 0 {
        let rows = crate::attachments::outputs_window(db, thread, OUTPUTS_WINDOW_LIMIT).ok()?;
        // If all rows fit before the removals, the reader already has every
        // unchanged survivor. A shortened window can still need refill when
        // the removal batch was large enough to expose previously hidden rows.
        let start = if rows.len() + removed > OUTPUTS_WINDOW_LIMIT as usize {
            rows.len().saturating_sub(removed)
        } else {
            rows.len()
        };
        attachments.extend(rows.into_iter().skip(start).filter_map(|item| {
            (!keys.attachments.contains(&item.row.attachment_id))
                .then_some(AttachmentOutputChange::Upsert { item })
        }));
    }
    Some(OutputsChange::Complete {
        artifacts,
        attachments,
    })
}
