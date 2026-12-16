//! Bounded UI-only control delivery, independent of ordinary action admission.
use crate::ui_action::UiAction;
use std::{
    collections::BTreeSet,
    future::Future,
    sync::{Arc, Mutex},
};
use tokio::sync::{Notify, mpsc};

pub const COMMAND_CAPACITY: usize = 32;

/// Existing callers can continue using an ordinary Tokio receiver for shutdown.
pub trait ActionStream<C> {
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<C>>> + Send;
}
impl<C: Send> ActionStream<C> for ActionReceiver<C> {
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<C>>> + Send {
        self.recv()
    }
}
impl<C: Send> ActionStream<C> for mpsc::Receiver<UiAction<C>> {
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<C>>> + Send {
        self.recv()
    }
}

const CANCEL_TARGETS: usize = 32;
struct Controls<C> {
    quit_requested: bool,
    quit: Option<Vec<UiAction<C>>>,
    cancels: BTreeSet<String>,
    interrupts: BTreeSet<(String, String)>,
    active_cancel: Option<String>,
    cancel_wait: bool,
    wait: bool,
    force: bool,
    alive: bool,
}
struct Shared<C> {
    controls: Mutex<Controls<C>>,
    changed: Notify,
}

#[derive(Clone)]
pub struct ActionSender<C> {
    normal: mpsc::Sender<UiAction<C>>,
    shared: Option<Arc<Shared<C>>>,
}
pub struct ActionReceiver<C> {
    normal: mpsc::Receiver<UiAction<C>>,
    shared: Option<Arc<Shared<C>>>,
    closing: bool,
    quit_returned: bool,
    snapshots: std::collections::VecDeque<UiAction<C>>,
    cancel_enabled: bool,
}

pub fn channel<C>(capacity: usize) -> (ActionSender<C>, ActionReceiver<C>) {
    let (normal, receiver) = mpsc::channel(capacity);
    let shared = Arc::new(Shared {
        controls: Mutex::new(Controls {
            alive: true,
            quit_requested: false,
            quit: None,
            cancels: BTreeSet::new(),
            interrupts: BTreeSet::new(),
            active_cancel: None,
            cancel_wait: false,
            wait: false,
            force: false,
        }),
        changed: Notify::new(),
    });
    (
        ActionSender {
            normal,
            shared: Some(shared.clone()),
        },
        ActionReceiver {
            normal: receiver,
            shared: Some(shared),
            closing: false,
            quit_returned: false,
            snapshots: Default::default(),
            cancel_enabled: true,
        },
    )
}
impl<C> From<mpsc::Sender<UiAction<C>>> for ActionSender<C> {
    fn from(normal: mpsc::Sender<UiAction<C>>) -> Self {
        Self {
            normal,
            shared: None,
        }
    }
}
impl<C> From<mpsc::Receiver<UiAction<C>>> for ActionReceiver<C> {
    fn from(normal: mpsc::Receiver<UiAction<C>>) -> Self {
        Self {
            normal,
            shared: None,
            closing: false,
            quit_returned: false,
            snapshots: Default::default(),
            cancel_enabled: true,
        }
    }
}
impl<C> ActionSender<C> {
    // Preserve Tokio's lossless rejected-action contract without allocating a wrapper.
    #[allow(clippy::result_large_err)]
    pub fn try_send(
        &self,
        action: UiAction<C>,
    ) -> Result<(), mpsc::error::TrySendError<UiAction<C>>> {
        let Some(shared) = &self.shared else {
            return self.normal.try_send(action);
        };
        let mut controls = shared.controls.lock().expect("UI control mailbox poisoned");
        if !controls.alive {
            return Err(mpsc::error::TrySendError::Closed(action));
        }
        if !matches!(
            action,
            UiAction::Quit
                | UiAction::Cancel { .. }
                | UiAction::InterruptTurn { .. }
                | UiAction::CancelWait
                | UiAction::WaitForShutdown
                | UiAction::ForceQuit
        ) {
            return if controls.quit_requested {
                Err(mpsc::error::TrySendError::Closed(action))
            } else {
                self.normal.try_send(action)
            };
        }
        match action {
            UiAction::Quit => {
                if !controls.quit_requested {
                    controls.quit_requested = true;
                    controls.quit = Some(vec![]);
                }
            }
            UiAction::Cancel { thread_id } => {
                if controls.active_cancel.as_ref() != Some(&thread_id)
                    && !controls.cancels.contains(&thread_id)
                {
                    if controls.cancels.len() + usize::from(controls.active_cancel.is_some())
                        >= CANCEL_TARGETS
                    {
                        return Err(mpsc::error::TrySendError::Full(UiAction::Cancel {
                            thread_id,
                        }));
                    }
                    controls.cancels.insert(thread_id);
                }
            }
            UiAction::InterruptTurn { thread_id, turn_id } => {
                if controls.interrupts.len() >= CANCEL_TARGETS
                    && !controls
                        .interrupts
                        .contains(&(thread_id.clone(), turn_id.clone()))
                {
                    return Err(mpsc::error::TrySendError::Full(UiAction::InterruptTurn {
                        thread_id,
                        turn_id,
                    }));
                }
                controls.interrupts.insert((thread_id, turn_id));
            }
            UiAction::CancelWait => controls.cancel_wait = true,
            UiAction::WaitForShutdown => controls.wait = true,
            UiAction::ForceQuit => controls.force = true,
            _ => unreachable!(),
        }
        drop(controls);
        shared.changed.notify_one();
        Ok(())
    }
    /// Quit carries its latest draft even when ordinary admission is saturated.
    /// The frozen UI contributes at most one latest snapshot per retained Thread.
    pub fn try_send_batch(
        &self,
        actions: Vec<UiAction<C>>,
    ) -> Vec<mpsc::error::TrySendError<UiAction<C>>> {
        if let Some(shared) = &self.shared
            && actions
                .iter()
                .any(|action| matches!(action, UiAction::Quit))
        {
            let mut snapshots = Vec::new();
            for action in actions {
                if matches!(action, UiAction::SaveDraft { .. }) {
                    snapshots.push(action);
                }
            }
            let mut controls = shared.controls.lock().expect("UI control mailbox poisoned");
            if !controls.alive {
                return vec![mpsc::error::TrySendError::Closed(UiAction::Quit)];
            }
            if !controls.quit_requested {
                controls.quit_requested = true;
                controls.quit = Some(snapshots);
            }
            drop(controls);
            shared.changed.notify_one();
            Vec::new()
        } else {
            actions
                .into_iter()
                .filter_map(|action| self.try_send(action).err())
                .collect()
        }
    }
}
impl<C> ActionReceiver<C> {
    pub fn is_closing(&self) -> bool {
        self.closing
    }
    pub fn enable_cancel(&mut self, enabled: bool) {
        self.cancel_enabled = enabled;
    }
    pub fn complete_cancel(&self) {
        if let Some(shared) = &self.shared {
            shared
                .controls
                .lock()
                .expect("UI control mailbox poisoned")
                .active_cancel = None;
            shared.changed.notify_one();
        }
    }
    fn take_control(&mut self) -> Option<UiAction<C>> {
        let shared = self.shared.as_ref()?;
        let mut controls = shared.controls.lock().expect("UI control mailbox poisoned");
        if let Some(snapshot) = controls.quit.take() {
            self.normal.close();
            self.closing = true;
            self.snapshots = snapshot.into();
        }
        if (!self.closing || self.quit_returned) && controls.wait {
            controls.wait = false;
            return Some(UiAction::WaitForShutdown);
        }
        if (!self.closing || self.quit_returned) && controls.force {
            controls.force = false;
            return Some(UiAction::ForceQuit);
        }

        if controls.cancel_wait {
            controls.cancel_wait = false;
            return Some(UiAction::CancelWait);
        }
        if !self.closing
            && self.cancel_enabled
            && controls.active_cancel.is_none()
            && let Some(thread_id) = controls.cancels.pop_first()
        {
            controls.active_cancel = Some(thread_id.clone());
            return Some(UiAction::Cancel { thread_id });
        }
        if !self.closing
            && self.cancel_enabled
            && controls.active_cancel.is_none()
            && let Some((thread_id, turn_id)) = controls.interrupts.pop_first()
        {
            return Some(UiAction::InterruptTurn { thread_id, turn_id });
        }
        None
    }
    pub async fn recv(&mut self) -> Option<UiAction<C>> {
        self.recv_with_admission(true).await
    }
    /// Pause ordinary intake without pausing the reserved Cancel/Quit slots.
    pub(crate) async fn recv_with_admission(&mut self, admit: bool) -> Option<UiAction<C>> {
        loop {
            // Register before checking slots so a concurrent delivery is retained.
            let shared = self.shared.clone();
            let notified = async {
                if let Some(shared) = &shared {
                    shared.changed.notified().await;
                } else {
                    std::future::pending::<()>().await;
                }
            };
            tokio::pin!(notified);
            if let Some(action) = self.take_control() {
                return Some(action);
            }
            if self.closing && !self.quit_returned {
                while let Ok(action) = self.normal.try_recv() {
                    if matches!(
                        action,
                        UiAction::Send { .. }
                            | UiAction::SendEdited { .. }
                            | UiAction::SaveDraft { .. }
                    ) {
                        return Some(action);
                    }
                }
                if let Some(snapshot) = self.snapshots.pop_front() {
                    return Some(snapshot);
                }
                self.quit_returned = true;
                return Some(UiAction::Quit);
            }
            if self.closing {
                notified.await;
                continue;
            }
            tokio::select! {biased;_= &mut notified=>{},action=self.normal.recv(),if admit || self.shared.is_none()=>return action}
        }
    }
}
impl<C> Drop for ActionReceiver<C> {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            shared
                .controls
                .lock()
                .expect("UI control mailbox poisoned")
                .alive = false;
        }
    }
}

pub async fn recv_with_admission<C>(
    receiver: &mut ActionReceiver<C>,
    admit: bool,
) -> Option<UiAction<C>> {
    receiver.recv_with_admission(admit).await
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod output_admission_tests {
    use super::*;
    use shellboy_protocol::draft::{DraftSnapshot, ViewAnchor};

    fn save(text: &str, revision: u64) -> UiAction<()> {
        UiAction::SaveDraft {
            thread_id: "thread".into(),
            draft: DraftSnapshot {
                text: text.into(),
                revision,
                ..DraftSnapshot::default()
            },
            anchor: ViewAnchor::default(),
            follow: true,
        }
    }

    #[tokio::test]
    async fn cancel_has_a_reserved_bounded_coalesced_mailbox_and_closed_receiver_rejects() {
        let (sender, mut receiver) = channel::<()>(1);
        sender
            .try_send(UiAction::RenderWidth { width: 10 })
            .unwrap();
        for _ in 0..1000 {
            sender
                .try_send(UiAction::Cancel {
                    thread_id: "first".into(),
                })
                .unwrap();
        }
        assert!(
            matches!(receiver.recv().await,Some(UiAction::Cancel{thread_id}) if thread_id=="first")
        );
        // The in-flight target also occupies its one reserved entry.
        for i in 0..31 {
            sender
                .try_send(UiAction::Cancel {
                    thread_id: format!("pending-{i}"),
                })
                .unwrap();
        }
        assert!(matches!(
            sender.try_send(UiAction::Cancel {
                thread_id: "overflow".into()
            }),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_))
        ));
        assert!(matches!(
            receiver.recv().await,
            Some(UiAction::RenderWidth { .. })
        ));
        receiver.complete_cancel();
        assert!(matches!(
            receiver.recv().await,
            Some(UiAction::Cancel { .. })
        ));
        drop(receiver);
        assert!(matches!(
            sender.try_send(UiAction::Quit),
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
        ));
    }

    #[tokio::test]
    async fn quit_bypasses_full_normal_queue_but_preserves_accepted_send_and_drafts_in_order() {
        let (sender, mut receiver) = channel::<()>(3);
        sender
            .try_send(UiAction::Send {
                generation: 0,
                selection_revision: 0,
                snapshot: None,
                reply_scope: Default::default(),
                draft_id: "send".into(),
                revision: 0,
                thread_id: Some("thread".into()),
                cwd: "/tmp".into(),
                text: "accepted send".into(),
                attachments: vec![],
                connection: None,
                model: None,
                effort: None,
            })
            .unwrap();
        sender.try_send(save("accepted older draft", 1)).unwrap();
        sender
            .try_send(UiAction::RenderWidth { width: 10 })
            .unwrap();
        assert!(
            sender
                .try_send_batch(vec![save("latest active draft", 2), UiAction::Quit])
                .is_empty()
        );
        assert!(
            sender
                .try_send_batch(vec![save("duplicate must not replace", 3), UiAction::Quit])
                .is_empty()
        );
        assert!(matches!(
            sender.try_send(UiAction::RenderWidth { width: 20 }),
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
        ));
        assert!(
            matches!(receiver.recv().await,Some(UiAction::Send{text,..}) if text=="accepted send")
        );
        assert!(receiver.is_closing());
        assert!(matches!(
            sender.try_send(UiAction::RenderWidth { width: 20 }),
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
        ));
        assert!(
            matches!(receiver.recv().await,Some(UiAction::SaveDraft{draft,..}) if draft.text=="accepted older draft")
        );
        assert!(
            matches!(receiver.recv().await,Some(UiAction::SaveDraft{draft,..}) if draft.text=="latest active draft")
        );
        assert!(matches!(receiver.recv().await, Some(UiAction::Quit)));
        for _ in 0..1000 {
            sender.try_send(UiAction::WaitForShutdown).unwrap();
            sender.try_send(UiAction::ForceQuit).unwrap();
        }
        assert!(matches!(
            receiver.recv().await,
            Some(UiAction::WaitForShutdown)
        ));
        assert!(matches!(receiver.recv().await, Some(UiAction::ForceQuit)));
    }

    #[tokio::test]
    async fn paused_normal_admission_preserves_priority_cancel_and_quit() {
        let (sender, mut receiver) = channel::<()>(1);
        sender
            .try_send(UiAction::RenderWidth { width: 120 })
            .unwrap();
        sender
            .try_send(UiAction::Cancel {
                thread_id: "thread".into(),
            })
            .unwrap();
        assert!(
            matches!(recv_with_admission(&mut receiver, false).await,Some(UiAction::Cancel{thread_id})if thread_id=="thread")
        );
        receiver.complete_cancel();
        sender.try_send(UiAction::Quit).unwrap();
        assert!(matches!(
            recv_with_admission(&mut receiver, false).await,
            Some(UiAction::Quit)
        ));
    }
}
