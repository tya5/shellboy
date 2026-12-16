//! Root binding for the attached client. Transport and the worker stay here.
use crate::{
    control::Control,
    protocol::{ApiError, Command, ErrorCode, Response},
    tui_terminal::Native,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use shellboy_tui::host::{ConfigSlashAction, Host, ModelDefaults};
use shellboy_tui::operation_kind::{Context, FieldSeed, OpKind};
use std::path::Path;

pub(crate) type SelectedOwner<'a> = shellboy_tui::selected_history::Owner<'a, Native>;

impl Host for Native {
    type ClientOperation = crate::client_operation::ClientOperation;
    type ContentFilterFacts = crate::shared::content_filter::ContentFilterFacts;
    type Clipboard = dyn crate::frontend::ClipboardBackend;
    type CopyBackend = crate::config::CopyBackend;
    type Config = crate::config::Config;
    type Diagnostics = crate::diagnostics::Diagnostics;
    type Error = ApiError;
    type FormBuilder = crate::tui_form_commands::FormBuilder;

    fn form_definition(
        operation: OpKind,
        context: &Context,
    ) -> (Vec<FieldSeed>, Self::FormBuilder, bool, bool) {
        let (mut fields, builder) = crate::tui_form_commands::definition(operation, context);
        for field in &mut fields {
            field.english_label = crate::tui_catalogue_text::english_form_field_label(
                operation,
                field.name,
                field.label,
            );
        }
        let standalone = builder.is_standalone();
        (
            fields,
            builder,
            !standalone && context.follows_current,
            standalone,
        )
    }

    fn build_form(
        builder: Self::FormBuilder,
        input: shellboy_tui::operation_kind::FormInput<'_>,
    ) -> Result<shellboy_tui::operation_kind::FormSubmission<Self::ClientOperation>, String> {
        crate::tui_form_commands::build(builder, input)
    }

    async fn request_management(
        owner: SelectedOwner<'_>,
        command: Command,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<shellboy_tui::host::ManagementAdmission<Self::Error>, Self::Error> {
        management_request(owner, command, cancel).await
    }

    async fn execute_client_operation(
        operation: Self::ClientOperation,
        config_path: Option<&std::path::Path>,
        data_dir: &std::path::Path,
        cwd: &std::path::Path,
    ) -> Result<shellboy_tui::host::ClientCompletion, Self::Error> {
        let completion = crate::tui_client_operations::execute(
            operation,
            crate::tui_client_operations::ClientContext {
                config_path: config_path.map(ToOwned::to_owned),
                data_dir: data_dir.to_owned(),
                cwd: cwd.to_owned(),
            },
        )
        .await?;
        let mut fields = match completion {
            Value::Object(fields) => fields,
            _ => return Err(invalid_response()),
        };
        fields.remove("protocol_version");
        let ok = fields.remove("ok").and_then(|value| value.as_bool());
        let exit_code = fields.remove("exit_code").and_then(|value| value.as_i64());
        Ok(shellboy_tui::host::ClientCompletion {
            success: ok != Some(false) && exit_code.is_none_or(|code| code == 0),
            exit_code,
            fields,
        })
    }

    fn client_operation_facts(
        operation: &Self::ClientOperation,
        language: shellboy_protocol::startup::UiLanguage,
        observation: Option<(&str, u64)>,
    ) -> shellboy_tui::host::ClientOperationFacts {
        let mutation = operation.effect() != crate::shared::operations::Effect::Inspect;
        shellboy_tui::host::ClientOperationFacts {
            title: crate::tui_catalogue_text::catalogue_label(operation.catalogue(), language),
            mutation,
            observation: observation
                .filter(|_| !mutation)
                .and_then(|(owner, sequence)| {
                    shellboy_tui::inspection_external::request_identity(owner, operation, sequence)
                }),
        }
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

    fn record_client_send(
        diagnostics: &Self::Diagnostics,
        submission: &shellboy_tui::queue_model::KnownSubmission,
        milestone: shellboy_tui::host::SendMilestone,
        thread_id: Option<&str>,
        value: Option<&Value>,
    ) {
        use crate::diagnostics::{DiagnosticIds, MessageSendStage, MessageSendTrace};
        use shellboy_tui::host::SendMilestone;
        let stage = match milestone {
            SendMilestone::Queued => MessageSendStage::Queued,
            SendMilestone::Processing => MessageSendStage::Processing,
            SendMilestone::Saved => MessageSendStage::Saved,
            SendMilestone::Failed => MessageSendStage::Failed,
        };
        diagnostics.record_message_send(
            DiagnosticIds {
                thread_id: value
                    .and_then(|value| value.get("thread_id"))
                    .and_then(Value::as_str)
                    .or(thread_id)
                    .map(str::to_owned),
                ..Default::default()
            },
            MessageSendTrace {
                stage,
                message_id: value
                    .and_then(|value| value.get("message_id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                draft_id: submission.draft_id.clone(),
                revision: submission.revision,
                operation_id: submission.operation_id.clone(),
            },
        );
    }

    fn record_client_drain(
        diagnostics: &Self::Diagnostics,
        stage: shellboy_tui::host::DrainStage,
        end: bool,
        elapsed_ms: u64,
    ) {
        use crate::diagnostics::{ShutdownBoundary, ShutdownScope, ShutdownStage};
        use shellboy_tui::host::DrainStage;
        let stage = match stage {
            DrainStage::DraftEnqueue => ShutdownStage::DraftEnqueue,
            DrainStage::AcceptedSends => ShutdownStage::AcceptedSends,
            DrainStage::DraftSave => ShutdownStage::DraftSave,
            DrainStage::ControlTasks => ShutdownStage::ControlTasks,
            DrainStage::ReadWorkers => ShutdownStage::ReadWorkers,
            DrainStage::Images => ShutdownStage::Images,
            DrainStage::Workers => ShutdownStage::Workers,
        };
        let boundary = if end {
            ShutdownBoundary::End
        } else {
            ShutdownBoundary::Begin
        };
        diagnostics.record_shutdown(ShutdownScope::Frontend, stage, boundary, elapsed_ms);
    }

    fn record_client_lineage(
        diagnostics: &Self::Diagnostics,
        prepared: &shellboy_tui::selected_lineage::Prepared,
    ) {
        diagnostics.record_lineage_query(
            crate::diagnostics::DiagnosticIds::default(),
            prepared.elapsed,
            prepared.queried_roots,
            prepared.discovered,
            prepared.truncated,
        );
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

    fn detect_palette(
        choice: shellboy_protocol::startup::PaletteMode,
    ) -> shellboy_tui::theme::Palette {
        detect_palette(choice)
    }

    fn decode_draft_text(
        text: &str,
        attachments: Vec<shellboy_protocol::draft::UiAttachment>,
    ) -> Result<String, String> {
        crate::draft::decode(text, attachments)
            .map(|(content, _)| content.text)
            .map_err(|error| error.to_string())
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

    fn tool_excerpt_bytes(config: &Self::Config) -> u64 {
        config.limits.tool_excerpt_bytes
    }
    fn management_filter_facts(value: &Value) -> Option<(Self::ContentFilterFacts, bool)> {
        let facts = crate::presentation::content_filter::saved_facts(value)?;
        let limited = facts.limited;
        Some((facts, limited))
    }
    fn attachment_reload_uncertain(error: &Self::Error) -> bool {
        request_may_have_been_applied(error)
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

    fn shutdown_grace_ms(config: &Self::Config) -> u64 {
        config.io.shutdown_grace_ms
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

    fn config_paths(config: &Self::Config) -> (Option<&Path>, Option<&Path>) {
        (
            config.source.as_ref().map(|source| source.path.as_path()),
            config.data_dir.as_deref(),
        )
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

    fn attempt_input_bytes(saved: &str) -> Option<(u64, [u64; 13])> {
        let value = serde_json::from_str(saved).ok()?;
        let bytes = crate::shared::wire_bytes::InputBytes::from_value(&value)?;
        Some((bytes.total, bytes.counts))
    }

    fn is_storage_failure(error: &Self::Error) -> bool {
        error.is_storage_failure()
    }

    fn display_error(error: &Self::Error) -> String {
        crate::config_setup::tui_error(error)
    }

    fn command_title(
        command: &Command,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> String {
        crate::shared::operations::OperationId::from_owner_command(command)
            .map(|id| crate::tui_catalogue_text::catalogue_label(id, language))
            .unwrap_or_else(|| {
                shellboy_tui::i18n::local!(language, "Core の終了", "Shut down Core").to_owned()
            })
    }

    fn error_details(error: &Self::Error) -> String {
        crate::config_setup::tui_error_details(error)
    }

    fn error_fields(error: &Self::Error) -> Option<&Value> {
        error.details.as_ref()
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
        request_may_have_been_applied(error).then(|| details["operation_id"].as_str())
    }

    fn deletion_uncertain(error: &Self::Error) -> bool {
        error
            .details
            .as_ref()
            .and_then(|details| details.get("deletion_outcome_uncertain"))
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    }

    fn json_retained_bytes(value: &serde_json::Value) -> usize {
        crate::memory::json_retained_bytes(value)
    }

    fn operation_notice_error_bytes(error: &Self::Error) -> usize {
        Self::deletion_error_bytes(error) + error.hint.as_ref().map_or(0, String::capacity)
    }

    fn deletion_error_bytes(error: &Self::Error) -> usize {
        error.message.capacity()
            + error
                .details
                .as_ref()
                .map_or(0, crate::memory::json_retained_bytes)
    }

    fn error(code: ErrorCode, message: &'static str) -> ApiError {
        let error = ApiError::new(code, message);
        if code == ErrorCode::CursorEncodingMismatch {
            return error.hint("restart reading without the previous cursor");
        }
        error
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

    async fn check_compose_connection(owner: SelectedOwner<'_>) -> Result<(), Self::Error> {
        compose_call::<Value>(&owner, Command::Status(Default::default()), None)
            .await
            .map(|_| ())
    }

    async fn compose_receipt(
        owner: SelectedOwner<'_>,
        operation: &str,
    ) -> Result<shellboy_tui::host::ComposeReceipt<Self::Error>, Self::Error> {
        use crate::protocol::{DraftImageResult, OperationTarget};
        use shellboy_tui::host::ComposeReceipt;
        let receipt: Value = compose_call(
            &owner,
            Command::OperationGet(OperationTarget {
                operation_id: operation.to_owned(),
            }),
            None,
        )
        .await?;
        match receipt["state"].as_str() {
            Some("completed") => receipt["outcome"].get("result").map(|result| {
                let committed_attachment = match serde_json::from_value(result.clone()) {
                    Ok(DraftImageResult::Committed { attachment }) => Some(attachment.id),
                    _ => None,
                };
                ComposeReceipt::Succeeded {
                    committed_attachment,
                }
            }),
            Some("failed") => receipt["outcome"]
                .get("error")
                .cloned()
                .and_then(|error| serde_json::from_value::<ApiError>(error).ok())
                .map(ComposeReceipt::Failed),
            _ => None,
        }
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::InvalidState,
                format!("Operation {operation} is still unconfirmed"),
            )
        })
    }

    fn uncertain_receipt_operation(error: &ApiError) -> Option<&str> {
        let details = error.details.as_ref()?;
        if !request_may_have_been_applied(error)
            || details["next_operation"]["command"].as_str() != Some("operation.get")
        {
            return None;
        }
        details["operation_id"].as_str()
    }

    fn compose_transport_error(error: &ApiError) -> bool {
        request_may_have_been_applied(error)
            || matches!(
                error.code,
                ErrorCode::AppNotRunning | ErrorCode::ProtocolMismatch
            )
    }

    fn file_prepare_timeout_ms(config: &Self::Config) -> u64 {
        config.io.file_prepare_timeout_ms
    }

    fn copy_backend(config: &Self::Config) -> Self::CopyBackend {
        config.ui.copy_backend
    }

    fn image_acquisition_error(mut error: Self::Error, suffix: &str) -> Self::Error {
        error.message.push_str(suffix);
        error
    }

    fn report_error(error: &Self::Error) -> shellboy_tui::host::ReportError<'_> {
        shellboy_tui::host::ReportError {
            hint: error.hint.as_deref(),
            detail: error.details.as_ref(),
        }
    }

    async fn capture_clipboard_png(
        clipboard: &Self::Clipboard,
        timeout_ms: u64,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<Vec<u8>, Self::Error> {
        let pixels = clipboard.capture(timeout_ms, cancel).await?;
        crate::blocking_projection::work(move || pixels.encode_png()).await?
    }

    async fn copy_clipboard(
        clipboard: &Self::Clipboard,
        text: String,
        backend: Self::CopyBackend,
        max_bytes: usize,
        timeout_ms: u64,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<Option<Vec<u8>>, Self::Error> {
        use crate::attachments::clipboard::CopyOutcome;
        clipboard
            .copy(text, backend, max_bytes, timeout_ms, cancel)
            .await
            .map(|result| match result {
                CopyOutcome::OsCopied => None,
                CopyOutcome::TerminalRequest(bytes) => Some(bytes),
            })
    }

    async fn save_draft(
        owner: SelectedOwner<'_>,
        thread: String,
        mut draft: shellboy_protocol::draft::DraftSnapshot,
        anchor: shellboy_protocol::draft::ViewAnchor,
        follow_tail: bool,
    ) -> Result<(bool, Option<shellboy_protocol::draft::DraftAnchorRefusal>), Self::Error> {
        let expected_source = draft.restored_source.take();
        crate::tui_host::compose_call::<crate::protocol::DraftSaveResult>(
            &owner,
            Command::DraftSave(crate::protocol::DraftSaveArgs {
                expected_thread_revision: expected_source
                    .as_ref()
                    .map(|source| source.selection_revision),
                expected_source_message: expected_source.map(|source| source.message_id),
                thread_id: thread,
                draft: Box::new(draft),
                anchor,
                follow_tail,
            }),
            None,
        )
        .await
        .map(|result| (result.accepted, result.anchor_refusal))
    }

    fn draft_save_consumed(error: &Self::Error) -> bool {
        error.code == ErrorCode::OperationConflict
            && error
                .details
                .as_ref()
                .and_then(|details| details["reason"].as_str())
                == Some("draft_revision_submitted")
    }

    async fn upload_draft_image(
        owner: SelectedOwner<'_>,
        draft: &str,
        bytes: Vec<u8>,
    ) -> Result<shellboy_protocol::draft::UiAttachment, Self::Error> {
        crate::tui_draft_image_transport::upload(&owner, draft, bytes).await
    }

    async fn release_draft_image(
        owner: SelectedOwner<'_>,
        draft: &str,
        attachment: String,
    ) -> Result<(), Self::Error> {
        crate::tui_draft_image_transport::release(&owner, draft, attachment).await
    }

    async fn copy_choices(
        owner: SelectedOwner<'_>,
        language: shellboy_protocol::startup::UiLanguage,
        node: String,
    ) -> Result<shellboy_tui::copy_presentation::CopyOffer, Self::Error> {
        crate::tui_copying::choices(language, &owner, node).await
    }

    async fn copy_text(
        owner: SelectedOwner<'_>,
        language: shellboy_protocol::startup::UiLanguage,
        node: String,
        block: Option<usize>,
        expected_hash: Option<String>,
    ) -> Result<String, Self::Error> {
        crate::tui_copying::text(language, &owner, node, block, expected_hash).await
    }

    async fn submit_announced(
        data: &Path,
        instance: &str,
        command: Command,
        announce: &mut shellboy_tui::host::SubmissionAnnouncement<'_>,
    ) -> Result<Value, ApiError> {
        let reply =
            crate::ipc::call_selected_registering(data, instance, command, None, Some(announce))
                .await?;
        if let Some(error) = reply.error {
            return Err(error);
        }
        reply.result.ok_or_else(invalid_response)
    }

    async fn read_watch_facts(
        owner: SelectedOwner<'_>,
        rows: &[shellboy_protocol::thread_reply::ThreadSummary],
        language: shellboy_protocol::startup::UiLanguage,
    ) -> shellboy_tui::watch::WatchFacts<Self::Error> {
        crate::tui_watch_read::read(&owner, rows, language).await
    }

    async fn read_activity(
        owner: SelectedOwner<'_>,
        config: &Self::Config,
        thread: &str,
        stop: tokio_util::sync::CancellationToken,
    ) -> Result<shellboy_tui::activity_model::Projection<Self::ContentFilterFacts>, Self::Error>
    {
        crate::frontend::activity::read_cancellable(&config.ui, &owner, thread, stop)
            .await
            .map(activity_projection)
    }

    async fn project_activity(
        owner: SelectedOwner<'_>,
        config: &Self::Config,
        thread: &str,
        activity: Option<shellboy_protocol::thread_reply::ThreadActivity>,
        stop: tokio_util::sync::CancellationToken,
    ) -> Result<shellboy_tui::activity_model::Projection<Self::ContentFilterFacts>, Self::Error>
    {
        crate::frontend::activity::project_native(&config.ui, &owner, thread, activity, stop)
            .await
            .map(activity_projection)
    }

    async fn read_pending_queue(
        owner: SelectedOwner<'_>,
        thread: &str,
        pending: &shellboy_protocol::history_reply::HistoryWindowPending,
        known: &[shellboy_tui::queue_model::KnownSubmission],
    ) -> Result<shellboy_tui::queue_model::PendingMessages, Self::Error> {
        crate::tui_native_page::queue(&owner, thread, pending, known).await
    }

    async fn read_receipt_states(
        owner: SelectedOwner<'_>,
        ids: &[String],
    ) -> Result<Vec<(String, shellboy_tui::ui_update::ReceiptStatus)>, Self::Error> {
        crate::tui_native_page::receipts(&owner, ids).await
    }

    async fn read_program_status(
        data_dir: &Path,
        instance: &str,
        selected: Option<String>,
        started: chrono::DateTime<chrono::Utc>,
        seen: std::collections::BTreeSet<(String, String)>,
    ) -> Result<shellboy_tui::program_status::Snapshot, ApiError> {
        crate::tui_program_status::read(
            SelectedOwner::new(data_dir, instance),
            selected,
            started,
            seen,
        )
        .await
    }

    async fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> Result<T, ApiError> {
        let events = matches!(&command, Command::EventsWait(_));
        let compose = matches!(
            &command,
            Command::DraftGet(_)
                | Command::DraftList(_)
                | Command::DraftRestore(_)
                | Command::AttachmentReload(_)
        );
        let malformed = || {
            if events {
                ApiError::new(ErrorCode::ProtocolMismatch, "Invalid events response")
            } else {
                invalid_response()
            }
        };
        let response =
            crate::ipc::call_selected_operation(data_dir, instance, command, None).await?;
        if compose {
            return decode_compose_reply(response);
        }
        if !response.ok {
            return Err(response.error.unwrap_or_else(malformed));
        }
        serde_json::from_value(response.result.ok_or_else(malformed)?).map_err(|_| malformed())
    }

    async fn cancel_messages(
        owner: SelectedOwner<'_>,
        ids: Vec<String>,
    ) -> (
        Option<String>,
        Result<crate::protocol::MessageCancelResult, ApiError>,
    ) {
        use crate::protocol::{MessageCancelArgs, MessageCancelResult};
        let reply = crate::ipc::call_selected_operation(
            owner.data_dir,
            owner.instance,
            Command::MessageCancel(MessageCancelArgs { message_ids: ids }),
            None,
        )
        .await;
        let notification_id = match &reply {
            Ok(response) => Some(response.operation_id.clone()),
            Err(error) => error
                .details
                .as_ref()
                .and_then(|details| details.get("operation_id"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let result = reply.and_then(|response| {
            if response.ok {
                serde_json::from_value::<MessageCancelResult>(
                    response.result.unwrap_or(Value::Null),
                )
                .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Invalid cancellation reply"))
            } else {
                Err(response.error.unwrap_or_else(|| {
                    ApiError::new(
                        ErrorCode::InvalidState,
                        "Cancellation failed without details",
                    )
                }))
            }
        });
        (notification_id, result)
    }

    fn history_error_revision(error: &ApiError) -> Option<u64> {
        error.details.as_ref()?.get("revision")?.as_u64()
    }

    fn uncertain_deletion(message: &'static str) -> ApiError {
        ApiError::new(ErrorCode::IoFailed, message)
            .details(serde_json::json!({"deletion_outcome_uncertain": true}))
    }

    fn validate_draft(
        snapshot: &shellboy_protocol::draft::DraftSnapshot,
        validation: shellboy_tui::host::DraftValidation,
    ) -> Result<(), ApiError> {
        use shellboy_tui::host::DraftValidation;
        match validation {
            DraftValidation::Positions(limit) => crate::draft::validate_positions(snapshot, limit),
            DraftValidation::Restore(limit) => {
                crate::draft::validate_positions(snapshot, limit)?;
                crate::draft::decode(&snapshot.text, snapshot.attachments.clone()).map_err(
                    |_| {
                        ApiError::new(
                            ErrorCode::InvalidState,
                            "Saved attachment order is malformed",
                        )
                    },
                )?;
                Ok(())
            }
            DraftValidation::EditedInputs => crate::draft::submission_input(snapshot).map(|_| ()),
        }
    }

    async fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ApiError> {
        crate::blocking_projection::work(work).await
    }
}

pub(crate) async fn compose_call<T: serde::de::DeserializeOwned>(
    owner: &SelectedOwner<'_>,
    command: Command,
    operation: Option<String>,
) -> Result<T, ApiError> {
    let reply =
        crate::ipc::call_selected_operation(owner.data_dir, owner.instance, command, operation)
            .await?;
    decode_compose_reply(reply)
}

fn decode_compose_reply<T: DeserializeOwned>(reply: Response<Value>) -> Result<T, ApiError> {
    if let Some(error) = reply.error {
        return Err(error);
    }
    let invalid = || ApiError::new(ErrorCode::ProtocolMismatch, "Invalid compose response");
    serde_json::from_value(reply.result.ok_or_else(invalid)?).map_err(|_| invalid())
}

pub(crate) async fn management_request(
    owner: SelectedOwner<'_>,
    command: Command,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<shellboy_tui::host::ManagementAdmission<ApiError>, ApiError> {
    use crate::protocol::CommandPolicy;
    use shellboy_tui::host::ManagementAdmission;
    let is_read_projection = !command.requires_receipt();
    let closes_connection = is_read_projection || matches!(command, Command::Wait(_));
    let response = tokio::select! { biased;
        _ = cancel.cancelled(), if closes_connection => return Err(ApiError::new(ErrorCode::InvalidState, "Observation closed")),
        response = crate::ipc::call_selected_operation(owner.data_dir, owner.instance, command, None) => response,
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => return Ok(management_native_failure(error)),
    };
    let receipt_id = (!is_read_projection).then_some(response.operation_id);
    let result = if response.ok {
        Ok(response.result.unwrap_or(Value::Null))
    } else {
        Err(management_failure(response.error.unwrap_or_else(|| {
            ApiError::new(ErrorCode::IoFailed, "Operation failed without details")
        })))
    };
    Ok(ManagementAdmission { result, receipt_id })
}

fn request_may_have_been_applied(error: &ApiError) -> bool {
    error
        .details
        .as_ref()
        .is_some_and(|details| details["request_may_have_been_applied"].as_bool() == Some(true))
}

fn management_failure(error: ApiError) -> shellboy_tui::host::ManagementFailure<ApiError> {
    let uncertain = request_may_have_been_applied(&error);
    shellboy_tui::host::ManagementFailure {
        uncertain,
        hint: error.hint.clone(),
        detail: error.details.clone(),
        error,
    }
}

pub(crate) fn management_native_failure(
    error: ApiError,
) -> shellboy_tui::host::ManagementAdmission<ApiError> {
    let receipt_id = error
        .details
        .as_ref()
        .and_then(|details| details["operation_id"].as_str())
        .map(str::to_owned);
    shellboy_tui::host::ManagementAdmission {
        result: Err(management_failure(error)),
        receipt_id,
    }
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

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod form_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod slash_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
#[test]
fn motion_configuration_accepts_only_supported_modes_and_defaults_to_on() {
    use crate::config::Config;
    assert!(crate::config::Config::parse("[ui]\nmotion='off'").is_ok());
    assert!(crate::config::Config::parse("[ui]\nmotion='slow'").is_err());
    assert_eq!(
        Config::default().ui.motion,
        shellboy_protocol::startup::MotionMode::On
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod draft_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod browser_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod locale_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod connection_tests;

fn activity_projection(
    projection: crate::frontend::activity::Projection,
) -> shellboy_tui::activity_model::Projection<crate::shared::content_filter::ContentFilterFacts> {
    shellboy_tui::activity_model::Projection {
        snapshot: projection.snapshot,
        observed_at: projection.observed_at,
        tool_calls: projection.tool_calls,
        cancelled_calls: projection.cancelled_calls,
        counts_capped: projection.counts_capped,
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod error_policy_tests {
    use super::*;

    #[test]
    fn compose_reply_preserves_native_errors_and_rejects_bad_results() {
        let mut reply = Response::success("compose", serde_json::json!(7));
        assert_eq!(decode_compose_reply::<u64>(reply.clone()).unwrap(), 7);
        let error = ApiError::new(ErrorCode::OperationConflict, "Native compose conflict")
            .details(serde_json::json!({"draft_revision_submitted": true}));
        reply.error = Some(error.clone());
        assert_eq!(decode_compose_reply::<u64>(reply).unwrap_err(), error);
        let mut missing = Response::success("compose", Value::Null);
        missing.result = None;
        for reply in [
            missing,
            Response::success("compose", serde_json::json!("7")),
        ] {
            let error = decode_compose_reply::<u64>(reply).unwrap_err();
            assert_eq!(error.code, ErrorCode::ProtocolMismatch);
        }
    }

    #[test]
    fn uncertain_deletion_is_not_a_storage_failure_and_keeps_the_native_marker() {
        let error = Native::uncertain_deletion("deletion outcome unavailable");
        assert_eq!(error.code, ErrorCode::IoFailed);
        assert_eq!(error.message, "deletion outcome unavailable");
        assert!(!error.is_storage_failure());
        assert_eq!(
            error.details.unwrap(),
            serde_json::json!({"deletion_outcome_uncertain": true})
        );
    }

    #[test]
    fn image_acquisition_appends_guidance_without_replacing_native_error_facts() {
        let mut error = ApiError::new(ErrorCode::InvalidState, "capture unavailable");
        error.hint = Some("original hint".into());
        error.details = Some(serde_json::json!({"fixture":true}));
        let result = Native::image_acquisition_error(error.clone(), "; attach a file instead");
        assert_eq!(result.code, error.code);
        assert_eq!(result.hint, error.hint);
        assert_eq!(result.details, error.details);
        assert_eq!(result.message, "capture unavailable; attach a file instead");
    }

    #[test]
    fn unexpected_no_rows_is_not_reclassified_as_a_missing_ui_target() {
        let error = crate::app::storage_error(crate::storage::StorageError::Sqlite(
            rusqlite::Error::QueryReturnedNoRows,
        ));
        assert_eq!(error.code, crate::protocol::ErrorCode::SaveFailed);
    }

    #[test]
    fn local_detail_cursor_mismatch_keeps_the_native_restart_hint() {
        let error = Native::error(ErrorCode::CursorEncodingMismatch, "cursor encoding changed");
        assert_eq!(error.code, ErrorCode::CursorEncodingMismatch);
        assert_eq!(error.message, "cursor encoding changed");
        assert_eq!(
            error.hint.as_deref(),
            Some("restart reading without the previous cursor")
        );
    }

    #[test]
    fn lost_management_reply_keeps_native_uncertainty_and_receipt() {
        let id = "00000000-0000-4000-8000-000000000001:00000000-0000-4000-8000-000000000002";
        let details =
            serde_json::json!({"operation_id": id, "request_may_have_been_applied": true});
        let admission = management_native_failure(
            ApiError::new(ErrorCode::IoFailed, "lost reply").details(details.clone()),
        );
        assert_eq!(admission.receipt_id.as_deref(), Some(id));
        let failure = admission.result.expect_err("native failure");
        assert!(failure.uncertain);
        assert_eq!(failure.error.code, ErrorCode::IoFailed);
        assert_eq!(failure.error.message, "lost reply");
        assert_eq!(failure.error.details, Some(details));
    }
}
