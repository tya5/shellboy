//! Runtime operation deduplication, durable intent, and shell reply ownership.
use super::*;
use shellboy_protocol::event_reply::EventChange;
use shellboy_protocol::event_reply::EventsWaitResult;
use shellboy_protocol::event_reply::EventsWaitStatus;

pub(super) fn encode_result<T: serde::Serialize>(
    result: T,
    code: ErrorCode,
    message: &'static str,
) -> Result<Value, ApiError> {
    serde_json::to_value(result).map_err(|_| ApiError::new(code, message))
}

#[derive(Clone, Copy)]
pub(super) enum ShellStopIntent {
    Explicit,
    OwnerShutdown,
    ScheduleTimeout,
    ScheduleDeletion,
    ThreadDeletion,
}

pub(super) fn record_shell_stop(
    tx: &rusqlite::Transaction<'_>,
    execution: &str,
    intent: ShellStopIntent,
) -> rusqlite::Result<bool> {
    let reason = match intent {
        ShellStopIntent::OwnerShutdown => "owner_shutdown",
        ShellStopIntent::Explicit => "explicit_stop",
        ShellStopIntent::ScheduleTimeout => "schedule_timeout",
        ShellStopIntent::ScheduleDeletion => "schedule_deleted",
        ShellStopIntent::ThreadDeletion => "thread_deleted",
    };
    let saved = tx.execute("UPDATE shell_execution SET state='stopping',end_reason=?2 WHERE id=?1 AND state IN ('starting','running')",rusqlite::params![execution,reason])?;
    if saved != 0 && matches!(intent, ShellStopIntent::Explicit) {
        let definition: Option<String> = tx.query_row(
            "SELECT schedule_id FROM shell_execution WHERE id=?1",
            [execution],
            |r| r.get(0),
        )?;
        if let Some(id) = definition {
            super::schedule::disable_services(tx, &id, false)?;
        }
    }
    Ok(saved != 0
        || tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM shell_execution WHERE id=?1 AND state='stopping')",
            [execution],
            |r| r.get::<_, bool>(0),
        )?)
}

type RuntimeObserver = tokio::sync::watch::Receiver<Option<Result<Value, ApiError>>>;
fn model_list_error(error: crate::model::ModelError) -> ApiError {
    let code = match error.kind.as_str() {
        "config_invalid" => ErrorCode::ConfigInvalid,
        "input_limit" => ErrorCode::InputLimit,
        "cancelled" => ErrorCode::InvalidState,
        _ => ErrorCode::IoFailed,
    };
    let message = match error.status {
        Some(status) => format!("HTTP {status}: {error}"),
        None => error.to_string(),
    };
    let mut details = json!({"failure_kind":error.kind,"http_status":error.status});
    let mut reported = ApiError::new(code, message);
    if let Some(cause) = error.transport_cause {
        details["transport_cause"] = json!(cause);
        reported = reported.hint(cause.next_action());
    }
    reported.details(details)
}
pub(super) struct Settlement(Vec<String>);
#[derive(Clone)]
pub(super) struct RuntimeOperation {
    pub(super) fingerprint: Value,
    pub(super) deferred_shell_stop: Option<String>,
    pub(super) receive: RuntimeObserver,
    pub(super) observation_cancel: ObservationCancel,
}

#[derive(Clone)]
pub(super) enum ObservationCancel {
    Unsupported,
    Active(CancellationToken),
    Ended,
}

// Reserve the encoded width of each mandatory numeric summary before walking
// the filesystem. No group gets a private quota or retains omitted details.
fn fit_storage_status(
    mut status: Value,
    operation_id: &str,
    frame_bytes: usize,
    observe: impl FnOnce(&mut dyn FnMut(&str, crate::storage::scratch::Detail)),
) -> Result<Value, ApiError> {
    use crate::storage::scratch::{Detail, GROUPS};
    let mut scratch = serde_json::Map::new();
    for (_, group) in GROUPS {
        scratch.insert(group.to_owned(), json!({"bytes":u64::MAX,"items":[],"failures":[],"omitted_items":u64::MAX,"omitted_failures":u64::MAX}));
    }
    status["scratch"] = Value::Object(scratch);
    let base = serde_json::to_vec(&crate::protocol::Response::success(operation_id, &status))
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Cannot encode storage status"))?
        .len();
    let Some(mut budget) = frame_bytes.checked_sub(base) else {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "Base storage status exceeds the frame limit",
        ));
    };
    for (_, group) in GROUPS {
        let summary = &mut status["scratch"][group];
        for field in ["bytes", "omitted_items", "omitted_failures"] {
            summary[field] = json!(0);
        }
    }
    observe(&mut |group, detail| {
        let summary = &mut status["scratch"][group];
        let (field, omitted, entry) = match detail {
            Detail::Item { path, bytes } => {
                let total = summary["bytes"]
                    .as_u64()
                    .unwrap()
                    .saturating_add(bytes.unwrap_or_default());
                summary["bytes"] = json!(total);
                ("items", "omitted_items", json!({"path":path,"bytes":bytes}))
            }
            Detail::Failure(entry) => ("failures", "omitted_failures", entry),
        };
        let output = summary[field].as_array_mut().expect("scratch detail array");
        let bytes = entry.to_string().len() + usize::from(!output.is_empty());
        if bytes <= budget {
            budget -= bytes;
            output.push(entry);
        } else {
            summary[omitted] = json!(summary[omitted].as_u64().unwrap().saturating_add(1));
        }
    });
    Ok(status)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[test]
fn storage_status_shares_the_exact_envelope_budget_and_keeps_totals() {
    use crate::storage::scratch::Detail;
    let operation_id = "quoted\"id";
    let cap = 1024;
    let status = fit_storage_status(json!({"available":31}), operation_id, cap, |emit| {
        emit(
            "staging",
            Detail::Item {
                path: json!("x".repeat(cap)),
                bytes: Some(48),
            },
        );
        emit(
            "staging",
            Detail::Item {
                path: json!("escaped\t\"path"),
                bytes: Some(2),
            },
        );
        emit(
            "staging",
            Detail::Failure(json!({"path":"unknown", "reason":"y".repeat(cap)})),
        );
    })
    .unwrap();
    let response = crate::protocol::Response::success(operation_id, &status);
    assert!(crate::protocol::encode_frame(&response).unwrap().len() <= cap);
    assert_eq!(status["available"], 31);
    let staging = &status["scratch"]["staging"];
    assert_eq!(staging["bytes"], 50);
    let items = staging["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["path"], "escaped\t\"path");
    assert_eq!(items[0]["bytes"], 2);
    assert!(staging["failures"].as_array().unwrap().is_empty());
    assert_eq!(staging["omitted_items"], 1);
    assert_eq!(staging["omitted_failures"], 1);
}

#[cfg(all(test, unix))]
tokio::task_local! {
    pub(super) static REAPPLY_OWNER_PENDING: std::rc::Rc<std::cell::Cell<bool>>;
}

/// Admission closes as soon as an unresolved stage fails; the receipt attempt
/// still runs, and publishing the reply never reclassifies that result.
enum RuntimeStorageDisposition {
    Open,
    Fatal,
}

impl RuntimeStorageDisposition {
    async fn apply<T>(
        &mut self,
        control: &Control,
        result: Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if matches!(self, Self::Open)
            && let Err(error) = &result
            && error.requires_storage_stop()
        {
            *self = Self::Fatal;
            control.fail_storage(error.sqlite_primary_code()).await;
        }
        result
    }
}

impl Control {
    pub(super) async fn runtime_observation(
        self: &Arc<Self>,
        request: Request,
        caller: Option<Origin>,
        disconnected: CancellationToken,
    ) -> Result<Value, ApiError> {
        debug_assert!(!request.command.requires_receipt());
        if let Command::ThreadSize(args) = &request.command {
            let id = request.operation_id;
            let cancel = self.stop.child_token();
            let (_keep_open, receive) = tokio::sync::watch::channel(None);
            {
                use std::collections::hash_map::Entry;
                match self.runtime_operations.lock().await.entry(id.clone()) {
                    Entry::Occupied(_) => {
                        return Err(ApiError::new(
                            ErrorCode::OperationConflict,
                            "Operation ID is already in use with different arguments",
                        ));
                    }
                    Entry::Vacant(entry) => {
                        // Register for public cancellation without reserving a durable receipt.
                        entry.insert(RuntimeOperation {
                            fingerprint: json!({"command":request.command,"caller":caller}),
                            deferred_shell_stop: None,
                            receive,
                            observation_cancel: ObservationCancel::Active(cancel.clone()),
                        });
                    }
                }
            }
            let result = super::thread_size::measure(
                &self.store.database,
                args.thread_id.clone(),
                disconnected,
                cancel,
            )
            .await;
            self.runtime_operations.lock().await.remove(&id);
            self.changed.notify_waiters();
            return encode_result(
                result?,
                ErrorCode::InvalidState,
                "Cannot encode Thread storage measurement",
            );
        }
        use crate::protocol::ObservationCancellation;
        match request.command.observation_cancellation() {
            ObservationCancellation::FileReader => {
                return super::file_transfer::read_in_child(self, request, &disconnected).await;
            }
            ObservationCancellation::Finish => {
                return self
                    .runtime_action(request, caller, disconnected, None)
                    .await;
            }
            ObservationCancellation::Drop => {}
        }
        let cancelled = disconnected.clone();
        // The outer admitted request owns this bounded observation. Existing
        // readers retain their pin/file-worker cleanup when the future drops.
        tokio::select! { biased;
            _ = self.stop.cancelled() => Err(ApiError::new(ErrorCode::InvalidState,
                "Owner stopped this observation; no operation receipt was created")
                .hint("Repeat the observation after the owner is available; a semantic search may incur another query embedding charge")),
            _ = cancelled.cancelled() => Err(ApiError::new(ErrorCode::InvalidState,
                "Observation caller disconnected; no operation receipt was created")
                .hint("Repeat the observation for fresh state; a semantic search may incur another query embedding charge")),
            result = self.runtime_action(request, caller, disconnected, None) => result,
        }
    }

    pub(super) async fn runtime_request(
        self: &Arc<Self>,
        request: Request,
        caller: Option<Origin>,
        disconnected: CancellationToken,
        wait_admission: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<Value, ApiError> {
        let deferred_shell_stop = match (&request.command, caller.as_ref()) {
            (Command::ShellStop(args), Some(origin))
                if origin.execution_id == args.execution_id =>
            {
                Some(args.execution_id.clone())
            }
            _ => None,
        };
        let observation = matches!(request.command, Command::Wait(_))
            .then(|| wait::Lifetime::new(disconnected.clone(), None, wait_admission));
        let disconnected_wait =
            || ApiError::new(ErrorCode::InvalidState, "Wait caller disconnected");
        let fingerprint = json!({"command":request.command,"caller":caller});
        let mut operations = if let Some(observation) = &observation {
            tokio::select! {
                biased;
                _ = observation.cancelled() => return Err(disconnected_wait()),
                operations = self.runtime_operations.lock() => operations,
            }
        } else {
            self.runtime_operations.lock().await
        };
        let (mut receive, join) = if let Some(operation) = operations.get(&request.operation_id) {
            if operation.fingerprint != fingerprint {
                return Err(ApiError::new(
                    ErrorCode::OperationConflict,
                    "Operation ID is already in use with different arguments",
                ));
            }
            (operation.receive.clone(), observation)
        } else {
            let (send, receive) = tokio::sync::watch::channel(None);
            let cancel_observation = observation.as_ref().map(|_| CancellationToken::new());
            operations.insert(
                request.operation_id.clone(),
                RuntimeOperation {
                    fingerprint,
                    deferred_shell_stop: None,
                    receive: receive.clone(),
                    observation_cancel: cancel_observation
                        .clone()
                        .map_or(ObservationCancel::Unsupported, ObservationCancel::Active),
                },
            );
            let control = self.clone();
            // The owned worker reserves durable intent after releasing admission.
            // Concurrent observers share its result; none can start it twice.
            tokio::spawn(async move {
                let operation_id = request.operation_id.clone();
                let mut owns_stop = false;
                let mut settlement = None;
                let mut observation = observation
                    .zip(cancel_observation)
                    .map(|(lifetime, cancel)| lifetime.with_explicit(cancel));
                let reservation = control
                    .store
                    .reserve_runtime(request.clone(), caller.clone());
                tokio::pin!(reservation);
                let reservation = if let Some(observation) = &mut observation {
                    tokio::select! {
                        biased;
                        _ = observation.cancelled() => {
                            observation.finish();
                            reservation.await
                        }
                        result = &mut reservation => result,
                    }
                } else {
                    reservation.await
                };
                let mut storage = RuntimeStorageDisposition::Open;
                let result = match reservation {
                    Ok(db::RuntimeReservation::Saved(result)) => result,
                    Ok(db::RuntimeReservation::Pending) => Err(ApiError::new(
                        ErrorCode::InvalidState,
                        "This operation was accepted but its result is uncertain; inspect its receipt without replaying it",
                    )),
                    Err(error) => storage.apply(&control, Err(error)).await,
                    Ok(db::RuntimeReservation::New(_)) => {
                        // The pending receipt is durable before external work.
                        let target = control.settlement(&request.command, caller.as_ref()).await;
                        control.announce(&target);
                        settlement = Some(target);
                        // Saved results never create a new reply-grace effect.
                        // Publish ownership before the action can save stopping.
                        if let Some(execution) = &deferred_shell_stop {
                            if let Some(operation) = control
                                .runtime_operations
                                .lock()
                                .await
                                .get_mut(&operation_id)
                            {
                                operation.deferred_shell_stop = Some(execution.clone());
                            }
                            owns_stop = true;
                        }
                        if matches!(
                            request.command,
                            Command::ThreadDelete(_)
                                | Command::ThreadDeleteSet(_)
                                | Command::ScheduleRemove(_)
                                | Command::ServiceRemove(_)
                                | Command::ServiceStop(_)
                        ) {
                            storage
                                .apply(&control, super::schedule::delete(&control, request).await)
                                .await
                        } else {
                            let cancellable = request.command.runtime_cancellable();
                            let observes = observation.is_some();
                            let action = control.runtime_action(
                                request,
                                caller,
                                disconnected,
                                observation.as_mut(),
                            );
                            let result = if cancellable {
                                tokio::select! {biased;_=control.stop.cancelled()=>Err(ApiError::new(ErrorCode::InvalidState,"Owner stopped this operation; inspect saved jobs and retry explicitly")),result=action=>result}
                            } else {
                                action.await
                            };
                            if observes
                                && let Some(operation) = control
                                    .runtime_operations
                                    .lock()
                                    .await
                                    .get_mut(&operation_id)
                            {
                                operation.observation_cancel = ObservationCancel::Ended;
                            }
                            let result = if observes {
                                result.map_err(ApiError::scope_storage_operation)
                            } else {
                                result
                            };
                            let result = storage.apply(&control, result).await;
                            // Pure read results can exceed the frame; store an explicit
                            // bound error rather than an untransportable success. Runtime
                            // mutation builders have certified bounded acknowledgments.
                            let result = match receipt::encode(&operation_id, &result) {
                                Ok(_) => result,
                                Err(error) => Err(error),
                            };
                            match control
                                .store
                                .finalize_runtime(operation_id.clone(), result.clone())
                                .await
                            {
                                Ok(()) => result,
                                Err(error) => storage.apply(&control, Err(error)).await,
                            }
                        }
                    }
                };
                let stop_self = owns_stop && result.is_ok();
                let _ = send.send(Some(result));
                if stop_self {
                    control.reply_grace().await;
                }
                // A starting execution can register concurrently. Removing its
                // grace owner and looking up the handle share this lock order
                // with the starter's deferred-stop check, so neither misses it.
                let mut operations = control.runtime_operations.lock().await;
                operations.remove(&operation_id);
                if stop_self && let Some(execution) = deferred_shell_stop {
                    control.live.stop_shell(&execution).await;
                }
                drop(operations);
                match &settlement {
                    Some(target) => control.announce(target),
                    None => control.changed.notify_waiters(),
                }
            });
            (receive, None)
        };
        drop(operations);
        loop {
            let result = { receive.borrow().clone() };
            if let Some(result) = result {
                return result;
            }
            let changed = if let Some(join) = &join {
                // A duplicate owns only its socket's admission, not the Wait.
                tokio::select! {
                    biased;
                    result = receive.changed() => result,
                    _ = join.cancelled() => return Err(disconnected_wait()),
                }
            } else {
                receive.changed().await
            };
            changed.map_err(|_| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Runtime operation result is uncertain; inspect its saved intent",
                )
            })?;
        }
    }

    /// Where a runtime receipt's reservation and settlement are announced: the
    /// Thread its saved target belongs to. State marks come from their owners.
    async fn settlement(&self, command: &Command, caller: Option<&Origin>) -> Settlement {
        let lookup = |sql: String, id: String| async move {
            use rusqlite::OptionalExtension;
            self.store
                .database
                .call(move |db| {
                    Ok(db
                        .query_row(&sql, [id], |row| row.get::<_, Option<String>>(0))
                        .optional()?
                        .flatten())
                })
                .await
                .map_err(storage_error)
        };
        let shell = |id: &str| {
            lookup(
                format!(
                    "SELECT {} {} WHERE s.id=?1",
                    output::SHELL_THREAD_ID,
                    output::SHELL_THREAD_JOIN
                ),
                id.to_owned(),
            )
        };
        let schedule = |id: &str| {
            lookup(
                "SELECT thread_id FROM schedule WHERE id=?1".into(),
                id.to_owned(),
            )
        };
        let thread = match command {
            // Deletion and foreground release publish their own committed changes.
            // Receipt reservation and settlement only wake receipt observers.
            Command::ThreadDelete(_)
            | Command::ThreadDeleteSet(_)
            | Command::ShellBackground(_) => {
                return Settlement(Vec::new());
            }
            Command::ShellWrite(args) => shell(&args.execution_id).await,
            Command::ShellEof(args) | Command::ShellStop(args) => shell(&args.execution_id).await,
            Command::TurnInterrupt(args) => {
                lookup(
                    "SELECT thread_id FROM turn WHERE id=?1".into(),
                    args.turn_id.clone(),
                )
                .await
            }
            Command::ScheduleRemove(args) => schedule(&args.schedule_id).await,
            Command::ServiceStop(args) | Command::ServiceRemove(args) => {
                schedule(&args.service_id).await
            }
            // A wait belongs to its caller; other runtime receipts name no Thread.
            _ => Ok(caller.map(|origin| origin.thread_id.clone())),
        };
        match thread {
            Ok(thread) => Settlement(thread.into_iter().collect()),
            Err(error) => {
                if error.requires_storage_stop() && !error.is_scopable_sqlite() {
                    self.fail_storage(error.sqlite_primary_code()).await;
                }
                Settlement(Vec::new())
            }
        }
    }
    fn announce(&self, settlement: &Settlement) {
        if settlement.0.is_empty() {
            self.changed.notify_waiters();
        }
        for thread in &settlement.0 {
            self.changed(thread);
        }
    }

    async fn cancel_operation(&self, operation_id: String) -> Result<Value, ApiError> {
        let refusal = |reason, message| {
            ApiError::new(ErrorCode::InvalidState, message)
                .details(json!({"reason":reason,"target_operation_id":operation_id}))
        };
        if let Some(operation) = self.runtime_operations.lock().await.get(&operation_id) {
            if let ObservationCancel::Active(cancel) = &operation.observation_cancel {
                cancel.cancel();
                return encode_result(
                    crate::protocol::OperationCancelResult {
                        operation_id,
                        cancel_requested: true,
                    },
                    ErrorCode::InvalidState,
                    "Cannot encode operation cancellation",
                );
            }
            if operation.receive.borrow().is_some()
                || matches!(operation.observation_cancel, ObservationCancel::Ended)
            {
                return Err(refusal(
                    "already_settled",
                    "The observation has already ended",
                ));
            }
            return Err(refusal(
                "not_cancellable",
                "The operation is not a cancellable observation",
            ));
        }
        let id = operation_id.clone();
        let state = self
            .store
            .database
            .call(move |db| {
                use rusqlite::OptionalExtension;
                db.query_row(
                    "SELECT state FROM operation_receipt WHERE operation_id=?1",
                    [&id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(Into::into)
            })
            .await
            .map_err(storage_error)?;
        match state.as_deref() {
            Some("pending") => Err(refusal(
                "not_cancellable",
                "The operation is not a cancellable observation",
            )),
            Some(_) => Err(refusal(
                "already_settled",
                "The operation has already settled",
            )),
            None => Err(refusal(
                "unknown_operation",
                "No operation with that ID is known",
            )),
        }
    }

    async fn runtime_action(
        self: &Arc<Self>,
        request: Request,
        caller: Option<Origin>,
        disconnected: CancellationToken,
        observation: Option<&mut wait::Lifetime>,
    ) -> Result<Value, ApiError> {
        if let Command::OperationCancel(args) = request.command {
            return self.cancel_operation(args.operation_id).await;
        }
        if matches!(&request.command, Command::Status(a) if a.memory) {
            return self.memory_snapshot(disconnected).await;
        }
        if self.stop.is_cancelled() && !request.command.runtime_allowed_while_stopping() {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Owner is shutting down",
            ));
        }
        if matches!(
            &request.command,
            Command::IndexPreview(_)
                | Command::IndexBackfill(_)
                | Command::IndexRebuild(_)
                | Command::IndexRetry(_)
                | Command::IndexShrink(_)
                | Command::IndexRemove(_)
        ) {
            self.index.wait_ready(&self.stop).await?;
        }
        let reader = output::ShellOutputReader::new(
            self.store.database.clone(),
            self.store.instance_id.clone(),
        );
        let is_eof = matches!(&request.command, Command::ShellEof(_));
        // No authority check (#256): any caller may write to, EOF or stop any shell,
        // but an unknown execution is still an operation error.
        let mutation_execution = match &request.command {
            Command::ShellWrite(args) => Some(args.execution_id.clone()),
            Command::ShellEof(args) | Command::ShellStop(args) => Some(args.execution_id.clone()),
            _ => None,
        };
        if let Some(execution) = mutation_execution {
            let exists = self
                .store
                .database
                .call(move |db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM shell_execution WHERE id=?1)",
                        [execution],
                        |row| row.get::<_, bool>(0),
                    )?)
                })
                .await
                .map_err(storage_error)?;
            if !exists {
                return Err(ApiError::new(
                    ErrorCode::TargetUnavailable,
                    "Shell execution does not exist",
                ));
            }
        }
        match request.command {
            Command::ShellBackground(args) => {
                use rusqlite::OptionalExtension;
                let execution = args.execution_id;
                let id = execution.clone();
                let row = self.store.database.call(move |db| {
                    Ok(db.query_row("SELECT r.thread_id,r.id,s.state,r.state,u.state FROM shell_execution s LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN turn u ON u.id=s.turn_id WHERE s.id=?1", [id], |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?, row.get::<_, Option<String>>(4)?))).optional()?)
                }).await.map_err(storage_error)?;
                let Some((thread, run, state, run_state, turn_state)) = row else {
                    return Err(ApiError::new(
                        ErrorCode::TargetUnavailable,
                        "Execution was not found",
                    )
                    .details(json!({"reason":"execution_not_found","execution_id":execution})));
                };
                match (
                    thread,
                    run,
                    state.as_str(),
                    run_state.as_deref(),
                    turn_state.as_deref(),
                ) {
                    (
                        Some(thread),
                        Some(run),
                        "running",
                        Some("live"),
                        Some("running" | "waiting"),
                    ) => self.background(&thread, Some((&run, &execution))).await,
                    _ => Err(super::background_refusal("not_running_foreground")),
                }
            }
            Command::TurnInterrupt(args) => self.interrupt_turn(args.turn_id).await,
            Command::ModelList(args) => self.runtime_models(args, caller, disconnected).await,
            Command::ServiceEndpoint(args) => encode_result(
                super::service_endpoint::read(self, args).await?,
                ErrorCode::IoFailed,
                "Cannot encode service endpoint",
            ),
            Command::StorageStatus(_) => {
                let mut status = encode_result(
                    self.gc.details().await?,
                    ErrorCode::InvalidState,
                    "Cannot encode storage usage",
                )?;
                let config = self
                    .store
                    .config
                    .source
                    .as_ref()
                    .map(|source| source.path.clone());
                let data = self
                    .store
                    .database
                    .path()
                    .parent()
                    .expect("database has a parent")
                    .to_path_buf();
                let cwd = self.store.startup_cwd.clone();
                let operation_id = request.operation_id;
                crate::blocking_projection::work(move || {
                    status["endpoint_temps"] = crate::storage::endpoint_temps::summary(&data);
                    fit_storage_status(
                        status,
                        &operation_id,
                        crate::protocol::MAX_FRAME_BYTES,
                        |observe| {
                            crate::storage::scratch::inventory(
                                &data,
                                config.as_deref(),
                                &cwd,
                                observe,
                            );
                        },
                    )
                })
                .await?
            }
            Command::StorageCollect(args) => encode_result(
                self.gc
                    .collect(
                        args.category.unwrap_or(StorageCategory::All),
                        chrono::Utc::now(),
                    )
                    .await?,
                ErrorCode::InvalidState,
                "Cannot encode collection result",
            ),
            Command::ConfigGet(_) => self.config_get(disconnected).await,
            Command::LayerAdd(args) => {
                self.layer_command(super::layers::Action::Add, args, caller.as_ref())
                    .await
            }
            Command::LayerList(args) => self.layer_list(args).await,
            Command::LayerRead(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Instruction layer bodies require external owner access",
                    ));
                }
                self.layer_read(args, &request.operation_id).await
            }
            Command::LayerGet(args) => {
                self.layer_command(super::layers::Action::Get, args, caller.as_ref())
                    .await
            }
            Command::LayerUpdate(args) => {
                self.layer_command(super::layers::Action::Update, args, caller.as_ref())
                    .await
            }
            Command::LayerRemove(args) => {
                self.layer_command(super::layers::Action::Remove, args, caller.as_ref())
                    .await
            }
            Command::ConfigSet(args) => {
                self.config_write(args.expected_hash, Some(args.changes), caller.as_ref())
                    .await
            }
            Command::ConfigAdopt(args) => {
                self.config_write(Some(args.expected_hash), None, caller.as_ref())
                    .await
            }
            Command::DocsSourceList(_) => {
                self.docs_source(crate::docs::SourceCommand::List, disconnected)
                    .await
            }
            Command::DocsSourceGet(args) => {
                self.docs_source(
                    crate::docs::SourceCommand::Get { name: args.name },
                    disconnected,
                )
                .await
            }
            Command::DocsSourceAdd(args) => {
                self.docs_source(
                    crate::docs::SourceCommand::Add {
                        name: args.name,
                        path: args.path.into(),
                    },
                    CancellationToken::new(),
                )
                .await
            }
            Command::DocsSourceUpdate(args) => {
                self.docs_source(
                    crate::docs::SourceCommand::Update {
                        name: args.name,
                        path: args.path.into(),
                    },
                    CancellationToken::new(),
                )
                .await
            }
            Command::DocsSourceRemove(args) => {
                self.docs_source(
                    crate::docs::SourceCommand::Remove {
                        name: args.name,
                        expected_path: args.expected_path,
                    },
                    CancellationToken::new(),
                )
                .await
            }
            Command::CredentialsSet(args) => self.credentials_set(args, caller.as_ref()).await,
            Command::CredentialsClear(args) => self.credentials_clear(args, caller.as_ref()).await,
            Command::ConnectionTest(args) => {
                let stage = if args.try_reply {
                    shellboy_protocol::agent::CheckStage::Reply
                } else {
                    shellboy_protocol::agent::CheckStage::Handshake
                };
                // Only the fingerprint is stored, never candidate or caller secrets.
                let identity = json!({"kind":"agent_check","args":args,"caller":caller.as_ref().map(Origin::identity)});
                if let Some(saved) = self
                    .replay_agent_check(&request.operation_id, &identity)
                    .await?
                {
                    return Ok(saved);
                }
                use super::credential_ops::GuardedCheck;
                let selected = if args.expected_hash.is_some() {
                    Some(self.select_guarded_check(args.clone()).await?)
                } else {
                    None
                };
                let (agent, prepared) = match selected {
                    Some(GuardedCheck::Agent(generation)) => (Some(generation), None),
                    Some(GuardedCheck::Http(test)) => (None, Some(test)),
                    None => (
                        args.connection
                            .as_deref()
                            .and_then(|name| self.store.clients.snapshot().agent(name).cloned()),
                        None,
                    ),
                };
                if let Some(connection) = args.connection.as_deref()
                    && let Some(generation) = agent
                {
                    if args.post_model.is_some() || caller.is_some() {
                        return Err(ApiError::new(
                            ErrorCode::InvalidArgument,
                            "Agent connection check requires a native caller and no model POST",
                        ));
                    }
                    self.check_agent_connection(
                        connection,
                        generation,
                        request.operation_id,
                        stage,
                        identity,
                    )
                    .await
                } else if args.try_reply {
                    Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "try_reply requires a saved agent connection",
                    ))
                } else {
                    self.connection_test(args, disconnected, prepared).await
                }
            }
            Command::AgentTurnWait(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.wait_agent_handler(
                    args.handler,
                    request.operation_id,
                    args.attempt_id.as_deref(),
                    args.input,
                )
                .await
            }
            Command::AgentTurnAppend(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.update_agent_turn(
                    args.handler,
                    &args.attempt_id,
                    driver::delegated::TurnCall::Append(args.update),
                )
                .await
            }
            Command::AgentTurnFinish(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.update_agent_turn(
                    args.handler,
                    &args.attempt_id,
                    driver::delegated::TurnCall::Finish(
                        request.operation_id,
                        args.outcome,
                        args.usage,
                        args.failure_reason,
                        args.reported_selection,
                        args.context,
                        args.background_pending,
                    ),
                )
                .await
            }
            Command::AgentTurnStart(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.start_agent_turn(args.handler, request.operation_id)
                    .await
            }
            Command::AgentBackgroundReport(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.report_agent_background(args.handler, args.pending)
                    .await
            }
            Command::AgentProcessIssue(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.issue_agent_process(args).await
            }
            Command::AgentProcessRetire(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.retire_agent_process(args).await
            }
            Command::AgentCheckFinish(args) => {
                if caller.is_some() {
                    return Err(ApiError::new(
                        ErrorCode::InvalidArgument,
                        "Handler IPC requires a handler origin",
                    ));
                }
                self.finish_agent_check(args, request.operation_id).await
            }
            Command::HistorySearch(args) => encode_result(
                self.index.search_report(&args, disconnected).await?,
                ErrorCode::InvalidState,
                "Cannot encode search result",
            ),
            Command::IndexProbe(args) => encode_result(
                self.index.probe(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index probe",
            ),
            Command::IndexShrink(args) => encode_result(
                self.index.shrink(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index conversion",
            ),
            Command::IndexRemove(args) => encode_result(
                self.index.remove_space(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index removal",
            ),
            Command::IndexStatus(args) => encode_result(
                self.index.status(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index status",
            ),
            Command::IndexPreview(args) => encode_result(
                self.index.preview(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index preview",
            ),
            Command::IndexBackfill(args) => encode_result(
                self.index.backfill(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index admission",
            ),
            Command::IndexRebuild(args) => encode_result(
                self.index.rebuild(args).await?,
                ErrorCode::InvalidState,
                "Cannot encode index rebuild admission",
            ),
            Command::IndexRetry(args) => {
                self.index.retry(args).await?;
                Ok(json!({"accepted":true}))
            }
            Command::EventsWait(args) => {
                self.runtime_events_wait(&request.operation_id, args, disconnected)
                    .await
            }
            Command::Wait(args) => {
                self.runtime_wait(
                    request.operation_id,
                    args,
                    caller,
                    disconnected,
                    observation,
                )
                .await
            }
            Command::ShellGet(args) => {
                let mut result = encode_result(
                    reader.get(&args.execution_id).await?,
                    ErrorCode::IoFailed,
                    "Cannot encode shell details",
                )?;
                self.project_shell_waits(std::iter::once(&mut result), disconnected)
                    .await?;
                Ok(result)
            }
            Command::ShellRead(args) => encode_result(
                reader.read(args).await?,
                ErrorCode::IoFailed,
                "Cannot encode shell output",
            ),
            Command::AttachmentReload(args) => {
                let cancel = disconnected.child_token();
                let _cancel_on_drop = cancel.clone().drop_guard();
                // Let the worker take ownership of selection pins even if the caller disconnects.
                let owner = self.clone();
                let prepared = tokio::spawn(async move {
                    owner
                        .attachments
                        .prepare(&args.thread_id, cancel, true)
                        .await
                })
                .await
                .map_err(|_| {
                    ApiError::new(ErrorCode::InvalidState, "Attachment reload worker failed")
                })??;
                encode_result(
                    crate::protocol::AttachmentReloadResult {
                        thread_id: prepared.thread_id,
                        selection_revision: prepared.selection_revision,
                        attachments: prepared.manifest,
                        notices: prepared.notices,
                        would_exclude: prepared.excluded_ids,
                        sent: false,
                    },
                    ErrorCode::IoFailed,
                    "Cannot encode attachment reload",
                )
            }
            Command::ShellWrite(args) => {
                let shell = match self.live.clone_shell_handle(&args.execution_id).await {
                    Some(shell) => shell,
                    None => {
                        reader.get(&args.execution_id).await?;
                        return Err(crate::shell::stdin_closed_error());
                    }
                };
                encode_result(
                    shell.write(&args.text, &args.encoding).await?,
                    ErrorCode::IoFailed,
                    "Cannot encode shell write result",
                )
            }
            Command::ShellEof(args) | Command::ShellStop(args) => {
                self.signal_shell(args.execution_id, is_eof, caller).await
            }
            _ => Err(ApiError::new(
                ErrorCode::InvalidState,
                "Operation has no runtime adapter",
            )),
        }
    }

    async fn runtime_models(
        &self,
        args: ModelListArgs,
        caller: Option<Origin>,
        disconnected: CancellationToken,
    ) -> Result<Value, ApiError> {
        let config = &self.store.config.current();
        let clients = self.store.clients.snapshot();
        // Validate an explicit Thread even when the connection overrides it.
        let thread = args.thread_id.clone().or_else(|| {
            args.connection
                .is_none()
                .then(|| caller.as_ref().map(|o| o.thread_id.clone()))
                .flatten()
        });
        let thread_connection = if let Some(thread) = thread {
            Some(
                self.store
                    .database
                    .call(move |db| {
                        Ok(db::thread_details(db, &thread).map(|details| details.connection))
                    })
                    .await
                    .map_err(storage_error)??,
            )
        } else {
            None
        };
        let connection = args
            .connection
            .or(thread_connection)
            .or_else(|| clients.default_connection.clone())
            .ok_or_else(|| {
                crate::config_setup::enrich(
                    config,
                    None,
                    Some("catalog"),
                    ApiError::new(
                        ErrorCode::ConfigInvalid,
                        "No default connection is configured",
                    ),
                )
            })?;
        if let Some(agent) = clients.agent(&connection) {
            // One fact, written by the connection check: the values in the agent's order
            // and, for the values it named, its own name.
            let options = agent
                .capabilities()
                .map_or_else(Vec::new, |facts| facts.models);
            let names = options
                .iter()
                .filter_map(|option| Some((option.value.clone(), option.name.clone()?)))
                .collect();
            let models = options.into_iter().map(|option| option.value).collect();
            return encode_result(
                ModelListResult {
                    connection,
                    models,
                    names,
                    api: "agent".into(),
                    unavailable_features: Vec::new(),
                },
                ErrorCode::InvalidState,
                "Cannot encode agent model list",
            );
        }
        let profile = clients.connections.get(&connection).ok_or_else(|| {
            crate::config_setup::enrich(
                config,
                Some(&connection),
                Some("catalog"),
                ApiError::new(ErrorCode::ConfigInvalid, "Connection is not configured"),
            )
        })?;
        let fetch = async {
            let client = clients.get(&connection).map_err(|error| {
                crate::config_setup::enrich(
                    config,
                    Some(&connection),
                    Some("catalog"),
                    model_list_error(error),
                )
            })?;
            client
                .models(self.stop.child_token())
                .await
                .map_err(|error| {
                    crate::config_setup::enrich(
                        config,
                        Some(&connection),
                        Some("catalog"),
                        model_list_error(error),
                    )
                })
        };
        // A read-only catalog request has no target work to keep alive on disconnect.
        let mut models = tokio::select! { biased;
            _ = disconnected.cancelled() => return Err(ApiError::new(ErrorCode::InvalidState, "Model list caller disconnected")),
            result = fetch => result?,
        };
        profile.models.retain(&mut models);
        encode_result(
            ModelListResult {
                api: profile.api.as_str().into(),
                unavailable_features: crate::model::dialect::unavailable_features(profile.api),
                connection,
                models,
                names: Default::default(),
            },
            ErrorCode::InvalidState,
            "Cannot encode model list",
        )
    }

    /// Receipt-free long-poll over the in-memory change clock; never reads the DB.
    /// Lost-wakeup discipline as in `wait`: enable the notification, then read the clock.
    async fn runtime_events_wait(
        self: &Arc<Self>,
        operation_id: &str,
        args: EventsWaitArgs,
        _disconnected: CancellationToken,
    ) -> Result<Value, ApiError> {
        // Shutdown and caller disconnect cancel this future in `runtime_observation`.
        use super::change_clock::{
            ActiveNotice, NamedFenceJoin, Poll, SubscribedPage, SummaryOffers, ThreadChange,
        };
        let include_text = args.include_text;
        let include_reasoning_activity = args.include_reasoning_activity;
        let include_output = args.include_output;
        struct Page {
            named_request_changes: Option<Arc<shellboy_protocol::event_reply::NamedRequestChanges>>,
            execution: Option<Arc<shellboy_protocol::event_reply::ThreadExecutionChange>>,
            named_fence: Option<shellboy_protocol::event_reply::NamedRequestFenceResult>,
            named_unit: Option<u64>,
            history: Option<(
                u64,
                Arc<shellboy_protocol::history_reply::SelectedHistoryImage>,
            )>,
            status: EventsWaitStatus,
            seq: u64,
            changes: Vec<ThreadChange>,
            notices: std::collections::HashMap<u64, super::change_clock::PageNotice>,
            history_notices: std::collections::HashMap<u64, super::change_clock::HistoryMutation>,
            summaries: SummaryOffers,
            pending_hold: Option<(u64, Arc<shellboy_protocol::event_reply::PendingHoldUpdate>)>,
            more: bool,
            marks: [bool; 3],
            text: Vec<shellboy_protocol::event_reply::EventLiveText>,
            reasoning_activity: Vec<shellboy_protocol::event_reply::EventReasoningActivity>,
            attempt_ends: Vec<shellboy_protocol::event_reply::EventAttemptEnd>,
            recovery_transitions: Vec<shellboy_protocol::event_reply::EventRecoveryTransition>,
            shell_placement_changes: Vec<shellboy_protocol::event_reply::EventShellPlacementChange>,
            output: Vec<shellboy_protocol::event_reply::EventOutput>,
        }
        use shellboy_protocol::outputs_reply::OutputsChange;
        let result = |page: Page, subscription: Option<&super::wait::wakes::Subscription>| {
            let cursor = EventCursor {
                v: 1,
                instance_id: self.store.instance_id.clone(),
                seq: page.seq,
            }
            .encode();
            let [config_changed, index_changed, retention_changed] = page.marks;
            let mut reply = EventsWaitResult {
                named_request_changes: page.named_request_changes.map(Arc::unwrap_or_clone),
                execution_change: page.execution.map(Arc::unwrap_or_clone),
                named_request_fence: page.named_fence,
                named_request_unit_cursor: page
                    .named_unit
                    .zip(args.named_request_recipient.as_deref())
                    .map(|(seq, name)| {
                        crate::protocol::named_unit_cursor(
                            name,
                            &EventCursor {
                                v: 1,
                                instance_id: self.store.instance_id.clone(),
                                seq,
                            },
                        )
                    }),
                status: page.status,
                change_cursor: cursor,
                changes: page
                    .changes
                    .iter()
                    .map(|(thread_id, seq)| EventChange {
                        thread_id: thread_id.clone(),
                        seq: *seq,
                        thread_facts_seq: page
                            .notices
                            .get(seq)
                            .and_then(|notice| notice.thread_facts_seq),
                        summary: page.summaries.get(seq).map(|row| (**row).clone()),
                        history_revision: match page.history_notices.get(seq) {
                            Some(super::change_clock::HistoryMutation::Revision(revision)) => {
                                Some(*revision)
                            }
                            _ => None,
                        },
                        outputs: page
                            .notices
                            .get(seq)
                            .and_then(|notice| notice.outputs)
                            .map(|_| OutputsChange::Lost),
                        history_coverage_lost: matches!(
                            page.history_notices.get(seq),
                            Some(super::change_clock::HistoryMutation::CoverageLost)
                        ),
                        pending_hold: page
                            .notices
                            .get(seq)
                            .and_then(|notice| notice.pending_hold.as_ref())
                            .map(|latest| {
                                page.pending_hold
                                    .as_ref()
                                    .filter(|(at, _)| {
                                        at == latest && seq == latest && !retention_changed
                                    })
                                    .map_or(
                                        shellboy_protocol::event_reply::PendingHoldUpdate::Lost {
                                            coalesced: seq != latest,
                                        },
                                        |(_, image)| (**image).clone(),
                                    )
                            }),
                        active: match page
                            .notices
                            .get(seq)
                            .and_then(|notice| notice.active.as_ref())
                        {
                            Some(ActiveNotice::MembershipAt(prior)) => {
                                page.summaries.get(prior).map(|row| row.active)
                            }
                            _ => None,
                        },
                        active_unchanged: matches!(
                            page.notices
                                .get(seq)
                                .and_then(|notice| notice.active.as_ref()),
                            Some(ActiveNotice::Unchanged)
                        ),
                        history: page
                            .history
                            .as_ref()
                            .filter(|(at, _)| at == seq && !retention_changed)
                            .map(|(_, row)| (**row).clone()),
                    })
                    .collect(),
                more: page.more,
                config_changed,
                index_changed,
                retention_changed,
                recovery_transitions: page.recovery_transitions,
                shell_placement_changes: page.shell_placement_changes,
                live_text: include_text.then_some(page.text),
                reasoning_activity: page.reasoning_activity,
                attempt_ends: include_text.then_some(page.attempt_ends),
                output: include_output.then_some(page.output),
            };
            use shellboy_protocol::event_reply::PendingHoldUpdate;
            if reply.changes.iter().any(|change| {
                matches!(
                    change.pending_hold,
                    Some(PendingHoldUpdate::Complete { .. })
                )
            }) && crate::protocol::encode_frame(&crate::protocol::Response::success(
                operation_id,
                &reply,
            ))
            .is_err()
            {
                for change in &mut reply.changes {
                    if matches!(
                        change.pending_hold,
                        Some(PendingHoldUpdate::Complete { .. })
                    ) {
                        change.pending_hold = Some(PendingHoldUpdate::Lost { coalesced: false });
                    }
                }
            }
            if let Some(subscription) = subscription {
                self.change_clock.admit_outputs_page(
                    operation_id,
                    &mut reply,
                    &page.notices,
                    subscription,
                )?;
            }
            Ok::<_, ()>(encode_result(
                reply,
                ErrorCode::InvalidState,
                "Cannot encode events result",
            ))
        };
        // Baselines and resynchronisation carry no change entries, marks or output.
        let snapshot = |status, head, text, reasoning_activity| Page {
            execution: None,
            status,
            named_request_changes: None,
            named_fence: None,
            named_unit: None,
            seq: head,
            changes: vec![],
            notices: Default::default(),
            history_notices: Default::default(),
            summaries: Default::default(),
            history: None,
            pending_hold: None,
            more: false,
            marks: [false; 3],
            text,
            reasoning_activity,
            attempt_ends: vec![],
            recovery_transitions: vec![],
            shell_placement_changes: vec![],
            output: vec![],
        };
        let Some(token) = args.change_cursor.as_deref() else {
            let (head, text, activity) = self.change_clock.snapshot(
                &args.thread_ids,
                include_text,
                include_reasoning_activity,
            );
            return result(
                snapshot(EventsWaitStatus::Baseline, head, text, activity),
                None,
            )
            .expect("snapshot carries no Outputs change entries");
        };
        let after = EventCursor::decode(token)?;
        if after.instance_id != self.store.instance_id {
            let (head, text, activity) = self.change_clock.snapshot(
                &args.thread_ids,
                include_text,
                include_reasoning_activity,
            );
            return result(
                snapshot(EventsWaitStatus::ResyncRequired, head, text, activity),
                None,
            )
            .expect("snapshot carries no Outputs change entries");
        }
        let join = args
            .named_request_fence
            .as_ref()
            .map(|fence| {
                let page = EventCursor::decode(&fence.page_cursor)?;
                let name = args
                    .named_request_recipient
                    .as_deref()
                    .expect("validated recipient");
                let unit = fence
                    .unit_cursor
                    .as_deref()
                    .map(|token| crate::protocol::decode_named_unit_cursor(name, token))
                    .transpose()?;
                if page.instance_id != after.instance_id
                    || page.seq > self.change_clock.head()
                    || unit.as_ref().is_some_and(|unit| {
                        unit.instance_id != after.instance_id
                            || unit.seq > after.seq
                            || unit.seq == 0
                    })
                {
                    return Err(ApiError::new(
                        ErrorCode::CursorExpired,
                        "Named request fence is outside this owner cut",
                    ));
                }
                Ok(NamedFenceJoin {
                    page: page.seq,
                    unit: unit.map(|unit| unit.seq),
                })
            })
            .transpose()?;
        let deadline = tokio::time::Instant::now()
            .checked_add(std::time::Duration::from_millis(args.timeout_ms));
        use super::wait::wakes::Key;
        let threads: Vec<_> = if args.thread_ids.is_empty() {
            vec![None]
        } else {
            args.thread_ids.iter().cloned().map(Some).collect()
        };
        let mut keys = vec![Key::Marks];
        if let Some(name) = &args.named_request_recipient {
            keys.extend([Key::NamedRequest(name.clone()), Key::NamedCoverage]);
        }
        for thread in threads {
            keys.push(Key::Changed(thread.clone()));
            if include_text {
                keys.extend([Key::Live(thread.clone()), Key::AttemptEnd(thread.clone())]);
            }
            if include_output {
                keys.push(Key::Output(thread.clone()));
            }
            if include_reasoning_activity {
                keys.push(Key::Reasoning(thread));
            }
        }
        if let Some(thread) = &args.execution_thread_id {
            keys.extend([Key::Execution(thread.clone()), Key::ExecutionCoverage]);
        }
        let subscription = self.waits.keyed.subscribe(keys);
        self.change_clock
            .register_wait(&subscription, after.seq, include_text, &args)?;
        #[cfg(test)]
        {
            let probe = {
                let mut registered = self.events_wait_admission.lock().unwrap();
                if registered.as_ref().is_some_and(|probe| probe.args == args) {
                    registered.take()
                } else {
                    None
                }
            };
            if let Some(probe) = probe {
                let _ = probe.admitted.send(());
                if let Some(resume) = probe.resume {
                    let _ = resume.await;
                }
            }
        }
        loop {
            let notified = subscription.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let SubscribedPage {
                poll,
                summaries,
                named: named_request_changes,
                execution,
                named_unit,
                named_fence,
            } = self
                .change_clock
                .poll_subscribed(after.seq, &args, &subscription, join.as_ref());
            match poll {
                None => unreachable!("registered cursor cannot be ahead of this clock"),
                Some(Poll::Resync {
                    head,
                    text,
                    reasoning_activity,
                }) => {
                    return result(
                        snapshot(
                            EventsWaitStatus::ResyncRequired,
                            head,
                            text,
                            reasoning_activity,
                        ),
                        None,
                    )
                    .expect("resync carries no Outputs change entries");
                }
                Some(Poll::Ready {
                    changes,
                    notices,
                    history_notices,
                    more,
                    cursor,
                    text,
                    reply_declared,
                    reasoning_activity,
                    reasoning_changed,
                    recovery_transitions,
                    shell_placement_changes,
                    config_changed,
                    index_changed,
                    retention_changed,
                    output,
                    attempt_ends,
                }) => {
                    let marks = [config_changed, index_changed, retention_changed];
                    let status = if named_request_changes.is_some()
                        || execution.is_some()
                        || named_fence.is_some()
                        || !changes.is_empty()
                        || marks.contains(&true)
                        || !output.is_empty()
                        || !recovery_transitions.is_empty()
                        || !shell_placement_changes.is_empty()
                    {
                        Some(EventsWaitStatus::Changed)
                    } else if reasoning_changed
                        || !attempt_ends.is_empty()
                        || text.iter().any(|attempt| !attempt.deltas.is_empty())
                        || reply_declared
                    {
                        Some(EventsWaitStatus::Text)
                    } else if deadline.is_some_and(|at| tokio::time::Instant::now() >= at) {
                        Some(EventsWaitStatus::Timeout)
                    } else {
                        None
                    };
                    if let Some(status) = status {
                        let changed = status == EventsWaitStatus::Changed;
                        let rendered = result(
                            Page {
                                execution,
                                status,
                                named_request_changes,
                                named_unit,
                                named_fence,
                                seq: cursor,
                                changes: if changed { changes } else { vec![] },
                                notices,
                                pending_hold: subscription.take_pending_hold(),
                                history_notices: *history_notices,
                                summaries,
                                history: subscription.take_history(),
                                more: changed && more,
                                marks: if changed { marks } else { [false; 3] },
                                text,
                                reasoning_activity,
                                attempt_ends,
                                recovery_transitions,
                                shell_placement_changes,
                                output,
                            },
                            Some(&subscription),
                        );
                        return rendered.unwrap_or_else(|()| {
                            let (head, text, activity) = self.change_clock.snapshot(
                                &args.thread_ids,
                                include_text,
                                include_reasoning_activity,
                            );
                            result(
                                snapshot(EventsWaitStatus::ResyncRequired, head, text, activity),
                                None,
                            )
                            .expect("resync carries no Outputs change entries")
                        });
                    }
                }
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = async { match deadline { Some(at) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => {}
            }
        }
    }

    async fn runtime_wait(
        self: &Arc<Self>,
        operation_id: String,
        args: WaitArgs,
        caller: Option<Origin>,
        disconnected: CancellationToken,
        observation: Option<&mut wait::Lifetime>,
    ) -> Result<Value, ApiError> {
        let mut local = wait::Lifetime::new(disconnected, None, None);
        let observation = observation.unwrap_or(&mut local);
        let result = wait::observe_cancellable(
            self.clone(),
            operation_id,
            args,
            caller.clone(),
            observation,
        )
        .await?;
        let failed_target = result
            .pointer("/snapshot/conditions")
            .and_then(Value::as_array)
            .is_some_and(|targets| {
                targets.iter().any(|target| {
                    matches!(
                        target.get("state").and_then(Value::as_str),
                        Some("failed" | "stopped")
                    ) || target
                        .get("exit_code")
                        .and_then(Value::as_i64)
                        .is_some_and(|code| code != 0)
                })
            });
        let status = result
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("unavailable");
        if (status != "satisfied" || failed_target)
            && let Some(caller) = caller
        {
            let reason = if failed_target {
                "target_failed".to_owned()
            } else {
                status.to_owned()
            };
            self.store
                .database
                .call(move |db| {
                    db.execute(
                        "UPDATE shell_execution SET shell_json=json_set(shell_json,'$.wait_release_outcome',?2) WHERE id=?1",
                        rusqlite::params![caller.execution_id, reason],
                    )?;
                    Ok(())
                })
                .await
                .map_err(storage_error)?;
        }
        Ok(result)
    }

    pub(super) async fn signal_shell(
        &self,
        execution_id: String,
        is_eof: bool,
        caller: Option<Origin>,
    ) -> Result<Value, ApiError> {
        let execution = execution_id.clone();
        let clock = self.change_clock.clone();
        let target = self.store.database.call(move |db| {
            let tx = db.transaction()?;
            let changed = if is_eof {
                tx.execute("UPDATE shell_execution SET stdin_state='closed' WHERE id=?1 AND stdin_state='open' AND state IN ('starting','running','stopping')",[&execution])?
            } else {
                usize::from(record_shell_stop(&tx,&execution,ShellStopIntent::Explicit)?)
            };
            let target = if changed != 0 {
                Some(tx.query_row("SELECT COALESCE(r.thread_id,q.thread_id,s.detached_thread_id) FROM shell_execution s LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN schedule q ON q.id=s.schedule_id WHERE s.id=?1",[&execution],|r|r.get::<_,String>(0))?)
            } else { None };
            let retired = if !is_eof && changed != 0 { super::foreground_hold::retire(&tx, &execution)? } else { None };
            if retired.is_some() { super::foreground_hold::commit(tx, super::foreground_hold::Transition::Cancel)?; } else { tx.commit()?; }
            if let Some(thread) = &target {
                if retired.is_some() { clock.record_committed_hold(db, thread); }
                else { clock.record_committed([thread.as_str()], |id| super::db::committed_summary(db, id)); }
            }
            Ok(target)
        }).await.map_err(storage_error)?;
        if let Some(thread) = target {
            self.notify_thread_changed(&thread, false);
            let shell = self.live.clone_shell_handle(&execution_id).await;
            if let Some(shell) = shell {
                if is_eof {
                    shell.recorded_eof().await?;
                } else if !caller
                    .as_ref()
                    .is_some_and(|origin| origin.execution_id == execution_id)
                {
                    shell.stop();
                }
            }
            if is_eof {
                encode_result(
                    Accepted { accepted: true },
                    ErrorCode::IoFailed,
                    "Cannot encode shell EOF result",
                )
            } else {
                encode_result(
                    crate::protocol::ShellStopResult::Accepted(Accepted { accepted: true }),
                    ErrorCode::IoFailed,
                    "Cannot encode shell stop result",
                )
            }
        } else {
            // Preserve unknown-ID lookup errors, but a known closed stdin
            // rejects EOF instead of treating it as a terminal state query.
            if is_eof {
                output::ShellOutputReader::new(
                    self.store.database.clone(),
                    self.store.instance_id.clone(),
                )
                .get(&execution_id)
                .await?;
                return Err(crate::shell::stdin_closed_error());
            }
            let details = output::ShellOutputReader::new(
                self.store.database.clone(),
                self.store.instance_id.clone(),
            )
            .get(&execution_id)
            .await?;
            encode_result(
                crate::protocol::ShellStopResult::Finished(Box::new(details)),
                ErrorCode::IoFailed,
                "Cannot encode shell stop result",
            )
        }
    }

    pub(super) async fn reply_grace(&self) {
        let delay = tokio::time::sleep(std::time::Duration::from_millis(
            self.store.config.io.self_reply_grace_ms,
        ));
        tokio::pin!(delay);
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.stop.is_cancelled() || self.admission.is_closed() {
                return;
            }
            tokio::select! { biased;
                _ = self.stop.cancelled() => return,
                _ = &mut delay => return,
                _ = changed => {}
            }
        }
    }

    pub(super) async fn shell_start_intent(
        &self,
        execution: &str,
        spawned: bool,
    ) -> Result<(bool, bool), ApiError> {
        self.shell_start_with_foreground(execution, spawned, false)
            .await
            .map(|(stop, eof, _)| (stop, eof))
    }

    async fn shell_start_with_foreground(
        &self,
        execution: &str,
        spawned: bool,
        foreground: bool,
    ) -> Result<(bool, bool, bool), ApiError> {
        let execution = execution.to_owned();
        let wait_wakes = self.waits.keyed.clone();
        let clock = self.change_clock.clone();
        let (stop,eof,thread,bound) = self.store.database.call_with_requester(Some("shell_start_intent"), move |db| {
            let tx = db.transaction()?;
            let (state,stdin,run,thread):(String,String,Option<String>,String) = tx.query_row("SELECT s.state,s.stdin_state,r.state,COALESCE(r.thread_id,q.thread_id,s.detached_thread_id) FROM shell_execution s LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN schedule q ON q.id=s.schedule_id WHERE s.id=?1",[&execution],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            let stop = !matches!(state.as_str(),"starting"|"running") || run.as_deref().is_some_and(|state| state!="live");
            let mut terminal = false;
            if spawned {
                tx.execute("UPDATE shell_execution SET shell_json=json_set(shell_json,'$.spawned',json('true')),state=CASE WHEN state='starting' AND NOT ?2 THEN 'running' ELSE state END WHERE id=?1",rusqlite::params![&execution, stop])?;
            } else if stop && tx.execute("UPDATE shell_execution SET state='stopped',end_reason=COALESCE(end_reason,'stopped_before_spawn'),output_complete=0,ended_at=?2 WHERE id=?1 AND state IN ('starting','stopping')",rusqlite::params![&execution,chrono::Utc::now().to_rfc3339()])? != 0 {
                super::schedule::retire_oneshot(&tx,&execution)?;
                terminal = true;
            }
            let bound = foreground && spawned && !stop && super::foreground_hold::bind(&tx, &execution)?;
            if bound { super::foreground_hold::commit(tx, super::foreground_hold::Transition::Bind)?; } else { tx.commit()?; }
            if bound {
                clock.record_committed_hold(db, &thread);
            } else if spawned || terminal {
                clock.record_active_preserving_notice(&thread);
            }
            if terminal { wait_wakes.publish(super::wait::wakes::Key::shell_terminal(execution)); }
            Ok((stop,stdin=="closed",thread,bound))
        }).await.map_err(storage_error)?;
        if spawned || stop {
            self.notify_thread_changed(&thread, false);
        }
        Ok((stop, eof, bound))
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(all(test, unix))]
    pub(super) async fn reapply_shell_intent(
        &self,
        execution: &str,
        handle: &ShellHandle,
    ) -> Result<(), ApiError> {
        self.reapply_shell_intent_with_foreground(execution, handle, false)
            .await
            .map(|_| ())
    }

    pub(super) async fn reapply_shell_intent_with_foreground(
        &self,
        execution: &str,
        handle: &ShellHandle,
        foreground: bool,
    ) -> Result<bool, ApiError> {
        let (stop, eof, bound) = self
            .shell_start_with_foreground(execution, true, foreground)
            .await?;
        if stop || self.stop.is_cancelled() {
            if self.stop.is_cancelled() {
                handle.stop();
                return Ok(bound);
            }
            let owners: Vec<_> = self
                .runtime_operations
                .lock()
                .await
                .values()
                .filter(|o| o.deferred_shell_stop.as_deref() == Some(execution))
                .map(|o| o.receive.clone())
                .collect();
            // Snapshot the existing owners once. A failed owner cannot hide a
            // saved external stop or preempt another successful reply's grace.
            // New requests cannot keep this bounded registration check looping.
            for mut owner in owners {
                loop {
                    let result = owner.borrow().clone();
                    if let Some(result) = result {
                        if result.is_ok() {
                            return Ok(bound);
                        }
                        break;
                    }
                    let changed = owner.changed();
                    #[cfg(all(test, unix))]
                    let changed = async move {
                        let mut changed = std::pin::pin!(changed);
                        std::future::poll_fn(|cx| {
                            let result = std::future::Future::poll(changed.as_mut(), cx);
                            if result.is_pending() {
                                let _ =
                                    REAPPLY_OWNER_PENDING.try_with(|observed| observed.set(true));
                            }
                            result
                        })
                        .await
                    };
                    tokio::select! { biased;
                        _ = self.stop.cancelled() => {handle.stop();return Ok(bound);},
                        changed = changed => if changed.is_err() {break;}
                    }
                }
            }
            handle.stop();
        } else if eof {
            handle.reapply_eof().await?;
        }
        Ok(bound)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod cancel_tests {
    use super::*;
    use crate::protocol::{
        ConfigChange, ConfigSetArgs, MAX_EVENT_CHANGES, OperationTarget, WaitArgs, WaitCondition,
    };

    /// `RunStop`'s reply stays in its request guard for `self_reply_grace_ms` (60 s in the
    /// model fixture), while the stop itself is committed and published at once. Return
    /// once the Run is no longer `live` (stopping, or already ended under a short grace); the reply is collected after `control.shutdown()`
    /// releases the guard, so the test waits for the event and not for the grace.
    async fn stop_run(
        control: &Arc<Control>,
        thread: &str,
        run: &str,
    ) -> tokio::task::JoinHandle<Value> {
        use crate::control::model_fixture::rpc;
        let committed = control
            .waits
            .keyed
            .subscribe([super::super::wait::wakes::Key::Changed(Some(
                thread.to_owned(),
            ))]);
        let reply = tokio::spawn({
            let (control, run) = (control.clone(), run.to_owned());
            async move {
                rpc(
                    &control,
                    Command::RunStop(crate::protocol::RunStopTarget::exact(run)),
                )
                .await
            }
        });
        crate::test_watchdog::watchdog("RunStop commits before its reply grace ends", async {
            loop {
                let changed = committed.notify.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let state = rpc(
                    control,
                    Command::RunGet(crate::protocol::RunTarget {
                        run_id: run.to_owned(),
                    }),
                )
                .await["state"]
                    .clone();
                if state != "live" {
                    break;
                }
                changed.await;
            }
        })
        .await
        .unwrap();
        reply
    }

    #[tokio::test]
    async fn outputs_native_window_continues_both_row_limited_lists() {
        use crate::control::model_fixture::{fixture, rpc};
        use shellboy_protocol::outputs_reply::OUTPUTS_WINDOW_LIMIT;

        let (root, owner, control, _, model) = fixture().await;
        let (send, receive) = mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(receive));
        let client = crate::ipc::Client::published(owner.loaded.data_dir.clone());
        let thread = rpc(
            &control,
            Command::ThreadCreate(serde_json::from_value(json!({})).unwrap()),
        )
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        for ordinal in 0..OUTPUTS_WINDOW_LIMIT + 2 {
            rpc(
                &control,
                Command::ArtifactAdd(
                    serde_json::from_value(json!({
                        "thread_id": thread, "title": format!("Output {ordinal}"),
                        "uri": format!("https://example.invalid/{ordinal}"),
                    }))
                    .unwrap(),
                ),
            )
            .await;
            let path = root.path().join(format!("attachment-{ordinal}"));
            std::fs::write(&path, "saved").unwrap();
            rpc(
                &control,
                Command::AttachmentAdd(
                    serde_json::from_value(json!({
                        "thread_id": thread, "paths": [path], "kind": "file",
                    }))
                    .unwrap(),
                ),
            )
            .await;
        }
        let window = native_outputs_rpc(
            &client,
            Command::OutputsWindow(serde_json::from_value(json!({"thread_id": thread})).unwrap()),
        )
        .await;
        assert_eq!(window["artifacts_truncated"], true);
        assert_eq!(window["attachment_window"], "row_limit");
        for (section, cursor_field, key) in [
            ("artifacts", "artifact_next_cursor", "artifact_id"),
            ("attachments", "attachment_next_cursor", "attachment_id"),
        ] {
            let command = |limit, cursor: Option<&str>| {
                let args = json!({"thread_id": thread, "limit": limit, "cursor": cursor});
                if section == "artifacts" {
                    Command::ArtifactList(serde_json::from_value(args).unwrap())
                } else {
                    Command::AttachmentList(serde_json::from_value(args).unwrap())
                }
            };
            let cursor = window[cursor_field]
                .as_str()
                .expect("truncated prefix has continuation");
            let tail =
                native_outputs_rpc(&client, command(OUTPUTS_WINDOW_LIMIT, Some(cursor))).await;
            let first = native_outputs_rpc(&client, command(OUTPUTS_WINDOW_LIMIT, None)).await;
            assert_eq!(first["next_cursor"], cursor);
            let whole = native_outputs_rpc(&client, command(OUTPUTS_WINDOW_LIMIT + 2, None)).await;
            let mut joined = window[section]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item[key].clone())
                .collect::<Vec<_>>();
            assert_eq!(joined.len(), OUTPUTS_WINDOW_LIMIT as usize);
            let tail = tail["items"].as_array().unwrap();
            assert_eq!(tail.len(), 2);
            joined.extend(tail.iter().map(|item| item[key].clone()));
            assert_eq!(
                joined,
                whole["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| item[key].clone())
                    .collect::<Vec<_>>()
            );
        }
        server.shutdown().await.unwrap();
        dispatcher.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
    }

    #[tokio::test]
    async fn outputs_native_wait_applies_committed_rows_without_list_reads() {
        use crate::control::model_fixture::{fixture, rpc};
        use crate::test_watchdog::{WATCHDOG, watchdog};
        use shellboy_protocol::outputs_reply::OUTPUTS_WINDOW_LIMIT;
        let (root, owner, control, _provider, model) = fixture().await;
        let (send, receive) = mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(receive));
        let create = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let thread = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let other = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let reader = crate::ipc::Client::published(owner.loaded.data_dir.clone());
        let writer = crate::ipc::Client::published(owner.loaded.data_dir.clone());
        let window = || {
            Command::OutputsWindow(serde_json::from_value(json!({"thread_id": thread})).unwrap())
        };
        let artifact = |thread: &str, ordinal| {
            Command::ArtifactAdd(serde_json::from_value(json!({
            "thread_id": thread, "title": format!("Output {ordinal}"), "uri": format!("https://example.invalid/{ordinal}"),
        })).unwrap())
        };
        for ordinal in 0..OUTPUTS_WINDOW_LIMIT {
            rpc(&control, artifact(&thread, ordinal)).await;
        }
        let baseline = native_outputs_rpc(&reader, window()).await;
        let mut cursor = baseline["change_cursor"].clone();
        assert_eq!(
            baseline["artifacts"].as_array().unwrap().len(),
            OUTPUTS_WINDOW_LIMIT as usize
        );
        let add = artifact(&thread, OUTPUTS_WINDOW_LIMIT);
        let file = root.path().join("saved-output.txt");
        std::fs::write(&file, "saved").unwrap();
        let actions = [
            add,
            Command::AttachmentAdd(
                serde_json::from_value(json!({
                    "thread_id": thread, "paths": [file], "kind": "file",
                }))
                .unwrap(),
            ),
        ];
        let wait_args = |cursor: &Value, timeout| {
            serde_json::from_value::<EventsWaitArgs>(json!({
            "thread_ids": [thread], "outputs_thread_ids": [thread], "change_cursor": cursor, "timeout_ms": timeout,
        })).unwrap()
        };
        let subscribe = |cursor: &Value| {
            let args = wait_args(cursor, WATCHDOG.as_secs() * 2_000);
            let ready = control.observe_events_wait_admission(args.clone());
            let data = owner.loaded.data_dir.clone();
            let pending = tokio::spawn(async move {
                let client = crate::ipc::Client::published(data);
                native_outputs_rpc(&client, Command::EventsWait(args)).await
            });
            (ready, pending)
        };
        let mut results = Vec::new();
        let mut pages = Vec::new();
        for (index, action) in actions.into_iter().enumerate() {
            let (ready, pending) = subscribe(&cursor);
            watchdog("Outputs Wait armed", ready)
                .await
                .unwrap()
                .unwrap();
            if index == 0 {
                native_outputs_rpc(&writer, artifact(&other, 0)).await;
            }
            results.push(native_outputs_rpc(&writer, action).await);
            let page = watchdog("committed Outputs arrived", pending)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(page["changes"].as_array().unwrap().len(), 1, "{page}");
            assert_eq!(page["changes"][0]["thread_id"], thread);
            assert_eq!(
                page["changes"][0]["outputs"]["coverage"], "complete",
                "{page}"
            );
            cursor = page["change_cursor"].clone();
            pages.push(page);
        }
        let id = results[0]["artifact_id"].as_str().unwrap();
        assert_eq!(
            pages[0]["changes"][0]["outputs"]["artifacts"][0]["item"]["artifact_id"],
            id
        );
        let (ready, pending) = subscribe(&cursor);
        watchdog("Outputs update Wait armed", ready)
            .await
            .unwrap()
            .unwrap();
        native_outputs_rpc(
            &writer,
            Command::ArtifactUpdate(
                serde_json::from_value(json!({
                    "artifact_id": id, "uri": "https://example.invalid/changed", "title": "Updated",
                }))
                .unwrap(),
            ),
        )
        .await;
        let page = watchdog("committed artifact update arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let latest = &page["changes"][0]["outputs"]["artifacts"][0]["item"]["latest"];
        assert_eq!(latest["title"], "Updated", "{page}");
        assert_eq!(latest["version"], 2);
        cursor = page["change_cursor"].clone();
        let attachment = results[1][0]["attachment_id"].as_str().unwrap();
        assert_eq!(
            pages[1]["changes"][0]["outputs"]["attachments"][0]["item"]["delivery_status"],
            "applied"
        );
        let (ready, pending) = subscribe(&cursor);
        watchdog("Outputs deselection Wait armed", ready)
            .await
            .unwrap()
            .unwrap();
        native_outputs_rpc(
            &writer,
            Command::AttachmentRemove(
                serde_json::from_value(json!({
                    "thread_id": thread, "attachment_id": attachment,
                }))
                .unwrap(),
            ),
        )
        .await;
        let page = watchdog("committed deselection arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let delta = &page["changes"][0]["outputs"]["attachments"][0];
        assert_eq!(delta["kind"], "upsert", "{page}");
        assert_eq!(delta["item"]["selected"], false);
        assert_eq!(delta["in_prefix"], true);
        assert_eq!(page["changes"][0]["outputs"]["attachment_prefix_len"], 1);
        cursor = page["change_cursor"].clone();
        let file = root.path().join("rewound-output.txt");
        std::fs::write(&file, "rewound").unwrap();
        let (ready, pending) = subscribe(&cursor);
        watchdog("Outputs second attachment Wait armed", ready)
            .await
            .unwrap()
            .unwrap();
        let added = native_outputs_rpc(
            &writer,
            Command::AttachmentAdd(
                serde_json::from_value(json!({
                    "thread_id": thread, "paths": [file], "kind": "file",
                }))
                .unwrap(),
            ),
        )
        .await;
        let page = watchdog("second attachment arrived", pending)
            .await
            .unwrap()
            .unwrap();
        cursor = page["change_cursor"].clone();
        let (ready, pending) = subscribe(&cursor);
        watchdog("Outputs rewind Wait armed", ready)
            .await
            .unwrap()
            .unwrap();
        native_outputs_rpc(
            &writer,
            Command::ThreadRewind(
                serde_json::from_value(json!({
                    "thread_id": thread, "node_id": results[1][0]["source_node_id"],
                }))
                .unwrap(),
            ),
        )
        .await;
        let page = watchdog("rewind tombstone arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let outputs = &page["changes"][0]["outputs"];
        assert_eq!(outputs["attachment_window"], "complete", "{page}");
        assert_eq!(
            outputs["attachments"][0],
            json!({
                "kind": "remove", "attachment_id": added[0]["attachment_id"],
            }),
            "{page}"
        );
        assert_eq!(outputs["attachments"].as_array().unwrap().len(), 1);
        cursor = page["change_cursor"].clone();
        let (ready, pending) = subscribe(&cursor);
        watchdog("Outputs removal Wait armed", ready)
            .await
            .unwrap()
            .unwrap();
        native_outputs_rpc(
            &writer,
            Command::ArtifactRemove(serde_json::from_value(json!({"artifact_id": id})).unwrap()),
        )
        .await;
        let page = watchdog("removal and boundary refill arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let rows = page["changes"][0]["outputs"]["artifacts"]
            .as_array()
            .unwrap();
        assert!(
            rows.contains(&json!({"kind":"remove","artifact_id":id})),
            "{page}"
        );
        let boundary = &baseline["artifacts"][OUTPUTS_WINDOW_LIMIT as usize - 1];
        assert!(
            rows.contains(&json!({"kind":"upsert","item":boundary})),
            "{page}"
        );
        cursor = page["change_cursor"].clone();
        let committed_in_gap =
            native_outputs_rpc(&writer, artifact(&thread, OUTPUTS_WINDOW_LIMIT + 1)).await;
        let gap = native_outputs_rpc(&reader, Command::EventsWait(wait_args(&cursor, 0))).await;
        assert_eq!(
            gap["changes"][0]["outputs"],
            json!({"coverage":"lost"}),
            "{gap}"
        );
        let recovery = native_outputs_rpc(&reader, window()).await;
        assert_eq!(
            recovery["artifacts"].as_array().unwrap().len(),
            OUTPUTS_WINDOW_LIMIT as usize
        );
        assert!(
            recovery["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["artifact_id"] == committed_in_gap["artifact_id"]),
            "{recovery}"
        );
        server.shutdown().await.unwrap();
        dispatcher.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
    }

    #[tokio::test]
    async fn outputs_native_applies_proved_byte_refill_and_marks_ambiguity_lost() {
        use crate::control::model_fixture::{fixture, incoming, rpc};
        use crate::test_watchdog::{WATCHDOG, watchdog};
        let (root, owner, control, mut provider, model) = fixture().await;
        let (send, receive) = mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(receive));
        let client = crate::ipc::Client::published(owner.loaded.data_dir.clone());
        let created = rpc(
            &control,
            Command::ThreadCreate(serde_json::from_value(json!({})).unwrap()),
        )
        .await;
        let thread = created["thread_id"].as_str().unwrap();
        let window = || {
            Command::OutputsWindow(serde_json::from_value(json!({"thread_id": thread})).unwrap())
        };
        let size = super::super::outputs::content_budget();
        let add = |label: &str, bytes| {
            let path = root.path().join(format!("{label}-{}", "x".repeat(bytes)));
            Command::AttachmentAdd(
                serde_json::from_value(
                    json!({"thread_id": thread, "paths": [path], "kind": "file"}),
                )
                .unwrap(),
            )
        };
        let subscribe = |baseline: &Value| {
            let args = serde_json::from_value::<EventsWaitArgs>(json!({
                "thread_ids":[thread], "outputs_thread_ids":[thread],
                "change_cursor":baseline["change_cursor"], "timeout_ms":WATCHDOG.as_secs()*2000,
            }))
            .unwrap();
            let admitted = control.observe_events_wait_admission(args.clone());
            let client = crate::ipc::Client::published(owner.loaded.data_dir.clone());
            let task = tokio::spawn(async move {
                native_outputs_rpc(&client, Command::EventsWait(args)).await
            });
            (admitted, task)
        };
        let first = native_outputs_rpc(&client, add("first", size / 2)).await;
        let small = native_outputs_rpc(&client, add("small", 1)).await;
        let before = native_outputs_rpc(&client, window()).await;
        let (armed, pending) = subscribe(&before);
        watchdog("small update Wait armed", armed)
            .await
            .unwrap()
            .unwrap();
        let deselect = |row: &Value| {
            Command::AttachmentRemove(
                serde_json::from_value(
                    json!({"thread_id":thread,"attachment_id":row[0]["attachment_id"]}),
                )
                .unwrap(),
            )
        };
        native_outputs_rpc(&client, deselect(&small)).await;
        let page = watchdog("small update arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let body = &page["changes"][0]["outputs"];
        assert_eq!(body["coverage"], "complete");
        let after_images = body["attachments"].as_array().unwrap();
        assert_eq!(after_images.len(), 1);
        assert_eq!(
            after_images[0]["item"]["attachment_id"],
            small[0]["attachment_id"]
        );
        assert_eq!(after_images[0]["item"]["selected"], false);
        let before = native_outputs_rpc(&client, window()).await;
        let (armed, pending) = subscribe(&before);
        watchdog("ambiguous update Wait armed", armed)
            .await
            .unwrap()
            .unwrap();
        native_outputs_rpc(&client, deselect(&first)).await;
        let page = watchdog("ambiguous update arrived", pending)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(page["changes"][0]["outputs"], json!({"coverage":"lost"}));

        let removable = native_outputs_rpc(&client, add("removed", size / 3)).await;
        let run = rpc(&control, Command::MessageSend(serde_json::from_value(json!({"thread_id":thread,"text":"Hold pending output outside the selected path"})).unwrap())).await;
        let (_, held_provider) = incoming(&mut provider).await;
        let entrant = native_outputs_rpc(&client, add("entrant", size / 3)).await;
        assert_eq!(entrant[0]["delivery_status"], "accepted");
        let run_id = run["run_id"].as_str().unwrap().to_owned();
        let stop_reply = stop_run(&control, thread, &run_id).await;
        drop(held_provider);
        let ended = rpc(
            &control,
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded { run_id }],
                timeout_ms: 30_000,
            }),
        )
        .await;
        assert_eq!(ended["status"], "satisfied");
        let before = native_outputs_rpc(&client, window()).await;
        assert_eq!(before["attachment_window"], "byte_limit");
        let mut shown = before["attachments"].as_array().unwrap().clone();
        assert!(
            shown
                .iter()
                .any(|row| row["attachment_id"] == removable[0]["attachment_id"])
        );
        assert!(
            !shown
                .iter()
                .any(|row| row["attachment_id"] == entrant[0]["attachment_id"])
        );
        let (armed, pending) = subscribe(&before);
        watchdog("refill Wait armed", armed).await.unwrap().unwrap();
        native_outputs_rpc(
            &client,
            Command::ThreadRewind(
                serde_json::from_value(
                    json!({"thread_id":thread,"node_id":small[0]["source_node_id"]}),
                )
                .unwrap(),
            ),
        )
        .await;
        let page = watchdog("byte boundary repair arrived", pending)
            .await
            .unwrap()
            .unwrap();
        let body = page["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|row| row.get("outputs"))
            .unwrap();
        assert_eq!(body["coverage"], "complete");
        let changes = body["attachments"].as_array().unwrap();
        assert!(changes.iter().any(|change| change["kind"] == "upsert"
            && change["in_prefix"] == true
            && change["item"]["attachment_id"] == entrant[0]["attachment_id"]));
        for change in changes {
            let key = change
                .get("attachment_id")
                .unwrap_or(&change["item"]["attachment_id"]);
            shown.retain(|row| &row["attachment_id"] != key);
            if change["in_prefix"] == true {
                shown.push(change["item"].clone());
            }
        }
        shown.sort_by_key(|row| {
            (
                row["selected_order"].as_i64().unwrap(),
                row["attachment_id"].as_str().unwrap().to_owned(),
            )
        });
        shown.truncate(body["attachment_prefix_len"].as_u64().unwrap() as usize);
        let same_cut = native_outputs_rpc(&client, window()).await;
        assert_eq!(same_cut["change_cursor"], page["change_cursor"]);
        assert_eq!(same_cut["attachments"], Value::Array(shown));
        server.shutdown().await.unwrap();
        dispatcher.await.unwrap();
        control.shutdown().await.unwrap();
        stop_reply.await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
    }

    async fn native_outputs_rpc(client: &crate::ipc::Client, command: Command) -> Value {
        let response = client.call(command, None, None).await.unwrap();
        assert!(response.ok, "{:?}", response.error);
        response.result.unwrap()
    }

    #[tokio::test]
    async fn unfiltered_native_wait_delivers_ordinary_changes_and_selected_execution() {
        use super::super::model_fixture::{fixture, rpc};
        use crate::test_watchdog::{WATCHDOG, watchdog};
        use tokio::sync::oneshot;

        let (_root, owner, control, _provider, model) = fixture().await;
        let (send, receive) = mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
        let dispatcher = tokio::spawn(control.clone().serve(receive));
        let create = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let selected = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let other = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let baseline = rpc(
            &control,
            Command::ThreadGet(
                serde_json::from_value(json!({
                    "thread_id": selected, "include_execution": true,
                }))
                .unwrap(),
            ),
        )
        .await;
        let args: EventsWaitArgs = serde_json::from_value(json!({
            "execution_thread_id": selected, "change_cursor": baseline["change_cursor"],
            "timeout_ms": WATCHDOG.as_secs() * 2_000,
        }))
        .unwrap();
        let (admitted, ready) = oneshot::channel();
        let (release, resume) = oneshot::channel();
        assert!(
            control
                .events_wait_admission
                .lock()
                .unwrap()
                .replace(EventsWaitAdmission {
                    args: args.clone(),
                    admitted,
                    resume: Some(resume),
                })
                .is_none()
        );
        let data = owner.loaded.data_dir.clone();
        let page = tokio::spawn(async move {
            crate::ipc::call(&data, Command::EventsWait(args), None, None)
                .await
                .unwrap()
        });
        watchdog("unfiltered native execution wait is armed", ready)
            .await
            .unwrap()
            .unwrap();
        // Put both commits inside one real page without racing the first response.
        rpc(
            &control,
            Command::ThreadSet(
                serde_json::from_value(json!({
                    "thread_id": other, "title": "Unrelated saved change",
                }))
                .unwrap(),
            ),
        )
        .await;
        let accepted = rpc(
            &control,
            Command::MessageSend(
                serde_json::from_value(json!({
                    "thread_id": selected, "text": "selected execution fixture",
                }))
                .unwrap(),
            ),
        )
        .await;
        release.send(()).unwrap();
        let response = watchdog(
            "ordinary changes and selected execution arrive on one page",
            page,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(response.ok, "{:?}", response.error);
        let page = response.result.unwrap();
        let changes = page["changes"].as_array().unwrap();
        assert!(
            changes.iter().any(|change| change["thread_id"] == other),
            "{page}"
        );
        assert!(
            changes.iter().any(|change| change["thread_id"] == selected),
            "{page}"
        );
        use shellboy_protocol::event_reply::ThreadExecutionChange;
        let change: ThreadExecutionChange =
            serde_json::from_value(page["execution_change"].clone()).unwrap();
        let ThreadExecutionChange::Current { execution } = change else {
            panic!("expected current selected execution: {page}");
        };
        assert_eq!(execution.thread_id, selected);
        assert_eq!(
            execution.run_id.as_deref().unwrap(),
            accepted["run_id"].as_str().unwrap()
        );
        assert_eq!(
            execution.turn_id.as_deref().unwrap(),
            accepted["turn_id"].as_str().unwrap()
        );
        server.shutdown().await.unwrap();
        dispatcher.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        model.abort();
    }

    #[tokio::test]
    async fn selected_execution_wait_replaces_the_saved_run_and_turn() {
        use crate::control::model_fixture::{fixture, incoming, rpc};
        use crate::test_watchdog::{WATCHDOG, watchdog};
        let (_root, owner, control, mut requests, serving) = fixture().await;
        let create = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let thread = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let baseline = || {
            Command::ThreadGet(
                serde_json::from_value(json!({
                    "thread_id": thread, "include_execution": true
                }))
                .unwrap(),
            )
        };
        let idle = rpc(&control, baseline()).await;
        assert!(idle.get("detail_revision").is_none());
        assert_eq!(
            idle["execution"],
            json!({"thread_id": thread, "run_id": null, "turn_id": null, "recovering": false})
        );
        let wait =
            |cursor: &Value, timeout| {
                Command::EventsWait(serde_json::from_value(json!({
            "thread_ids": [thread], "execution_thread_id": thread, "change_cursor": cursor,
            "timeout_ms": timeout
        })).unwrap())
            };
        let subscribe = |command: Command| {
            let Command::EventsWait(args) = &command else {
                unreachable!()
            };
            let admitted = control.observe_events_wait_admission(args.clone());
            let control = control.clone();
            (
                admitted,
                tokio::spawn(async move { rpc(&control, command).await }),
            )
        };
        let send = |thread: &str| {
            Command::MessageSend(
                serde_json::from_value(json!({"thread_id": thread, "text": "execution fixture"}))
                    .unwrap(),
            )
        };
        let other = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        rpc(&control, send(&other)).await;
        let _held_other = incoming(&mut requests).await;
        let quiet = rpc(&control, wait(&idle["change_cursor"], 0)).await;
        assert!(quiet.get("execution_change").is_none(), "{quiet}");
        let (admitted, pending) =
            subscribe(wait(&quiet["change_cursor"], WATCHDOG.as_secs() * 2_000));
        watchdog("selected execution native wait armed", admitted)
            .await
            .unwrap()
            .unwrap();
        let accepted = rpc(&control, send(&thread)).await;
        let started = watchdog(
            "selected execution image reached the native waiter",
            pending,
        )
        .await
        .unwrap()
        .unwrap();
        let running = json!({"thread_id": thread, "run_id": accepted["run_id"], "turn_id": accepted["turn_id"], "recovering": false});
        assert_eq!(
            started["execution_change"],
            json!({"status": "current", "execution": running})
        );
        let gap = rpc(&control, wait(&quiet["change_cursor"], 0)).await;
        assert_eq!(
            gap["execution_change"],
            json!({"status":"gap", "thread_id":thread})
        );
        // Provider admission follows the committed attempt mark. Fence after that
        // mark so the next native page witnesses the recovery mutation, not admission.
        let (_, provider) = incoming(&mut requests).await;
        let repaired = rpc(&control, baseline()).await;
        assert_eq!(repaired["execution"], running);
        let (admitted, pending) =
            subscribe(wait(&repaired["change_cursor"], WATCHDOG.as_secs() * 2_000));
        watchdog("selected execution native wait armed", admitted)
            .await
            .unwrap()
            .unwrap();
        provider.send(json!({"status":"failed", "error":{"code":"invalid_request_error", "message":"synthetic recovery"}})).unwrap();
        let execution_page = |pending: tokio::task::JoinHandle<Value>| async {
            let mut page = pending.await.unwrap();
            // An ordinary change, or the image the failed attempt's end publishes
            // (#763), can win the first wait before the writer commits recovery.
            while page.get("execution_change").is_none()
                || page["execution_change"]["execution"]["recovering"] == false
            {
                assert_eq!(page["status"], "changed", "{page}");
                page = rpc(
                    &control,
                    wait(&page["change_cursor"], WATCHDOG.as_secs() * 2_000),
                )
                .await;
            }
            page
        };
        let recovery = watchdog(
            "selected execution exposes committed recovery",
            execution_page(pending),
        )
        .await
        .unwrap();
        let recovering = &recovery["execution_change"]["execution"];
        assert_eq!(recovering["run_id"], running["run_id"], "{recovery}");
        assert_eq!(recovering["turn_id"], running["turn_id"]);
        assert_eq!(recovering["recovering"], true);
        assert!(recovering["recovery_reason"].is_string(), "{recovery}");
        assert!(
            !recovery["recovery_transitions"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let saved_recovery = rpc(&control, baseline()).await;
        assert_eq!(saved_recovery["execution"], *recovering);
        let (admitted, pending) = subscribe(wait(
            &saved_recovery["change_cursor"],
            WATCHDOG.as_secs() * 2_000,
        ));
        watchdog("selected execution native wait armed", admitted)
            .await
            .unwrap()
            .unwrap();
        rpc(
            &control,
            Command::RunRetry(
                serde_json::from_value(json!({"run_id":accepted["run_id"]})).unwrap(),
            ),
        )
        .await;
        let resumed = watchdog(
            "selected execution exposes committed recovery exit",
            pending,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            resumed["execution_change"]["execution"], running,
            "{resumed}"
        );
        let (_, held_original) = incoming(&mut requests).await;
        let queued = rpc(&control, send(&thread)).await;
        assert_eq!(queued["run_id"], running["run_id"]);
        // Hold the producer before settlement, after the separate cancellation notices.
        let (settling, reached) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        assert!(
            control
                .interrupt_settlement_barrier
                .lock()
                .unwrap()
                .replace((settling, resume))
                .is_none()
        );
        let requested = rpc(
            &control,
            Command::TurnInterrupt(crate::protocol::TurnTarget {
                turn_id: running["turn_id"].as_str().unwrap().into(),
            }),
        )
        .await;
        assert_eq!(requested["requested"], true);
        watchdog("driver reached interruption settlement", reached)
            .await
            .unwrap()
            .unwrap();
        let before_settlement = rpc(&control, baseline()).await;
        assert_eq!(before_settlement["execution"], running);
        let (ready, waiting) = subscribe(wait(
            &before_settlement["change_cursor"],
            WATCHDOG.as_secs() * 2_000,
        ));
        watchdog("replacement witness armed", ready)
            .await
            .unwrap()
            .unwrap();
        release.send(()).unwrap();
        let replacement = watchdog("first native settlement reply", waiting)
            .await
            .unwrap()
            .unwrap();
        let (next_input, provider) = incoming(&mut requests).await;
        drop(held_original);
        let marker = next_input["input"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|item| item["content"].as_array().into_iter().flatten())
            .filter_map(|part| part["text"].as_str())
            .filter_map(|text| text.strip_prefix("Shellboy event v1: "))
            .filter_map(|body| serde_json::from_str::<Value>(body).ok())
            .find(|event| {
                event["kind"] == "turn_interrupted"
                    || event["payload"]["kind"] == "turn_interrupted"
            })
            .expect("replacement model request carries the interruption event");
        let change = marker.get("change").unwrap_or(&marker["payload"]["change"]);
        let execution = &replacement["execution_change"]["execution"];
        assert_eq!(execution["run_id"], running["run_id"], "{replacement}");
        assert!(execution["turn_id"].is_string());
        assert_ne!(execution["turn_id"], running["turn_id"]);
        assert_eq!(execution["turn_id"], change["new_turn_id"]);
        let replacement_saved = rpc(&control, baseline()).await;
        assert_eq!(replacement_saved["execution"], *execution);

        let (admitted, pending) = subscribe(wait(
            &replacement_saved["change_cursor"],
            WATCHDOG.as_secs() * 2_000,
        ));
        watchdog("oversize execution wait armed", admitted)
            .await
            .unwrap()
            .unwrap();
        provider.send(json!({"status":"failed", "error":{"code":"invalid_request_error", "message":"x".repeat(12 * 1024)}})).unwrap();
        let lost = watchdog("oversize recovery is a scoped gap", execution_page(pending))
            .await
            .unwrap();
        assert_eq!(
            lost["execution_change"],
            json!({"status":"gap", "thread_id":thread}),
            "{lost}"
        );
        let unavailable = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                baseline(),
            ))
            .await;
        assert_eq!(
            unavailable.error.unwrap().code,
            ErrorCode::TargetUnavailable
        );

        control.shutdown().await.unwrap();
        owner.db.shutdown().await.unwrap();
        serving.abort();
    }

    #[tokio::test]
    async fn selected_execution_distinguishes_existing_idle_from_deleted() {
        use crate::control::model_fixture::{fixture, rpc};
        use crate::test_watchdog::{WATCHDOG, watchdog};
        let (_root, owner, control, _requests, serving) = fixture().await;
        let created = rpc(
            &control,
            Command::ThreadCreate(serde_json::from_value(json!({})).unwrap()),
        )
        .await;
        let thread = created["thread_id"].as_str().unwrap();
        let baseline = || {
            Command::ThreadGet(
                serde_json::from_value(json!({"thread_id": thread, "include_execution": true}))
                    .unwrap(),
            )
        };
        let idle = rpc(&control, baseline()).await;
        assert_eq!(
            idle["execution"],
            json!({"thread_id": thread, "run_id": null, "turn_id": null, "recovering": false})
        );
        let args: EventsWaitArgs = serde_json::from_value(json!({
            "thread_ids":[thread], "execution_thread_id":thread, "change_cursor":idle["change_cursor"], "timeout_ms":WATCHDOG.as_secs() * 2_000
        })).unwrap();
        let admitted = control.observe_events_wait_admission(args.clone());
        let pending = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(args)).await }
        });
        watchdog("idle Thread deletion wait armed", admitted)
            .await
            .unwrap()
            .unwrap();
        rpc(
            &control,
            Command::ThreadDelete(crate::protocol::ThreadDeleteArgs {
                thread_id: thread.into(),
                descendants: false,
                preview_marker: None,
            }),
        )
        .await;
        let page = watchdog("deleted Thread yields a gap, not an idle image", pending)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            page["execution_change"],
            json!({"status":"gap", "thread_id":thread})
        );
        assert!(
            page["changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|notice| notice["thread_id"] == thread)
        );
        let absent = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                baseline(),
            ))
            .await;
        assert_eq!(absent.error.unwrap().code, ErrorCode::TargetUnavailable);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        serving.abort();
    }

    /// #763: the image carries the newest ended attempt's report, so the commit that
    /// ends an attempt publishes it even when the Turn keeps running (a tool call).
    #[cfg(unix)]
    #[tokio::test]
    async fn ending_an_attempt_in_a_running_turn_publishes_the_selected_execution() {
        use crate::control::model_fixture::{answer, fixture, incoming, rpc, start, tool};
        let (_root, owner, control, mut requests, serving) = fixture().await;
        let thread = start(&control).await;
        // Provider admission follows the committed attempt, so this cut is after it.
        let (_, first) = incoming(&mut requests).await;
        let baseline = rpc(
            &control,
            Command::ThreadGet(
                serde_json::from_value(json!({"thread_id": thread, "include_execution": true}))
                    .unwrap(),
            ),
        )
        .await;
        first.send(tool("true")).unwrap();
        // The tool result is sent only after the first attempt ended and its call ran.
        let (_, second) = incoming(&mut requests).await;
        let page = rpc(
            &control,
            Command::EventsWait(
                serde_json::from_value(json!({
                    "thread_ids": [thread], "execution_thread_id": thread,
                    "change_cursor": baseline["change_cursor"], "timeout_ms": 0
                }))
                .unwrap(),
            ),
        )
        .await;
        // A late reader gets the retained mark as a gap, never silence.
        assert_eq!(
            page["execution_change"],
            json!({"status": "gap", "thread_id": thread}),
            "{page}"
        );
        second.send(answer()).unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        serving.abort();
    }

    #[tokio::test]
    async fn waiting_exact_summary_observes_first_child_without_refresh_and_resume_gets_hint() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(
            &config,
            r#"default_connection="fixture"
default_model="fixture"
[connections.fixture]
base_url="http://127.0.0.1:1"
"#,
        )
        .unwrap();
        let owner = crate::app::DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let request = |command| async {
            let id = format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            );
            let response = control
                .request(crate::protocol::Request::new(id, command))
                .await;
            assert!(response.ok, "{:?}", response.error);
            response.result.unwrap()
        };
        let create = |parent_thread_id| {
            Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id,
            })
        };
        let parent = request(create(None)).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let list = || {
            Command::ThreadList(crate::protocol::ThreadListArgs {
                thread_ids: Some(vec![parent.clone()]),
                ..Default::default()
            })
        };
        let baseline = request(list()).await;
        assert_eq!(baseline["items"][0]["has_children"], false);
        let wait = |timeout_ms| EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(baseline["change_cursor"].as_str().unwrap().to_owned()),
            thread_ids: vec![parent.clone()],
            timeout_ms,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            history_thread_ids: Vec::new(),
            outputs_thread_ids: Vec::new(),
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
        };
        // Poll the production wait handler before submitting the mutation.
        let (result, _) = tokio::join!(biased;
            control.runtime_events_wait("test-events", wait(30_000), CancellationToken::new()),
            request(create(Some(parent.clone()))),
        );
        let page = result.unwrap();
        let image = &page["changes"][0]["summary"];
        assert_eq!(image["has_children"], true);
        let mut expected = request(list()).await["items"][0].clone();
        expected["active"] = json!(false);
        assert_eq!(image, &expected);
        let resumed = request(Command::EventsWait(wait(0))).await;
        assert_eq!(resumed["changes"][0]["thread_id"], parent);
        assert!(resumed["changes"][0].get("summary").is_none());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn saved_detail_revision_tracks_settings_in_exact_summary_images() {
        use super::super::model_fixture::{fixture_with_settings, rpc};
        use crate::protocol::{ThreadCreateArgs, ThreadListArgs};

        let (root, owner, control, _provider, server) =
            fixture_with_settings("[connections.second]\nbase_url='http://127.0.0.1:1'\n").await;
        let thread = rpc(
            &control,
            Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            }),
        )
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let list = || {
            Command::ThreadList(ThreadListArgs {
                thread_ids: Some(vec![thread.clone()]),
                ..Default::default()
            })
        };
        let agents = root.path().join("custom.md");
        std::fs::write(&agents, "test instructions").unwrap();
        let work = root.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let mut baseline = rpc(&control, list()).await;
        for (field, value, changed) in [
            ("title", json!("summary only"), false),
            ("cwd", json!(work), true),
            ("cwd", json!(work), false),
            ("connection", json!("second"), true),
            ("model", json!("another-model"), true),
            ("effort", json!("high"), true),
            ("agents", json!(agents), true),
            ("auto_compact_at", json!("50000"), true),
            ("auto_compact_target_percent", json!("70"), true),
            ("summary_max_chars", json!("12000"), true),
            ("max_tokens", json!("4096"), true),
            ("spill", json!("off"), true),
            ("spill", json!("off"), false),
            ("spill", json!(""), true),
        ] {
            let mut args = json!({"thread_id": thread});
            args[field] = value;
            let wait = EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: Some(baseline["change_cursor"].as_str().unwrap().into()),
                thread_ids: vec![thread.clone()],
                timeout_ms: 30_000,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            };
            let admitted = control.observe_events_wait_admission(wait.clone());
            let pending = tokio::spawn({
                let control = control.clone();
                async move { rpc(&control, Command::EventsWait(wait)).await }
            });
            crate::test_watchdog::watchdog("saved detail History wait is armed", admitted)
                .await
                .unwrap()
                .unwrap();
            rpc(
                &control,
                Command::ThreadSet(serde_json::from_value(args).unwrap()),
            )
            .await;
            let page = crate::test_watchdog::watchdog("saved detail summary image", pending)
                .await
                .unwrap()
                .unwrap();
            let image = &page["changes"][0]["summary"];
            let previous = baseline["items"][0]["detail_revision"].as_u64().unwrap();
            let next = image["detail_revision"].as_u64().unwrap();
            if changed {
                assert!(next > previous, "{field}");
            } else {
                assert_eq!(next, previous, "{field}");
            }
            let detail = rpc(
                &control,
                Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    thread_id: Some(thread.clone()),
                    display: false,
                    include_execution: false,
                }),
            )
            .await;
            assert_eq!(detail["detail_revision"], next, "{field}");
            if field == "max_tokens" {
                assert_eq!(detail["max_tokens"], 4096);
            }
            baseline = rpc(&control, list()).await;
            let mut expected = baseline["items"][0].clone();
            expected["active"] = json!(false);
            assert_eq!(image, &expected);
        }
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    // The outer watchdog fails first; the request deadline cannot rescue a lost wake.
    const ARMED_NAMED_WAIT_MS: u64 = crate::test_watchdog::WATCHDOG.as_secs() * 2_000;

    fn named_wait_fixture_unit(
        recipients: impl IntoIterator<Item = String>,
    ) -> super::super::named_requests::Batch {
        use super::super::named_requests::{Batch, Effect};
        use shellboy_protocol::event_reply::NamedRequestDisposition;
        let mut batch = Batch::default();
        for (index, name) in recipients.into_iter().enumerate() {
            batch.record(Effect::from_identity(
                &format!("fixture-{index}"),
                true,
                Some(&name),
                NamedRequestDisposition::Ignored,
            ));
        }
        batch
    }

    fn named_wait_fixture_args(
        recipient: Option<&str>,
        cursor: Option<&Value>,
        filtered: bool,
    ) -> EventsWaitArgs {
        EventsWaitArgs {
            execution_thread_id: None,

            change_cursor: cursor.map(|page| page["change_cursor"].as_str().unwrap().into()),
            history_display: false,
            named_request_recipient: recipient.map(str::to_owned),
            named_request_fence: None,
            thread_ids: if filtered {
                vec!["unrelated-thread".into()]
            } else {
                vec![]
            },
            timeout_ms: 0,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            history_thread_ids: vec![],
            outputs_thread_ids: Vec::new(),
        }
    }

    fn assert_named_gap(page: &Value) {
        assert_eq!(page["status"], "changed");
        assert_eq!(page["named_request_changes"], json!({"gap":true}));
    }

    #[tokio::test]
    async fn recipient_index_eviction_wakes_an_already_armed_named_wait_only() {
        use super::super::model_fixture::{fixture, rpc};
        let (_root, owner, control, _model, server) = fixture().await;
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let old = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(None, None, true)),
        )
        .await;
        let publish = |name: String| {
            let batch = named_wait_fixture_unit([name]);
            control
                .change_clock
                .record_committed_named([], |_| None, &db, &batch);
        };
        publish("evicted".into());
        let covered = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(None, None, true)),
        )
        .await;
        let mut wait = named_wait_fixture_args(Some("watching"), Some(&old), true);
        wait.timeout_ms = ARMED_NAMED_WAIT_MS;
        let admitted = control.observe_events_wait_admission(wait.clone());
        let pending = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(wait)).await }
        });
        // On the current-thread runtime, the observer registers and reaches its
        // quiet wait before this task resumes. The filtered Thread and exact
        // recipient keys do not match any publication below.
        crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        for n in 0..super::super::change_clock::MAX_CHANGE_THREADS {
            publish(format!("recipient-{n}"));
        }
        assert_named_gap(
            &crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
                .await
                .unwrap()
                .unwrap(),
        );
        for (recipient, baseline) in [(None, &old), (Some("unrelated"), &covered)] {
            let page = rpc(
                &control,
                Command::EventsWait(named_wait_fixture_args(recipient, Some(baseline), true)),
            )
            .await;
            assert_eq!(page["status"], "timeout");
            assert!(page.get("named_request_changes").is_none());
        }
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn oversized_named_commits_report_gaps_without_partial_facts() {
        use super::super::model_fixture::{fixture, rpc};
        let (_root, owner, control, _model, server) = fixture().await;
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let baseline = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(None, None, true)),
        )
        .await;
        let mut wait = named_wait_fixture_args(Some("first"), Some(&baseline), true);
        wait.timeout_ms = ARMED_NAMED_WAIT_MS;
        let admitted = control.observe_events_wait_admission(wait.clone());
        let pending = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(wait)).await }
        });
        crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        let batch = named_wait_fixture_unit((0..=MAX_EVENT_CHANGES).map(|n| {
            if n == MAX_EVENT_CHANGES {
                "last"
            } else {
                "first"
            }
            .to_owned()
        }));
        control
            .change_clock
            .record_committed_named([], |_| None, &db, &batch);
        assert_named_gap(
            &crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
                .await
                .unwrap()
                .unwrap(),
        );
        assert_named_gap(
            &rpc(
                &control,
                Command::EventsWait(named_wait_fixture_args(Some("last"), Some(&baseline), true)),
            )
            .await,
        );
        let unrelated = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(
                Some("unrelated"),
                Some(&baseline),
                true,
            )),
        )
        .await;
        assert_eq!(unrelated["status"], "timeout");
        assert!(unrelated.get("named_request_changes").is_none());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn advancing_native_page_reports_coalesced_named_loss_at_its_fence() {
        use super::super::model_fixture::{fixture, rpc};
        let (_root, owner, control, _model, server) = fixture().await;
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let baseline = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(None, None, false)),
        )
        .await;
        let batch = named_wait_fixture_unit(["reviewer".into()]);
        control
            .change_clock
            .record_committed_named(["shared"], |_| None, &db, &batch);
        for n in 0..MAX_EVENT_CHANGES {
            control.change_clock.record(&format!("changed-{n}"));
        }
        for _ in 0..2 {
            control
                .change_clock
                .record_committed_named(["shared"], |_| None, &db, &batch);
        }
        let page = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(
                Some("reviewer"),
                Some(&baseline),
                false,
            )),
        )
        .await;
        assert_eq!(page["more"], true);
        assert_named_gap(&page);
        let unrelated = rpc(
            &control,
            Command::EventsWait(named_wait_fixture_args(
                Some("unrelated"),
                Some(&baseline),
                false,
            )),
        )
        .await;
        assert_eq!(unrelated["status"], "changed");
        assert_eq!(unrelated["more"], true);
        assert!(unrelated.get("named_request_changes").is_none());
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn named_request_wait_delivers_saved_membership_and_repairs_unoffered_changes() {
        use super::super::model_fixture::{fixture_with_settings, rpc, start, tool};
        use crate::protocol::{
            Deliver, MessageAskArgs, MessageCancelArgs, MessageIgnoreArgs, MessageListArgs,
            MessageReplyArgs, Origin, ThreadDeleteArgs, TypedMessageReply,
        };
        use tokio::io::{AsyncBufReadExt, BufReader};

        // The shell below stops its own Run, which Core ends after the reply grace; the
        // test waits for the Run's end event and never for the reply.
        let (_root, owner, control, mut model, server) =
            fixture_with_settings("self_reply_grace_ms=100\n").await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = start(&control).await;
        let (_, response) = model.recv().await.unwrap();
        // The real model shell reports its owner-issued origin. Keeping stdin
        // open preserves the origin until the authenticated mutations finish.
        response.send(tool(&format!(r#"bash -c 'exec 3>/dev/tcp/127.0.0.1/{port}; printf "%s\n" "$SHELLBOY_INSTANCE_ID" "$SHELLBOY_THREAD_ID" "$SHELLBOY_RUN_ID" "$SHELLBOY_TURN_ID" "$SHELLBOY_EXECUTION_ID" "$SHELLBOY_ORIGIN_TOKEN" >&3; exec 3>&-; cat'"#))).unwrap();
        let mut shell = BufReader::new(listener.accept().await.unwrap().0).lines();
        let origin = Origin {
            instance_id: shell.next_line().await.unwrap().unwrap(),
            thread_id: shell.next_line().await.unwrap().unwrap(),
            run_id: shell.next_line().await.unwrap().unwrap(),
            turn_id: shell.next_line().await.unwrap().unwrap(),
            execution_id: shell.next_line().await.unwrap().unwrap(),
            token: shell.next_line().await.unwrap().unwrap(),
        };
        assert_eq!(origin.thread_id, thread);
        let request_with_origin = |command: Command| {
            let mut request = Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                command,
            );
            request.origin = Some(origin.clone());
            async {
                let response = control.request(request).await;
                assert!(response.ok, "{:?}", response.error);
                response.result.unwrap()
            }
        };
        let baseline = || {
            rpc(
                &control,
                Command::MessageList(MessageListArgs {
                    reply_state: None,
                    owed_by_thread_id: None,
                    asked_by_thread_id: None,
                    to: Some("reviewer".into()),
                    limit: 16,
                    cursor: None,
                    include_change_cursor: true,
                }),
            )
        };
        let ask = |schema: Option<Value>| {
            request_with_origin(Command::MessageAsk(MessageAskArgs {
                answer_schema: schema.map(|value| value.as_object().unwrap().clone()),
                human: false,
                sender_label: None,
                thread_id: None,
                to: Some("reviewer".into()),
                deliver: Deliver::Next,
                text: "Choose a direction".into(),
            }))
        };

        let wait = |page: &Value, name: &str, timeout_ms| EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(page["change_cursor"].as_str().unwrap().into()),
            thread_ids: vec![],
            timeout_ms,
            include_text: false,
            include_reasoning_activity: false,
            include_output: false,
            history_thread_ids: vec![],
            outputs_thread_ids: Vec::new(),
            history_display: false,
            named_request_recipient: Some(name.into()),
            named_request_fence: None,
        };
        let arm = |args: EventsWaitArgs| {
            let admitted = control.observe_events_wait_admission(args.clone());
            let pending = tokio::spawn({
                let control = control.clone();
                async move { rpc(&control, Command::EventsWait(args)).await }
            });
            (admitted, pending)
        };
        let empty = baseline().await;
        let crossing = wait(&empty, "reviewer", ARMED_NAMED_WAIT_MS);
        let (admitted, ready) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        assert!(
            control
                .events_wait_admission
                .lock()
                .unwrap()
                .replace(super::super::EventsWaitAdmission {
                    args: crossing.clone(),
                    admitted,
                    resume: Some(resume)
                })
                .is_none()
        );
        let crossing = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(crossing)).await }
        });
        crate::test_watchdog::watchdog("native C10 wait armed before page fence", ready)
            .await
            .unwrap()
            .unwrap();
        let create = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let ordinary = rpc(&control, create()).await;
        let between = baseline().await;
        assert_ne!(between["change_cursor"], empty["change_cursor"]);
        assert!(between["items"].as_array().unwrap().is_empty());
        let request = ask(None).await;
        release.send(()).unwrap();
        let message = request["message_id"].as_str().unwrap();
        let page = crate::test_watchdog::watchdog(
            "native C10 wait crosses C11 and delivers C12",
            crossing,
        )
        .await
        .unwrap()
        .unwrap();
        assert_ne!(page["change_cursor"], between["change_cursor"]);
        assert!(
            page["changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|change| change["thread_id"] == ordinary["thread_id"])
        );
        let listed = baseline().await;
        assert_eq!(
            page["named_request_changes"],
            json!({"gap":false,"facts":[{
                "recipient":"reviewer","message_id":message,"disposition":"pending","row":listed["items"][0]
            }]})
        );
        let unit = page["named_request_unit_cursor"].as_str().unwrap();
        let join = |position: &Value, baseline: &Value, unit: Option<&str>| {
            let mut args = wait(position, "reviewer", ARMED_NAMED_WAIT_MS);
            args.named_request_fence = Some(crate::protocol::NamedRequestFence {
                page_cursor: baseline["change_cursor"].as_str().unwrap().into(),
                unit_cursor: unit.map(str::to_owned),
            });
            Command::EventsWait(args)
        };
        let after_crossing = rpc(&control, create()).await;
        // The owner publishes on its own after this fixture's shell has started (the
        // foreground start notice), so the head can move between any two reads. A
        // contract is stated against reads that bracket it, never one read's equality
        // with another.
        let seq = |page: &Value| {
            EventCursor::decode(page["change_cursor"].as_str().unwrap())
                .unwrap()
                .seq
        };
        let head_before_join = baseline().await;
        let joined = crate::test_watchdog::watchdog(
            "native join does not wait for another mutation",
            rpc(&control, join(&page, &between, Some(unit))),
        )
        .await
        .unwrap();
        assert_eq!(
            joined["named_request_fence"],
            json!({"position":"before", "coverage":"apply_unit"})
        );
        assert!(
            joined.get("named_request_changes").is_none(),
            "join must not replay the held unit"
        );
        let advanced = baseline().await;
        assert_ne!(joined["change_cursor"], page["change_cursor"]);
        // The join page ends no earlier than the head the join began from, and no later
        // than the head read after it.
        assert!((seq(&head_before_join)..=seq(&advanced)).contains(&seq(&joined)));
        assert!(
            joined["changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|change| change["thread_id"] == after_crossing["thread_id"])
        );
        let mut unenrolled = wait(&between, "reviewer", 0);
        unenrolled.named_request_recipient = None;
        let unenrolled = rpc(&control, Command::EventsWait(unenrolled)).await;
        // The unenrolled wait reads the head after the join did.
        assert!(seq(&unenrolled) >= seq(&joined));
        assert!(unenrolled.get("named_request_changes").is_none());
        assert!(unenrolled.get("named_request_unit_cursor").is_none());
        let missed = rpc(&control, join(&unenrolled, &between, None)).await;
        assert_eq!(
            missed["named_request_fence"],
            json!({"position":"before", "coverage":"gap"})
        );
        let equal = rpc(&control, join(&listed, &listed, Some(unit))).await;
        assert_eq!(
            equal["named_request_fence"],
            json!({"position":"at", "coverage":"covered"})
        );
        let forward = rpc(&control, join(&empty, &between, None)).await;
        assert_eq!(
            forward["named_request_fence"],
            json!({"position":"after", "coverage":"not_reached"})
        );
        let already_saved = rpc(&control, join(&advanced, &listed, Some(unit))).await;
        assert_eq!(
            already_saved["named_request_fence"],
            json!({"position":"before", "coverage":"covered"})
        );
        let Command::EventsWait(valid) = join(&page, &between, Some(unit)) else {
            unreachable!()
        };
        let mut wrong_name = valid.clone();
        wrong_name.named_request_recipient = Some("other".into());
        let mut wrong_owner = valid.clone();
        wrong_owner
            .named_request_fence
            .as_mut()
            .unwrap()
            .page_cursor = EventCursor {
            v: 1,
            instance_id: uuid::Uuid::new_v4().to_string(),
            seq: 0,
        }
        .encode();
        let mut malformed = valid;
        malformed.named_request_fence.as_mut().unwrap().unit_cursor = Some("malformed".into());
        for args in [wrong_name, wrong_owner, malformed] {
            let rejected = control
                .request(Request::new(
                    format!(
                        "{}:{}",
                        control.store.operation_epoch.current(),
                        uuid::Uuid::new_v4()
                    ),
                    Command::EventsWait(args),
                ))
                .await;
            assert!(!rejected.ok);
        }
        let unrelated = rpc(&control, Command::EventsWait(wait(&empty, "other", 0))).await;
        assert!(unrelated.get("named_request_changes").is_none());
        assert!(unrelated.get("named_request_unit_cursor").is_none());

        let (admitted, pending) = arm(wait(&advanced, "reviewer", ARMED_NAMED_WAIT_MS));
        crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        rpc(
            &control,
            Command::MessageIgnore(MessageIgnoreArgs {
                message_id: message.into(),
            }),
        )
        .await;
        let page = crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            page["named_request_changes"],
            json!({"gap":false,"facts":[{
                "recipient":"reviewer","message_id":message,"disposition":"ignored"
            }]})
        );
        let new = ask(None).await;
        let missed = rpc(&control, Command::EventsWait(wait(&page, "reviewer", 0))).await;
        assert_eq!(missed["named_request_changes"], json!({"gap":true}));
        assert!(missed.get("named_request_unit_cursor").is_none());
        let repaired = baseline().await;
        assert_eq!(repaired["items"].as_array().unwrap().len(), 1);
        assert_eq!(repaired["items"][0]["message_id"], new["message_id"]);
        let quiet = rpc(
            &control,
            Command::EventsWait(wait(&repaired, "reviewer", 0)),
        )
        .await;
        assert!(quiet.get("named_request_changes").is_none());
        let schema = json!({"type":"object","title":"Choice","properties":{"choice":{"type":"string","oneOf":[{"const":"review","title":"Review"}]}},"required":["choice"]});
        let typed = ask(Some(schema)).await;
        let cancelled = ask(None).await;
        let deleted = ask(None).await;
        let paged = |cursor: Option<String>, limit, include_change_cursor| {
            rpc(
                &control,
                Command::MessageList(MessageListArgs {
                    reply_state: None,
                    owed_by_thread_id: None,
                    asked_by_thread_id: None,
                    to: Some("reviewer".into()),
                    limit,
                    include_change_cursor,
                    cursor,
                }),
            )
        };
        let first = paged(None, 1, true).await;
        let second = paged(
            Some(first["next_cursor"].as_str().unwrap().into()),
            1,
            false,
        )
        .await;
        assert!(second.get("change_cursor").is_none());
        let second_row = &second["items"][0];
        let all = baseline().await;
        assert_eq!(second_row, &all["items"][1]);
        assert_eq!(second_row["thread_id"], thread);
        assert!(second_row["order_key"].is_array());
        let message_id = |saved: &Value| saved["message_id"].as_str().unwrap().to_owned();
        let terminal = |page: &Value, message: &Value, disposition: &str| {
            assert_eq!(
                page["named_request_changes"],
                json!({"gap":false,"facts":[{
                    "recipient":"reviewer", "message_id":message["message_id"], "disposition":disposition
                }]})
            );
        };
        for (message, command) in [
            (
                &new,
                Command::MessageReply(MessageReplyArgs::Text {
                    message_id: message_id(&new),
                    text: "Review it".into(),
                    sender_label: None,
                }),
            ),
            (
                &typed,
                Command::MessageReply(MessageReplyArgs::Typed(TypedMessageReply::Accept {
                    message_id: message_id(&typed),
                    answer: json!({"choice":"review"}).as_object().unwrap().clone(),
                    sender_label: None,
                })),
            ),
        ] {
            let (admitted, pending) = arm(wait(&baseline().await, "reviewer", ARMED_NAMED_WAIT_MS));
            crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
                .await
                .unwrap()
                .unwrap();
            rpc(&control, command).await;
            terminal(
                &crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
                    .await
                    .unwrap()
                    .unwrap(),
                message,
                "replied",
            );
        }
        let (admitted, pending) = arm(wait(&baseline().await, "reviewer", ARMED_NAMED_WAIT_MS));
        crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        request_with_origin(Command::MessageCancel(MessageCancelArgs {
            message_ids: vec![message_id(&cancelled)],
        }))
        .await;
        terminal(
            &crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
                .await
                .unwrap()
                .unwrap(),
            &cancelled,
            "cancelled",
        );

        // Keep the enrolled wait pending while the ordinary commit advances
        // the clock and More takes its own cut before the close.
        let added = [ask(None).await, ask(None).await];
        let all = baseline().await;
        let limit = if all["items"][1]["message_id"] == deleted["message_id"] {
            2
        } else {
            1
        };
        let prefix = paged(None, limit, true).await;
        let crossing = wait(&prefix, "reviewer", ARMED_NAMED_WAIT_MS);
        let (admitted, ready) = tokio::sync::oneshot::channel();
        let (release, resume) = tokio::sync::oneshot::channel();
        assert!(
            control
                .events_wait_admission
                .lock()
                .unwrap()
                .replace(super::super::EventsWaitAdmission {
                    args: crossing.clone(),
                    admitted,
                    resume: Some(resume),
                })
                .is_none()
        );
        let crossing = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(crossing)).await }
        });
        crate::test_watchdog::watchdog("native wait armed before More", ready)
            .await
            .unwrap()
            .unwrap();
        rpc(&control, create()).await;
        let seek = prefix["next_cursor"].as_str().unwrap();
        let more = paged(Some(seek.into()), limit, true).await;
        assert_ne!(more["change_cursor"], prefix["change_cursor"]);
        let closing = more["items"][0].clone();
        assert_ne!(closing["message_id"], deleted["message_id"]);
        assert!(
            !prefix["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["message_id"] == closing["message_id"])
        );
        rpc(
            &control,
            Command::MessageIgnore(MessageIgnoreArgs {
                message_id: message_id(&closing),
            }),
        )
        .await;
        release.send(()).unwrap();
        let crossed = crate::test_watchdog::watchdog("native close after More", crossing)
            .await
            .unwrap()
            .unwrap();
        terminal(&crossed, &closing, "ignored");
        let held = crossed["named_request_unit_cursor"].as_str().unwrap();
        let ordinary = rpc(&control, create()).await;
        let joined = rpc(&control, join(&crossed, &more, Some(held))).await;
        assert_eq!(joined["named_request_fence"]["position"], "before");
        assert_eq!(joined["named_request_fence"]["coverage"], "apply_unit");
        assert!(joined.get("named_request_changes").is_none());
        assert!(
            joined["changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["thread_id"] == ordinary["thread_id"])
        );
        let fresh_more = paged(Some(seek.into()), limit, true).await;
        assert!(
            !fresh_more["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["message_id"] == closing["message_id"])
        );
        let covered = rpc(&control, join(&fresh_more, &fresh_more, Some(held))).await;
        assert_eq!(covered["named_request_fence"]["position"], "at");
        assert_eq!(covered["named_request_fence"]["coverage"], "covered");

        for extra in added
            .iter()
            .filter(|extra| extra["message_id"] != closing["message_id"])
        {
            rpc(
                &control,
                Command::MessageIgnore(MessageIgnoreArgs {
                    message_id: message_id(extra),
                }),
            )
            .await;
        }

        let stop_reply = stop_run(&control, &thread, &origin.run_id).await;
        let settled = WaitArgs {
            conditions: vec![WaitCondition::RunEnded {
                run_id: origin.run_id.clone(),
            }],
            timeout_ms: 30_000,
            settlement_cursor: None,
        };
        assert_eq!(
            rpc(&control, Command::Wait(settled)).await["status"],
            "satisfied"
        );
        let (admitted, pending) = arm(wait(&baseline().await, "reviewer", ARMED_NAMED_WAIT_MS));
        crate::test_watchdog::watchdog("native named EventsWait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        rpc(
            &control,
            Command::ThreadDelete(ThreadDeleteArgs {
                thread_id: thread,
                descendants: false,
                preview_marker: None,
            }),
        )
        .await;
        terminal(
            &crate::test_watchdog::watchdog("armed native named EventsWait replies", pending)
                .await
                .unwrap()
                .unwrap(),
            &deleted,
            "recipient_deleted",
        );
        control.shutdown().await.unwrap();
        stop_reply.await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn armed_owner_wide_wait_delivers_real_active_admission_stop_and_duty_settlement() {
        use super::super::model_fixture::{answer, fixture, incoming, rpc, start};
        use crate::test_watchdog::watchdog;

        let (_root, owner, control, mut requests, server) = fixture().await;
        let baseline = || {
            rpc(
                &control,
                Command::ThreadActive(crate::protocol::ThreadActiveArgs {}),
            )
        };
        let arm = |position: Value, delivery_only: bool| {
            let control = control.clone();
            async move {
                let args = EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: Some(position["change_cursor"].as_str().unwrap().into()),
                    timeout_ms: 30_000,
                    ..serde_json::from_value(json!({})).unwrap()
                };
                let (admitted, ready) = tokio::sync::oneshot::channel();
                let (release, resume) = tokio::sync::oneshot::channel();
                assert!(
                    control
                        .events_wait_admission
                        .lock()
                        .unwrap()
                        .replace(super::super::EventsWaitAdmission {
                            args: args.clone(),
                            admitted,
                            resume: Some(resume),
                        })
                        .is_none()
                );
                let pending = tokio::spawn(async move {
                    if delivery_only {
                        control
                            .runtime_events_wait("test-events", args, CancellationToken::new())
                            .await
                            .unwrap()
                    } else {
                        rpc(&control, Command::EventsWait(args)).await
                    }
                });
                watchdog("owner-wide Active wait armed", ready)
                    .await
                    .unwrap()
                    .unwrap();
                (release, pending)
            }
        };
        let change = |page: Value, thread: &str| {
            page["changes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["thread_id"] == thread)
                .unwrap()
                .clone()
        };
        let (release, enter) = arm(baseline().await, false).await;
        let thread = start(&control).await;
        let provider = incoming(&mut requests).await;
        let running = baseline().await;
        let details = rpc(
            &control,
            Command::ThreadGet(crate::protocol::ThreadGetArgs {
                include_execution: false,
                thread_id: Some(thread.clone()),
                display: false,
            }),
        )
        .await;
        let run = details["run_id"].as_str().unwrap().to_owned();
        let turn = details["turn_id"].as_str().unwrap();
        release.send(()).unwrap();
        let entered = change(enter.await.unwrap(), &thread);
        // Attempt observation follows admission but cannot retag the earlier
        // full summary as an image of the later notice.
        assert_eq!(entered["active"], true, "{entered}");
        assert!(entered.get("summary").is_none(), "{entered}");

        let (release, renamed) = arm(running, false).await;
        let mut last_title = String::new();
        for i in 0..=crate::protocol::MAX_EVENT_CHANGES {
            last_title = format!("Committed title {i}");
            rpc(
                &control,
                Command::ThreadSet(Box::new(crate::protocol::ThreadSetArgs {
                    thread_id: Some(thread.clone()),
                    title: Some(last_title.clone()),
                    ..Default::default()
                })),
            )
            .await;
        }
        release.send(()).unwrap();
        let renamed = change(renamed.await.unwrap(), &thread);
        assert_eq!(renamed["summary"]["title"], last_title, "{renamed}");

        let (release, ask_wait) = arm(baseline().await, false).await;
        let origin = control
            .issue_execution_origin(&thread, &run, turn, "fixture-execution")
            .await;
        let ask_request = || {
            crate::protocol::Request::new(
                format!(
                    "{}:{}",
                    owner.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::MessageAsk(crate::protocol::MessageAskArgs {
                    answer_schema: None,
                    to: Some("human".into()),
                    human: false,
                    sender_label: None,
                    thread_id: None,
                    text: "Please choose a draft".into(),
                    deliver: crate::protocol::Deliver::Next,
                }),
            )
        };
        let accept_ask = |mut ask: crate::protocol::Request| {
            ask.origin = Some(origin.clone());
            let control = &control;
            async move {
                let asked = control.request(ask).await;
                assert!(asked.ok, "{:?}", asked.error);
                asked.result.unwrap()
            }
        };
        let asked = accept_ask(ask_request()).await;
        release.send(()).unwrap();
        let added = change(ask_wait.await.unwrap(), &thread);
        assert_eq!(added["summary"]["awaiting_named_count"], 1, "{added}");
        assert_eq!(added["summary"]["active"], true);

        let (release, ignored) = arm(baseline().await, false).await;
        rpc(
            &control,
            Command::MessageIgnore(crate::protocol::MessageIgnoreArgs {
                message_id: asked["message_id"].as_str().unwrap().into(),
            }),
        )
        .await;
        release.send(()).unwrap();
        let member = change(ignored.await.unwrap(), &thread);
        assert_eq!(member["summary"]["awaiting_named_count"], 0, "{member}");
        assert_eq!(member["summary"]["active"], true);

        let pending = accept_ask(ask_request()).await;
        control.retire_execution_origin(&origin.token).await;
        let message = pending["message_id"].as_str().unwrap();

        let (release, stop) = arm(baseline().await, false).await;
        let stop_reply = stop_run(&control, &thread, &run).await;
        drop(provider);
        let ended = rpc(
            &control,
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded { run_id: run }],
                timeout_ms: 30_000,
            }),
        )
        .await;
        assert_eq!(ended["status"], "satisfied", "{ended}");
        release.send(()).unwrap();
        let stopped = change(stop.await.unwrap(), &thread);
        assert_eq!(stopped["summary"]["activity"], "stopped", "{stopped}");
        assert_eq!(stopped["summary"]["awaiting_named_count"], 1, "{stopped}");
        assert_eq!(stopped["summary"]["active"], true, "{stopped}");
        let duty_only = baseline().await;
        assert_eq!(duty_only["items"].as_array().unwrap().len(), 1);
        assert_eq!(duty_only["items"][0]["activity"], "stopped");

        // Ignore ends the duty and starts a Run to deliver its outcome.
        // Observe that commit, then complete the notification Run through
        // the provider and observe the final inactive image on an armed wait.
        let (release, settled_duty) = arm(duty_only, false).await;
        rpc(
            &control,
            Command::MessageIgnore(crate::protocol::MessageIgnoreArgs {
                message_id: message.into(),
            }),
        )
        .await;
        let (_, outcome_reply) = incoming(&mut requests).await;
        release.send(()).unwrap();
        let member = change(settled_duty.await.unwrap(), &thread);
        assert!(
            member["active"] == true || member["summary"]["active"] == true,
            "{member}"
        );
        let outcome = baseline().await;
        assert_eq!(outcome["items"][0]["awaiting_named_count"], 0);
        let details = rpc(
            &control,
            Command::ThreadGet(crate::protocol::ThreadGetArgs {
                include_execution: false,
                thread_id: Some(thread.clone()),
                display: false,
            }),
        )
        .await;
        let outcome_run = details["run_id"].as_str().unwrap().to_owned();
        let (release, completion) = arm(outcome, false).await;
        outcome_reply.send(answer()).unwrap();
        let ended = rpc(
            &control,
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: outcome_run,
                }],
                timeout_ms: 30_000,
            }),
        )
        .await;
        assert_eq!(ended["status"], "satisfied", "{ended}");
        release.send(()).unwrap();
        let complete = change(completion.await.unwrap(), &thread);
        assert_eq!(complete["summary"]["activity"], "completed", "{complete}");
        assert_eq!(complete["summary"]["active"], false, "{complete}");
        // Hold the delivery itself, not a request-admission guard that
        // the final repair waits to drain.
        let (release, shutdown) = arm(baseline().await, true).await;
        control.shutdown().await.unwrap();
        stop_reply.await.unwrap();
        release.send(()).unwrap();
        let resync = shutdown.await.unwrap();
        assert_eq!(resync["status"], "resync_required", "{resync}");
        assert_eq!(resync["changes"], json!([]));
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn active_membership_notice_cannot_be_split_by_a_placement_page() {
        use super::super::model_fixture::{fixture, rpc};

        let (_root, owner, control, _requests, server) = fixture().await;
        let create = || Command::ThreadCreate(serde_json::from_value(json!({})).unwrap());
        let other = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let wait = |after: Option<String>| {
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: after,
                timeout_ms: 0,
                thread_ids: Vec::new(),
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            })
        };
        let baseline = rpc(&control, wait(None)).await;
        let thread = rpc(&control, create()).await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let clock = &control.change_clock;
        for placement in 0..=crate::protocol::MAX_EVENT_CHANGES {
            clock.record_shell_placement(&other, &format!("placement-{placement}"));
        }
        clock.record_active_preserving_notice(&thread);
        let page = rpc(
            &control,
            wait(Some(baseline["change_cursor"].as_str().unwrap().into())),
        )
        .await;
        assert_eq!(page["status"], "resync_required");
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn scoped_history_fence_reports_loss_before_crossing_a_placement_page() {
        use super::super::change_clock::{HistoryMutation, SelectedPathMutation};
        use super::super::model_fixture::{fixture, rpc};

        let (_root, owner, control, _requests, server) = fixture().await;
        let thread = rpc(
            &control,
            Command::ThreadCreate(serde_json::from_value(json!({})).unwrap()),
        )
        .await["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let wait = |after: Option<String>, scoped: bool| {
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: after,
                thread_ids: vec![thread.clone()],
                timeout_ms: 0,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                history_thread_ids: if scoped {
                    vec![thread.clone()]
                } else {
                    Vec::new()
                },
                history_display: scoped,
                outputs_thread_ids: Vec::new(),
                named_request_recipient: None,
                named_request_fence: None,
            })
        };
        let cursor = |page: &Value| page["change_cursor"].as_str().unwrap().to_owned();
        let before = cursor(&rpc(&control, wait(None, true)).await);
        let clock = &control.change_clock;
        let publish_lost = || {
            clock.record_with_history(
                [thread.as_str()],
                |_| None,
                None,
                Some(SelectedPathMutation::saved(
                    &thread,
                    HistoryMutation::CoverageLost,
                )),
                None,
                |_| None,
                None,
            )
        };
        publish_lost();
        for placement in 0..=crate::protocol::MAX_EVENT_CHANGES {
            clock.record_shell_placement(&thread, &format!("placement-{placement}"));
        }
        // The later History fact coalesces its earlier notice across the cutoff.
        publish_lost();
        let ordinary = rpc(&control, wait(Some(before.clone()), false)).await;
        assert_eq!(ordinary["status"], "changed");
        assert_eq!(ordinary["more"], true);
        let loss = rpc(&control, wait(Some(before), true)).await;
        assert_eq!(loss["status"], "resync_required");

        publish_lost();
        let loss = rpc(&control, wait(Some(cursor(&loss)), true)).await;
        assert_eq!(loss["changes"][0]["history_coverage_lost"], true);
        assert!(loss["changes"][0].get("history_revision").is_none());
        clock.record(&thread);
        let metadata = rpc(&control, wait(Some(cursor(&loss)), true)).await;
        assert_eq!(metadata["changes"][0]["thread_id"], thread);
        assert!(
            metadata["changes"][0]
                .get("history_coverage_lost")
                .is_none()
        );
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn saved_history_wait_delivers_real_adoption_and_never_replays_its_row() {
        use super::super::model_fixture::{answer, fixture, incoming, rpc, start};
        use crate::test_watchdog::watchdog;

        let (_root, owner, control, mut requests, server) = fixture().await;
        let thread = start(&control).await;
        let (_, provider_reply) = incoming(&mut requests).await;
        let window = |excerpt_chars| {
            Command::HistoryWindow(
                serde_json::from_value(json!({
                    "thread_id": thread, "items": true, "before": 0, "after": 0,
                    "excerpt_chars": excerpt_chars, "include_placement": true
                }))
                .unwrap(),
            )
        };
        let baseline = rpc(&control, window(crate::protocol::MAX_HISTORY_EXCERPT_CHARS)).await;
        let reply_id = baseline["placement"]["live"]["reply_id"].as_str().unwrap();
        let wait = EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: Some(baseline["change_cursor"].as_str().unwrap().into()),
            thread_ids: vec![thread.clone()],
            timeout_ms: 30_000,
            include_text: true,
            include_reasoning_activity: true,
            include_output: false,
            history_thread_ids: vec![thread.clone()],
            outputs_thread_ids: Vec::new(),
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
        };
        let live = rpc(
            &control,
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: None,
                ..wait.clone()
            }),
        )
        .await;
        let activity = live["reasoning_activity"].as_array().unwrap();
        assert_eq!(activity.len(), 1);
        let attempt = activity[0]["attempt_id"].clone();
        let admitted = control.observe_events_wait_admission(wait.clone());
        let mut pending = tokio::spawn({
            let control = control.clone();
            let wait = wait.clone();
            async move { rpc(&control, Command::EventsWait(wait)).await }
        });
        watchdog("public selected History wait is armed", async {
            tokio::select! {
                result = &mut pending => panic!("wait returned before adoption: {result:?}"),
                result = admitted => result.unwrap(),
            }
        })
        .await
        .unwrap();
        let display_wait = EventsWaitArgs {
            history_display: true,
            ..wait.clone()
        };
        let admitted = control.observe_events_wait_admission(display_wait.clone());
        let display_pending = tokio::spawn({
            let control = control.clone();
            async move { rpc(&control, Command::EventsWait(display_wait)).await }
        });
        watchdog("public display History wait is armed", admitted)
            .await
            .unwrap()
            .unwrap();
        let wildcard = EventsWaitArgs {
            execution_thread_id: None,
            thread_ids: Vec::new(),
            ..wait.clone()
        };
        let (admitted, wildcard_admitted) = tokio::sync::oneshot::channel();
        let (release_page, resume) = tokio::sync::oneshot::channel();
        assert!(
            control
                .events_wait_admission
                .lock()
                .unwrap()
                .replace(super::super::EventsWaitAdmission {
                    args: wildcard.clone(),
                    admitted,
                    resume: Some(resume)
                })
                .is_none()
        );
        let first_page = tokio::spawn({
            let control = control.clone();
            let wildcard = wildcard.clone();
            async move { rpc(&control, Command::EventsWait(wildcard)).await }
        });
        watchdog("wildcard History wait is armed", wildcard_admitted)
            .await
            .unwrap()
            .unwrap();
        // Hold the wildcard drain until the older marks and real append are visible.
        for i in 0..crate::protocol::MAX_EVENT_CHANGES {
            control.change_clock.record(&format!("other-{i}"));
        }
        // A delta for another Thread moves the same clock without waking this wait.
        let unrelated = control.change_clock.live_text_guard("unrelated", "stream");
        assert!(unrelated.record(0, "unrelated delta", false));
        provider_reply.send(answer()).unwrap();
        let offered = watchdog("public selected History append", pending)
            .await
            .unwrap()
            .unwrap();
        let image = &offered["changes"][0]["history"];
        assert!(image.get("display").is_none());
        let display_page = watchdog("public display History append", display_pending)
            .await
            .unwrap()
            .unwrap();
        let display_image = &display_page["changes"][0]["history"];
        let display_read = rpc(
            &control,
            Command::HistoryRead(
                serde_json::from_value(json!({
                    "node_id": reply_id, "display": { "position": { "kind": "tail" } }
                }))
                .unwrap(),
            ),
        )
        .await;
        assert_eq!(display_image["row"]["node_id"], reply_id);
        assert_eq!(display_image["row"]["excerpt"], "");
        assert!(display_image["row"].get("items").is_none());
        assert_eq!(display_image["display"]["text"], display_read["text"]);
        assert_eq!(
            display_image["display"]["projection"],
            display_read["display"]
        );
        let readback = rpc(&control, window(crate::protocol::MAX_HISTORY_EXCERPT_CHARS)).await;
        assert_eq!(
            image["base_revision"], baseline["revision"],
            "wait: {offered}, readback: {readback}"
        );
        assert_eq!(
            image["predecessor_node_id"],
            baseline["items"][0]["node_id"]
        );
        assert_eq!(image["revision"], readback["revision"]);
        assert_eq!(image["total"], readback["total"]);
        assert_eq!(image["row"], readback["items"][0]);
        assert_eq!(image["row"]["node_id"], reply_id);
        assert_eq!(offered["changes"][0]["thread_id"], thread);
        assert_eq!(offered["attempt_ends"].as_array().unwrap().len(), 1);
        assert_eq!(offered["attempt_ends"][0]["reply_id"], reply_id);
        assert_eq!(offered["attempt_ends"][0]["outcome"], "adopted");
        assert!(offered["live_text"].as_array().unwrap().is_empty());

        assert_eq!(offered["attempt_ends"][0]["attempt_id"], attempt);
        assert!(offered["reasoning_activity"].as_array().unwrap().is_empty());
        release_page.send(()).unwrap();
        let first_page = watchdog("wildcard History first page", first_page)
            .await
            .unwrap()
            .unwrap();
        let changes = first_page["changes"].as_array().unwrap();
        assert_eq!(changes.len(), crate::protocol::MAX_EVENT_CHANGES);
        assert!(changes.iter().all(|change| change["thread_id"] != thread));
        assert_eq!(first_page["more"], true);
        let later = rpc(
            &control,
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: Some(first_page["change_cursor"].as_str().unwrap().into()),
                ..wildcard
            }),
        )
        .await;
        let later_changes = later["changes"].as_array().unwrap();
        let keyed_hint = later_changes
            .iter()
            .find(|change| change["thread_id"] == thread)
            .unwrap();
        assert!(keyed_hint.get("history").is_none());

        let ordinary = rpc(&control, window(1)).await;
        assert!(ordinary.get("change_cursor").is_none());
        assert_eq!(ordinary["items"][0]["excerpt"], "d");
        assert_eq!(ordinary["items"][0]["excerpt_truncated"], true);
        let resumed = rpc(&control, Command::EventsWait(wait)).await;
        assert_eq!(resumed["changes"][0]["thread_id"], thread);
        assert!(resumed["changes"][0].get("history").is_none());
        drop(unrelated);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn public_cancel_replies_to_the_original_wait_but_refuses_active_mutation() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root.path().join("data");
        let owner =
            crate::app::DataOwner::start(Some(config), Some(data.clone()), root.path().into())
                .await
                .unwrap();
        owner.db.call(|db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('observer-target','/','','fixture','model','2026-01-01T00:00:00Z')", [])?;
            db.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES('observation-target','observer-target','live','2026-01-01T00:00:00Z')", [])?;
            Ok(())
        }).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        let pending = |id: String| async {
            let id = id;
            crate::test_watchdog::watchdog("exact operation is admitted", async {
                loop {
                    let changed = control.receipt_ready_for_test().notified();
                    tokio::pin!(changed);
                    changed.as_mut().enable();
                    let observed = crate::ipc::call(
                        &data,
                        Command::OperationGet(OperationTarget {
                            operation_id: id.clone(),
                        }),
                        None,
                        None,
                    )
                    .await
                    .unwrap();
                    if let Some(receipt) = observed.result {
                        assert_eq!(receipt["state"], "pending");
                        return;
                    }
                    assert_eq!(observed.error.unwrap().code, ErrorCode::OperationNotFound);
                    changed.await;
                }
            })
            .await
            .unwrap();
        };
        let request = |command, id| {
            let data = data.clone();
            tokio::spawn(async move {
                crate::ipc::call(&data, command, Some(id), None)
                    .await
                    .unwrap()
            })
        };
        let cancel = |operation_id| {
            crate::ipc::call(
                &data,
                Command::OperationCancel(OperationTarget { operation_id }),
                None,
                None,
            )
        };
        let wait_id = control.store.operation_epoch.mint();
        let original = request(
            Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: "observation-target".into(),
                }],
                timeout_ms: 60_000,
            }),
            wait_id.clone(),
        );
        pending(wait_id.clone()).await;
        let acknowledged = cancel(wait_id.clone()).await.unwrap();
        assert!(acknowledged.ok, "{:?}", acknowledged.error);
        let acknowledged = acknowledged.result.unwrap();
        assert_eq!(acknowledged["operation_id"], wait_id);
        assert_eq!(acknowledged["cancel_requested"], true);
        let response =
            crate::test_watchdog::watchdog("original Wait receives cancellation", original)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(response.operation_id, wait_id);
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.result.unwrap()["status"], "cancelled");

        let gate = control.config_write.lock().await;
        let mutation_id = control.store.operation_epoch.mint();
        let mutation = request(
            Command::ConfigSet(ConfigSetArgs {
                expected_hash: None,
                changes: vec![ConfigChange {
                    field: "ui.language".into(),
                    value: Some(json!("ja")),
                }],
            }),
            mutation_id.clone(),
        );
        pending(mutation_id.clone()).await;
        let error = cancel(mutation_id.clone()).await.unwrap().error.unwrap();
        assert_eq!(error.code, ErrorCode::InvalidState);
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "not_cancellable");
        assert_eq!(details["target_operation_id"], mutation_id);
        drop(gate);
        let response = crate::test_watchdog::watchdog("unaffected mutation completes", mutation)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.operation_id, mutation_id);
        assert!(response.ok, "{:?}", response.error);
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
