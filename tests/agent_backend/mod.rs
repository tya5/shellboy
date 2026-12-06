//! Unregistered staging module: aggregate registration is a separate edit.

mod handler;

use handler::{Duty, Script, call};
use shellboy::{
    app::DataOwner,
    control::Control,
    ipc::LocalServer,
    protocol::{Command, ConnectionTestArgs},
};
use std::path::PathBuf;

const SCRIPT: &str = include_str!("scenario.json");

#[tokio::test]
async fn scripted_handler_reports_check_through_selected_owner() {
    crate::test_watchdog::watchdog("scripted agent handler check", async {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        let data = root.path().join("data");
        std::fs::write(root.path().join(handler::SCRIPT_FILE), SCRIPT).unwrap();
        let exe = std::env::current_exe()
            .unwrap()
            .into_os_string()
            .into_string()
            .unwrap();
        let (_, module) = module_path!().split_once("::").unwrap();
        let child = format!("{module}::handler::scripted_handler_child");
        let argv = serde_json::to_string(&[exe, "--exact".into(), child]).unwrap();
        std::fs::write(
            &config,
            format!("[connections.fixture]\nkind='agent'\nhandler.command={argv}\n"),
        )
        .unwrap();
        let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
            .await
            .unwrap();
        let control = Control::new(&owner, PathBuf::from(root.path()));
        let (rpc, receive) = tokio::sync::mpsc::channel(8);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let dispatch = tokio::spawn(control.clone().serve(receive));
        control.start().await.unwrap();
        let report = call(
            &data,
            Command::ConnectionTest(ConnectionTestArgs {
                connection: Some("fixture".into()),
                ..Default::default()
            }),
        )
        .await;
        server.shutdown().await.unwrap();
        dispatch.await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
        assert_eq!(report["auth"], "unknown");
        assert_eq!(report["capabilities"]["cwd_change"], true);
    })
    .await
    .unwrap();
}

#[test]
fn turn_scenarios_distinguish_saved_answer_from_reply_duty() {
    let script: Script = serde_json::from_str(SCRIPT).unwrap();
    let [send, reply, ignore] = script.turns.as_slice() else {
        panic!("expected send, reply and ignore scenarios");
    };
    assert!(matches!(send.duty, Duty::None));
    assert_eq!(send.text_deltas.concat(), "fixture answer");
    let Duty::Reply { text } = &reply.duty else {
        panic!("missing explicit reply");
    };
    assert_ne!(reply.text_deltas.concat(), *text);
    assert!(matches!(ignore.duty, Duty::Ignore));
    assert!(
        script
            .turns
            .iter()
            .all(|turn| !turn.input.is_empty() && !turn.text_deltas.is_empty())
    );
}
