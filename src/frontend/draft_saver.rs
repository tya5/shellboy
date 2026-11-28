//! Existing autosave queue, per-Thread coalescing and worker lifetime.
use super::*;
type Snapshot = (String, DraftSnapshot, ViewAnchor, bool);
struct PendingSave {
    draft: DraftSnapshot,
    anchor: ViewAnchor,
    follow: bool,
    notified: bool,
}
pub(super) struct DraftSaver {
    backlog: HashMap<String, PendingSave>,
    sender: mpsc::Sender<Snapshot>,
    worker: tokio::task::JoinHandle<Result<(), ApiError>>,
    language: UiLanguage,
    // Stop pumping a dead worker; each retained Thread is warned once.
    closed: bool,
}
impl DraftSaver {
    pub(super) fn new(
        owner: native_history::Owner<'_>,
        language: UiLanguage,
        results: mpsc::Sender<BackgroundResult>,
        disconnected: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        use std::sync::atomic::Ordering;
        let data_dir = owner.data_dir.to_path_buf();
        let instance = owner.instance.to_owned();
        let (sender, mut receiver) = mpsc::channel::<Snapshot>(32);
        let worker = tokio::spawn(async move {
            let owner = native_history::Owner {
                data_dir: &data_dir,
                instance: &instance,
            };
            let mut failure = None;
            let mut refused_anchors = HashMap::new();
            while let Some((thread, draft, anchor, follow)) = receiver.recv().await {
                let stamp = (draft.draft_id.clone(), draft.revision, draft.cursor);
                let restored = draft
                    .restored_source
                    .clone()
                    .map(|source| (draft.draft_id.clone(), source));
                let result = if disconnected.load(Ordering::Acquire) {
                    Err(ApiError::new(
                        ErrorCode::AppNotRunning,
                        "Composer is disconnected; draft kept",
                    ))
                } else {
                    save_draft(&owner, thread.clone(), draft, anchor.clone(), follow).await
                };
                match &result {
                    Ok(()) => {
                        // A later save for this Thread supersedes a refused view.
                        refused_anchors.remove(&thread);
                    }
                    // A committed send already consumed this snapshot. Do not
                    // resurrect it, report a save failure, or clear anchor refusals.
                    Err(error)
                        if error.code == ErrorCode::OperationConflict
                            && error
                                .details
                                .as_ref()
                                .and_then(|details| details["reason"].as_str())
                                == Some("draft_revision_submitted") =>
                    {
                        continue;
                    }
                    Err(error) if error.code == ErrorCode::CursorExpired => {
                        refused_anchors.insert(thread.clone(), error.clone());
                    }
                    // A non-live Thread cannot own a saved draft. Its typed
                    // refusal still reaches the interactive client.
                    Err(error) if error.code == ErrorCode::TargetUnavailable => {}
                    Err(error) => {
                        if compose_transport_error(error) {
                            disconnected.store(true, Ordering::Release);
                        }
                        failure = Some(error.clone());
                    }
                }
                let _ = results
                    .send(BackgroundResult::DraftSaved {
                        thread_id: thread,
                        restored,
                        stamp,
                        anchor,
                        follow,
                        result,
                    })
                    .await;
            }
            failure
                .or_else(|| refused_anchors.into_values().next())
                .map_or(Ok(()), Err)
        });
        Self {
            backlog: HashMap::new(),
            sender,
            worker,
            language,
            closed: false,
        }
    }
    pub(super) fn enqueue(
        &mut self,
        thread: String,
        draft: DraftSnapshot,
        anchor: ViewAnchor,
        follow: bool,
        closing: bool,
    ) -> bool {
        if closing || self.backlog.len() < 64 || self.backlog.contains_key(&thread) {
            let notified = self.backlog.get(&thread).is_some_and(|save| save.notified);
            self.backlog.insert(
                thread,
                PendingSave {
                    draft,
                    anchor,
                    follow,
                    notified,
                },
            );
            true
        } else {
            false
        }
    }
    pub(super) fn rejected_message(&self, language: UiLanguage) -> &'static str {
        if self.closed || self.sender.is_closed() {
            i18n::local!(
                language,
                "下書き保存workerが停止し、保存待ちも満杯です。本文を保持しています。保存は再試行されません。終了前に本文を控えてください",
                "Draft-save worker stopped. Text remains on screen. No automatic retry"
            )
        } else {
            i18n::local!(
                language,
                "下書き保存キューが満杯です。本文を保持しています。空きができてから再操作してください",
                "Draft-save queue is full. Text kept. Wait for capacity, then retry"
            )
        }
    }
    pub(super) fn pump(&mut self) -> Option<String> {
        if self.closed {
            return self.backlog.iter_mut().find_map(|(thread, save)| {
                if save.notified {
                    return None;
                }
                save.notified = true;
                Some(thread.clone())
            });
        }
        while let Some(thread) = self.backlog.keys().next().cloned() {
            let PendingSave {
                draft,
                anchor,
                follow,
                notified,
            } = self.backlog.remove(&thread).unwrap();
            match self
                .sender
                .try_send((thread.clone(), draft, anchor, follow))
            {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full((_, draft, anchor, follow))) => {
                    self.backlog.insert(
                        thread,
                        PendingSave {
                            draft,
                            anchor,
                            follow,
                            notified,
                        },
                    );
                    break;
                }
                Err(mpsc::error::TrySendError::Closed((_, draft, anchor, follow))) => {
                    self.backlog.insert(
                        thread.clone(),
                        PendingSave {
                            draft,
                            anchor,
                            follow,
                            notified: true,
                        },
                    );
                    self.closed = true;
                    return Some(thread);
                }
            }
        }
        None
    }
    // Pump persistence on every frontend turn; only its failure projection waits
    // for the main producer's reserved UI capacity.
    pub(super) fn pump_delivery(
        &mut self,
        failure: &mut Option<String>,
        updates: &BufferedUpdates,
    ) {
        if failure.is_none() {
            *failure = self.pump();
        }
        if updates.main_ready()
            && let Some(thread_id) = failure.take()
        {
            let rejected = updates.defer(UiUpdate::DraftSaveFailed {
                thread_id,
                message: i18n::local!(
                    self.language,
                    "下書き保存workerが停止しました。本文を保持しています。終了時に保存失敗として報告します",
                    "Draft-save worker stopped. Text is retained. Save failure will be reported on exit"
                ).into(),
            });
            assert!(
                rejected.is_none(),
                "reserved main capacity was consumed concurrently"
            );
        }
    }
    pub(super) fn forget_threads(&mut self, deleted: &HashSet<String>) {
        self.backlog.retain(|thread, _| !deleted.contains(thread));
    }
    pub(super) async fn finish(self) -> tokio::task::JoinHandle<Result<(), ApiError>> {
        for (
            thread,
            PendingSave {
                draft,
                anchor,
                follow,
                ..
            },
        ) in self.backlog
        {
            let _ = self.sender.send((thread, draft, anchor, follow)).await;
        }
        drop(self.sender);
        self.worker
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn worker_notice_uses_loaded_language_and_preserves_reserved_delivery_and_raw_drafts() {
        assert_eq!(UiLanguage::default(), UiLanguage::En);
        for (language, expected) in [
            (
                "default",
                "Draft-save worker stopped. Text is retained. Save failure will be reported on exit",
            ),
            (
                "en",
                "Draft-save worker stopped. Text is retained. Save failure will be reported on exit",
            ),
            (
                "ja",
                "下書き保存workerが停止しました。本文を保持しています。終了時に保存失敗として報告します",
            ),
        ] {
            for count in [0, 1, 2, 10] {
                let (root, owner, control, server) = if language == "default" {
                    let root = tempfile::tempdir().unwrap();
                    let config = root.path().join("config.toml");
                    std::fs::write(&config, "default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[connections.fixture]\nbase_url=\"http://127.0.0.1:9/v1\"\n").unwrap();
                    let owner = crate::app::DataOwner::start(
                        Some(config),
                        Some(root.path().join("data")),
                        root.path().into(),
                    )
                    .await
                    .unwrap();
                    let control = crate::control::Control::new(&owner, root.path().into());
                    let (rpc, receive) = tokio::sync::mpsc::channel(16);
                    let server = crate::ipc::LocalServer::bind(&owner, rpc).await.unwrap();
                    tokio::spawn(control.clone().serve(receive));
                    (root, owner, control, server)
                } else {
                    crate::frontend::control_tests::fixture_with_language(language).await
                };
                let (results, _incoming) = mpsc::channel(1);
                let mut saver = DraftSaver::new(
                    selected_owner(&control),
                    control.store.config.ui.language,
                    results,
                    Default::default(),
                );
                saver.worker.abort();
                crate::test_watchdog::watchdog(
                    "draft worker receiver closes",
                    saver.sender.closed(),
                )
                .await
                .unwrap();
                let mut originals = HashMap::new();
                let mut ui = UiState::new(&control.store.config, root.path().into());
                ui.select_thread("thread-0".into());
                ui.insert("UI source 🦀 e\u{301}（保持）", false);
                let ui_before = serde_json::to_value(&ui.view().draft).unwrap();
                for index in 0..count {
                    let thread = format!("thread-{index}");
                    let draft = DraftSnapshot {
                        draft_id: format!("draft-{index}"),
                        revision: 17 + index as u64,
                        text: format!("draft {index}: 日本語 🦀 e\u{301}（原文）"),
                        cursor: 5,
                        typed_prefix: 2,
                        restored_source: None,
                        ..Default::default()
                    };
                    originals.insert(
                        thread.clone(),
                        (serde_json::to_value(&draft).unwrap(), draft.typed_prefix),
                    );
                    assert!(saver.enqueue(
                        thread,
                        draft,
                        ViewAnchor {
                            node_id: Some("anchor-source".into()),
                            char_offset: 2
                        },
                        false,
                        false
                    ));
                }
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                tx.send(UiUpdate::RecoveryBell).unwrap();
                let updates = BufferedUpdates::new(tx);
                for revision in 0..512 {
                    assert!(
                        updates
                            .defer(UiUpdate::Receipt {
                                draft_id: "outbox-source".into(),
                                revision,
                                thread_id: Some("outbox-thread".into()),
                                status: ReceiptStatus::Accepted,
                                message: None,
                            })
                            .is_none()
                    );
                }
                assert!(!updates.main_ready());
                let mut failure = None;
                for _ in 0..4 {
                    saver.pump_delivery(&mut failure, &updates);
                }
                assert_eq!(failure.is_some(), count > 0);
                assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
                let mut receipts = Vec::new();
                let mut warned = HashSet::new();
                for _ in 0..1024 {
                    saver.pump_delivery(&mut failure, &updates);
                    updates.flush_pending();
                    while let Ok(value) = rx.try_recv() {
                        match value {
                            UiUpdate::Receipt {
                                revision,
                                draft_id,
                                thread_id,
                                message,
                                ..
                            } => {
                                assert_eq!(draft_id, "outbox-source");
                                assert_eq!(thread_id.as_deref(), Some("outbox-thread"));
                                assert!(message.is_none());
                                receipts.push(revision);
                            }
                            UiUpdate::DraftSaveFailed { thread_id, message } => {
                                assert_eq!(
                                    receipts.len(),
                                    512,
                                    "notice must not bypass prior critical updates"
                                );
                                assert_eq!(message, expected);
                                assert!(
                                    warned.insert(thread_id.clone()),
                                    "exactly once per retained Thread"
                                );
                                ui.apply(UiUpdate::DraftSaveFailed { thread_id, message });
                            }
                            _ => panic!("unexpected update"),
                        }
                    }
                }
                assert_eq!(receipts, (0..512).collect::<Vec<_>>());
                assert_eq!(warned.len(), count);
                assert!(failure.is_none());
                assert_eq!(saver.backlog.len(), count);
                for (thread, (draft, typed_prefix)) in originals {
                    assert!(warned.contains(&thread));
                    let saved = &saver.backlog[&thread];
                    assert_eq!(serde_json::to_value(&saved.draft).unwrap(), draft);
                    assert_eq!(saved.draft.typed_prefix, typed_prefix);
                    assert_eq!(saved.anchor.node_id.as_deref(), Some("anchor-source"));
                    assert_eq!(saved.anchor.char_offset, 2);
                    assert!(!saved.follow);
                }
                assert_eq!(serde_json::to_value(&ui.view().draft).unwrap(), ui_before);
                if count > 0 {
                    assert_eq!(ui.view().status, expected);
                }
                assert!(saver.finish().await.await.unwrap_err().is_cancelled());
                let saved: i64 = owner
                    .db
                    .call(|db| Ok(db.query_row("SELECT count(*) FROM draft", [], |r| r.get(0))?))
                    .await
                    .unwrap();
                assert_eq!(
                    saved, 0,
                    "a stopped worker must not claim persistence or add a retry"
                );
                server.shutdown().await.unwrap();
                control.shutdown().await.unwrap();
                owner.shutdown().await.unwrap();
            }
        }
    }
    #[tokio::test]
    async fn full_backlog_distinguishes_stopped_worker_before_and_after_pump() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let (results, _incoming) = mpsc::channel(1);
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        for number in 0..64 {
            assert!(saver.enqueue(
                format!("thread-{number}"),
                DraftSnapshot::default(),
                ViewAnchor::default(),
                true,
                false,
            ));
        }
        assert!(!saver.enqueue(
            "rejected".into(),
            DraftSnapshot::default(),
            ViewAnchor::default(),
            true,
            false,
        ));
        assert_eq!(saver.backlog.len(), 64);
        assert!(!saver.backlog.contains_key("rejected"));
        assert_eq!(
            saver.rejected_message(UiLanguage::Ja),
            "下書き保存キューが満杯です。本文を保持しています。空きができてから再操作してください"
        );
        saver.worker.abort();
        saver.sender.closed().await;
        assert!(!saver.closed, "pump has not observed closure yet");
        let stopped_message = saver.rejected_message(UiLanguage::Ja);
        assert_eq!(
            stopped_message,
            "下書き保存workerが停止し、保存待ちも満杯です。本文を保持しています。保存は再試行されません。終了前に本文を控えてください"
        );
        let mut warned = HashSet::new();
        while let Some(thread) = saver.pump() {
            assert!(
                warned.insert(thread),
                "retained Threads must be warned once"
            );
        }
        assert_eq!(warned.len(), 64);
        assert_eq!(saver.rejected_message(UiLanguage::Ja), stopped_message);
        assert!(!saver.enqueue(
            "rejected".into(),
            DraftSnapshot::default(),
            ViewAnchor::default(),
            true,
            false,
        ));
        assert!(saver.enqueue(
            "thread-0".into(),
            DraftSnapshot {
                text: "new revision".into(),
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false,
        ));
        assert_eq!(saver.backlog["thread-0"].draft.text, "new revision");
        assert!(saver.pump().is_none(), "revisions must not repeat warnings");
        assert!(saver.enqueue(
            "closing".into(),
            DraftSnapshot::default(),
            ViewAnchor::default(),
            true,
            true,
        ));
        assert_eq!(saver.pump(), Some("closing".into()));
        assert!(saver.pump().is_none());
        assert!(saver.finish().await.await.unwrap_err().is_cancelled());
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn save_consumed_by_submit_does_not_fail_quit_or_replace_view() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let draft = DraftSnapshot {
            text: "input accepted before autosave".into(),
            revision: 7,
            ..Default::default()
        };
        let thread = "thread".to_owned();
        save_draft(
            &selected_owner(&control),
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
        compose_call::<serde_json::Value>(
            &selected_owner(&control),
            Command::DraftSubmit(Box::new(DraftSubmitArgs {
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
        let (results, mut incoming) = mpsc::channel(1);
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        assert!(saver.enqueue(thread.clone(), draft, ViewAnchor::default(), true, true));
        let worker = saver.finish().await;
        crate::test_watchdog::watchdog("obsolete save does not fail shutdown", worker)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(incoming.recv().await.is_none());
        let state: DraftState = compose_call(
            &selected_owner(&control),
            Command::DraftGet(DraftGetArgs {
                thread_id: Some(thread),
                operation_id: None,
            }),
            None,
        )
        .await
        .unwrap();
        assert!(state.draft.is_none(), "must not resurrect submitted input");
        assert!(
            !state.view.unwrap().follow_tail,
            "must not commit view alone"
        );
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn successful_same_thread_save_supersedes_refused_anchor_at_quit() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let (results, mut incoming) = mpsc::channel(4);
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        let mut draft = DraftSnapshot {
            text: "retained input".into(),
            ..Default::default()
        };
        assert!(saver.enqueue(
            "thread".into(),
            draft.clone(),
            ViewAnchor {
                node_id: Some("displaced".into()),
                char_offset: 0
            },
            false,
            false,
        ));
        assert!(saver.pump().is_none());
        let refused = crate::test_watchdog::watchdog(
            "draft worker reports displaced anchor",
            incoming.recv(),
        )
        .await
        .unwrap();
        assert!(
            matches!(refused, Some(BackgroundResult::DraftSaved { result: Err(error), .. }) if error.code == ErrorCode::CursorExpired)
        );
        draft.revision += 1;
        assert!(saver.enqueue("thread".into(), draft, ViewAnchor::default(), true, true));
        let joined = crate::test_watchdog::watchdog(
            "draft worker joins after newer save",
            saver.finish().await,
        )
        .await
        .unwrap();
        joined.unwrap().unwrap();
        assert!(matches!(
            incoming.try_recv(),
            Ok(BackgroundResult::DraftSaved { result: Ok(()), .. })
        ));
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn pumping_persists_backlog_while_ui_outbox_has_no_main_capacity() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let (results, _incoming) = mpsc::channel(1);
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let updates = BufferedUpdates::new(tx);
        // Receipt is deliberately critical; no raw UI or outbox capacity is freed.
        for revision in 0..512 {
            assert!(
                updates
                    .defer(UiUpdate::Receipt {
                        draft_id: "draft".into(),
                        revision,
                        thread_id: Some("thread".into()),
                        status: ReceiptStatus::Accepted,
                        message: None
                    })
                    .is_none()
            );
        }
        assert!(!updates.main_ready());
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        saver.enqueue(
            "thread".into(),
            DraftSnapshot {
                draft_id: "autosave".into(),
                text: "autosave despite stopped UI".into(),
                revision: 5,
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false,
        );
        let mut failure = None;
        // This is the same unconditional helper called by the actual frontend
        // turn: gating pump on main_ready would leave this snapshot unsaved.
        saver.pump_delivery(&mut failure, &updates);
        assert!(failure.is_none());
        crate::test_watchdog::watchdog("src/frontend/draft_saver.rs: pumping_persists_backlog_while_ui_outbox_has_no_main_capacity", async {
            loop {
                let saved: bool = owner
                    .db
                    .call(|db| {
                        Ok(db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM draft WHERE id='autosave' AND revision=5)",
                            [],
                            |r| r.get(0),
                        )?)
                    })
                    .await
                    .unwrap();
                if saved {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(!updates.main_ready());
        saver.finish().await.await.unwrap().unwrap();
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn closed_worker_projects_one_failure_across_ticks_and_keeps_newest_snapshot() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let (results, _incoming) = mpsc::channel(1);
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        saver.worker.abort();
        crate::test_watchdog::watchdog("src/frontend/draft_saver.rs: closed_worker_projects_one_failure_across_ticks_and_keeps_newest_snapshot", saver.sender.closed())
            .await
            .unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let updates = BufferedUpdates::new(tx);
        assert!(saver.enqueue(
            "thread".into(),
            DraftSnapshot {
                text: "first unsaved".into(),
                revision: 5,
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false
        ));
        let mut failure = None;
        for _ in 0..600 {
            saver.pump_delivery(&mut failure, &updates);
        }
        assert!(saver.closed);
        assert_eq!(saver.backlog["thread"].draft.text, "first unsaved");
        assert!(saver.enqueue(
            "thread".into(),
            DraftSnapshot {
                text: "newest unsaved".into(),
                revision: 6,
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false
        ));
        for _ in 0..600 {
            saver.pump_delivery(&mut failure, &updates);
        }
        assert_eq!(saver.backlog["thread"].draft.text, "newest unsaved");
        assert_eq!(saver.backlog["thread"].draft.revision, 6);
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        let mut notices = 0;
        for _ in 0..600 {
            updates.flush_pending();
            while let Ok(value) = rx.try_recv() {
                assert!(matches!(value, UiUpdate::DraftSaveFailed { .. }));
                notices += 1;
            }
        }
        assert_eq!(
            notices, 1,
            "closed worker must not fill the critical outbox on every tick"
        );
        assert!(failure.is_none());
        assert!(saver.enqueue(
            "later-thread".into(),
            DraftSnapshot {
                text: "another unsaved draft".into(),
                revision: 1,
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false
        ));
        for _ in 0..600 {
            saver.pump_delivery(&mut failure, &updates);
        }
        updates.flush_pending();
        assert!(
            matches!(rx.try_recv().unwrap(), UiUpdate::DraftSaveFailed { thread_id, .. } if thread_id == "later-thread")
        );
        assert!(saver.enqueue(
            "later-thread".into(),
            DraftSnapshot {
                text: "latest other draft".into(),
                revision: 2,
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false
        ));
        for _ in 0..600 {
            saver.pump_delivery(&mut failure, &updates);
            updates.flush_pending();
        }
        assert!(
            rx.try_recv().is_err(),
            "new revisions must not repeat the Thread warning"
        );
        assert_eq!(
            saver.backlog["later-thread"].draft.text,
            "latest other draft"
        );
        let joined = saver.finish().await.await.unwrap_err();
        assert!(joined.is_cancelled());
        let saved: i64 = owner
            .db
            .call(|db| Ok(db.query_row("SELECT count(*) FROM draft", [], |row| row.get(0))?))
            .await
            .unwrap();
        assert_eq!(saved, 0);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn closed_worker_reports_its_unsaved_owner_and_cannot_return_success_on_shutdown() {
        let (_root, owner, control, server) = crate::frontend::control_tests::fixture().await;
        let (results, _incoming) = mpsc::channel(1);
        let mut saver = DraftSaver::new(
            selected_owner(&control),
            control.store.config.ui.language,
            results,
            Default::default(),
        );
        saver.worker.abort();
        crate::test_watchdog::watchdog("src/frontend/draft_saver.rs: closed_worker_reports_its_unsaved_owner_and_cannot_return_success_on_shutdown", saver.sender.closed())
            .await
            .unwrap();
        assert!(saver.enqueue(
            "thread".into(),
            DraftSnapshot {
                text: "not saved".into(),
                ..Default::default()
            },
            ViewAnchor::default(),
            true,
            false
        ));
        assert_eq!(saver.pump(), Some("thread".into()));
        let failure = saver.finish().await.await.unwrap_err();
        assert!(failure.is_cancelled());
        let count: i64 = owner
            .db
            .call(|db| Ok(db.query_row("SELECT count(*) FROM draft", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert_eq!(count, 0);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
