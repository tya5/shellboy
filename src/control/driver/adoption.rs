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

// The display projection never owns the canonical provider items. Its ordinals
// attach those items to one selected replay row without replaying display text.
struct ProjectedOutput {
    reserved: Option<Value>,
    residual: Vec<(usize, Value)>,
}

enum ProjectedPart<'a> {
    Represented,
    CompatibleRemainder(&'a str),
    Incompatible,
}

fn project_output(
    output: &[Value],
    captured: &[super::super::change_clock::PublishedPart],
    epoch: i64,
) -> ProjectedOutput {
    use super::super::change_clock::admitted_prefix;
    let mut residual: Vec<_> = output.iter().cloned().map(Some).collect();
    let reserved = if captured.is_empty() {
        None
    } else {
        let mut text: String = captured.iter().map(|part| part.text.as_str()).collect();
        let (_, charged) = admitted_prefix(&text, usize::MAX);
        let overhead = super::adopted_reply_payload("", epoch).to_string().len();
        let room = crate::history::items::NODE_SOURCE_BYTES - overhead - charged;
        let mut removed = std::collections::BTreeMap::<usize, Vec<usize>>::new();
        for (ordinal, capture) in captured.iter().enumerate() {
            let matched = output.iter().enumerate().find_map(|(position, item)| {
                if item["type"] != "message" || item["role"] != "assistant" {
                    return None;
                }
                item["content"]
                    .as_array()?
                    .iter()
                    .enumerate()
                    .find_map(|(index, part)| {
                        let terminal = model::public_reply_part(part)?;
                        capture
                            .item
                            .matches(position, index, item, part)
                            .then_some((position, index, terminal))
                    })
            });
            let Some((position, index, terminal)) = matched else {
                continue;
            };
            let projection = match terminal.strip_prefix(&capture.text) {
                None => ProjectedPart::Incompatible,
                Some(suffix) => {
                    let remainder = if ordinal + 1 == captured.len() {
                        let (end, _) = admitted_prefix(suffix, room);
                        text.push_str(&suffix[..end]);
                        &suffix[end..]
                    } else {
                        suffix
                    };
                    if remainder.is_empty() {
                        ProjectedPart::Represented
                    } else {
                        ProjectedPart::CompatibleRemainder(remainder)
                    }
                }
            };
            match projection {
                ProjectedPart::Represented => removed.entry(position).or_default().push(index),
                ProjectedPart::CompatibleRemainder(suffix) => {
                    let part =
                        &mut residual[position].as_mut().expect("original item")["content"][index];
                    let field = if part["type"] == "refusal" {
                        "refusal"
                    } else {
                        "text"
                    };
                    part[field] = json!(suffix);
                }
                ProjectedPart::Incompatible => {}
            }
        }
        for (position, mut indices) in removed {
            indices.sort_unstable();
            let parts = residual[position].as_mut().expect("original item")["content"]
                .as_array_mut()
                .expect("matched content");
            for index in indices.into_iter().rev() {
                parts.remove(index);
            }
            if parts.is_empty() {
                residual[position] = None;
            }
        }
        Some(super::adopted_reply_payload(&text, epoch))
    };
    ProjectedOutput {
        reserved,
        residual: residual
            .into_iter()
            .enumerate()
            .filter_map(|(ordinal, item)| item.map(|item| (ordinal, item)))
            .collect(),
    }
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
    finish: &DelegatedFinish,
    appends: &mut AdoptionAppends<'_, '_>,
) -> Result<(), crate::storage::StorageError> {
    let tx = appends.tx;
    let current = appends.current;
    let mut by_call = finish
        .tool_results
        .iter()
        .map(|result| (result.call_id.as_str(), result))
        .collect::<std::collections::HashMap<_, _>>();
    let mismatch = || {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "Delegated tool calls and results do not match",
        )
    };
    if by_call.len() != finish.tool_results.len() {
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
        if let Some(decision) = finish.tool_approvals.get(call) {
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
            // Adoption ends the resumed request; any later tool continuation has its own cause.
            if current.human_retry {
                crate::control::usage_limit_retry::end_human_retry(&tx, &current.turn, current.generation)?;
            }
            // A session belongs to the connection cut that produced the answer.
            // A later settings edit may still permit History adoption, but not retarget that session.
            if let Some((finish, _, _)) = &delegated && let Some(session) = &finish.backend_session {
                tx.execute("UPDATE thread SET backend_session=?2 WHERE id=?1 AND profile_id=?3 AND reasoning_epoch=?4 AND deleted_at IS NULL",params![current.thread,session.encode(),current.profile,current.epoch])?;
            }
            let ProjectedOutput { reserved, mut residual } = project_output(&output, &settlement.parts, current.epoch);
            strip_item_provenance(&mut output);
            for (_, item) in &mut residual { strip_item_provenance(std::slice::from_mut(item)); }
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
                residual.iter().enumerate().skip(1).filter_map(|(i, (_, item))| {
                    item["content"].as_array().is_some_and(|parts| parts.iter().any(|part| model::public_reply_part(part).is_some())).then_some(i)
                })
            })).collect();
            let mut owners = vec![None; output.len()];
            if reserved.is_none() || !residual.is_empty() {
                for (index, start) in starts.iter().copied().enumerate() {
                    let row = if nodes.is_empty() { node.clone() } else { id() };
                    let items = &residual[start..starts.get(index + 1).copied().unwrap_or(residual.len())];
                    let group = group_id.as_ref().filter(|_| items.iter().any(|(_, item)| item["type"] == "function_call"));
                    let display: Vec<_> = items.iter().map(|(_, item)| item).collect();
                    let payload = json!({"output":display,"reasoning_epoch":current.epoch,"group_id":group,"canonical_output":true});
                    appends.append(&row, "assistant_response", &payload)?;
                    tx.execute("UPDATE node SET cwd=?2 WHERE id=?1",params![row,current.cwd.to_string_lossy()])?;
                    for (ordinal, _) in items { owners[*ordinal] = Some(row.clone()); }
                    nodes.push(row);
                }
            }
            // Absent residuals belong to the previous replay row (or the
            // reserved row for a represented leading item). This keeps exact
            // provider order even when several ordinals share one display row.
            let mut owner = &node;
            for (ordinal, item) in output.iter().enumerate() {
                if let Some(row) = owners[ordinal].as_ref() { owner = row; }
                tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_id,item_type,phase,status,payload_json,node_id)VALUES(?1,?2,?3,?4,?5,'completed',?6,?7)",params![attempt_id,ordinal as i64,item.get("id").and_then(Value::as_str),item.get("type").and_then(Value::as_str).unwrap_or("unknown"),item.get("phase").and_then(Value::as_str),item.to_string(),owner])?;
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
                    save_delegated_tools(&index, &attempt_id, group, &output, finish, &mut appends)?;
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
