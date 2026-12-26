//! Path references, bounded preparation, selection CAS, and managed image lifecycle.
//! All filesystem/clipboard work runs on bounded blocking workers, never the UI.
use crate::protocol::ValidateArgument;
pub mod clipboard;
mod draft;
mod draft_image;
mod managed_draft;
pub use managed_draft::DraftFile;
mod registration;
mod selection;
use crate::runtime_pin::PinLease;
use selection::snapshot_selection_tx;
mod success;
use crate::omitted_content::{OmissionReason, OmittedContent};
use crate::{
    config::Config,
    protocol::{
        ApiError, AttachmentDetails, AttachmentKind, DEFAULT_LIST_LIMIT, ErrorCode, MAX_BODY_BYTES,
    },
    storage::{DbWorker, StorageError},
};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(crate) use draft::DraftContent;
pub use registration::add_tx;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};
pub(crate) use success::acknowledge_delegated_step_tx;
use success::mark_success_rows_tx;
pub use success::mark_success_tx;
use tokio::{
    sync::Semaphore,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
const INSPECT_ATTACHMENTS: &str =
    "Inspect the saved selection with shellboy attachment list --thread THREAD_ID.";
const ATTACH_HELP: &str = "Check supported file arguments with shellboy attach --help.";

fn io_error(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, message).hint(INSPECT_ATTACHMENTS)
}
fn sql_error(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, error.to_string())
}
fn storage_error(error: StorageError) -> ApiError {
    error.into_api_error()
}
fn stale() -> ApiError {
    ApiError::new(
        ErrorCode::OperationConflict,
        "Attachment selection changed; no API request was started",
    )
    .hint(INSPECT_ATTACHMENTS)
}
fn protected_over_limit(bytes: u64, limit: u64) -> ApiError {
    ApiError::new(ErrorCode::InputLimit, "Current protected attachment files exceed the request limit; request is held for explicit retry")
        .hint("Reduce the selection with shellboy attachment remove --thread THREAD_ID --attachment ATTACHMENT_ID.")
        .details(json!({"protected_bytes":bytes,"limit_bytes":limit}))
}
fn cancelled() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "Attachment preparation cancelled; no API request may start",
    )
    .hint(INSPECT_ATTACHMENTS)
}

#[derive(Clone)]
pub struct BlockingFiles {
    slots: Arc<Semaphore>,
    capacity: usize,
}
impl BlockingFiles {
    pub fn new(workers: usize) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(workers.max(1))),
            capacity: workers.max(1),
        }
    }
    pub fn available(&self) -> usize {
        self.slots.available_permits()
    }
    pub async fn wait_idle(&self) -> Result<(), ApiError> {
        let capacity = u32::try_from(self.capacity).map_err(|_| {
            ApiError::new(
                ErrorCode::ConfigInvalid,
                "File worker count exceeds supported semaphore capacity",
            )
        })?;
        let _all = self
            .slots
            .clone()
            .acquire_many_owned(capacity)
            .await
            .map_err(|_| io_error("File worker pool closed during shutdown"))?;
        Ok(())
    }
    /// A timed-out started closure continues holding its permit until actual exit.
    pub async fn execute<T, F>(
        &self,
        deadline: Instant,
        cancel: CancellationToken,
        operation: F,
    ) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    {
        let permit = tokio::select! { biased; _=cancel.cancelled()=>return Err(cancelled()), permit=tokio::time::timeout_at(deadline,self.slots.clone().acquire_owned())=>permit.map_err(|_|io_error("File preparation timed out waiting for a worker"))?.map_err(|_|io_error("File workers closed"))? };
        let task = Self::spawn(permit, operation);
        tokio::select! { biased; _=cancel.cancelled()=>Err(cancelled()), result=tokio::time::timeout_at(deadline,task)=>result.map_err(|_|io_error("File preparation timed out; the OS read may still occupy a worker"))?.map_err(|_|io_error("File worker failed"))? }
    }

    /// An owner must observe the result of a lifecycle write even during shutdown.
    pub(crate) async fn execute_owned<T, F>(&self, operation: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    {
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| io_error("File workers closed"))?;
        Self::spawn(permit, operation)
            .await
            .map_err(|_| io_error("File worker failed"))?
    }

    fn spawn<T, F>(
        permit: tokio::sync::OwnedSemaphorePermit,
        operation: F,
    ) -> tokio::task::JoinHandle<Result<T, ApiError>>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    {
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            operation()
        })
    }
}
#[derive(Clone, Debug)]
pub struct AttachmentInput {
    pub path: PathBuf,
    pub kind: AttachmentKind,
}
#[derive(Clone, Debug)]
pub struct PlannedAttachment {
    pub path: PathBuf,
    pub kind: AttachmentKind,
    pub observed_bytes: Option<u64>,
    pub content_hash: Option<String>,
    pub managed_id: Option<String>,
}
impl PlannedAttachment {
    pub(crate) fn observe_file(
        path: PathBuf,
        kind: AttachmentKind,
        limit: u64,
        explicit_add: bool,
    ) -> Result<Self, ApiError> {
        let observation = match open_attachment(&path, limit)
            .and_then(|(file, size)| read_attachment(file, size))
        {
            Ok((_, observation)) => Some(observation),
            Err(error) if explicit_add && error.code == ErrorCode::InputLimit => return Err(error),
            Err(_) => None,
        };
        Ok(Self {
            path,
            kind,
            observed_bytes: observation.as_ref().map(|value| value.raw_size),
            content_hash: observation.map(|value| value.hash),
            managed_id: None,
        })
    }

    pub fn source_element(&self, attachment_id: &str) -> Value {
        json!({"type":"attachment_ref","attachment_id":attachment_id,"path":self.path,"content_hash":self.content_hash})
    }
}
#[derive(Clone, Debug)]
pub struct AddPlan {
    pub thread_id: String,
    pub selection_revision: i64,
    pub files: Vec<PlannedAttachment>,
}
#[derive(Clone, Debug)]
pub struct ExplicitAddPlan {
    pub(crate) registration: AddPlan,
    pub(crate) basis: RegistrationBasis,
}

#[derive(Clone, Debug)]
pub(crate) struct RegistrationBasis {
    cwd: String,
    protected_paths: std::collections::BTreeMap<String, String>,
}

impl RegistrationBasis {
    fn read(db: &rusqlite::Connection, thread: &str) -> rusqlite::Result<Option<(Self, i64)>> {
        let target = db
            .query_row(
                "SELECT cwd,selection_revision FROM thread WHERE id=?1 AND deleted_at IS NULL",
                [thread],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((cwd, revision)) = target else {
            return Ok(None);
        };
        let mut query = db.prepare_cached("SELECT s.attachment_id,a.absolute_path FROM attachment_selection s JOIN attachment_ref a ON a.id=s.attachment_id WHERE s.thread_id=?1 AND s.state='active' AND s.protected=1")?;
        let protected_paths = query
            .query_map([thread], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some((
            Self {
                cwd,
                protected_paths,
            },
            revision,
        )))
    }

    pub(crate) fn validate(&self, tx: &Transaction<'_>, thread: &str) -> Result<i64, ApiError> {
        let current = Self::read(tx, thread).map_err(sql_error)?;
        let Some((current, revision)) = current else {
            return Err(ApiError::new(
                ErrorCode::ThreadNotFound,
                "Attachment target Thread was not found or was deleted",
            ));
        };
        // Consumption may remove protection while planning; that only reduces
        // the charge. A different cwd or any unmeasured protected slot is stale.
        if current.cwd != self.cwd
            || current
                .protected_paths
                .iter()
                .any(|(id, path)| self.protected_paths.get(id) != Some(path))
        {
            return Err(ApiError::precondition_changed(
                "attachment_selection",
                None,
                "Attachment inputs changed before acceptance",
            ));
        }
        Ok(revision)
    }
}
#[derive(Debug)]
struct Selected {
    id: String,
    managed_id: Option<String>,
    source_node_id: String,
    source_element_index: usize,
    path: PathBuf,
    kind: AttachmentKind,
    protected: bool,
    active: bool,
    reason: Option<String>,
    attach_hash: Option<String>,
    unreadable_at_attach: bool,
    detached: bool,
}
impl Selected {
    fn filename(&self) -> std::borrow::Cow<'_, str> {
        let leaf = self.path.file_name().unwrap_or_default().to_string_lossy();
        if let (Some(id), Some(leaf)) = (
            &self.managed_id,
            self.path.file_name().and_then(|leaf| leaf.to_str()),
        ) && let Some(name) = original_upload_filename(id, leaf)
        {
            return name.into();
        }
        leaf
    }
}

enum SlotDisposition {
    Eligible,
    Changed,
    Unsupported,
    Unavailable(Option<Arc<str>>),
    SavedExclusion,
    BudgetExclusion,
}

pub use shellboy_protocol::attachment_reply::AttachmentManifest;
#[derive(Clone, Debug)]
pub struct PreparedPlacement {
    pub attachment_id: String,
    pub source_node_id: String,
    pub source_element_index: usize,
    pub content: Vec<Value>,
    pub(crate) detached: bool,
    unsupported_format: bool,
}
/// Keep this value alive throughout the HTTP attempt: it owns managed read/send pins.
pub struct PreparedAttachments {
    pub thread_id: String,
    pub selection_revision: i64,
    pub placements: Vec<PreparedPlacement>,
    pub notices: Vec<String>,
    status: Vec<(Option<String>, String)>,
    pub(crate) sent_suffix: Vec<Value>,
    pub excluded_ids: Vec<String>,
    pub manifest: Vec<AttachmentManifest>,
    _pins: Vec<PinLease>,
    _resources: Vec<Arc<Encoded>>,
}
impl PreparedAttachments {
    /// Preparation appends the placement and its manifest row together.
    pub(crate) fn placements_with_manifest_mut(
        &mut self,
    ) -> impl Iterator<Item = (&PreparedPlacement, &mut AttachmentManifest)> {
        self.placements.iter().zip(&mut self.manifest)
    }

    pub(crate) fn status_parts(&self) -> Vec<Value> {
        let mut result = StatusNotice::default();
        for (_, text) in &self.status {
            result.push(text.clone());
        }
        result.finish()
    }

    /// Project a provider rejection from the same qualified bytes and pins.
    /// No file is observed or reclassified between the rejected send and this cut.
    pub(crate) fn project_rejection(&self, rejected: &[(String, Value)]) -> Self {
        let fact = |id: &str| {
            rejected
                .iter()
                .find_map(|(key, fact)| (key == id).then_some(fact))
        };
        let placements = self
            .placements
            .iter()
            .map(|p| {
                if let Some(omission) = fact(&p.attachment_id) {
                    PreparedPlacement {
                        attachment_id: p.attachment_id.clone(),
                        source_node_id: p.source_node_id.clone(),
                        source_element_index: p.source_element_index,
                        content: vec![crate::omitted_content::render(omission)],
                        detached: p.detached,
                        unsupported_format: false,
                    }
                } else {
                    p.clone()
                }
            })
            .collect();
        let manifest = self
            .manifest
            .iter()
            .cloned()
            .map(|mut row| {
                if fact(&row.attachment_id).is_some() {
                    row.state = "excluded".into();
                    row.first_inclusion = false;
                }
                row.api_item_index = None;
                row.api_content_index = None;
                row.api_content_count = 0;
                row
            })
            .collect();
        Self {
            thread_id: self.thread_id.clone(),
            selection_revision: self.selection_revision,
            placements,
            notices: self.notices.clone(),
            status: self
                .status
                .iter()
                .filter(|(id, _)| id.as_deref().is_none_or(|id| fact(id).is_none()))
                .cloned()
                .collect(),
            sent_suffix: Vec::new(),
            excluded_ids: self.excluded_ids.clone(),
            manifest,
            _pins: self._pins.clone(),
            _resources: self._resources.clone(),
        }
    }
}
impl std::fmt::Debug for PreparedAttachments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAttachments")
            .field("thread_id", &self.thread_id)
            .field("selection_revision", &self.selection_revision)
            .field("manifest", &self.manifest)
            .field("excluded_ids", &self.excluded_ids)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    hash: String,
    raw_size: u64,
    mime: Option<&'static str>,
}
#[derive(Debug)]
struct Encoded {
    base64: String,
    observation: Observation,
}
impl Encoded {
    fn bytes(&self) -> usize {
        self.base64.len() + self.observation.hash.len() + self.observation.mime.map_or(0, str::len)
    }
}
struct CacheEntry {
    content: Arc<Encoded>,
    touched: u64,
}
#[derive(Default)]
struct Cache {
    budget: usize,
    entries: BTreeMap<PathBuf, CacheEntry>,
    bytes: usize,
    clock: u64,
    objects: Vec<Weak<Encoded>>,
}
#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub retained_bytes: usize,
    pub live_encoded_bytes: usize,
    pub pinned_bytes: usize,
    pub entries: usize,
}
#[derive(Clone)]
pub struct AttachmentService {
    draft_images: Arc<tokio::sync::Mutex<draft_image::DraftImages>>,
    database: DbWorker,
    config: Config,
    data_dir: PathBuf,
    instance_id: String,
    pub workers: BlockingFiles,
    control_workers: BlockingFiles,
    cache: Arc<Mutex<Cache>>,
    /// The managed-retention background requester (one outstanding unit).
    requester: Arc<tokio::sync::Mutex<crate::storage::BackgroundRequester>>,
}
impl AttachmentService {
    /// The owner's small pool for control-path files; shutdown already waits for it.
    pub(crate) fn control_files(&self) -> BlockingFiles {
        self.control_workers.clone()
    }
    pub fn new(
        database: DbWorker,
        config: &Config,
        data_dir: PathBuf,
        instance_id: String,
    ) -> Self {
        Self {
            draft_images: Default::default(),
            requester: Arc::new(tokio::sync::Mutex::new(
                crate::storage::BackgroundRequester::new(database.clone()),
            )),
            database,
            config: config.clone(),
            data_dir,
            instance_id,
            workers: BlockingFiles::new(config.workers.attachment),
            control_workers: BlockingFiles::new(config.workers.control_file),
            cache: Arc::new(Mutex::new(Cache {
                budget: config.cache.attachment_base64_bytes as usize,
                ..Cache::default()
            })),
        }
    }
    pub async fn wait_idle(&self) -> Result<(), ApiError> {
        tokio::try_join!(self.workers.wait_idle(), self.control_workers.wait_idle())?;
        Ok(())
    }
    pub fn cache_stats(&self) -> CacheStats {
        let mut cache = self.cache.lock().expect("attachment cache poisoned");
        cache.objects.retain(|o| o.strong_count() > 0);
        let retained: HashSet<_> = cache
            .entries
            .values()
            .map(|e| Arc::as_ptr(&e.content))
            .collect();
        let mut stats = CacheStats {
            retained_bytes: cache.bytes,
            entries: cache.entries.len(),
            ..CacheStats::default()
        };
        for object in &cache.objects {
            if let Some(object) = object.upgrade() {
                stats.live_encoded_bytes += object.bytes();
                if Arc::strong_count(&object)
                    > if retained.contains(&Arc::as_ptr(&object)) {
                        2
                    } else {
                        1
                    }
                {
                    stats.pinned_bytes += object.bytes();
                }
            }
        }
        stats
    }
    fn deadline(&self) -> Instant {
        Instant::now() + Duration::from_millis(self.config.io.file_prepare_timeout_ms)
    }
    pub async fn plan_add(
        &self,
        thread_id: &str,
        files: Vec<AttachmentInput>,
        cancel: CancellationToken,
    ) -> Result<AddPlan, ApiError> {
        self.plan_registration(thread_id, files, cancel, false)
            .await
            .map(|(plan, _)| plan)
    }

    pub(crate) async fn plan_draft_add(
        &self,
        thread_id: &str,
        files: Vec<AttachmentInput>,
        cancel: CancellationToken,
    ) -> Result<(AddPlan, RegistrationBasis), ApiError> {
        self.plan_registration(thread_id, files, cancel, false)
            .await
    }

    pub async fn plan_explicit_add(
        &self,
        thread_id: &str,
        files: Vec<AttachmentInput>,
        cancel: CancellationToken,
    ) -> Result<ExplicitAddPlan, ApiError> {
        self.plan_registration(thread_id, files, cancel, true)
            .await
            .map(|(registration, basis)| ExplicitAddPlan {
                registration,
                basis,
            })
    }

    async fn plan_registration(
        &self,
        thread_id: &str,
        files: Vec<AttachmentInput>,
        cancel: CancellationToken,
        explicit_add: bool,
    ) -> Result<(AddPlan, RegistrationBasis), ApiError> {
        let thread = thread_id.to_owned();
        let (basis, revision) = self
            .database
            .call(move |db| Ok(RegistrationBasis::read(db, &thread)?))
            .await
            .map_err(|error| storage_error(error).scope_storage_operation())?
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::ThreadNotFound,
                    "Attachment target Thread was not found or was deleted",
                )
                .hint("Check the target with shellboy thread get --thread THREAD_ID.")
            })?;
        let cwd = PathBuf::from(&basis.cwd);
        let protected = basis.protected_paths.values().cloned().collect::<Vec<_>>();
        let limit = self.config.limits.attachment_request_bytes;
        let file_limit = self.config.limits.attachment_file_bytes;
        let deadline = self.deadline();
        let planned = self
            .workers
            .execute(deadline, cancel, move || {
                let mut total = 0u64;
                for path in protected {
                    if let Ok(meta) = std::fs::metadata(path)
                        && meta.is_file()
                        && meta.len() <= file_limit
                    {
                        total = total
                            .checked_add(meta.len())
                            .ok_or_else(|| io_error("Attachment byte count overflow"))?;
                    }
                }
                let mut result = Vec::new();
                for file in files {
                    let path = if file.path.is_absolute() {
                        file.path
                    } else {
                        cwd.join(file.path)
                    };
                    if path.as_os_str().is_empty() {
                        return Err(io_error("Attachment path is empty"));
                    }
                    let planned =
                        PlannedAttachment::observe_file(path, file.kind, file_limit, explicit_add)?;
                    total = total
                        .checked_add(planned.observed_bytes.unwrap_or(0))
                        .ok_or_else(|| io_error("Attachment byte count overflow"))?;
                    result.push(planned);
                }
                if total > limit {
                    return Err(ApiError::new(
                        ErrorCode::InputLimit,
                        "New protected attachments exceed the request raw-byte limit",
                    )
                    .hint("Use shellboy attach PATH with a smaller file selection.")
                    .details(json!({"protected_bytes":total,"limit_bytes":limit})));
                }
                Ok(result)
            })
            .await?;
        Ok((
            AddPlan {
                thread_id: thread_id.into(),
                selection_revision: revision,
                files: planned,
            },
            basis,
        ))
    }
    /// Register references already declared in the immutable source payload.
    /// This does not append content to an existing node.
    pub async fn add(
        &self,
        plan: AddPlan,
        source_node_id: Option<String>,
    ) -> Result<Vec<AttachmentDetails>, ApiError> {
        self.database
            .call(move |db| {
                let tx = db.transaction()?;
                match add_tx(&tx, &plan, source_node_id.as_deref()) {
                    Ok(result) => {
                        tx.commit()?;
                        Ok(Ok(result))
                    }
                    Err(error) => Ok(Err(error)),
                }
            })
            .await
            .map_err(storage_error)?
    }
    pub async fn prepare(
        &self,
        thread_id: &str,
        cancel: CancellationToken,
        force_reload: bool,
    ) -> Result<PreparedAttachments, ApiError> {
        self.prepare_selected(thread_id, cancel, force_reload, None)
            .await
    }
    pub(crate) async fn prepare_at_revision(
        &self,
        thread_id: &str,
        cancel: CancellationToken,
        force_reload: bool,
        expected_revision: i64,
    ) -> Result<PreparedAttachments, ApiError> {
        self.prepare_selected(thread_id, cancel, force_reload, Some(expected_revision))
            .await
    }
    async fn prepare_selected(
        &self,
        thread_id: &str,
        cancel: CancellationToken,
        force_reload: bool,
        expected_revision: Option<i64>,
    ) -> Result<PreparedAttachments, ApiError> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let thread = thread_id.to_owned();
        let projection = cancel.clone();
        let snapshot = crate::control::db::read_only_with_cancel(
            &self.database,
            "AttachmentSelection",
            Some(cancel.clone()),
            move |tx| snapshot_selection_tx(tx, &thread, expected_revision, &projection),
        )
        .await;
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        self.prepare_snapshot(
            thread_id,
            cancel,
            force_reload,
            snapshot?,
            observe_attachment,
        )
        .await
    }

    async fn pin_for_observation(
        &self,
        thread: &str,
        revision: i64,
        managed: String,
        cancel: &CancellationToken,
    ) -> Result<PinLease, ApiError> {
        let lease = PinLease::new(&self.database);
        let insert = lease.clone();
        let thread = thread.to_owned();
        let instance = self.instance_id.clone();
        let cancel = cancel.clone();
        self.database
            .call(move |db| {
                if cancel.is_cancelled() {
                    return Err(cancelled().into());
                }
                let tx = db.transaction()?;
                selection::pin_managed_tx(
                    &tx,
                    &thread,
                    &instance,
                    revision,
                    insert.prefix(),
                    &managed,
                )?;
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(storage_error)?;
        Ok(lease)
    }

    async fn prepare_snapshot(
        &self,
        thread_id: &str,
        cancel: CancellationToken,
        force_reload: bool,
        snapshot: selection::SelectionSnapshot,
        observe: impl Fn(&Path, u64, bool, &Mutex<Cache>) -> Result<ReadEvidence, ApiError>
        + Clone
        + Send
        + 'static,
    ) -> Result<PreparedAttachments, ApiError> {
        let selection::SelectionSnapshot {
            revision, selected, ..
        } = snapshot;
        let deadline = self.deadline();
        let file_limit = self.config.limits.attachment_file_bytes;
        let limit = self.config.limits.attachment_request_bytes;
        // Group duplicate slots without letting path spelling reorder reads.
        let mut groups = Vec::<(&Path, Vec<usize>)>::new();
        let mut by_path = std::collections::HashMap::<&Path, usize>::new();
        let mut dispositions = Vec::with_capacity(selected.len());
        for (index, slot) in selected.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            if !slot.active {
                dispositions.push(Some(SlotDisposition::SavedExclusion));
            } else if slot.unreadable_at_attach {
                dispositions.push(Some(SlotDisposition::Unavailable(None)));
            } else {
                dispositions.push(None);
                let path = slot.path.as_path();
                let group = *by_path.entry(path).or_insert_with(|| {
                    groups.push((path, Vec::new()));
                    groups.len() - 1
                });
                groups[group].1.push(index);
            }
        }
        let mut pins = Vec::new();
        let mut observed = BTreeMap::new();
        let mut kept = BTreeMap::<&Path, (ReadEvidence, usize)>::new();
        let mut past = BTreeMap::<usize, (&Path, u64)>::new();
        let mut cutoff = None;
        let mut protected = 0u64;
        let mut total = 0u64;
        for (path, slots) in groups {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let read_path = path.to_owned();
            let cache = self.cache.clone();
            let observe = observe.clone();
            let evidence = if Instant::now() >= deadline {
                Err(Arc::<str>::from(
                    "File preparation timed out before observation",
                ))
            } else {
                let pin = if let Some(managed) = selected[slots[0]].managed_id.clone() {
                    let lease = self
                        .pin_for_observation(thread_id, revision, managed, &cancel)
                        .await?;
                    pins.push(lease.clone());
                    Some(lease)
                } else {
                    None
                };
                let hashes: Vec<_> = slots
                    .iter()
                    .map(|&i| selected[i].attach_hash.clone())
                    .collect();
                self.workers
                    .execute(deadline, cancel.clone(), move || {
                        let _pin = pin;
                        let evidence = observe(&read_path, file_limit, force_reload, &cache)?;
                        let observation = evidence.observation().clone();
                        let mut eligible = false;
                        let slots: Vec<_> = hashes
                            .into_iter()
                            .map(|hash| {
                                if hash.is_some_and(|hash| hash != observation.hash) {
                                    SlotDisposition::Changed
                                } else if observation.mime.is_none() {
                                    SlotDisposition::Unsupported
                                } else {
                                    eligible = true;
                                    SlotDisposition::Eligible
                                }
                            })
                            .collect();
                        Ok((observation, slots, eligible.then_some(evidence)))
                    })
                    .await
                    .map_err(|e| Arc::<str>::from(e.message))
            };
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let (observation, outcomes, evidence) = match evidence {
                Ok(value) => value,
                Err(error) => {
                    for index in slots {
                        dispositions[index] =
                            Some(SlotDisposition::Unavailable(Some(error.clone())));
                    }
                    continue;
                }
            };
            let bytes = observation.raw_size;
            observed.insert(path.to_owned(), observation);
            let mut refs = 0;
            for (index, disposition) in slots.into_iter().zip(outcomes) {
                let slot = &selected[index];
                if !matches!(disposition, SlotDisposition::Eligible) {
                    dispositions[index] = Some(disposition);
                    continue;
                }
                if slot.protected {
                    protected = protected
                        .checked_add(bytes)
                        .ok_or_else(|| io_error("Attachment size overflow"))?;
                } else if cutoff.is_some_and(|before| index <= before) {
                    dispositions[index] = Some(SlotDisposition::BudgetExclusion);
                    continue;
                } else {
                    past.insert(index, (path, bytes));
                }
                dispositions[index] = Some(disposition);
                total = total
                    .checked_add(bytes)
                    .ok_or_else(|| io_error("Attachment size overflow"))?;
                refs += 1;
            }
            if protected > limit {
                return Err(protected_over_limit(protected, limit));
            }
            if refs > 0 {
                kept.insert(
                    path,
                    (evidence.expect("eligible slots retain byte evidence"), refs),
                );
            }
            // Capacity only gets tighter as candidates arrive. Once an old slot
            // falls outside the retained suffix, it can never qualify again.
            while total > limit {
                let (index, (path, bytes)) = past.pop_first().expect("protected fits");
                cutoff = Some(index);
                dispositions[index] = Some(SlotDisposition::BudgetExclusion);
                total -= bytes;
                let (_, refs) = kept.get_mut(path).expect("retained path");
                *refs -= 1;
                if *refs == 0 {
                    kept.remove(path);
                }
            }
        }
        let mut encoded = BTreeMap::new();
        for (path, (evidence, _)) in kept {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            encoded.insert(path.to_owned(), evidence.encode(path, &self.cache));
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let mut result = PreparedAttachments {
            thread_id: thread_id.into(),
            selection_revision: revision,
            placements: Vec::new(),
            notices: Vec::new(),
            status: Vec::new(),
            sent_suffix: Vec::new(),
            excluded_ids: Vec::new(),
            manifest: Vec::new(),
            _pins: pins,
            _resources: Vec::new(),
        };
        let mut notice_bytes = serde_json::to_vec(&json!({"role":"developer","content":[]}))
            .unwrap()
            .len();
        let mut notice_content_count = 0;
        for (s, disposition) in selected.into_iter().zip(dispositions) {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let disposition = disposition.expect("every selected slot has an observation outcome");
            let notice_start = result.notices.len();
            let kind = if s.kind == AttachmentKind::Image {
                "image"
            } else {
                "file"
            };
            let mut expansion = Vec::new();
            let mut manifest = AttachmentManifest {
                attachment_id: s.id.clone(),
                source_node_id: s.source_node_id.clone(),
                source_element_index: s.source_element_index,
                api_item_index: None,
                api_content_index: None,
                api_content_count: 0,
                first_inclusion: s.protected,
                previous_hash: s.attach_hash.clone(),
                omission_reason: None,
                path: s.path.clone(),
                kind: kind.into(),
                state: "ready".into(),
                raw_size: None,
                content_hash: None,
                mime_type: None,
                changed: false,
                error: None,
            };
            let saved = s
                .reason
                .as_deref()
                .and_then(|reason| reason.strip_prefix("provider_rejection:"))
                .map(serde_json::from_str::<Value>)
                .transpose()
                .map_err(|_| io_error("Invalid saved provider rejection placeholder"))?;
            if let Some(fact) = saved.as_ref() {
                manifest.state = "excluded".into();
                manifest.first_inclusion = false;
                manifest.api_content_count = 1;
                result.placements.push(PreparedPlacement {
                    attachment_id: s.id,
                    source_node_id: s.source_node_id,
                    source_element_index: s.source_element_index,
                    content: vec![crate::omitted_content::render(fact)],
                    detached: s.detached,
                    unsupported_format: false,
                });
                result.manifest.push(manifest);
                continue;
            }
            match &disposition {
                SlotDisposition::SavedExclusion | SlotDisposition::BudgetExclusion => {
                    manifest.state = "excluded".into();
                    let budget = matches!(disposition, SlotDisposition::BudgetExclusion);
                    let reason = if budget {
                        result.excluded_ids.push(s.id.clone());
                        "request raw-byte limit"
                    } else {
                        match s.reason.as_deref() {
                            Some("context_replacement_reported") => "context_replacement",
                            Some(reason) => reason,
                            None => "previously excluded",
                        }
                    };
                    let notice = if s.detached {
                        format!(
                            "Shellboy attachment exclusion v1: {}",
                            exclusion_notice(&s, thread_id, reason)
                        )
                    } else {
                        format!(
                            "Attachment excluded from sending: {} ({reason}); reattach its path to include it again",
                            s.path.display()
                        )
                    };
                    result.notices.push(notice.clone());
                    if s.detached {
                        expansion.push(json!({"type":"input_text","text":notice}));
                    } else if budget {
                        result.status.push((None, format!(
                        "Attachment excluded from sending: id={} source={} ({reason}); reattach its path to include it again",
                        s.id, s.source_node_id
                    )));
                    }
                }
                SlotDisposition::Eligible | SlotDisposition::Changed => {
                    let content = &observed[&s.path];
                    manifest.raw_size = Some(content.raw_size);
                    manifest.content_hash = Some(content.hash.clone());
                    manifest.mime_type = content.mime.map(str::to_owned);
                    if matches!(disposition, SlotDisposition::Changed) {
                        manifest.state = "observed".into();
                        manifest.changed = true;
                        manifest.omission_reason = Some(OmissionReason::AttachmentChanged);
                    } else {
                        let content_bytes = &encoded[&s.path];
                        let data = format!(
                            "data:{};base64,{}",
                            content.mime.expect("sendable format"),
                            content_bytes.base64
                        );
                        expansion.push(if s.kind == AttachmentKind::Image {
                            json!({"type":"input_image","image_url":data,"detail":"auto"})
                        } else {
                            json!({"type":"input_file","filename":s.filename(),"file_data":data})
                        });
                        result._resources.push(content_bytes.clone());
                    }
                }
                SlotDisposition::Unsupported | SlotDisposition::Unavailable(_) => {
                    let error = match &disposition {
                        SlotDisposition::Unsupported => UNSUPPORTED_FORMAT_ERROR,
                        SlotDisposition::Unavailable(error) => error
                            .as_deref()
                            .unwrap_or("Attachment was unreadable when attached"),
                        _ => unreachable!("unavailable disposition"),
                    };
                    manifest.state = "unavailable".into();
                    manifest.omission_reason = Some(OmissionReason::AttachmentUnavailable);
                    manifest.error = Some(error.to_owned());
                    let notice = format!(
                        "Attachment unavailable: {} ({error}); inspect the saved selection with shellboy attachment list --thread {thread_id}",
                        s.path.display()
                    );
                    result.notices.push(notice);
                }
            }
            if manifest.first_inclusion && !s.detached {
                result.status.push((
                    Some(s.id.clone()),
                    format!(
                        "Shellboy attachment first inclusion: id={} source={}",
                        s.id, s.source_node_id
                    ),
                ));
            }
            let mut content = Vec::new();
            if !s.detached {
                if let Some(reason) = manifest.omission_reason {
                    let fact = OmittedContent {
                        reason,
                        reference: json!({"attachment_id":s.id,"path":s.path,"kind":kind}),
                        fingerprint: s.attach_hash.clone(),
                        retained: false,
                        read: match disposition {
                            SlotDisposition::Changed => {
                                "Content changed since it was attached. Read the current text file through the shell, or use shellboy attach PATH --kind KIND to send it as a new attachment."
                            }
                            SlotDisposition::Unsupported => {
                                "Unsupported attachment format; the file was not sent. Convert it to a supported text, image, or PDF format, then use shellboy attach PATH --kind KIND to send it as a new attachment."
                            }
                            _ => {
                                "The attached file could not be read. Read the current text file through the shell, or use shellboy attach PATH --kind KIND to send it as a new attachment."
                            }
                        },
                    };
                    let part = crate::omitted_content::render(&fact);
                    result
                        .notices
                        .push(part["text"].as_str().expect("text placeholder").to_owned());
                    content.push(part);
                } else if manifest.state == "excluded" {
                    content.push(json!({"type":"input_text","text":format!("Attachment excluded from sending: {}", s.path.display())}));
                } else {
                    let facts = json!({"attachment_id":s.id,"source_node_id":s.source_node_id,
                        "source_element_index":s.source_element_index,"path":s.path,
                        "content_hash":manifest.content_hash});
                    content.push(json!({"type":"input_text","text":format!("[Shellboy attachment metadata] {facts}")}));
                }
            }
            content.extend(expansion);
            if s.detached {
                // Account for the complete extra developer item, including JSON escaping.
                let bytes = serde_json::to_vec(&content).unwrap().len() - 2
                    + usize::from(notice_content_count > 0);
                if notice_bytes + bytes > MAX_BODY_BYTES as usize {
                    result.notices.truncate(notice_start);
                    continue;
                }
                notice_bytes += bytes;
                notice_content_count += content.len();
            }
            manifest.api_content_count = content.len();
            result.placements.push(PreparedPlacement {
                attachment_id: s.id,
                source_node_id: s.source_node_id,
                source_element_index: s.source_element_index,
                content,
                detached: s.detached,
                unsupported_format: matches!(disposition, SlotDisposition::Unsupported),
            });
            result.manifest.push(manifest);
        }
        Ok(result)
    }
    /// Call only after successful HTTP acceptance/completion and the driver's
    /// generation check. Failed attempts must not change comparison baselines.
    pub async fn mark_success(
        &self,
        prepared: &PreparedAttachments,
        attempt_id: &str,
    ) -> Result<(), ApiError> {
        let attempt = attempt_id.to_owned();
        let thread = prepared.thread_id.clone();
        let ids: Vec<_> = prepared
            .manifest
            .iter()
            .map(|m| m.attachment_id.clone())
            .collect();
        self.database
            .call(move |db| {
                let tx = db.transaction()?;
                mark_success_rows_tx(&tx, &thread, &attempt, &ids).map_err(StorageError::from)?;
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(storage_error)
    }
}

/// Exclude binaries whose original nodes leave the adopted conversation path.
/// The compaction caller validates the old selection and adopts its new path in
/// this transaction; select_path performs the single thread revision increment.
pub fn exclude_replaced_sources_tx(
    tx: &Transaction<'_>,
    thread: &str,
    sources: &[String],
) -> Result<usize, StorageError> {
    exclude_replaced_sources_with_outputs(tx, thread, sources, &mut Default::default())
}

pub(crate) fn exclude_replaced_sources_with_outputs(
    tx: &Transaction<'_>,
    thread: &str,
    sources: &[String],
    outputs: &mut crate::control::outputs::Batch,
) -> Result<usize, StorageError> {
    let mut removed = 0;
    let mut statement=tx.prepare("UPDATE attachment_selection SET state='excluded',reason='context_replacement',protected=0,revision=revision+1 WHERE thread_id=?1 AND state='active' AND attachment_id IN (SELECT id FROM attachment_ref WHERE source_node_id=?2) RETURNING attachment_id")?;
    for source in sources {
        let rows = statement.query_map(params![thread, source], |row| row.get(0))?;
        for id in rows {
            outputs.attachment(thread, id?);
            removed += 1;
        }
    }
    Ok(removed)
}

/// Bound the saved developer item, including JSON escaping. Keep detached
/// exclusions on their separate, retryable budget; these entries are advisories.
#[derive(Default)]
struct StatusNotice {
    parts: Vec<Value>,
    bytes: usize,
    omitted: usize,
}
impl StatusNotice {
    fn push(&mut self, text: String) {
        let part = json!({"type":"input_text","text":text});
        let bytes = part.to_string().len() + 1;
        // Reserve ample room for the developer wrapper and overflow counter.
        if self.bytes + bytes <= MAX_BODY_BYTES as usize - 256 {
            self.bytes += bytes;
            self.parts.push(part);
        } else {
            self.omitted += 1;
        }
    }

    fn finish(mut self) -> Vec<Value> {
        if self.omitted > 0 {
            self.parts.push(json!({"type":"input_text","text":format!(
                "Shellboy omitted {} attachment status notices; inspect current details with shellboy attachment list --thread THREAD_ID", self.omitted
            )}));
        }
        self.parts
    }
}

/// Bounded path metadata, never a statement that file bytes were read.
fn exclusion_notice(selection: &Selected, thread: &str, reason: &str) -> Value {
    let path = selection.path.to_string_lossy();
    let end = path.floor_char_boundary(path.len().min(MAX_BODY_BYTES as usize / 16));
    let path_hash = crate::digest::sha256_hex(path.as_bytes());
    json!({
        "attachment_id": selection.id, "source_node_id": selection.source_node_id,
        "path": &path[..end], "path_truncated": end < path.len(),
        "path_utf8_bytes": path.len(), "path_utf8_sha256": path_hash,
        "reason": reason, "binary_included": false,
        "recovery": "reattach the path with a new attachment ID",
        "details_command": format!("shellboy attachment list --thread {thread}")
    })
}

pub(crate) fn delivery_status(
    db: &Connection,
    thread: &str,
    source: &str,
) -> rusqlite::Result<String> {
    db.query_row("SELECT CASE WHEN EXISTS(SELECT 1 FROM thread_path WHERE thread_id=?1 AND node_id=?2) THEN 'applied' ELSE COALESCE((SELECT status FROM attachment_delivery WHERE thread_id=?1 AND node_id=?2),'accepted') END",params![thread,source],|r|r.get(0))
}
pub const ATTACHMENT_LIST_SQL: &str = "SELECT a.id,a.absolute_path,a.input_kind,a.ownership,s.state,CASE WHEN s.reason='context_replacement_reported' THEN 'context_replacement' ELSE s.reason END,a.source_node_id,m.state,m.deleted_reason,s.selected_order FROM attachment_selection s INDEXED BY attachment_page_order JOIN attachment_ref a ON a.id=s.attachment_id LEFT JOIN managed_file m ON m.absolute_path=a.absolute_path WHERE s.thread_id=?1 AND s.selected_order<=?2 AND (s.selected_order,s.attachment_id)>(?3,?4) ORDER BY s.selected_order,s.attachment_id LIMIT ?5";

/// Filesystem observations run only on a file/display worker, not the DB lane.
pub(crate) fn observe_page(items: &[AttachmentDetails]) -> Vec<AttachmentDetails> {
    let mut items = items.to_vec();
    for item in &mut items {
        if item.unavailable_reason.is_some() {
            continue;
        }
        item.unavailable_reason = match std::fs::metadata(&item.path) {
            Ok(meta) if meta.is_file() => {
                std::fs::File::open(&item.path).err().map(|e| e.to_string())
            }
            Ok(_) => Some("Attachment path is not a regular file".into()),
            Err(error) => Some(error.to_string()),
        };
    }
    items
}

/// Pure precedence of saved facts, shared by exact CLI and bounded display.
/// Call only with known (not size-limited) reason cells.
pub(crate) fn saved_unavailable_reason(
    managed_state: Option<&str>,
    managed_reason: Option<&str>,
    selection_reason: Option<&str>,
) -> Option<String> {
    match managed_state {
        Some(state) if state != "ready" => Some(format!(
            "{} ({state})",
            managed_reason.unwrap_or("Managed attachment unavailable")
        )),
        _ => selection_reason.map(str::to_owned),
    }
}

const ATTACHMENT_EXACT_SQL: &str = "SELECT a.id,a.absolute_path,a.input_kind,a.ownership,s.state,CASE WHEN s.reason='context_replacement_reported' THEN 'context_replacement' ELSE s.reason END,a.source_node_id,m.state,m.deleted_reason,s.selected_order FROM json_each(?2) q CROSS JOIN attachment_selection s ON s.thread_id=?1 AND s.attachment_id=q.value JOIN attachment_ref a ON a.id=s.attachment_id LEFT JOIN managed_file m ON m.absolute_path=a.absolute_path ORDER BY s.selected_order,s.attachment_id";

// Only the Windows local-drive namespace used for managed files has this label.
fn managed_attachment_display_path(path: &str) -> Option<String> {
    let label = path.strip_prefix(r"\\?\")?;
    match label.as_bytes() {
        [b'A'..=b'Z' | b'a'..=b'z', b':', b'\\', ..] => Some(label.to_owned()),
        _ => None,
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn managed_attachment_display_path_is_only_a_verbatim_drive_label() {
    assert_eq!(
        managed_attachment_display_path(r"\\?\D:\managed\clipboard\image.png").as_deref(),
        Some(r"D:\managed\clipboard\image.png")
    );
    for path in [
        r"\\?\UNC\host\share\image.png",
        r"\\?\Volume{fixture}\image.png",
        r"\\?\D:image.png",
        r"D:\image.png",
        "/managed/image.png",
    ] {
        assert_eq!(managed_attachment_display_path(path), None, "{path}");
    }
}

fn saved_selection(
    db: &Connection,
    thread_id: &str,
    row: &rusqlite::Row<'_>,
) -> Result<AttachmentDetails, ApiError> {
    let kind: String = row.get(2).map_err(sql_error)?;
    let source: String = row.get(6).map_err(sql_error)?;
    let path: String = row.get(1).map_err(sql_error)?;
    let managed = row.get::<_, String>(3).map_err(sql_error)? == "managed_clipboard";
    Ok(AttachmentDetails {
        delivery_status: delivery_status(db, thread_id, &source).map_err(sql_error)?,
        source_node_id: source,
        attachment_id: row.get(0).map_err(sql_error)?,
        thread_id: thread_id.into(),
        display_path: managed
            .then(|| managed_attachment_display_path(&path))
            .flatten(),
        path,
        kind: if kind == "image" {
            AttachmentKind::Image
        } else {
            AttachmentKind::File
        },
        managed,
        selected: row.get::<_, String>(4).map_err(sql_error)? == "active",
        unavailable_reason: {
            let state: Option<String> = row.get(7).map_err(sql_error)?;
            let managed_unavailable = state.as_deref().is_some_and(|state| state != "ready");
            let reason: Option<String> = row
                .get(if managed_unavailable { 8 } else { 5 })
                .map_err(sql_error)?;
            saved_unavailable_reason(
                state.as_deref(),
                managed_unavailable.then_some(reason.as_deref()).flatten(),
                (!managed_unavailable)
                    .then_some(reason.as_deref())
                    .flatten(),
            )
        },
    })
}

pub(crate) fn output_orders(
    db: &Connection,
    thread: &str,
    ids: &std::collections::BTreeSet<String>,
) -> rusqlite::Result<std::collections::BTreeMap<String, i64>> {
    if ids.is_empty() {
        return Ok(Default::default());
    }
    let keys = serde_json::to_string(ids).expect("attachment keys serialize");
    let mut stmt = db.prepare("SELECT s.attachment_id,s.selected_order FROM json_each(?2) q CROSS JOIN attachment_selection s ON s.thread_id=?1 AND s.attachment_id=q.value")?;
    stmt.query_map(params![thread, keys], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

pub(crate) fn output_items(
    db: &Connection,
    thread: &str,
    ids: &std::collections::BTreeSet<String>,
    mut visit: impl FnMut(shellboy_protocol::outputs_reply::SavedOutputAttachment) -> bool,
) -> Result<bool, ApiError> {
    if ids.is_empty() {
        return Ok(true);
    }
    let mut stmt = db.prepare(ATTACHMENT_EXACT_SQL).map_err(sql_error)?;
    let keys = serde_json::to_string(ids).expect("attachment keys serialize");
    let mut rows = stmt.query(params![thread, keys]).map_err(sql_error)?;
    while let Some(row) = rows.next().map_err(sql_error)? {
        if !visit(shellboy_protocol::outputs_reply::SavedOutputAttachment {
            row: saved_selection(db, thread, row)?,
            selected_order: row.get(9).map_err(sql_error)?,
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn visit_outputs_prefix(
    db: &Connection,
    thread: &str,
    limit: u32,
    byte_limit: usize,
    mut visit: impl FnMut(shellboy_protocol::outputs_reply::SavedOutputAttachment) -> bool,
) -> Result<Option<shellboy_protocol::outputs_reply::OutputsPrefix>, ApiError> {
    use shellboy_protocol::outputs_reply::{OutputsPrefix, SavedOutputAttachment};
    let mut stmt = db.prepare(ATTACHMENT_LIST_SQL).map_err(sql_error)?;
    let mut rows = stmt
        .query(params![thread, i64::MAX, 0, "", limit + 1])
        .map_err(sql_error)?;
    let mut remaining = byte_limit;
    let mut count = 0;
    while let Some(row) = rows.next().map_err(sql_error)? {
        if count == limit as usize {
            return Ok(Some(OutputsPrefix::RowLimit));
        }
        let item = SavedOutputAttachment {
            row: saved_selection(db, thread, row)?,
            selected_order: row.get(9).map_err(sql_error)?,
        };
        let bytes = crate::model::wire_bytes::json_len(&item)
            .map_err(|e| crate::storage::save_error(e.to_string()))? as usize
            + usize::from(count != 0);
        let Some(left) = remaining.checked_sub(bytes) else {
            return Ok(Some(if count == 0 {
                OutputsPrefix::FirstRowTooLarge
            } else {
                OutputsPrefix::ByteLimit
            }));
        };
        remaining = left;
        count += 1;
        if !visit(item) {
            return Ok(None);
        }
    }
    Ok(Some(OutputsPrefix::Complete))
}

// Version 1 used a History revision and reusable attachment orders.
const ATTACHMENT_CURSOR_VERSION: u32 = 2;

fn list_watermark(db: &Connection, thread_id: &str) -> Result<u64, ApiError> {
    db
        .query_row(
            "SELECT COALESCE((SELECT selected_order FROM attachment_selection INDEXED BY attachment_page_order WHERE thread_id=t.id ORDER BY selected_order DESC,attachment_id DESC LIMIT 1),0) FROM thread t WHERE t.id=?1",
            [thread_id],
            |row| Ok(row.get::<_, i64>(0)? as u64),
        )
        .optional()
        .map_err(sql_error)?
        .ok_or_else(|| ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"))
}

fn list_cursor(thread_id: &str, watermark: u64, order: i64, id: &str) -> Result<String, ApiError> {
    crate::protocol::PageCursor {
        version: ATTACHMENT_CURSOR_VERSION,
        scope: "attachment.list".into(),
        filter: thread_id.into(),
        last_sort_key: format!("{order}:{id}"),
        watermark,
        revision: 0,
        encoding: None,
    }
    .encode()
}

pub(crate) fn outputs_list_cursor(
    db: &Connection,
    thread: &str,
    last: &shellboy_protocol::outputs_reply::SavedOutputAttachment,
) -> Result<String, ApiError> {
    let watermark = list_watermark(db, thread)?;
    list_cursor(
        thread,
        watermark,
        last.selected_order,
        &last.row.attachment_id,
    )
}

pub fn list_tx(
    db: &Connection,
    args: &crate::protocol::AttachmentListArgs,
) -> Result<
    crate::protocol::RecordPage<AttachmentDetails, crate::protocol::ThreadScopeFilter>,
    ApiError,
> {
    use crate::protocol::{PageCursor, RecordPage, ThreadScopeFilter};
    args.validate()?;
    let thread_id = args.thread_id.as_deref().unwrap_or_default();
    if let Some(ids) = &args.attachment_ids {
        let exists: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1)",
                [thread_id],
                |r| r.get(0),
            )
            .map_err(sql_error)?;
        if !exists {
            return Err(ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"));
        }
        let encoded = serde_json::to_string(ids).expect("attachment IDs serialize");
        let mut statement = db.prepare(ATTACHMENT_EXACT_SQL).map_err(sql_error)?;
        let mut rows = statement
            .query(params![thread_id, encoded])
            .map_err(sql_error)?;
        let mut items = Vec::with_capacity(ids.len());
        while let Some(row) = rows.next().map_err(sql_error)? {
            items.push(saved_selection(db, thread_id, row)?);
        }
        return Ok(RecordPage::new(
            args.limit,
            ThreadScopeFilter {
                thread_id: thread_id.into(),
            },
            items,
            None,
        ));
    }
    let max_order = list_watermark(db, thread_id)?;
    let (watermark, after_order, after_id) = if let Some(token) = &args.cursor {
        let cursor = PageCursor::decode_version(
            token,
            "attachment.list",
            thread_id,
            0,
            None,
            ATTACHMENT_CURSOR_VERSION,
        )?;
        let (order, id) = cursor.last_sort_key.split_once(':').ok_or_else(|| {
            ApiError::new(ErrorCode::CursorExpired, "invalid attachment position")
        })?;
        let order = order
            .parse::<u64>()
            .map_err(|_| ApiError::new(ErrorCode::CursorExpired, "invalid attachment position"))?;
        if cursor.watermark > i64::MAX as u64 || order > cursor.watermark {
            return Err(ApiError::new(
                ErrorCode::CursorExpired,
                "invalid attachment watermark",
            ));
        }
        (cursor.watermark, order as i64, id.to_owned())
    } else {
        (max_order, 0, String::new())
    };
    let mut statement = db.prepare(ATTACHMENT_LIST_SQL).map_err(sql_error)?;
    let mut rows = statement
        .query(params![
            thread_id,
            Some(watermark as i64),
            after_order,
            after_id,
            args.limit + 1,
        ])
        .map_err(sql_error)?;
    let mut items = Vec::with_capacity(args.limit as usize);
    let mut last = None;
    let mut more = false;
    while let Some(row) = rows.next().map_err(sql_error)? {
        if items.len() == args.limit as usize {
            more = true;
            break;
        }
        let order: i64 = row.get(9).map_err(sql_error)?;
        let id: String = row.get(0).map_err(sql_error)?;
        items.push(saved_selection(db, thread_id, row)?);
        last = Some((order, id));
    }
    let next_cursor = if more {
        let (order, id) = last.expect("a nonempty page has a last key");
        Some(list_cursor(thread_id, watermark, order, &id)?)
    } else {
        None
    };
    Ok(RecordPage::new(
        args.limit,
        ThreadScopeFilter {
            thread_id: thread_id.into(),
        },
        items,
        next_cursor,
    ))
}

pub fn remove_tx(
    tx: &Transaction<'_>,
    thread_id: &str,
    attachment_id: &str,
) -> Result<bool, ApiError> {
    let changed=tx.execute("UPDATE attachment_selection SET state='excluded',reason='explicitly removed',revision=revision+1 WHERE thread_id=?1 AND attachment_id=?2 AND state='active'",params![thread_id,attachment_id]).map_err(sql_error)?;
    if changed == 0 {
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM attachment_selection WHERE thread_id=?1 AND attachment_id=?2)",params![thread_id,attachment_id],|r|r.get(0)).map_err(sql_error)?;
        if !exists {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "Attachment does not belong to this Thread",
            )
            .hint(INSPECT_ATTACHMENTS));
        }
    }
    if changed > 0 {
        tx.execute("UPDATE thread SET selection_revision=selection_revision+1,revision=revision+1 WHERE id=?1",[thread_id]).map_err(sql_error)?;
    }
    Ok(changed > 0)
}
/// Same transaction as attempt admission, before any API side effect.
pub fn qualify_prepared_tx(
    tx: &Transaction<'_>,
    prepared: &PreparedAttachments,
) -> Result<i64, ApiError> {
    qualify_prepared_with_outputs(tx, prepared, &mut Default::default())
}

pub(crate) fn qualify_prepared_with_outputs(
    tx: &Transaction<'_>,
    prepared: &PreparedAttachments,
    outputs: &mut crate::control::outputs::Batch,
) -> Result<i64, ApiError> {
    let revision: i64 = crate::history::selection_revision(
        tx,
        &prepared.thread_id,
        crate::history::ThreadScope::Live,
    )
    .map_err(sql_error)?;
    if revision != prepared.selection_revision {
        return Err(stale());
    }
    for id in &prepared.excluded_ids {
        if tx.execute("UPDATE attachment_selection SET state='excluded',reason='request raw-byte limit',revision=revision+1 WHERE thread_id=?1 AND attachment_id=?2 AND state='active' AND protected=0",params![prepared.thread_id,id]).map_err(sql_error)? > 0 {
            outputs.attachment(&prepared.thread_id, id.clone());
        }
    }
    if !prepared.excluded_ids.is_empty() {
        tx.execute("UPDATE thread SET selection_revision=selection_revision+1,revision=revision+1 WHERE id=?1",[&prepared.thread_id]).map_err(sql_error)?;
    }
    Ok(revision + i64::from(!prepared.excluded_ids.is_empty()))
}

/// Write dependent rows after the executor inserts the finalized attempt.
pub fn record_prepared_tx(
    tx: &Transaction<'_>,
    prepared: &PreparedAttachments,
    attempt_id: &str,
) -> Result<(), ApiError> {
    for (ordinal, m) in prepared.manifest.iter().enumerate() {
        let placement = prepared
            .placements
            .get(ordinal)
            .filter(|placement| placement.attachment_id == m.attachment_id)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Attachment manifest is missing its prepared placement",
                )
            })?;
        let error_json = m.error.as_ref().map(|message| {
            if placement.unsupported_format {
                json!({"kind":"unsupported_format", "message":message})
            } else {
                json!({"message":message})
            }
            .to_string()
        });
        if m.api_item_index.is_none() || m.api_content_index.is_none() || m.api_content_count == 0 {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Attachment expansion must be bound to its API source before attempt admission",
            ));
        }
        tx.execute("INSERT INTO attachment_send(attempt_id,ordinal,attachment_id,state,raw_size,content_hash,mime_type,error_json,omission_reason)VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",params![attempt_id,ordinal as i64,m.attachment_id,m.state,m.raw_size.map(|v|i64::try_from(v).unwrap_or(i64::MAX)),m.content_hash,m.mime_type,error_json,match m.omission_reason {
            Some(OmissionReason::AttachmentChanged) => Some("attachment_changed"),
            Some(OmissionReason::AttachmentUnavailable) => Some("attachment_unavailable"),
            Some(OmissionReason::Spilled) => return Err(ApiError::new(ErrorCode::InvalidState, "Attachment cannot own a spill omission")),
            None => None,
        }]).map_err(sql_error)?;
    }
    Ok(())
}

fn check_attachment_file_size(actual: u64, limit: u64) -> Result<(), ApiError> {
    if actual > limit {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "Attachment exceeds the single-file raw-byte limit",
        )
        .hint("Use shellboy attach PATH with a smaller file.")
        .details(json!({"actual_bytes": actual, "limit_bytes": limit})));
    }
    Ok(())
}

fn open_attachment(path: &Path, limit: u64) -> Result<(File, u64), ApiError> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(e.to_string()))?;
    if !meta.is_file() {
        return Err(io_error("Attachment path is not a regular file").hint(ATTACH_HELP));
    }
    let file = File::open(path).map_err(|e| io_error(e.to_string()))?;
    let meta = file.metadata().map_err(|e| io_error(e.to_string()))?;
    if !meta.is_file() {
        return Err(io_error("Attachment path is not a regular file").hint(ATTACH_HELP));
    }
    check_attachment_file_size(meta.len(), limit)?;
    Ok((file, meta.len()))
}

fn cached_encoding(
    cache: &Mutex<Cache>,
    path: &Path,
    hash: &str,
    force: bool,
) -> Option<Arc<Encoded>> {
    if force {
        return None;
    }
    let mut cache = cache.lock().expect("attachment cache poisoned");
    cache.clock += 1;
    let clock = cache.clock;
    let entry = cache
        .entries
        .get_mut(path)
        .filter(|entry| entry.content.observation.hash == hash)?;
    entry.touched = clock;
    Some(entry.content.clone())
}

#[derive(Debug)]
enum ReadEvidence {
    Cached(Arc<Encoded>),
    Raw {
        bytes: Vec<u8>,
        observation: Observation,
    },
}

impl ReadEvidence {
    fn observation(&self) -> &Observation {
        match self {
            Self::Cached(content) => &content.observation,
            Self::Raw { observation, .. } => observation,
        }
    }

    fn encode(self, path: &Path, cache: &Mutex<Cache>) -> Arc<Encoded> {
        match self {
            Self::Cached(content) => content,
            Self::Raw { bytes, observation } => cache_encoding(
                path,
                cache,
                Encoded {
                    base64: STANDARD.encode(&bytes),
                    observation,
                },
            ),
        }
    }
}

fn observe_attachment(
    path: &Path,
    limit: u64,
    force: bool,
    cache: &Mutex<Cache>,
) -> Result<ReadEvidence, ApiError> {
    let (file, size) = open_attachment(path, limit)?;
    let (mut bytes, observation) = read_attachment(file, size)?;
    if let Some(encoded) = cached_encoding(cache, path, &observation.hash, force) {
        return Ok(ReadEvidence::Cached(encoded));
    }
    bytes.shrink_to_fit();
    Ok(ReadEvidence::Raw { bytes, observation })
}

fn read_attachment(mut file: File, reserved: u64) -> Result<(Vec<u8>, Observation), ApiError> {
    let grew = || io_error("Attachment grew beyond its reserved bytes during preparation");
    let capacity = usize::try_from(reserved)
        .map_err(|_| io_error("Attachment reservation exceeds addressable memory"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|_| io_error("Cannot allocate attachment reservation"))?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read_len = (capacity - bytes.len()).saturating_add(1).min(buffer.len());
        let count = file
            .read(&mut buffer[..read_len])
            .map_err(|e| io_error(e.to_string()))?;
        if count == 0 {
            break;
        }
        if count > capacity - bytes.len() {
            return Err(grew());
        }
        hash.update(&buffer[..count]);
        bytes.extend_from_slice(&buffer[..count]);
    }
    let hash = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mime = mime_type(&bytes);
    let observation = Observation {
        hash,
        raw_size: bytes.len() as u64,
        mime,
    };
    Ok((bytes, observation))
}

fn cache_encoding(path: &Path, cache: &Mutex<Cache>, encoded: Encoded) -> Arc<Encoded> {
    let encoded = Arc::new(encoded);
    let mut cache = cache.lock().expect("attachment cache poisoned");
    cache.clock += 1;
    let clock = cache.clock;
    cache.objects.retain(|object| object.strong_count() > 0);
    cache.objects.push(Arc::downgrade(&encoded));
    if let Some(old) = cache.entries.remove(path) {
        cache.bytes -= old.content.bytes();
    }
    let budget = cache.budget;
    if encoded.bytes() <= budget {
        while cache.bytes.saturating_add(encoded.bytes()) > budget {
            let oldest = cache
                .entries
                .iter()
                .min_by_key(|(_, e)| e.touched)
                .map(|(p, _)| p.clone());
            if let Some(oldest) = oldest {
                let old = cache.entries.remove(&oldest).expect("present cache entry");
                cache.bytes -= old.content.bytes();
            } else {
                break;
            }
        }
        cache.bytes += encoded.bytes();
        cache.entries.insert(
            path.into(),
            CacheEntry {
                content: encoded.clone(),
                touched: clock,
            },
        );
    }
    encoded
}
const UNSUPPORTED_FORMAT_ERROR: &str = "Unsupported attachment format; the file was not sent. Convert it to a supported text, image, or PDF format";

#[derive(Clone, Copy)]
pub(crate) enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl ImageFormat {
    const ALL: [Self; 4] = [Self::Png, Self::Jpeg, Self::Gif, Self::Webp];

    pub(crate) fn sniff(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            Some(Self::Webp)
        } else {
            None
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    fn managed_filename(self, id: &str) -> String {
        let extension = match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        };
        format!("{id}.{extension}")
    }
}

fn mime_type(bytes: &[u8]) -> Option<&'static str> {
    if let Some(format) = ImageFormat::sniff(bytes) {
        Some(format.mime())
    } else if bytes.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else {
        match std::str::from_utf8(bytes) {
            Ok(text)
                if text.chars().all(|ch| {
                    !ch.is_control() || matches!(ch, '\n' | '\r' | '\t' | '\x0c' | '\x1b')
                }) =>
            {
                Some("text/plain")
            }
            _ => None,
        }
    }
}
/// UI may use this extension hint without touching the filesystem; preparation
/// still observes current bytes and provider rejection remains explicit.
pub fn infer_kind(path: &Path) -> AttachmentKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => AttachmentKind::Image,
        _ => AttachmentKind::File,
    }
}

/// Leave space for the 36-byte UUID and the `--` delimiter in a 255-byte leaf.
pub(crate) fn valid_upload_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 217
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
}

fn original_upload_filename<'a>(id: &str, leaf: &'a str) -> Option<&'a str> {
    let name = leaf.strip_prefix(id)?.strip_prefix("--")?;
    (valid_upload_filename(name)
        && uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.hyphenated().to_string() == id))
    .then_some(name)
}

enum ManagedFilename {
    Image(ImageFormat),
    File(String),
}
impl ManagedFilename {
    fn kind(&self) -> AttachmentKind {
        match self {
            Self::Image(_) => AttachmentKind::Image,
            Self::File(_) => AttachmentKind::File,
        }
    }

    fn leaf(&self, id: &str) -> String {
        match self {
            Self::Image(format) => format.managed_filename(id),
            Self::File(name) => format!("{id}--{name}"),
        }
    }
}

#[derive(Clone)]
pub struct ManagedFile {
    pub id: String,
    pub path: PathBuf,
    pub raw_size: u64,
    content_hash: String,
    kind: AttachmentKind,
    _pin: PinLease,
}
impl std::fmt::Debug for ManagedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagedFile")
            .field("id", &self.id)
            .field("path", &self.path)
            .field("raw_size", &self.raw_size)
            .finish()
    }
}
impl ManagedFile {
    pub fn planned(&self) -> PlannedAttachment {
        PlannedAttachment {
            path: self.path.clone(),
            kind: self.kind,
            observed_bytes: Some(self.raw_size),
            content_hash: Some(self.content_hash.clone()),
            managed_id: Some(self.id.clone()),
        }
    }
}
#[derive(Debug, Default)]
pub struct ManagedGcReport {
    pub deleted: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub protected_bytes: u64,
    /// Ready (retained) bytes after this pass's marking.
    pub remaining_bytes: u64,
    /// A background unit was deferred at its DB step budget; the next pass resumes.
    pub deferred: bool,
    /// When the oldest retained ready file becomes collectable by age.
    pub next_due: Option<chrono::DateTime<chrono::Utc>>,
}
impl AttachmentService {
    /// Keep ManagedFile alive until the draft is attached transactionally or
    /// discarded: its lease protects unselected managed files during draft preparation.
    pub async fn save_clipboard_pixels(
        &self,
        pixels: clipboard::ClipboardPixels,
        cancel: CancellationToken,
    ) -> Result<ManagedFile, ApiError> {
        pixels.validate()?;
        self.write_managed_file(
            ManagedFilename::Image(ImageFormat::Png),
            move || pixels.encode_png(),
            cancel,
        )
        .await
    }

    /// Commit an encoded transfer using the same managed writer as clipboard capture.
    async fn save_uploaded_image(
        &self,
        bytes: Vec<u8>,
        cancel: CancellationToken,
    ) -> Result<ManagedFile, ApiError> {
        let format = ImageFormat::sniff(&bytes).ok_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidArgument,
                "Uploaded image must be PNG, JPEG, GIF, or WebP",
            )
        })?;
        self.write_managed_file(
            ManagedFilename::Image(format),
            move || {
                if matches!(format, ImageFormat::Png) {
                    clipboard::validate_png(&bytes)?;
                }
                Ok(bytes)
            },
            cancel,
        )
        .await
    }

    async fn save_uploaded_file(
        &self,
        filename: String,
        bytes: Vec<u8>,
        cancel: CancellationToken,
    ) -> Result<ManagedFile, ApiError> {
        self.write_managed_file(ManagedFilename::File(filename), move || Ok(bytes), cancel)
            .await
    }

    async fn write_managed_file(
        &self,
        name: ManagedFilename,
        encode: impl FnOnce() -> Result<Vec<u8>, ApiError> + Send + 'static,
        cancel: CancellationToken,
    ) -> Result<ManagedFile, ApiError> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let managed = id();
        let path = self
            .data_dir
            .join("managed")
            .join("clipboard")
            .join(name.leaf(&managed));
        let temporary = self
            .data_dir
            .join("tmp")
            .join(format!("{managed}{TEMPORARY_SUFFIX}"));
        let row = managed.clone();
        let location = path.to_string_lossy().into_owned();
        let instance = self.instance_id.clone();
        let lease = PinLease::new(&self.database);
        let (pin_id, inserting) = (crate::runtime_pin::pin_id(lease.prefix(), 0), lease.clone());
        self.database.call(move|db|{let _lease=inserting;let tx=db.transaction()?;tx.execute("INSERT INTO managed_file(id,absolute_path,state,created_at)VALUES(?1,?2,'creating',?3)",params![row,location,now()])?;tx.execute("INSERT INTO runtime_pin(id,instance_id,resource_kind,resource_id,generation,created_at)VALUES(?1,?2,'managed_file',?3,0,?4)",params![pin_id,instance,row,now()])?;tx.commit()?;Ok(())}).await.map_err(storage_error)?;
        let worker_lease = lease.clone();
        let output = path.clone();
        let limit = self.config.limits.attachment_file_bytes;
        let written = self
            .workers
            .execute(self.deadline(), cancel.clone(), move || {
                let _lease = worker_lease;
                let bytes = encode()?;
                if bytes.len() as u64 > limit {
                    return Err(ApiError::new(
                        ErrorCode::InputLimit,
                        "Managed file exceeds the single-attachment limit",
                    ));
                }
                std::fs::create_dir_all(output.parent().expect("managed parent"))
                    .map_err(|e| io_error(e.to_string()))?;
                std::fs::create_dir_all(temporary.parent().expect("temporary parent"))
                    .map_err(|e| io_error(e.to_string()))?;
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options
                    .open(&temporary)
                    .map_err(|e| io_error(e.to_string()))?;
                use std::io::Write;
                file.write_all(&bytes)
                    .and_then(|_| file.sync_all())
                    .map_err(|e| io_error(e.to_string()))?;
                drop(file);
                std::fs::rename(&temporary, &output).map_err(|e| io_error(e.to_string()))?;
                // The file contents are durable before the rename. Persist both
                // directory entries before publishing this managed file as ready.
                #[cfg(unix)]
                for parent in [output.parent(), temporary.parent()] {
                    std::fs::File::open(parent.expect("managed file parent"))
                        .and_then(|directory| directory.sync_all())
                        .map_err(|e| io_error(e.to_string()))?;
                }
                Ok((bytes.len() as u64, crate::digest::sha256_hex(&bytes)))
            })
            .await;
        let (size, content_hash) = match written {
            Ok(size) if !cancel.is_cancelled() => size,
            other => {
                let reason = other.err().unwrap_or_else(cancelled);
                let row = managed.clone();
                let description = reason.message.clone();
                if self.database.call(move|db|{db.execute("UPDATE managed_file SET state='failed',deleted_reason=?2 WHERE id=?1 AND state='creating'",params![row,description])?;Ok(())}).await.is_ok() {
                    self.database.signals().mark(crate::maintenance::Work::Managed);
                }
                return Err(reason);
            }
        };
        let row = managed.clone();
        let changed=self.database.call(move|db|Ok(db.execute("UPDATE managed_file SET state='ready',raw_size=?2 WHERE id=?1 AND state='creating'",params![row,size as i64])?)).await.map_err(storage_error)?;
        if changed != 1 {
            return Err(stale());
        }
        // A new ready file can push retained bytes past clipboard_bytes.
        self.database
            .signals()
            .mark(crate::maintenance::Work::Managed);
        Ok(ManagedFile {
            id: managed,
            path,
            raw_size: size,
            content_hash,
            kind: name.kind(),
            _pin: lease,
        })
    }
    pub async fn capture_clipboard(
        &self,
        adapter: &clipboard::ClipboardAdapter,
        cancel: CancellationToken,
    ) -> Result<ManagedFile, ApiError> {
        let pixels = adapter
            .capture(self.config.io.file_prepare_timeout_ms, cancel.clone())
            .await?;
        self.save_clipboard_pixels(pixels, cancel).await
    }
    /// Startup only, before admitting new operations. Do not call while another
    /// owner can be running against this database.
    pub async fn restart_cleanup(&self) -> Result<ManagedGcReport, ApiError> {
        self.sweep_temporary_images().await?;
        self.collect_managed(chrono::Utc::now()).await
    }
    /// Startup, under the owner lock (#450): remove `tmp/<id>.png.tmp` files a
    /// crashed clipboard save left, where `<id>` is the writer's hyphenated
    /// UUID. One forward directory scan is carried across units; each unit
    /// visits at most `MANAGED_UNIT` entries on the control file worker, then
    /// one bounded row lookup keeps the files whose managed row is still
    /// `creating` (a save of this instance: its row is inserted before its
    /// file), and the next unit unlinks the rest before it continues the scan.
    /// Other files, including other `.png.tmp` names, are not touched.
    async fn sweep_temporary_images(&self) -> Result<(), ApiError> {
        let visits = MANAGED_UNIT.get() as usize;
        let directory = self.data_dir.join("tmp");
        let mut scan: Option<std::fs::ReadDir> = None;
        let mut stale: Vec<String> = Vec::new();
        loop {
            let (listing, unlink) = (directory.clone(), std::mem::take(&mut stale));
            let started = scan.take();
            let (found, rest) = self
                .control_workers
                .execute(self.deadline(), CancellationToken::new(), move || {
                    unlink_temporaries(&listing, unlink)?;
                    let mut entries = match started {
                        Some(entries) => entries,
                        None => match std::fs::read_dir(&listing) {
                            Ok(entries) => entries,
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                return Ok((Vec::new(), None));
                            }
                            Err(e) => return Err(io_error(e.to_string())),
                        },
                    };
                    let mut found = Vec::new();
                    for _ in 0..visits {
                        let Some(entry) = entries.next() else {
                            return Ok((found, None));
                        };
                        let entry = entry.map_err(|e| io_error(e.to_string()))?;
                        let name = entry.file_name();
                        let Some(id) = name
                            .to_str()
                            .and_then(|name| name.strip_suffix(TEMPORARY_SUFFIX))
                            .filter(|id| {
                                uuid::Uuid::parse_str(id)
                                    .is_ok_and(|uuid| uuid.hyphenated().to_string() == *id)
                            })
                        else {
                            continue;
                        };
                        if entry
                            .file_type()
                            .map_err(|e| io_error(e.to_string()))?
                            .is_file()
                        {
                            found.push(id.to_owned());
                        }
                    }
                    Ok((found, Some(entries)))
                })
                .await?;
            if !found.is_empty() {
                let ids = json!(found).to_string();
                stale = self
                    .database
                    .call(move |db| {
                        Ok(db
                            .prepare("SELECT j.value FROM json_each(?1) j WHERE NOT EXISTS(SELECT 1 FROM managed_file m WHERE m.id=j.value AND m.state='creating')")?
                            .query_map([ids], |r| r.get::<_, String>(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?)
                    })
                    .await
                    .map_err(storage_error)?;
            }
            match rest {
                Some(entries) => scan = Some(entries),
                None if stale.is_empty() => return Ok(()),
                // One more unit unlinks the last batch; it opens no new scan.
                None => {
                    let (listing, unlink) = (directory.clone(), std::mem::take(&mut stale));
                    return self
                        .control_workers
                        .execute(self.deadline(), CancellationToken::new(), move || {
                            unlink_temporaries(&listing, unlink)
                        })
                        .await;
                }
            }
        }
    }
    pub async fn collect_managed(
        &self,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<ManagedGcReport, ApiError> {
        self.collect_managed_observed(at, None).await
    }
    /// GC passes its existing availability signal. Publish each committed
    /// availability transition even if a later unlink/save fails.
    ///
    /// Bounded background units (storage design #171): every DB unit visits at
    /// most `MANAGED_UNIT` rows through `managed_retention(state,created_at)`.
    /// The ready total is accumulated by a first keyset sweep, then each state
    /// is swept again oldest-first with the same per-row decision as before.
    pub(crate) async fn collect_managed_observed(
        &self,
        at: chrono::DateTime<chrono::Utc>,
        availability_changed: Option<Arc<crate::control::ChangeClock>>,
    ) -> Result<ManagedGcReport, ApiError> {
        let cutoff = i64::try_from(self.config.retention.clipboard_days)
            .ok()
            .and_then(chrono::Duration::try_days)
            .and_then(|duration| at.checked_sub_signed(duration))
            .map(|date| date.to_rfc3339());
        let budget = self.config.retention.clipboard_bytes;
        let mut requester = self.requester.lock().await;
        let mut report = ManagedGcReport::default();
        // Sweep 1: ready total.
        let mut total = 0u64;
        let mut after = (String::new(), String::new());
        loop {
            let cursor = after.clone();
            let unit = requester
                .unit(MANAGED_UNIT, move |db, limit| {
                    let rows = db
                        .prepare(MANAGED_PAGE)?
                        .query_map(params!["ready", cursor.0, cursor.1, limit.get()], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(4)?,
                                r.get::<_, i64>(3)?,
                            ))
                        })?
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(rows)
                })
                .await
                .map_err(storage_error)?;
            let crate::storage::Background::Done(rows) = unit else {
                report.deferred = true;
                return Ok(report);
            };
            total += rows.iter().map(|r| r.2 as u64).sum::<u64>();
            match rows.last() {
                Some(last) if rows.len() == MANAGED_UNIT.get() as usize => {
                    after = (last.1.clone(), last.0.clone())
                }
                _ => break,
            }
        }
        // Sweep 2: mark candidates per state, oldest first.
        let mut candidates = Vec::new();
        for state in ["deleting", "failed", "ready"] {
            let mut after = (String::new(), String::new());
            loop {
                let (cursor, cutoff, signal) =
                    (after.clone(), cutoff.clone(), availability_changed.clone());
                let unit = requester
                    .unit(MANAGED_UNIT, move |db, limit| {
                        let tx = db.transaction()?;
                        let rows = tx
                            .prepare(MANAGED_PAGE)?
                            .query_map(params![state, cursor.0, cursor.1, limit.get()], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, i64>(3)?,
                                    r.get::<_, String>(4)?,
                                    r.get::<_, bool>(5)?,
                                ))
                            })?
                            .collect::<Result<Vec<_>, _>>()?;
                        let (mut total, mut protected, mut marked) = (total, 0u64, Vec::new());
                        let mut changed_paths = std::collections::HashSet::new();
                        for (id, path, state, size, created, pinned) in &rows {
                            if *pinned {
                                protected += *size as u64;
                                continue;
                            }
                            if state == "deleting"
                                || state == "failed"
                                || cutoff.as_ref().is_some_and(|cutoff| created <= cutoff)
                                || total > budget
                            {
                                if state == "ready" {
                                    total = total.saturating_sub(*size as u64);
                                }
                                let changed = tx.query_row("UPDATE managed_file SET state='deleting',deleted_reason=COALESCE(deleted_reason,'clipboard retention') WHERE id=?1 AND (state IN ('ready','failed') OR (state='deleting' AND deleted_reason IS NULL)) RETURNING absolute_path", [id], |r| r.get::<_, String>(0)).optional()?;
                                changed_paths.extend(changed);
                                marked.push((id.clone(), PathBuf::from(path)));
                            }
                        }
                        let effects = signal.as_ref().filter(|_| !changed_paths.is_empty())
                            .map(|clock| clock.retained_outputs(&tx, &changed_paths)).transpose()?;
                        tx.commit()?;
                        if let (Some(signal), Some(effects)) = (signal, effects) {
                            signal.publish_outputs(db, &effects);
                        }
                        let last = (rows.len() == limit.rows())
                            .then(|| rows.last().map(|r| (r.4.clone(), r.0.clone())))
                            .flatten();
                        Ok((marked, protected, total, last))
                    })
                    .await
                    .map_err(storage_error)?;
                let crate::storage::Background::Done((marked, protected, remaining, last)) = unit
                else {
                    report.deferred = true;
                    break;
                };
                candidates.extend(marked);
                report.protected_bytes += protected;
                total = remaining;
                match last {
                    Some(last) => after = last,
                    None => break,
                }
            }
            if report.deferred {
                break;
            }
        }
        report.remaining_bytes = total;
        if !report.deferred
            && let (Some(cutoff), Some(days)) = (
                cutoff.clone(),
                i64::try_from(self.config.retention.clipboard_days)
                    .ok()
                    .and_then(chrono::Duration::try_days),
            )
        {
            // One index seek on managed_retention: the next age deadline.
            let oldest = requester
                .unit(ONE_ROW, move |db, _| {
                    Ok(db.query_row(
                        "SELECT MIN(created_at) FROM managed_file INDEXED BY managed_retention WHERE state='ready' AND created_at>?1",
                        [cutoff],
                        |r| r.get::<_, Option<String>>(0),
                    )?)
                })
                .await
                .map_err(storage_error)?;
            if let crate::storage::Background::Done(Some(oldest)) = oldest {
                report.next_due = chrono::DateTime::parse_from_rfc3339(&oldest)
                    .ok()
                    .and_then(|at| at.with_timezone(&chrono::Utc).checked_add_signed(days));
            }
        }
        for (id, path) in candidates {
            let owned = self.data_dir.join("managed").join("clipboard");
            let filename = path.file_name().and_then(|s| s.to_str());
            if path.parent() != Some(owned.as_path())
                || !filename.is_some_and(|name| {
                    ImageFormat::ALL
                        .into_iter()
                        .any(|format| name == format.managed_filename(&id))
                        || original_upload_filename(&id, name).is_some()
                })
            {
                report.failed.push((
                    id,
                    "Refused to unlink a path outside owned managed files".into(),
                ));
                continue;
            }
            let temporary = self
                .data_dir
                .join("tmp")
                .join(format!("{id}{TEMPORARY_SUFFIX}"));
            let result = self
                .control_workers
                .execute(self.deadline(), CancellationToken::new(), move || {
                    for path in [path, temporary] {
                        match std::fs::remove_file(path) {
                            Ok(()) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            Err(e) => return Err(io_error(e.to_string())),
                        }
                    }
                    Ok(())
                })
                .await;
            match result {
                Ok(()) => {
                    let row = id.clone();
                    let signal = availability_changed.clone();
                    // Unlink already tolerates NotFound, so a deferred mark is
                    // retried by the next pass from the saved `deleting` row.
                    let marked = requester.unit(ONE_ROW, move|db, _|{
                        let tx = db.transaction()?;
                        let path = tx.query_row("UPDATE managed_file SET state='deleted' WHERE id=?1 AND state='deleting' RETURNING absolute_path", [row], |r| r.get::<_, String>(0)).optional()?;
                        let effects = signal.as_ref().zip(path)
                            .map(|(clock, path)| clock.retained_outputs(&tx, &std::collections::HashSet::from([path]))).transpose()?;
                        tx.commit()?;
                        if let (Some(signal), Some(effects)) = (signal, effects) { signal.publish_outputs(db, &effects); }
                        Ok(())
                    }).await.map_err(storage_error)?;
                    if matches!(marked, crate::storage::Background::Deferred) {
                        report.deferred = true;
                        break;
                    }
                    report.deleted.push(id);
                }
                Err(error) => report.failed.push((id, error.message)),
            }
        }
        Ok(report)
    }
}

/// All managed files share the same crash-cleanup temporary name.
const TEMPORARY_SUFFIX: &str = ".png.tmp";
/// Control file worker: unlink crash-left temporaries by id.
fn unlink_temporaries(directory: &std::path::Path, ids: Vec<String>) -> Result<(), ApiError> {
    for id in ids {
        match std::fs::remove_file(directory.join(format!("{id}{TEMPORARY_SUFFIX}"))) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(e.to_string())),
        }
    }
    Ok(())
}
const MANAGED_UNIT: std::num::NonZeroU32 = std::num::NonZeroU32::new(128).unwrap();
const ONE_ROW: std::num::NonZeroU32 = std::num::NonZeroU32::new(1).unwrap();
/// One keyset page of one state through `managed_retention(state,created_at)`.
/// A draft protects a file by every form its entries hold: the upload ID, a
/// client path, or a saved managed reference ID (#718).
const MANAGED_PAGE: &str = "SELECT m.id,m.absolute_path,m.state,COALESCE(m.raw_size,0),m.created_at,EXISTS(SELECT 1 FROM runtime_pin p WHERE p.resource_kind='managed_file' AND p.resource_id=m.id) OR EXISTS(SELECT 1 FROM attachment_ref a JOIN attachment_selection s ON s.attachment_id=a.id JOIN thread t ON t.id=s.thread_id WHERE a.absolute_path=m.absolute_path AND s.state='active' AND t.deleted_at IS NULL) OR EXISTS(SELECT 1 FROM draft d,json_each(d.body_json,'$.attachments') a WHERE d.state IN ('editing','accepting','submitting','submitted') AND (d.thread_id IS NULL OR EXISTS(SELECT 1 FROM thread t WHERE t.id=d.thread_id AND t.deleted_at IS NULL)) AND (json_extract(a.value,'$.id')=m.id OR json_extract(a.value,'$.path')=m.absolute_path OR EXISTS(SELECT 1 FROM attachment_ref r WHERE r.id=json_extract(a.value,'$.id') AND r.absolute_path=m.absolute_path))) OR EXISTS(SELECT 1 FROM draft d JOIN thread t ON t.id=d.thread_id JOIN attachment_ref a ON a.source_node_id=json_extract(d.body_json,'$.source_message_id') WHERE d.state='archived' AND json_extract(d.body_json,'$.kind')='cancelled_message' AND t.deleted_at IS NULL AND a.absolute_path=m.absolute_path) FROM managed_file m INDEXED BY managed_retention WHERE m.state=?1 AND m.created_at>=?2 AND (m.created_at>?2 OR m.id>?3) ORDER BY m.created_at,m.id LIMIT ?4";

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod preparation_tests {
    use super::*;

    fn snapshot(paths: &[&Path]) -> selection::SelectionSnapshot {
        selection::SelectionSnapshot {
            revision: 0,
            selected: paths
                .iter()
                .enumerate()
                .map(|(i, path)| Selected {
                    managed_id: None,
                    id: format!("slot-{i}"),
                    source_node_id: "user".into(),
                    source_element_index: i,
                    path: path.to_path_buf(),
                    kind: AttachmentKind::File,
                    protected: true,
                    active: true,
                    reason: None,
                    attach_hash: None,
                    unreadable_at_attach: false,
                    detached: false,
                })
                .collect(),
        }
    }

    async fn service(path: &Path) -> AttachmentService {
        let db = DbWorker::open(path.join("shellboy.db")).await.unwrap();
        let mut config = Config::default();
        config.workers.attachment = 1;
        config.workers.control_file = 1;
        config.io.file_prepare_timeout_ms = 30_000;
        AttachmentService::new(db, &config, path.into(), "test".into())
    }

    fn has_snapshot(prepared: &PreparedAttachments, index: usize) -> bool {
        let expected = format!("data:text/plain;base64,{}", STANDARD.encode(b"snapshot"));
        prepared.placements[index]
            .content
            .iter()
            .any(|part| part["file_data"] == expected)
    }

    #[tokio::test]
    async fn a_later_stalled_path_does_not_displace_an_earlier_readable_attachment() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(dir.path()).await;
        let early = dir.path().join("z-first.txt");
        let later = dir.path().join("a-later.txt");
        std::fs::write(&early, b"snapshot").unwrap();
        let selected = snapshot(&[&early, &later, &early]);
        let reads = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let logged = reads.clone();
        let slow_path = later.clone();
        let (entered, started) = tokio::sync::mpsc::unbounded_channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let owner = service.clone();
        let task = tokio::spawn(async move {
            owner
                .prepare_snapshot(
                    "thread",
                    CancellationToken::new(),
                    false,
                    selected,
                    move |path, limit, force, cache| {
                        logged.lock().unwrap().push(path.to_owned());
                        if path == slow_path {
                            entered.send(()).unwrap();
                            let _ = held.lock().unwrap().recv();
                            return Err(io_error("fixture stalled path"));
                        }
                        observe_attachment(path, limit, force, cache)
                    },
                )
                .await
        });
        let mut started = started;
        crate::test_watchdog::watchdog("later attachment observation started", started.recv())
            .await
            .unwrap()
            .unwrap();
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        tokio::time::resume();
        let prepared = crate::test_watchdog::watchdog(
            "attachment preparation returned while later read is stalled",
            task,
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        assert_eq!(*reads.lock().unwrap(), [early, later]);
        assert!(has_snapshot(&prepared, 0));
        assert_eq!(
            prepared.manifest[1].omission_reason,
            Some(OmissionReason::AttachmentUnavailable)
        );
        assert!(has_snapshot(&prepared, 2));
        drop(release);
        service.wait_idle().await.unwrap();
    }

    #[tokio::test]
    async fn retained_attachment_encodes_while_the_control_file_lane_is_held() {
        let dir = tempfile::tempdir().unwrap();
        let service = service(dir.path()).await;
        let path = dir.path().join("guide.txt");
        std::fs::write(&path, b"snapshot").unwrap();
        let control = service.control_files();
        let (entered, started) = tokio::sync::oneshot::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let blocker = tokio::spawn(async move {
            control
                .execute_owned(move || {
                    entered.send(()).unwrap();
                    let _ = held.recv();
                    Ok(())
                })
                .await
        });
        crate::test_watchdog::watchdog("control file worker entered", started)
            .await
            .unwrap()
            .unwrap();
        let prepared = crate::test_watchdog::watchdog(
            "attachment prepared without the control file worker",
            service.prepare_snapshot(
                "thread",
                CancellationToken::new(),
                false,
                snapshot(&[&path]),
                observe_attachment,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(has_snapshot(&prepared, 0));
        assert!(!blocker.is_finished());
        drop(release);
        blocker.await.unwrap().unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod mime_tests {
    use super::*;

    #[test]
    fn admitted_snapshot_encodes_even_if_the_path_disappears_after_observation() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("guide.txt");
        std::fs::write(&path, b"snapshot").unwrap();
        let cache = Mutex::new(Cache::default());
        let evidence = observe_attachment(&path, 64, false, &cache).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(observe_attachment(&path, 64, false, &cache).is_err());
        assert_eq!(
            STANDARD
                .decode(evidence.encode(&path, &cache).base64.as_bytes())
                .unwrap(),
            b"snapshot"
        );
    }

    #[test]
    fn classifies_content_without_filename_hints() {
        for text in [
            "hello\n",
            "\u{65e5}\u{672c}\u{8a9e}\ttext\r\n",
            "",
            "#!/bin/sh\necho ok\n",
            "\x1b[31mcolored log\x1b[0m\n",
        ] {
            assert_eq!(mime_type(text.as_bytes()), Some("text/plain"));
        }
        assert_eq!(mime_type(b"%PDF-1.7\n"), Some("application/pdf"));
        assert_eq!(mime_type(b"\x89PNG\r\n\x1a\n"), Some("image/png"));
        assert_eq!(mime_type(b"GIF89a"), Some("image/gif"));
        assert_eq!(mime_type(b"\xff\xd8\xff"), Some("image/jpeg"));
        assert_eq!(mime_type(b"RIFF\x00\x00\x00\x00WEBP"), Some("image/webp"));
        assert_eq!(mime_type(b"binary\x00data"), None);
        assert_eq!(mime_type(b"invalid\xffutf8"), None);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod save_tests {
    use super::*;
    use crate::{config::Config, maintenance::Work};

    /// #450: a caller dropped while the blocking writer runs leaves its
    /// `creating` row and pin; once the writer is done the lease ends and the
    /// maintenance pass this marks (no other job) fails the row and releases
    /// the pin, so managed collection reclaims it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_save_dropped_at_its_writer_is_reconciled_by_the_maintenance_pass() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("fixture.db"))
            .await
            .unwrap();
        let config = Config::default();
        let service = Arc::new(AttachmentService::new(
            db.clone(),
            &config,
            temp.path().to_owned(),
            "fixture".into(),
        ));
        let gc = crate::gc::GcService::new(
            db.clone(),
            Arc::new(config),
            temp.path().to_owned(),
            service.clone(),
        );
        let (started, writing) = tokio::sync::oneshot::channel::<()>();
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let save = tokio::spawn({
            let service = service.clone();
            async move {
                service
                    .write_managed_file(
                        ManagedFilename::Image(ImageFormat::Png),
                        move || {
                            let _ = started.send(());
                            let _ = gate.recv();
                            Ok(vec![0; 8])
                        },
                        CancellationToken::new(),
                    )
                    .await
                    .map(|_| ())
            }
        });
        // The insert committed and the writer runs; cancel the caller now.
        writing.await.unwrap();
        save.abort();
        assert!(save.await.unwrap_err().is_cancelled());
        open.send(()).unwrap();
        let mut pins = crate::maintenance::WorkSet::default();
        pins.insert(Work::Pins);
        crate::test_watchdog::watchdog("pins reconciled by maintenance", async {
            loop {
                let (left, state) = db
                    .call(|db| {
                        Ok((
                            db.query_row("SELECT count(*) FROM runtime_pin", [], |r| {
                                r.get::<_, i64>(0)
                            })?,
                            db.query_row("SELECT state FROM managed_file", [], |r| {
                                r.get::<_, String>(0)
                            })?,
                        ))
                    })
                    .await
                    .unwrap();
                if left == 0 {
                    assert_eq!(state, "failed");
                    break;
                }
                db.signals().changed().await;
                gc.collect_kinds(pins, chrono::Utc::now()).await.unwrap();
            }
        })
        .await
        .unwrap();
        let report = service.collect_managed(chrono::Utc::now()).await.unwrap();
        assert!(
            !report.deleted.is_empty(),
            "the abandoned save is reclaimed"
        );
        db.shutdown().await.unwrap();
    }
}
