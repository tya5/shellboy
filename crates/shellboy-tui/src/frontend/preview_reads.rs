//! Untimed, bounded preview preparation in the existing frontend read workers.
use crate::{
    history_items::Preview,
    selected_preview::{Source, tool_preview},
};
use shellboy_protocol::startup::UiLanguage;

pub(super) async fn load<H: crate::host::Host>(
    owner: crate::selected_history::Owner<'_, H>,
    source: Source<'_>,
    limit: usize,
    language: UiLanguage,
) -> Result<Preview, String> {
    let page = crate::selected_preview::load(owner, source, limit)
        .await
        .map_err(|error| error.to_string())?;
    Ok(tool_preview(page, language))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod cancelled_reader_tests {
    use crate::history_items::{ItemKey, ItemState};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };
    use tokio::{
        sync::{Notify, Semaphore, oneshot},
        task::JoinSet,
    };
    #[tokio::test(start_paused = true)]
    async fn pending_reader_survives_virtual_delay_but_close_releases_its_slot_and_reopen_is_fresh()
    {
        let slots = Arc::new(Semaphore::new(1));
        let mut workers = JoinSet::new();
        let mut items = ItemState::default();
        let key = ItemKey::Node("one".into());
        let gate = Arc::new(Notify::new());
        let done = Arc::new(AtomicBool::new(false));
        items.request(&key, "outcome");
        let token = items.preview_cancel(&key).unwrap();
        let (entered, wait) = oneshot::channel();
        let (release, completed) = (gate.clone(), done.clone());
        assert!(crate::admission::spawn_read(
            &mut workers,
            &slots,
            &token,
            async move {
                entered.send(()).unwrap();
                release.notified().await;
                completed.store(true, Ordering::SeqCst);
            }
        ));
        wait.await.unwrap();
        tokio::time::advance(Duration::from_secs(2)).await;
        assert!(!done.load(Ordering::SeqCst));
        assert_eq!(slots.available_permits(), 0);
        items.cancel_request(&key);
        workers.join_next().await.unwrap().unwrap();
        assert_eq!(slots.available_permits(), 1);
        assert!(!done.load(Ordering::SeqCst));
        items.request(&key, "outcome");
        let token = items.preview_cancel(&key).unwrap();
        let (release, completed) = (gate.clone(), done.clone());
        assert!(crate::admission::spawn_read(
            &mut workers,
            &slots,
            &token,
            async move {
                release.notified().await;
                completed.store(true, Ordering::SeqCst);
            }
        ));
        gate.notify_one();
        workers.join_next().await.unwrap().unwrap();
        assert!(done.load(Ordering::SeqCst));
        assert_eq!(slots.available_permits(), 1);
    }
}
