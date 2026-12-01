use crate::{
    shared::startup::UiLanguage,
    protocol::{ThreadDetails, ThreadTitleFallback},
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_title_fallbacks_localize_at_the_frontend() {
        for (fallback, english, japanese) in [
            (
                ThreadTitleFallback::Limited,
                "Untitled (original text is outside the captured range)",
                "名称未設定（元本文の取得範囲外）",
            ),
            (ThreadTitleFallback::Untitled, "Untitled", "名称未設定"),
            (ThreadTitleFallback::NotSent, "Not sent", "未送信"),
        ] {
            assert_eq!(title_fallback(fallback, UiLanguage::En), english);
            assert_eq!(title_fallback(fallback, UiLanguage::Ja), japanese);
        }
    }
}
