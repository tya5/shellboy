//! Bounded frontend deletion observations; Core remains the mutation authority.
use super::*;
#[cfg(test)]
use crate::ui_action::UiAction;
#[cfg(test)]
use crate::ui_update::UiUpdate;
use shellboy_protocol::startup::UiLanguage;
use std::{
    future::poll_fn,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// Keep request ownership intact if the operation future panics. The existing
/// worker still delivers a terminal reply and releases its admission permit;
/// an uncertain mutation must be checked again, never automatically replayed.
pub(super) async fn guard<H: Host, T>(
    work: impl std::future::Future<Output = Result<T, H::Error>>,
    language: UiLanguage,
) -> Result<T, H::Error> {
    tokio::pin!(work);
    poll_fn(|cx| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
        Ok(poll) => poll.map(Ok),
        Err(panic) => std::task::Poll::Ready(Err(panic)),
    })
    .await
        .unwrap_or_else(|_| {
            let message = match language {
                UiLanguage::En => "Deletion stopped unexpectedly. The outcome is unknown. Refresh the list and review the deletion impact before trying again.",
                UiLanguage::Ja => "削除処理が予期せず停止しました。結果は未確認です。一覧を再取得し、削除影響を確認してから再操作してください",
            };
            Err(H::uncertain_deletion(message))
        })
}

pub(super) enum Outcome {
    Preview(Value, chrono::DateTime<chrono::Utc>),
    Applied(Vec<String>),
}
pub(super) async fn run<H: Host>(
    owner: crate::selected_history::Owner<'_, H>,
    args: ThreadDeleteArgs,
    execute: bool,
) -> Result<Outcome, H::Error> {
    if !execute {
        let value = owner.call(Command::ThreadDeletePreview(args)).await?;
        return Ok(Outcome::Preview(value, chrono::Utc::now()));
    }
    let target = args.thread_id.clone();
    let result: shellboy_protocol::thread_reply::ThreadDeleteResult =
        owner.call(Command::ThreadDelete(args)).await?;
    if !result.accepted || !result.deleted_thread_ids.contains(&target) {
        return Err(H::uncertain_deletion(
            "Thread deletion receipt did not identify its committed targets",
        ));
    }
    Ok(Outcome::Applied(result.deleted_thread_ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ui::test_host::TestHost;

    #[tokio::test]
    async fn panicked_delete_returns_uncertain_outcome_without_claiming_not_applied() {
        for (language, expected) in [
            (UiLanguage::En, "The outcome is unknown"),
            (UiLanguage::Ja, "結果は未確認"),
        ] {
            let result: Result<Outcome, _> = guard::<TestHost, _>(
                async {
                    tokio::task::yield_now().await;
                    panic!("fixture deletion panic");
                },
                language,
            )
            .await;
            let error = result.err().expect("panic must become a terminal error");
            assert_eq!(<TestHost as Host>::error_code(&error), ErrorCode::IoFailed);
            assert!(<TestHost as Host>::error_message(&error).contains(expected));
        }
        assert!(matches!(
            guard::<TestHost, _>(async { Ok(Outcome::Applied(vec![])) }, UiLanguage::Ja).await,
            Ok(Outcome::Applied(ids)) if ids.is_empty()
        ));
    }
}
