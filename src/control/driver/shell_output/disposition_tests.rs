//! The completion owner, not a receiver's lifetime, decides who hears a Run
//! shell end (#665).
use super::*;
use futures_util::FutureExt;

fn ended() -> CompletionResult {
    Err(ApiError::new(ErrorCode::InvalidState, "fixture completion"))
}
fn woken(nudge: &tokio::sync::Notify) -> bool {
    nudge.notified().now_or_never().is_some()
}

#[test]
fn a_background_shell_end_always_wakes_its_run() {
    let nudge = Arc::new(tokio::sync::Notify::new());
    let (owner, waiter) = RunCompletion::new(nudge.clone(), true);
    assert!(waiter.is_none());
    owner.deliver(ended());
    assert!(woken(&nudge));
}

#[test]
fn a_read_foreground_result_does_not_wake_the_run() {
    let nudge = Arc::new(tokio::sync::Notify::new());
    let (owner, waiter) = RunCompletion::new(nudge.clone(), false);
    let mut waiter = waiter.unwrap();
    owner.deliver(ended());
    assert!(waiter.completed().now_or_never().unwrap().unwrap().is_err());
    drop(waiter);
    assert!(!woken(&nudge));
}

#[test]
fn a_released_foreground_call_hands_its_end_to_the_run() {
    let nudge = Arc::new(tokio::sync::Notify::new());
    let (owner, waiter) = RunCompletion::new(nudge.clone(), false);
    drop(waiter);
    assert!(!woken(&nudge));
    owner.deliver(ended());
    assert!(woken(&nudge));
}

#[test]
fn a_result_delivered_while_the_waiter_releases_still_wakes_the_run() {
    let nudge = Arc::new(tokio::sync::Notify::new());
    let (owner, waiter) = RunCompletion::new(nudge.clone(), false);
    owner.deliver(ended());
    assert!(!woken(&nudge));
    drop(waiter);
    assert!(woken(&nudge));
}
