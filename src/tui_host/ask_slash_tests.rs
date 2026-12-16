use super::{Native, UiState, submit_slash};
use crate::{cli::Cli, config::Config, protocol::*};
use clap::Parser;
use shellboy_protocol::thread_reply::ThreadDetails;
use shellboy_tui::ui_action::UiAction;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn ask_slash_dispatches_the_cli_ask_command() {
    for input in [
        "--thread recipient --deliver complete --sender-label 'Test caller' --text 'Choose A or B'",
        "--thread recipient --text 'Choose A or B'",
        "--to fixture --text 'Choose A or B'",
        "--text 'Choose A or B'",
    ] {
        let mut argv = vec!["shellboy".into(), "message".into(), "ask".into()];
        argv.extend(shlex::split(input).unwrap());
        let cwd = std::env::temp_dir();
        let expected = Cli::try_parse_from(argv)
            .unwrap()
            .into_command(&cwd)
            .await
            .unwrap()
            .unwrap();
        let mut ui = UiState::<Native>::new(&Config::default(), cwd);
        let actions = submit_slash(&mut ui, &format!("/ask {input}"));
        let [UiAction::Manage(actual)] = actions.as_slice() else {
            panic!("{input}: {}", ui.view().status)
        };
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn ask_slash_refuses_send_flags_and_piped_input_without_dispatch() {
    for input in [
        "--thread recipient --text question --max-model-requests 1",
        "--thread recipient --text question --resume-recovery",
        "--thread recipient --to fixture --text question",
        "--to fixture --deliver now --text question",
        "--thread recipient --text ''",
        "--thread recipient --text 'unclosed",
        "--thread recipient --text-stdin",
    ] {
        let mut ui = UiState::<Native>::new(&Config::default(), std::env::temp_dir());
        assert!(
            submit_slash(&mut ui, &format!("/ask {input}")).is_empty(),
            "{input}"
        );
        assert_eq!(ui.view().draft.text, format!("/ask {input}"));
        if input.ends_with("--text-stdin") {
            assert!(
                ui.view()
                    .status
                    .contains("shellboy message ask --text-stdin")
            );
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn thread_ask_slash_opens_one_duty_and_send_opens_none() {
    let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
    let call = |command| {
        crate::ipc::call_selected(
            &owner.loaded.data_dir,
            &owner.instance_id,
            command,
            None,
            None,
        )
    };
    let owed = || async {
        let response = call(Command::ThreadGet(ThreadGetArgs {
            include_execution: false,
            thread_id: Some("thread".into()),
            display: false,
        }))
        .await
        .unwrap();
        assert!(response.ok, "{:?}", response.error);
        let details: ThreadDetails = serde_json::from_value(response.result.unwrap()).unwrap();
        assert_eq!(details.thread_id, "thread");
        let owed = details.pending_replies.owed_by;
        assert!(owed.exact);
        owed.count
    };
    let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
    let send = Command::MessageSend(MessageSendArgs {
        thread_id: Some("thread".into()),
        sender_label: None,
        human: false,
        text: "Ordinary message".into(),
        deliver: Deliver::Next,
        max_model_requests: None,
        resume_recovery: false,
    });
    let sent = call(send).await.unwrap();
    assert!(sent.ok, "{:?}", sent.error);
    assert_eq!(owed().await, 0);
    let actions = submit_slash(&mut ui, "/ask --to claude --text 'Named question'");
    let [UiAction::Manage(named)] = actions.as_slice() else {
        panic!("expected named Ask")
    };
    let refused = call(named.clone()).await.unwrap();
    assert!(!refused.ok);
    let error = refused.error.unwrap();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_eq!(
        error.message,
        "named questions require the current model Thread"
    );
    assert_eq!(owed().await, 0);
    // Each input is a separate submission; the IPC response above is not applied to the UI.
    let mut ui = UiState::<Native>::new(&Config::default(), root.path().into());
    let actions = submit_slash(&mut ui, "/ask --thread thread --text 'Thread question'");
    let [UiAction::Manage(ask)] = actions.as_slice() else {
        panic!("expected Thread Ask")
    };
    let asked = call(ask.clone()).await.unwrap();
    assert!(asked.ok, "{:?}", asked.error);
    assert_eq!(owed().await, 1);
    server.shutdown().await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
