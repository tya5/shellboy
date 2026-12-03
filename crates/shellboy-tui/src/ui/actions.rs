use crate::client_operation::ClientOperation;
use shellboy_tui::ui_action::UiAction;
use std::future::Future;
use tokio::sync::mpsc;

pub fn channel(
    capacity: usize,
) -> (
    shellboy_tui::action_channel::ActionSender<crate::client_operation::ClientOperation>,
    shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>,
) {
    shellboy_tui::action_channel::channel(capacity)
}

/// Existing callers can continue using an ordinary Tokio receiver for shutdown.
pub trait ActionStream {
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<ClientOperation>>> + Send;
}
impl ActionStream
    for shellboy_tui::action_channel::ActionReceiver<crate::client_operation::ClientOperation>
{
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<ClientOperation>>> + Send {
        self.recv()
    }
}
impl ActionStream for mpsc::Receiver<UiAction<ClientOperation>> {
    fn next_action(&mut self) -> impl Future<Output = Option<UiAction<ClientOperation>>> + Send {
        self.recv()
    }
}

#[cfg(test)]
mod output_admission_tests {
    use super::*;
    #[tokio::test]
    async fn paused_normal_admission_preserves_priority_cancel_and_quit() {
        let (sender, mut receiver) = channel(1);
        sender
            .try_send(UiAction::RenderWidth { width: 120 })
            .unwrap();
        sender
            .try_send(UiAction::Cancel {
                thread_id: "thread".into(),
            })
            .unwrap();
        assert!(
            matches!(shellboy_tui::action_channel::recv_with_admission(&mut receiver, false).await,Some(UiAction::Cancel{thread_id})if thread_id=="thread")
        );
        receiver.complete_cancel();
        sender.try_send(UiAction::Quit).unwrap();
        assert!(matches!(
            shellboy_tui::action_channel::recv_with_admission(&mut receiver, false).await,
            Some(UiAction::Quit)
        ));
    }
}
