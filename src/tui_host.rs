//! Root binding for the attached client. Transport and the worker stay here.
use crate::{
    control::Control,
    protocol::{ApiError, Command, ErrorCode},
};
use serde::de::DeserializeOwned;
use shellboy_tui::host::{ConfigSlashAction, Host, ModelDefaults};
use shellboy_tui::operation_kind::{Context, FieldSeed, OpKind};
use std::path::Path;

pub(crate) struct Native;
pub(crate) type SelectedOwner<'a> = shellboy_tui::selected_history::Owner<'a, Native>;

pub(crate) async fn wait_events(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
) -> Result<shellboy_protocol::event_reply::EventsWaitResult, ApiError> {
    shellboy_tui::selected_events::wait::<Native>(data_dir, instance, after, more).await
}

pub(crate) async fn wait_scoped_events(
    data_dir: &Path,
    instance: &str,
    after: Option<String>,
    more: bool,
    thread: Option<String>,
) -> Result<shellboy_protocol::event_reply::EventsWaitResult, ApiError> {
    shellboy_tui::selected_events::wait_scoped::<Native>(data_dir, instance, after, more, thread)
        .await
}

pub(crate) fn form_definition(
    operation: OpKind,
    context: &Context,
) -> (Vec<FieldSeed>, <Native as Host>::FormBuilder, bool) {
    Native::form_definition(operation, context)
}

pub(crate) fn build_form(
    builder: <Native as Host>::FormBuilder,
    input: shellboy_tui::operation_kind::FormInput<'_>,
) -> Result<shellboy_tui::operation_kind::FormSubmission<<Native as Host>::ClientOperation>, String>
{
    Native::build_form(builder, input)
}
pub(crate) fn client_confirmation(
    operation: &crate::client_operation::ClientOperation,
    language: shellboy_protocol::startup::UiLanguage,
) -> shellboy_tui::command_diagnostics::ClientConfirmation<'_> {
    Native::client_confirmation(operation, language)
}

pub(crate) fn form_metadata(
    input: shellboy_tui::operation_kind::FormInput<'_>,
    selected: Option<&str>,
    help: bool,
) -> shellboy_tui::operation_kind::FormMetadata {
    Native::form_metadata(input, selected, help)
}
pub(crate) fn form_condition(
    input: shellboy_tui::operation_kind::FormInput<'_>,
) -> Result<shellboy_protocol::command_args::WaitCondition, String> {
    Native::form_condition(input)
}

impl Host for Native {
    type ClientOperation = crate::client_operation::ClientOperation;
    type ContentFilterFacts = crate::shared::content_filter::ContentFilterFacts;
    type Config = crate::config::Config;
    type Diagnostics = crate::diagnostics::Diagnostics;
    type Error = ApiError;
    type FormBuilder = crate::tui_form_commands::FormBuilder;

    fn form_definition(
        operation: OpKind,
        context: &Context,
    ) -> (Vec<FieldSeed>, Self::FormBuilder, bool) {
        let (fields, builder) = crate::tui_form_commands::definition(operation, context);
        let follows_current = matches!(builder, crate::tui_form_commands::FormBuilder::Owner(_))
            && context.follows_current;
        (fields, builder, follows_current)
    }

    fn build_form(
        builder: Self::FormBuilder,
        input: shellboy_tui::operation_kind::FormInput<'_>,
    ) -> Result<shellboy_tui::operation_kind::FormSubmission<Self::ClientOperation>, String> {
        crate::tui_form_commands::build(builder, input)
    }

    fn client_confirmation(
        operation: &Self::ClientOperation,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> shellboy_tui::command_diagnostics::ClientConfirmation<'_> {
        use crate::{
            client_operation::ClientOperation,
            tui_catalogue_text::{catalogue_label, text_for},
        };
        use shellboy_tui::command_diagnostics::{
            ClientConfirmation, ClientConfirmationKind as Kind,
        };
        let id = operation.catalogue();
        let effect = operation.effect();
        ClientConfirmation {
            label: catalogue_label(id, language),
            meaning: text_for(id.meaning_text(), language),
            effect: text_for(effect.text(), language),
            requires_confirmation: effect != crate::shared::operations::Effect::Inspect,
            kind: match operation {
                ClientOperation::Config(_) => Kind::Config,
                ClientOperation::Exec(options) => Kind::Exec {
                    thread: options.thread_id.as_deref(),
                    repairs: options.max_repairs,
                    timeout: options.timeout_ms,
                },
                ClientOperation::Rag { options, .. } => Kind::Rag {
                    database: options.db.as_deref(),
                    semantic: matches!(
                        options.command,
                        crate::rag::RagCommand::Index {
                            mode: crate::rag::IndexMode::Semantic,
                            ..
                        }
                    ),
                },
                ClientOperation::Docs(_) => Kind::Docs,
            },
        }
    }

    fn form_metadata(
        input: shellboy_tui::operation_kind::FormInput<'_>,
        selected: Option<&str>,
        help: bool,
    ) -> shellboy_tui::operation_kind::FormMetadata {
        crate::tui_catalogue_text::form_metadata(input, selected, help)
    }

    fn form_condition(
        input: shellboy_tui::operation_kind::FormInput<'_>,
    ) -> Result<shellboy_protocol::command_args::WaitCondition, String> {
        crate::tui_form_commands::condition(input)
    }

    fn record_ui_history(
        diagnostics: &Self::Diagnostics,
        trace: shellboy_tui::ui_diagnostics::UiHistoryTrace,
        thread_id: Option<String>,
    ) {
        diagnostics.record_ui_history(trace, thread_id);
    }

    fn record_terminal_width(diagnostics: &Self::Diagnostics, width: Option<u8>) {
        diagnostics.record_terminal_width(width);
    }

    fn keyboard(config: &Self::Config) -> (&str, &[String]) {
        (&config.ui.send_key, &config.ui.newline_keys)
    }

    fn language(config: &Self::Config) -> shellboy_protocol::startup::UiLanguage {
        config.ui.language
    }

    fn palette_mode(config: &Self::Config) -> shellboy_protocol::startup::PaletteMode {
        config.ui.palette
    }

    fn describe_calls(config: &Self::Config) -> bool {
        config.shell.describe_calls
    }

    fn live_work_rows(config: &Self::Config) -> usize {
        config.ui.live_work_rows
    }

    fn held_input_rows(config: &Self::Config) -> usize {
        config.ui.held_input_rows
    }

    fn awaiting_human_rows(config: &Self::Config) -> usize {
        config.ui.awaiting_human_rows
    }

    fn paste_fold_chars(config: &Self::Config) -> usize {
        config.ui.paste_fold_chars
    }

    fn paste_fold_lines(config: &Self::Config) -> usize {
        config.ui.paste_fold_lines
    }

    fn help_cache_limits(config: &Self::Config) -> [u64; 4] {
        let cache = &config.cache;
        [
            cache.body_bytes,
            cache.layout_bytes,
            cache.history_bytes,
            cache.attachment_base64_bytes,
        ]
    }

    fn thread_details_label(language: shellboy_protocol::startup::UiLanguage) -> String {
        crate::tui_catalogue_text::catalogue_label(
            crate::shared::operations::OperationId::ThreadGet,
            language,
        )
    }

    fn draft_bytes(config: &Self::Config) -> u64 {
        config.limits.draft_bytes
    }

    fn body_cache_bytes(config: &Self::Config) -> u64 {
        config.cache.body_bytes
    }

    fn layout_cache_bytes(config: &Self::Config) -> u64 {
        config.cache.layout_bytes
    }

    fn clean_redraw(config: &Self::Config) -> bool {
        config.ui.clean_redraw
    }

    fn max_fps(config: &Self::Config) -> u32 {
        config.ui.max_fps
    }

    fn motion_enabled(config: &Self::Config) -> bool {
        config.ui.motion == shellboy_protocol::startup::MotionMode::On
    }

    fn bell_enabled(config: &Self::Config) -> bool {
        config.ui.bell
    }

    fn program_status_enabled(config: &Self::Config) -> bool {
        config.ui.program_status != crate::config::ProgramStatus::Off
    }

    fn program_status_forced(config: &Self::Config) -> bool {
        config.ui.program_status == crate::config::ProgramStatus::On
    }

    fn welcome_setup(
        config: &Self::Config,
        connection: Option<&str>,
        model: Option<&str>,
    ) -> (shellboy_tui::setup_report::SetupReport, &'static str) {
        use crate::config_setup::{MINIMAL, credential_set, report};
        (report(config, connection, model, credential_set), MINIMAL)
    }

    fn model_defaults(config: &Self::Config) -> ModelDefaults {
        let config = config.current();
        let effort = config
            .default_connection
            .as_ref()
            .and_then(|name| config.connections.get(name))
            .and_then(|connection| connection.default_effort.clone());
        ModelDefaults {
            connection: config.default_connection,
            model: config.default_model,
            effort,
        }
    }

    fn configured_connection(config: &Self::Config, name: Option<&str>) -> Option<String> {
        let config = config.current();
        let name = name.or(config.default_connection.as_deref())?;
        config
            .connections
            .contains_key(name)
            .then(|| name.to_owned())
    }

    fn context_threshold(config: &Self::Config, name: Option<&str>, thread: Option<u64>) -> u64 {
        let config = config.current();
        crate::config::auto_at_tokens_for(
            thread,
            name.and_then(|name| config.connections.get(name)),
        )
    }

    fn filter_retained_bytes(facts: &Self::ContentFilterFacts) -> usize {
        use crate::{memory::json_retained_bytes, shared::content_filter::FilterFact};
        facts.reason.as_ref().map_or(0, json_retained_bytes)
            + facts.next_actions.capacity() * std::mem::size_of::<String>()
            + facts
                .next_actions
                .iter()
                .map(String::capacity)
                .sum::<usize>()
            + facts.facts.capacity() * std::mem::size_of::<FilterFact>()
            + facts
                .facts
                .iter()
                .map(|fact| {
                    fact.path.capacity() + fact.value.as_ref().map_or(0, json_retained_bytes)
                })
                .sum::<usize>()
    }

    fn filter_reason(facts: &Self::ContentFilterFacts) -> Option<&serde_json::Value> {
        crate::presentation::content_filter::reason(facts)
    }

    fn filter_verdicts(
        facts: &Self::ContentFilterFacts,
    ) -> impl Iterator<Item = (&str, Option<&serde_json::Value>)> + Clone {
        crate::presentation::content_filter::verdicts(facts)
    }

    fn is_content_filter(facts: &Self::ContentFilterFacts) -> bool {
        facts.is_content_filter()
    }

    fn error_message(error: &Self::Error) -> &str {
        &error.message
    }

    fn error_code(error: &Self::Error) -> ErrorCode {
        error.code
    }

    fn stored_recovery_message(reason: &str) -> Option<String> {
        serde_json::from_str::<ApiError>(reason)
            .ok()
            .map(|error| crate::config_setup::tui_error(&error))
    }

    fn unknown_archive(error: &Self::Error) -> Option<Option<&str>> {
        let details = error.details.as_ref()?;
        (details["request_may_have_been_applied"].as_bool() == Some(true))
            .then(|| details["operation_id"].as_str())
    }

    fn deletion_uncertain(error: &Self::Error) -> bool {
        error
            .details
            .as_ref()
            .and_then(|details| details.get("deletion_outcome_uncertain"))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    }

    fn deletion_error_bytes(error: &Self::Error) -> usize {
        error.message.capacity()
            + error
                .details
                .as_ref()
                .map_or(0, crate::memory::json_retained_bytes)
    }

    fn error(code: ErrorCode, message: &'static str) -> ApiError {
        ApiError::new(code, message)
    }

    fn config_slash(argument: &str) -> Result<ConfigSlashAction, String> {
        crate::cli::config_slash(argument)
    }

    fn config_check() -> Self::ClientOperation {
        Self::ClientOperation::Config(crate::config_setup::ConfigCommand::Check)
    }

    fn slash_path(
        argument: &str,
        cwd: &Path,
    ) -> Result<(std::path::PathBuf, String), &'static str> {
        crate::input_path::slash_path(argument, cwd)
    }

    fn ask_slash(argument: &str) -> Result<Command, String> {
        crate::cli::ask_slash(argument)
    }

    fn scheduled_work_slash(text: &str) -> Result<Command, String> {
        crate::cli::scheduled_work_slash(text)
    }

    async fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> Result<T, ApiError> {
        let events = matches!(&command, Command::EventsWait(_));
        let malformed = || {
            if events {
                ApiError::new(ErrorCode::ProtocolMismatch, "Invalid events response")
            } else {
                invalid_response()
            }
        };
        let response =
            crate::ipc::call_selected_operation(data_dir, instance, command, None).await?;
        if !response.ok {
            return Err(response.error.unwrap_or_else(malformed));
        }
        serde_json::from_value(response.result.ok_or_else(malformed)?).map_err(|_| malformed())
    }

    async fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        crate::blocking_projection::work(work).await
    }
}

pub(crate) async fn presentation_work<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    Native::projection_work(work).await
}

pub(crate) fn config_slash(argument: &str) -> Result<ConfigSlashAction, String> {
    Native::config_slash(argument)
}

pub(crate) fn config_check() -> crate::client_operation::ClientOperation {
    Native::config_check()
}

pub(crate) fn slash_path(
    argument: &str,
    cwd: &Path,
) -> Result<(std::path::PathBuf, String), &'static str> {
    Native::slash_path(argument, cwd)
}

pub(crate) fn ask_slash(argument: &str) -> Result<Command, String> {
    Native::ask_slash(argument)
}

pub(crate) fn scheduled_work_slash(text: &str) -> Result<Command, String> {
    Native::scheduled_work_slash(text)
}

pub(crate) fn record_ui_history(
    diagnostics: &crate::diagnostics::Diagnostics,
    trace: shellboy_tui::ui_diagnostics::UiHistoryTrace,
    thread_id: Option<String>,
) {
    Native::record_ui_history(diagnostics, trace, thread_id);
}

pub(crate) fn record_terminal_width(
    diagnostics: &crate::diagnostics::Diagnostics,
    width: Option<u8>,
) {
    Native::record_terminal_width(diagnostics, width);
}

pub(crate) fn filter_retained_bytes(
    facts: &crate::shared::content_filter::ContentFilterFacts,
) -> usize {
    Native::filter_retained_bytes(facts)
}

pub(crate) fn filter_reason(
    facts: &crate::shared::content_filter::ContentFilterFacts,
) -> Option<&serde_json::Value> {
    Native::filter_reason(facts)
}

pub(crate) fn filter_verdicts(
    facts: &crate::shared::content_filter::ContentFilterFacts,
) -> impl Iterator<Item = (&str, Option<&serde_json::Value>)> + Clone {
    Native::filter_verdicts(facts)
}

pub(crate) fn is_content_filter(facts: &crate::shared::content_filter::ContentFilterFacts) -> bool {
    Native::is_content_filter(facts)
}

pub(crate) fn error_message(error: &ApiError) -> &str {
    Native::error_message(error)
}

pub(crate) fn error_code(error: &ApiError) -> ErrorCode {
    Native::error_code(error)
}

pub(crate) fn stored_recovery_message(reason: &str) -> Option<String> {
    Native::stored_recovery_message(reason)
}

pub(crate) fn unknown_archive(error: &ApiError) -> Option<Option<&str>> {
    Native::unknown_archive(error)
}

pub(crate) fn deletion_uncertain(error: &ApiError) -> bool {
    Native::deletion_uncertain(error)
}

pub(crate) fn deletion_error_bytes(error: &ApiError) -> usize {
    Native::deletion_error_bytes(error)
}

pub(crate) fn error(code: ErrorCode, message: &'static str) -> ApiError {
    Native::error(code, message)
}

pub(crate) fn keyboard(config: &crate::config::Config) -> (&str, &[String]) {
    Native::keyboard(config)
}

pub(crate) fn language(config: &crate::config::Config) -> shellboy_protocol::startup::UiLanguage {
    Native::language(config)
}

pub(crate) fn palette_mode(
    config: &crate::config::Config,
) -> shellboy_protocol::startup::PaletteMode {
    Native::palette_mode(config)
}

pub(crate) fn describe_calls(config: &crate::config::Config) -> bool {
    Native::describe_calls(config)
}

pub(crate) fn live_work_rows(config: &crate::config::Config) -> usize {
    Native::live_work_rows(config)
}

pub(crate) fn held_input_rows(config: &crate::config::Config) -> usize {
    Native::held_input_rows(config)
}

pub(crate) fn awaiting_human_rows(config: &crate::config::Config) -> usize {
    Native::awaiting_human_rows(config)
}

pub(crate) fn paste_fold_chars(config: &crate::config::Config) -> usize {
    Native::paste_fold_chars(config)
}

pub(crate) fn paste_fold_lines(config: &crate::config::Config) -> usize {
    Native::paste_fold_lines(config)
}

pub(crate) fn help_cache_limits(config: &crate::config::Config) -> [u64; 4] {
    Native::help_cache_limits(config)
}

pub(crate) fn thread_details_label(language: shellboy_protocol::startup::UiLanguage) -> String {
    Native::thread_details_label(language)
}

pub(crate) fn draft_bytes(config: &crate::config::Config) -> u64 {
    Native::draft_bytes(config)
}

pub(crate) fn body_cache_bytes(config: &crate::config::Config) -> u64 {
    Native::body_cache_bytes(config)
}

pub(crate) fn layout_cache_bytes(config: &crate::config::Config) -> u64 {
    Native::layout_cache_bytes(config)
}

pub(crate) fn clean_redraw(config: &crate::config::Config) -> bool {
    Native::clean_redraw(config)
}

pub(crate) fn max_fps(config: &crate::config::Config) -> u32 {
    Native::max_fps(config)
}

pub(crate) fn motion_enabled(config: &crate::config::Config) -> bool {
    Native::motion_enabled(config)
}

pub(crate) fn bell_enabled(config: &crate::config::Config) -> bool {
    Native::bell_enabled(config)
}

pub(crate) fn program_status_enabled(config: &crate::config::Config) -> bool {
    Native::program_status_enabled(config)
}

pub(crate) fn program_status_forced(config: &crate::config::Config) -> bool {
    Native::program_status_forced(config)
}

pub(crate) fn welcome_setup(
    config: &crate::config::Config,
    connection: Option<&str>,
    model: Option<&str>,
) -> (shellboy_tui::setup_report::SetupReport, &'static str) {
    Native::welcome_setup(config, connection, model)
}

pub(crate) fn model_defaults(config: &crate::config::Config) -> ModelDefaults {
    Native::model_defaults(config)
}

pub(crate) fn configured_connection(
    config: &crate::config::Config,
    name: Option<&str>,
) -> Option<String> {
    Native::configured_connection(config, name)
}

pub(crate) fn context_threshold(
    config: &crate::config::Config,
    name: Option<&str>,
    thread: Option<u64>,
) -> u64 {
    Native::context_threshold(config, name, thread)
}

pub(crate) async fn compose_call<T: serde::de::DeserializeOwned>(
    owner: &SelectedOwner<'_>,
    command: Command,
    operation: Option<String>,
) -> Result<T, ApiError> {
    let reply =
        crate::ipc::call_selected_operation(owner.data_dir, owner.instance, command, operation)
            .await?;
    if let Some(error) = reply.error {
        return Err(error);
    }
    let invalid = || ApiError::new(ErrorCode::ProtocolMismatch, "Invalid compose response");
    serde_json::from_value(reply.result.ok_or_else(invalid)?).map_err(|_| invalid())
}

pub(crate) fn invalid_response() -> ApiError {
    shellboy_tui::selected_history::invalid_response::<Native>()
}

fn compose_data_dir(control: &Control) -> &std::path::Path {
    control
        .store
        .database
        .path()
        .parent()
        .expect("owner database has a directory")
}

pub(crate) fn selected_owner(control: &Control) -> SelectedOwner<'_> {
    SelectedOwner::new(compose_data_dir(control), &control.store.instance_id)
}

pub(crate) fn detect_palette(
    choice: shellboy_protocol::startup::PaletteMode,
) -> shellboy_tui::theme::Palette {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let term = std::env::var("TERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let color = std::env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let rich = term != "dumb"
        && (term.contains("256color") || matches!(color.as_str(), "truecolor" | "24bit"));
    shellboy_tui::theme::Palette::from_capabilities(choice, no_color, rich)
}
