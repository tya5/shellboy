//! Shared data and pure projections for Shellboy.

mod api;
mod command;
pub mod command_args;
pub mod draft;
pub mod wire_defaults;
pub use api::Api;
pub use command::Command;

pub mod compaction_marker;
pub mod execution;
pub mod history_display;
pub mod input_path;
pub mod input_source;
pub mod json_pointer;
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
pub mod usage_limit;

pub fn valid_link_target(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && url::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
}

pub const DEFAULT_LIST_LIMIT: u32 = 50;
