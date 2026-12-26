//! Authorized, versioned embedding jobs and transactional sqlite-vec adoption.
//! The source database is authoritative; no historical backfill is implicit.
use crate::digest::sha256_hex as hash;
use crate::{
    config::Config,
    control::output::ShellOutputReader,
    history,
    model::ModelError,
    protocol::{
        ApiError, ErrorCode, HistorySearchArgs, IndexArgs, IndexRecoveryState, IndexScope,
        IndexStatus, IndexStatusArgs, SearchMatch,
    },
    storage::{DbWorker, StorageError},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shellboy_protocol::history_reply::NodeProvenance;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit, Semaphore},
    task::JoinHandle,
    time::Duration,
};
use tokio_util::sync::CancellationToken;
mod coverage;
mod queue;
pub(crate) mod saved_view;
mod search;
mod shrink;
mod source;
mod space_gc;
mod split;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[cfg(test)]
pub(crate) use space_gc::collect_inactive_spaces;
pub(crate) use space_gc::reclaim_step;
mod store;
use coverage::{covered_ranges, range_covered};
use queue::{AutoAdmission, Work, bootstrap_key, job_id_for, queue_job};
pub(crate) use search::{rag_hits, rag_profile_key, rag_space};
use source::{Source, source_bodies};
use split::drain_segments;
pub use split::{Segment, split_text};
pub use store::retire_index_source_tx;
use store::{
    RawWitness, Space, Witness, decode_json, encode_json, group_current, json_meta, load_space,
    maybe_activate_candidate, meta, set_json_meta, set_meta, space_for_group, update_json_meta,
    valid_table, witness_valid,
};
mod batch;
mod claim;
mod failure;
use claim::{claim, claim_valid, discard_claim};
mod dimensions;
mod identity;
pub(crate) use identity::ConfiguredProfile;
mod keys;
mod observations;
mod pause;
pub(crate) use keys::IndexKeys;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use store::ensure_space;

const SPLITTER: &str = "unicode-paragraph-v1";
const DELETE_BOOTSTRAP_SOURCE: &str = "DELETE FROM app_meta INDEXED BY index_bootstrap_source WHERE key LIKE 'index.bootstrap.%' AND json_valid(value) AND json_extract(value,'$.witness.node_id')=?1";
const DELETE_AUTO_SOURCE: &str = "DELETE FROM app_meta INDEXED BY index_auto_source WHERE key LIKE 'index.auto.%' AND json_valid(value) AND json_extract(value,'$.node_id')=?1";
fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
fn err(code: ErrorCode, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message).hint(match code {
        ErrorCode::InvalidArgument => "Check index command arguments with shellboy index --help.",
        ErrorCode::ConfigInvalid => "Check indexing configuration with shellboy config check.",
        _ => "Inspect the selected history index with shellboy index status.",
    })
}
fn db_error(error: StorageError) -> ApiError {
    error.into_api_error()
}
fn sql_error(error: rusqlite::Error) -> ApiError {
    crate::storage::save_error(error.to_string())
}
fn serde_error() -> StorageError {
    StorageError::Worker("Stored index job is malformed".into())
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FeePreview {
    #[serde(flatten)]
    pub paused_retry: Option<PausedRetryPreview>,
    pub sources: u64,
    pub segments: u64,
    pub characters: u64,
    pub already_indexed: u64,
    pub unavailable: u64,
    /// Sources of other indexable kinds in the selected Threads/all history
    /// that this operation left out (not counted, not embedded).
    pub excluded_sources: u64,
    /// Kinds a Thread/all-history selection took in for this operation.
    pub kinds: Vec<String>,
    /// For `--scope all` without a space: sources per kind that the active space
    /// holds vectors for but this selection leaves out. A rebuild into a new
    /// space would not carry them over (kind -> sources).
    pub indexed_outside_selection: std::collections::BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PausedRetryPreview {
    pub paused: bool,
    pub admissions: u64,
    pub prepared_jobs: u64,
    pub effects: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceSpan {
    pub source_revision: i64,
    pub content_hash: String,
    pub body_kind: String,
    pub start: usize,
    pub end: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchThreadScope {
    pub thread_id: String,
    pub on_current_path: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IndexHit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_scope: Option<SearchThreadScope>,
    pub provenance: NodeProvenance,
    pub node_id: String,
    pub excerpt: String,
    pub distance: f64,
    pub spans: Vec<SourceSpan>,
}
#[derive(Clone, Debug)]
struct Claimed {
    requested_dimensions: Option<usize>,
    job_id: Option<String>,
    bootstrap_key: Option<String>,
    space: Option<Space>,
    work: Work,
}
enum ClaimResult {
    Idle,
    Progress,
    Ready(Vec<Claimed>),
}
#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
enum StorageDiagnosticStop {
    Processing {
        processing_error_code: ErrorCode,
        pause_error_code: ErrorCode,
    },
    Recovery {
        recovery_error_code: ErrorCode,
    },
}
struct EmbeddingConnections {
    startup: Arc<crate::model::http::StartupEmbedding>,
    live: Arc<crate::model::http::ClientSnapshot>,
}

impl EmbeddingConnections {
    fn resolve(
        &self,
        name: &str,
    ) -> Result<crate::model::http::EmbeddingSelection, crate::model::ModelError> {
        let selected = if self.startup.name.as_deref() == Some(name) {
            self.startup.selection.clone()
        } else {
            self.live.embedding_selection(name)
        };
        selected.ok_or_else(|| {
            crate::model::ModelError::new("config_invalid", "Connection is not configured")
        })
    }
}

type RecoveryStatus = tokio::sync::watch::Receiver<bool>;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type RecoveryPageFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type RecoveryPageHook = Box<dyn FnMut(usize) -> Option<RecoveryPageFuture> + Send>;

pub struct IndexService {
    clients: Arc<crate::model::http::HttpClients>,
    database: DbWorker,
    config: Arc<Config>,
    notify: Arc<Notify>,
    /// The owner's change clock; an index mark covers saved state and the pause.
    change_clock: OnceLock<Arc<crate::control::ChangeClock>>,
    profile_key: Option<String>,
    recovery: OnceLock<RecoveryStatus>,
    #[cfg(test)]
    recovery_page_hook: std::sync::Mutex<Option<RecoveryPageHook>>,
    #[cfg(test)]
    recovery_waiter: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    /// Last capacity check held new work for low disk (no pause is saved).
    disk_held: AtomicBool,
    storage_diagnostic_stop: OnceLock<StorageDiagnosticStop>,
    diagnostics: OnceLock<crate::diagnostics::Diagnostics>,
    reader: ShellOutputReader,
    source_slots: Arc<Semaphore>,
    search_slots: Arc<Semaphore>,
    stop: CancellationToken,
    /// The index worker's background requester: one outstanding scheduling
    /// unit across workers (storage design #171). Settling claims whose HTTP
    /// request already ran stays on the foreground lane.
    background: tokio::sync::Mutex<crate::storage::BackgroundRequester>,
}
/// Durable, cheap authorization of newly finalized nodes whose kind is one of
/// `indexing.auto_kinds`. Other kinds are never registered; they enter the index
/// only through an explicit command.
pub(crate) fn authorize_new_nodes_tx(
    tx: &Transaction<'_>,
    config: &Config,
    profile_key: &str,
    node_ids: &[String],
) -> Result<(), ApiError> {
    if !config.indexing.auto_history {
        return Ok(());
    }
    for node_id in node_ids {
        let kind: Option<String> = tx
            .query_row("SELECT kind FROM node WHERE id=?1", [node_id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(sql_error)?;
        if !kind.is_some_and(|kind| config.indexing.auto_includes(&kind)) {
            continue;
        }
        let value = serde_json::to_string(&AutoAdmission {
            recovery: false,
            recovery_group: None,
            recovery_authorization: None,
            recovery_witness: None,
            recovery_body_kind: None,
            node_id: node_id.clone(),
            state: "pending".into(),
            error: None,
        })
        .map_err(|_| err(ErrorCode::InvalidState, "Cannot encode index authorization"))?;
        tx.execute(
            "INSERT OR IGNORE INTO app_meta(key,value)VALUES(?1,?2)",
            params![IndexKeys::new(profile_key).auto(node_id), value],
        )
        .map_err(sql_error)?;
    }
    Ok(())
}
/// Compaction admits replacement nodes under the owner's startup profile,
/// even when its conversation client is pinned to a later generation.
#[derive(Clone)]
pub(crate) struct ReplacementAdmission {
    config: Arc<Config>,
    profile_key: Option<String>,
}

impl ReplacementAdmission {
    pub(crate) fn new(config: Arc<Config>, profile_key: Option<String>) -> Self {
        Self {
            config,
            profile_key,
        }
    }

    pub(crate) fn authorize(
        &self,
        tx: &Transaction<'_>,
        node_ids: &[String],
    ) -> Result<(), ApiError> {
        match &self.profile_key {
            Some(key) => authorize_new_nodes_tx(tx, &self.config, key, node_ids),
            None => Ok(()),
        }
    }
}

/// Outcome of the shared capacity gate for the index worker. Only the logical
/// limit saves a pause; a low-disk hold is transient and saves nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gate {
    Open,
    Paused,
    DiskLow,
}
/// Retry period while held for low disk; the gate is one cheap OS read.
const DISK_RETRY: Duration = Duration::from_secs(30);
fn disk_low(error: &ApiError) -> bool {
    error.details.as_ref().and_then(|d| d["reason"].as_str()) == Some("disk_free_low")
}
/// Declared bound of one index scheduling unit (single-row or batch claims).
const SCHEDULE_UNIT: std::num::NonZeroU32 = std::num::NonZeroU32::new(128).unwrap();
/// `discard_paused` consumes one paused item per transaction.
const DISCARD_UNIT: std::num::NonZeroU32 = std::num::NonZeroU32::new(1).unwrap();
pub struct IndexWorkers {
    cancel: CancellationToken,
    joins: Vec<JoinHandle<()>>,
}
impl IndexWorkers {
    pub async fn shutdown(self) {
        self.cancel.cancel();
        for join in self.joins {
            let _ = join.await;
        }
    }
}
pub use shellboy_protocol::states::PauseReason;

// Match the existing saved-observation metadata bound, including normal provider errors.
const MAX_DISPLAY_PAUSE_BYTES: usize = 128 * 1024;

fn pause_reason(raw: &str) -> PauseReason {
    if raw.len() > MAX_DISPLAY_PAUSE_BYTES {
        return PauseReason::Other;
    }
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return PauseReason::Other;
    };
    let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
    let code = value.get("code").and_then(Value::as_str).unwrap_or("");
    let mut error = ModelError::new(kind, "");
    error.provider_code = value
        .get("provider_code")
        .and_then(Value::as_str)
        .map(str::to_owned);
    error.status = value
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok());
    let failure = error.embedding_failure();
    if kind == "dimension_mismatch" {
        PauseReason::Dimension
    } else if failure.credentials_or_credit {
        PauseReason::Authentication
    } else if failure.invalid_configuration {
        PauseReason::Configuration
    } else if code == "storage_limit" || failure.rate_limited {
        PauseReason::Capacity
    } else if failure.transient
        && (matches!(kind, "transport" | "timeout") || error.status == Some(408))
    {
        PauseReason::Transport
    } else {
        PauseReason::Other
    }
}

impl IndexService {
    pub fn new(database: DbWorker, config: Arc<Config>) -> Arc<Self> {
        Self::with_instance(database, config, format!("index-{}", id()))
    }
    pub fn with_instance(database: DbWorker, config: Arc<Config>, instance: String) -> Arc<Self> {
        let clients = Arc::new(crate::model::http::HttpClients::new(&config));
        Self::with_clients(database, config, instance, clients)
    }
    pub(crate) fn with_clients(
        database: DbWorker,
        config: Arc<Config>,
        instance: String,
        clients: Arc<crate::model::http::HttpClients>,
    ) -> Arc<Self> {
        let profile_key = clients
            .startup_embedding()
            .profile
            .as_ref()
            .map(|profile| profile.key.clone());
        Arc::new(Self {
            clients,
            reader: ShellOutputReader::new(database.clone(), instance),
            background: tokio::sync::Mutex::new(crate::storage::BackgroundRequester::new(
                database.clone(),
            )),
            source_slots: Arc::new(Semaphore::new(config.indexing.concurrency.max(1))),
            search_slots: Arc::new(Semaphore::new(1)),
            database,
            config,
            notify: Arc::new(Notify::new()),
            disk_held: AtomicBool::new(false),
            change_clock: OnceLock::new(),
            profile_key,
            recovery: OnceLock::new(),
            #[cfg(test)]
            recovery_page_hook: std::sync::Mutex::new(None),
            #[cfg(test)]
            recovery_waiter: std::sync::Mutex::new(None),
            storage_diagnostic_stop: OnceLock::new(),
            diagnostics: OnceLock::new(),
            stop: CancellationToken::new(),
        })
    }
    pub(crate) fn replacement_admission(&self) -> ReplacementAdmission {
        ReplacementAdmission::new(self.config.clone(), self.profile_key.clone())
    }

    fn split_chars(&self) -> usize {
        self.clients.startup_embedding().split_chars
    }

    fn embedding_connections(&self) -> EmbeddingConnections {
        EmbeddingConnections {
            startup: self.clients.startup_embedding().clone(),
            live: self.clients.snapshot(),
        }
    }

    /// Call after cancelling indexing and draining admitted requests. Acquiring all
    /// permits also waits for detached spawn_blocking source parsers to finish.
    pub async fn wait_idle(&self) -> Result<(), ApiError> {
        let permits = u32::try_from(self.config.indexing.concurrency.max(1)).map_err(|_| {
            err(
                ErrorCode::ConfigInvalid,
                "Index source concurrency exceeds semaphore permit range",
            )
        })?;
        let held = self
            .source_slots
            .clone()
            .acquire_many_owned(permits)
            .await
            .map_err(|_| err(ErrorCode::InvalidState, "Index source workers closed"))?;
        drop(held);
        let search = self
            .search_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| err(ErrorCode::InvalidState, "Index search admission closed"))?;
        drop(search);
        Ok(())
    }
    fn configured_profile(&self) -> Result<&ConfiguredProfile, ApiError> {
        self.clients.startup_embedding().profile.as_ref().ok_or_else(|| err(ErrorCode::ConfigInvalid,"Embedding connection/model is not configured; conversation continues without indexing"))
    }

    fn key(&self) -> Result<&str, ApiError> {
        Ok(&self.configured_profile()?.key)
    }
    /// Fatal owner failures cancel HTTP/job work synchronously. Joining remains
    /// the orderly Control shutdown's responsibility.
    pub(crate) fn cancel(&self) {
        self.stop.cancel();
        self.notify.notify_waiters();
    }
    fn storage_stop_reason(&self) -> Option<String> {
        self.storage_diagnostic_stop.get().map(|stop| match stop {
            StorageDiagnosticStop::Processing { processing_error_code, pause_error_code } => {
                let processing = json!(processing_error_code);
                let pause = json!(pause_error_code);
                format!(
                    "Index workers stopped after a storage failure; the diagnostic pause could not be saved (processing={}, pause={}). Repair storage and restart the owner",
                    processing.as_str().expect("ErrorCode serializes as a string"),
                    pause.as_str().expect("ErrorCode serializes as a string"))
            }
            StorageDiagnosticStop::Recovery { recovery_error_code } => {
                let code = json!(recovery_error_code);
                format!("Index workers stopped during recovery ({}). Repair storage and restart the owner", code.as_str().expect("ErrorCode serializes as a string"))
            }
        })
    }
    fn storage_stop_error(&self) -> Option<ApiError> {
        let reason = self.storage_stop_reason()?;
        Some(
            ApiError::new(ErrorCode::InvalidState, reason)
                .details(json!({ "storage_diagnostic_stop": self.storage_diagnostic_stop.get() })),
        )
    }
    fn stopped_search_error(&self) -> ApiError {
        self.storage_stop_error().map_or_else(
            || {
                ApiError::stopped_owner("Index owner stopped the search")
                    .hint("Inspect the selected history index with shellboy index status.")
            },
            |error| {
                error.hint(
                    "Repair storage and restart the owner before issuing another semantic search",
                )
            },
        )
    }
    pub fn start(self: &Arc<Self>) -> Result<IndexWorkers, ApiError> {
        let (send, receive) = tokio::sync::watch::channel(false);
        self.recovery.set(receive).map_err(|_| {
            err(
                ErrorCode::InvalidState,
                "Index workers have already started",
            )
        })?;
        let cancel = self.stop.child_token();
        // One owned task recovers before spawning any claimers, and joins them
        // before IndexWorkers::shutdown returns.
        let service = self.clone();
        let token = cancel.clone();
        let joins = vec![tokio::spawn(async move {
            let recovered = service.recover(&token).await;
            if token.is_cancelled() {
                return;
            }
            if let Err(error) = recovered {
                let _ = service
                    .storage_diagnostic_stop
                    .set(StorageDiagnosticStop::Recovery {
                        recovery_error_code: error.code,
                    });
                if let Some(diagnostics) = service.diagnostics.get() {
                    diagnostics.record(
                        crate::diagnostics::DiagnosticEvent::IndexRecoveryFailed,
                        Default::default(),
                    );
                }
                service.publish_saved(true);
                send.send_replace(true);
                return;
            }
            send.send_replace(true);
            let mut workers = tokio::task::JoinSet::new();
            for _ in 0..service.config.indexing.concurrency {
                workers.spawn(service.clone().run_worker(token.clone()));
            }
            while workers.join_next().await.is_some() {}
        })];
        Ok(IndexWorkers { cancel, joins })
    }

    pub async fn wait_ready(&self, cancel: &CancellationToken) -> Result<(), ApiError> {
        #[cfg(test)]
        if self.recovery.get().is_some_and(|status| !*status.borrow())
            && let Some(waiter) = self.recovery_waiter.lock().unwrap().take()
        {
            let _ = waiter.send(());
        }
        self.wait_recovery(cancel).await?;
        match self.storage_stop_error() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn wait_recovery(&self, cancel: &CancellationToken) -> Result<(), ApiError> {
        let mut receive = self
            .recovery
            .get()
            .ok_or_else(|| err(ErrorCode::InvalidState, "Index workers have not started"))?
            .clone();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(err(ErrorCode::InvalidState, "Index recovery wait canceled")),
            result = receive.wait_for(|done| *done) => result.map(|_| ())
                .map_err(|_| err(ErrorCode::InvalidState, "Index recovery worker stopped")),
        }
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn observe_recovery_waiter(&self) -> tokio::sync::oneshot::Receiver<()> {
        let (send, receive) = tokio::sync::oneshot::channel();
        assert!(self.recovery_waiter.lock().unwrap().replace(send).is_none());
        receive
    }

    fn recovery_state(&self) -> Option<IndexRecoveryState> {
        let running = self.recovery.get().is_some_and(|status| !*status.borrow());
        if matches!(
            self.storage_diagnostic_stop.get(),
            Some(StorageDiagnosticStop::Recovery { .. })
        ) {
            Some(IndexRecoveryState::Failed)
        } else {
            running.then_some(IndexRecoveryState::Running)
        }
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn set_recovery_page_hook(
        &self,
        hook: impl FnMut(usize) -> Option<RecoveryPageFuture> + Send + 'static,
    ) {
        assert!(
            self.recovery_page_hook
                .lock()
                .unwrap()
                .replace(Box::new(hook))
                .is_none()
        );
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    async fn observe_recovery_page(
        &self,
        committed_authorization_pages: usize,
        token: &CancellationToken,
    ) {
        let pending = self
            .recovery_page_hook
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|hook| hook(committed_authorization_pages));
        if let Some(pending) = pending {
            tokio::select! {
                _ = token.cancelled() => {},
                _ = pending => {},
            }
        }
    }

    async fn recover(&self, token: &CancellationToken) -> Result<(), ApiError> {
        #[cfg(test)]
        self.observe_recovery_page(0, token).await;
        let check_stop = || {
            if token.is_cancelled() {
                Err(err(ErrorCode::InvalidState, "Index recovery stopped"))
            } else {
                Ok(())
            }
        };
        check_stop()?;
        // Remove the obsolete #164 cursor and counter; neither tracks work now.
        self.database.call(|db| {
            db.execute("DELETE FROM app_meta WHERE key IN ('index.pause_cleanup.state','index.pause_cleanup.discarded')", [])?;
            Ok(())
        }).await.map_err(db_error)?;
        // Inflight calls from a prior owner may already have incurred billing.
        // Keep them failed for explicit retry rather than silently replaying.
        let mut cursor = None;
        loop {
            check_stop()?;
            let (changed, next, done) = self
                .database
                .call(move |db| queue::recover_inflight_page(db, cursor))
                .await
                .map_err(db_error)?;
            self.publish_saved(changed);
            if done {
                break;
            }
            cursor = next;
        }
        #[cfg(test)]
        let mut authorization_pages = 0;
        let mut cursor = None;
        loop {
            check_stop()?;
            let (recovered, changed) = self
                .database
                .call(move |db| Ok(queue::recover_authorization_page(db, cursor)))
                .await
                .map_err(db_error)?;
            self.publish_saved(changed);
            match recovered.map_err(db_error)? {
                Some(next) => {
                    cursor = Some(next);
                    #[cfg(test)]
                    {
                        authorization_pages += 1;
                        self.observe_recovery_page(authorization_pages, token).await;
                    }
                }
                None => break,
            }
        }
        Ok(())
    }
    /// Owner diagnostics for bounded numeric index observations.
    pub(crate) fn set_diagnostics(&self, diagnostics: crate::diagnostics::Diagnostics) {
        let _ = self.diagnostics.set(diagnostics);
    }
    async fn run_worker(self: Arc<Self>, token: CancellationToken) {
        while !token.is_cancelled() {
            match self.process_one(token.clone()).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(_) => {} // The recorded pause makes later consumers discard pending work.
            }
            // No work without progress (#171): sleep only until a scheduled
            // retry; with nothing scheduled or while paused, wait for a wake
            // (enqueue, authorization, retry, select_space) instead of a timer.
            let delay = if self.disk_held.load(Ordering::Relaxed) {
                Some(DISK_RETRY)
            } else {
                self.next_delay()
                    .await
                    .unwrap_or(Some(Duration::from_secs(30)))
            };
            tokio::select! {
                _ = token.cancelled() => break,
                _ = self.notify.notified() => {},
                _ = async {
                    match delay {
                        Some(delay) => tokio::time::sleep(delay).await,
                        None => std::future::pending().await,
                    }
                } => {},
            }
        }
    }
    /// Durable, cheap source authorization in the finalization transaction.
    /// This records identifiers only; the background worker performs parsing,
    /// raw decoding and segmentation without delaying conversation execution.
    pub fn authorize_new_tx(
        &self,
        tx: &Transaction<'_>,
        node_ids: &[String],
    ) -> Result<(), ApiError> {
        match &self.profile_key {
            Some(key) => authorize_new_nodes_tx(tx, &self.config, key, node_ids),
            None => Ok(()),
        }
    }
    /// The owning Control's clock receives saved-index and pause marks.
    pub(crate) fn set_change_clock(&self, clock: Arc<crate::control::ChangeClock>) {
        let _ = self.change_clock.set(clock);
    }
    /// Saved index state, including the pause, changed; never the worker wake permit.
    fn publish_saved(&self, changed: bool) {
        if changed && let Some(clock) = self.change_clock.get() {
            clock.record_mark(crate::control::ChangeMark::Index);
        }
    }
    pub fn wake(&self) {
        self.notify.notify_waiters();
        self.notify.notify_one();
    }

    /// Space-state transitions make inactive spaces collectable (#171).
    pub(super) fn spaces_changed(&self) {
        self.database
            .signals()
            .mark(crate::maintenance::Work::InactiveSpaces);
    }
    /// One declared bounded background unit; `None` when it was deferred at
    /// the DB step budget (rolled back; the worker retries it next round).
    async fn background_unit<T, F>(
        &self,
        limit: std::num::NonZeroU32,
        operation: F,
    ) -> Result<Option<T>, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut rusqlite::Connection, crate::storage::Limit) -> Result<T, StorageError>
            + Send
            + 'static,
    {
        match self
            .background
            .lock()
            .await
            .unit(limit, operation)
            .await
            .map_err(db_error)?
        {
            crate::storage::Background::Done(value) => Ok(Some(value)),
            crate::storage::Background::Deferred => Ok(None),
        }
    }
    async fn drain_authorization(&self, key: &str) -> Result<bool, ApiError> {
        let auto_history = self.config.indexing.auto_history;
        let range = IndexKeys::new(key).auto_range();
        let profile = key.to_owned();
        let family = self.failure_key().map(str::to_owned);
        let Some((discarded, admission)) = self
            .background_unit(SCHEDULE_UNIT, move |db, _| {
                queue::claim_authorization(db, &range, &profile, family.as_deref(), auto_history)
            })
            .await?
        else {
            return Ok(true); // Deferred: nothing committed; retry next round.
        };
        self.publish_saved(discarded);
        let Some((record, mut admission)) = admission else {
            return Ok(discarded);
        };
        self.publish_saved(true); // claim_authorization committed pending -> running
        let authorization = admission
            .recovery_authorization
            .as_deref()
            .unwrap_or("new-finalized");
        let admission_group = admission.recovery_group.as_deref().unwrap_or("active");
        match self
            .enqueue(
                &[admission.node_id.clone()],
                admission_group,
                authorization,
                admission
                    .recovery_witness
                    .as_ref()
                    .zip(admission.recovery_body_kind.as_deref()),
            )
            .await
        {
            Ok(_) => {
                let lookup = IndexKeys::new(key).rebuild();
                let group = self
                    .database
                    .call(move |db| meta(db, &lookup))
                    .await
                    .map_err(db_error)?;
                if !admission.recovery
                    && let Some(group) = &group
                    && let Err(error) = self
                        .enqueue(
                            std::slice::from_ref(&admission.node_id),
                            group,
                            "new-finalized-during-rebuild",
                            None,
                        )
                        .await
                {
                    admission.state = "failed".into();
                    admission.error = Some(error.to_string());
                    let changed = self
                        .database
                        .call(move |db| Ok(update_json_meta(db, &record, &admission)? > 0))
                        .await
                        .map_err(db_error)?;
                    self.publish_saved(changed);
                    return Ok(true);
                }
                let profile = key.to_owned();
                let changed = self
                    .database
                    .call(move |db| {
                        let tx = db.transaction()?;
                        let mut changed =
                            tx.execute("DELETE FROM app_meta WHERE key=?1", [record])? > 0;
                        if let Some(group) = group {
                            changed |=
                                maybe_activate_candidate(&tx, IndexKeys::new(&profile), &group)?;
                        }
                        tx.commit()?;
                        Ok(changed)
                    })
                    .await
                    .map_err(db_error)?;
                self.publish_saved(changed);
                if changed {
                    self.spaces_changed(); // a candidate activation retires the old space
                }
            }
            Err(error) => {
                admission.state = "failed".into();
                admission.error = Some(error.to_string());
                let changed = self
                    .database
                    .call(move |db| Ok(update_json_meta(db, &record, &admission)? > 0))
                    .await
                    .map_err(db_error)?;
                self.publish_saved(changed);
            }
        }
        Ok(true)
    }
    pub async fn enqueue_new(&self, node_ids: &[String]) -> Result<FeePreview, ApiError> {
        if self.profile_key.is_none() || !self.config.indexing.auto_history {
            return Ok(FeePreview::default());
        }
        self.enqueue(node_ids, "active", "new-finalized", None)
            .await
    }
    /// A named convenience for the collector's finalized full-raw source.
    pub async fn enqueue_tool_raw(&self, node_id: &str) -> Result<FeePreview, ApiError> {
        self.enqueue_new(&[node_id.to_owned()]).await
    }
    pub async fn preview(&self, args: IndexArgs) -> Result<FeePreview, ApiError> {
        if args.scope.is_none() && args.source_ids.is_empty() && args.thread_ids.is_empty() {
            return self.retry_preview(args).await;
        }
        let kinds = self.selected_kinds(&args);
        let selection = self
            .select_sources(&args, source::KindFilter::Selected)
            .await?;
        let ids = selection.ids;
        let mut result = FeePreview {
            excluded_sources: selection.excluded,
            indexed_outside_selection: self.indexed_outside_selection(&args, &kinds).await?,
            kinds,
            ..FeePreview::default()
        };
        let write_space = self.write_space(&args).await?;
        for node in ids {
            if let Some(source) = self.load_source(&node).await? {
                result.sources += 1;
                let space = write_space.clone();
                let jobs = self
                    .coverage_jobs(&source, space)
                    .await?
                    .into_iter()
                    .filter(|job| {
                        job.witness
                            .as_ref()
                            .is_some_and(|witness| witness.matches_body(&source.witness, &job.kind))
                    })
                    .collect::<Vec<_>>();
                for (kind, body) in source_bodies(&source) {
                    result.characters += body.chars().count() as u64;
                    let segments = split_text(&body, self.split_chars(), 0);
                    let ranges = covered_ranges(&kind, &body, 0, &jobs);
                    result.already_indexed += segments
                        .iter()
                        .filter(|segment| range_covered(&ranges, segment))
                        .count() as u64;
                    result.segments += segments.len() as u64;
                }
                if let Some(raw) = &source.witness.raw {
                    let stream = self.reader.stream(&raw.execution).await?;
                    let mut segments = source::RawSegments::new(stream, self.split_chars());
                    while let Some((characters, segments)) = segments.next_page().await? {
                        result.characters += characters;
                        for segment in &segments {
                            let ranges =
                                covered_ranges("tool_raw", &segment.text, segment.start, &jobs);
                            result.already_indexed += u64::from(range_covered(&ranges, segment));
                        }
                        result.segments += segments.len() as u64;
                    }
                }
            } else {
                result.unavailable += 1;
            }
        }
        Ok(result)
    }
    /// Observe global index context at an existing Thread/Turn boundary only.
    /// Event and observation marker are part of the caller's transaction.
    pub fn record_context_observations_tx(
        &self,
        tx: &Transaction<'_>,
        thread: &str,
        at: &str,
    ) -> Result<(), ApiError> {
        let live: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
                [thread],
                |row| row.get(0),
            )
            .map_err(sql_error)?;
        if !live {
            return Err(err(
                ErrorCode::ThreadNotFound,
                "Index context target Thread is unavailable",
            ));
        }
        let active = meta(tx, IndexKeys::ACTIVE_SPACE).map_err(db_error)?;
        let space = active
            .as_deref()
            .map(|id| load_space(tx, id))
            .transpose()
            .map_err(db_error)?
            .flatten();
        let profile = space
            .as_ref()
            .map(|s| s.profile.clone())
            .or_else(|| self.clients.startup_embedding().name.clone());
        let model = space
            .as_ref()
            .map(|s| s.model.clone())
            .or_else(|| self.clients.startup_embedding().model.clone());
        let mut pause_keys = self.identity_keys();
        if let Some(family) = self.failure_key() {
            pause_keys.insert(0, family.to_owned());
        }
        if let Some(key) = space
            .as_ref()
            .and_then(|s| s.splitter.strip_prefix(&format!("{SPLITTER}:")))
            && !pause_keys.iter().any(|existing| existing == key)
        {
            pause_keys.push(key.to_owned());
        }
        let mut pause = None;
        let mut paused_at = None;
        let mut pause_id = None;
        for key in pause_keys {
            if let Some(value) = meta(tx, &IndexKeys::new(&key).pause()).map_err(db_error)? {
                let (at, id) = pause::facts(&IndexKeys::new(&key).pause(), &value);
                paused_at = at;
                pause_id = Some(id);
                pause = Some(value);
                break;
            }
        }
        let pause_kind = pause.as_ref().map(|text| {
            serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|v| {
                    v.get("kind")
                        .or_else(|| v.get("code"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "unknown".into())
        });
        let mut current = json!({
        "active_space":active,
        "profile":profile,
        "model":model,
        "dimension":space.as_ref().map(|s|s.dimension),
        "active_state":space.as_ref().map(|s|s.state.as_str()),
        "paused":pause.is_some(), "paused_at":paused_at, "pause_id":pause_id,
        "pause_kind":pause_kind}
        );
        // Only for int8: a model sees why `distance` values changed scale.
        if let Some(scale) = space.as_ref().and_then(|s| s.int8_scale) {
            current["int8_scale"] = json!(scale);
        }

        let key = IndexKeys::observed(thread);
        let before = meta(tx, &key)
            .map_err(db_error)?
            .map(|value| serde_json::from_str::<Value>(&value))
            .transpose()
            .map_err(|_| {
                err(
                    ErrorCode::InvalidState,
                    "Stored index context observation is malformed",
                )
            })?;
        if before.as_ref() != Some(&current) {
            crate::control::context::record(
                tx,
                thread,
                "index_state",
                json!({"kind":"shellboy"}),
                json!({"before":before,"after":current}),
                at,
            )
            .map_err(sql_error)?;
            set_meta(tx, &key, &current.to_string()).map_err(db_error)?;
        }
        Ok(())
    }
    /// Sources per kind that the active space holds done vectors for although the
    /// selection (full-history shape only) does not take their kind in.
    pub(super) async fn indexed_outside_selection(
        &self,
        args: &IndexArgs,
        kinds: &[String],
    ) -> Result<std::collections::BTreeMap<String, u64>, ApiError> {
        if args.scope != Some(IndexScope::All) || args.space_id.is_some() {
            return Ok(Default::default());
        }
        let kinds = serde_json::to_string(kinds)
            .map_err(|_| err(ErrorCode::InvalidArgument, "Invalid kinds"))?;
        self.database
            .call(move |db| {
                let Some(space) = meta(db, IndexKeys::ACTIVE_SPACE)? else {
                    return Ok(Default::default());
                };
                let mut statement = db.prepare("SELECT n.kind,COUNT(DISTINCT c.source_node_id) FROM embedding_chunk c JOIN node n ON n.id=c.source_node_id WHERE c.space_id=?1 AND n.kind NOT IN (SELECT value FROM json_each(?2)) GROUP BY n.kind")?;
                let rows = statement
                    .query_map(params![space, kinds], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
                    })?
                    .collect::<Result<_, _>>()?;
                Ok(rows)
            })
            .await
            .map_err(db_error)
    }
    pub async fn backfill(&self, args: IndexArgs) -> Result<FeePreview, ApiError> {
        self.key()?;
        self.write_space(&args).await?;
        let kinds = self.selected_kinds(&args);
        let selection = self
            .select_sources(&args, source::KindFilter::Selected)
            .await?;
        let mut preview = self
            .enqueue(&selection.ids, "active", "explicit-backfill", None)
            .await?;
        preview.excluded_sources = selection.excluded;
        preview.kinds = kinds;
        Ok(preview)
    }
    pub async fn rebuild(&self, args: IndexArgs) -> Result<FeePreview, ApiError> {
        let key = self.key()?.to_owned();
        if args
            .dimensions
            .is_some_and(|n| !(1..=crate::storage::MAX_VECTOR_DIMENSIONS).contains(&n))
        {
            return Err(err(
                ErrorCode::InvalidArgument,
                "dimensions must be in 1..=8192",
            ));
        }
        self.write_space(&args).await?;
        let requested = args.dimensions;
        let full_rebuild = args.scope == Some(IndexScope::All) && args.space_id.is_none();
        let configured = self.clients.startup_embedding().profile.clone();
        let kinds = self.selected_kinds(&args);
        let selection = self
            .select_sources(&args, source::KindFilter::Selected)
            .await?;
        let (ids, excluded) = (selection.ids, selection.excluded);
        let outside = self.indexed_outside_selection(&args, &kinds).await?;
        if full_rebuild && args.kinds.is_empty() && !outside.is_empty() {
            let total: u64 = outside.values().sum();
            let detail = outside
                .iter()
                .map(|(kind, n)| format!("{kind}: {n}"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(err(
                ErrorCode::InvalidArgument,
                format!(
                    "The active index space holds vectors for {total} sources of kinds this rebuild would not take in ({detail}); activating the new space would drop them from the active index. Add --kind all to keep them, or name the kinds you want with --kind to accept dropping the rest. `index preview` with the same arguments shows these counts."
                ),
            ));
        }
        if ids.is_empty() {
            return Ok(FeePreview {
                excluded_sources: excluded,
                indexed_outside_selection: outside,
                kinds,
                ..FeePreview::default()
            });
        }
        let group = format!("rebuild-{}", id());
        let group_copy = group.clone();
        self.database
            .call(move |db| {
                let tx = db.transaction()?;
                if let Some(previous) = meta(&tx, &IndexKeys::new(&key).rebuild())?
                    && let Some(space) = meta(&tx, &IndexKeys::new(&key).group(&previous))?
                {
                    // Its vectors were paid for: kept as a partial space until a person
                    // removes it. One with no vectors is collected as an empty space.
                    let replaced = tx.execute(
                        "UPDATE index_space SET state='inactive' WHERE id=?1 AND state IN ('candidate','candidate_paused')",
                        [&space],
                    )?;
                    if replaced > 0 {
                        set_meta(&tx, &IndexKeys::partial(&space), "1")?;
                    }
                }
                let requested = match requested {
                    Some(n) => Some(n),
                    None => {
                        if let Some(space) = meta(&tx, IndexKeys::ACTIVE_SPACE)?
                            .map(|id| load_space(&tx, &id))
                            .transpose()?
                            .flatten()
                        {
                            let marker = meta(&tx, &IndexKeys::query_profile(&space.id))?;
                            if configured.as_ref().is_some_and(|profile| {
                                profile.name == space.profile
                                    && profile.model == space.model
                                    && marker.as_ref() == Some(&profile.family)
                            })
                            {
                                space.requested_dimensions
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                };
                let mode_key = dimensions::candidate_key(IndexKeys::new(&key));
                if let Some(dimensions) = requested {
                    set_json_meta(
                        &tx,
                        &mode_key,
                        &dimensions::CandidateMode {
                            group: group_copy.clone(),
                            dimensions,
                            error: None,
                            paused_at: None,
                        },
                    )?;
                } else {
                    tx.execute("DELETE FROM app_meta WHERE key=?1", [mode_key])?;
                }
                let keys = IndexKeys::new(&key);
                tx.execute(
                    "DELETE FROM app_meta WHERE key=?1",
                    [keys.recovery_rebuild()],
                )?;
                if full_rebuild && let Some(marker) = meta(&tx, &keys.recovery_required())? {
                    set_json_meta(
                        &tx,
                        &keys.recovery_rebuild(),
                        &json!({"group": group_copy, "marker": marker}),
                    )?;
                }
                set_meta(&tx, &keys.rebuild(), &group_copy)?;
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(db_error)?;
        self.publish_saved(true);
        self.spaces_changed(); // the previous rebuild candidate may be inactive now
        let mut preview = self.enqueue(&ids, &group, "explicit-rebuild", None).await?;
        preview.excluded_sources = excluded;
        preview.indexed_outside_selection = outside;
        preview.kinds = kinds;
        Ok(preview)
    }
    async fn enqueue(
        &self,
        node_ids: &[String],
        group: &str,
        authorization: &str,
        expected: Option<(&Witness, &str)>,
    ) -> Result<FeePreview, ApiError> {
        let key = self.key()?.to_owned();
        let mut preview = FeePreview::default();
        let mut seen = HashSet::new();
        let barrier_required = group != "active" && !authorization.ends_with("during-rebuild");
        if barrier_required {
            let barrier = IndexKeys::new(&key).enqueueing(group);
            self.database
                .call(move |db| {
                    let tx = db.transaction()?;
                    let count = meta(&tx, &barrier)?
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(0)
                        + 1;
                    set_meta(&tx, &barrier, &count.to_string())?;
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(db_error)?;
            self.publish_saved(true);
        }
        let enqueue_result: Result<(), ApiError> = async {
            for node in node_ids {
                if !seen.insert(node) {
                    continue;
                }
                let Some(source) = self.load_source(node).await? else {
                    preview.unavailable += 1;
                    continue;
                };
                // Pending authorizations written before the setting changed.
                if authorization.starts_with("new-finalized")
                    && !self.config.indexing.auto_includes(&source.kind)
                {
                    continue;
                }
                if expected
                    .is_some_and(|(witness, kind)| !source.witness.matches_body(witness, kind))
                {
                    return Err(err(
                        ErrorCode::OperationConflict,
                        "Recovered index source changed; explicitly reauthorize it",
                    ));
                }
                preview.sources += 1;
                for (body_kind, text) in source_bodies(&source) {
                    let segments = split_text(&text, self.split_chars(), 0);
                    preview.characters += text.chars().count() as u64;
                    for batch in segments.chunks(128) {
                        let work: Vec<_> = batch
                            .iter()
                            .cloned()
                            .map(|segment| {
                                let mut work = Work::pending(
                                    source.witness.canonical(),
                                    body_kind.clone(),
                                    segment,
                                    group,
                                    authorization,
                                );
                                work.recovery = expected.is_some();
                                work
                            })
                            .collect();
                        let (inserted, total) = self.enqueue_batch(&key, work).await?;
                        preview.segments += inserted as u64;
                        preview.already_indexed += (total - inserted) as u64;
                    }
                }
                if let Some(raw) = &source.witness.raw {
                    let stream = self.reader.stream(&raw.execution).await?;
                    if stream.retention_generation() != raw.generation as u64
                        || stream.saved_sequence() != raw.saved_sequence as u64
                        || stream.encoding() != raw.encoding
                    {
                        return Err(err(
                            ErrorCode::OperationConflict,
                            "Raw output changed while authorizing index work",
                        ));
                    }
                    let mut segments = source::RawSegments::new(stream, self.split_chars());
                    while let Some((characters, segments)) = segments.next_page().await? {
                        preview.characters += characters;
                        let work: Vec<_> = segments
                            .into_iter()
                            .map(|segment| {
                                let mut work = Work::pending(
                                    source.witness.clone(),
                                    "tool_raw".into(),
                                    segment,
                                    group,
                                    authorization,
                                );
                                work.recovery = expected.is_some();
                                work
                            })
                            .collect();
                        for batch in work.chunks(128) {
                            let (inserted, total) =
                                self.enqueue_batch(&key, batch.to_vec()).await?;
                            preview.segments += inserted as u64;
                            preview.already_indexed += (total - inserted) as u64;
                        }
                    }
                }
                if !self.config.indexing.auto_history && !authorization.starts_with("new-finalized")
                {
                    let record = IndexKeys::new(&key).auto(node);
                    self.database
                        .call(move |db| {
                            db.execute("DELETE FROM app_meta WHERE key=?1", [record])?;
                            Ok(())
                        })
                        .await
                        .map_err(db_error)?;
                }
            }
            Ok(())
        }
        .await;
        if barrier_required {
            let key = key.clone();
            let group = group.to_owned();
            let enqueue_ok = enqueue_result.is_ok();
            let failure_recorded = if !enqueue_ok {
                let key = key.clone();
                let group = group.clone();
                self.database
                    .call(move |db| {
                        let tx = db.transaction()?;
                        set_meta(&tx, &IndexKeys::new(&key).enqueue_failed(&group), "1")?;
                        tx.commit()?;
                        Ok(())
                    })
                    .await
                    .map_err(db_error)
            } else {
                Ok(())
            };
            self.publish_saved(!enqueue_ok && failure_recorded.is_ok());
            let release_group = group.clone();
            self.database
                .call(move |db| {
                    let tx = db.transaction()?;
                    let barrier = IndexKeys::new(&key).enqueueing(&release_group);
                    let count = meta(&tx, &barrier)?
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(1);
                    if count <= 1 {
                        tx.execute("DELETE FROM app_meta WHERE key=?1", [barrier])?;
                    } else {
                        set_meta(&tx, &barrier, &(count - 1).to_string())?;
                    }
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(db_error)?;
            self.publish_saved(true);
            // Neither failure recording nor activation can roll back release.
            failure_recorded?;
            let key = self.key()?.to_owned();
            let group = group.clone();
            self.database
                .call(move |db| {
                    let tx = db.transaction()?;
                    if enqueue_ok {
                        maybe_activate_candidate(&tx, IndexKeys::new(&key), &group)?;
                    }
                    tx.commit()?;
                    Ok(())
                })
                .await
                .map_err(db_error)?;
            self.publish_saved(true);
        }
        enqueue_result?;
        self.wake();
        Ok(preview)
    }
    async fn capacity_allowed(&self, key: &str) -> Result<Gate, ApiError> {
        let key = key.to_owned();
        let config = self.config.clone();
        let (gate, changed) = self
            .database
            .call(move |db| {
                let tx = db.transaction()?;
                match crate::gc::require_capacity_tx(&tx, &config) {
                    Ok(()) => {
                        tx.commit()?;
                        Ok((Gate::Open, false))
                    }
                    Err(error) if error.code == ErrorCode::StorageLimit && disk_low(&error) => {
                        tx.commit()?;
                        Ok((Gate::DiskLow, false))
                    }
                    Err(error) if error.code == ErrorCode::StorageLimit => {
                        let changed = pause::save(
                            &tx,
                            &IndexKeys::new(&key).pause(),
                            &serde_json::to_value(&error).map_err(|_| serde_error())?,
                        )?;
                        tx.commit()?;
                        Ok((Gate::Paused, changed))
                    }
                    Err(error) => Err(StorageError::from(error)),
                }
            })
            .await
            .map_err(db_error)?;
        self.disk_held
            .store(gate == Gate::DiskLow, Ordering::Relaxed);
        self.publish_saved(changed);
        Ok(gate)
    }
    /// Worker scheduling check on the background lane; `None` when deferred.
    async fn capacity_allowed_background(&self, key: &str) -> Result<Option<Gate>, ApiError> {
        let key = key.to_owned();
        let config = self.config.clone();
        let Some((gate, changed)) = self
            .background_unit(SCHEDULE_UNIT, move |db, _| {
                let tx = db.transaction()?;
                match crate::gc::require_capacity_tx(&tx, &config) {
                    Ok(()) => {
                        tx.commit()?;
                        Ok((Gate::Open, false))
                    }
                    Err(error) if error.code == ErrorCode::StorageLimit && disk_low(&error) => {
                        tx.commit()?;
                        Ok((Gate::DiskLow, false))
                    }
                    Err(error) if error.code == ErrorCode::StorageLimit => {
                        let changed = pause::save(
                            &tx,
                            &IndexKeys::new(&key).pause(),
                            &serde_json::to_value(&error).map_err(|_| serde_error())?,
                        )?;
                        tx.commit()?;
                        Ok((Gate::Paused, changed))
                    }
                    Err(error) => Err(StorageError::from(error)),
                }
            })
            .await?
        else {
            return Ok(None);
        };
        self.disk_held
            .store(gate == Gate::DiskLow, Ordering::Relaxed);
        self.publish_saved(changed);
        Ok(Some(gate))
    }
    pub async fn process_one(&self, cancel: CancellationToken) -> Result<bool, ApiError> {
        let outcome = self.process_one_inner(cancel).await;
        if let Err(error) = &outcome {
            // A failed adoption must not silently strand a running claim while
            // other inputs continue spending. Preserve the original transaction
            // outcome as unknown; a separate existing pause carries the reason.
            let mut keys = self.identity_keys();
            if let Some(family) = self.failure_key() {
                keys.push(family.to_owned());
            }
            let reason = json!({
                "kind":"index_worker_error",
                "message":"Index processing failed; result adoption may be incomplete. Inspect storage, clear the pause, and explicitly preview/backfill unindexed sources",
                "error":error,
            });
            let paused = self
                .database
                .call(move |db| {
                    let tx = db.transaction()?;
                    let mut changed = false;
                    for key in keys {
                        let pause = IndexKeys::new(&key).pause();
                        if meta(&tx, &pause)?.is_none() {
                            changed |= pause::save(&tx, &pause, &reason)?;
                        }
                    }
                    tx.commit()?;
                    Ok(changed)
                })
                .await;
            if let Ok(changed) = &paused {
                self.publish_saved(*changed);
            }
            if let Err(pause_error) = paused {
                // Storage cannot preserve even the diagnostic. Stop spending;
                // restart/repair is required rather than a hidden retry loop.
                let _ = self
                    .storage_diagnostic_stop
                    .set(StorageDiagnosticStop::Processing {
                        processing_error_code: error.code,
                        pause_error_code: db_error(pause_error).code,
                    });
                self.stop.cancel();
            }
        }
        outcome
    }
    async fn process_one_inner(&self, cancel: CancellationToken) -> Result<bool, ApiError> {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        // One bounded conversion unit per round, without holding back paid work.
        let converted = self.shrink_unit().await?;
        for key in self.identity_keys() {
            if self.process_key(key, cancel.clone()).await? {
                return Ok(true);
            }
        }
        Ok(converted)
    }
    async fn process_key(&self, key: String, cancel: CancellationToken) -> Result<bool, ApiError> {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        let profile = key.clone();
        let family = self.failure_key().map(str::to_owned);
        // One paused item per bounded background unit (#173, #171).
        let Some(paused) = self
            .background_unit(DISCARD_UNIT, move |db, _| {
                claim::discard_paused(db, &profile, family.as_deref())
            })
            .await?
        else {
            return Ok(true); // Deferred: retry next round.
        };
        if let Some(progress) = paused {
            self.publish_saved(progress);
            return Ok(progress);
        }
        match self.capacity_allowed_background(&key).await? {
            Some(Gate::Open) => {}
            Some(Gate::Paused | Gate::DiskLow) => return Ok(false),
            None => return Ok(true), // Deferred: retry next round.
        }
        if self.drain_authorization(&key).await? {
            return Ok(true);
        }
        let key_copy = key.clone();
        let max_inputs = self.config.embedding.batch_max_inputs;
        let max_chars = self.config.embedding.batch_max_chars;
        let auto_history = self.config.indexing.auto_history;
        let family = self.failure_key().map(str::to_owned);
        let limit = u32::try_from(max_inputs)
            .ok()
            .and_then(std::num::NonZeroU32::new)
            .unwrap_or(SCHEDULE_UNIT);
        let Some(claimed) = self
            .background_unit(limit, move |db, _| {
                claim(
                    db,
                    IndexKeys::new(&key_copy),
                    max_inputs,
                    max_chars,
                    auto_history,
                    family.as_deref(),
                )
            })
            .await?
        else {
            return Ok(true); // Deferred: nothing was claimed; retry next round.
        };
        let claims = match claimed {
            ClaimResult::Idle => return Ok(false),
            ClaimResult::Progress => {
                self.publish_saved(true);
                return Ok(true);
            }
            ClaimResult::Ready(claims) => {
                self.publish_saved(true);
                claims
            }
        };
        self.process_claims(&key, claims, cancel).await?;
        self.wake();
        Ok(true)
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod idle_tests {
    use super::*;
    #[tokio::test]
    async fn owner_stop_rejects_search_before_query_or_http_work() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("stopped-search.sqlite"))
            .await
            .unwrap();
        let service = IndexService::new(db.clone(), Arc::new(Config::default()));
        service.cancel();
        let error = service.search("synthetic query", 10).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert!(error.message.contains("owner stopped"));
        db.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn unsaved_diagnostic_pause_reports_storage_stop_in_search_and_readable_status() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("storage-stop.sqlite"))
            .await
            .unwrap();
        let mut config = Config::default();
        config.connections.insert(
            "fixture".into(),
            crate::config::Connection {
                base_url: "http://127.0.0.1:1/v1".into(),
                ..Default::default()
            },
        );
        config.embedding.connection = Some("fixture".into());
        config.embedding.model = Some("synthetic".into());
        let service = IndexService::new(db.clone(), Arc::new(config));
        let record = IndexKeys::new(service.profile_key.as_deref().unwrap()).auto("malformed");
        let saved_record = record.clone();
        db.call(move |db| {
            // A real authorization-decode failure occurs before any HTTP; a
            // separate injected write failure prevents its diagnostic pause.
            db.execute("INSERT INTO app_meta(key,value)VALUES(?1,'{\"state\":\"pending\"}')",[record])?;
            db.execute_batch("CREATE TRIGGER refuse_index_pause BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'index.pause.%' BEGIN SELECT RAISE(ABORT,'synthetic diagnostic write failure'); END;")?;
            Ok(())
        }).await.unwrap();
        let processing_error = service
            .process_one(CancellationToken::new())
            .await
            .unwrap_err();
        let stopped = service.storage_diagnostic_stop.get().unwrap();
        assert!(matches!(stopped, StorageDiagnosticStop::Processing {
            processing_error_code, pause_error_code: ErrorCode::SaveFailed,
        } if *processing_error_code == processing_error.code));
        let error = service.search("synthetic query", 10).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert!(
            error
                .message
                .contains("Index workers stopped after a storage failure")
        );
        assert!(!error.message.contains("owner stopped"));
        assert_eq!(
            error.details.as_ref().unwrap()["storage_diagnostic_stop"]["processing_error_code"],
            json!(processing_error.code)
        );
        assert_eq!(
            error.details.as_ref().unwrap()["storage_diagnostic_stop"]["pause_error_code"],
            "save_failed"
        );
        assert!(error.hint.unwrap().contains("restart the owner"));
        db.call(move |db| {
            db.execute_batch("DROP TRIGGER refuse_index_pause")?;
            db.execute("DELETE FROM app_meta WHERE key=?1", [saved_record])?;
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                    crate::storage::key_range("index.pause"),
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
        let pause_key = IndexKeys::new(service.profile_key.as_deref().unwrap()).pause();
        let saved_pause = r#"{"kind":"provider_pause","evidence":"synthetic durable evidence"}"#;
        db.call(move |db| {
            let tx = db.transaction()?;
            set_meta(&tx, &pause_key, saved_pause)?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        let status = service.status(Default::default()).await.unwrap();
        assert!(status.paused);
        let reason = status.reason.unwrap();
        assert!(
            reason.starts_with(saved_pause),
            "durable reason must survive: {reason}"
        );
        assert!(reason.contains("diagnostic pause could not be saved"));
        let details = error.details.as_ref().unwrap();
        for (label, field) in [
            ("processing", "processing_error_code"),
            ("pause", "pause_error_code"),
        ] {
            let code = details["storage_diagnostic_stop"][field].as_str().unwrap();
            assert!(reason.contains(&format!("{label}={code}")), "{reason}");
        }
        assert!(reason.contains("pause=save_failed"));
        assert!(!reason.contains("SaveFailed"));
        // Removing the trigger does not silently restart stopped workers.
        assert!(
            service
                .search("synthetic query", 10)
                .await
                .unwrap_err()
                .message
                .contains("storage failure")
        );
        db.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn wait_idle_retains_detached_blocking_parser_permit_until_actual_completion() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("index-idle.sqlite"))
            .await
            .unwrap();
        let service = IndexService::new(db.clone(), Arc::new(Config::default()));
        let permit = service.source_slots.clone().acquire_owned().await.unwrap();
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, hold) = std::sync::mpsc::channel();
        let detached = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _ = entered.send(());
            hold.recv().unwrap();
        });
        drop(detached);
        ready.await.unwrap();
        let idle = service.wait_idle();
        tokio::pin!(idle);
        assert!(futures_util::poll!(&mut idle).is_pending());
        release.send(()).unwrap();
        crate::test_watchdog::watchdog(
            "wait idle retains detached blocking parser permit until actual completion",
            idle,
        )
        .await
        .unwrap()
        .unwrap();
        db.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod error_tests {
    use super::*;

    #[tokio::test]
    async fn rejected_embedding_dimensions_preserve_the_existing_space_and_nonfatal_reason() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("index-errors.sqlite"))
            .await
            .unwrap();
        db.call(|db| {
            let tx = db.transaction()?;
            ensure_space(
                &tx,
                &identity::EmbeddingIdentity {
                    key: "key".into(),
                    profile: "profile".into(),
                    model: "model".into(),
                    query_key: "query-key".into(),
                    requested_dimensions: None,
                },
                "candidate",
                3,
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        let rejected = db
            .call(|db| {
                let tx = db.transaction()?;
                ensure_space(
                    &tx,
                    &identity::EmbeddingIdentity {
                        key: "key".into(),
                        profile: "profile".into(),
                        model: "model".into(),
                        query_key: "query-key".into(),
                        requested_dimensions: None,
                    },
                    "candidate",
                    4,
                )?;
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap_err()
            .into_api_error();
        assert_eq!(rejected.code, ErrorCode::InvalidState);
        assert!(!rejected.is_storage_failure());
        let invalid = db
            .call(|db| {
                let tx = db.transaction()?;
                ensure_space(
                    &tx,
                    &identity::EmbeddingIdentity {
                        key: "key".into(),
                        profile: "profile".into(),
                        model: "model".into(),
                        query_key: "query-key".into(),
                        requested_dimensions: None,
                    },
                    "new-candidate",
                    0,
                )?;
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap_err()
            .into_api_error();
        assert_eq!(invalid.code, ErrorCode::IoFailed);
        let dimensions: Vec<i64> = db
            .call(|db| {
                Ok(db
                    .prepare("SELECT dimension FROM index_space")?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .await
            .unwrap();
        assert_eq!(dimensions, [3]);
        db.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_search_cut_by_the_stop_carries_the_owner_shutting_down_reason() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("index-stop.sqlite"))
            .await
            .unwrap();
        let service = IndexService::new(db.clone(), Arc::new(Config::default()));
        service.cancel();
        let refused = service
            .search_filtered(&HistorySearchArgs {
                query: "q".into(),
                limit: 1,
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidState);
        assert_eq!(
            refused.details,
            Some(json!({"reason": "owner_shutting_down"}))
        );
        db.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod saved_notification_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod worker_cleanup_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod display_pause_tests {
    use super::*;

    fn configured(auto_history: bool) -> Config {
        let mut config = Config::default();
        config.connections.insert(
            "fixture".into(),
            crate::config::Connection {
                base_url: "http://127.0.0.1:1/v1".into(),
                ..Default::default()
            },
        );
        config.embedding.connection = Some("fixture".into());
        config.embedding.model = Some("synthetic".into());
        config.indexing.auto_history = auto_history;
        config
    }
    async fn shown(index: &Arc<IndexService>) -> Option<PauseReason> {
        index.status(Default::default()).await.unwrap().pause_kind
    }
    async fn save_pause(db: &DbWorker, key: String, value: &'static str) {
        db.call(move |db| {
            let tx = db.transaction()?;
            set_meta(&tx, &IndexKeys::new(&key).pause(), value)?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn real_retry_clears_persisted_pause_and_notifies() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("pause.sqlite"))
            .await
            .unwrap();
        let disabled = IndexService::new(db.clone(), Arc::new(configured(false)));
        assert!(disabled.profile_key.is_some());
        assert!(disabled.failure_key().is_some());
        assert_eq!(shown(&disabled).await, None);
        let service = IndexService::new(db.clone(), Arc::new(configured(true)));
        let clock = crate::control::ChangeClock::standalone();
        service.set_change_clock(clock.clone());
        let mut seen = 0;
        let family = service.failure_key().unwrap().to_owned();
        let profile = service.profile_key.clone().unwrap();
        for key in [family, profile] {
            save_pause(&db, key, r#"{"kind":"transport","message":"private"}"#).await;
        }
        for index in [&service, &disabled] {
            assert_eq!(shown(index).await, Some(PauseReason::Transport));
        }
        service.retry(IndexArgs::default()).await.unwrap();
        assert!(clock.take_mark(crate::control::ChangeMark::Index, &mut seen));
        for index in [&service, &disabled] {
            assert_eq!(shown(index).await, None);
        }
        db.shutdown().await.unwrap();
    }

    /// `index.status` classifies the pause scope like the owner's context
    /// observation: the endpoint family before the profile.
    #[tokio::test]
    async fn status_pause_uses_family_before_profile() {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("pause.sqlite"))
            .await
            .unwrap();
        let service = IndexService::new(db.clone(), Arc::new(configured(true)));
        let family = service.failure_key().unwrap().to_owned();
        let profile = service.profile_key.clone().unwrap();
        assert_ne!(family, profile);
        save_pause(&db, "other".into(), "{}").await;
        assert_eq!(shown(&service).await, None);
        save_pause(
            &db,
            profile.clone(),
            r#"{"kind":"transport","message":"private"}"#,
        )
        .await;
        assert_eq!(shown(&service).await, Some(PauseReason::Transport));
        save_pause(&db, family.clone(), r#"{"kind":"provider","status":401}"#).await;
        assert_eq!(shown(&service).await, Some(PauseReason::Authentication));
        // An explanation appended to `reason` does not change the classification.
        let recovery = IndexKeys::new(&profile).recovery_required();
        db.call(move |db| {
            db.execute("INSERT INTO app_meta(key,value)VALUES(?1,'{}')", [recovery])?;
            Ok(())
        })
        .await
        .unwrap();
        let status = service.status(Default::default()).await.unwrap();
        assert_ne!(
            status.reason.as_deref(),
            Some(r#"{"kind":"provider","status":401}"#)
        );
        assert_eq!(status.pause_kind, Some(PauseReason::Authentication));
        db.call(move |db| {
            db.execute(
                "DELETE FROM app_meta WHERE key=?1",
                [IndexKeys::new(&profile).pause()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(shown(&service).await, Some(PauseReason::Authentication));
        db.call(move |db| {
            db.execute(
                "DELETE FROM app_meta WHERE key=?1",
                [IndexKeys::new(&family).pause()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(shown(&service).await, None);
        db.shutdown().await.unwrap();
    }

    #[test]
    fn saved_pause_reason_is_bounded_and_never_displays_raw_text() {
        for (raw, expected) in [
            (r#"{"kind":"transport"}"#, PauseReason::Transport),
            (r#"{"status":403}"#, PauseReason::Authentication),
            (r#"{"kind":"config_missing"}"#, PauseReason::Configuration),
            (r#"{"kind":"dimension_mismatch"}"#, PauseReason::Dimension),
            (r#"{"status":429}"#, PauseReason::Capacity),
            (r#"{"status":500}"#, PauseReason::Other),
            (r#"{"code":"storage_limit"}"#, PauseReason::Capacity),
            (r#"{"message":"private provider text"}"#, PauseReason::Other),
            ("bad json", PauseReason::Other),
        ] {
            assert_eq!(pause_reason(raw), expected);
        }
        let long_error = serde_json::json!({"kind":"provider", "status":401, "message":"x".repeat(crate::model::MAX_ERROR_MESSAGE_CHARS)}).to_string();
        assert_eq!(pause_reason(&long_error), PauseReason::Authentication);
        assert_eq!(
            pause_reason(&"x".repeat(MAX_DISPLAY_PAUSE_BYTES + 1)),
            PauseReason::Other
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod bootstrap_recovery_tests;
