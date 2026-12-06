//! Claim transition rules. Apply commits only after the ordinary Core write succeeds.

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Claim {
    handler: String,
    thread: String,
    run: String,
    turn: String,
    generation: u64,
    attempt: String,
}

struct Granted {
    pull: String,
    claim: Claim,
}

enum Phase {
    Preparing,
    Running(Granted),
    Cancelling(Granted),
    Unconfirmed(Granted),
    Settled(Granted, Outcome),
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Outcome {
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Eq, PartialEq)]
enum Grant {
    New,
    Replay,
    Cancelled,
    Settled(Outcome),
}

#[derive(Debug, Eq, PartialEq)]
enum Append {
    Admit,
    Cancelled,
}

#[derive(Debug, Eq, PartialEq)]
enum Finish {
    Commit,
    Replay,
}

#[derive(Debug, Eq, PartialEq)]
enum Interrupt {
    Stopped,
    Drain,
    Unchanged,
}

#[derive(Debug, Eq, PartialEq)]
enum Refusal {
    NotGranted,
    Busy,
    Mismatch,
    Cancelled,
    Retired,
    UnconfirmedStop,
}

impl Phase {
    fn grant(&mut self, pull: &str, claim: Claim) -> Result<Grant, Refusal> {
        let (granted, result) = match self {
            Self::Preparing => {
                *self = Self::Running(Granted {
                    pull: pull.into(),
                    claim,
                });
                return Ok(Grant::New);
            }
            Self::Running(granted) => (granted, Grant::Replay),
            Self::Cancelling(granted) => (granted, Grant::Cancelled),
            Self::Settled(granted, outcome) => (granted, Grant::Settled(*outcome)),
            Self::Unconfirmed(_) => return Err(Refusal::UnconfirmedStop),
            Self::Stopped => return Err(Refusal::Retired),
        };
        if granted.claim != claim {
            return Err(Refusal::Mismatch);
        }
        if granted.pull != pull {
            return Err(Refusal::Busy);
        }
        Ok(result)
    }

    fn append(&self, claim: &Claim) -> Result<Append, Refusal> {
        match self {
            Self::Running(granted) if &granted.claim == claim => Ok(Append::Admit),
            Self::Cancelling(granted) if &granted.claim == claim => Ok(Append::Cancelled),
            Self::Running(_) | Self::Cancelling(_) => Err(Refusal::Mismatch),
            Self::Preparing => Err(Refusal::NotGranted),
            Self::Unconfirmed(_) | Self::Settled(..) | Self::Stopped => Err(Refusal::Retired),
        }
    }

    fn finish(&self, claim: &Claim, outcome: Outcome) -> Result<Finish, Refusal> {
        match self {
            Self::Running(granted) if &granted.claim == claim => Ok(Finish::Commit),
            Self::Cancelling(granted) if &granted.claim == claim => {
                if outcome == Outcome::Cancelled {
                    Ok(Finish::Commit)
                } else {
                    Err(Refusal::Cancelled)
                }
            }
            Self::Settled(granted, previous) if &granted.claim == claim && *previous == outcome => {
                Ok(Finish::Replay)
            }
            Self::Running(_) | Self::Cancelling(_) | Self::Settled(..) => Err(Refusal::Mismatch),
            Self::Preparing => Err(Refusal::NotGranted),
            Self::Unconfirmed(_) | Self::Stopped => Err(Refusal::Retired),
        }
    }

    fn interrupt(&mut self) -> Interrupt {
        match std::mem::replace(self, Self::Stopped) {
            Self::Preparing => Interrupt::Stopped,
            Self::Running(granted) | Self::Cancelling(granted) => {
                *self = Self::Cancelling(granted);
                Interrupt::Drain
            }
            phase => {
                *self = phase;
                Interrupt::Unchanged
            }
        }
    }

    fn committed(&mut self, outcome: Outcome) {
        *self = match std::mem::replace(self, Self::Stopped) {
            Self::Running(granted) | Self::Cancelling(granted) => Self::Settled(granted, outcome),
            phase => phase,
        };
    }

    fn handler_lost(&mut self) {
        *self = match std::mem::replace(self, Self::Stopped) {
            Self::Preparing => Self::Stopped,
            Self::Running(granted) | Self::Cancelling(granted) => Self::Unconfirmed(granted),
            phase => phase,
        };
    }

    fn confirm_terminated(&mut self, claim: &Claim) -> bool {
        if matches!(self, Self::Unconfirmed(granted) if &granted.claim == claim) {
            *self = Self::Stopped;
            true
        } else {
            false
        }
    }
}
