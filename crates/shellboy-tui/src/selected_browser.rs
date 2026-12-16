//! Browser requests over the exact selected owner connection.
use crate::{
    host::Host,
    selected_history::Owner,
    thread_patch::{ThreadDisplayTime, thread_display_times},
};
use shellboy_protocol::{
    Command,
    command_args::{ThreadArchiveArgs, ThreadListArgs},
    states::ErrorCode,
    thread_reply::{ThreadArchiveResult, ThreadListPage, ThreadUnarchiveResult},
};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

pub fn observation_closed<H: Host>() -> H::Error {
    H::error(ErrorCode::InvalidState, "Browser observation closed")
}

/// The same native adapter serves the embedded UI and an independent owner.
pub struct Browser<'a, H> {
    owner: Owner<'a, H>,
}
impl<'a, H: Host> Browser<'a, H> {
    pub fn from_owner(owner: Owner<'a, H>) -> Self {
        Self { owner }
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
    pub async fn page(
        &self,
        args: ThreadListArgs,
        stop: CancellationToken,
        progress_slots: Arc<Semaphore>,
    ) -> Result<(ThreadListPage, Vec<ThreadDisplayTime>), H::Error> {
        let _permit = tokio::select! {biased;
            _=stop.cancelled()=>return Err(observation_closed::<H>()),
            permit=progress_slots.acquire_owned()=>permit.map_err(|_|observation_closed::<H>())?,
        };
        let page = self.list(args, &stop).await?;
        drop(_permit);
        H::projection_work(move || {
            let times = thread_display_times(&page.items);
            (page, times)
        })
        .await
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_host::TestHost;

    #[tokio::test]
    async fn retired_browser_page_never_polls_selected_transport() {
        let owner = Owner::<TestHost>::new(std::path::Path::new("unused"), "unused");
        let browser = Browser::from_owner(owner);
        let stop = CancellationToken::new();
        stop.cancel();
        let result = browser
            .page(
                ThreadListArgs::default(),
                stop.clone(),
                Arc::new(Semaphore::new(1)),
            )
            .await;
        let Err(error) = result else {
            panic!("closed page must not start a selected call");
        };
        assert_eq!(
            <TestHost as Host>::error_code(&error),
            ErrorCode::InvalidState
        );
        let error = browser
            .list(ThreadListArgs::default(), &stop)
            .await
            .unwrap_err();
        assert_eq!(
            <TestHost as Host>::error_message(&error),
            "Browser observation closed"
        );
    }
}
