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
#[path = "../crates/shellboy-tui/src/frontend/mod.rs"]
pub mod frontend;
pub mod gc;
pub mod history;
pub mod index;
mod input_path;
pub mod instructions;
pub mod ipc;
use shellboy_protocol::json_pointer;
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
pub mod presentation {
    #[cfg(test)]
    pub(crate) use shellboy_tui::presentation::project_display;
    pub use shellboy_tui::presentation::{
        BlockKind, EventClass, MAX_METADATA_BYTES, MarkdownKind, MarkdownToken, NodePresentation,
        OutputStream, PresentationBlock, PresentationField, PresentationKind, PresentationLink,
        PreviewSource, RenderedMarkdown, ReplyState, TIME_TEXT, ToolPresentation, ToolReasonKind,
        branch_marker, compaction_marker, elapsed_text, elapsed_text_localized, ended_text,
        ended_text_localized, fields_of_value, messages, project, render_markdown, revisit_label,
        rows, safe_detail_value, safe_detail_value_for_language, sanitize_plain,
    };
    pub(crate) use shellboy_tui::presentation::{
        CONTEXT_TRIM_TITLE, MAX_FIELDS, expand_tabs, localized_value, markdown_code_blocks,
        project_stream_window,
    };
    pub(crate) mod fields {
        pub(crate) use crate::tui_attempt_fields::attempt_value;
        pub(crate) use shellboy_tui::presentation::fields::*;
    }

    pub mod content_filter;
}
#[path = "../crates/shellboy-tui/src/ui/program_status.rs"]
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
mod tui_attempt_fields;
pub mod terminal_links {
    pub use shellboy_tui::terminal_links::{
        HyperlinkBackend, LinkRegion, LinkSnapshot, SharedLinkSnapshot, valid_link_target,
    };
    pub(crate) use shellboy_tui::terminal_links::{collect_regions, marker_color};
}
pub mod thread_export;
pub mod thread_import;
mod tui_client_operations;
mod tui_host;
mod tui_termination;

pub(crate) mod tool_description;
#[doc(hidden)]
pub mod trace_slot;
#[path = "../crates/shellboy-tui/src/ui/mod.rs"]
pub mod ui;

mod usage;

pub mod usage_totals;

pub(crate) mod readback;
#[cfg(test)]
#[path = "../tests/support/watchdog.rs"]
pub(crate) mod test_watchdog;
pub(crate) mod thread_header;
pub(crate) mod thread_observation;

#[cfg(test)]
mod shared_ui_message_tests {
    use crate::{shared::startup::UiLanguage, ui::i18n::local};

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

#[cfg(test)]
mod stdin_contract;

/// Pure types and helpers shared by the owner and terminal client.
pub mod shared;
