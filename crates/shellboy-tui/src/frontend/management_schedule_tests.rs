use super::{ClientContext, run_client};
use crate::{
    action_channel,
    host::ManagementAdmission,
    management_state::ManagementContext,
    test_deadline::Deadline,
    ui::test_host::{Facts, TestError, TestHost},
    ui_action::UiAction,
    ui_update::UiUpdate,
    update_delivery::BufferedUpdates,
};
use shellboy_protocol::{Command, command_args::ThreadGetArgs};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
};
use tokio::sync::{Semaphore, oneshot};

pub(crate) const INSTANCE: &str = "private-management-schedule";
type Admission = (String, oneshot::Sender<()>);
static ADMISSIONS: Mutex<Option<mpsc::Sender<Admission>>> = Mutex::new(None);

pub(crate) async fn gated_report(command: Command) -> ManagementAdmission<TestError> {
    let Command::ThreadGet(args) = command else {
        panic!("unexpected scheduled command")
    };
    let thread = args.thread_id.unwrap();
    let (release, gate) = oneshot::channel();
    ADMISSIONS
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .send((thread.clone(), release))
        .unwrap();
    gate.await.unwrap();
    ManagementAdmission {
        result: Ok(serde_json::json!({"fixture_result": thread})),
        receipt_id: None,
    }
}

#[tokio::test]
async fn overlapping_management_completions_publish_only_the_current_report() {
    let deadline = Deadline::new("management runner overlapping completions");
    let (admitted, admissions) = mpsc::channel();
    *ADMISSIONS.lock().unwrap() = Some(admitted);
    let (send, actions) = action_channel::channel(8);
    let (updates, incoming) = mpsc::sync_channel(32);
    let slots = Arc::new(Semaphore::new(2));
    let cwd = PathBuf::from("fixture");
    let runner = tokio::spawn(Box::pin(run_client::<TestHost>(
        Arc::default(),
        actions,
        BufferedUpdates::new(updates),
        cwd.clone(),
        ClientContext {
            config_path: None,
            data_dir: cwd.clone(),
            cwd,
        },
        Arc::new(Facts::default()),
        INSTANCE.into(),
        Arc::new(()),
        slots.clone(),
    )));
    let context = |epoch| ManagementContext {
        epoch,
        owner_draft: "fixture-draft".into(),
        owner_thread: None,
    };
    let request = move |epoch, thread: &str| UiAction::ManagementIntent {
        context: context(epoch),
        action: Box::new(UiAction::Manage(Command::ThreadGet(ThreadGetArgs {
            thread_id: Some(thread.into()),
            display: false,
        }))),
    };
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        send.try_send(request(1, "old")).unwrap();
        let (old, release_old) = deadline.receive(&admissions).unwrap();
        assert_eq!(old, "old");
        send.try_send(request(2, "current")).unwrap();
        let (current, release_current) = deadline.receive(&admissions).unwrap();
        assert_eq!(current, "current");
        ADMISSIONS.lock().unwrap().take();
        release_old.send(()).unwrap();
        // The old worker returns its permit only after enqueueing its result.
        handle.spawn(async move {
            drop(slots.acquire().await.unwrap());
            release_current.send(()).unwrap();
        });
        loop {
            if let UiUpdate::ScopedManagement {
                context: actual,
                update,
            } = deadline.receive(&incoming).unwrap()
            {
                assert_eq!(actual, context(2));
                let UiUpdate::StructuredManagement { fields, .. } = *update else {
                    panic!("expected the current report");
                };
                assert!(
                    fields
                        .iter()
                        .any(|field| field.key == "/fixture_result" && field.value == "current")
                );
                break;
            }
        }
        send.try_send(UiAction::Quit).unwrap();
        loop {
            match deadline.receive(&incoming) {
                Ok(UiUpdate::ScopedManagement { .. }) => panic!("unexpected additional report"),
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("runner did not finish: {error}"),
            }
        }
    })
    .await
    .unwrap();
    assert!(runner.await.unwrap().is_ok());
}
