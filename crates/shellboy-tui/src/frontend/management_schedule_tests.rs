use super::{ClientContext, run_client};
use crate::{
    action_channel,
    host::ClientCompletion,
    management_state::ManagementContext,
    test_deadline::Deadline,
    ui::test_host::{Facts, FixtureClient, FixtureOperation, TestError, TestHost},
    ui_action::UiAction,
    ui_update::UiUpdate,
    update_delivery::BufferedUpdates,
};
use shellboy_protocol::{Command, states::ErrorCode};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
};
use tokio::sync::{Semaphore, oneshot};

struct GatedReport {
    value: &'static str,
    admitted: mpsc::Sender<()>,
    gate: oneshot::Receiver<()>,
}

impl FixtureClient for GatedReport {
    fn from_fixture(_: FixtureOperation) -> Self {
        panic!("reports are sent directly by the runner fixture")
    }

    fn fixture(&self) -> &FixtureOperation {
        panic!("the runner does not open an editor")
    }

    async fn execute(self) -> Result<ClientCompletion, TestError> {
        self.admitted.send(()).unwrap();
        self.gate.await.unwrap();
        Ok(ClientCompletion {
            success: true,
            exit_code: None,
            fields: [("fixture_result".into(), self.value.into())]
                .into_iter()
                .collect(),
        })
    }

    async fn selected<T: serde::de::DeserializeOwned>(command: Command) -> Result<T, TestError> {
        match command {
            Command::EventsWait(_) => std::future::pending().await,
            Command::IndexStatus(_) => {
                Err(TestError::new(ErrorCode::AppNotRunning, "No index fixture"))
            }
            _ => panic!("unexpected scheduled owner call"),
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn overlapping_management_completions_publish_only_the_current_report() {
    let deadline = Deadline::new("management runner overlapping completions");
    let (admitted, admissions) = mpsc::channel();
    let (send, actions) = action_channel::channel(8);
    let (updates, incoming) = mpsc::sync_channel(32);
    let slots = Arc::new(Semaphore::new(2));
    let cwd = PathBuf::from("fixture");
    let runner = tokio::spawn(Box::pin(run_client::<TestHost<GatedReport>>(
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
        String::new(),
        Arc::new(()),
        slots.clone(),
    )));
    let context = |epoch| ManagementContext {
        epoch,
        owner_draft: "fixture-draft".into(),
        owner_thread: None,
    };
    let request = move |epoch, value| {
        let (release, gate) = oneshot::channel();
        let action = UiAction::ManagementIntent {
            context: context(epoch),
            action: Box::new(UiAction::ClientOperation(Box::new(GatedReport {
                value,
                admitted: admitted.clone(),
                gate,
            }))),
        };
        (action, release)
    };
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let (old, release_old) = request(1, "old");
        send.try_send(old).unwrap();
        deadline.receive(&admissions).unwrap();
        let (current, release_current) = request(2, "current");
        send.try_send(current).unwrap();
        deadline.receive(&admissions).unwrap();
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
