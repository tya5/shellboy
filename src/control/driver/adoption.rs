//! Completed response adoption and its existing post-commit effects.
use super::*;
pub(super) async fn adopt_response(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    attempt: &str,
    response: &model::ModelResponse,
    prepared: Arc<crate::attachments::PreparedAttachments>,
    group: Option<String>,
    partial_attempts: Vec<String>,
) -> Result<bool, ApiError> {
    adopt_answer(
        control,
        snapshot,
        attempt,
        response,
        prepared,
        AdoptionEffects {
            group,
            partial_attempts,
            delegated: None,
        },
    )
    .await
}

pub(super) struct AdoptionEffects {
    pub(super) group: Option<String>,
    pub(super) partial_attempts: Vec<String>,
    pub(super) delegated: Option<DelegatedFinish>,
}

pub(super) struct DelegatedFinish {
    pub(super) operation: String,
    pub(super) reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
    pub(super) session_started_fresh: bool,
    pub(super) had_continuity: bool,
    pub(super) backend_session: Option<crate::config::AgentSession>,
    pub(super) tool_results: Vec<DelegatedToolResult>,
    pub(super) tool_approvals:
        std::collections::BTreeMap<String, shellboy_protocol::agent::PolicyDecision>,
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

fn save_delegated_tools(
    index: &crate::index::IndexService,
    attempt: &str,
    group: &str,
    output: &[Value],
    results: &[DelegatedToolResult],
    approvals: &std::collections::BTreeMap<String, shellboy_protocol::agent::PolicyDecision>,
    appends: &mut AdoptionAppends<'_, '_>,
) -> Result<(), crate::storage::StorageError> {
    let tx = appends.tx;
    let current = appends.current;
    let mut by_call = results
        .iter()
        .map(|result| (result.call_id.as_str(), result))
        .collect::<std::collections::HashMap<_, _>>();
    let mismatch = || {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "Delegated tool calls and results do not match",
        )
    };
    if by_call.len() != results.len() {
        return Err(mismatch().into());
    }
    tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES(?1,?2,?3,'completed',?4)", params![group,attempt,current.turn,now()])?;
    for (ordinal, item) in output
        .iter()
        .filter(|item| item["type"] == "function_call")
        .enumerate()
    {
        let call = item["call_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(mismatch)?;
        let name = item["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(mismatch)?;
        let arguments = item["arguments"].as_str().ok_or_else(mismatch)?;
        let result = by_call.remove(call).ok_or_else(mismatch)?;
        let node = id();
        tx.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state) VALUES(?1,?2,?3,?4,?5,'completed')", params![group,call,ordinal as i64,name,arguments])?;
        let mut payload = json!({"item":{"type":"function_call_output","call_id":call,"output":result.output},"group_id":group});
        if let Some(decision) = approvals.get(call) {
            payload["policy_decision"] = json!(decision);
        }
        appends.append(&node, "tool_result", &payload)?;
        tx.execute(
            "INSERT INTO tool_result(group_id,call_id,node_id,status) VALUES(?1,?2,?3,'completed')",
            params![group, call, node],
        )?;
        index
            .authorize_new_tx(tx, &[node])
            .map_err(crate::storage::StorageError::from)?;
    }
    if !by_call.is_empty() {
        return Err(mismatch().into());
    }
    Ok(())
}

/// The driver passes only a closed text block or a complete set of tool calls
/// and results. Closing a step never completes its attempt or Turn.
pub(super) struct DelegatedStep {
    pub(super) items: Vec<Value>,
    pub(super) results: Vec<DelegatedToolResult>,
    pub(super) approvals:
        std::collections::BTreeMap<String, shellboy_protocol::agent::PolicyDecision>,
    pub(super) appends: std::collections::HashMap<String, String>,
    pub(super) positioned: bool,
    pub(super) notices: Vec<Value>,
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
        let admitted: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM model_attempt a JOIN turn t ON t.id=a.turn_id
             JOIN run r ON r.id=t.run_id WHERE a.id=?1 AND a.turn_id=?2 AND a.generation=?3
             AND a.state='inflight' AND t.state='running' AND t.generation=a.generation
             AND t.interrupt_requested_at IS NULL AND r.state='live')",
            params![attempt, current.turn, current.generation], |row| row.get(0),
        )?;
        if !admitted { return Ok(false); }
        let settlement = if step.positioned {
            let Some(settlement) = clock.seal_reply(&current.thread, Some(&attempt), Some(&current.run), Some(&current.turn)) else { return Ok(false); };
            Some(settlement)
        } else { None };
        let node = settlement.as_ref().map_or_else(id, |settlement| settlement.node.clone());
        let group = (!step.results.is_empty()).then(id);
        let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
        for notice in &step.notices { appends.append(&id(), "event", notice)?; }
        appends.append(&node, "assistant_response", &json!({
            "output": step.items, "reasoning_epoch": current.epoch, "group_id": group,
            "agent_step_appends": step.appends,
        }))?;
        tx.execute("UPDATE node SET cwd=?2 WHERE id=?1", params![node,current.cwd.to_string_lossy()])?;
        let start: i64 = tx.query_row("SELECT COALESCE(MAX(ordinal)+1,0) FROM output_item WHERE attempt_id=?1", [&attempt], |row| row.get(0))?;
        for (ordinal, item) in (start..).zip(&step.items) {
            tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id) VALUES(?1,?2,?3,'completed',?4,?5)",
                params![attempt,ordinal,item["type"].as_str(),item.to_string(),node])?;
        }
        if let Some(group) = group {
            save_delegated_tools(&index, &attempt, &group, &step.items, &step.results, &step.approvals, &mut appends)?;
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
    prepared: Arc<crate::attachments::PreparedAttachments>,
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
        let answer: Option<String> = tx.query_row("SELECT p.node_id FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND n.turn_id=?2 AND json_type(n.payload_json,'$.agent_step_appends')='object' ORDER BY p.ordinal DESC LIMIT 1", params![current.thread,current.turn], |r|r.get(0)).optional()?;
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
        crate::attachments::mark_success_tx(&tx,&prepared,&attempt).map_err(crate::storage::StorageError::from)?;
        let append = appends.single();
        clock.commit_terminal_attempt(tx, &current.thread, &attempt)?;
        super::publish_saved_tail(&clock,db,&current.thread,answer.as_deref().unwrap_or(""),append,Some(crate::control::change_clock::SavedReplyEnd { attempt: &attempt, outcome: shellboy_protocol::event_reply::EventAttemptOutcome::Adopted, output_limit: None }),completed);
        use crate::control::wait::wakes::Key;
        if completed { wakes.publish([Key::Turn(current.turn)]); }
        if !current.receipts.is_empty() { wakes.publish([Key::CallerInput(current.thread)]); }
        Ok(true)
    }).await.map_err(storage_error)?;
    if saved {
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

pub(super) async fn adopt_answer(
    control: &Arc<Control>,
    snapshot: &Snapshot,
    attempt: &str,
    response: &model::ModelResponse,
    prepared: Arc<crate::attachments::PreparedAttachments>,
    effects: AdoptionEffects,
) -> Result<bool, ApiError> {
    let AdoptionEffects {
        group,
        partial_attempts,
        delegated,
    } = effects;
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
    let group_id =
        if delegated.is_some() && output.iter().any(|item| item["type"] == "function_call") {
            Some(id())
        } else {
            group
        };
    let attempt_id = attempt.to_owned();
    let delegated = delegated.map(|finish| {
        let mut receipt = json!({
            "response":response.raw,"backend_session":finish.backend_session,
            "tool_results":finish.tool_results,"tool_approvals":finish.tool_approvals,
        });
        if let Some(selection) = &finish.reported_selection {
            receipt["reported_selection"] = json!(selection);
        }
        if finish.session_started_fresh {
            receipt["session_started_fresh"] = json!(true);
        }
        let digest = crate::digest::sha256_hex(receipt.to_string());
        (finish, digest, response.raw.clone())
    });
    let index = control.index.clone();
    let successful_attachments = prepared;
    use shellboy_protocol::event_reply::EventAttemptOutcome;
    let reply_clock = control.change_clock.clone();
    let wait_wakes = control.waits.keyed.clone();
    let adoption=control.store.database.call(move|db|{
            let tx=db.transaction()?;
            if let Some((finish, digest, _)) = &delegated {
                let receipt: Option<(String, String)> = tx.query_row(
                    "SELECT json_extract(input_manifest_json,'$.agent_finish.operation'),json_extract(input_manifest_json,'$.agent_finish.digest') FROM model_attempt WHERE id=?1 AND thread_id=?2 AND turn_id=?3 AND generation=?4 AND json_type(input_manifest_json,'$.agent_finish')='object'",
                    params![attempt_id,current.thread,current.turn,current.generation], |row| Ok((row.get(0)?,row.get(1)?)),
                ).optional()?;
                if let Some((operation, previous)) = receipt {
                    if operation != finish.operation || previous != *digest {
                        return Err(ApiError::new(ErrorCode::OperationConflict,"Delegated finish does not match the accepted operation").into());
                    }
                    return Ok((None,true));
                }
            }
            let live:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN run r ON r.id=u.run_id WHERE u.id=?1 AND u.generation=?2 AND r.state='live' AND u.state='running')",params![current.turn,current.generation],|r|r.get(0))?;
            if !live {
                let rejected = reject_adoption(&tx,&current,&attempt_id)?;
                let kept = if rejected {
                    reply_clock.keep_commentary(&tx, &current.thread, Some(&attempt_id), Some(&current.run), Some(&current.turn))?
                } else { None };
                tx.commit()?;
                if let Some(kept) = kept { reply_clock.publish_terminal(db, [current.thread.as_str()], None, None, vec![], None, &[kept], None, end_limit); }
                return Ok((rejected.then_some(EventAttemptOutcome::NotAdopted),false));
            }
            let Some(settlement) = reply_clock.seal_reply(&current.thread, Some(&attempt_id), Some(&current.run), Some(&current.turn)) else {
                let rejected = reject_adoption(&tx, &current, &attempt_id)?;
                tx.commit()?;
                return Ok((rejected.then_some(EventAttemptOutcome::NotAdopted),false));
            };
            let node = settlement.node.clone();
            if let Some((finish, digest, raw)) = &delegated {
                let changed = tx.execute(
                    "UPDATE model_attempt SET input_manifest_json=json_set(input_manifest_json,'$.agent_finish',json_object('operation',?5,'digest',?6)) WHERE id=?1 AND thread_id=?2 AND turn_id=?3 AND generation=?4 AND kind='conversation' AND state='inflight'",
                    params![attempt_id,current.thread,current.turn,current.generation,finish.operation,digest],
                )?;
                if changed != 1 { return Ok((None,false)); }
                model::request_path::complete_delegated_attempt(&tx,&attempt_id,raw,&now())?;
                model::request_path::save_reported_selection(&tx, &attempt_id, finish.reported_selection.as_ref())?;
            }
            if crate::control::state::adopt_attempt(&tx, &attempt_id)?
                != crate::control::state::AttemptTransition::Applied {
                return Ok((None,false));
            }
            // A session belongs to the connection cut that produced the answer.
            // A later settings edit may still permit History adoption, but not retarget that session.
            if let Some((finish, _, _)) = &delegated && let Some(session) = &finish.backend_session {
                tx.execute("UPDATE thread SET backend_session=?2 WHERE id=?1 AND profile_id=?3 AND reasoning_epoch=?4 AND deleted_at IS NULL",params![current.thread,session.encode(),current.profile,current.epoch])?;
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
            let completed = if let Some((finish, _, _)) = &delegated {
                if let Some(group) = &group_id {
                    save_delegated_tools(&index, &attempt_id, group, &output, &finish.tool_results, &finish.tool_approvals, &mut appends)?;
                } else if !finish.tool_results.is_empty() {
                    return Err(ApiError::new(ErrorCode::InvalidArgument, "Delegated tool results have no calls").into());
                }
                // Keep the saved answer at its reserved live row position.
                if finish.session_started_fresh && finish.had_continuity {
                    let notice = json!({"kind":"agent_session_started_fresh"});
                    appends.append(&id(), "event", &notice)?;
                }
                crate::control::state::complete_answer_turn(&tx, &current.turn, answer_node)?
            } else if let Some(group)=&group_id{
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
            Ok((Some(EventAttemptOutcome::Adopted),false))
        }).await.map_err(storage_error)?;
    let (adoption, replay) = adoption;
    if replay {
        return Ok(true);
    }
    control.index.wake();
    if adoption == Some(EventAttemptOutcome::Adopted) {
        control.notify_thread_changed(&snapshot.thread, false);
    } else {
        control.changed(&snapshot.thread);
    }

    Ok(adoption == Some(EventAttemptOutcome::Adopted))
}
