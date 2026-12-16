//! Optional selected-window facts read on the existing owner inspection lane.
use super::*;
use crate::control::message_delivery::MessageHolds;
use shellboy_protocol::history_reply::HistoryWindowActivity;
use shellboy_protocol::history_reply::HistoryWindowBranch;
use shellboy_protocol::history_reply::HistoryWindowBranchAlternative;
use shellboy_protocol::history_reply::HistoryWindowCommittedAttempt;
use shellboy_protocol::history_reply::HistoryWindowObservation;
use shellboy_protocol::history_reply::HistoryWindowPending;
use shellboy_protocol::history_reply::HistoryWindowPendingMessage;
// Fields drop in declaration order: close the connection (and any pinned WAL
// transaction) before returning the inspection slot, including on cancellation.
struct OrderedInspection {
    connection: Connection,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl OrderedInspection {
    fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }

    fn pin_saved_cut(
        &self,
        clock: &crate::control::change_clock::ChangeClock,
    ) -> rusqlite::Result<u64> {
        self.connection.execute_batch("BEGIN")?;
        self.connection
            .query_row("SELECT 1 FROM app_meta LIMIT 1", [], |_| Ok(()))?;
        Ok(clock.next_read_sequence())
    }
}

const PENDING_LIMIT: usize = 128;

impl Store {
    pub(in crate::control) async fn observe_conversation(
        &self,
        args: crate::protocol::ConversationObserveArgs,

        operation: &str,
        shell: bool,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<MutationResult> {
        self.admit_conversation(args, operation, shell, cancel)
            .await?
            .await
    }

    pub(in crate::control) async fn admit_conversation(
        &self,
        args: crate::protocol::ConversationObserveArgs,

        operation: &str,
        shell: bool,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<impl std::future::Future<Output = Result<MutationResult>> + use<>> {
        use shellboy_protocol::history_reply::{ConversationObservation, ReplyDisposition};
        if args.before.saturating_add(args.after).saturating_add(1) > 50 {
            return Err(error(
                ErrorCode::InputLimit,
                "Conversation observation exceeds 50 rows",
            ));
        }
        let instance_id = self.instance_id.clone();
        let clock = self.change_clock.clone();
        let requester = Some(if shell { "shell" } else { "external" });
        let inspection = self.open_ordered_inspection(&cancel).await?;
        let observer = self.database.clone();
        let queued_at = std::time::Instant::now();
        let interrupted = cancel.clone();
        let config_clock = clock.clone();
        let thread = args.thread_id.clone();
        let display = args.display.is_some();
        let cut = self
            .database
            .admit_observation(requester, cancel.clone(), move |_| {
                let read_sequence = inspection.pin_saved_cut(&config_clock)?;
                let fence = display.then(|| {
                    crate::protocol::EventCursor {
                        v: 1,
                        instance_id: instance_id.clone(),
                        seq: config_clock.head(),
                    }
                    .encode()
                });
                let live = config_clock.observe_reply(&thread);
                Ok((inspection, instance_id, read_sequence, fence, live))
            })
            .await
            .map_err(StorageError::into_api_error)?;
        let operation = operation.to_owned();
        Ok(async move {
            let (inspection, instance_id, read_sequence, fence, live) =
                cut.await.map_err(StorageError::into_api_error)?;
            let (mut reply, proof, anchor_index, display_rows) =
                finish_inspection(inspection, Some(&cancel), move |mut inspection| {
                    observer.observe_inspection_with_cancel(
                        inspection.connection(),
                        "ConversationObserve",
                        queued_at,
                        requester,
                        Some(interrupted),
                        |tx| {
                            let anchor_is_painted = args.painted.as_ref().is_some_and(|painted| {
                                args.node_id.as_ref() == Some(&painted.reply_id)
                                    && painted.instance_id == instance_id
                                    && painted.thread_id == args.thread_id
                            });
                            let mut proof = None;
                            let painted = args
                                .painted
                                .map(|painted| {
                                    if painted.instance_id != instance_id
                                        || painted.thread_id != args.thread_id
                                        || uuid::Uuid::parse_str(&painted.reply_id).is_err()
                                    {
                                        return Ok::<_, ApiError>(ReplyDisposition::Unavailable);
                                    }
                                    let selected =
                                        saved_reply(tx, &args.thread_id, &painted.reply_id)?;
                                    if let Some((ordinal, rowid)) = selected {
                                        let limit = shellboy_protocol::wire_defaults::MAX_BODY_BYTES
                                            as usize;
                                        if let Ok((json, total)) =
                                            history::body_page::saved_json(tx, rowid, 0, limit)
                                            && json.len() == total
                                        {
                                            proof = Some((json, painted));
                                        }
                                        return Ok(ReplyDisposition::Saved {
                                            ordinal: u64::try_from(ordinal).map_err(|_| {
                                                error(
                                                    ErrorCode::InvalidState,
                                                    "Negative selected reply ordinal",
                                                )
                                            })?,
                                            window_matches: false,
                                        });
                                    }
                                    Ok(
                                        if live
                                            .as_ref()
                                            .is_some_and(|row| row.reply_id == painted.reply_id)
                                        {
                                            ReplyDisposition::Live
                                        } else {
                                            ReplyDisposition::NotKept
                                        },
                                    )
                                })
                                .transpose()?;
                            let (ordinal, node_id, before, after) = if anchor_is_painted {
                                match painted {
                                    Some(ReplyDisposition::Saved { ordinal, .. }) => {
                                        (Some(ordinal), None, args.before, args.after)
                                    }
                                    _ => (None, None, args.before + args.after, 0),
                                }
                            } else {
                                (args.ordinal, args.node_id, args.before, args.after)
                            };
                            let mut window = history::window(
                                tx,
                                &HistoryWindowArgs {
                                    include_placement: false,
                                    outstanding_operation_ids: Vec::new(),
                                    terminal_reply_id: None,
                                    thread_id: args.thread_id,
                                    ordinal,
                                    node_id: node_id.clone(),
                                    expect_node_id: args.expect_node_id,
                                    before,
                                    after,
                                    include_observation: false,
                                    observe_node_ids: Vec::new(),
                                    items: false,
                                    excerpt_chars: 0,
                                },
                            )?;
                            let anchor_index = window.items.iter().position(|row| {
                                node_id.as_ref() == Some(&row.node_id)
                                    || ordinal == Some(row.selection.ordinal)
                            });
                            window.observation =
                                Some(observe(tx, &window, &args.observe_node_ids, read_sequence)?);
                            let display_rows = args
                                .display
                                .map(|display| {
                                    std::mem::take(&mut window.items)
                                        .into_iter()
                                        .map(|row| {
                                            use crate::protocol::HistoryDisplayPosition;
                                            let position = display
                                                .anchor_offset
                                                .filter(|_| {
                                                    node_id.as_ref() == Some(&row.node_id)
                                                        || (anchor_is_painted
                                                            && ordinal
                                                                == Some(row.selection.ordinal))
                                                })
                                                .map_or(HistoryDisplayPosition::Tail, |offset| {
                                                    HistoryDisplayPosition::Absolute { offset }
                                                });
                                            let body = history::display_source::selected_display(
                                                tx, &row, position,
                                            )?;
                                            Ok((row, body))
                                        })
                                        .collect::<Result<Vec<_>>>()
                                })
                                .transpose()?;
                            let tail_node_id = if fence.is_some() && window.total > 0 {
                                Some(
                            tx.query_row(
                                "SELECT node_id FROM thread_path WHERE thread_id=?1 AND ordinal=?2",
                                rusqlite::params![
                                    window.thread_id,
                                    i64::try_from(window.total - 1).map_err(|_| error(
                                        ErrorCode::InvalidState,
                                        "Selected History ordinal out of range"
                                    ))?
                                ],
                                |row| row.get(0),
                            )
                            .map_err(sql_error)?,
                        )
                            } else {
                                None
                            };
                            window.change_cursor = fence;
                            tx.execute_batch("COMMIT").map_err(sql_error)?;
                            Ok::<_, ApiError>((
                                ConversationObservation {
                                    tail_node_id,
                                    display: None,
                                    display_coverage: None,
                                    instance_id,
                                    read_sequence,
                                    window,
                                    live,
                                    painted,
                                },
                                proof,
                                anchor_index,
                                display_rows,
                            ))
                        },
                    )
                })
                .await
                .map_err(StorageError::into_api_error)?
                .map_err(StorageError::into_api_error)?;
            if let (Some(ReplyDisposition::Saved { window_matches, .. }), Some((json, painted))) =
                (&mut reply.painted, proof)
            {
                *window_matches = matches_painted_reply(&json, &painted);
            }
            if let Some(rows) = display_rows {
                history::rpc::fit_conversation_display(&operation, &mut reply, rows, anchor_index)?;
            }
            let value = serde_json::to_value(reply).map_err(|_| {
                error(
                    ErrorCode::InvalidState,
                    "Conversation observation serialization failed",
                )
            })?;
            MutationResult::value(history::rpc::finish(
                "conversation.observe",
                &operation,
                value,
            )?)
        })
    }

    async fn open_ordered_inspection(
        &self,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<OrderedInspection> {
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(error(ErrorCode::InvalidState, "History observation cancelled")),
            permit = InspectionClass::Ordinary.slots().clone().acquire_owned() => {
                permit.map_err(|_| error(ErrorCode::InvalidState, "Inspection workers closed"))?
            }
        };
        let path = self.database.path().to_path_buf();
        finish_inspection(permit, Some(cancel), move |permit| {
            Ok(OrderedInspection {
                connection: open_inspection(&path)?,
                _permit: permit,
            })
        })
        .await
        .map_err(StorageError::into_api_error)?
    }

    pub(super) async fn observe_outputs_window(
        &self,
        thread: String,
        operation_id: String,
        shell: bool,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<MutationResult> {
        use shellboy_protocol::outputs_reply::{
            OUTPUTS_WINDOW_LIMIT, OutputsPrefix, OutputsWindow,
        };

        let observer = self.database.clone();
        let inspection = self.open_ordered_inspection(&cancel).await?;
        let clock = self.change_clock.clone();
        let instance_id = self.instance_id.clone();
        let requester = Some(if shell { "shell" } else { "external" });
        let queued_at = std::time::Instant::now();
        let interrupted = cancel.clone();
        let (inspection, cursor) = observer
            .admit_observation(requester, cancel.clone(), move |_| {
                let seq = clock.head();
                inspection.pin_saved_cut(&clock)?;
                let cursor = crate::protocol::EventCursor {
                    v: 1,
                    instance_id,
                    seq,
                }
                .encode();
                Ok((inspection, cursor))
            })
            .await
            .map_err(StorageError::into_api_error)?
            .await
            .map_err(StorageError::into_api_error)?;
        finish_inspection(inspection, Some(&cancel), move |mut inspection| {
            let cut = observer
                .observe_inspection_with_cancel(
                    inspection.connection(),
                    "OutputsWindow",
                    queued_at,
                    requester,
                    Some(interrupted),
                    |db| {
                        let available: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
                        [&thread], |row| row.get(0),
                    ).map_err(sql_error)?;
                        if !available {
                            return Err(error(ErrorCode::ThreadNotFound, "Thread is unavailable"));
                        }
                        let mut window = OutputsWindow {
                            thread_id: thread,
                            artifacts: Vec::new(),
                            artifacts_truncated: false,
                            attachments: Vec::new(),
                            attachment_window: OutputsPrefix::FirstRowTooLarge,
                            change_cursor: cursor,
                        };
                        // Reserve the longest marker up front; refund its unused bytes
                        // before admitting the last attachment (see outputs_window).
                        let envelope = crate::model::wire_bytes::json_len(
                            &crate::protocol::Response::success(&operation_id, &window),
                        )
                        .map_err(|e| crate::storage::save_error(e.to_string()))?
                            as usize;
                        let mut remaining = crate::protocol::MAX_FRAME_BYTES
                            .checked_sub(envelope)
                            .ok_or_else(|| {
                                error(
                                    ErrorCode::InputLimit,
                                    "Outputs response envelope exceeds the frame limit",
                                )
                            })?;
                        for (index, item) in crate::artifacts::outputs_window(
                            db,
                            &window.thread_id,
                            OUTPUTS_WINDOW_LIMIT + 1,
                        )?
                        .into_iter()
                        .enumerate()
                        {
                            let bytes = crate::model::wire_bytes::json_len(&item)
                                .map_err(|e| crate::storage::save_error(e.to_string()))?
                                as usize
                                + usize::from(index != 0);
                            if index == OUTPUTS_WINDOW_LIMIT as usize || bytes > remaining {
                                window.artifacts_truncated = true;
                                remaining += 1; // JSON `true` is one byte shorter than `false`.
                                break;
                            }
                            remaining -= bytes;
                            window.artifacts.push(item);
                        }
                        (window.attachments, window.attachment_window) =
                            crate::attachments::outputs_window(
                                db,
                                &window.thread_id,
                                OUTPUTS_WINDOW_LIMIT,
                                remaining,
                            )?;
                        db.execute_batch("COMMIT").map_err(sql_error)?;
                        Ok(window)
                    },
                )
                .map_err(StorageError::into_api_error)?;
            MutationResult::value(cut)
        })
        .await
        .map_err(StorageError::into_api_error)?
    }

    pub(super) async fn observe_pending_cut(
        &self,
        thread: String,
        operation: &str,
        shell: bool,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<MutationResult> {
        let observer = self.database.clone();
        let inspection = self.open_ordered_inspection(&cancel).await?;
        let clock = self.change_clock.clone();
        let operation = operation.to_owned();
        let queued_at = std::time::Instant::now();
        let requester = Some(if shell { "shell" } else { "external" });
        let interrupted = cancel.clone();
        let (inspection, read_sequence) = observer
            .admit_observation(requester, cancel.clone(), move |_| {
                let read_sequence = inspection.pin_saved_cut(&clock)?;
                Ok((inspection, read_sequence))
            })
            .await
            .map_err(StorageError::into_api_error)?
            .await
            .map_err(StorageError::into_api_error)?;
        finish_inspection(inspection, Some(&cancel), move |mut inspection| {
            let cut = observer.observe_inspection_with_cancel(inspection.connection(), "HistoryPendingCohort", queued_at, requester, Some(interrupted), |db| {
                let available: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)", [&thread], |row| row.get(0)).map_err(sql_error)?;
                if !available { return Err(error(ErrorCode::ThreadNotFound, "Thread is unavailable")); }
                let pending = pending(db, &thread).map_err(sql_error)?;
                db.execute_batch("COMMIT").map_err(sql_error)?;
                Ok(shellboy_protocol::history_reply::HistoryPendingCut { read_sequence, pending })
            }).map_err(StorageError::into_api_error)?;
            MutationResult::value(history::rpc::finish("history.pending_cohort", &operation, serde_json::to_value(cut).map_err(|_| error(ErrorCode::InvalidState, "Pending cohort serialization failed"))?)?)
        }).await.map_err(StorageError::into_api_error)?
    }

    pub(in crate::control) async fn observe_history_window(
        &self,
        args: HistoryWindowArgs,

        operation: &str,
        shell: bool,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<MutationResult> {
        if args.include_observation
            && args.before.saturating_add(args.after).saturating_add(1) as usize
                > crate::history::window_facts::WINDOW_FACTS_LIMIT
        {
            return Err(error(
                ErrorCode::InputLimit,
                "Selected observation exceeds its 128-node window bound",
            ));
        }
        use shellboy_protocol::history_reply::{HistoryWindowPlacement, HistoryWindowResult};
        let operation = operation.to_owned();
        let observer = self.database.clone();
        let queued_at = std::time::Instant::now();
        let requester = Some(if shell { "shell" } else { "external" });
        let inspection = self.open_ordered_inspection(&cancel).await?;
        #[cfg(test)]
        let mut boundary = {
            let mut gates = self.history_read_boundaries.lock().unwrap();
            gates
                .iter()
                .position(|gate| gate.operation_id == operation)
                .map(|i| gates.swap_remove(i))
        };
        #[cfg(test)]
        if !args.include_placement
            && let Some(gate) = boundary.take()
        {
            tokio::task::spawn_blocking(move || {
                let _ = gate.ready.send(());
                let _ = gate.resume.recv();
            })
            .await
            .map_err(|_| error(ErrorCode::IoFailed, "Inspection worker failed"))?;
        }
        let clock = self.change_clock.clone();
        let (inspection, placement) = if args.include_placement {
            let clock = clock.clone();
            let thread = args.thread_id.clone();
            let terminal_key = args.terminal_reply_id.clone();
            let instance_id = self.instance_id.clone();
            let history_baseline = args.items
                && args.excerpt_chars == crate::protocol::MAX_HISTORY_EXCERPT_CHARS
                && args.ordinal.is_none()
                && args.node_id.is_none();
            observer
                .admit_observation(requester, cancel.clone(), move |_| {
                    // The first SQL read pins the inspection WAL snapshot while the
                    // writer still owns the corresponding reply permit.
                    let before = history_baseline.then(|| clock.head());
                    let sequence = inspection.pin_saved_cut(&clock)?;
                    let fence = before.map(|seq| {
                        crate::protocol::EventCursor {
                            v: 1,
                            instance_id: instance_id.clone(),
                            seq,
                        }
                        .encode()
                    });
                    let (live, outcome) =
                        clock.selected_reply_facts(&thread, terminal_key.as_deref());
                    Ok((
                        inspection,
                        Some((
                            HistoryWindowPlacement {
                                instance_id,
                                read_sequence: sequence,
                                live,
                                terminal: None,
                                outstanding_inputs: Vec::new(),
                            },
                            outcome,
                            fence,
                        )),
                    ))
                })
                .await
                .map_err(StorageError::into_api_error)?
                .await
                .map_err(StorageError::into_api_error)?
        } else {
            (inspection, None)
        };
        let interrupted = cancel.clone();
        finish_inspection(inspection, Some(&cancel), move |mut inspection| {
            #[cfg(test)]
            if let Some(gate) = boundary {
                let _ = gate.ready.send(());
                let _ = gate.resume.recv();
            }

            let mut placement = placement;
            let window = observer
                .observe_inspection_with_cancel(
                    inspection.connection(),
                    "HistoryWindow",
                    queued_at,
                    requester,
                    Some(interrupted),
                    |db| {
                        if let Some((placement, outcome, fence)) = &mut placement {
                            let mut window =
                                hydrate_observed_window(db, &args, placement.read_sequence)?;
                            window.change_cursor = fence.take();
                            placement.outstanding_inputs = outstanding_inputs(db, &args)?;
                            if let Some(key) = &args.terminal_reply_id {
                                use shellboy_protocol::event_reply::EventAttemptOutcome;
                                use shellboy_protocol::history_reply::{
                                    HistoryReplyTerminal, HistoryReplyTerminalState, ReplyPosition,
                                };
                                let saved = saved_reply(db, &args.thread_id, key)?;
                                let state = match (saved, *outcome) {
                                    (Some((ordinal, _)), _) => {
                                        Some(HistoryReplyTerminalState::Saved {
                                            position: Some(ReplyPosition {
                                                revision: window.revision,
                                                ordinal: u64::try_from(ordinal).map_err(|_| {
                                                    error(
                                                        ErrorCode::InvalidState,
                                                        "Negative selected reply ordinal",
                                                    )
                                                })?,
                                            }),
                                        })
                                    }
                                    (None, Some(EventAttemptOutcome::Adopted)) => {
                                        Some(HistoryReplyTerminalState::Saved { position: None })
                                    }
                                    (None, Some(EventAttemptOutcome::NotAdopted)) => {
                                        Some(HistoryReplyTerminalState::NotKept)
                                    }
                                    (None, None) => None,
                                };
                                placement.terminal = state.map(|state| HistoryReplyTerminal {
                                    reply_id: key.clone(),
                                    state,
                                });
                            }
                            db.execute_batch("COMMIT").map_err(sql_error)?;
                            Ok::<_, ApiError>(window)
                        } else {
                            let tx = db.transaction().map_err(sql_error)?;
                            let window =
                                hydrate_observed_window(&tx, &args, clock.next_read_sequence())?;
                            tx.commit().map_err(sql_error)?;
                            Ok::<_, ApiError>(window)
                        }
                    },
                )
                .map_err(StorageError::into_api_error)?;
            match placement {
                Some((placement, _, _)) => finish_window(
                    HistoryWindowResult {
                        window,
                        placement: Some(placement),
                    },
                    &operation,
                ),
                None => finish_window(window, &operation),
            }
        })
        .await
        .map_err(StorageError::into_api_error)?
    }
}

impl Store {
    /// `message.get` with its committed hold, read on the independent inspection lane.
    pub(in crate::control) async fn observe_message(
        &self,
        args: crate::protocol::MessageTarget,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<MutationResult> {
        let observer = self.database.clone();
        let queued_at = std::time::Instant::now();
        let limit = self.config.limits.draft_bytes;
        let id = args.message_id;
        let interrupted = cancel.clone();
        let detail = inspection_work_until(
            InspectionClass::Ordinary,
            Some(&cancel),
            #[cfg(test)]
            None,
            move || {
                let mut db = open_inspection(observer.path())?;
                observer.observe_inspection_with_cancel(
                    &mut db,
                    "MessageGet",
                    queued_at,
                    None,
                    Some(interrupted),
                    |db| {
                        let tx = db.transaction().map_err(sql_error)?;
                        use crate::protocol::MessageGetResult;
                        let detail = if let Some(thread) = args.source_thread_id.as_deref() {
                            MessageGetResult::Source(message_source(&tx, thread, &id, limit)?)
                        } else {
                            let mut detail = message_details(&tx, &id)?;
                            detail.held_by = MessageHolds::read(&tx, [&*id])
                                .map_err(sql_error)?
                                .pop()
                                .flatten();
                            MessageGetResult::Details(Box::new(detail))
                        };
                        tx.commit().map_err(sql_error)?;
                        Ok::<_, ApiError>(detail)
                    },
                )
            },
        )
        .await
        .map_err(StorageError::into_api_error)?
        .map_err(StorageError::into_api_error)?;
        MutationResult::value(detail)
    }
}

fn finish_window(window: impl serde::Serialize, operation: &str) -> Result<MutationResult> {
    let value = serde_json::to_value(window).map_err(|_| {
        error(
            ErrorCode::InvalidState,
            "History observation serialization failed",
        )
    })?;
    MutationResult::value(history::rpc::finish("history.window", operation, value)?)
}

fn outstanding_inputs(
    tx: &Connection,
    args: &crate::protocol::HistoryWindowArgs,
) -> Result<Vec<shellboy_protocol::history_reply::OutstandingInputPlacement>> {
    use shellboy_protocol::history_reply::{OutstandingInputPlacement, SelectedInputPosition};
    args.outstanding_operation_ids.iter().map(|id| {
        let position = tx.query_row(
            "SELECT p.node_id,p.ordinal FROM receipt r JOIN thread_path p ON p.thread_id=r.target_thread_id AND p.node_id=r.message_node_id WHERE r.client_operation_id=?1 AND r.target_thread_id=?2 AND r.path_admission='admitted'",
            params![id, args.thread_id],
            |row| Ok(SelectedInputPosition { node_id: row.get(0)?, ordinal: row.get::<_, i64>(1)? as u64 }),
        ).optional().map_err(sql_error)?;
        Ok(OutstandingInputPlacement { client_operation_id: id.clone(), position })
    }).collect()
}

fn saved_reply(db: &Connection, thread: &str, reply: &str) -> Result<Option<(i64, i64)>> {
    db.query_row(
        "SELECT p.ordinal, n.rowid
         FROM thread_path p JOIN node n ON n.id=p.node_id
         WHERE p.node_id=?1 AND p.thread_id=?2 AND n.kind='assistant_response' ORDER BY p.ordinal LIMIT 1",
        rusqlite::params![reply, thread],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional().map_err(sql_error)
}

fn matches_painted_reply(payload: &str, painted: &crate::protocol::PaintedReply) -> bool {
    let limit = shellboy_protocol::wire_defaults::MAX_BODY_BYTES as usize;
    let Ok(count) = usize::try_from(painted.end.saturating_sub(painted.start)) else {
        return false;
    };
    let Ok(start) = usize::try_from(painted.start) else {
        return false;
    };
    if count == 0 || count > limit || painted.sha256.len() != 64 {
        return false;
    }
    let Ok(payload) = serde_json::from_str(payload) else {
        return false;
    };
    let window: String = public_reply_parts(&payload)
        .flat_map(str::chars)
        .skip(start)
        .take(count)
        .collect();
    window.len() <= limit
        && window.chars().count() == count
        && crate::digest::sha256_hex(window.as_bytes()) == painted.sha256
}

// Stream positions concatenate the public assistant text channel, not History's
// newline-separated excerpt or the private reasoning and tool channels.
fn public_reply_parts(payload: &Value) -> impl Iterator<Item = &str> {
    payload["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message" && item["role"] == "assistant")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter_map(crate::model::public_reply_part)
}

fn hydrate_observed_window(
    db: &Connection,
    args: &HistoryWindowArgs,

    sequence: u64,
) -> Result<HistoryWindow> {
    let mut window = history::window(db, args)?;
    if args.include_observation {
        window.observation = Some(observe(db, &window, &args.observe_node_ids, sequence)?);
    }
    Ok(window)
}

fn observe(
    db: &Connection,
    window: &HistoryWindow,
    extra: &[String],

    read_sequence: u64,
) -> Result<HistoryWindowObservation> {
    let committed_attempts = history::committed_attempt_bindings(
        db,
        window
            .items
            .iter()
            .filter(|item| item.kind == "assistant_response")
            .map(|item| item.node_id.as_str()),
    )
    .map_err(sql_error)?
    .into_iter()
    .map(|(attempt_id, node_id)| HistoryWindowCommittedAttempt {
        attempt_id,
        node_id,
    })
    .collect();
    let items = window
        .items
        .iter()
        .map(|item| (item.node_id.clone(), item.kind.clone()))
        .collect::<Vec<_>>();
    let facts = crate::history::window_facts::read_window_facts(db, &items, extra)
        .map_err(StorageError::into_api_error)?;
    let received_root_revision = db
        .query_row(
            "SELECT value FROM app_meta WHERE key='root_revision'",
            [],
            |row| row.get::<_, String>(0),
        )
        .map_err(sql_error)?
        .parse::<i64>()
        .ok()
        .and_then(|revision| u64::try_from(revision).ok())
        .ok_or_else(|| {
            StorageError::Schema("root revision metadata is malformed".into()).into_api_error()
        })?;
    let rows = db.prepare_cached(
        "SELECT n.id,n.kind,(SELECT p.node_id FROM thread_path p JOIN node prior ON prior.id=p.node_id
           WHERE p.thread_id=u.thread_id AND prior.turn_id=n.turn_id AND prior.rowid<n.rowid
           ORDER BY p.ordinal DESC LIMIT 1),u.state='recovery_wait',n.payload_revision,
           CASE WHEN octet_length(n.payload_json)<=1048576 THEN n.payload_json END
         FROM node n JOIN turn u ON u.id=n.turn_id
         WHERE u.thread_id=?1 AND n.kind IN ('incomplete_response','model_stream_observation')
           AND n.deleted_reason IS NULL AND json_valid(n.payload_json)
         ORDER BY n.rowid DESC LIMIT 2",
    ).map_err(sql_error)?.query_map([&window.thread_id], |row| {
        Ok((shellboy_protocol::history_reply::HistoryWindowReceived {
            node_id: row.get(0)?, kind: row.get(1)?, after_node_id: row.get(2)?, recovery_wait: row.get(3)?, source_revision: row.get(4)?,
        }, row.get::<_, Option<String>>(5)?))
    }).map_err(sql_error)?.collect::<rusqlite::Result<Vec<_>>>().map_err(sql_error)?;
    let received = rows
        .into_iter()
        .filter_map(|(notice, payload)| {
            if let Some(payload) = payload {
                let value: Value = serde_json::from_str(&payload).ok()?;
                let (text, _) = crate::history::display_source::received_body(&value);
                if !crate::history::display_source::received_preview_visible(
                    &notice.kind,
                    &value,
                    &text,
                ) {
                    return None;
                }
            } else if notice.kind == "model_stream_observation" {
                return None;
            }
            Some(notice)
        })
        .collect();
    let source_ids = extra
        .iter()
        .chain(window.items.iter().map(|item| &item.node_id))
        .cloned()
        .collect::<Vec<_>>();
    let compactions =
        crate::history::window_facts::compactions::facts(db, &window.thread_id, &items)
            .map_err(StorageError::into_api_error)?;
    let ids = items.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    let branches = crate::history::branches::markers(db, &window.thread_id, &ids)?
        .into_iter()
        .map(|marker| HistoryWindowBranch {
            anchor_node_id: marker.anchor_node_id,
            current: marker.current,
            alternatives: marker
                .alternatives
                .into_iter()
                .map(|alternative| HistoryWindowBranchAlternative {
                    thread_id: alternative.thread_id,
                    excerpt: alternative.excerpt,
                })
                .collect(),
        })
        .collect();
    Ok(HistoryWindowObservation {
        read_sequence,
        observed_at: chrono::Utc::now().to_rfc3339(),
        pending: pending(db, &window.thread_id).map_err(sql_error)?,
        committed_attempts,
        ended_turn_ids: ended_turn_ids(db, window).map_err(sql_error)?,
        activity: activity(db, &window.thread_id)?,
        tools: facts.tools,
        recovery: facts.recovery,
        usage: facts.usage,
        received,
        received_root_revision,
        branches,
        compactions,
        pinned_sources: crate::history::window_facts::message_sources::pinned(
            db,
            &window.thread_id,
            &source_ids,
        )
        .map_err(StorageError::into_api_error)?,
    })
}

// Only Turns represented in the returned cut qualify, not activity or extra nodes.
fn ended_turn_ids(db: &Connection, window: &HistoryWindow) -> rusqlite::Result<Vec<String>> {
    let ids: std::collections::BTreeSet<_> = window
        .items
        .iter()
        .filter_map(|item| item.provenance.turn_id.as_deref())
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    db.prepare_cached(
        "SELECT id FROM turn WHERE id IN (SELECT value FROM json_each(?1))
         AND state IN ('completed','stopped','failed') ORDER BY id",
    )?
    .query_map([json!(ids).to_string()], |row| row.get(0))?
    .collect()
}

// Read bounded raw prefixes before checking path admission. The accepted and
// held queues each use an indexed seek, even if many saved rows are admitted.
const PENDING_PREFIX_SQL: &str = "WITH candidates AS MATERIALIZED (
             SELECT rowid, message_node_id, client_operation_id, created_at, path_admission
               FROM receipt INDEXED BY receipt_target
              WHERE target_thread_id=?1 AND state=?2 ORDER BY created_at,rowid LIMIT ?3
         )
         SELECT rowid, message_node_id, client_operation_id, created_at,
                path_admission<>'admitted' AND NOT EXISTS(
                    SELECT 1 FROM thread_path p WHERE p.thread_id=?1 AND p.node_id=message_node_id
                ) FROM candidates ORDER BY created_at,rowid";
const PENDING_STATES: [(&str, DeliveryStatus); 2] = [
    ("accepted", DeliveryStatus::Accepted),
    ("held", DeliveryStatus::Held),
];

pub(super) fn pending_by_thread(
    db: &Connection,
    args: &MessagePendingArgs,
) -> rusqlite::Result<MessagePendingResult> {
    let ids = serde_json::json!(args.thread_ids).to_string();
    let mut targets = db.prepare_cached(
        "SELECT t.id FROM json_each(?1) requested CROSS JOIN thread t ON t.id=requested.value
          WHERE t.deleted_at IS NULL ORDER BY requested.key",
    )?;
    let targets = targets.query_map([ids], |row| row.get::<_, String>(0))?;
    let mut prefix = db.prepare_cached(PENDING_PREFIX_SQL)?;
    let mut items = Vec::with_capacity(args.thread_ids.len());
    for thread_id in targets {
        let thread_id = thread_id?;
        let mut total = 0;
        let mut total_exact = true;
        for (state, _) in PENDING_STATES {
            let mut rows = prefix.query(params![thread_id, state, (PENDING_LIMIT + 1) as i64])?;
            let mut examined = 0;
            while let Some(row) = rows.next()? {
                examined += 1;
                total += u64::from(row.get::<_, bool>(4)?);
            }
            total_exact &= examined <= PENDING_LIMIT;
        }
        items.push(MessagePendingItem {
            thread_id,
            total,
            total_exact,
        });
    }
    Ok(MessagePendingResult { items })
}

type PendingCandidate = ((String, i64), String, String, DeliveryStatus);

struct PendingPrefix {
    admitted: Vec<PendingCandidate>,
    total: u64,
    total_exact: bool,
}

fn pending_prefix(db: &Connection, thread: &str) -> rusqlite::Result<PendingPrefix> {
    let mut rows = db.prepare_cached(PENDING_PREFIX_SQL)?;
    let mut candidates = Vec::with_capacity(PENDING_LIMIT * 2);
    let mut first_unproven: Option<(String, i64)> = None;
    for (state, delivery_status) in PENDING_STATES {
        let mut result = rows.query(params![thread, state, (PENDING_LIMIT + 1) as i64])?;
        let mut examined = 0;
        while let Some(row) = result.next()? {
            examined += 1;
            let key = (row.get::<_, String>(3)?, row.get::<_, i64>(0)?);
            if examined > PENDING_LIMIT && first_unproven.as_ref().is_none_or(|bound| &key < bound)
            {
                first_unproven = Some(key.clone());
            }
            if row.get::<_, bool>(4)? {
                candidates.push((
                    key,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    delivery_status,
                ));
            }
        }
    }
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let total = candidates.len() as u64;
    let admitted = candidates
        .into_iter()
        .take_while(|(key, ..)| first_unproven.as_ref().is_none_or(|bound| key < bound))
        .take(PENDING_LIMIT)
        .collect();
    Ok(PendingPrefix {
        admitted,
        total,
        total_exact: first_unproven.is_none(),
    })
}

fn pending(db: &Connection, thread: &str) -> rusqlite::Result<HistoryWindowPending> {
    let PendingPrefix {
        admitted,
        total,
        total_exact,
    } = pending_prefix(db, thread)?;
    // Only hydrate the proved prefix, not either raw state scan or its lookahead.
    let mut display = db.prepare_cached(
        "SELECT
        COALESCE((SELECT substr(group_concat(fragment,''),1,513) FROM
            (SELECT substr(json_extract(j.value,'$.text'),1,513) AS fragment
               FROM json_each(n.payload_json,'$.content') j
              WHERE json_extract(j.value,'$.type') IN ('input_text','output_text') LIMIT 128)),''),
        (SELECT count(*) FROM attachment_ref a WHERE a.source_node_id=n.id)
        FROM node n WHERE n.id=?1",
    )?;
    // Saved receipt facts the queue row shows; the hold itself is `held_by`.
    let mut receipt = db.prepare_cached(
        "SELECT substr(sender_json,1,8193),
            COALESCE(json_extract(result_json,'$.reply.state')='pending',0),
            path_admission='unknown',
            COALESCE(json_extract(result_json,'$.deliver')='complete'
                AND (hold_reason='run_completion' OR json_extract(result_json,'$.delivery_context.reason')='run_completion'),0)
         FROM receipt WHERE rowid=?1",
    )?;
    let mut items = Vec::with_capacity(admitted.len());
    for ((created_at, rowid), message_id, operation_id, delivery_status) in admitted {
        let (excerpt, attachment_count): (String, i64) =
            display.query_row([&message_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let (sender, expect_reply, admission_uncertain, completion_scheduled) =
            receipt.query_row([rowid], |row| {
                Ok((
                    crate::protocol::sender::from_saved(
                        row.get::<_, Option<String>>(0)?.as_deref(),
                    ),
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ))
            })?;
        items.push(HistoryWindowPendingMessage {
            message_id,
            operation_id,
            delivery_status,
            sender,
            expect_reply,
            admission_uncertain,
            completion_scheduled,
            created_at,
            excerpt_truncated: excerpt.chars().count() > 512,
            excerpt: excerpt.chars().take(512).collect(),
            attachment_count: attachment_count as u64,
            held_by: None,
        });
    }
    let blockers = MessageHolds::read(db, items.iter().map(|item| item.message_id.as_str()))?;
    for (item, held_by) in items.iter_mut().zip(blockers) {
        item.held_by = held_by;
    }
    Ok(HistoryWindowPending {
        items,
        total,
        total_exact,
    })
}

pub(in crate::control) fn pending_hold_image(
    db: &Connection,
    thread: &str,
    read_sequence: u64,
) -> Option<shellboy_protocol::event_reply::PendingHoldUpdate> {
    use shellboy_protocol::event_reply::{PendingHoldDisposition, PendingHoldUpdate};
    let prefix = pending_prefix(db, thread).ok()?;
    if !prefix.total_exact || prefix.total != prefix.admitted.len() as u64 {
        return None;
    }
    let ids: Vec<_> = prefix
        .admitted
        .into_iter()
        .map(|(_, id, _, _)| id)
        .collect();
    let blockers = MessageHolds::read(db, ids.iter().map(String::as_str)).ok()?;
    Some(PendingHoldUpdate::Complete {
        read_sequence,
        items: ids
            .into_iter()
            .zip(blockers)
            .map(|(message_id, held_by)| PendingHoldDisposition {
                message_id,
                held_by,
            })
            .collect(),
    })
}

fn activity(db: &Connection, thread: &str) -> Result<HistoryWindowActivity> {
    let Some(activity) =
        super::thread_activity::read(db, thread).map_err(StorageError::into_api_error)?
    else {
        return Ok(HistoryWindowActivity::default());
    };
    Ok(HistoryWindowActivity {
        turn_id: activity.turn.map(|turn| turn.turn_id),
        attempt_id: activity.current_attempt.map(|attempt| attempt.attempt_id),
        waiting_reason: activity.run.waiting_reason,
        run_id: Some(activity.run.run_id),
    })
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE receipt(message_node_id TEXT,client_operation_id TEXT,sender_json TEXT,created_at TEXT,state TEXT,hold_reason TEXT,path_admission TEXT,result_json TEXT,target_thread_id TEXT,run_id TEXT,turn_id TEXT); CREATE TABLE node(id TEXT,payload_json TEXT); CREATE TABLE thread_path(thread_id TEXT,node_id TEXT); CREATE TABLE attachment_ref(source_node_id TEXT); CREATE TABLE draft(id TEXT,thread_id TEXT,state TEXT,updated_at TEXT,body_json TEXT); CREATE INDEX receipt_target ON receipt(target_thread_id,state,created_at);").unwrap();
        db
    }
    fn input(
        db: &Connection,
        id: &str,
        state: &str,
        admission: &str,
        text: &str,
        sender: Value,
        now: bool,
    ) {
        let payload =
            serde_json::json!({"role":"user","content":[{"type":"input_text","text":text}]})
                .to_string();
        db.execute("INSERT INTO node VALUES(?1,?2)", params![id, payload])
            .unwrap();
        db.execute(
            "INSERT INTO receipt VALUES(?1,?2,?3,'2026-10-30T00:00:00Z',?4,?5,?6,?7,'thread',NULL,NULL)",
            params![
                id,
                format!("fixture.0:{id}"),
                sender.to_string(),
                state,
                (state == "held").then_some("terminal_before_path_admission"),
                admission,
                serde_json::json!({"deliver": if now { "now" } else { "next" }}).to_string()
            ],
        )
        .unwrap();
    }
    #[test]
    fn held_region_projects_saved_sender_and_completion_facts_without_null_guessing() {
        use shellboy_protocol::sender::SenderKind;
        let db = fixture();
        for (id, sender, expected) in [
            (
                "human",
                serde_json::json!({"kind":"human"}),
                SenderKind::Human,
            ),
            (
                "external",
                serde_json::json!({"kind":"external_cli"}),
                SenderKind::ExternalCli,
            ),
            ("legacy-null", Value::Null, SenderKind::Unknown),
            (
                "incomplete-model",
                serde_json::json!({"kind":"model", "thread_id":"other"}),
                SenderKind::Unknown,
            ),
            (
                "model",
                serde_json::json!({"kind":"model", "thread_id":"other", "instance_id":"i", "run_id":"r", "turn_id":"t", "execution_id":"e"}),
                SenderKind::Model,
            ),
        ] {
            input(
                &db,
                id,
                "held",
                "unadmitted",
                "synthetic excerpt",
                sender,
                false,
            );
            let pending = pending(&db, "thread").unwrap();
            let item = pending
                .items
                .iter()
                .find(|item| item.message_id == id)
                .unwrap();
            assert_eq!(item.sender.kind, expected);
            assert!(!item.completion_scheduled);
        }
        db.execute("UPDATE receipt SET hold_reason='run_completion',result_json='{\"deliver\":\"complete\"}' WHERE message_node_id='external'", []).unwrap();
        let completion = |db: &Connection| {
            pending(db, "thread")
                .unwrap()
                .items
                .into_iter()
                .find(|item| item.message_id == "external")
                .unwrap()
                .completion_scheduled
        };
        assert!(completion(&db));
        db.execute(
            "UPDATE receipt SET hold_reason='recovery_wait' WHERE message_node_id='external'",
            [],
        )
        .unwrap();
        assert!(!completion(&db));
        db.execute("UPDATE receipt SET hold_reason=NULL,state='accepted',result_json='{\"deliver\":\"complete\",\"delivery_context\":{\"reason\":\"run_completion\"}}' WHERE message_node_id='external'", []).unwrap();
        assert!(completion(&db));
        db.execute("UPDATE receipt SET result_json='{\"deliver\":\"next\",\"delivery_context\":{\"reason\":\"run_completion\"}}' WHERE message_node_id='external'", []).unwrap();
        assert!(!completion(&db));
    }

    #[test]
    fn queue_uses_saved_sender_admission_membership_and_original_receipt_order() {
        let db = fixture();
        input(
            &db,
            "z-first",
            "accepted",
            "unadmitted",
            "first",
            Value::Null,
            false,
        );
        input(
            &db,
            "a-second",
            "held",
            "unknown",
            "second",
            serde_json::json!({"kind":"model","instance_id":"i","thread_id":"sender-thread","run_id":"r","turn_id":"t","execution_id":"e"}),
            true,
        );
        input(
            &db,
            "removed-but-admitted",
            "accepted",
            "admitted",
            "removed",
            Value::Null,
            false,
        );
        input(
            &db,
            "selected",
            "accepted",
            "unadmitted",
            "selected",
            Value::Null,
            false,
        );
        input(
            &db,
            "cancelled",
            "cancelled",
            "unadmitted",
            "cancelled",
            Value::Null,
            false,
        );
        db.execute("INSERT INTO thread_path VALUES('thread','selected')", [])
            .unwrap();
        let before = pending(&db, "thread").unwrap();
        assert_eq!(
            before
                .items
                .iter()
                .map(|item| item.message_id.as_str())
                .collect::<Vec<_>>(),
            ["z-first", "a-second"]
        );
        assert_eq!(before.total, 2);
        assert!(before.items[0].sender.thread_id.is_none());
        assert_eq!(
            before.items[1].sender.thread_id.as_deref(),
            Some("sender-thread")
        );
        assert!(
            before.items[1].delivery_status == DeliveryStatus::Held
                && before.items[1].admission_uncertain
        );
        let tx = db.unchecked_transaction().unwrap();
        tx.execute("INSERT INTO thread_path VALUES('thread','z-first')", [])
            .unwrap();
        let after = pending(&tx, "thread").unwrap();
        let selected: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread_path WHERE node_id='z-first')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(selected && after.items.iter().all(|item| item.message_id != "z-first"));
        tx.commit().unwrap();
    }
    #[test]
    fn queue_bounds_rows_and_unicode_excerpts_without_hiding_the_total() {
        let db = fixture();
        for index in 0..130 {
            input(
                &db,
                &format!("message-{index}"),
                "accepted",
                "unadmitted",
                &"日".repeat(700),
                Value::Null,
                false,
            );
        }
        let queue = pending(&db, "thread").unwrap();
        assert!(!queue.total_exact);
        assert!(queue.total >= queue.items.len() as u64 && queue.total <= 130);
        assert_eq!(queue.items.len(), 128);
        assert!(
            queue
                .items
                .iter()
                .all(|item| item.excerpt.chars().count() == 512 && item.excerpt_truncated)
        );
        assert_eq!(queue.items[127].message_id, "message-127");
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::*;
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    fn branch_thread(db: &Connection, id: &str, parent: Option<&str>, nodes: &[&str]) {
        db.execute(
            "INSERT INTO thread(id,parent_thread_id,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,?2,'/','','p','m','now')",
            rusqlite::params![id, parent],
        )
        .unwrap();
        for (ordinal, node) in nodes.iter().enumerate() {
            let kind = if node.starts_with("u:") {
                "user"
            } else {
                "assistant"
            };
            let payload = serde_json::json!({"role": kind, "content": [{"type": "input_text", "text": node}]}).to_string();
            db.execute(
                "INSERT OR IGNORE INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES(?1,?2,?3,?4,?5)",
                rusqlite::params![node, kind, format!("2026-11-01T00:00:{ordinal:02}Z"), payload, payload.len() as i64],
            )
            .unwrap();
            db.execute(
                "INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES(?1,?2,?3)",
                rusqlite::params![id, ordinal as i64, node],
            )
            .unwrap();
        }
        crate::history::divergence::settle(db, id).unwrap();
    }

    /// A popular fork point does not make an ordinary History read enumerate
    /// its membership: in the serialized reply the group that exceeds the
    /// inline bound is omitted, and the rows and a smaller marker on the same
    /// page stay.
    #[test]
    fn a_popular_fork_point_keeps_the_ordinary_rows_and_omits_its_inline_marker() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        let trunk = ["u:1", "a:2", "u:3", "a:4", "u:5"];
        branch_thread(&db, "T", None, &trunk);
        let popular = crate::history::branches::INLINE_MARKER_THREADS;
        for i in 0..popular {
            let tip = format!("c{i}");
            branch_thread(&db, &tip, Some("T"), &["u:1", "a:2", tip.as_str()]);
        }
        branch_thread(
            &db,
            "near",
            Some("T"),
            &["u:1", "a:2", "u:3", "a:4", "near:5"],
        );
        let args = HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            thread_id: "T".into(),
            include_observation: true,
            observe_node_ids: Vec::new(),
            items: false,
            ordinal: None,
            node_id: Some("a:2".into()),
            expect_node_id: None,
            before: 0,
            after: 2,
            excerpt_chars: 0,
        };
        let tx = db.transaction().unwrap();
        let window = hydrate_observed_window(&tx, &args, 1).unwrap();
        tx.commit().unwrap();
        // The serialized reply is what the frame owner admits.
        let reply = history::rpc::finish(
            "history.window",
            "popular-fork",
            serde_json::to_value(window).unwrap(),
        )
        .unwrap();
        assert_eq!(
            reply["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["node_id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["a:2", "u:3", "a:4"]
        );
        let branches = reply["observation"]["branches"].as_array().unwrap();
        assert_eq!(branches.len(), 1, "{reply}");
        assert_eq!(branches[0]["anchor_node_id"], "a:4");
        assert_eq!(
            branches[0]["alternatives"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["thread_id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["T", "near"]
        );
    }

    #[test]
    fn selected_failed_tool_observation_does_not_read_raw_output() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES('target-run','thread','live','now');
            INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('target-run','thread','target-run','running','now');
        ").unwrap();
        crate::control::test_support::seed_failed_history_tool(&db).unwrap();
        let args = HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            thread_id: "thread".into(),
            include_observation: true,
            observe_node_ids: Vec::new(),
            items: false,
            ordinal: None,
            node_id: Some("no-raw-node".into()),
            expect_node_id: None,
            before: 0,
            after: 0,
            excerpt_chars: 0,
        };
        db.authorizer(Some(|context: AuthContext<'_>| match context.action {
            AuthAction::Read {
                table_name: "output_chunk",
                column_name: "bytes",
            } => Authorization::Deny,
            _ => Authorization::Allow,
        }))
        .unwrap();
        let window = hydrate_observed_window(&db, &args, 1).unwrap();
        let observed = window.observation.unwrap();
        assert!(
            observed
                .tools
                .calls
                .iter()
                .any(|call| call.node_id == "no-raw-node"
                    && call.execution_id.as_deref() == Some("no-raw-exec")
                    && call.shell_exit_code == Some(1))
        );
    }
}
