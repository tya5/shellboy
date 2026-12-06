use super::*;
use crate::ui::{
    UiState,
    test_host::{Facts, FixtureClient, FixtureOperation, TestError, TestHost},
};
use serde_json::{Value, json};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc as sync,
};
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
            Command::HistoryWindow(args)
                if args.attempt_ids.is_empty() && !ORDINARY.swap(false, Ordering::SeqCst) =>
            {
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

static ORDINARY: AtomicBool = AtomicBool::new(false);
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
        let stream = |id: &str, text: &str| UiUpdate::Stream {thread_id:"fixture".into(),generation,node_id:id.into(),role:"assistant".into(),
            text:text.into(),base_char_offset:0,total_chars:text.len(),reasoning_ranges:vec![],
            presentation:Default::default(),ack:Some(Arc::new(tokio::sync::Notify::new()))};
        let deliver_events = |ui: &mut UiState<TestHost<ScriptedOwner>>, status, live_text: Value, ends: Value| {
            let page: shellboy_protocol::event_reply::EventsWaitResult = serde_json::from_value(json!({
                "status":status,"change_cursor":"fixture","changes":[],"more":false,
                "config_changed":false,"index_changed":false,"retention_changed":false,
                "live_text":live_text,"attempt_ends":ends,
            })).unwrap();
            for update in preview_page_updates(&page, "fixture", ui.view().generation) { ui.apply(update); }
        };
        let gap = |ui: &mut UiState<TestHost<ScriptedOwner>>| deliver_events(ui, "resync_required", Value::Null, Value::Null);
        let reject = |ui: &mut UiState<TestHost<ScriptedOwner>>, attempt| deliver_events(ui, "changed", Value::Null,
            json!([{"thread_id":"fixture","attempt_id":attempt,"outcome":"not_adopted","seq":1}]));
        let flush = |ui: &mut UiState<TestHost<ScriptedOwner>>| {
            for action in ui.take_deferred_actions() { send.try_send(action).unwrap(); }
        };
        let current = |stage: &str| loop {
            let update = deadline.receive(&incoming).unwrap_or_else(|error| panic!("selected refresh {stage}: {error:?}"));
            if matches!(&update, UiUpdate::CurrentView {attempt_outcomes,..} if !attempt_outcomes.is_empty()) { break update; }
        };
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 32)).unwrap();
        let mut rendered = |ui: &mut UiState<TestHost<ScriptedOwner>>| {
            terminal.draw(|frame| crate::ui::draw(frame, ui)).unwrap();
            terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect::<String>()
        };
        ui.apply(stream("rejected-live", "ends live"));
        assert!(rendered(&mut ui).contains("ends live"));
        gap(&mut ui);
        flush(&mut ui);
        let (older, late_reply) = deadline.receive(&requests).unwrap();
        assert_eq!(older, ["rejected-live"]);
        ui.apply(stream("next", "next answer"));
        gap(&mut ui);
        flush(&mut ui);
        assert!(!rendered(&mut ui).contains("next answer"));
        reject(&mut ui, "rejected-live");
        assert!(!rendered(&mut ui).contains("ends live"));
        assert!(rendered(&mut ui).contains("next answer"));
        flush(&mut ui);
        late_reply.send(Ok(page(&older, true, 1, None))).unwrap();
        ui.apply(current("late rejection"));
        assert!(rendered(&mut ui).contains("next answer"));
        let (next, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(next, ["next"]);
        reply.send(Ok(page(&next, true, 2, None))).unwrap();
        ui.apply(current("next rejection"));
        assert!(!rendered(&mut ui).contains("next answer"));
        flush(&mut ui);

        // B is unqualified against the current saved tail and has never
        // rendered. Its exact end must win over a later matching History page.
        let staged = |key: &str, text: &str, tail: Option<&str>| UiUpdate::Stream {
            thread_id:"fixture".into(),generation,node_id:key.into(),role:"assistant".into(),
            text:text.into(),base_char_offset:0,total_chars:text.len(),reasoning_ranges:vec![],
            presentation:crate::presentation::NodePresentation {
                preview_source:Some(crate::presentation::PreviewSource {input_through_node_id:tail.map(str::to_owned)}),
                ..Default::default()
            },ack:Some(Arc::new(tokio::sync::Notify::new())),
        };
        ui.apply(staged("pending", "pending predecessor", None));
        ui.apply(staged("unqualified", "must not return", Some("saved-answer")));
        assert!(rendered(&mut ui).contains("pending predecessor"));
        assert!(!rendered(&mut ui).contains("must not return"));
        flush(&mut ui);
        let (pending, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(pending, ["pending"]);
        deliver_events(&mut ui, "text", json!([{"thread_id":"fixture","attempt_id":"unqualified",
            "gap":true,"deltas":[],"input_through_node_id":"saved-answer"}]), Value::Null);
        reject(&mut ui, "unqualified");
        assert!(rendered(&mut ui).contains("pending predecessor"));
        flush(&mut ui);
        reply.send(Ok(page(&pending, false, 3, Some("pending")))).unwrap();
        ui.apply(current("matching tail after staged rejection"));
        let after = rendered(&mut ui);
        assert_eq!(after.matches("retained answer").count(), 1);
        assert!(!after.contains("pending predecessor"));
        assert!(!after.contains("must not return"));
        flush(&mut ui);
        // A fresh gap must reach the owner directly: neither retired key can
        // generate a second lookup or hold this request behind itself.
        ui.apply(staged("fresh", "fresh response", Some("saved-answer")));
        gap(&mut ui);
        flush(&mut ui);
        let (fresh, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(fresh, ["fresh"]);
        reply.send(Ok(page(&fresh, true, 4, None))).unwrap();
        ui.apply(current("fresh rejection"));
        flush(&mut ui);

        ui.apply(staged("superseded", "displaced response", Some("saved-answer")));
        gap(&mut ui);
        flush(&mut ui);
        let (displaced, in_flight) = deadline.receive(&requests).unwrap();
        assert_eq!(displaced, ["superseded"]);
        ui.apply(staged("successor", "ended successor", Some("saved-answer")));
        flush(&mut ui);
        in_flight.send(Ok(page(&displaced, true, 5, None))).unwrap();
        ui.apply(current("displaced completion"));
        assert!(!rendered(&mut ui).contains("displaced response"));
        let (successor, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(successor, ["successor"]);
        reply.send(Ok(page(&successor, true, 6, None))).unwrap();
        ui.apply(current("successor rejection"));
        flush(&mut ui);

        ui.apply(stream("first", "retained answer"));
        assert_eq!(rendered(&mut ui).matches("retained answer").count(), 1);
        ui.apply(stream("second", "new answer"));
        let before = rendered(&mut ui);
        assert_eq!(before.matches("retained answer").count(), 1);
        assert!(!before.contains("new answer"));
        flush(&mut ui);
        let (failed, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(failed, ["first"]);
        gap(&mut ui);
        flush(&mut ui);
        reply.send(Err(TestError::new(ErrorCode::IoFailed, "fixture failure"))).unwrap();
        loop {
            let update = deadline.receive(&incoming).unwrap();
            if matches!(&update, UiUpdate::LoadFailed {thread_id, generation: failed_generation, view_revision: None, ..}
                if thread_id == "fixture" && *failed_generation == generation) {
                ui.apply(update); break;
            }
        }
        assert_eq!(rendered(&mut ui).matches("retained answer").count(), 1);
        let (retry, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(retry, ["first"]);
        reply.send(Ok(page(&retry, false, 7, None))).unwrap();
        ui.apply(current("inconclusive retry"));
        flush(&mut ui);
        assert_eq!(rendered(&mut ui).matches("retained answer").count(), 1);
        ORDINARY.store(true, Ordering::SeqCst);
        send.try_send(UiAction::LoadHistory {thread_id:"fixture".into(), generation, before_cursor:None}).unwrap();
        let (ordinary, reply) = deadline.receive(&requests).unwrap();
        assert!(ordinary.is_empty());
        reply.send(Ok(page(&ordinary, false, 8, Some("first")))).unwrap();
        loop {
            let update = deadline.receive(&incoming).unwrap();
            let saved = matches!(&update, UiUpdate::History {nodes,..} if nodes.iter().any(|node| node.node_id == "saved-answer"));
            ui.apply(update);
            if saved { break; }
            assert_eq!(rendered(&mut ui).matches("retained answer").count(), 1);
        }
        let after = rendered(&mut ui);
        assert_eq!(after.matches("retained answer").count(), 1);
        assert!(after.contains("new answer"));
        assert!(!after.contains("ended successor"));
        flush(&mut ui);

        let (stale, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(stale, ["second"]);
        reply.send(Ok(page(&stale, true, 9, None))).unwrap();
        let stale = current("stale completion");
        for action in ui.select_thread("other".into()) { send.try_send(action).unwrap(); }
        ui.apply(stale);
        flush(&mut ui);
        for action in ui.select_thread("fixture".into()) { send.try_send(action).unwrap(); }
        assert!(rendered(&mut ui).contains("new answer"));
        let (reactivated, reply) = deadline.receive(&requests).unwrap();
        assert_eq!(reactivated, ["second"]);
        reply.send(Ok(page(&reactivated, true, 10, None))).unwrap();
        ui.apply(current("reactivated rejection"));
        assert!(!rendered(&mut ui).contains("new answer"));
        flush(&mut ui);



    }).await;
    runner.abort();
    ORDINARY.store(false, Ordering::SeqCst);
    *TEST_PROBE.lock().unwrap() = None;
    result.unwrap();
}
