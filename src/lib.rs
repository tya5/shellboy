#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "#703 production root; tests opt in to the timing restrictions"
)]
//! Shellboy native agent: typed operations, durable state and asynchronous workers.

pub mod activity;
pub mod app;
mod artifacts;
mod atomic_file;
pub mod attachments;
mod blocking_projection;
pub mod chat_client;
pub mod cli;
mod cli_catalogue;
pub mod client_operation;
pub mod compaction;
pub mod config;
pub mod config_edit;
pub mod config_setup;
pub mod context;
pub mod control;
pub mod credential_store;
pub mod deletion;
pub mod diagnostics;
mod digest;
mod display_outline;
pub mod docs;
pub mod draft;
pub mod exec_client;
pub mod frontend;
pub mod gc;
pub mod history;
pub mod index;
mod input_path;
pub mod instructions;
pub mod ipc;
pub mod maintenance;
pub mod memory;
pub mod model;
pub mod omitted_content;
#[cfg(any(unix, windows))]
mod os_signals;
pub mod owner_session;
pub mod plain_text {
    pub(crate) use shellboy_protocol::plain_text::MAX_LINKS;
    pub use shellboy_protocol::plain_text::{MAX_METADATA_BYTES, PresentationLink, sanitize_plain};
}
pub mod owner_termination;
pub mod presentation;
pub mod program_status;
pub mod protocol;
pub mod rag;
pub mod request_inspect;
mod runtime_pin;
pub mod serve;
pub mod shell;
pub mod startup;
pub mod status;
pub mod storage;
pub mod thread_export;
pub mod thread_import;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_answer_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_clipboard_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_db_stall_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_fixture;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_management_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_observation_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_preview_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_recall_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_settings_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_attached_shutdown_tests;
mod tui_catalogue_text;
pub mod tui_client;
mod tui_client_operations;
mod tui_copying;
mod tui_draft_image_transport;
mod tui_form_commands;
mod tui_host;
mod tui_live_work;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_native_history_tests;
mod tui_native_page;
mod tui_program_status;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_compaction_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_message_metadata_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_notice_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_recovery_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_tool_preview_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_tools_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_usage_tests;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tui_saved_window_fixture;
mod tui_standalone_forms;
pub mod tui_terminal;
mod tui_watch_read;
mod typed_ask;
mod unique_json;

pub(crate) mod tool_description;
#[doc(hidden)]
pub mod trace_slot;

mod usage;

pub mod usage_totals;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../tests/support/child_ready.rs"]
pub(crate) mod child_ready;
pub(crate) mod readback;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../tests/support/streaming_provider.rs"]
mod test_streaming_provider;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[path = "../tests/support/watchdog.rs"]
pub(crate) mod test_watchdog;
pub(crate) mod thread_header;
pub(crate) mod thread_observation;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod shared_ui_message_tests {
    use shellboy_protocol::startup::UiLanguage;
    use shellboy_tui::i18n::local;

    #[test]
    fn fixed_messages_are_available_outside_ui_and_evaluate_language_once() {
        assert_eq!(
            local!(UiLanguage::Ja, "\u{65e5}\u{672c}\u{8a9e}", "English"),
            "\u{65e5}\u{672c}\u{8a9e}"
        );
        assert_eq!(
            local!(UiLanguage::En, "\u{65e5}\u{672c}\u{8a9e}", "English"),
            "English"
        );
        let mut evaluations = 0;
        let text = local!(
            {
                evaluations += 1;
                UiLanguage::En
            },
            "\u{65e5}\u{672c}\u{8a9e}",
            "English"
        );
        assert_eq!(text, "English");
        assert_eq!(evaluations, 1);
    }
}

pub mod width_cache;

pub(crate) mod stdin_facts;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod stdin_contract;

/// Pure types and helpers shared by the owner and terminal client.
pub mod shared;

#[cfg(test)]
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[path = "../tests/support/clock.rs"]
mod test_clock;
