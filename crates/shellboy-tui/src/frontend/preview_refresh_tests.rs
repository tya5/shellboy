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
    const SCRIPTED_EMPTY_REFRESH: bool = true;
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
            Command::HistoryWindow(args) if args.attempt_ids.is_empty() => {
                page(&[], false, 0, None)
            }
            Command::HistoryWindow(args) => {
                let (reply, receive) = oneshot::channel();
                let probe = TEST_PROBE.lock().unwrap().as_ref().unwrap().clone();
                probe.send((args.attempt_ids, reply)).unwrap();
                receive.await.unwrap()?
            }
            Command::HistoryRead(args) if args.node_id == "saved-answer" => {
                let range = json!({"start":0,"end":15});
                json!({"node_id":"saved-answer","kind":"assistant_response","text":"retained answer",
                    "context":{"state":"completed"},"provenance":provenance(),
                    "source_node_ids":[],"previous_node_ids":[],"next_node_ids":[],"display":{
                        "outline":{"node":{"kind":"ordinary"},"blocks":[],"links":[],"fields":[],"limited":false},
                        "extent":range,"page":range,"total_chars":15,"reasoning":[],"output_limited":false,"received_recovery_wait":false}})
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

fn provenance() -> Value {
    json!({"kind":"assistant_response","created_at":"2026-12-06T00:00:00Z","source_revision":1})
}

fn page(ids: &[String], reject: bool, sequence: u64, adopted: Option<&str>) -> Value {
    let attempts = ids
        .iter()
        .map(|id| {
            if adopted == Some(id.as_str()) {
                json!({"attempt_id":id,"outcome":"adopted","node_id":"saved-answer"})
            } else {
                json!({"attempt_id":id,"outcome":if reject {"not_adopted"} else {"live"}})
            }
        })
        .collect::<Vec<_>>();
    let items = adopted.map(|_| json!({"node_id":"saved-answer","kind":"assistant_response","excerpt":"retained answer",
        "provenance":provenance(),"context":{"state":"completed"},
        "selection":{"thread_id":"fixture","ordinal":0,"current_cwd":"/fixture"},"execution_count":0,"executions_truncated":false})).into_iter().collect::<Vec<_>>();
    let committed = adopted
        .map(|id| json!({"attempt_id":id,"node_id":"saved-answer"}))
        .into_iter()
        .collect::<Vec<_>>();
    json!({"thread_id":"fixture","revision":1,"total":items.len(),"items":items,"observation":{
        "read_sequence":sequence,"observed_at":"2026-12-06T00:00:00Z",
        "pending":{"items":[],"total":0,"total_exact":true},"committed_attempts":committed,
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
                text:"retained answer".into(),base_char_offset:0,total_chars:15,reasoning_ranges:vec![],
                presentation:Default::default(),ack:Some(Arc::new(tokio::sync::Notify::new()))});
        }
        ui.apply(UiUpdate::PreviewGap {thread_id:"fixture".into(),generation,attempt_id:None});
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        let current = |stage: &str| loop {
            let update = deadline.receive(&incoming).unwrap();
            if let UiUpdate::LoadFailed { message, view_revision: None, .. } = &update {
                panic!("selected refresh {stage} failed: {message}");
            }
            if matches!(&update, UiUpdate::CurrentView {attempt_outcomes,..} if !attempt_outcomes.is_empty()) { break update; }
        };
        let ids = |ui: &UiState<TestHost<ScriptedOwner>>| ui.view().nodes().iter().map(|node|node.node_id.clone()).collect::<BTreeSet<_>>();
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 84)).unwrap();
        let mut assert_visible = |ui: &mut UiState<TestHost<ScriptedOwner>>, expected: usize| {
            terminal.draw(|frame| crate::ui::draw(frame, ui)).unwrap();
            let rendered: String = terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect();
            assert_eq!(rendered.matches("retained answer").count(), expected);
        };
        assert_visible(&mut ui, all.len());
        let (failed, reply) = deadline.receive(&requests).unwrap();
        reply.send(Err(TestError::new(ErrorCode::IoFailed, "deliberate selected History failure"))).unwrap();
        loop {
            let update = deadline.receive(&incoming).unwrap();
            if matches!(&update, UiUpdate::LoadFailed {message,..} if message.contains("deliberate selected History failure")) {
                ui.apply(update); break;
            }
        }
        assert_eq!(ids(&ui), all);
        assert_visible(&mut ui, all.len());
        send.try_send(UiAction::RefreshTools {thread_id:"fixture".into(), generation,revision:1,view_revision:0,nodes:vec![]}).unwrap();
        let (retry, reply) = deadline.receive(&requests).unwrap();
        let first = retry.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(failed.into_iter().collect::<BTreeSet<_>>(), first);
        assert!(retry.len() <= 16);
        reply.send(Ok(page(&retry, true, 1, None))).unwrap();
        ui.apply(current("retry"));
        assert_eq!(ids(&ui), all.difference(&first).cloned().collect());
        assert_visible(&mut ui, all.len() - first.len());
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        let (second, reply) = deadline.receive(&requests).unwrap();
        assert!(second.len() <= 16);
        assert_eq!(first.union(&second.iter().cloned().collect()).cloned().collect::<BTreeSet<_>>(), all);
        let adopted = second.first().unwrap();
        reply.send(Ok(page(&second, false, 2, Some(adopted)))).unwrap();
        ui.apply(current("adoption batch"));
        let unresolved = ids(&ui);
        let mut expected = all.difference(&first).cloned().collect::<BTreeSet<_>>();
        assert!(expected.remove(adopted));
        expected.insert("saved-answer".into());
        assert_eq!(unresolved, expected);
        assert_visible(&mut ui, expected.len());
        for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        send.try_send(UiAction::RefreshTools {thread_id:"fixture".into(), generation,revision:2,view_revision:0,nodes:vec![]}).unwrap();
        let (stale, reply) = deadline.receive(&requests).unwrap();
        reply.send(Ok(page(&stale, true, 3, None))).unwrap();
        let stale = current("stale completion");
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
