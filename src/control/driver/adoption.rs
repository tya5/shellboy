//! Completed response adoption and its existing post-commit effects.
use super::*;
pub(super) struct DelegatedFinish {
    pub(super) operation: String,
    pub(super) reported_selection: Option<shellboy_protocol::agent::ReportedSelection>,
}

/// An external tool observation has no native shell execution identity.
#[derive(Clone, serde::Serialize)]
pub(super) struct DelegatedToolResult {
    pub(super) call_id: String,
    pub(super) output: String,
    /// `completed`, or `interrupted` for Core's typed result of a call that
    /// was still open when its lane ended (#757).
    pub(super) status: &'static str,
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
    call_owner: &str,
    step: &DelegatedStep,
    appends: &mut AdoptionAppends<'_, '_>,
) -> Result<(), crate::storage::StorageError> {
    let tx = appends.tx;
    let current = appends.current;
    let mut by_call = step
        .results
        .iter()
        .map(|result| (result.call_id.as_str(), result))
        .collect::<std::collections::HashMap<_, _>>();
    let mismatch = || {
        ApiError::new(
            ErrorCode::InvalidArgument,
            "Delegated tool calls and results do not match",
        )
    };
    if by_call.len() != step.results.len() {
        return Err(mismatch().into());
    }
    tx.execute("INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at,call_owner_node_id) VALUES(?1,?2,?3,'completed',?4,?5)", params![group,attempt,current.turn,now(),call_owner])?;
    for (ordinal, item) in step
        .items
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
        if let Some(decision) = step.approvals.get(call) {
            payload["policy_decision"] = json!(decision);
        }
        appends.append(&node, "tool_result", &payload)?;
        tx.execute(
            "INSERT INTO tool_result(group_id,call_id,node_id,status) VALUES(?1,?2,?3,?4)",
            params![group, call, node, result.status],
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

/// Append one delegated step and, for a call, its result in the caller's
/// transaction. The first saved step acknowledges the attachments and applies
/// the input, as native first adoption does; true when it applied input.
fn append_step_tx(
    index: &crate::index::IndexService,
    attempt: &str,
    node: &str,
    group: Option<&str>,
    step: &DelegatedStep,
    appends: &mut AdoptionAppends<'_, '_>,
) -> Result<bool, crate::storage::StorageError> {
    let (tx, current) = (appends.tx, appends.current);
    if let Some(prepared) = &step.attachments {
        crate::attachments::acknowledge_delegated_step_tx(tx, prepared, attempt)
            .map_err(crate::storage::StorageError::from)?;
        for notice in &prepared.sent_suffix {
            appends.append(&id(), "event", notice)?;
        }
    }
    appends.append(
        node,
        "assistant_response",
        &json!({
            "output": step.items, "reasoning_epoch": current.epoch, "group_id": group,
            "delegated_step": true,
        }),
    )?;
    tx.execute(
        "UPDATE node SET cwd=?2 WHERE id=?1",
        params![node, current.cwd.to_string_lossy()],
    )?;
    let start: i64 = tx.query_row(
        "SELECT COALESCE(MAX(ordinal)+1,0) FROM output_item WHERE attempt_id=?1",
        [attempt],
        |row| row.get(0),
    )?;
    for (ordinal, item) in (start..).zip(&step.items) {
        tx.execute("INSERT INTO output_item(attempt_id,ordinal,item_type,status,payload_json,node_id) VALUES(?1,?2,?3,'completed',?4,?5)",
            params![attempt,ordinal,item["type"].as_str(),item.to_string(),node])?;
    }
    if let Some(group) = group {
        save_delegated_tools(index, attempt, group, node, step, appends)?;
    }
    index
        .authorize_new_tx(tx, &[node.to_owned()])
        .map_err(crate::storage::StorageError::from)?;
    let mut applied = false;
    for receipt in &current.receipts {
        applied |= tx.execute(
            "UPDATE receipt SET state='applied',updated_at=?2 WHERE id=?1 AND state='accepted'",
            params![receipt, now()],
        )? != 0;
    }
    Ok(applied)
}

/// What a lane still holds when it ends (#757): each call with its result, or
/// with Core's typed result when none arrived, in one transaction of its own
/// before the settlement. Painted text that no step saved goes first, kept as
/// commentary and its reply ended as the interrupt and Stop fences do, so a
/// pair never takes a painted reply and the text keeps its place before the
/// pairs. The attempt's failure reason is told once, by the settlement. It
/// needs only the attempt to be in flight: a fence may already have raised
/// the Turn's generation. False: the attempt was no longer in flight.
pub(super) async fn save_left_calls(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    steps: Vec<DelegatedStep>,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let index = control.index.clone();
    let clock = control.change_clock.clone();
    let wakes = control.waits.keyed.clone();
    let saved = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        let inflight: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM model_attempt WHERE id=?1 AND turn_id=?2 AND generation=?3 AND state='inflight')", params![attempt, current.turn, current.generation], |row| row.get(0))?;
        if !inflight { return Ok(false); }
        let kept: Vec<_> = clock.keep_commentary(&tx, &current.thread, Some(&attempt), Some(&current.run), Some(&current.turn))?.into_iter().collect();
        let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
        let (mut last, mut applied) = (String::new(), false);
        for step in &steps {
            let node = id();
            let group = id();
            applied |= append_step_tx(&index, &attempt, &node, Some(group.as_str()), step, &mut appends)?;
            last = node;
        }
        let append = appends.single();
        tx.commit()?;
        // A rollback drops the kept reply unpublished, which releases its seal.
        if !kept.is_empty() {
            clock.publish_terminal(db, [current.thread.as_str()], None, None, vec![], None, &kept, None, None, &[]);
        }
        super::publish_saved_tail(&clock, db, &current.thread, &last, append, None, false);
        if applied { wakes.publish([crate::control::wait::wakes::Key::CallerInput(current.thread.clone())]); }
        Ok(true)
    }).await.map_err(storage_error)?;
    if saved {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

/// The driver passes only a closed text block or one call with its result
/// (#757). Closing a step never completes its attempt or Turn.
pub(super) struct DelegatedStep {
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
) -> Result<Option<String>, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let index = control.index.clone();
    let clock = control.change_clock.clone();
    let wakes = control.waits.keyed.clone();
    let saved = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let admitted: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM model_attempt a JOIN turn t ON t.id=a.turn_id
             JOIN run r ON r.id=t.run_id WHERE a.id=?1 AND a.turn_id=?2 AND a.generation=?3
             AND a.state='inflight' AND t.state='running' AND t.generation=a.generation
             AND t.interrupt_requested_at IS NULL AND r.state='live')",
                params![attempt, current.turn, current.generation],
                |row| row.get(0),
            )?;
            if !admitted {
                return Ok(None);
            }
            // A text step needs its open reply. A tool step adopts an open reply
            // as its row, like a native tool-only response, so the reservation never
            // outlives the path it was positioned on (#670). A ToolCall closes
            // painted text first, so a reply sealed here holds none.
            let settlement = clock.seal_reply(
                &current.thread,
                Some(&attempt),
                Some(&current.run),
                Some(&current.turn),
            );
            if step.positioned && settlement.is_none() {
                return Ok(None);
            }
            let node = settlement
                .as_ref()
                .map_or_else(id, |settlement| settlement.node.clone());
            let group = (!step.results.is_empty()).then(id);
            let mut appends = AdoptionAppends {
                tx: &tx,
                current: &current,
                cut: AppendCut::default(),
            };
            let applied = append_step_tx(
                &index,
                &attempt,
                &node,
                group.as_deref(),
                &step,
                &mut appends,
            )?;
            let append = appends.single();
            tx.commit()?;
            super::publish_saved_tail(
                &clock,
                db,
                &current.thread,
                &node,
                append,
                settlement
                    .as_ref()
                    .map(|_| crate::control::change_clock::SavedReplyEnd {
                        attempt: &attempt,
                        outcome: shellboy_protocol::event_reply::EventAttemptOutcome::Adopted,
                        output_limit: None,
                    }),
                false,
            );
            if applied {
                wakes.publish([crate::control::wait::wakes::Key::CallerInput(
                    current.thread.clone(),
                )]);
            }
            Ok(Some(node))
        })
        .await
        .map_err(storage_error)?;
    if saved.is_some() {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

/// Assign held messages the handler gave the running prompt to this Turn (#730),
/// as native open-Turn admission assigns a message: `accepted`, `existing_turn`.
/// `message_ids` must be the Thread's held agent messages from the first, in
/// send order. Returns the assigned (receipt, node) pairs, or None when the
/// attempt no longer owns the Turn.
pub(super) async fn assign_mid_turn_input(
    control: &Control,
    current: &Snapshot,
    message_ids: Vec<String>,
) -> Result<Option<Vec<(String, String)>>, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let assigned = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        if !live_outcome_generation(&tx, &current)? { return Ok(None); }
        let at = now();
        // The same joinable prefix the wait offers: a message an earlier
        // question still blocks is never assigned, so it never needs a resend.
        let held = crate::control::message_delivery::joinable_agent_input(&tx, &current.thread, &at, message_ids.len())?;
        if held.len() != message_ids.len() || held.iter().zip(&message_ids).any(|((_, node), id)| node != id) {
            return Err(ApiError::new(ErrorCode::InvalidArgument, "Mid-turn input must be the earliest joinable held messages, in send order").into());
        }
        let context = json!({"reason":"mid_turn_input","run_id":current.run,"turn_id":current.turn,"admitted_at":at}).to_string();
        for (receipt, node) in &held {
            tx.execute("UPDATE receipt SET state='accepted',hold_reason=NULL,run_id=?2,turn_id=?3,updated_at=?4,result_json=json_set(COALESCE(result_json,'{}'),'$.assignment','existing_turn','$.delivery_status','accepted','$.run_id',?2,'$.turn_id',?3,'$.delivery_context',json(?5)) WHERE id=?1",
                params![receipt, current.run, current.turn, at, context])?;
            tx.execute("UPDATE node SET turn_id=?2 WHERE id=?1 AND turn_id IS NULL", params![node, current.turn])?;
        }
        tx.commit()?;
        Ok(Some(held))
    }).await.map_err(storage_error)?;
    if assigned.is_some() {
        control.notify_thread_changed(&thread, false);
    }
    Ok(assigned)
}

/// Join one assigned mid-turn message to the selected path at the delegated
/// step boundary: native path admission, then `applied`, in one transaction.
/// An open reply keeps its ID and moves after the message (#730). None: the
/// attempt no longer owns the Turn; `Some(false)`: an earlier question still
/// blocks it, so it stays assigned and joins at a later boundary.
pub(super) async fn admit_mid_turn_input(
    control: &Control,
    current: &Snapshot,
    receipt: &str,
    node: &str,
) -> Result<Option<bool>, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let (receipt, node) = (receipt.to_owned(), node.to_owned());
    let clock = control.change_clock.clone();
    let wakes = control.waits.keyed.clone();
    let saved = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            if !live_outcome_generation(&tx, &current)? {
                return Ok(None);
            }
            let assigned = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM receipt WHERE id=?1 AND state='accepted' AND message_node_id=?2 AND target_thread_id=?3 AND run_id=?4 AND turn_id=?5 AND json_extract(result_json,'$.delivery_context.reason')='mid_turn_input')",
                params![receipt, node, current.thread, current.run, current.turn],
                |row| row.get::<_, bool>(0),
            )?;
            if !assigned {
                return Err(invalid("Mid-turn input lost its accepted receipt before path admission").into());
            }
            let at = now();
            let mut effects = crate::control::db::MutationResult::default();
            crate::control::db::withdraw_deleted_senders(&tx, &current.thread, &at, &mut effects)?;
            let revision =
                history::selection_revision(&tx, &current.thread, history::ThreadScope::Live)?
                    as u64;
            let cut = history::SelectedAppend::next(&tx, &current.thread)?;
            let plan = crate::control::message_delivery::plan_admission_tx(
                &tx,
                &current.thread,
                std::slice::from_ref(&node),
                &at,
            )?;
            if plan.admitted_callers != [node.clone()] {
                // A question before it still waits for its answer.
                return Ok(Some(false));
            }
            tx.execute("UPDATE receipt SET state='applied',updated_at=?2 WHERE id=?1", params![receipt, at])?;
            crate::control::message_delivery::append_admission_plan_tx(
                &tx,
                &current.thread,
                revision,
                Some(crate::control::message_delivery::AdmittingRun {
                    run: &current.run,
                    turn: Some(&current.turn),
                }),
                &plan,
                &at,
            )?;
            let single = (plan.admitted_nodes == [node.clone()]).then_some(cut);
            let mutation = clock.prepare_selected_path(&tx, &current.thread)?;
            tx.commit()?;
            clock.record_with_history(
                [current.thread.as_str()],
                |id| super::super::db::committed_summary(db, id),
                None,
                Some(mutation),
                None,
                |display| single.as_ref()?.image(db, &current.thread, &node, display),
                None,
            );
            clock.record_lifecycle_commit(
                db,
                effects.changed_threads.iter().map(String::as_str),
                [],
                Some(&effects.named_requests),
            );
            wakes.publish(effects.wait_keys.into_iter().chain([
                crate::control::wait::wakes::Key::CallerInput(current.thread.clone()),
            ]));
            Ok(Some(true))
        })
        .await
        .map_err(storage_error)?;
    if saved == Some(true) {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

pub(super) async fn append_agent_session(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    previous: Option<String>,
    write: Option<(crate::config::AgentSession, Value)>,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let clock = control.change_clock.clone();
    let changed = write.is_some();
    let saved = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        if !live_outcome_generation(&tx, &current)? || !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM thread t JOIN model_attempt a ON a.thread_id=t.id
             WHERE t.id=?1 AND t.profile_id=?2 AND t.reasoning_epoch=?3 AND t.deleted_at IS NULL
             AND t.backend_session IS ?4 AND a.id=?5 AND a.turn_id=?6 AND a.generation=?7 AND a.state='inflight')",
            params![current.thread,current.profile,current.epoch,previous,attempt,current.turn,current.generation],
            |row| row.get::<_, bool>(0),
        )? { return Ok(false); }
        if let Some((binding, notice)) = write {
            tx.execute("UPDATE thread SET backend_session=?2 WHERE id=?1", params![current.thread,binding.encode()])?;
            let node = id();
            let append = history::append_node_with_cut(&tx, &current.thread, &node, Some(&current.turn), "event", &notice, &now())?;
            let mutation = clock.prepare_selected_path(&tx, &current.thread)?;
            tx.commit()?;
            clock.record_with_history([current.thread.as_str()], |id| super::super::db::committed_summary(db,id), None,
                Some(mutation), None, |display| append.image(db, &current.thread, &node, display), None);
        }
        Ok(true)
    }).await.map_err(storage_error)?;
    if changed && saved {
        control.index.wake();
        control.notify_thread_changed(&thread, false);
    }
    Ok(saved)
}

/// Stores the agent's context occupancy with the native session it was reported for (#745):
/// the write happens only while the Thread's envelope still holds this Turn's session under
/// the Turn's definition, so a session that was reset or replaced meanwhile keeps no pair of
/// an older Turn. One compare-and-set on the raw envelope; no new column or event.
pub(super) async fn save_agent_context(
    control: &Control,
    current: &Snapshot,
    connection: &str,
    definition: &crate::config::AgentConnection,
    session: &str,
    context: shellboy_protocol::agent::ContextOccupancy,
) -> Result<(), ApiError> {
    let thread = current.thread.clone();
    let connection = connection.to_owned();
    let definition = definition.clone();
    let session = session.to_owned();
    control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let raw: Option<String> = tx
                .query_row(
                    "SELECT backend_session FROM thread WHERE id=?1 AND deleted_at IS NULL",
                    [&thread],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            let Some(raw) = raw else { return Ok(()) };
            let Some(updated) = crate::config::AgentSession::with_context(
                &raw,
                &session,
                &definition,
                &connection,
                context,
            ) else {
                return Ok(());
            };
            tx.execute(
                "UPDATE thread SET backend_session=?3 WHERE id=?1 AND backend_session IS ?2",
                params![thread, raw, updated],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .map_err(storage_error)
}

pub(super) async fn finish_delegated_steps(
    control: &Control,
    current: &Snapshot,
    attempt: &str,
    finish: DelegatedFinish,
    raw: Value,
    prepared: Option<Arc<crate::attachments::PreparedAttachments>>,
    answer: Option<String>,
) -> Result<bool, ApiError> {
    let current = current.clone();
    let thread = current.thread.clone();
    let attempt = attempt.to_owned();
    let clock = control.change_clock.clone();
    let wakes = control.waits.keyed.clone();
    let saved = control.store.database.call(move |db| {
        let tx = db.transaction()?;
        if !live_outcome_generation(&tx, &current)? { return Ok(false); }
        let digest = crate::digest::sha256_hex(json!({"response":raw,"selection":finish.reported_selection}).to_string());
        if tx.execute("UPDATE model_attempt SET input_manifest_json=json_set(input_manifest_json,'$.agent_finish',json_object('operation',?5,'digest',?6)) WHERE id=?1 AND thread_id=?2 AND turn_id=?3 AND generation=?4 AND state='inflight'", params![attempt,current.thread,current.turn,current.generation,finish.operation,digest])? != 1 { return Ok(false); }
        model::request_path::complete_delegated_attempt(&tx, &attempt, &raw, &now())?;
        model::request_path::save_reported_selection(&tx, &attempt, finish.reported_selection.as_ref())?;
        if state::adopt_attempt(&tx, &attempt)? != state::AttemptTransition::Applied { return Ok(false); }
        if current.human_retry {
            crate::control::usage_limit_retry::end_human_retry(&tx, &current.turn, current.generation)?;
        }
        // Text closed at Finish wins over any pairs saved after it (#757).
        // Otherwise only a selected step of this attempt can end the Turn (#770).
        let answer = if answer.is_some() {
            answer
        } else {
            tx.query_row(
                "SELECT p.node_id FROM output_item o
                 CROSS JOIN thread_path p ON p.node_id=o.node_id AND p.thread_id=?2
                 CROSS JOIN node n ON n.id=p.node_id
                 WHERE o.attempt_id=?1 AND n.turn_id=?3
                   AND json_extract(n.payload_json,'$.delegated_step')=1
                 ORDER BY p.ordinal DESC LIMIT 1",
                params![attempt, current.thread, current.turn],
                |r| r.get::<_, String>(0),
            ).optional()?
        };
        let mut appends = AdoptionAppends { tx: &tx, current: &current, cut: AppendCut::default() };
        for receipt in &current.receipts { tx.execute("UPDATE receipt SET state='applied',updated_at=?2 WHERE id=?1 AND state='accepted'",params![receipt,now()])?; }
        for event in current.events.iter() { crate::control::message_delivery::settle_notification_tx(&tx,event,&current.run,Some(&attempt))?; }
        let completed = if let Some(answer) = &answer {
            state::complete_answer_turn(&tx, &current.turn, answer)?
        } else {
            tx.execute("UPDATE turn SET state='completed',ended_at=?2 WHERE id=?1 AND state='running' AND NOT EXISTS(SELECT 1 FROM receipt WHERE turn_id=?1 AND state='accepted')", params![current.turn,now()])? == 1
        };
        if let Some(prepared) = &prepared {
            crate::attachments::mark_success_tx(&tx,prepared,&attempt).map_err(crate::storage::StorageError::from)?;
            for notice in &prepared.sent_suffix { appends.append(&id(), "event", notice)?; }
        }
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
                if let Some(kept) = kept { reply_clock.publish_terminal(db, [current.thread.as_str()], None, None, vec![], None, &[kept], None, end_limit, &[]); }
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
            // Adoption ends the resumed request; any later tool continuation has its own cause.
            if current.human_retry {
                crate::control::usage_limit_retry::end_human_retry(&tx, &current.turn, current.generation)?;
            }
            let ProjectedOutput { reserved, mut residual } = project_output(&output, &settlement.parts, current.epoch);
            strip_item_provenance(&mut output);
            for (_, item) in &mut residual { strip_item_provenance(std::slice::from_mut(item)); }
            save_partial_attempts(&tx,&current.turn, current.generation,&partial_attempts)?;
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
            for event in current.events.iter(){crate::control::message_delivery::settle_notification_tx(&tx,event,&current.run,Some(&attempt_id))?;}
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
