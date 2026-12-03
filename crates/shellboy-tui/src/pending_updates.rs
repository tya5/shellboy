//! Pending updates for the terminal client's bounded, ordered outbox.
use crate::ui_update::UiUpdate;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TrySendError},
    },
};
use tokio::sync::Notify;
pub const CRITICAL_LIMIT: usize = 512;
pub const MAIN_RESERVE: usize = 32;
pub const WORKER_LIMIT: usize = CRITICAL_LIMIT - MAIN_RESERVE;
pub const ADMISSION_LIMIT: usize = 128;
const LATEST_LIMIT: usize = 128;
struct Item<E, F> {
    sequence: u64,
    value: UiUpdate<E, F>,
}
pub struct Pending<E, F> {
    sequence: u64,
    critical: VecDeque<Item<E, F>>,
    latest: BTreeMap<String, Item<E, F>>,
}
impl<E, F> Default for Pending<E, F> {
    fn default() -> Self {
        Self {
            sequence: 0,
            critical: VecDeque::new(),
            latest: BTreeMap::new(),
        }
    }
}
impl<E, F> Pending<E, F> {
    pub fn critical_len(&self) -> usize {
        self.critical.len()
    }
    pub fn latest_values(&self) -> impl ExactSizeIterator<Item = &UiUpdate<E, F>> {
        self.latest.values().map(|item| &item.value)
    }
    pub fn is_empty(&self) -> bool {
        self.critical.is_empty() && self.latest.is_empty()
    }
    pub fn flush(&mut self, raw: &SyncSender<UiUpdate<E, F>>, closed: &AtomicBool) {
        for _ in 0..32 {
            let oldest = self
                .latest
                .iter()
                .min_by_key(|(_, item)| item.sequence)
                .map(|(key, item)| (key.clone(), item.sequence));
            let key = oldest
                .filter(|(_, sequence)| {
                    self.critical
                        .front()
                        .is_none_or(|front| *sequence < front.sequence)
                })
                .map(|(key, _)| key);
            let item = if let Some(key) = &key {
                self.latest.remove(key)
            } else {
                self.critical.pop_front()
            };
            let Some(mut item) = item else {
                break;
            };
            match raw.try_send(item.value) {
                Ok(()) => {}
                Err(std::sync::mpsc::TrySendError::Full(value)) => {
                    item.value = value;
                    if let Some(key) = key {
                        self.latest.insert(key, item);
                    } else {
                        self.critical.push_front(item);
                    }
                    break;
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    closed.store(true, Ordering::Relaxed);
                    self.latest.clear();
                    self.critical.clear();
                    break;
                }
            }
        }
    }
    #[allow(clippy::result_large_err)] // Preserve ownership on bounded-channel rejection, without allocation.
    pub fn try_send(
        &mut self,
        raw: &SyncSender<UiUpdate<E, F>>,
        closed: &AtomicBool,
        ready: &Notify,
        worker: bool,
        value: UiUpdate<E, F>,
    ) -> Result<(), TrySendError<UiUpdate<E, F>>> {
        let was_empty = self.critical.is_empty() && self.latest.is_empty();
        let value = if was_empty {
            match raw.try_send(value) {
                Ok(()) => return Ok(()),
                Err(std::sync::mpsc::TrySendError::Disconnected(value)) => {
                    closed.store(true, Ordering::Relaxed);
                    return Err(TrySendError::Disconnected(value));
                }
                Err(std::sync::mpsc::TrySendError::Full(value)) => value,
            }
        } else {
            value
        };
        if let Some(key) = latest_key(&value) {
            if !self.latest.contains_key(&key)
                && self.latest.len() >= LATEST_LIMIT
                && let Some(old) = self
                    .latest
                    .iter()
                    .filter(|(key, _)| key.as_str() != "confirmation-sources-changed")
                    .min_by_key(|(_, item)| item.sequence)
                    .map(|(key, _)| key.clone())
            {
                self.latest.remove(&old);
            }
            self.sequence = self.sequence.wrapping_add(1);
            let sequence = self.sequence;
            self.latest.insert(key, Item { sequence, value });
            if was_empty {
                ready.notify_one();
            }
            Ok(())
        } else if self.critical.len() < if worker { WORKER_LIMIT } else { CRITICAL_LIMIT } {
            self.sequence = self.sequence.wrapping_add(1);
            let sequence = self.sequence;
            self.critical.push_back(Item { sequence, value });
            if was_empty {
                ready.notify_one();
            }
            Ok(())
        } else {
            // Reserve exhaustion cannot discard a receipt or report success.
            // The producer retries through this outbox after flushing older items.
            Err(TrySendError::Full(value))
        }
    }
}
fn latest_key<E, F>(value: &UiUpdate<E, F>) -> Option<String> {
    Some(match value {
        UiUpdate::ProgramStatus(_) => "program_status".into(),
        UiUpdate::Status { thread_id, .. } => format!("status:{thread_id:?}"),
        UiUpdate::DraftStatus { draft_id, .. } => format!("draft:{draft_id}"),
        UiUpdate::Progress { thread_id, .. } => format!("progress:{thread_id}"),
        UiUpdate::LiveWorkObserved {
            thread_id,
            generation,
            ..
        } => format!("live-markers:{thread_id}:{generation}"),
        UiUpdate::LiveWorkPreview {
            thread_id,
            generation,
            ..
        } => format!("live-preview:{thread_id}:{generation}"),
        UiUpdate::ModelReceive {
            thread_id,
            generation,
            ..
        } => format!("receive:{thread_id}:{generation}"),
        UiUpdate::Activity {
            thread_id,
            generation,
            ..
        }
        | UiUpdate::ActivityUnavailable {
            thread_id,
            generation,
            ..
        } => format!("activity:{thread_id}:{generation}"),
        UiUpdate::RecoveryBell => "bell".into(),
        UiUpdate::ShutdownProgress { .. } => "shutdown-progress".into(),
        _ => return None,
    })
}

pub trait UpdateTarget<E, F>: Sync {
    #[allow(clippy::result_large_err)] // Preserve ownership on bounded-channel rejection, without allocation.
    fn try_send(
        &self,
        value: UiUpdate<E, F>,
    ) -> Result<(), std::sync::mpsc::TrySendError<UiUpdate<E, F>>>;
    fn flush_pending(&self) {}
    /// None means buffered/delivered, Some retains ownership for lossless retry.
    fn defer(&self, value: UiUpdate<E, F>) -> Option<UiUpdate<E, F>> {
        match self.try_send(value) {
            Ok(()) | Err(std::sync::mpsc::TrySendError::Disconnected(_)) => None,
            Err(std::sync::mpsc::TrySendError::Full(value)) => Some(value),
        }
    }
}
impl<E: Send, F: Send> UpdateTarget<E, F> for SyncSender<UiUpdate<E, F>> {
    #[allow(clippy::result_large_err)] // Preserve ownership on bounded-channel rejection, without allocation.
    fn try_send(
        &self,
        value: UiUpdate<E, F>,
    ) -> Result<(), std::sync::mpsc::TrySendError<UiUpdate<E, F>>> {
        SyncSender::try_send(self, value)
    }
}
pub async fn update<E, F>(sender: &(impl UpdateTarget<E, F> + ?Sized), mut value: UiUpdate<E, F>) {
    loop {
        let Some(next) = sender.defer(value) else {
            return;
        };
        value = next;
        sender.flush_pending();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}
