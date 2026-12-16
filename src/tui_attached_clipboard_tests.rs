use crate::protocol::ApiError;
use crate::shared::content_filter::ContentFilterFacts;
use crate::{
    app::DataOwner, control::Control, frontend, ipc::LocalServer, test_watchdog::watchdog,
};
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::ReceiptStatus;
use shellboy_tui::ui_update::UiUpdate;

fn japanese_ui_fixture_config(path: &std::path::Path) {
    let original = std::fs::read_to_string(path).unwrap();
    let configured = if original.contains("[ui]\n") {
        original.replacen("[ui]\n", "[ui]\nlanguage=\"ja\"\n", 1)
    } else {
        format!("{original}\n[ui]\nlanguage=\"ja\"\n")
    };
    std::fs::write(path, configured).unwrap();
}
struct FixtureClipboard;

impl frontend::ClipboardBackend for FixtureClipboard {
    fn capture(
        &self,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> frontend::ClipboardFuture<'_, crate::attachments::clipboard::ClipboardPixels> {
        Box::pin(async {
            Ok(crate::attachments::clipboard::ClipboardPixels {
                width: 1,
                height: 1,
                rgba: vec![0, 100, 255, 255],
            })
        })
    }
    fn copy(
        &self,
        text: String,
        _: crate::config::CopyBackend,
        limit: usize,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> frontend::ClipboardFuture<'_, crate::attachments::clipboard::CopyOutcome> {
        Box::pin(async move {
            Ok(crate::attachments::clipboard::CopyOutcome::TerminalRequest(
                crate::attachments::clipboard::osc52(&text, limit)?,
            ))
        })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clipboard_image_is_leased_then_sent_atomically_and_copy_uses_original_body() {
    use crate::{protocol::*, shared::draft::UiAttachment};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[connections.fixture]\nbase_url=\"http://127.0.0.1:9/v1\"\n[ui]\ncopy_backend=\"osc52\"\n").unwrap();
    japanese_ui_fixture_config(&config);
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let observer = control.clone();
    observer.store.database.call(|db| { db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('wait-thread','/','/AGENTS.md','fixture','fixture-model','2026-01-01T00:00:00Z'); INSERT INTO run(id,thread_id,state,created_at)VALUES('wait-run','wait-thread','live','2026-01-01T00:00:00Z');")?; Ok(()) }).await.unwrap();
    let (rpc_send, rpc_receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, rpc_send).await.unwrap();
    tokio::spawn(control.clone().serve(rpc_receive));
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let mut bridge = tokio::spawn(crate::tui_attached_fixture::run_injected_fixture(
        control,
        receive,
        updates,
        root.path().into(),
        owner,
        server,
        std::sync::Arc::new(FixtureClipboard),
        std::sync::Arc::new(tokio::sync::Semaphore::new(
            shellboy_tui::action_channel::COMMAND_CAPACITY,
        )),
    ));
    send.send(UiAction::Command(Command::Wait(WaitArgs {
        settlement_cursor: None,
        conditions: vec![WaitCondition::RunEnded {
            run_id: "wait-run".into(),
        }],
        timeout_ms: 60_000,
    })))
    .await
    .unwrap();
    send.send(UiAction::PasteImage {
        pin: Default::default(),
        position: 0,
        draft_id: "image-draft".into(),
        revision: 0,
        thread_id: None,
    })
    .await
    .unwrap();
    let attachment: UiAttachment = next_clipboard_update(
        "clipboard image lease",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::ClipboardPasteSettled { attachment, .. } => attachment,
            _ => None,
        },
    )
    .await;
    // The pasted image is Core's managed upload, named by its ID (#718).
    assert!(attachment.path.is_none());
    send.send(UiAction::ClipboardDecision {
        draft_id: "image-draft".into(),
        attachment_id: attachment.id.clone(),
        accepted: true,
    })
    .await
    .unwrap();
    send.send(UiAction::Send {
        generation: 0,
        selection_revision: 0,

        snapshot: None,
        reply_scope: Default::default(),
        draft_id: "image-draft".into(),
        revision: 1,
        thread_id: None,
        cwd: root.path().into(),
        text: "\u{fffc}exact 日本語\n```\ncopy me\n```".into(),
        attachments: vec![attachment],
        connection: None,
        model: None,
        effort: None,
    })
    .await
    .unwrap();
    let thread: String = next_clipboard_update(
        "accepted image send",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::Receipt {
                status: ReceiptStatus::Accepted,
                thread_id: Some(id),
                ..
            } => Some(id),
            _ => None,
        },
    )
    .await;
    // Acceptance makes the message and its attachment durable. The driver adds
    // it to thread_path later, so copy must not depend on that adoption timing.
    let node = observer
        .store
        .database
        .call(move |db| {
            let node: String = db.query_row(
                "SELECT n.id FROM node n JOIN receipt r ON r.message_node_id=n.id WHERE r.target_thread_id=?1 AND n.kind='user'",
                [thread],
                |row| row.get(0),
            )?;
            let refs: i64 = db.query_row(
                "SELECT count(*) FROM attachment_ref WHERE source_node_id=?1",
                [&node],
                |row| row.get(0),
            )?;
            assert_eq!(refs, 1);
            Ok(node)
        })
        .await
        .unwrap();
    assert_eq!(
        crate::tui_client::copy_source(&observer, node.clone(), Some(0))
            .await
            .unwrap(),
        "copy me\n"
    );
    send.send(UiAction::Copy {
        node_id: node.clone(),
        code_block: None,
    })
    .await
    .unwrap();
    let bytes: Vec<u8> = next_clipboard_update(
        "OSC52 original body request",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::TerminalRequest { bytes } => Some(bytes),
            _ => None,
        },
    )
    .await;
    assert_eq!(
        bytes,
        crate::attachments::clipboard::osc52(
            "exact 日本語\n```\ncopy me\n```",
            MAX_BODY_BYTES as usize
        )
        .unwrap()
    );
    let notice = next_clipboard_update(
        "OSC52 original body status",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::Status { text, .. } if text.contains("コピー要求") => Some(text),
            _ => None,
        },
    )
    .await;
    assert_eq!(
        notice,
        "OSC52: 本文全体のコピー要求を端末へ送りました（25文字・完了未確認）"
    );
    send.send(UiAction::Copy {
        node_id: node.clone(),
        code_block: Some(0),
    })
    .await
    .unwrap();
    let code = next_clipboard_update(
        "OSC52 code block request",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::TerminalRequest { bytes } => Some(bytes),
            _ => None,
        },
    )
    .await;
    assert_eq!(
        code,
        crate::attachments::clipboard::osc52("copy me\n", MAX_BODY_BYTES as usize).unwrap()
    );
    let notice = next_clipboard_update(
        "OSC52 code block status",
        &incoming,
        &mut bridge,
        |update| match update {
            UiUpdate::Status { text, .. } if text.contains("コピー要求") => Some(text),
            _ => None,
        },
    )
    .await;
    assert_eq!(
        notice,
        "OSC52: コードの塊 1のコピー要求を端末へ送りました（8文字・完了未確認）"
    );
    observer
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE node SET payload_json=?1 WHERE id=?2",
                rusqlite::params![
                    serde_json::json!({"text":"x".repeat(MAX_BODY_BYTES as usize+1)}).to_string(),
                    node
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let rows = observer
        .store
        .database
        .call(|db| {
            Ok(
                db.query_row("SELECT id FROM node WHERE kind='user' LIMIT 1", [], |r| {
                    r.get::<_, String>(0)
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(
        crate::tui_client::copy_source(&observer, rows, None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InputLimit
    );
    // Attached Quit does not stop the owner's live Run. End this fixture's
    // Wait observation explicitly before draining the client.
    send.send(UiAction::CancelWait).await.unwrap();
    send.send(UiAction::Quit).await.unwrap();
    crate::test_watchdog::watchdog(
        "clipboard client drains final updates and owner retires",
        crate::test_watchdog::drain_to_completion(
            bridge,
            &incoming,
            crate::test_watchdog::WATCHDOG,
        ),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
}
fn select_frontend_update<T>(
    update: UiUpdate<ApiError, ContentFilterFacts>,
    select: &mut impl FnMut(UiUpdate<ApiError, ContentFilterFacts>) -> Option<T>,
) -> Option<T> {
    match update {
        UiUpdate::SavedMessage {
            draft_id,
            revision,
            thread_id,
            status,
            history,
            ..
        } => {
            // The UI applies both facts together; the fixture may inspect either.
            select(UiUpdate::Receipt {
                draft_id,
                revision,
                thread_id: Some(thread_id),
                status,
                message: None,
            })
            .or_else(|| select(*history))
        }
        update => select(update),
    }
}

async fn next_clipboard_update<T>(
    phase: &'static str,
    incoming: &std::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
    bridge: &mut tokio::task::JoinHandle<Result<(), crate::protocol::ApiError>>,
    mut select: impl FnMut(UiUpdate<ApiError, ContentFilterFacts>) -> Option<T>,
) -> T {
    let deadline = crate::test_watchdog::deadline::Deadline::new(phase);
    let mut observed = 0;
    loop {
        match tokio::task::block_in_place(|| deadline.receive(incoming)) {
            Ok(update) => {
                observed += 1;
                if let Some(value) = select_frontend_update(update, &mut select) {
                    return value;
                }
            }
            Err(error)
                if error == std::sync::mpsc::RecvTimeoutError::Disconnected
                    || bridge.is_finished() =>
            {
                let ended = watchdog("join closed clipboard frontend", bridge).await;
                panic!("{phase}: {error} after {observed} updates; frontend returned {ended:?}");
            }
            Err(error) => {
                panic!("{phase}: {error} after {observed} updates; frontend still running")
            }
        }
    }
}

use crate::{
    attachments::clipboard::{ClipboardPixels, CopyOutcome},
    config::CopyBackend,
    frontend::{ClipboardBackend, ClipboardFuture},
    protocol::ErrorCode,
};
use shellboy_tui::ui_action::CommandSubmission;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
struct FailedClipboard;
impl ClipboardBackend for FailedClipboard {
    fn capture(&self, _: u64, _: CancellationToken) -> ClipboardFuture<'_, ClipboardPixels> {
        Box::pin(async {
            Err(ApiError::new(
                ErrorCode::IoFailed,
                "fixture capture failure",
            ))
        })
    }
    fn copy(
        &self,
        _: String,
        _: CopyBackend,
        _: usize,
        _: u64,
        _: CancellationToken,
    ) -> ClipboardFuture<'_, CopyOutcome> {
        Box::pin(async { unreachable!("copy not requested") })
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn submitted_image_failure_is_reported_once_while_unsubmitted_failure_keeps_draft_notice() {
    let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<crate::client_operation::ClientOperation>(16);
    let (updates, incoming) = std::sync::mpsc::sync_channel(128);
    let bridge = tokio::spawn(crate::tui_attached_fixture::run_injected_fixture(
        control,
        receiver,
        updates,
        root.path().into(),
        owner,
        server,
        Arc::new(FailedClipboard),
        Arc::new(Semaphore::new(2)),
    ));
    sender
        .try_send(UiAction::SubmittedCommand {
            submission: CommandSubmission {
                draft_id: "slash".into(),
                revision: 1,
            },
            action: Box::new(UiAction::PasteImage {
                pin: Default::default(),
                draft_id: "slash".into(),
                revision: 1,
                position: 0,
                thread_id: None,
            }),
        })
        .unwrap();
    sender
        .try_send(UiAction::PasteImage {
            pin: Default::default(),
            draft_id: "bare".into(),
            revision: 1,
            position: 0,
            thread_id: None,
        })
        .unwrap();
    let mut command_errors = 0;
    let mut bare_errors = 0;
    let mut duplicate_errors = 0;
    crate::test_watchdog::receive_until(
        "submitted and bare clipboard failure updates",
        &incoming,
        crate::test_watchdog::WATCHDOG,
        |update| {
            match update {
                UiUpdate::CommandOutcome {
                    submission,
                    result: Err(error),
                } if submission.draft_id == "slash" => {
                    assert!(error.message.contains("fixture capture failure"));
                    command_errors += 1;
                }
                UiUpdate::DraftStatus { draft_id, text }
                    if text.contains("fixture capture failure") =>
                {
                    if draft_id == "bare" {
                        bare_errors += 1;
                    } else {
                        duplicate_errors += 1;
                    }
                }
                _ => {}
            }
            (command_errors != 0 && bare_errors != 0).then_some(())
        },
    )
    .await;
    // Both captures completed; no duplicated slash DraftStatus was delivered.
    while let Ok(update) = incoming.try_recv() {
        if matches!(update,UiUpdate::DraftStatus{draft_id,text} if draft_id=="slash"&&text.contains("fixture capture failure"))
        {
            duplicate_errors += 1;
        }
    }
    assert_eq!(command_errors, 1);
    assert_eq!(bare_errors, 1);
    assert_eq!(duplicate_errors, 0);
    sender.try_send(UiAction::Quit).unwrap();
    crate::tui_attached_fixture::finish_bridge(bridge, &incoming).await;
}
