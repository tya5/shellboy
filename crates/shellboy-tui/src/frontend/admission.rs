//! Finite task permit lifetimes. Refusal targets and validation stay at dispatch.
use std::{future::Future, sync::Arc};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
pub fn spawn_read<F>(
    workers: &mut JoinSet<()>,
    slots: &Arc<Semaphore>,
    cancel: &CancellationToken,
    future: F,
) -> bool
where
    F: Future<Output = ()> + Send + 'static,
{
    let Ok(permit) = slots.clone().try_acquire_owned() else {
        return false;
    };
    let cancel = cancel.clone();
    workers.spawn(async move {
        let _permit = permit;
        tokio::select! {biased;_=cancel.cancelled()=>{},_=future=>{}}
    });
    true
}

pub fn spawn_work<F>(workers: &mut JoinSet<()>, permit: OwnedSemaphorePermit, future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    workers.spawn(async move {
        let _permit = permit;
        future.await;
    });
}
pub enum ReadClosed {
    Cancelled,
    Admission,
}

/// Cancellation takes priority both before admission and while the read owns its slot.
pub async fn run_read<T>(
    slots: Arc<Semaphore>,
    stop: &CancellationToken,
    closed: impl Future<Output = ()>,
    read: impl Future<Output = T>,
) -> Result<T, ReadClosed> {
    tokio::pin!(closed);
    let _permit = tokio::select! { biased;
        _ = stop.cancelled() => return Err(ReadClosed::Cancelled),
        _ = &mut closed => return Err(ReadClosed::Cancelled),
        permit = slots.acquire_owned() => permit.map_err(|_| ReadClosed::Admission)?,
    };
    tokio::select! { biased;
        _ = stop.cancelled() => Err(ReadClosed::Cancelled),
        _ = &mut closed => Err(ReadClosed::Cancelled),
        result = read => Ok(result),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn accepted_task_holds_its_slot_until_completion_or_abort() {
        let slots = Arc::new(Semaphore::new(1));
        let mut workers = JoinSet::new();
        let permit = slots.clone().try_acquire_owned().unwrap();
        spawn_work(&mut workers, permit, std::future::pending());
        assert!(slots.clone().try_acquire_owned().is_err());
        workers.abort_all();
        while workers.join_next().await.is_some() {}
        assert_eq!(slots.available_permits(), 1);
        let permit = slots.clone().try_acquire_owned().unwrap();
        spawn_work(&mut workers, permit, async {});
        workers.join_next().await.unwrap().unwrap();
        assert_eq!(slots.available_permits(), 1);
    }
}
