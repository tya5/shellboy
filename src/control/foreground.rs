//! The bounded delivery slot for the currently awaited shell call.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

/// One publication per active driver. Cut readers never consult the async
/// driver registry or a shell's delivery slot.
#[derive(Clone, Default)]
pub(in crate::control) struct ForegroundPublications(Arc<Mutex<HashMap<String, Publication>>>);

struct Publication {
    driver: String,
    run: String,
    execution: Option<String>,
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
    pub(super) fn install(&self, thread: &str, driver: &str, run: &str) -> ForegroundSlot {
        self.0
            .lock()
            .expect("foreground publications poisoned")
            .insert(
                thread.into(),
                Publication {
                    driver: driver.into(),
                    run: run.into(),
                    execution: None,
                },
            );
        ForegroundSlot {
            publication: Some(PublicationOwner {
                publications: self.clone(),
                thread: thread.into(),
                driver: driver.into(),
            }),
            ..ForegroundSlot::default()
        }
    }

    /// Keep publication transitions ordered with the short writer cut, but
    /// carry only the owned binding into window hydration.
    pub(in crate::control) fn pin<T, E>(
        &self,
        thread: &str,
        pin: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, ForegroundBinding), E> {
        let publications = self.0.lock().expect("foreground publications poisoned");
        let pinned = pin()?;
        let binding = publications
            .get(thread)
            .map(|p| (p.run.clone(), p.execution.clone()));
        Ok((
            pinned,
            ForegroundBinding {
                thread: thread.into(),
                binding,
            },
        ))
    }
}

#[derive(Clone)]
struct PublicationOwner {
    publications: ForegroundPublications,
    thread: String,
    driver: String,
}

impl PublicationOwner {
    fn retire(&self) {
        let mut publications = self
            .publications
            .0
            .lock()
            .expect("foreground publications poisoned");
        if publications
            .get(&self.thread)
            .is_some_and(|p| p.driver == self.driver)
        {
            publications.remove(&self.thread);
        }
    }

    fn change<T>(&self, apply: impl FnOnce(Option<&mut Publication>) -> T) -> T {
        let mut publications = self
            .publications
            .0
            .lock()
            .expect("foreground publications poisoned");
        apply(
            publications
                .get_mut(&self.thread)
                .filter(|p| p.driver == self.driver),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForegroundRelease {
    Background,
}

/// One bounded delivery slot for the currently awaited call; no permit survives
/// its receiver. Run nudges and durable input remain independent of this slot.
#[derive(Default)]
pub(super) struct ForegroundSlot {
    current: Mutex<Option<(String, watch::Sender<Option<ForegroundRelease>>)>>,
    publication: Option<PublicationOwner>,
}
impl ForegroundSlot {
    fn publish<T>(&self, change: impl FnOnce(Option<&mut Publication>) -> T) -> T {
        match &self.publication {
            Some(owner) => owner.change(change),
            None => change(None),
        }
    }

    pub(super) fn retire(&self) {
        if let Some(owner) = &self.publication {
            owner.retire();
        }
    }

    pub(super) fn register(&self, execution: &str) -> ForegroundReceiver {
        let (sender, receiver) = watch::channel(None);
        let mut current = self.current.lock().expect("foreground slot poisoned");
        self.publish(|publication| {
            *current = Some((execution.into(), sender));
            if let Some(p) = publication {
                p.execution = Some(execution.into());
            }
        });
        ForegroundReceiver(
            receiver,
            self.publication
                .clone()
                .map(|owner| (owner, execution.into())),
        )
    }
    pub(super) fn release_matching(&self, execution: Option<&str>) -> Option<(String, bool)> {
        let current = self.current.lock().expect("foreground slot poisoned");
        let (id, sender) = current.as_ref().filter(|(id, sender)| {
            !sender.is_closed() && execution.is_none_or(|expected| expected == id)
        })?;
        self.publish(|publication| {
            let changed = sender.send_if_modified(|pending| {
                if pending.is_some() {
                    return false;
                }
                *pending = Some(ForegroundRelease::Background);
                true
            });
            if let Some(p) = publication {
                p.execution = None;
            }
            Some((id.clone(), changed))
        })
    }

    /// Serialize a short DB update with foreground release, without awaiting.
    pub(super) fn with_current<T>(&self, execution: &str, apply: impl FnOnce() -> T) -> Option<T> {
        let current = self.current.lock().expect("foreground slot poisoned");
        current
            .as_ref()
            .filter(|(id, sender)| id == execution && !sender.is_closed())
            .map(|_| apply())
    }
    pub(super) fn waiting_execution(&self) -> Option<String> {
        self.current
            .lock()
            .expect("foreground slot poisoned")
            .as_ref()
            .filter(|(_, sender)| {
                !sender.is_closed() && *sender.borrow() != Some(ForegroundRelease::Background)
            })
            .map(|(id, _)| id.clone())
    }

    pub(super) fn clear(&self) {
        let mut current = self.current.lock().expect("foreground slot poisoned");
        self.publish(|publication| {
            current.take();
            if let Some(p) = publication {
                p.execution = None;
            }
        });
    }
}

/// One coalesced release for this exact foreground call.
pub(super) struct ForegroundReceiver(
    watch::Receiver<Option<ForegroundRelease>>,
    Option<(PublicationOwner, String)>,
);
impl Drop for ForegroundReceiver {
    fn drop(&mut self) {
        if let Some((owner, execution)) = &self.1 {
            owner.change(|publication| {
                if let Some(p) = publication.filter(|p| p.execution.as_ref() == Some(execution)) {
                    p.execution = None;
                }
            });
        }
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
