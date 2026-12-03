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
    #[cfg(feature = "frontend-test-support")]
    observed_attempt: tokio::sync::Notify,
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
                #[cfg(feature = "frontend-test-support")]
                observed_attempt: tokio::sync::Notify::new(),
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
    #[cfg(feature = "frontend-test-support")]
    pub fn observed_attempt(&self) -> &tokio::sync::Notify {
        &self.delivery.observed_attempt
    }
    #[cfg(feature = "frontend-test-support")]
    pub fn inspect_pending<R>(&self, inspect: impl FnOnce(&Pending<E, F>) -> R) -> R {
        inspect(&self.delivery.pending.lock().unwrap())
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
        #[cfg(feature = "frontend-test-support")]
        let _observed_attempt = {
            struct WakeOnReturn<'a>(&'a tokio::sync::Notify);
            impl Drop for WakeOnReturn<'_> {
                fn drop(&mut self) {
                    self.0.notify_waiters();
                }
            }
            WakeOnReturn(&self.delivery.observed_attempt)
        };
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
