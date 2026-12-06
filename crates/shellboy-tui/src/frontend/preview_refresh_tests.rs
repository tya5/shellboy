use super::*;
use crate::ui::{
    UiState,
    test_host::{Facts, FixtureClient, FixtureOperation, TestError, TestHost},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::mpsc as sync};
use tokio::sync::oneshot;

type ResponseGate = oneshot::Sender<Result<Value, TestError>>;
type RequestProbe = (Vec<String>, ResponseGate);

struct ScriptedOwner;
impl FixtureClient for ScriptedOwner {
    const SCRIPTED_ACTIVITY: bool = true;
    fn from_fixture(_: FixtureOperation) -> Self {
        panic!("no editor in refresh witness")
    }
    fn fixture(&self) -> &FixtureOperation {
        panic!("no editor in refresh witness")
    }
    async fn selected<T: serde::de::DeserializeOwned>(command: Command) -> Result<T, TestError> {
        let value = match command {
            Command::EventsWait(_) => std::future::pending().await,
            Command::ThreadGet(args) => {
                json!({"thread_id":args.thread_id,"display_coverage":{},"summarizing":false,
                "agents_path":"","title":"fixture","cwd":"/fixture","connection":"fixture","model":"fixture","shells_count":0})
            }
            Command::HistoryWindow(args) if !args.attempt_ids.is_empty() => {
                let (reply, receive) = oneshot::channel();
                let probe = TEST_PROBE.lock().unwrap().as_ref().unwrap().clone();
                probe.send((args.attempt_ids, reply)).unwrap();
                receive.await.unwrap()?
            }
            _ => {
                return Err(TestError::new(
                    ErrorCode::AppNotRunning,
                    "unrelated read fixture",
                ));
            }
        };
        serde_json::from_value(value)
            .map_err(|error| TestError::new(ErrorCode::InvalidState, error.to_string()))
    }
}

static TEST_PROBE: std::sync::Mutex<Option<sync::Sender<RequestProbe>>> =
    std::sync::Mutex::new(None);

fn page(ids: &[String], reject: bool, sequence: u64) -> Value {
    let attempts = ids
        .iter()
        .map(|id| json!({"attempt_id":id,"outcome":if reject {"not_adopted"} else {"live"}}))
        .collect::<Vec<_>>();
    json!({"thread_id":"fixture","revision":1,"total":0,"items":[],"observation":{
        "read_sequence":sequence,"observed_at":"2026-12-06T00:00:00Z",
        "pending":{"items":[],"total":0,"total_exact":true},"committed_attempts":[],
        "attempt_outcomes":attempts,"ended_turn_ids":[],"activity":{},
        "tools":{"calls":[],"limited_node_ids":[],"notices":[]},"recovery":[],"usage":[],"received_root_revision":0,
    }})
}

#[tokio::test]
async fn selected_preview_refresh_retries_and_qualifies_real_history_requests() {
    let (observed, requests) = sync::channel();
    *TEST_PROBE.lock().unwrap() = Some(observed);
    let (send, actions) = crate::action_channel::channel(32);
    let (updates, incoming) = sync::sync_channel(128);
    let config = Arc::new(Facts::default());
    let cwd = PathBuf::from("/fixture");
    let runner = tokio::spawn(Box::pin(run_client::<TestHost<ScriptedOwner>>(
        Arc::default(),
        actions,
        BufferedUpdates::new(updates),
        cwd.clone(),
        ClientContext {
            config_path: None,
            data_dir: cwd.clone(),
            cwd: cwd.clone(),
        },
        config.clone(),
        "fixture".into(),
        Arc::new(()),
        Arc::new(Semaphore::new(2)),
    )));
    let result = tokio::task::spawn_blocking(move || {
        let deadline = crate::test_deadline::Deadline::new("selected preview refresh");
        let mut ui = UiState::<TestHost<ScriptedOwner>>::new(&config, cwd);
        for action in ui.select_thread("fixture".into()) { send.try_send(action).unwrap(); }
        let generation = ui.view().generation;
        let all = (0..19).map(|i| format!("attempt-{i:02}")).collect::<BTreeSet<_>>();
        for id in &all {
            ui.apply(UiUpdate::Stream {thread_id:"fixture".into(),generation,node_id:id.clone(),role:"assistant".into(),
                text:format!("answer for {id}"),base_char_offset:0,total_chars:21,reasoning_ranges:vec![],
                presentation:Default::default(),ack:Some(Arc::new(tokio::sync::Notify::new()))});
        }
        ui.apply(UiUpdate::PreviewGap {thread_id:"fixture".into(),generation,attempt_id:None});
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        let current = || loop {
            let update = deadline.receive(&incoming).unwrap();
            if matches!(&update, UiUpdate::CurrentView {attempt_outcomes,..} if !attempt_outcomes.is_empty()) { break update; }
        };
        let ids = |ui: &UiState<TestHost<ScriptedOwner>>| ui.view().nodes().iter().map(|node|node.node_id.clone()).collect::<BTreeSet<_>>();
        let (failed, reply) = deadline.receive(&requests).unwrap();
        reply.send(Err(TestError::new(ErrorCode::IoFailed, "deliberate selected History failure"))).unwrap();
        loop {
            let update = deadline.receive(&incoming).unwrap();
            if matches!(&update, UiUpdate::LoadFailed {message,..} if message.contains("deliberate selected History failure")) {
                ui.apply(update); break;
            }
        }
        assert_eq!(ids(&ui), all);
        send.try_send(UiAction::RefreshTools {thread_id:"fixture".into(), generation,revision:1,view_revision:0,nodes:vec![]}).unwrap();
        let (retry, reply) = deadline.receive(&requests).unwrap();
        let first = retry.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(failed.into_iter().collect::<BTreeSet<_>>(), first);
        assert!(retry.len() <= 16);
        reply.send(Ok(page(&retry, true, 1))).unwrap();
        ui.apply(current());
        assert_eq!(ids(&ui), all.difference(&first).cloned().collect());
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        let (second, reply) = deadline.receive(&requests).unwrap();
        assert!(second.len() <= 16);
        assert_eq!(first.union(&second.iter().cloned().collect()).cloned().collect::<BTreeSet<_>>(), all);
        reply.send(Ok(page(&second, false, 2))).unwrap();
        ui.apply(current());
        let unresolved = ids(&ui);
        assert_eq!(unresolved, all.difference(&first).cloned().collect());
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        send.try_send(UiAction::RefreshTools {thread_id:"fixture".into(), generation,revision:2,view_revision:0,nodes:vec![]}).unwrap();
        let (stale, reply) = deadline.receive(&requests).unwrap();
        reply.send(Ok(page(&stale, true, 3))).unwrap();
        let stale = current();
        for action in ui.select_thread("other".into()) { send.try_send(action).unwrap(); }
        ui.apply(stale);
        assert!(!ui.take_deferred_actions().into_iter().any(|action| matches!(action, UiAction::AcceptPreviewResync { .. })));
        ui.select_thread("fixture".into());
        assert_eq!(ids(&ui), unresolved);
    }).await;
    runner.abort();
    *TEST_PROBE.lock().unwrap() = None;
    result.unwrap();
}
