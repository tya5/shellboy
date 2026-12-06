//! Owner-local handler children and the connection-check part of the pull lane.
use super::*;
use crate::{
    model::http::AgentGeneration,
    shell::{ShellCompletion, ShellExecution, ShellHandle},
};
use shellboy_protocol::agent::{CheckFinishArgs, CheckReport, HandlerKey};
use tokio::sync::watch;

#[derive(Default)]
pub(super) struct AgentHandlers {
    entries: Mutex<HashMap<String, Handler>>,
}

struct Handler {
    generation: AgentGeneration,
    token: String,
    handle: ShellHandle,
    completion: watch::Receiver<Option<ShellCompletion>>,
    check: Option<Check>,
}

struct Check {
    id: String,
    requester: String,
    pull: Option<String>,
    finish_operation: Option<String>,
    report: watch::Sender<Option<CheckReport>>,
}

fn failure(message: &'static str) -> ApiError {
    ApiError::new(ErrorCode::InvalidState, message)
}

fn wake(connection: &str) -> wait::wakes::Key {
    wait::wakes::Key::AgentHandler(connection.into())
}

async fn confirm_cleanup(mut completion: watch::Receiver<Option<ShellCompletion>>) -> bool {
    completion
        .wait_for(Option::is_some)
        .await
        .is_ok_and(|status| {
            status
                .as_ref()
                .is_some_and(|status| status.group_cleanup_confirmed)
        })
}

impl AgentHandlers {
    pub(super) async fn shutdown(&self) -> Result<(), ApiError> {
        let mut entries = self.entries.lock().await;
        for handler in entries.values() {
            handler.handle.stop();
        }
        let mut clean = true;
        for handler in entries.values() {
            clean &= confirm_cleanup(handler.completion.clone()).await;
        }
        entries.clear();
        if !clean {
            return Err(failure("Agent handler cleanup was not confirmed"));
        }
        Ok(())
    }
}

impl Control {
    fn require_agent_generation(
        &self,
        connection: &str,
        expected: &AgentGeneration,
    ) -> Result<(), ApiError> {
        if self
            .store
            .clients
            .snapshot()
            .agent(connection)
            .is_some_and(|current| current.same_generation(expected))
        {
            return Ok(());
        }
        Err(ApiError::new(
            ErrorCode::OperationConflict,
            "Agent connection definition is no longer current",
        ))
    }

    async fn ensure_agent_handler<'a>(
        &self,
        entries: &'a mut HashMap<String, Handler>,
        connection: &str,
        generation: AgentGeneration,
    ) -> Result<&'a mut Handler, ApiError> {
        if self.shell.starts_closed() {
            return Err(failure("Owner is shutting down"));
        }
        self.require_agent_generation(connection, &generation)?;
        if let Some(prior) = entries.get(connection) {
            let replaced = !prior.generation.same_generation(&generation);
            if replaced {
                prior.handle.stop();
            }
            if replaced
                || prior.completion.borrow().is_some()
                || prior.completion.has_changed().is_err()
            {
                if !confirm_cleanup(prior.completion.clone()).await {
                    return Err(failure("Prior agent handler cleanup was not confirmed"));
                }
                entries.remove(connection);
            }
        }
        if !entries.contains_key(connection) {
            self.require_agent_generation(connection, &generation)?;
            let mut env = driver::shell_output::cli_environment(self, "");
            let token = uuid::Uuid::new_v4().to_string();
            env.insert("SHELLBOY_AGENT_HANDLER_TOKEN".into(), token.clone());
            env.insert("SHELLBOY_AGENT_CONNECTION".into(), connection.into());
            let ShellExecution {
                handle,
                events,
                completion,
            } = self
                .shell
                .spawn_handler(
                    uuid::Uuid::new_v4().to_string(),
                    self.store.startup_cwd.clone(),
                    generation.definition.command(),
                    env,
                )
                .await?;
            // Check output is typed IPC only. Drain native pipes without retaining
            // or publishing a competing Shell or History record.
            tokio::spawn(async move {
                let mut events = events;
                while events.recv().await.is_some() {}
            });
            entries.insert(
                connection.into(),
                Handler {
                    generation,
                    token,
                    handle,
                    completion,
                    check: None,
                },
            );
        }
        Ok(entries.get_mut(connection).expect("handler installed"))
    }

    // The native launch gate is also closed by begin_shutdown. A spawned process
    // is published under this lock before a waiter or shutdown can inspect it.
    pub(super) async fn check_agent_connection(
        &self,
        connection: &str,
        generation: AgentGeneration,
        requester: String,
    ) -> Result<Value, ApiError> {
        let (mut result, mut completion) = {
            let mut entries = self.agent_handlers.entries.lock().await;
            let handler = self
                .ensure_agent_handler(&mut entries, connection, generation)
                .await?;
            if let Some(check) = &handler.check
                && check.requester != requester
                && check.report.borrow().is_none()
            {
                return Err(failure("A connection check is already pending"));
            }
            if handler
                .check
                .as_ref()
                .is_none_or(|check| check.requester != requester)
            {
                handler.check = Some(Check {
                    id: uuid::Uuid::new_v4().to_string(),
                    requester,
                    pull: None,
                    finish_operation: None,
                    report: watch::channel(None).0,
                });
            }
            (
                handler.check.as_ref().unwrap().report.subscribe(),
                handler.completion.clone(),
            )
        };
        self.waits.keyed.publish([wake(connection)]);
        tokio::select! {
            biased;
            report = result.wait_for(Option::is_some) => report
                .map_err(|_| failure("Agent connection check retired"))
                .and_then(|report| runtime::encode_result(report.as_ref().unwrap(), ErrorCode::IoFailed, "Cannot encode agent check report")),
            _ = completion.wait_for(Option::is_some) => Err(failure("Agent handler stopped before reporting check result")),
            _ = tokio::time::sleep(std::time::Duration::from_millis(crate::protocol::DEFAULT_WAIT_TIMEOUT_MS)) => Err(failure("Agent connection check timed out")),
        }
    }

    pub(super) async fn wait_agent_handler(
        &self,
        key: HandlerKey,
        pull: String,
    ) -> Result<Value, ApiError> {
        let subscription = self.waits.keyed.subscribe([wake(&key.connection)]);
        let deadline = tokio::time::Instant::now()
            + std::time::Duration::from_millis(crate::protocol::DEFAULT_WAIT_TIMEOUT_MS);
        loop {
            let mut completion = {
                let mut entries = self.agent_handlers.entries.lock().await;
                let handler = exact_handler(&mut entries, &key)?;
                self.require_agent_generation(&key.connection, &handler.generation)?;
                if let Some(check) = &mut handler.check
                    && check.report.borrow().is_none()
                    && check.pull.as_ref().is_none_or(|previous| previous == &pull)
                {
                    check.pull = Some(pull);
                    return Ok(json!({"kind":"check","check_id":check.id}));
                }
                handler.completion.clone()
            };
            tokio::select! {
                _ = subscription.notify.notified() => {},
                _ = completion.wait_for(Option::is_some) => return Ok(json!({"kind":"cancelled"})),
                _ = tokio::time::sleep_until(deadline) => return Ok(json!({"kind":"timeout"})),
            }
        }
    }

    pub(super) async fn finish_agent_check(
        &self,
        args: CheckFinishArgs,
        operation: String,
    ) -> Result<Value, ApiError> {
        let mut entries = self.agent_handlers.entries.lock().await;
        let handler = exact_handler(&mut entries, &args.handler)?;
        self.require_agent_generation(&args.handler.connection, &handler.generation)?;
        let check = handler
            .check
            .as_mut()
            .filter(|check| check.id == args.check_id && check.pull.is_some())
            .ok_or_else(|| failure("Agent check was not granted to this handler"))?;
        let previously_reported = check.report.borrow().clone();
        match previously_reported {
            Some(report)
                if report != args.report || check.finish_operation.as_ref() != Some(&operation) =>
            {
                return Err(ApiError::new(
                    ErrorCode::OperationConflict,
                    "Agent check result changed on replay",
                ));
            }
            Some(_) => {}
            None => {
                check.finish_operation = Some(operation);
                check.report.send_replace(Some(args.report));
            }
        }
        Ok(json!({"kind":"reported"}))
    }
}

fn exact_handler<'a>(
    entries: &'a mut HashMap<String, Handler>,
    key: &HandlerKey,
) -> Result<&'a mut Handler, ApiError> {
    let handler = entries
        .get_mut(&key.connection)
        .ok_or_else(|| failure("Agent handler is not current"))?;
    if handler.token != key.token
        || handler.completion.borrow().is_some()
        || handler.completion.has_changed().is_err()
    {
        return Err(failure("Agent handler is not current"));
    }
    Ok(handler)
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use shellboy_protocol::agent::{AuthState, Capabilities, WaitArgs};

    const CHILD: &str = "control::agent_handlers::tests::check_child";

    #[test]
    fn check_child() {
        let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
            return;
        };
        let key = HandlerKey {
            connection: std::env::var("SHELLBOY_AGENT_CONNECTION").unwrap(),
            token,
        };
        let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let first = crate::ipc::call(
                    &data,
                    Command::AgentTurnWait(WaitArgs {
                        handler: key.clone(),
                    }),
                    None,
                    None,
                )
                .await
                .unwrap()
                .result
                .unwrap();
                assert_eq!(first["kind"], "check");
                let args = CheckFinishArgs {
                    handler: key,
                    check_id: first["check_id"].as_str().unwrap().into(),
                    report: CheckReport {
                        launchable: true,
                        protocol_supported: true,
                        auth: AuthState::Unknown,
                        capabilities: Capabilities {
                            cwd_change: true,
                            ..Default::default()
                        },
                    },
                };
                let reply = crate::ipc::call(&data, Command::AgentCheckFinish(args), None, None)
                    .await
                    .unwrap()
                    .result
                    .unwrap();
                assert_eq!(reply["kind"], "reported");
            });
    }

    #[tokio::test]
    async fn explicit_check_launches_and_next_use_replaces_reaped_handler() {
        crate::test_watchdog::watchdog("agent check over native IPC", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            let data = root.path().join("data");
            let argv = [
                std::env::current_exe()
                    .unwrap()
                    .into_os_string()
                    .into_string()
                    .unwrap(),
                "--exact".into(),
                CHILD.into(),
            ];
            std::fs::write(
                &config,
                format!(
                    "[connections.fixture]\nkind='agent'\nhandler.command={}\n",
                    serde_json::to_string(&argv).unwrap()
                ),
            )
            .unwrap();
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
                .await
                .unwrap();
            let control = Control::new(&owner, root.path().into());
            let (rpc, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            control.start().await.unwrap();
            assert!(control.agent_handlers.entries.lock().await.is_empty());
            let fixture_config = |argv: &[String]| {
                format!(
                    "[connections.fixture]\nkind='agent'\nhandler.command={}\n",
                    serde_json::to_string(argv).unwrap()
                )
            };
            let mut previous = None;
            for index in 0..3 {
                let prior_generation = control
                    .store
                    .clients
                    .snapshot()
                    .agent("fixture")
                    .unwrap()
                    .clone();
                match index {
                    1 => {
                        control.store.clients.adopt(&control.store.config);
                        assert!(
                            control
                                .store
                                .clients
                                .snapshot()
                                .agent("fixture")
                                .unwrap()
                                .same_generation(&prior_generation)
                        );
                    }
                    2 => {
                        let replacement = argv
                            .iter()
                            .cloned()
                            .chain(["--nocapture".into()])
                            .collect::<Vec<_>>();
                        let mut changed = (*control.store.config).clone();
                        changed.connections =
                            crate::config::Config::parse(&fixture_config(&replacement))
                                .unwrap()
                                .connections;
                        control.store.clients.adopt(&changed);
                        assert!(
                            !control
                                .store
                                .clients
                                .snapshot()
                                .agent("fixture")
                                .unwrap()
                                .same_generation(&prior_generation)
                        );
                    }
                    _ => {}
                }
                let reply = crate::ipc::call(
                    &data,
                    Command::ConnectionTest(crate::protocol::ConnectionTestArgs {
                        connection: Some("fixture".into()),
                        ..Default::default()
                    }),
                    None,
                    None,
                )
                .await
                .unwrap();
                let report = reply.result.unwrap_or_else(|| panic!("{:?}", reply.error));
                assert_eq!(report["auth"], "unknown");
                assert_eq!(report["capabilities"]["cwd_change"], true);
                let (token, completion) = {
                    let entries = control.agent_handlers.entries.lock().await;
                    let handler = &entries["fixture"];
                    (handler.token.clone(), handler.completion.clone())
                };
                assert_ne!(previous.as_ref(), Some(&token));
                if let Some(old_token) = previous.replace(token) {
                    let old = crate::ipc::call(
                        &data,
                        Command::AgentTurnWait(WaitArgs {
                            handler: HandlerKey {
                                connection: "fixture".into(),
                                token: old_token,
                            },
                        }),
                        None,
                        None,
                    )
                    .await
                    .unwrap();
                    assert_eq!(old.error.unwrap().code, ErrorCode::InvalidState);
                }
                assert!(confirm_cleanup(completion).await);
            }
            let count = owner
                .db
                .call(|db| {
                    Ok(db.query_row("SELECT count(*) FROM turn", [], |row| row.get::<_, i64>(0))?)
                })
                .await
                .unwrap();
            assert_eq!(count, 0);
            server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }
}
