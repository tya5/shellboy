//! Shared data and pure projections for Shellboy.

pub mod compaction_marker;
pub mod content_filter;
pub mod draft;
pub mod input_source;
pub mod payload;
pub mod plain_text;
pub mod startup;
pub mod thread_filter;
pub mod usage_limit;
pub mod wire_bytes;

pub fn valid_link_target(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && url::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
}
