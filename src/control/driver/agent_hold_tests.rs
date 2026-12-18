//! #725: an agent connection's open Turn keeps its prompt. A message sent
//! meanwhile waits unassigned and starts the next Turn; a native Thread still
//! admits it into the open Turn.
use super::*;
use crate::app::DataOwner;
use crate::protocol::{Command, Deliver, MessageSendArgs, Request};

async fn owner(root: &std::path::Path) -> (DataOwner, Arc<Control>) {
    let config = root.join("config.toml");
    let argv = [std::env::current_exe()
        .unwrap()
        .into_os_string()
        .into_string()
        .unwrap()];
    std::fs::write(
        &config,
        format!(
            "default_connection='agent'\n[connections.agent]\nkind='agent'\nhandler.command={}\n[connections.native]\nbase_url='http://127.0.0.1:9/v1'\n",
            serde_json::to_string(&argv).unwrap()
        ),
    )
    .unwrap();
    let owner = DataOwner::start(Some(config), Some(root.join("data")), root.into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.into());
    control.store.database.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('agent-t','/','/AGENTS.md','agent','m','now'),('native-t','/','/AGENTS.md','native','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('agent-r','agent-t','live','now'),('native-r','native-t','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('agent-u','agent-t','agent-r','preparing','now'),('native-u','native-t','native-r','running','now');")?;
        Ok(())
    }).await.unwrap();
    (owner, control)
}

/// Send outside Control so no driver is kicked; returns the message node ID.
async fn send(owner: &DataOwner, control: &Control, thread: &str, text: &str) -> String {
    let sent = control
        .store
        .execute(
            Request::new(
                owner.operation_epoch.mint(),
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: true,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(thread.into()),
                    text: text.into(),
                }),
            ),
            None,
        )
        .await
        .unwrap();
    sent.result["message_id"].as_str().unwrap().to_owned()
}

async fn receipt(control: &Control, node: &str) -> (String, Option<String>, Option<String>) {
    let node = node.to_owned();
    control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT state,hold_reason,turn_id FROM receipt WHERE message_node_id=?1",
                [node],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .await
        .unwrap()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn messages_during_an_open_agent_turn_start_exactly_one_next_turn_in_order() {
    let root = tempfile::tempdir().unwrap();
    let (owner, control) = owner(root.path()).await;
    let preparing = send(&owner, &control, "agent-t", "during preparing").await;
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE turn SET state='running' WHERE id='agent-u'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let running = send(&owner, &control, "agent-t", "during running").await;
    for node in [&preparing, &running] {
        assert_eq!(
            receipt(&control, node).await,
            ("held".into(), Some("agent_turn".into()), None)
        );
    }
    let native = send(&owner, &control, "native-t", "native").await;
    assert_eq!(
        receipt(&control, &native).await,
        ("accepted".into(), None, Some("native-u".into())),
        "a native Thread still admits into its open Turn"
    );
    control
        .store
        .database
        .call(|db| {
            db.execute(
                "UPDATE turn SET state='completed',ended_at='now' WHERE id='agent-u'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // Sent after Finish settled the Turn but before the driver's next pass.
    let gap = send(&owner, &control, "agent-t", "between Finish and next").await;
    assert_eq!(
        receipt(&control, &gap).await,
        ("held".into(), Some("agent_turn".into()), None),
        "a later message does not open a Turn ahead of the held ones"
    );
    let Next::Ready(snapshot) = next(&control, "agent-t", "agent-r").await.unwrap() else {
        panic!("held messages must open the next Turn");
    };
    assert_ne!(snapshot.turn, "agent-u");
    let turn = snapshot.turn.clone();
    let (turns, carried) = control
        .store
        .database
        .call(move |db| {
            let turns: i64 =
                db.query_row("SELECT count(*) FROM turn WHERE run_id='agent-r'", [], |r| {
                    r.get(0)
                })?;
            let carried = db
                .prepare(
                    "SELECT message_node_id FROM receipt WHERE turn_id=?1 ORDER BY created_at,rowid",
                )?
                .query_map([turn], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((turns, carried))
        })
        .await
        .unwrap();
    assert_eq!(turns, 2, "one next Turn");
    assert_eq!(carried, vec![preparing, running, gap]);
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn stopping_an_agent_run_hands_off_its_held_messages() {
    let root = tempfile::tempdir().unwrap();
    let (owner, control) = owner(root.path()).await;
    let held = send(&owner, &control, "agent-t", "held at stop").await;
    control
        .store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            let mut keys = Vec::new();
            super::super::state::stop_drained_run_tx(&tx, "agent-r", "agent-t", &mut keys)?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        receipt(&control, &held).await,
        ("held".into(), Some("stopping".into()), None),
        "the ordinary held-input rules now own the message"
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn a_restart_rehold_takes_agent_turn_messages_outside_the_revisit_summary() {
    let root = tempfile::tempdir().unwrap();
    let (owner, control) = owner(root.path()).await;
    let held = send(&owner, &control, "agent-t", "held at a crash").await;
    let summary = control
        .store
        .database
        .call(|db| Ok(super::super::revisit::summary_for_run(db, "agent-r")?))
        .await
        .unwrap();
    assert_eq!(summary, None, "an agent-Turn hold is not a Revisit message");
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    // Startup settles the previous owner's work and re-holds waiting input.
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    assert_eq!(
        receipt(&control, &held).await,
        (
            "held".into(),
            Some("previous_instance_interrupted".into()),
            None
        ),
        "no message stays waiting for a Turn that no longer exists"
    );
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
