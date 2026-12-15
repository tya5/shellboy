//! `config.get` and `config.set`: file work on the owner's bounded control-file pool.
//! Live connection adoption is serialized with configuration and credential writes.
use super::*;
use crate::protocol::{ConfigChange, MAX_FRAME_BYTES};
use tokio::time::{Duration, Instant};

/// Keeps room for the response envelope around the largest allowed read.
const MAX_READ_RESULT_BYTES: usize = MAX_FRAME_BYTES - 1024 * 1024;
const MIN_FILE_TIMEOUT_MS: u64 = 1_000;

impl Control {
    pub(super) fn config_deadline(&self) -> Instant {
        // A tiny configured value must not make every settings call time out.
        let millis = self
            .store
            .config
            .io
            .file_prepare_timeout_ms
            .max(MIN_FILE_TIMEOUT_MS);
        Instant::now() + Duration::from_millis(millis)
    }

    pub(super) async fn config_move_notices(
        &self,
        disconnected: CancellationToken,
    ) -> Option<crate::config_edit::MoveNotices> {
        let config = self.store.config.clone();
        if config.docs_move.is_none() && config.instructions_move.is_none() {
            return None;
        }
        self.attachments
            .control_files()
            .execute(self.config_deadline(), disconnected, move || {
                Ok(crate::config_edit::move_notices(&config))
            })
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn config_get(
        &self,
        disconnected: CancellationToken,
    ) -> Result<Value, ApiError> {
        let config = self.store.config.clone();
        let key = self.definition_id_key;
        let result = self
            .attachments
            .control_files()
            .execute(self.config_deadline(), disconnected, move || {
                crate::config_edit::read_owner(&config, key)
            })
            .await?;
        if serde_json::to_vec(&result).map_or(usize::MAX, |bytes| bytes.len())
            > MAX_READ_RESULT_BYTES
        {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "The configuration is too large for one response",
            ));
        }
        Ok(result)
    }

    /// Not cancellable: a started write is finished and reported by its saved outcome.
    /// The receipt holds the caller and the result, which has no sensitive value.
    pub(super) async fn config_write(
        self: &Arc<Self>,
        expected_hash: Option<String>,
        changes: Option<Vec<ConfigChange>>,
        caller: Option<&Origin>,
    ) -> Result<Value, ApiError> {
        let path = self.selected_config_path()?;
        let config = self.store.config.clone();
        let clients = self.store.clients.clone();
        let change_clock = self.change_clock.clone();
        let control = self.clone();
        let runtime = tokio::runtime::Handle::current();
        let applied = self
            .config_write_job(move || {
                let previous = clients.snapshot();
                let applied = crate::config_edit::apply_live(
                    &path,
                    expected_hash.as_deref(),
                    changes.as_deref(),
                    &config,
                    &clients,
                )?;
                // Publish under the write guard even if the caller has stopped waiting.
                if applied.written || applied.applied_to_running_owner {
                    change_clock.record_config_changed();
                }
                if applied.applied_to_running_owner {
                    let current = clients.snapshot();
                    let changed = previous
                        .connections
                        .keys()
                        .filter_map(|name| {
                            let old = previous.agent(name)?;
                            (!current
                                .agent(name)
                                .is_some_and(|new| new.same_generation(old)))
                            .then(|| name.clone())
                        })
                        .collect::<Vec<_>>();
                    if !changed.is_empty() {
                        runtime.spawn(async move {
                            control.retire_stale_agent_generations(&changed).await;
                        });
                    }
                }
                Ok(applied)
            })
            .await?;
        let Value::Object(fields) = applied.result else {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Config edit result is not an object",
            ));
        };
        if applied.written || applied.applied_to_running_owner {
            let ids = caller.map_or_else(crate::diagnostics::DiagnosticIds::default, |origin| {
                crate::diagnostics::DiagnosticIds {
                    attempt_id: None,
                    thread_id: Some(origin.thread_id.clone()),
                    run_id: Some(origin.run_id.clone()),
                    turn_id: Some(origin.turn_id.clone()),
                    execution_id: Some(origin.execution_id.clone()),
                }
            });
            self.diagnostics.record_config_change(ids, applied.fields);
        }
        super::runtime::encode_result(
            crate::protocol::ConfigSetResult {
                changed_by: caller.map(Origin::identity),
                hint: applied.hint.map(str::to_owned),
                fields: fields.into_iter().collect(),
            },
            ErrorCode::InvalidState,
            "Cannot encode config edit result",
        )
    }
    fn selected_config_path(&self) -> Result<PathBuf, ApiError> {
        self.store
            .config
            .source
            .as_ref()
            .map(|source| source.path.clone())
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "This owner was started without a configuration path",
                )
            })
    }

    async fn config_write_job<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let deadline = self.config_deadline();
        let guard = tokio::time::timeout_at(deadline, self.config_write.clone().lock_owned())
            .await
            .map_err(|_| {
                ApiError::new(
                    ErrorCode::IoFailed,
                    "Another configuration change is still running; nothing was written",
                )
                .details(json!({"written":false}))
            })?;
        self.attachments.control_files().execute(deadline, CancellationToken::new(), move || {
            // Keep the guard until the closure ends, even if the caller stops waiting.
            let _guard = guard;
            work()
        }).await
            .map_err(|error| {
                if error.code == ErrorCode::IoFailed && error.details.is_none() {
                    // Only the worker wait can fail without details, and it cannot say
                    // whether the closure has finished.
                    error.hint("The change may still complete. Read shellboy config get before repeating it")
                } else {
                    error
                }
            })
    }

    pub(super) async fn docs_source(
        &self,
        command: crate::docs::SourceCommand,
        disconnected: CancellationToken,
    ) -> Result<Value, ApiError> {
        use crate::docs::registry::{self, DatabaseRequest, Resolution, SavedAction};
        let launch = self.launch.clone();
        let request = match registry::resolve(&launch.docs, command) {
            Resolution::Immediate(reply) => return reply,
            Resolution::Database(request) => request,
        };
        let request = match request {
            DatabaseRequest::Saved {
                name,
                action: SavedAction::Write { path, add },
            } => {
                let path = self
                    .attachments
                    .control_files()
                    .execute(self.config_deadline(), disconnected, move || {
                        registry::prepare_path(path)
                    })
                    .await?;
                DatabaseRequest::Saved {
                    name,
                    action: SavedAction::Write { path, add },
                }
            }
            request => request,
        };
        let change_clock = self.change_clock.clone();
        self.store
            .database
            .call(move |db| {
                let (reply, changed) = registry::execute(db, &launch.docs, request)?;
                // An admitted DB job publishes even if its caller stops waiting.
                if changed {
                    change_clock.record_config_changed();
                }
                Ok(reply)
            })
            .await
            .map_err(crate::app::storage_error)
    }
}
