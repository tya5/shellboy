use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use shellboy_tui::ui::UiState;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_already_queued_management_result_stays_durable_but_cannot_reopen_a_closed_other_view() {
    let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_attached_fixture::run_attached_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    for action in ui.select_thread("thread".into()) {
        sender.try_send(action).unwrap();
    }
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    ui.event(key(KeyCode::F(8)));
    ui.event(Event::Paste("thread create".into()));
    ui.event(key(KeyCode::Enter));
    let actions = ui.event(key(KeyCode::Enter));
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, UiAction::ManagementIntent { .. }))
    );
    for action in actions {
        sender.try_send(action).unwrap();
    }
    let queued=crate::test_watchdog::watchdog("src/tui_attached_management_tests.rs: an_already_queued_management_result_stays_durable_but_cannot_reopen_a_closed_other_view",async {
        loop {
            while let Ok(update)=incoming.try_recv(){
                if matches!(&update,UiUpdate::ScopedManagement{update,..} if matches!(update.as_ref(),UiUpdate::StructuredManagement{..})) {return update;}
                ui.apply(update);for action in ui.take_deferred_actions(){sender.try_send(action).unwrap();}
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }).await.unwrap();
    let count = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row("SELECT count(*) FROM thread", [], |row| {
                row.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(
        count, 3,
        "Thread creation committed before the display result was consumed"
    );
    ui.event(key(KeyCode::Esc));
    ui.select_thread("independent".into());
    let status = ui.view().status.clone();
    ui.apply(queued.clone());
    assert!(ui.management.is_none());
    assert_eq!(
        ui.view().status,
        status,
        "late text cannot enter the newly selected conversation"
    );
    ui.select_thread("thread".into());
    ui.apply(queued);
    assert!(
        ui.management.is_none(),
        "the same original owner in a new epoch also rejects the closed result"
    );
    let count = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row("SELECT count(*) FROM thread", [], |row| {
                row.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(
        count, 3,
        "closing the view does not cancel or repeat a committed mutation"
    );
    sender.try_send(UiAction::Quit).unwrap();
    crate::tui_attached_fixture::finish_bridge(bridge, &incoming).await;
}

use crate::tui_attached_fixture::{
    finish_bridge, fixture, fixture_with_language, run_injected_fixture, unbound_fixture,
};

fn admission_error(
    admission: Result<
        shellboy_tui::host::ManagementAdmission<crate::protocol::ApiError>,
        crate::protocol::ApiError,
    >,
) -> crate::protocol::ApiError {
    match admission {
        Err(error) => error,
        Ok(admission) => admission.result.expect_err("admission failure").error,
    }
}

#[tokio::test]
async fn running_composes_typed_wait_targets_without_the_shell_bundle() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::Command,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use shellboy_protocol::startup::UiLanguage::Ja;
    use shellboy_tui::live_work_model::{LiveWorkTarget, WaitTarget};

    let (_root, owner, control) = unbound_fixture("ja").await;
    owner.db.call(|db| {
        db.execute("UPDATE thread SET title='' WHERE id='independent'", [])?;
        db.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('earlier-run','independent','completed','2026-11-23T00:00:00Z','2026-11-23T00:01:00Z')", [])?;
        Ok(())
    }).await.unwrap();
    let (rpc, mut incoming) = tokio::sync::mpsc::channel::<Invocation>(16);
    let _server = LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, receive) = tokio::sync::mpsc::channel(16);
    let owner_task = tokio::spawn(control.clone().serve(receive));
    let batches = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = batches.clone();
    let thread_batches = std::sync::Arc::new(AtomicUsize::new(0));
    let counted_threads = thread_batches.clone();
    let refuse = std::sync::Arc::new(AtomicBool::new(false));
    let refuse_runs = refuse.clone();
    let refuse_titles = std::sync::Arc::new(AtomicBool::new(false));
    let refuse_threads = refuse_titles.clone();
    let relay = tokio::spawn(async move {
        while let Some(invocation) = incoming.recv().await {
            match &invocation.request.command {
                Command::ShellList(args) if args.execution_ids.is_some() => {
                    let ids = args.execution_ids.as_deref().unwrap();
                    assert_eq!(ids.len(), 2);
                    assert_eq!(
                        ids.iter()
                            .map(String::as_str)
                            .collect::<std::collections::BTreeSet<_>>(),
                        std::collections::BTreeSet::from(["shown", "target-shell"]),
                    );
                    let _ = invocation.reply.send(crate::protocol::Response::success(
                        invocation.request.operation_id,
                        serde_json::json!({"items":[
                            {"execution_id":"shown","last_output_at":"2026-11-24T00:00:01Z"},
                            {"execution_id":"target-shell","command_excerpt":"echo fixture"}
                        ]}),
                    ));
                }
                Command::ShellList(_) => {
                    use serde_json::json;
                    let conditions = [
                        json!({"type":"run_ended","run_id":"independent-run"}),
                        json!({"type":"run_ended","run_id":"unknown-run"}),
                        json!({"type":"run_ended","run_id":"earlier-run"}),
                        json!({"type":"turn_completed","turn_id":"independent-run"}),
                        json!({"type":"thread_settled","thread_ids":["independent","thread"],"states":["completed"]}),
                        json!({"type":"shell_ended","execution_id":"target-shell"}),
                    ];
                    let mut items: Vec<_> = conditions.into_iter().enumerate().map(|(n, condition)| {
                        json!({"execution_id":format!("exec-{n}"), "run_id":"target-run", "state":"running",
                            "wait":{"operation_id":format!("wait-{n}"), "accepted_at":"2026-11-24T00:00:00Z", "timeout_ms":30000, "condition_count":1,
                                "first_condition":condition}})
                    }).collect();
                    items.push(json!({"execution_id":"shown","run_id":"target-run","state":"running","started_at":"2026-11-24T00:00:02Z"}));
                    let _ = invocation.reply.send(crate::protocol::Response::success(
                        invocation.request.operation_id,
                        serde_json::json!({"items":items}),
                    ));
                }
                command => {
                    assert!(
                        !matches!(command, Command::ThreadGet(_)),
                        "unexpected Thread point read"
                    );
                    if let Command::RunList(args) = command {
                        assert_eq!(args.run_ids.len(), 3);
                        assert_eq!(
                            args.run_ids
                                .iter()
                                .map(String::as_str)
                                .collect::<std::collections::BTreeSet<_>>(),
                            std::collections::BTreeSet::from([
                                "earlier-run",
                                "independent-run",
                                "unknown-run"
                            ])
                        );
                        counted.fetch_add(1, Ordering::Relaxed);
                        if refuse_runs.load(Ordering::Relaxed) {
                            let _ = invocation.reply.send(crate::protocol::Response::failure(
                                invocation.request.operation_id,
                                crate::protocol::ApiError::new(
                                    crate::protocol::ErrorCode::InvalidState,
                                    "fixture refusal",
                                ),
                            ));
                            continue;
                        }
                    }
                    if let Command::ThreadList(args) = command {
                        assert_eq!(
                            args.thread_ids.as_deref(),
                            Some(["independent".to_owned()].as_slice())
                        );
                        counted_threads.fetch_add(1, Ordering::Relaxed);
                        if refuse_threads.load(Ordering::Relaxed) {
                            let _ = invocation.reply.send(crate::protocol::Response::failure(
                                invocation.request.operation_id,
                                crate::protocol::ApiError::new(
                                    crate::protocol::ErrorCode::InvalidState,
                                    "fixture refusal",
                                ),
                            ));
                            continue;
                        }
                    }
                    if dispatch.send(invocation).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    let client =
        crate::tui_host::SelectedOwner::new(&owner.loaded.data_dir, &control.store.instance_id);
    let read = || async {
        thread_batches.store(0, Ordering::Relaxed);
        let raw = crate::tui_live_work::read(&client, "thread", "target-run", 7, 7)
            .await
            .unwrap();
        assert_eq!(thread_batches.load(Ordering::Relaxed), 1);
        shellboy_tui::live_work_model::prepare_in(raw, Ja)
    };
    let snapshot = read().await;
    let localized = shellboy_tui::display_header::title_fallback(
        shellboy_protocol::thread_reply::ThreadTitleFallback::NotSent,
        Ja,
    );
    for (position, id) in [(0, "independent-run"), (2, "earlier-run")] {
        let row = &snapshot.rows[position];
        assert!(row.label.contains(&localized));
        assert!(matches!(
            &row.wait_info.as_ref().unwrap().target,
            Some(WaitTarget::Run(run)) if run == id
        ));
    }
    assert_eq!(snapshot.rows.len(), 7);
    for row in &snapshot.rows[3..5] {
        assert!(
            matches!(&row.wait_info.as_ref().unwrap().target, Some(WaitTarget::Thread(id)) if id == "independent")
        );
    }
    assert!(
        matches!(&snapshot.rows[5].wait_info.as_ref().unwrap().target, Some(WaitTarget::Shell(id)) if id == "target-shell")
    );
    assert_eq!(
        snapshot.rows[6].last_output_at.as_deref(),
        Some("2026-11-24T00:00:01Z")
    );
    assert!(
        snapshot.rows[1]
            .wait_info
            .as_ref()
            .unwrap()
            .target
            .is_none()
    );

    refuse_titles.store(true, Ordering::Relaxed);
    let refused_titles = read().await;
    refuse_titles.store(false, Ordering::Relaxed);
    refuse.store(true, Ordering::Relaxed);
    let refused_runs = read().await;
    refuse.store(false, Ordering::Relaxed);
    for (position, target) in [
        (4, WaitTarget::Thread("independent".into())),
        (5, WaitTarget::Shell("target-shell".into())),
    ] {
        let actual = &refused_runs.rows[position]
            .wait_info
            .as_ref()
            .unwrap()
            .target;
        match (actual, target) {
            (Some(WaitTarget::Thread(actual)), WaitTarget::Thread(expected))
            | (Some(WaitTarget::Shell(actual)), WaitTarget::Shell(expected)) => {
                assert_eq!(*actual, expected)
            }
            _ => panic!("unaffected wait target did not resolve"),
        }
    }
    owner
        .db
        .call(|db| {
            db.execute(
                "UPDATE thread SET deleted_at='2026-11-24T00:00:00Z' WHERE id='independent'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let omitted_titles = read().await;
    relay.abort();
    owner_task.abort();

    assert_eq!(batches.load(Ordering::Relaxed), 4);
    for page in [&refused_titles, &omitted_titles, &refused_runs] {
        assert_eq!(page.rows.len(), 7);
        for (position, row) in page.rows[..3].iter().enumerate() {
            assert!(
                matches!(&row.target, LiveWorkTarget::Wait { operation_id, .. }
                if operation_id == &format!("wait-{position}"))
            );
            assert!(row.wait_info.as_ref().unwrap().target.is_none());
        }
    }
    assert_ne!(refused_titles.rows[0].label, omitted_titles.rows[0].label);
    assert_ne!(refused_titles.rows[2].label, omitted_titles.rows[2].label);
    assert_eq!(refused_titles.rows[1].label, omitted_titles.rows[1].label);
    assert_ne!(refused_runs.rows[1].label, snapshot.rows[1].label);
}

#[tokio::test]
async fn recurring_management_mutations_use_selected_listener_without_fallback() {
    use crate::protocol::{Command, ScheduleAddArgs, ServiceAddArgs};
    use tokio_util::sync::CancellationToken;

    let (root, owner, control, server) = fixture().await;
    let (_selected_root, selected, selected_control, selected_server) = fixture().await;
    let commands = [
        Command::ScheduleAdd(ScheduleAddArgs {
            thread_id: Some("thread".into()),
            cron: None,
            at: None,
            in_seconds: Some(3600),
            cwd: None,
            description: None,
            notify: Vec::new(),
            command: "echo schedule".into(),
        }),
        Command::ServiceAdd(ServiceAddArgs {
            name: None,
            thread_id: Some("thread".into()),
            cwd: None,
            description: None,
            command: "echo service".into(),
        }),
    ];
    for (command, result_key) in commands.into_iter().zip(["schedule_id", "service_id"]) {
        let refused = crate::tui_host::management_request(
            crate::tui_host::SelectedOwner::new(
                &root.path().join("without-listener"),
                &control.store.instance_id,
            ),
            command.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(refused.receipt_id.is_none());
        assert_eq!(
            admission_error(Ok(refused)).code,
            crate::protocol::ErrorCode::AppNotRunning
        );
        let applied = crate::tui_host::management_request(
            crate::tui_host::SelectedOwner::new(&selected.loaded.data_dir, &selected.instance_id),
            command,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(applied.result.ok().expect("applied command")[result_key].is_string());
        let receipt = applied.receipt_id.expect("native receipt");
        assert_eq!(
            receipt.split_once(':').unwrap().0,
            selected.operation_epoch.current()
        );
    }
    for (owner, expected) in [(&owner, 0), (&selected, 2)] {
        let count = owner
            .db
            .call(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM schedule WHERE thread_id='thread'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(count, expected);
    }
    selected_server.shutdown().await.unwrap();
    selected_control.shutdown().await.unwrap();
    selected.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn recurring_management_reads_are_instance_fenced_without_fallback() {
    use crate::protocol::{Command, ErrorCode, ScheduleAddArgs, ServiceAddArgs, ThreadTarget};
    use tokio_util::sync::CancellationToken;
    let (root, owner, control, server) = fixture().await;
    let (_other_root, other, other_control, other_server) = fixture().await;
    let target = || ThreadTarget {
        thread_id: Some("thread".into()),
    };
    let dir = &owner.loaded.data_dir;
    let pairs = [
        (
            Command::ScheduleAdd(ScheduleAddArgs {
                thread_id: target().thread_id,
                cron: None,
                at: None,
                in_seconds: Some(3600),
                cwd: None,
                description: None,
                notify: Vec::new(),
                command: "echo schedule".into(),
            }),
            Command::ScheduleList(target()),
            "schedule_id",
        ),
        (
            Command::ServiceAdd(ServiceAddArgs {
                name: None,
                thread_id: target().thread_id,
                cwd: None,
                description: None,
                command: "echo service".into(),
            }),
            Command::ServiceList(target()),
            "service_id",
        ),
    ];
    for (add, list, key) in pairs {
        let added = crate::tui_host::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            add,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let added = added.result.ok().expect("applied command");
        assert!(added[key].is_string(), "{added}");
        let seen = crate::tui_host::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            list.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(seen.receipt_id.is_none());
        let seen = seen.result.ok().expect("selected read");
        assert_eq!(seen["thread_id"], "thread");
        assert_eq!(seen["items"].as_array().unwrap().len(), 1);
        assert_eq!(seen["items"][0][key], added[key]);
        for (directory, code) in [
            (other.loaded.data_dir.clone(), ErrorCode::ProtocolMismatch),
            (
                root.path().join("without-listener"),
                ErrorCode::AppNotRunning,
            ),
        ] {
            let result = crate::tui_host::management_request(
                crate::tui_host::SelectedOwner::new(&directory, &control.store.instance_id),
                list.clone(),
                CancellationToken::new(),
            )
            .await;
            assert_eq!(admission_error(result).code, code);
        }
        let stop = CancellationToken::new();
        stop.cancel();
        let result = crate::tui_host::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            list,
            stop,
        )
        .await;
        assert_eq!(admission_error(result).code, ErrorCode::InvalidState);
    }
    other_server.shutdown().await.unwrap();
    other_control.shutdown().await.unwrap();
    other.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

use crate::{
    client_operation::ClientOperation, protocol::ApiError,
    shared::content_filter::ContentFilterFacts,
};
use shellboy_tui::management_state::ManagementContext;

fn drain(updates: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>) {
    while updates.try_recv().is_ok() {}
}

// These tests assert eventual cleanup, not the UI's shutdown grace. Await the
// task directly while draining its bounded update channel, instead of keeping
// a test runtime busy with yield_now polling during filesystem/IPC shutdown.

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slash_queue_rejection_and_domain_error_recover_input_but_success_releases_it() {
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let mut saturation = Some(slots.clone().acquire_owned().await.unwrap());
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
    for (command, successful) in [
        ("/compact".to_owned(), false),
        ("/fork missing-node".into(), false),
        (format!("/cwd {}", root.path().display()), true),
    ] {
        let mut ui =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        ui.select_thread("thread".into());
        ui.insert(&command, false);
        let actions = ui.event(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        )));
        let UiAction::SubmittedCommand { submission, .. } = &actions[0] else {
            panic!("{actions:?}")
        };
        let revision = submission.revision;
        sender.try_send(actions[0].clone()).unwrap();
        let outcome = crate::test_watchdog::watchdog(
            "slash queue rejection and domain error recover input but success releases it",
            async {
                let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
                loop {
                    let first =
                        tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                    for update in std::iter::once(first).chain(incoming.try_iter()) {
                        if let UiUpdate::CommandOutcome { submission, result } = update {
                            assert_eq!(result.is_ok(), successful, "{command}: {result:?}");
                            return UiUpdate::CommandOutcome { submission, result };
                        }
                    }
                }
            },
        )
        .await
        .unwrap();
        ui.apply(outcome);
        if successful {
            assert!(ui.view().draft.text.is_empty());
            assert!(!ui.view().pending.contains_key(&revision));
        } else {
            assert_eq!(ui.view().draft.text, command);
            assert_eq!(
                ui.view().pending[&revision].status,
                shellboy_tui::ui_update::ReceiptStatus::Failed
            );
        }
        // First rejection is deterministic frontend admission, not a core reply.
        // The following operations enter the real dispatcher with a free slot.
        if command == "/compact" {
            drop(saturation.take());
        }
        crate::test_watchdog::watchdog(
            "slash queue rejection and domain error recover input but success releases it",
            async {
                drop(slots.acquire().await.unwrap());
                drain(&incoming);
            },
        )
        .await
        .unwrap();
    }
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

struct UnusedClipboard;
impl crate::frontend::ClipboardBackend for UnusedClipboard {
    fn capture(
        &self,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::ClipboardPixels> {
        panic!("management fixtures must not access the host clipboard")
    }
    fn copy(
        &self,
        _: String,
        _: crate::config::CopyBackend,
        _: usize,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> crate::frontend::ClipboardFuture<'_, crate::attachments::clipboard::CopyOutcome> {
        panic!("management fixtures must not access the host clipboard")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_mutation_report_retains_authoritative_outcome_on_its_ui_owner() {
    use crate::protocol::*;
    fn request(
        ui: &mut UiState<crate::tui_terminal::Native>,
    ) -> (ManagementContext, UiAction<ClientOperation>) {
        fn context(action: &UiAction<ClientOperation>) -> ManagementContext {
            match action {
                UiAction::SubmittedCommand { action, .. } => context(action),
                UiAction::ManagementIntent { context, .. } => context.clone(),
                _ => panic!("expected scoped command"),
            }
        }
        ui.insert("/status", false);
        let action = ui
            .event(Event::Key(KeyEvent::new(
                KeyCode::Enter,
                KeyModifiers::NONE,
            )))
            .remove(0);
        (context(&action), action)
    }
    for (command, success, stop) in [
        (
            Command::ThreadDelete(ThreadDeleteArgs {
                preview_marker: None,
                thread_id: "deletable".into(),
                descendants: false,
            }),
            true,
            false,
        ),
        (
            Command::ThreadDelete(ThreadDeleteArgs {
                preview_marker: None,
                thread_id: "missing".into(),
                descendants: false,
            }),
            false,
            false,
        ),
        (
            Command::RunStop(crate::protocol::RunStopTarget::exact("target-run".into())),
            true,
            true,
        ),
        (
            Command::StorageCollect(StorageArgs {
                category: Some(StorageCategory::Raw),
            }),
            true,
            false,
        ),
    ] {
        let (root, owner, control, server) = fixture_with_language("ja").await;
        owner.db.call(|db| {
            db.execute("UPDATE thread SET updated_at='2026-01-01T00:00:00Z'", [])?;
            db.execute("UPDATE run SET created_at='2026-01-01T00:00:00Z'", [])?;
            db.execute("UPDATE turn SET created_at='2026-01-01T00:00:00Z'", [])?;
            db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) SELECT 'deletable','delete',cwd,agents_path,profile_id,model_id,updated_at FROM thread WHERE id='thread'", [])?;
            Ok(())
        }).await.unwrap();
        let mut ui =
            UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
        ui.select_thread("thread".into());
        let (old, _) = request(&mut ui);
        ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        let (_, latest) = request(&mut ui);
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
        let (updates, incoming) = std::sync::mpsc::sync_channel(128);
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(2));
        // Both requests occupy their worker slot before the DB gate opens. No
        // time-based scheduling assumption can let the old report win the epoch.
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let db = owner.db.clone();
        let gate = tokio::spawn(async move {
            db.call(move |_| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                Ok(())
            })
            .await
            .unwrap();
        });
        started_rx.await.unwrap();
        let bridge = tokio::spawn(run_injected_fixture(
            control.clone(),
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
            std::sync::Arc::new(UnusedClipboard),
            slots.clone(),
        ));
        sender
            .try_send(UiAction::ManagementIntent {
                context: old,
                action: Box::new(UiAction::Manage(command)),
            })
            .unwrap();
        sender.try_send(latest).unwrap();
        crate::test_watchdog::watchdog("context", async {
            // Semaphore admission does not expose a transition notification.
            while slots.available_permits() != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        release_tx.send(()).unwrap();
        gate.await.unwrap();
        let mut notices = Vec::new();
        let mut reports = Vec::new();
        crate::test_watchdog::watchdog("context", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match &update {
                        UiUpdate::Status {
                            thread_id: Some(thread),
                            text,
                        } if text.contains("照会ID") => {
                            assert_eq!(
                                thread, "thread",
                                "notification owner must not become the referenced target"
                            );
                            notices.push(text.clone());
                        }
                        UiUpdate::ScopedManagement { update, .. } => {
                            if let UiUpdate::StructuredManagement { title, .. } = update.as_ref() {
                                reports.push(title.clone());
                            }
                        }
                        _ => {}
                    }
                    ui.apply(update);
                }
                if !notices.is_empty() && !reports.is_empty() && slots.available_permits() == 2 {
                    break;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(
            reports,
            ["作業 | 状態一覧"],
            "the stale report body is never emitted"
        );
        assert_eq!(notices.len(), 1);
        let (id, response): (String, String) = control.store.database.call(|db| {
            Ok(db.query_row("SELECT operation_id,result_ref_json FROM operation_receipt WHERE result_ref_json IS NOT NULL", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
        }).await.unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["error"].is_null(), success, "{response}");
        assert_eq!(response["result"].is_null(), !success, "{response}");
        assert!(notices[0].ends_with(&id), "{}", notices[0]);
        assert!(notices[0].starts_with(if stop {
            "停止要求を受け付けました"
        } else if success {
            "受付結果: 成功"
        } else {
            "受付結果: 失敗"
        }));
        assert_eq!(
            ui.view().status,
            notices[0],
            "new read reports must not consume the outcome notice"
        );
        assert_eq!(ui.management.as_ref().unwrap().title, "作業 | 状態一覧");
        sender.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shown_config_result_is_read_again_when_a_saved_credential_change_wakes_the_wait() {
    use crate::ipc::{Invocation, LocalServer};
    use crate::protocol::{
        Command, ConfigGetArgs, CredentialsClearArgs, CredentialsSetArgs, Request,
    };
    use tokio::sync::{mpsc, watch};
    let (root, owner, control) = unbound_fixture("en").await;
    let (rpc, mut calls) = mpsc::channel::<Invocation>(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let (dispatch, requests) = mpsc::channel(16);
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    let (cursor, mut observed) = watch::channel(None);
    let relay = tokio::spawn(async move {
        while let Some(invocation) = calls.recv().await {
            if let Command::EventsWait(args) = &invocation.request.command
                && args.thread_ids.is_empty()
                && args.change_cursor.is_some()
            {
                cursor.send_if_modified(|last| {
                    if *last == args.change_cursor {
                        return false;
                    }
                    last.clone_from(&args.change_cursor);
                    true
                });
            }
            if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let (send, receive) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let bridge = tokio::spawn(run_injected_fixture(
        control.clone(),
        receive,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(UnusedClipboard),
        slots.clone(),
    ));
    crate::test_watchdog::watchdog("F8 refresh on a saved change", async {
        let initial = observed.wait_for(Option::is_some).await.unwrap().clone();
        send.try_send(UiAction::Manage(Command::ConfigGet(ConfigGetArgs {})))
            .unwrap();
        let mut shown = 0;
        let mut changed = false;
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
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
        }
        // With the only command slot taken, the next change is kept as one
        // pending refresh and read when the slot frees.
        let previous = observed
            .wait_for(|current| *current != initial)
            .await
            .unwrap()
            .clone();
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
        // The next cursor-bearing wait proves the clear event was processed
        // while the refresh worker's only slot was held.
        observed
            .wait_for(|current| *current != previous)
            .await
            .unwrap();
        assert!(incoming.try_iter().all(|update| !matches!(
            update,
            UiUpdate::StructuredManagement { .. } | UiUpdate::ManagementRefreshed { .. }
        )));
        drop(held);
        // Any other command worker finishing frees the slot for the refresh.
        send.try_send(UiAction::CancelMessages {
            message_ids: vec!["unknown".into()],
            target: shellboy_tui::ui_action::DraftRecoveryTarget {
                draft_id: "draft".into(),
                revision: 0,
                generation: 0,
                thread_id: None,
            },
        })
        .unwrap();
        let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
        loop {
            let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
            for update in std::iter::once(first).chain(incoming.try_iter()) {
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
        }
    })
    .await
    .unwrap();
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
    relay.await.unwrap();
    dispatcher.await.unwrap();
}

mod deletion_policy_tests {
    use super::fixture;
    use crate::protocol::{Command, ErrorCode, ThreadCreateArgs, ThreadDeleteArgs};
    use crate::tui_host::selected_owner;
    use crate::tui_terminal::Native;
    use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};
    use shellboy_tui::host::Host;
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn delete_projects_known_descendants_and_late_autosave_cannot_recreate_deleted_drafts() {
        use crate::tui_attached_fixture::{finish_bridge, run_attached_fixture};
        use shellboy_tui::{
            action_channel,
            ui_action::UiAction,
            ui_update::{ThreadDeletionReply, UiUpdate},
        };
        let (root, owner, control, server) = fixture().await;
        let child = selected_owner(&control)
            .call::<serde_json::Value>(Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                parent_thread_id: Some("thread".into()),
                cwd: None,
                connection: None,
                model: None,
                effort: None,
            }))
            .await
            .unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let draft = DraftSnapshot {
            draft_id: "deleted-draft".into(),
            text: "saved before deletion".into(),
            ..Default::default()
        };
        Native::save_draft(
            selected_owner(&control),
            "thread".into(),
            draft.clone(),
            ViewAnchor::default(),
            true,
        )
        .await
        .unwrap();
        let mut args = ThreadDeleteArgs {
            preview_marker: None,
            thread_id: "thread".into(),
            descendants: true,
        };
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE run SET state='completed' WHERE id='target-run'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        let (send, receive) = action_channel::channel(8);
        let (updates, incoming) = std::sync::mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            receive,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        let deletion = |request_id, args, execute| {
            send.try_send(UiAction::ThreadDeletion {
                request_id,
                args,
                execute,
            })
            .unwrap();
            let incoming = &incoming;
            async move {
                crate::test_watchdog::watchdog("attached deletion reply", async {
                    let deadline =
                        crate::test_watchdog::deadline::Deadline::new("attached UI update");
                    loop {
                        let first =
                            tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                        for update in std::iter::once(first).chain(incoming.try_iter()) {
                            if let UiUpdate::ThreadDeletion {
                                request_id: actual,
                                result,
                                ..
                            } = update
                                && actual == request_id
                            {
                                return result;
                            }
                        }
                    }
                })
                .await
                .unwrap()
            }
        };
        let preview_marker = |reply| {
            let ThreadDeletionReply::Preview(value, _) = reply else {
                panic!("expected preview")
            };
            assert_eq!(value["deletable_now"], true);
            serde_json::from_value(value["preview_marker"].clone()).unwrap()
        };
        args.preview_marker = Some(preview_marker(
            deletion(1, args.clone(), false).await.unwrap(),
        ));
        // The preview is only a snapshot: a Run starting afterwards must
        // still prevent the actual mutation.
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE run SET state='live' WHERE id='target-run'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(
            deletion(2, args.clone(), true).await.is_err(),
            "live Run must remain the Core rejection boundary"
        );
        control
            .store
            .database
            .call(|db| {
                db.execute(
                    "UPDATE turn SET state='completed' WHERE id='target-run'",
                    [],
                )?;
                db.execute("UPDATE run SET state='completed' WHERE id='target-run'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        args.preview_marker = None;
        args.preview_marker = Some(preview_marker(
            deletion(3, args.clone(), false).await.unwrap(),
        ));
        let ThreadDeletionReply::Deleted(deleted) = deletion(4, args, true).await.unwrap() else {
            panic!("expected commit");
        };
        assert!(deleted.contains(&"thread".to_owned()));
        assert!(deleted.contains(&child));
        assert_eq!(deleted.len(), 2);
        // A newer autosave queued before deletion cannot resurrect the draft.
        let mut late = draft;
        late.revision += 1;
        late.text = "must never return".into();
        assert_eq!(
            Native::save_draft(
                selected_owner(&control),
                "thread".into(),
                late,
                ViewAnchor::default(),
                true
            )
            .await
            .unwrap_err()
            .code,
            ErrorCode::TargetUnavailable
        );
        control
            .store
            .database
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM draft WHERE thread_id='thread'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )?,
                    0
                );
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM view_state WHERE thread_id='thread'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }

    #[tokio::test]
    async fn failed_saved_view_cleanup_rolls_back_thread_deletion_and_draft_cleanup() {
        let (root, owner, control, server) = fixture().await;
        let client = selected_owner(&control);
        Native::save_draft(
            client,
            "thread".into(),
            DraftSnapshot {
                draft_id: "preserved-draft".into(),
                text: "saved input".into(),
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
        )
        .await
        .unwrap();
        let draft_get = || {
            Command::DraftGet(crate::protocol::DraftGetArgs {
                thread_id: Some("thread".into()),
                operation_id: None,
            })
        };
        let before: crate::protocol::DraftState = client.call(draft_get()).await.unwrap();
        assert_eq!(before.draft.as_ref().unwrap().text, "saved input");
        assert!(before.view.as_ref().unwrap().follow_tail);
        owner.db.call(|db| {
        db.execute_batch("UPDATE run SET state='completed' WHERE id='target-run';
            CREATE TRIGGER fail_view_delete BEFORE DELETE ON view_state
            WHEN OLD.thread_id='thread' BEGIN SELECT RAISE(ABORT,'fixture view cleanup failure'); END;")?;
        Ok(())
    }).await.unwrap();
        let args = ThreadDeleteArgs {
            preview_marker: None,
            thread_id: "thread".into(),
            descendants: false,
        };
        let error = client
            .call::<serde_json::Value>(Command::ThreadDelete(args))
            .await
            .expect_err("delete must fail");
        assert_eq!(error.code, ErrorCode::SaveFailed);
        let refused = client
            .call::<crate::protocol::DraftState>(draft_get())
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidState);
        server.shutdown().await.unwrap();
        assert_eq!(
            control.shutdown().await.unwrap_err().code,
            ErrorCode::SaveFailed
        );
        owner.shutdown().await.unwrap();

        let owner = crate::app::DataOwner::start(
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = crate::control::Control::new(&owner, root.path().into());
        let (rpc, receive) = tokio::sync::mpsc::channel(16);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        tokio::spawn(control.clone().serve(receive));
        let after: crate::protocol::DraftState =
            selected_owner(&control).call(draft_get()).await.unwrap();
        assert_eq!(after.draft, before.draft);
        assert_eq!(after.view, before.view);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn parent_only_delete_preserves_child() {
        let (_root, owner, control, server) = fixture().await;
        let client = selected_owner(&control);
        let child = client
            .call::<serde_json::Value>(Command::ThreadCreate(ThreadCreateArgs {
                agents: None,
                parent_thread_id: Some("thread".into()),
                cwd: None,
                connection: None,
                model: None,
                effort: None,
            }))
            .await
            .unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE run SET state='completed' WHERE id='target-run'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        let outcome: shellboy_protocol::thread_reply::ThreadDeleteResult = client
            .call(Command::ThreadDelete(ThreadDeleteArgs {
                preview_marker: None,
                thread_id: "thread".into(),
                descendants: false,
            }))
            .await
            .unwrap();
        assert!(outcome.accepted);
        assert_eq!(outcome.deleted_thread_ids, ["thread"]);
        assert!(
            client
                .call::<serde_json::Value>(Command::ThreadGet(crate::protocol::ThreadGetArgs {
                    thread_id: Some(child),
                    display: false,
                }))
                .await
                .is_ok()
        );
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

mod queue_recovery {
    use shellboy_protocol::states::ErrorCode;

    use super::*;
    use crate::{
        control::Control,
        tui_attached_fixture::{finish_bridge, run_attached_fixture},
        tui_host::{SelectedOwner, selected_owner},
    };
    use rusqlite::params;
    use shellboy_protocol::{
        Command,
        command_args::{DraftListArgs, DraftListKind, DraftRestoreArgs},
        draft::{DraftListPage, DraftSnapshot},
    };
    use shellboy_tui::ui_action::DraftRecoveryTarget;
    async fn archives(
        owner: &SelectedOwner<'_>,
        thread_id: Option<String>,
    ) -> Result<Vec<shellboy_protocol::draft::DraftRecord>, crate::protocol::ApiError> {
        let page: DraftListPage = owner
            .call(Command::DraftList(DraftListArgs {
                thread_id,
                kind: DraftListKind::Restorable,
                limit: 128,
                cursor: None,
            }))
            .await?;
        Ok(page.items)
    }
    async fn restore_archive(
        owner: &SelectedOwner<'_>,
        archive_id: String,
    ) -> Result<DraftSnapshot, crate::protocol::ApiError> {
        owner
            .call(Command::DraftRestore(DraftRestoreArgs { archive_id }))
            .await
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unknown_held_input_is_listed_cancelled_and_restored_in_receipt_order_across_restart() {
        use crate::app::DataOwner;
        use shellboy_tui::ui::UiState;
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let path = root.path().join("source.txt");
        std::fs::write(&path, "synthetic attachment").unwrap();
        let owner = DataOwner::start(
            Some(config.clone()),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let cwd = root.path().to_string_lossy().into_owned();
        let file = path.clone();
        owner.db.call(move|db| {
            let tx=db.transaction()?;
            tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread',?1,'','fixture','fixture','2026-10-30T00:00:00Z')",[cwd])?;
            tx.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at)VALUES('old-run','thread','stopped','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z')",[])?;
            tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('old-turn','thread','old-run','stopped','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z')",[])?;
            for (id,content) in [("z-first",serde_json::json!([{"type":"input_text","text":"before"},{"type":"attachment_ref","attachment_id":"file-ref"},{"type":"input_text","text":"after"}])),("a-second",serde_json::json!([{"type":"input_text","text":"second"}]))] {
                let payload=serde_json::json!({"role":"user","content":content}).to_string();let hash=crate::digest::sha256_hex(payload.as_bytes());
                tx.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES(?1,'old-turn','user','2026-10-30T00:00:00Z',?2,?3,?4)",params![id,payload,payload.len()as i64,hash])?;
                tx.execute(r#"INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,updated_at,hold_reason,path_admission)VALUES(?1,?2,'{"kind":"external_cli","label":"human"}','thread',?1,'old-run','old-turn','held','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z','uncertain_path_admission','unknown')"#,params![id,format!("old-instance:{id}")])?;
            }
            tx.execute("INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at)VALUES('file-ref','z-first',?1,'file','external','2026-10-30T00:00:00Z')",[file.to_string_lossy().as_ref()])?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, requests) = tokio::sync::mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        tokio::spawn(control.clone().serve(requests));
        let pending = crate::tui_native_page::read_queue(&control, "thread")
            .await
            .unwrap();
        assert_eq!(
            pending
                .items
                .iter()
                .map(|item| item.message_id.as_str())
                .collect::<Vec<_>>(),
            ["z-first", "a-second"]
        );
        assert!(pending.items.iter().all(|item| item.held && item.uncertain));
        let mut ui =
            UiState::<crate::tui_terminal::Native>::new(&owner.loaded.config, root.path().into());
        ui.select_thread("thread".into());
        let generation = ui.view().generation;
        ui.apply(UiUpdate::History {
            thread_id: "thread".into(),
            generation,
            nodes: vec![],
            pending,
            read_revision: 1,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 0,
            total_nodes: 0,
        });
        ui.insert("/queue", false);
        ui.event(crossterm::event::Event::Key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
        ));
        let database = owner.db.clone();
        let (send, actions) = shellboy_tui::action_channel::channel(8);
        let (updates, receive) = std::sync::mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        let target = DraftRecoveryTarget {
            draft_id: ui.view().draft.draft_id.clone(),
            revision: ui.view().draft.revision,
            generation,
            thread_id: Some("thread".into()),
        };
        // Deliberately reverse explicit request IDs: auto-restore must still
        // use original receipt order, including equal timestamps.
        send.try_send(UiAction::CancelMessages {
            target,
            message_ids: vec!["a-second".into(), "z-first".into()],
        })
        .unwrap();
        let result = crate::test_watchdog::watchdog("attached cancellation restore", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&receive)).unwrap();
                for update in std::iter::once(first).chain(receive.try_iter()) {
                    if matches!(update, UiUpdate::DraftRecovery { .. }) {
                        return update;
                    }
                }
            }
        })
        .await
        .unwrap();
        let UiUpdate::DraftRecovery {
            draft: Some(snapshot),
            ..
        } = &result
        else {
            panic!("unknown held input must have an explicit restore path");
        };
        assert_eq!(
            snapshot.text,
            format!("before{}after\n\nsecond", shellboy_protocol::draft::MARKER)
        );
        assert_eq!(snapshot.attachments.len(), 1);
        assert_eq!(snapshot.attachments[0].path, path);
        assert_eq!(snapshot.attachments[0].position, Some(6));
        ui.apply(result);
        assert_eq!(
            ui.view().draft.text,
            format!("before{}after\n\nsecond", shellboy_protocol::draft::MARKER)
        );
        let listed = archives(&selected_owner(&control), Some("thread".into()))
            .await
            .unwrap();
        assert_eq!(listed.len(), 2);
        let pending = crate::tui_native_page::read_queue(&control, "thread")
            .await
            .unwrap();
        assert_eq!(pending.total, 0);
        ui.apply(UiUpdate::History {
            thread_id: "thread".into(),
            generation,
            nodes: vec![],
            pending,
            read_revision: 2,
            before_cursor: None,
            append: false,
            first_ordinal: 0,
            selection_revision: 0,
            total_nodes: 0,
        });
        assert_eq!(ui.view().pending_messages.total, 0);
        database
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM thread_path WHERE thread_id='thread'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )?,
                    0,
                    "cancel/restore does not deliver unread input"
                );
                assert_eq!(
                    db.query_row("SELECT count(*) FROM model_attempt", [], |row| row
                        .get::<_, i64>(0))?,
                    0,
                    "explicit cancellation never wakes a model"
                );
                Ok(())
            })
            .await
            .unwrap();
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &receive).await;
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let (rpc, requests) = tokio::sync::mpsc::channel(8);
        let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
        tokio::spawn(control.clone().serve(requests));
        let restored = restore_archive(
            &selected_owner(&control),
            "cancelled-message:z-first".into(),
        )
        .await
        .unwrap();
        assert_eq!(
            restored.text,
            format!("before{}after", shellboy_protocol::draft::MARKER)
        );
        assert_eq!(restored.attachments[0].position, Some(6));
        assert_eq!(
            archives(&selected_owner(&control), Some("thread".into()))
                .await
                .unwrap()
                .len(),
            2
        );
        // Simulate the interval after logical Thread deletion but before the
        // frontend removes its draft rows. A live fork still retains the source.
        owner.db.call(|db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('fork','/fixture','','fixture','fixture','now')",[])?;
            db.execute("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('fork',0,'z-first')",[])?;
            db.execute("UPDATE thread SET cursor_node_id='z-first' WHERE id='fork'",[])?;
            db.execute("UPDATE thread SET deleted_at='2026-10-30T00:00:01Z' WHERE id='thread'",[])?;
            assert_eq!(db.query_row("SELECT count(*) FROM draft WHERE state='archived'",[],|row|row.get::<_,i64>(0))?,2);
            Ok(())
        }).await.unwrap();
        assert!(
            archives(&selected_owner(&control), Some("thread".into()))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            restore_archive(
                &selected_owner(&control),
                "cancelled-message:z-first".into()
            )
            .await
            .unwrap_err()
            .code,
            ErrorCode::TargetUnavailable
        );
        drop(server);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    use crate::tui_terminal::Native;
    use serde_json::json;
    use shellboy_protocol::command_args::{DraftGetArgs, MessageCancelArgs, StorageCategory};
    use shellboy_protocol::draft::{DraftRecord, DraftState, ViewAnchor};
    use shellboy_tui::host::Host;

    async fn submitted(owner: &SelectedOwner<'_>, operation: &str) -> DraftRecord {
        let saved: DraftState = owner
            .call(Command::DraftGet(DraftGetArgs {
                thread_id: None,
                operation_id: Some(operation.into()),
            }))
            .await
            .unwrap();
        saved.record.unwrap()
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn selected_exact_submission_is_available_outside_the_first_page() {
        let (_root, owner, control, server) = fixture().await;
        let operation_id = "old-operation";
        let source = "old-composer";
        let rev = 7;
        owner.db.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES('old-message','user','0','{}')", [])?;
            let retained = json!({"draft_submission":{"operation_id":operation_id,"source_draft_id":source,"source_revision":rev,"message_id":"old-message"}}).to_string();
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json) VALUES('old-message',?1,'null','thread','old-message','applied','admitted','0',?2)", params![operation_id,retained])?;
            // Acceptance binds each newer submission in its receipt.
            for n in 0..128 {
                let id = format!("new-{n}");
                let binding = json!({"draft_submission":{"operation_id":id,"source_draft_id":id,"source_revision":1,"message_id":id}}).to_string();
                tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user','1','{}')", [&id])?;
                tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json) VALUES(?1,?1,'null','thread',?1,'applied','admitted','1',?2)", params![id,binding])?;
            }
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let first: DraftListPage = crate::tui_host::compose_call(
            &selected_owner(&control),
            Command::DraftList(DraftListArgs {
                thread_id: Some("thread".into()),
                kind: DraftListKind::Submitted,
                limit: 128,
                cursor: None,
            }),
            None,
        )
        .await
        .unwrap();
        assert_eq!(first.items.len(), 128);
        assert!(first.next_cursor.is_some());
        assert!(!first.items.iter().any(|item| matches!(item, DraftRecord::Submitted {operation_id: id,..} if id == operation_id)));
        let saved = submitted(&selected_owner(&control), operation_id).await;
        assert!(
            matches!(saved, DraftRecord::Submitted { operation_id: id, source_draft_id, source_revision: 7, thread_id, message_id, .. } if id == operation_id && source_draft_id == source && thread_id == "thread" && message_id == "old-message")
        );
        drop(server);
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_copy_is_retired_but_text_and_attachment_restore_without_sending() {
        let (root, owner, control, server) = fixture().await;
        let path = root.path().join("retention-file.txt");
        std::fs::write(&path, b"fixture attachment").unwrap();
        let file = path.to_string_lossy().into_owned();
        crate::control::test_support::seed_cancelled_copy_retention(&owner, file).await;
        let before = owner
            .db
            .call(|db| {
                Ok(db.query_row("SELECT count(*) FROM model_attempt", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .await
            .unwrap();
        let native = selected_owner(&control);
        let cancelled: crate::protocol::MessageCancelResult = crate::tui_host::compose_call(
            &native,
            Command::MessageCancel(MessageCancelArgs {
                message_ids: vec!["retention-message".into()],
            }),
            Some(format!(
                "{}:retention-cancel",
                owner.operation_epoch.current()
            )),
        )
        .await
        .unwrap();
        let archive = cancelled
            .items
            .into_iter()
            .find(|item| item.message_id == "retention-message")
            .and_then(|item| item.archive_draft_id)
            .expect("cancelled message supplies the archive ID");
        control
            .gc
            .collect(StorageCategory::History, chrono::Utc::now())
            .await
            .unwrap();
        let snapshot = restore_archive(&selected_owner(&control), archive.clone())
            .await
            .unwrap();
        assert_eq!(
            snapshot.text,
            format!("before{}after", shellboy_protocol::draft::MARKER)
        );
        assert_eq!(snapshot.attachments.len(), 1);
        assert_eq!(snapshot.attachments[0].position, Some("before".len()));
        assert_eq!(snapshot.attachments[0].path, path);
        owner
            .db
            .call(move |db| {
                assert!(!db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM draft WHERE state='submitted')",
                    [],
                    |r| r.get::<_, bool>(0)
                )?);
                assert!(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM draft WHERE id=?1 AND state='archived')",
                    [archive],
                    |r| r.get::<_, bool>(0)
                )?);
                assert_eq!(
                    db.query_row("SELECT count(*) FROM model_attempt", [], |r| r
                        .get::<_, i64>(0))?,
                    before
                );
                // The receipt keeps the sent draft's identity after retention.
                assert!(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM receipt WHERE client_operation_id='retention-op'
                       AND json_extract(result_json,'$.draft_submission.source_draft_id')='retention-composer'
                       AND json_extract(result_json,'$.draft_submission.source_revision')=7)",
                    [],
                    |r| r.get::<_, bool>(0)
                )?);
                Ok(())
            })
            .await
            .unwrap();
        let saved = submitted(&selected_owner(&control), "retention-op").await;
        assert!(
            matches!(saved, DraftRecord::Submitted { thread_id, source_draft_id, source_revision: 7, message_id, .. } if thread_id == "thread" && source_draft_id == "retention-composer" && message_id == "retention-message")
        );
        // Simulate a crash-before-ack editable copy and an older unfinished submission.
        owner.db.call(|db| {
            let snapshot=serde_json::to_string(&DraftSnapshot{draft_id:"retention-composer".into(),revision:7,text:"stale unsent copy".into(),..Default::default()}).unwrap();
            db.execute("INSERT INTO draft VALUES('retention-composer','thread',7,?1,'editing','later')",[snapshot])?;
            let snapshot=json!({"draft_id":"retention-composer","revision":6,"text":"older unfinished","attachments":[],"_submission":{"source_draft_id":"retention-composer","source_revision":6}}).to_string();
            db.execute("INSERT INTO draft VALUES('older-submitting','thread',6,?1,'submitting','before')",[snapshot])?;Ok(())
        }).await.unwrap();
        let database = owner.db.clone();
        let (send, actions) = shellboy_tui::action_channel::channel(8);
        let (updates, incoming) = std::sync::mpsc::sync_channel(64);
        let bridge = tokio::spawn(run_attached_fixture(
            control.clone(),
            actions,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        send.try_send(UiAction::SelectThread {
            thread_id: "thread".into(),
            generation: 7,
            view_revision: 0,
            known_view: None,
        })
        .unwrap();
        crate::test_watchdog::watchdog("selected consumed draft", async {
            let deadline = crate::test_watchdog::deadline::Deadline::new("attached UI update");
            loop {
                let first = tokio::task::block_in_place(|| deadline.receive(&incoming)).unwrap();
                for update in std::iter::once(first).chain(incoming.try_iter()) {
                    match update {
                        UiUpdate::Thread {
                            generation: 7,
                            draft,
                            ..
                        } => {
                            assert!(draft.is_none());
                            return;
                        }
                        UiUpdate::LoadFailed {
                            generation: 7,
                            message,
                            ..
                        } => panic!("{message}"),
                        _ => {}
                    }
                }
            }
        })
        .await
        .unwrap();
        assert!(
            !archives(
                &selected_owner(&control),
                Some("thread".into())
            )
            .await
            .unwrap()
            .iter()
            .any(|item| matches!(item, DraftRecord::Unconfirmed { draft_id, .. } if draft_id == "older-submitting"))
        );
        assert!(
            restore_archive(&selected_owner(&control), "older-submitting".into())
                .await
                .is_err()
        );
        database.call(|db| {
            assert!(db.query_row("SELECT EXISTS(SELECT 1 FROM draft WHERE id='older-submitting' AND state='submitting')",[],|r|r.get::<_,bool>(0))?);
            // Remove the synthetic old editable fixture to observe insert rejection separately.
            db.execute("DELETE FROM draft WHERE id='retention-composer'",[])?;Ok(())
        }).await.unwrap();
        for revision in [7, 8] {
            let draft = DraftSnapshot {
                draft_id: "retention-composer".into(),
                revision,
                text: "late autosave".into(),
                ..Default::default()
            };
            let result = Native::save_draft(
                selected_owner(&control),
                "thread".into(),
                draft,
                ViewAnchor::default(),
                true,
            )
            .await;
            if revision == 7 {
                assert_eq!(result.unwrap_err().code, ErrorCode::OperationConflict);
            } else {
                result.unwrap();
            }
            let exists=database.call(move|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM draft WHERE id='retention-composer' AND state='editing' AND revision=?1)",[revision as i64],|r|r.get::<_,bool>(0))?)).await.unwrap();
            assert_eq!(exists, revision == 8);
        }
        send.try_send(UiAction::Quit).unwrap();
        finish_bridge(bridge, &incoming).await;
    }
}
