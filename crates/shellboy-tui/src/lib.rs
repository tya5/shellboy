//! Terminal client for the Shellboy binary.
#[path = "frontend/admission.rs"]
pub mod admission;
#[path = "frontend/display_header.rs"]
pub mod display_header;
pub mod history_extent;
pub mod host;
mod input_decoder;
#[path = "frontend/live_output.rs"]
pub mod live_output;
#[path = "presentation/markdown.rs"]
pub mod markdown;
pub mod selected_browser;
pub mod selected_events;
pub mod selected_history;
pub mod selected_preview;
#[path = "ui/terminal_guard.rs"]
pub mod terminal_guard;
#[path = "ui/terminal_input.rs"]
pub mod terminal_input;
pub mod terminal_links;
#[path = "ui/text_width.rs"]
pub mod text_width;
#[path = "ui/thread_patch.rs"]
pub mod thread_patch;
#[path = "presentation/time_text.rs"]
pub mod time_text;

#[path = "presentation/rows.rs"]
pub mod rows;
#[path = "ui/theme.rs"]
pub mod theme;
