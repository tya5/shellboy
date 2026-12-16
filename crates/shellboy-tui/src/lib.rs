#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "#703 production root; tests opt in to the timing restrictions"
)]
//! Terminal client for the Shellboy binary.
pub mod action_channel;
pub mod activity_model;
#[path = "frontend/admission.rs"]
pub mod admission;
pub mod animation;
#[path = "presentation/branch_marker.rs"]
pub mod branch_marker;
pub mod branch_panel;
pub mod browser_schedule;
#[path = "presentation/compaction_marker.rs"]
pub mod compaction_marker;
pub mod composer;
#[path = "frontend/display_header.rs"]
pub mod display_header;
pub mod draft_autosave;
#[path = "presentation/events.rs"]
pub mod events;
pub mod help_page;
pub mod history_extent;
pub mod host;
#[path = "ui/i18n.rs"]
pub mod i18n;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(any(unix, test))]
mod input_decoder;
pub mod input_recall;
#[path = "frontend/live_output.rs"]
pub mod live_output;
#[path = "presentation/markdown.rs"]
pub mod markdown;
#[path = "presentation/markdown_links.rs"]
pub mod markdown_links;
pub mod operation_kind;
pub mod original_page;
pub mod pending_updates;
pub mod render_text;
pub mod selected_browser;
pub mod selected_events;
pub mod selected_history;
pub mod selected_lineage;
pub mod selected_preview;
pub mod selection;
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
pub mod ui_action;
#[path = "frontend/ui_diagnostics.rs"]
pub mod ui_diagnostics;

#[path = "presentation/rows.rs"]
pub mod rows;
#[path = "ui/theme.rs"]
pub mod theme;

#[path = "ui/bell.rs"]
pub mod bell;
#[path = "ui/command_diagnostics.rs"]
pub mod command_diagnostics;
#[path = "ui/history_items.rs"]
pub mod history_items;
pub mod history_layout;
pub mod line_layout;
#[path = "ui/observation_notice.rs"]
pub mod observation_notice;
#[path = "ui/popup.rs"]
pub mod popup;
pub mod presentation;
#[path = "ui/region.rs"]
pub mod region;

#[path = "frontend/watch_page.rs"]
pub mod watch_page;

#[path = "frontend/management_state.rs"]
pub mod management_state;

pub mod key_hints;
pub mod key_matches;
pub mod key_vocabulary;
pub mod lifecycle;

#[path = "frontend/inspection_external.rs"]
pub mod inspection_external;

#[path = "ui/history_node.rs"]
pub mod history_node;
#[path = "frontend/source_projection.rs"]
pub mod source_projection;

#[path = "frontend/notice_projection.rs"]
pub mod notice_projection;

#[path = "ui/queue_model.rs"]
pub mod queue_model;

#[path = "frontend/received_projection.rs"]
pub mod received_projection;

#[path = "frontend/history_observation/mod.rs"]
pub mod history_observation;

pub mod terminal_session;

#[path = "ui/program_status.rs"]
pub mod program_status;

#[path = "ui/live_work_model.rs"]
pub mod live_work_model;

#[path = "ui/watch.rs"]
pub mod watch;
#[path = "frontend/watch_action.rs"]
pub mod watch_action;

#[path = "frontend/copy_presentation.rs"]
pub mod copy_presentation;

#[path = "ui/draft.rs"]
pub mod draft_editor;

#[path = "ui/context_bar.rs"]
pub mod context_bar;

#[path = "ui/startup_paint.rs"]
pub mod startup_paint;

pub mod ui_update;

#[path = "frontend/draft_images.rs"]
pub mod draft_images;

#[path = "frontend/lineage_observer.rs"]
pub mod lineage_observer;

#[path = "ui/activity/timing.rs"]
pub mod activity_clock;

#[path = "ui/activity/wait.rs"]
pub mod activity_wait;

pub mod setup_report;

pub mod update_delivery;

pub mod welcome;

/// Reactive UI and terminal loop for the binary composition.
pub mod ui;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../../../tests/support/deadline.rs"]
mod test_deadline;

pub mod frontend;

#[cfg(test)]
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[path = "../../../tests/support/clock.rs"]
mod test_clock;
