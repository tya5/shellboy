//! Native selected-path input recall, independent of the viewport.
use crate::{host::Host, selected_history::Owner};
use shellboy_protocol::{
    Command,
    command_args::{HistoryRecallAnchor, HistoryRecallArgs},
    history_reply::HistoryRecallResult,
    states::ErrorCode,
};

#[derive(Clone, Debug)]
pub struct RecalledPrompt {
    pub ordinal: u64,
    pub node_id: String,
    pub text: String,
}

pub async fn recall<H: Host>(
    owner: &Owner<'_, H>,
    thread_id: String,
    before_ordinal: Option<u64>,
    before_node_id: Option<String>,
    older: bool,
) -> Result<Option<RecalledPrompt>, H::Error> {
    let mut args = HistoryRecallArgs {
        thread_id,
        older,
        anchor: before_ordinal
            .zip(before_node_id)
            .map(|(ordinal, node_id)| HistoryRecallAnchor { ordinal, node_id }),
        expected_revision: None,
    };
    // One initial window and one continuation; neither depends on retained size.
    for _ in 0..2 {
        match owner.call(Command::HistoryRecall(args.clone())).await? {
            HistoryRecallResult::Found { input } => {
                return Ok(Some(RecalledPrompt {
                    ordinal: input.ordinal,
                    node_id: input.node_id,
                    text: input.text,
                }));
            }
            HistoryRecallResult::End => return Ok(None),
            HistoryRecallResult::NotInWindow { boundary, revision } => {
                args.anchor = Some(boundary);
                args.expected_revision = Some(revision);
            }
        }
    }
    Err(H::error(
        ErrorCode::InputLimit,
        "No saved input within recall's coverage limit",
    ))
}
