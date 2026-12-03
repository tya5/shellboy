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
use std::{convert::Infallible, future::Future, path::Path};

pub(super) struct TestHost;

pub(super) type TraceLog =
    std::sync::Arc<std::sync::Mutex<Vec<(crate::ui_diagnostics::UiHistoryTrace, Option<String>)>>>;

#[derive(Clone)]
pub(super) struct Facts {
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
            motion: MotionMode::Off,
        }
    }
}

#[derive(Debug)]
pub(super) struct TestError {
    code: ErrorCode,
    message: String,
    detail: Option<String>,
    unknown_receipt: Option<String>,
}

impl TestError {
    pub(super) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
            unknown_receipt: None,
        }
    }

    pub(super) fn with_unknown_receipt(mut self, id: &str) -> Self {
        self.unknown_receipt = Some(id.to_owned());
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
pub(super) struct FilterFacts {
    pub(super) reason: serde_json::Value,
    pub(super) verdicts: Vec<(&'static str, serde_json::Value)>,
}

impl Host for TestHost {
    type ClientOperation = Infallible;
    type ContentFilterFacts = FilterFacts;
    type Config = Facts;
    type Diagnostics = TraceLog;
    type Error = TestError;
    type FormBuilder = ();
    fn form_definition(
        operation: OpKind,
        context: &Context,
    ) -> (Vec<FieldSeed>, Self::FormBuilder, bool, bool) {
        assert_eq!(operation, OpKind::Wait, "unconfigured form fixture");
        (
            vec![FieldSeed::new(
                "target",
                "Target",
                &context.turn,
                FieldKind::Text,
            )],
            (),
            context.follows_current,
            false,
        )
    }

    fn build_form(
        builder: Self::FormBuilder,
        input: FormInput<'_>,
    ) -> Result<FormSubmission<Self::ClientOperation>, String> {
        let _ = (builder, input);
        panic!("build_form is not part of these UI-only fixtures")
    }

    fn client_confirmation(
        operation: &Self::ClientOperation,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> crate::command_diagnostics::ClientConfirmation<'_> {
        let _ = (operation, language);
        panic!("client_confirmation is not part of these UI-only fixtures")
    }

    fn form_metadata(
        input: FormInput<'_>,
        selected: Option<&str>,
        help: bool,
    ) -> crate::operation_kind::FormMetadata {
        let _ = (selected, help);
        FormMetadata {
            label: if input.operation == OpKind::Wait {
                "Observe fixture"
            } else {
                "Fixture action"
            },
            path: if input.operation == OpKind::Wait {
                &["wait"]
            } else {
                &["fixture"]
            },
            list_marker: "",
            meaning: "Synthetic metadata",
            effect: "Read",
            verb: crate::key_hints::EnterVerb::Display,
            verb_label: "Display",
            field: None,
            help: None,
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
        let _ = (text, attachments);
        panic!("decode_draft_text is not part of these UI-only fixtures")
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
        let _ = (config, name);
        None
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
            .map(|(name, value)| (*name, Some(value)))
    }

    fn is_content_filter(facts: &Self::ContentFilterFacts) -> bool {
        facts.reason == "content_filter"
    }

    fn attempt_input_bytes(saved: &str) -> Option<(u64, [u64; 13])> {
        let _ = saved;
        panic!("attempt_input_bytes is not part of these UI-only fixtures")
    }

    fn error_details(error: &Self::Error) -> String {
        error
            .detail
            .clone()
            .unwrap_or_else(|| error.message.clone())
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
        let _ = argument;
        panic!("config_slash is not part of these UI-only fixtures")
    }

    fn config_check() -> Self::ClientOperation {
        panic!("config_check is not part of these UI-only fixtures")
    }

    fn slash_path(
        argument: &str,
        cwd: &Path,
    ) -> Result<(std::path::PathBuf, String), &'static str> {
        let _ = (argument, cwd);
        panic!("slash_path is not part of these UI-only fixtures")
    }

    fn ask_slash(argument: &str) -> Result<Command, String> {
        let _ = argument;
        panic!("ask_slash is not part of these UI-only fixtures")
    }

    fn scheduled_work_slash(text: &str) -> Result<Command, String> {
        let _ = text;
        panic!("scheduled_work_slash is not part of these UI-only fixtures")
    }

    fn selected_call<T: DeserializeOwned>(
        data_dir: &Path,
        instance: &str,
        command: Command,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send {
        let _ = (data_dir, instance, command);
        async { panic!("owner transport is not a UI-only fixture") }
    }

    fn projection_work<T: Send + 'static>(
        work: impl FnOnce() -> T + Send + 'static,
    ) -> impl Future<Output = Result<T, Self::Error>> + Send {
        async move { Ok(work()) }
    }
}
