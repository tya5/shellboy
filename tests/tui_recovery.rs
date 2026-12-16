//! Human recovery routes through real frontend/Control, a loopback provider and TestBackend.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use serde_json::{Value, json};
use shellboy::client_operation::ClientOperation;
use shellboy::protocol::ApiError;
use shellboy::shared::content_filter::ContentFilterFacts;
use shellboy::{app::DataOwner, control::Control, ipc::LocalServer};
use shellboy_protocol::activity::ActivityPhase;
use shellboy_tui::ui::{self, UiState};
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{mpsc, oneshot},
};

struct Request {
    body: Value,
    reply: oneshot::Sender<(u16, Value)>,
}
async fn proxy() -> (String, mpsc::Receiver<Request>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (send, receive) = mpsc::channel(4);
    let task = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let send = send.clone();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let body = loop {
                    let mut chunk = [0; 8192];
                    let n = stream.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&chunk[..n]);
                    assert!(bytes.len() < 1024 * 1024, "fixture request is bounded");
                    if let Some(end) = bytes.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&bytes[..end]);
                        let length = headers
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap();
                        if bytes.len() >= end + 4 + length {
                            break serde_json::from_slice(&bytes[end + 4..end + 4 + length])
                                .unwrap();
                        }
                    }
                };
                let (reply, result) = oneshot::channel();
                if send.send(Request { body, reply }).await.is_err() {
                    return;
                }
                let Ok((status, body)) = result.await else {
                    return;
                };
                let body = body.to_string();
                let head = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(body.as_bytes()).await;
            });
        }
    });
    (format!("http://{address}/v1"), receive, task)
}
fn enter(ui: &mut UiState<shellboy::tui_terminal::Native>) -> Vec<UiAction<ClientOperation>> {
    ui.event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )))
}
fn deliver(
    sender: &shellboy_tui::action_channel::ActionSender<
        shellboy::client_operation::ClientOperation,
    >,
    actions: Vec<UiAction<ClientOperation>>,
) {
    assert!(sender.try_send_batch(actions).is_empty());
}
// The real UI keeps consuming bounded updates while the model is in flight.
// A missing request is reported with what the UI was told and what the owner
// had saved, so a failure names the stalled step instead of only the wait.
type Update = UiUpdate<ApiError, ContentFilterFacts>;

fn ui_channel(capacity: usize) -> (std::sync::mpsc::SyncSender<Update>, mpsc::Receiver<Update>) {
    let (send, receive) = std::sync::mpsc::sync_channel(capacity);
    let (forward, incoming) = mpsc::channel(capacity);
    tokio::task::spawn_blocking(move || {
        while let Ok(update) = receive.recv() {
            if forward.blocking_send(update).is_err() {
                break;
            }
        }
    });
    (send, incoming)
}

async fn receive_until<T>(
    label: &'static str,
    incoming: &mut mpsc::Receiver<Update>,
    mut take: impl FnMut(Update) -> Option<T>,
) -> T {
    crate::test_watchdog::watchdog(label, async {
        loop {
            if let Some(value) = take(
                incoming
                    .recv()
                    .await
                    .expect("frontend update stream closed"),
            ) {
                return value;
            }
        }
    })
    .await
    .unwrap()
}

async fn request_with_ui(
    requests: &mut mpsc::Receiver<Request>,
    incoming: &mut mpsc::Receiver<Update>,
    ui: &mut UiState<shellboy::tui_terminal::Native>,
    sender: &shellboy_tui::action_channel::ActionSender<
        shellboy::client_operation::ClientOperation,
    >,
    control: &Control,
) -> Request {
    let mut recent = std::collections::VecDeque::new();
    let result = crate::test_watchdog::watchdog("request with ui", async {
        loop {
            tokio::select! {
                request = requests.recv() => break request.expect("fixture proxy stopped"),
                update = incoming.recv() => {
                    let update = update.expect("frontend update stream closed");
                    if !matches!(update, UiUpdate::Activity { .. }) {
                        if recent.len() == 8 { recent.pop_front(); }
                        let mut text = format!("{update:?}");
                        text.truncate(240);
                        recent.push_back(text);
                    }
                    ui.apply(update);
                    deliver(sender, ui.take_deferred_actions());
                }
            }
        }
    })
    .await;
    let Ok(request) = result else {
        let saved = control
            .store
            .database
            .call(|db| {
                let mut statement = db.prepare(
                    "SELECT u.state||' generation '||u.generation||' of Run '||r.state FROM turn u JOIN run r ON r.id=u.run_id",
                )?;
                Ok(statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?)
            })
            .await;
        panic!(
            "missing model request while UI stayed active; recent non-Activity updates: {recent:?}; saved Turns: {saved:?}"
        );
    };
    request
}
async fn phase(
    incoming: &mut mpsc::Receiver<Update>,
    ui: &mut UiState<shellboy::tui_terminal::Native>,
    sender: &shellboy_tui::action_channel::ActionSender<
        shellboy::client_operation::ClientOperation,
    >,
    wanted: ActivityPhase,
) -> shellboy_tui::activity_model::ActivitySnapshot<
    shellboy::shared::content_filter::ContentFilterFacts,
> {
    phase_where(incoming, ui, sender, wanted, |_| true).await
}
// A phase can be reported again by a snapshot read before the Turn moved on, so a
// wait for a repeated phase names the fact that only the awaited event produces.
async fn recovery_for(
    incoming: &mut mpsc::Receiver<Update>,
    ui: &mut UiState<shellboy::tui_terminal::Native>,
    sender: &shellboy_tui::action_channel::ActionSender<
        shellboy::client_operation::ClientOperation,
    >,
    reason: &str,
) -> shellboy_tui::activity_model::ActivitySnapshot<
    shellboy::shared::content_filter::ContentFilterFacts,
> {
    phase_where(incoming, ui, sender, ActivityPhase::Recovery, |snapshot| {
        snapshot
            .recovery
            .as_ref()
            .is_some_and(|recovery| recovery.message.contains(reason))
    })
    .await
}
async fn phase_where(
    incoming: &mut mpsc::Receiver<Update>,
    ui: &mut UiState<shellboy::tui_terminal::Native>,
    sender: &shellboy_tui::action_channel::ActionSender<
        shellboy::client_operation::ClientOperation,
    >,
    wanted: ActivityPhase,
    matching: impl Fn(
        &shellboy_tui::activity_model::ActivitySnapshot<
            shellboy::shared::content_filter::ContentFilterFacts,
        >,
    ) -> bool,
) -> shellboy_tui::activity_model::ActivitySnapshot<
    shellboy::shared::content_filter::ContentFilterFacts,
> {
    receive_until("selected recovery phase", incoming, |update| {
        let found = match &update {
            UiUpdate::Activity { snapshot, .. }
                if snapshot.phase == wanted && matching(snapshot) =>
            {
                Some(snapshot.clone())
            }
            _ => None,
        };
        ui.apply(update);
        deliver(sender, ui.take_deferred_actions());
        found
    })
    .await
}
fn screen(ui: &mut UiState<shellboy::tui_terminal::Native>) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 28)).unwrap();
    terminal.draw(|frame| ui::draw(frame, ui)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in buffer.area.y..buffer.area.bottom() {
        let mut x = buffer.area.x;
        while x < buffer.area.right() {
            let symbol = buffer[(x, y)].symbol();
            text.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        text.push('\n');
    }
    text
}
#[derive(Clone, Copy, Debug)]
enum RecoveryRoute {
    Retry,
    NewInstruction,
    Reselect,
    Stop,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_retry_new_instruction_and_stop_keep_current_targets_and_saved_reasons() {
    for route in [
        RecoveryRoute::Retry,
        RecoveryRoute::NewInstruction,
        RecoveryRoute::Reselect,
        RecoveryRoute::Stop,
    ] {
        let root = tempfile::tempdir().unwrap();
        let (url, mut requests, proxy) = proxy().await;
        let config = root.path().join("config.toml");
        std::fs::write(&config,format!("default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[ui]\nlanguage=\"ja\"\n[connections.fixture]\nbase_url=\"{url}\"\nresponse_max_retries=0\n")).unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(root.path().join("data")),
            root.path().into(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, root.path().into());
        let mut ui_config = control.store.config.as_ref().clone();
        ui_config.ui.language = shellboy::shared::startup::UiLanguage::Ja;
        let mut ui = UiState::<shellboy::tui_terminal::Native>::new(&ui_config, root.path().into());
        let (rpc, mut receive) = mpsc::channel::<shellboy::ipc::Invocation>(16);
        let server = LocalServer::bind(&owner, rpc).await.unwrap();
        let (forward, requests_for_owner) = mpsc::channel(16);
        tokio::spawn(control.clone().serve(requests_for_owner));
        let (submitted, mut submissions) = mpsc::unbounded_channel();
        let observe_submissions = tokio::spawn(async move {
            while let Some(invocation) = receive.recv().await {
                if let shellboy::protocol::Command::DraftSubmit(args) = &invocation.request.command
                {
                    submitted.send(args.draft.text.clone()).unwrap();
                }
                if forward.send(invocation).await.is_err() {
                    break;
                }
            }
        });
        let (sender, receiver) = shellboy_tui::action_channel::channel::<
            shellboy::client_operation::ClientOperation,
        >(64);
        let (updates, mut incoming) = ui_channel(128);
        let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
            owner,
            control.clone(),
            server,
            root.path().into(),
            receiver,
            updates,
        )
        .await;
        assert!(ui.view().thread_id.is_none());
        ui.insert("original-recovery-request-唯一", false);
        if matches!(route, RecoveryRoute::NewInstruction) {
            ui.insert(&"\nScroll fixture line".repeat(100), false);
        }
        assert!(!screen(&mut ui).contains("履歴を確認中"));
        let actions = enter(&mut ui);
        deliver(&sender, actions);
        let first = crate::test_watchdog::watchdog(
            "recovery retry new instruction and stop keep current targets and saved reasons",
            requests.recv(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            first
                .body
                .to_string()
                .contains("original-recovery-request-唯一")
        );
        // Keep the selected refresh lane occupied with a pre-recovery completion.
        // Its apply receipt prevents the next full refresh from starting.
        let mut pre_recovery_cut = None;
        if matches!(route, RecoveryRoute::NewInstruction) {
            crate::test_watchdog::watchdog("scrollable saved History and pre-recovery refresh", async {
            // Applying the first full cut can be what installs the saved prompt.
            // Do not hold its apply receipt while waiting for that same prompt.
            while !ui
                .view()
                .nodes()
                .iter()
                .any(|node| node.role == "user" && node.text.lines().count() > 28)
            {
                let update = incoming.recv().await
                    .expect("install scrollable History while the provider reply is held");
                ui.apply(update);
                deliver(&sender, ui.take_deferred_actions());
            }
            // A render-width notification requests another ordinary selected cut,
            // independent of whether owner changes were coalesced into the first.
            deliver(&sender, vec![UiAction::RenderWidth { width: 110 }]);
            loop {
                let update = incoming.recv().await
                    .expect("ordinary History completion while the provider reply is held");
                if matches!(&update, UiUpdate::CurrentView { thread_id, generation, reply: Some(cut), .. }
                    if ui.view().thread_id.as_ref() == Some(thread_id) && ui.view().generation == *generation
                    && cut.history_fence.is_some() && cut.applied.is_some())
                {
                    pre_recovery_cut = Some(update);
                    break;
                }
                ui.apply(update);
                deliver(&sender, ui.take_deferred_actions());
            }
            }).await.unwrap();
            screen(&mut ui);
            assert!(ui.view().navigation.follow());
        }
        first
            .reply
            .send((
                500,
                json!({"error":{"code":"fixture_upstream","message":"fixture recovery failure"}}),
            ))
            .unwrap();
        let failed =
            recovery_for(&mut incoming, &mut ui, &sender, "fixture recovery failure").await;
        assert!(screen(&mut ui).contains("fixture recovery failure"));
        let run = failed.run_id.clone().unwrap();
        let turn = failed.turn_id.clone().unwrap();
        let thread = ui
            .view()
            .thread_id
            .clone()
            .expect("Enter created and selected the Thread");
        let reply = control
            .request(shellboy::protocol::Request::new(
                format!(
                    "{}:{}",
                    control.store.operation_epoch.current(),
                    uuid::Uuid::new_v4()
                ),
                shellboy::protocol::Command::ThreadGet(shellboy::protocol::ThreadGetArgs {
                    thread_id: Some(thread.clone()),
                    display: false,
                    include_execution: false,
                }),
            ))
            .await;
        assert!(reply.ok, "{:?}", reply.error);
        assert_eq!(reply.result.unwrap()["thread_id"], thread);
        ui.apply(UiUpdate::StructuredManagement {
            work_status: false,
            request_id: 999,
            title: "以前の作業".into(),
            omitted: false,
            fields: vec![shellboy_tui::presentation::PresentationField {
                value_omitted: false,
                omission: None,
                display: None,
                key: "/run_id".into(),
                label: "Run ID".into(),
                value: "past-reference-run".into(),
            }],
        });
        ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(screen(&mut ui).contains("fixture recovery failure"));
        if let Some(ordinary_cut) = pre_recovery_cut {
            assert!(!ui.view().draft_history_ready());
            // Retire the older completion only after recovery requested proof.
            // The next full cut on this lane now necessarily answers that demand.
            let ordinary_ticket = match &ordinary_cut {
                UiUpdate::CurrentView {
                    reply: Some(cut), ..
                } => cut.ticket.unwrap(),
                _ => unreachable!(),
            };
            ui.apply(ordinary_cut);
            deliver(&sender, ui.take_deferred_actions());
            assert!(!ui.view().draft_history_ready());
            let recovery_cut = crate::test_watchdog::watchdog("recovery History completion", async { loop {
                let update = incoming.recv().await
                    .expect("selected recovery History completion");
                if matches!(&update, UiUpdate::CurrentView { thread_id, generation, reply: Some(cut), .. }
                    if thread_id == &thread && ui.view().generation == *generation
                    && cut.history_fence.is_some() && cut.applied.is_some()
                    && cut.ticket.is_some_and(|ticket| ticket > ordinary_ticket))
                {
                    break update;
                }
                ui.apply(update);
                deliver(&sender, ui.take_deferred_actions());
            } }).await.unwrap();
            assert!(!ui.view().draft_history_ready());
            screen(&mut ui);
            let before = ui.view().navigation.anchor.clone();
            deliver(
                &sender,
                ui.event(Event::Key(KeyEvent::new(
                    KeyCode::PageUp,
                    KeyModifiers::NONE,
                ))),
            );
            let scrolled = ui.view().navigation.anchor.clone();
            assert_ne!(scrolled, before, "one scroll moves the loaded History");
            assert!(!ui.view().draft_history_ready());
            ui.apply(recovery_cut);
            assert_eq!(ui.view().navigation.anchor, scrolled);
            assert!(ui.view().draft_history_ready());
            deliver(&sender, ui.take_deferred_actions());
        }
        ui.insert(
            match route {
                RecoveryRoute::Retry => "/retry",
                RecoveryRoute::NewInstruction | RecoveryRoute::Reselect => {
                    "new-recovery-instruction-追加"
                }
                RecoveryRoute::Stop => "/stop",
            },
            false,
        );
        if matches!(route, RecoveryRoute::Reselect) {
            deliver(&sender, ui.new_chat());
            deliver(&sender, ui.select_thread(thread.clone()));
            let generation = ui.view().generation;
            crate::test_watchdog::watchdog("reselected History at the apply boundary", async {
                let held_cut = loop {
                    let update = incoming.recv().await.expect("reselected History update");
                    let reselected =
                        |id: &str, cut_generation| id == thread && cut_generation == generation;
                    let completes_history = match &update {
                        UiUpdate::History {
                            thread_id,
                            generation,
                            append: false,
                            ..
                        } => reselected(thread_id, *generation),
                        UiUpdate::CurrentView {
                            thread_id,
                            generation,
                            reply: Some(cut),
                            ..
                        } => reselected(thread_id, *generation) && cut.history_fence.is_some(),
                        _ => false,
                    };
                    if completes_history {
                        break update;
                    }
                    ui.apply(update);
                    deliver(&sender, ui.take_deferred_actions());
                };
                assert!(!ui.view().draft_history_ready());
                assert_eq!(
                    submissions.try_recv().unwrap(),
                    "original-recovery-request-唯一"
                );
                deliver(&sender, enter(&mut ui));
                assert!(screen(&mut ui).contains("new-recovery-instruction-追加"));
                ui.apply(held_cut);
                deliver(&sender, ui.take_deferred_actions());
                while !ui.view().draft_history_ready() {
                    let update = incoming
                        .recv()
                        .await
                        .expect("qualified reselection History");
                    ui.apply(update);
                    deliver(&sender, ui.take_deferred_actions());
                }
            })
            .await
            .unwrap();
            // Give the second Enter a distinguishable body. The drained IPC trace
            // catches a submission from the first Enter even if it arrived late.
            ui.insert(" after History", false);
        }
        let actions = enter(&mut ui);
        deliver(&sender, actions);
        match route {
            RecoveryRoute::Stop => {
                let stopped = phase(&mut incoming, &mut ui, &sender, ActivityPhase::Stopped).await;
                assert_eq!(stopped.run_id.as_deref(), Some(run.as_str()));
                assert!(screen(&mut ui).contains("前回の復旧待ち"));
                assert!(screen(&mut ui).contains("fixture recovery failure"));
                assert!(
                    requests.try_recv().is_err(),
                    "stop must not create another model request"
                );
            }
            RecoveryRoute::Retry | RecoveryRoute::NewInstruction | RecoveryRoute::Reselect => {
                let mut next =
                    request_with_ui(&mut requests, &mut incoming, &mut ui, &sender, &control).await;
                let (failure_note, last_reason) = if matches!(route, RecoveryRoute::Retry) {
                    next.reply.send((500,json!({"error":{"code":"fixture_again","message":"second recovery failure"}}))).unwrap();
                    let again =
                        recovery_for(&mut incoming, &mut ui, &sender, "second recovery failure")
                            .await;
                    assert_eq!(again.run_id.as_deref(), Some(run.as_str()));
                    assert!(
                        ui.management.is_none(),
                        "first /retry must not open a management report"
                    );
                    ui.insert("/retry", false);
                    let actions = enter(&mut ui);
                    deliver(&sender, actions);
                    next =
                        request_with_ui(&mut requests, &mut incoming, &mut ui, &sender, &control)
                            .await;
                    match ui_config.ui.language {
                        shellboy::shared::startup::UiLanguage::Ja => {
                            ("記録したモデル失敗2件", "second recovery failure")
                        }
                        shellboy::shared::startup::UiLanguage::En => (
                            "2 model failures recorded before resume",
                            "second recovery failure",
                        ),
                    }
                } else {
                    match ui_config.ui.language {
                        shellboy::shared::startup::UiLanguage::Ja => {
                            ("記録したモデル失敗1件", "fixture recovery failure")
                        }
                        shellboy::shared::startup::UiLanguage::En => (
                            "1 model failure recorded before resume",
                            "fixture recovery failure",
                        ),
                    }
                };
                assert!(
                    next.body
                        .to_string()
                        .contains("original-recovery-request-唯一")
                );
                assert_eq!(
                    next.body
                        .to_string()
                        .contains("new-recovery-instruction-追加"),
                    matches!(
                        route,
                        RecoveryRoute::NewInstruction | RecoveryRoute::Reselect
                    )
                );
                if matches!(route, RecoveryRoute::Reselect) {
                    assert!(
                        next.body
                            .to_string()
                            .contains("new-recovery-instruction-追加 after History")
                    );
                }
                next.reply.send((200,json!({"id":"fixture-recovered","object":"response","status":"completed","output":[{"id":"answer","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"recovered answer","annotations":[]}]}],"usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}}))).unwrap();
                let completed =
                    phase(&mut incoming, &mut ui, &sender, ActivityPhase::Completed).await;
                assert_eq!(completed.run_id.as_deref(), Some(run.as_str()));
                assert_eq!(completed.turn_id.as_deref(), Some(turn.as_str()));
                assert!(completed.recovery.is_none());
                assert!(
                    ui.management.is_none(),
                    "/retry and a new instruction keep the conversation visible"
                );
                if !ui
                    .view()
                    .nodes()
                    .iter()
                    .any(|node| node.presentation.title.contains(failure_note))
                {
                    receive_until(
                        "recovered History displays failure title",
                        &mut incoming,
                        |update| {
                            ui.apply(update);
                            deliver(&sender, ui.take_deferred_actions());
                            ui.view()
                                .nodes()
                                .iter()
                                .any(|node| node.presentation.title.contains(failure_note))
                                .then_some(())
                        },
                    )
                    .await;
                }
                let mut history = screen(&mut ui);
                if !history.contains(failure_note) || !history.contains(last_reason) {
                    deliver(
                        &sender,
                        ui.event(Event::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))),
                    );
                    for _ in 0..64 {
                        // Space opens groups without following any source references.
                        deliver(
                            &sender,
                            ui.event(Event::Key(KeyEvent::new(
                                KeyCode::Char(' '),
                                KeyModifiers::NONE,
                            ))),
                        );
                        history = screen(&mut ui);
                        if history.contains(failure_note) && history.contains(last_reason) {
                            break;
                        }
                        deliver(
                            &sender,
                            ui.event(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))),
                        );
                    }
                }
                assert!(
                    history.contains(failure_note),
                    "saved failure count missing: {history}"
                );
                assert!(
                    history.contains(last_reason),
                    "saved failure reason missing: {history}"
                );
            }
        }
        deliver(&sender, vec![UiAction::Quit]);
        crate::test_watchdog::watchdog("frontend update stream closes", async {
            while incoming.recv().await.is_some() {}
            bridge.await.unwrap().unwrap();
        })
        .await
        .unwrap();
        if matches!(route, RecoveryRoute::Reselect) {
            assert_eq!(
                submissions.try_recv().unwrap(),
                "new-recovery-instruction-追加 after History"
            );
            assert!(
                matches!(
                    submissions.try_recv(),
                    Err(mpsc::error::TryRecvError::Empty)
                ),
                "only the Enter after installing selected History may reach DraftSubmit"
            );
        }
        attached.shutdown().await;
        observe_submissions.abort();
        proxy.abort();
    }
}

#[cfg(unix)]
fn ordered_tool_group_visible(nodes: &[shellboy_tui::history_node::UiNode]) -> bool {
    let tools = nodes
        .iter()
        .flat_map(|node| &node.presentation.blocks)
        .filter_map(|block| block.tool.as_ref());
    tools.clone().any(|tool| {
        tool.call_id == "three"
            && tool.ordinal == Some(2)
            && tool.status == "cancelled"
            && tool.command == "printf MUST_NOT_RUN"
    }) && tools.clone().any(|tool| {
        tool.call_id == "two"
            && tool.status == "running"
            && tool.reason_kind == shellboy_tui::presentation::ToolReasonKind::ShellBackgrounded
    }) && nodes
        .iter()
        .filter(|node| node.role == "tool")
        .filter_map(|node| {
            node.presentation
                .blocks
                .iter()
                .find_map(|block| block.tool.as_ref())
                .map(|tool| tool.call_id.as_str())
        })
        .eq(["one", "two", "three"])
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multiple_calls_keep_source_order_numbers_commands_background_and_cancel_reasons() {
    let root = tempfile::tempdir().unwrap();
    let (url, mut requests, proxy) = proxy().await;
    let config = root.path().join("config.toml");
    std::fs::write(&config,format!("default_connection=\"fixture\"\ndefault_model=\"fixture-model\"\n[connections.fixture]\nbase_url=\"{url}\"\n")).unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    let mut ui_config = control.store.config.as_ref().clone();
    ui_config.ui.language = shellboy::shared::startup::UiLanguage::Ja;
    let mut ui = UiState::<shellboy::tui_terminal::Native>::new(&ui_config, root.path().into());
    let (rpc, receive) = mpsc::channel(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    tokio::spawn(control.clone().serve(receive));
    let (sender, receiver) =
        shellboy_tui::action_channel::channel::<shellboy::client_operation::ClientOperation>(64);
    let (updates, mut incoming) = ui_channel(256);
    let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
        owner,
        control.clone(),
        server,
        root.path().into(),
        receiver,
        updates,
    )
    .await;
    ui.insert("three ordered tool calls", false);
    let actions = enter(&mut ui);
    deliver(&sender, actions);
    let first = request_with_ui(&mut requests, &mut incoming, &mut ui, &sender, &control).await;
    let calls=[("one","printf one"),("two","tail -f /dev/null"),("three","printf MUST_NOT_RUN")].into_iter().map(|(id,command)|json!({"type":"function_call","id":format!("item-{id}"),"call_id":id,"name":"shell","arguments":json!({"command":command}).to_string()})).collect::<Vec<_>>();
    first
        .reply
        .send((
            200,
            json!({"id":"three-calls","status":"completed","output":calls}),
        ))
        .unwrap();
    // The owner can start the shell before the UI adopts the first send. Use
    // the adopted Thread to qualify the exact running execution for Background.
    let (thread, execution_id) = crate::test_watchdog::watchdog(
        "UI adopted Thread and its second foreground shell is running",
        async {
            loop {
                if let Some(thread) = ui.view().thread_id.clone() {
                    let target = thread.clone();
                    let running = control.store.database.call(move |db| {
                        use rusqlite::OptionalExtension;
                        Ok(db.query_row(
                            "SELECT s.id FROM tool_call c JOIN shell_execution s ON s.id=c.operation_id JOIN run r ON r.id=s.owner_run_id WHERE r.thread_id=?1 AND c.call_id='two' AND s.state='running'",
                            [target], |row| row.get::<_, String>(0),
                        ).optional()?)
                    }).await.expect("read exact foreground execution for the adopted Thread");
                    if let Some(id) = running {
                        break (thread, id);
                    }
                }
                let update = incoming.recv().await.expect("frontend update while waiting for Thread adoption and shell start");
                if let UiUpdate::Receipt {
                    status: shellboy_tui::ui_update::ReceiptStatus::Failed | shellboy_tui::ui_update::ReceiptStatus::Unknown,
                    message,
                    ..
                } = &update {
                    panic!("first send was not confirmed: {message:?}");
                }
                ui.apply(update);
                deliver(&sender, ui.take_deferred_actions());
            }
        },
    )
    .await
    .expect("foreground shell becomes available on the adopted Thread");
    deliver(
        &sender,
        vec![UiAction::Background {
            thread_id: thread.clone(),
            execution_id,
        }],
    );
    let next = request_with_ui(&mut requests, &mut incoming, &mut ui, &sender, &control).await;
    assert!(next.body.to_string().contains("cancelled"));
    let outputs = next.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .map(|item| {
            (
                item["call_id"].as_str().unwrap(),
                serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let running = &outputs.iter().find(|(call, _)| *call == "two").unwrap().1;
    let cancelled = &outputs.iter().find(|(call, _)| *call == "three").unwrap().1;
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(cancelled["executed"], false);
    assert_eq!(
        cancelled["reason"],
        "previous_wait_released_by_shell_background"
    );
    assert_eq!(cancelled["prerequisite"]["call_id"], "two");
    assert_eq!(
        cancelled["prerequisite"]["execution_id"],
        running["execution_id"]
    );
    assert_eq!(cancelled["prerequisite"]["state"], "running");
    assert!(cancelled["prerequisite"].get("exit_code").is_none());
    next.reply.send((200,json!({"id":"answer","status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"tools returned"}]}]}))).unwrap();
    // Wait for the exact Turn behind the backgrounded execution before requesting
    // History. One read can then include all three canonical results.
    let id = running["execution_id"].as_str().unwrap().to_owned();
    let turn_id = control
        .store
        .database
        .call(move |db| {
            Ok(db.query_row(
                "SELECT turn_id FROM shell_execution WHERE id=?1",
                [id],
                |row| row.get::<_, String>(0),
            )?)
        })
        .await
        .unwrap();
    use shellboy::protocol::{Command, Request as CoreRequest, WaitArgs, WaitCondition};
    let saved = crate::test_watchdog::watchdog(
        "saved tool group Turn ends",
        control.request(CoreRequest::new(
            format!(
                "{}:{}",
                control.store.operation_epoch.current(),
                uuid::Uuid::new_v4()
            ),
            Command::Wait(WaitArgs {
                conditions: vec![WaitCondition::TurnCompleted { turn_id }],
                settlement_cursor: None,
                timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
            }),
        )),
    )
    .await
    .unwrap();
    assert!(saved.ok, "{:?}", saved.error);
    let saved = saved.result.unwrap();
    assert_eq!(saved["status"], "satisfied", "{saved}");
    assert_eq!(
        saved["snapshot"]["conditions"][0]["state"], "completed",
        "{saved}"
    );
    deliver(
        &sender,
        vec![UiAction::LoadHistory {
            thread_id: thread.clone(),
            generation: ui.view().generation,
            before_cursor: None,
        }],
    );
    if !ordered_tool_group_visible(ui.view().nodes()) {
        receive_until(
            "saved ordered tool group in History",
            &mut incoming,
            |update| {
                ui.apply(update);
                deliver(&sender, ui.take_deferred_actions());
                ordered_tool_group_visible(ui.view().nodes()).then_some(())
            },
        )
        .await;
    }
    // A held prefix of this real history page can contain both released
    // results but not the final cancellation result. RefreshTools observes the
    // latest call facts without changing that prefix's canonical membership.
    let mut early_nodes = ui.view().nodes().to_vec();
    let third_result = early_nodes
        .iter()
        .position(|node| {
            node.role == "tool"
                && node
                    .presentation
                    .blocks
                    .iter()
                    .filter_map(|block| block.tool.as_ref())
                    .any(|tool| tool.call_id == "three")
        })
        .unwrap();
    early_nodes.truncate(third_result);
    let saved_results = control
        .store
        .database
        .call(|db| {
            Ok(db.query_row("SELECT count(*) FROM tool_result", [], |row| {
                row.get::<_, i64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(saved_results, 3);
    deliver(
        &sender,
        vec![UiAction::RefreshTools {
            thread_id: thread.clone(),
            generation: ui.view().generation,
            revision: u64::MAX,
            view_revision: ui.view().navigation.view_revision,
            anchor: None,
            nodes: early_nodes,
        }],
    );
    let early_enriched =
        receive_until(
            "controlled tool observation",
            &mut incoming,
            |update| match update {
                UiUpdate::CurrentView {
                    tool_facts: Some(scope),
                    ..
                } if scope.revision == u64::MAX => Some(scope.nodes),
                update => {
                    ui.apply(update);
                    deliver(&sender, ui.take_deferred_actions());
                    None
                }
            },
        )
        .await;
    // The controlled observation is a retained scope now, not a one-shot job.
    // Clear this deliberately artificial maximum revision before UI observations resume.
    deliver(
        &sender,
        vec![UiAction::ClearToolObservation {
            thread_id: thread.clone(),
            generation: ui.view().generation,
        }],
    );
    let early_facts = early_enriched
        .iter()
        .flat_map(|node| &node.presentation.blocks)
        .filter_map(|block| block.tool.as_ref())
        .collect::<Vec<_>>();
    assert!(early_facts.iter().any(|tool| tool.call_id == "three"
        && tool.ordinal == Some(2)
        && tool.status == "cancelled"
        && tool.command == "printf MUST_NOT_RUN"));
    assert!(early_facts.iter().any(|tool| tool.call_id == "two"
        && tool.status == "running"
        && tool.reason_kind == shellboy_tui::presentation::ToolReasonKind::ShellBackgrounded));
    assert_eq!(
        early_enriched
            .iter()
            .filter(|node| node.role == "tool")
            .count(),
        2,
        "the old readiness condition can hold before all canonical result nodes arrive"
    );
    assert!(
        !ordered_tool_group_visible(&early_enriched),
        "live call facts must not certify that every canonical result is loaded"
    );
    let calls = ui
        .view()
        .nodes()
        .iter()
        .flat_map(|node| &node.presentation.blocks)
        .filter(|block| block.kind == shellboy_tui::presentation::BlockKind::ToolCall)
        .filter_map(|block| block.tool.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(
        calls
            .iter()
            .map(|tool| tool.call_id.as_str())
            .collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    assert_eq!(
        calls.iter().map(|tool| tool.ordinal).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)]
    );
    assert!(
        calls.iter().any(|tool| tool.call_id == "two"
            && tool.current_state.as_deref() == Some("background_current"))
    );
    let results = ui
        .view()
        .nodes()
        .iter()
        .filter(|node| node.role == "tool")
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 3);
    for (index, node) in results.iter().enumerate() {
        let tool = node.presentation.blocks[0].tool.as_ref().unwrap();
        assert_eq!(tool.ordinal, Some(index as u32));
        // Call IDs are item metadata; canonical text is the output leaf only.
        assert!(
            node.presentation
                .fields
                .iter()
                .any(|field| field.key.ends_with("/call_id") && field.value == tool.call_id)
        );
        if let Some(id) = &tool.execution_id {
            assert!(node.text.contains(id));
        }
    }
    let identities = calls
        .iter()
        .map(|tool| (tool.group_id.clone(), tool.call_id.clone()))
        .collect::<std::collections::HashSet<_>>();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(180, 90)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut ui)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut shown = String::new();
    for y in 0..90 {
        let mut x = 0;
        while x < 180 {
            let symbol = buffer[(x, y)].symbol();
            shown.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        shown.push('\n');
    }
    for wanted in [
        "printf one",
        "⏵ tail -f /dev/null",
        "背景 |",
        "⊘ printf MUST_NOT_RUN",
        "先行する呼出しを背景へ移したため未実行",
    ] {
        assert!(shown.contains(wanted), "missing {wanted}: {shown}");
    }
    let running_row = shown
        .lines()
        .find(|line| line.contains("⏵ tail -f /dev/null"))
        .unwrap();
    assert!(!shown.contains("背景（利用者）"));
    assert!(!shown.contains("利用者が先行する呼出し"));
    assert!(running_row.find("tail -f /dev/null").unwrap() < running_row.find("背景 |").unwrap());
    // Count conversation items, not the status notice below the composer
    // or the independent background-process panel.
    let conversation: String = shown
        .lines()
        .take_while(|line| {
            !line.starts_with('+')
                || !line.ends_with('+')
                || !line[1..line.len() - 1].bytes().all(|b| b == b'-')
        })
        .filter(|line| !line.trim_start().starts_with("\\-["))
        .map(|line| format!("{line}\n"))
        .collect();
    for command in ["printf one", "tail -f /dev/null", "printf MUST_NOT_RUN"] {
        assert_eq!(
            conversation.matches(command).count(),
            1,
            "call/result merge must emit one item per stable identity: {shown}"
        );
    }
    assert!(shown.find("printf one").unwrap() < shown.find("tail -f /dev/null").unwrap());
    assert!(shown.find("tail -f /dev/null").unwrap() < shown.find("printf MUST_NOT_RUN").unwrap());
    assert!(
        !conversation.contains("#1")
            && !conversation.contains("#2")
            && !conversation.contains("#3")
    );
    assert_eq!(identities.len(), 3);
    assert!(identities.iter().all(|(group, _)| group.is_some()));
    let count = control
        .store
        .database
        .call(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM shell_execution", [], |row| {
                    row.get::<_, i64>(0)
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(count, 2, "third call was never spawned");
    deliver(&sender, vec![UiAction::Quit]);
    crate::test_watchdog::watchdog("frontend update stream closes", async {
        while incoming.recv().await.is_some() {}
        bridge.await.unwrap().unwrap();
    })
    .await
    .unwrap();
    attached.shutdown().await;
    proxy.abort();
}
