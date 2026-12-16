//! One bounded, ordered UI outbox shared by the frontend and its finite workers.
use crate::{
    action_channel::{ActionReceiver, recv_with_admission},
    pending_updates::{ADMISSION_LIMIT, CRITICAL_LIMIT, Pending, UpdateTarget, WORKER_LIMIT},
    ui_action::UiAction,
    ui_update::UiUpdate,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    time::Duration,
};
struct Delivery<E, F> {
    raw: SyncSender<UiUpdate<E, F>>,
    pending: Mutex<Pending<E, F>>,
    closed: AtomicBool,
    ready: tokio::sync::Notify,
}
pub struct BufferedUpdates<E, F> {
    delivery: Arc<Delivery<E, F>>,
    worker: bool,
}
// Cloning may cross a task boundary: it must never duplicate main reserve rights.
impl<E, F> Clone for BufferedUpdates<E, F> {
    fn clone(&self) -> Self {
        self.worker()
    }
}
impl<E, F> BufferedUpdates<E, F> {
    pub fn new(raw: SyncSender<UiUpdate<E, F>>) -> Self {
        Self {
            worker: false,
            delivery: Arc::new(Delivery {
                raw,
                pending: Mutex::new(Pending::default()),
                closed: AtomicBool::new(false),
                ready: tokio::sync::Notify::new(),
            }),
        }
    }
    /// All producers share the same order and finite outbox; no raw bypass.
    pub fn worker(&self) -> Self {
        Self {
            delivery: self.delivery.clone(),
            worker: true,
        }
    }
    /// A main-loop handler emits at most two critical updates. Workers cannot
    /// consume the reserve between this check and those nonblocking insertions.
    pub fn main_ready(&self) -> bool {
        self.delivery
            .pending
            .lock()
            .expect("UI delivery lock")
            .critical_len()
            <= WORKER_LIMIT
    }
    pub fn main_slot(&self) -> bool {
        self.delivery
            .pending
            .lock()
            .expect("UI delivery lock")
            .critical_len()
            < CRITICAL_LIMIT
    }
    /// Notify keeps one wake permit if a worker enqueues before select polls.
    pub async fn notified(&self) {
        self.delivery.ready.notified().await;
    }
    pub fn backpressured(&self) -> bool {
        self.delivery
            .pending
            .lock()
            .expect("UI delivery lock")
            .critical_len()
            >= ADMISSION_LIMIT
    }
    pub fn pending(&self) -> bool {
        let q = self.delivery.pending.lock().expect("UI delivery lock");
        !q.is_empty()
    }
    pub fn closed(&self) -> bool {
        self.delivery.closed.load(Ordering::Relaxed)
    }
    pub async fn drain<C>(&self, actions: &mut ActionReceiver<C>) -> bool {
        while self.pending() && !self.closed() {
            self.flush();
            if !self.pending() || self.closed() {
                break;
            }
            tokio::select! {
                _=tokio::time::sleep(Duration::from_millis(5))=>{},
                action=recv_with_admission(actions, false)=> {
                    if matches!(action,Some(UiAction::ForceQuit)) {return true;}
                    if action.is_none() {return true;}
                }
            }
        }
        false
    }
    pub fn flush(&self) {
        let mut q = self.delivery.pending.lock().expect("UI delivery lock");
        q.flush(&self.delivery.raw, &self.delivery.closed);
    }
}
impl<E: Send, F: Send> UpdateTarget<E, F> for BufferedUpdates<E, F> {
    fn flush_pending(&self) {
        self.flush();
    }
    #[allow(clippy::result_large_err)] // Preserve ownership on bounded-channel rejection, without allocation.
    fn try_send(
        &self,
        value: UiUpdate<E, F>,
    ) -> Result<(), std::sync::mpsc::TrySendError<UiUpdate<E, F>>> {
        use std::sync::mpsc::TrySendError;
        if self.closed() {
            return Err(TrySendError::Disconnected(value));
        }
        let mut q = self.delivery.pending.lock().expect("UI delivery lock");
        q.try_send(
            &self.delivery.raw,
            &self.delivery.closed,
            &self.delivery.ready,
            self.worker,
            value,
        )
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pending_updates::update, ui_update::ThreadDeletionReply};
    use shellboy_protocol::command_args::ThreadDeleteArgs;
    type TestUpdate = UiUpdate<(), ()>;
    fn critical(request_id: u64) -> TestUpdate {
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

    #[test]
    #[allow(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "Supplies the output marker timestamp carried as data under delivery pressure"
    )]
    fn live_display_pressure_coalesces_without_consuming_critical_delivery_slots() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let updates = BufferedUpdates::new(tx);
        for revision in 1..=1000 {
            assert!(
                updates
                    .defer(UiUpdate::LiveWorkObserved {
                        thread_id: "t".into(),
                        generation: 1,
                        revision,
                        markers: vec![("e".into(), std::time::Instant::now())]
                    })
                    .is_none()
            );
            assert!(
                updates
                    .defer(UiUpdate::LiveWorkPreview {
                        thread_id: "t".into(),
                        generation: 1,
                        revision,
                        execution_id: "e".into(),
                        result: Ok(crate::selected_preview::LiveOutputPreview {
                            stdout: revision.to_string(),
                            stderr: String::new(),
                            decode_uncertain: false,
                            skipped: false,
                            complete: false
                        })
                    })
                    .is_none()
            );
        }
        assert!(updates.main_ready());
        rx.recv().unwrap();
        updates.flush_pending();
        assert!(matches!(
            rx.recv().unwrap(),
            UiUpdate::LiveWorkObserved { revision: 1000, .. }
        ));
        updates.flush_pending();
        assert!(
            matches!(rx.recv().unwrap(),UiUpdate::LiveWorkPreview {revision:1000,result:Ok(preview),..} if preview.stdout=="1000")
        );
    }

    #[test]
    fn cloned_main_handle_cannot_consume_the_main_reserve() {
        let (tx, _rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let main = BufferedUpdates::new(tx);
        let cloned = main.clone();
        for n in 0..WORKER_LIMIT {
            assert!(cloned.defer(critical(n as u64)).is_none());
        }
        assert!(cloned.defer(critical(9999)).is_some());
        for n in WORKER_LIMIT..CRITICAL_LIMIT {
            assert!(main.defer(critical(n as u64)).is_none());
        }
    }

    #[test]
    fn latest_status_coalesces_but_ordered_results_and_capacity_are_preserved() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        for n in 0..1000 {
            assert!(
                out.defer(UiUpdate::Status {
                    thread_id: None,
                    text: n.to_string()
                })
                .is_none()
            );
        }
        for n in 0..CRITICAL_LIMIT {
            assert!(
                out.defer(UiUpdate::ThreadDeletion {
                    request_id: n as u64,
                    args: ThreadDeleteArgs {
                        preview_marker: None,
                        thread_id: "t".into(),
                        descendants: false
                    },
                    execute: true,
                    result: Ok(ThreadDeletionReply::Deleted(vec!["t".into()]))
                })
                .is_none()
            );
        }
        assert!(out.backpressured());
        let retained = out.defer(UiUpdate::Shutdown);
        assert!(matches!(retained, Some(UiUpdate::Shutdown)));
        rx.recv().unwrap();
        out.flush();
        assert!(matches!(rx.recv().unwrap(),UiUpdate::Status{text,..} if text=="999"));
        for n in 0..CRITICAL_LIMIT {
            out.flush();
            assert!(
                matches!(rx.recv().unwrap(),UiUpdate::ThreadDeletion{request_id,..}if request_id==n as u64)
            );
        }
        assert!(!out.pending());
    }

    #[test]
    fn ui_disconnect_releases_all_queued_values_and_closes_delivery() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        out.defer(UiUpdate::Shutdown);
        drop(rx);
        out.flush();
        assert!(out.closed());
        assert!(!out.pending());
    }

    #[tokio::test]
    async fn worker_completion_cannot_be_followed_by_older_preparing_status() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        update(
            &out,
            UiUpdate::Status {
                thread_id: None,
                text: "preparing".into(),
            },
        )
        .await;
        let worker = out.worker();
        let task = tokio::spawn(async move {
            update(
                &worker,
                UiUpdate::Status {
                    thread_id: None,
                    text: "completed".into(),
                },
            )
            .await;
            update(&worker, UiUpdate::Shutdown).await;
        });
        task.await.unwrap();
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        out.flush();
        assert!(
            matches!(rx.try_recv().unwrap(), UiUpdate::Status {text,..} if text == "completed")
        );
        out.flush();
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::Shutdown));
        assert!(!out.pending());
    }

    #[tokio::test]
    async fn full_outbox_retry_never_overtakes_older_critical_results() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        for n in 0..CRITICAL_LIMIT {
            assert!(
                out.defer(UiUpdate::ThreadDeletion {
                    request_id: n as u64,
                    args: ThreadDeleteArgs {
                        preview_marker: None,
                        thread_id: "t".into(),
                        descendants: false
                    },
                    execute: true,
                    result: Ok(ThreadDeletionReply::Deleted(vec!["t".into()])),
                })
                .is_none()
            );
        }
        let producer = out.clone();
        let task = tokio::spawn(async move {
            update(&producer, UiUpdate::Shutdown).await;
        });
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        for n in 0..CRITICAL_LIMIT {
            out.flush();
            assert!(
                matches!(rx.try_recv().unwrap(), UiUpdate::ThreadDeletion {request_id,..} if request_id == n as u64)
            );
            tokio::task::yield_now().await;
        }
        task.await.unwrap();
        out.flush();
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::Shutdown));
    }

    #[tokio::test]
    async fn final_ui_drain_honors_force_without_starting_another_grace() {
        let (tx, _rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        out.defer(UiUpdate::Shutdown);
        let (actions, mut receiver) = crate::action_channel::channel::<()>(1);
        actions.try_send(UiAction::ForceQuit).unwrap();
        assert!(out.drain(&mut receiver).await);
        assert!(out.pending()); // An explicit forced exit may abandon undelivered UI values.
    }

    #[tokio::test]
    async fn worker_enqueue_wakes_an_idle_select_with_flush_initially_disabled() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TestUpdate>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        let worker = out.worker();
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let bridge = tokio::spawn(async move {
            let pending = out.pending();
            assert!(!pending);
            entered.send(()).unwrap();
            out.notified().await;
            out.flush();
        });
        waiting.await.unwrap();
        // The raw queue is still full, so the worker must use the empty outbox.
        update(&worker, UiUpdate::Shutdown).await;
        assert!(worker.pending());
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        bridge.await.unwrap();
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::Shutdown));
        assert!(!worker.pending());
    }
}
