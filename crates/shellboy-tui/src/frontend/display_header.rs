use crate::{host::Host, selected_history::Owner};
use shellboy_protocol::{
    Command,
    command_args::ThreadGetArgs,
    startup::UiLanguage,
    states::ErrorCode,
    thread_reply::{ThreadDetails, ThreadTitleFallback},
};

impl<H: Host> Owner<'_, H> {
    pub async fn thread_header(&self, thread: &str) -> Result<ThreadDetails, H::Error> {
        let details: ThreadDetails = self
            .call(Command::ThreadGet(ThreadGetArgs {
                include_execution: false,
                thread_id: Some(thread.to_owned()),
                display: true,
            }))
            .await?;
        if details.thread_id != thread || details.display_coverage.is_none() {
            return Err(H::error(
                ErrorCode::InvalidState,
                "Native Thread header response did not match its display request",
            ));
        }
        Ok(details)
    }

    pub async fn project_thread_header(
        &self,
        header: ThreadDetails,
        language: UiLanguage,
    ) -> Result<ThreadDetails, H::Error> {
        H::projection_work(move || project(header, language)).await
    }
}

pub fn project(mut details: ThreadDetails, language: UiLanguage) -> ThreadDetails {
    if let Some(coverage) = details.display_coverage.take() {
        if let Some(fallback) = coverage.title {
            details.title = title_fallback(fallback, language);
        }
        if coverage.recovery_limited {
            details.recovery_reason = Some(match language {
                UiLanguage::En => "Saved recovery reason exceeds 64 KiB; inspect the original Turn.",
                UiLanguage::Ja => "取得範囲外: 保存された復旧理由は64KiBを超えています。Turn原文で確認してください。",
            }.into());
        }
    }
    details
}

pub fn title_fallback(fallback: ThreadTitleFallback, language: UiLanguage) -> String {
    match language {
        UiLanguage::En => fallback.default_title(),
        UiLanguage::Ja => match fallback {
            ThreadTitleFallback::Limited => "名称未設定（元本文の取得範囲外）",
            ThreadTitleFallback::Untitled => "名称未設定",
            ThreadTitleFallback::NotSent => "未送信",
        },
    }
    .into()
}
