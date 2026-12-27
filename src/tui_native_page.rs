//! Selected-page queue facts from native reads: the window observation's
//! pending rows, the Thread's outgoing reply duties, known draft submissions and
//! locally tracked receipts. No private database reader is used.
use crate::protocol::{
    ApiError, Command, DeliveryStatus, ErrorCode, MessageDetails, MessageListArgs, MessageTarget,
    OperationReceiptDetails, OperationTarget, TurnDetails, TurnState, TurnTarget,
};
use crate::tui_host::SelectedOwner;
use serde_json::Value;
use shellboy_protocol::history_reply::HistoryWindowPending;
use shellboy_tui::queue_model::{
    KNOWN_SUBMISSIONS, KnownSubmission, PendingMessages, ReplyRecipient, ReplyTarget,
    SubmittedMessage, pending_message,
};
use shellboy_tui::ui_update::ReceiptStatus;

/// The queue the selected page installs: pending membership and holds come
/// from the window observation; duties and submissions are separate reads.
pub(crate) async fn queue(
    owner: &SelectedOwner<'_>,
    thread: &str,
    pending: &HistoryWindowPending,
    known: &[KnownSubmission],
) -> Result<PendingMessages, ApiError> {
    Ok(PendingMessages {
        items: pending.items.iter().map(pending_message).collect(),
        total: pending.total,
        submitted: submitted(owner, known).await?,
        awaiting_replies: outgoing_duties(owner, thread).await?,
    })
}

/// This Thread's open requests, in the order returned by the owner.
async fn outgoing_duties(
    owner: &SelectedOwner<'_>,
    thread: &str,
) -> Result<Vec<ReplyTarget>, ApiError> {
    let page: crate::protocol::RecordPage<Value, Value> = owner
        .call(Command::MessageList(MessageListArgs {
            include_change_cursor: false,
            reply_state: None,
            owed_by_thread_id: None,
            asked_by_thread_id: Some(thread.to_owned()),
            to: None,
            limit: crate::protocol::MAX_PENDING_REPLY_DUTIES as u32,
            cursor: None,
        }))
        .await?;
    let now = chrono::Utc::now();
    page.items
        .iter()
        .map(|item| {
            let text = |key: &str| item.get(key).and_then(Value::as_str);
            let (Some(message_id), Some(created_at)) = (text("message_id"), text("created_at"))
            else {
                return Err(invalid());
            };
            let created =
                chrono::DateTime::parse_from_rfc3339(created_at).map_err(|_| invalid())?;
            let recipient = &item["recipient"];
            let recipient = match recipient["kind"].as_str() {
                Some("name") => {
                    ReplyRecipient::Name(recipient["name"].as_str().ok_or_else(invalid)?.into())
                }
                Some("thread") => ReplyRecipient::Thread(
                    recipient["thread_id"].as_str().ok_or_else(invalid)?.into(),
                ),
                _ => return Err(invalid()),
            };
            Ok(ReplyTarget {
                message_id: message_id.to_owned(),
                created_at: created_at.chars().take(128).collect(),
                applied: true,
                answer_schema: item.get("answer_schema").map(Value::to_string),
                recipient,
                elapsed_ms: now.signed_duration_since(created).num_milliseconds().max(0) as u64,
                excerpt: shellboy_tui::presentation::sanitize_plain(
                    text("excerpt").unwrap_or(""),
                    0,
                )
                .0
                .chars()
                .take(512)
                .collect(),
            })
        })
        .collect()
}

/// Settle each known submission from its exact operation receipt.
async fn submitted(
    owner: &SelectedOwner<'_>,
    known: &[KnownSubmission],
) -> Result<Vec<SubmittedMessage>, ApiError> {
    let mut settled = Vec::new();
    for submission in known.iter().take(KNOWN_SUBMISSIONS) {
        let receipt: OperationReceiptDetails = match owner
            .call(Command::OperationGet(OperationTarget {
                operation_id: submission.operation_id.clone(),
            }))
            .await
        {
            Ok(receipt) => receipt,
            Err(error) if error.code == ErrorCode::OperationNotFound => continue,
            Err(error) => return Err(error),
        };
        if receipt.operation_id != submission.operation_id {
            return Err(invalid());
        }
        if let Some(message_id) = receipt.targets.get("message_id") {
            settled.push(SubmittedMessage {
                operation_id: submission.operation_id.clone(),
                source_draft_id: submission.draft_id.clone(),
                revision: submission.revision,
                message_id: message_id.clone(),
            });
        }
    }
    Ok(settled)
}

/// Saved delivery state of locally tracked messages. A missing message has no
/// state to deliver; an applied one is completed only when its Turn is.
pub(crate) async fn receipts(
    owner: &SelectedOwner<'_>,
    ids: &[String],
) -> Result<Vec<(String, ReceiptStatus)>, ApiError> {
    let mut states = Vec::new();
    for id in ids {
        let message: MessageDetails = match owner
            .call(Command::MessageGet(MessageTarget {
                source_thread_id: None,
                message_id: id.clone(),
            }))
            .await
        {
            Ok(message) => message,
            Err(error) if error.code == ErrorCode::TargetUnavailable => continue,
            Err(error) => return Err(error),
        };
        if message.message_id != *id {
            return Err(invalid());
        }
        let turn = match (message.delivery_status, &message.turn_id) {
            (DeliveryStatus::Applied, Some(turn)) => {
                let details: TurnDetails = owner
                    .call(Command::TurnGet(TurnTarget {
                        turn_id: turn.clone(),
                    }))
                    .await?;
                Some(details.state)
            }
            _ => None,
        };
        let receipt = match message.delivery_status {
            DeliveryStatus::Accepted => "accepted",
            DeliveryStatus::Held => "held",
            DeliveryStatus::Applied => "applied",
            DeliveryStatus::Cancelled => "cancelled",
        };
        let turn = turn.map(|state| match state {
            TurnState::Completed => "completed",
            _ => "other",
        });
        if let Some(status) = shellboy_tui::queue_model::project_state(receipt, turn) {
            states.push((id.clone(), status));
        }
    }
    Ok(states)
}

fn invalid() -> ApiError {
    ApiError::new(
        ErrorCode::ProtocolMismatch,
        "Invalid selected queue response",
    )
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn observed_tail(thread: &str) -> shellboy_protocol::command_args::HistoryWindowArgs {
    shellboy_protocol::command_args::HistoryWindowArgs {
        include_placement: false,
        outstanding_operation_ids: Vec::new(),
        terminal_reply_id: None,
        thread_id: thread.to_owned(),
        include_observation: true,
        observe_node_ids: Vec::new(),
        items: false,
        ordinal: None,
        node_id: None,
        expect_node_id: None,
        before: 0,
        after: 0,
        excerpt_chars: 0,
    }
}

/// The selected Thread's installed queue, read as one tail install would.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) async fn read_queue(
    control: &crate::control::Control,
    thread: &str,
) -> Result<PendingMessages, ApiError> {
    let owner = crate::tui_host::selected_owner(control);
    let window = owner.window(observed_tail(thread)).await?;
    queue(
        &owner,
        thread,
        &window.observation.expect("observed").pending,
        &[],
    )
    .await
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn committed_draft_receipt_retires_only_its_known_submission() {
        use crate::protocol::{Deliver, DraftSubmitArgs, ThreadCreateArgs};
        use shellboy_protocol::draft::DraftSnapshot;

        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let selected = crate::tui_host::selected_owner(&control);
        let thread = "thread";
        let epoch = control.store.operation_epoch.current();
        let known = [
            KnownSubmission {
                operation_id: format!("{epoch}:committed"),
                draft_id: "draft".into(),
                revision: 1,
            },
            KnownSubmission {
                operation_id: format!("{epoch}:outstanding"),
                draft_id: "draft".into(),
                revision: 2,
            },
        ];
        let saved: Value = crate::tui_host::compose_call(
            &selected,
            Command::DraftSubmit(Box::new(DraftSubmitArgs {
                external_send: None,
                thread_id: Some(thread.into()),
                expected_thread_revision: None,
                expected_source_message: None,
                create: ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                },
                draft: Box::new(DraftSnapshot {
                    draft_id: known[0].draft_id.clone(),
                    revision: known[0].revision,
                    text: "committed input".into(),
                    ..Default::default()
                }),
                deliver: Deliver::Next,
            })),
            Some(known[0].operation_id.clone()),
        )
        .await
        .unwrap();

        // The reply orders this read after commit but never enters the TUI.
        // Read the same queue projection a selected refresh uses.
        let window = selected.window(observed_tail(thread)).await.unwrap();
        let pending = queue(
            &selected,
            thread,
            &window.observation.unwrap().pending,
            &known,
        )
        .await
        .unwrap();
        assert_eq!(
            pending.submitted,
            [SubmittedMessage {
                operation_id: known[0].operation_id.clone(),
                source_draft_id: known[0].draft_id.clone(),
                revision: known[0].revision,
                message_id: saved["message_id"].as_str().unwrap().into(),
            }]
        );
        let settled = pending
            .submitted
            .into_iter()
            .map(|item| item.operation_id)
            .collect::<Vec<_>>();
        let mut tracked = std::collections::HashMap::from([(thread.into(), known.to_vec())]);
        shellboy_tui::queue_model::retire_submissions(&mut tracked, &settled);
        assert_eq!(tracked[thread], [known[1].clone()]);

        crate::owner_session::close(owner, Some(control), Some(server))
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn native_pending_replies_preserve_order_and_remove_the_settled_request() {
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        owner.db.call(|db| {
            let tx = db.transaction()?;
            for (id, owing_thread, name) in [
                ("first", "independent", None),
                ("second", "thread", Some("human")),
                ("third", "thread", Some("reviewer")),
            ] {
                tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user','2026-01-01T00:00:00Z','{}')", [id])?;
                let result = json!({"expect_reply": true, "ask_name": name, "reply": {"state": "pending"}});
                tx.execute(
                    "INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,updated_at,path_admission,result_json) VALUES(?1,?1,'{\"kind\":\"model\",\"thread_id\":\"thread\"}',?2,?1,'applied','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z','admitted',?3)",
                    rusqlite::params![id, owing_thread, result.to_string()],
                )?;
            }
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let expected = [
            (
                "first".to_owned(),
                ReplyRecipient::Thread("independent".into()),
            ),
            ("second".to_owned(), ReplyRecipient::Name("human".into())),
            ("third".to_owned(), ReplyRecipient::Name("reviewer".into())),
        ];
        let read = || async {
            read_queue(&control, "thread")
                .await
                .unwrap()
                .awaiting_replies
                .into_iter()
                .map(|row| (row.message_id, row.recipient))
                .collect::<Vec<_>>()
        };
        assert_eq!(read().await, expected);
        assert!(
            read_queue(&control, "independent")
                .await
                .unwrap()
                .awaiting_replies
                .is_empty()
        );
        assert_eq!(read().await, expected);
        owner.db.call(|db| {
            db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','replied') WHERE id='first'", [])?;
            Ok(())
        }).await.unwrap();
        assert_eq!(read().await, expected[1..]);
        crate::owner_session::close(owner, Some(control), Some(server))
            .await
            .unwrap();
    }

    /// The installed queue: observed pending rows, this Thread's outgoing reply duties,
    /// known submissions settled by exact receipt, and tracked receipts.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn native_queue_reads_rows_duties_submissions_and_receipts() {
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let instance = control.store.instance_id.clone();
        owner.db.call(move |db| {
            let tx = db.transaction()?;
            let message = |text: &str| json!({"role":"user","content":[{"type":"input_text","text":text}]}).to_string();
            for (id, text) in [("held", "held input"), ("question", "choose A or B"), ("applied", "done")] {
                tx.execute("INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'user','2026-01-01T00:00:00Z',?2)", rusqlite::params![id, message(text)])?;
            }
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,updated_at,path_admission,hold_reason,result_json)VALUES('held','held-op','{\"kind\":\"model\",\"instance_id\":\"i\",\"thread_id\":\"independent\",\"run_id\":\"r\",\"turn_id\":\"u\",\"execution_id\":\"e\"}','thread','held','held','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z','unknown','uncertain_path_admission','{\"deliver\":\"complete\",\"delivery_context\":{\"reason\":\"run_completion\"},\"reply\":{\"state\":\"pending\"}}')", [])?;
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,updated_at,path_admission,result_json)VALUES('question','question-op','{\"kind\":\"model\",\"thread_id\":\"thread\"}','thread','question','applied','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z','admitted','{\"to_human\":true,\"ask_name\":\"human\",\"reply\":{\"state\":\"pending\"}}')", [])?;
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,turn_id,state,created_at,updated_at,path_admission)VALUES('applied','applied-op','null','thread','applied','target-run','target-run','applied','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z','admitted')", [])?;
            tx.execute("UPDATE turn SET state='completed' WHERE id='target-run'", [])?;
            tx.execute("INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,created_at,result_ref_json,reserved_bytes)VALUES('submit-op',?2,'null','hash','completed',?3,?1,0)", rusqlite::params![json!({"result":{"message_id":"applied","thread_id":"thread"}}).to_string(), instance, chrono::Utc::now().to_rfc3339()])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let owner_read = crate::tui_host::selected_owner(&control);
        let window = owner_read.window(observed_tail("thread")).await.unwrap();
        let known = [
            KnownSubmission {
                operation_id: "submit-op".into(),
                draft_id: "draft".into(),
                revision: 3,
            },
            KnownSubmission {
                operation_id: "never-saved".into(),
                draft_id: "draft".into(),
                revision: 4,
            },
        ];
        let queue = queue(
            &owner_read,
            "thread",
            &window.observation.unwrap().pending,
            &known,
        )
        .await
        .unwrap();
        assert_eq!(queue.total, 1);
        let row = &queue.items[0];
        assert_eq!(row.message_id, "held");
        assert_eq!(row.sender_thread.as_deref(), Some("independent"));
        assert!(row.held && row.uncertain && row.expect_reply && row.completion_scheduled);
        assert_eq!(
            row.held_by,
            Some(shellboy_protocol::history_reply::MessageHeldBy::UncertainPathAdmission)
        );
        assert_eq!(queue.awaiting_replies.len(), 1);
        let duty = &queue.awaiting_replies[0];
        assert_eq!(duty.message_id, "question");
        assert!(duty.applied && duty.is_for_human());
        assert_eq!(duty.excerpt, "choose A or B");
        assert_eq!(
            queue.submitted,
            [SubmittedMessage {
                operation_id: "submit-op".into(),
                source_draft_id: "draft".into(),
                revision: 3,
                message_id: "applied".into(),
            }]
        );
        let states = receipts(
            &owner_read,
            &["held".into(), "applied".into(), "absent".into()],
        )
        .await
        .unwrap();
        assert_eq!(
            states,
            [
                ("held".to_owned(), ReceiptStatus::Held),
                ("applied".to_owned(), ReceiptStatus::Completed)
            ]
        );
        let mut tracked = Vec::new();
        for revision in 0..(KNOWN_SUBMISSIONS as u64 + 2) {
            shellboy_tui::queue_model::remember(
                &mut tracked,
                KnownSubmission {
                    operation_id: format!("op-{revision}"),
                    draft_id: "draft".into(),
                    revision,
                },
            );
        }
        assert_eq!(tracked.len(), KNOWN_SUBMISSIONS);
        assert_eq!(
            tracked[0].operation_id, "op-2",
            "the newest bounded set is kept"
        );
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}
