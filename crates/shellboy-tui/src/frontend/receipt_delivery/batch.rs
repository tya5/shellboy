//! Bounded continuation of receipt projections, owned by the client loop.
use super::shellboy_tui::{
    pending_updates::UpdateTarget,
    queue_model::{BATCH_LIMIT, PendingReceipt},
    ui_update::{ReceiptStatus, UiUpdate},
    update_delivery::BufferedUpdates,
};
use std::{collections::HashMap, time::Duration};

const TURN_LIMIT: usize = 32;

#[derive(Default)]
pub(in super::super) struct Batch {
    receipts: std::vec::IntoIter<(String, ReceiptStatus)>,
}
impl Batch {
    pub(in super::super) fn new(receipts: Vec<(String, ReceiptStatus)>) -> Self {
        // The query receives at most BATCH_LIMIT IDs. Never truncate results.
        assert!(
            receipts.len() <= BATCH_LIMIT,
            "receipt query exceeded its input bound"
        );
        Self {
            receipts: receipts.into_iter(),
        }
    }
    pub(in super::super) fn active(&self) -> bool {
        !self.receipts.as_slice().is_empty()
    }
    pub(in super::super) fn drain<E: Send, F: Send>(
        &mut self,
        pending: &mut HashMap<String, PendingReceipt>,
        updates: &BufferedUpdates<E, F>,
    ) {
        if updates.closed() {
            self.receipts = Vec::new().into_iter();
            return;
        }
        for _ in 0..TURN_LIMIT {
            if !updates.main_slot() {
                break;
            }
            let Some((message, status)) = self.receipts.next() else {
                break;
            };
            let Some(receipt) = pending.get(&message) else {
                continue;
            };
            let draft = receipt.draft.clone();
            let revision = receipt.revision;
            let thread = receipt.thread.clone();
            // Held is an observed durable outcome, not the end of tracking.
            // A later explicit resume may admit this same original receipt.
            if status != ReceiptStatus::Held {
                pending.remove(&message);
            }
            // Main is the sole producer allowed into the last 32 slots. Its
            // synchronous capacity check + insertion cannot race another main
            // handler, and workers stop at 480. No await and no raw bypass.
            let rejected = updates.defer(UiUpdate::Receipt {
                draft_id: draft,
                revision,
                thread_id: Some(thread),
                status,
                message: None,
            });
            assert!(
                rejected.is_none(),
                "reserved main capacity was consumed concurrently"
            );
        }
    }
    pub(in super::super) async fn finish<E: Send, F: Send>(
        &mut self,
        pending: &mut HashMap<String, PendingReceipt>,
        updates: &BufferedUpdates<E, F>,
    ) {
        while self.active() && !updates.closed() {
            self.drain(pending, updates);
            if self.active() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }
}
