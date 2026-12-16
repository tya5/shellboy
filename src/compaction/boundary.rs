//! Temporary release of an existing Thread boundary while admission waits.
use std::future::Future;
use tokio::sync::{Mutex, MutexGuard};
use tokio_util::sync::CancellationToken;

#[derive(Debug)]
pub(crate) enum PauseError {
    Cancelled,
}

pub(crate) enum WaitCancellation {
    Interruptible,
    Owned,
}

pub(crate) struct Boundary<'a> {
    mutex: &'a Mutex<()>,
    guard: Option<MutexGuard<'a, ()>>,
}
impl<'a> Boundary<'a> {
    pub(crate) fn new(mutex: &'a Mutex<()>, guard: MutexGuard<'a, ()>) -> Self {
        Self {
            mutex,
            guard: Some(guard),
        }
    }
    pub(crate) async fn pause<T>(
        &mut self,
        cancel: &CancellationToken,
        mode: WaitCancellation,
        wait: impl Future<Output = T>,
    ) -> Result<T, PauseError> {
        drop(self.guard.take());
        let outcome = match mode {
            WaitCancellation::Interruptible => {
                tokio::select! { biased; _ = cancel.cancelled() => return Err(PauseError::Cancelled), outcome = wait => outcome }
            }
            // The wait must finish cleanup before this boundary can be reacquired.
            WaitCancellation::Owned => wait.await,
        };
        let guard = tokio::select! { biased; _ = cancel.cancelled() => return Err(PauseError::Cancelled), guard = self.mutex.lock() => guard };
        self.guard = Some(guard);
        Ok(outcome)
    }
    pub(crate) fn is_held(&self) -> bool {
        self.guard.is_some()
    }
    pub(crate) fn into_guard(self) -> Option<MutexGuard<'a, ()>> {
        self.guard
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pause_releases_boundary_then_reacquires_before_return() {
        let mutex = Mutex::new(());
        let mut boundary = Boundary::new(&mutex, mutex.lock().await);
        let cancel = CancellationToken::new();
        let (release, released) = tokio::sync::oneshot::channel();
        {
            let pause = boundary.pause(&cancel, WaitCancellation::Interruptible, async {
                released.await.unwrap();
                42
            });
            tokio::pin!(pause);
            assert!(futures_util::poll!(&mut pause).is_pending());
            let other = mutex
                .try_lock()
                .expect("admission wait must release boundary");
            release.send(()).unwrap();
            assert!(
                futures_util::poll!(&mut pause).is_pending(),
                "boundary must be reacquired first"
            );
            drop(other);
            assert_eq!(
                crate::test_watchdog::watchdog("boundary reacquisition", pause)
                    .await
                    .unwrap()
                    .unwrap(),
                42
            );
        }
        assert!(boundary.into_guard().is_some());
    }

    #[tokio::test]
    async fn cancellation_during_reacquire_does_not_wait_for_the_boundary() {
        let mutex = Mutex::new(());
        let mut boundary = Boundary::new(&mutex, mutex.lock().await);
        let cancel = CancellationToken::new();
        let (release, released) = tokio::sync::oneshot::channel();
        {
            let pause = boundary.pause(&cancel, WaitCancellation::Interruptible, async {
                released.await.unwrap();
            });
            tokio::pin!(pause);
            assert!(futures_util::poll!(&mut pause).is_pending());
            let held = mutex.try_lock().unwrap();
            release.send(()).unwrap();
            assert!(futures_util::poll!(&mut pause).is_pending());
            cancel.cancel();
            assert!(matches!(
                crate::test_watchdog::watchdog("cancel held boundary", pause)
                    .await
                    .unwrap(),
                Err(PauseError::Cancelled)
            ));
            drop(held);
        }
        assert!(boundary.into_guard().is_none());
    }
    #[tokio::test]
    async fn cancelled_pause_leaves_boundary_unheld() {
        let mutex = Mutex::new(());
        let mut boundary = Boundary::new(&mutex, mutex.lock().await);
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            boundary
                .pause(
                    &cancel,
                    WaitCancellation::Interruptible,
                    std::future::pending::<()>()
                )
                .await
                .is_err()
        );
        assert!(boundary.into_guard().is_none());
        assert!(mutex.try_lock().is_ok());
    }
}
