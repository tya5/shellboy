use crate::{
    protocol::{ThreadDetails, ThreadTitleFallback},
    shared::startup::UiLanguage,
};

pub(super) fn project(mut details: ThreadDetails, language: UiLanguage) -> ThreadDetails {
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

pub(super) fn title_fallback(fallback: ThreadTitleFallback, language: UiLanguage) -> String {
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
