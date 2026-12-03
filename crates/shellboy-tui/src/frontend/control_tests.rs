use crate::client_operation::ClientOperation;
use crate::management_state::ManagementContext;
use crate::protocol::ApiError;
use crate::shared::content_filter::ContentFilterFacts;
use crate::ui_action::UiAction;
use crate::ui_update::UiUpdate;
use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};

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

use crate::tui_attached_fixture::{
    fixture, fixture_at, fixture_with_language, run_attached_fixture, unbound_fixture,
};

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
    let mut browser = crate::browser_schedule::Browser::default();
    browser
        .observe_view(
            1,
            String::new(),
            Some("thread".into()),
            true,
            crate::watch::BrowserMode::Watch,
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
    assert_eq!(facts.refused_readers, [crate::watch::WatchReader::Pending]);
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
    assert_eq!(facts.refused_readers, [crate::watch::WatchReader::Turn]);
    assert_eq!(facts.pending_messages, Some((1, true)));
    assert!(facts.answer_id.is_none() && facts.answer_preview.is_none());

    owner.db.call(|db| {
        db.execute_batch("UPDATE run SET state='completed' WHERE id='target-run'; UPDATE turn SET state='completed' WHERE id='target-run';")?;
        Ok(())
    }).await.unwrap();
    assert!(browser.complete(&ticket));
    browser.changed("thread");
    browser.changed("independent");
    let mut cadence = crate::browser_schedule::Cadence::default();
    let mut descendants = crate::lineage_observer::Observer::default();
    let now = cadence.deadline(&browser, &descendants).unwrap();
    let ticket = cadence
        .take(&mut browser, &mut descendants, now)
        .unwrap()
        .browser
        .unwrap();
    assert!(ticket.ids.iter().any(|id| id == "independent"));
    assert!(ticket.ids.iter().any(|id| id == "thread"));
    assert_eq!(ticket.detail_ids, ["thread"]);
    let tickets = crate::browser_schedule::Tickets {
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
        &mut crate::lineage_observer::Observer::default(),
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
    let mut watch = crate::watch::WatchState::default();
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
