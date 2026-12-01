use crate::{config::UiLanguage, protocol::ThreadDetails, thread_header};

pub(super) fn project(mut details: ThreadDetails, language: UiLanguage) -> ThreadDetails {
    if let Some(coverage) = details.display_coverage.take() {
        if let Some(fallback) = coverage.title {
            details.title = thread_header::title_fallback(fallback, language);
        }
        if coverage.recovery_limited {
            details.recovery_reason = Some(thread_header::recovery_coverage_notice(language));
        }
    }
    details
}
