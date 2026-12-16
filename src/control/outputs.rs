//! Bounded, transaction-local Outputs effects. Bodies are projected from the committed cut.
use crate::protocol::MAX_EVENT_CHANGES;
use rusqlite::Connection;
use shellboy_protocol::outputs_reply::{
    ArtifactOutputChange, AttachmentOutputChange, OUTPUTS_WINDOW_LIMIT, OutputsChange,
    OutputsPrefix, OutputsWindow,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

// Operation and Thread IDs may escape sixfold. A cursor is URL-safe base64.
// Size the fixed envelope once, including the longest truncation marker.
pub(super) fn content_budget() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        let token = crate::protocol::MAX_OPAQUE_TOKEN_BYTES;
        let escaped = "\0".repeat(token);
        let empty = OutputsWindow {
            thread_id: escaped.clone(),
            artifacts: vec![],
            attachments: vec![],
            attachment_window: OutputsPrefix::FirstRowTooLarge,
            artifacts_truncated: false,
            change_cursor: "A".repeat(token),
        };
        crate::protocol::MAX_FRAME_BYTES
            - encoded(&crate::protocol::Response::success(escaped, empty))
                .expect("empty Outputs envelope serializes")
    })
}

fn encoded(value: &impl serde::Serialize) -> Option<usize> {
    crate::model::wire_bytes::json_len(value)
        .ok()
        .map(|n| n as usize)
}

fn artifact_prefix(
    db: &Connection,
    thread: &str,
) -> Result<
    (
        Vec<shellboy_protocol::outputs_reply::ArtifactSummary>,
        bool,
        usize,
    ),
    crate::protocol::ApiError,
> {
    let mut rows = crate::artifacts::outputs_window(db, thread, OUTPUTS_WINDOW_LIMIT + 1)?;
    let truncated = rows.len() > OUTPUTS_WINDOW_LIMIT as usize;
    rows.truncate(OUTPUTS_WINDOW_LIMIT as usize);
    let bytes = encoded(&rows).expect("saved artifacts serialize") - 2;
    let remaining = content_budget().checked_sub(bytes).ok_or_else(|| {
        crate::storage::save_error("Saved artifact prefix exceeds the Outputs frame")
    })?;
    Ok((rows, truncated, remaining))
}

pub(super) fn window(
    db: &Connection,
    thread: &str,
    change_cursor: String,
) -> Result<OutputsWindow, crate::protocol::ApiError> {
    let (artifacts, artifacts_truncated, remaining) = artifact_prefix(db, thread)?;
    let mut attachments = Vec::new();
    let attachment_window = crate::attachments::visit_outputs_prefix(
        db,
        thread,
        OUTPUTS_WINDOW_LIMIT,
        remaining,
        |item| {
            attachments.push(item);
            true
        },
    )?
    .expect("baseline visitor never stops");
    Ok(OutputsWindow {
        thread_id: thread.into(),
        artifacts,
        artifacts_truncated,
        attachments,
        attachment_window,
        change_cursor,
    })
}

#[derive(Clone, Debug, Default)]
struct Keys {
    artifacts: BTreeSet<String>,
    attachments: BTreeSet<String>,
    lost: bool,
    prior_prefix: Option<BTreeSet<String>>,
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
            "SELECT a.id FROM json_each(?1) p
             CROSS JOIN attachment_ref a INDEXED BY attachment_ref_path ON a.absolute_path=p.value
             CROSS JOIN attachment_selection s ON s.thread_id=?2 AND s.attachment_id=a.id
             LIMIT ?3",
        )?;
        let paths = serde_json::to_string(paths).expect("paths serialize");
        for thread in audience {
            let rows = stmt.query_map(
                rusqlite::params![paths, thread, (MAX_EVENT_CHANGES + 1) as i64],
                |row| row.get(0),
            )?;
            for id in rows {
                result.attachment(&thread, id?);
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

    pub(super) fn capture_affected_prefixes(&mut self, db: &Connection) {
        let affected: Vec<_> = self.threads().map(str::to_owned).collect();
        for thread in affected {
            self.capture_prefix(db, &thread);
        }
    }

    pub(crate) fn capture_prefix(&mut self, db: &Connection, thread: &str) {
        let keys = self.0.entry(thread.into()).or_default();
        if keys.prior_prefix.is_some() || keys.lost {
            return;
        }
        let Ok((_, _, remaining)) = artifact_prefix(db, thread) else {
            return;
        };
        let mut ids = BTreeSet::new();
        if crate::attachments::visit_outputs_prefix(
            db,
            thread,
            OUTPUTS_WINDOW_LIMIT,
            remaining,
            |item| {
                ids.insert(item.row.attachment_id);
                true
            },
        )
        .is_ok()
        {
            keys.prior_prefix = Some(ids);
        }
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

    pub(super) fn threads(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter(|(_, k)| k.lost || !k.artifacts.is_empty() || !k.attachments.is_empty())
            .map(|(id, _)| id.as_str())
    }

    pub(super) fn offer(
        &self,
        db: &Connection,
        thread: &str,
        remaining: usize,
    ) -> Option<OutputsChange> {
        let keys = self.0.get(thread)?;
        Some(project(db, thread, keys, remaining).unwrap_or(OutputsChange::Lost))
    }
}

fn project(db: &Connection, thread: &str, keys: &Keys, remaining: usize) -> Option<OutputsChange> {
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
    // With k possibly displaced rows, unchanged entrants can only be among the
    // final k rows of the committed first window. Re-sending an unchanged row is
    // harmless; do not guess a tombstone for a row displaced by sort order.
    let (rows, truncated, prefix_bytes) = artifact_prefix(db, thread).ok()?;
    let artifacts_truncated = if keys.artifacts.is_empty() {
        None
    } else {
        let start = rows.len().saturating_sub(keys.artifacts.len());
        artifacts.extend(rows.into_iter().skip(start).filter_map(|item| {
            (!keys.artifacts.contains(&item.artifact_id))
                .then_some(ArtifactOutputChange::Upsert { item })
        }));
        Some(truncated)
    };
    let mut left = remaining.checked_sub(encoded(&artifacts)?)?;
    let mut attachments = Vec::new();
    let mut unobserved = keys.attachments.clone();
    let mut push = |change| {
        let Some(bytes) = encoded(&change) else {
            return false;
        };
        let Some(rest) = left.checked_sub(bytes + 1) else {
            return false;
        };
        left = rest;
        attachments.push(change);
        true
    };
    let mut prefix_members = BTreeSet::new();
    let attachment_window = crate::attachments::visit_outputs_prefix(
        db,
        thread,
        OUTPUTS_WINDOW_LIMIT,
        prefix_bytes,
        |item| {
            // Without a pre-mutation cut, every committed prefix member may be an
            // entrant. Do not omit one on the assumption that the client has it.
            let id = &item.row.attachment_id;
            prefix_members.insert(id.clone());
            if keys.attachments.contains(id)
                || keys
                    .prior_prefix
                    .as_ref()
                    .is_some_and(|before| before.contains(id))
            {
                return true;
            }
            push(AttachmentOutputChange::Upsert {
                item,
                in_prefix: true,
            })
        },
    )
    .ok()??;
    if !crate::attachments::output_items(db, thread, &keys.attachments, |item| {
        unobserved.remove(&item.row.attachment_id);
        let in_prefix = prefix_members.contains(&item.row.attachment_id);
        push(AttachmentOutputChange::Upsert { item, in_prefix })
    })
    .ok()?
    {
        return None;
    }
    for id in &unobserved {
        if !push(AttachmentOutputChange::Remove {
            attachment_id: id.clone(),
        }) {
            return None;
        }
    }
    Some(OutputsChange::Complete {
        artifacts,
        attachments,
        attachment_window: Some(attachment_window),
        attachment_prefix_len: Some(prefix_members.len() as u32),
        artifacts_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::model_fixture::{fixture, rpc};
    use crate::protocol::Command;
    use serde_json::json;

    #[test]
    fn outputs_content_budget_reserves_the_worst_encoded_envelope() {
        use crate::protocol::{MAX_FRAME_BYTES, MAX_OPAQUE_TOKEN_BYTES, Response};
        let id = "\u{1f}".repeat(MAX_OPAQUE_TOKEN_BYTES);
        for marker in [
            OutputsPrefix::Complete,
            OutputsPrefix::RowLimit,
            OutputsPrefix::ByteLimit,
            OutputsPrefix::FirstRowTooLarge,
        ] {
            let used = encoded(&Response::success(
                &id,
                OutputsWindow {
                    thread_id: id.clone(),
                    artifacts: vec![],
                    attachments: vec![],
                    attachment_window: marker,
                    artifacts_truncated: false,
                    change_cursor: "_".repeat(MAX_OPAQUE_TOKEN_BYTES),
                },
            ))
            .unwrap();
            assert!(used + content_budget() <= MAX_FRAME_BYTES);
            if marker == OutputsPrefix::FirstRowTooLarge {
                assert_eq!(used + content_budget(), MAX_FRAME_BYTES);
            }
        }
    }

    #[tokio::test]
    async fn retention_charges_only_matching_keys_in_the_armed_thread() {
        let (root, owner, control, _, model) = fixture().await;
        let make = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let armed = rpc(&control, make()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let other = rpc(&control, make()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let paths: Vec<_> = (0..=MAX_EVENT_CHANGES)
            .map(|i| root.path().join(format!("attachment-{i}")))
            .collect();
        let add = |thread: &str, paths: &[std::path::PathBuf]| {
            Command::AttachmentAdd(
                serde_json::from_value(
                    json!({"thread_id": thread, "paths": paths, "kind": "file"}),
                )
                .unwrap(),
            )
        };
        let mut last = None;
        for path in &paths {
            last = Some(rpc(&control, add(&armed, std::slice::from_ref(path))).await);
        }
        let last = last.unwrap()[0]["attachment_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let unrelated = root.path().join("other-only");
        rpc(&control, add(&other, std::slice::from_ref(&unrelated))).await;
        control
            .store
            .database
            .call(move |db| {
                let audience = HashSet::from([armed.clone()]);
                let scope = |paths| Batch::for_retention(db, audience.clone(), &paths);
                let unrelated = scope(HashSet::from([unrelated.to_string_lossy().into_owned()]))?;
                assert!(unrelated.0.is_empty());
                let matched = scope(HashSet::from([paths
                    .last()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()]))?;
                assert_eq!(matched.0[&armed].attachments, BTreeSet::from([last]));
                assert!(!matched.0[&armed].lost);
                let overflow = scope(
                    paths
                        .into_iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect(),
                )?;
                assert!(overflow.0[&armed].lost);
                Ok(())
            })
            .await
            .unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
    }
}
