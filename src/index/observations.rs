//! Bounded read-only space, probe and historical pause projections.
use super::*;
use crate::protocol::{IndexProbeObservation, IndexSpaceStatus};
/// A space's chunk count and whether it has any, from the `UNIQUE(space_id,vec_row_id)` index
/// alone (#743). The count is read only for an inventory; "any" stops at the first entry.
pub(super) const CHUNK_COUNT: &str = "SELECT count(*) FROM embedding_chunk WHERE space_id=?1";
pub(super) const CHUNK_EXISTS: &str =
    "SELECT EXISTS(SELECT 1 FROM embedding_chunk WHERE space_id=?1)";

pub(super) fn enrich(
    db: &Connection,
    status: &mut IndexStatus,
    keys: &[String],
    family: Option<&str>,
    inventory: bool,
) -> Result<(), StorageError> {
    let mut pause_keys = family
        .into_iter()
        .map(|key| IndexKeys::new(key).pause())
        .collect::<Vec<_>>();
    pause_keys.extend(keys.iter().map(|key| IndexKeys::new(key).pause()));
    for key in pause_keys {
        if let Some(value) = meta(db, &key)? {
            let (at, id) = pause::facts(&key, &value);
            status.paused_at = at;
            status.pause_id = Some(id);
            break;
        }
    }
    status.spaces_total = db.query_row("SELECT count(*) FROM index_space", [], |r| {
        r.get::<_, i64>(0)
    })? as u64;
    let mut q =
        db.prepare("SELECT id FROM index_space ORDER BY (id=?1) DESC,rowid DESC LIMIT 200")?;
    let ids = q
        .query_map([&status.space_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(q);
    status.spaces_truncated = status.spaces_total > ids.len() as u64;
    for id in ids {
        let space = load_space(db, &id)?.ok_or_else(serde_error)?;
        // Paid vectors kept until a person removes them; they count as logical data.
        let retained = space.state == "inactive"
            && db.query_row(CHUNK_EXISTS, [&id], |r| r.get::<_, bool>(0))?;
        let inventory = if inventory {
            let count = db.query_row(CHUNK_COUNT, [&id], |r| r.get::<_, i64>(0))? as u64;
            let bytes = count
                .checked_mul(space.dimension as u64)
                .and_then(|n| n.checked_mul(space.element_bytes()))
                .ok_or_else(serde_error)?;
            Some((count, bytes))
        } else {
            None
        };
        status.spaces.push(IndexSpaceStatus {
            partial: meta(db, &IndexKeys::partial(&id))?.map(|_| true),
            retained_remove_with: retained
                .then(|| format!("shellboy index remove --space {id} --dry-run")),
            space_id: id.clone(),
            connection: space.profile,
            model: space.model,
            dimension: space.dimension,
            requested_dimensions: space.requested_dimensions,
            segments: inventory.map(|(count, _)| count),
            vector_payload_bytes: inventory.map(|(_, bytes)| bytes),
            state: space.state,
            selected: status.space_id.as_deref() == Some(&id),
            int8_scale: space.int8_scale,
        });
    }
    if inventory {
        let retained_bytes: i64 = db.query_row(
            "SELECT COALESCE(SUM((SELECT count(*) FROM embedding_chunk WHERE space_id=s.id)
                 * s.dimension * CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END), 0)
             FROM index_space s WHERE s.state='inactive'",
            [],
            |row| row.get(0),
        )?;
        status.retained_vector_payload_bytes =
            (retained_bytes > 0).then_some(retained_bytes as u64);
        status.shrink = shrink::status(db)?;
    }
    let mut q=db.prepare("SELECT value FROM app_meta WHERE key>=?1 AND key<?2 ORDER BY json_extract(value,'$.checked_at') DESC,key DESC LIMIT 32")?;
    for value in q.query_map(IndexKeys::probe_range(), |r| r.get::<_, String>(0))? {
        status
            .probes
            .push(decode_json::<IndexProbeObservation>(&value?)?);
    }
    for key in keys {
        if let Some(mode) = json_meta::<dimensions::CandidateMode>(
            db,
            &dimensions::candidate_key(IndexKeys::new(key)),
        )? && let Some(error) = mode.error
        {
            let saved = status.reason.take();
            status.reason = Some(format!(
                "Candidate rebuild stopped at requested dimension {} ({}): {}; {}{}",
                mode.dimensions,
                mode.paused_at.as_deref().unwrap_or("time unknown"),
                error,
                if status.space_id.is_some() {
                    "existing active index is unchanged"
                } else {
                    "no active index is selected"
                },
                saved.map(|s| format!("; {s}")).unwrap_or_default()
            ));
            break;
        }
    }
    Ok(())
}

impl IndexService {
    /// Preview the current retry mode without authorizing work.
    pub(super) async fn retry_preview(&self, args: IndexArgs) -> Result<FeePreview, ApiError> {
        let keys = self.identity_keys();
        let current = self.profile_key.clone();
        let pause_keys = identity::retry_pause_keys(&keys, self.failure_key());
        let auto_history = self.config.indexing.auto_history;
        self.database
            .call(move |db| {
                if identity::retry_paused(db, &pause_keys)? {
                    paused_retry_preview(db, current.as_deref(), auto_history)
                } else {
                    retry_preview_tx(db, args, keys, current)
                }
            })
            .await
            .map_err(db_error)
    }
}

fn paused_retry_preview(
    db: &Connection,
    profile: Option<&str>,
    auto_history: bool,
) -> Result<FeePreview, StorageError> {
    let mut result = FeePreview::default();
    let mut admissions = 0;
    let mut prepared_jobs = 0;
    let mut sources = HashSet::new();
    if let Some(profile) = profile {
        let keys = IndexKeys::new(profile);
        let mut query = db.prepare("SELECT m.value FROM index_space s JOIN embedding_job j ON j.space_id=s.id JOIN app_meta m ON m.key='index.input.'||j.id WHERE s.splitter_version=?1 AND s.state IN ('active','candidate') AND j.state='pending' AND COALESCE(CASE WHEN json_valid(j.authorized_watermark) THEN json_extract(j.authorized_watermark,'$.recovery') END,0)=1")?;
        for row in query.query_map([keys.splitter()], |row| row.get::<_, String>(0))? {
            let work: Work = decode_json(&row?)?;
            if count_held_segment(db, keys, work, auto_history, &mut result, &mut sources)? {
                prepared_jobs += 1;
            }
        }
        let mut query = db.prepare("SELECT value FROM app_meta WHERE key>=?1 AND key<?2 AND json_extract(value,'$.state')='pending' AND json_extract(value,'$.recovery')=1")?;
        for row in query.query_map(keys.bootstrap_range(), |row| row.get::<_, String>(0))? {
            let work: Work = decode_json(&row?)?;
            count_held_segment(db, keys, work, auto_history, &mut result, &mut sources)?;
        }
        for row in query.query_map(keys.auto_range(), |row| row.get::<_, String>(0))? {
            let admission: AutoAdmission = decode_json(&row?)?;
            let (Some(authorization), Some(group), Some(_), Some(_)) = (
                admission.recovery_authorization,
                admission.recovery_group,
                admission.recovery_witness,
                admission.recovery_body_kind,
            ) else {
                continue;
            };
            if (auto_history
                || matches!(
                    authorization.as_str(),
                    "explicit-backfill" | "explicit-rebuild" | "explicit-retry"
                ))
                && group_current(db, keys, &group)?
                && !dimensions::candidate_stopped(db, keys, &group)?
            {
                sources.insert(admission.node_id);
                admissions += 1;
            }
        }
    }
    result.sources = sources.len() as u64;
    result.paused_retry = Some(PausedRetryPreview {
        paused: true,
        admissions,
        prepared_jobs,
        effects: "Retry clears the pause and retries no failed work. This snapshot counts held recovery work that may resume, not future charges. Unsplit admissions have unknown segment and character counts. Automatic indexing of new messages resumes if enabled. A pause discards ordinary queued work, including revert work; use index preview and index backfill to see and add missing work.".into(),
    });
    Ok(result)
}

fn count_held_segment(
    db: &Connection,
    keys: IndexKeys<'_>,
    work: Work,
    auto_history: bool,
    result: &mut FeePreview,
    sources: &mut HashSet<String>,
) -> Result<bool, StorageError> {
    if (!auto_history && work.authorization.starts_with("new-finalized"))
        || !group_current(db, keys, &work.group)?
        || dimensions::candidate_stopped(db, keys, &work.group)?
    {
        return Ok(false);
    }
    sources.insert(work.witness.node_id);
    result.segments += 1;
    result.characters += work.segment.text.chars().count() as u64;
    Ok(true)
}

/// Match retry_tx's saved target selection without loading source files or
/// creating new authorization. Explicit spaces restrict jobs, while the current
/// profile's failed admissions and current bootstrap groups remain retryable.
fn retry_preview_tx(
    db: &Connection,
    args: IndexArgs,
    compatible_keys: Vec<String>,
    current: Option<String>,
) -> Result<FeePreview, StorageError> {
    let explicit = args.space_id.is_some();
    let mut keys = compatible_keys.clone();
    let mut spaces = HashSet::new();
    if let Some(id) = args.space_id {
        let space = load_space(db, &id)?.ok_or_else(|| {
            StorageError::from(err(ErrorCode::TargetUnavailable, "Unknown index space"))
        })?;
        keys.retain(|key| space.splitter == IndexKeys::new(key).splitter());
        if keys.is_empty() {
            return Err(StorageError::from(err(
                ErrorCode::InvalidState,
                "Select the corresponding embedding/split_chars configuration before retrying this space",
            )));
        }
        spaces.insert(id);
    } else {
        if let Some(id) = meta(db, IndexKeys::ACTIVE_SPACE)? {
            spaces.insert(id);
        }
        for key in &keys {
            if let Some(group) = meta(db, &IndexKeys::new(key).rebuild())?
                && let Some(id) = meta(db, &IndexKeys::new(key).group(&group))?
            {
                spaces.insert(id);
            }
            if let Some(id) = meta(db, &IndexKeys::new(key).group("active"))? {
                spaces.insert(id);
            }
        }
    }
    let mut result = FeePreview::default();
    let mut sources = HashSet::new();
    let mut unavailable = HashSet::new();
    for id in spaces {
        let space = load_space(db, &id)?.ok_or_else(|| {
            StorageError::from(err(ErrorCode::TargetUnavailable, "Unknown index space"))
        })?;
        if !compatible_keys
            .iter()
            .any(|key| space.splitter == IndexKeys::new(key).splitter())
        {
            if !explicit {
                continue;
            }
            return Err(StorageError::from(err(
                ErrorCode::InvalidState,
                "Index space belongs to another configuration",
            )));
        }
        if !matches!(
            space.state.as_str(),
            "active" | "paused" | "candidate" | "candidate_paused"
        ) {
            return Err(StorageError::from(err(
                ErrorCode::InvalidState,
                "Activate the corresponding old space before retrying it",
            )));
        }
        let mut q = db.prepare("SELECT m.value FROM embedding_job j JOIN app_meta m ON m.key='index.input.'||j.id WHERE j.space_id=?1 AND j.state='failed'")?;
        for row in q.query_map([&id], |r| r.get::<_, String>(0))? {
            let work: Work = decode_json(&row?)?;
            sources.insert(work.witness.node_id);
            result.segments += 1;
            result.characters += work.segment.text.chars().count() as u64;
        }
    }
    for key in &keys {
        let mut q = db.prepare("SELECT value FROM app_meta WHERE key>=?1 AND key<?2")?;
        for row in q.query_map(IndexKeys::new(key).bootstrap_range(), |r| {
            r.get::<_, String>(0)
        })? {
            let work: Work = decode_json(&row?)?;
            if work.state == "failed" && group_current(db, IndexKeys::new(key), &work.group)? {
                sources.insert(work.witness.node_id);
                result.segments += 1;
                result.characters += work.segment.text.chars().count() as u64;
            }
        }
        if current.as_ref() == Some(key) {
            for row in q.query_map(IndexKeys::new(key).auto_range(), |r| r.get::<_, String>(0))? {
                let admission: AutoAdmission = decode_json(&row?)?;
                if admission.state == "failed" {
                    sources.insert(admission.node_id.clone());
                    unavailable.insert(admission.node_id);
                }
            }
        }
    }
    result.sources = sources.len() as u64;
    result.unavailable = unavailable.len() as u64;
    Ok(result)
}
