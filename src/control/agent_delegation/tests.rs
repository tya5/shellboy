use super::*;

fn claim() -> Claim {
    Claim {
        handler: "handler-1".into(),
        thread: "thread-1".into(),
        run: "run-1".into(),
        turn: "turn-1".into(),
        generation: 4,
        attempt: "attempt-1".into(),
    }
}

#[test]
fn interrupt_before_grant_has_nothing_to_drain() {
    let mut phase = Phase::Preparing;
    assert_eq!(phase.interrupt(), Interrupt::Stopped);
    assert_eq!(phase.grant("pull-1", claim()), Err(Refusal::Retired));
}

#[test]
fn a_lost_grant_replays_only_the_exact_pull_and_scope() {
    let mut phase = Phase::Preparing;
    let grant = claim();
    assert_eq!(phase.grant("pull-1", grant.clone()), Ok(Grant::New));
    assert_eq!(phase.grant("pull-1", grant.clone()), Ok(Grant::Replay));
    assert_eq!(phase.grant("pull-2", grant.clone()), Err(Refusal::Busy));
    let mut other = grant;
    other.handler = "handler-2".into();
    assert_eq!(phase.grant("pull-1", other), Err(Refusal::Mismatch));
}

#[test]
fn claimed_interrupt_fences_appends_and_success_until_exact_settlement() {
    let mut phase = Phase::Preparing;
    let grant = claim();
    phase.grant("pull-1", grant.clone()).unwrap();
    assert_eq!(phase.append(&grant), Ok(Append::Admit));
    assert_eq!(phase.interrupt(), Interrupt::Drain);
    assert_eq!(phase.grant("pull-1", grant.clone()), Ok(Grant::Cancelled));
    assert_eq!(phase.append(&grant), Ok(Append::Cancelled));
    assert_eq!(
        phase.finish(&grant, Outcome::Completed),
        Err(Refusal::Cancelled)
    );
    let mut wrong = grant.clone();
    wrong.generation += 1;
    assert_eq!(
        phase.finish(&wrong, Outcome::Cancelled),
        Err(Refusal::Mismatch)
    );
    assert_eq!(phase.finish(&grant, Outcome::Cancelled), Ok(Finish::Commit));
    phase.committed(Outcome::Cancelled);
    assert_eq!(phase.finish(&grant, Outcome::Cancelled), Ok(Finish::Replay));
    assert_eq!(phase.append(&grant), Err(Refusal::Retired));
}

#[test]
fn failed_finish_write_does_not_consume_the_completion_demand() {
    let mut phase = Phase::Preparing;
    let grant = claim();
    phase.grant("pull-1", grant.clone()).unwrap();
    assert_eq!(phase.finish(&grant, Outcome::Completed), Ok(Finish::Commit));
    // A failed durable write never calls committed.
    assert_eq!(phase.finish(&grant, Outcome::Completed), Ok(Finish::Commit));
    phase.committed(Outcome::Completed);
    assert_eq!(phase.finish(&grant, Outcome::Completed), Ok(Finish::Replay));
    assert_eq!(
        phase.finish(&grant, Outcome::Failed),
        Err(Refusal::Mismatch)
    );
}

#[test]
fn handler_exit_after_grant_is_not_native_termination_evidence() {
    let mut phase = Phase::Preparing;
    let grant = claim();
    phase.grant("pull-1", grant.clone()).unwrap();
    phase.handler_lost();
    assert_eq!(phase.append(&grant), Err(Refusal::Retired));
    assert_eq!(
        phase.finish(&grant, Outcome::Completed),
        Err(Refusal::Retired)
    );
    assert_eq!(
        phase.grant("pull-2", grant.clone()),
        Err(Refusal::UnconfirmedStop)
    );
    assert!(phase.confirm_terminated(&grant));
    assert_eq!(phase.grant("pull-2", grant), Err(Refusal::Retired));
}
