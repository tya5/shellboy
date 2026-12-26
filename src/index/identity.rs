//! Configured profile identity and explicit space/retry selection.
use super::*;

/// Frozen successful-request identity, including the authorized splitter key.
/// It owns no budget/state and never derives a new authorization.
#[derive(Clone)]
pub(super) struct EmbeddingIdentity {
    pub(super) key: String,
    pub(super) profile: String,
    pub(super) model: String,
    pub(super) query_key: String,
    pub(super) requested_dimensions: Option<usize>,
}
impl EmbeddingIdentity {
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn configured(config: &Config, key: String) -> Self {
        configured_profile(config).unwrap().adoption(key, None)
    }
    pub(super) fn keys(&self) -> IndexKeys<'_> {
        IndexKeys::new(&self.key)
    }
}

#[derive(Clone)]
pub(crate) struct ConfiguredProfile {
    pub(super) name: String,
    pub(super) model: String,
    pub(super) family: String,
    pub(crate) key: String,
}

impl ConfiguredProfile {
    pub(crate) fn new(name: &str, model: &str, endpoint: &str, split_chars: usize) -> Self {
        let family = endpoint_key(name, endpoint, model);
        let key = split_key(&family, split_chars);
        Self {
            name: name.to_owned(),
            model: model.to_owned(),
            family,
            key,
        }
    }

    pub(super) fn adoption(
        &self,
        key: String,
        requested_dimensions: Option<usize>,
    ) -> EmbeddingIdentity {
        EmbeddingIdentity {
            key,
            profile: self.name.clone(),
            model: self.model.clone(),
            query_key: self.family.clone(),
            requested_dimensions,
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn configured_profile(config: &Config) -> Option<ConfiguredProfile> {
    let name = config.embedding.connection.as_deref()?;
    Some(ConfiguredProfile::new(
        name,
        config.embedding.model.as_deref()?,
        &config.connections.get(name)?.base_url,
        config.indexing.split_chars,
    ))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn endpoint_family_key(config: &Config) -> Option<String> {
    configured_profile(config).map(|profile| profile.family)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) fn profile_key(config: &Config) -> Option<String> {
    configured_profile(config).map(|profile| profile.key)
}

fn endpoint_key(name: &str, endpoint: &str, model: &str) -> String {
    hash(format!("{name}\0{endpoint}\0{model}\0{SPLITTER}").as_bytes())
}
fn split_key(family: &str, split_chars: usize) -> String {
    hash(format!("split-chars-v1\0{family}\0{split_chars}").as_bytes())
}
/// Query identity is mandatory and independent of source segmentation policy.
/// Missing markers require an explicit rebuild, never read-time repair.
pub(super) fn query_profile_key(
    config: &Config,
    name: &str,
    model: &str,
    stored: &str,
) -> Option<String> {
    let connection = config.connections.get(name)?;
    query_profile_key_for_connection(connection, name, model, stored)
}

pub(super) fn query_profile_key_for_connection(
    connection: &crate::config::Connection,
    name: &str,
    model: &str,
    stored: &str,
) -> Option<String> {
    let expected = endpoint_key(name, &connection.base_url, model);
    (stored == expected).then_some(expected)
}

pub(super) fn bind_query_profile(
    tx: &Transaction<'_>,
    space: &str,
    expected: &str,
) -> Result<(), StorageError> {
    let key = IndexKeys::query_profile(space);
    match meta(tx, &key)? {
        Some(stored) if stored == expected => Ok(()),
        Some(_) => Err(StorageError::from(err(
            ErrorCode::InvalidState,
            "Selected index space endpoint/model fingerprint does not match current configuration",
        ))),
        None => set_meta(tx, &key, expected),
    }
}

pub(super) fn retry_pause_keys(profiles: &[String], family: Option<&str>) -> Vec<String> {
    profiles
        .iter()
        .map(String::as_str)
        .chain(family)
        .map(|key| IndexKeys::new(key).pause())
        .collect()
}

pub(super) fn retry_paused(db: &Connection, keys: &[String]) -> Result<bool, StorageError> {
    for key in keys {
        if meta(db, key)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

impl IndexService {
    pub(super) fn identity_keys(&self) -> Vec<String> {
        self.profile_key.iter().cloned().collect()
    }
    pub(super) fn failure_key(&self) -> Option<&str> {
        self.clients
            .startup_embedding()
            .profile
            .as_ref()
            .map(|profile| profile.family.as_str())
    }

    pub(super) async fn write_space(&self, args: &IndexArgs) -> Result<Option<String>, ApiError> {
        let explicit = args.space_id.clone();
        let expected = self
            .profile_key
            .as_ref()
            .map(|key| IndexKeys::new(key).splitter());
        self.database
            .call(move |db| read_write_space(db, explicit, expected))
            .await
            .map_err(db_error)
    }

    pub async fn retry(&self, args: IndexArgs) -> Result<(), ApiError> {
        self.key()?;
        if !args.kinds.is_empty() {
            return Err(err(
                ErrorCode::InvalidArgument,
                "retry resumes work that was already authorized; it does not take --kind",
            ));
        }
        let current_key = self.profile_key.clone().unwrap();
        let compatible_keys = self.identity_keys();
        let family = self.failure_key().map(str::to_owned);
        let filter =
            if args.scope.is_some() || !args.source_ids.is_empty() || !args.thread_ids.is_empty() {
                Some(
                    self.select_sources(&args, source::KindFilter::Any)
                        .await?
                        .ids
                        .into_iter()
                        .collect::<HashSet<_>>(),
                )
            } else {
                None
            };
        let changed = self
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                let pause_keys = retry_pause_keys(&compatible_keys, family.as_deref());
                if retry_paused(&tx, &pause_keys)? {
                    for key in pause_keys {
                        tx.execute("DELETE FROM app_meta WHERE key=?1", [key])?;
                    }
                    tx.commit()?;
                    return Ok(true);
                }
                let mut changed = dimensions::clear_failure(&tx, IndexKeys::new(&current_key))?;
                changed |= retry_tx(&tx, args, current_key, compatible_keys, family, filter)?;
                tx.commit()?;
                Ok(changed)
            })
            .await
            .map_err(db_error)?;
        self.publish_saved(changed);
        self.wake();
        Ok(())
    }

    pub async fn select_space(&self, space_id: &str) -> Result<(), ApiError> {
        self.key()?;
        let id = space_id.to_owned();
        let keys = self.identity_keys();
        let connections = self.embedding_connections();
        let changed = self.database
            .call(move |db| {
                let tx = db.transaction()?;
                let changed = select_space_tx(&tx, &id, &keys)?;
                let space = load_space(&tx, &id)?.ok_or_else(serde_error)?;
                let marker = meta(&tx, &IndexKeys::query_profile(&id))?;
                connections.resolve(&space.profile).ok()
                    .and_then(|selection| query_profile_key_for_connection(&selection.definition, &space.profile, &space.model, marker.as_deref().unwrap_or("")))
                    .ok_or_else(|| StorageError::from(err(ErrorCode::InvalidState,
                        "Selected index space query fingerprint is missing or incompatible; explicitly rebuild with the intended embedding configuration")))?;
                tx.commit()?;
                Ok(changed)
            })
            .await
            .map_err(db_error)?;
        self.publish_saved(changed);
        self.spaces_changed();
        self.wake();
        Ok(())
    }

    /// One read-only owner snapshot; it does not wait behind index writes.
    pub async fn status(self: &Arc<Self>, args: IndexStatusArgs) -> Result<IndexStatus, ApiError> {
        let selection = args.selection();
        let inventory = args.inventory;
        // Untrusted cursor JSON and large explicit scopes are decoded here,
        // never on the DB worker.
        let coverage = args
            .coverage
            .then(|| {
                self.prepare_coverage_request(
                    &selection,
                    args.coverage_cursor.as_deref(),
                    super::saved_view::SavedReadLimits::default(),
                )
            })
            .transpose()?;
        let keys = self.identity_keys();
        let family = self.failure_key().map(str::to_owned);
        let auto_history = self.config.indexing.auto_history;
        let mut status = crate::control::db::read_only(&self.database, "IndexStatus", move |db| {
            let mut status = read_status(
                db,
                selection,
                keys.clone(),
                family.clone(),
                auto_history,
                inventory,
            )?;
            observations::enrich(db, &mut status, &keys, family.as_deref(), inventory)?;
            Ok(status)
        })
        .await?;
        status.auto_kinds = self.config.indexing.auto_kinds.clone();
        status.recovery = self.recovery_state();
        if let Some(reason) = self.storage_stop_reason() {
            status.paused = true;
            status.reason = Some(match status.reason.take() {
                Some(saved) => format!("{saved}; {reason}"),
                None => reason,
            });
        }
        if let Some(request) = coverage {
            status.coverage_window = Some(self.coverage_window(request).await?);
        }
        Ok(status)
    }
    pub(super) async fn next_delay(&self) -> Result<Option<Duration>, ApiError> {
        let keys = self.identity_keys();
        let family = self.failure_key().map(str::to_owned);
        let auto_history = self.config.indexing.auto_history;
        // Deferred at the step budget: look again on the next round.
        Ok(self
            .background_unit(NEXT_DELAY_UNIT, move |db, _| {
                read_next_delay(db, keys, family, auto_history)
            })
            .await?
            .unwrap_or(Some(Duration::ZERO)))
    }
}

fn read_write_space(
    db: &Connection,
    explicit: Option<String>,
    expected: Option<String>,
) -> Result<Option<String>, StorageError> {
    let active = meta(db, IndexKeys::ACTIVE_SPACE)?;
    let selected = explicit.clone().or_else(|| active.clone());
    let Some(id) = selected else {
        return Ok(None);
    };
    let space = load_space(db, &id)?.ok_or_else(|| {
        StorageError::from(err(ErrorCode::TargetUnavailable, "Unknown index space"))
    })?;
    let compatible = expected.as_deref() == Some(space.splitter.as_str());
    if explicit.is_some() && (!compatible || active.as_deref() != Some(id.as_str())) {
        return Err(StorageError::from(err(
            ErrorCode::InvalidState,
            "Select the space with its matching embedding/split_chars configuration, or omit space to prepare a new current-policy index",
        )));
    }
    Ok(compatible.then_some(id))
}
fn retry_tx(
    tx: &Transaction<'_>,
    args: IndexArgs,
    current_key: String,
    compatible_keys: Vec<String>,
    family: Option<String>,
    filter: Option<HashSet<String>>,
) -> Result<bool, StorageError> {
    let embedding_job_sql =
        "SELECT id,source_node_id FROM embedding_job WHERE space_id=?1 AND state='failed'";
    let embedding_job_sql_2 = "UPDATE embedding_job SET state='pending',attempts=0,error_json=NULL,next_attempt_at=NULL WHERE id=?1";
    let index_space_sql = "UPDATE index_space SET state=CASE WHEN state='candidate_paused' THEN 'candidate' WHEN state='paused' THEN 'active' ELSE state END WHERE id=?1 AND state IN ('candidate_paused','paused')";
    let mut changed = false;
    let explicit = args.space_id.is_some();
    let mut keys = compatible_keys.clone();
    let mut spaces = HashSet::new();
    if let Some(space_id) = args.space_id {
        let space = load_space(tx, &space_id)?.ok_or_else(|| {
            StorageError::from(err(ErrorCode::TargetUnavailable, "Unknown index space"))
        })?;
        keys.retain(|key| space.splitter == IndexKeys::new(key).splitter());
        if keys.is_empty() {
            return Err(StorageError::from(err(
                ErrorCode::InvalidState,
                "Select the corresponding embedding/split_chars configuration before retrying this space",
            )));
        }
        spaces.insert(space_id);
    } else {
        if let Some(space) = meta(tx, IndexKeys::ACTIVE_SPACE)? {
            spaces.insert(space);
        }
        for key in &keys {
            if let Some(group) = meta(tx, &IndexKeys::new(key).rebuild())?
                && let Some(space) = meta(tx, &IndexKeys::new(key).group(&group))?
            {
                spaces.insert(space);
            }
            if let Some(space) = meta(tx, &IndexKeys::new(key).group("active"))? {
                spaces.insert(space);
            }
        }
    }
    for space_id in spaces {
        let space = load_space(tx, &space_id)?.ok_or_else(|| {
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
        let mut statement = tx.prepare(embedding_job_sql)?;
        let rows = statement
            .query_map([&space_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(statement);
        for (job, node) in rows {
            if filter.as_ref().is_none_or(|ids| ids.contains(&node))
                && meta(tx, &IndexKeys::input(&job))?.is_some()
            {
                changed |= tx.execute(embedding_job_sql_2, [&job])? > 0;
                if let Some(mut work) = json_meta::<Work>(tx, &IndexKeys::input(&job))? {
                    if !work.recovery {
                        work.authorization = "explicit-retry".into();
                    }
                    set_json_meta(tx, &IndexKeys::input(&job), &work)?;
                    tx.execute("UPDATE embedding_job SET authorized_watermark=json_set(authorized_watermark,'$.authorization',?2) WHERE id=?1", params![job, work.authorization])?;
                }
            }
        }
        changed |= tx.execute(index_space_sql, [space_id])? > 0;
    }
    for key in &compatible_keys {
        changed |= tx.execute(
            "DELETE FROM app_meta WHERE key=?1",
            [IndexKeys::new(key).pause()],
        )? > 0;
    }
    for key in &keys {
        changed |= tx.execute(
            "DELETE FROM app_meta WHERE key=?1",
            [IndexKeys::new(key).common_failures()],
        )? > 0;
        if key == &current_key {
            let mut statement =
                tx.prepare("SELECT key,value FROM app_meta WHERE key>=?1 AND key<?2")?;
            let rows = statement
                .query_map(IndexKeys::new(key).auto_range(), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(statement);
            for (record, value) in rows {
                let mut admission: AutoAdmission = decode_json(&value)?;
                if admission.state == "failed"
                    && filter
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&admission.node_id))
                {
                    admission.state = "pending".into();
                    admission.error = None;
                    changed |= update_json_meta(tx, &record, &admission)? > 0;
                }
            }
        }
        let mut statement =
            tx.prepare("SELECT key,value FROM app_meta WHERE key>=?1 AND key<?2")?;
        let rows = statement
            .query_map(IndexKeys::new(key).bootstrap_range(), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(statement);
        for (record, value) in rows {
            let mut work: Work = decode_json(&value)?;
            if work.state == "failed"
                && group_current(tx, IndexKeys::new(key), &work.group)?
                && filter
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&work.witness.node_id))
            {
                work.state = "pending".into();
                if !work.recovery {
                    work.authorization = "explicit-retry".into();
                }
                work.attempts = 0;
                work.next_at = None;
                work.error = None;
                changed |= update_json_meta(tx, &record, &work)? > 0;
            }
        }
    } // The endpoint family pause is shared even for an explicit current space.
    if let Some(family) = family {
        changed |= tx.execute(
            "DELETE FROM app_meta WHERE key=?1",
            [IndexKeys::new(&family).pause()],
        )? > 0;
        changed |= tx.execute(
            "DELETE FROM app_meta WHERE key=?1",
            [IndexKeys::new(&family).common_failures()],
        )? > 0;
    }
    Ok(changed)
}
fn select_space_tx(tx: &Transaction<'_>, id: &str, keys: &[String]) -> Result<bool, StorageError> {
    let space = load_space(tx, id)?.ok_or_else(|| {
        StorageError::from(err(ErrorCode::TargetUnavailable, "Unknown index space"))
    })?;
    if !keys
        .iter()
        .any(|key| space.splitter == IndexKeys::new(key).splitter())
    {
        return Err(StorageError::from(err(
            ErrorCode::InvalidState,
            "Select the corresponding embedding/split_chars configuration before activating this old space",
        )));
    }
    if !matches!(space.state.as_str(), "active" | "inactive" | "paused") {
        return Err(StorageError::from(err(
            ErrorCode::InvalidState,
            "Incomplete candidate cannot become active",
        )));
    }
    if meta(tx, &IndexKeys::partial(id))?.is_some() {
        return Err(StorageError::from(err(
            ErrorCode::InvalidState,
            "Incomplete candidate cannot become active",
        )));
    }
    let mut changed = tx.execute(
        "UPDATE index_space SET state='inactive' WHERE state IN ('active','paused') AND id<>?1",
        [id],
    )? > 0;
    changed |= tx.execute(
        "UPDATE index_space SET state='active' WHERE id=?1 AND state<>'active'",
        [&id],
    )? > 0;
    changed |= store::set_meta_changed(tx, IndexKeys::ACTIVE_SPACE, id)?;
    Ok(changed)
}
/// Counts of the jobs that are not done, the backlog: a seek per state on `jobs_ready`, so
/// the read follows the live work and not the indexed history (#743).
pub(super) const LIVE_JOB_COUNTS: &str = "SELECT state,CASE WHEN NOT ?2 AND state='pending' THEN COALESCE(json_extract(authorized_watermark,'$.authorization'),'') LIKE 'new-finalized%' ELSE 0 END AS held,COUNT(*) FROM embedding_job WHERE space_id=?1 AND state IN ('pending','running','failed') GROUP BY state,held";
/// The inventory of finished jobs: counted from `jobs_ready` alone, only when asked for.
pub(super) const DONE_JOB_COUNT: &str =
    "SELECT count(*) FROM embedding_job WHERE space_id=?1 AND state='done'";

fn read_status(
    db: &Connection,
    args: IndexArgs,
    keys: Vec<String>,
    family: Option<String>,
    auto_history: bool,
    inventory: bool,
) -> Result<IndexStatus, StorageError> {
    let embedding_job_sql = "SELECT source_node_id,error_json FROM embedding_job WHERE space_id=?1 AND state='failed' ORDER BY id LIMIT 1";
    let explicit = args.space_id.is_some();
    let selected = args.space_id.or(meta(db, IndexKeys::ACTIVE_SPACE)?);
    let mut status = IndexStatus {
        space_id: selected.clone(),
        auto_history,
        auto_kinds: Vec::new(),
        held_auto_history: 0,
        pending: 0,
        running: 0,
        done: inventory.then_some(0),
        failed: 0,
        paused: false,
        recovery: None,
        pause_kind: None,
        reason: None,
        paused_at: None,
        pause_id: None,
        spaces: Vec::new(),
        spaces_total: 0,
        spaces_truncated: false,
        probes: Vec::new(),
        shrink: None,
        retained_vector_payload_bytes: None,
        coverage_window: None,
    };
    let mut spaces = HashSet::new();
    if let Some(space) = &selected {
        spaces.insert(space.clone());
    }
    // The endpoint family pause takes precedence over the profile's.
    if let Some(family) = family
        && let Some(pause) = meta(db, &IndexKeys::new(&family).pause())?
    {
        status.paused = true;
        status.pause_kind = Some(super::pause_reason(&pause));
        status.reason = Some(pause);
    }
    for key in &keys {
        if let Some(pause) = meta(db, &IndexKeys::new(key).pause())? {
            status.paused = true;
            if status.pause_kind.is_none() {
                status.pause_kind = Some(super::pause_reason(&pause));
            }
            if status.reason.is_none() {
                status.reason = Some(pause);
            }
        }
        if meta(db, &IndexKeys::new(key).recovery_required())?.is_some() {
            status.reason = Some(match status.reason.take() {
                Some(prior) => format!("{prior}; {}", queue::RECOVERY_REQUIRED_MESSAGE),
                None => queue::RECOVERY_REQUIRED_MESSAGE.into(),
            });
        }
        if !explicit {
            if let Some(group) = meta(db, &IndexKeys::new(key).rebuild())? {
                if let Some(space) = meta(db, &IndexKeys::new(key).group(&group))? {
                    spaces.insert(space);
                }
                if status.reason.is_none()
                    && (meta(db, &IndexKeys::new(key).enqueueing(&group))?.is_some()
                        || meta(db, &IndexKeys::new(key).enqueue_failed(&group))?.is_some())
                {
                    status.reason=Some("Rebuild source admission is in progress or was interrupted; explicitly rebuild after interrupted preparation".into());
                }
            }
            if let Some(space) = meta(db, &IndexKeys::new(key).group("active"))? {
                spaces.insert(space);
            }
            let mut statement =
                db.prepare("SELECT value FROM app_meta WHERE key>=?1 AND key<?2")?;
            for value in statement.query_map(IndexKeys::new(key).auto_range(), |row| {
                row.get::<_, String>(0)
            })? {
                let admission: AutoAdmission = decode_json(&value?)?;
                match admission.state.as_str() {
                    "pending"
                        if !auto_history
                            && admission
                                .recovery_authorization
                                .as_deref()
                                .is_none_or(|auth| auth.starts_with("new-finalized")) =>
                    {
                        status.held_auto_history += 1
                    }
                    "pending" => status.pending += 1,
                    "running" => status.running += 1,
                    "failed" => status.failed += 1,
                    _ => {}
                }
                if status.reason.is_none() {
                    status.reason = admission
                        .error
                        .map(|error| format!("Source {}: {error}", admission.node_id));
                }
            }
            let mut statement =
                db.prepare("SELECT value FROM app_meta WHERE key>=?1 AND key<?2")?;
            for value in statement.query_map(IndexKeys::new(key).bootstrap_range(), |row| {
                row.get::<_, String>(0)
            })? {
                let work: Work = decode_json(&value?)?;
                if group_current(db, IndexKeys::new(key), &work.group)? {
                    match work.state.as_str() {
                        "pending"
                            if !auto_history && work.authorization.starts_with("new-finalized") =>
                        {
                            status.held_auto_history += 1
                        }
                        "pending" => status.pending += 1,
                        "running" => status.running += 1,
                        "failed" => status.failed += 1,
                        _ => {}
                    }
                    if status.reason.is_none() {
                        status.reason = work
                            .error
                            .map(|error| format!("Source {}: {error}", work.witness.node_id));
                    }
                }
            }
        }
    }
    for space in spaces {
        let mut statement = db.prepare(LIVE_JOB_COUNTS)?;
        for row in statement.query_map(params![&space, auto_history], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, bool>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })? {
            let (state, held, count) = row?;
            match state.as_str() {
                "pending" if held => status.held_auto_history += count as u64,
                "pending" => status.pending += count as u64,
                "running" => status.running += count as u64,
                "failed" => status.failed += count as u64,
                _ => {}
            }
        }
        if let Some(done) = &mut status.done {
            *done += db.query_row(DONE_JOB_COUNT, [&space], |row| row.get::<_, i64>(0))? as u64;
        }
        if status.reason.is_none() {
            let failure: Option<(String, Option<String>)> = db
                .query_row(embedding_job_sql, [space], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?;
            if let Some((node, Some(error))) = failure {
                status.reason = Some(format!("Source {node}: {error}"));
            }
        }
    }
    if keys.is_empty() {
        status.reason = Some("Embedding connection/model is not configured".into());
    }

    Ok(status)
}
/// Pending jobs examined per eligible space before a short conservative delay.
const NEXT_DELAY_SCAN: i64 = 256;
const NEXT_DELAY_SPACES: &str =
    "SELECT id FROM index_space WHERE state IN ('active','candidate') AND splitter_version=?1";
// jobs_ready order; the authorization test runs only on the rows actually stepped.
const NEXT_DELAY_JOBS: &str = "SELECT next_attempt_at,?2 OR COALESCE(json_extract(authorized_watermark,'$.authorization'),'') NOT LIKE 'new-finalized%' FROM embedding_job WHERE space_id=?1 AND state='pending' AND next_attempt_at IS NOT NULL ORDER BY next_attempt_at LIMIT ?3";
const NEXT_DELAY_BOOTSTRAP: &str = "SELECT value FROM app_meta WHERE key>=?1 AND key<?2";

const NEXT_DELAY_UNIT: std::num::NonZeroU32 =
    std::num::NonZeroU32::new(NEXT_DELAY_SCAN as u32).unwrap();

fn read_next_delay(
    db: &Connection,
    keys: Vec<String>,
    family: Option<String>,
    auto_history: bool,
) -> Result<Option<Duration>, StorageError> {
    // `None`: nothing is scheduled (or the profile is paused); the worker waits
    // only for a wake (enqueue, authorization, retry, select_space) (#171).
    if let Some(family) = family
        && meta(db, &IndexKeys::new(&family).pause())?.is_some()
    {
        return Ok(None);
    }
    // claim() is idle for a paused profile, so its queues need no scan.
    let mut unpaused = Vec::new();
    for key in keys {
        if meta(db, &IndexKeys::new(&key).pause())?.is_none() {
            unpaused.push(key);
        }
    }
    let keys = unpaused;
    let Some(first) = keys.first() else {
        return Ok(None);
    };
    let spaces = db
        .prepare(NEXT_DELAY_SPACES)?
        .query_map([IndexKeys::new(first).splitter()], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let mut jobs = db.prepare(NEXT_DELAY_JOBS)?;
    let mut next: Option<String> = None;
    let mut bounded = None;
    for space in spaces {
        let mut rows = jobs.query(params![space, auto_history, NEXT_DELAY_SCAN])?;
        let (mut seen, mut last) = (0, None);
        while let Some(row) = rows.next()? {
            let at: String = row.get(0)?;
            if row.get(1)? {
                next = Some(next.map_or(at.clone(), |old: String| old.min(at)));
                break;
            }
            seen += 1;
            last = Some(at);
        }
        if seen == NEXT_DELAY_SCAN {
            // An unseen match is not earlier than the last examined row; never
            // wait longer than the unscheduled recheck or spin on due rows.
            let now = chrono::Utc::now();
            let at = last
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
                .map_or(now, |at| at.with_timezone(&chrono::Utc))
                .clamp(
                    now + chrono::Duration::seconds(1),
                    now + chrono::Duration::seconds(30),
                )
                .fixed_offset();
            bounded = Some(bounded.map_or(at, |old: chrono::DateTime<_>| old.min(at)));
        }
    }
    let mut earliest = next.and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok());
    if let Some(at) = bounded {
        earliest = Some(earliest.map_or(at, |old| old.min(at)));
    }
    for key in keys {
        let mut statement = db.prepare(NEXT_DELAY_BOOTSTRAP)?;
        let (start, end) = IndexKeys::new(&key).bootstrap_range();
        for value in statement.query_map([start, end], |row| row.get::<_, String>(0))? {
            let work: Work = decode_json(&value?)?;
            if work.state == "pending"
                && (auto_history || !work.authorization.starts_with("new-finalized"))
                && let Some(next) = work
                    .next_at
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(&value).ok())
            {
                earliest = Some(earliest.map_or(next, |old| old.min(next)));
            }
        }
    }
    Ok(earliest.map(|next| {
        (next.with_timezone(&chrono::Utc) - chrono::Utc::now())
            .to_std()
            .unwrap_or(Duration::from_millis(1))
    }))
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_query_marker_is_written_once_and_matching_reads_do_not_write() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE app_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
            CREATE TRIGGER prevent_marker_update BEFORE UPDATE ON app_meta
            WHEN OLD.key LIKE 'index.query_profile.%'
            BEGIN SELECT RAISE(ABORT,'query marker must not be rewritten'); END;",
        )
        .unwrap();
        let tx = db.transaction().unwrap();
        bind_query_profile(&tx, "space", "verified").unwrap();
        tx.commit().unwrap();
        let before: i64 = db
            .query_row("SELECT total_changes()", [], |row| row.get(0))
            .unwrap();
        assert_eq!(before, 1);
        let tx = db.transaction().unwrap();
        bind_query_profile(&tx, "space", "verified").unwrap();
        let error = bind_query_profile(&tx, "space", "different")
            .unwrap_err()
            .into_api_error();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert_eq!(
            meta(&tx, &IndexKeys::query_profile("space"))
                .unwrap()
                .as_deref(),
            Some("verified")
        );
        tx.commit().unwrap();
        let after: i64 = db
            .query_row("SELECT total_changes()", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            after, before,
            "matching reads and rejected rebinding do not write"
        );
    }

    #[tokio::test]
    async fn live_connections_embedding_edits_keep_the_index_identity_until_restart() {
        use crate::{config::PathEnvironment, config_edit, protocol::ConfigChange};
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        std::fs::write(&path, "default_connection='chat'\ndefault_model='synthetic'\n[connections.chat]\nbase_url='http://127.0.0.1:1/v1'\n[connections.\"embed.dot\"]\nbase_url='http://127.0.0.1:2/v1'\n[embedding]\nconnection='embed.dot'\nmodel='embed-model'\n").unwrap();
        let load = || {
            Config::load_with_overrides(
                Some(&path),
                Some(&root.path().join("data")),
                root.path(),
                &PathEnvironment::current(),
            )
            .unwrap()
            .config
        };
        let config = load();
        let clients = config.live_connections.clients(&config);
        let old_profile = profile_key(&config).unwrap();
        let old_family = endpoint_family_key(&config).unwrap();
        let db = next_delay_db();
        add_space(&db, "stage_c_saved_space", "active", &old_profile);
        let tx = db.unchecked_transaction().unwrap();
        set_meta(&tx, IndexKeys::ACTIVE_SPACE, "stage_c_saved_space").unwrap();
        tx.commit().unwrap();
        let write_space = || {
            let key = profile_key(&config).unwrap();
            read_write_space(&db, None, Some(IndexKeys::new(&key).splitter())).unwrap()
        };
        assert_eq!(write_space().as_deref(), Some("stage_c_saved_space"));
        let hash = config_edit::read(&config).unwrap()["file"]["content_hash"]
            .as_str()
            .unwrap()
            .to_owned();
        let changes = vec![
            ConfigChange {
                field: "connections.\"embed.dot\".base_url".into(),
                value: Some(json!("http://127.0.0.1:3/v1")),
            },
            ConfigChange {
                field: "connections.chat.request_timeout_ms".into(),
                value: Some(json!(12345)),
            },
            ConfigChange {
                field: "default_model".into(),
                value: Some(json!("new-model")),
            },
            ConfigChange {
                field: "embedding.model".into(),
                value: Some(json!("new-embed-model")),
            },
        ];
        let applied =
            config_edit::apply_live(&path, Some(&hash), Some(&changes), &config, &clients).unwrap();
        assert_eq!(applied.result["restart_required"], true);
        assert_eq!(applied.result["applied_to_running_owner"], true);
        assert_eq!(write_space().as_deref(), Some("stage_c_saved_space"));
        assert_eq!(
            meta(&db, IndexKeys::ACTIVE_SPACE).unwrap().as_deref(),
            Some("stage_c_saved_space")
        );
        let got = config_edit::read(&config).unwrap();
        assert_eq!(
            got["loaded"]["values"]["connections"]["embed.dot"]["base_url"],
            "http://127.0.0.1:3/v1"
        );
        assert_eq!(
            got["embedding_connection"]["values"]["base_url"],
            "http://127.0.0.1:2/v1"
        );
        assert_eq!(got["loaded"]["values"]["default_model"], "new-model");
        let restarted = load();
        assert_ne!(profile_key(&restarted).unwrap(), old_profile);
        assert_ne!(endpoint_family_key(&restarted).unwrap(), old_family);
        let before = std::fs::read(&path).unwrap();
        let hash = got["file"]["content_hash"].as_str().unwrap();
        let error = config_edit::apply_live(
            &path,
            Some(hash),
            Some(&[
                ConfigChange {
                    field: "embedding.connection".into(),
                    value: None,
                },
                ConfigChange {
                    field: "embedding.model".into(),
                    value: None,
                },
                ConfigChange {
                    field: "connections.\"embed.dot\"".into(),
                    value: None,
                },
            ]),
            &config,
            &clients,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::ConfigInvalid);
        assert_eq!(error.details.unwrap()["written"], false);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn segmentation_policy_changes_identity_but_not_endpoint_failure_family() {
        let mut config = Config::default();
        config.connections.insert(
            "embed".into(),
            crate::config::Connection {
                base_url: "http://fixture/v1".into(),
                ..Default::default()
            },
        );
        config.embedding.connection = Some("embed".into());
        config.embedding.model = Some("embed-model".into());
        config.indexing.split_chars = 8;
        let old = profile_key(&config).unwrap();
        let family = endpoint_family_key(&config).unwrap();
        config.indexing.split_chars = 12;
        assert_ne!(profile_key(&config).unwrap(), old);
        assert_eq!(endpoint_family_key(&config).unwrap(), family);
        config.embedding.model = Some("other".into());
        assert_ne!(endpoint_family_key(&config).unwrap(), family);
    }
    #[test]
    fn query_identity_requires_marker_and_survives_split_policy_changes() {
        let mut config = Config::default();
        config.connections.insert(
            "embed".into(),
            crate::config::Connection {
                base_url: "http://fixture/v1".into(),
                ..Default::default()
            },
        );
        config.embedding.connection = Some("embed".into());
        config.embedding.model = Some("model".into());
        let marker = endpoint_family_key(&config).unwrap();
        assert!(query_profile_key(&config, "embed", "model", "").is_none());
        assert_eq!(
            query_profile_key(&config, "embed", "model", &marker),
            Some(marker.clone())
        );
        config.indexing.split_chars += 1;
        assert_eq!(
            query_profile_key(&config, "embed", "model", &marker),
            Some(marker.clone())
        );
        config.connections.get_mut("embed").unwrap().base_url = "http://other/v1".into();
        assert!(query_profile_key(&config, "embed", "model", &marker).is_none());
    }

    fn next_delay_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        // Synthetic jobs need no source nodes.
        db.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        db
    }
    fn add_space(db: &Connection, id: &str, state: &str, key: &str) {
        db.execute(
            "INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name) VALUES(?1,'p','m',3,?2,?3,?4)",
            params![
                id,
                IndexKeys::new(key).splitter(),
                state,
                format!("vec_{id}")
            ],
        )
        .unwrap();
    }
    fn add_job(db: &Connection, id: &str, space: &str, at: Option<&str>, authorization: &str) {
        db.execute(
            "INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state,next_attempt_at,authorized_watermark)VALUES(?1,?2,?1,0,'body','h',0,1,'pending',?3,json_object('authorization',?4))",
            params![id, space, at, authorization],
        )
        .unwrap();
    }

    fn at(seconds: i64) -> String {
        (chrono::Utc::now() + chrono::Duration::seconds(seconds)).to_rfc3339()
    }
    fn assert_near(delay: Duration, seconds: u64) {
        let target = Duration::from_secs(seconds);
        assert!(
            delay <= target && delay + Duration::from_secs(60) > target,
            "{delay:?} is not near {target:?}"
        );
    }

    #[test]
    fn paused_profile_returns_pause_delay_without_scanning_queues() {
        // No queue tables exist, so any scan would fail instead of returning.
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE app_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL)")
            .unwrap();
        assert!(read_next_delay(&db, vec!["p".into()], None, true).is_err());
        db.execute(
            "INSERT INTO app_meta VALUES(?1,'paused')",
            [IndexKeys::new("p").pause()],
        )
        .unwrap();
        for family in [None, Some("family".to_owned())] {
            let delay = read_next_delay(&db, vec!["p".into()], family, true).unwrap();
            assert_eq!(
                delay, None,
                "a paused profile waits for resume, not a timer"
            );
        }
    }

    #[test]
    fn next_delay_picks_earliest_eligible_job_or_bootstrap() {
        let db = next_delay_db();
        add_space(&db, "active", "active", "p");
        add_space(&db, "candidate", "candidate", "p");
        add_space(&db, "paused", "paused", "p");
        add_space(&db, "other", "active", "q");
        add_job(&db, "a1", "paused", Some(&at(100)), "explicit");
        add_job(&db, "a2", "other", Some(&at(200)), "explicit");
        add_job(&db, "a3", "active", Some(&at(3600)), "new-finalized:x");
        add_job(&db, "a4", "candidate", Some(&at(7200)), "explicit");
        add_job(&db, "a5", "active", Some(&at(9000)), "explicit");
        add_job(&db, "a6", "active", None, "explicit");
        let keys = || vec!["p".to_owned()];
        assert_near(
            read_next_delay(&db, keys(), None, true).unwrap().unwrap(),
            3600,
        );
        assert_near(
            read_next_delay(&db, keys(), None, false).unwrap().unwrap(),
            7200,
        );
        let mut work = Work::pending(
            Witness {
                node_id: "n".into(),
                revision: 0,
                body_hash: None,
                raw: None,
            },
            "body".into(),
            Segment {
                start: 0,
                end: 1,
                text: "x".into(),
            },
            "g",
            "new-finalized:x",
        );
        work.next_at = Some(at(1800));
        let put = |digest: &str, work: &Work| {
            db.execute(
                "INSERT INTO app_meta VALUES(?1,?2)",
                params![
                    IndexKeys::new("p").bootstrap(digest),
                    encode_json(work).unwrap()
                ],
            )
            .unwrap();
        };
        put("b1", &work);
        work.authorization = "explicit".into();
        work.next_at = Some(at(5400));
        put("b2", &work);
        assert_near(
            read_next_delay(&db, keys(), None, true).unwrap().unwrap(),
            1800,
        );
        assert_near(
            read_next_delay(&db, keys(), None, false).unwrap().unwrap(),
            5400,
        );
    }

    #[test]
    fn next_delay_scan_bound_falls_back_conservatively() {
        let db = next_delay_db();
        add_space(&db, "space", "active", "p");
        add_job(&db, "late", "space", Some(&at(20)), "explicit");
        for n in 0..NEXT_DELAY_SCAN - 1 {
            add_job(
                &db,
                &format!("f{n:04}"),
                "space",
                Some(&at(10)),
                "new-finalized:x",
            );
        }
        let keys = || vec!["p".to_owned()];
        // Within the bound the exact earliest eligible job is chosen.
        let delay = read_next_delay(&db, keys(), None, false).unwrap().unwrap();
        assert!(delay > Duration::from_secs(10) && delay <= Duration::from_secs(20));
        add_job(&db, "f-last", "space", Some(&at(10)), "new-finalized:x");
        // At the bound the last examined row is a lower bound for any match.
        let delay = read_next_delay(&db, keys(), None, false).unwrap().unwrap();
        assert!(delay > Duration::from_secs(1) && delay <= Duration::from_secs(10));
        db.execute(
            "UPDATE embedding_job SET next_attempt_at=?1 WHERE id LIKE 'f%'",
            [at(3600)],
        )
        .unwrap();
        db.execute(
            "UPDATE embedding_job SET next_attempt_at=?1 WHERE id='late'",
            [at(7200)],
        )
        .unwrap();
        // Never later than the 30 s recheck used when nothing is scheduled.
        let delay = read_next_delay(&db, keys(), None, false).unwrap().unwrap();
        assert!(delay > Duration::from_secs(20) && delay <= Duration::from_secs(30));
        db.execute(
            "UPDATE embedding_job SET next_attempt_at=?1 WHERE id LIKE 'f%'",
            [at(-60)],
        )
        .unwrap();
        // Past ineligible rows never make the worker spin.
        let delay = read_next_delay(&db, keys(), None, false).unwrap().unwrap();
        assert!(delay > Duration::ZERO && delay <= Duration::from_secs(1));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod retained_bytes_tests {
    use super::*;

    #[test]
    fn retained_bytes_include_spaces_omitted_from_status() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<200)
            INSERT INTO index_space SELECT printf('s%03d',i),'profile','model',8,'splitter',
              CASE WHEN i=200 THEN 'active' ELSE 'inactive' END,
              printf('shellboy_vec_%032x',i),CASE WHEN i=1 THEN 100.0 ELSE NULL END FROM n;
            INSERT INTO node(id,kind,created_at) VALUES('n','user','now');
            INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state)
              SELECT 'j'||id,id,'n',0,'canonical','h',0,1,'done' FROM index_space WHERE id IN ('s000','s001','s200');
            INSERT INTO embedding_chunk SELECT 'c'||id,id,space_id,'n',0,0,1,'h',1 FROM embedding_job;").unwrap();
        let mut status =
            read_status(&db, IndexArgs::default(), Vec::new(), None, true, true).unwrap();
        observations::enrich(&db, &mut status, &[], None, true).unwrap();
        assert_eq!(status.spaces_total, 201);
        assert!(status.spaces_truncated);
        assert_eq!(status.spaces.len(), 200);
        assert!(status.spaces.iter().all(|s| s.space_id != "s000"));
        assert_eq!(status.retained_vector_payload_bytes, Some(32 + 8));
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod status_cost_tests {
    use super::*;
    use crate::storage::statement_observation::StatementObservation;

    /// Statement counters of one status read over `history` summary rows (#740).
    fn status_counters(history: usize) -> crate::storage::statement_observation::Counters {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1)
             INSERT INTO app_meta(key,value) SELECT printf('summary.part.%06d',i),'{}' FROM n",
            [history as i64],
        )
        .unwrap();
        let mut trace = StatementObservation::install_exhaustive_for_tests(&mut db);
        let db = trace.connection();
        let keys = vec!["profile".to_owned()];
        let mut status =
            read_status(db, IndexArgs::default(), keys.clone(), None, true, true).unwrap();
        observations::enrich(db, &mut status, &keys, None, true).unwrap();
        assert_eq!((status.pending, status.running, status.failed), (0, 0, 0));
        assert!(status.probes.is_empty());
        trace.counters()
    }

    #[test]
    fn status_read_cost_does_not_grow_with_history() {
        let empty = status_counters(1);
        let long = status_counters(2_000);
        assert_eq!(long.fullscan_steps, 0, "a status statement scans app_meta");
        assert_eq!(long.vm_steps, empty.vm_steps);
    }

    /// One active space with `done` finished jobs, one chunk each, and a status read of it.
    fn inventory_read(
        done: usize,
        inventory: bool,
    ) -> (IndexStatus, crate::storage::statement_observation::Counters) {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO index_space VALUES('s','profile','model',8,'splitter','active','shellboy_vec_s',NULL);
             INSERT INTO node(id,kind,created_at) VALUES('n','user','now');",
        )
        .unwrap();
        db.execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{done})
             INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state)
               SELECT printf('j%06d',i),'s','n',0,'canonical','h',i,i,'done' FROM n;
             INSERT INTO embedding_chunk SELECT 'c'||substr(id,2),id,space_id,'n',0,span_start,span_end,'h',span_start FROM embedding_job"
        ))
        .unwrap();
        let mut trace = StatementObservation::install_exhaustive_for_tests(&mut db);
        let db = trace.connection();
        let args = IndexArgs {
            space_id: Some("s".into()),
            ..Default::default()
        };
        let mut status = read_status(db, args, Vec::new(), None, true, inventory).unwrap();
        observations::enrich(db, &mut status, &[], None, inventory).unwrap();
        (status, trace.counters())
    }

    #[test]
    fn a_status_read_without_inventory_does_not_count_the_history() {
        let (short, few) = inventory_read(1, false);
        let (long, many) = inventory_read(2_000, false);
        for status in [&short, &long] {
            assert_eq!(status.done, None);
            assert_eq!(status.retained_vector_payload_bytes, None);
            assert!(status.shrink.is_none());
            assert!(
                status.spaces.iter().all(|space| {
                    space.segments.is_none() && space.vector_payload_bytes.is_none()
                })
            );
        }
        assert_eq!(many.fullscan_steps, 0);
        assert_eq!(many.vm_steps, few.vm_steps);
        // The same read asked for the inventory reports it.
        let (full, _) = inventory_read(2_000, true);
        assert_eq!(full.done, Some(2_000));
        assert_eq!(full.spaces[0].segments, Some(2_000));
        assert_eq!(full.spaces[0].vector_payload_bytes, Some(2_000 * 8 * 4));
    }

    /// The statements that walk or seek the jobs and chunks of a space keep their plans.
    #[test]
    fn the_job_and_chunk_counts_use_their_indexes() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        let plan = |sql: &str, params: &[&dyn rusqlite::ToSql]| -> String {
            let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows = statement
                .query_map(params, |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            rows.join("\n")
        };
        let live = plan(LIVE_JOB_COUNTS, &[&"s", &false]);
        assert!(
            live.contains("USING INDEX jobs_ready (space_id=? AND state=?)"),
            "{live}"
        );
        let done = plan(DONE_JOB_COUNT, &[&"s"]);
        assert!(
            done.contains("COVERING INDEX jobs_ready (space_id=? AND state=?)"),
            "{done}"
        );
        for sql in [observations::CHUNK_COUNT, observations::CHUNK_EXISTS] {
            let chunks = plan(sql, &[&"s"]);
            assert!(
                chunks.contains("COVERING INDEX") && chunks.contains("(space_id=?)"),
                "{chunks}"
            );
        }
        for text in [&live, &done] {
            assert!(!text.contains("SCAN"), "{text}");
        }
    }
}
