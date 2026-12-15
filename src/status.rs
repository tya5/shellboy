//! Bounded projections of recorded work, made in one owner read transaction.
use crate::protocol::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, FixedOffset};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use shellboy_protocol::history_reply::RevisitSummary;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkItem {
    pub kind: String,
    pub id: String,
    pub state: String,
    pub thread_id: String,
    pub thread_title: String,
    pub parent_thread_id: Option<String>,
    pub current_connection: String,
    pub current_model: String,
    pub run_id: Option<String>,
    pub owner_run_id: Option<String>,
    pub turn_id: Option<String>,
    pub execution_id: Option<String>,
    pub message_id: Option<String>,
    pub attempt_id: Option<String>,
    pub operation_id: Option<String>,
    pub end_message_node_id: Option<String>,
    pub response_nodes: Vec<ResponseNodeRef>,
    pub response_nodes_truncated: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expect_reply: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::deserialize_present_nullable"
    )]
    pub reply: Option<Option<crate::protocol::StatusReply>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    pub created_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub updated_at: Option<String>,
    pub activity_at: String,
    /// Shell-only saved description, normalized and redacted as in `shell.list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 80))]
    pub description: Option<String>,
    /// Shell-only sanitized and redacted command excerpt, as in `shell.list`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 512))]
    pub command_excerpt: Option<String>,
    /// Read-time duration for live shells; saved duration for terminal shells.
    pub elapsed_ms: Option<u64>,
    pub last_output_at: Option<String>,
    #[serde(default)]
    pub stdin_open: Option<bool>,
    #[serde(default)]
    pub stdin_last_write_at: Option<String>,
    pub attempt_connection: Option<String>,
    pub attempt_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub authentication_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_warning_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_outcome: Option<crate::compaction::discard::CompactionOutcomeFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revisit: Option<RevisitSummary>,
    /// The same saved Run fact `run.get` returns; present only while the Run is `stopping`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_settlement_failure: Option<RunStopSettlementFailure>,
    pub targets: Vec<crate::protocol::StatusTarget>,
    #[serde(default, flatten)]
    pub additional_properties: std::collections::BTreeMap<String, Value>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResponseNodeRef {
    pub ordinal: u64,
    pub item_id: Option<String>,
    pub kind: String,
    pub phase: Option<String>,
    pub node_id: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusFilters {
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_after: Option<String>,
    pub state: Vec<String>,
    pub all: bool,
    #[serde(default, flatten)]
    pub additional_properties: std::collections::BTreeMap<String, Value>,
}
/// Cumulative transport refusals and the corresponding owner budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IpcAdmissionStatus {
    pub max_connections: usize,
    pub wait: IpcAdmissionClass,
    pub ordinary: IpcAdmissionClass,
    pub bounded: IpcAdmissionClass,
    pub message: IpcAdmissionClass,
    pub stop: IpcAdmissionClass,
    pub status: IpcAdmissionClass,
    pub memory: IpcAdmissionClass,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IpcAdmissionClass {
    pub limit: usize,
    pub refused: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CappedActivityCount {
    pub count: u32,
    pub capped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActivityCounts {
    pub running: CappedActivityCount,
    pub awaiting_you: CappedActivityCount,
}

impl ActivityCounts {
    fn read(db: &Connection) -> Result<Self> {
        fn capped(observed: u32) -> CappedActivityCount {
            CappedActivityCount {
                count: observed.min(MAX_LIST_LIMIT),
                capped: observed > MAX_LIST_LIMIT,
            }
        }
        let (running, awaiting_you) = db
            .query_row(
                "SELECT
                 (SELECT count(*) FROM (SELECT 1 FROM run INDEXED BY one_live_run
                    WHERE state IN ('live','stopping') LIMIT ?1)),
                 (SELECT count(*) FROM (SELECT 1 FROM receipt INDEXED BY receipt_human_reply_pending
                    WHERE json_extract(result_json,'$.reply.state')='pending'
                      AND json_extract(result_json,'$.to_human')=1 LIMIT ?1))",
                [MAX_LIST_LIMIT + 1],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(sql)?;
        Ok(Self {
            running: capped(running),
            awaiting_you: capped(awaiting_you),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LaunchInputStatus {
    pub instruction_count: usize,
    pub docs_sources: Vec<crate::protocol::DocsSourceEntry>,
}

/// Status Thread continuations may return short or empty items with next_cursor when the candidate work budget is reached. Follow next_cursor with the same filters; only its absence ends the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatusSnapshot {
    pub owner_version: String,
    pub protocol_version: u32,
    pub instance_id: String,
    /// Prefix that new operation IDs must carry (`<instance_id>.<n>`).
    pub operation_epoch: String,
    pub observed_at: String,
    pub scope: String,
    pub consistency: String,
    pub fingerprint: String,
    #[serde(flatten)]
    pub page: RecordPage<WorkItem, StatusFilters>,
    pub receipt_budget: crate::protocol::ReceiptBudget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_counts: Option<ActivityCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ipc_admission: Option<IpcAdmissionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_inputs: Option<LaunchInputStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_source_move: Option<crate::config::retired::MoveNotice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_instructions_move: Option<crate::config::retired::MoveNotice>,
    #[serde(default, flatten)]
    pub additional_properties: std::collections::BTreeMap<String, Value>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    version: u32,
    instance: String,
    filter: String,
    scope: String,
    watermark: String,
    last: (String, String),
    last_activity: String,
}
type Result<T> = std::result::Result<T, ApiError>;
fn sql(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, "Cannot read recorded work status")
}
fn cursor_error() -> ApiError {
    ApiError::new(
        ErrorCode::CursorExpired,
        "Work cursor is invalid or belongs to another query; restart without cursor",
    )
}
fn stamp(value: &str) -> Result<DateTime<FixedOffset>> {
    crate::protocol::rfc3339(value, || {
        ApiError::new(
            ErrorCode::InvalidState,
            "Recorded work timestamp is invalid",
        )
    })
}
// Both status paths project only bounded strings, never the full error record.
fn turn_recovery_fields(alias: &str) -> String {
    let saved = format!("{alias}.recovery_reason_json");
    ["message", "hint"].map(|key| format!(
        "CASE WHEN json_valid({saved}) THEN CASE WHEN json_type({saved},'$.{key}')='text' THEN substr(json_extract({saved},'$.{key}'),1,512) END END"
    )).join(",")
}
fn short(value: String, max: usize) -> String {
    value.chars().take(max).collect()
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum WorkKind {
    Attempt,
    Message,
    Run,
    Shell,
    Turn,
}
impl WorkKind {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "attempt" => Ok(Self::Attempt),
            "message" => Ok(Self::Message),
            "run" => Ok(Self::Run),
            "shell" => Ok(Self::Shell),
            "turn" => Ok(Self::Turn),
            _ => Err(ApiError::new(
                ErrorCode::InvalidState,
                "Unknown recorded work kind",
            )),
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Attempt => "attempt",
            Self::Message => "message",
            Self::Run => "run",
            Self::Shell => "shell",
            Self::Turn => "turn",
        }
    }
    fn states(self) -> &'static [&'static str] {
        match self {
            Self::Attempt => &[
                "preparing",
                "inflight",
                "completed",
                "failed",
                "incomplete",
                "cancelled",
            ],
            Self::Message => &["accepted", "held", "applied", "cancelled"],
            Self::Run => &["live", "stopping", "completed", "stopped", "failed"],
            Self::Shell => &[
                "starting", "running", "stopping", "exited", "failed", "stopped",
            ],
            Self::Turn => &[
                "preparing",
                "running",
                "waiting",
                "recovery_wait",
                "completed",
                "stopped",
                "failed",
            ],
        }
    }
    fn terminal_states(self) -> &'static [&'static str] {
        match self {
            Self::Run | Self::Turn => &["completed", "stopped", "failed"],
            Self::Shell => &["exited", "failed", "stopped"],
            Self::Message => &["applied", "cancelled"],
            Self::Attempt => &["completed", "failed", "incomplete", "cancelled"],
        }
    }
}
struct PagePosition {
    activity: Vec<u8>,
    kind: WorkKind,
    id: String,
    watermark: Vec<u8>,
}

fn time_key(time: DateTime<FixedOffset>) -> Vec<u8> {
    let mut key = Vec::with_capacity(12);
    key.extend_from_slice(&((time.timestamp() as u64) ^ (1 << 63)).to_be_bytes());
    key.extend_from_slice(&time.timestamp_subsec_nanos().to_be_bytes());
    key
}

fn links(kind: WorkKind, item: &WorkItem) -> Result<Vec<Command>> {
    let mut links = match kind {
        WorkKind::Run => vec![Command::RunGet(RunTarget {
            run_id: item.id.clone(),
        })],
        WorkKind::Turn | WorkKind::Attempt => vec![Command::TurnGet(TurnTarget {
            turn_id: item.turn_id.clone().ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "Recorded work has no Turn membership",
                )
            })?,
        })],
        WorkKind::Shell => vec![
            Command::ShellGet(ExecutionTarget {
                execution_id: item.id.clone(),
            }),
            Command::ShellRead(ShellReadArgs {
                expected_owner: None,
                tail: false,
                segments: false,
                execution_id: item.id.clone(),
                cursor: None,
                encoding: None,
                limit_bytes: 16384,
            }),
        ],
        WorkKind::Message => vec![Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: item.id.clone(),
        })],
    };
    if let Some(id) = &item.message_id {
        links.push(Command::MessageGet(MessageTarget {
            source_thread_id: None,
            message_id: id.clone(),
        }));
    }
    if let Some(id) = &item.run_id {
        links.push(Command::RunGet(RunTarget { run_id: id.clone() }));
    }
    if let Some(id) = &item.turn_id {
        links.push(Command::TurnGet(TurnTarget {
            turn_id: id.clone(),
        }));
    }
    if let Some(id) = &item.execution_id {
        links.push(Command::ShellGet(ExecutionTarget {
            execution_id: id.clone(),
        }));
        links.push(Command::ShellRead(ShellReadArgs {
            expected_owner: None,
            tail: false,
            segments: false,
            execution_id: id.clone(),
            cursor: None,
            encoding: None,
            limit_bytes: 16384,
        }));
    }
    if let Some(id) = &item.end_message_node_id {
        links.push(Command::HistoryRead(HistoryReadArgs {
            excerpt_chars: None,
            node_ids: None,
            display: None,
            end_message_only: false,
            parts: false,
            node_id: id.clone(),
            cursor: None,
            limit_bytes: 16384,
            encoding: "UTF-8".into(),
        }));
    }
    if let Some(id) = &item.operation_id {
        links.push(Command::OperationGet(OperationTarget {
            operation_id: id.clone(),
        }));
    }
    let mut unique = Vec::new();
    for link in links {
        if !unique.contains(&link) {
            unique.push(link);
        }
    }
    Ok(unique)
}

struct Scope {
    since: Option<DateTime<FixedOffset>>,
    ended_after: Option<DateTime<FixedOffset>>,
    states: Vec<String>,
    filter: String,
}
fn check_scope(db: &Connection, args: &StatusArgs) -> Result<Scope> {
    Command::Status(args.clone()).validate()?;
    if let Some(id) = &args.thread_id {
        let found: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1)",
                [id],
                |r| r.get(0),
            )
            .map_err(sql)?;
        if !found {
            return Err(ApiError::new(
                ErrorCode::ThreadNotFound,
                "Status Thread does not exist",
            ));
        }
    }
    if let Some(id) = &args.run_id {
        let thread: Option<String> = db
            .query_row("SELECT thread_id FROM run WHERE id=?1", [id], |r| r.get(0))
            .optional()
            .map_err(sql)?;
        let Some(thread) = thread else {
            return Err(ApiError::new(
                ErrorCode::TargetUnavailable,
                "Status Run does not exist",
            ));
        };
        if args.thread_id.as_ref().is_some_and(|id| id != &thread) {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "The selected Run does not belong to the selected Thread",
            ));
        }
    }
    let since = args.since.as_deref().map(stamp).transpose()?;
    let ended_after = args.ended_after.as_deref().map(stamp).transpose()?;
    let mut states = args.state.clone();
    states.sort();
    states.dedup();
    let filter = serde_json::to_string(&(
        args.thread_id.clone(),
        args.run_id.clone(),
        since.map(|t| t.with_timezone(&chrono::Utc).to_rfc3339()),
        states.clone(),
        args.all,
        ended_after.map(|t| t.with_timezone(&chrono::Utc).to_rfc3339()),
    ))
    .expect("status filters");
    // Bind conditions without embedding up to 32 JSON-escaped state strings
    // in the opaque token. Valid filters must also produce bounded cursors.
    let filter = Sha256::digest(filter.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Scope {
        since,
        ended_after,
        states,
        filter,
    })
}
const RESPONSE_CANDIDATE_LIMIT: usize = 256;
const RESPONSE_NODE_LIMIT: usize = 64;
fn response_nodes(db: &Connection, attempt_id: &str) -> Result<(Vec<ResponseNodeRef>, bool)> {
    // Limit the PK range before node lookup/filtering. A candidate may be a
    // tool/reasoning/null node; candidates after the fixed window are unknown.
    let mut statement = db.prepare(
        "SELECT oi.ordinal,oi.item_id,oi.item_type,oi.phase,oi.node_id,n.kind FROM (SELECT ordinal,item_id,item_type,phase,node_id FROM output_item WHERE attempt_id=?1 ORDER BY ordinal LIMIT ?2) oi LEFT JOIN node n ON n.id=oi.node_id ORDER BY oi.ordinal",
    ).map_err(sql)?;
    let mut rows = statement
        .query(params![attempt_id, (RESPONSE_CANDIDATE_LIMIT + 1) as i64])
        .map_err(sql)?;
    let mut nodes = Vec::new();
    let mut candidates = 0;
    let mut truncated = false;
    while let Some(row) = rows.next().map_err(sql)? {
        candidates += 1;
        if candidates > RESPONSE_CANDIDATE_LIMIT {
            truncated = true;
            break;
        }
        let node_id: Option<String> = row.get(4).map_err(sql)?;
        let node_kind: Option<String> = row.get(5).map_err(sql)?;
        if node_kind.as_deref() != Some("assistant_response") {
            continue;
        }
        if nodes.len() == RESPONSE_NODE_LIMIT {
            truncated = true;
            break;
        }
        let Some(node_id) = node_id else { continue };
        nodes.push(ResponseNodeRef {
            ordinal: row.get::<_, i64>(0).map_err(sql)? as u64,
            item_id: row.get(1).map_err(sql)?,
            kind: row.get(2).map_err(sql)?,
            phase: row.get(3).map_err(sql)?,
            node_id,
        });
    }
    Ok((nodes, truncated))
}

fn decode_cursor(args: &StatusArgs, instance: &str, filter: &str) -> Result<Option<PagePosition>> {
    let cursor = if let Some(token) = &args.cursor {
        if token.len() > 8192 {
            return Err(cursor_error());
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| cursor_error())?;
        let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| cursor_error())?;
        if !matches!(cursor.version, 3 | 4)
            || cursor.instance != instance
            || cursor.scope != "durable_only"
            || cursor.filter != filter
        {
            return Err(cursor_error());
        }
        if cursor.last.1.is_empty() {
            return Err(cursor_error());
        }
        let watermark = URL_SAFE_NO_PAD
            .decode(cursor.watermark)
            .map_err(|_| cursor_error())?;
        if watermark.len() != 12 {
            return Err(cursor_error());
        }
        let activity = if cursor.version == 4 {
            let key = URL_SAFE_NO_PAD
                .decode(cursor.last_activity)
                .map_err(|_| cursor_error())?;
            if key.len() != 12 || !bounded_thread_scope(args) {
                return Err(cursor_error());
            }
            key
        } else {
            time_key(stamp(&cursor.last_activity).map_err(|_| cursor_error())?)
        };
        Some(PagePosition {
            activity,
            kind: WorkKind::parse(&cursor.last.0).map_err(|_| cursor_error())?,
            id: cursor.last.1,
            watermark,
        })
    } else {
        None
    };
    Ok(cursor)
}
fn work_item(row: &rusqlite::Row<'_>, kind: WorkKind, state: String) -> Result<WorkItem> {
    let id: String = row.get(1).map_err(sql)?;
    let created_at: Option<String> = row.get(7).map_err(sql)?;
    let started_at: Option<String> = row.get(8).map_err(sql)?;
    let ended_at: Option<String> = row.get(9).map_err(sql)?;
    let updated_at: Option<String> = row.get(10).map_err(sql)?;
    let activity = [&created_at, &started_at, &ended_at, &updated_at]
        .into_iter()
        .filter_map(|v| v.as_deref())
        .map(|v| stamp(v).map(|t| (t, v)))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .max_by_key(|(t, _)| *t)
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidState, "Work has no recorded timestamp"))?;
    let (description, command_excerpt) = if kind == WorkKind::Shell {
        let description: Option<String> = row.get("shell_description").map_err(sql)?;
        let command: Option<String> = row.get("shell_command").map_err(sql)?;
        (
            crate::readback::shell_display_description(description.as_deref()),
            crate::readback::shell_display_command(command.as_deref()).0,
        )
    } else {
        (None, None)
    };
    let mut item = WorkItem {
        authentication_required: row.get("authentication_required").map_err(sql)?,
        kind: kind.as_str().into(),
        id: id.clone(),
        state,
        thread_id: row.get(3).map_err(sql)?,
        run_id: row.get(4).map_err(sql)?,
        turn_id: row.get(5).map_err(sql)?,
        owner_run_id: row.get(6).map_err(sql)?,
        created_at: created_at.clone(),
        started_at: started_at.clone(),
        ended_at: ended_at.clone(),
        updated_at: updated_at.clone(),
        activity_at: activity.1.into(),
        operation_id: row.get(11).map_err(sql)?,
        end_message_node_id: row.get(12).map_err(sql)?,
        expect_reply: false,
        reply: None,
        reply_to: None,
        attempt_connection: row
            .get::<_, Option<String>>(13)
            .map_err(sql)?
            .map(|s| short(s, 128)),
        attempt_model: row
            .get::<_, Option<String>>(14)
            .map_err(sql)?
            .map(|s| short(s, 256)),
        reported_selection: row
            .get::<_, Option<String>>("reported_selection")
            .map_err(sql)?
            .and_then(|value| serde_json::from_str(&value).ok()),
        instruction_warning_count: None,
        compaction_outcome: None,
        reason: row
            .get::<_, Option<String>>(15)
            .map_err(sql)?
            .map(|s| short(s, 512)),
        message: row.get(16).map_err(sql)?,
        hint: row.get(17).map_err(sql)?,
        thread_title: short(row.get("title").map_err(sql)?, 80),
        parent_thread_id: row.get("parent_thread_id").map_err(sql)?,
        current_connection: short(row.get("profile_id").map_err(sql)?, 128),
        current_model: short(row.get("model_id").map_err(sql)?, 256),
        execution_id: (kind == WorkKind::Shell).then_some(id.clone()),
        message_id: (kind == WorkKind::Message).then_some(id.clone()),
        attempt_id: (kind == WorkKind::Attempt).then_some(id.clone()),
        response_nodes: Vec::new(),
        response_nodes_truncated: false,
        description,
        command_excerpt,
        elapsed_ms: None,
        last_output_at: None,
        stdin_open: None,
        stdin_last_write_at: None,
        revisit: None,
        stop_settlement_failure: None,
        targets: Vec::new(),
        additional_properties: Default::default(),
    };

    if kind == WorkKind::Message {
        let metadata: Option<String> = row.get("message_metadata").map_err(sql)?;
        if let Some(metadata) = metadata {
            let metadata: Value = serde_json::from_str(&metadata).map_err(|_| {
                ApiError::new(ErrorCode::InvalidState, "invalid message reply metadata")
            })?;
            item.expect_reply = metadata["expect_reply"] == true || metadata["expect_reply"] == 1;
            item.reply = metadata
                .get("reply")
                .filter(|value| !value.is_null())
                .and_then(crate::protocol::StatusReply::from_value)
                .map(Some);
            item.reply_to = metadata["reply_to"].as_str().map(str::to_owned);
        }
    }
    item.targets = links(kind, &item)?
        .into_iter()
        .filter_map(|command| {
            let value = serde_json::to_value(command).ok()?;
            Some(crate::protocol::StatusTarget {
                command: value.get("command")?.as_str()?.to_owned(),
                args: value.get("args")?.clone(),
                additional_properties: Default::default(),
            })
        })
        .collect();
    Ok(item)
}
fn encode_cursor(cursor: &Cursor) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(cursor).expect("status cursor"))
}

mod keys;

/// Each source and saved state is one stream seeking its own index in page
/// order; the page merges only these bounded prefixes.
struct Candidates {
    pages: Vec<String>,
    watermarks: Vec<String>,
    invalid: Vec<String>,
}

fn candidates(args: &StatusArgs, scope: &Scope, cursor: Option<&PagePosition>) -> Candidates {
    let bounded = bounded_thread_next(args, cursor);
    let kinds = [
        WorkKind::Attempt,
        WorkKind::Message,
        WorkKind::Run,
        WorkKind::Shell,
        WorkKind::Turn,
    ];
    let sources = [
        (
            "a",
            "a.id",
            "model_attempt a JOIN turn t ON t.id=a.turn_id",
            "a.thread_id",
            "t.run_id",
        ),
        (
            "m",
            "m.message_node_id",
            "receipt m",
            "m.target_thread_id",
            "m.run_id",
        ),
        ("r", "r.id", "run r", "r.thread_id", "r.id"),
        (
            "s",
            "s.id",
            "shell_execution s JOIN run r ON r.id=s.owner_run_id",
            "s.owner_thread_id",
            "s.owner_run_id",
        ),
        ("t", "t.id", "turn t", "t.thread_id", "t.run_id"),
    ];
    let pending_only = scope.states.is_empty() && !args.all && scope.ended_after.is_none();
    let mut pages = Vec::new();
    let mut watermarks = Vec::new();
    let mut invalid = Vec::new();
    for (kind, (alias, id, from, thread, run)) in kinds.into_iter().zip(sources) {
        if scope.ended_after.is_some() && kind != WorkKind::Run {
            continue;
        }
        // Saved-time keys are VIRTUAL columns (src/status/keys.rs), indexed per state.
        let source = format!("{alias}.status_source_key");
        let activity = format!("{alias}.status_activity_key");
        let mut predicate = match kind {
            WorkKind::Attempt => " AND a.turn_id IS NOT NULL".to_owned(),
            WorkKind::Shell => " AND s.owner_run_id IS NOT NULL".to_owned(),
            _ => String::new(),
        };
        if scope.ended_after.is_some() {
            predicate.push_str(" AND r.ended_at IS NOT NULL AND r.status_secondary_key>:ended_after AND EXISTS (SELECT 1 FROM thread WHERE id=r.thread_id AND deleted_at IS NULL)");
        }
        if args.thread_id.is_some() {
            predicate.push_str(&format!(" AND {thread}=:thread"));
        }
        if args.run_id.is_some() {
            predicate.push_str(&format!(" AND {run}=:run"));
        }
        let kind_name = kind.as_str();
        let indexed = |order: &str| {
            let (table, related) = from.split_once(" JOIN ").unwrap_or((from, ""));
            let mut order = order;
            let partition = if args.run_id.is_some() {
                match kind {
                    WorkKind::Attempt => {
                        return "turn t INDEXED BY turns_by_run CROSS JOIN model_attempt a INDEXED BY attempts_by_turn ON a.turn_id=t.id".into();
                    }
                    WorkKind::Run => return table.to_owned(),
                    _ => {
                        // The source maximum may sort rows, but only inside this Run.
                        order = "activity";
                        "run_"
                    }
                }
            } else if args.thread_id.is_some() {
                "thread_"
            } else {
                ""
            };
            let mut result = format!("{table} INDEXED BY status_{kind_name}_{partition}{order}");
            if !related.is_empty() {
                result.push_str(" CROSS JOIN ");
                result.push_str(related);
            }
            result
        };
        for state in kind.states().iter().copied().filter(|state| {
            if !scope.states.is_empty() {
                scope.states.iter().any(|requested| requested == state)
            } else {
                !pending_only || !kind.terminal_states().contains(state)
            }
        }) {
            let filter = format!("{alias}.state='{state}'{predicate}");
            let activity_from = indexed("activity");
            let invalid_key = keys::INVALID;
            invalid.push(format!(
                "SELECT 1 FROM {activity_from} WHERE {filter} AND {activity}={invalid_key}"
            ));
            let lower = if scope.ended_after.is_some() {
                format!(" AND {activity}>:ended_after")
            } else {
                String::new()
            };
            let ceiling = if cursor.is_some() && !bounded {
                format!(" AND {source}<=:watermark")
            } else {
                String::new()
            };
            // Thread continuation bounds each ordered prefix before testing the watermark.
            let source_column = if bounded {
                format!(",{source} source")
            } else {
                String::new()
            };
            let limit = if bounded { "" } else { " LIMIT :lim" };
            let mut push_page = |seek: &str| {
                pages.push(format!("SELECT * FROM (SELECT '{kind_name}' kind,{id} id,{alias}.rowid rid,{activity} activity{source_column} FROM {activity_from} WHERE {filter} AND {activity}>=:since{lower}{seek}{ceiling} ORDER BY {activity} DESC,{id}{limit})"));
            };
            match cursor.map(|c| kind.cmp(&c.kind)) {
                Some(std::cmp::Ordering::Less) => push_page(&format!(" AND {activity}<:after")),
                Some(std::cmp::Ordering::Greater) => push_page(&format!(" AND {activity}<=:after")),
                Some(std::cmp::Ordering::Equal) => {
                    // Keep the ID range in the index seek, not a residual OR over the tie.
                    push_page(&format!(" AND {activity}=:after AND {id}>:id"));
                    push_page(&format!(" AND {activity}<:after"));
                }
                None => push_page(""),
            }
            if cursor.is_none() {
                let source_from = indexed("source");
                watermarks.push(format!("SELECT * FROM (SELECT {source} source FROM {source_from} WHERE {filter} AND {activity}>=:since ORDER BY {source} DESC LIMIT 1)"));
            }
        }
    }
    Candidates {
        pages,
        watermarks,
        invalid,
    }
}

fn bounded_thread_next(args: &StatusArgs, cursor: Option<&PagePosition>) -> bool {
    cursor.is_some() && bounded_thread_scope(args)
}

fn bounded_thread_scope(args: &StatusArgs) -> bool {
    args.thread_id.is_some() && args.run_id.is_none() && args.ended_after.is_none()
}

struct ThreadKey {
    kind: WorkKind,
    id: String,
    rid: i64,
    activity: Vec<u8>,
    source: Vec<u8>,
}

impl ThreadKey {
    fn read(rows: &mut rusqlite::Rows<'_>) -> Result<Option<Self>> {
        rows.next()
            .map_err(sql)?
            .map(|row| {
                Ok(Self {
                    kind: WorkKind::parse(&row.get::<_, String>(0).map_err(sql)?)?,
                    id: row.get(1).map_err(sql)?,
                    rid: row.get(2).map_err(sql)?,
                    activity: row.get(3).map_err(sql)?,
                    source: row.get(4).map_err(sql)?,
                })
            })
            .transpose()
    }
}

struct ThreadPrefix {
    keys: Vec<ThreadKey>,
    next: Option<String>,
    #[cfg(test)]
    reads: usize,
    #[cfg(test)]
    active_streams: usize,
}

fn thread_prefix(
    db: &Connection,
    pages: &[String],
    args: &StatusArgs,
    scope: &Scope,
    cursor: &PagePosition,
    instance: &str,
) -> Result<ThreadPrefix> {
    let limit = args.limit as usize;
    let budget = 4 * (limit + 1);
    let mut statements = pages
        .iter()
        .map(|query| db.prepare(query).map_err(sql))
        .collect::<Result<Vec<_>>>()?;
    let since = scope.since.map(time_key).unwrap_or_default();
    let mut streams = statements
        .iter_mut()
        .map(|stmt| {
            for (name, value) in [
                (":thread", &args.thread_id as &dyn rusqlite::ToSql),
                (":since", &since),
                (":after", &cursor.activity),
                (":id", &cursor.id),
            ] {
                if let Some(index) = stmt.parameter_index(name).map_err(sql)? {
                    stmt.raw_bind_parameter(index, value).map_err(sql)?;
                }
            }
            Ok(stmt.raw_query())
        })
        .collect::<Result<Vec<_>>>()?;
    // Prime one key per ordered index stream. Refill only the winning stream,
    // so the single merge budget plus one lookahead per stream bounds reads.
    let mut heads = streams
        .iter_mut()
        .map(ThreadKey::read)
        .collect::<Result<Vec<_>>>()?;
    #[cfg(test)]
    let active_streams = heads.iter().flatten().count();
    #[cfg(test)]
    let mut reads = active_streams;
    let mut keys = Vec::new();
    let mut last = None;
    for _ in 0..budget {
        let Some((winner, _)) = heads
            .iter()
            .enumerate()
            .filter_map(|(i, head)| head.as_ref().map(|key| (i, key)))
            .min_by(|(_, a), (_, b)| {
                b.activity
                    .cmp(&a.activity)
                    .then(a.kind.cmp(&b.kind))
                    .then(a.id.cmp(&b.id))
            })
        else {
            break;
        };
        let key = heads[winner].take().expect("merge winner has a key");
        last = Some((key.kind, key.id.clone(), key.activity.clone()));
        if key.source <= cursor.watermark {
            keys.push(key);
        }
        heads[winner] = ThreadKey::read(&mut streams[winner])?;
        #[cfg(test)]
        if heads[winner].is_some() {
            reads += 1;
        }
        if keys.len() == limit {
            break;
        }
    }
    let next = if heads.iter().any(Option::is_some) {
        let (kind, id, activity) = last.expect("continuation consumed a key");
        Some(encode_cursor(&Cursor {
            version: 4,
            instance: instance.into(),
            scope: "durable_only".into(),
            filter: scope.filter.clone(),
            watermark: URL_SAFE_NO_PAD.encode(&cursor.watermark),
            last: (kind.as_str().into(), id),
            last_activity: URL_SAFE_NO_PAD.encode(activity),
        }))
    } else {
        None
    };
    #[cfg(test)]
    {
        drop(streams);
        // A blocking sort would read past the lookahead before the first row.
        assert!(
            statements
                .iter()
                .all(|stmt| stmt.get_status(rusqlite::StatementStatus::Sort) == 0)
        );
    }
    Ok(ThreadPrefix {
        keys,
        next,
        #[cfg(test)]
        reads,
        #[cfg(test)]
        active_streams,
    })
}

/// The caller supplies an already-open read transaction. No DB/filesystem/API
/// mutations, process liveness inspection, or other store observations occur.
pub fn snapshot(
    db: &Connection,
    args: &StatusArgs,
    instance: &str,
    operation_epoch: &str,
) -> Result<StatusSnapshot> {
    let scope = check_scope(db, args)?;
    crate::readback::register_shell_prefix(db)?;
    let cursor = decode_cursor(args, instance, &scope.filter)?;
    let Candidates {
        pages,
        watermarks,
        invalid,
    } = candidates(args, &scope, cursor.as_ref());
    let watermark = if watermarks.is_empty() {
        ":watermark".into()
    } else {
        format!(
            "(SELECT max(source) FROM ({}))",
            watermarks.join(" UNION ALL ")
        )
    };
    if !invalid.is_empty() {
        let bad = format!("SELECT EXISTS({})", invalid.join(" UNION ALL "));
        let mut statement = db.prepare(&bad).map_err(sql)?;
        for (name, value) in [
            (":thread", &args.thread_id as &dyn rusqlite::ToSql),
            (":run", &args.run_id),
            (":ended_after", &scope.ended_after.map(time_key)),
        ] {
            if let Some(index) = statement.parameter_index(name).map_err(sql)? {
                statement.raw_bind_parameter(index, value).map_err(sql)?;
            }
        }
        if statement
            .raw_query()
            .next()
            .map_err(sql)?
            .expect("EXISTS returns a row")
            .get::<_, bool>(0)
            .map_err(sql)?
        {
            return Err(ApiError::new(
                ErrorCode::InvalidState,
                "Recorded work timestamp is invalid",
            ));
        }
    }
    let prefix = if bounded_thread_next(args, cursor.as_ref()) {
        Some(thread_prefix(
            db,
            &pages,
            args,
            &scope,
            cursor.as_ref().unwrap(),
            instance,
        )?)
    } else {
        None
    };
    let page_order;
    let page_keys = if let Some(prefix) = &prefix {
        // Carry the merge order through the shared hydration joins by ordinal.
        page_order = "p.position";
        let values = (0..prefix.keys.len())
            .map(|i| format!("(:kind{i},:id{i},:rid{i},{i})"))
            .collect::<Vec<_>>();
        if values.is_empty() {
            "SELECT NULL,NULL,NULL,NULL WHERE 0".into()
        } else {
            format!("VALUES {}", values.join(","))
        }
    } else {
        page_order = "p.position DESC,p.kind,p.id";
        let pages = if pages.is_empty() {
            "SELECT NULL kind,NULL id,NULL rid,NULL activity WHERE 0".into()
        } else {
            pages.join(" UNION ALL ")
        };
        format!(
            "SELECT kind,id,rid,activity FROM ({pages}) ORDER BY activity DESC,kind,id LIMIT (SELECT lim FROM input)"
        )
    };
    let turn_recovery = turn_recovery_fields("t");
    let shell_description = crate::readback::SHELL_DESCRIPTION_SQL;
    let shell_command = crate::readback::shell_command_prefix_sql();
    // A scalar in the candidate compound's SELECT list is compiled for each
    // state arm. Keep the source cut outside that compound as well as out of
    // the activity seek, so SQLite prepares and evaluates it only once.
    let query = format!(
        r#"WITH input(thread,run,since,after,key_id,watermark,lim,ended_after) AS (
        VALUES (:thread,:run,:since,:after,:id,:watermark,:lim,:ended_after)
    ), source_cut AS MATERIALIZED (
        SELECT {watermark} watermark
    ), page_keys(kind,id,rid,position) AS MATERIALIZED (
        {page_keys}
    ),
    work(kind,id,state,thread_id,run_id,turn_id,owner_run_id,created_at,started_at,ended_at,updated_at,operation_id,answer_node_id,attempt_connection,attempt_model,reason,message,hint,shell_description,shell_command) AS (
      SELECT 'run',r.id,r.state,r.thread_id,r.id,(SELECT id FROM turn WHERE run_id=r.id ORDER BY created_at DESC,id DESC LIMIT 1),NULL,r.created_at,NULL,r.ended_at,NULL,NULL,(SELECT answer_node_id FROM turn WHERE run_id=r.id ORDER BY created_at DESC,id DESC LIMIT 1),NULL,NULL,r.stop_reason,NULL,NULL,NULL,NULL FROM run r WHERE r.rowid IN (SELECT rid FROM page_keys WHERE kind='run')
      UNION ALL SELECT 'turn',t.id,t.state,t.thread_id,t.run_id,t.id,NULL,t.created_at,NULL,t.ended_at,NULL,NULL,t.answer_node_id,NULL,NULL,CASE WHEN json_valid(t.recovery_reason_json) THEN COALESCE(json_extract(t.recovery_reason_json,'$.kind'),json_extract(t.recovery_reason_json,'$.code'),json_extract(t.recovery_reason_json,'$.reason')) END,{turn_recovery},NULL,NULL FROM turn t JOIN run r ON r.id=t.run_id WHERE t.rowid IN (SELECT rid FROM page_keys WHERE kind='turn')
      UNION ALL SELECT 'shell',s.id,s.state,r.thread_id,s.owner_run_id,s.turn_id,s.owner_run_id,NULL,s.started_at,s.ended_at,NULL,NULL,NULL,NULL,NULL,s.end_reason,NULL,NULL,{shell_description},{shell_command} FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE s.rowid IN (SELECT rid FROM page_keys WHERE kind='shell')
      UNION ALL SELECT 'message',m.message_node_id,m.state,m.target_thread_id,m.run_id,m.turn_id,NULL,m.created_at,NULL,NULL,NULLIF(m.updated_at,''),CASE WHEN EXISTS(SELECT 1 FROM operation_receipt o WHERE o.operation_id=m.client_operation_id) THEN m.client_operation_id END,NULL,NULL,NULL,m.hold_reason,NULL,NULL,NULL,NULL FROM receipt m LEFT JOIN run r ON r.id=m.run_id LEFT JOIN turn t ON t.id=m.turn_id WHERE m.rowid IN (SELECT rid FROM page_keys WHERE kind='message')
      UNION ALL SELECT 'attempt',a.id,a.state,t.thread_id,t.run_id,t.id,NULL,NULL,a.started_at,a.ended_at,NULL,NULL,t.answer_node_id,a.profile_id,a.model_id,CASE WHEN json_valid(a.error_json) THEN COALESCE(json_extract(a.error_json,'$.kind'),json_extract(a.error_json,'$.code')) END,NULL,NULL,NULL,NULL FROM model_attempt a JOIN turn t ON t.id=a.turn_id JOIN run r ON r.id=t.run_id WHERE a.rowid IN (SELECT rid FROM page_keys WHERE kind='attempt')
    ) SELECT w.*,t.title,t.parent_thread_id,t.profile_id,t.model_id,(SELECT json_object('expect_reply',json_extract(m.result_json,'$.expect_reply'),'reply',json_extract(m.result_json,'$.reply'),'reply_to',json_extract(m.result_json,'$.reply_to')) FROM receipt m WHERE w.kind='message' AND m.message_node_id=w.id) AS message_metadata,(SELECT watermark FROM source_cut) AS watermark,
      CASE WHEN w.kind='turn' AND w.state='recovery_wait' THEN EXISTS(
        SELECT 1 FROM turn u
        LEFT JOIN model_attempt a ON a.rowid=(SELECT rowid FROM model_attempt WHERE turn_id=u.id ORDER BY rowid DESC LIMIT 1)
        WHERE u.id=w.id AND (
          CASE WHEN json_valid(u.recovery_reason_json) THEN
            json_extract(u.recovery_reason_json,'$.code')='config_invalid'
            OR json_extract(u.recovery_reason_json,'$.details.failure_kind') IN ('config_invalid','config_missing','config_missing_credentials')
          END
          OR CASE WHEN a.generation=u.generation AND json_valid(a.error_json) THEN
            json_extract(a.error_json,'$.error.status') IN (401,403)
          END
        )) ELSE 0 END AS authentication_required,
      CASE WHEN w.kind='attempt' THEN (SELECT CASE WHEN json_valid(a.input_manifest_json) THEN
        CASE WHEN json_type(a.input_manifest_json,'$.reported_selection')='object'
         THEN json_extract(a.input_manifest_json,'$.reported_selection') END END
        FROM model_attempt a WHERE a.rowid=p.rid) END AS reported_selection
    FROM page_keys p JOIN work w ON w.kind=p.kind AND w.id=p.id JOIN thread t ON t.id=w.thread_id ORDER BY {page_order}"#
    );
    let mut statement = db.prepare(&query).map_err(sql)?;
    for (name, value) in rusqlite::named_params! {
        ":thread": args.thread_id, ":run": args.run_id,
        ":since": scope.since.map(time_key).unwrap_or_default(),
        ":ended_after": scope.ended_after.map(time_key),
        ":after": cursor.as_ref().map(|cursor| &cursor.activity),
        ":id": cursor.as_ref().map(|cursor| &cursor.id),
        ":watermark": cursor.as_ref().map(|cursor| &cursor.watermark),
        ":lim": i64::from(args.limit) + 1,
    } {
        statement
            .raw_bind_parameter(
                statement
                    .parameter_index(name)
                    .map_err(sql)?
                    .expect("hydration input"),
                value,
            )
            .map_err(sql)?;
    }
    if let Some(prefix) = &prefix {
        for (i, key) in prefix.keys.iter().enumerate() {
            for (name, value) in [
                (
                    format!(":kind{i}"),
                    &key.kind.as_str() as &dyn rusqlite::ToSql,
                ),
                (format!(":id{i}"), &key.id),
                (format!(":rid{i}"), &key.rid),
            ] {
                let index = statement
                    .parameter_index(&name)
                    .map_err(sql)?
                    .expect("hydration key input");
                statement.raw_bind_parameter(index, value).map_err(sql)?;
            }
        }
    }
    let mut rows = statement.raw_query();
    let mut selected = Vec::new();
    let mut watermark: Option<Vec<u8>> = None;
    while let Some(row) = rows.next().map_err(sql)? {
        let kind = WorkKind::parse(&row.get::<_, String>(0).map_err(sql)?)?;
        let mut item = work_item(row, kind, row.get(2).map_err(sql)?)?;
        if kind == WorkKind::Run {
            item.revisit = crate::control::revisit::summary_for_run(db, &item.id).map_err(sql)?;
        }
        watermark = row.get("watermark").map_err(sql)?;
        selected.push(item);
    }
    let page_len = args.limit as usize;
    let next_cursor = if let Some(prefix) = prefix {
        prefix.next
    } else if selected.len() > page_len {
        selected.truncate(page_len);
        let last = selected.last().expect("nonzero page");
        Some(encode_cursor(&Cursor {
            version: 3,
            instance: instance.into(),
            scope: "durable_only".into(),
            filter: scope.filter.clone(),
            watermark: URL_SAFE_NO_PAD.encode(watermark.expect("nonempty page source timestamp")),
            last: (last.kind.clone(), last.id.clone()),
            last_activity: last.activity_at.clone(),
        }))
    } else {
        None
    };
    for projected in &mut selected {
        if projected.kind == "run" {
            let (count, failure): (i64, Option<String>) = db
                .query_row(
                    "SELECT CASE WHEN json_valid(instruction_warnings_json)
                    THEN json_array_length(instruction_warnings_json) ELSE 0 END,
                    stop_settlement_failure FROM run WHERE id=?1",
                    [&projected.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(sql)?;
            projected.instruction_warning_count = Some(count as u64);
            projected.stop_settlement_failure =
                crate::readback::decode_stop_settlement_failure(failure.as_deref())?;
        } else if projected.kind == "attempt" {
            let query = format!(
                "SELECT {} FROM model_attempt r WHERE r.id=?1",
                crate::compaction::discard::status_sql("r")
            );
            let text: Option<String> = db
                .query_row(&query, [&projected.id], |r| r.get(0))
                .map_err(sql)?;
            (projected.response_nodes, projected.response_nodes_truncated) =
                response_nodes(db, &projected.id)?;
            projected.compaction_outcome =
                text.as_deref().and_then(crate::compaction::discard::decode);
        }
    }
    let mut digest = Sha256::new();
    digest.update(scope.filter.as_bytes());
    digest.update(args.limit.to_le_bytes());
    for item in &selected {
        let body = serde_json::to_vec(&serde_json::json!({
            "kind": item.kind, "id": item.id, "state": item.state,
            "thread_id": item.thread_id, "parent_thread_id": item.parent_thread_id,
            "run_id": item.run_id, "owner_run_id": item.owner_run_id, "turn_id": item.turn_id,
            "execution_id": item.execution_id, "message_id": item.message_id,
            "attempt_id": item.attempt_id, "operation_id": item.operation_id,
            "end_message_node_id": item.end_message_node_id, "reply_to": item.reply_to,
            "expect_reply": item.expect_reply,
            "created_at": item.created_at, "started_at": item.started_at,
            "ended_at": item.ended_at, "updated_at": item.updated_at,
            "response_nodes": item.response_nodes, "response_nodes_truncated": item.response_nodes_truncated,
        })).expect("durable work facts");
        digest.update((body.len() as u64).to_le_bytes());
        digest.update(&body);
    }
    let fingerprint = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let filters = StatusFilters {
        thread_id: args.thread_id.clone(),
        run_id: args.run_id.clone(),
        since: scope
            .since
            .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339()),
        ended_after: scope
            .ended_after
            .map(|time| time.with_timezone(&chrono::Utc).to_rfc3339()),
        state: scope.states.clone(),
        all: args.all,
        additional_properties: Default::default(),
    };
    // Enrich only the bounded result page. Dynamic observations never enter
    // the durable fingerprint or cursor sort keys.
    let observed = chrono::Utc::now();
    for selected in &mut selected {
        if selected.kind == "shell" {
            let timing = crate::shell::timing::read(db, &selected.id, observed).map_err(sql)?;
            (selected.stdin_open, selected.stdin_last_write_at) =
                crate::stdin_facts::read(db, &selected.id).map_err(sql)?;
            selected.elapsed_ms = timing.elapsed_ms;
            selected.last_output_at = timing.last_output_at;
        }
    }
    Ok(StatusSnapshot {
        owner_version: crate::ipc::current_owner_version()
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned()),
        protocol_version: PROTOCOL_VERSION,
        ipc_admission: None,
        data_dir: None,
        config_path: None,
        launch_inputs: None,
        docs_source_move: None,
        extra_instructions_move: None,
        activity_counts: if args.thread_id.is_none() && args.run_id.is_none() {
            Some(ActivityCounts::read(db)?)
        } else {
            None
        },
        receipt_budget: serde_json::from_value(crate::control::receipt::summary(db, instance)?)
            .map_err(|_| ApiError::new(ErrorCode::InvalidState, "invalid receipt summary"))?,
        page: RecordPage::new(args.limit, filters, selected, next_cursor),
        instance_id: instance.into(),
        operation_epoch: operation_epoch.into(),
        observed_at: observed.to_rfc3339(),
        scope: "durable_only".into(),
        consistency: "single_sqlite_read_transaction".into(),
        fingerprint,
        additional_properties: Default::default(),
    })
}

#[cfg(test)]
mod response_node_tests {
    use super::*;

    fn seed_candidates(db: &Connection, count: u32, prefix: &str, time: &str, terminal: bool) {
        let (run, turn, attempt, shell, message) = if terminal {
            ("completed", "completed", "completed", "exited", "applied")
        } else {
            ("live", "running", "inflight", "running", "held")
        };
        db.execute_batch(&format!(
            r#"CREATE TEMP TABLE candidate_seed(id TEXT, at TEXT);
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{count})
            INSERT INTO candidate_seed SELECT printf('{prefix}-%05d',i),'{time}' FROM n;
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT id,'/','','p','m',at FROM candidate_seed;
            INSERT INTO run(id,thread_id,state,created_at,ended_at)
                SELECT id,id,'{run}',at,CASE WHEN '{run}'='completed' THEN at END FROM candidate_seed;
            INSERT INTO turn(id,thread_id,run_id,state,created_at)
                SELECT id,id,id,'{turn}',at FROM candidate_seed;
            INSERT INTO model_attempt(id,thread_id,turn_id,kind,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)
                SELECT id,id,id,'conversation',0,0,'p','m',0,'{attempt}','{{}}',at FROM candidate_seed;
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,owner_thread_id)
                SELECT id,id,id,id,'{shell}','/','{{}}','utf-8','utf-8','closed',at,id FROM candidate_seed;
            INSERT INTO node(id,kind,created_at)
                SELECT id,'message',at FROM candidate_seed;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)
                SELECT id,id,'null',id,id,'{message}',at FROM candidate_seed;
            DROP TABLE candidate_seed;"#
        ))
        .unwrap();
    }

    fn candidate_cases() -> [(&'static str, StatusArgs); 3] {
        [
            ("default", StatusArgs::default()),
            (
                "terminal",
                StatusArgs {
                    state: vec!["completed".into(), "exited".into(), "applied".into()],
                    ..Default::default()
                },
            ),
            (
                "ended-after",
                StatusArgs {
                    ended_after: Some("2026-11-24T00:00:00Z".into()),
                    ..Default::default()
                },
            ),
        ]
    }

    #[test]
    fn older_history_preserves_public_status_page_keys_and_cursor() {
        let recent = ["recent-00001", "recent-00002"];
        for (name, mut args) in candidate_cases() {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            let terminal = name != "default";
            seed_candidates(&db, 2, "recent", "2026-11-25T00:00:00Z", terminal);
            let expected = if name == "ended-after" {
                vec![("run", recent[0])]
            } else {
                ["attempt", "message", "run", "shell", "turn"]
                    .into_iter()
                    .flat_map(|kind| recent.map(|id| (kind, id)))
                    .take(9)
                    .collect::<Vec<_>>()
            };
            args.limit = u32::try_from(expected.len()).unwrap();
            let public_page = || {
                let page = snapshot(&db, &args, "fixture", "fixture.0").unwrap().page;
                let keys = page
                    .items
                    .into_iter()
                    .map(|item| (item.kind, item.id))
                    .collect::<Vec<_>>();
                (keys, page.next_cursor)
            };
            let short = public_page();
            let keys = short
                .0
                .iter()
                .map(|(kind, id)| (kind.as_str(), id.as_str()))
                .collect::<Vec<_>>();
            assert_eq!(keys, expected, "{name}");
            assert!(short.1.is_some(), "{name}");
            seed_candidates(&db, 3, "old", "2026-11-23T00:00:00Z", terminal);
            assert_eq!(public_page(), short, "{name}");
        }
    }

    #[test]
    fn candidate_work_does_not_grow_with_older_history() {
        const RECENT: &str = "2026-11-25T00:00:00Z";
        const OLD: &str = "2026-11-23T00:00:00Z";
        for (name, args) in candidate_cases() {
            let db = Connection::open_in_memory().unwrap();
            crate::storage::bootstrap_current(&db).unwrap();
            // Do not combine independent residual predicates here (#662).
            let terminal = name != "default";
            seed_candidates(&db, 32, "recent", RECENT, terminal);
            let scope = check_scope(&db, &args).unwrap();
            let streams = candidates(&args, &scope, None);
            let cutoff = scope.ended_after.map(time_key);
            let measure = |sql: &str| {
                let mut stmt = db.prepare(sql).unwrap();
                if let Some(i) = stmt.parameter_index(":since").unwrap() {
                    stmt.raw_bind_parameter(i, Vec::<u8>::new()).unwrap();
                }
                if let Some(i) = stmt.parameter_index(":ended_after").unwrap() {
                    stmt.raw_bind_parameter(i, cutoff.as_deref()).unwrap();
                }
                if let Some(i) = stmt.parameter_index(":lim").unwrap() {
                    stmt.raw_bind_parameter(i, 9).unwrap();
                }
                let mut rows = stmt.raw_query();
                let mut keys = Vec::new();
                while let Some(row) = rows.next().unwrap() {
                    keys.push((
                        row.get::<_, String>(0).unwrap(),
                        row.get::<_, String>(1).unwrap(),
                        row.get::<_, Vec<u8>>(2).unwrap(),
                    ));
                }
                drop(rows);
                (keys, stmt.get_status(rusqlite::StatementStatus::VmStep))
            };
            let queries = streams
                .pages
                .iter()
                .map(|sql| format!("SELECT kind,id,activity FROM ({sql})"))
                .chain(
                    streams
                        .watermarks
                        .iter()
                        .map(|sql| format!("SELECT 'watermark','',source FROM ({sql})")),
                )
                .collect::<Vec<_>>();
            let short = queries.iter().map(|sql| measure(sql)).collect::<Vec<_>>();
            seed_candidates(&db, 2_048, "old", OLD, terminal);
            for (sql, (short_keys, short_steps)) in queries.iter().zip(short) {
                let (long_keys, long_steps) = measure(sql);
                assert_eq!(long_keys, short_keys, "{name}: {sql}");
                if long_steps > short_steps * 2 {
                    let plan = db
                        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                        .unwrap()
                        .raw_query()
                        .mapped(|row| row.get::<_, String>(3))
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .unwrap();
                    panic!(
                        "{name}: candidate work grew with history ({short_steps} -> {long_steps}): {plan:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn thread_status_candidate_work_is_independent_of_other_threads() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        seed_candidates(&db, 1, "selected", "2026-11-10T00:00:00Z", true);
        let args = StatusArgs {
            thread_id: Some("selected-00001".into()),
            all: true,
            limit: 3,
            ..Default::default()
        };
        let scope = check_scope(&db, &args).unwrap();
        let streams = candidates(&args, &scope, None);
        let measure = || {
            let mut work = 0;
            for query in streams
                .pages
                .iter()
                .chain(&streams.watermarks)
                .chain(&streams.invalid)
            {
                let mut statement = db.prepare(query).unwrap();
                for (name, value) in [
                    (":thread", &args.thread_id as &dyn rusqlite::ToSql),
                    (":since", &Vec::<u8>::new()),
                    (":lim", &(i64::from(args.limit) + 1)),
                ] {
                    if let Some(index) = statement.parameter_index(name).unwrap() {
                        statement.raw_bind_parameter(index, value).unwrap();
                    }
                }
                let mut rows = statement.raw_query();
                while rows.next().unwrap().is_some() {}
                drop(rows);
                work += statement.get_status(rusqlite::StatementStatus::VmStep);
            }
            work
        };
        let page = || snapshot(&db, &args, "fixture", "fixture.0").unwrap().page;
        let short = page();
        let short_work = measure();
        assert_eq!(
            short
                .items
                .iter()
                .map(|item| item.kind.as_str())
                .collect::<Vec<_>>(),
            ["attempt", "message", "run"],
        );
        assert!(short.items.iter().all(|item| item.id == "selected-00001"));
        assert!(short.next_cursor.is_some());
        seed_candidates(&db, 1_024, "older", "2026-10-25T00:00:00Z", true);
        seed_candidates(&db, 1_024, "newer", "2026-11-25T00:00:00Z", true);
        assert_eq!(page(), short);
        let long_work = measure();
        eprintln!("Thread candidate VM steps (short -> long): {short_work} -> {long_work}");
    }

    #[test]
    fn thread_next_bounds_rejected_keys_and_resumes_across_a_tie() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        seed_candidates(&db, 1, "selected", "2026-11-01T00:00:00Z", true);
        let insert = |id: &str, created: &str, ended: &str| {
            db.execute("INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES(?1,'selected-00001','completed',?2,?3)", params![id, created, ended]).unwrap();
        };
        let old = "2026-11-02T00:00:00Z";
        let tied = "2026-11-20T00:00:00Z";
        insert("first", old, "2026-11-25T00:00:00Z");
        insert("a-tie", old, tied);
        insert("z-tie", old, tied);
        let args = StatusArgs {
            thread_id: Some("selected-00001".into()),
            state: vec!["completed".into()],
            limit: 1,
            ..Default::default()
        };
        let page = |args: &StatusArgs| snapshot(&db, args, "fixture", "fixture.0").unwrap().page;
        let first = page(&args);
        assert_eq!(first.items[0].id, "first");
        let first_next = StatusArgs {
            limit: 2,
            cursor: first.next_cursor,
            ..args
        };
        let cut = |args: &StatusArgs| {
            let scope = check_scope(&db, args).unwrap();
            let position = decode_cursor(args, "fixture", &scope.filter)
                .unwrap()
                .unwrap();
            let pages = candidates(args, &scope, Some(&position)).pages;
            thread_prefix(&db, &pages, args, &scope, &position, "fixture").unwrap()
        };
        let add_rejected = |start, end| {
            for i in start..end {
                insert(&format!("m-{i:03}"), "2026-11-19T00:00:00Z", tied);
            }
        };
        add_rejected(0, 24);
        let short = cut(&first_next);
        add_rejected(24, 144);
        let long = cut(&first_next);
        assert_eq!(short.reads, long.reads);
        assert_eq!(short.reads, 12 + short.active_streams);
        assert_eq!(long.reads, 12 + long.active_streams);
        let mut args = first_next;
        let mut observed = Vec::new();
        let mut saw_empty = false;
        for _ in 0..20 {
            let result = page(&args);
            saw_empty |= result.items.is_empty() && result.next_cursor.is_some();
            observed.extend(result.items.into_iter().map(|item| (item.kind, item.id)));
            if result.next_cursor.is_none() {
                assert!(saw_empty);
                assert_eq!(
                    observed,
                    [
                        ("run".into(), "a-tie".into()),
                        ("run".into(), "z-tie".into()),
                        ("attempt".into(), "selected-00001".into()),
                        ("run".into(), "selected-00001".into()),
                        ("turn".into(), "selected-00001".into()),
                    ]
                );
                return;
            }
            assert_ne!(result.next_cursor, args.cursor);
            args.cursor = result.next_cursor;
        }
        panic!("bounded continuation did not reach the end");
    }

    #[test]
    fn public_status_cursor_continues_across_activity_ties() {
        const TIE: &str = "2026-11-25T00:00:00Z";
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        seed_candidates(&db, 1, "middle", TIE, false);
        seed_candidates(&db, 2, "tail", TIE, false);
        seed_candidates(&db, 1, "older", "2026-10-25T00:00:00Z", false);
        let args = StatusArgs {
            state: vec!["live".into()],
            ..Default::default()
        };
        let first = snapshot(
            &db,
            &StatusArgs {
                limit: 1,
                ..args.clone()
            },
            "fixture",
            "fixture.0",
        )
        .unwrap()
        .page;
        assert_eq!(first.items[0].id, "middle-00001");
        let args = StatusArgs {
            cursor: first.next_cursor,
            limit: 2,
            ..args
        };
        let page = |args: &StatusArgs| snapshot(&db, args, "fixture", "fixture.0").unwrap().page;
        let second = page(&args);
        assert_eq!(
            second
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["tail-00001", "tail-00002"]
        );
        let third = page(&StatusArgs {
            cursor: second.next_cursor.clone(),
            ..args.clone()
        });
        assert_eq!(third.items[0].id, "older-00001");
        assert!(third.next_cursor.is_none());
        seed_candidates(&db, 2_048, "earlier", TIE, false);
        assert_eq!(page(&args), second);
    }

    #[test]
    fn tied_candidate_work_short_and_long_history() {
        const TIE: &str = "2026-11-25T00:00:00Z";
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        seed_candidates(&db, 1, "middle", TIE, false);
        seed_candidates(&db, 2, "tail", TIE, false);
        let args = StatusArgs {
            state: vec!["live".into()],
            limit: 1,
            ..Default::default()
        };
        let first = snapshot(&db, &args, "fixture", "fixture.0").unwrap().page;
        let args = StatusArgs {
            cursor: first.next_cursor,
            ..args
        };
        let scope = check_scope(&db, &args).unwrap();
        let position = decode_cursor(&args, "fixture", &scope.filter)
            .unwrap()
            .unwrap();
        let streams = candidates(&args, &scope, Some(&position));
        let measure = || {
            streams
                .pages
                .iter()
                .map(|query| {
                    let mut statement = db.prepare(query).unwrap();
                    for (name, value) in [
                        (":after", &position.activity as &dyn rusqlite::ToSql),
                        (":id", &position.id),
                        (":watermark", &position.watermark),
                        (":since", &Vec::<u8>::new()),
                        (":lim", &3),
                    ] {
                        if let Some(index) = statement.parameter_index(name).unwrap() {
                            statement.raw_bind_parameter(index, value).unwrap();
                        }
                    }
                    let mut rows = statement.raw_query();
                    while rows.next().unwrap().is_some() {}
                    drop(rows);
                    statement.get_status(rusqlite::StatementStatus::VmStep)
                })
                .collect::<Vec<_>>()
        };
        let short = measure();
        seed_candidates(&db, 2_048, "earlier", TIE, false);
        for (short_work, long_work) in short.into_iter().zip(measure()) {
            eprintln!("Tie candidate VM steps (short -> long): {short_work} -> {long_work}");
        }
    }

    #[test]
    fn activity_counts_are_independent_of_the_work_page_and_disclose_caps() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(&format!(r#"
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<{})
            INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT 't'||i,'Title','/','','p','m','2026-11-24T00:00:00Z' FROM n;
            INSERT INTO run(id,thread_id,state,created_at)
                SELECT id,id,'live','2026-11-24T00:00:00Z' FROM thread;
            INSERT INTO node(id,kind,created_at)
                SELECT id,'message','2026-11-24T00:00:00Z' FROM thread;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)
                SELECT id,id,'null',id,id,'applied','2026-11-24T00:00:00Z',
                    json_object('to_human',json('true'),'reply',json_object('state','pending')) FROM thread;
        "#, MAX_LIST_LIMIT + 1)).unwrap();
        let args = StatusArgs {
            limit: 1,
            ..Default::default()
        };
        let capped = CappedActivityCount {
            count: MAX_LIST_LIMIT,
            capped: true,
        };
        let counts = snapshot(&db, &args, "fixture", "fixture.0")
            .unwrap()
            .activity_counts
            .unwrap();
        assert_eq!(counts.running, capped);
        assert_eq!(counts.awaiting_you, capped);

        db.execute("UPDATE run SET state='completed' WHERE id='t1'", [])
            .unwrap();
        db.execute("UPDATE receipt SET result_json=json_set(result_json,'$.reply.state','replied') WHERE id='t1'", []).unwrap();
        let exact = CappedActivityCount {
            count: MAX_LIST_LIMIT,
            capped: false,
        };
        let counts = snapshot(&db, &args, "fixture", "fixture.0")
            .unwrap()
            .activity_counts
            .unwrap();
        assert_eq!(counts.running, exact);
        assert_eq!(counts.awaiting_you, exact);
    }

    #[test]
    fn ended_after_only_pages_runs_strictly_after_the_cutoff() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)
            VALUES('t','Title','/','','p','m','2026-11-24T00:00:00Z');
            INSERT INTO run(id,thread_id,state,created_at,ended_at) VALUES
              ('same','t','completed','2026-11-23T00:00:00Z','2026-11-24T01:00:00+01:00'),
              ('new','t','completed','2026-11-23T00:00:00Z','2026-11-24T00:00:00.1Z'),
              ('newer','t','failed','2026-11-23T00:00:00Z','2026-11-24T00:00:00.2Z'),
              ('live','t','live','2026-11-24T00:01:00Z',NULL);",
        )
        .unwrap();
        let args = StatusArgs {
            ended_after: Some("2026-11-24T00:00:00Z".into()),
            limit: 1,
            ..Default::default()
        };
        let first = snapshot(&db, &args, "fixture", "fixture.0").unwrap();
        assert_eq!(first.page.items[0].id, "newer");
        let cursor = Some(first.page.next_cursor.unwrap());
        let next = snapshot(
            &db,
            &StatusArgs {
                cursor: cursor.clone(),
                ..args.clone()
            },
            "fixture",
            "fixture.0",
        )
        .unwrap();
        assert_eq!(next.page.items[0].id, "new");
        assert!(next.page.next_cursor.is_none());
        let changed = StatusArgs {
            ended_after: Some("2026-11-23T00:00:00Z".into()),
            cursor,
            ..args
        };
        assert_eq!(
            snapshot(&db, &changed, "fixture", "fixture.0")
                .unwrap_err()
                .code,
            ErrorCode::CursorExpired
        );
    }

    #[test]
    fn status_projects_only_the_returned_page_and_ignores_terminal_work_by_default() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','Title','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('live','t','live','2026-11-24T00:00:00.000000002Z'),('older','t','completed','2026-11-23T19:00:00.000000001-05:00');
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<5000)
            INSERT INTO run(id,thread_id,state,created_at) SELECT 'history'||i,'t','completed','2026-11-22T00:00:00Z' FROM n;").unwrap();
        let args = StatusArgs {
            limit: 1,
            ..Default::default()
        };
        let active = snapshot(&db, &args, "fixture", "fixture.0").unwrap();
        assert_eq!(active.page.items.len(), 1);
        assert_eq!(active.page.items[0].id, "live");
        assert!(active.page.next_cursor.is_none());
        let all = StatusArgs { all: true, ..args };
        let first = snapshot(&db, &all, "fixture", "fixture.0").unwrap();
        db.execute(
            "UPDATE run SET stop_reason='changed off page' WHERE id='older'",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE run SET stop_reason='on page but not hashed' WHERE id='live'",
            [],
        )
        .unwrap();
        let unchanged = snapshot(&db, &all, "fixture", "fixture.0").unwrap();
        assert_eq!(
            unchanged.page.items[0].reason.as_deref(),
            Some("on page but not hashed")
        );
        assert_eq!(unchanged.fingerprint, first.fingerprint);
        let next = snapshot(
            &db,
            &StatusArgs {
                cursor: first.page.next_cursor,
                ..all
            },
            "fixture",
            "fixture.0",
        )
        .unwrap();
        assert_eq!(next.page.items.len(), 1);
        assert_eq!(next.page.items[0].id, "older");
        assert_eq!(
            next.page.items[0].reason.as_deref(),
            Some("changed off page")
        );
    }

    #[test]
    fn large_saved_warning_array_does_not_prevent_a_status_page() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
            VALUES('t','/','','p','m','2026-11-24T00:00:00Z');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','2026-11-24T00:00:00Z');").unwrap();
        let warnings = (0..128)
            .map(|i| {
                serde_json::json!({
                    "path": format!("/{}-{i}", "x".repeat(3000)),
                    "reason": "not_found", "launch_provided": i % 2 == 0,
                })
            })
            .collect::<Vec<_>>();
        db.execute(
            "UPDATE run SET instruction_warnings_json=?1 WHERE id='r'",
            [serde_json::to_string(&warnings).unwrap()],
        )
        .unwrap();
        for (thread_id, run_id) in [
            (None, None),
            (Some("t".into()), None),
            (None, Some("r".into())),
        ] {
            let args = StatusArgs {
                thread_id,
                run_id,
                limit: 1,
                ..Default::default()
            };
            let status = snapshot(&db, &args, "fixture", "fixture.0").unwrap();
            let [item] = status.page.items.as_slice() else {
                panic!("expected the Run row");
            };
            assert_eq!(item.id, "r");
            assert_eq!(item.instruction_warning_count, Some(warnings.len() as u64));
            assert!(
                serde_json::to_value(item)
                    .unwrap()
                    .get("instruction_warnings")
                    .is_none()
            );
        }
    }

    #[test]
    fn default_status_page_ignores_terminal_history() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('current','/','','p','m','2026-11-24T00:00:00Z');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('pending','current','live','2026-11-24T00:00:00Z');").unwrap();
        let page = |args: &StatusArgs| {
            let result = snapshot(&db, args, "fixture", "fixture.0").unwrap();
            assert_eq!(
                result
                    .page
                    .items
                    .iter()
                    .map(|item| item.id.as_str())
                    .collect::<Vec<_>>(),
                ["pending"]
            );
            assert!(result.page.next_cursor.is_none());
        };
        let global = StatusArgs::default();
        let scoped = StatusArgs {
            thread_id: Some("current".into()),
            ..Default::default()
        };
        page(&global);
        page(&scoped);
        db.execute_batch("CREATE TEMP TABLE history_fixture AS
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<2000)
            SELECT printf('history-%05d',i) id, CASE WHEN i%2=0 THEN 'current' ELSE printf('unrelated-%05d',i) END thread_id, '2026-11-23T00:00:00Z' at FROM n;
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
                SELECT thread_id,'/','','p','m',at FROM history_fixture WHERE thread_id<>'current';
            INSERT INTO run(id,thread_id,state,created_at) SELECT id,thread_id,'completed',at FROM history_fixture;
            INSERT INTO turn(id,thread_id,run_id,state,created_at) SELECT id,thread_id,id,'completed',at FROM history_fixture;
            INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)
                SELECT id,id,'conversation',thread_id,0,0,'p','m',0,'completed','{}',at FROM history_fixture;
            INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                SELECT id,id,id,id,'exited','/','{}','UTF-8','UTF-8','closed',at FROM history_fixture;
            INSERT INTO node(id,kind,created_at,payload_json) SELECT id,'user',at,'{}' FROM history_fixture;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)
                SELECT id,id,'null',thread_id,id,'applied',at FROM history_fixture;").unwrap();
        page(&global);
        page(&scoped);
    }

    #[test]
    fn response_nodes_bound_candidates_and_disclose_incomplete_results() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE node(id TEXT PRIMARY KEY, kind TEXT NOT NULL);
             CREATE TABLE thread_path(thread_id TEXT NOT NULL,ordinal INTEGER NOT NULL,node_id TEXT NOT NULL,PRIMARY KEY(thread_id,ordinal),UNIQUE(thread_id,node_id));
             CREATE TABLE output_item(attempt_id TEXT NOT NULL, ordinal INTEGER NOT NULL, item_id TEXT, item_type TEXT NOT NULL, phase TEXT, node_id TEXT, PRIMARY KEY(attempt_id,ordinal));",
        ).unwrap();
        db.execute("INSERT INTO node VALUES ('commentary-node','assistant_response'),('final-node','assistant_response'),('user-node','user_message')", []).unwrap();
        db.execute("INSERT INTO thread_path VALUES ('thread',0,'commentary-node'),('thread',1,'final-node')", []).unwrap();
        db.execute("INSERT INTO output_item VALUES ('attempt',0,'item-c','message','commentary','commentary-node'),('attempt',1,'item-c-part','message','commentary','commentary-node'),('attempt',2,'item-f','message','final','final-node'),('attempt',3,'item-u','message','final','user-node'),('attempt',4,'item-null','message','final',NULL)", []).unwrap();

        let (nodes, truncated) = response_nodes(&db, "attempt").unwrap();
        assert!(!truncated);
        assert_eq!(
            nodes.len(),
            3,
            "preserve each output item, including duplicate node links"
        );
        assert_eq!(nodes[0].node_id, "commentary-node");
        assert_eq!(nodes[0].kind, "message");
        assert_eq!(nodes[0].phase.as_deref(), Some("commentary"));
        assert_eq!(nodes[1].node_id, "commentary-node");
        assert_eq!(nodes[1].item_id.as_deref(), Some("item-c-part"));
        assert_eq!(nodes[2].node_id, "final-node");
        assert_eq!(nodes[2].phase.as_deref(), Some("final"));
        for item in &nodes {
            let ordinal: i64 = db
                .query_row(
                    "SELECT ordinal FROM thread_path WHERE thread_id='thread' AND node_id=?1",
                    [&item.node_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(
                ordinal >= 0,
                "every published ID is a history.window anchor"
            );
        }

        // No rows is a complete empty list; empty plus truncated below is explicitly unknown.
        let (none, truncated) = response_nodes(&db, "pre-save-or-failed").unwrap();
        assert!(none.is_empty());
        assert!(!truncated);

        // 256 noneligible rows come first, followed by eligible nodes: the
        // eligible tail must not cause an unbounded scan, and [] is not absence.
        for ordinal in 0..RESPONSE_CANDIDATE_LIMIT as i64 {
            db.execute(
                "INSERT INTO output_item VALUES ('prefix',?1,NULL,'function_call','tool',NULL)",
                [ordinal],
            )
            .unwrap();
        }
        for ordinal in RESPONSE_CANDIDATE_LIMIT as i64..(RESPONSE_CANDIDATE_LIMIT as i64 + 10) {
            let id = format!("tail-{ordinal}");
            db.execute("INSERT INTO node VALUES (?1,'assistant_response')", [&id])
                .unwrap();
            db.execute(
                "INSERT INTO output_item VALUES ('prefix',?1,NULL,'message','final',?2)",
                params![ordinal, id],
            )
            .unwrap();
        }
        let (nodes, truncated) = response_nodes(&db, "prefix").unwrap();
        assert!(nodes.is_empty());
        assert!(
            truncated,
            "unexamined candidate tail makes an empty result incomplete"
        );

        // Boundary: exactly the candidate cap is complete; cap+1 is unknown.
        for ordinal in 0..RESPONSE_CANDIDATE_LIMIT as i64 {
            db.execute(
                "INSERT INTO output_item VALUES ('boundary',?1,NULL,'function_call','tool',NULL)",
                [ordinal],
            )
            .unwrap();
        }
        let (nodes, truncated) = response_nodes(&db, "boundary").unwrap();
        assert!(nodes.is_empty());
        assert!(!truncated);
        db.execute(
            "INSERT INTO output_item VALUES ('boundary',?1,NULL,'function_call','tool',NULL)",
            [RESPONSE_CANDIDATE_LIMIT as i64],
        )
        .unwrap();
        let (nodes, truncated) = response_nodes(&db, "boundary").unwrap();
        assert!(nodes.is_empty());
        assert!(truncated);
    }
}
