//! Human Watch actions retain exact saved target identities through dispatch.
use crate::{
    host::Host,
    selected_history::Owner,
    watch::{WatchActionKind, WatchActionTarget},
};
use serde_json::Value;
use shellboy_protocol::{
    Command,
    command_args::{ShellReadArgs, ShellReadOwner},
    execution::{ExpectedRunSelection, ExpectedTurn, RunRetryArgs, RunStopTarget},
    states::ErrorCode,
};

pub async fn execute<H: Host>(
    owner: &Owner<'_, H>,
    target: WatchActionTarget,
) -> Result<Value, H::Error> {
    if target.kind == WatchActionKind::Output {
        let execution = target.execution_id.ok_or_else(|| {
            H::error(
                ErrorCode::InvalidArgument,
                "Watch output target has no execution",
            )
        })?;
        return owner
            .call(Command::ShellRead(ShellReadArgs {
                expected_owner: Some(ShellReadOwner {
                    thread_id: target.thread_id,
                    run_id: target.run_id,
                }),
                tail: false,
                segments: false,
                execution_id: execution,
                cursor: None,
                encoding: None,
                limit_bytes: 64 * 1024,
            }))
            .await;
    }
    let turn = match (target.turn_id, target.turn_generation) {
        (Some(turn_id), Some(generation)) => Some(ExpectedTurn {
            turn_id,
            generation,
        }),
        (None, None) if target.kind == WatchActionKind::Stop => None,
        _ => {
            return Err(H::error(
                ErrorCode::InvalidArgument,
                "Invalid Watch Turn identity",
            ));
        }
    };
    let expected_selection = Some(ExpectedRunSelection {
        thread_id: target.thread_id,
        turn,
    });
    let command = match target.kind {
        WatchActionKind::Stop => Command::RunStop(RunStopTarget::Run {
            run_id: target.run_id,
            expected_selection,
        }),
        WatchActionKind::Retry => Command::RunRetry(RunRetryArgs {
            run_id: target.run_id,
            expected_turn: None,
            expected_selection,
        }),
        WatchActionKind::Output => unreachable!(),
    };
    owner.call(command).await
}
