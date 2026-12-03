//! Core shutdown error policy and owner-backed outbox witnesses.
use super::*;
#[cfg(test)]
use shellboy_tui::pending_updates::{CRITICAL_LIMIT, MAIN_RESERVE, WORKER_LIMIT};
pub(super) async fn finish(
    updates: &BufferedUpdates<ApiError, ContentFilterFacts>,
    actions: &mut shellboy_tui::action_channel::ActionReceiver<
        crate::client_operation::ClientOperation,
    >,
    result: Result<(), ApiError>,
) -> Result<(), ApiError> {
    if result.as_ref().err().is_some_and(|error| {
        error
            .details
            .as_ref()
            .is_some_and(|details| details["forced_shutdown"] == true)
    }) {
        return result;
    }
    if updates.drain(actions).await {
        return Err(ApiError::new(
            ErrorCode::InvalidState,
            "Forced shutdown while UI delivery was pending",
        )
        .details(serde_json::json!({"forced_shutdown": true})));
    }
    result
}
#[cfg(test)]
type TestUpdate = UiUpdate<ApiError, ContentFilterFacts>;

#[cfg(test)]
pub(crate) fn test_outbox() -> (impl Fn(TestUpdate), impl Fn() -> TestUpdate) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let outbox = BufferedUpdates::new(tx);
    let worker = outbox.worker();
    (
        move |update| worker.try_send(update).unwrap(),
        move || {
            outbox.flush();
            rx.try_recv().unwrap()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shellboy_tui::ui_update::ThreadDeletionReply;
    fn critical(request_id: u64) -> UiUpdate<ApiError, ContentFilterFacts> {
        UiUpdate::ThreadDeletion {
            request_id,
            args: ThreadDeleteArgs {
                preview_marker: None,
                thread_id: "t".into(),
                descendants: false,
            },
            execute: true,
            result: Ok(ThreadDeletionReply::Deleted(vec!["t".into()])),
        }
    }
    fn receipt_startup() -> receipt_delivery::Startup {
        let mut pending = HashMap::new();
        let mut receipts = Vec::new();
        for revision in 0..shellboy_tui::queue_model::BATCH_LIMIT as u64 {
            let message = format!("message-{revision}");
            pending.insert(
                message.clone(),
                shellboy_tui::queue_model::PendingReceipt {
                    thread: "thread".into(),
                    draft: "draft".into(),
                    revision,
                    checked: true,
                    repeat: false,
                },
            );
            receipts.push((message, ReceiptStatus::Completed));
        }
        receipt_delivery::Startup {
            pending,
            batch: receipt_delivery::Batch::new(receipts),
        }
    }
    struct HeldProjectionSlots(Vec<std::sync::mpsc::Sender<()>>);
    impl Drop for HeldProjectionSlots {
        fn drop(&mut self) {
            for release in self.0.drain(..) {
                let _ = release.send(());
            }
        }
    }
    async fn hold_projection_slots() -> HeldProjectionSlots {
        let mut holds = HeldProjectionSlots(Vec::new());
        for _ in 0..2 {
            let (started, ready) = tokio::sync::oneshot::channel();
            let (release, waiting) = std::sync::mpsc::channel();
            holds.0.push(release);
            tokio::spawn(async move {
                presentation_work(move || {
                    let _ = started.send(());
                    let _ = waiting.recv();
                })
                .await
                .unwrap();
            });
            crate::test_watchdog::watchdog("held presentation admission", ready)
                .await
                .unwrap()
                .unwrap();
        }
        holds
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn serve_storage_failure_stops_and_reports_error() {
        let (root, owner, control, server) = control_tests::fixture().await;
        let (requests, dispatch) = mpsc::channel(1);
        let report = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let emit = report.clone();
        let task = tokio::spawn(crate::serve::run_prepared(
            crate::owner_session::Prepared {
                owner,
                control: control.clone(),
                server,
                requests: dispatch,
                cwd: root.path().into(),
            },
            std::future::pending(),
            move |value| {
                emit.lock().unwrap().push(value.clone());
                true
            },
        ));
        drop(requests);
        control.fail_storage().await;
        assert!(
            !crate::test_watchdog::watchdog("serve reports fatal storage stop", task)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        );
        let records = report.lock().unwrap();
        assert_eq!(records.last().unwrap()["error"]["code"], "save_failed");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn real_frontend_cancel_quit_and_one_force_survive_full_reserve_and_retained_batch() {
        let (root, mut owner, control, server) = control_tests::fixture().await;
        owner.loaded.config.io.shutdown_grace_ms = 0;
        const CLOSING_SENDS: i64 = 16;
        let _held_projections = hold_projection_slots().await;
        // Isolate delivery pressure from same-Thread selection-revision CAS:
        // each queued request has a distinct existing recovery-wait owner and
        // stays held, so this fixture starts no model HTTP request.
        owner.db.call(|db| {
            let tx = db.transaction()?;
            for n in 0..CLOSING_SENDS {
                let thread = format!("closing-thread-{n}");
                let run = format!("closing-run-{n}");
                tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) SELECT ?1,?1,cwd,agents_path,profile_id,model_id,'now' FROM thread WHERE id='thread'", [&thread])?;
                tx.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES(?1,?2,'live','now')", rusqlite::params![run,thread])?;
                tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES(?1,?2,?1,'recovery_wait','now')", rusqlite::params![run,thread])?;
            }
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        let worker = out.worker();
        for n in 0..WORKER_LIMIT {
            assert!(worker.defer(critical(n as u64)).is_none());
        }
        assert!(worker.defer(critical(WORKER_LIMIT as u64)).is_some());
        for n in WORKER_LIMIT..CRITICAL_LIMIT {
            assert!(out.defer(critical(n as u64)).is_none());
        }
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(64);
        sender
            .try_send(UiAction::RenderWidth { width: 120 })
            .unwrap();
        let closing_cwd = root.path().to_path_buf();
        let bridge_control = control.clone();
        let cwd = root.path().to_path_buf();
        let bridge = tokio::spawn(async move {
            let result = control_tests::run_injected_client(
                receiver,
                out,
                cwd,
                &owner,
                Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
                Arc::new(Semaphore::new(32)),
                Some(receipt_startup()),
            )
            .await;
            let closed =
                crate::owner_session::close(owner, Some(bridge_control), Some(server)).await;
            result.and(closed)
        });
        // Saved readback, woken by the public saved-change feed for this Thread.
        let events = |after: Option<String>, thread_ids: Vec<String>| {
            let control = control.clone();
            async move {
                let reply = control
                    .request(crate::protocol::Request::new(
                        uuid::Uuid::new_v4().to_string(),
                        crate::protocol::Command::EventsWait(crate::protocol::EventsWaitArgs {
                            change_cursor: after,
                            thread_ids,
                            timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                            include_text: false,
                            include_reasoning_activity: false,
                            include_output: false,
                        }),
                    ))
                    .await;
                serde_json::from_value::<shellboy_protocol::event_reply::EventsWaitResult>(
                    reply.result.unwrap(),
                )
                .unwrap()
                .change_cursor
            }
        };
        let mut cursor = events(None, vec!["thread".into()]).await;
        sender
            .try_send(UiAction::Cancel {
                thread_id: "thread".into(),
            })
            .unwrap();
        crate::test_watchdog::watchdog("committed cancellation", async {
            loop {
                let state: String = control
                    .store
                    .database
                    .call(|db| {
                        Ok(db.query_row(
                            "SELECT state FROM run WHERE id='target-run'",
                            [],
                            |row| row.get(0),
                        )?)
                    })
                    .await
                    .unwrap();
                if state == "stopped" {
                    break;
                }
                cursor = events(Some(cursor), vec!["thread".into()]).await;
            }
        })
        .await
        .unwrap();
        // No UI receiver has read a single update. Cancellation is real durable
        // control work, not just acceptance into the reserved action mailbox.
        // Keep the workload below owner IPC capacity: this witness saturates
        // UI delivery, not owner admission. Durable work must not wait for UI results.
        for revision in 0..CLOSING_SENDS {
            sender
                .try_send(UiAction::Send {
                    generation: 0,
                    selection_revision: 0,
                    snapshot: None,
                    draft_id: format!("closing-{revision}"),
                    revision: u64::try_from(revision).unwrap(),
                    thread_id: Some(format!("closing-thread-{revision}")),
                    cwd: closing_cwd.clone(),
                    text: "synthetic queued closing request".into(),
                    attachments: vec![],
                    connection: None,
                    model: None,
                    effort: None,
                })
                .unwrap();
        }
        sender
            .try_send(UiAction::SaveDraft {
                thread_id: "thread".into(),
                draft: DraftSnapshot {
                    draft_id: "closing-draft".into(),
                    text: "saved with UI stopped".into(),
                    revision: 99,
                    ..Default::default()
                },
                anchor: ViewAnchor::default(),
                follow: true,
            })
            .unwrap();
        sender.try_send(UiAction::Quit).unwrap();
        // Observe durable effects independently of the owner DB worker, which
        // normal shutdown is allowed to close before presentation resumes.
        let db = rusqlite::Connection::open_with_flags(
            root.path().join("data/shellboy.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut changes = events(None, vec![]).await;
        crate::test_watchdog::watchdog("real frontend cancel quit and one force survive full reserve and retained batch", async {
            loop {
                let saved: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM draft WHERE id='closing-draft' AND revision=99)", [], |r| r.get(0)).unwrap();
                let sent: i64 = db.query_row("SELECT count(*) FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE n.kind='user' AND r.target_thread_id GLOB 'closing-thread-*' AND n.payload_json LIKE '%synthetic queued closing request%'", [], |r| r.get(0)).unwrap();
                if saved && sent == CLOSING_SENDS { break; }
                assert!(!bridge.is_finished(), "shutdown must retain pending UI results");
                changes=events(Some(changes), vec![]).await;
            }
        }).await.unwrap_or_else(|error| {
            let draft: Option<i64> = db.query_row("SELECT max(revision) FROM draft WHERE id='closing-draft'", [], |r| r.get(0)).unwrap();
            let mut statement = db.prepare("SELECT kind,count(*) FROM node WHERE payload_json LIKE '%synthetic queued closing request%' GROUP BY kind ORDER BY kind").unwrap();
            let nodes = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
            let mut statement = db.prepare("SELECT r.state,count(*) FROM receipt r JOIN node n ON n.id=r.message_node_id WHERE n.kind='user' AND n.payload_json LIKE '%synthetic queued closing request%' GROUP BY r.state ORDER BY r.state").unwrap();
            let receipts = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
            panic!("durable closing work timed out: {error}; draft_revision={draft:?}, nodes_by_kind={nodes:?}, receipts_by_state={receipts:?}, frontend_finished={}", bridge.is_finished());
        });
        // Resume only to the first delivered force choice, then stop reading
        // and send exactly one real action through the priority mailbox.
        let force = sender.clone();
        let terminal = tokio::task::spawn_blocking(move || {
            for value in &rx {
                match value {
                    UiUpdate::ShutdownProgress {
                        force_available: true,
                        ..
                    } => {
                        force.try_send(UiAction::ForceQuit).unwrap();
                        return rx;
                    }
                    UiUpdate::Shutdown => panic!("ordinary Quit overtook the force choice"),
                    _ => {}
                }
            }
            panic!("UI delivery disconnected before the force choice")
        });
        let _rx = crate::test_watchdog::watchdog("delivered force choice", terminal)
            .await
            .unwrap()
            .unwrap();
        let error = crate::test_watchdog::watchdog(
            "real frontend cancel quit and one force survive full reserve and retained batch",
            bridge,
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
        assert_eq!(error.details.unwrap()["forced_shutdown"], true);
    }
    #[tokio::test]
    async fn completed_owned_shutdown_honors_one_force_while_terminal_marker_is_retained() {
        for failed in [false, true] {
            let (tx, _rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
            tx.send(UiUpdate::RecoveryBell).unwrap();
            let out = BufferedUpdates::new(tx);
            for n in 0..CRITICAL_LIMIT {
                assert!(out.defer(critical(n as u64)).is_none());
            }
            let (sender, mut actions) = shellboy_tui::action_channel::channel::<
                crate::client_operation::ClientOperation,
            >(1);
            sender.try_send(UiAction::ForceQuit).unwrap();
            let result = if failed {
                Err(ApiError::new(
                    ErrorCode::IoFailed,
                    "synthetic shutdown error",
                ))
            } else {
                Ok(())
            };
            // Owned work is already done; final presentation cannot restart its
            // grace or consume this explicit force without acting on it.
            let error = crate::test_watchdog::watchdog(
                "completed owned shutdown honors one force while terminal marker is retained",
                wait_for_shutdown_delivery(&mut actions, &out, Duration::from_secs(60), async {
                    result
                }),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert_eq!(error.details.unwrap()["forced_shutdown"], true);
        }
    }
    #[tokio::test]
    async fn completed_shutdown_terminal_marker_remains_after_all_older_results() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        for n in 0..CRITICAL_LIMIT {
            assert!(out.defer(critical(n as u64)).is_none());
        }
        let (_sender, mut actions) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(1);
        let producer = out.clone();
        let task = tokio::spawn(async move {
            wait_for_shutdown_delivery(&mut actions, &producer, Duration::from_secs(60), async {
                Ok(())
            })
            .await
        });
        tokio::task::yield_now().await;
        assert!(!task.is_finished());
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        let mut count = 0;
        crate::test_watchdog::watchdog(
            "completed shutdown terminal marker remains after all older results",
            async {
                loop {
                    // The first resumed transfer must be made by shutdown itself.
                    // Thereafter release the synthetic one-slot channel explicitly;
                    // FIFO assertions must not require 512 OS timer wakeups in 5s.
                    if count > 0 {
                        out.flush();
                    }
                    while let Ok(value) = rx.try_recv() {
                        match value {
                            UiUpdate::ThreadDeletion { request_id, .. } => {
                                assert_eq!(request_id, count);
                                count += 1;
                            }
                            UiUpdate::Shutdown => {
                                assert_eq!(count, CRITICAL_LIMIT as u64);
                                return;
                            }
                            _ => panic!("unexpected terminal update"),
                        }
                    }
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
        task.await.unwrap().unwrap();
        assert!(!out.pending());
    }
    #[tokio::test]
    async fn reserved_batch_continuation_keeps_fifo_and_worker_permit_until_ui_resumes() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        let worker = out.worker();
        for n in 0..WORKER_LIMIT {
            assert!(worker.defer(critical(n as u64)).is_none());
        }
        let receipt_delivery::Startup {
            mut pending,
            mut batch,
        } = receipt_startup();
        batch.drain(&mut pending, &out);
        assert!(batch.active());
        let slots = Arc::new(Semaphore::new(1));
        let permit = slots.clone().acquire_owned().await.unwrap();
        let task = tokio::spawn(async move {
            let _permit = permit;
            update(&worker, critical(9999)).await;
        });
        tokio::task::yield_now().await;
        assert_eq!(slots.available_permits(), 0);
        for _ in 0..10 {
            batch.drain(&mut pending, &out);
        }
        assert_eq!(
            pending.len(),
            shellboy_tui::queue_model::BATCH_LIMIT - MAIN_RESERVE
        );
        rx.try_recv().unwrap();
        let mut older = 0;
        let mut revisions = Vec::new();
        let mut worker_finished = false;
        crate::test_watchdog::watchdog(
            "reserved batch continuation keeps fifo and worker permit until ui resumes",
            async {
                loop {
                    batch.drain(&mut pending, &out);
                    out.flush();
                    while let Ok(value) = rx.try_recv() {
                        match value {
                            UiUpdate::ThreadDeletion {
                                request_id: 9999, ..
                            } => worker_finished = true,
                            UiUpdate::ThreadDeletion { request_id, .. } => {
                                assert_eq!(request_id, older);
                                older += 1;
                            }
                            UiUpdate::Receipt { revision, .. } => {
                                assert_eq!(older, WORKER_LIMIT as u64);
                                revisions.push(revision);
                            }
                            _ => panic!("unexpected result"),
                        }
                    }
                    if !batch.active() && !out.pending() && worker_finished {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
        task.await.unwrap();
        assert_eq!(slots.available_permits(), 1);
        assert!(pending.is_empty());
        assert_eq!(
            revisions,
            (0..shellboy_tui::queue_model::BATCH_LIMIT as u64).collect::<Vec<_>>()
        );
    }
    #[test]
    fn disconnect_releases_the_bounded_batch_and_outbox() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        for n in 0..CRITICAL_LIMIT {
            assert!(out.defer(critical(n as u64)).is_none());
        }
        let receipt_delivery::Startup {
            mut pending,
            mut batch,
        } = receipt_startup();
        drop(rx);
        out.flush();
        batch.drain(&mut pending, &out);
        assert!(out.closed());
        assert!(!out.pending());
        assert!(!batch.active());
    }
}

#[cfg(test)]
mod stalled_send_projection_tests {
    use super::*;
    use futures_util::FutureExt;

    #[tokio::test]
    async fn shutdown_releases_a_pending_post_commit_projection_without_polling_new_work() {
        let stop = CancellationToken::new();
        let projection =
            post_commit_projection(&stop, std::future::pending::<Result<(), ApiError>>());
        tokio::pin!(projection);
        assert!(projection.as_mut().now_or_never().is_none());
        stop.cancel();
        assert_eq!(projection.now_or_never(), Some(None));
        let polled = std::sync::atomic::AtomicBool::new(false);
        assert!(
            post_commit_projection(&stop, async {
                polled.store(true, Ordering::SeqCst);
                Ok::<_, ApiError>(())
            })
            .await
            .is_none()
        );
        assert!(!polled.load(Ordering::SeqCst));
    }
}
