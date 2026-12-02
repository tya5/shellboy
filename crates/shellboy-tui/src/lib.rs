//! Terminal client for the Shellboy binary.
pub mod host;
mod input_decoder;
#[path = "ui/terminal_input.rs"]
pub mod terminal_input;
#[path = "presentation/time_text.rs"]
pub mod time_text;
