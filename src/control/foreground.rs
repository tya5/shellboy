//! The foreground owner: one exact Run and at most one current call per Thread.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

#[derive(Clone, Default)]
pub(in crate::control) struct ForegroundPublications(Arc<Mutex<HashMap<String, RunSlot>>>);

struct RunSlot {
    driver: String,
    run: String,
    active: bool,
    call: Option<Call>,
}

struct Call {
    execution: String,
    identity: Arc<()>,
    released: bool,
    notify: watch::Sender<Option<ForegroundRelease>>,
}

impl Call {
    fn waiting_execution(&self) -> Option<&str> {
        (!self.released).then_some(self.execution.as_str())
    }
}

pub(in crate::control) struct ForegroundBinding {
    thread: String,
    binding: Option<(String, Option<String>)>,
}

impl ForegroundBinding {
    pub(in crate::control) fn for_run(
        &self,
        thread: &str,
        run: &str,
    ) -> Result<Option<String>, ()> {
        match &self.binding {
            Some((captured, execution)) if thread == self.thread && captured == run => {
                Ok(execution.clone())
            }
            _ => Err(()),
        }
    }
}

impl ForegroundPublications {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, RunSlot>> {
        self.0.lock().expect("foreground owner poisoned")
    }

    pub(super) fn install(&self, thread: &str, driver: &str, run: &str) -> ForegroundSlot {
        self.lock().insert(
            thread.into(),
            RunSlot {
                driver: driver.into(),
                run: run.into(),
                active: true,
                call: None,
            },
        );
        ForegroundSlot {
            owner: self.clone(),
            thread: thread.into(),
            driver: driver.into(),
        }
    }

    /// Keep owner transitions ordered with the short writer cut. Only the
    /// immutable binding, not the owner guard, reaches window hydration.
    pub(in crate::control) fn pin<T, E>(
        &self,
        thread: &str,
        pin: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, ForegroundBinding), E> {
        let slots = self.lock();
        let pinned = pin()?;
        let binding = slots.get(thread).filter(|slot| slot.active).map(|slot| {
            (
                slot.run.clone(),
                slot.call
                    .as_ref()
                    .and_then(Call::waiting_execution)
                    .map(str::to_owned),
            )
        });
        Ok((
            pinned,
            ForegroundBinding {
                thread: thread.into(),
                binding,
            },
        ))
    }

    /// Unpinned inspection retains its no-driver result. An installed but
    /// different or stopped Run does not qualify an absence.
    pub(super) fn inspect(&self, thread: &str, run: &str) -> Result<Option<String>, ()> {
        match self.lock().get(thread) {
            Some(slot) if slot.active && slot.run == run => Ok(slot
                .call
                .as_ref()
                .and_then(Call::waiting_execution)
                .map(str::to_owned)),
            Some(_) => Err(()),
            None => Ok(None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForegroundRelease {
    Background,
}

/// An exact driver handle, not a second copy of its call or binding.
#[derive(Clone)]
pub(super) struct ForegroundSlot {
    owner: ForegroundPublications,
    thread: String,
    driver: String,
}

#[cfg(test)]
impl Default for ForegroundSlot {
    fn default() -> Self {
        ForegroundPublications::default().install("fixture-thread", "fixture-driver", "fixture-run")
    }
}

impl ForegroundSlot {
    fn with_slot<T>(&self, apply: impl FnOnce(&mut RunSlot) -> T) -> Option<T> {
        let mut slots = self.owner.lock();
        slots
            .get_mut(&self.thread)
            .filter(|slot| slot.driver == self.driver)
            .map(apply)
    }

    pub(super) fn cancel(&self) {
        self.with_slot(|slot| slot.active = false);
    }

    pub(super) fn depart(&self) {
        self.with_slot(|slot| {
            slot.active = false;
            slot.call = None;
        });
    }

    pub(super) fn retire(&self) {
        let mut slots = self.owner.lock();
        if slots
            .get(&self.thread)
            .is_some_and(|slot| slot.driver == self.driver)
        {
            slots.remove(&self.thread);
        }
    }

    pub(super) fn register(&self, execution: &str) -> ForegroundReceiver {
        let (notify, receive) = watch::channel(None);
        let identity = Arc::new(());
        self.with_slot(|slot| {
            slot.call = Some(Call {
                execution: execution.into(),
                identity: identity.clone(),
                released: false,
                notify,
            });
        });
        ForegroundReceiver(receive, self.clone(), identity)
    }

    pub(super) fn release_matching(&self, execution: Option<&str>) -> Option<(String, bool)> {
        self.with_slot(|slot| {
            let call = slot
                .call
                .as_mut()
                .filter(|call| execution.is_none_or(|id| id == call.execution))?;
            let changed = !call.released;
            if changed {
                call.released = true;
                call.notify
                    .send_replace(Some(ForegroundRelease::Background));
            }
            Some((call.execution.clone(), changed))
        })
        .flatten()
    }

    /// Serialize a short Wait write with departure/release. A background
    /// notification does not itself end the receiving tool call.
    pub(super) fn with_current<T>(&self, execution: &str, apply: impl FnOnce() -> T) -> Option<T> {
        self.with_slot(|slot| {
            slot.call
                .as_ref()
                .filter(|call| call.execution == execution)
                .map(|_| apply())
        })
        .flatten()
    }

    pub(super) fn clear(&self) {
        self.with_slot(|slot| {
            slot.call = None;
        });
    }
}

/// The watch channel delivers the release. The owner records call liveness.
pub(super) struct ForegroundReceiver(
    watch::Receiver<Option<ForegroundRelease>>,
    ForegroundSlot,
    Arc<()>,
);
impl Drop for ForegroundReceiver {
    fn drop(&mut self) {
        self.1.with_slot(|slot| {
            if slot
                .call
                .as_ref()
                .is_some_and(|call| Arc::ptr_eq(&call.identity, &self.2))
            {
                slot.call = None;
            }
        });
    }
}
impl ForegroundReceiver {
    pub(super) async fn recv(&mut self) -> Option<ForegroundRelease> {
        self.0.changed().await.ok()?;
        *self.0.borrow_and_update()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn completion_winning_a_queued_release_does_not_release_the_next_call() {
        let slot = ForegroundSlot::default();
        let mut first = slot.register("fixture");
        assert!(slot.release_matching(Some("fixture")).is_some());
        let (completed, completion) = tokio::sync::oneshot::channel();
        completed.send(()).unwrap();
        // Both completion and the user action are ready. Exercise the exact
        // ordering that used to leave a Run-wide Notify permit behind.
        tokio::select! {
            biased;
            _ = completion => {},
            _ = first.recv() => panic!("fixture must choose completion"),
        }
        slot.clear();
        drop(first);
        let mut second = slot.register("fixture");
        assert!(!second.0.has_changed().unwrap());
        assert!(slot.release_matching(Some("fixture")).is_some());
        assert_eq!(second.recv().await, Some(ForegroundRelease::Background));
        slot.clear();
    }

    #[tokio::test]
    async fn release_after_receiver_completion_is_rejected_and_never_carried_forward() {
        let slot = ForegroundSlot::default();
        let first = slot.register("fixture");
        drop(first);
        assert!(slot.release_matching(Some("fixture")).is_none());
        slot.clear();
        let mut second = slot.register("fixture");
        assert!(!second.0.has_changed().unwrap());
        assert!(slot.release_matching(Some("fixture")).is_some());
        assert_eq!(second.recv().await, Some(ForegroundRelease::Background));
        slot.clear();
    }
}
