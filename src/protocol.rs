//! Versioned local-operation contracts shared by CLI, Control, and TUI.
pub use shellboy_protocol::file_transfer::{FileIdentity, FileKind, FilePage, FileReadArgs};
pub use shellboy_protocol::layer::{
    LayerArgs, LayerListArgs, LayerReadArgs, LayerReadCursor, LayerReadResult, LayerResult,
};
pub use shellboy_protocol::notification::{
    InstructionObservation, NotificationDescriptor, NotificationSessionStart, NotificationSetting,
    NotificationTerminal,
};
pub use shellboy_protocol::outputs_reply::{ArtifactSummary, ArtifactVersion, AttachmentDetails};
use shellboy_protocol::wire_defaults::is_false;
use shellboy_protocol::wire_defaults::utf8;
mod schema;
pub use schema::schema_json;
pub(crate) mod sender;
pub use sender::validate_sender_label;
use shellboy_protocol::event_reply::EventsWaitResult;
use shellboy_protocol::history_reply::{
    AttemptOutputLimit, HistoryBody, HistoryRecallResult, HistorySnippet, HistoryWindow,
    MessageHeldBy, NodeProvenance, RevisitSummary, RunWaitReason,
};
pub use shellboy_protocol::history_reply::{
    HistoryNodeAvailability, HistoryNodeObservation, HistoryNodeSelection,
};
use shellboy_protocol::sender::{MessageSender, SenderKind};
use shellboy_protocol::thread_reply::{
    PendingReplyCount, ThreadActivity, ThreadArchiveResult, ThreadDetails, ThreadListPage,
    ThreadSummary, ThreadUnarchiveResult,
};
use shellboy_protocol::{record, states};

pub use shellboy_protocol::execution::{
    ExecutionTarget, ExpectedRunSelection, ExpectedTurn, RunListArgs, RunRetryArgs, RunStopTarget,
    RunTarget, ShellBackgroundResult, TurnInterruptResult, TurnInterruptState, TurnListArgs,
    TurnTarget,
};
pub use shellboy_protocol::origin::{Origin, OriginIdentity};
pub use shellboy_protocol::receipt::{
    OperationReceiptDetails, OperationReceiptDownstream, OperationReplayPolicy, OperationTarget,
};
pub use shellboy_protocol::service::{
    ServiceAddArgs, ServiceEndpoint, ServiceEndpointArgs, ServiceSetArgs, ServiceTarget,
};
pub use shellboy_protocol::states::{
    Assignment, AttemptState, ContextEditAction, DeliveryStatus, ErrorCode, HistoryDisplayOmission,
    HistoryItemUnavailableReason, IdKind, IndexJobState, IndexUnverifiedReason, ManagedFileState,
    MessageCancelOutcome, RunState, ShellState, ShellWriteStatus, StorageAdvisoryReason,
    ThreadActivityErrorKind, TurnState, WaitStatus,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

states!(RunStopSettlementFailure { Storage => "storage", Invariant => "invariant" });

pub const PROTOCOL_VERSION: u32 = 148;
pub const PROTOCOL_CAPABILITIES: &[&str] = &[
    "events.reasoning_activity",
    "events.thread_summary",
    "events.history_image",
    "events.outputs_image",
    "events.thread_execution",
    "events.named_request_fence",
    "history.window.placement",
    "id.resolve",
    "operation.cancel",
    "docs.source.registry",
];
pub use shellboy_protocol::wire_defaults::MAX_FRAME_BYTES;
/// Maximum UTF-8 byte length of a configured connection name.
pub const MAX_CONNECTION_NAME_BYTES: usize = 256;
pub const MAX_PENDING_REPLY_DUTIES: u64 = 16;
pub const MAX_SYNC_DELETION_REPLY_DUTIES: u64 = 16;
pub const MAX_HUMAN_REPLY_SUMMARY_DUTIES: u64 = 16;
pub use shellboy_protocol::DEFAULT_LIST_LIMIT;
pub use shellboy_protocol::wire_defaults::DEFAULT_HISTORY_EXCERPT_CHARS;
pub use shellboy_protocol::wire_defaults::MAX_LIST_LIMIT;
pub const MAX_HISTORY_EXCERPT_CHARS: u32 = 4096;
pub use shellboy_protocol::wire_defaults::DEFAULT_SEARCH_LIMIT;
pub use shellboy_protocol::wire_defaults::MAX_BODY_BYTES;
pub const MAX_SEARCH_LIMIT: u32 = 50;
pub use shellboy_protocol::wire_defaults::DEFAULT_ENCODING;
pub use shellboy_protocol::wire_defaults::DEFAULT_WAIT_TIMEOUT_MS;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum StorageFailureOrigin {
    #[default]
    Current,
    ScopedSqlite,
    SettledReceipt,
}

#[derive(
    Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema, thiserror::Error,
)]
#[error("{message}")]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub details: Option<Value>,
    // Internal SQLite classification; not carried on the wire.
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) sqlite_primary_code: Option<std::num::NonZeroU8>,
    // In-memory provenance; a saved outcome is not a scoped SQLite failure.
    #[serde(skip)]
    #[schemars(skip)]
    storage_failure_origin: StorageFailureOrigin,
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) storage_cleanup_failed: bool,
    // In-memory capability only: provider JSON and persisted errors cannot mint it.
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) compaction_cause: Option<Box<crate::compaction::discard::Outcome>>,
}
impl ApiError {
    pub(crate) fn sqlite_primary_code(&self) -> Option<i32> {
        self.sqlite_primary_code.map(|code| i32::from(code.get()))
    }

    pub(crate) fn is_scopable_sqlite(&self) -> bool {
        self.is_storage_failure()
            && !self.storage_cleanup_failed
            && crate::storage::is_operation_scoped_sqlite(self.sqlite_primary_code())
    }

    pub(crate) fn scope_storage_operation(mut self) -> Self {
        if self.storage_failure_origin == StorageFailureOrigin::Current && self.is_scopable_sqlite()
        {
            self.storage_failure_origin = StorageFailureOrigin::ScopedSqlite;
        }
        self
    }

    /// Reading an authoritative terminal receipt is not a new failed write.
    pub(crate) fn with_settled_receipt(mut self) -> Self {
        if self.is_storage_failure() && !self.storage_cleanup_failed {
            self.storage_failure_origin = StorageFailureOrigin::SettledReceipt;
        }
        self
    }

    pub(crate) fn requires_storage_stop(&self) -> bool {
        self.storage_cleanup_failed
            || (self.is_storage_failure()
                && self.storage_failure_origin == StorageFailureOrigin::Current)
    }

    /// Whether the failure originated at the source store.
    pub fn is_storage_failure(&self) -> bool {
        self.code == ErrorCode::SaveFailed
    }

    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            details: None,
            compaction_cause: None,
            sqlite_primary_code: None,
            storage_failure_origin: StorageFailureOrigin::Current,
            storage_cleanup_failed: false,
        }
    }
    /// The owner refuses every operation while it stops. `details.reason` tells that
    /// refusal from an operation's own `invalid_state`, whose message only the words differ.
    pub(crate) fn owner_shutting_down() -> Self {
        Self::stopped_owner("Owner is shutting down")
    }

    /// The same refusal when the stop cut an operation, observation or search that was
    /// already running: the site keeps its own words, the reason stays one.
    pub(crate) fn stopped_owner(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidState, message)
            .details(serde_json::json!({"reason": "owner_shutting_down"}))
    }

    /// `owner.shutdown` on an owner that has no serve loop to stop.
    pub(crate) fn shutdown_without_serve_owner() -> Self {
        Self::new(
            ErrorCode::InvalidState,
            "shutdown is only available for serve owners",
        )
        .details(serde_json::json!({"reason": "not_a_serve_owner"}))
    }

    pub(crate) fn protocol_mismatch(client: u32, owner: u32, may_have_applied: bool) -> Self {
        let (older_side, older_label) = if client < owner {
            ("client", "The client")
        } else {
            ("owner", "Core")
        };
        Self::new(ErrorCode::ProtocolMismatch, format!("Client protocol {client} does not match Core protocol {owner}. {older_label} is older."))
            .hint(format!("Update the client to a build for protocol {owner}, or use a Core build for protocol {client}."))
            .details(serde_json::json!({
                "reason": "protocol_version_mismatch",
                "client_protocol_version": client,
                "owner_protocol_version": owner,
                "older_side": older_side,
                "request_may_have_been_applied": may_have_applied,
            }))
    }

    pub(crate) fn precondition_changed(
        fact: &'static str,
        current: Option<Value>,
        message: &'static str,
    ) -> Self {
        let mut details = serde_json::json!({
            "reason": format!("expected_{fact}_changed"),
            "request_may_have_been_applied": false,
        });
        if let Some(current) = current {
            details["current"] = current;
        }
        Self::new(ErrorCode::OperationConflict, message)
            .hint("Read the current value, review the change, and use a new operation ID if you still want to act")
            .details(details)
    }

    /// Conservative recovery guidance. Specific, state-aware hints take precedence.
    pub fn with_recovery_hint(mut self) -> Self {
        if self.hint.is_some() {
            return self;
        }
        self.hint = Some(match self.code {
            ErrorCode::InvalidArgument => "Read shellboy <command> --help; for shell examples use shellboy docs get --id shellboy/shell",
            ErrorCode::ConfigInvalid => "Inspect the selected configuration and shellboy docs get --id shellboy/configuration; do not repeat an unconfirmed mutation",
            ErrorCode::AppNotRunning => "Check --data-dir and start its owner if needed; query any known operation receipt before repeating a mutation",
            ErrorCode::ProtocolMismatch => "Check the selected owner and client version; inspect any known operation receipt before repeating a mutation",
            ErrorCode::ThreadNotFound | ErrorCode::TargetUnavailable | ErrorCode::NotFound => "Check the returned target ID and --data-dir with the corresponding get command; do not infer a replacement ID",
            ErrorCode::OperationConflict => "Query the existing receipt with shellboy operation get --operation OPERATION_ID; do not change the ID to repeat the same side effect",
            ErrorCode::OperationExpired | ErrorCode::OperationNotFound => "Inspect saved target state and history; an unavailable receipt does not prove the mutation was never applied",
            ErrorCode::InvalidState => "Inspect the target with its get command; read shellboy docs get --id shellboy/recovery-and-storage before choosing retry or stop",
            ErrorCode::PreviewStale => "Request the corresponding deletion preview again and explicitly confirm its new target marker; never retry deletion with the stale preview",

            ErrorCode::CursorExpired => "Restart the same list/read with its original target and filters, without the old cursor; previously returned items or bytes may repeat",
            ErrorCode::CursorEncodingMismatch => "Restart shell read without the old cursor and specify the desired encoding; previously read bytes may be returned again",
            ErrorCode::OutputExpired => "For rotated output, try shell read without a cursor; unavailable raw bytes cannot be reconstructed",
            ErrorCode::SelfWait => "Observe another Run, Turn or shell; do not wait for the invoking resource itself",
            ErrorCode::InputLimit => "Inspect the input bound in command help; do not treat truncated input as accepted",
            ErrorCode::ReplyLimit => "Withdraw an outstanding request you sent, or wait for a reply before asking again. This request was not accepted",
            ErrorCode::StorageLimit => "Inspect shellboy storage status and storage capacity; resolve the cause before explicitly choosing a recovery action",
            ErrorCode::SaveFailed => "Preserve unsaved input and inspect capacity/permissions; do not keep submitting mutations while saving is unavailable",
            ErrorCode::ModelAuth => return self.hint(shellboy_tui::activity_model::check_connection_hint(None, crate::shared::startup::UiLanguage::En)),
            ErrorCode::ModelRequestRejected => "Inspect the selected connection and model with shellboy config get",
            ErrorCode::ModelRequestFailed => "Inspect the saved Turn with shellboy turn get --turn ID before retrying",
            ErrorCode::IoFailed => "Inspect any known operation receipt and saved target state; read shellboy docs get --id shellboy/recovery-and-storage before repeating a side effect",
        }.into());
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    pub fn details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}
fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn nonempty(value: &str, field: &str) -> Result<(), ApiError> {
    if value.trim().is_empty() {
        Err(invalid(format!("{field} must not be empty")))
    } else {
        Ok(())
    }
}
fn optional_nonempty(value: Option<&str>, field: &str) -> Result<(), ApiError> {
    value.map_or(Ok(()), |v| nonempty(v, field))
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Request {
    pub protocol_version: u32,
    pub operation_id: String,
    #[serde(flatten)]
    pub command: Command,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}
// Both entry points accept exactly the same top-level envelope fields. Keep
// static diagnostics here: arbitrary keys/values can contain credentials.
const REQUEST_FIELDS: &[&str] = &[
    "protocol_version",
    "operation_id",
    "command",
    "args",
    "origin",
];
fn request_fields(value: &Value) -> Result<(), &'static str> {
    let object = value.as_object().ok_or("request must be an object")?;
    if object
        .keys()
        .any(|key| !REQUEST_FIELDS.contains(&key.as_str()))
    {
        return Err("unknown request field");
    }
    Ok(())
}
/// Bounded, printable form of a caller-supplied name for diagnostics.
fn diagnostic_name(name: &str) -> String {
    name.chars()
        .take(64)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}
impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = Value::deserialize(deserializer)?;
        request_fields(&value).map_err(D::Error::custom)?;
        #[derive(Deserialize)]
        struct Wire {
            protocol_version: u32,
            operation_id: String,
            #[serde(flatten)]
            command: Command,
            #[serde(default)]
            origin: Option<Origin>,
        }
        let wire: Wire = serde_json::from_value(value).map_err(D::Error::custom)?;
        Ok(Self {
            protocol_version: wire.protocol_version,
            operation_id: wire.operation_id,
            command: wire.command,
            origin: wire.origin,
        })
    }
}
impl Request {
    pub fn new(operation_id: impl Into<String>, command: Command) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            operation_id: operation_id.into(),
            command,
            origin: None,
        }
    }
    /// Decode a request frame that was already parsed as JSON. On failure the
    /// caller gets the request's own non-empty `operation_id` (when it has one)
    /// and a typed `invalid_argument` naming the unknown command or field, so
    /// the owner can reply instead of closing. Nothing is executed here.
    /// Diagnostics never echo argument values, only bounded command/field names.
    pub fn decode_frame(value: Value) -> Result<Self, (Option<String>, ApiError)> {
        let operation_id = value
            .get("operation_id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .map(str::to_owned);
        let command = value
            .get("command")
            .and_then(Value::as_str)
            .map(diagnostic_name);
        let fail = |message: String, kind: &str, name: Option<String>| {
            let mut details = serde_json::json!({
                "reason": kind,
                "request_may_have_been_applied": false
            });
            if let Some(name) = name {
                details["name"] = Value::String(name);
            }
            if let Some(command) = &command {
                details["command"] = Value::String(command.clone());
            }
            invalid(message)
                .hint("The owner rejected the request before running anything. The client and owner may be from different releases; run them from the same release, then retry")
                .details(details)
        };
        if request_fields(&value).is_err() {
            let name = value
                .as_object()
                .into_iter()
                .flat_map(|object| object.keys())
                .find(|key| !REQUEST_FIELDS.contains(&key.as_str()))
                .map(|key| diagnostic_name(key));
            let message = match &name {
                Some(name) => format!("unknown request field `{name}`"),
                None => "request must be an object".into(),
            };
            let reason = if name.is_some() {
                "unknown_request_field"
            } else {
                "invalid_shape"
            };
            return Err((operation_id, fail(message, reason, name)));
        }
        match serde_json::from_value::<Self>(value) {
            Ok(request) => Ok(request),
            Err(error) => {
                let text = error.to_string();
                let quoted = |prefix: &str| {
                    text.split_once(prefix)
                        .and_then(|(_, rest)| rest.split_once('`'))
                        .map(|(name, _)| diagnostic_name(name))
                };
                let error = if let Some(name) = quoted("unknown variant `") {
                    fail(
                        format!("unknown command `{name}`"),
                        "unknown_command",
                        Some(name),
                    )
                } else if let Some(name) = quoted("unknown field `") {
                    let message = match &command {
                        Some(command) => {
                            format!("unknown field `{name}` in the arguments of `{command}`")
                        }
                        None => format!("unknown field `{name}`"),
                    };
                    fail(message, "unknown_field", Some(name))
                } else {
                    let message = match &command {
                        Some(command) => format!(
                            "invalid arguments for `{command}`: wrong type or missing required field"
                        ),
                        None => "invalid request shape".into(),
                    };
                    fail(message, "invalid_shape", None)
                };
                Err((operation_id, error))
            }
        }
    }
    /// Strict top-level parsing is explicit because serde flatten cannot deny unknown fields.
    pub fn from_value(value: Value) -> Result<Self, ApiError> {
        request_fields(&value).map_err(invalid)?;
        let request: Self =
            serde_json::from_value(value).map_err(|_| invalid("invalid request shape"))?;
        request.validate()?;
        Ok(request)
    }
}

pub(crate) fn validate_operation_id_length(id: &str) -> Result<(), ApiError> {
    if id.len() > MAX_OPAQUE_TOKEN_BYTES {
        return Err(invalid(format!(
            "operation_id exceeds {MAX_OPAQUE_TOKEN_BYTES} bytes"
        ))
        .details(
            serde_json::json!({"field":"operation_id","limit_bytes":MAX_OPAQUE_TOKEN_BYTES}),
        ));
    }
    Ok(())
}

impl Request {
    pub(crate) fn validate_envelope(&self) -> Result<(), ApiError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(ApiError::protocol_mismatch(
                self.protocol_version,
                PROTOCOL_VERSION,
                false,
            ));
        }
        nonempty(&self.operation_id, "operation_id")?;
        validate_operation_id_length(&self.operation_id)?;
        if let Some(origin) = &self.origin {
            for (name, value) in [
                ("instance_id", &origin.instance_id),
                ("thread_id", &origin.thread_id),
                ("run_id", &origin.run_id),
                ("turn_id", &origin.turn_id),
                ("execution_id", &origin.execution_id),
                ("token", &origin.token),
            ] {
                nonempty(value, name)?;
            }
        }
        Ok(())
    }
}

impl Validate for Request {
    fn validate(&self) -> Result<(), ApiError> {
        self.validate_envelope()?;
        self.command.validate()
    }
}

fn deserialize_response_operation_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    if id.trim().is_empty() {
        return Err(serde::de::Error::custom(
            "response operation_id must be nonempty when present",
        ));
    }
    Ok(id)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Response<T> {
    pub protocol_version: u32,
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "deserialize_response_operation_id"
    )]
    pub operation_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}
impl<T> Response<T> {
    pub fn success(operation_id: impl Into<String>, result: T) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            operation_id: operation_id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }
    pub fn failure(operation_id: impl Into<String>, error: ApiError) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            operation_id: operation_id.into(),
            ok: false,
            result: None,
            error: Some(error.with_recovery_hint()),
        }
    }
    pub(crate) fn is_no_echo_rejection(&self) -> bool {
        !self.ok
            && self.operation_id.is_empty()
            && self.error.as_ref().is_some_and(|error| {
                error.code == ErrorCode::InvalidArgument
                    && error.details.as_ref().is_some_and(|details| {
                        details["field"] == "operation_id"
                            && details["limit_bytes"] == MAX_OPAQUE_TOKEN_BYTES
                    })
            })
    }
    pub fn validate(&self) -> Result<(), ApiError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(ApiError::protocol_mismatch(
                PROTOCOL_VERSION,
                self.protocol_version,
                true,
            ));
        }
        if !self.is_no_echo_rejection() {
            nonempty(&self.operation_id, "operation_id")?;
        }
        if (self.ok && self.result.is_some() && self.error.is_none())
            || (!self.ok && self.error.is_some() && self.result.is_none())
        {
            Ok(())
        } else {
            Err(invalid(
                "response must contain exactly the matching result or error",
            ))
        }
    }
}

macro_rules! args {
    ($(#[$struct_meta:meta])* $name:ident { $($(#[$meta:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$struct_meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $($(#[$meta])* pub $field: $ty),* }
    };
}
// One regular file of an exact artifact version, base64-encoded in the reply.
record!(ArtifactVersionStamp {
    version: i64,
    created_at: String
});
record!(ArtifactSelected {
    artifact_id: String,
    thread_id: String,
    created_at: String,
    updated_at: String,
    version: ArtifactVersion
});
record!(ArtifactHistory { #[serde(flatten)] artifact: ArtifactSummary, versions: RecordPage<ArtifactVersionStamp, ArtifactScopeFilter> });
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ArtifactGetResult {
    Selected(ArtifactSelected),
    History(ArtifactHistory),
}

pub use shellboy_protocol::attachment_reply::AttachmentReloadResult;
pub use shellboy_protocol::thread_reply::ModelListResult;
record!(ThreadImportResult { thread_id: String });
record!(MessagePendingItem {
    thread_id: String,
    total: u64,
    total_exact: bool
});
record!(MessagePendingResult { items: Vec<MessagePendingItem> });

pub use shellboy_protocol::thread_reply::{MessageCancelItem, MessageCancelResult};
record!(IdResolveResult { id: String });
pub use shellboy_protocol::history_reply::MessageSource;
record!(OperationCancelResult {
    operation_id: String,
    cancel_requested: bool
});
pub use shellboy_protocol::history_reply::{HistoryReceivedPage, HistoryReceivedRow};
pub use shellboy_protocol::thread_export::{
    HistoryExportGroup, HistoryExportMembership, HistoryExportNode, HistoryExportPage,
    HistoryExportRecord, HistoryExportReference, HistoryExportReferenceScope,
    HistoryExportRelations, HistoryExportRole, HistoryExportSource, ImportOrigin,
};
record!(RelationItem { node_id: String, provenance: NodeProvenance, #[serde(default, skip_serializing_if = "Option::is_none")] replacement_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] source_revision: Option<i64>, #[serde(default, skip_serializing_if = "Option::is_none")] source_hash: Option<String> });
pub const MAX_EVENT_THREAD_FILTER: usize = 64;
pub const MAX_EVENT_CHANGES: usize = 64;
/// Opaque cursor: the owner instance that issued it and a position of that instance's change clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventCursor {
    pub v: u32,
    pub instance_id: String,
    pub seq: u64,
}
pub(crate) const MAX_OPAQUE_TOKEN_BYTES: usize = 1024;

pub(crate) const MAX_NOTIFICATION_SNAPSHOT_BYTES: usize = 2048;
// A Turn-start ID can need six bytes of JSON escape per input byte.
pub(crate) const MAX_TURN_STARTED_SNAPSHOT_BYTES: usize =
    6 * MAX_OPAQUE_TOKEN_BYTES + r#"{"kind":"turn_started","input_operation_id":""}"#.len();

impl EventCursor {
    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).expect("event cursor serializes"))
    }
    pub fn decode(token: &str) -> Result<Self, ApiError> {
        let bad = || {
            ApiError::new(
                ErrorCode::CursorExpired,
                "change_cursor is malformed; restart without --change-cursor",
            )
        };
        if token.len() > MAX_OPAQUE_TOKEN_BYTES {
            return Err(invalid(format!(
                "change_cursor exceeds {MAX_OPAQUE_TOKEN_BYTES} bytes"
            )));
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| bad())?;
        let value: Self = serde_json::from_slice(&bytes).map_err(|_| bad())?;
        if value.v != 1 || value.instance_id.is_empty() {
            return Err(bad());
        }
        Ok(value)
    }
}

// A unit cursor is scoped to a name without embedding that name or trusting
// the token as authority. The clock independently verifies interval coverage.
pub(crate) fn named_unit_cursor(recipient: &str, cursor: &EventCursor) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "{}.{}",
        cursor.encode(),
        URL_SAFE_NO_PAD.encode(Sha256::digest(recipient.as_bytes()))
    )
}

pub(crate) fn decode_named_unit_cursor(
    recipient: &str,
    token: &str,
) -> Result<EventCursor, ApiError> {
    let bad = || invalid("Invalid named request unit cursor");
    if token.len() > MAX_OPAQUE_TOKEN_BYTES {
        return Err(bad());
    }
    let (position, _) = token.split_once('.').ok_or_else(bad)?;
    let cursor = EventCursor::decode(position)?;
    if named_unit_cursor(recipient, &cursor) != token {
        return Err(bad());
    }
    Ok(cursor)
}

pub const DRAFT_IMAGE_CHUNK_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DraftImageResult {
    Limits { request_bytes: u64 },
    Begun { upload_id: String },
    Appended { received_bytes: u64 },
    Committed { attachment: DraftImageAttachment },
    Released,
}

record!(DraftImageAttachment {
    id: String,
    path: std::path::PathBuf,
    /// Optional label, not a path to open or submit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_path: Option<String>,
    #[schemars(description = "Absent means image, including in saved commit outcomes.")]
    #[serde(
        default = "draft_image_kind",
        skip_serializing_if = "is_draft_image_kind"
    )]
    kind: AttachmentKind
});

fn draft_image_kind() -> AttachmentKind {
    AttachmentKind::Image
}

fn is_draft_image_kind(kind: &AttachmentKind) -> bool {
    *kind == draft_image_kind()
}

use shellboy_protocol::draft::DraftAnchorRefusal;
pub use shellboy_protocol::draft::{
    DraftListFilters, DraftListPage, DraftRecord, DraftState, DraftView,
};
record!(DraftSaveResult {
    accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anchor_refusal: Option<DraftAnchorRefusal>,
});

pub use shellboy_protocol::{Command, command_args::*};
mod command;
pub(crate) use command::{CommandPolicy, CommandRoute, ObservationCancellation};

pub(crate) mod validation;
pub use validation::Validate;
pub(crate) use validation::{ContextThread, HistoryListValidation, ValidateArgument, rfc3339};

args!(ShellToolArgs { command: String, #[serde(default, deserialize_with = "crate::tool_description::deserialize", skip_serializing_if = "Option::is_none")] #[schemars(with = "Option<crate::tool_description::DescriptionSchema>")] description: Option<String>, #[serde(default)] background: bool, #[serde(default)] stdin_open: bool, #[serde(default)] initial_stdin: Option<String>, #[serde(default = "utf8")] input_encoding: String, #[serde(default = "utf8")] output_encoding: String });
impl ShellToolArgs {
    pub fn validate(&self) -> Result<(), ApiError> {
        nonempty(&self.command, "command")?;
        if self.command.contains('\0')
            || self.input_encoding.contains('\0')
            || self.output_encoding.contains('\0')
        {
            return Err(invalid(
                "shell command and encoding names cannot contain NUL",
            ));
        }
        nonempty(&self.input_encoding, "input_encoding")?;
        nonempty(&self.output_encoding, "output_encoding")
    }
}
record!(MessageAccepted { #[serde(default, skip_serializing_if = "is_false")] to_human: bool, #[serde(default, skip_serializing_if = "is_false")] expect_reply: bool, message_id: String, thread_id: String, delivery_status: DeliveryStatus, #[serde(default, skip_serializing_if = "Option::is_none")] hint: Option<String>, assignment: Assignment, #[serde(default, skip_serializing_if = "Deliver::is_next")] deliver: Deliver, #[serde(default, skip_serializing_if = "Option::is_none")] run_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String> });
// Reply omits delivery when the answer is not delivered to an asking Thread.
fn reply_delivery_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<MessageAccepted>()
}
record!(MessageIgnored {
    message_id: String,
    at: String
});
record!(MessageReplied {
    message_id: String,
    reply_to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "reply_delivery_schema")]
    delivery: Option<MessageAccepted>,
});
impl MessageAccepted {
    pub fn validate(&self) -> Result<(), ApiError> {
        nonempty(&self.message_id, "message_id")?;
        nonempty(&self.thread_id, "thread_id")?;
        let assigned = self.assignment != Assignment::Pending;
        if assigned != (self.run_id.is_some() && self.turn_id.is_some())
            || self.run_id.is_some() != self.turn_id.is_some()
        {
            return Err(invalid("assignment and run/turn IDs disagree"));
        }
        optional_nonempty(self.run_id.as_deref(), "run_id")?;
        optional_nonempty(self.turn_id.as_deref(), "turn_id")
    }
}
pub use shellboy_protocol::thread_reply::Page;
pub use shellboy_protocol::thread_reply::RecordPage;
record!(MessageListFilters {
    #[serde(default, skip_serializing_if = "Option::is_none")] reply_state: Option<MessageListReplyState>,
    #[serde(skip_serializing_if = "Option::is_none")] owed_by_thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] asked_by_thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] to_omitted: bool,
});
record!(MessageListPage {
    items: Vec<Value>,
    limit: u32,
    filters: MessageListFilters,
    #[serde(default, skip_serializing_if = "Option::is_none")] next_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] change_cursor: Option<String>
});
record!(NamedRecipient {
    name: String,
    pending: PendingReplyCount
});
pub type MessageRecipientsPage = RecordPage<NamedRecipient, NoListFilters>;

record!(NoListFilters {});
record!(ArtifactListFilter { #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] scheme: Option<String> });
record!(ThreadScopeFilter { thread_id: String });
record!(ArtifactScopeFilter {
    artifact_id: String
});
record!(RelationListFilters {
    node_id: String,
    relation: HistoryRelation
});
record!(HistoryListFilters {
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] shell_state: Option<String>,
    excerpt_chars: u32,
});
pub type HistoryListPage = RecordPage<HistorySnippet, HistoryListFilters>;
pub type RelationListPage = RecordPage<RelationItem, RelationListFilters>;

record!(WaitResult { status: WaitStatus, matched: Vec<WaitCondition>, snapshot: Value, #[serde(default, skip_serializing_if = "Option::is_none")] settlement_cursor: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] reason: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] hint: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] admission_wait_ms: Option<u64>, #[serde(default, skip_serializing_if = "Option::is_none")] admission_refusals: Option<u64> });
pub(crate) fn wait_timeout_reason(timeout_ms: u64) -> String {
    format!("wait reached its {timeout_ms} ms deadline; targets continue")
}

pub(crate) const MAX_PAGE_CURSOR_BYTES: usize = 8192;

/// Versioned opaque page cursor. Scope, filters, and revision bind it to one query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageCursor {
    pub version: u32,
    pub scope: String,
    pub filter: String,
    pub last_sort_key: String,
    pub watermark: u64,
    pub revision: u64,
    pub encoding: Option<String>,
}
impl PageCursor {
    pub(crate) fn decode_version(
        token: &str,
        scope: &str,
        filter: &str,
        revision: u64,
        encoding: Option<&str>,
        version: u32,
    ) -> Result<Self, ApiError> {
        let expired = || {
            ApiError::new(
                ErrorCode::CursorExpired,
                "cursor no longer matches this query",
            )
        };
        if token.len() > MAX_PAGE_CURSOR_BYTES {
            return Err(expired());
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| expired())?;
        let value: Self = serde_json::from_slice(&bytes).map_err(|_| expired())?;
        if value.version != version
            || value.scope != scope
            || value.filter != filter
            || value.revision != revision
        {
            return Err(expired());
        }
        if value.encoding.as_deref() != encoding {
            return Err(ApiError::new(
                ErrorCode::CursorEncodingMismatch,
                "cursor encoding changed",
            )
            .hint("restart reading without the previous cursor"));
        }
        Ok(value)
    }
    pub fn encode(&self) -> Result<String, ApiError> {
        serde_json::to_vec(self)
            .map(|v| URL_SAFE_NO_PAD.encode(v))
            .map_err(|_| invalid("cursor cannot be encoded"))
    }
    pub fn decode(
        token: &str,
        scope: &str,
        filter: &str,
        revision: u64,
        encoding: Option<&str>,
    ) -> Result<Self, ApiError> {
        Self::decode_version(token, scope, filter, revision, encoding, 1)
    }
    pub fn decode_live(
        token: &str,
        scope: &str,
        filter: &str,
        revision: u64,
        encoding: Option<&str>,
    ) -> Result<Self, ApiError> {
        Self::decode_version(token, scope, filter, revision, encoding, 2)
    }
}

/// Read one bounded frame. A clean EOF before the prefix is distinct from truncation.
pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
) -> Result<Option<T>, ApiError> {
    let Some(bytes) = read_frame_bytes(reader).await? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| invalid("invalid frame JSON"))
}
pub(crate) async fn read_frame_bytes<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Vec<u8>>, ApiError> {
    let mut prefix = [0; 4];
    let n = reader.read(&mut prefix[..1]).await.map_err(frame_io)?;
    if n == 0 {
        return Ok(None);
    }
    reader
        .read_exact(&mut prefix[1..])
        .await
        .map_err(frame_io)?;
    let len = u32::from_be_bytes(prefix) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "invalid or excessive frame length",
        ));
    }
    // Grow with received data, not an untrusted advertised allocation. Take
    // prevents read_to_end from consuming a following frame on this stream.
    let mut bytes = Vec::new();
    reader
        .take(len as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(frame_io)?;
    if bytes.len() != len {
        return Err(frame_io(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "incomplete frame payload",
        )));
    }
    Ok(Some(bytes))
}
pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    value: &T,
) -> Result<(), ApiError> {
    let bytes = encode_frame(value)?;
    write_encoded_frame(writer, &bytes).await
}

/// Prepare and validate the complete payload before any frame bytes are sent.
pub(crate) fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, ApiError> {
    let bytes =
        serde_json::to_vec(value).map_err(|_| invalid("value cannot be encoded as JSON"))?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "frame exceeds the byte limit",
        ));
    }
    Ok(bytes)
}

pub(crate) async fn write_encoded_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    bytes: &[u8],
) -> Result<(), ApiError> {
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .await
        .map_err(frame_io)?;
    writer.write_all(bytes).await.map_err(frame_io)?;
    writer.flush().await.map_err(frame_io)
}
fn frame_io(error: std::io::Error) -> ApiError {
    ApiError::new(
        ErrorCode::IoFailed,
        format!("local protocol I/O failed: {error}"),
    )
}

// Core result records deliberately retain provider-specific bodies as JSON payloads.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum MessageGetResult {
    Details(Box<MessageDetails>),
    Source(MessageSource),
}
record!(MessageDetails { #[serde(default, skip_serializing_if = "Option::is_none")] held_by: Option<MessageHeldBy>, #[serde(default, skip_serializing_if = "is_false")] to_human: bool, #[serde(default, skip_serializing_if = "Option::is_none")] named_recipient: Option<String>, sender: MessageSender, context: crate::context::ExecutionContext, message_id: String, thread_id: String, delivery_status: DeliveryStatus, #[serde(default, skip_serializing_if = "Option::is_none")] hint: Option<String>, assignment: Assignment, #[serde(default, skip_serializing_if = "Option::is_none")] run_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String>, #[serde(default, skip_serializing_if = "is_false")] expect_reply: bool, #[serde(default, skip_serializing_if = "Option::is_none")] reply: Option<Value>, #[serde(default, skip_serializing_if = "Option::is_none")] answer_schema: Option<serde_json::Map<String, Value>>, #[serde(default, skip_serializing_if = "Option::is_none")] reply_to: Option<String> });
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[derive(PartialEq, Eq)]

pub enum RunStopReason {
    ModelRequestCeilingReached { requests_used: u32 },
}
record!(RunModelRequests {
    ceiling: u32,
    used: u32
});
record!(RunListResult { items: Vec<RunSummary> });
record!(RunSummary {
    run_id: String,
    thread_id: String,
    state: RunState
});
record!(RunDetails { #[serde(default, skip_serializing_if = "Option::is_none")] stop_settlement_failure: Option<RunStopSettlementFailure>, #[serde(default, skip_serializing_if = "Option::is_none")] model_requests: Option<RunModelRequests>, #[serde(default, skip_serializing_if = "Option::is_none")] stop_reason: Option<RunStopReason>, #[serde(default, skip_serializing_if = "Option::is_none")] waiting_reason: Option<RunWaitReason>, #[serde(default, skip_serializing_if = "Option::is_none")] usage_totals: Option<Value>, context: crate::context::ExecutionContext, run_id: String, thread_id: String, state: RunState, #[serde(default, skip_serializing_if = "Option::is_none")] turn_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] end_message_node_id: Option<String>, owned_execution_ids: Vec<String>, #[serde(default, skip_serializing_if = "Option::is_none")] recovery_hint: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] revisit: Option<RevisitSummary> });
record!(TurnListResult { items: Vec<TurnSummary> });
record!(TurnSummary {
    turn_id: String, run_id: String, thread_id: String, state: TurnState,
    #[serde(skip_serializing_if = "Option::is_none")] end_message_node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] recovery_error: Option<ApiError>,
    recovery_limited: bool
});
record!(TurnDetails { #[serde(default, skip_serializing_if = "Option::is_none")] usage_totals: Option<Value>, context: crate::context::ExecutionContext, turn_id: String, run_id: String, thread_id: String, state: TurnState, #[serde(default, skip_serializing_if = "Option::is_none")] end_message_node_id: Option<String>, #[serde(default, skip_serializing_if = "Option::is_none")] recovery_hint: Option<String> });
pub use shellboy_protocol::shell_reply::ShellProcessExitFailure;
use shellboy_protocol::shell_reply::{ShellDetails, ShellWait};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ShellStopResult {
    Accepted(Accepted),
    Finished(Box<ShellDetails>),
}
record!(AttachmentRemoveResult {
    attachment_id: String,
    removed: bool
});
// `changed_by` is serialized even without a caller; null is not omission.
fn nullable_origin_identity(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <Option<OriginIdentity> as schemars::JsonSchema>::json_schema(generator)
}

// Config edit details are open; authenticated change provenance is not.
record!(DocsSourceEntry {
    name: String,
    path: std::path::PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")] launch_provided: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] read_only: Option<bool>,
});

record!(DocsSourceListResult {
    items: Vec<DocsSourceEntry>,
});
record!(DocsSourceGetResult {
    source: DocsSourceEntry
});
record!(DocsSourceAddResult {
    source: crate::docs::Registration,
    written: bool,
});
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DocsSourceRemoveState {
    Changed,
}

record!(DocsSourceRemoveResult {
    source: crate::docs::Registration,
    removed: bool,
    written: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<DocsSourceRemoveState>,
});

record!(ConfigSetResult {
    #[serde(default, skip_serializing_if = "Option::is_none")] hint: Option<String>,
    #[schemars(schema_with = "nullable_origin_identity")]
    changed_by: Option<OriginIdentity>,
    #[serde(flatten)] fields: std::collections::BTreeMap<String, Value>,
});
record!(CredentialsSetResult {
    connection: String,
    stored: bool,
    replaced: bool,
    key_source: crate::config::KeySource,
    credentials_path: std::path::PathBuf,
    permissions_tightened: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] warning: Option<String>,
    #[schemars(schema_with = "nullable_origin_identity")]
    changed_by: Option<OriginIdentity>,
});
record!(CredentialsClearResult {
    connection: String,
    cleared: bool,
    key_source: crate::config::KeySource,
    credentials_path: std::path::PathBuf,
    #[schemars(schema_with = "nullable_origin_identity")]
    changed_by: Option<OriginIdentity>,
});
use shellboy_protocol::shell_reply::ShellOutput;
record!(ShellWriteResult {
    bytes_written: u64,
    status: ShellWriteStatus,
    stdin_open: bool,
    reason: Option<String>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum HistoryReadResult {
    Selection(HistoryNodeSelection),
    Body(Box<HistoryBody>),
}
record!(SearchMatch {
    node_id: String,
    excerpt: String,
    distance: f64
});

pub use shellboy_protocol::index_reply::{
    IndexCoverageCounts, IndexCoverageWindow, IndexProbeObservation, IndexRecoveryState,
    IndexShrinkStatus, IndexSpaceStatus, IndexStatus, IndexUnverifiedSource,
};
record!(StorageAdvisory {
    reason: StorageAdvisoryReason,
    hint: String
});
record!(StorageStatus { #[serde(default, skip_serializing_if = "Vec::is_empty")] advisories: Vec<StorageAdvisory>, logical_live_bytes: u64, reclaimable_bytes: u64, db_bytes: u64, wal_bytes: u64, managed_bytes: u64, log_bytes: u64, rotated_log_bytes: u64, #[serde(default, skip_serializing_if = "Option::is_none")] filesystem_free_bytes: Option<u64>, warning_bytes: u64, limit_bytes: u64 });
record!(ShellListItem {
    #[serde(default, skip_serializing_if = "Option::is_none")] last_output_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] foreground: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] wait: Option<ShellWait>,
    execution_id: String,
    #[serde(default)] run_id: Option<String>,
    thread_id: String,
    #[serde(default)] turn_id: Option<String>,
    #[serde(default)] stdin_open: Option<bool>,
    #[serde(default)] stdin_last_write_at: Option<String>,
    started_at: Option<String>,
    ended_at: Option<String>,
    state: String,
    exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] description: Option<String>,
    command_excerpt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] command_characters: Option<u64>,
    command_excerpt_redacted: bool,
    command_excerpt_truncated: bool,
    started_at_known: bool,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(TimeWindowResult {
    since: Option<String>,
    until: Option<String>,
    bounds: String,
    durations: String,
    unknown_starts: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ShellListFilters {
    #[serde(skip_serializing_if = "Option::is_none")] execution_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")] active_run_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] until: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] command_contains_omitted: bool,
});
record!(CompactListFilters {
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")] since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] until: Option<String>,
});
record!(CompactListResult {
    items: Vec<Value>,
    limit: u32,
    filters: CompactListFilters,
    more: bool,
    period: TimeWindowResult,
    coverage: Value,
});
record!(ShellListResult {
    #[serde(default, skip_serializing_if = "Option::is_none")] limited_run_ids: Option<Vec<String>>,
    #[serde(flatten)] page: RecordPage<ShellListItem, ShellListFilters>,
    scanned: u64,
    scan_limit: u64,
    scan_budget_reached: bool,
    period: TimeWindowResult,
    ordering: String,
    redaction: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageNumber {
    known_sum: Option<u64>,
    unknown_count: u64,
    overflow: bool,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageAttemptTotals {
    count: u64,
    input_tokens: UsageNumber,
    cached_tokens: UsageNumber,
    output_tokens: UsageNumber,
    reasoning_tokens: UsageNumber,
    total_tokens: UsageNumber,
    duration_ms: UsageNumber,
    first_known_started_at: Option<String>,
    last_known_started_at: Option<String>,
    unknown_start_count: u64,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageAttemptPeriod {
    first_known_started_at: Option<String>,
    last_known_started_at: Option<String>,
    unknown_start_count: u64,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageCoverage {
    scope_complete: bool,
    descendants: String,
    summary: String,
    embedding: String,
    rag: String,
    excluded_attempt_states: Vec<String>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageTimingMeasured {
    count: u64,
    duration_ms: UsageNumber,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageTimingNotApplicable {
    duration_ms: Option<UsageNumber>,
    status: String,
    reason: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum UsageTiming {
    Measured(UsageTimingMeasured),
    NotApplicable(UsageTimingNotApplicable),
}
record!(UsageActiveAttempt {
    state: String,
    count: u64,
    elapsed_ms: Option<u64>,
    unknown_elapsed_count: u64,
    overflow: bool,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageActive {
    observed_at: Option<String>,
    model_attempts: Vec<UsageActiveAttempt>,
    run: UsageTiming,
    shell: UsageTiming,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(CompactionUsageResult {
    compactions: u64,
    malformed_records: u64,
    requests: u64,
    input_tokens: UsageNumber,
    cached_tokens: UsageNumber,
    cache_creation_tokens: UsageNumber,
    output_tokens: UsageNumber,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageAggregateResult {
    scope: String,
    scope_id: String,
    thread_id: Option<String>,
    include_children: bool,
    turn_lifetime_ms: Option<u64>,
    attempt_period: UsageAttemptPeriod,
    selected_threads: u64,
    coverage: UsageCoverage,
    model_attempts: std::collections::BTreeMap<String, UsageAttemptTotals>,
    compaction: CompactionUsageResult,
    model_duration_ms: UsageNumber,
    run: UsageTiming,
    shell: UsageTiming,
    active: UsageActive,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")] requested_period: Option<TimeWindowResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")] connection_rates: Option<Value>
});
record!(PromptCacheDiagnostics {
    #[serde(rename = "type")] kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] cache_missed_tokens: Option<u64>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageAttemptPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")] input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] total_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] input_tokens_details: Option<UsageInputTokenDetails>,
    #[serde(default, skip_serializing_if = "Option::is_none")] output_tokens_details: Option<UsageOutputTokenDetails>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageInputTokenDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")] cached_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] cache_creation_tokens: Option<u64>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageOutputTokenDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")] reasoning_tokens: Option<u64>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageInputBytes {
    unit: String,
    total: u64,
    categories: std::collections::BTreeMap<String, u64>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageAttemptResult {
    attempt_id: String,
    thread_id: String,
    run_id: String,
    turn_id: String,
    state: String,
    usage: UsageAttemptPayload,
    prompt_cache_diagnostics: Option<PromptCacheDiagnostics>,
    input_bytes: Option<UsageInputBytes>,
    output_limit: Option<AttemptOutputLimit>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageBreakdownCoverage {
    unknown_starts: String,
    summary: String,
    summary_unknown_time: String,
    summary_malformed: String,
    embeddings: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageBreakdownCache {
    ratio: Option<f64>,
    paired_count: u64,
    unknown_pair_count: u64,
    /// Exact unsigned decimal sum of input tokens over requests with both counts known.
    paired_input_tokens: String,
    /// Exact unsigned decimal sum of cached tokens over requests with both counts known.
    paired_cached_tokens: String
});
record!(UsageBreakdownItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache: Option<UsageBreakdownCache>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(UsageBreakdownResult {
    thread_id: Option<String>,
    group_by: String,
    timezone: String,
    requested_period: TimeWindowResult,
    /// Groups cover the current candidate window. The same key can recur in later windows; sum additive fields by key.
    items: Vec<UsageBreakdownItem>,
    more: bool,
    next_cursor: Option<String>,
    scanned_candidates: u64,
    matched_attempts: u64,
    #[serde(default)] scanned_compaction_candidates: Option<u64>,
    #[serde(default)] scanned_compaction_bytes: Option<u64>,
    #[serde(default)] compaction_byte_limit: Option<u64>,
    #[serde(default)] matched_compactions: Option<u64>,
    #[serde(default)] malformed_compaction_records: Option<u64>,
    /// Shell-exit only: terminal executions in scope with no usable saved start.
    #[serde(default, skip_serializing_if = "Option::is_none")] excluded_time_count: Option<u64>,
    /// Shell-exit only: terminal executions in scope outside the requested period.
    #[serde(default, skip_serializing_if = "Option::is_none")] outside_period_count: Option<u64>,
    row_limit: u64,
    /// Explicit group limit, or the number emitted on a frame-sized page when omitted (except shell-exit).
    group_limit: u32,
    scan_truncated: bool,
    scope_complete: bool,
    statistics_scope: String,
    coverage: UsageBreakdownCoverage,
    elapsed_ms: f64,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
// Preserve the established Rust variants as well as the untagged wire shape.
#[allow(clippy::large_enum_variant)]
pub enum UsageGetResult {
    Aggregate(UsageAggregateResult),
    Attempt(UsageAttemptResult),
    Breakdown(UsageBreakdownResult),
}
record!(StatusMemoryMetric {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] bytes: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] unavailable_reason: Option<Option<String>>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(StatusMemoryProcess {
    pid: u32,
    platform: String,
    observed_at: String,
    metrics: std::collections::BTreeMap<String, StatusMemoryMetric>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(StatusMemoryCache {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] retained_bytes: Option<Option<u64>>,
    limit_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] entries: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] entry_unit: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] unavailable_reason: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] live_encoded_bytes: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] pinned_bytes: Option<Option<u64>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "deserialize_present_nullable")] live_bytes: Option<Option<u64>>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(StatusMemoryResult {
    owner_version: String,
    protocol_version: u32,
    process: StatusMemoryProcess,
    caches: std::collections::BTreeMap<String, StatusMemoryCache>,
    accounting: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
// Preserve the established Rust variants as well as the untagged wire shape.
#[allow(clippy::large_enum_variant)]
pub enum StatusResult {
    Activity(crate::status::StatusSnapshot),
    Memory(StatusMemoryResult),
}
impl<'de> Deserialize<'de> for StatusResult {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;
        let value = Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| D::Error::custom("status result must be an object"))?;
        let activity = [
            "instance_id",
            "observed_at",
            "scope",
            "consistency",
            "fingerprint",
            "filters",
            "items",
            "receipt_budget",
        ]
        .iter()
        .all(|key| object.contains_key(*key));
        let memory = ["process", "caches", "accounting"]
            .iter()
            .all(|key| object.contains_key(*key));
        match (activity, memory) {
            (true, false) => serde_json::from_value(value)
                .map(Self::Activity)
                .map_err(D::Error::custom),
            (false, true) => serde_json::from_value(value)
                .map(Self::Memory)
                .map_err(D::Error::custom),
            _ => Err(D::Error::custom("status result is incomplete or ambiguous")),
        }
    }
}
pub(crate) fn deserialize_present_nullable<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StatusReply {
    Object(StatusReplyObject),
    Raw(Value),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusReplyObject {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub delivered: Option<Option<bool>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub accepted: Option<Option<bool>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub delivery_status: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub assignment: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub message_id: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub thread_id: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub run_id: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub turn_id: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub status: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_nullable"
    )]
    pub error: Option<Option<Value>>,
    #[serde(default, flatten)]
    pub additional_properties: std::collections::BTreeMap<String, Value>,
}
impl StatusReply {
    pub(crate) fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}
record!(StatusTarget {
    command: String,
    args: Value,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ReceiptBudget {
    accounted_bytes: u64,
    limit_bytes: u64,
    max_outcome_bytes: u64,
    result_retention_seconds: u64,
    result_retention: String,
    expired_replay: String,
    control_headroom_bytes: u64,
    control_limit_bytes: u64,
    control_available_bytes: u64,
    protected_old_pending_bytes: u64,
    at_limit: bool,
    available_bytes: u64,
    full_result_admission_blocked: bool,
    recovery: String,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ConfigLoadedView {
    present: bool,
    content_hash: Option<String>,
    values: Value,
    redacted_fields: Vec<String>,
    credential_env_set: std::collections::BTreeMap<String, bool>,
    credential_source: std::collections::BTreeMap<String, String>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ConfigFileView {
    present: bool,
    content_hash: Option<String>,
    valid: bool,
    error: Option<String>,
    values: Option<Value>,
    redacted_fields: Vec<String>,
    credential_source: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ConfigCredentialsFileView {
    path: Option<std::path::PathBuf>,
    present: bool,
    valid: bool,
    error: Option<String>,
    warning: Option<String>,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(ConfigRestartView { all_fields_require_restart: bool, #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value> });
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ConfigAppliesAt {
    #[serde(rename = "at start")]
    Start,
    #[serde(rename = "at creation")]
    Creation,
    #[serde(rename = "next Run")]
    NextRun,
    #[serde(rename = "next Turn")]
    NextTurn,
    #[serde(rename = "at save")]
    Save,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigStartupConsumer {
    Owner,
    Tui,
}
record!(ConfigFieldState {
    pending_in_file: Option<bool>,
    applies_at: ConfigAppliesAt,
    startup_consumer: Option<ConfigStartupConsumer>,
});
record!(StartupEmbeddingConnection {
    name: String,
    values: Value,
    field_state: std::collections::BTreeMap<String, ConfigFieldState>,
});
record!(ConfigGetResult {
    #[serde(default, skip_serializing_if = "Option::is_none")] docs_source_move: Option<crate::config::retired::MoveNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")] extra_instructions_move: Option<crate::config::retired::MoveNotice>,
    config_path: Option<std::path::PathBuf>,
    loaded: ConfigLoadedView,
    file: ConfigFileView,
    credentials_file: ConfigCredentialsFileView,
    differs: bool,
    differing_fields: Option<Vec<String>>,
    field_state: std::collections::BTreeMap<String, ConfigFieldState>,
    has_unadopted_changes: Option<bool>,
    embedding_connection: Option<StartupEmbeddingConnection>,
    restart: ConfigRestartView,
    #[serde(default, flatten)] additional_properties: std::collections::BTreeMap<String, Value>
});
record!(Accepted { accepted: bool });
pub use shellboy_protocol::thread_reply::ThreadDeleteResult;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod message_acknowledgement_tests {
    use super::*;

    #[test]
    fn tolerant_response_records_accept_additive_fields_but_request_args_stay_strict() {
        let result: MessageAccepted = serde_json::from_value(serde_json::json!({
            "message_id":"m", "thread_id":"t", "delivery_status":"accepted",
            "assignment":"pending", "future_field":true
        }))
        .unwrap();
        assert_eq!(result.message_id, "m");
        assert!(
            serde_json::from_value::<ThreadListArgs>(serde_json::json!({
                "future_field":true
            }))
            .is_err()
        );
    }

    #[test]
    fn operation_result_schema_has_every_wire_operation() {
        let public: Value = serde_json::from_str(&schema_json()).unwrap();
        let results = public["operation_results"].as_object().unwrap();
        let requests = public["definitions"]["Request"]["oneOf"]
            .as_array()
            .unwrap();
        let expected: std::collections::BTreeSet<_> = requests
            .iter()
            .map(|variant| variant["properties"]["command"]["const"].as_str().unwrap())
            .collect();
        let actual: std::collections::BTreeSet<_> = results.keys().map(String::as_str).collect();
        assert_eq!(
            expected, actual,
            "document precisely the wire result operations"
        );
        for name in ["thread.create", "connection.test"] {
            assert_eq!(
                results[name],
                serde_json::Value::Bool(true),
                "{name} remains opaque"
            );
        }
        for name in [
            "status",
            "shell.list",
            "shell.background",
            "turn.interrupt",
            "usage.get",
            "config.get",
            "config.set",
        ] {
            assert_ne!(
                results[name],
                serde_json::Value::Bool(true),
                "{name} has an existing typed result schema"
            );
        }
        assert_eq!(
            results["shell.list"]["properties"]["items"]["type"],
            "array"
        );
        assert_eq!(
            results["config.get"]["properties"]["loaded"]["$ref"],
            "#/definitions/ConfigLoadedView"
        );
        let recall_states = results["history.recall"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|variant| variant["properties"]["status"]["const"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(recall_states, ["end", "found", "not_in_window"].into());
        assert_eq!(
            results["history.received"]["properties"]["items"]["type"],
            "array"
        );
        assert_eq!(results["status"]["anyOf"].as_array().unwrap().len(), 2);
        assert_eq!(results["usage.get"]["anyOf"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn human_ask_and_acknowledgement_use_backward_compatible_wire_fields() {
        let ask = Command::MessageAsk(MessageAskArgs {
            answer_schema: None,
            human: false,
            sender_label: None,
            thread_id: None,
            to: None,
            deliver: Deliver::Next,
            text: "Choose A or B".into(),
        });
        let wire = serde_json::to_value(&ask).unwrap();
        assert_eq!(wire["command"], "message.ask");
        assert_eq!(wire["args"], serde_json::json!({"text":"Choose A or B"}));
        assert_eq!(serde_json::from_value::<Command>(wire).unwrap(), ask);

        let accepted: MessageAccepted = serde_json::from_value(serde_json::json!({
            "message_id":"question", "thread_id":"thread", "delivery_status":"accepted",
            "assignment":"pending", "expect_reply":true
        }))
        .unwrap();
        assert!(!accepted.to_human);
        let encoded = serde_json::to_value(accepted).unwrap();
        assert!(encoded.get("to_human").is_none(), "{encoded}");
    }

    #[test]
    fn send_without_a_delivery_mode_queues_for_the_next_request() {
        let args: MessageSendArgs =
            serde_json::from_value(serde_json::json!({"thread_id":"t","text":"queued"})).unwrap();
        assert_eq!(args.deliver, Deliver::Next);
    }

    #[test]
    fn acknowledgement_delivery_mode_is_typed_defaults_next_and_accepts_additive_fields() {
        let mut wire = serde_json::json!({"message_id":"message","thread_id":"thread","delivery_status":"accepted","assignment":"new_run","run_id":"run","turn_id":"turn","deliver":"now"});
        let accepted: MessageAccepted = serde_json::from_value(wire.clone()).unwrap();
        accepted.validate().unwrap();
        assert_eq!(accepted.deliver, Deliver::Now);
        assert_eq!(serde_json::to_value(&accepted).unwrap(), wire);
        wire.as_object_mut().unwrap().remove("deliver");
        assert_eq!(
            serde_json::from_value::<MessageAccepted>(wire.clone())
                .unwrap()
                .deliver,
            Deliver::Next
        );
        wire["future_delivery_flag"] = serde_json::json!(true);
        let additive: MessageAccepted = serde_json::from_value(wire).unwrap();
        assert_eq!(additive.deliver, Deliver::Next);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod recovery_rewind_args_tests {
    use super::*;

    fn request(thread_id: Option<&str>, dry_run: bool) -> Request {
        Request::new(
            "instance:recovery-rewind-validation",
            Command::ThreadRewind(ThreadRewindArgs {
                thread_id: thread_id.map(str::to_owned),
                node_id: "node".into(),
                exclude_node: false,
                dry_run,
                recovery_run_id: Some("exact-run".into()),
            }),
        )
    }

    #[test]
    fn recovery_selector_requires_explicit_thread_and_forbids_dry_run() {
        assert_eq!(
            request(None, false).validate().unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(
            request(Some("thread"), true).validate().unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        request(Some("thread"), false).validate().unwrap();
    }
}

pub(crate) fn validate_new_delivery(deliver: Deliver) -> Result<(), ApiError> {
    if deliver == Deliver::Now {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "deliver now has been removed",
        ));
    }
    Ok(())
}

/// The saved form: sorted, without duplicates or `none`.
pub(crate) fn saved_schedule_notices(
    values: &[ScheduleNotify],
) -> Result<Vec<ScheduleNotify>, ApiError> {
    if values.contains(&ScheduleNotify::None)
        && values.iter().any(|value| *value != ScheduleNotify::None)
    {
        return Err(invalid("notify none cannot be combined with other values"));
    }
    let mut saved: Vec<ScheduleNotify> = values
        .iter()
        .copied()
        .filter(|value| *value != ScheduleNotify::None)
        .collect();
    saved.sort_unstable();
    saved.dedup();
    Ok(saved)
}

pub(crate) const THREAD_LIST_STATES: &[ThreadListState] = &[
    ThreadListState::Idle,
    ThreadListState::Live,
    ThreadListState::Stopping,
    ThreadListState::Preparing,
    ThreadListState::Running,
    ThreadListState::Waiting,
    ThreadListState::RecoveryWait,
    ThreadListState::Completed,
    ThreadListState::Stopped,
    ThreadListState::Failed,
    ThreadListState::AwaitingYou,
    ThreadListState::ActiveWork,
    ThreadListState::OtherWork,
];
pub(crate) fn thread_list_state_name(state: ThreadListState) -> &'static str {
    match state {
        ThreadListState::Idle => "idle",
        ThreadListState::Live => "live",
        ThreadListState::Stopping => "stopping",
        ThreadListState::Preparing => "preparing",
        ThreadListState::Running => "running",
        ThreadListState::Waiting => "waiting",
        ThreadListState::RecoveryWait => "recovery_wait",
        ThreadListState::Completed => "completed",
        ThreadListState::Stopped => "stopped",
        ThreadListState::Failed => "failed",
        ThreadListState::AwaitingYou => "awaiting_you",
        ThreadListState::ActiveWork => "active_work",
        ThreadListState::OtherWork => "other_work",
    }
}
