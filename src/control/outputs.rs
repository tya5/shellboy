//! Bounded, transaction-local Outputs effects. Bodies are projected from the committed cut.
use crate::protocol::{MAX_EVENT_CHANGES, MAX_PAGE_CURSOR_BYTES};
use rusqlite::Connection;
use shellboy_protocol::outputs_reply::{
    ArtifactOutputChange, AttachmentOutputChange, OUTPUTS_WINDOW_LIMIT, OutputsChange,
    OutputsPrefix, OutputsWindow,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

// Operation and Thread IDs may escape sixfold. A cursor is URL-safe base64.
// Size the fixed envelope once, including both continuation tokens and the longest compatible marker.
pub(super) fn content_budget() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| {
        let token = crate::protocol::MAX_OPAQUE_TOKEN_BYTES;
        let escaped = "\0".repeat(token);
        let empty = OutputsWindow {
            thread_id: escaped.clone(),
            artifacts: vec![],
            attachments: vec![],
            attachment_window: OutputsPrefix::ByteLimit,
            artifacts_truncated: false,
            artifact_next_cursor: Some("A".repeat(MAX_PAGE_CURSOR_BYTES)),
            attachment_next_cursor: Some("A".repeat(MAX_PAGE_CURSOR_BYTES)),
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
    let artifact_next_cursor = artifacts_truncated
        .then(|| {
            crate::artifacts::thread_list_cursor(
                thread,
                artifacts
                    .last()
                    .expect("truncated artifact prefix is nonempty"),
            )
        })
        .transpose()?;
    let attachment_next_cursor = if attachment_window == OutputsPrefix::Complete {
        None
    } else {
        attachments
            .last()
            .map(|last| crate::attachments::outputs_list_cursor(db, thread, last))
            .transpose()?
    };
    Ok(OutputsWindow {
        thread_id: thread.into(),
        artifacts,
        artifacts_truncated,
        attachments,
        attachment_window,
        artifact_next_cursor,
        attachment_next_cursor,
        change_cursor,
    })
}

#[derive(Clone, Debug, Default)]
struct Keys {
    artifacts: BTreeSet<String>,
    attachments: BTreeSet<String>,
    lost: bool,
    tombstone_order: BTreeMap<String, i64>,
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

    pub(crate) fn attachment_tombstone(&mut self, thread: &str, id: String, order: i64) {
        self.attachment(thread, id.clone());
        if let Some(keys) = self.0.get_mut(thread).filter(|keys| !keys.lost) {
            keys.tombstone_order.insert(id, order);
        }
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
        let removed = artifacts
            .iter()
            .filter(|change| matches!(change, ArtifactOutputChange::Remove { .. }))
            .count();
        if truncated || rows.len() + removed > OUTPUTS_WINDOW_LIMIT as usize {
            let start = rows.len().saturating_sub(keys.artifacts.len());
            artifacts.extend(rows.into_iter().skip(start).filter_map(|item| {
                (!keys.artifacts.contains(&item.artifact_id))
                    .then_some(ArtifactOutputChange::Upsert { item })
            }));
        }
        Some(truncated)
    };
    let mut left = remaining.checked_sub(encoded(&artifacts)?)?;
    let mut attachments = Vec::new();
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
    // Changed rows might have been absent or larger before the commit. A
    // removed key has an exact saved order and at least its immutable path.
    let changed = crate::attachments::output_orders(db, thread, &keys.attachments).ok()?;
    let first_change = changed
        .iter()
        .map(|(id, &order)| (order, id.as_str()))
        .min();
    let mut outside: BTreeSet<_> = changed.keys().cloned().collect();
    let mut removed = Vec::new();
    for id in keys
        .attachments
        .iter()
        .filter(|id| !changed.contains_key(*id))
    {
        let order = *keys.tombstone_order.get(id)?;
        let path: String = db
            .query_row(
                "SELECT absolute_path FROM attachment_ref WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .ok()?;
        removed.push(((order, id.as_str()), encoded(&path)?));
    }
    // An artifact mutation can replace at most the bounded row set. The old
    // attachment budget cannot have been smaller than this even if old artifact
    // sizes are unknown. If there were no artifact edits the budget was exact.
    let old_budget_floor = if keys.artifacts.is_empty() {
        prefix_bytes
    } else {
        content_budget()
            - OUTPUTS_WINDOW_LIMIT as usize * (crate::artifacts::MAX_OUTPUT_ROW_BYTES + 1)
    };
    let old_budget_ceiling = if keys.artifacts.is_empty() {
        prefix_bytes
    } else {
        content_budget()
    };
    let mut unchanged_count = 0;
    let mut unchanged_bytes = 0;
    let mut prefix_len = 0;
    let attachment_window = crate::attachments::visit_outputs_prefix(
        db,
        thread,
        OUTPUTS_WINDOW_LIMIT,
        prefix_bytes,
        |item| {
            prefix_len += 1;
            let id = &item.row.attachment_id;
            if outside.remove(id) {
                return push(AttachmentOutputChange::Upsert {
                    item,
                    in_prefix: true,
                });
            }
            let Some(bytes) = encoded(&item) else {
                return false;
            };
            unchanged_bytes += bytes + usize::from(unchanged_count != 0);
            unchanged_count += 1;
            let key = (item.selected_order, id.as_str());
            let (removed_count, removed_bytes) = removed
                .iter()
                .filter(|(order, _)| order < &key)
                .fold((0, 0), |(count, bytes), (_, path)| {
                    (count + 1, bytes + path)
                });
            if removed_count == 0
                && first_change.as_ref().is_none_or(|first| &key < first)
                && unchanged_bytes <= old_budget_floor
            {
                return true; // Guaranteed old member: no affected earlier key can displace it.
            }
            if unchanged_count + removed_count > OUTPUTS_WINDOW_LIMIT as usize
                || unchanged_bytes + removed_bytes > old_budget_ceiling
            {
                return push(AttachmentOutputChange::Upsert {
                    item,
                    in_prefix: true,
                }); // Guaranteed entrant.
            }
            false // Neither membership nor entry can be proved from committed facts.
        },
    )
    .ok()??;
    if !crate::attachments::output_items(db, thread, &outside, |item| {
        push(AttachmentOutputChange::Upsert {
            item,
            in_prefix: false,
        })
    })
    .ok()?
    {
        return None;
    }
    for ((_, id), _) in removed {
        if !push(AttachmentOutputChange::Remove {
            attachment_id: id.to_owned(),
        }) {
            return None;
        }
    }
    Some(OutputsChange::Complete {
        artifacts,
        attachments,
        attachment_window: Some(attachment_window),
        attachment_prefix_len: Some(prefix_len),
        artifacts_truncated,
    })
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
                    artifact_next_cursor: Some("A".repeat(MAX_PAGE_CURSOR_BYTES)),
                    attachment_next_cursor: matches!(
                        marker,
                        OutputsPrefix::RowLimit | OutputsPrefix::ByteLimit
                    )
                    .then(|| "A".repeat(MAX_PAGE_CURSOR_BYTES)),
                    change_cursor: "_".repeat(MAX_OPAQUE_TOKEN_BYTES),
                },
            ))
            .unwrap();
            assert!(used + content_budget() <= MAX_FRAME_BYTES);
            if marker == OutputsPrefix::ByteLimit {
                assert_eq!(used + content_budget(), MAX_FRAME_BYTES);
            }
        }
    }

    #[tokio::test]
    async fn outputs_artifact_update_in_short_prefix_sends_only_changed_key() {
        let (_root, owner, control, _, model) = fixture().await;
        let thread = rpc(
            &control,
            Command::ThreadCreate(serde_json::from_value(json!({})).unwrap()),
        )
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let add = |title: &str| {
            Command::ArtifactAdd(
                serde_json::from_value(json!({
                    "thread_id": thread, "title": title, "uri": "https://example.invalid/"
                }))
                .unwrap(),
            )
        };
        rpc(&control, add("Unchanged")).await;
        let id = rpc(&control, add("Old")).await["artifact_id"]
            .as_str()
            .unwrap()
            .to_owned();
        rpc(
            &control,
            Command::ArtifactUpdate(
                serde_json::from_value(json!({
                    "artifact_id": id, "title": "New", "uri": "https://example.invalid/"
                }))
                .unwrap(),
            ),
        )
        .await;
        control.store.database.call(move |db| {
            let keys = Keys { artifacts: BTreeSet::from([id.clone()]), ..Keys::default() };
            let Some(OutputsChange::Complete { artifacts, artifacts_truncated, .. }) = project(db, &thread, &keys, content_budget()) else { panic!("short prefix should be covered") };
            assert_eq!(artifacts_truncated, Some(false));
            assert!(matches!(artifacts.as_slice(), [ArtifactOutputChange::Upsert { item }] if item.artifact_id == id && item.latest.title == "New"));
            Ok(())
        }).await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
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
