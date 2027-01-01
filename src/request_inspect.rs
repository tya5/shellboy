//! `shellboy thread request` (#137): assemble a conversation request from saved
//! state without sending it. Standalone and read-only: it opens the conversation
//! database read-only, never starts an owner, never calls a provider, and never
//! prints headers or credentials. Parts that saved state cannot determine are
//! reported as unknown rather than guessed.
use crate::{
    config::{Config, LoadedConfig, PathEnvironment},
    control::replay::{AgentInput, AgentInputWitness, PathWitness, load_for_inspection},
    control::request_parts::{
        AGENT_PREAMBLE, CORE_PREAMBLE, ContextLine, context_item, has_attachment_ref,
        last_saved_context, leading_items, same_context, strip_local,
    },
    model::http::HttpModelClient,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Characters of an item hash shown in the item list.
const SHORT_HASH: usize = 12;

#[derive(Debug, Clone, clap::Args)]
pub struct RequestOptions {
    /// Thread whose request to assemble.
    #[arg(long = "thread")]
    pub thread_id: String,
    /// Rebuild the request a saved model attempt sent, instead of the next one.
    #[arg(long = "attempt")]
    pub attempt_id: Option<String>,
    /// Also report the first item that differs from this saved attempt's request.
    #[arg(long = "compare-attempt")]
    pub compare_attempt_id: Option<String>,
    /// Include the request body JSON; configured extra_body values are shown as hashes.
    #[arg(long)]
    pub body: bool,
}

/// A coded inspection failure; `message` never contains request content.
#[derive(Debug)]
pub struct Failure {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
    pub details: Option<Value>,
}
pub type Result<T> = std::result::Result<T, Failure>;
fn fail(code: &'static str, message: impl Into<String>) -> Failure {
    Failure {
        code: code.to_owned(),
        message: message.into(),
        hint: None,
        details: None,
    }
}
impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        fail("storage_failed", error.to_string())
    }
}
impl From<crate::storage::StorageError> for Failure {
    fn from(error: crate::storage::StorageError) -> Self {
        match error {
            crate::storage::StorageError::Operation(error) => (*error).into(),
            error => fail("storage_failed", error.to_string()),
        }
    }
}
impl From<crate::protocol::ApiError> for Failure {
    fn from(error: crate::protocol::ApiError) -> Self {
        Self {
            code: serde_json::to_value(error.code)
                .expect("error code serializes")
                .as_str()
                .expect("error code is a string")
                .to_owned(),
            message: error.message,
            hint: error.hint,
            details: error.details,
        }
    }
}

fn cannot_reconstruct(reason: &'static str) -> Failure {
    let mut failure = fail(
        "cannot_reconstruct_exactly",
        "Cannot reconstruct this request exactly",
    );
    failure.details = Some(json!({"reason": reason}));
    failure
}

/// CLI entry point: one JSON response value.
pub async fn execute(
    options: RequestOptions,
    config: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    cwd: &Path,
) -> Value {
    let cwd = cwd.to_path_buf();
    let result = tokio::task::spawn_blocking(move || {
        let loaded = Config::load_with_overrides(
            config.as_deref(),
            data_dir.as_deref(),
            &cwd,
            &PathEnvironment::current(),
        )
        .map_err(|error| fail("config_invalid", error.to_string()))?;
        inspect(&loaded, &options)
    })
    .await
    .unwrap_or_else(|_| Err(fail("io_failed", "Request inspection worker failed")));
    match result {
        Ok(result) => {
            json!({"protocol_version":crate::protocol::PROTOCOL_VERSION,"ok":true,"result":result})
        }
        Err(error) => {
            let mut body = json!({"code":error.code,"message":error.message});
            if let Some(hint) = error.hint {
                body["hint"] = json!(hint);
            }
            if let Some(details) = error.details {
                body["details"] = details;
            }
            json!({"protocol_version":crate::protocol::PROTOCOL_VERSION,"ok":false,"error":body})
        }
    }
}

/// Assemble and describe the request. Blocking; reads the database read-only.
pub fn inspect(loaded: &LoadedConfig, options: &RequestOptions) -> Result<Value> {
    let path = loaded.data_dir.join("shellboy.db");
    if !path.is_file() {
        return Err(fail(
            "not_found",
            "No conversation database in the data directory",
        ));
    }
    let db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    // One read transaction: every row comes from the same database snapshot.
    let tx = db.unchecked_transaction()?;
    let thread = &options.thread_id;
    let primary = match &options.attempt_id {
        Some(attempt) => attempt_plan(&tx, thread, attempt)?,
        None => next_plan(&tx, thread, &loaded.config)?,
    };
    let primary = assemble(&loaded.config, &tx, primary)?;
    let mut result = primary.describe(options.body, &loaded.config);
    if let Some(other) = &options.compare_attempt_id {
        let other = assemble(&loaded.config, &tx, attempt_plan(&tx, thread, other)?)?;
        result["compare"] = compare(&primary, &other);
    }
    Ok(result)
}

/// What saved state says about one request.
enum CacheInput {
    Current(Option<String>),
    Saved { enabled: bool, id: Option<String> },
    Unknown,
}
struct Plan {
    cache: CacheInput,
    source: &'static str,
    attempt: Option<String>,
    thread: String,
    run: String,
    turn: String,
    profile: String,
    model: String,
    effort: Option<String>,
    /// The Thread's output-limit override in effect for this request.
    max_tokens: Option<u64>,
    epoch: i64,
    /// The next request's cwd; None for an attempt, whose context line is saved.
    cwd: Option<String>,
    agents: PathBuf,
    /// None means no instruction snapshot was recorded.
    instructions: Option<crate::instructions::CapturedHead>,
    history: History,
    attachments_known_empty: bool,
    context_tail: Option<Value>,
    context_pending: bool,
    saved: Option<Value>,
}
enum History {
    Current,
    Prefix {
        path: PathWitness,
        characters: u64,
    },
    /// An agent attempt: the input it was granted, not the History (#810).
    Granted {
        nodes: AgentInputWitness,
        /// The input ended with an attachment status, which is not saved.
        attachment_status: bool,
    },
}

/// run, instruction source, body, observed size, Thread AGENTS path.
type TurnRow = (
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    String,
    Option<String>,
);
/// connection, model, effort, reasoning epoch, cwd, Thread output limit.
type NextRow = (String, String, Option<String>, i64, String, Option<u64>);
/// turn, connection, model, effort, reasoning epoch, manifest, usage.
type AttemptRow = (
    String,
    String,
    String,
    Option<String>,
    i64,
    String,
    Option<String>,
);

fn turn_row(
    tx: &Connection,
    thread: &str,
    turn: &str,
) -> Result<(String, PathBuf, Option<crate::instructions::CapturedHead>)> {
    let row: Option<TurnRow> = tx
        .query_row(
            "SELECT u.run_id,s.source_path,s.body,s.observed_size,t.agents_path,s.content_hash FROM turn u JOIN thread t ON t.id=u.thread_id LEFT JOIN instruction_snapshot s ON s.id=u.instruction_snapshot_id WHERE u.id=?1 AND u.thread_id=?2",
            params![turn, thread],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((run, source, body, size, agents, hash)) = row else {
        return Err(fail("not_found", "Turn is not in this Thread"));
    };
    let instructions = body
        .map(|body| {
            crate::instructions::CapturedHead::decode(
                body,
                hash.as_deref().unwrap_or(""),
                size.is_some(),
            )
        })
        .transpose()?;
    Ok((run, PathBuf::from(source.unwrap_or(agents)), instructions))
}

fn attempt_plan(tx: &Connection, thread: &str, attempt: &str) -> Result<Plan> {
    let row: Option<AttemptRow> = tx
        .query_row(
            "SELECT a.turn_id,a.profile_id,a.model_id,a.effort,a.reasoning_epoch,a.input_manifest_json,a.usage_json FROM model_attempt a JOIN turn u ON u.id=a.turn_id WHERE a.id=?1 AND u.thread_id=?2",
            params![attempt, thread],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let Some((turn, profile, model, effort, epoch, manifest, usage)) = row else {
        return Err(fail("not_found", "Model attempt is not in this Thread"));
    };
    let manifest: Value = serde_json::from_str(&manifest)
        .map_err(|_| fail("invalid_state", "Saved input manifest is not JSON"))?;
    let (run, agents, instructions) = turn_row(tx, thread, &turn)?;
    let history = match manifest.get("agent_input") {
        Some(granted) => History::Granted {
            nodes: serde_json::from_value(granted["nodes"].clone())
                .map_err(|_| cannot_reconstruct("agent_input_unavailable"))?,
            attachment_status: granted["attachment_status"]
                .as_bool()
                .ok_or_else(|| cannot_reconstruct("agent_input_unavailable"))?,
        },
        None => History::Prefix {
            path: serde_json::from_value(manifest["replay"].clone())
                .map_err(|_| cannot_reconstruct("replay_path_unavailable"))?,
            characters: manifest["history_characters"]
                .as_u64()
                .ok_or_else(|| cannot_reconstruct("history_characters_unavailable"))?,
        },
    };
    let usage = usage
        .and_then(|usage| serde_json::from_str::<Value>(&usage).ok())
        .map(|usage| {
            json!({
                "input_tokens": usage["input_tokens"],
                "cached_tokens": usage["input_tokens_details"]["cached_tokens"],
            })
        });
    Ok(Plan {
        cache: cache_input(&manifest),
        source: "attempt",
        attempt: Some(attempt.to_owned()),
        thread: thread.to_owned(),
        run,
        turn,
        profile,
        model,
        effort,
        // Attempts saved before the per-Thread limit existed had no override.
        max_tokens: manifest["max_tokens"].as_u64(),
        epoch,
        // The attempt's context line is a saved node inside its replayed prefix (#183).
        cwd: None,
        agents,
        instructions,
        history,
        attachments_known_empty: manifest["attachments"]
            .as_array()
            .is_some_and(Vec::is_empty),
        context_tail: manifest.get("context_tail").cloned(),
        context_pending: false,
        saved: Some(json!({
            "input_characters": manifest["input_characters"],
            "request_body_bytes": manifest["http_observation"]["request_body_bytes"],
            "prompt_cache_diagnostics": crate::model::cache_diagnostics::bounded(&manifest["prompt_cache_diagnostics"]),
            "usage": usage,
        })),
    })
}

/// The next request of the Thread's latest Turn from the current saved path.
/// Pending deliveries not yet appended to the path are not included.
fn next_plan(tx: &Connection, thread: &str, config: &Config) -> Result<Plan> {
    let row: Option<NextRow> = tx
        .query_row(
            "SELECT profile_id,model_id,effort,reasoning_epoch,cwd,max_tokens FROM thread WHERE id=?1 AND deleted_at IS NULL",
            [thread],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                ))
            },
        )
        .optional()?;
    let Some((profile, model, effort, epoch, cwd, max_tokens)) = row else {
        return Err(fail("not_found", "Thread not found"));
    };
    let turn: Option<String> = tx
        .query_row(
            "SELECT id FROM turn WHERE thread_id=?1 ORDER BY created_at DESC,rowid DESC LIMIT 1",
            [thread],
            |r| r.get(0),
        )
        .optional()?;
    let Some(turn) = turn else {
        return Err(fail(
            "not_found",
            "Thread has no Turn yet; its first request needs a Turn",
        ));
    };
    let (run, agents, instructions) = turn_row(tx, thread, &turn)?;
    let attachments: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachment_selection WHERE thread_id=?1)",
        [thread],
        |r| r.get(0),
    )?;
    Ok(Plan {
        cache: CacheInput::Current(
            if config
                .connections
                .get(&profile)
                .is_some_and(|c| c.prompt_cache_diagnostics)
            {
                crate::model::cache_diagnostics::last_response_id(tx, thread)?
            } else {
                None
            },
        ),
        source: "next",
        attempt: None,
        thread: thread.to_owned(),
        run,
        turn,
        profile,
        model,
        effort,
        max_tokens,
        epoch,
        cwd: Some(cwd),
        agents,
        instructions,
        history: History::Current,
        attachments_known_empty: !attachments,
        context_tail: None,
        context_pending: tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM context_command WHERE thread_id=?1)",
            [thread],
            |r| r.get(0),
        )?,
        saved: None,
    })
}

/// One canonical input item, or a part saved state cannot determine.
enum Part {
    Known(Value),
    Unknown(String),
}
struct Assembled {
    plan: Plan,
    parts: Vec<Part>,
    /// The exact body when every part is known and the connection is configured;
    /// for an agent attempt, the granted `input`.
    wire: Option<Value>,
    unknown: Vec<String>,
}

/// The grant's `input` as saved state gives it. Its instructions are delivered
/// apart from the input, and there is no provider request to rebuild.
fn assemble_granted(
    tx: &Connection,
    plan: &Plan,
    saved: &AgentInputWitness,
    attachment_status: bool,
) -> Result<(Vec<Part>, Option<Value>, Vec<String>)> {
    let input = AgentInput::load_saved(tx, &plan.thread, saved, plan.epoch)?
        .ok_or_else(|| cannot_reconstruct("agent_input_mismatch"))?;
    let mut unknown = Vec::new();
    if attachment_status {
        unknown.push("attachment status: the last input item, written at send time".to_owned());
    }
    if !plan.attachments_known_empty {
        unknown.push("attachments: granted from their state at send time".to_owned());
    }
    let wire = unknown.is_empty().then(|| json!({"input": input.items}));
    let parts = input
        .items
        .into_iter()
        .map(Part::Known)
        .chain(unknown.iter().cloned().map(Part::Unknown))
        .collect();
    Ok((parts, wire, unknown))
}

fn assemble(config: &Config, tx: &Connection, plan: Plan) -> Result<Assembled> {
    if let History::Granted {
        nodes,
        attachment_status,
    } = &plan.history
    {
        let (parts, wire, unknown) = assemble_granted(tx, &plan, nodes, *attachment_status)?;
        return Ok(Assembled {
            plan,
            parts,
            wire,
            unknown,
        });
    }
    let mut parts = Vec::new();
    let mut unknown = Vec::new();
    let mut note = |parts: &mut Vec<Part>, reason: String| {
        unknown.push(reason.clone());
        parts.push(Part::Unknown(reason));
    };
    let captured = plan.instructions.as_ref();
    let connection = config.connections.get(&plan.profile);
    let agent_preview =
        plan.source == "next" && connection.is_some_and(|connection| connection.agent.is_some());
    let preamble = if agent_preview {
        Some(AGENT_PREAMBLE)
    } else {
        captured
            .and_then(|head| head.preamble.as_deref())
            .or_else(|| (plan.source == "next").then_some(CORE_PREAMBLE))
    };
    if preamble.is_none() {
        note(
            &mut parts,
            "Core preamble: no saved observation for this attempt".into(),
        );
    }
    parts.extend(
        leading_items(&plan.agents, captured, preamble)?
            .into_iter()
            .map(Part::Known),
    );
    if plan.instructions.is_none() {
        note(
            &mut parts,
            "working instructions: this Turn has no saved instruction snapshot".into(),
        );
    }
    let replay = match &plan.history {
        History::Current => load_for_inspection(tx, &plan.thread, None, plan.epoch)?,
        History::Prefix { path, characters } => {
            let replay = load_for_inspection(tx, &plan.thread, Some(path), plan.epoch)?
                .ok_or_else(|| cannot_reconstruct("replay_path_mismatch"))?;
            if *characters != replay.history_characters() {
                return Err(cannot_reconstruct("history_characters_mismatch"));
            }
            Some(replay)
        }
        History::Granted { .. } => unreachable!("an agent attempt is assembled from its grant"),
    };
    if let Some(replay) = replay {
        for item in replay.items() {
            if has_attachment_ref(item) {
                note(
                    &mut parts,
                    "attachment slot: live bytes or a fixed omission fact were selected at send time; historical bytes are not reconstructed".into(),
                );
            } else {
                let mut item = item.clone();
                strip_local(&mut item);
                parts.push(Part::Known(item));
            }
        }
    }
    if !plan.attachments_known_empty {
        note(
            &mut parts,
            "attachment notices: depend on attachment state at send time".into(),
        );
    }
    // The context line is saved history (#183). The next request appends a new
    // one only when the latest saved line is not the current context.
    if let Some(cwd) = &plan.cwd {
        let item = context_item(&ContextLine {
            thread: &plan.thread,
            run: &plan.run,
            turn: &plan.turn,
            cwd: Path::new(cwd),
            profile: &plan.profile,
            model: &plan.model,
            effort: plan.effort.as_deref(),
            agents: &plan.agents,
        });
        if !last_saved_context(tx, &plan.thread)?.is_some_and(|saved| same_context(&saved, &item)) {
            parts.push(Part::Known(item));
        }
    }
    let configured = config
        .connections
        .get(&plan.profile)
        .is_some_and(|c| c.prompt_cache_diagnostics);
    let cache = match &plan.cache {
        CacheInput::Current(id) => Some((configured, id.as_deref())),
        CacheInput::Saved { enabled, id } if *enabled == configured => {
            Some((*enabled, id.as_deref()))
        }
        CacheInput::Saved { .. } => {
            note(
                &mut parts,
                "cache diagnostics: connection setting changed since this attempt".into(),
            );
            None
        }
        CacheInput::Unknown => {
            note(
                &mut parts,
                "cache diagnostics: this attempt has no valid saved request witness".into(),
            );
            None
        }
    };
    if plan.context_pending {
        note(
            &mut parts,
            "context tail: commands run only during request preparation".into(),
        );
    }
    if let Some(item) = plan.context_tail.as_ref() {
        parts.push(Part::Known(item.clone()));
    }
    let wire = if unknown.is_empty() {
        let input = parts
            .iter()
            .filter_map(|part| match part {
                Part::Known(item) => Some(item.clone()),
                Part::Unknown(_) => None,
            })
            .collect();
        let mut request =
            crate::model::response_request(&plan.model, input, plan.effort.as_deref(), true);
        crate::model::apply_thread_max_tokens(&mut request, plan.max_tokens);
        if let Some((enabled, id)) = cache {
            crate::model::cache_diagnostics::apply_request(&mut request, enabled, id);
        }
        crate::model::configure_shell_description(&mut request, config.shell.describe_calls);
        match connection {
            Some(_) if agent_preview => {
                unknown.push("wire form: agent connections do not send model HTTP requests".into());
                None
            }
            Some(connection) => {
                let client = HttpModelClient::for_connection(&plan.profile, connection.clone())
                    .map_err(|error| fail("config_invalid", error.message))?;
                match client.wire_request(request, Some(&plan.thread)) {
                    Ok((wire, _session)) => Some(wire),
                    Err(error) if error.kind == crate::model::http::WIRE_BODY_UNAVAILABLE => {
                        unknown.push(error.message);
                        None
                    }
                    Err(error) => return Err(fail("invalid_state", error.message)),
                }
            }
            None => {
                unknown.push(format!(
                    "wire form: connection {:?} is not in the current configuration",
                    plan.profile
                ));
                None
            }
        }
    } else {
        None
    };
    Ok(Assembled {
        plan,
        parts,
        wire,
        unknown,
    })
}

fn short(bytes: &[u8]) -> String {
    let mut hash = crate::digest::sha256_hex(bytes);
    hash.truncate(SHORT_HASH);
    hash
}
fn item_entry(index: usize, item: &Value) -> Value {
    let text = item.to_string();
    json!({
        "index": index,
        "type": item.get("type").and_then(Value::as_str).unwrap_or("message"),
        "role": item.get("role"),
        "chars": text.chars().count(),
        "sha256": short(text.as_bytes()),
    })
}
/// The conversation list inside a wire body, whatever the dialect calls it.
fn wire_items(wire: &Value) -> &[Value] {
    wire.get("input")
        .or_else(|| wire.get("messages"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

impl Assembled {
    /// Per-item hashes, from the wire body when known, otherwise canonical.
    fn item_hashes(&self) -> Vec<Option<String>> {
        match &self.wire {
            Some(wire) => wire_items(wire)
                .iter()
                .map(|item| Some(short(item.to_string().as_bytes())))
                .collect(),
            None => self
                .parts
                .iter()
                .map(|part| match part {
                    Part::Known(item) => Some(short(item.to_string().as_bytes())),
                    Part::Unknown(_) => None,
                })
                .collect(),
        }
    }
    fn describe(&self, body: bool, config: &Config) -> Value {
        let plan = &self.plan;
        let (form, items): (&str, Vec<Value>) = match &self.wire {
            Some(wire) => (
                match plan.history {
                    History::Granted { .. } => "agent_input",
                    History::Current | History::Prefix { .. } => "wire",
                },
                wire_items(wire)
                    .iter()
                    .enumerate()
                    .map(|(index, item)| item_entry(index, item))
                    .collect(),
            ),
            None => (
                "canonical",
                self.parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| match part {
                        Part::Known(item) => item_entry(index, item),
                        Part::Unknown(reason) => json!({"index":index,"unknown":reason}),
                    })
                    .collect(),
            ),
        };
        let mut result = json!({
            "source": plan.source,
            "thread_id": plan.thread,
            "run_id": plan.run,
            "turn_id": plan.turn,
            "attempt_id": plan.attempt,
            "connection": plan.profile,
            "model": plan.model,
            "form": form,
            "items": items,
            "unknown": self.unknown,
        });
        result["instruction_sources"] = plan.instructions.as_ref().map(|head| {
            json!({"extra":head.file_metadata(),"agents_path":plan.agents,"local_present":head.local.is_some()})
        }).unwrap_or(Value::Null);
        if let Some(wire) = &self.wire {
            let bytes = serde_json::to_vec(wire).expect("JSON value serializes");
            result["total"] = json!({
                "sha256": crate::digest::sha256_hex(&bytes),
                "bytes": bytes.len(),
                "chars": String::from_utf8_lossy(&bytes).chars().count(),
            });
            result["fields"] = json!(
                wire.as_object()
                    .map(|object| object.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            );
            if body {
                result["body"] = redacted(wire, config, &plan.profile);
            }
        } else {
            result["total"] = Value::Null;
        }
        if let Some(saved) = &plan.saved {
            let mut saved = saved.clone();
            if let Some(wire) = &self.wire {
                let bytes = serde_json::to_vec(wire)
                    .expect("JSON value serializes")
                    .len();
                saved["request_body_bytes_match"] = match saved["request_body_bytes"].as_u64() {
                    Some(recorded) => json!(recorded == bytes as u64),
                    None => Value::Null,
                };
            }
            result["saved"] = saved;
        }
        result
    }
}

/// extra_body values are the user's opaque configuration: hash them only.
fn redacted(wire: &Value, config: &Config, profile: &str) -> Value {
    let mut wire = wire.clone();
    if let (Some(object), Some(connection)) =
        (wire.as_object_mut(), config.connections.get(profile))
    {
        for key in connection.extra_body.keys() {
            if let Some(value) = object.get_mut(key) {
                *value = json!({"sha256": crate::digest::sha256_hex(value.to_string())});
            }
        }
    }
    wire
}

fn compare(primary: &Assembled, other: &Assembled) -> Value {
    let left = primary.item_hashes();
    let right = other.item_hashes();
    let common = left
        .iter()
        .zip(&right)
        .take_while(|(a, b)| a.is_some() && a == b)
        .count();
    let first_difference = (common < left.len().max(right.len())).then_some(common);
    json!({
        "attempt_id": other.plan.attempt,
        "items": right.len(),
        "common_prefix_items": common,
        "first_difference": first_difference,
        "total": other.wire.as_ref().map(|wire| {
            crate::digest::sha256_hex(serde_json::to_vec(wire).expect("JSON value serializes"))
        }),
        "unknown": other.unknown,
    })
}

fn cache_input(manifest: &Value) -> CacheInput {
    let saved = &manifest["prompt_cache"];
    let Some(enabled) = saved["diagnostics_enabled"].as_bool() else {
        return CacheInput::Unknown;
    };
    let Some(id) = saved.get("comparison_response_id") else {
        return CacheInput::Unknown;
    };
    if id.is_null() {
        CacheInput::Saved { enabled, id: None }
    } else if enabled && let Some(id) = crate::model::cache_diagnostics::response_id(id.as_str()) {
        CacheInput::Saved {
            enabled,
            id: Some(id.to_owned()),
        }
    } else {
        CacheInput::Unknown
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod cache_witness_tests {
    use super::*;
    #[test]
    fn missing_malformed_and_changed_witnesses_are_not_inferred_absence() {
        for manifest in [
            json!({}),
            json!({"prompt_cache":{"diagnostics_enabled":true}}),
            json!({"prompt_cache":{"diagnostics_enabled":false,"comparison_response_id":"opaque"}}),
            json!({"prompt_cache":{"diagnostics_enabled":true,"comparison_response_id":"x".repeat(1025)}}),
        ] {
            assert!(matches!(cache_input(&manifest), CacheInput::Unknown));
        }
        assert!(matches!(
            cache_input(
                &json!({"prompt_cache":{"diagnostics_enabled":true,"comparison_response_id":null}})
            ),
            CacheInput::Saved {
                enabled: true,
                id: None
            }
        ));
        assert!(
            matches!(cache_input(&json!({"prompt_cache":{"diagnostics_enabled":true,"comparison_response_id":"opaque"}})),CacheInput::Saved {enabled:true,id:Some(id)} if id=="opaque")
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod cache_lookup_gate_tests {
    use super::*;
    #[test]
    fn disabled_cache_diagnostics_next_inspection_never_prepares_the_index_lookup() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','','p','m','now'); INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('u','t','r','completed','now'); DROP INDEX attempts_completed_scope;").unwrap();
        let mut config = Config::default();
        config
            .connections
            .insert("p".into(), crate::config::Connection::default());
        assert!(matches!(
            next_plan(&db, "t", &config).unwrap().cache,
            CacheInput::Current(None)
        ));
        config
            .connections
            .get_mut("p")
            .unwrap()
            .prompt_cache_diagnostics = true;
        // Positive control: this otherwise valid fixture detects a lookup.
        assert!(next_plan(&db, "t", &config).is_err());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod failure_tests;
