//! Browser requests over the exact selected owner connection.
use crate::{host::Host, selected_history::Owner};
use shellboy_protocol::{
    Command,
    command_args::{ThreadArchiveArgs, ThreadListArgs},
    states::ErrorCode,
    thread_reply::{ThreadArchiveResult, ThreadListPage, ThreadUnarchiveResult},
};
use tokio_util::sync::CancellationToken;

pub fn observation_closed<H: Host>() -> H::Error {
    H::error(ErrorCode::InvalidState, "Browser observation closed")
}

/// The same native adapter serves the embedded UI and an independent owner.
pub struct Browser<'a, H> {
    owner: Owner<'a, H>,
}
impl<'a, H: Host> Browser<'a, H> {
    pub fn new(data_dir: &'a std::path::Path, instance: &'a str) -> Self {
        Self {
            owner: Owner::new(data_dir, instance),
        }
    }
    pub async fn list(
        &self,
        args: ThreadListArgs,
        stop: &CancellationToken,
    ) -> Result<ThreadListPage, H::Error> {
        tokio::select! { biased;
            _ = stop.cancelled() => Err(observation_closed::<H>()),
            reply = self.owner.call(Command::ThreadList(args)) => reply,
        }
    }

    pub async fn set_archived(&self, thread_id: String, archived: bool) -> Result<usize, H::Error> {
        let args = ThreadArchiveArgs {
            thread_ids: vec![thread_id],
            descendants: true,
        };
        if archived {
            let result: ThreadArchiveResult = self.owner.call(Command::ThreadArchive(args)).await?;
            Ok(result.archived.len())
        } else {
            let result: ThreadUnarchiveResult =
                self.owner.call(Command::ThreadUnarchive(args)).await?;
            Ok(result.unarchived.len())
        }
    }
}
