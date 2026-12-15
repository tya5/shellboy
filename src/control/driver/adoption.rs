//! Completed response adoption and its existing post-commit effects.
use super::*;
pub(super) struct DelegatedFinish {
    pub(super) operation: String,
    pub(super) reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
    pub(super) session_started_fresh: bool,
    pub(super) had_continuity: bool,
    pub(super) backend_session: Option<crate::config::AgentSession>,
}

/// An external tool observation has no native shell execution identity.
#[derive(Clone, serde::Serialize)]
pub(super) struct DelegatedToolResult {
    pub(super) call_id: String,
    pub(super) output: String,
}

// The public row is rebuilt once, from the actual publication order rather
// than the terminal part array. Only the final painted part can extend this
// prefix without shifting a byte the reader has already painted.
fn reconcile_published_parts(
    output: &mut Vec<Value>,
    captured: &[super::super::change_clock::PublishedPart],
    epoch: i64,
) -> Option<Value> {
    use super::super::change_clock::admitted_prefix;
    if captured.is_empty() {
        return None;
    }
    let mut text: String = captured.iter().map(|part| part.text.as_str()).collect();
    let (_, charged) = admitted_prefix(&text, usize::MAX);
    let overhead = super::adopted_reply_payload("", epoch).to_string().len();
    let room = crate::history::items::NODE_SOURCE_BYTES - overhead - charged;
    for (ordinal, capture) in captured.iter().enumerate() {
        let matched = output.iter().enumerate().find_map(|(position, item)| {
            if item["type"] != "message" || item["role"] != "assistant" {
                return None;
            }
            let index =
                item["content"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .find_map(|(index, part)| {
                        (model::public_reply_part(part).is_some()
                            && capture.item.matches(position, index, item, part))
                        .then_some(index)
                    })?;
            Some((position, index))
        });
        let Some((position, index)) = matched else {
            continue;
        };
        let part = &mut output[position]["content"][index];
        let field = if part["type"] == "refusal" {
            "refusal"
        } else {
            "text"
        };
        let terminal = model::public_reply_part(part).expect("matched public part");
        let suffix = terminal.strip_prefix(&capture.text).unwrap_or_default();
        let end = if ordinal + 1 == captured.len() {
            let (end, _) = admitted_prefix(suffix, room);
            text.push_str(&suffix[..end]);
            end
        } else {
            0
        };
        part[field] = json!(&suffix[end..]);
    }
    // Retain nonempty terminal parts and non-text parts. Fully represented
    // text does not appear a second time in selected History.
    for item in output
        .iter_mut()
        .filter(|item| item["type"] == "message" && item["role"] == "assistant")
    {
        if let Some(parts) = item.get_mut("content").and_then(Value::as_array_mut) {
            parts.retain(|part| model::public_reply_part(part) != Some(""));
        }
    }
    output.retain(|item| {
        !(item["type"] == "message"
            && item["role"] == "assistant"
            && item["content"].as_array().is_some_and(Vec::is_empty))
    });
    Some(super::adopted_reply_payload(&text, epoch))
}

fn strip_item_provenance(output: &mut [Value]) {
    for item in output {
        if let Some(parts) = item.get_mut("content").and_then(Value::as_array_mut) {
            for part in parts.iter_mut().filter_map(Value::as_object_mut) {
                part.remove("messages_block_index");
                part.remove("chat_segment");
            }
        }
    }
}

#[derive(Default)]
enum AppendCut {
    #[default]
    None,
    One(history::SelectedAppend),
    Multiple,
}

struct AdoptionAppends<'a, 'db> {
    tx: &'a rusqlite::Transaction<'db>,
    current: &'a Snapshot,
    cut: AppendCut,
}

impl AdoptionAppends<'_, '_> {
    fn append(
        &mut self,
        node: &str,
        kind: &str,
        payload: &Value,
    ) -> Result<(), crate::storage::StorageError> {
        let append = history::append_node_with_cut(
            self.tx,
            &self.current.thread,
            node,
            Some(&self.current.turn),
            kind,
            payload,
            &now(),
        )?;
        self.cut = match self.cut {
            AppendCut::None => AppendCut::One(append),
            _ => AppendCut::Multiple,
        };
        Ok(())
    }

    fn single(self) -> Option<history::SelectedAppend> {
        match self.cut {
            AppendCut::One(append) => Some(append),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct OpenDelegatedTools {
    pub(super) group: String,
    pub(super) node: String,
}

fn delegated_payload(items: &[Value], epoch: i64, group: Option<&str>) -> Value {
    json!({"output":items,"reasoning_epoch":epoch,"group_id":group,"delegated_step":true})
}

fn revise_delegated_node(
    tx: &rusqlite::Transaction<'_>,
    node: &str,
    payload: &Value,
) -> rusqlite::Result<()> {
    let body = payload.to_string();
    tx.execute("UPDATE node SET payload_json=?2,payload_bytes=?3,body_hash=?4,payload_revision=payload_revision+1 WHERE id=?1",
        params![node,body,body.len() as i64,crate::digest::sha256_hex(body.as_bytes())])?;
    Ok(())
}

async fn delegated_group_write(
    control: &Control,
    current: &Snapshot,
    write: impl FnOnce(
        &mut AdoptionAppends<'_, '_>,
    ) -> Result<Option<String>, crate::storage::StorageError>
    + Send
    + 'static,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let clock = control.change_clock.clone();
    let saved = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let mut appends = AdoptionAppends {
                tx: &tx,
                current: &current,
                cut: AppendCut::default(),
            };
            let Some(node) = write(&mut appends)? else {
                return Ok(false);
            };
            let append = appends.single();
            tx.commit()?;
            super::publish_saved_tail(&clock, db, &current.thread, &node, append, None, false);
            Ok(true)
        })
        .await
        .map_err(storage_error)?;
    if saved {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

pub(super) async fn publish_delegated_call(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    open: OpenDelegatedTools,
    items: Vec<Value>,
    first: bool,
) -> Result<bool, ApiError> {
    let attempt = attempt.to_owned();
    delegated_group_write(control, current, move |appends| {
        let (tx, current) = (appends.tx, appends.current);
        if !delegated_attempt_live(tx, current, &attempt)? { return Ok(None); }
        let item = items.last().expect("validated tool call");
        // Interleaved commentary stays with the step until settlement.
        let calls: Vec<_> = items.iter().filter(|item| item["type"] == "function_call").cloned().collect();
        let payload = delegated_payload(&calls, current.epoch, Some(&open.group));
        if first {
            appends.append(&open.node, "assistant_response", &payload)?;
            tx.execute("UPDATE node SET cwd=?2 WHERE id=?1", params![open.node,current.cwd.to_string_lossy()])?;
            tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES(?1,?2,?3,'running',?4)", params![open.group,attempt,current.turn,now()])?;
        } else {
            revise_delegated_node(tx, &open.node, &payload)?;
        }
        let call_ordinal = calls.len() - 1;
        tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state) VALUES(?1,?2,?3,?4,?5,'running')",
            params![open.group,item["call_id"].as_str(),call_ordinal as i64,item["name"].as_str(),item["arguments"].as_str()])?;
        let ordinal: i64 = if first {
            tx.query_row("SELECT COALESCE(MAX(ordinal)+1,0) FROM output_item WHERE attempt_id=?1", [&attempt], |row| row.get(0))?
        } else {
            tx.query_row("SELECT MIN(ordinal) FROM output_item WHERE attempt_id=?1 AND node_id=?2", params![attempt,open.node], |row| row.get::<_,i64>(0))? + items.len() as i64 - 1
        };
        tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id) VALUES(?1,?2,'function_call','completed',?3,?4)", params![attempt,ordinal,item.to_string(),open.node])?;
        Ok(Some(open.node))
    }).await
}

fn delegated_attempt_live(
    tx: &rusqlite::Transaction<'_>,
    current: &Snapshot,
    attempt: &str,
) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM model_attempt a JOIN turn t ON t.id=a.turn_id
         JOIN run r ON r.id=t.run_id WHERE a.id=?1 AND a.turn_id=?2 AND a.generation=?3
         AND a.state='inflight' AND t.state='running' AND t.generation=a.generation
         AND t.interrupt_requested_at IS NULL AND r.state='live')",
        params![attempt, current.turn, current.generation],
        |row| row.get(0),
    )
}

fn close_delegated_tools(
    index: &crate::index::IndexService,
    group: &str,
    results: &[DelegatedToolResult],
    approvals: &std::collections::BTreeMap<String, shellboy_protocol::agent::PolicyDecision>,
    interrupted: bool,
    appends: &mut AdoptionAppends<'_, '_>,
) -> Result<(), crate::storage::StorageError> {
    let tx = appends.tx;
    let calls = tx
        .prepare("SELECT call_id FROM tool_call WHERE group_id=?1 ORDER BY ordinal")?
        .query_map([group], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_call = results
        .iter()
        .map(|result| (result.call_id.as_str(), result.output.as_str()))
        .collect::<std::collections::HashMap<_, _>>();
    let uncertain = json!({"status":"interrupted","reason":"agent_tool_interrupted","result_uncertain":true,"output_complete":false}).to_string();
    for call in calls {
        let (status, output) = match by_call.remove(call.as_str()) {
            Some(output) => ("completed", output),
            None if interrupted => ("interrupted", uncertain.as_str()),
            None => {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "Delegated tool result is missing",
                )
                .into());
            }
        };
        let node = id();
        let mut payload = json!({"item":{"type":"function_call_output","call_id":call,"output":output},"group_id":group});
        if let Some(decision) = approvals.get(&call) {
            payload["policy_decision"] = json!(decision);
        }
        appends.append(&node, "tool_result", &payload)?;
        tx.execute(
            "INSERT INTO tool_result(group_id,call_id,node_id,status) VALUES(?1,?2,?3,?4)",
            params![group, call, node, status],
        )?;
        state::complete_tool_call(tx, group, &call)?;
        index
            .authorize_new_tx(tx, &[node])
            .map_err(crate::storage::StorageError::from)?;
    }
    tx.execute(
        "UPDATE tool_group SET state='completed' WHERE id=?1 AND state='running'",
        [group],
    )?;
    Ok(())
}

pub(super) async fn interrupt_delegated_tools(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    step: DelegatedStep,
) -> Result<(), ApiError> {
    let Some(open) = step.open else {
        return Ok(());
    };
    let attempt = attempt.to_owned();
    let index = control.index.clone();
    delegated_group_write(control, current, move |appends| {
        let owns: bool = appends.tx.query_row("SELECT EXISTS(SELECT 1 FROM tool_group WHERE id=?1 AND attempt_id=?2 AND turn_id=?3 AND state='running')", params![open.group,attempt,appends.current.turn], |r| r.get(0))?;
        if !owns { return Ok(None); }
        close_delegated_tools(&index, &open.group, &step.results, &step.approvals, true, appends)?;
        index.authorize_new_tx(appends.tx, std::slice::from_ref(&open.node)).map_err(crate::storage::StorageError::from)?;
        Ok(Some(open.node))
    }).await?;
    Ok(())
}

/// The driver passes only a closed text block or a complete set of tool calls
/// and results. Closing a step never completes its attempt or Turn.
pub(super) struct DelegatedStep {
    pub(super) open: Option<OpenDelegatedTools>,
    pub(super) items: Vec<Value>,
    pub(super) results: Vec<DelegatedToolResult>,
    pub(super) approvals:
        std::collections::BTreeMap<String, shellboy_protocol::agent::PolicyDecision>,
    pub(super) positioned: bool,
    pub(super) attachments: Option<Arc<crate::attachments::PreparedAttachments>>,
}

pub(super) async fn settle_delegated_step(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    step: DelegatedStep,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let index = control.index.clone();
    let clock = control.change_clock.clone();
    let saved = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        if !delegated_attempt_live(&tx, &current, &attempt)? { return Ok(false); }
        let settlement = if step.positioned {
            let Some(settlement) = clock.seal_reply(&current.thread, Some(&attempt), Some(&current.run), Some(&current.turn)) else { return Ok(false); };
            Some(settlement)
        } else { None };
        let node = step.open.as_ref().map(|open| open.node.clone()).unwrap_or_else(|| settlement.as_ref().map_or_else(id, |settlement| settlement.node.clone()));
        let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
        if let Some(prepared) = &step.attachments {
            crate::attachments::acknowledge_delegated_step_tx(&tx, prepared, &attempt)
                .map_err(crate::storage::StorageError::from)?;
            for notice in &prepared.sent_suffix { appends.append(&id(), "event", notice)?; }
        }
        let payload = delegated_payload(&step.items, current.epoch, step.open.as_ref().map(|open| open.group.as_str()));
        let start: i64 = if let Some(open) = &step.open {
            revise_delegated_node(&tx, &node, &payload)?;
            close_delegated_tools(&index, &open.group, &step.results, &step.approvals, false, &mut appends)?;
            tx.query_row("SELECT MIN(ordinal) FROM output_item WHERE attempt_id=?1 AND node_id=?2", params![attempt,node], |r| r.get(0))?
        } else {
            appends.append(&node, "assistant_response", &payload)?;
            tx.execute("UPDATE node SET cwd=?2 WHERE id=?1", params![node,current.cwd.to_string_lossy()])?;
            tx.query_row("SELECT COALESCE(MAX(ordinal)+1,0) FROM output_item WHERE attempt_id=?1", [&attempt], |r| r.get(0))?
        };
        for (ordinal, item) in (start..).zip(&step.items) {
            if step.open.is_some() && item["type"] == "function_call" { continue; }
            tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id) VALUES(?1,?2,?3,'completed',?4,?5)",
                params![attempt,ordinal,item["type"].as_str(),item.to_string(),node])?;
        }
        index.authorize_new_tx(&tx, std::slice::from_ref(&node)).map_err(crate::storage::StorageError::from)?;
        let append = appends.single();
        tx.commit()?;
        super::publish_saved_tail(&clock, db, &current.thread, &node, append,
            settlement.as_ref().map(|_| crate::control::change_clock::SavedReplyEnd {
                attempt: &attempt, outcome: shellboy_protocol::event_reply::EventAttemptOutcome::Adopted, output_limit: None,
            }), false);
        Ok(true)
    }).await.map_err(storage_error)?;
    if saved {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

pub(super) async fn finish_delegated_steps(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    finish: DelegatedFinish,
    raw: Value,
    prepared: Option<Arc<crate::attachments::PreparedAttachments>>,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let clock = control.change_clock.clone();
    let wakes = control.waits.keyed.clone();
    let saved = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        if !live_outcome_generation(&tx, &current)? { return Ok(false); }
        let digest = crate::digest::sha256_hex(json!({"response":raw,"backend_session":finish.backend_session,"selection":finish.reported_selection,"fresh":finish.session_started_fresh}).to_string());
        if tx.execute("UPDATE model_attempt SET input_manifest_json=json_set(input_manifest_json,'$.agent_finish',json_object('operation',?5,'digest',?6)) WHERE id=?1 AND thread_id=?2 AND turn_id=?3 AND generation=?4 AND state='inflight'", params![attempt,current.thread,current.turn,current.generation,finish.operation,digest])? != 1 { return Ok(false); }
        model::request_path::complete_delegated_attempt(&tx, &attempt, &raw, &now())?;
        model::request_path::save_reported_selection(&tx, &attempt, finish.reported_selection.as_ref())?;
        if state::adopt_attempt(&tx, &attempt)? != state::AttemptTransition::Applied { return Ok(false); }
        if let Some(session) = &finish.backend_session {
            tx.execute("UPDATE thread SET backend_session=?2 WHERE id=?1 AND profile_id=?3 AND reasoning_epoch=?4 AND deleted_at IS NULL",params![current.thread,session.encode(),current.profile,current.epoch])?;
        }
        let answer: Option<String> = tx.query_row("SELECT p.node_id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.turn_id=?2 AND json_extract(n.payload_json,'$.delegated_step')=1 ORDER BY p.ordinal DESC LIMIT 1", params![current.thread,current.turn], |r|r.get(0)).optional()?;
        let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
        if finish.session_started_fresh && finish.had_continuity {
            appends.append(&id(), "event", &json!({"kind":"agent_session_started_fresh"}))?;
        }
        for receipt in &current.receipts { tx.execute("UPDATE receipt SET state='applied',updated_at=?2 WHERE id=?1 AND state='accepted'",params![receipt,now()])?; }
        for event in &current.events { crate::control::message_delivery::settle_notification_tx(&tx,event,&current.run,Some(&attempt))?; }
        let completed = if let Some(answer) = &answer {
            state::complete_answer_turn(&tx, &current.turn, answer)?
        } else {
            tx.execute("UPDATE turn SET state='completed',ended_at=?2 WHERE id=?1 AND state='running' AND NOT EXISTS(SELECT 1 FROM receipt WHERE turn_id=?1 AND state='accepted')", params![current.turn,now()])? == 1
        };
        if let Some(prepared) = &prepared {
            crate::attachments::mark_success_tx(&tx,prepared,&attempt).map_err(crate::storage::StorageError::from)?;
            for notice in &prepared.sent_suffix { appends.append(&id(), "event", notice)?; }
        }
        let released = completed && crate::control::revisit::release_held_tx(
            &tx, &current.thread, &current.run, &now(), crate::control::message_delivery::AGENT_TURN_END,
        )?.is_some();
        let append = appends.single();
        clock.commit_terminal_attempt(tx, &current.thread, &attempt)?;
        super::publish_saved_tail(&clock,db,&current.thread,answer.as_deref().unwrap_or(""),append,Some(crate::control::change_clock::SavedReplyEnd { attempt: &attempt, outcome: shellboy_protocol::event_reply::EventAttemptOutcome::Adopted, output_limit: None }),completed);
        use crate::control::wait::wakes::Key;
        if completed { wakes.publish([Key::Turn(current.turn)]); }
        if released || !current.receipts.is_empty() { wakes.publish([Key::CallerInput(current.thread)]); }
        Ok(true)
    }).await.map_err(storage_error)?;
    if saved {
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

pub(super) async fn adopt_response(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    attempt: &str,
    response: &model::ModelResponse,
    prepared: Arc<crate::attachments::PreparedAttachments>,
    group_id: Option<String>,
    partial_attempts: Vec<String>,
) -> Result<bool, ApiError> {
    let current = snapshot.clone();
    let stream_observation = response.stream_observation.as_ref().map(|observation| {
        json!({
            "classification":"stream_difference",
            "attempt_id":attempt,
            "differences":observation.differences,
            "delta_differences":observation.delta_differences,
            "total_differences":observation.total_differences,
            "partial_text":observation.partial_text,
            "partial_reasoning":observation.partial_reasoning,
            "completed_items":observation.completed_items,
            "raw_response":response.raw,
        })
    });
    let mut output = response.output.clone();
    let output_limit = response.output_limit.clone();
    let is_output_limited = output_limit.is_some();
    let end_limit = output_limit.clone();
    let attempt_id = attempt.to_owned();
    let index = control.index.clone();
    let successful_attachments = prepared;
    use shellboy_protocol::event_reply::EventAttemptOutcome;
    let reply_clock = control.change_clock.clone();
    let wait_wakes = control.waits.keyed.clone();
    let adoption=control.store.database.call(move|db|{
            let tx=db.transaction()?;
            let live:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id WHERE u.id=?1 AND u.generation=?2 AND r.state='live' AND u.state='running')",params![current.turn,current.generation],|r|r.get(0))?;
            if !live {
                let rejected = reject_adoption(&tx,&current,&attempt_id)?;
                let kept = if rejected {
                    reply_clock.keep_commentary(&tx, &current.thread, Some(&attempt_id), Some(&current.run), Some(&current.turn))?
                } else { None };
                tx.commit()?;
                if let Some(kept) = kept { reply_clock.publish_terminal(db, [current.thread.as_str()], None, None, vec![], None, &[kept], None, end_limit); }
                return Ok(rejected.then_some(EventAttemptOutcome::NotAdopted));
            }
            let Some(settlement) = reply_clock.seal_reply(&current.thread, Some(&attempt_id), Some(&current.run), Some(&current.turn)) else {
                let rejected = reject_adoption(&tx, &current, &attempt_id)?;
                tx.commit()?;
                return Ok(rejected.then_some(EventAttemptOutcome::NotAdopted));
            };
            let node = settlement.node.clone();
            if crate::control::state::adopt_attempt(&tx, &attempt_id)?
                != crate::control::state::AttemptTransition::Applied {
                return Ok(None);
            }
            let reserved = reconcile_published_parts(&mut output, &settlement.parts, current.epoch);
            strip_item_provenance(&mut output);
            save_partial_attempts(&tx,&current,&partial_attempts)?;
            let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
            // The sent context suffix becomes selected only after successful adoption.
            for notice in &successful_attachments.sent_suffix {
                appends.append(&id(), "event", notice)?;
            }
            let mut nodes = Vec::new();
            if let Some(payload) = &reserved {
                appends.append(&node, "assistant_response", payload)?;
                tx.execute("UPDATE node SET cwd=?2 WHERE id=?1",params![node,current.cwd.to_string_lossy()])?;
                nodes.push(node.clone());
            }
            let starts: Vec<_> = std::iter::once(0).chain(reserved.iter().flat_map(|_| {
                output.iter().enumerate().skip(1).filter_map(|(i, item)| {
                    item["content"].as_array().is_some_and(|parts| parts.iter().any(|part| model::public_reply_part(part).is_some())).then_some(i)
                })
            })).collect();
            if reserved.is_none() || !output.is_empty() {
                for (index, start) in starts.iter().copied().enumerate() {
                    let node = if nodes.is_empty() { node.clone() } else { id() };
                    let items = &output[start..starts.get(index + 1).copied().unwrap_or(output.len())];
                    let group = group_id.as_ref().filter(|_| items.iter().any(|item| item["type"] == "function_call"));
                    let payload = json!({"output":items,"reasoning_epoch":current.epoch,"group_id":group});
                    appends.append(&node, "assistant_response", &payload)?;
                    tx.execute("UPDATE node SET cwd=?2 WHERE id=?1",params![node,current.cwd.to_string_lossy()])?;
                    for (ordinal,item) in (start..).zip(items) {
                        tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_id,item_type,phase,status,payload_json,node_id)VALUES(?1,?2,?3,?4,?5,'completed',?6,?7)",params![attempt_id,ordinal as i64,item.get("id").and_then(Value::as_str),item.get("type").and_then(Value::as_str).unwrap_or("unknown"),item.get("phase").and_then(Value::as_str),item.to_string(),node])?;
                    }
                    nodes.push(node);
                }
            }
            let answer_node = nodes.last().expect("at least the reserved row");
            if is_output_limited {
                tx.execute("UPDATE node SET output_limit_attempt_id=?2 WHERE id=?1",params![answer_node,attempt_id])?;
            }
            index.authorize_new_tx(&tx,&nodes).map_err(crate::storage::StorageError::from)?;
            // Same commit/root-revision boundary as the selected answer. This
            // received source remains outside thread_path and model replay.
            if let Some(body) = &stream_observation {
                let body = body.to_string();
                tx.execute("INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES(?1,?2,'model_stream_observation',?3,?4,?5)",params![id(),current.turn,now(),body,body.len() as i64])?;
            }
            for receipt in &current.receipts{tx.execute("UPDATE receipt SET state='applied',updated_at=?2 WHERE id=?1 AND state='accepted'",params![receipt,now()])?;}
            for event in &current.events{crate::control::message_delivery::settle_notification_tx(&tx,event,&current.run,Some(&attempt_id))?;}
            let completed = if let Some(group)=&group_id {
                tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES(?1,?2,?3,'running',?4)",params![group,attempt_id,current.turn,now()])?;
                for (ordinal,item)in output.iter().filter(|v|v.get("type").and_then(Value::as_str)==Some("function_call")).enumerate(){tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state)VALUES(?1,?2,?3,'shell',?4,'pending')",params![group,item["call_id"].as_str().unwrap_or(""),ordinal as i64,item["arguments"].as_str().unwrap_or("{}")])?;}
                false
            }else{
                crate::control::state::complete_answer_turn(&tx, &current.turn, answer_node)?
            };
            crate::attachments::mark_success_tx(&tx,&successful_attachments,&attempt_id).map_err(crate::storage::StorageError::from)?;
            let append = appends.single();
            reply_clock.commit_terminal_attempt(tx, &current.thread, &attempt_id)?;
            super::publish_saved_tail(&reply_clock, db, &current.thread, &node, append, Some(
                crate::control::change_clock::SavedReplyEnd { attempt: &attempt_id, outcome: EventAttemptOutcome::Adopted, output_limit: end_limit }
            ), completed);
            use crate::control::wait::wakes::Key;
            if completed { wait_wakes.publish([Key::Turn(current.turn)]); }
            if !current.receipts.is_empty() { wait_wakes.publish([Key::CallerInput(current.thread)]); }
            Ok(Some(EventAttemptOutcome::Adopted))
        }).await.map_err(storage_error)?;
    control.index.wake();
    if adoption == Some(EventAttemptOutcome::Adopted) {
        control.notify_thread_changed(&snapshot.thread, false);
    } else {
        control.changed(&snapshot.thread);
    }

    Ok(adoption == Some(EventAttemptOutcome::Adopted))
}
