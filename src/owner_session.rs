//! Owner bootstrap and safe cancellation using existing async/DB/file workers.
use crate::{
    app::DataOwner,
    control::Control,
    ipc::{Invocation, LocalServer},
    protocol::{ApiError, ErrorCode},
    shared::startup::StartupStage,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use tokio::sync::{mpsc as async_mpsc, watch};
use tokio_util::sync::CancellationToken;

pub struct Prepared {
    pub owner: DataOwner,
    pub control: Arc<Control>,
    pub server: LocalServer,
    pub requests: async_mpsc::Receiver<Invocation>,
    pub cwd: PathBuf,
}
impl Prepared {
    pub async fn shutdown(self) -> Result<(), ApiError> {
        // This startup-abort path has no dispatcher.
        drop(self.requests);
        close(self.owner, Some(self.control), Some(self.server)).await
    }
}
pub(crate) async fn close(
    owner: DataOwner,
    control: Option<Arc<Control>>,
    server: Option<LocalServer>,
) -> Result<(), ApiError> {
    if let Some(server) = &server {
        server.stop_accepting().await;
    }
    let core = match control {
        Some(control) => control.shutdown().await,
        None => Ok(()),
    };
    let transport = match server {
        Some(server) => server.shutdown().await,
        None => Ok(()),
    };
    let database = owner.shutdown_after_core(core.is_ok()).await;
    transport.and(core).and(database)
}

pub async fn initialize(
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    cancel: CancellationToken,
    progress: watch::Sender<StartupStage>,
) -> Result<Option<Prepared>, ApiError> {
    initialize_reporting(config, data, cancel, move |stage| {
        progress.send_replace(stage);
    })
    .await
}

/// TUI-only locale metadata shares the existing coalescing stage watch.
pub async fn initialize_localized(
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    cancel: CancellationToken,
    progress: watch::Sender<crate::shared::startup::StartupProgress>,
) -> Result<Option<Prepared>, ApiError> {
    let migration_progress = Some(progress.clone());
    initialize_localized_reporting(
        config,
        data,
        cancel,
        migration_progress,
        Default::default(),
        |_, _| Ok(()),
        move |stage, language, motion| {
            progress.send_replace(crate::shared::startup::StartupProgress {
                stage,
                language,
                motion,
                migration: None,
            });
        },
    )
    .await
}

// Keep reporting observational. Tests can cancel synchronously at a stage
// without treating a coalescing watch notification as DB-worker admission.
pub async fn initialize_reporting(
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    cancel: CancellationToken,
    progress: impl Fn(StartupStage) + Send + Sync,
) -> Result<Option<Prepared>, ApiError> {
    initialize_localized_reporting(
        config,
        data,
        cancel,
        None,
        Default::default(),
        |_, _| Ok(()),
        |stage, _, _| progress(stage),
    )
    .await
}

pub(crate) async fn initialize_headless(
    config: Option<PathBuf>,
    data: PathBuf,
    cancel: CancellationToken,
    options: crate::cli::ServeArgs,
    starting: impl FnOnce(&Path, uuid::Uuid) -> Result<(), ApiError> + Send + 'static,
) -> Result<Option<Prepared>, ApiError> {
    initialize_localized_reporting(
        config,
        Some(data),
        cancel,
        None,
        options,
        starting,
        |_, _, _| {},
    )
    .await
}

async fn initialize_localized_reporting(
    config: Option<PathBuf>,
    data: Option<PathBuf>,
    cancel: CancellationToken,
    migration_progress: Option<watch::Sender<crate::shared::startup::StartupProgress>>,
    options: crate::cli::ServeArgs,
    starting: impl FnOnce(&Path, uuid::Uuid) -> Result<(), ApiError> + Send + 'static,
    progress: impl Fn(
        StartupStage,
        crate::shared::startup::UiLanguage,
        crate::shared::startup::MotionMode,
    ) + Send
    + Sync,
) -> Result<Option<Prepared>, ApiError> {
    let cwd = tokio::task::spawn_blocking(std::env::current_dir)
        .await
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Startup path worker failed"))?
        .map_err(|_| ApiError::new(ErrorCode::IoFailed, "Cannot determine startup cwd"))?;
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let owner = DataOwner::start_with_localized_progress(
        config,
        data,
        cwd.clone(),
        migration_progress,
        options,
        starting,
        &progress,
    )
    .await?;
    let language = owner.loaded.config.ui.language;
    let motion = owner.loaded.config.ui.motion;
    if cancel.is_cancelled() {
        owner.publish_startup_stage(StartupStage::Closing).await;
        progress(StartupStage::Closing, language, motion);
        owner.shutdown().await?;
        return Ok(None);
    }
    let control_started = std::time::Instant::now();
    owner.publish_startup_stage(StartupStage::Control).await;
    progress(StartupStage::Control, language, motion);
    let control = Control::new(&owner, cwd.clone());
    if let Err(error) = control.start().await {
        owner.publish_startup_stage(StartupStage::Closing).await;
        progress(StartupStage::Closing, language, motion);
        let _ = close(owner, Some(control), None).await;
        return Err(crate::app::startup_failure(StartupStage::Control, error));
    }
    owner
        .diagnostics
        .record_startup_stage(StartupStage::Control, control_started.elapsed(), None);
    if cancel.is_cancelled() {
        owner.publish_startup_stage(StartupStage::Closing).await;
        progress(StartupStage::Closing, language, motion);
        close(owner, Some(control), None).await?;
        return Ok(None);
    }
    let endpoint_started = std::time::Instant::now();
    owner.publish_startup_stage(StartupStage::Endpoint).await;
    progress(StartupStage::Endpoint, language, motion);
    let (send, requests) = async_mpsc::channel(128);
    let server = match LocalServer::bind(&owner, send).await {
        Ok(server) => server,
        Err(error) => {
            owner.publish_startup_stage(StartupStage::Closing).await;
            progress(StartupStage::Closing, language, motion);
            let _ = close(owner, Some(control), None).await;
            return Err(crate::app::startup_failure(StartupStage::Endpoint, error));
        }
    };
    owner.diagnostics.record_startup_stage(
        StartupStage::Endpoint,
        endpoint_started.elapsed(),
        None,
    );
    let prepared = Prepared {
        owner,
        control,
        server,
        requests,
        cwd,
    };
    if cancel.is_cancelled() {
        prepared
            .owner
            .publish_startup_stage(StartupStage::Closing)
            .await;
        progress(StartupStage::Closing, language, motion);
        prepared.shutdown().await?;
        return Ok(None);
    }
    Ok(Some(prepared))
}

/// One result only. If the terminal disappears, retain cleanup ownership instead
/// of dropping a live owner through an abandoned UI channel.
pub async fn deliver(
    result: Result<Option<Prepared>, ApiError>,
    send: mpsc::SyncSender<Result<Option<Prepared>, ApiError>>,
) {
    if let Err(mpsc::TrySendError::Full(result) | mpsc::TrySendError::Disconnected(result)) =
        send.try_send(result)
        && let Ok(Some(prepared)) = result
    {
        let _ = prepared.shutdown().await;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::OwnerLock, storage::DbWorker};
    #[tokio::test]
    async fn starting_identity_precedes_and_matches_first_progress_record() {
        use crate::app::startup_stage::Record;
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root.path().join("data");
        let first_path = data.join("startup-progress.json");
        let before_write = first_path.clone();
        let (starting, instance) = tokio::sync::oneshot::channel();
        let first_id = std::sync::OnceLock::new();
        let prepared = initialize_localized_reporting(
            Some(config),
            Some(data),
            CancellationToken::new(),
            None,
            Default::default(),
            move |_, id| {
                assert_eq!(
                    std::fs::metadata(before_write).unwrap_err().kind(),
                    std::io::ErrorKind::NotFound
                );
                starting.send(id).unwrap();
                Ok(())
            },
            |stage, _, _| {
                if stage == StartupStage::Database {
                    // The first record is published; the DB worker has not yet started.
                    let record: Record =
                        serde_json::from_slice(&std::fs::read(&first_path).unwrap()).unwrap();
                    assert_eq!(record.stage, StartupStage::Database);
                    first_id.set(record.instance_id).unwrap();
                }
            },
        )
        .await
        .unwrap()
        .unwrap();
        let instance = instance.await.unwrap();
        assert_eq!(first_id.get(), Some(&instance));
        assert_eq!(prepared.owner.instance_id, instance.to_string());
        prepared.shutdown().await.unwrap();
    }

    async fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = root.path().join("data");
        let owner = DataOwner::start(Some(config.clone()), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
        (root, config, data)
    }

    #[tokio::test]
    async fn ipc_serves_non_index_requests_before_index_recovery_finishes() {
        use crate::protocol::{Command, IndexArgs, IndexRecoveryState, IndexStatus};

        crate::test_watchdog::watchdog("IPC serves while index recovery is held", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n[embedding]\nconnection='fixture'\nmodel='synthetic'\n").unwrap();
            let data = root.path().join("data");
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            let (entered, observed) = tokio::sync::oneshot::channel();
            let (release, held) = tokio::sync::oneshot::channel();
            let mut gate = Some((entered, held));
            control.index.set_recovery_page_hook(move |pages| {
                if pages != 0 { return None; }
                let (entered, held) = gate.take().unwrap();
                entered.send(()).unwrap();
                Some(Box::pin(async move { held.await.unwrap(); }))
            });
            control.start().await.unwrap();
            observed.await.unwrap();
            let (send, receive) = async_mpsc::channel(4);
            let server = LocalServer::bind(&owner, send).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));

            let operation = format!("{}:index-retry-after-recovery", owner.operation_epoch.current());
            let mut retry = Box::pin(crate::ipc::call(&data, Command::IndexRetry(IndexArgs::default()), Some(operation), None));
            let waiter = control.index.observe_recovery_waiter();
            tokio::select! {
                biased;
                result = &mut retry => panic!("retry resolved before recovery: {result:?}"),
                waiting = waiter => waiting.unwrap(),
            }
            let threads = crate::ipc::call(&data, Command::ThreadList(Default::default()), None, None).await.unwrap();
            assert!(threads.ok, "{:?}", threads.error);
            let reply = crate::ipc::call(&data, Command::IndexStatus(IndexArgs::default().into()), None, None).await.unwrap();
            assert!(reply.ok, "{:?}", reply.error);
            let status: IndexStatus = serde_json::from_value(reply.result.unwrap()).unwrap();
            assert_eq!(status.recovery, Some(IndexRecoveryState::Running));
            release.send(()).unwrap();
            let result = retry.await.unwrap();
            assert!(result.ok, "{:?}", result.error);
            let reply = crate::ipc::call(&data, Command::IndexStatus(IndexArgs::default().into()), None, None).await.unwrap();
            assert!(reply.ok, "{:?}", reply.error);
            assert!(reply.result.unwrap().get("recovery").is_none());
            close(owner, Some(control), Some(server)).await.unwrap();
            dispatch.await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn failed_index_recovery_is_visible_without_poisoning_ipc() {
        use crate::protocol::{Command, IndexArgs, IndexRecoveryState, IndexStatus};

        crate::test_watchdog::watchdog("failed index recovery leaves IPC available", async {
            let (root, config, data) = fixture().await;
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            owner.db.call(|db| {
                db.execute_batch("INSERT INTO app_meta VALUES('index.pause_cleanup.state','{}'); CREATE TRIGGER refuse_index_recovery BEFORE DELETE ON app_meta WHEN OLD.key='index.pause_cleanup.state' BEGIN SELECT RAISE(ABORT,'synthetic index recovery failure'); END;")?;
                Ok(())
            }).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            control.start().await.unwrap();
            let (send, receive) = async_mpsc::channel(4);
            let server = LocalServer::bind(&owner, send).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));

            let retry = crate::ipc::call(&data, Command::IndexRetry(IndexArgs::default()), None, None).await.unwrap();
            let error = retry.error.unwrap();
            assert_eq!(error.code, ErrorCode::InvalidState);
            assert_eq!(error.details.unwrap()["storage_diagnostic_stop"]["recovery_error_code"], "save_failed");
            let reply = crate::ipc::call(&data, Command::IndexStatus(IndexArgs::default().into()), None, None).await.unwrap();
            assert!(reply.ok, "{:?}", reply.error);
            let status: IndexStatus = serde_json::from_value(reply.result.unwrap()).unwrap();
            assert_eq!(status.recovery, Some(IndexRecoveryState::Failed));
            let threads = crate::ipc::call(&data, Command::ThreadList(Default::default()), None, None).await.unwrap();
            assert!(threads.ok, "{:?}", threads.error);
            close(owner, Some(control), Some(server)).await.unwrap();
            dispatch.await.unwrap();
            let log = std::fs::read_to_string(data.join("logs/shellboy.log")).unwrap();
            assert!(log.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()).any(|record| record["event"] == "index_recovery_failed"));
        }).await.unwrap();
    }

    #[tokio::test]
    async fn ordered_stop_delivers_controls_result_to_an_in_flight_wait() {
        use crate::protocol::{Command, WaitArgs, WaitCondition, WaitResult, WaitStatus};
        crate::test_watchdog::watchdog("ordered owner stop delivers interrupted wait", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, "").unwrap();
            let data = root.path().join("data");
            let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into()).await.unwrap();
            let control = Control::new(&owner, root.path().into());
            control.start().await.unwrap();
            owner.db.call(|db| {
                db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/','/AGENTS.md','','','now'); INSERT INTO run(id,thread_id,state,created_at) VALUES('run','thread','live','now');")?;
                Ok(())
            }).await.unwrap();
            let (send, receive) = tokio::sync::mpsc::channel(4);
            let server = LocalServer::bind(&owner, send).await.unwrap();
            let dispatch = tokio::spawn(control.clone().serve(receive));
            let operation = format!("{}:ordered-wait", owner.operation_epoch.current());
            let key = format!("wait.pending.{operation}");
            let mut client = tokio::spawn(async move {
                crate::ipc::call(&data, Command::Wait(WaitArgs {
                    settlement_cursor: None,
                    conditions: vec![WaitCondition::RunEnded { run_id: "run".into() }],
                    timeout_ms: 120000,
                }), Some(operation), None).await
            });
            loop {
                let key = key.clone();
                if owner.db.call(move |db| Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM app_meta WHERE key=?1)", [key], |row| row.get::<_, bool>(0))?)).await.unwrap() { break; }
                assert!(futures_util::poll!(&mut client).is_pending(), "wait finished before registration");
                tokio::task::yield_now().await;
            }
            close(owner, Some(control), Some(server)).await.unwrap();
            let response = client.await.unwrap().unwrap();
            assert!(response.ok, "{:?}", response.error);
            let wait: WaitResult = serde_json::from_value(response.result.unwrap()).unwrap();
            assert_eq!(wait.status, WaitStatus::Interrupted);
            dispatch.await.unwrap();
        }).await.unwrap();
    }

    #[tokio::test]
    async fn localized_progress_keeps_loaded_language_through_cancel_and_watch_coalescing() {
        use crate::{shared::startup::StartupProgress, shared::startup::UiLanguage};
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let (_root, config, data) = fixture().await;
            std::fs::write(
                &config,
                format!(
                    "[ui]\nlanguage = \"{}\"\n",
                    if language == UiLanguage::Ja {
                        "ja"
                    } else {
                        "en"
                    }
                ),
            )
            .unwrap();
            let token = CancellationToken::new();
            let cancel = token.clone();
            let (send, watch) = watch::channel(StartupProgress::default());
            let events = std::sync::Mutex::new(Vec::new());
            let result = initialize_localized_reporting(
                Some(config),
                Some(data.clone()),
                token,
                None,
                Default::default(),
                |_, _| Ok(()),
                |stage, observed, motion| {
                    events.lock().unwrap().push((stage, observed));
                    send.send_replace(StartupProgress {
                        stage,
                        language: observed,
                        motion,
                        migration: None,
                    });
                    if stage == StartupStage::Database {
                        cancel.cancel();
                    }
                },
            )
            .await
            .unwrap();
            assert!(result.is_none());
            let events = events.into_inner().unwrap();
            assert_eq!(events[0], (StartupStage::Configuration, UiLanguage::En));
            assert!(
                events
                    .iter()
                    .skip(1)
                    .all(|(_, observed)| *observed == language)
            );
            assert_eq!(
                *watch.borrow(),
                StartupProgress {
                    stage: StartupStage::Closing,
                    language,
                    motion: crate::shared::startup::MotionMode::On,
                    migration: None,
                }
            );
            assert!(OwnerLock::acquire(&data).is_ok());
            assert!(!data.join("endpoint.json").exists());
        }
    }
    #[tokio::test]
    async fn localized_progress_stays_english_if_configuration_cannot_be_loaded() {
        use crate::{shared::startup::StartupProgress, shared::startup::UiLanguage};
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("invalid.toml");
        std::fs::write(&config, "[ui]\nlanguage = \"not-a-language\"\n").unwrap();
        let (send, watch) = watch::channel(StartupProgress::default());
        let result = initialize_localized(
            Some(config),
            Some(root.path().join("data")),
            CancellationToken::new(),
            send,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(
            *watch.borrow(),
            StartupProgress {
                stage: StartupStage::Configuration,
                language: UiLanguage::En,
                motion: crate::shared::startup::MotionMode::On,
                migration: None,
            }
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancellation_at_database_preparation_finishes_migration_before_releasing_owner() {
        let _root = tempfile::tempdir().unwrap();
        let config = _root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let data = _root.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let path = data.join("shellboy.db");
        tokio::task::spawn_blocking(move || {
            let mut db = rusqlite::Connection::open(path).unwrap();
            crate::storage::build_historical_schema(&mut db, 7);
        })
        .await
        .unwrap();
        let token = CancellationToken::new();
        let cancel = token.clone();
        let initializing_data = data.clone();
        let (send, progress) = watch::channel(StartupStage::Configuration);
        let result = crate::test_watchdog::watchdog(
            "cancelled startup finishes migration before releasing owner",
            initialize_reporting(
                Some(config),
                Some(data.clone()),
                token.clone(),
                move |stage| {
                    send.send_replace(stage);
                    if stage == StartupStage::Database {
                        assert!(
                            OwnerLock::acquire(&initializing_data).is_err(),
                            "owner is held when database preparation starts"
                        );
                        cancel.cancel();
                    }
                },
            ),
        )
        .await
        .expect("cancelled startup did not close")
        .unwrap();
        assert!(
            token.is_cancelled(),
            "the database preparation stage was reached"
        );
        assert!(result.is_none());
        assert_eq!(*progress.borrow(), StartupStage::Closing);
        assert!(
            OwnerLock::acquire(&data).is_ok(),
            "cancel result follows actual writer close"
        );
        assert!(
            !data.join("endpoint.json").exists(),
            "cancel before handoff publishes no endpoint"
        );
        let path = data.join("shellboy.db");
        let version = tokio::task::spawn_blocking(move || {
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap()
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .unwrap()
        })
        .await
        .unwrap();
        assert_eq!(
            version,
            crate::storage::SCHEMA_VERSION,
            "cancel does not pretend completed migration was rolled back"
        );
        // Actual admitted-writer lifetime is separately exercised without
        // SQLite contention by storage::owner_guard_outlives_all_callers_until_actual_writer_close.
    }
    #[tokio::test]
    async fn abandoned_ready_delivery_closes_owner_and_endpoint_without_core_admission() {
        let (_root, config, data) = fixture().await;
        let (send, _) = watch::channel(StartupStage::Configuration);
        let prepared = initialize(
            Some(config),
            Some(data.clone()),
            CancellationToken::new(),
            send,
        )
        .await
        .unwrap()
        .unwrap();
        assert!(OwnerLock::acquire(&data).is_err());
        prepared
            .owner
            .db
            .call(|db| {
                assert_eq!(
                    db.query_row("SELECT COUNT(*) FROM operation_receipt", [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        let (send, receive) = mpsc::sync_channel(1);
        drop(receive);
        deliver(Ok(Some(prepared)), send).await;
        assert!(OwnerLock::acquire(&data).is_ok());
        assert!(!data.join("endpoint.json").exists());
    }
    #[tokio::test]
    async fn failed_recovery_rolls_back_and_closes_writer_before_failure_delivery() {
        for language in [
            crate::shared::startup::UiLanguage::En,
            crate::shared::startup::UiLanguage::Ja,
        ] {
            let (_root, config, data) = fixture().await;
            std::fs::write(
                &config,
                format!(
                    "[ui]\nlanguage = \"{}\"\n",
                    if language == crate::shared::startup::UiLanguage::Ja {
                        "ja"
                    } else {
                        "en"
                    }
                ),
            )
            .unwrap();
            let db = DbWorker::open(data.join("shellboy.db")).await.unwrap();
            db.call(|db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','fixture','fixture','now');
                INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','now');
                INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','running','now');
                CREATE TRIGGER fail_recovery BEFORE UPDATE ON turn BEGIN SELECT RAISE(ABORT,'fixture recovery rollback'); END;")?;
            Ok(())
        }).await.unwrap();
            db.shutdown().await.unwrap();
            let (send, progress) =
                watch::channel(crate::shared::startup::StartupProgress::default());
            let result = initialize_localized(
                Some(config),
                Some(data.clone()),
                CancellationToken::new(),
                send,
            )
            .await;
            assert!(result.is_err());
            assert_eq!(
                *progress.borrow(),
                crate::shared::startup::StartupProgress {
                    stage: StartupStage::Closing,
                    language,
                    motion: crate::shared::startup::MotionMode::On,
                    migration: None,
                }
            );
            let lock = OwnerLock::acquire(&data).unwrap();
            let db = DbWorker::open(data.join("shellboy.db")).await.unwrap();
            db.call(|db| {
                assert_eq!(
                    db.query_row("SELECT state FROM turn WHERE id='u'", [], |r| r
                        .get::<_, String>(0))?,
                    "running"
                );
                assert_eq!(
                    db.query_row("SELECT COUNT(*) FROM node", [], |r| r.get::<_, i64>(0))?,
                    0,
                    "interruption snapshot was rolled back too"
                );
                Ok(())
            })
            .await
            .unwrap();
            db.shutdown().await.unwrap();
            drop(lock);
        }
    }
}
