use crate::ui::UiState;
use crate::ui_action::UiAction;
use crate::ui_update::UiUpdate;
use crate::{protocol::DEFAULT_LIST_LIMIT, tui_runner::control_tests};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub(crate) enum Observed {
    Baseline,
    /// A stale shown result found every command slot taken.
    RefreshDeferred,
    Page {
        generation: u64,
        stop: CancellationToken,
    },
}

tokio::task_local! {
    static OBSERVE: mpsc::Sender<Observed>;
}

pub(crate) async fn observe_run<T>(
    sender: mpsc::Sender<Observed>,
    run: impl Future<Output = T>,
) -> T {
    OBSERVE.scope(sender, run).await
}

pub(in crate::tui_runner) fn observe(event: Observed) {
    let _ = OBSERVE.try_with(|sender| sender.try_send(event).unwrap());
}

#[tokio::test]
async fn shown_config_result_is_read_again_when_a_saved_credential_change_wakes_the_wait() {
    use crate::protocol::{
        Command, ConfigGetArgs, CredentialsClearArgs, CredentialsSetArgs, Request,
    };
    let (root, owner, control, server) = control_tests::fixture().await;
    let (send, receive) =
        crate::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let (observe_send, mut observed) = mpsc::channel(4);
    let bridge = tokio::spawn(OBSERVE.scope(
        observe_send,
        crate::tui_runner::control_tests::run_injected_fixture(
            control.clone(),
            receive,
            updates,
            root.path().into(),
            owner,
            server,
            std::sync::Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
            slots.clone(),
        ),
    ));
    crate::test_watchdog::watchdog("F8 refresh on a saved change", async {
        assert!(matches!(observed.recv().await, Some(Observed::Baseline)));
        send.try_send(UiAction::Manage(Command::ConfigGet(ConfigGetArgs {})))
            .unwrap();
        let mut shown = 0;
        let mut changed = false;
        loop {
            while let Ok(update) = incoming.try_recv() {
                if matches!(
                    update,
                    UiUpdate::StructuredManagement { .. } | UiUpdate::ManagementRefreshed { .. }
                ) {
                    shown += 1;
                }
            }
            if shown == 1 && !changed {
                changed = true;
                let response = control
                    .request(Request::new(
                        format!(
                            "{}:{}",
                            control.store.operation_epoch.current(),
                            uuid::Uuid::new_v4()
                        ),
                        Command::CredentialsSet(CredentialsSetArgs {
                            connection: "fixture".into(),
                            value: "sk-fixture-key".into(),
                        }),
                    ))
                    .await;
                assert!(response.ok);
            }
            if shown == 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
        // With the only command slot taken, the next change is kept as one
        // pending refresh and read when the slot frees.
        let held = slots.clone().acquire_owned().await.unwrap();
        let response = control
            .request(Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                Command::CredentialsClear(CredentialsClearArgs {
                    connection: "fixture".into(),
                }),
            ))
            .await;
        assert!(response.ok);
        assert!(matches!(
            observed.recv().await,
            Some(Observed::RefreshDeferred)
        ));
        drop(held);
        // Any other command worker finishing frees the slot for the refresh.
        send.try_send(UiAction::CancelMessages {
            message_ids: vec!["unknown".into()],
            target: crate::ui_action::DraftRecoveryTarget {
                draft_id: "draft".into(),
                revision: 0,
                generation: 0,
                thread_id: None,
            },
        })
        .unwrap();
        loop {
            while let Ok(update) = incoming.try_recv() {
                if matches!(
                    update,
                    UiUpdate::StructuredManagement { .. } | UiUpdate::ManagementRefreshed { .. }
                ) {
                    shown += 1;
                }
            }
            if shown == 3 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    control_tests::finish_bridge(bridge, &incoming).await;
}
