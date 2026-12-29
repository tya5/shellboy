//! Synthetic facts for private UI tests, not a substitute for Core policy.
use crate::host::{ConfigSlashAction, Host, ModelDefaults};
use crate::operation_kind::{
    Context, FieldKind, FieldSeed, FormInput, FormMetadata, FormSubmission, OpKind,
};
use serde::de::DeserializeOwned;
use shellboy_protocol::{
    Command,
    startup::{MotionMode, PaletteMode, UiLanguage},
    states::ErrorCode,
};
use std::{future::Future, path::Path};

pub(crate) struct TestHost<C = std::convert::Infallible>(std::marker::PhantomData<C>);

tokio::task_local! {
    static DRAFT_VALIDATION: std::cell::Cell<Option<(
        shellboy_protocol::draft::DraftSnapshot,
        crate::host::DraftValidation,
        bool,
    )>>;
}

tokio::task_local! {
    pub(crate) static QUEUE_CANCEL: std::cell::Cell<Option<(
        Vec<String>, shellboy_protocol::thread_reply::MessageCancelResult,
    )>>;
    pub(crate) static QUEUE_RESTORE: std::cell::Cell<Option<(
        String, shellboy_protocol::draft::DraftSnapshot,
    )>>;
}

pub(crate) fn expecting_draft_validation<T>(
    snapshot: shellboy_protocol::draft::DraftSnapshot,
    validation: crate::host::DraftValidation,
    run: impl FnOnce() -> T,
) -> T {
    DRAFT_VALIDATION.sync_scope(
        std::cell::Cell::new(Some((snapshot, validation, false))),
        || {
            let result = run();
            assert!(DRAFT_VALIDATION.with(std::cell::Cell::take).is_none());
            result
        },
    )
}

pub(crate) async fn expecting_fresh_restore<T>(
    snapshot: Option<shellboy_protocol::draft::DraftSnapshot>,
    limit: u64,
    run: impl Future<Output = T>,
) -> T {
    let expected =
        snapshot.map(|draft| (draft, crate::host::DraftValidation::Restore(limit), true));
    DRAFT_VALIDATION
        .scope(std::cell::Cell::new(expected), async {
            let result = run.await;
            assert!(DRAFT_VALIDATION.with(std::cell::Cell::take).is_none());
            result
        })
        .await
}

pub(super) type TraceLog =
    std::sync::Arc<std::sync::Mutex<Vec<(crate::ui_diagnostics::UiHistoryTrace, Option<String>)>>>;

#[derive(Clone)]
pub(crate) struct Facts {
    pub(super) language: UiLanguage,
    pub(super) send_key: String,
    pub(super) newline_keys: Vec<String>,
    pub(super) body_cache_bytes: u64,
    pub(super) layout_cache_bytes: u64,
    pub(super) live_work_rows: usize,
    pub(super) clean_redraw: bool,
    pub(super) program_status: bool,
    pub(super) bell: bool,
    pub(super) configured: bool,
    pub(super) config_path: Option<std::path::PathBuf>,
    pub(super) config_present: bool,
    pub(super) data_dir: Option<std::path::PathBuf>,
    pub(super) motion: MotionMode,
}

impl Facts {
    pub(crate) fn with_language(language: UiLanguage) -> Self {
        Self {
            language,
            ..Self::default()
        }
    }
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            language: UiLanguage::En,
            send_key: "Enter".into(),
            newline_keys: vec!["Ctrl+J".into(), "Shift+Enter".into()],
            body_cache_bytes: 1_048_576,
            layout_cache_bytes: 1_048_576,
            live_work_rows: 3,
            clean_redraw: false,
            program_status: false,
            bell: false,
            configured: false,
            config_path: None,
            config_present: false,
            data_dir: None,
            motion: MotionMode::On,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TestError {
    code: ErrorCode,
    message: String,
    detail: Option<String>,
    unknown_receipt: Option<String>,
    fields: Option<serde_json::Value>,
}

impl TestError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
            unknown_receipt: None,
            fields: None,
        }
    }

    pub(super) fn with_unknown_receipt(mut self, id: &str) -> Self {
        self.unknown_receipt = Some(id.to_owned());
        self
    }

    pub(super) fn with_fields(mut self, fields: serde_json::Value) -> Self {
        self.fields = Some(fields);
        self
    }

    pub(super) fn with_detail(mut self, detail: String) -> Self {
        self.detail = Some(detail);
        self
    }
}

impl std::fmt::Display for TestError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FilterFacts {
    pub(super) reason: serde_json::Value,
    pub(super) verdicts: Vec<(&'static str, Option<serde_json::Value>)>,
}

impl FilterFacts {
    pub(crate) fn new(
        reason: serde_json::Value,
        verdicts: Vec<(&'static str, Option<serde_json::Value>)>,
    ) -> Self {
        Self { reason, verdicts }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FixtureOperation {
    Confirm(String),
    Inspect,
}

pub(crate) trait FixtureClient: Sized + Send + 'static {
    fn from_fixture(operation: FixtureOperation) -> Self;
    fn fixture(&self) -> &FixtureOperation;
    fn execute(
        self,
    ) -> impl Future<Output = Result<crate::host::ClientCompletion, TestError>> + Send {
        async {
            Err(TestError::new(
                ErrorCode::AppNotRunning,
                "No standalone execution in UI fixture",
            ))
        }
    }
    fn selected<T: DeserializeOwned>(
        _: Command,
    ) -> impl Future<Output = Result<T, TestError>> + Send {
        async { panic!("owner transport is not a UI-only fixture") }
    }
}

impl FixtureClient for FixtureOperation {
    fn from_fixture(operation: FixtureOperation) -> Self {
        operation
    }
    fn fixture(&self) -> &FixtureOperation {
        self
    }
}

impl FixtureClient for std::convert::Infallible {
    fn from_fixture(operation: FixtureOperation) -> Self {
        panic!("unexpected client operation outside editor fixture: {operation:?}")
    }
    fn fixture(&self) -> &FixtureOperation {
        match *self {}
    }
}

impl<C: FixtureClient> Host for TestHost<C> {
    type ClientOperation = C;
    type ContentFilterFacts = FilterFacts;
    type Clipboard = ();
    type CopyBackend = ();
    type Config = Facts;
    type Diagnostics = TraceLog;
    type Error = TestError;
    type FormBuilder = ();
    fn form_definition(
        operation: OpKind,
        context: &Context,
    ) -> (Vec<FieldSeed>, Self::FormBuilder, bool, bool) {
        use FieldKind::{Boolean, Multiline, Text};
        use OpKind::*;
        let seed = FieldSeed::new;
        let fields = match operation {
            Wait => vec![seed("target", "Target", context.turn.clone(), Text)],
            ThreadCreate => (0..16)
                .map(|_| seed("path", "Fixture path", String::new(), Text))
                .chain([seed("parent", "Parent fixture", String::new(), Text)])
                .collect(),
            ThreadGet => vec![seed(
                "thread",
                "Thread fixture",
                context.thread.clone(),
                Text,
            )],
            ThreadDelete => vec![FieldSeed {
                english_label: "Fixture target",
                ..seed("thread", "対象例", context.thread.clone(), Text)
            }],
            RunGet => vec![seed("run", "Run fixture", context.run.clone(), Text)],
            RunRetry | RunStop => vec![seed(
                "run",
                "Run fixture",
                context.current_run.clone(),
                Text,
            )],
            ThreadPrune => vec![
                seed("thread", "Thread fixture", context.thread.clone(), Text),
                seed("before", "Before fixture", context.node.clone(), Text),
                seed("dry_run", "Dry run fixture", "true".into(), Boolean),
            ],
            MessageSend | Exec => vec![
                seed("thread", "Thread fixture", context.thread.clone(), Text),
                seed("schema", "Schema fixture", String::new(), Text),
                seed("text", "Text fixture", "hello".into(), Multiline),
            ],
            Status => vec![seed("all", "Boolean fixture", "false".into(), Boolean)],
            _ => vec![],
        };
        (
            fields,
            (),
            context.follows_current,
            matches!(operation, Exec | ConfigInit | ConfigCheck),
        )
    }

    fn build_form(
        _: (),
        input: FormInput<'_>,
    ) -> Result<FormSubmission<Self::ClientOperation>, String> {
        let value = |key| {
            input
                .fields
                .iter()
                .find_map(|(name, value)| (*name == key).then_some(*value))
                .unwrap_or("")
        };
        match input.operation {
            OpKind::Exec | OpKind::ConfigInit => Ok(FormSubmission::Client(C::from_fixture(
                FixtureOperation::Confirm(value("text").to_owned()),
            ))),
            OpKind::ConfigCheck => Ok(FormSubmission::Client(C::from_fixture(
                FixtureOperation::Inspect,
            ))),
            OpKind::MessageSend => Ok(FormSubmission::Client(C::from_fixture(
                FixtureOperation::Confirm(value("text").to_owned()),
            ))),
            OpKind::ThreadGet => Ok(FormSubmission::Owner(Box::new(Command::ThreadGet(
                shellboy_protocol::command_args::ThreadGetArgs {
                    include_execution: false,
                    thread_id: Some(value("thread").into()),
                    display: true,
                },
            )))),
            OpKind::RunRetry => Ok(FormSubmission::Owner(Box::new(Command::RunRetry(
                shellboy_protocol::execution::RunRetryArgs::exact(value("run").into()),
            )))),
            OpKind::RunStop => Ok(FormSubmission::Owner(Box::new(Command::RunStop(
                shellboy_protocol::execution::RunStopTarget::exact(value("run").into()),
            )))),
            OpKind::Status if matches!(value("all"), "true" | "false") => Ok(
                FormSubmission::Owner(Box::new(Command::Status(Default::default()))),
            ),
            OpKind::Status => Err("Invalid fixture choice".into()),
            operation => panic!("unconfigured submission fixture: {operation:?}"),
        }
    }

    async fn request_management(
        _: crate::selected_history::Owner<'_, Self>,
        _: Command,
        _: tokio_util::sync::CancellationToken,
    ) -> Result<crate::host::ManagementAdmission<Self::Error>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn execute_client_operation(
        operation: Self::ClientOperation,
        _: Option<&std::path::Path>,
        _: &std::path::Path,
        _: &std::path::Path,
    ) -> Result<crate::host::ClientCompletion, Self::Error> {
        operation.execute().await
    }

    fn client_operation_facts(
        _: &Self::ClientOperation,
        _: UiLanguage,
        _: Option<(&str, u64)>,
    ) -> crate::host::ClientOperationFacts {
        crate::host::ClientOperationFacts {
            title: String::new(),
            mutation: false,
            observation: None,
        }
    }

    fn client_confirmation(
        operation: &Self::ClientOperation,
        _: UiLanguage,
    ) -> crate::command_diagnostics::ClientConfirmation<'_> {
        use crate::command_diagnostics::{ClientConfirmation, ClientConfirmationKind};
        ClientConfirmation {
            label: "Client fixture".into(),
            meaning: "Synthetic client operation",
            effect: "Fixture effect",
            requires_confirmation: matches!(operation.fixture(), FixtureOperation::Confirm(_)),
            kind: ClientConfirmationKind::Exec {
                thread: None,
                repairs: 2,
                timeout: 1000,
            },
        }
    }

    fn form_metadata(input: FormInput<'_>, selected: Option<&str>, help: bool) -> FormMetadata {
        use crate::operation_kind::{FormFieldMetadata, FormHelpMetadata};
        let (label, path, marker): (&str, &[&str], &str) = match input.operation {
            OpKind::Wait => ("Observe fixture", &["wait"], ""),
            OpKind::IndexProbe => ("Probe fixture", &["index", "probe"], ""),
            OpKind::ThreadDeletePreview => ("Preview fixture", &["thread", "delete-preview"], ""),
            OpKind::ThreadSet => ("Saved fixture", &["thread", "set"], "[saved]"),
            OpKind::RunStop => ("Stop fixture", &["run", "stop"], "[runtime]"),
            OpKind::RunGet => ("Inspect fixture", &["run", "get"], ""),
            OpKind::ConfigInit => ("Initialize fixture", &["config", "init"], ""),
            _ => ("Fixture action", &["fixture"], ""),
        };
        FormMetadata {
            label,
            path,
            list_marker: marker,
            meaning: "Synthetic metadata",
            effect: "Read",
            verb: if input.operation == OpKind::ConfigInit {
                crate::key_hints::EnterVerb::Execute
            } else {
                crate::key_hints::EnterVerb::Display
            },
            verb_label: if input.language == UiLanguage::Ja {
                "表示"
            } else {
                "Display"
            },
            field: selected.map(|_| FormFieldMetadata {
                label: if input.language == UiLanguage::Ja {
                    "対象例"
                } else {
                    "Fixture target"
                },
                help: "Fixture field help",
                origin: "Fixture source",
                reference_origin: false,
                discovery: "",
                has_discovery: false,
                kind: "Text",
                cli_default: None,
                tui_default: None,
                choices: vec![],
            }),
            help: help.then(|| FormHelpMetadata {
                arguments: vec![("--fixture", false, true, None)],
                globals: vec![],
                aliases: vec![],
                rag_db: ("", ""),
                receipt: "",
                confirmation: "Fixture confirmation",
                terms: [""; 4],
            }),
        }
    }

    fn form_condition(
        input: FormInput<'_>,
    ) -> Result<shellboy_protocol::command_args::WaitCondition, String> {
        assert_eq!(input.operation, OpKind::Wait);
        let target = input
            .fields
            .iter()
            .find_map(|(name, value)| (*name == "target").then_some(*value));
        match target {
            Some(turn) if !turn.is_empty() => Ok(
                shellboy_protocol::command_args::WaitCondition::TurnCompleted {
                    turn_id: turn.to_owned(),
                },
            ),
            _ => Err("Missing fixture target".into()),
        }
    }

    fn record_client_send(
        _: &Self::Diagnostics,
        _: &crate::queue_model::KnownSubmission,
        _: crate::host::SendMilestone,
        _: Option<&str>,
        _: Option<&serde_json::Value>,
    ) {
    }
    fn record_client_drain(_: &Self::Diagnostics, _: crate::host::DrainStage, _: bool, _: u64) {}
    fn record_client_lineage(_: &Self::Diagnostics, _: &crate::selected_lineage::Prepared) {}

    fn record_ui_history(
        diagnostics: &Self::Diagnostics,
        trace: crate::ui_diagnostics::UiHistoryTrace,
        thread_id: Option<String>,
    ) {
        diagnostics.lock().unwrap().push((trace, thread_id));
    }

    fn record_terminal_width(diagnostics: &Self::Diagnostics, width: Option<u8>) {
        let _ = (diagnostics, width);
        panic!("record_terminal_width is not part of these UI-only fixtures")
    }

    fn keyboard(config: &Self::Config) -> (&str, &[String]) {
        (&config.send_key, &config.newline_keys)
    }

    fn language(config: &Self::Config) -> shellboy_protocol::startup::UiLanguage {
        config.language
    }

    fn detect_palette(choice: shellboy_protocol::startup::PaletteMode) -> crate::theme::Palette {
        crate::theme::Palette::from_capabilities(choice, false, true)
    }

    fn decode_draft_text(
        text: &str,
        attachments: Vec<shellboy_protocol::draft::UiAttachment>,
    ) -> Result<String, String> {
        use shellboy_protocol::draft::MARKER;
        let mut markers = std::collections::BTreeSet::new();
        let mut ids = std::collections::HashSet::new();
        for attachment in attachments {
            let Some(position) = attachment.position else {
                return Err("Fixture attachment has no marker".into());
            };
            if !ids.insert(attachment.id)
                || !text
                    .get(position..)
                    .is_some_and(|tail| tail.starts_with(MARKER))
                || !markers.insert(position)
            {
                return Err("Invalid fixture attachment marker".into());
            }
        }
        let mut plain = String::with_capacity(text.len());
        let mut start = 0;
        for position in markers {
            plain.push_str(&text[start..position]);
            start = position + MARKER.len();
        }
        plain.push_str(&text[start..]);
        Ok(plain)
    }

    fn palette_mode(config: &Self::Config) -> shellboy_protocol::startup::PaletteMode {
        let _ = config;
        PaletteMode::Dark
    }

    fn describe_calls(config: &Self::Config) -> bool {
        let _ = config;
        false
    }

    fn live_work_rows(config: &Self::Config) -> usize {
        config.live_work_rows
    }

    fn held_input_rows(config: &Self::Config) -> usize {
        let _ = config;
        3
    }

    fn awaiting_human_rows(config: &Self::Config) -> usize {
        let _ = config;
        1
    }

    fn paste_fold_chars(config: &Self::Config) -> usize {
        let _ = config;
        1_000
    }

    fn paste_fold_lines(config: &Self::Config) -> usize {
        let _ = config;
        3
    }

    fn help_cache_limits(config: &Self::Config) -> [u64; 4] {
        [
            config.body_cache_bytes,
            config.layout_cache_bytes,
            4_194_304,
            8_388_608,
        ]
    }

    fn thread_details_label(language: shellboy_protocol::startup::UiLanguage) -> String {
        match language {
            UiLanguage::En => "Fixture conversation",
            UiLanguage::Ja => "会話の確認",
        }
        .into()
    }

    fn tool_excerpt_bytes(_: &Self::Config) -> u64 {
        16 * 1024
    }
    fn management_filter_facts(_: &serde_json::Value) -> Option<(Self::ContentFilterFacts, bool)> {
        None
    }
    fn attachment_reload_uncertain(_: &Self::Error) -> bool {
        false
    }
    fn draft_bytes(config: &Self::Config) -> u64 {
        let _ = config;
        1_048_576
    }

    fn body_cache_bytes(config: &Self::Config) -> u64 {
        config.body_cache_bytes
    }

    fn layout_cache_bytes(config: &Self::Config) -> u64 {
        config.layout_cache_bytes
    }

    fn clean_redraw(config: &Self::Config) -> bool {
        config.clean_redraw
    }

    fn shutdown_grace_ms(_: &Self::Config) -> u64 {
        5000
    }

    fn max_fps(config: &Self::Config) -> u32 {
        let _ = config;
        30
    }

    fn motion_enabled(config: &Self::Config) -> bool {
        config.motion == MotionMode::On
    }

    fn bell_enabled(config: &Self::Config) -> bool {
        config.bell
    }

    fn program_status_enabled(config: &Self::Config) -> bool {
        config.program_status
    }

    fn program_status_forced(config: &Self::Config) -> bool {
        let _ = config;
        false
    }

    fn welcome_setup(
        config: &Self::Config,
        connection: Option<&str>,
        model: Option<&str>,
    ) -> (crate::setup_report::SetupReport, &'static str) {
        let _ = (connection, model);
        (
            crate::setup_report::SetupReport {
                config_path: config
                    .config_path
                    .as_ref()
                    .map(|path| path.display().to_string()),
                config_file_present: config.config_present,
                data_dir: config
                    .data_dir
                    .as_ref()
                    .map(|path| path.display().to_string()),
                missing: if config.configured {
                    vec![]
                } else {
                    vec!["connection".into(), "model".into()]
                },
                credential_env: None,
                credential_set: None,
                precedence: String::new(),
                next: String::new(),
            },
            "default_connection = \"fixture\"\nbase_url = \"https://example.invalid\"\napi_key_env = \"FIXTURE_KEY\"",
        )
    }

    fn config_paths(config: &Self::Config) -> (Option<&Path>, Option<&Path>) {
        (config.config_path.as_deref(), config.data_dir.as_deref())
    }

    fn model_defaults(config: &Self::Config) -> ModelDefaults {
        ModelDefaults {
            connection: config.configured.then(|| "fixture".into()),
            model: config.configured.then(|| "fixture".into()),
            effort: None,
        }
    }

    fn configured_connection(config: &Self::Config, name: Option<&str>) -> Option<String> {
        (config.configured && name == Some("fixture")).then(|| "fixture".into())
    }

    fn context_threshold(config: &Self::Config, name: Option<&str>, thread: Option<u64>) -> u64 {
        let _ = (config, name);
        thread.unwrap_or(0)
    }

    fn filter_retained_bytes(facts: &Self::ContentFilterFacts) -> usize {
        facts.reason.to_string().len()
    }

    fn filter_reason(facts: &Self::ContentFilterFacts) -> Option<&serde_json::Value> {
        Some(&facts.reason)
    }

    fn filter_verdicts(
        facts: &Self::ContentFilterFacts,
    ) -> impl Iterator<Item = (&str, Option<&serde_json::Value>)> + Clone {
        facts
            .verdicts
            .iter()
            .map(|(name, value)| (*name, value.as_ref()))
    }

    fn is_content_filter(facts: &Self::ContentFilterFacts) -> bool {
        facts.reason == "content_filter"
    }

    fn attempt_input_bytes(saved: &str) -> Option<(u64, [u64; 13])> {
        let _ = saved;
        panic!("attempt_input_bytes is not part of these UI-only fixtures")
    }

    fn is_storage_failure(_: &Self::Error) -> bool {
        false
    }

    fn display_error(error: &Self::Error) -> String {
        error.message.clone()
    }

    fn command_title(_: &Command, _: UiLanguage) -> String {
        "Fixture command".into()
    }

    fn error_details(error: &Self::Error) -> String {
        error
            .detail
            .clone()
            .unwrap_or_else(|| error.message.clone())
    }

    fn error_fields(error: &Self::Error) -> Option<&serde_json::Value> {
        error.fields.as_ref()
    }

    fn error_message(error: &Self::Error) -> &str {
        &error.message
    }

    fn error_code(error: &Self::Error) -> ErrorCode {
        error.code
    }

    fn stored_recovery_message(reason: &str) -> Option<String> {
        let _ = reason;
        panic!("stored_recovery_message is not part of these UI-only fixtures")
    }

    fn unknown_archive(error: &Self::Error) -> Option<Option<&str>> {
        error.unknown_receipt.as_deref().map(Some)
    }

    fn deletion_uncertain(error: &Self::Error) -> bool {
        let _ = error;
        false
    }

    fn json_retained_bytes(value: &serde_json::Value) -> usize {
        let _ = value;
        panic!("json_retained_bytes is not part of these UI-only fixtures")
    }

    fn operation_notice_error_bytes(error: &Self::Error) -> usize {
        error.message.len() + error.detail.as_ref().map_or(0, String::len)
    }

    fn deletion_error_bytes(error: &Self::Error) -> usize {
        Self::operation_notice_error_bytes(error)
    }

    fn error(code: ErrorCode, message: &'static str) -> Self::Error {
        TestError::new(code, message)
    }

    fn config_slash(argument: &str) -> Result<ConfigSlashAction, String> {
        Err(format!("config_slash fixture: {argument}"))
    }

    fn config_check() -> Self::ClientOperation {
        panic!("config_check is not part of these UI-only fixtures")
    }

    fn slash_path(
        argument: &str,
        cwd: &Path,
    ) -> Result<(std::path::PathBuf, String), &'static str> {
        use shellboy_protocol::input_path::{relative_to, utf8};
        let path = relative_to(Path::new(argument), cwd);
        let wire = utf8(&path)?.to_owned();
        Ok((path, wire))
    }

    fn ask_slash(argument: &str) -> Result<Command, String> {
        Err(format!("ask_slash fixture: {argument}"))
    }

    fn scheduled_work_slash(text: &str) -> Result<Command, String> {
        Err(format!("scheduled_work_slash fixture: {text}"))
    }

    fn file_prepare_timeout_ms(_: &Self::Config) -> u64 {
        0
    }

    fn copy_backend(_: &Self::Config) {}

    fn image_acquisition_error(mut error: Self::Error, suffix: &str) -> Self::Error {
        error.message.push_str(suffix);
        error
    }

    fn report_error(_: &Self::Error) -> crate::host::ReportError<'_> {
        crate::host::ReportError {
            hint: None,
            detail: None,
        }
    }

    async fn capture_clipboard_png(
        _: &Self::Clipboard,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> Result<Vec<u8>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No native clipboard in UI fixture",
        ))
    }

    async fn copy_clipboard(
        _: &Self::Clipboard,
        _: String,
        _: Self::CopyBackend,
        _: usize,
        _: u64,
        _: tokio_util::sync::CancellationToken,
    ) -> Result<Option<Vec<u8>>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No native clipboard in UI fixture",
        ))
    }

    async fn save_draft(
        _: crate::selected_history::Owner<'_, Self>,
        _: String,
        _: shellboy_protocol::draft::DraftSnapshot,
        _: shellboy_protocol::draft::ViewAnchor,
        _: bool,
    ) -> Result<(bool, Option<shellboy_protocol::draft::DraftAnchorRefusal>), Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    fn draft_save_consumed(_: &Self::Error) -> bool {
        false
    }

    async fn upload_draft_image(
        _: crate::selected_history::Owner<'_, Self>,
        _: &str,
        _: Vec<u8>,
    ) -> Result<shellboy_protocol::draft::UiAttachment, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn release_draft_image(
        _: crate::selected_history::Owner<'_, Self>,
        _: &str,
        _: String,
    ) -> Result<(), Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn copy_choices(
        _: crate::selected_history::Owner<'_, Self>,
        _: shellboy_protocol::startup::UiLanguage,
        _: String,
    ) -> Result<crate::copy_presentation::CopyOffer, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn copy_text(
        _: crate::selected_history::Owner<'_, Self>,
        _: shellboy_protocol::startup::UiLanguage,
        _: String,
        _: Option<usize>,
        _: Option<String>,
    ) -> Result<String, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn submit_announced(
        _: &Path,
        _: &str,
        _: Command,
        _: &mut crate::host::SubmissionAnnouncement<'_>,
    ) -> Result<serde_json::Value, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn check_compose_connection(
        _: crate::selected_history::Owner<'_, Self>,
    ) -> Result<(), Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn compose_receipt(
        _: crate::selected_history::Owner<'_, Self>,
        _: &str,
    ) -> Result<crate::host::ComposeReceipt<Self::Error>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    fn uncertain_receipt_operation(error: &Self::Error) -> Option<&str> {
        error.unknown_receipt.as_deref()
    }

    fn compose_transport_error(error: &Self::Error) -> bool {
        error.unknown_receipt.is_some()
            || matches!(
                error.code,
                ErrorCode::AppNotRunning | ErrorCode::ProtocolMismatch
            )
    }

    async fn read_watch_facts(
        _: crate::selected_history::Owner<'_, Self>,
        _: &[shellboy_protocol::thread_reply::ThreadSummary],
        _: UiLanguage,
    ) -> crate::watch::WatchFacts<Self::Error> {
        crate::watch::WatchFacts {
            parents: Err(()),
            shells: Err(()),
            pending: Err(()),
            turns: Err(()),
            answers: Err(()),
        }
    }

    async fn read_activity(
        _: crate::selected_history::Owner<'_, Self>,
        _: &Self::Config,
        _: &str,
        _: tokio_util::sync::CancellationToken,
    ) -> Result<crate::activity_model::Projection<Self::ContentFilterFacts>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn project_activity(
        _: crate::selected_history::Owner<'_, Self>,
        _: &Self::Config,
        _: &str,
        _: Option<shellboy_protocol::thread_reply::ThreadActivity>,
        _: tokio_util::sync::CancellationToken,
    ) -> Result<crate::activity_model::Projection<Self::ContentFilterFacts>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn read_pending_queue(
        _: crate::selected_history::Owner<'_, Self>,
        _: &str,
        _: &shellboy_protocol::history_reply::HistoryWindowPending,
        _: &[crate::queue_model::KnownSubmission],
    ) -> Result<crate::queue_model::PendingMessages, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn read_receipt_states(
        _: crate::selected_history::Owner<'_, Self>,
        _: &[String],
    ) -> Result<Vec<(String, crate::ui_update::ReceiptStatus)>, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn read_program_status(
        _: &Path,
        _: &str,
        _: Option<String>,
        _: chrono::DateTime<chrono::Utc>,
        _: std::collections::BTreeSet<(String, String)>,
    ) -> Result<crate::program_status::Snapshot, Self::Error> {
        Err(TestError::new(
            ErrorCode::AppNotRunning,
            "No owner in UI fixture",
        ))
    }

    async fn cancel_messages(
        _: crate::selected_history::Owner<'_, Self>,
        ids: Vec<String>,
    ) -> (
        Option<String>,
        Result<shellboy_protocol::thread_reply::MessageCancelResult, Self::Error>,
    ) {
        if let Ok(expected) = QUEUE_CANCEL.try_with(std::cell::Cell::take) {
            let (requested, result) = expected.expect("one cancellation request");
            assert_eq!(ids, requested);
            return (None, Ok(result));
        }
        (
            None,
            Err(TestError::new(
                ErrorCode::AppNotRunning,
                "No owner in UI fixture",
            )),
        )
    }
    fn history_error_revision(_: &Self::Error) -> Option<u64> {
        None
    }
    fn uncertain_deletion(message: &'static str) -> Self::Error {
        TestError::new(ErrorCode::IoFailed, message)
    }
    fn validate_draft(
        snapshot: &shellboy_protocol::draft::DraftSnapshot,
        validation: crate::host::DraftValidation,
    ) -> Result<(), Self::Error> {
        use crate::host::DraftValidation::*;
        let (mut expected, mode, fresh_id) = DRAFT_VALIDATION
            .try_with(std::cell::Cell::take)
            .expect("draft validation must be seeded")
            .expect("expected one draft validation");
        if fresh_id {
            assert_ne!(snapshot.draft_id, expected.draft_id);
            expected.draft_id.clone_from(&snapshot.draft_id);
        }
        assert_eq!(snapshot, &expected);
        match (mode, validation) {
            (Positions(n), Positions(m)) | (Restore(n), Restore(m)) => assert_eq!(n, m),
            (EditedInputs, EditedInputs) => (),
            _ => panic!("unexpected draft validation mode"),
        }
        Ok(())
    }

    fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send {
        let _ = (data_dir, instance);
        let restore =
            match &command {
                Command::DraftRestore(args) => QUEUE_RESTORE
                    .try_with(std::cell::Cell::take)
                    .ok()
                    .map(|expected| {
                        let (archive, draft) = expected.expect("one archive restore");
                        assert_eq!(args.archive_id, archive);
                        draft
                    }),
                _ => None,
            };
        async move {
            if let Some(draft) = restore {
                Ok(serde_json::from_value(serde_json::to_value(draft).unwrap()).unwrap())
            } else {
                C::selected(command).await
            }
        }
    }

    async fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Self::Error> {
        Ok(work())
    }
}

pub(super) fn payload_text(payload: &serde_json::Value) -> String {
    let mut leaves = Vec::new();
    shellboy_protocol::payload::visit(payload, |leaf| leaves.push(leaf.text.to_owned()));
    leaves.join("\n")
}
