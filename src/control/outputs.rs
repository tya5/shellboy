//! Bounded, transaction-local Outputs effects. Bodies are projected from the committed cut.
use crate::protocol::MAX_EVENT_CHANGES;
use rusqlite::Connection;
use shellboy_protocol::outputs_reply::{
    ArtifactOutputChange, AttachmentOutputChange, OUTPUTS_WINDOW_LIMIT, OutputsChange,
    OutputsPrefix,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

// The other half covers the bounded artifact rows and response envelope.
pub(super) const BASELINE_ATTACHMENT_BYTES: usize = crate::protocol::MAX_FRAME_BYTES / 2;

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
        self.0.keys().map(String::as_str)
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
    let artifacts_truncated = if keys.artifacts.is_empty() {
        None
    } else {
        let mut rows =
            crate::artifacts::outputs_window(db, thread, OUTPUTS_WINDOW_LIMIT + 1).ok()?;
        let truncated = rows.len() > OUTPUTS_WINDOW_LIMIT as usize;
        rows.truncate(OUTPUTS_WINDOW_LIMIT as usize);
        let start = rows.len().saturating_sub(keys.artifacts.len());
        artifacts.extend(rows.into_iter().skip(start).filter_map(|item| {
            (!keys.artifacts.contains(&item.artifact_id))
                .then_some(ArtifactOutputChange::Upsert { item })
        }));
        Some(truncated)
    };
    let mut attachments = Vec::new();
    let attachment_window = if keys.attachments.is_empty() {
        None
    } else {
        // Changes to availability or selection can change the encoded cut,
        // even with stable sort keys. Carry the same ordered prefix as the
        // baseline rather than infer its old byte boundary.
        let payload_budget = remaining.min(BASELINE_ATTACHMENT_BYTES);
        let (rows, state) =
            crate::attachments::outputs_window(db, thread, OUTPUTS_WINDOW_LIMIT, payload_budget)
                .ok()?;
        if payload_budget < BASELINE_ATTACHMENT_BYTES
            && matches!(
                state,
                OutputsPrefix::ByteLimit | OutputsPrefix::FirstRowTooLarge
            )
        {
            return None;
        }
        for id in &keys.attachments {
            if !crate::attachments::output_selection_exists(db, thread, id).ok()? {
                attachments.push(AttachmentOutputChange::Remove {
                    attachment_id: id.clone(),
                });
            }
        }
        attachments.extend(
            rows.into_iter()
                .map(|item| AttachmentOutputChange::Upsert { item }),
        );
        Some(state)
    };
    Some(OutputsChange::Complete {
        artifacts,
        attachments,
        attachment_window,
        artifacts_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::model_fixture::{fixture, rpc};
    use crate::protocol::Command;
    use serde_json::json;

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
