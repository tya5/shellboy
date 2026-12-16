//! Private witnesses for terminal delivery and post-commit cancellation.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use super::*;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::pending_updates::CRITICAL_LIMIT;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod shutdown_delivery_tests {
    use super::*;
    use crate::test_deadline::Deadline;
    use crate::ui_update::ThreadDeletionReply;

    fn shutdown_critical(request_id: u64) -> UiUpdate<std::io::Error, ()> {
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

    #[tokio::test]
    async fn completed_owned_shutdown_honors_one_force_while_terminal_marker_is_retained() {
        for failed in [false, true] {
            let (tx, _rx) = std::sync::mpsc::sync_channel::<UiUpdate<std::io::Error, ()>>(1);
            tx.send(UiUpdate::RecoveryBell).unwrap();
            let out = BufferedUpdates::new(tx);
            for n in 0..CRITICAL_LIMIT {
                assert!(out.defer(shutdown_critical(n as u64)).is_none());
            }
            let (sender, mut actions) = crate::action_channel::channel::<()>(1);
            sender.try_send(UiAction::ForceQuit).unwrap();
            let result = if failed {
                Err(std::io::Error::other("synthetic shutdown error"))
            } else {
                Ok(())
            };
            // Owned work is already done; final presentation cannot restart its
            // grace or consume this explicit force without acting on it.
            let deadline = Deadline::new("force while terminal marker is retained");
            let exit = tokio::select! {
                exit = wait_for_shutdown_delivery_localized(
                    &mut actions,
                    &out,
                    Duration::from_secs(60),
                    async { result },
                    UiLanguage::En,
                ) => exit,
                () = tokio::time::sleep_until(deadline.at().into()) => panic!("force must finish before grace"),
            };
            assert!(matches!(exit, Err(ClientExit::Forced(_))));
        }
    }
    #[tokio::test]
    async fn completed_shutdown_terminal_marker_remains_after_all_older_results() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<UiUpdate<std::io::Error, ()>>(1);
        tx.send(UiUpdate::RecoveryBell).unwrap();
        let out = BufferedUpdates::new(tx);
        for n in 0..CRITICAL_LIMIT {
            assert!(out.defer(shutdown_critical(n as u64)).is_none());
        }
        let (_sender, mut actions) = crate::action_channel::channel::<()>(1);
        let producer = out.clone();
        let task = tokio::spawn(async move {
            wait_for_shutdown_delivery_localized(
                &mut actions,
                &producer,
                Duration::from_secs(60),
                async { Ok(()) },
                UiLanguage::En,
            )
            .await
        });
        tokio::task::yield_now().await;
        assert!(!task.is_finished());
        assert!(matches!(rx.try_recv().unwrap(), UiUpdate::RecoveryBell));
        let mut count = 0;
        let deadline = Deadline::new("terminal marker follows all older results");
        loop {
            deadline.check();
            // The first resumed transfer must be made by shutdown itself.
            // Thereafter release the synthetic one-slot channel explicitly;
            // FIFO assertions must not require 512 OS timer wakeups in 5s.
            if count > 0 {
                out.flush();
            }
            if let Ok(value) = rx.try_recv() {
                match value {
                    UiUpdate::ThreadDeletion { request_id, .. } => {
                        assert_eq!(request_id, count);
                        count += 1;
                    }
                    UiUpdate::Shutdown => {
                        assert_eq!(count, CRITICAL_LIMIT as u64);
                        break;
                    }
                    _ => panic!("unexpected terminal update"),
                }
            }
            tokio::task::yield_now().await;
        }
        assert!(task.await.unwrap().is_ok());
        assert!(!out.pending());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod stalled_send_projection_tests {
    use super::*;
    use std::task::{Context, Poll, Waker};

    #[tokio::test]
    async fn shutdown_releases_a_pending_post_commit_projection_without_polling_new_work() {
        let stop = CancellationToken::new();
        let projection = post_commit_projection(&stop, std::future::pending::<Result<(), ()>>());
        tokio::pin!(projection);
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(projection.as_mut().poll(&mut context), Poll::Pending);
        stop.cancel();
        assert_eq!(projection.as_mut().poll(&mut context), Poll::Ready(None));
        let polled = std::sync::atomic::AtomicBool::new(false);
        assert!(
            post_commit_projection(&stop, async {
                polled.store(true, Ordering::SeqCst);
                Ok::<_, ()>(())
            })
            .await
            .is_none()
        );
        assert!(!polled.load(Ordering::SeqCst));
    }
}
