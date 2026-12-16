// Included by the lib test harness and each integration-test binary.
use std::{future::Future, panic::Location, time::Duration};

#[path = "deadline.rs"]
pub mod deadline;

pub use deadline::WATCHDOG;

/// Deadlock protection only. Callers still decide success from the returned facts.
#[track_caller]
#[allow(
    clippy::disallowed_methods,
    reason = "Shared async hang watchdog; completion is the fixture future"
)]
pub fn watchdog<F: Future>(
    waiting_for: &'static str,
    future: F,
) -> impl Future<Output = Result<F::Output, tokio::time::error::Elapsed>> {
    let caller = Location::caller();
    async move {
        let result = tokio::time::timeout(WATCHDOG, future).await;
        if result.is_err() {
            eprintln!(
                "test watchdog: waiting for {waiting_for} at {}:{}; inspect saved progress diagnostics (not a latency guarantee)",
                caller.file(),
                caller.line()
            );
        }
        result
    }
}

/// Observe state until it reports a value. The interval throttles reads; only
/// the observation can succeed, and the ordinary suite watchdog still bounds it.
#[allow(dead_code)]
#[track_caller]
pub fn wait_for_condition<T>(
    waiting_for: &'static str,
    mut observe: impl AsyncFnMut() -> Option<T>,
) -> impl Future<Output = Result<T, tokio::time::error::Elapsed>> {
    watchdog(waiting_for, async move {
        loop {
            if let Some(value) = observe().await {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
}

#[cfg(unix)]
#[allow(dead_code)] // The library also includes these shared test helpers.
#[derive(Clone, Copy)]
pub enum NativeAbsence {
    Process(i32),
    Group(i32),
}

/// #701: kernel exit notification is not proof of native absence.
#[cfg(unix)]
#[allow(dead_code)]
#[track_caller]
pub fn observe_process_disappearance(
    targets: impl IntoIterator<Item = NativeAbsence>,
) -> impl Future<Output = Result<(), tokio::time::error::Elapsed>> {
    let targets: Vec<_> = targets
        .into_iter()
        .map(|target| match target {
            NativeAbsence::Process(pid) => {
                assert!(pid > 0);
                pid
            }
            NativeAbsence::Group(pgid) => {
                assert!(pgid > 1);
                -pgid
            }
        })
        .collect();
    assert!(!targets.is_empty());
    watchdog("native processes are absent (#701)", async move {
        while !targets.iter().all(|&id| unsafe { libc::kill(id, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
        {
            tokio::task::yield_now().await;
        }
    })
}

#[allow(dead_code)]
#[track_caller]
#[allow(
    clippy::disallowed_methods,
    reason = "Shared synchronous hang watchdog; completion is the channel receive"
)]
pub fn blocking_recv<T>(
    waiting_for: &'static str,
    receiver: &std::sync::mpsc::Receiver<T>,
) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
    let result = receiver.recv_timeout(WATCHDOG);
    if result.is_err() {
        eprintln!(
            "test watchdog/channel closed: waiting for {waiting_for} at {}",
            Location::caller()
        );
    }
    result
}

/// Wait for a concrete channel state using the caller's unchanged safety budget.
/// The supported frontend fixtures use a multi-thread Tokio runtime.
#[allow(dead_code)]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Retains one caller-supplied hang budget across event receives"
)]
pub async fn receive_until<T, R>(
    waiting_for: &'static str,
    receiver: &std::sync::mpsc::Receiver<T>,
    budget: Duration,
    mut select: impl FnMut(T) -> Option<R>,
) -> R {
    let deadline = std::time::Instant::now() + budget;
    let mut observed = 0usize;
    loop {
        let value = tokio::task::block_in_place(|| {
            receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        })
        .unwrap_or_else(|error| panic!("{waiting_for}: {error}; observed {observed} updates"));
        observed += 1;
        if let Some(result) = select(value) {
            return result;
        }
    }
}

/// Keep the bounded UI consumer alive until the real frontend task terminates.
/// The caller keeps its existing timeout; no delay or time-success test lives here.
#[allow(dead_code)]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Retains one caller-supplied hang budget while draining completion events"
)]
pub async fn drain_to_completion<T, R>(
    task: tokio::task::JoinHandle<R>,
    receiver: &std::sync::mpsc::Receiver<T>,
    budget: Duration,
) -> Result<R, tokio::task::JoinError> {
    let deadline = std::time::Instant::now() + budget;
    loop {
        if task.is_finished() {
            return task.await;
        }
        // The frontend owns its producers; normal termination closes the channel.
        let received = tokio::task::block_in_place(|| {
            receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        });
        match received {
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return task.await,
            Err(error) => panic!("frontend delivery completion: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_only_guard_budget_is_sixty_seconds() {
        assert_eq!(WATCHDOG.as_secs(), 60);
    }
    #[tokio::test(start_paused = true)]
    async fn condition_returns_the_observed_value() {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let waiting = wait_for_condition("receipt published", async || rx.try_recv().ok());
        tokio::pin!(waiting);
        assert!(futures_util::poll!(&mut waiting).is_pending());
        tx.send(41).unwrap();
        assert_eq!(waiting.await.unwrap(), 41);
    }

    #[tokio::test(start_paused = true)]
    async fn shared_guard_expires_only_on_the_controlled_clock() {
        let future = watchdog(
            "deliberately pending virtual fixture",
            std::future::pending::<()>(),
        );
        tokio::pin!(future);
        assert!(futures_util::poll!(&mut future).is_pending());
        tokio::time::advance(WATCHDOG - Duration::from_nanos(1)).await;
        assert!(futures_util::poll!(&mut future).is_pending());
        tokio::time::advance(Duration::from_nanos(1)).await;
        assert!(future.await.is_err());
    }
    #[tokio::test]
    async fn shared_guard_preserves_ready_success_and_failure_facts() {
        assert_eq!(
            watchdog("ready value", std::future::ready(41))
                .await
                .unwrap(),
            41
        );
        assert_eq!(
            watchdog(
                "domain failure",
                std::future::ready(Err::<(), _>("saved fact"))
            )
            .await
            .unwrap(),
            Err("saved fact")
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn state_receiver_observes_the_matching_fact_not_a_poll_count() {
        let (send, receive) = std::sync::mpsc::sync_channel(4);
        for value in [1, 2, 3] {
            send.send(value).unwrap();
        }
        let result = receive_until("third fact", &receive, Duration::from_secs(5), |value| {
            (value == 3).then_some(value)
        })
        .await;
        assert_eq!(result, 3);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn shutdown_consumer_drains_bounded_late_results_until_producer_exits() {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        send.send(0).unwrap();
        let producer = tokio::task::spawn_blocking(move || {
            for value in 1..=3 {
                send.send(value).unwrap();
            }
            3
        });
        let result = watchdog(
            "bounded producer completion",
            drain_to_completion(producer, &receive, WATCHDOG),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result, 3);
    }
}
