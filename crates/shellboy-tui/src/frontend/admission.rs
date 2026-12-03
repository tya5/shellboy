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

    #[tokio::test]
    async fn newer_admitted_command_supersedes_an_overlapping_report() {
        use crate::{frontend::management_state::Management, test_deadline::Deadline};
        use std::sync::mpsc;
        use tokio::sync::oneshot;

        async fn receive<T: Send + 'static>(deadline: &Deadline, signal: mpsc::Receiver<T>) -> T {
            let deadline = deadline.clone();
            tokio::task::spawn_blocking(move || deadline.receive(&signal).unwrap())
                .await
                .unwrap()
        }

        let deadline = Deadline::new("overlapping management commands");
        let slots = Arc::new(Semaphore::new(2));
        let mut workers = JoinSet::new();
        let mut management = Management::default();
        let mut gates = Vec::new();
        for _ in 0..2 {
            let permit = slots.clone().try_acquire_owned().unwrap();
            let generation = management.next_generation();
            let (started, running) = mpsc::channel();
            let (release, held) = oneshot::channel();
            let (complete, result) = mpsc::channel();
            spawn_work(&mut workers, permit, async move {
                started.send(()).unwrap();
                held.await.unwrap();
                complete.send(generation).unwrap();
            });
            receive(&deadline, running).await;
            gates.push((release, result));
        }
        assert!(slots.try_acquire().is_err());
        for (index, (release, result)) in gates.into_iter().enumerate() {
            release.send(()).unwrap();
            let generation = receive(&deadline, result).await;
            assert_eq!(management.accepts(generation), index == 1);
        }
        for _ in 0..2 {
            workers.join_next().await.unwrap().unwrap();
        }
        assert_eq!(slots.available_permits(), 2);
    }
}
