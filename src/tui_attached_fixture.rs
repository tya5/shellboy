//! Native owner and IPC fixture for Core tests.
use crate::{protocol::ApiError, shared::content_filter::ContentFilterFacts};
use shellboy_tui::ui_update::UiUpdate;

pub(crate) async fn fixture() -> (
    tempfile::TempDir,
    crate::app::DataOwner,
    std::sync::Arc<crate::control::Control>,
    crate::ipc::LocalServer,
) {
    fixture_with_language("en").await
}

pub(crate) async fn fixture_with_language(
    language: &str,
) -> (
    tempfile::TempDir,
    crate::app::DataOwner,
    std::sync::Arc<crate::control::Control>,
    crate::ipc::LocalServer,
) {
    let (root, owner, control) = unbound_fixture(language).await;
    let (rpc, receive) = tokio::sync::mpsc::channel(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(receive));
    (root, owner, control, server)
}
pub(crate) async fn unbound_fixture(
    language: &str,
) -> (
    tempfile::TempDir,
    crate::app::DataOwner,
    std::sync::Arc<crate::control::Control>,
) {
    fixture_at(language, "http://127.0.0.1:9/v1").await
}

pub(crate) async fn fixture_at(
    language: &str,
    base_url: &str,
) -> (
    tempfile::TempDir,
    crate::app::DataOwner,
    std::sync::Arc<crate::control::Control>,
) {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, format!("default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[ui]\nlanguage=\"{language}\"\n[connections.fixture]\nbase_url=\"{base_url}\"\n")).unwrap();
    let owner = crate::app::DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = crate::control::Control::new(&owner, root.path().into());
    let cwd = root.path().to_string_lossy().to_string();
    owner.db.call(move |db|{
        for id in ["thread","independent"] {
            db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,?1,?2,?3,'fixture','fixture-model','2026-11-24T00:00:00Z')",rusqlite::params![id,cwd,format!("{cwd}/AGENTS.md")])?;
        }
        for (run,thread) in [("target-run","thread"),("independent-run","independent")] {
            db.execute("INSERT INTO run(id,thread_id,state,created_at)VALUES(?1,?2,'live','2026-11-24T00:00:00Z')",rusqlite::params![run,thread])?;
            db.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES(?1,?2,?1,'recovery_wait','2026-11-24T00:00:00Z')",rusqlite::params![run,thread])?;
        }
        db.execute("UPDATE turn SET state='running' WHERE id='independent-run'", [])?;
        Ok(())
    }).await.unwrap();
    (root, owner, control)
}

pub(crate) async fn run_attached_fixture(
    control: std::sync::Arc<crate::control::Control>,
    actions: impl Into<
        shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
    >,
    updates: std::sync::mpsc::SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
    cwd: std::path::PathBuf,
    owner: crate::app::DataOwner,
    server: crate::ipc::LocalServer,
) -> Result<(), crate::protocol::ApiError> {
    let welcome = crate::ipc::probe_selected(&owner.loaded.data_dir)
        .await?
        .expect("fixture owner listening");
    assert_eq!(welcome.instance_id, owner.instance_id);
    let loaded = crate::config::LoadedConfig {
        config_path: owner.loaded.config_path.clone(),
        data_dir: owner.loaded.data_dir.clone(),
        config: owner.loaded.config.clone(),
    };
    let result = crate::tui_client::run_attached(loaded, welcome, cwd, actions, updates).await;
    let cleanup = crate::owner_session::close(owner, Some(control), Some(server)).await;
    result.and(cleanup)
}
// Unit fixtures can still use the existing private client seam for clipboard,
// admission and delivery injection. The client has no owner shutdown hooks.
#[allow(clippy::too_many_arguments)]
async fn run_injected_client(
    actions: shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
    updates: shellboy_tui::update_delivery::BufferedUpdates<ApiError, ContentFilterFacts>,
    cwd: std::path::PathBuf,
    owner: &crate::app::DataOwner,
    clipboard: std::sync::Arc<dyn crate::frontend::ClipboardBackend>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<(), crate::protocol::ApiError> {
    let loaded = &owner.loaded;
    let welcome = crate::ipc::probe_selected(&loaded.data_dir)
        .await?
        .expect("fixture owner listening");
    assert_eq!(welcome.instance_id, owner.instance_id);
    Box::pin(shellboy_tui::frontend::run_client::<
        crate::tui_terminal::Native,
    >(
        crate::diagnostics::Diagnostics::disabled(),
        actions,
        updates,
        cwd.clone(),
        shellboy_tui::frontend::ClientContext {
            config_path: loaded.config_path.clone(),
            data_dir: loaded.data_dir.clone(),
            cwd,
        },
        std::sync::Arc::new(loaded.config.clone()),
        welcome.instance_id,
        clipboard,
        slots,
    ))
    .await
    .map_err(crate::tui_client::client_error)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_injected_fixture(
    control: std::sync::Arc<crate::control::Control>,
    actions: impl Into<
        shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
    >,
    updates: std::sync::mpsc::SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
    cwd: std::path::PathBuf,
    owner: crate::app::DataOwner,
    server: crate::ipc::LocalServer,
    clipboard: std::sync::Arc<dyn crate::frontend::ClipboardBackend>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<(), crate::protocol::ApiError> {
    let result = run_injected_client(
        actions.into(),
        shellboy_tui::update_delivery::BufferedUpdates::new(updates),
        cwd,
        &owner,
        clipboard,
        slots,
    )
    .await;
    let cleanup = crate::owner_session::close(owner, Some(control), Some(server)).await;
    result.and(cleanup)
}

pub(crate) async fn finish_bridge(
    mut bridge: tokio::task::JoinHandle<Result<(), crate::protocol::ApiError>>,
    incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
) {
    let mut last_progress = None;
    let completed = crate::test_watchdog::watchdog("finish bridge", async {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(5));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            while let Ok(update) = incoming.try_recv() {
                if let UiUpdate::ShutdownProgress {
                    elapsed_ms,
                    detail,
                    force_available,
                } = update
                {
                    last_progress = Some((elapsed_ms, detail, force_available));
                }
            }
            tokio::select! {
                result = &mut bridge => return result,
                _ = tick.tick() => {},
            }
        }
    })
    .await;
    let joined = completed.unwrap_or_else(|_| {
        panic!("frontend cleanup watchdog expired; last progress: {last_progress:?}")
    });
    joined
        .expect("frontend task panicked during cleanup")
        .expect("frontend graceful cleanup failed");
}

// The attached fixture's selected Thread starts with an empty saved path.
pub(crate) fn install_empty_history(
    ui: &mut shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
) {
    ui.apply(UiUpdate::History {
        thread_id: ui.view().thread_id.clone().unwrap(),
        generation: ui.view().generation,
        pending: Default::default(),
        read_revision: 1,
        nodes: vec![],
        before_cursor: None,
        append: false,
        first_ordinal: 0,
        selection_revision: 0,
        total_nodes: 0,
    });
}
