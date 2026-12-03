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
async fn native_gap_retires_the_old_browser_page_and_reloads_one_bounded_page() {
    let (root, owner, control, server) = control_tests::fixture().await;
    let data = owner.db.clone();
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let (send, receive) =
        crate::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let (observe_send, mut observed) = mpsc::channel(4);
    let bridge = tokio::spawn(OBSERVE.scope(
        observe_send,
        crate::tui_runner::control_tests::run_attached_fixture(
            control.clone(),
            receive,
            updates,
            root.path().into(),
            owner,
            server,
        ),
    ));
    crate::test_watchdog::watchdog("native saved event gap through TUI", async {
        assert!(matches!(observed.recv().await, Some(Observed::Baseline)));
        ui.insert("/threads", false);
        for action in ui.event(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))) {
            send.try_send(action).unwrap();
        }
        assert!(ui.threads_visible());
        let Some(Observed::Page { generation, stop }) = observed.recv().await else {
            panic!("initial list page was not admitted");
        };
        loop {
            while let Ok(update) = incoming.try_recv() {
                ui.apply(update);
            }
            for action in ui.take_deferred_actions() {
                send.try_send(action).unwrap();
            }
            if !ui.threads().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(!stop.is_cancelled());
        assert_eq!(ui.list_generation(), generation);

        data.call(|db| {
            for i in 0..=DEFAULT_LIST_LIMIT {
                db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES (?1,'gap fixture','/','','p','m','2026-01-01T00:00:00Z')", [format!("reload-{i:03}")])?;
            }
            Ok(())
        }).await.unwrap();
        // On this single-threaded runtime the owner cannot consume the wait
        // between records in this burst. The saved-event cursor must expire.
        control.expire_saved_event_cursor_for_test();
        let mut requested = 0;
        let mut resyncs = 0;
        let mut pages = 0;
        loop {
            while let Ok(update) = incoming.try_recv() {
                match &update {
                    UiUpdate::BrowserResync { generation: retired, reason_en, .. } => {
                        assert_eq!(*retired, generation);
                        assert!(reason_en.as_deref().unwrap().contains("missed"));
                        assert!(stop.is_cancelled(), "old ticket still live at BrowserResync delivery");
                        resyncs += 1;
                    }
                    UiUpdate::Threads { generation: next, requested_cursor, threads, next_cursor, .. } => {
                        assert_ne!(*next, generation);
                        assert!(requested_cursor.is_none());
                        assert_eq!(threads.len(), DEFAULT_LIST_LIMIT as usize);
                        assert!(next_cursor.is_some());
                        pages += 1;
                    }
                    _ => {}
                }
                ui.apply(update);
            }
            for action in ui.take_deferred_actions() {
                if let UiAction::LoadThreads { generation: next, cursor, .. } = &action {
                    assert_ne!(*next, generation);
                    assert!(cursor.is_none());
                    requested += 1;
                }
                send.try_send(action).unwrap();
            }
            if pages > 0 { break; }
            tokio::task::yield_now().await;
        }
        assert_eq!((resyncs, requested, pages), (1, 1, 1));
        assert!(ui.threads().iter().any(|row| row.title == "gap fixture"));
        assert!(ui.threads_next_cursor().is_some());
        let Some(Observed::Page { generation: next, .. }) = observed.try_recv().ok() else {
            panic!("reload ticket was not admitted");
        };
        assert_eq!(next, ui.list_generation());
        assert!(observed.try_recv().is_err());
    }).await.unwrap();
    send.try_send(UiAction::Quit).unwrap();
    control_tests::finish_bridge(bridge, &incoming).await;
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
