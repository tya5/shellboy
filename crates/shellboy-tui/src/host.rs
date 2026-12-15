//! Static capabilities supplied by the binary composition root.
use crate::operation_kind::{Context, FieldSeed, FormInput, FormSubmission, OpKind};
use serde::de::DeserializeOwned;
use shellboy_protocol::{Command, states::ErrorCode};
use std::{future::Future, path::Path};

pub type SubmissionAnnouncement<'a> =
    dyn FnMut(&str) -> Option<tokio::sync::oneshot::Receiver<()>> + Send + 'a;

pub struct ModelDefaults {
    pub connection: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub enum ConfigSlashAction {
    Owner(Box<Command>),
    Check,
}

/// Client milestones, not durable message or Run states.
pub enum SendMilestone {
    Queued,
    Processing,
    Saved,
    Failed,
}

pub enum DrainStage {
    DraftEnqueue,
    AcceptedSends,
    DraftSave,
    ControlTasks,
    ReadWorkers,
    Images,
    Workers,
}

pub enum ComposeReceipt<E> {
    Succeeded {
        committed_attachment: Option<String>,
    },
    Failed(E),
}

pub struct ClientOperationFacts {
    pub title: String,
    pub mutation: bool,
    pub observation: Option<crate::observation_notice::RequestWitness>,
}

pub struct ManagementAdmission<E> {
    pub result: Result<serde_json::Value, ManagementFailure<E>>,
    pub receipt_id: Option<String>,
}

pub struct ManagementFailure<E> {
    pub error: E,
    pub uncertain: bool,
    pub hint: Option<String>,
    pub detail: Option<serde_json::Value>,
}

/// Standalone completion facts; the CLI response stays in Core.
pub struct ClientCompletion {
    pub success: bool,
    pub exit_code: Option<i64>,
    pub fields: serde_json::Map<String, serde_json::Value>,
}

pub enum DraftValidation {
    Positions(u64),
    Restore(u64),
    EditedInputs,
}

pub struct ReportError<'a> {
    pub hint: Option<&'a str>,
    pub detail: Option<&'a serde_json::Value>,
}

pub trait Host: Sized {
    type ClientOperation;
    type Clipboard: Send + Sync + ?Sized;
    type CopyBackend: Send;
    type ContentFilterFacts: Default + PartialEq;
    type Config: Clone;
    type Diagnostics: Clone;
    type Error: std::fmt::Display;
    type FormBuilder: Copy;

    fn form_definition(
        operation: OpKind,
        context: &Context,
    ) -> (Vec<FieldSeed>, Self::FormBuilder, bool, bool);
    fn build_form(
        builder: Self::FormBuilder,
        input: FormInput<'_>,
    ) -> Result<FormSubmission<Self::ClientOperation>, String>;
    fn request_management(
        owner: crate::selected_history::Owner<'_, Self>,
        command: Command,
        cancel: tokio_util::sync::CancellationToken,
    ) -> impl Future<Output = Result<ManagementAdmission<Self::Error>, Self::Error>> + Send;

    fn execute_client_operation(
        operation: Self::ClientOperation,
        config_path: Option<&std::path::Path>,
        data_dir: &std::path::Path,
        cwd: &std::path::Path,
    ) -> impl Future<Output = Result<ClientCompletion, Self::Error>> + Send;

    fn client_operation_facts(
        operation: &Self::ClientOperation,
        language: shellboy_protocol::startup::UiLanguage,
        observation: Option<(&str, u64)>,
    ) -> ClientOperationFacts;

    fn client_confirmation(
        operation: &Self::ClientOperation,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> crate::command_diagnostics::ClientConfirmation<'_>;
    fn form_metadata(
        input: FormInput<'_>,
        selected: Option<&str>,
        help: bool,
    ) -> crate::operation_kind::FormMetadata;
    fn form_condition(
        input: FormInput<'_>,
    ) -> Result<shellboy_protocol::command_args::WaitCondition, String>;

    fn record_client_send(
        diagnostics: &Self::Diagnostics,
        submission: &crate::queue_model::KnownSubmission,
        milestone: SendMilestone,
        thread: Option<&str>,
        result: Option<&serde_json::Value>,
    );
    fn record_client_drain(
        diagnostics: &Self::Diagnostics,
        stage: DrainStage,
        end: bool,
        elapsed_ms: u64,
    );
    fn record_client_lineage(
        diagnostics: &Self::Diagnostics,
        prepared: &crate::selected_lineage::Prepared,
    );

    fn record_ui_history(
        diagnostics: &Self::Diagnostics,
        trace: crate::ui_diagnostics::UiHistoryTrace,
        thread_id: Option<String>,
    );
    fn record_terminal_width(diagnostics: &Self::Diagnostics, width: Option<u8>);

    fn keyboard(config: &Self::Config) -> (&str, &[String]);

    fn language(config: &Self::Config) -> shellboy_protocol::startup::UiLanguage;
    fn detect_palette(choice: shellboy_protocol::startup::PaletteMode) -> crate::theme::Palette;
    fn decode_draft_text(
        text: &str,
        attachments: Vec<shellboy_protocol::draft::UiAttachment>,
    ) -> Result<String, String>;
    fn palette_mode(config: &Self::Config) -> shellboy_protocol::startup::PaletteMode;
    fn describe_calls(config: &Self::Config) -> bool;
    fn live_work_rows(config: &Self::Config) -> usize;
    fn held_input_rows(config: &Self::Config) -> usize;
    fn awaiting_human_rows(config: &Self::Config) -> usize;
    fn paste_fold_chars(config: &Self::Config) -> usize;
    fn paste_fold_lines(config: &Self::Config) -> usize;
    fn help_cache_limits(config: &Self::Config) -> [u64; 4];
    fn thread_details_label(language: shellboy_protocol::startup::UiLanguage) -> String;
    fn tool_excerpt_bytes(config: &Self::Config) -> u64;
    fn management_filter_facts(
        value: &serde_json::Value,
    ) -> Option<(Self::ContentFilterFacts, bool)>;
    fn attachment_reload_uncertain(error: &Self::Error) -> bool;
    fn draft_bytes(config: &Self::Config) -> u64;
    fn body_cache_bytes(config: &Self::Config) -> u64;
    fn layout_cache_bytes(config: &Self::Config) -> u64;
    fn clean_redraw(config: &Self::Config) -> bool;
    fn shutdown_grace_ms(config: &Self::Config) -> u64;
    fn max_fps(config: &Self::Config) -> u32;
    fn motion_enabled(config: &Self::Config) -> bool;
    fn bell_enabled(config: &Self::Config) -> bool;

    fn program_status_enabled(config: &Self::Config) -> bool;
    fn program_status_forced(config: &Self::Config) -> bool;
    fn welcome_setup(
        config: &Self::Config,
        connection: Option<&str>,
        model: Option<&str>,
    ) -> (crate::setup_report::SetupReport, &'static str);
    fn config_paths(config: &Self::Config) -> (Option<&Path>, Option<&Path>);
    fn model_defaults(config: &Self::Config) -> ModelDefaults;
    fn configured_connection(config: &Self::Config, name: Option<&str>) -> Option<String>;
    fn context_threshold(config: &Self::Config, name: Option<&str>, thread: Option<u64>) -> u64;

    fn filter_retained_bytes(facts: &Self::ContentFilterFacts) -> usize;
    fn filter_reason(facts: &Self::ContentFilterFacts) -> Option<&serde_json::Value>;
    fn filter_verdicts(
        facts: &Self::ContentFilterFacts,
    ) -> impl Iterator<Item = (&str, Option<&serde_json::Value>)> + Clone;
    fn is_content_filter(facts: &Self::ContentFilterFacts) -> bool;

    /// Total and ordered category byte counts, only for a validated saved measurement.
    fn attempt_input_bytes(saved: &str) -> Option<(u64, [u64; 13])>;
    fn is_storage_failure(error: &Self::Error) -> bool;
    fn display_error(error: &Self::Error) -> String;
    fn command_title(command: &Command, language: shellboy_protocol::startup::UiLanguage)
    -> String;
    fn error_details(error: &Self::Error) -> String;
    fn error_message(error: &Self::Error) -> &str;
    fn error_fields(error: &Self::Error) -> Option<&serde_json::Value>;
    fn error_code(error: &Self::Error) -> ErrorCode;
    fn stored_recovery_message(reason: &str) -> Option<String>;
    fn unknown_archive(error: &Self::Error) -> Option<Option<&str>>;
    fn deletion_uncertain(error: &Self::Error) -> bool;
    fn json_retained_bytes(value: &serde_json::Value) -> usize;
    fn operation_notice_error_bytes(error: &Self::Error) -> usize;
    fn deletion_error_bytes(error: &Self::Error) -> usize;

    fn error(code: ErrorCode, message: &'static str) -> Self::Error;

    fn config_slash(argument: &str) -> Result<ConfigSlashAction, String>;
    fn config_check() -> Self::ClientOperation;
    fn slash_path(argument: &str, cwd: &Path)
    -> Result<(std::path::PathBuf, String), &'static str>;

    fn ask_slash(argument: &str) -> Result<Command, String>;
    fn scheduled_work_slash(text: &str) -> Result<Command, String>;

    fn file_prepare_timeout_ms(config: &Self::Config) -> u64;
    fn copy_backend(config: &Self::Config) -> Self::CopyBackend;
    fn image_acquisition_error(error: Self::Error, suffix: &str) -> Self::Error;
    fn report_error(error: &Self::Error) -> ReportError<'_>;

    fn capture_clipboard_png(
        clipboard: &Self::Clipboard,
        timeout_ms: u64,
        cancel: tokio_util::sync::CancellationToken,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send;
    fn copy_clipboard(
        clipboard: &Self::Clipboard,
        text: String,
        backend: Self::CopyBackend,
        max_bytes: usize,
        timeout_ms: u64,
        cancel: tokio_util::sync::CancellationToken,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, Self::Error>> + Send;

    fn save_draft(
        owner: crate::selected_history::Owner<'_, Self>,
        thread: String,
        draft: shellboy_protocol::draft::DraftSnapshot,
        anchor: shellboy_protocol::draft::ViewAnchor,
        follow_tail: bool,
    ) -> impl Future<
        Output = Result<(bool, Option<shellboy_protocol::draft::DraftAnchorRefusal>), Self::Error>,
    > + Send;

    fn draft_save_consumed(error: &Self::Error) -> bool;

    fn upload_draft_image(
        owner: crate::selected_history::Owner<'_, Self>,
        draft: &str,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<shellboy_protocol::draft::UiAttachment, Self::Error>> + Send;

    fn release_draft_image(
        owner: crate::selected_history::Owner<'_, Self>,
        draft: &str,
        attachment: String,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    fn copy_choices(
        owner: crate::selected_history::Owner<'_, Self>,
        language: shellboy_protocol::startup::UiLanguage,
        node: String,
    ) -> impl Future<Output = Result<crate::copy_presentation::CopyOffer, Self::Error>> + Send;

    fn copy_text(
        owner: crate::selected_history::Owner<'_, Self>,
        language: shellboy_protocol::startup::UiLanguage,
        node: String,
        block: Option<usize>,
        expected_hash: Option<String>,
    ) -> impl Future<Output = Result<String, Self::Error>> + Send;

    fn submit_announced(
        data_dir: &Path,
        instance: &str,
        command: Command,
        announce: &mut SubmissionAnnouncement<'_>,
    ) -> impl Future<Output = Result<serde_json::Value, Self::Error>> + Send;

    fn check_compose_connection(
        owner: crate::selected_history::Owner<'_, Self>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn compose_receipt(
        owner: crate::selected_history::Owner<'_, Self>,
        operation: &str,
    ) -> impl Future<Output = Result<ComposeReceipt<Self::Error>, Self::Error>> + Send;

    fn uncertain_receipt_operation(error: &Self::Error) -> Option<&str>;
    fn compose_transport_error(error: &Self::Error) -> bool;

    fn read_watch_facts(
        owner: crate::selected_history::Owner<'_, Self>,
        rows: &[shellboy_protocol::thread_reply::ThreadSummary],
        language: shellboy_protocol::startup::UiLanguage,
    ) -> impl Future<Output = crate::watch::WatchFacts<Self::Error>> + Send;

    fn read_activity(
        owner: crate::selected_history::Owner<'_, Self>,
        config: &Self::Config,
        thread: &str,
        stop: tokio_util::sync::CancellationToken,
    ) -> impl Future<
        Output = Result<crate::activity_model::Projection<Self::ContentFilterFacts>, Self::Error>,
    > + Send;

    fn project_activity(
        owner: crate::selected_history::Owner<'_, Self>,
        config: &Self::Config,
        thread: &str,
        activity: Option<shellboy_protocol::thread_reply::ThreadActivity>,
        stop: tokio_util::sync::CancellationToken,
    ) -> impl Future<
        Output = Result<crate::activity_model::Projection<Self::ContentFilterFacts>, Self::Error>,
    > + Send;

    fn read_pending_queue(
        owner: crate::selected_history::Owner<'_, Self>,
        thread: &str,
        pending: &shellboy_protocol::history_reply::HistoryWindowPending,
        known: &[crate::queue_model::KnownSubmission],
    ) -> impl Future<Output = Result<crate::queue_model::PendingMessages, Self::Error>> + Send;

    fn read_receipt_states(
        owner: crate::selected_history::Owner<'_, Self>,
        ids: &[String],
    ) -> impl Future<Output = Result<Vec<(String, crate::ui_update::ReceiptStatus)>, Self::Error>> + Send;

    fn read_program_status(
        data_dir: &Path,
        instance: &str,
        selected: Option<String>,
        started: chrono::DateTime<chrono::Utc>,
        seen: std::collections::BTreeSet<(String, String)>,
    ) -> impl Future<Output = Result<crate::program_status::Snapshot, Self::Error>> + Send;

    fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send;

    fn cancel_messages(
        owner: crate::selected_history::Owner<'_, Self>,
        ids: Vec<String>,
    ) -> impl Future<
        Output = (
            Option<String>,
            Result<shellboy_protocol::thread_reply::MessageCancelResult, Self::Error>,
        ),
    > + Send;
    fn history_error_revision(error: &Self::Error) -> Option<u64>;
    fn uncertain_deletion(message: &'static str) -> Self::Error;
    fn validate_draft(
        snapshot: &shellboy_protocol::draft::DraftSnapshot,
        validation: DraftValidation,
    ) -> Result<(), Self::Error>;

    fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send;
}
