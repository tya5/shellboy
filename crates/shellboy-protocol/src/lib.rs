//! Shared data and pure projections for Shellboy.

pub mod content_filter;
pub mod execution;
pub mod input_source;
pub mod layer;
pub mod notification;
pub mod origin;
pub mod payload;
pub mod plain_text;
pub mod receipt;
pub mod service;
pub mod startup;

pub mod states;
pub mod thread_filter;
pub mod wire_bytes;

pub fn valid_link_target(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && url::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
}

pub const DEFAULT_LIST_LIMIT: u32 = 50;
