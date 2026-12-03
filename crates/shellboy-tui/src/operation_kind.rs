//! Typed selection of an operation in the TUI; command policy stays in Core.

macro_rules! operation_kinds {
    ($($name:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum OpKind { $($name),+ }

        impl OpKind {
            pub const ALL: &'static [Self] = &[$(Self::$name),+];
        }
    };
}
operation_kinds! {
    ThreadList,
    ThreadGet,
    ThreadBranches,
    UsageGet,
    ThreadCreate,
    ThreadFork,
    ThreadDelete,
    ThreadPrune,
    ThreadRewind,
    ThreadArchive,
    ThreadUnarchive,
    ThreadTag,
    ThreadTags,
    ThreadCwds,
    ThreadSet,
    MessageSend,
    MessageReply,
    MessageGet,
    OperationGet,
    RunGet,
    RunRetry,
    RunStop,
    TurnGet,
    Wait,
    HistoryList,
    HistoryRead,
    HistorySearch,
    ShellList,
    ShellGet,
    ShellRead,
    ShellStop,
    AttachmentAdd,
    AttachmentList,
    AttachmentRemove,
    CompactList,
    Compact,
    IndexStatus,
    IndexBackfill,
    IndexRetry,
    IndexRebuild,
    StorageStatus,
    StorageCollect,
    ModelList,
    HistoryRelations,
    HistoryWindow,
    ThreadDeletePreview,
    Status,
    MessageCancel,
    IndexPreview,
    IndexProbe,
    IndexShrink,
    IndexRemove,
    Exec,
    ConfigInit,
    ConfigCheck,
    DocsList,
    DocsGet,
    DocsSearch,
    RagInit,
    RagSourceAdd,
    RagSourceList,
    RagSourceRemove,
    RagIndex,
    RagIngest,
    RagStatus,
    RagInspect,
    RagSearch,
    RagGet,
}

impl OpKind {
    pub fn shortcut_for(
        self,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> Option<&'static str> {
        if self == Self::AttachmentAdd {
            Some(crate::i18n::local!(
                language,
                "下書きへ: /attach",
                "To draft: /attach"
            ))
        } else {
            self.shortcut()
        }
    }
    pub fn display_shortcut_for(
        self,
        language: shellboy_protocol::startup::UiLanguage,
    ) -> Option<String> {
        self.shortcut_for(language).map(|shortcut| {
            let shortcut = match shortcut {
                "/index > B" => crate::text_width::glyphs::select("/index → B", shortcut),
                "/index > T" => crate::text_width::glyphs::select("/index → T", shortcut),
                "/index > R" => crate::text_width::glyphs::select("/index → R", shortcut),
                _ => shortcut,
            };
            crate::text_width::glyphs::decorate(shortcut)
        })
    }
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::ThreadList => Some("/threads"),
            Self::ThreadBranches => Some("/branches"),
            Self::ThreadFork => Some("/fork"),
            Self::ThreadRewind => Some("/rewind"),
            Self::ThreadSet => Some("/model | /effort"),
            Self::MessageSend => Some("Enter"),
            Self::RunRetry => Some("/retry"),
            Self::RunStop => Some("/stop | Ctrl+C"),
            Self::HistorySearch => Some("/search"),
            Self::Compact => Some("/compact"),
            Self::AttachmentList => Some("/attachments"),
            Self::AttachmentRemove => Some("/detach"),
            Self::IndexStatus => Some("/index"),
            Self::IndexBackfill => Some("/index > B"),
            Self::IndexRetry => Some("/index > T"),
            Self::IndexRebuild => Some("/index > R"),
            Self::ModelList => Some("/models"),
            Self::Status => Some("/status"),
            _ => None,
        }
    }
}

/// Existing form values at command construction; the editor stays in the TUI.
pub struct FormInput<'a> {
    pub operation: OpKind,
    pub language: shellboy_protocol::startup::UiLanguage,
    pub fields: &'a [(&'static str, &'a str)],
    pub conditions: &'a [shellboy_protocol::command_args::WaitCondition],
    pub cwd: &'a std::path::Path,
}

#[derive(Clone, Copy)]
pub enum FieldKind {
    Text,
    Number,
    Boolean,
    Choice(&'static [&'static str]),
    Multiline,
}

/// Initial value and presentation facts, before the TUI creates editor state.
pub struct FieldSeed {
    pub name: &'static str,
    pub label: &'static str,
    pub english_label: &'static str,
    pub value: String,
    pub kind: FieldKind,
}
impl FieldSeed {
    pub fn new(
        name: &'static str,
        label: &'static str,
        value: impl Into<String>,
        kind: FieldKind,
    ) -> Self {
        Self {
            name,
            label,
            english_label: label,
            value: value.into(),
            kind,
        }
    }
}

#[derive(Default)]
pub struct Context {
    pub phase: shellboy_protocol::activity::ActivityPhase,
    pub follows_current: bool,
    pub thread: String,
    pub node: String,
    pub message: String,
    pub operation: String,
    pub run: String,
    pub current_run: String,
    pub turn: String,
    pub execution: String,
    pub cwd: std::path::PathBuf,
}
impl Context {
    pub fn has_recovery_target(&self) -> bool {
        self.phase == shellboy_protocol::activity::ActivityPhase::Recovery
            && !self.thread.is_empty()
            && !self.current_run.is_empty()
    }
}

/// The existing typed operations produced on form submission.
pub enum FormSubmission<C> {
    Owner(Box<shellboy_protocol::Command>),
    Client(C),
}

pub struct FormMetadata {
    pub label: &'static str,
    pub path: &'static [&'static str],
    pub list_marker: &'static str,
    pub meaning: &'static str,
    pub effect: &'static str,
    pub verb: crate::key_hints::EnterVerb,
    pub verb_label: &'static str,
    pub field: Option<FormFieldMetadata>,
    pub help: Option<FormHelpMetadata>,
}

pub struct FormFieldMetadata {
    pub label: &'static str,
    pub help: &'static str,
    pub origin: &'static str,
    pub reference_origin: bool,
    pub discovery: &'static str,
    pub has_discovery: bool,
    pub kind: &'static str,
    pub cli_default: Option<&'static str>,
    pub tui_default: Option<&'static str>,
    pub choices: Vec<&'static str>,
}

type ArgumentFacts = (&'static str, bool, bool, Option<&'static str>);
type GlobalArgumentFacts = (&'static str, &'static str, &'static str);

pub struct FormHelpMetadata {
    pub arguments: Vec<ArgumentFacts>,
    pub globals: Vec<GlobalArgumentFacts>,
    pub aliases: Vec<&'static [&'static str]>,
    pub rag_db: (&'static str, &'static str),
    pub receipt: &'static str,
    pub confirmation: &'static str,
    pub terms: [&'static str; 4],
}
