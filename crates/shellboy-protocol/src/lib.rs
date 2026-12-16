#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "#703 production root; tests opt in to the timing restrictions"
)]
//! Shared data and pure projections for Shellboy.

mod api;
mod command;
pub mod command_args;
pub mod draft;
pub mod event_reply;
pub mod wire_defaults;
pub use api::Api;
pub use command::Command;

pub mod activity;
pub mod agent;
pub mod attachment_reply;
pub mod compaction_marker;
pub mod execution;
pub mod file_transfer;
pub mod history_display;
pub mod history_reply;
pub mod index_reply;
pub mod input_path;
pub mod input_source;
pub mod json_pointer;
pub mod layer;
pub mod notification;
pub mod origin;
pub mod outputs_reply;
pub mod payload;
pub mod plain_text;
pub mod receipt;
pub mod sender;
pub mod service;
pub mod shell_reply;
pub mod startup;
pub mod states;
pub mod thread_export;
pub mod thread_filter;
pub mod thread_reply;
pub mod tool_description;
pub mod usage_limit;

pub fn valid_link_target(url: &str) -> bool {
    !url.chars().any(char::is_control)
        && url::Url::parse(url).is_ok_and(|parsed| {
            matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        })
}

pub const DEFAULT_LIST_LIMIT: u32 = 50;

#[doc(hidden)]
#[macro_export]
macro_rules! record {
    ($(#[$struct_meta:meta])* $name:ident { $($(#[$meta:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$struct_meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        pub struct $name { $($(#[$meta])* pub $field: $ty),* }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! states {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub enum $name { $(#[serde(rename = $wire)] $variant),+ }
        impl $name {
            pub const VALUES: &'static [Self] = &[$(Self::$variant),+];
            pub const NAMES: &'static [&'static str] = &[$($wire),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($wire => Some(Self::$variant)),+, _ => None }
            }
        }
    };
}
