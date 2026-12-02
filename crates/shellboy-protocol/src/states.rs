//! Closed protocol state values.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! states {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        pub enum $name { $(#[serde(rename = $wire)] $variant),+ }
        impl $name {
            pub const VALUES: &'static [Self] = &[$(Self::$variant),+];
            pub const NAMES: &'static [&'static str] = &[$($wire),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
            pub fn parse(value: &str) -> Option<Self> {
                match value { $($wire => Some(Self::$variant)),+, _ => None }
            }
        }
    };
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}
states!(ErrorCode {
    InvalidArgument,
    SelfWait,
    ConfigInvalid,
    AppNotRunning,
    ProtocolMismatch,
    ThreadNotFound,
    TargetUnavailable,
    NotFound,
    OperationConflict,
    OperationExpired,
    OperationNotFound,
    InvalidState,
    PreviewStale,
    CursorExpired,
    CursorEncodingMismatch,
    OutputExpired,
    InputLimit,
    ReplyLimit,
    StorageLimit,
    SaveFailed,
    IoFailed,
    ModelAuth,
    ModelRequestRejected,
    ModelRequestFailed
});
states!(RunState {
    Live,
    Stopping,
    Stopped,
    Completed,
    Failed
});
states!(TurnState {
    Preparing,
    Running,
    Waiting,
    RecoveryWait,
    Completed,
    Stopped,
    Failed
});
states!(AttemptState {
    Preparing,
    Inflight,
    Completed,
    Failed,
    Incomplete,
    Cancelled
});
states!(ShellState {
    Starting,
    Running,
    Stopping,
    Exited,
    Failed,
    Stopped
});
states!(DeliveryStatus {
    Accepted,
    Held,
    Applied,
    Cancelled
});
states!(Assignment {
    NewRun,
    NewTurn,
    ExistingTurn,
    Pending
});
states!(WaitStatus {
    Satisfied,
    Cancelled,
    Timeout,
    Interrupted,
    RecoveryWait,
    Unavailable
});
states!(EventsWaitStatus {
    Baseline => "baseline", Changed => "changed", Text => "text", Timeout => "timeout", ResyncRequired => "resync_required"
});
states!(AttachmentKind { Image => "image", File => "file" });
states!(StorageCategory {
    Raw => "raw", ManagedImages => "managed_images", History => "history", Index => "index", All => "all"
});
states!(IndexScope { Threads => "threads", All => "all" });
states!(ContextEditAction {
    Spill,
    Summary,
    Trim,
    Omit,
    Restore,
    Maximal
});
states!(MessageListReplyState { Awaiting => "awaiting", Replied => "replied", Withdrawn => "withdrawn", Ignored => "ignored" });
states!(MessageCancelOutcome {
    ReplyCancelled,
    Cancelled,
    AlreadyCancelled,
    AlreadyAdmitted,
    NotFound,
    Forbidden,
    Unavailable
});
states!(IdKind {
    Thread,
    Message,
    Run,
    ShellExecution
});
states!(HistoryRelation {
    Previous => "previous", Next => "next", Sources => "sources", Replacements => "replacements"
});
states!(HistoryExportReferenceScope { Internal => "internal", External => "external", Missing => "missing" });
states!(HistoryExportRole { Current => "current", ReplacedSource => "replaced_source" });
states!(ThreadAvailability { Available => "available", Deleted => "deleted", Missing => "missing" });
states!(ThreadActivityErrorKind {
    ModelRequest,
    ModelContextLimit
});
states!(RunStopSettlementFailure { Storage => "storage", Invariant => "invariant" });
states!(ShellWriteStatus {
    Complete,
    Timeout,
    Closed,
    Stopped,
    Failed
});
states!(HistoryItemUnavailableReason {
    SourceBudget,
    ResponseBudget,
    Legacy,
    Pruned,
    Opaque,
    Unsupported
});
states!(HistoryDisplayOmission { DeepStructure });
states!(HistoryNodeAvailability {
    Available => "available", Tombstoned => "tombstoned", ThreadDeleted => "thread_deleted"
});
states!(IndexJobState {
    Pending,
    Running,
    Done,
    Failed
});
states!(ManagedFileState {
    Creating,
    Ready,
    Deleting,
    Deleted,
    Failed
});
states!(IndexUnverifiedReason {
    BodyOverBudget,
    MalformedSource,
    Unprovable
});
states!(StorageAdvisoryReason {
    LogicalWarning,
    LogicalLimit,
    DiskWarning,
    DiskHeld,
    DiskFreeUnknown
});
