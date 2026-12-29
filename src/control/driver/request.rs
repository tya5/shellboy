//! Model configuration, borrowed input preparation and bounded stream forwarding.
use super::*;
use crate::{instructions::CapturedHead, model::wire_bytes::ItemTag, shared::wire_bytes::Category};

#[derive(Default)]
pub(super) struct Instructions {
    turn: String,
    body: Option<CapturedHead>,
}
impl Instructions {
    pub(super) fn clear(&mut self) {
        self.body = None;
        self.turn.clear();
    }
    pub(super) fn body(&self) -> Option<&CapturedHead> {
        self.body.as_ref()
    }
    pub(super) async fn refresh(
        &mut self,
        control: &Arc<Control>,
        snapshot: Box<Snapshot>,
        slot: &DriverSlot,
    ) -> Result<Option<Box<Snapshot>>, ApiError> {
        if self.turn == snapshot.turn {
            return Ok(Some(snapshot));
        }
        self.body = match turn_instructions(control, &snapshot).await {
            Ok(body) => body,
            Err(error) => return fail_turn(control, &snapshot, error).await,
        };
        self.turn = snapshot.turn.clone();
        // A known absence is cached too. Observe once per Turn, then reload
        // the append-only observation before the first HTTP request.
        Ok(
            match next_with_clients(
                control,
                &snapshot.thread,
                &slot.run_id,
                snapshot.clients.clone(),
            )
            .await?
            {
                Next::Ready(snapshot) => Some(snapshot),
                _ => None,
            },
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_attempt(
    control: &Arc<Control>,
    snapshot: &mut Snapshot,
    slot: &DriverSlot,
    instruction_body: Option<&CapturedHead>,
    client: &HttpModelClient,
    tail: Option<&Value>,
    replacement: Option<(
        &replacement::Replacement,
        &crate::attachments::PreparedAttachments,
    )>,
) -> Result<
    Option<model::request_path::PreparedInput<Arc<crate::attachments::PreparedAttachments>>>,
    ApiError,
> {
    let mut prepared = if let Some((replacement, original)) = replacement {
        replacement.project(original)
    } else {
        match control
            .attachments
            .prepare_at_revision(
                &snapshot.thread,
                slot.stop.clone(),
                false,
                snapshot.selection,
            )
            .await
        {
            Ok(value) => value,
            Err(error) if error.code == ErrorCode::OperationConflict => return Ok(None),
            Err(error) => {
                return fail_turn(control, snapshot, error).await;
            }
        }
    };
    snapshot.cache_diagnostics_enabled = client.cache_diagnostics_enabled();
    let (mut request, tags) = match prepare_request(
        snapshot,
        instruction_body,
        &mut prepared,
        tail,
        replacement.map(|(replacement, _)| &replacement.notice),
    ) {
        Ok(prepared) => prepared,
        Err(error) => return fail_turn(control, snapshot, error).await,
    };
    // Final before admission, so the measured body is the one sent.
    model::configure_shell_description(&mut request, control.store.config.shell.describe_calls);
    let cut = replacement::Cut::for_request(snapshot, client, &request);
    if let Some((replacement, _)) = replacement
        && !cut
            .as_ref()
            .is_some_and(|cut| replacement.preserves_prefix(cut, &request))
    {
        return Ok(None);
    }
    // Count the actual serialized input, including system/developer instructions
    // and attachment projections. This is a Unicode scalar count, not UTF-8
    // bytes or a tokenizer claim.
    let input_characters = match client.input_characters(&request) {
        Ok(count) => count,
        Err(error) => {
            return fail_turn(
                control,
                snapshot,
                ApiError::new(ErrorCode::InvalidState, error.to_string()),
            )
            .await;
        }
    };
    // Measured UTF-8 bytes of the exact body `send` serializes, by source
    // (#186). An encoding error already failed the Turn above; accounting
    // itself never blocks a request.
    snapshot.input_bytes = client
        .input_bytes(request.clone(), &tags, Some(&snapshot.thread))
        .ok()
        .flatten();
    // Record selected replay size separately from fixed instructions and files.
    let history_characters = snapshot
        .input
        .as_ref()
        .map_or(2, |replay| replay.history_characters());
    if slot.stop.is_cancelled() {
        return Ok(None);
    }
    let prepared = Arc::new(prepared);
    let attachments = prepared.clone();
    let current = snapshot.clone();
    let linker = snapshot.clone();
    let link_attachments = prepared.clone();
    let digest = client.extra_digest();
    let tail = tail.cloned();
    let replacement = replacement.map(|(replacement, _)| replacement.clone());
    let qualify = Box::new(
        move |tx: &rusqlite::Transaction<'_>, row: &mut model::request_path::AttemptAdmission| {
            let admitted = current.admit_attempt_tx(
                tx,
                row,
                &attachments,
                input_characters,
                history_characters,
                digest,
            )?;
            if admitted {
                if let Some(item) = tail {
                    row.manifest["context_tail"] = item;
                }
                if let Some(cut) = cut {
                    row.manifest["request_cut"] = json!(cut);
                }
                if let Some(replacement) = replacement {
                    replacement.persist(tx, &current, row)?;
                }
            }
            Ok(admitted)
        },
    );
    Ok(Some(model::request_path::PreparedInput {
        payload: request,
        preceding_reply_notices: prepared.sent_suffix.len() as u64,
        context: prepared,
        admission: snapshot.attempt_admission(),
        qualify,
        link: Some(Box::new(move |tx, attempt| {
            linker.link_attempt_tx(tx, attempt, &link_attachments)
        })),
    }))
}
pub(super) fn model_client(
    _control: &Control,
    snapshot: &Snapshot,
) -> Result<HttpModelClient, ApiError> {
    let clients = &snapshot.clients;
    if !clients.connections.contains_key(&snapshot.profile) {
        let error = ApiError::new(
            ErrorCode::ConfigInvalid,
            "Model connection is not configured",
        )
        .hint("Set default_connection/default_model in TOML or change this Thread model and retry");
        return Err(error);
    };
    if snapshot.model.is_empty() {
        let error = ApiError::new(ErrorCode::ConfigInvalid, "Thread model is not configured");
        return Err(error);
    }
    let client = match clients.get(&snapshot.profile) {
        Ok(client) => client,
        Err(error) => {
            let error = ApiError::new(ErrorCode::ConfigInvalid, error.to_string());
            return Err(error);
        }
    };
    Ok(client)
}
fn instruction_message(source: &std::path::Path, body: &str) -> Result<String, ApiError> {
    use std::fmt::Write;
    let source = source.to_str().ok_or_else(|| {
        ApiError::new(
            ErrorCode::InvalidState,
            "Instruction snapshot source path is not UTF-8",
        )
    })?;
    let quoted = serde_json::to_string(source).expect("a string serializes as JSON");
    let mut safe = String::with_capacity(quoted.len());
    // JSON escapes C0 controls; also cover DEL/C1 and Unicode line separators.
    for ch in quoted.chars() {
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            write!(safe, "\\u{:04x}", u32::from(ch)).expect("writing to String cannot fail");
        } else {
            safe.push(ch);
        }
    }
    Ok(format!(
        "Working instructions from {safe} (user-editable; Shellboy loads the file at the start of each new Turn, so the text below is current for this Turn and its retries):\n{body}"
    ))
}

/// The fields of the `Shellboy context v1` line.
pub(crate) struct ContextLine<'a> {
    pub thread: &'a str,
    pub run: &'a str,
    pub turn: &'a str,
    pub cwd: &'a std::path::Path,
    pub profile: &'a str,
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub agents: &'a std::path::Path,
}
pub(crate) const CORE_PREAMBLE: &str = "You are Shellboy, a native personal agent. A Thread is a continuing conversation; a Turn is one response interval; a Run owns only its own shells, never another Run, and may outlive a completed Turn. Schedules belong to Threads; their shells need not have a Run. Delegate with shellboy message ask --thread ID. Answer a reply-expected request with shellboy message reply --message ID; a reply is your final answer and closes the request. Asking the requester a question keeps your own request open until they answer. Send interim status with shellboy message send, not reply. Execute your own commands by calling the shell function directly. shellboy message send delivers conversation text; it does not execute that text as a shell command. Sending to your own Thread adds input to your current conversation, not a separate agent. A shell tool result's execution_id always identifies the process started by that call, including a CLI process; that process's stdout may itself be JSON. For background work, take the returned execution_id and observe it in a later shell call. Use shellboy shell get --execution ID to check the actual command, cwd, Thread, Run and Turn before diagnosing unexpected output. Shells started by Shellboy already carry SHELLBOY_DATA_DIR and SHELLBOY_THREAD_ID; do not add --data-dir. CLI IDs require named flags, not positional arguments; consult the specific subcommand --help before guessing syntax. Guides are bundled with the executable: use shellboy docs list or shellboy docs search --query TEXT, then shellboy docs get --id ID to read the relevant guide before unfamiliar operations, especially delegation. No repository path is required. Use shellboy --help and shellboy history commands to inspect state, send messages, create child Threads, wait, attach files and retrieve original history. Report actual results and errors. Commands share filesystem access; histories and cwd are per Thread. Project instructions (AGENTS.md) take precedence over component notes, which describe what is available and do not set policy.";

/// The captured layers' texts in model-input order (extra, local, components),
/// file-backed layers wrapped with their source. The only renderer of a
/// captured head: model input and agent grants both read it (#715).
fn layer_texts(
    agents: &std::path::Path,
    captured: Option<&CapturedHead>,
) -> Result<Vec<String>, ApiError> {
    let mut texts = Vec::new();
    if let Some(head) = captured {
        let text = |layer: &crate::instructions::CapturedLayer| -> Result<String, ApiError> {
            match layer.path() {
                Some(path) => instruction_message(path, &layer.body),
                None => Ok(layer.body.clone()),
            }
        };
        for layer in &head.extra {
            texts.push(text(layer)?);
        }
        if let Some(body) = &head.local {
            texts.push(instruction_message(agents, body)?);
        }
        for layer in &head.components {
            texts.push(text(layer)?);
        }
    }
    Ok(texts)
}

/// Leading system/developer items, before the replayed conversation.
pub(crate) fn leading_items(
    agents: &std::path::Path,
    captured: Option<&CapturedHead>,
    preamble: Option<&str>,
) -> Result<Vec<Value>, ApiError> {
    let mut input = Vec::new();
    if let Some(text) = preamble {
        input.push(json!({"role":"system","content":[{"type":"input_text","text":text}]}));
    }
    for text in layer_texts(agents, captured)? {
        input.push(json!({"role":"developer","content":[{"type":"input_text","text":text}]}));
    }
    Ok(input)
}

/// An agent grant's `instructions` text (#715): the captured preamble, then
/// the same layer texts as model input, then the handoff line, joined by blank
/// lines. Empty parts are skipped; nothing to deliver is `None`.
pub(crate) fn agent_instructions(
    agents: &std::path::Path,
    captured: Option<&CapturedHead>,
    handoff_line: Option<&str>,
) -> Result<Option<String>, ApiError> {
    let layers = layer_texts(agents, captured)?;
    let parts = captured
        .and_then(|head| head.preamble.as_deref())
        .into_iter()
        .chain(layers.iter().map(String::as_str))
        .chain(handoff_line)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    Ok((!parts.is_empty()).then(|| parts.join("\n\n")))
}
/// The context item, saved as a `context` history node (#183).
pub(crate) fn context_item(line: &ContextLine<'_>) -> Value {
    let effort = line.effort.map(str::to_owned);
    json!({"role":"developer","content":[{"type":"input_text","text":format!("Shellboy context v1: thread={} run={} turn={} cwd={} connection={} model={} effort={:?}; AGENTS reference={}",line.thread,line.run,line.turn,line.cwd.display(),line.profile,line.model,effort,line.agents.display())}]})
}

/// Node kind of a saved context line.
const CONTEXT_NODE_KIND: &str = "context";

/// The context line last saved on the selected path, if any.
pub(crate) fn last_saved_context(
    db: &rusqlite::Connection,
    thread: &str,
) -> rusqlite::Result<Option<Value>> {
    // Start from this Thread's context memberships, never from all context nodes.
    let saved: Option<String> = db.query_row("SELECT n.payload_json FROM thread_path_context p CROSS JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.deleted_reason IS NULL AND n.payload_json IS NOT NULL ORDER BY p.ordinal DESC LIMIT 1",[thread],|r|r.get(0)).optional()?;
    Ok(saved.and_then(|payload| serde_json::from_str(&payload).ok()))
}

/// Run and Turn identify when a line was recorded, not a settings change.
pub(crate) fn same_context(saved: &Value, current: &Value) -> bool {
    fn fields(item: &Value) -> Option<(&str, &str)> {
        let text = item.pointer("/content/0/text")?.as_str()?;
        let (thread, rest) = text
            .strip_prefix("Shellboy context v1: thread=")?
            .split_once(" run=")?;
        let (_, rest) = rest.split_once(" turn=")?;
        let (_, settings) = rest.split_once(" cwd=")?;
        Some((thread, settings))
    }
    fields(saved)
        .zip(fields(current))
        .is_some_and(|(a, b)| a == b)
}

impl Snapshot {
    fn context(&self) -> Value {
        context_item(&ContextLine {
            thread: &self.thread,
            run: &self.run,
            turn: &self.turn,
            cwd: &self.cwd,
            profile: &self.profile,
            model: &self.model,
            effort: self.effort.as_deref(),
            agents: &self.agents,
        })
    }
    /// Keep the current context in the saved history (#183). It is appended
    /// only when first observed, when a field changes (cwd, connection,
    /// model, effort), and again when a replacement (summary, spill, omission)
    /// removed it from the selected path. Each append is at the tail, so the
    /// requests of a Turn stay strict continuations of each other, and the
    /// latest saved context line is always the current one.
    pub(super) fn ensure_context_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        now: &str,
    ) -> Result<(), crate::storage::StorageError> {
        let item = self.context();
        if last_saved_context(tx, &self.thread)?.is_some_and(|saved| same_context(&saved, &item)) {
            return Ok(());
        }
        history::append_node(
            tx,
            &self.thread,
            &format!("context-{}", id()),
            Some(&self.turn),
            CONTEXT_NODE_KIND,
            &item,
            now,
        )
    }
}

/// The canonical request and one source tag per input item (#186).
pub(super) fn prepare_request(
    snapshot: &Snapshot,
    instruction_body: Option<&CapturedHead>,
    prepared: &mut crate::attachments::PreparedAttachments,
    tail: Option<&Value>,
    replacement_notice: Option<&Value>,
) -> Result<(Value, Vec<ItemTag>), ApiError> {
    let mut input = leading_items(
        &snapshot.agents,
        instruction_body,
        Some(
            instruction_body
                .and_then(|head| head.preamble.as_deref())
                .unwrap_or(CORE_PREAMBLE),
        ),
    )?;
    let mut tags = vec![ItemTag::new(Category::System)];
    if input.len() > 1 {
        tags.push(ItemTag::new(Category::Instructions));
    }
    // The context line is saved history (#183), so the replay already holds it.
    if let Some(replay) = &snapshot.input {
        crate::control::attachment_input::bind(
            replay,
            prepared,
            &mut input,
            &mut tags,
            replacement_notice,
        )?;
    }
    if let Some(item) = tail {
        input.push(item.clone());
        tags.push(ItemTag::new(Category::Context));
    }
    let mut request =
        model::response_request(&snapshot.model, input, snapshot.effort.as_deref(), true);
    model::apply_thread_max_tokens(&mut request, snapshot.max_tokens);
    model::cache_diagnostics::apply_request(
        &mut request,
        snapshot.cache_diagnostics_enabled,
        snapshot.cache_comparison_response_id.as_deref(),
    );
    Ok((request, tags))
}
pub(super) async fn stream_observer<'a>(
    control: &'a Control,
    thread: &'a str,
    attempt: &'a str,
    input_through_node_id: Option<&str>,
) -> model::request_path::Observer<'a> {
    let live_text = control
        .admit_live_stream(thread, attempt, input_through_node_id)
        .await;
    let mut stream_chars = 0usize;
    Box::new(move |event| {
        let (event, item, observed_at) = match event {
            model::http::ObservedEvent::Received(at) => (None, None, at),
            model::http::ObservedEvent::Model {
                value,
                public_part,
                received_at,
            } => (Some(value), public_part, received_at),
        };
        live_text.received(observed_at);
        let Some(event) = event else {
            return;
        };
        let kind = model::classify_stream_event(&event);
        let reasoning = kind == model::StreamEventKind::ReasoningDelta;
        if matches!(
            kind,
            model::StreamEventKind::TextDelta | model::StreamEventKind::ReasoningDelta
        ) && let Some(delta) = event.get("delta").and_then(Value::as_str)
        {
            if !reasoning && item.is_none() {
                return;
            }
            if live_text.record_item(stream_chars as u64, delta, item) {
                stream_chars += delta.chars().count();
            }
        }
    })
}

impl Snapshot {
    pub(super) fn attempt_admission(&self) -> model::request_path::AttemptAdmission {
        use model::request_path::{AttemptAdmission, AttemptKind, AttemptScope};
        AttemptAdmission {
            outputs: Default::default(),
            scope: AttemptScope {
                kind: AttemptKind::Conversation,
                thread: self.thread.clone(),
                turn: Some(self.turn.clone()),
                generation: self.generation,
                selection_revision: self.selection,
                reasoning_epoch: self.epoch,
            },
            profile: self.profile.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            manifest: json!({}),
            started_at: now(),
        }
    }

    pub(super) fn admit_attempt_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        row: &mut model::request_path::AttemptAdmission,
        attempt_attachments: &crate::attachments::PreparedAttachments,
        input_characters: u64,
        history_characters: u64,
        extra_digest: Option<String>,
    ) -> Result<bool, crate::storage::StorageError> {
        let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id JOIN thread t ON t.id=u.thread_id WHERE u.id=?1 AND u.generation=?2 AND u.state IN ('preparing','running','waiting') AND u.interrupt_requested_at IS NULL AND r.state='live' AND t.selection_revision=?3 AND t.profile_revision=?4)",params![self.turn,self.generation,self.selection,self.profile_revision],|r|r.get(0))?;
        if !valid {
            return Ok(false);
        }
        if tx.execute("UPDATE turn SET state='running' WHERE id=?1 AND generation=?2 AND state IN ('preparing','running','waiting')",params![self.turn,self.generation])? != 1 {
            return Err(ApiError::new(ErrorCode::OperationConflict,"Turn changed before attempt admission").into());
        }
        let mut manifest = json!({"receipts":self.receipts,"events":self.events,"attachments":attempt_attachments.manifest,"input_characters":input_characters,"history_characters":history_characters});
        // Enough to rebuild this request later from saved state (#137): which
        // path nodes were replayed, and the cwd its context line named.
        if let Some(replay) = &self.input {
            manifest["replay"] = json!(replay.witness());
        }
        // The Thread override in effect for this attempt, so inspection can
        // rebuild the same body after the Thread setting changes.
        if let Some(limit) = self.max_tokens {
            manifest["max_tokens"] = json!(limit);
        }
        if self.clients.agent(&self.profile).is_some() {
            manifest["backend_kind"] = json!("agent");
        } else {
            manifest["compaction_report_token"] =
                serde_json::to_value(crate::compaction::a_state::begin_report_tx(
                    tx,
                    &self.thread,
                    &self.profile,
                    &self.model,
                )?)
                .map_err(|e| crate::storage::StorageError::Schema(e.to_string()))?;
        }
        manifest["cwd"] = json!(self.cwd.to_string_lossy());
        manifest["prompt_cache"] = json!({
            "diagnostics_enabled":self.cache_diagnostics_enabled,
            "comparison_response_id":self.cache_comparison_response_id.as_deref().filter(|_|self.cache_diagnostics_enabled)
        });
        manifest["prompt_cache_diagnostics"] = Value::Null;
        // Measured request body bytes by source (#186); null when unmeasured.
        manifest["input_bytes"] = self
            .input_bytes
            .as_ref()
            .map_or(Value::Null, crate::shared::wire_bytes::InputBytes::to_value);
        // Only a hash: the contents stay in the user's configuration file.
        if let Some(digest) = extra_digest {
            manifest["extra_digest"] = json!(digest);
        }
        row.manifest = manifest;
        row.scope.selection_revision = crate::attachments::qualify_prepared_with_outputs(
            tx,
            attempt_attachments,
            &mut row.outputs,
        )
        .map_err(crate::storage::StorageError::from)?;
        Ok(true)
    }

    pub(super) fn link_attempt_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        attempt_id: &str,
        attempt_attachments: &crate::attachments::PreparedAttachments,
    ) -> Result<(), crate::storage::StorageError> {
        for event in &self.events {
            tx.execute("UPDATE delivery SET included_attempt_id=?3 WHERE event_id=?1 AND recipient_id=?2 AND state='pending'",params![event,self.run,attempt_id])?;
        }
        crate::attachments::record_prepared_tx(tx, attempt_attachments, attempt_id)
            .map_err(crate::storage::StorageError::from)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod instruction_header_tests {
    use super::*;

    #[test]
    fn instruction_header_is_one_safe_line_and_body_bytes_are_unchanged() {
        let source = "/synthetic/role\"\\\n\r\t\u{007f}\u{0085}\u{2028}\u{2029}.md";
        let body = "unchanged 日本語\r\n\nsecond line\u{0001}";
        for body in [body, ""] {
            let message = instruction_message(std::path::Path::new(source), body).unwrap();
            let (header, actual) = message.split_once('\n').unwrap();
            assert_eq!(actual.as_bytes(), body.as_bytes());
            assert!(
                !header
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
            );
            let metadata = header.strip_prefix("Working instructions from ").unwrap();
            let path = serde_json::Deserializer::from_str(metadata)
                .into_iter::<String>()
                .next()
                .expect("header has a source path")
                .expect("header path is a JSON string");
            assert_eq!(path, source);
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod extra_instruction_request_tests {
    use super::*;
    #[tokio::test]
    async fn extra_instructions_keep_global_prefix_separate_from_thread_role_and_stable() {
        use crate::instructions::{InstructionLoader, static_layers};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("AGENTS.md");
        let client = root.path().join("client.md");
        let common = root.path().join("common.md");
        std::fs::write(&client, "client marker").unwrap();
        std::fs::write(&common, "common marker").unwrap();
        let loader = InstructionLoader::new(&crate::config::Config::default());
        for role in ["thread role", "different role"] {
            std::fs::write(&path, role).unwrap();
            let (head, _) = loader
                .prepare_head(
                    root.path().into(),
                    path.clone(),
                    true,
                    static_layers(&[client.clone(), common.clone()]),
                    vec![],
                    CORE_PREAMBLE,
                )
                .await
                .unwrap();
            let items = leading_items(&path, Some(&head), Some(CORE_PREAMBLE)).unwrap();
            let position = |marker: &str| {
                items
                    .iter()
                    .position(|item| {
                        item["role"] == "developer"
                            && item["content"][0]["text"]
                                .as_str()
                                .is_some_and(|text| text.contains(marker))
                    })
                    .unwrap()
            };
            assert!(position("client marker") < position("common marker"));
            assert!(position("common marker") < position(role));
            // An agent grant carries exactly the model's leading texts (#715).
            let texts = items
                .iter()
                .map(|item| item["content"][0]["text"].as_str().unwrap())
                .chain(["handoff line"])
                .collect::<Vec<_>>();
            assert_eq!(
                agent_instructions(&path, Some(&head), Some("handoff line")).unwrap(),
                Some(texts.join("\n\n"))
            );
            assert!(texts[1].starts_with("Working instructions from "));
        }
        assert_eq!(agent_instructions(&path, None, None).unwrap(), None);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod last_saved_context_tests {
    use super::*;
    use rusqlite::Connection;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=ON;
             INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
             VALUES ('main','/','','p','m','now'),('fork','/','','p','m','now');",
        )
        .unwrap();
        db
    }

    fn assert_projection(db: &Connection) {
        for (lhs, rhs) in [("actual", "expected"), ("expected", "actual")] {
            let difference: bool = db
                .query_row(
                    &format!(
                        "WITH actual AS (SELECT thread_id,ordinal,node_id FROM thread_path_context),
                              expected AS (SELECT p.thread_id,p.ordinal,p.node_id FROM thread_path p
                                           JOIN node n ON n.id=p.node_id WHERE n.kind='context')
                         SELECT EXISTS(SELECT * FROM {lhs} EXCEPT SELECT * FROM {rhs})"
                    ),
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!difference, "{lhs} has rows missing from {rhs}");
        }
    }

    #[test]
    fn selected_context_projection_tracks_path_writes_atomically() {
        let db = fixture();
        db.execute_batch(
            "INSERT INTO node(id,kind,created_at,payload_json) VALUES
             ('early','context','now','1'),('late','context','now','2'),
             ('edit','user','now','{}'),('summary','summary','now','{}'),
             ('result','tool_result','now','{}');",
        )
        .unwrap();
        let saved = |db, thread| last_saved_context(db, thread).unwrap();
        for (write, main, fork) in [
            (
                // Append.
                "INSERT INTO thread_path VALUES ('main',0,'early'),('main',1,'late')",
                Some(json!(2)),
                None,
            ),
            (
                // Fork copies the selected prefix.
                "INSERT INTO thread_path SELECT 'fork',ordinal,node_id FROM thread_path
                 WHERE thread_id='main' AND ordinal<=1 ORDER BY ordinal",
                Some(json!(2)),
                Some(json!(2)),
            ),
            (
                // Rewind replaces the selected path with a shorter prefix.
                "DELETE FROM thread_path WHERE thread_id='main';
                 INSERT INTO thread_path VALUES ('main',0,'early')",
                Some(json!(1)),
                Some(json!(2)),
            ),
            (
                // Edit replaces a node while keeping the shared context prefix.
                "DELETE FROM thread_path WHERE thread_id='fork';
                 INSERT INTO thread_path VALUES ('fork',0,'early'),('fork',1,'edit')",
                Some(json!(1)),
                Some(json!(1)),
            ),
            (
                // Compaction replaces a range and rebases the retained context.
                "DELETE FROM thread_path WHERE thread_id='main';
                 INSERT INTO thread_path VALUES ('main',0,'summary'),('main',1,'early'),('main',2,'late')",
                Some(json!(2)),
                Some(json!(1)),
            ),
            (
                // Recovery shifts the suffix temporarily, inserts a result, then settles the ordinals.
                "UPDATE thread_path SET ordinal=ordinal+10 WHERE thread_id='main' AND ordinal>=1;
                 INSERT INTO thread_path VALUES ('main',1,'result');
                 UPDATE thread_path SET ordinal=ordinal-9 WHERE thread_id='main' AND ordinal>=11",
                Some(json!(2)),
                Some(json!(1)),
            ),
            (
                "UPDATE node SET deleted_reason='synthetic' WHERE id='late'",
                Some(json!(1)),
                Some(json!(1)),
            ),
            (
                "UPDATE node SET payload_json=NULL WHERE id='early'",
                None,
                None,
            ),
        ] {
            let tx = db.unchecked_transaction().unwrap();
            tx.execute_batch(write).unwrap();
            assert_projection(&tx);
            assert_eq!(saved(&tx, "main"), main);
            assert_eq!(saved(&tx, "fork"), fork);
            tx.commit().unwrap();
        }
        let tx = db.unchecked_transaction().unwrap();
        tx.execute_batch("DELETE FROM thread_path WHERE thread_id='main'")
            .unwrap();
        assert_projection(&tx);
        tx.rollback().unwrap();
        assert_projection(&db);
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM thread_path WHERE thread_id='main'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            4
        );
    }

    fn vm_work(db: &Connection) -> usize {
        let steps = Arc::new(AtomicUsize::new(0));
        let counted = steps.clone();
        db.progress_handler(
            1,
            Some(move || {
                counted.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        let saved = last_saved_context(db, "main");
        db.progress_handler(0, None::<fn() -> bool>).unwrap();
        assert_eq!(saved.unwrap(), Some(json!(1)));
        steps.load(Ordering::Relaxed)
    }

    #[test]
    fn last_saved_context_work_does_not_grow_with_history_or_other_threads() {
        let db = fixture();
        db.execute_batch(
            "INSERT INTO node(id,kind,created_at,payload_json,deleted_reason) VALUES
             ('early','context','now','1',NULL),('late','context','now','2','synthetic');
             INSERT INTO thread_path VALUES ('main',0,'early'),('main',1,'late');",
        )
        .unwrap();
        let populate = |from, to| {
            db.execute_batch(&format!(
                "WITH RECURSIVE seq(i) AS (VALUES({from}) UNION ALL SELECT i+1 FROM seq WHERE i<{to})
                 INSERT INTO node(id,kind,created_at,payload_json)
                 SELECT 'main-'||i,'assistant','now','{{}}' FROM seq UNION ALL
                 SELECT 'ctx-'||i,'context','now','{{}}' FROM seq;
                 WITH RECURSIVE seq(i) AS (VALUES({from}) UNION ALL SELECT i+1 FROM seq WHERE i<{to})
                 INSERT INTO thread_path SELECT 'main',i,'main-'||i FROM seq UNION ALL
                 SELECT 'fork',i,'ctx-'||i FROM seq;"
            ))
            .unwrap();
        };
        populate(2, 9);
        let short = vm_work(&db);
        populate(10, 9_999);
        let long = vm_work(&db);
        assert!(
            short > 0 && long > 0 && long <= short * 2,
            "VM work grew from {short} to {long}"
        );
    }
}
