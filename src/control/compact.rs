//! The existing per-Thread compaction queue also serializes explicit context edits.
use super::*;
use crate::{compaction::CompactionKeys, storage::StorageError};
use rusqlite::{OptionalExtension, Transaction, params};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[derive(Default)]
pub(super) struct SummaryObservers {
    rate_wait: SummaryBoundary,
    settled: SummaryBoundary<Option<crate::compaction::discard::Outcome>>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
type SummaryBoundary<T = ()> = std::sync::Mutex<HashMap<String, tokio::sync::oneshot::Sender<T>>>;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl SummaryObservers {
    pub(super) fn reservation_pending(
        &self,
        operation: String,
    ) -> tokio::sync::oneshot::Receiver<()> {
        Self::observe(&self.rate_wait, operation)
    }

    pub(super) fn settlement_committed(
        &self,
        operation: String,
    ) -> tokio::sync::oneshot::Receiver<Option<crate::compaction::discard::Outcome>> {
        Self::observe(&self.settled, operation)
    }

    fn observe<T>(
        boundary: &SummaryBoundary<T>,
        operation: String,
    ) -> tokio::sync::oneshot::Receiver<T> {
        let (send, receive) = tokio::sync::oneshot::channel();
        assert!(boundary.lock().unwrap().insert(operation, send).is_none());
        receive
    }

    fn publish<T: Copy>(boundary: &SummaryBoundary<T>, operations: &[String], outcome: T) {
        let mut boundary = boundary.lock().unwrap();
        for operation in operations {
            if let Some(observer) = boundary.remove(operation) {
                let _ = observer.send(outcome);
            }
        }
    }
}

pub(super) struct QueueTask {
    batch: Arc<Mutex<Option<RunningBatch>>>,
    enqueued: bool,
}

struct RunningBatch {
    operations: Vec<String>,
    token: CancellationToken,
}

#[derive(Debug, Clone)]
pub(super) struct StopCompaction {
    thread: String,
    operations: Vec<String>,
}

struct CompactBatch {
    operations: Vec<String>,
    edit: Option<ContextEditArgs>,
}

fn saved_edit_args(
    tx: &Transaction<'_>,
    operation: &str,
) -> Result<Option<ContextEditArgs>, StorageError> {
    // Pending/inflight IDs already protect their immutable receipt and its
    // bounded args against receipt collection.
    let saved: String = tx.query_row(
        "SELECT result_ref_json FROM operation_receipt WHERE operation_id=?1",
        [operation],
        |row| row.get(0),
    )?;
    let saved: Value = serde_json::from_str(&saved)
        .map_err(|_| StorageError::Schema("Compaction receipt is malformed".into()))?;
    saved
        .pointer("/result/context_edit")
        .map(|value| {
            serde_json::from_value(value.clone()).map_err(|_| {
                StorageError::Schema("Context edit receipt arguments are malformed".into())
            })
        })
        .transpose()
}

fn saved_operations(tx: &Transaction<'_>, key: &str) -> Result<Vec<String>, StorageError> {
    let body: Option<String> = tx
        .query_row("SELECT value FROM app_meta WHERE key=?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    match body {
        Some(body) => serde_json::from_str(&body)
            .map_err(|_| StorageError::Schema("Compaction operation list is malformed".into())),
        None => Ok(Vec::new()),
    }
}

fn queued_stop_error() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "Queued compaction cancelled by stop",
    )
}

pub(super) fn bind_stop_tx(
    tx: &Transaction<'_>,
    thread: &str,
    now: &str,
) -> Result<Option<StopCompaction>, StorageError> {
    let pending = CompactionKeys::new(thread).pending();
    let queued = saved_operations(tx, &pending)?;
    if !queued.is_empty() {
        let outcome = json!({"kind":"compact","state":"failed","outcome":{"error":queued_stop_error()},"ended_at":now});
        save_operation_outcomes(tx, &queued, &outcome)?;
        tx.execute("DELETE FROM app_meta WHERE key=?1", [pending])?;
    }
    let operations = saved_operations(tx, &CompactionKeys::new(thread).inflight())?;
    Ok((!operations.is_empty()).then(|| StopCompaction {
        thread: thread.into(),
        operations,
    }))
}

fn take_batch(tx: &Transaction<'_>, thread: &str) -> Result<Option<CompactBatch>, StorageError> {
    let key = CompactionKeys::new(thread).pending();
    let mut pending = saved_operations(tx, &key)?;
    let Some(first) = pending.first() else {
        tx.execute("DELETE FROM app_meta WHERE key=?1", [key])?;
        return Ok(None);
    };
    let edit = saved_edit_args(tx, first)?;
    let mut count = 1;
    if edit.is_none() {
        // Coalesce automatic compaction requests without reordering an explicit edit or
        // applying one edit's range/action to any other operation.
        for operation in pending.iter().skip(1) {
            if saved_edit_args(tx, operation)?.is_some() {
                break;
            }
            count += 1;
        }
    }
    let operations: Vec<String> = pending.drain(..count).collect();
    if pending.is_empty() {
        tx.execute("DELETE FROM app_meta WHERE key=?1", [key])?;
    } else {
        tx.execute(
            "UPDATE app_meta SET value=?2 WHERE key=?1",
            params![key, serde_json::to_string(&pending).unwrap()],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO app_meta(key,value) VALUES(?1,?2)",
        params![
            CompactionKeys::new(thread).inflight(),
            serde_json::to_string(&operations).unwrap()
        ],
    )?;
    Ok(Some(CompactBatch { operations, edit }))
}

fn save_batch_outcome(
    tx: &Transaction<'_>,
    thread: &str,
    operations: &[String],
    downstream: &Value,
) -> Result<(), rusqlite::Error> {
    tx.execute(
        "DELETE FROM app_meta WHERE key=?1",
        [CompactionKeys::new(thread).inflight()],
    )?;
    save_operation_outcomes(tx, operations, downstream)
}

fn save_operation_outcomes(
    tx: &Transaction<'_>,
    operations: &[String],
    downstream: &Value,
) -> rusqlite::Result<()> {
    let body = downstream.to_string();
    for operation in operations {
        tx.execute(
            "INSERT OR REPLACE INTO app_meta(key,value) VALUES(?1,?2)",
            params![CompactionKeys::result(operation), body],
        )?;
    }
    Ok(())
}

impl Control {
    pub(super) async fn cancel_bound_compaction(&self, stop: StopCompaction) {
        let slot = self
            .compact_tasks
            .lock()
            .await
            .get(&stop.thread)
            .map(|task| task.batch.clone());
        if let Some(slot) = slot
            && let Some(batch) = slot.lock().await.as_ref()
            && batch.operations == stop.operations
        {
            batch.token.cancel();
        }
    }

    pub(super) fn queue_compact(
        self: &Arc<Self>,
        thread: String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>> {
        let control = self.clone();
        Box::pin(async move {
            if control.stop.is_cancelled() {
                return;
            }
            let mut tasks = control.compact_tasks.lock().await;
            if let Some(task) = tasks.get_mut(&thread) {
                task.enqueued = true;
                return;
            }
            let token = control.stop.child_token();
            let batch = Arc::new(Mutex::new(None));
            tasks.insert(
                thread.clone(),
                QueueTask {
                    batch: batch.clone(),
                    enqueued: false,
                },
            );
            drop(tasks);
            tokio::spawn(async move {
                let aborted = control
                    .clone()
                    .run_compact_queue(&thread, token, &batch)
                    .await;
                let enqueued = control
                    .compact_tasks
                    .lock()
                    .await
                    .remove(&thread)
                    .is_some_and(|task| task.enqueued);
                control.changed(&thread);
                if !control.stop.is_cancelled() {
                    if aborted {
                        if enqueued {
                            control.queue_compact(thread).await;
                        }
                        return;
                    }
                    let key = CompactionKeys::new(&thread).pending();
                    if matches!(
                        control
                            .store
                            .database
                            .call(move |db| {
                                Ok(db.query_row(
                                    "SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)",
                                    [key],
                                    |r| r.get::<_, bool>(0),
                                )?)
                            })
                            .await,
                        Ok(true)
                    ) {
                        control.queue_compact(thread).await;
                    }
                }
            });
        })
    }

    // True for an aborted take, which must not use the normal drain handoff.
    async fn run_compact_queue(
        self: Arc<Self>,
        thread: &str,
        token: CancellationToken,
        slot: &Mutex<Option<RunningBatch>>,
    ) -> bool {
        let boundary = self.boundary(thread).await;
        loop {
            if let Some(task) = self.compact_tasks.lock().await.get_mut(thread) {
                task.enqueued = false;
            }
            let batch_token = token.child_token();
            let next = {
                // Stop may capture the persisted IDs as soon as take commits.
                // It cannot compare them until this guard publishes the token.
                let mut running = slot.lock().await;
                let target = thread.to_owned();
                let next = self
                    .store
                    .database
                    .call(move |db| {
                        let tx = db.transaction()?;
                        let batch = take_batch(&tx, &target)?;
                        tx.commit()?;
                        Ok(batch)
                    })
                    .await;
                *running = next
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|batch| RunningBatch {
                        operations: batch.operations.clone(),
                        token: batch_token.clone(),
                    });
                next
            };
            let CompactBatch {
                operations,
                edit: args,
            } = match next {
                Ok(Some(next)) => next,
                Ok(None) => break,
                Err(error) if error.is_operation_scoped() => {
                    self.diagnostics.record_storage_error(
                        crate::diagnostics::DiagnosticEvent::CompactionTakeFailed,
                        error.sqlite_primary_code(),
                    );
                    return true;
                }
                Err(error) => {
                    self.fail_storage(error.sqlite_primary_code()).await;
                    break;
                }
            };
            self.changed(thread);
            let guard = tokio::select! {biased; _=batch_token.cancelled()=>None, guard=boundary.lock()=>Some(guard)};
            let mut guard =
                guard.map(|guard| crate::compaction::boundary::Boundary::new(&boundary, guard));
            let result = if guard.is_none() {
                Err(queued_stop_error())
            } else if let Err(error) = self.gc.require_capacity().await {
                Err(error)
            } else {
                let work = self.perform_compact(thread, args.as_ref(), batch_token, guard.as_mut());
                #[cfg(test)]
                let work = {
                    let mut observers = self.summary_observers.rate_wait.lock().unwrap();
                    let senders = operations
                        .iter()
                        .filter_map(|operation| observers.remove(operation))
                        .collect();
                    crate::model::request_path::RATE_WAIT_PENDING
                        .scope(std::cell::RefCell::new(senders), work)
                };
                work.await
            };
            let save_failed = result
                .as_ref()
                .err()
                .is_some_and(ApiError::is_storage_failure);
            let sqlite_code = result
                .as_ref()
                .err()
                .and_then(|error| error.sqlite_primary_code());
            let outcome = match &result {
                Ok(value) => json!({"result":value}),
                Err(error) => json!({"error":error}),
            };
            #[cfg(test)]
            let observed = (
                operations.clone(),
                result.as_ref().err().map(crate::compaction::discard::cause),
            );
            let saved_thread = thread.to_owned();
            let saved = self.store.database.call(move |db| {
                let tx = db.transaction()?;
                let downstream=json!({"kind":"compact","state":if result.is_ok(){"completed"}else{"failed"},"outcome":outcome,"ended_at":chrono::Utc::now().to_rfc3339()});
                save_batch_outcome(&tx, &saved_thread, &operations, &downstream)?;
                tx.commit()?;
                Ok(())
            }).await;
            if saved.is_err() || save_failed {
                self.fail_storage(
                    saved
                        .as_ref()
                        .err()
                        .and_then(crate::storage::StorageError::sqlite_primary_code)
                        .or(sqlite_code),
                )
                .await;
                break;
            }
            #[cfg(test)]
            SummaryObservers::publish(&self.summary_observers.settled, &observed.0, observed.1);
            drop(guard);
            self.changed(thread);
        }
        false
    }

    async fn perform_compact(
        &self,
        thread: &str,
        edit: Option<&ContextEditArgs>,
        cancel: CancellationToken,
        boundary: Option<&mut crate::compaction::boundary::Boundary<'_>>,
    ) -> Result<Value, ApiError> {
        if let Some(edit) = edit {
            return encode_result(
                self.compactor
                    .edit_with_boundary(thread, edit, cancel, boundary)
                    .await?,
                ErrorCode::InvalidState,
                "Cannot encode context edit result",
            );
        }
        encode_result(
            argument_free_compact(&self.compactor, thread, cancel, boundary).await?,
            ErrorCode::InvalidState,
            "Cannot encode compact result",
        )
    }
}

/// The argument-free `compact` (spill, then bounded summary with the ordinary
/// protections).
pub(super) async fn argument_free_compact(
    compactor: &crate::compaction::Compactor,
    thread: &str,
    cancel: CancellationToken,
    mut boundary: Option<&mut crate::compaction::boundary::Boundary<'_>>,
) -> Result<crate::compaction::CompactResult, ApiError> {
    // #182: while the tool loop is open, spill waits for a closed-loop
    // boundary; the ordinary summary runs, else the active-Turn summary.
    let open = compactor.tool_loop_open(thread).await?;
    let spill = if open {
        crate::compaction::CompactResult {
            no_target: true,
            ..Default::default()
        }
    } else {
        compactor
            .spill_cancellable(thread, false, cancel.clone())
            .await?
    };
    let mut summary = compactor
        .summarize_guarded(thread, false, cancel.clone(), boundary.as_deref_mut(), None)
        .await?;
    if open && summary.no_target {
        summary = compactor
            .summarize_active_guarded(thread, cancel, boundary, None, None)
            .await?;
    }
    summary.spilled_groups += spill.spilled_groups;
    summary.source_nodes += spill.source_nodes;
    summary.original_node_ids.extend(spill.original_node_ids);
    summary.no_target = summary.no_target && spill.no_target;
    Ok(summary)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn edit() -> ContextEditArgs {
        ContextEditArgs {
            max_chars: None,
            thread_id: Some("thread".into()),
            action: ContextEditAction::Spill,
            from_node_id: Some("first".into()),
            to_node_id: Some("last".into()),
        }
    }
    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE app_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE TABLE operation_receipt(operation_id TEXT PRIMARY KEY,result_ref_json TEXT NOT NULL);").unwrap();
        for (operation, explicit) in [
            ("automatic-a", false),
            ("automatic-b", false),
            ("explicit", true),
            ("automatic-c", false),
        ] {
            let mut saved =
                json!({"result":{"thread_id":"thread","status":"queued","operation_id":operation}});
            if explicit {
                saved["result"]["context_edit"] = json!(edit());
            }
            db.execute(
                "INSERT INTO operation_receipt VALUES(?1,?2)",
                params![operation, saved.to_string()],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO app_meta VALUES(?1,?2)",
            params![
                CompactionKeys::new("thread").pending(),
                json!(["automatic-a", "automatic-b", "explicit", "automatic-c"]).to_string()
            ],
        )
        .unwrap();
        db
    }
    fn saved_outcome(db: &Connection, operation: &str) -> String {
        db.query_row(
            "SELECT value FROM app_meta WHERE key=?1",
            [CompactionKeys::result(operation)],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn automatic_prefix_coalesces_once_without_crossing_an_explicit_edit() {
        let mut db = fixture();
        let original = db
            .prepare("SELECT result_ref_json FROM operation_receipt ORDER BY operation_id")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut batches = Vec::new();
        for ordinal in 0..3 {
            let tx = db.transaction().unwrap();
            let batch = take_batch(&tx, "thread").unwrap().unwrap();
            let inflight: String = tx
                .query_row(
                    "SELECT value FROM app_meta WHERE key=?1",
                    [CompactionKeys::new("thread").inflight()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Vec<String>>(&inflight).unwrap(),
                batch.operations
            );
            if ordinal == 1 {
                assert_eq!(batch.edit, Some(edit()));
            } else {
                assert!(batch.edit.is_none());
            }
            // Production invokes perform_compact once per returned batch and
            // persists this one immutable outcome to all its operation IDs.
            save_batch_outcome(&tx,"thread",&batch.operations,&json!({"kind":"compact","state":"completed","outcome":{"result":{"ordinal":ordinal}},"ended_at":"same-batch-time"})).unwrap();
            batches.push(batch.operations);
            tx.commit().unwrap();
        }
        assert_eq!(
            batches,
            vec![
                vec!["automatic-a", "automatic-b"],
                vec!["explicit"],
                vec!["automatic-c"]
            ]
        );
        assert_eq!(
            saved_outcome(&db, "automatic-a"),
            saved_outcome(&db, "automatic-b")
        );
        assert_ne!(
            saved_outcome(&db, "automatic-b"),
            saved_outcome(&db, "automatic-c")
        );
        assert_ne!(
            saved_outcome(&db, "automatic-b"),
            saved_outcome(&db, "explicit")
        );
        let tx = db.transaction().unwrap();
        assert!(take_batch(&tx, "thread").unwrap().is_none());
        tx.commit().unwrap();
        let after = db
            .prepare("SELECT result_ref_json FROM operation_receipt ORDER BY operation_id")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            after, original,
            "coalescing changes neither original acceptance nor explicit args"
        );
    }

    #[test]
    fn malformed_following_receipt_rolls_back_the_entire_automatic_batch_selection() {
        let mut db = fixture();
        db.execute(
            "UPDATE operation_receipt SET result_ref_json=?1 WHERE operation_id='automatic-b'",
            [json!({"result":{"context_edit":{"action":"unsupported"}}}).to_string()],
        )
        .unwrap();
        {
            let tx = db.transaction().unwrap();
            assert!(take_batch(&tx, "thread").is_err());
        }
        let pending: String = db
            .query_row(
                "SELECT value FROM app_meta WHERE key=?1",
                [CompactionKeys::new("thread").pending()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<String>>(&pending).unwrap(),
            ["automatic-a", "automatic-b", "explicit", "automatic-c"]
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                crate::storage::key_range("compact.inflight"),
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn cancelled_worker_drains_automatic_batches_and_individual_edits_without_model_calls() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        owner.db.call(|db| { db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread','/','/AGENTS.md','not-configured','not-configured','now')",[])?; Ok(()) }).await.unwrap();
        let mut operations = Vec::new();
        for explicit in [false, false, true, false] {
            let operation = format!(
                "{}:{}",
                owner.operation_epoch.current(),
                uuid::Uuid::new_v4()
            );
            let command = if explicit {
                Command::ContextEdit(edit())
            } else {
                Command::Compact(ThreadTarget {
                    thread_id: Some("thread".into()),
                })
            };
            control
                .store
                .execute(Request::new(&operation, command), None)
                .await
                .unwrap();
            operations.push(operation);
        }
        let cancel = CancellationToken::new();
        cancel.cancel();
        control
            .clone()
            .run_compact_queue("thread", cancel, &Mutex::new(None))
            .await;
        owner
            .db
            .call(move |db| {
                let outcomes = operations
                    .iter()
                    .map(|id| saved_outcome(db, id))
                    .collect::<Vec<_>>();
                assert_eq!(outcomes[0], outcomes[1]);
                for saved in outcomes {
                    let saved: Value = serde_json::from_str(&saved).unwrap();
                    assert_eq!(saved["state"], "failed");
                    assert!(
                        saved["outcome"]["error"]["message"]
                            .as_str()
                            .unwrap()
                            .contains("cancelled by stop")
                    );
                }
                for stem in ["compact.pending", "compact.inflight"] {
                    assert_eq!(
                        db.query_row(
                            "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                            crate::storage::key_range(stem),
                            |row| row.get::<_, i64>(0)
                        )?,
                        0
                    );
                }
                assert_eq!(
                    db.query_row("SELECT count(*) FROM model_attempt", [], |row| row
                        .get::<_, i64>(0))?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
