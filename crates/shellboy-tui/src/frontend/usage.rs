//! Owner-backed tests for saved attempt usage.
use crate::history::window_facts::usage::*;
use shellboy_tui::history_node::UiNode;
pub(super) use shellboy_tui::history_observation::usage::apply_window;
use shellboy_tui::history_observation::usage::cached_tokens;
use shellboy_tui::presentation::fields::{
    ATTEMPT_CACHED_TOKENS as FIELD, ATTEMPT_ID as ATTEMPT, ATTEMPT_INPUT_BYTES as BYTES,
    ATTEMPT_INPUT_TOKENS as TOKENS, NOT_RECORDED, NOT_REPORTED,
};

#[cfg(test)]
mod tests;
