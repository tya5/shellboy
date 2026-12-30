//! #810: an agent Turn reads its own input, never the History around it.
use super::reply_duty_witnesses::{agent_fixture, command, create, start};
use super::*;
use crate::protocol::Deliver;

/// Earlier replies on the Thread's path, which the agent is never sent.
async fn seed_history(control: &Control, thread: &str, nodes: usize) {
    let thread = thread.to_owned();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            for node in 0..nodes {
                crate::history::append_node(
                    &tx,
                    &thread,
                    &format!("earlier-{node}"),
                    None,
                    "assistant_response",
                    &json!({"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"earlier answer"}]}],"reasoning_epoch":0}),
                    "now",
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn labelled_message(control: &Control, thread: &str) -> MessageAccepted {
    let sent = command(
        control,
        Command::MessageSend(MessageSendArgs {
            thread_id: Some(thread.into()),
            text: "continue the work".into(),
            human: false,
            deliver: Deliver::Next,
            max_model_requests: None,
            resume_recovery: false,
            sender_label: Some("reviewer".into()),
        }),
        None,
    )
    .await
    .unwrap();
    serde_json::from_value(sent).unwrap()
}

async fn preparation_rows(history: usize) -> u64 {
    let (_root, owner, control) = agent_fixture().await;
    let thread = create(&control).await;
    seed_history(&control, &thread, history).await;
    let accepted = labelled_message(&control, &thread).await;
    control.store.database.record_job_rows();
    ready(&control, &accepted).await;
    let rows = control
        .store
        .database
        .take_job_rows()
        .into_iter()
        .filter(|(kind, _)| kind.contains("next_with_clients"))
        .map(|(_, rows)| rows)
        .collect::<Vec<_>>();
    close(control, owner).await;
    assert_eq!(rows.len(), 1, "one preparation job");
    rows[0]
}

#[tokio::test]
async fn an_agent_preparation_reads_the_same_rows_for_any_history_length() {
    let short = preparation_rows(20).await;
    let long = preparation_rows(200).await;
    assert!(short > 0);
    assert_eq!(long, short);
}

#[tokio::test]
async fn an_agent_attempt_shows_its_grant_until_a_granted_node_changes() {
    let (root, owner, control) = agent_fixture().await;
    let thread = create(&control).await;
    seed_history(&control, &thread, 3).await;
    let accepted = labelled_message(&control, &thread).await;
    let snapshot = ready(&control, &accepted).await;
    let attempt = start(&control, &snapshot).await;
    let inspect = async || {
        crate::request_inspect::execute(
            crate::request_inspect::RequestOptions {
                thread_id: thread.clone(),
                attempt_id: Some(attempt.clone()),
                compare_attempt_id: None,
                body: true,
            },
            Some(root.path().join("config.toml")),
            Some(root.path().join("data")),
            root.path(),
        )
        .await
    };
    let shown = inspect().await;
    assert_eq!(shown["ok"], true, "{shown}");
    assert_eq!(shown["result"]["form"], "agent_input");
    let input = shown["result"]["body"]["input"].as_array().unwrap();
    assert!(
        !input
            .iter()
            .any(|item| item.to_string().contains("earlier answer"))
    );
    // The sender line the agent was given, then the message itself.
    assert_eq!(input[0]["role"], "developer");
    assert!(input[0].to_string().contains("reviewer"));
    assert_eq!(input[1]["content"][0]["text"], "continue the work");

    let message = accepted.message_id.clone();
    control
        .store
        .database
        .call(move |db| {
            db.execute(
                "UPDATE node SET payload_revision=payload_revision+1 WHERE id=?1",
                [message],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let changed = inspect().await;
    assert_eq!(changed["error"]["code"], "cannot_reconstruct_exactly");
    assert_eq!(
        changed["error"]["details"]["reason"],
        "agent_input_mismatch"
    );
    close(control, owner).await;
}
