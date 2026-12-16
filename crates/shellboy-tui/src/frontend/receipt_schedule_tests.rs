use crate::test_deadline::Deadline;
use crate::{
    pending_updates::{CRITICAL_LIMIT, MAIN_RESERVE, UpdateTarget, WORKER_LIMIT, update},
    queue_model::{BATCH_LIMIT, PendingReceipt},
    ui_update::{ReceiptStatus, ThreadDeletionReply, UiUpdate},
    update_delivery::BufferedUpdates,
};
use shellboy_protocol::command_args::ThreadDeleteArgs;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Semaphore;

use super::receipt_delivery::Batch;

type TestUpdate = UiUpdate<(), ()>;
struct Seed {
    pending: HashMap<String, PendingReceipt>,
    batch: Batch,
}

fn critical<E>(request_id: u64) -> UiUpdate<E, ()> {
    UiUpdate::ThreadDeletion {
        request_id,
        args: ThreadDeleteArgs {
            preview_marker: None,
            thread_id: "t".into(),
            descendants: false,
        },
        execute: true,
        result: Ok(ThreadDeletionReply::Deleted(vec!["t".into()])),
    }
}
fn receipt_startup() -> Seed {
    let mut pending = HashMap::new();
    let mut receipts = Vec::new();
    for revision in 0..BATCH_LIMIT as u64 {
        let message = format!("message-{revision}");
        pending.insert(
            message.clone(),
            PendingReceipt {
                thread: "thread".into(),
                draft: "draft".into(),
                revision,
                checked: true,
                repeat: false,
            },
        );
        receipts.push((message, ReceiptStatus::Completed));
    }
    Seed {
        pending,
        batch: Batch::new(receipts),
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn reserved_batch_continuation_keeps_fifo_and_worker_permit_until_ui_resumes() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
    tx.send(UiUpdate::RecoveryBell).unwrap();
    let out = BufferedUpdates::new(tx);
    let worker = out.worker();
    for n in 0..WORKER_LIMIT {
        assert!(worker.defer(critical(n as u64)).is_none());
    }
    let Seed {
        mut pending,
        mut batch,
    } = receipt_startup();
    batch.drain(&mut pending, &out);
    assert!(batch.active());
    let slots = Arc::new(Semaphore::new(1));
    let permit = slots.clone().acquire_owned().await.unwrap();
    let task = tokio::spawn(async move {
        let _permit = permit;
        update(&worker, critical(9999)).await;
    });
    tokio::task::yield_now().await;
    assert_eq!(slots.available_permits(), 0);
    for _ in 0..10 {
        batch.drain(&mut pending, &out);
    }
    assert_eq!(pending.len(), BATCH_LIMIT - MAIN_RESERVE);
    rx.try_recv().unwrap();
    let mut older = 0;
    let mut revisions = Vec::new();
    let mut worker_finished = false;
    let deadline = Deadline::new("receipt continuation and reserved worker delivery");
    loop {
        deadline.check();
        batch.drain(&mut pending, &out);
        out.flush();
        while let Ok(value) = rx.try_recv() {
            match value {
                UiUpdate::ThreadDeletion {
                    request_id: 9999, ..
                } => worker_finished = true,
                UiUpdate::ThreadDeletion { request_id, .. } => {
                    assert_eq!(request_id, older);
                    older += 1;
                }
                UiUpdate::Receipt { revision, .. } => {
                    assert_eq!(older, WORKER_LIMIT as u64);
                    revisions.push(revision);
                }
                _ => panic!("unexpected result"),
            }
        }
        if !batch.active() && !out.pending() && worker_finished {
            break;
        }
        tokio::task::yield_now().await;
    }
    task.await.unwrap();
    assert_eq!(slots.available_permits(), 1);
    assert!(pending.is_empty());
    assert_eq!(revisions, (0..BATCH_LIMIT as u64).collect::<Vec<_>>());
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn disconnect_releases_the_bounded_batch_and_outbox() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
    tx.send(UiUpdate::RecoveryBell).unwrap();
    let out = BufferedUpdates::new(tx);
    for n in 0..CRITICAL_LIMIT {
        assert!(out.defer(critical(n as u64)).is_none());
    }
    let Seed {
        mut pending,
        mut batch,
    } = receipt_startup();
    drop(rx);
    out.flush();
    batch.drain(&mut pending, &out);
    assert!(out.closed());
    assert!(!out.pending());
    assert!(!batch.active());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn shutdown_finishes_a_seeded_receipt_batch_with_capacity() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(BATCH_LIMIT);
    let out = BufferedUpdates::new(tx);
    let Seed {
        mut pending,
        mut batch,
    } = receipt_startup();
    let deadline = Deadline::new("finish seeded receipt batch");
    tokio::select! {
        () = batch.finish(&mut pending, &out) => {},
        () = tokio::time::sleep_until(deadline.at().into()) => panic!("receipt batch did not finish"),
    }
    assert!(pending.is_empty());
    assert!(!batch.active());
    assert_eq!(rx.try_iter().count(), BATCH_LIMIT);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(start_paused = true)]
async fn priority_quit_and_one_force_do_not_require_a_seeded_receipt_batch_to_finish() {
    use crate::ui_action::UiAction;
    use shellboy_protocol::startup::UiLanguage;
    use std::time::Duration;

    let (tx, rx) = std::sync::mpsc::sync_channel::<UiUpdate<std::io::Error, ()>>(1);
    tx.send(UiUpdate::RecoveryBell).unwrap();
    let out = BufferedUpdates::new(tx);
    for index in 0..CRITICAL_LIMIT {
        assert!(out.defer(critical(index as u64)).is_none());
    }
    let Seed {
        mut pending,
        mut batch,
    } = receipt_startup();
    batch.drain(&mut pending, &out);
    assert_eq!(pending.len(), BATCH_LIMIT);
    let (send, mut actions) = crate::action_channel::channel::<()>(1);
    send.try_send(UiAction::RenderWidth { width: 120 }).unwrap();
    send.try_send(UiAction::Quit).unwrap();
    assert!(matches!(actions.recv().await, Some(UiAction::Quit)));
    let result = {
        let shutdown = super::wait_for_shutdown_delivery_localized(
            &mut actions,
            &out,
            Duration::ZERO,
            async {
                batch.finish(&mut pending, &out).await;
                Ok(())
            },
            UiLanguage::En,
        );
        let choose_force = async {
            // Let the initial grace tick enqueue progress while the reserve is
            // full. Drain its predecessors without advancing the batch timer.
            tokio::time::sleep(Duration::from_millis(2)).await;
            for _ in 0..=CRITICAL_LIMIT + 1 {
                out.flush();
                let update = rx
                    .try_recv()
                    .expect("queued shutdown progress or predecessor");
                if matches!(
                    update,
                    UiUpdate::ShutdownProgress {
                        force_available: true,
                        ..
                    }
                ) {
                    send.try_send(UiAction::ForceQuit).unwrap();
                    return;
                }
                assert!(!matches!(
                    update,
                    UiUpdate::Shutdown | UiUpdate::Receipt { .. }
                ));
            }
            panic!("initial force choice was not delivered");
        };
        let deadline = Deadline::new("one explicit force with a full reserve");
        tokio::select! {
            (result, ()) = async { tokio::join!(shutdown, choose_force) } => result,
            () = tokio::time::sleep_until(deadline.at().into()) => panic!("force did not finish"),
        }
    };
    assert!(matches!(result, Err(super::ClientExit::Forced(_))));
    assert!(batch.active());
    assert!(!pending.is_empty());
}
