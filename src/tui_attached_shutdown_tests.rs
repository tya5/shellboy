use crate::tui_attached_fixture::{
    finish_bridge, fixture, run_attached_fixture, run_injected_fixture,
};
use crate::{
    client_operation::ClientOperation, protocol::ApiError,
    shared::content_filter::ContentFilterFacts,
};
use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};
use shellboy_tui::{ui_action::UiAction, ui_update::UiUpdate};

fn save(text: &str, revision: u64) -> UiAction<ClientOperation> {
    UiAction::SaveDraft {
        thread_id: "thread".into(),
        draft: DraftSnapshot {
            text: text.into(),
            revision,
            ..DraftSnapshot::default()
        },
        anchor: ViewAnchor::default(),
        follow: true,
    }
}

fn drain(updates: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>) {
    while updates.try_recv().is_ok() {}
}

// These tests assert eventual cleanup, not the UI's shutdown grace. Await the
// task directly while draining its bounded update channel, instead of keeping
// a test runtime busy with yield_now polling during filesystem/IPC shutdown.

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saturated_queue_quit_persists_prior_send_and_latest_snapshot_without_starting_management_waits()
 {
    use crate::protocol::{Command, WaitArgs, WaitCondition};
    let (root, owner, control, server) = fixture().await;
    // This case exercises a fresh Run rather than explicit recovery of the seed.
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE turn SET state='stopped'", [])?;
            db.execute("UPDATE run SET state='stopped'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(8);
    sender
        .try_send(UiAction::Send {
            generation: 0,
            selection_revision: 0,
            snapshot: None,
            reply_scope: Default::default(),
            draft_id: "accepted-send".into(),
            revision: 1,
            thread_id: Some("thread".into()),
            cwd: root.path().into(),
            text: "preserved queued message".into(),
            attachments: vec![],
            connection: None,
            model: None,
            effort: None,
        })
        .unwrap();
    sender.try_send(save("older saved snapshot", 1)).unwrap();
    for _ in 0..6 {
        sender
            .try_send(UiAction::Manage(Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: "independent-run".into(),
                }],
                timeout_ms: 60000,
            })))
            .unwrap();
    }
    assert!(matches!(
        sender.try_send(UiAction::RenderWidth { width: 20 }),
        Err(tokio::sync::mpsc::error::TrySendError::Full(_))
    ));
    assert!(
        sender
            .try_send_batch(vec![save("latest quit snapshot", 2), UiAction::Quit])
            .is_empty()
    );
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    finish_bridge(bridge, &incoming).await;
    let db = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    let count:i64=db.query_row("SELECT COUNT(*) FROM node WHERE kind='user' AND payload_json LIKE '%preserved queued message%'",[],|row|row.get(0)).unwrap();
    assert_eq!(count, 1);
    let body: String = db
        .query_row(
            "SELECT body_json FROM draft WHERE thread_id='thread' ORDER BY revision DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<DraftSnapshot>(&body).unwrap().text,
        "latest quit snapshot"
    );
    let unexpected: i64 = db
        .query_row(
            "SELECT count(*) FROM operation_receipt o WHERE NOT EXISTS (
             SELECT 1 FROM receipt r WHERE r.client_operation_id=o.operation_id
         ) AND json_extract(o.result_ref_json,'$.result.accepted') IS NOT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        unexpected, 0,
        "only the accepted send and draft saves may have receipts"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reserved_shutdown_choices_keep_the_existing_grace_wait_and_force_boundaries() {
    let (sender, mut receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(1);
    sender
        .try_send(UiAction::RenderWidth { width: 20 })
        .unwrap();
    sender.try_send(UiAction::Quit).unwrap();
    assert!(matches!(receiver.recv().await, Some(UiAction::Quit)));
    // An early force is ignored just as it is on the ordinary receiver.
    sender.try_send(UiAction::ForceQuit).unwrap();
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let shutdown = tokio::spawn(async move {
        crate::frontend::wait_for_shutdown(
            &mut receiver,
            &updates,
            std::time::Duration::from_millis(20),
            std::future::pending(),
        )
        .await
    });
    async fn progress(
        incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
        wanted: bool,
    ) {
        crate::test_watchdog::receive_until(
            "shutdown progress exposes force choice",
            incoming,
            crate::test_watchdog::WATCHDOG,
            |update| matches!(update, UiUpdate::ShutdownProgress { force_available, .. } if force_available == wanted).then_some(()),
        ).await;
    }
    progress(&incoming, true).await;
    assert!(!shutdown.is_finished());
    drain(&incoming);
    sender.try_send(UiAction::WaitForShutdown).unwrap();
    progress(&incoming, false).await;
    assert!(!shutdown.is_finished());
    progress(&incoming, true).await;
    sender.try_send(UiAction::ForceQuit).unwrap();
    let error = crate::test_watchdog::watchdog("progress", shutdown)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(error.details.unwrap()["forced_shutdown"], true);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_preserves_rejected_inactive_and_active_drafts_at_saturated_admission() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let (root, owner, control, server) = fixture().await;
    let mut ui = shellboy_tui::ui::UiState::<crate::tui_terminal::Native>::new(
        &owner.loaded.config,
        root.path().into(),
    );
    ui.select_thread("thread".into());
    ui.insert("inactive latest 日本語", false);
    let rejected = ui.select_thread("independent".into()).remove(0);
    ui.insert("active latest 😀", false);
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(1);
    sender
        .try_send(UiAction::RenderWidth { width: 20 })
        .unwrap();
    ui.action_rejected(&sender.try_send(rejected).unwrap_err().into_inner());
    let quit = ui.event(Event::Key(KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(
        quit.iter()
            .filter(|a| matches!(a, UiAction::SaveDraft { .. }))
            .count(),
        2
    );
    assert!(sender.try_send_batch(quit).is_empty());
    // A duplicate shutdown request cannot replace the accepted final snapshots.
    assert!(
        sender
            .try_send_batch(vec![
                save("must not replace accepted bundle", 99),
                UiAction::Quit
            ])
            .is_empty()
    );
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    finish_bridge(bridge, &incoming).await;
    let db = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    for (thread, expected) in [
        ("thread", "inactive latest 日本語"),
        ("independent", "active latest 😀"),
    ] {
        let raw: String = db
            .query_row(
                "SELECT body_json FROM draft WHERE thread_id=?1",
                [thread],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<DraftSnapshot>(&raw).unwrap().text,
            expected
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_before_initial_draft_restore_cannot_mask_an_existing_saved_draft() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let (root, owner, control, server) = fixture().await;
    <crate::tui_terminal::Native as shellboy_tui::host::Host>::save_draft(
        crate::tui_host::selected_owner(&control),
        "thread".into(),
        DraftSnapshot {
            draft_id: "persisted".into(),
            revision: 7,
            text: "saved before startup".into(),
            ..Default::default()
        },
        ViewAnchor::default(),
        true,
    )
    .await
    .unwrap();
    let mut ui = shellboy_tui::ui::UiState::<crate::tui_terminal::Native>::new(
        &owner.loaded.config,
        root.path().into(),
    );
    ui.select_thread("thread".into()); // Deliberately do not deliver Thread restore yet.
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(1);
    let quit = ui.event(Event::Key(KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
    )));
    assert_eq!(
        quit.iter()
            .filter(|a| matches!(a, UiAction::SaveDraft { .. }))
            .count(),
        0
    );
    assert!(sender.try_send_batch(quit).is_empty());
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    finish_bridge(bridge, &incoming).await;
    let db = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    let (count, raw): (i64, String) = db
        .query_row(
            "SELECT count(*),body_json FROM draft WHERE thread_id='thread'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(
        serde_json::from_str::<DraftSnapshot>(&raw).unwrap().text,
        "saved before startup"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn refused_native_send_restores_the_exact_frozen_draft() {
    use crate::protocol::{
        Command, Deliver, DraftListArgs, DraftListKind, DraftListPage, DraftRecord,
        DraftRestoreArgs, DraftSubmitArgs, ErrorCode, ThreadCreateArgs,
    };
    let (_root, owner, control, server) = fixture().await;
    let operation = format!(
        "{}:refused-compose",
        control.store.operation_epoch.current()
    );
    let draft = DraftSnapshot {
        text: "retain this draft".into(),
        revision: 7,
        cursor: 4,
        ..Default::default()
    };
    let refused = crate::tui_host::compose_call::<serde_json::Value>(
        &crate::tui_host::selected_owner(&control),
        Command::DraftSubmit(Box::new(DraftSubmitArgs {
            external_send: None,
            thread_id: Some("thread".into()),
            expected_thread_revision: Some(99),
            expected_source_message: None,
            create: ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            },
            draft: Box::new(draft.clone()),
            deliver: Deliver::Next,
        })),
        Some(operation),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, ErrorCode::OperationConflict);
    let native = crate::tui_host::selected_owner(&control);
    let page: DraftListPage = crate::tui_host::compose_call(
        &native,
        Command::DraftList(DraftListArgs {
            thread_id: Some("thread".into()),
            kind: DraftListKind::Restorable,
            limit: 16,
            cursor: None,
        }),
        None,
    )
    .await
    .unwrap();
    let archive = page
        .items
        .into_iter()
        .find_map(|record| match record {
            DraftRecord::Unconfirmed { draft_id, excerpt } if excerpt == draft.text => {
                Some(draft_id)
            }
            _ => None,
        })
        .expect("refused draft appears among restorable drafts");
    assert_eq!(
        crate::tui_host::compose_call::<DraftSnapshot>(
            &native,
            Command::DraftRestore(DraftRestoreArgs {
                archive_id: archive
            }),
            None
        )
        .await
        .unwrap(),
        draft
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_preparation_failure_keeps_newer_input_and_the_original_snapshot() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_protocol::draft::UiAttachment;
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    ui.select_thread("thread".into());
    crate::tui_attached_fixture::install_empty_history(&mut ui);
    ui.insert("original", false);
    let attachment_position = ui.view().draft.text.len();
    ui.insert(shellboy_tui::draft_editor::MARKER, false);
    ui.view_mut().draft.attachments.push(UiAttachment {
        id: "invalid-kind".into(),
        path: Some(root.path().join("not-opened")),
        kind: "invalid".into(),
        state: "ready".into(),
        position: Some(attachment_position),
    });
    let actions = ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    let UiAction::Send { revision, .. } = &actions[0] else {
        panic!()
    };
    let revision = *revision;
    ui.insert(" latest", false);
    let newer = ui.view().draft.clone();
    sender.try_send(actions[0].clone()).unwrap();
    crate::test_watchdog::watchdog("send preparation failure keeps newer input and the original snapshot", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
                let failed = matches!(&update, UiUpdate::Receipt { revision: r, status: shellboy_tui::ui_update::ReceiptStatus::Failed, .. } if *r == revision);
                ui.apply(update);
                if failed { return; }
            }
        }
    }).await.unwrap();
    assert_eq!(ui.view().draft, newer);
    assert_eq!(
        ui.view().pending[&revision].snapshot.text,
        format!("original{}", shellboy_tui::draft_editor::MARKER)
    );
    assert!(ui.view().status.contains(&format!("/restore {revision}")));
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_enter_with_new_instructions_resumes_the_same_turn() {
    use crate::protocol::{Command, OperationTarget};
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&owner.loaded.config, root.path().into());
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(4);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(run_attached_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    assert!(
        sender
            .try_send_batch(ui.select_thread("thread".into()))
            .is_empty()
    );
    let mut saw_recovery = false;
    crate::test_watchdog::receive_until(
        "selected recovery History",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| {
            saw_recovery |= matches!(&update, UiUpdate::Activity { thread_id, generation, snapshot, .. }
                if thread_id == "thread" && *generation == ui.view().generation
                && snapshot.phase == shellboy_protocol::activity::ActivityPhase::Recovery);
            ui.apply(update);
            assert!(sender.try_send_batch(ui.take_deferred_actions()).is_empty());
            (ui.view().draft_history_ready() && saw_recovery).then_some(())
        },
    )
    .await;
    ui.insert("new instructions", false);
    let actions = ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    let UiAction::Send {
        draft_id, revision, ..
    } = &actions[0]
    else {
        panic!("Enter must submit the conversation draft");
    };
    let (draft_id, revision) = (draft_id.clone(), *revision);
    assert!(sender.try_send_batch(actions).is_empty());
    let (operation_id, message_id) =
        crate::test_watchdog::watchdog("native recovery send accepted", async {
            let (mut operation, mut source) = (None, None);
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match update {
                        UiUpdate::SendOperation {
                            draft_id: id,
                            revision: rev,
                            operation_id,
                        } if id == draft_id && rev == revision => operation = Some(operation_id),
                        UiUpdate::ReceiptSource {
                            draft_id: id,
                            revision: rev,
                            node_id,
                        } if id == draft_id && rev == revision => source = Some(node_id),
                        UiUpdate::Receipt {
                            draft_id: id,
                            revision: rev,
                            status:
                                shellboy_tui::ui_update::ReceiptStatus::Failed
                                | shellboy_tui::ui_update::ReceiptStatus::Unknown,
                            message,
                            ..
                        } if id == draft_id && rev == revision => {
                            panic!("native recovery send failed: {message:?}")
                        }
                        _ => {}
                    }
                }
                if let (Some(operation), Some(source)) = (&operation, &source) {
                    return (operation.clone(), source.clone());
                }
            }
        })
        .await
        .unwrap();
    let receipt: serde_json::Value = crate::tui_host::selected_owner(&control)
        .call(Command::OperationGet(OperationTarget { operation_id }))
        .await
        .unwrap();
    let accepted = &receipt["outcome"]["result"];
    assert_eq!(accepted["message_id"], message_id);
    assert_eq!(accepted["delivery_status"], "accepted");
    assert_eq!(accepted["assignment"], "existing_turn");
    assert_eq!(accepted["turn_id"], "target-run");
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_stops_its_thread_while_all_ordinary_command_slots_are_waiting() {
    use crate::protocol::{Command, WaitArgs, WaitCondition};
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(128);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(2));
    let bridge = tokio::spawn(run_injected_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
        slots.clone(),
    ));
    for _ in 0..2 {
        sender
            .try_send(UiAction::Manage(Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: "independent-run".into(),
                }],
                timeout_ms: 60000,
            })))
            .unwrap();
    }
    crate::test_watchdog::wait_for_condition(
        "cancel stops its thread while all ordinary command slots are waiting",
        async || {
            drain(&incoming);
            let count: i64 = control
                .store
                .database
                .call(|db| {
                    Ok(db.query_row(
                        "SELECT COUNT(*) FROM app_meta WHERE key>=?1 AND key<?2",
                        crate::storage::key_range("wait.pending"),
                        |row| row.get(0),
                    )?)
                })
                .await
                .unwrap();
            if count == 2 {
                assert!(slots.try_acquire().is_err());
                return Some(());
            }
            None
        },
    )
    .await
    .unwrap();
    sender
        .try_send(UiAction::Cancel {
            thread_id: "thread".into(),
        })
        .unwrap();
    crate::test_watchdog::wait_for_condition(
        "cancel stops its thread while all ordinary command slots are waiting",
        async || {
            drain(&incoming);
            let state: String = control
                .store
                .database
                .call(|db| {
                    Ok(
                        db.query_row("SELECT state FROM run WHERE id='target-run'", [], |row| {
                            row.get(0)
                        })?,
                    )
                })
                .await
                .unwrap();
            if state == "stopped" {
                return Some(());
            }
            None
        },
    )
    .await
    .unwrap();
    let other: String = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row(
                "SELECT state FROM run WHERE id='independent-run'",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(other, "live");
    sender.try_send(UiAction::CancelWait).unwrap();
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_stop_remains_available_at_full_receipt_budget_and_saves_outcomes() {
    use crate::protocol::{
        Command, ErrorCode, OperationReceiptDetails, OperationTarget, RunDetails, RunState,
        RunTarget, StatusResult, ThreadGetArgs, WaitArgs, WaitCondition, WaitResult, WaitStatus,
    };
    use shellboy_protocol::thread_reply::ThreadDetails;
    let (root, owner, control, server) = fixture().await;
    server.shutdown().await.unwrap();
    let (rpc, mut requests) = tokio::sync::mpsc::channel::<crate::ipc::Invocation>(16);
    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, receive) = tokio::sync::mpsc::channel(16);
    tokio::spawn(control.clone().serve(receive));
    let (ids, mut wait_ids_rx) = tokio::sync::mpsc::channel(2);
    tokio::spawn(async move {
        while let Some(invocation) = requests.recv().await {
            if matches!(invocation.request.command, Command::Wait(_)) {
                ids.send(invocation.request.operation_id.clone())
                    .await
                    .unwrap();
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(4);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(2));
    let bridge = tokio::spawn(run_injected_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
        slots.clone(),
    ));
    let native = crate::tui_host::selected_owner(&control);
    for _ in 0..2 {
        sender
            .try_send(UiAction::Manage(Command::Wait(WaitArgs {
                settlement_cursor: None,
                conditions: vec![WaitCondition::RunEnded {
                    run_id: "independent-run".into(),
                }],
                timeout_ms: 60000,
            })))
            .unwrap();
    }
    let wait_ids = crate::test_watchdog::watchdog("both exact Waits admitted", async {
        let mut ids = Vec::new();
        for _ in 0..2 {
            let operation_id = wait_ids_rx.recv().await.unwrap();
            loop {
                let changed = control.receipt_ready_for_test().notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                drain(&incoming);
                match native
                    .call::<OperationReceiptDetails>(Command::OperationGet(OperationTarget {
                        operation_id: operation_id.clone(),
                    }))
                    .await
                {
                    Ok(receipt) => {
                        assert_eq!(receipt.operation_id, operation_id);
                        assert_eq!(receipt.state, "pending");
                        break;
                    }
                    Err(error) => assert_eq!(error.code, ErrorCode::OperationNotFound),
                }
                changed.await;
            }
            ids.push(operation_id);
        }
        assert_eq!(slots.available_permits(), 0);
        ids
    })
    .await
    .unwrap();
    crate::control::test_support::fill_ordinary_receipt_budget(&control).await;
    let status: StatusResult = native
        .call(Command::Status(Default::default()))
        .await
        .unwrap();
    let StatusResult::Activity(status) = status else {
        panic!("owner activity status must supply the receipt budget");
    };
    assert!(status.receipt_budget.full_result_admission_blocked);
    let observed: ThreadDetails = native
        .call(Command::ThreadGet(ThreadGetArgs {
            include_execution: false,
            thread_id: Some("thread".into()),
            display: false,
        }))
        .await
        .unwrap();
    assert_eq!(observed.thread_id, "thread");
    assert_eq!(
        native
            .call::<serde_json::Value>(Command::RunStop(crate::protocol::RunStopTarget::Thread {
                thread_id: "missing".into(),
                expected_turn: None,
            }))
            .await
            .unwrap_err()
            .code,
        ErrorCode::ThreadNotFound
    );
    sender
        .try_send(UiAction::Cancel {
            thread_id: "thread".into(),
        })
        .unwrap();
    crate::test_watchdog::watchdog("priority Thread stop settles", async {
        loop {
            let changed = control.receipt_ready_for_test().notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            drain(&incoming);
            let stopped: RunDetails = native
                .call(Command::RunGet(RunTarget {
                    run_id: "target-run".into(),
                }))
                .await
                .unwrap();
            if stopped.state == RunState::Stopped {
                break;
            }
            changed.await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        slots.available_permits(),
        0,
        "ordinary slots remain occupied throughout stop"
    );
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT state FROM run WHERE id='independent-run'",
                    [],
                    |row| row.get::<_, String>(0)
                )?,
                "live"
            );
            db.execute(
                "INSERT INTO app_meta(key,value)VALUES('source-still-writable','yes')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    sender.try_send(UiAction::ManagementClosed).unwrap();
    for operation_id in wait_ids {
        crate::test_watchdog::watchdog("F8 close settles admitted Wait", async {
            loop {
                let changed = control.receipt_ready_for_test().notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let receipt: OperationReceiptDetails = native
                    .call(Command::OperationGet(OperationTarget {
                        operation_id: operation_id.clone(),
                    }))
                    .await
                    .unwrap();
                assert_eq!(receipt.operation_id, operation_id);
                if receipt.state != "pending" {
                    assert_eq!(receipt.state, "completed");
                    let outcome: WaitResult =
                        serde_json::from_value(receipt.outcome["result"].clone()).unwrap();
                    assert_eq!(outcome.status, WaitStatus::Interrupted);
                    break;
                }
                changed.await;
            }
        })
        .await
        .unwrap();
    }
    let independent: RunDetails = native
        .call(Command::RunGet(RunTarget {
            run_id: "independent-run".into(),
        }))
        .await
        .unwrap();
    assert_eq!(independent.state, RunState::Live);
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn save_consumed_by_submit_does_not_fail_quit_or_replace_view() {
    use crate::protocol::{Command, Deliver, DraftSubmitArgs, ThreadCreateArgs};
    use crate::tui_host::selected_owner;
    use crate::tui_terminal::Native;
    use shellboy_tui::host::Host;
    let (root, owner, control, server) = fixture().await;
    let draft = DraftSnapshot {
        text: "input accepted before autosave".into(),
        revision: 7,
        ..Default::default()
    };
    let thread = "thread".to_owned();
    Native::save_draft(
        selected_owner(&control),
        thread.clone(),
        draft.clone(),
        ViewAnchor::default(),
        false,
    )
    .await
    .unwrap();
    let operation = format!(
        "{}:accepted-before-save",
        control.store.operation_epoch.current()
    );
    crate::tui_host::compose_call::<serde_json::Value>(
        &selected_owner(&control),
        Command::DraftSubmit(Box::new(DraftSubmitArgs {
            external_send: None,
            thread_id: Some(thread.clone()),
            expected_thread_revision: Some(0),
            expected_source_message: None,
            create: ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            },
            draft: Box::new(draft.clone()),
            deliver: Deliver::Next,
        })),
        Some(operation),
    )
    .await
    .unwrap();
    let state: crate::protocol::DraftState = crate::tui_host::compose_call(
        &selected_owner(&control),
        Command::DraftGet(crate::protocol::DraftGetArgs {
            thread_id: Some(thread.clone()),
            operation_id: None,
        }),
        None,
    )
    .await
    .unwrap();
    assert!(
        state.draft.is_none(),
        "fixture must already have consumed the draft"
    );
    // A consumed editing row may remain physically present behind the receipt fence.
    let retained: Option<String> = owner
        .db
        .call(|db| {
            use rusqlite::OptionalExtension;
            Ok(db
                .query_row(
                    "SELECT body_json FROM draft WHERE thread_id='thread' AND state='editing'",
                    [],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
        .unwrap();
    let (send, actions) = shellboy_tui::action_channel::channel(8);
    assert!(
        send.try_send_batch(vec![
            UiAction::SaveDraft {
                thread_id: thread,
                draft,
                anchor: ViewAnchor::default(),
                follow: true,
            },
            UiAction::Quit
        ])
        .is_empty()
    );
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        actions,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    finish_bridge(bridge, &incoming).await;
    let db = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    use rusqlite::OptionalExtension;
    let after: Option<String> = db
        .query_row(
            "SELECT body_json FROM draft WHERE thread_id='thread' AND state='editing'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(after, retained, "must not rewrite consumed input");
    assert!(
        !db.query_row(
            "SELECT follow_tail FROM view_state WHERE thread_id='thread'",
            [],
            |row| row.get::<_, bool>(0)
        )
        .unwrap(),
        "must not commit view alone"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn successful_same_thread_save_supersedes_refused_anchor_at_quit() {
    let (root, owner, control, server) = fixture().await;
    use shellboy_protocol::draft::DraftAnchorRefusal;
    let (send, actions) = shellboy_tui::action_channel::channel(8);
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    let bridge = tokio::spawn(run_attached_fixture(
        control,
        actions,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let mut draft = DraftSnapshot {
        text: "retained input".into(),
        ..Default::default()
    };
    send.try_send(UiAction::SaveDraft {
        thread_id: "thread".into(),
        draft: draft.clone(),
        anchor: ViewAnchor {
            node_id: Some("displaced".into()),
            char_offset: 0,
        },
        follow: false,
    })
    .unwrap();
    crate::test_watchdog::watchdog("attached draft refuses displaced anchor", async {
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
                if let UiUpdate::DraftViewSaved {
                    thread_id,
                    revision: 0,
                    anchor_refusal,
                    ..
                } = update
                    && thread_id == "thread"
                {
                    assert_eq!(anchor_refusal, Some(DraftAnchorRefusal::CursorExpired));
                    return;
                }
            }
        }
    })
    .await
    .unwrap();
    draft.revision += 1;
    assert!(
        send.try_send_batch(vec![
            UiAction::SaveDraft {
                thread_id: "thread".into(),
                draft,
                anchor: ViewAnchor::default(),
                follow: true,
            },
            UiAction::Quit
        ])
        .is_empty()
    );
    finish_bridge(bridge, &incoming).await;
    let db = rusqlite::Connection::open(root.path().join("data/shellboy.db")).unwrap();
    let (revision, follow) = db.query_row("SELECT draft.revision, view_state.follow_tail FROM draft JOIN view_state USING(thread_id) WHERE thread_id='thread' AND draft.state='editing'", [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?))).unwrap();
    assert_eq!((revision, follow), (1, true));
}
