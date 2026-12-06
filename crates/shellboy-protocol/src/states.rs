//! Closed protocol state values.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! states {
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
states!(ContextEditAction {
    Spill,
    Summary,
    Trim,
    Omit,
    Restore,
    Maximal
});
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
states!(ThreadActivityErrorKind {
    ModelRequest,
    ModelContextLimit
});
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

/// A fixed classification of the persisted pause, never provider prose.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    Transport,
    Authentication,
    Configuration,
    Dimension,
    Capacity,
    Other,
}

states!(HistoryExportReferenceScope { Internal => "internal", External => "external", Missing => "missing" });
states!(HistoryExportRole { Current => "current", ReplacedSource => "replaced_source" });
