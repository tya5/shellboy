use shellboy::shared::content_filter::ContentFilterFacts;
use shellboy::{
    app::DataOwner, config::LoadedConfig, control::Control, ipc::LocalServer, protocol::ApiError,
    tui_client,
};
use shellboy_tui::ui_update::UiUpdate;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc::SyncSender},
};
use tokio::task::JoinHandle;

pub(crate) struct AttachedOwner {
    owner: DataOwner,
    control: Arc<Control>,
    server: LocalServer,
}

impl AttachedOwner {
    pub(crate) async fn attach(
        owner: DataOwner,
        control: Arc<Control>,
        server: LocalServer,
        cwd: PathBuf,
        actions: impl Into<
            shellboy_tui::action_channel::ActionReceiver<
                shellboy::client_operation::ClientOperation,
            >,
        >,
        updates: SyncSender<UiUpdate<ApiError, ContentFilterFacts>>,
    ) -> (Self, JoinHandle<Result<(), ApiError>>) {
        let loaded = LoadedConfig {
            config: owner.loaded.config.clone(),
            config_path: owner.loaded.config_path.clone(),
            data_dir: owner.loaded.data_dir.clone(),
        };
        let welcome = shellboy::serve::attach_or_start(&loaded, &Default::default())
            .await
            .expect("handshake with the fixture owner")
            .expect("attachment not cancelled");
        assert_eq!(welcome.instance_id, owner.instance_id);
        let bridge = tokio::spawn(tui_client::run_attached(
            loaded,
            welcome,
            cwd,
            actions.into(),
            updates,
        ));
        (
            Self {
                owner,
                control,
                server,
            },
            bridge,
        )
    }

    pub(crate) async fn shutdown(self) {
        self.close().await.expect("clean fixture owner shutdown");
    }

    pub(crate) async fn close(self) -> Result<(), ApiError> {
        crate::test_watchdog::watchdog("attached fixture owner shutdown", async {
            let core = self.control.shutdown().await;
            let transport = self.server.shutdown().await;
            let database = self.owner.shutdown().await;
            core.and(transport).and(database)
        })
        .await
        .unwrap()
    }
}
