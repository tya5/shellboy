use crate::client_operation::ClientOperation;
use crate::protocol::ApiError;
use crate::shared::content_filter::ContentFilterFacts;
use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};
use shellboy_tui::management_state::ManagementContext;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::ReceiptStatus;
use shellboy_tui::ui_update::UiUpdate;

#[test]
fn unexpected_no_rows_is_not_reclassified_as_a_missing_ui_target() {
    let error = super::storage_error(crate::storage::StorageError::Sqlite(
        rusqlite::Error::QueryReturnedNoRows,
    ));
    assert_eq!(error.code, crate::protocol::ErrorCode::SaveFailed);
}

#[tokio::test]
async fn missing_history_targets_are_local_errors_and_do_not_stop_other_runs() {
    let (_root, owner, control, server) = fixture().await;
    let (updates, incoming) = std::sync::mpsc::sync_channel(32);
    // A continuation names saved positions: page before ordinal 10 of 11.
    let revision = owner
        .db
        .call(|db| {
            let tx = db.transaction()?;
            for ordinal in 0..11 {
                crate::history::append_node(
                    &tx,
                    "thread",
                    &format!("page-{ordinal}"),
                    None,
                    "user",
                    &serde_json::json!({"role":"user","content":[{"type":"input_text","text":"page"}]}),
                    "now",
                )?;
            }
            tx.commit()?;
            Ok(
                crate::history::selection_revision(db, "thread", crate::history::ThreadScope::Live)?
                    as u64,
            )
        })
        .await
        .unwrap();
    let cursor = crate::protocol::PageCursor {
        version: 1,
        scope: "ui_history".into(),
        filter: "thread".into(),
        last_sort_key: "10".into(),
        watermark: 0,
        revision,
        encoding: None,
    }
    .encode()
    .unwrap();
    let reader = super::HistoryReader::new(
        super::selected_owner(&control),
        control.store.config.ui.language,
        &updates,
        80,
    );
    reader
        .page(&super::Reply::new("thread", 7), Some(cursor.clone()), None)
        .await
        .unwrap();
    assert!(
        matches!(incoming.try_recv(),Ok(UiUpdate::History {thread_id,generation:7,append:true,..}) if thread_id=="thread")
    );
    for target in ["missing", "thread"] {
        if target == "thread" {
            owner
                .db
                .call(|db| {
                    db.execute("UPDATE thread SET deleted_at='now' WHERE id='thread'", [])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        let reader = super::HistoryReader::new(
            super::selected_owner(&control),
            control.store.config.ui.language,
            &updates,
            80,
        );
        for before in [None, Some(cursor.clone())] {
            let error = reader
                .page(&super::Reply::new(target, 0), before, None)
                .await
                .unwrap_err();
            assert_eq!(error.code, crate::protocol::ErrorCode::TargetUnavailable);
        }
        let reply = super::WindowReply::new(target, 0, 0);
        let error = reader
            .rebase(&reply, ViewAnchor::default())
            .await
            .unwrap_err();
        assert_eq!(error.code, crate::protocol::ErrorCode::TargetUnavailable);
        let error = reader
            .window(&reply, super::WindowRequest::new(0, 0, false, 0))
            .await
            .unwrap_err();
        assert_eq!(error.code, crate::protocol::ErrorCode::TargetUnavailable);
    }
    let state = owner
        .db
        .call(|db| {
            Ok(db.query_row(
                "SELECT state FROM run WHERE id='independent-run'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(state, "live");
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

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

#[tokio::test]
async fn cancel_has_a_reserved_bounded_coalesced_mailbox_and_closed_receiver_rejects() {
    let (sender, mut receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(1);
    sender
        .try_send(UiAction::RenderWidth { width: 10 })
        .unwrap();
    for _ in 0..1000 {
        sender
            .try_send(UiAction::Cancel {
                thread_id: "first".into(),
            })
            .unwrap();
    }
    assert!(
        matches!(receiver.recv().await,Some(UiAction::Cancel{thread_id}) if thread_id=="first")
    );
    // The in-flight target also occupies its one reserved entry.
    for i in 0..31 {
        sender
            .try_send(UiAction::Cancel {
                thread_id: format!("pending-{i}"),
            })
            .unwrap();
    }
    assert!(matches!(
        sender.try_send(UiAction::Cancel {
            thread_id: "overflow".into()
        }),
        Err(tokio::sync::mpsc::error::TrySendError::Full(_))
    ));
    assert!(matches!(
        receiver.recv().await,
        Some(UiAction::RenderWidth { .. })
    ));
    receiver.complete_cancel();
    assert!(matches!(
        receiver.recv().await,
        Some(UiAction::Cancel { .. })
    ));
    drop(receiver);
    assert!(matches!(
        sender.try_send(UiAction::Quit),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
    ));
}

#[tokio::test]
async fn quit_bypasses_full_normal_queue_but_preserves_accepted_send_and_drafts_in_order() {
    let (sender, mut receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(3);
    sender
        .try_send(UiAction::Send {
            generation: 0,
            selection_revision: 0,
            snapshot: None,
            draft_id: "send".into(),
            revision: 0,
            thread_id: Some("thread".into()),
            cwd: "/tmp".into(),
            text: "accepted send".into(),
            attachments: vec![],
            connection: None,
            model: None,
            effort: None,
        })
        .unwrap();
    sender.try_send(save("accepted older draft", 1)).unwrap();
    sender
        .try_send(UiAction::RenderWidth { width: 10 })
        .unwrap();
    assert!(
        sender
            .try_send_batch(vec![save("latest active draft", 2), UiAction::Quit])
            .is_empty()
    );
    assert!(
        sender
            .try_send_batch(vec![save("duplicate must not replace", 3), UiAction::Quit])
            .is_empty()
    );
    assert!(matches!(
        sender.try_send(UiAction::RenderWidth { width: 20 }),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
    ));
    assert!(matches!(receiver.recv().await,Some(UiAction::Send{text,..}) if text=="accepted send"));
    assert!(receiver.is_closing());
    assert!(matches!(
        sender.try_send(UiAction::RenderWidth { width: 20 }),
        Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
    ));
    assert!(
        matches!(receiver.recv().await,Some(UiAction::SaveDraft{draft,..}) if draft.text=="accepted older draft")
    );
    assert!(
        matches!(receiver.recv().await,Some(UiAction::SaveDraft{draft,..}) if draft.text=="latest active draft")
    );
    assert!(matches!(receiver.recv().await, Some(UiAction::Quit)));
    for _ in 0..1000 {
        sender.try_send(UiAction::WaitForShutdown).unwrap();
        sender.try_send(UiAction::ForceQuit).unwrap();
    }
    assert!(matches!(
        receiver.recv().await,
        Some(UiAction::WaitForShutdown)
    ));
    assert!(matches!(receiver.recv().await, Some(UiAction::ForceQuit)));
}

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
async fn unbound_fixture(
    language: &str,
) -> (
    tempfile::TempDir,
    crate::app::DataOwner,
    std::sync::Arc<crate::control::Control>,
) {
    fixture_at(language, "http://127.0.0.1:9/v1").await
}

async fn fixture_at(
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

#[tokio::test]
async fn watch_detail_composes_saved_owner_facts_over_ipc() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{ApiError, Command, ErrorCode, Response},
    };
    let (_root, owner, control) = unbound_fixture("en").await;
    owner.db.call(|db| {
        db.execute_batch(r#"
            UPDATE thread SET parent_thread_id='independent' WHERE id='thread';
            UPDATE thread SET deleted_at='2026-11-24T00:00:03Z' WHERE id='independent';
            INSERT INTO node(id,kind,created_at,payload_json) VALUES
                ('watch-answer','message','2026-11-24T00:00:01Z','{"content":[{"type":"output_text","text":"visible saved answer"}]}'),
                ('watch-pending','user','2026-11-24T00:00:02Z','{}');
            UPDATE node SET turn_id='target-run', payload_bytes=octet_length(payload_json) WHERE id='watch-answer';
            UPDATE turn SET answer_node_id='watch-answer' WHERE id='target-run';
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)
                VALUES('watch-receipt','watch-op','{}','thread','watch-pending','accepted','2026-11-24T00:00:02Z');
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                VALUES('watch-shell','target-run','target-run','watch-shell-op','stopping','/','{"command":"echo watch"}','UTF-8','UTF-8','closed','2026-11-24T00:00:01Z');
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<127)
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
            SELECT 'watch-extra-'||i,'target-run','target-run','watch-extra-op-'||i,'stopping','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:02Z' FROM n;
        "#)?;
        Ok(())
    }).await.unwrap();
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Copy, Clone)]
    enum Refusal {
        None,
        Pending,
        Turn,
        Detail,
    }
    let refusal = std::sync::Arc::new(AtomicUsize::new(Refusal::None as usize));
    let mode = refusal.clone();
    let (send, mut incoming) = tokio::sync::mpsc::channel::<Invocation>(8);
    let (dispatch, receive) = tokio::sync::mpsc::channel(8);
    let server = LocalServer::bind(&owner, send).await.unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let relay = tokio::spawn(async move {
        while let Some(invocation) = incoming.recv().await {
            let mode = mode.load(Ordering::Relaxed);
            let refuse = match &invocation.request.command {
                Command::MessagePending(_) => mode == Refusal::Pending as usize,
                Command::TurnList(_) => mode == Refusal::Turn as usize,
                Command::ThreadList(args) if mode == Refusal::Detail as usize => {
                    args.include_activity
                        && args.thread_ids.as_deref() == Some(["thread".to_owned()].as_slice())
                }
                _ => false,
            };
            if refuse {
                let _ = invocation.reply.send(Response::failure(
                    invocation.request.operation_id,
                    ApiError::new(ErrorCode::InvalidState, "fixture refusal"),
                ));
            } else if dispatch.send(invocation).await.is_err() {
                break;
            }
        }
    });
    let client =
        crate::tui_host::SelectedOwner::new(&owner.loaded.data_dir, &control.store.instance_id);
    let language = shellboy_protocol::startup::UiLanguage::En;
    let mut browser = shellboy_tui::browser_schedule::Browser::default();
    browser
        .observe_view(
            1,
            String::new(),
            Some("thread".into()),
            true,
            shellboy_tui::watch::BrowserMode::Watch,
            None,
            vec!["thread".into()],
            vec!["independent".into()],
        )
        .unwrap();
    browser.changed("thread");
    let ticket = browser.take(tokio::time::Instant::now()).unwrap();
    let observe = || super::browser::observe_native(&client, &ticket, language);
    let (observation, _) = observe().await.unwrap();
    let details = observation.details.unwrap().unwrap();
    assert_eq!(details.details.len(), 1);
    let facts = details.details[0].facts();
    assert_eq!(facts.parent_title.as_deref(), Some("Deleted parent"));
    assert_eq!(facts.answer_id.as_deref(), Some("watch-answer"));
    assert_eq!(
        facts.answer_preview.as_deref(),
        Some("visible saved answer")
    );
    assert_eq!(facts.pending_messages, Some((1, true)));
    let work = facts.work.as_ref().unwrap();
    assert_eq!(work.shells, 128);
    assert_eq!(work.rows.len(), 1);
    assert_eq!(work.rows[0].state, "stopping");
    assert!(work.rows[0].label.contains("echo watch"));
    assert!(facts.refused_readers.is_empty());
    assert!(!facts.shell_selection_limited);

    refusal.store(Refusal::Pending as usize, Ordering::Relaxed);
    owner.db.call(|db| {
        db.execute_batch(r#"
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
            VALUES ('watch-extra-128','target-run','target-run','watch-extra-op-128','stopping','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:02Z');
        "#)?;
        Ok(())
    }).await.unwrap();
    let (observation, _) = observe().await.unwrap();
    let patch = observation.patch.unwrap();
    assert_eq!(
        patch
            .rows
            .iter()
            .map(|row| row.thread_id.as_str())
            .collect::<Vec<_>>(),
        ["thread"]
    );
    let details = observation.details.unwrap().unwrap();
    let facts = details.details[0].facts();
    assert!(details.missing_ids.is_empty());
    assert_eq!(facts.pending_messages, None);
    assert_eq!(
        facts.refused_readers,
        [shellboy_tui::watch::WatchReader::Pending]
    );
    assert_eq!(facts.parent_title.as_deref(), Some("Deleted parent"));
    assert_eq!(
        facts.answer_preview.as_deref(),
        Some("visible saved answer")
    );
    assert!(facts.shell_selection_limited);
    let work = facts.work.as_ref().unwrap();
    assert_eq!(work.shells, 128);
    assert!(work.rows.is_empty());
    refusal.store(Refusal::Turn as usize, Ordering::Relaxed);
    let (observation, _) = observe().await.unwrap();
    assert_eq!(observation.patch.unwrap().rows[0].thread_id, "thread");
    let details = observation.details.unwrap().unwrap();
    let facts = details.details[0].facts();
    assert_eq!(
        facts.refused_readers,
        [shellboy_tui::watch::WatchReader::Turn]
    );
    assert_eq!(facts.pending_messages, Some((1, true)));
    assert!(facts.answer_id.is_none() && facts.answer_preview.is_none());

    owner.db.call(|db| {
        db.execute_batch("UPDATE run SET state='completed' WHERE id='target-run'; UPDATE turn SET state='completed' WHERE id='target-run';")?;
        Ok(())
    }).await.unwrap();
    assert!(browser.complete(&ticket));
    browser.changed("thread");
    browser.changed("independent");
    let mut cadence = shellboy_tui::browser_schedule::Cadence::default();
    let mut descendants = shellboy_tui::lineage_observer::Observer::default();
    let now = cadence.deadline(&browser, &descendants).unwrap();
    let ticket = cadence
        .take(&mut browser, &mut descendants, now)
        .unwrap()
        .browser
        .unwrap();
    assert!(ticket.ids.iter().any(|id| id == "independent"));
    assert!(ticket.ids.iter().any(|id| id == "thread"));
    assert_eq!(ticket.detail_ids, ["thread"]);
    let tickets = shellboy_tui::browser_schedule::Tickets {
        browser: Some(ticket),
        descendants: None,
    };
    refusal.store(Refusal::Detail as usize, Ordering::Relaxed);
    let result = super::view_read::read(
        &client,
        &tickets,
        language,
        std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert!(
        matches!(&result.as_ref().unwrap().0.browser.as_ref().unwrap().as_ref().unwrap().details,
        Some(Err(error)) if error.code == ErrorCode::InvalidState)
    );
    let (updates, received) = std::sync::mpsc::sync_channel(8);
    super::view_read::complete::<super::Native>(
        control.diagnostics(),
        &mut browser,
        &mut shellboy_tui::lineage_observer::Observer::default(),
        &updates,
        tickets,
        result,
    )
    .await;
    let delivered = received.try_iter().collect::<Vec<_>>();
    assert!(
        !delivered
            .iter()
            .any(|update| matches!(update, UiUpdate::BrowserPatchFailed { .. }))
    );
    let patch = delivered
        .into_iter()
        .find_map(|update| match update {
            UiUpdate::BrowserPatch { patch }
                if patch.rows.iter().any(|row| {
                    row.thread_id == "thread"
                        && row.activity == shellboy_protocol::activity::ActivityPhase::Completed
                }) =>
            {
                Some(patch)
            }
            _ => None,
        })
        .expect("the Browser row patch must deliver the completed Thread");
    assert!(cadence.deadline(&browser, &descendants).is_none());
    let mut watch = shellboy_tui::watch::WatchState::default();
    watch.open(patch.generation, patch.watch_summaries);
    assert!(watch.row("thread").is_some());
    assert!(watch.mark_opened("thread").is_none());
    assert!(watch.seen_completions().is_empty());
    server.shutdown().await.unwrap();
    relay.await.unwrap();
    serving.await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn normal_refresh_retires_only_the_observed_submission() {
    use crate::{
        ipc::{Invocation, LocalServer},
        protocol::{Command, DraftGetArgs, DraftState},
    };
    use std::sync::{Arc, Mutex};
    use tokio::sync::{mpsc, oneshot};

    crate::test_watchdog::watchdog("native bridge settles each admitted send once", async {
        let model = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (root, owner, control) =
            fixture_at("en", &format!("http://{}/v1", model.local_addr().unwrap())).await;
        control.start().await.unwrap();
        let data_dir = owner.loaded.data_dir.clone();
        let gate = Arc::new(Mutex::new(None::<Vec<Invocation>>));
        let (rpc, mut receive) = mpsc::channel::<Invocation>(16);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let (real, dispatch) = mpsc::channel(16);
        let dispatcher = tokio::spawn(control.clone().serve(dispatch));
        let (held, mut submits) = mpsc::channel(2);
        let relay = tokio::spawn({
            let real = real.clone();
            let gate = gate.clone();
            async move {
                while let Some(invocation) = receive.recv().await {
                    if matches!(invocation.request.command, Command::DraftSubmit(_)) {
                        assert!(held.send(invocation).await.is_ok());
                        continue;
                    }
                    if matches!(invocation.request.command, Command::HistoryWindow(_))
                        && let Some(held) = gate.lock().unwrap().as_mut()
                    {
                        held.push(invocation);
                        continue;
                    }
                    if real.send(invocation).await.is_err() {
                        break;
                    }
                }
            }
        });
        let (sender, receiver) =
            shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(8);
        let (updates, source) = std::sync::mpsc::sync_channel(128);
        let (forward, mut incoming) = mpsc::channel(128);
        let forwarder = tokio::task::spawn_blocking(move || {
            while let Ok(update) = source.recv() {
                if forward.blocking_send(update).is_err() {
                    break;
                }
            }
        });
        let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
            control,
            receiver,
            updates,
            root.path().into(),
            owner,
            server,
        ));
        sender
            .try_send(UiAction::SelectThread {
                thread_id: "thread".into(),
                generation: 7,
                view_revision: 0,
                known_view: None,
            })
            .unwrap();

        async fn await_refresh(
            incoming: &mut mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
            operation: Option<&str>,
        ) -> (u64, Vec<shellboy_tui::queue_model::SubmittedMessage>) {
            while let Some(update) = incoming.recv().await {
                if let UiUpdate::CurrentView {
                    generation: 7,
                    history,
                    ..
                } = update
                {
                    let UiUpdate::History {
                        pending,
                        selection_revision,
                        ..
                    } = *history
                    else {
                        panic!("expected selected History");
                    };
                    if operation.is_none_or(|id| {
                        pending.submitted.iter().any(|item| item.operation_id == id)
                    }) {
                        return (selection_revision, pending.submitted);
                    }
                }
            }
            panic!("bridge exited before projecting {operation:?}");
        }
        let (selection_revision, initial) = await_refresh(&mut incoming, None).await;
        assert!(initial.is_empty());
        let send = |draft: &str, revision, selection_revision| {
            sender
                .try_send(UiAction::Send {
                    generation: 7,
                    selection_revision,
                    snapshot: None,
                    draft_id: draft.into(),
                    revision,
                    thread_id: Some("thread".into()),
                    cwd: root.path().into(),
                    text: draft.into(),
                    attachments: vec![],
                    connection: None,
                    model: None,
                    effort: None,
                })
                .unwrap();
        };
        *gate.lock().unwrap() = Some(Vec::new());
        send("first-draft", 1, selection_revision);
        let mut replies = Vec::new();
        let mut second_request = None;
        let mut parked_model = None;
        for (draft, revision) in [("first-draft", 1), ("second-draft", 2)] {
            let mut invocation = match second_request.take() {
                Some(second) => second,
                None => submits.recv().await.unwrap(),
            };
            let operation = invocation.request.operation_id.clone();
            let (capture, response) = oneshot::channel();
            let client_reply = std::mem::replace(&mut invocation.reply, capture);
            let Command::DraftSubmit(args) = &invocation.request.command else {
                unreachable!()
            };
            let expected = args.expected_thread_revision;
            assert!(real.send(invocation).await.is_ok());
            let saved = response.await.unwrap();
            assert!(
                saved.ok,
                "{draft} with fence {expected:?}: {:?}",
                saved.error
            );
            let message = saved.result.as_ref().unwrap()["message_id"]
                .as_str()
                .unwrap()
                .to_owned();
            // Delay only the client acknowledgement. The real mutation and Changed
            // event drive refresh; a post-send projection cannot satisfy this test.
            replies.push((client_reply, saved));
            if revision == 1 {
                // The real model attempt has entered transport; it cannot mutate the
                // selected path again until the fixture releases its connection.
                parked_model = Some(model.accept().await.unwrap().0);
                // The first write advances the owner fence. Read it publicly while the
                // selected History reply is held, then make the second send outstanding.
                let fresh = crate::ipc::call(
                    &data_dir,
                    Command::DraftGet(DraftGetArgs {
                        thread_id: Some("thread".into()),
                        operation_id: None,
                    }),
                    None,
                    None,
                )
                .await
                .unwrap();
                assert!(fresh.ok, "{:?}", fresh.error);
                let fresh: DraftState = serde_json::from_value(fresh.result.unwrap()).unwrap();
                assert_ne!(fresh.selection_revision, selection_revision);
                send("second-draft", 2, fresh.selection_revision);
                let second = submits.recv().await.unwrap();
                let held = gate.lock().unwrap().take().unwrap();
                for refresh in held {
                    assert!(real.send(refresh).await.is_ok());
                }
                // Keep the second request behind the same owner boundary until that
                // first real UI update proves which record retired.
                second_request = Some(second);
            }
            let (_, submitted) = await_refresh(&mut incoming, Some(&operation)).await;
            assert_eq!(
                submitted,
                vec![shellboy_tui::queue_model::SubmittedMessage {
                    operation_id: operation,
                    source_draft_id: draft.into(),
                    revision,
                    message_id: message,
                }]
            );
        }
        for (reply, saved) in replies {
            assert!(reply.send(saved).is_ok());
        }
        drop(parked_model);
        sender.try_send(UiAction::Quit).unwrap();
        drop(incoming);
        bridge.await.unwrap().unwrap();
        forwarder.await.unwrap();
        drop(real);
        relay.await.unwrap();
        dispatcher.await.unwrap();
    })
    .await
    .unwrap();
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
        let refused = super::management_request(
            crate::tui_host::SelectedOwner::new(
                &root.path().join("without-listener"),
                &control.store.instance_id,
            ),
            command.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(refused["error"].is_object(), "{refused}");
        assert!(refused.get("request_operation_id").is_none());
        let applied = super::management_request(
            crate::tui_host::SelectedOwner::new(&selected.loaded.data_dir, &selected.instance_id),
            command,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(applied[result_key].is_string(), "{applied}");
        let receipt = applied["request_operation_id"].as_str().unwrap();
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
        let added = super::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            add,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(added[key].is_string(), "{added}");
        let seen = super::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            list.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(seen["thread_id"], "thread");
        assert_eq!(seen["items"].as_array().unwrap().len(), 1);
        assert_eq!(seen["items"][0][key], added[key]);
        assert!(seen.get("request_operation_id").is_none());
        for (directory, code) in [
            (other.loaded.data_dir.clone(), ErrorCode::ProtocolMismatch),
            (
                root.path().join("without-listener"),
                ErrorCode::AppNotRunning,
            ),
        ] {
            let result = super::management_request(
                crate::tui_host::SelectedOwner::new(&directory, &control.store.instance_id),
                list.clone(),
                CancellationToken::new(),
            )
            .await;
            assert_eq!(super::management_outcome(&result).unwrap_err().code, code);
        }
        let stop = CancellationToken::new();
        stop.cancel();
        let result = super::management_request(
            crate::tui_host::SelectedOwner::new(dir, &control.store.instance_id),
            list,
            stop,
        )
        .await;
        assert_eq!(
            super::management_outcome(&result).unwrap_err().code,
            ErrorCode::InvalidState
        );
    }
    other_server.shutdown().await.unwrap();
    other_control.shutdown().await.unwrap();
    other.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

fn drain(updates: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>) {
    while updates.try_recv().is_ok() {}
}

// These tests assert eventual cleanup, not the UI's shutdown grace. Await the
// task directly while draining its bounded update channel, instead of keeping
// a test runtime busy with yield_now polling during filesystem/IPC shutdown.
pub(super) async fn finish_bridge(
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_stops_its_thread_while_all_ordinary_command_slots_are_waiting() {
    use crate::protocol::{Command, WaitArgs, WaitCondition};
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(128);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(2));
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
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
    crate::test_watchdog::watchdog(
        "cancel stops its thread while all ordinary command slots are waiting",
        async {
            loop {
                drain(&incoming);
                let count: i64 = control
                    .store
                    .database
                    .call(|db| {
                        Ok(db.query_row(
                            "SELECT COUNT(*) FROM app_meta WHERE key LIKE 'wait.pending.%'",
                            [],
                            |row| row.get(0),
                        )?)
                    })
                    .await
                    .unwrap();
                if count == 2 && slots.available_permits() == 0 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        },
    )
    .await
    .unwrap();
    sender
        .try_send(UiAction::Cancel {
            thread_id: "thread".into(),
        })
        .unwrap();
    crate::test_watchdog::watchdog(
        "cancel stops its thread while all ordinary command slots are waiting",
        async {
            loop {
                drain(&incoming);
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
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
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
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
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
        crate::test_watchdog::watchdog("progress", async{
            loop {
                while let Ok(update)=incoming.try_recv(){if matches!(update,UiUpdate::ShutdownProgress{force_available,..} if force_available==wanted){return;}}
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }).await.unwrap();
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
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
        slots.clone(),
    ));
    let native = super::selected_owner(&control);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slash_queue_rejection_and_domain_error_recover_input_but_success_releases_it() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let mut saturation = Some(slots.clone().acquire_owned().await.unwrap());
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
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
                loop {
                    while let Ok(update) = incoming.try_recv() {
                        if let UiUpdate::CommandOutcome { submission, result } = update {
                            assert_eq!(result.is_ok(), successful, "{command}: {result:?}");
                            return UiUpdate::CommandOutcome { submission, result };
                        }
                    }
                    tokio::task::yield_now().await;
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
                while slots.available_permits() == 0 {
                    drain(&incoming);
                    tokio::task::yield_now().await;
                }
            },
        )
        .await
        .unwrap();
    }
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_preparation_failure_keeps_newer_input_and_the_original_snapshot() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_protocol::draft::UiAttachment;
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(crate::attachments::clipboard::ClipboardAdapter::new().unwrap()),
        std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
    ));
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    ui.select_thread("thread".into());
    ui.insert("original", false);
    let attachment_position = ui.view().draft.text.len();
    ui.insert(shellboy_tui::draft_editor::MARKER, false);
    ui.view_mut().draft.attachments.push(UiAttachment {
        id: "invalid-kind".into(),
        path: root.path().join("not-opened"),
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
        loop {
            while let Ok(update) = incoming.try_recv() {
                let failed = matches!(&update, UiUpdate::Receipt { revision: r, status: ReceiptStatus::Failed, .. } if *r == revision);
                ui.apply(update);
                if failed { return; }
            }
            tokio::task::yield_now().await;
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

#[tokio::test]
async fn recovery_projection_uses_saved_failure_and_freezes_time_without_guessing_the_stage() {
    let (_root, owner, control, server) = fixture().await;
    let native = super::selected_owner(&control);
    let read = || async {
        let details = native.thread_header("thread").await.unwrap();
        crate::frontend::activity::prepare(details.activity)
    };
    control.store.database.call(|db| {
        let reason = serde_json::json!({"code":"io_failed","message":"provider: fixture failure"});
        let model = serde_json::json!({"error":{"kind":"provider","message":"fixture failure","status":500}});
        db.execute("UPDATE turn SET created_at='2026-10-25T00:00:00Z',recovery_reason_json=?1 WHERE id='target-run'",[reason.to_string()])?;
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,error_json,started_at,ended_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'a','target-run',0,0,'fixture','fixture-model',0,'incomplete','{}',?1,'2026-10-25T00:00:00Z','2026-10-25T00:00:02Z')",[model.to_string()])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES('pending','message','now','{}',2),('result','tool_result','now','{}',2)",[])?;
        db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at) VALUES('pending','op','{}','thread','pending','target-run','target-run','held','now')",[])?;
        db.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','target-run','completed','now')",[])?;
        db.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES('g','c',0,'shell','{}','completed')",[])?;
        db.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','c','result','completed')",[])?;
        Ok(())
    }).await.unwrap();
    let projection = read().await;
    assert_eq!(
        projection.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Recovery
    );
    assert!(!projection.snapshot.turn_in_progress);
    let recovery = projection.snapshot.recovery.unwrap();
    assert_eq!(recovery.stage, "モデル要求");
    assert_eq!(recovery.message, "fixture failure");
    assert_eq!(recovery.pending_messages, 1);
    assert_eq!(recovery.saved_tool_results, 1);
    control.store.database.call(|db| {
        db.execute("UPDATE model_attempt SET error_json=json_set(error_json,'$.error.provider_code','context_length_exceeded') WHERE id='a'",[])?;
        Ok(())
    }).await.unwrap();
    let context_projection = read().await;
    assert_eq!(
        context_projection.snapshot.recovery.unwrap().stage,
        "モデル要求（入力容量超過）"
    );
    // An automatic reduction may fail after a model attempt was marked failed.
    // Matching error text alone is not proof that recovery was caused by it.
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE model_attempt SET state='failed' WHERE id='a'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let ambiguous = read().await;
    assert!(
        ambiguous
            .snapshot
            .recovery
            .unwrap()
            .stage
            .contains("記録なし")
    );
    // The saved attempt belongs to a previous generation; it cannot explain
    // failure timing or stage in the new generation.
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE model_attempt SET state='incomplete' WHERE id='a'",
                [],
            )?;
            db.execute("UPDATE turn SET generation=1 WHERE id='target-run'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let projection = read().await;
    assert!(!projection.snapshot.turn_in_progress);
    assert!(
        projection
            .snapshot
            .recovery
            .as_ref()
            .unwrap()
            .stage
            .contains("記録なし")
    );
    control.store.database.call(|db| {
        db.execute("UPDATE run SET state='stopped',stop_reason='explicit_stop' WHERE id='target-run'",[])?;
        db.execute("UPDATE turn SET state='stopped',ended_at='2026-10-25T00:00:03Z' WHERE id='target-run'",[])?;
        Ok(())
    }).await.unwrap();
    let projection = read().await;
    assert_eq!(
        projection.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Stopped
    );
    assert!(
        projection
            .snapshot
            .recovery
            .as_ref()
            .is_some_and(|r| r.resolved),
        "#85: explicit saved stop resolves the active recovery footer, not its historical evidence"
    );
    let stop = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row(
                "SELECT stop_reason FROM run WHERE id='target-run'",
                [],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(stop, "explicit_stop");
    // Startup saves a generic interruption reason for every interrupted Turn;
    // it is not proof of a previous recovery_wait state.
    control.store.database.call(|db| {
        db.execute("UPDATE turn SET recovery_reason_json=?1 WHERE id='target-run'",[serde_json::json!({"reason":"previous_instance_interrupted","result_uncertain":true}).to_string()])?;
        Ok(())
    }).await.unwrap();
    let interrupted = read().await;
    assert_eq!(
        interrupted.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Stopped
    );
    assert!(interrupted.snapshot.recovery.is_none());
    // A real recovery_wait still has a recovery entry when a legacy/unknown
    // reason cannot establish a more specific stage or cause.
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE run SET state='live',stop_reason=NULL WHERE id='target-run'",
                [],
            )?;
            db.execute(
                "UPDATE turn SET state='recovery_wait' WHERE id='target-run'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let unknown = read().await;
    assert!(
        unknown
            .snapshot
            .recovery
            .unwrap()
            .stage
            .contains("記録なし")
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

async fn seed_pinned_tool_history(control: &std::sync::Arc<crate::control::Control>) {
    control.store.database.call(|db|{
        let tx=db.transaction()?;
        tx.execute_batch("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'a','target-run',0,0,'fixture','fixture-model',0,'completed','{}','2026-11-24T00:00:00Z'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','target-run','completed','2026-11-24T00:00:00Z'); INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','call',0,'shell','{\"command\":\"tail -f /dev/null\"}','completed','execution'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('execution','target-run','target-run','shell-operation','running','/','{}','UTF-8','UTF-8','closed','2026-11-24T00:00:00Z');")?;
        crate::history::append_node(&tx,"thread","call-node",Some("target-run"),"assistant_response",&serde_json::json!({"group_id":"g","output":[{"type":"function_call","name":"shell","call_id":"call","arguments":"{\"command\":\"tail -f /dev/null\"}"}]}),"2026-11-24T00:00:00Z")?;
        for i in 0..60 {crate::history::append_node(&tx,"thread",&format!("speech-{i}"),Some("target-run"),"assistant_response",&serde_json::json!({"text":format!("saved answer {i}")}),"2026-11-24T00:00:00Z")?;}
        tx.commit()?;Ok(())
    }).await.unwrap();
}

fn request_pinned_history_navigation(
    ui: &mut shellboy_tui::ui::UiState<crate::tui_terminal::Native>,
) -> Vec<UiAction<ClientOperation>> {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let first = ui
        .view()
        .nodes()
        .first()
        .expect("initial history body completed");
    let anchor = ViewAnchor {
        node_id: Some(first.node_id.clone()),
        char_offset: first.base_char_offset,
    };
    assert!(ui.view().first_ordinal > 0);
    ui.view_mut().navigation.select_reading();
    ui.view_mut().navigation.anchor = anchor;
    // Use the actual navigation owner: it registers scroll.request/view_revision
    // before dispatch. A handcrafted LoadHistoryWindow lacks that read fence.
    let actions = ui.event(Event::Key(KeyEvent::new(
        KeyCode::PageUp,
        KeyModifiers::NONE,
    )));
    assert_eq!(
        actions
            .iter()
            .filter(|a| matches!(a, UiAction::LoadHistoryWindow { .. }))
            .count(),
        1
    );
    actions
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_refreshes_a_pinned_tool_outside_the_latest_fifty_nodes_without_reloading_its_body()
{
    use crate::protocol::Command;
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    seed_pinned_tool_history(&control).await;
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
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
    let mut initial_history_reads = 0;
    crate::test_watchdog::watchdog(
        "changed refreshes a pinned tool outside the latest fifty nodes without reloading its body",
        async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    initial_history_reads += usize::from(
                        matches!(&update,UiUpdate::History{thread_id,..} if thread_id=="thread"),
                    );
                    ui.apply(update);
                    for action in ui.take_deferred_actions() {
                        sender.try_send(action).unwrap();
                    }
                }
                if initial_history_reads > 0
                    && ui.view().total_nodes == 61
                    && !ui.view().navigation.is_loading()
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        },
    )
    .await
    .unwrap();
    for action in request_pinned_history_navigation(&mut ui) {
        sender.try_send(action).unwrap();
    }
    let mut required_window_reads = 0;
    crate::test_watchdog::watchdog("changed refreshes a pinned tool outside the latest fifty nodes without reloading its body", async {
        loop {
            while let Ok(update) = incoming.try_recv() {
                required_window_reads+=usize::from(matches!(&update,UiUpdate::HistoryWindow{nodes,..} if nodes.iter().any(|n|n.node_id=="call-node")));
                ui.apply(update);
                for action in ui.take_deferred_actions() {
                    sender.try_send(action).unwrap();
                }
            }
            if ui
                .view()
                .nodes()
                .iter()
                .any(|node| node.node_id == "call-node")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        required_window_reads > 0,
        "the requested source window must complete, not just a metadata notification"
    );
    // Pin only after the required history read has actually supplied the node.
    ui.view_mut().navigation.anchor = ViewAnchor {
        node_id: Some("call-node".into()),
        char_offset: 0,
    };
    let original = ui
        .view()
        .nodes()
        .iter()
        .find(|node| node.node_id == "call-node")
        .unwrap()
        .clone();
    assert_eq!(
        original.presentation.blocks[0]
            .tool
            .as_ref()
            .unwrap()
            .current_state
            .as_deref(),
        Some("running_current")
    );
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE shell_execution SET state='exited',exit_code=0 WHERE id='execution'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // A real RunStop completion emits canonical Changed. No history reload
    // is requested after it; the already-exited shell remains terminal.
    let response = control
        .request(crate::protocol::Request::new(
            control.store.operation_epoch.mint(),
            Command::RunStop(crate::protocol::RunStopTarget::exact("target-run".into())),
        ))
        .await;
    assert!(response.ok, "{response:?}");
    crate::test_watchdog::watchdog(
        "changed refreshes a pinned tool outside the latest fifty nodes without reloading its body",
        async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    ui.apply(update);
                    for action in ui.take_deferred_actions() {
                        sender.try_send(action).unwrap();
                    }
                }
                if ui
                    .view()
                    .nodes()
                    .iter()
                    .find(|node| node.node_id == "call-node")
                    .unwrap()
                    .presentation
                    .blocks[0]
                    .tool
                    .as_ref()
                    .unwrap()
                    .current_state
                    .as_deref()
                    == Some("exited")
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        },
    )
    .await
    .unwrap();
    let refreshed = ui
        .view()
        .nodes()
        .iter()
        .find(|node| node.node_id == "call-node")
        .unwrap();
    assert_eq!(refreshed.text, original.text);
    assert_eq!(refreshed.base_char_offset, original.base_char_offset);
    assert_eq!(
        ui.view().navigation.anchor.node_id.as_deref(),
        Some("call-node")
    );
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

mod management_scope;

mod thread_settings;

mod answer_details;

struct UnusedClipboard;
impl super::ClipboardBackend for UnusedClipboard {
    fn capture(
        &self,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> super::ClipboardFuture<'_, super::ClipboardPixels> {
        panic!("management fixtures must not access the host clipboard")
    }
    fn copy(
        &self,
        _: String,
        _: super::CopyBackend,
        _: usize,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> super::ClipboardFuture<'_, super::CopyOutcome> {
        panic!("management fixtures must not access the host clipboard")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_mutation_report_retains_authoritative_outcome_on_its_ui_owner() {
    use crate::protocol::*;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_tui::ui::UiState;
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
        let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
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
            while slots.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        release_tx.send(()).unwrap();
        gate.await.unwrap();
        let mut notices = Vec::new();
        let mut reports = Vec::new();
        crate::test_watchdog::watchdog("context", async {
            loop {
                while let Ok(update) = incoming.try_recv() {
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
                tokio::task::yield_now().await;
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

#[derive(Default)]
struct ScopeClipboard {
    calls: std::sync::Mutex<Vec<(String, usize)>>,
}
impl super::ClipboardBackend for ScopeClipboard {
    fn capture(
        &self,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> super::ClipboardFuture<'_, super::ClipboardPixels> {
        panic!("copy scope fixture must not capture the host clipboard")
    }
    fn copy(
        &self,
        text: String,
        _: super::CopyBackend,
        budget: usize,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> super::ClipboardFuture<'_, super::CopyOutcome> {
        let mut calls = self.calls.lock().unwrap();
        let outcome = calls.len() % 3;
        calls.push((text, budget));
        Box::pin(async move {
            match outcome {
                0 => Ok(super::CopyOutcome::OsCopied),
                1 => Ok(super::CopyOutcome::TerminalRequest(
                    b"fixture OSC52 request".to_vec(),
                )),
                _ => Err(crate::protocol::ApiError::new(
                    crate::protocol::ErrorCode::IoFailed,
                    "fixture copy failure",
                )),
            }
        })
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copy_worker_preserves_raw_scope_budget_and_distinguishes_os_completion_from_terminal_request()
 {
    use shellboy_tui::ui_diagnostics::CopyScope;
    let (root, owner, control, server) = fixture_with_language("ja").await;
    let clipboard = std::sync::Arc::new(ScopeClipboard::default());
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
        control,
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        clipboard.clone(),
        std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
    ));
    let raw = "raw\u{1b}[31m 日本語\n";
    for (scope, scope_label) in [
        (
            CopyScope::OriginalPage { has_more: true },
            "原文の現在ページ（続きあり）",
        ),
        (
            CopyScope::OriginalPage { has_more: false },
            "原文の現在ページ（このページのみ）",
        ),
        (
            CopyScope::ManagementPage { has_more: true },
            "管理詳細の現在ページ（続きあり）",
        ),
        (
            CopyScope::ManagementPage { has_more: false },
            "管理詳細の現在ページ（このページのみ）",
        ),
        (CopyScope::Value, "項目の完全な値"),
        (CopyScope::Body, "本文全体"),
        (CopyScope::CodeBlock { index: 0 }, "コードの塊 1"),
    ] {
        for outcome in 0..3 {
            sender
                .try_send(UiAction::CopyText {
                    text: raw.into(),
                    scope,
                })
                .unwrap();
            let (mut terminal, mut result) = (Vec::new(), None);
            crate::test_watchdog::watchdog("copy worker preserves raw scope budget and distinguishes os completion from terminal request", async {
                while result.is_none() {
                    while let Ok(update) = incoming.try_recv() {
                        match update {
                            UiUpdate::TerminalRequest { bytes } => terminal.push(bytes),
                            UiUpdate::Status { text, .. } => result = Some(text),
                            _ => {}
                        }
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            let text = result.unwrap();
            match outcome {
                0 => {
                    assert_eq!(
                        text,
                        format!(
                            "{}をコピーしました（{}文字）",
                            scope_label,
                            raw.chars().count()
                        )
                    );
                    assert!(terminal.is_empty());
                }
                1 => {
                    assert_eq!(
                        text,
                        format!(
                            "OSC52: {}のコピー要求を端末へ送りました（{}文字・完了未確認）",
                            scope_label,
                            raw.chars().count()
                        )
                    );
                    assert_eq!(terminal, [b"fixture OSC52 request".to_vec()]);
                    assert!(!text.contains("コピーしました"));
                }
                _ => {
                    assert!(text.contains("fixture copy failure"));
                    assert!(terminal.is_empty());
                    assert!(!text.contains("コピーしました"));
                }
            }
        }
    }
    {
        let calls = clipboard.calls.lock().unwrap();
        assert_eq!(calls.len(), 21);
        assert!(
            calls
                .iter()
                .all(|(text, budget)| text == raw && *budget == 65536)
        );
    }
    sender.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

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
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_before_initial_draft_restore_cannot_mask_an_existing_saved_draft() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    let (root, owner, control, server) = fixture().await;
    <crate::tui_terminal::Native as shellboy_tui::host::Host>::save_draft(
        super::selected_owner(&control),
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
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f8_usage_shows_the_wire_result_once_and_a_resubmission_reads_again() {
    use crate::protocol::{Command, UsageGetArgs};
    let (root, owner, control, server) = fixture().await;
    owner.db.call(|db|{
        db.execute("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,usage_json,started_at,ended_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'usage-ui','target-run',0,0,'fixture','fixture-model',0,'completed','{}','{\"input_tokens\":10}','2026-10-30T00:00:00Z','2026-10-30T00:00:00.010Z')",[])?;Ok(())
    }).await.unwrap();
    let (send, receive) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(32);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_attached_fixture(
        control.clone(),
        receive,
        updates,
        root.path().into(),
        owner,
        server,
    ));
    let context = ManagementContext {
        epoch: 1,
        owner_draft: "usage-ui".into(),
        owner_thread: Some("thread".into()),
    };
    let request = UiAction::ManagementIntent {
        context: context.clone(),
        action: Box::new(UiAction::Command(Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }))),
    };
    let expected: serde_json::Value = control
        .request(crate::protocol::Request::new(
            "usage-wire",
            Command::UsageGet(UsageGetArgs {
                thread_id: Some("thread".into()),
                ..Default::default()
            }),
        ))
        .await
        .result
        .unwrap();
    let known = "/model_attempts/completed/input_tokens/known_sum";
    assert_eq!(expected.pointer(known), Some(&serde_json::json!(10)));
    async fn shown(
        incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
    ) -> Vec<shellboy_tui::presentation::PresentationField> {
        crate::test_watchdog::watchdog("usage result", async {
            loop {
                while let Ok(update) = incoming.try_recv() {
                    if let UiUpdate::ScopedManagement { context, update } = update
                        && let UiUpdate::StructuredManagement { fields, .. } = *update
                    {
                        assert_eq!(context.epoch, 1);
                        return fields;
                    }
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap()
    }
    let value = |fields: &[shellboy_tui::presentation::PresentationField]| {
        fields
            .iter()
            .find(|field| field.key == known)
            .map(|field| field.value.clone())
    };
    send.try_send(request.clone()).unwrap();
    assert_eq!(value(&shown(&incoming).await).as_deref(), Some("10"));
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE model_attempt SET usage_json='{\"input_tokens\":20}' WHERE id='usage-ui'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    send.try_send(request).unwrap();
    assert_eq!(value(&shown(&incoming).await).as_deref(), Some("20"));
    send.try_send(UiAction::Quit).unwrap();
    finish_bridge(bridge, &incoming).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_usage_trigger_and_scope_follow_existing_owner_request_workers_without_content() {
    use crate::protocol::{Command, RunTarget, TurnTarget, UsageGetArgs};
    let (_root, owner, control, server) = fixture().await;
    let logfile = owner.loaded.data_dir.join("logs").join("shellboy.log");
    owner
        .db
        .call(|db| {
            db.execute(
                "UPDATE thread SET title='PRIVATE_CONTENT_SENTINEL_NEVER_LOG'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let commands = [
        Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            include_children: true,
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            run_id: Some("target-run".into()),
            ..Default::default()
        }),
        Command::UsageGet(UsageGetArgs {
            turn_id: Some("target-run".into()),
            ..Default::default()
        }),
        Command::ThreadGet(crate::protocol::ThreadGetArgs {
            thread_id: Some("thread".into()),
            display: false,
        }),
        Command::RunGet(RunTarget {
            run_id: "target-run".into(),
        }),
        Command::TurnGet(TurnTarget {
            turn_id: "target-run".into(),
        }),
    ];
    for command in commands {
        let response = crate::usage_totals::with_test_elapsed(
            std::time::Duration::from_millis(100),
            control.request(crate::protocol::Request::new(
                control.store.operation_epoch.mint(),
                command,
            )),
        )
        .await;
        assert!(response.ok, "{response:?}");
    }
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let text = std::fs::read_to_string(logfile).unwrap();
    assert!(!text.contains("PRIVATE_CONTENT_SENTINEL_NEVER_LOG"));
    let entries = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|row| row["event"] == "usage_totals_slow")
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 6, "ThreadGet does not aggregate exact usage");
    assert_eq!(
        entries
            .iter()
            .filter(|row| row["usage_slow"]["trigger"] == "cli")
            .count(),
        6
    );
    for scope in ["turn", "run", "thread", "thread_children"] {
        assert!(
            entries
                .iter()
                .any(|row| row["usage_slow"]["scope"] == scope)
        );
    }
    assert!(
        entries
            .iter()
            .all(|row| row["usage_slow"].as_object().unwrap().len() == 3
                && row["usage_slow"]["elapsed_ms"] == 100)
    );
}

#[tokio::test]
async fn native_display_header_keeps_typed_title_omission_and_default_contract() {
    use crate::protocol::{Command, ThreadGetArgs};
    use shellboy_protocol::thread_reply::ThreadDetails;
    let (_root, owner, control, server) = fixture().await;
    owner.db.call(|db| {
        db.execute("UPDATE thread SET title='' WHERE id='thread'", [])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES('oversize-title','user','now',?1)",
            [serde_json::json!({"role":"user","content":"exact title", "padding":"x".repeat(128*1024)}).to_string()])?;
        db.execute("INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES('thread',0,'oversize-title')", [])?;
        Ok(())
    }).await.unwrap();
    let path = &owner.loaded.data_dir;
    let bounded = super::selected_owner(&control)
        .thread_header("thread")
        .await
        .unwrap();
    assert_eq!(
        shellboy_tui::display_header::project(
            bounded.clone(),
            shellboy_protocol::startup::UiLanguage::En
        )
        .title,
        "Untitled (original text is outside the captured range)"
    );
    assert_eq!(
        bounded.display_coverage.unwrap().title,
        Some(shellboy_protocol::thread_reply::ThreadTitleFallback::Limited)
    );
    let mismatch = crate::tui_host::SelectedOwner::new(path, "different-instance")
        .thread_header("thread")
        .await;
    assert!(
        matches!(mismatch, Err(error) if error.code == crate::protocol::ErrorCode::ProtocolMismatch)
    );
    let ordinary: ThreadDetails = super::selected_owner(&control)
        .call(Command::ThreadGet(ThreadGetArgs {
            thread_id: Some("thread".into()),
            display: false,
        }))
        .await
        .unwrap();
    assert_eq!(ordinary.title, "exact title");
    assert!(ordinary.display_coverage.is_none());
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_thread_selection_and_explicit_usage_return_their_scoped_results() {
    use crate::protocol::{Command, UsageGetArgs};
    let (root, owner, control, server) = fixture().await;
    let (updates, incoming) = std::sync::mpsc::sync_channel(64);
    for target in ["thread", "independent"] {
        crate::usage_totals::with_test_elapsed(
            std::time::Duration::from_millis(100),
            super::select_thread(
                super::selected_owner(&control),
                control.store.config.ui.language,
                &updates,
                target,
                1,
                0,
                None,
                80,
                Vec::new(),
            ),
        )
        .await
        .unwrap();
        let mut found = false;
        while let Ok(update) = incoming.try_recv() {
            if let UiUpdate::Thread { details, .. } = update {
                assert!(!details.agents_path.is_empty());
                found = true;
            }
        }
        assert!(found);
    }
    let usage = super::management_request(
        super::selected_owner(&control),
        Command::UsageGet(UsageGetArgs {
            thread_id: Some("thread".into()),
            ..Default::default()
        }),
        tokio_util::sync::CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(usage.get("error").is_none(), "{usage}");
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    drop(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canonical_code_choices_read_past_a_page_but_never_copy_a_prefix_or_changed_source() {
    use crate::protocol::ErrorCode;
    let (_root, owner, control, server) = fixture().await;
    let code = "日本語 e\u{301}🙂\n";
    let long = format!("{}\n\n```text\n{code}```\n", "prose ".repeat(12000));
    let large_block = format!("```text\n{}\n```", "x".repeat(70000));
    owner.db.call(move |db| {
        let tx = db.transaction()?;
        for (id, text) in [("copy-long", long), ("copy-large-block", large_block),
            ("copy-too-large", "x".repeat(1024 * 1024 + 1))] {
            crate::history::append_node(&tx, "thread", id, Some("target-run"), "assistant_response",
                &serde_json::json!({"role":"assistant","content":[{"type":"output_text","text":text}]}), "now")?;
        }
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let offer = crate::tui_copying::choices(
        control.store.config.ui.language,
        &super::selected_owner(&control),
        "copy-long".into(),
    )
    .await
    .unwrap();
    assert_eq!(offer.blocks.len(), 1);
    assert_eq!(offer.blocks[0].chars, code.chars().count());
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-long".into(),
            Some(0),
            Some(offer.source_hash.clone())
        )
        .await
        .unwrap(),
        code
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-long".into(),
            None,
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-long".into(),
            Some(8),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-long".into(),
            Some(128),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-large-block".into(),
            Some(0),
            None
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    assert_eq!(
        crate::tui_copying::choices(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-too-large".into()
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::InputLimit
    );
    owner
        .db
        .call(|db| {
            let payload = serde_json::json!({"role":"assistant","content":"```text\nchanged\n```"}).to_string();
            db.execute(
                "UPDATE node SET payload_json=?1,payload_bytes=?2,body_hash=?3,payload_revision=payload_revision+1 WHERE id='copy-long'",
                rusqlite::params![payload, payload.len() as i64, crate::digest::sha256_hex(payload.as_bytes())],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        crate::tui_copying::text(
            control.store.config.ui.language,
            &super::selected_owner(&control),
            "copy-long".into(),
            Some(0),
            Some(offer.source_hash)
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::TargetUnavailable
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pinned_history_navigation_keeps_a_required_window_after_a_newer_read() {
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    seed_pinned_tool_history(&control).await;
    let mut legacy =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let mut navigated =
        UiState::<crate::tui_terminal::Native>::new(&control.store.config, root.path().into());
    let _ = legacy.select_thread("thread".into());
    let _ = navigated.select_thread("thread".into());
    let generation = legacy.view().generation;
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let reader = super::HistoryReader::new(
        super::selected_owner(&control),
        control.store.config.ui.language,
        &updates,
        80,
    );
    reader
        .page(&super::Reply::new("thread", generation), None, None)
        .await
        .unwrap();
    let initial = incoming
        .try_iter()
        .find(|u| matches!(u, UiUpdate::History { .. }))
        .unwrap();
    legacy.apply(initial.clone());
    navigated.apply(initial);
    assert_eq!(legacy.view().total_nodes, 61);
    assert_eq!(legacy.view().first_ordinal, 11);
    assert!(
        !legacy
            .view()
            .nodes()
            .iter()
            .any(|n| n.node_id == "call-node")
    );
    legacy.view_mut().navigation.select_reading();
    legacy.view_mut().navigation.anchor = ViewAnchor {
        node_id: Some("call-node".into()),
        char_offset: 0,
    };
    reader
        .window(
            &super::WindowReply::new("thread", generation, legacy.view().navigation.view_revision),
            super::history_reader::WindowRequest::new(
                0,
                0,
                false,
                legacy.view().selection_revision,
            ),
        )
        .await
        .unwrap();
    let unsolicited = incoming
        .try_iter()
        .find(|u| matches!(u, UiUpdate::HistoryWindow { .. }))
        .unwrap();
    let actions = request_pinned_history_navigation(&mut navigated);
    let UiAction::LoadHistoryWindow {
        view_revision,
        ordinal,
        char_offset,
        from_end,
        selection_revision,
        ..
    } = actions
        .into_iter()
        .find(|a| matches!(a, UiAction::LoadHistoryWindow { .. }))
        .unwrap()
    else {
        unreachable!()
    };
    reader
        .window(
            &super::WindowReply::new("thread", generation, view_revision),
            super::history_reader::WindowRequest::new(
                ordinal,
                char_offset,
                from_end,
                selection_revision,
            ),
        )
        .await
        .unwrap();
    let required = incoming
        .try_iter()
        .find(|u| matches!(u, UiUpdate::HistoryWindow { .. }))
        .unwrap();
    assert!(
        matches!(&required,UiUpdate::HistoryWindow{nodes,..} if nodes.iter().any(|n|n.node_id=="call-node"))
    );
    // Force the lost-reply order without sleeps, notifications, or timeout variance.
    reader
        .page(&super::Reply::new("thread", generation), None, None)
        .await
        .unwrap();
    let newer = incoming
        .try_iter()
        .find(|u| matches!(u, UiUpdate::History { .. }))
        .unwrap();
    let newer_sequence = match &newer {
        UiUpdate::History { read_revision, .. } => *read_revision,
        _ => unreachable!(),
    };
    assert!(
        matches!(&required,UiUpdate::HistoryWindow{read_revision,..} if *read_revision<newer_sequence)
    );
    legacy.apply(newer.clone());
    navigated.apply(newer);
    legacy.apply(unsolicited);
    navigated.apply(required);
    assert!(
        !legacy
            .view()
            .nodes()
            .iter()
            .any(|n| n.node_id == "call-node"),
        "unregistered stale reply is correctly rejected"
    );
    assert!(
        navigated
            .view()
            .nodes()
            .iter()
            .any(|n| n.node_id == "call-node"),
        "registered navigation remains required despite newer queue facts"
    );
    assert_eq!(
        navigated.view().delivery_read_revision,
        newer_sequence,
        "queue facts cannot regress"
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn external_refresh_failure_keeps_exact_accepted_result_and_reports_failure() {
    use shellboy_tui::inspection_external::{self, CompletionOutcome};
    use shellboy_tui::observation_notice::ObservationKind;
    let kind = ObservationKind::StandaloneClient;
    let first = inspection_external::request_identity("thread:a", &"same request", 1).unwrap();
    let mut slot = None;
    let (reply, report) = super::prepare_external::<super::Native>(
        shellboy_protocol::startup::UiLanguage::Ja,
        Ok(serde_json::json!({"ok":true,"fact":"original"})),
        65536,
        Some((first.clone(), kind, None)),
    )
    .await;
    assert!(
        report
            .unwrap()
            .fields
            .iter()
            .any(|field| field.value == "original")
    );
    let reply = reply.unwrap();
    let captured_at = reply.completed_at;
    assert_eq!(
        inspection_external::completed_observation(&mut slot, &first, reply, true, false),
        CompletionOutcome::Accepted
    );
    let second = inspection_external::request_identity("thread:a", &"same request", 2).unwrap();
    let previous = inspection_external::retained_result(&slot, &second, kind).unwrap();
    let (reply, report) = super::prepare_external::<super::Native>(
        shellboy_protocol::startup::UiLanguage::Ja,
        Ok(serde_json::json!({"ok":false,"error":"failed"})),
        65536,
        Some((second.clone(), kind, Some(previous))),
    )
    .await;
    assert!(
        report
            .unwrap()
            .fields
            .iter()
            .any(|field| field.value == "original")
    );
    assert_eq!(
        inspection_external::completed_observation(&mut slot, &second, reply.unwrap(), true, false),
        CompletionOutcome::FailedRetained
    );
    let notice = inspection_external::prepare_refresh_notice(
        slot.as_ref().unwrap(),
        &second,
        true,
        false,
        false,
    );
    assert_eq!(notice.captured_at, Some(captured_at));
    assert!(
        notice
            .text_in(shellboy_protocol::startup::UiLanguage::Ja)
            .contains("再取得に失敗")
    );
    let other = inspection_external::request_identity("thread:b", &"same request", 3).unwrap();
    assert!(inspection_external::retained_result(&slot, &other, kind).is_none());
}

mod db_stall;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_enter_with_new_instructions_resumes_the_same_turn() {
    use crate::protocol::{Command, OperationTarget};
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use shellboy_tui::ui::UiState;
    let (root, owner, control, server) = fixture().await;
    let mut ui =
        UiState::<crate::tui_terminal::Native>::new(&owner.loaded.config, root.path().into());
    ui.select_thread("thread".into());
    let activity = crate::frontend::activity::read(
        &owner.loaded.data_dir,
        &owner.instance_id,
        &owner.loaded.config.ui,
        "thread",
    )
    .await
    .unwrap();
    assert_eq!(
        activity.snapshot.phase,
        shellboy_protocol::activity::ActivityPhase::Recovery
    );
    ui.apply(UiUpdate::Activity {
        thread_id: "thread".into(),
        generation: ui.view().generation,
        epoch: 1,
        observed_at: activity.observed_at,
        snapshot: activity.snapshot,
    });
    ui.insert("new instructions", false);
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(4);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_runner::control_tests::run_injected_fixture(
        control.clone(),
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(UnusedClipboard),
        std::sync::Arc::new(tokio::sync::Semaphore::new(
            shellboy_tui::action_channel::COMMAND_CAPACITY,
        )),
    ));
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
            loop {
                while let Ok(update) = incoming.try_recv() {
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
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    let receipt = super::request(
        &control,
        Command::OperationGet(OperationTarget { operation_id }),
    )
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

#[tokio::test]
async fn refused_native_send_restores_the_exact_frozen_draft() {
    use crate::protocol::{
        Command, Deliver, DraftListArgs, DraftListKind, DraftListPage, DraftRecord,
        DraftSubmitArgs, ErrorCode, ThreadCreateArgs,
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
        &super::selected_owner(&control),
        Command::DraftSubmit(Box::new(DraftSubmitArgs {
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
    let native = super::selected_owner(&control);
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
        super::message_queue::restore_archive(&native, archive)
            .await
            .unwrap(),
        draft
    );
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

// Unit fixtures can still use the existing private client seam for clipboard,
// admission and delivery injection. The client has no owner shutdown hooks.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_injected_client(
    actions: shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
    updates: super::BufferedUpdates<ApiError, ContentFilterFacts>,
    cwd: std::path::PathBuf,
    owner: &crate::app::DataOwner,
    clipboard: std::sync::Arc<dyn super::ClipboardBackend>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
    startup: Option<super::receipt_delivery::Startup>,
) -> Result<(), crate::protocol::ApiError> {
    let loaded = &owner.loaded;
    let welcome = crate::ipc::probe_selected(&loaded.data_dir)
        .await?
        .expect("fixture owner listening");
    assert_eq!(welcome.instance_id, owner.instance_id);
    Box::pin(super::run_client::<super::Native>(
        crate::diagnostics::Diagnostics::disabled(),
        actions,
        updates,
        cwd.clone(),
        super::client_operations::ClientContext {
            config_path: loaded.config_path.clone(),
            data_dir: loaded.data_dir.clone(),
            cwd,
        },
        std::sync::Arc::new(loaded.config.clone()),
        welcome.instance_id,
        clipboard,
        slots,
        startup,
    ))
    .await
    .map_err(crate::tui_client::client_error)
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
    clipboard: std::sync::Arc<dyn super::ClipboardBackend>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
) -> Result<(), crate::protocol::ApiError> {
    let result = run_injected_client(
        actions.into(),
        super::BufferedUpdates::new(updates),
        cwd,
        &owner,
        clipboard,
        slots,
        None,
    )
    .await;
    let cleanup = crate::owner_session::close(owner, Some(control), Some(server)).await;
    result.and(cleanup)
}

mod clipboard_image;
