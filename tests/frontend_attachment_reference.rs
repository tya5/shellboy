//! Actual frontend reference dispatch; saved facts only, no native file/API access.
use crate::test_watchdog::watchdog;
use shellboy::protocol::ApiError;
use shellboy::shared::content_filter::ContentFilterFacts;
use shellboy::{
    app::DataOwner,
    control::Control,
    ipc::LocalServer,
    protocol::{AttachmentListArgs, Command, OperationTarget},
};
use shellboy_tui::presentation::PresentationField;
use shellboy_tui::ui_action::ManagementFollow;
use shellboy_tui::ui_action::UiAction;
use shellboy_tui::ui_update::UiUpdate;

fn field<'a>(fields: &'a [PresentationField], key: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|f| f.key == key)
        .map(|f| f.value.as_str())
}
async fn report(
    incoming: &mut tokio::sync::mpsc::Receiver<UiUpdate<ApiError, ContentFilterFacts>>,
    ready: impl Fn(&[PresentationField]) -> bool,
) -> (u64, Vec<PresentationField>) {
    watchdog("saved attachment reference report", async {
        while let Some(update) = incoming.recv().await {
            if let UiUpdate::StructuredManagement {
                request_id,
                title,
                fields,
                ..
            } = update
            {
                assert!(
                    ready(&fields),
                    "Unexpected saved attachment report {title}: {:?}",
                    fields.iter().map(|f| &f.key).collect::<Vec<_>>()
                );
                return (request_id, fields);
            }
        }
        panic!("frontend closed before saved attachment report")
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachment_reference_reads_exact_foreign_selection_outside_list_then_original_source() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('actual','/','','fixture','synthetic','now'),('viewer','/','','fixture','synthetic','now');
          INSERT INTO node(id,kind,created_at,payload_json)VALUES('source','user','now','{\"role\":\"user\",\"content\":\"SOURCE_ATTACHMENT_SENTINEL\"}');
          INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at)VALUES('late','source','/SHELLBOY_SYNTHETIC_NO_FILE_PROBE','file','external','now');
          INSERT INTO attachment_selection(thread_id,attachment_id,state,reason,selected_at,selected_order)VALUES('actual','late','excluded','explicitly removed','now',99999);
          INSERT INTO operation_receipt(operation_id,instance_id,origin_json,request_hash,state,result_ref_json,created_at)VALUES('fixture.0:attachment','fixture','null','hash','completed','{\"result\":{\"thread_id\":\"actual\",\"attachment_id\":\"late\",\"source_node_id\":\"source\"}}','now');")?;
        for i in 0..150 {
            let id = format!("early-{i:04}");
            db.execute("INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at)VALUES(?1,'source','/SHELLBOY_SYNTHETIC_NO_FILE_PROBE','file','external','now')", [&id])?;
            db.execute("INSERT INTO attachment_selection(thread_id,attachment_id,state,selected_at,selected_order)VALUES('actual',?1,'active','now',0)", [&id])?;
        }
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc_send, rpc_receive) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, rpc_send).await.unwrap();
    tokio::spawn(control.clone().serve(rpc_receive));
    let list_saved = |attachment_ids| async {
        let response = shellboy::ipc::call(
            &owner.loaded.data_dir,
            Command::AttachmentList(AttachmentListArgs {
                attachment_ids,
                thread_id: Some("actual".into()),
                limit: 2,
                cursor: None,
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(response.ok, "{:?}", response.error);
        response.result.unwrap()
    };
    let first = list_saved(None).await;
    let ids = vec!["late".into(), "early-0000".into()];
    let exact_page = list_saved(Some(ids)).await;
    assert_eq!(exact_page["items"][0], first["items"][0]);
    assert_eq!(exact_page["items"][1]["attachment_id"], "late");
    assert!(exact_page["next_cursor"].is_null());
    let (actions, receiver) = tokio::sync::mpsc::channel(16);
    let (updates, source) = std::sync::mpsc::sync_channel(128);
    // Notification-driven test adapter; both channels are finite and owned by
    // this fixture, and the blocking receiver is joined off the async thread.
    let (notify, mut incoming) = tokio::sync::mpsc::channel(128);
    let forwarder = std::thread::spawn(move || {
        while let Ok(update) = source.recv() {
            if notify.blocking_send(update).is_err() {
                break;
            }
        }
    });
    let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
        owner,
        control,
        server,
        root.path().into(),
        receiver,
        updates,
    )
    .await;
    actions
        .send(UiAction::Manage(Command::AttachmentList(
            AttachmentListArgs {
                attachment_ids: None,
                thread_id: Some("actual".into()),
                limit: 2,
                cursor: None,
            },
        )))
        .await
        .unwrap();
    let (_, list) = report(&mut incoming, |fields| {
        field(fields, "/items/0/thread_id") == Some("actual")
    })
    .await;
    assert!(
        field(&list, "/next_cursor").is_some(),
        "first owner page is not the whole list"
    );
    assert!(
        !list
            .iter()
            .any(|f| f.key.ends_with("/attachment_id") && f.value == "late")
    );
    actions
        .send(UiAction::Manage(Command::OperationGet(OperationTarget {
            operation_id: "fixture.0:attachment".into(),
        })))
        .await
        .unwrap();
    let (request, _) = report(&mut incoming, |fields| {
        field(fields, "/operation_id") == Some("fixture.0:attachment")
    })
    .await;
    actions
        .send(UiAction::FollowManagement {
            request_id: request,
            pointer: "/outcome/result/attachment_id".into(),
            mode: ManagementFollow::Inspect,
        })
        .await
        .unwrap();
    let (request, exact) = report(&mut incoming, |fields| {
        field(fields, "/items/0/attachment_id") == Some("late")
    })
    .await;
    assert_eq!(field(&exact, "/items/0/thread_id"), Some("actual"));
    assert_eq!(field(&exact, "/items/0/selected"), Some("false"));
    assert!(field(&exact, "/items/1/attachment_id").is_none());
    actions
        .send(UiAction::FollowManagement {
            request_id: request,
            pointer: "/items/0/attachment_id".into(),
            mode: ManagementFollow::Read,
        })
        .await
        .unwrap();
    let (_, source) = report(&mut incoming, |fields| {
        field(fields, "/text") == Some("SOURCE_ATTACHMENT_SENTINEL")
    })
    .await;
    assert_eq!(field(&source, "/node_id"), Some("source"));
    actions.send(UiAction::Quit).await.unwrap();
    watchdog("saved attachment frontend shutdown", bridge)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(incoming);
    tokio::task::spawn_blocking(move || forwarder.join().unwrap())
        .await
        .unwrap();
    attached.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn foreign_observation_shows_its_latest_answer_and_attachments_without_retargeting() {
    use shellboy::protocol::{ThreadGetArgs, ThreadSetArgs};

    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    owner.db.call(|db| {
        let tx = db.transaction()?;
        for (thread, answers) in [("viewer", &["viewer-answer"][..]), ("foreign", &["foreign-old", "foreign-latest"][..])] {
            tx.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,?1,'/','','fixture','synthetic','2026-01-01T00:00:00Z')", [thread])?;
            let run = format!("{thread}-run");
            tx.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES(?1,?2,'completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z')", [&run, thread])?;
            for answer in answers {
                let turn = format!("{answer}-turn");
                tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at,ended_at) VALUES(?1,?2,?3,'completed','2026-01-01T00:00:00Z','2026-01-01T00:00:01Z')", [&turn, thread, &run])?;
                let body = serde_json::json!({"output":[{"type":"message","content":[{"type":"output_text","text":answer}]}]}).to_string();
                tx.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json) VALUES(?1,?2,'assistant_response','2026-01-01T00:00:00Z',?3)", [*answer, &turn, &body])?;
                tx.execute("UPDATE turn SET answer_node_id=?1 WHERE id=?2", [*answer, &turn])?;
            }
            let source = format!("{thread}-source");
            let attachment = format!("{thread}-attachment");
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'user','2026-01-01T00:00:00Z','{\"role\":\"user\",\"content\":\"synthetic\"}')", [&source])?;
            tx.execute("INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at) VALUES(?1,?2,'/SYNTHETIC_ATTACHMENT_NOT_READ','file','external','2026-01-01T00:00:00Z')", [&attachment, &source])?;
            tx.execute("INSERT INTO attachment_selection(thread_id,attachment_id,state,selected_at,selected_order) VALUES(?1,?2,'active','2026-01-01T00:00:00Z',0)", [thread, &attachment])?;
        }
        Ok(tx.commit()?)
    }).await.unwrap();
    let data_dir = owner.loaded.data_dir.clone();
    let control = Control::new(&owner, root.path().into());
    let (rpc, requests) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    let (actions, receiver) = tokio::sync::mpsc::channel(16);
    let (updates, source) = std::sync::mpsc::sync_channel(128);
    let (notify, mut incoming) = tokio::sync::mpsc::channel(128);
    let forwarder = std::thread::spawn(move || {
        while let Ok(update) = source.recv() {
            if notify.blocking_send(update).is_err() {
                break;
            }
        }
    });
    let (attached, bridge) = crate::attached_frontend::AttachedOwner::attach(
        owner,
        control,
        server,
        root.path().into(),
        receiver,
        updates,
    )
    .await;
    actions
        .send(UiAction::SelectThread {
            thread_id: "viewer".into(),
            generation: 17,
            view_revision: 0,
            known_view: false,
            reply_scope: Default::default(),
        })
        .await
        .unwrap();
    watchdog("initial viewer header and History", async {
        let mut saw_header = false;
        let mut saw_history = false;
        while let Some(update) = incoming.recv().await {
            match update {
                UiUpdate::SelectedHeader {
                    generation,
                    details,
                    ..
                } => {
                    assert_eq!((details.thread_id.as_str(), generation), ("viewer", 17));
                    assert_eq!(details.title, "viewer");
                    saw_header = true;
                }
                // The selected read is the first page (#761).
                UiUpdate::CurrentView {
                    thread_id,
                    generation,
                    ..
                } => {
                    assert_eq!((thread_id.as_str(), generation), ("viewer", 17));
                    saw_history = true;
                }
                UiUpdate::LoadFailed { message, .. } => panic!("selection failed: {message}"),
                UiUpdate::OwnerDisconnected(error) => panic!("owner disconnected: {error}"),
                _ => {}
            }
            if saw_header && saw_history {
                return;
            }
        }
        panic!("frontend closed before reporting both the viewer header and History");
    })
    .await
    .unwrap();
    actions
        .send(UiAction::Manage(Command::ThreadGet(ThreadGetArgs {
            include_execution: false,
            thread_id: Some("foreign".into()),
            display: false,
        })))
        .await
        .unwrap();
    let (_, details) = report(&mut incoming, |fields| {
        field(fields, "/thread_id") == Some("foreign")
    })
    .await;
    assert_eq!(
        field(&details, "/last_end_message/node_id"),
        Some("foreign-latest")
    );
    assert_eq!(
        field(&details, "/last_end_message/excerpt"),
        Some("foreign-latest")
    );
    actions
        .send(UiAction::Manage(Command::AttachmentList(
            AttachmentListArgs {
                thread_id: Some("foreign".into()),
                attachment_ids: None,
                limit: 8,
                cursor: None,
            },
        )))
        .await
        .unwrap();
    let (_, attachments) = report(&mut incoming, |fields| {
        field(fields, "/items/0/thread_id") == Some("foreign")
    })
    .await;
    assert_eq!(
        field(&attachments, "/items/0/attachment_id"),
        Some("foreign-attachment")
    );
    assert!(field(&attachments, "/items/1/attachment_id").is_none());
    let changed = shellboy::ipc::call(
        &data_dir,
        Command::ThreadSet(Box::new(ThreadSetArgs {
            thread_id: Some("viewer".into()),
            title: Some("viewer changed after inspection".into()),
            ..Default::default()
        })),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(changed.ok, "{:?}", changed.error);
    watchdog("viewer refresh after foreign inspection", async {
        while let Some(update) = incoming.recv().await {
            match update {
                UiUpdate::SelectedHeader {
                    generation,
                    details,
                    ..
                } => {
                    assert_eq!((details.thread_id.as_str(), generation), ("viewer", 17));
                    if details.title == "viewer changed after inspection" {
                        return;
                    }
                }
                UiUpdate::LoadFailed { message, .. } => panic!("refresh failed: {message}"),
                UiUpdate::OwnerDisconnected(error) => panic!("owner disconnected: {error}"),
                _ => {}
            }
        }
        panic!("frontend closed before refreshing the renamed viewer");
    })
    .await
    .unwrap();
    actions.send(UiAction::Quit).await.unwrap();
    watchdog("foreign observation frontend shutdown", bridge)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(incoming);
    tokio::task::spawn_blocking(move || forwarder.join().unwrap())
        .await
        .unwrap();
    attached.shutdown().await;
    watchdog("owner dispatcher retires after listener close", dispatcher)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_owner_reads_finish_while_writer_is_blocked_and_leave_no_receipt() {
    use shellboy::protocol::{ErrorCode, HistoryWindowArgs, ThreadGetArgs};

    let root = tempfile::tempdir().unwrap();
    let owner = DataOwner::start(None, Some(root.path().join("data")), root.path().into())
        .await
        .unwrap();
    owner.db.call(|db| {
        db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','saved thread','/','','fixture','synthetic','2026-01-01T00:00:00Z')", [])?;
        Ok(())
    }).await.unwrap();
    let control = Control::new(&owner, root.path().into());
    let (rpc, requests) = tokio::sync::mpsc::channel(16);
    let server = LocalServer::bind(&owner, rpc).await.unwrap();
    let dispatcher = tokio::spawn(control.clone().serve(requests));
    control.start().await.unwrap();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel::<()>();
    let writer = owner
        .db
        .try_call(move |_| {
            let _ = entered.send(());
            let _ = blocked.recv();
            Ok(())
        })
        .unwrap();
    watchdog("owner writer entered its gate", ready)
        .await
        .unwrap()
        .unwrap();
    let read = |command, operation_id| {
        shellboy::ipc::call(&owner.loaded.data_dir, command, operation_id, None)
    };
    let header_id = format!(
        "{}:{}",
        owner.operation_epoch.current(),
        uuid::Uuid::new_v4()
    );
    let history_id = format!(
        "{}:{}",
        owner.operation_epoch.current(),
        uuid::Uuid::new_v4()
    );
    let observed = watchdog("public header and History with blocked writer", async {
        let header = read(
            Command::ThreadGet(ThreadGetArgs {
                include_execution: false,
                thread_id: Some("t".into()),
                display: true,
            }),
            Some(header_id.clone()),
        )
        .await
        .unwrap();
        let history = read(
            Command::HistoryWindow(HistoryWindowArgs {
                include_placement: false,
                outstanding_operation_ids: Vec::new(),
                terminal_reply_id: None,
                thread_id: "t".into(),
                include_observation: true,
                before: 1,
                after: 0,
                items: false,
                ordinal: None,
                node_id: None,
                expect_node_id: None,
                observe_node_ids: Vec::new(),
                excerpt_chars: 128,
            }),
            Some(history_id.clone()),
        )
        .await
        .unwrap();
        (header, history)
    })
    .await;
    drop(release);
    writer.receive().await.unwrap();
    let (header, history) = observed.unwrap();
    assert_eq!(header.operation_id, header_id);
    assert_eq!(history.operation_id, history_id);
    assert!(header.ok, "{:?}", header.error);
    assert!(history.ok, "{:?}", history.error);
    assert_eq!(header.result.unwrap()["title"], "saved thread");
    let window = history.result.unwrap();
    assert_eq!(window["thread_id"], "t");
    assert_eq!(window["observation"]["pending"]["total"], 0);
    for operation_id in [header_id, history_id] {
        let missing = read(
            Command::OperationGet(OperationTarget { operation_id }),
            None,
        )
        .await
        .unwrap();
        assert!(!missing.ok);
        assert_eq!(missing.error.unwrap().code, ErrorCode::OperationNotFound);
    }
    control.shutdown().await.unwrap();
    server.shutdown().await.unwrap();
    dispatcher.await.unwrap();
    owner.shutdown().await.unwrap();
}
