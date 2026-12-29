//! Completion decisions once request-start admission has closed: no Run completes;
//! the stop token's drain ends a Run that is live (#759); waiting Revisit messages
//! stay with the next start.
use super::*;
use crate::app::DataOwner;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn closed_start_gate_defers_a_waiting_message_and_leaves_an_idle_run_to_the_stop_token() {
    for waiting in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.store.database.call(move |db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('parent','/','/AGENTS.md','fixture','fixture','now'),('child','/','/AGENTS.md','fixture','fixture','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('parent-run','parent','live','now'); INSERT INTO run(id,thread_id,state,created_at) VALUES('child-run','child','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('child-turn','child','child-run','completed','now','now');")?;
            if waiting {
                db.execute_batch("INSERT INTO node(id,kind,created_at,payload_json)VALUES('waiting','user','now','{}'); INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,hold_reason,result_json)VALUES('receipt','fixture:waiting','null','child','waiting','held','now','run_completion','{\"deliver\":\"complete\"}');")?;
            }
            Ok(())
        }).await.unwrap();
        control.shell.close_start_admission();
        let decided = next(&control, "child", "child-run").await.unwrap();
        // A waiting message is handed off at the next start; without one the Run waits for the token.
        assert!(if waiting {
            matches!(decided, Next::Done)
        } else {
            matches!(decided, Next::Idle)
        });
        control
            .store
            .database
            .call(move |db| {
                let (state, reason): (String, Option<String>) = db.query_row(
                    "SELECT state,stop_reason FROM run WHERE id='child-run'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                assert_eq!(
                    state, "live",
                    "only the stop token's drain or the final shutdown save ends it"
                );
                assert!(reason.is_none());
                if waiting {
                    let saved: (String, Option<String>) = db.query_row(
                        "SELECT state,run_id FROM receipt WHERE id='receipt'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    assert_eq!(saved, ("held".into(), None), "no Turn starts after Quit");
                }
                Ok(())
            })
            .await
            .unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn reply_reminder_then_ignored_contains_every_sender() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.store.database.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','fixture','fixture','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('u','t','r','completed','now','now');")?;
        for i in 0..16 {
            let id=format!("message-{i:03}");
            db.execute("INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'user','now','{}')",[&id])?;
            let sender = if i == 0 {
                json!({"kind":"model","thread_id":"t"})
            } else {
                json!({"kind":"external_cli","label":format!("sender-{i}")})
            };
            db.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,state,path_admission,created_at,result_json)VALUES(?1,?1,?2,'t',?1,'r','applied','admitted','now','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\",\"owner_run_id\":\"r\"}}')",params![id,sender.to_string()])?;
        }
        Ok(())
    }).await.unwrap();
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE run SET state='stopping' WHERE id='r'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        next(&control, "t", "r").await.unwrap(),
        Next::Done
    ));
    control
        .store
        .database
        .call(|db| {
            db.execute("UPDATE run SET state='live' WHERE id='r'", [])?;
            db.execute("UPDATE turn SET state='recovery_wait' WHERE id='u'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        next(&control, "t", "r").await.unwrap(),
        Next::Done
    ));
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM event WHERE kind='reply_reminder'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                crate::control::db::named_reply_counts(db, "1=1")
                    .get("pending")
                    .copied()
                    .unwrap_or(0),
                16
            );
            db.execute("UPDATE turn SET state='completed' WHERE id='u'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let snapshot = match next(&control, "t", "r").await.unwrap() {
        Next::Ready(s) => s,
        _ => panic!("reminder must continue Run"),
    };
    assert_eq!(
        snapshot
            .events
            .iter()
            .filter(|id| id.starts_with("reply-reminder-"))
            .count(),
        1,
        "the reminder must be in this continuation request"
    );
    control
        .store
        .database
        .call(move |db| {
            let payload: String = db.query_row(
                "SELECT payload_ref_json FROM event WHERE kind='reply_reminder'",
                [],
                |r| r.get(0),
            )?;
            let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
            assert_eq!(value["messages"].as_array().unwrap().len(), 16);
            for (i, row) in value["messages"].as_array().unwrap().iter().enumerate() {
                assert_eq!(row["message_id"], format!("message-{i:03}"));
                if i == 0 {
                    assert_eq!(row["sender"]["kind"], "unknown");
                } else {
                    assert_eq!(row["sender"]["label"], format!("sender-{i}"));
                }
            }
            assert!(
                payload.len() < 65536,
                "bounded 16-duty reminder: {}",
                payload.len()
            );
            // Esc completes a Turn without an end message. The next boundary is still normal completion.
            db.execute(
                "UPDATE turn SET state='completed',ended_at='later' WHERE id=?1",
                [snapshot.turn],
            )?;
            db.execute(
                "UPDATE delivery SET state='processed' WHERE recipient_id='r'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        next(&control, "t", "r").await.unwrap(),
        Next::Done
    ));
    control
        .store
        .database
        .call(|db| {
            assert_eq!(
                crate::control::db::named_reply_counts(db, "1=1")
                    .get("ignored")
                    .copied()
                    .unwrap_or(0),
                16
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM event WHERE kind='reply_reminder'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

/// #759: the shutdown itself ends the shell that kept a Run live. Before the start gate
/// closes, that exit completes the Run. After it, the Run waits for the stop token (the
/// gate closes at freeze, the token comes with `begin_shutdown` after the capture), and
/// the drain saves it `stopped` with `app_shutdown`.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn an_owned_shell_that_ends_after_the_start_gate_closed_leaves_its_run_to_the_stop_token() {
    for closed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        control.store.database.call(move |db| {
            db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/AGENTS.md','fixture','fixture','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at)VALUES('turn','t','r','completed','now','now'); INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('shell','r','turn','shell','running','/','{}','UTF-8','UTF-8','closed','now');")?;
            Ok(())
        }).await.unwrap();
        let end_shell = async || {
            control.store.database.call(|db| {
                db.execute("UPDATE shell_execution SET state='stopped',ended_at='now',output_complete=1,end_reason='stopped' WHERE id='shell'", [])?;
                Ok(())
            }).await.unwrap();
        };
        let saved = async || -> (String, Option<String>) {
            control
                .store
                .database
                .call(|db| {
                    Ok(
                        db.query_row("SELECT state,stop_reason FROM run WHERE id='r'", [], |r| {
                            Ok((r.get(0)?, r.get(1)?))
                        })?,
                    )
                })
                .await
                .unwrap()
        };
        // The running shell keeps the Run live, as before.
        assert!(matches!(
            next(&control, "t", "r").await.unwrap(),
            Next::Idle
        ));
        if !closed {
            end_shell().await;
            assert!(matches!(
                next(&control, "t", "r").await.unwrap(),
                Next::Done
            ));
            assert_eq!(saved().await.0, "completed");
            control.shutdown().await.unwrap();
        } else {
            // The real order: a driver waits on the shell, the gate closes at freeze, the
            // shell ends with the shutdown, and only then does `begin_shutdown` cancel the token.
            control.kick_quiet("t".into()).await;
            control.shell.close_start_admission();
            end_shell().await;
            control.live.nudge_driver("t").await;
            assert!(matches!(
                next(&control, "t", "r").await.unwrap(),
                Next::Idle
            ));
            assert_eq!(
                saved().await,
                ("live".into(), None),
                "between the gate and the token"
            );
            control.begin_shutdown();
            control.shutdown().await.unwrap();
            assert_eq!(
                saved().await,
                ("stopped".into(), Some("app_shutdown".into()))
            );
        }
        owner.shutdown().await.unwrap();
    }
}
