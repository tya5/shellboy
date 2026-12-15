use crate::{
    DEFAULT_LIST_LIMIT,
    states::{ContextEditAction, IdKind},
    wire_defaults::*,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! args {
    ($(#[$struct_meta:meta])* $name:ident { $($(#[$meta:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        $(#[$struct_meta])*
        pub struct $name { $($(#[$meta])* pub $field: $ty),* }
    };
}

args!(ThreadActiveArgs {});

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

// Decode legacy arguments unchanged for exact persisted replay. The public
// schema advertises only values admitted for fresh operations.
#[allow(dead_code)]
#[derive(JsonSchema)]
#[serde(rename_all = "snake_case")]
enum NewDelivery {
    Next,
    Complete,
}

mod administrative;
pub use administrative::*;
mod context;
pub use context::*;
mod history;
pub use history::*;
mod inputs;
pub use inputs::*;
mod messages;
pub use messages::*;
mod threads;
pub use threads::*;
