//! The owned summary transaction shared by closed, overflow, and active-Turn
//! entry points. Request trials end here; adoption performs atomic revalidation.
use super::*;
use crate::compaction::boundary::WaitCancellation;
use crate::model;

/// Request construction consumes an already-resolved output policy.
pub(super) struct SummaryRequest<'a, 'boundary> {
    pub(super) snapshot: Snapshot,
    pub(super) original: Range<usize>,
    pub(super) cancel: CancellationToken,
    pub(super) ledger: &'a mut usage::SummaryRequests,
    pub(super) boundary: Option<&'a mut boundary::Boundary<'boundary>>,
    pub(super) automatic: Option<AutomaticStage>,
    pub(super) drop_all_reasoning: bool,
    pub(super) active: Option<policy::ActiveTurnPlan>,
    pub(super) requested_limit: Option<u64>,
    pub(super) request_run: Option<String>,
}

#[derive(Clone, Debug)]
pub(super) struct RequestGroupText<'a> {
    pub(super) text: &'a str,
    pub(super) projection_weight: u128,
    pub(super) source_count: u64,
    pub(super) stamps: Vec<super::summary::FinalRSource>,
}
pub(super) struct SummaryMaterial<'a> {
    pub(super) thread: &'a str,
    pub(super) profile: &'a str,
    pub(super) model: &'a str,
    pub(super) effort: Option<&'a str>,
    pub(super) groups: &'a [RequestGroupText<'a>],
}
fn snapshot_request_groups<'a>(
    snapshot: &Snapshot,
    range: Range<usize>,
    rendered: &'a [String],
) -> Vec<RequestGroupText<'a>> {
    snapshot.groups[range]
        .iter()
        .zip(rendered)
        .map(|(group, text)| RequestGroupText {
            text,
            projection_weight: group
                .sources
                .iter()
                .map(|source| edit::projection_characters(&source.payload, snapshot.epoch) as u128)
                .sum(),
            source_count: group.sources.len() as u64,
            stamps: group
                .sources
                .iter()
                .map(|source| {
                    super::summary::final_r_source(
                        source,
                        group.complete,
                        snapshot.protected.contains(&source.id),
                    )
                })
                .collect(),
        })
        .collect()
}
impl SummaryMaterial<'_> {
    pub(super) fn selected_text(&self, range: Range<usize>) -> String {
        self.groups[range]
            .iter()
            .map(|group| group.text)
            .collect::<Vec<_>>()
            .join("\n\n")
    }
    pub(super) fn source_count(&self, range: Range<usize>) -> u64 {
        self.groups[range]
            .iter()
            .map(|group| group.source_count)
            .sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OutputLimit(pub(super) u64);
pub(super) fn resolved_limit(
    manual: Option<u64>,
    thread: Option<u64>,
    connection: Option<&crate::config::Connection>,
    compaction: &crate::config::Compaction,
) -> OutputLimit {
    OutputLimit(
        crate::config::SummarySettings::resolve(None, thread, connection, manual, compaction)
            .output_characters,
    )
}

pub(super) fn request(
    input: &SummaryMaterial<'_>,
    selected: Range<usize>,
    limit: OutputLimit,
) -> Value {
    model::response_request(
        input.model,
        vec![
            json!({"role":"developer","content":[{"type":"input_text","text":format!("{SUMMARY_PROMPT}{KEEP_INSTRUCTIONS} Maximum output length: {} characters.",limit.0)}]}),
            json!({"role":"user","content":[{"type":"input_text","text":input.selected_text(selected)}]}),
        ],
        input.effort,
        false,
    )
}

/// Overflow final-summary range: path start, excluding latest and first unsafe.
/// Active selection has different rules and must not reuse this boundary.
pub(super) fn overflow_prefix(snapshot: &Snapshot) -> Range<usize> {
    let stop = snapshot.groups.len().saturating_sub(1);
    let end = (0..stop)
        .find(|&i| !range::group_is_safe(snapshot, i))
        .unwrap_or(stop);
    0..end
}

/// USER-confirmed: measure saved selected-group projection characters only;
/// fixed instructions and extra_sources never participate in halving weights.
/// Only a classified context refusal calls this. Transient retry stays with
/// the existing HTTP request retry mechanism, never this range transformation.
fn half_prefix_weights(weights: &[u128], selected: Range<usize>) -> Option<Range<usize>> {
    if selected.len() <= 1 {
        return None;
    }
    let weights = &weights[selected.clone()];
    let half = weights.iter().sum::<u128>() / 2;
    let (mut total, mut count) = (0u128, 0usize);
    for weight in weights.iter().take(weights.len() - 1) {
        if total + weight > half {
            break;
        }
        total += weight;
        count += 1;
    }
    Some(selected.start..selected.start + count.max(1))
}
pub(super) fn half_input_prefix(
    input: &SummaryMaterial<'_>,
    selected: Range<usize>,
) -> Option<Range<usize>> {
    let weights = input
        .groups
        .iter()
        .map(|group| group.projection_weight)
        .collect::<Vec<_>>();
    half_prefix_weights(&weights, selected)
}

#[cfg(test)]
fn half_prefix(snapshot: &Snapshot, selected: Range<usize>) -> Option<Range<usize>> {
    let weights = snapshot
        .groups
        .iter()
        .map(|group| {
            group
                .sources
                .iter()
                .map(|source| edit::projection_characters(&source.payload, snapshot.epoch) as u128)
                .sum()
        })
        .collect::<Vec<_>>();
    half_prefix_weights(&weights, selected)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Done,
    RetryPrefix(Range<usize>),
    Failed,
}

fn after_input_classified_result(
    input: &SummaryMaterial<'_>,
    selected: Range<usize>,
    result: Result<(), &model::ModelError>,
    shrink: bool,
    eligible: impl FnOnce(Range<usize>) -> bool,
) -> Next {
    match result {
        Ok(()) => Next::Done,
        Err(_) if shrink => {
            match half_input_prefix(input, selected).filter(|prefix| eligible(prefix.clone())) {
                Some(prefix) => Next::RetryPrefix(prefix),
                None => Next::Failed,
            }
        }
        Err(_) => Next::Failed,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AdoptionSize {
    pub(crate) exceeded_output_limit: bool,
}
/// Output cap is a request instruction, not a resend/quality gate.
#[cfg(test)]
pub(super) fn adoption_size(
    original: u64,
    summary: u64,
    limit: OutputLimit,
) -> Option<AdoptionSize> {
    (summary < original).then_some(AdoptionSize {
        exceeded_output_limit: summary > limit.0,
    })
}

pub(super) fn is_typed_refusal(output: &[Value]) -> bool {
    output.iter().any(|item| {
        item.get("type").and_then(Value::as_str) == Some("message")
            && item
                .get("content")
                .and_then(Value::as_array)
                .is_some_and(|parts| {
                    parts
                        .iter()
                        .any(|part| part.get("type").and_then(Value::as_str) == Some("refusal"))
                })
    })
}

/// One real HTTP request loop; the owner derives the retry range and performs adoption.
pub(super) enum DispatchOwner<'a, 'b> {
    Manual {
        boundary: Option<&'a mut boundary::Boundary<'b>>,
        markers: Vec<super::summary::FinalRSource>,
    },
    Gc,
}
pub(super) struct DispatchRequest<'a, 'b> {
    pub(super) input: &'a SummaryMaterial<'a>,
    pub(super) owner: DispatchOwner<'a, 'b>,
    pub(super) request_run: Option<&'a str>,
    pub(super) selected: Range<usize>,
    pub(super) limit: OutputLimit,
    pub(super) cancel: &'a CancellationToken,
    pub(super) ledger: &'a mut usage::SummaryRequests,
    pub(super) eligible: Box<dyn Fn(Range<usize>) -> bool + Send + 'a>,
}

struct SummaryCaller<'a, 'o, 'b> {
    owner: &'a mut DispatchOwner<'o, 'b>,
    input: &'a SummaryMaterial<'a>,
    selected: Range<usize>,
    limit: OutputLimit,
    ledger: &'a mut usage::SummaryRequests,
}

impl model::request_path::RequestCaller for SummaryCaller<'_, '_, '_> {
    type Context = ();

    fn pause<'a, T: Send + 'a>(
        &'a mut self,
        cancel: &'a CancellationToken,
        wait: impl Future<Output = T> + Send + 'a,
    ) -> futures_util::future::BoxFuture<'a, Option<T>> {
        Box::pin(async move {
            match self.owner {
                DispatchOwner::Manual {
                    boundary: Some(boundary),
                    ..
                } => boundary
                    .pause(cancel, WaitCancellation::Interruptible, wait)
                    .await
                    .ok(),
                _ => Some(wait.await),
            }
        })
    }

    async fn prepare(
        &mut self,
        _: bool,
    ) -> Result<Option<model::request_path::PreparedInput<()>>, ApiError> {
        use model::request_path::{AttemptAdmission, AttemptKind, AttemptScope, PreparedInput};
        let payload = request(self.input, self.selected.clone(), self.limit);
        let stamps = self.input.groups[self.selected.clone()]
            .iter()
            .flat_map(|group| group.stamps.iter().cloned())
            .collect::<Vec<_>>();
        let started = timestamp();
        if self.ledger.group.started_at.is_empty() {
            self.ledger.group.started_at.clone_from(&started);
        }
        let group = self.ledger.group.clone();
        let turn = self.ledger.turn_id.clone();
        let thread = self.input.thread.to_owned();
        let profile = self.input.profile.to_owned();
        let model = self.input.model.to_owned();
        let effort = self.input.effort.map(str::to_owned);
        let admission = AttemptAdmission {
            scope: AttemptScope {
                kind: AttemptKind::Summary,
                thread: thread.clone(),
                turn,
                generation: 0,
                selection_revision: 0,
                reasoning_epoch: 0,
            },
            profile,
            model,
            effort,
            manifest: json!({"summary":group}),
            started_at: started,
        };
        let markers = match self.owner {
            DispatchOwner::Manual { markers, .. } => markers.clone(),
            DispatchOwner::Gc => Vec::new(),
        };
        let qualify = Box::new(
            move |tx: &rusqlite::Transaction<'_>, _: &mut AttemptAdmission| {
                super::summary::qualify_r(tx, &thread, &stamps, &markers)?;
                Ok(true)
            },
        );
        Ok(Some(PreparedInput {
            payload,
            context: (),
            admission,
            qualify,
            link: None,
        }))
    }

    fn received(&mut self, usage: crate::usage::StandardUsage) {
        self.ledger.observe(usage);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Dispatched {
    pub(crate) selected: Range<usize>,
    pub(crate) response: model::ModelResponse,
    pub(crate) size: AdoptionSize,
}
impl Compactor {
    pub(super) async fn summarize_single(
        &self,
        request: SummaryRequest<'_, '_>,
    ) -> Result<CompactResult, ApiError> {
        let SummaryRequest {
            snapshot,
            original,
            cancel,
            ledger,
            boundary,
            automatic,
            drop_all_reasoning,
            active,
            requested_limit,
            request_run,
        } = request;
        let region = if active.is_some() {
            Region::Active
        } else {
            Region::Closed
        };
        let valid = |span: Range<usize>| {
            if active.is_some() {
                !span.is_empty()
                    && span.clone().all(|i| range::group_is_safe(&snapshot, i))
                    && snapshot.groups[span].iter().any(|g| {
                        g.tool
                            || g.sources
                                .iter()
                                .any(|s| s.payload.get("spill_version").is_some())
                    })
            } else {
                range::validate(
                    &snapshot,
                    std::slice::from_ref(&span),
                    range::RangeMode::Summary,
                )
                .is_ok()
            }
        };
        if !valid(original.clone()) {
            return Err(invalid("No safe summary range"));
        }
        let thread_limit = snapshot
            .summary_max_chars
            .map(|n| u64::try_from(n).map_err(|_| invalid("Invalid saved summary character limit")))
            .transpose()?;
        let limit = resolved_limit(
            requested_limit,
            thread_limit,
            self.config.connections.get(&snapshot.profile),
            &crate::config::Compaction::default(),
        );
        let identity = failure_identity(&snapshot.thread, &snapshot, original.clone(), limit)
            .ok_or_else(|| invalid("No summary range"))?;
        let provider_identity = if automatic.is_some() {
            self.owner_instance_id
                .as_deref()
                .and_then(|owner| provider_identity(&identity, &snapshot, owner))
        } else {
            None
        };
        let thread = snapshot.thread.clone();
        let slot_key = region.key(&thread);
        let observed = self
            .database
            .call(move |db| failure_memory::read(db, &slot_key))
            .await
            .map_err(storage_error)?;
        if failure_memory::blocks(&observed, &identity.0, provider_identity.as_deref()) {
            let message = match &observed {
                failure_memory::SlotRead::Exact(saved) if saved == &identity.0 => {
                    "This summary range already failed deterministically; original path retained"
                }
                _ => {
                    "This provider summary invocation already failed in the current Run/Turn; original path retained"
                }
            };
            return Err(discard::failed(
                discard::FailureReason::RetrySuppressed,
                discard::FailureOrigin::Preparation,
                message,
            ));
        }
        let rendered_groups: Vec<String> = snapshot.groups[original.clone()]
            .iter()
            .map(|group| {
                group
                    .sources
                    .iter()
                    .map(|source| render(source, snapshot.epoch))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .collect();
        let material_groups =
            snapshot_request_groups(&snapshot, original.clone(), &rendered_groups);
        let material = SummaryMaterial {
            thread: &snapshot.thread,
            profile: &snapshot.profile,
            model: &snapshot.model,
            effort: snapshot.effort.as_deref(),
            groups: &material_groups,
        };
        let base = original.start;
        let dispatched = self
            .dispatch_single_summary(DispatchRequest {
                input: &material,
                request_run: request_run.as_deref(),
                owner: DispatchOwner::Manual {
                    boundary,
                    markers: snapshot
                        .extra_sources
                        .iter()
                        .map(|source| {
                            super::summary::final_r_source(
                                source,
                                true,
                                snapshot.protected.contains(&source.id),
                            )
                        })
                        .collect(),
                },
                selected: 0..material_groups.len(),
                limit,
                cancel: &cancel,
                ledger,
                eligible: Box::new(move |local| valid(base + local.start..base + local.end)),
            })
            .await;
        let dispatched = match dispatched {
            Ok(result) => result,
            Err(error) => {
                let cause = discard::cause(&error);
                let stored_value = if cause.deterministic() {
                    Some(identity.0.clone())
                } else if matches!(
                    cause,
                    discard::Outcome::Failed {
                        reason: discard::FailureReason::ProviderError,
                        origin: discard::FailureOrigin::ProviderResponse,
                        ..
                    }
                ) {
                    provider_identity.clone()
                } else {
                    None
                };
                if let Some(value) = stored_value {
                    let thread = snapshot.thread.clone();
                    let observation = observed.clone();
                    let cancel = cancel.clone();
                    let owner_lifetime = self.owner_lifetime.clone();
                    self.database
                        .call(move |db| {
                            let tx = db.transaction()?;
                            let wrote = remember_failure_qualified(
                                &tx,
                                QualifiedWrite {
                                    cancel: &cancel,
                                    owner_lifetime: owner_lifetime.as_ref(),
                                    thread: &thread,
                                    region,
                                    observed: &observation,
                                    value: &value,
                                },
                            )?;
                            tx.commit()?;
                            Ok(wrote)
                        })
                        .await
                        .map_err(storage_error)?;
                }
                return Err(error);
            }
        };
        let selected =
            original.start + dispatched.selected.start..original.start + dispatched.selected.end;
        let sources: Vec<Source> = snapshot.groups[selected.clone()]
            .iter()
            .flat_map(|g| g.sources.clone())
            .collect();
        let originals: Vec<String> = sources.iter().map(|s| s.id.clone()).collect();
        let text_chars = dispatched.response.text.chars().count();
        let source_chars = sources
            .iter()
            .map(|s| edit::projection_characters(&s.payload, snapshot.epoch))
            .sum::<u64>();
        let reaches_latest = active.is_some()
            && snapshot
                .groups
                .iter()
                .rposition(|g| g.complete && g.tool)
                .is_some_and(|latest| selected.end == latest + 1);
        let summary_text = match &active {
            Some(plan) if reaches_latest => active_turn_summary_text(
                &originals,
                plan.messages.len(),
                true,
                &dispatched.response.text,
                Some(&latest_round_text(&snapshot.groups[plan.latest])),
            ),
            Some(plan) => active_turn_summary_text(
                &originals,
                plan.messages.len(),
                false,
                &dispatched.response.text,
                None,
            ),
            None => dispatched.response.text.clone(),
        };
        let drop_all_reasoning = drop_all_reasoning || (active.is_some() && !reaches_latest);
        let mut kept_reasoning = Vec::new();
        if let Some(plan) = &active
            && reaches_latest
        {
            kept_reasoning = snapshot.groups[plan.latest]
                .sources
                .iter()
                .filter(|source| source.payload["type"] == "tool_call")
                .map(|source| source.id.clone())
                .collect();
        }
        let scope = active.as_ref().map(|_| {
            if reaches_latest {
                "active_turn_middle"
            } else {
                "active_turn_prefix"
            }
        });
        let identities = sources
            .iter()
            .map(|source| SummarySourceIdentity {
                id: &source.id,
                revision: source.revision,
                hash: &source.hash,
                attachments: &source.attachments,
                marker_adapter: summary_marker_item(&source.payload).is_some(),
            })
            .collect::<Vec<_>>();
        let artifact = summary_artifact(SummaryArtifactInput {
            profile: &snapshot.profile,
            model: &snapshot.model,
            effort: snapshot.effort.as_deref(),
            epoch: snapshot.epoch,
            sources: &identities,
            source_ids: &originals,
            text: &summary_text,
            usage: ledger.usage(),
            output_limit_exceeded: dispatched.size.exceeded_output_limit,
            scope,
            kept_reasoning_ids: &kept_reasoning,
            reasoning_epoch: (active.is_some() || drop_all_reasoning).then_some(
                if drop_all_reasoning {
                    snapshot.epoch + 1
                } else {
                    snapshot.epoch
                },
            ),
        });
        let projected = artifact.projection_characters;
        let payload = artifact.payload;
        if projected >= source_chars {
            let thread = snapshot.thread.clone();
            let observation = observed.clone();
            let cancel = cancel.clone();
            let owner_lifetime = self.owner_lifetime.clone();
            self.database
                .call(move |db| {
                    let tx = db.transaction()?;
                    let wrote = remember_failure_qualified(
                        &tx,
                        QualifiedWrite {
                            cancel: &cancel,
                            owner_lifetime: owner_lifetime.as_ref(),
                            thread: &thread,
                            region,
                            observed: &observation,
                            value: &identity.0,
                        },
                    )?;
                    tx.commit()?;
                    Ok(wrote)
                })
                .await
                .map_err(storage_error)?;
            return Err(discard::failed(
                discard::FailureReason::NotShrinking,
                discard::FailureOrigin::OutputValidation,
                "Summary does not shrink its original source projection; original path retained",
            ));
        }
        let adoption = SummaryAdoption {
            automatic,
            removed_characters: (source_chars - projected) as u64,
            snapshot,
            sources,
            payload,
            input_key: artifact.input_key,
            start: selected.start,
            count: selected.end,
            result: CompactResult {
                source_characters: Some(source_chars as u64),
                summary_characters: Some(text_chars as u64),
                summary_limit: Some(limit.0),
                model_requests: Some(ledger.usage().requests as usize),
                source_nodes: originals.len(),
                original_node_ids: originals,
                summary_usage: Some(ledger.usage().clone()),
                ..Default::default()
            },
        };
        let config = self.config.clone();
        self.database
            .call(move |db| {
                let tx = db.transaction()?;
                let result = adoption.adopt_tx(&tx, &config, &cancel)?;
                tx.commit()?;
                Ok(result)
            })
            .await
            .map_err(storage_error)
    }

    pub(super) async fn dispatch_single_summary(
        &self,
        request: DispatchRequest<'_, '_>,
    ) -> Result<Dispatched, ApiError> {
        let DispatchRequest {
            input,
            mut owner,
            request_run,
            selected,
            limit,
            cancel,
            ledger,
            eligible,
        } = request;
        let connection = self.config.connections.get(input.profile).ok_or_else(|| {
            discard::attach(
                ApiError::new(ErrorCode::ConfigInvalid, "Connection not found"),
                discard::Outcome::Failed {
                    reason: discard::FailureReason::Unclassified,
                    origin: discard::FailureOrigin::Preparation,
                    http_status: None,
                    provider_status: None,
                    provider_status_source: None,
                    final_group_count: None,
                    final_source_nodes: None,
                },
            )
        })?;
        let client = self.clients.get(input.profile).map_err(|e| {
            discard::attach(
                invalid(&e.to_string()),
                discard::Outcome::Failed {
                    reason: discard::FailureReason::Unclassified,
                    origin: discard::FailureOrigin::Preparation,
                    http_status: None,
                    provider_status: None,
                    provider_status_source: None,
                    final_group_count: None,
                    final_source_nodes: None,
                },
            )
        })?;
        let mut budget = model::request_path::RetryBudget::default();
        let mut trial = Trial::new(selected).ok_or_else(|| invalid("No summary range"))?;
        loop {
            if cancel.is_cancelled() {
                return Err(discard::rejected(
                    discard::RejectionReason::Cancelled,
                    "Compaction cancelled; original path retained",
                ));
            }
            let selected = trial
                .selected()
                .ok_or_else(|| invalid("Summary trial already ended"))?;
            let result = {
                use model::request_path::{AttemptKind, Execution, RequestScope, execute_request};
                let mut caller = SummaryCaller {
                    owner: &mut owner,
                    input,
                    selected: selected.clone(),
                    limit,
                    ledger,
                };
                match execute_request(
                    RequestScope {
                        database: &self.database,
                        client: &client,
                        connection,
                        kind: AttemptKind::Summary,
                        run: request_run,
                        adapt_after_transient: false,
                    },
                    &mut caller,
                    &mut budget,
                    cancel,
                    &mut Vec::new(),
                )
                .await?
                {
                    Execution::Finished { outcome, .. } => *outcome,
                    Execution::BudgetExhausted => {
                        return Err(ApiError::new(
                            ErrorCode::IoFailed,
                            "Summary retry budget exhausted; original path retained",
                        )
                        .details(json!({"reason":"retry_budget_exhausted"})));
                    }
                    Execution::AdaptationSuggested { .. } => {
                        unreachable!("Summary does not request Driver adaptation")
                    }
                    Execution::InputChanged | Execution::Fenced | Execution::RunCeilingReached => {
                        return Err(discard::rejected(
                            discard::RejectionReason::Cancelled,
                            "Compaction cancelled; original path retained",
                        ));
                    }
                }
            };
            let response = match result {
                Ok(response) => response,
                Err(failure) => {
                    if cancel.is_cancelled() {
                        return Err(discard::failed(
                            discard::FailureReason::Cancelled,
                            discard::FailureOrigin::Cancellation,
                            "Compaction cancelled; original path retained",
                        ));
                    }
                    let actual_status = failure.facts.status;
                    let veto_halving = matches!(actual_status, Some(401 | 403 | 404 | 429))
                        || failure.error.usage_limit.is_some();
                    let context_refusal = failure.error.is_context_limit() && !veto_halving;
                    let complete_http_refusal = failure.facts.http_error_complete
                        && failure.error.kind == "provider"
                        && failure.error.status == actual_status
                        && matches!(actual_status, Some(400 | 413 | 422));
                    let trusted_stream_refusal = failure.facts.terminal_received
                        && actual_status.is_some_and(|status| (200..=299).contains(&status))
                        && failure.error.kind == "provider"
                        && failure
                            .error
                            .stream_provider_status
                            .is_some_and(|witness| matches!(witness.value, 400 | 413 | 422));
                    let input_refusal =
                        !veto_halving && (complete_http_refusal || trusted_stream_refusal);
                    let shrink = context_refusal || input_refusal;
                    if !shrink {
                        // Keep the provider's reason: the user needs it to act
                        // (credentials, quota, a rejected request).
                        let cause = discard::model_cause(&failure.error, failure.facts.status);
                        return Err(discard::attach(
                            invalid(&format!(
                                "Summary request failed; original path retained: {}",
                                failure.error.message
                            ))
                            .details(json!({
                                "provider_status": failure.error.status,
                                "provider_code": failure.error.provider_code,
                            })),
                            cause,
                        ));
                    }
                    match trial.finish_input(input, Err(&failure.error), shrink, &eligible) {
                        Next::RetryPrefix(_) => continue,
                        Next::Done | Next::Failed => {
                            if context_refusal {
                                let groups = trial.selected.end - trial.selected.start;
                                let nodes = input.source_count(trial.selected.clone());
                                return Err(discard::attach(
                                    invalid(
                                        "Summary context refusal at final eligible prefix; original path retained",
                                    ),
                                    discard::Outcome::Failed {
                                        reason: discard::FailureReason::ContextLimitTerminal,
                                        origin: discard::FailureOrigin::ProviderResponse,
                                        http_status: actual_status
                                            .filter(|s| (100..=599).contains(s)),
                                        provider_status: None,
                                        provider_status_source: None,
                                        final_group_count: Some(groups as u64).filter(|n| *n > 0),
                                        final_source_nodes: Some(nodes).filter(|n| *n > 0),
                                    },
                                ));
                            }
                            if input_refusal && trial.selected.len() == 1 {
                                let nodes = input.source_count(trial.selected.clone());
                                return Err(discard::attach(
                                    invalid(
                                        "Summary input refused at minimum eligible group; original path retained",
                                    ),
                                    discard::Outcome::Failed {
                                        reason: discard::FailureReason::RejectedAtMinimum,
                                        origin: discard::FailureOrigin::ProviderResponse,
                                        http_status: actual_status
                                            .filter(|s| (100..=599).contains(s)),
                                        provider_status: failure
                                            .error
                                            .stream_provider_status
                                            .map(|witness| witness.value),
                                        provider_status_source: failure
                                            .error
                                            .stream_provider_status
                                            .map(|witness| witness.source),
                                        final_group_count: Some(1),
                                        final_source_nodes: Some(nodes).filter(|n| *n > 0),
                                    },
                                ));
                            }
                            let cause = discard::model_cause(&failure.error, actual_status);
                            return Err(discard::attach(
                                invalid("Summary request failed; original path retained"),
                                cause,
                            ));
                        }
                    }
                }
            };
            if is_typed_refusal(&response.output) {
                return Err(discard::failed(
                    discard::FailureReason::Refused,
                    discard::FailureOrigin::OutputValidation,
                    "Summary was refused; original path retained",
                ));
            }
            if response.text.trim().is_empty() {
                return Err(discard::failed(
                    discard::FailureReason::Empty,
                    discard::FailureOrigin::OutputValidation,
                    "Summary was empty; original path retained",
                ));
            }
            // The adoption caller checks the final saved projection, including
            // fixed sources and metadata, against the actual replaced sources.
            // Raw response text length is not a second, different shrink gate.
            let size = AdoptionSize {
                exceeded_output_limit: response.text.chars().count() as u64 > limit.0,
            };
            let _ = trial.finish_input(input, Ok(()), false, |_| true);
            return Ok(Dispatched {
                selected,
                response,
                size,
            });
        }
    }
}

/// Claude recommendation adopted by leader: two latest slots, not a history.
#[derive(Clone, Copy)]
pub(super) enum Region {
    Closed,
    Active,
}
impl Region {
    pub(super) fn key(self, thread: &str) -> String {
        let kind = match self {
            Self::Closed => "closed",
            Self::Active => "active",
        };
        format!("compact.deterministic_range_failure.{kind}.{thread}")
    }
}
/// Capture ONCE before halving: original endpoints and request settings.
#[derive(Clone)]
pub(super) struct FailureIdentity(String);
impl FailureIdentity {
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}
pub(super) fn provider_identity(
    identity: &FailureIdentity,
    snapshot: &Snapshot,
    owner_instance_id: &str,
) -> Option<String> {
    let run = snapshot.run_fence.as_deref()?;
    let (turn, generation) = snapshot.turn_fence.as_ref()?;
    let generation = u64::try_from(*generation).ok()?;
    Some(failure_memory::provider_turn_key(
        &identity.0,
        run,
        turn,
        generation,
        owner_instance_id,
    ))
}

pub(super) fn failure_identity(
    thread: &str,
    snapshot: &Snapshot,
    original: Range<usize>,
    limit: OutputLimit,
) -> Option<FailureIdentity> {
    let groups = snapshot.groups.get(original)?;
    let first = groups.iter().flat_map(|g| g.sources.iter()).next()?;
    let last = groups
        .iter()
        .rev()
        .flat_map(|g| g.sources.iter().rev())
        .next()?;
    Some(failure_identity_fields(
        thread,
        &first.id,
        &last.id,
        &snapshot.profile,
        &snapshot.model,
        limit,
    ))
}

pub(super) fn failure_identity_fields(
    thread: &str,
    first: &str,
    last: &str,
    profile: &str,
    model: &str,
    limit: OutputLimit,
) -> FailureIdentity {
    FailureIdentity(crate::digest::sha256_hex(
        serde_json::to_vec(&json!([thread, first, last, profile, model, limit.0]))
            .expect("identity serializes"),
    ))
}

/// Retry cursor retains the original identity while only its trial range changes.
pub(super) struct Trial {
    #[cfg(test)]
    identity: FailureIdentity,
    selected: Range<usize>,
    terminal: bool,
}
impl Trial {
    pub(super) fn new(original: Range<usize>) -> Option<Self> {
        (!original.is_empty()).then_some(Self {
            #[cfg(test)]
            identity: FailureIdentity(String::new()),
            selected: original,
            terminal: false,
        })
    }
    #[cfg(test)]
    fn with_identity(original: Range<usize>, identity: FailureIdentity) -> Option<Self> {
        (!original.is_empty()).then_some(Self {
            identity,
            selected: original,
            terminal: false,
        })
    }
    pub(super) fn selected(&self) -> Option<Range<usize>> {
        (!self.terminal).then(|| self.selected.clone())
    }
    pub(super) fn finish_input(
        &mut self,
        input: &SummaryMaterial<'_>,
        result: Result<(), &model::ModelError>,
        shrink: bool,
        eligible: impl FnOnce(Range<usize>) -> bool,
    ) -> Next {
        if self.terminal {
            return Next::Done;
        }
        let next =
            after_input_classified_result(input, self.selected.clone(), result, shrink, eligible);
        match &next {
            Next::RetryPrefix(prefix) => self.selected = prefix.clone(),
            Next::Done | Next::Failed => self.terminal = true,
        }
        next
    }
}

pub(super) fn remember_failure(
    tx: &rusqlite::Transaction<'_>,
    thread: &str,
    region: Region,
    observed: &failure_memory::SlotRead,
    value: &str,
) -> Result<bool, StorageError> {
    failure_memory::write(tx, &region.key(thread), observed, value)
}
pub(super) struct QualifiedWrite<'a> {
    pub cancel: &'a CancellationToken,
    pub owner_lifetime: Option<&'a CancellationToken>,
    pub thread: &'a str,
    pub region: Region,
    pub observed: &'a failure_memory::SlotRead,
    pub value: &'a str,
}
pub(super) fn remember_failure_qualified(
    tx: &rusqlite::Transaction<'_>,
    write: QualifiedWrite<'_>,
) -> Result<bool, StorageError> {
    let QualifiedWrite {
        cancel,
        owner_lifetime,
        thread,
        region,
        observed,
        value,
    } = write;
    if cancel.is_cancelled() || owner_lifetime.is_some_and(CancellationToken::is_cancelled) {
        return Ok(false);
    }
    remember_failure(tx, thread, region, observed, value)
}

#[cfg(test)]
pub(super) fn same_failed_range(
    db: &rusqlite::Connection,
    thread: &str,
    region: Region,
    identity: &FailureIdentity,
) -> Result<bool, StorageError> {
    Ok(matches!(
        failure_memory::read(db, &region.key(thread))?,
        failure_memory::SlotRead::Exact(saved) if saved == identity.0
    ))
}

/// Fixed model-facing notice for an active-Turn summary (#181): covered tools
/// already ran, so the model must not repeat them blindly.
pub(super) fn active_turn_summary_text(
    originals: &[String],
    retained: usize,
    latest_included: bool,
    summary: &str,
    latest_round: Option<&str>,
) -> String {
    let notice = active_turn_notice(originals, retained, latest_included);
    match latest_round {
        Some(latest) => format!("{notice}\n\n{summary}\n\n{latest}"),
        None => format!("{notice}\n\n{summary}"),
    }
}

fn active_turn_notice(originals: &[String], retained: usize, latest_included: bool) -> String {
    let first = originals.first().map_or("", String::as_str);
    let order = if retained > 0 {
        format!(
            " {retained} user message(s) delivered during the summarized work are kept under User instructions to keep; their order relative to its steps may differ from the original. When exact order matters, follow the originals with shellboy history relations --node {first} --relation next."
        )
    } else {
        String::new()
    };
    let latest = if latest_included {
        " The latest tool round is included as text at the end."
    } else {
        ""
    };
    format!(
        "Shellboy context notice: the tool work below in the active Turn was summarized, replacing {} source nodes ({first} through {}). The tools it describes were already executed and their side effects remain; inspect the current state before repeating an operation.{latest}{order}",
        originals.len(),
        originals.last().map_or("", String::as_str),
    )
}

/// #182 ④: the latest complete tool round as plain text. Reasoning, signed
/// thinking and other opaque provider blocks are never included; calls and
/// results become text, so no tool_use/tool_result block remains.
fn latest_round_text(group: &Group) -> String {
    let mut lines = vec!["Latest tool round (already executed; provided as text):".to_owned()];
    for source in &group.sources {
        // A message accepted while the round ran is a bare role payload.
        let items: Vec<Value> = match source.payload.get("output").and_then(Value::as_array) {
            Some(items) => items.clone(),
            None => source
                .payload
                .get("item")
                .cloned()
                .or_else(|| source.payload.get("role").map(|_| source.payload.clone()))
                .into_iter()
                .collect(),
        };
        for item in items {
            if item.get("type").and_then(Value::as_str) == Some("reasoning")
                || crate::model::opaque::is_opaque(&item)
            {
                continue;
            }
            let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
            match item.get("type").and_then(Value::as_str) {
                Some("function_call") => lines.push(format!(
                    "Tool call {} ({}): {}",
                    text(&item["call_id"]),
                    text(&item["name"]),
                    text(&item["arguments"])
                )),
                Some("function_call_output") => lines.push(format!(
                    "Tool result {}: {}",
                    text(&item["call_id"]),
                    text(&item["output"])
                )),
                _ => {
                    let content = item
                        .get("content")
                        .and_then(|c| {
                            c.as_str()
                                .map(|t| vec![json!({"text":t})])
                                .or_else(|| c.as_array().cloned())
                        })
                        .map(|parts| {
                            parts
                                .iter()
                                .filter_map(|p| p.get("text").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .filter(|t| !t.is_empty());
                    match content {
                        Some(body) => lines.push(format!("{}: {body}", text(&item["role"]))),
                        None => lines.push(item.to_string()),
                    }
                }
            }
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(lengths: &[usize]) -> Snapshot {
        super::super::tests::fixture_snapshot(
            lengths
                .iter()
                .enumerate()
                .map(|(i, &n)| Group {
                    sources: vec![super::super::tests::source(
                        &format!("source{i}"),
                        None,
                        json!({"type":"message","role":"user","content":"x".repeat(n)}),
                    )],
                    complete: true,
                    tool: false,
                })
                .collect(),
        )
    }
    fn test_material_groups(snapshot: &Snapshot) -> Vec<RequestGroupText<'static>> {
        snapshot
            .groups
            .iter()
            .map(|group| RequestGroupText {
                text: "",
                projection_weight: group
                    .sources
                    .iter()
                    .map(|source| {
                        edit::projection_characters(&source.payload, snapshot.epoch) as u128
                    })
                    .sum(),
                source_count: group.sources.len() as u64,
                stamps: vec![],
            })
            .collect()
    }
    fn transition(
        snapshot: &Snapshot,
        selected: Range<usize>,
        result: Result<(), &model::ModelError>,
        shrink: bool,
        eligible: impl FnOnce(Range<usize>) -> bool,
    ) -> Next {
        let groups = test_material_groups(snapshot);
        let input = SummaryMaterial {
            thread: &snapshot.thread,
            profile: &snapshot.profile,
            model: &snapshot.model,
            effort: snapshot.effort.as_deref(),
            groups: &groups,
        };
        Trial::new(selected)
            .unwrap()
            .finish_input(&input, result, shrink, eligible)
    }

    #[tokio::test]
    async fn same_captured_e_reopens_for_new_real_run_and_turn_scope() {
        let (_root, db) = super::super::tests::database().await;
        db.call(|db| {
            let tx = db.transaction()?;
            tx.execute_batch(
                "INSERT INTO run(id,thread_id,state,created_at)VALUES('completed-run','t','completed','now');
                 INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('source-turn','t','completed-run','completed','now');",
            )?;
            history::append_node(
                &tx,
                "t",
                "stable-source",
                Some("source-turn"),
                "message",
                &json!({"role":"user","content":"same authorized source"}),
                "now",
            )?;
            tx.execute_batch(
                "INSERT INTO run(id,thread_id,state,created_at)VALUES('run-one','t','live','now');
                 INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn-one','t','run-one','running','now');",
            )?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();

        let config = Arc::new(Config::default());
        let owner_lifetime = CancellationToken::new();
        let owner = String::from("synthetic-owner-lifetime");
        let compactor = Compactor::with_owner_instance(
            db.clone(),
            config.clone(),
            Arc::new(crate::model::http::HttpClients::new(&config)),
            owner.clone(),
            owner_lifetime.clone(),
        );
        let first = compactor.snapshot("t", true).await.unwrap();
        let limit = OutputLimit(20_000);
        let first_e = failure_identity("t", &first, 0..1, limit).expect("actual stored source");
        let first_f = provider_identity(&first_e, &first, &owner).expect("captured live scope");
        let first_e_value = first_e.0.clone();
        let first_f_value = first_f.clone();
        db.call(|db| {
            let tx = db.transaction()?;
            history::append_node(
                &tx,
                "t",
                "outside-source-append",
                Some("source-turn"),
                "message",
                &json!({"role":"user","content":"outside the failed range"}),
                "later",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        let first_cancel = CancellationToken::new();
        let first_owner_lifetime = owner_lifetime.clone();
        db.call(move |db| {
            let observation = failure_memory::read(db, &Region::Closed.key("t"))?;
            assert_eq!(observation, failure_memory::SlotRead::Absent);
            let tx = db.unchecked_transaction()?;
            assert!(remember_failure_qualified(
                &tx,
                QualifiedWrite {
                    cancel: &first_cancel,
                    owner_lifetime: Some(&first_owner_lifetime),
                    thread: "t",
                    region: Region::Closed,
                    observed: &observation,
                    value: &first_f_value,
                },
            )?);
            tx.commit()?;
            assert!(failure_memory::blocks(
                &failure_memory::read(db, &Region::Closed.key("t"))?,
                &first_e_value,
                Some(&first_f_value),
            ));
            Ok(())
        })
        .await
        .unwrap();

        db.call(|db| {
            let tx = db.transaction()?;
            tx.execute("UPDATE run SET state='completed' WHERE id='run-one'", [])?;
            tx.execute("UPDATE turn SET state='completed' WHERE id='turn-one'", [])?;
            tx.execute_batch(
                "INSERT INTO run(id,thread_id,state,created_at)VALUES('run-two','t','live','later');
                 INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn-two','t','run-two','preparing','later');",
            )?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let second = compactor.snapshot("t", true).await.unwrap();
        let second_e =
            failure_identity("t", &second, 0..1, limit).expect("same actual stored source");
        let second_f =
            provider_identity(&second_e, &second, &owner).expect("new captured live scope");
        assert_eq!(
            first_e.0, second_e.0,
            "E stays fixed across legal Run/Turn reopening"
        );
        assert_ne!(
            first_f, second_f,
            "new real Run/Turn scope reopens provider memory"
        );
        let stale_f = provider_identity(&second_e, &second, &owner).unwrap();
        let stale_cancel = CancellationToken::new();
        let stale_owner_lifetime = owner_lifetime.clone();
        db.call(move |db| {
            let tx = db.unchecked_transaction()?;
            assert!(
                !remember_failure_qualified(
                    &tx,
                    QualifiedWrite {
                        cancel: &stale_cancel,
                        owner_lifetime: Some(&stale_owner_lifetime),
                        thread: "t",
                        region: Region::Closed,
                        observed: &failure_memory::SlotRead::Absent,
                        value: &stale_f,
                    },
                )?,
                "obsolete Run snapshot cannot save a new provider key"
            );
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        let new_scope_slot = db
            .call(|db| failure_memory::read(db, &Region::Closed.key("t")))
            .await
            .unwrap();
        assert_eq!(
            new_scope_slot,
            failure_memory::SlotRead::Exact(first_f.clone())
        );
        assert!(!failure_memory::blocks(
            &new_scope_slot,
            &second_e.0,
            Some(&second_f)
        ));

        db.call(|db| {
            db.execute("UPDATE turn SET generation=9 WHERE id='turn-two'", [])?;
            Ok(())
        })
        .await
        .unwrap();
        let changed_generation = compactor.snapshot("t", true).await.unwrap();
        let generation_e = failure_identity("t", &changed_generation, 0..1, limit).unwrap();
        let generation_f = provider_identity(&generation_e, &changed_generation, &owner).unwrap();
        assert_eq!(
            second_e.0, generation_e.0,
            "generation does not alter persistent E"
        );
        assert_ne!(
            second_f, generation_f,
            "new actual Turn generation reopens provider memory"
        );
        assert!(!failure_memory::blocks(
            &new_scope_slot,
            &generation_e.0,
            Some(&generation_f)
        ));

        db.call(|db| {
            db.execute("UPDATE thread SET summary_max_chars=10000 WHERE id='t'", [])?;
            Ok(())
        })
        .await
        .unwrap();
        let changed_settings = compactor.snapshot("t", true).await.unwrap();
        let changed_thread_limit = changed_settings
            .summary_max_chars
            .map(|value| u64::try_from(value).unwrap());
        let changed_limit = resolved_limit(
            None,
            changed_thread_limit,
            config.connections.get(&changed_settings.profile),
            &crate::config::Compaction::default(),
        );
        let changed_limit_e =
            failure_identity("t", &changed_settings, 0..1, changed_limit).unwrap();
        assert_ne!(
            generation_e.0, changed_limit_e.0,
            "changed persisted summary setting changes E"
        );
        db.shutdown().await.unwrap();
    }

    #[test]
    fn one_request_contains_whole_selected_range_and_output_instruction() {
        let snapshot = fixture(&[40, 60, 80]);
        let texts: Vec<String> = snapshot
            .groups
            .iter()
            .map(|group| {
                group
                    .sources
                    .iter()
                    .map(|source| render(source, snapshot.epoch))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .collect();
        let groups = snapshot_request_groups(&snapshot, 0..snapshot.groups.len(), &texts);
        let input = SummaryMaterial {
            thread: &snapshot.thread,
            profile: &snapshot.profile,
            model: &snapshot.model,
            effort: snapshot.effort.as_deref(),
            groups: &groups,
        };
        let body = request(
            &input,
            0..2,
            resolved_limit(None, None, None, &crate::config::Compaction::default()),
        );
        let text = body.to_string();
        assert!(text.contains("source0") && text.contains("source1"));
        assert!(!text.contains("source2"));
        assert!(text.contains("20000") && text.contains("User instructions to keep"));
        assert_eq!(
            resolved_limit(
                Some(37),
                Some(80),
                None,
                &crate::config::Compaction::default()
            ),
            OutputLimit(37)
        );
        assert_eq!(
            resolved_limit(None, Some(80), None, &crate::config::Compaction::default()),
            OutputLimit(80)
        );
    }
    #[test]
    fn half_is_whole_prefix_strictly_smaller_and_success_never_schedules_remainder() {
        let snapshot = fixture(&[40, 40, 40, 40]);
        let half = half_prefix(&snapshot, 0..4).unwrap();
        assert_eq!(half, 0..2);
        assert_eq!(
            transition(&snapshot, half, Ok(()), false, |_| panic!(
                "success must not inspect another range"
            )),
            Next::Done
        );
        assert_eq!(half_prefix(&snapshot, 0..1), None);
        let mut selected = 0..4;
        while let Some(next) = half_prefix(&snapshot, selected.clone()) {
            assert!(next.len() < selected.len());
            selected = next;
        }
        assert_eq!(selected.len(), 1);
    }
    #[test]
    fn active_summary_body_uses_real_separators_and_retains_notice_facts() {
        let originals = vec!["source-a".to_owned(), "source-b".to_owned()];
        let text =
            active_turn_summary_text(&originals, 2, true, "summary text", Some("latest round"));
        assert!(text.contains("replacing 2 source nodes (source-a through source-b)"));
        assert!(text.contains("2 user message(s) delivered during the summarized work"));
        assert!(text.contains("The latest tool round is included as text at the end."));
        assert!(text.contains("\n\nsummary text\n\nlatest round"));
        assert!(!text.contains(r"\n"));
    }

    #[test]
    fn overflow_stops_before_unsafe_or_latest_and_never_splits_a_group() {
        let mut snapshot = fixture(&[10, 10, 10, 10]);
        assert_eq!(overflow_prefix(&snapshot), 0..3);
        snapshot.groups[1].complete = false;
        assert_eq!(overflow_prefix(&snapshot), 0..1);
        snapshot.groups[1].complete = true;
        snapshot.protected.insert("source0".into());
        assert_eq!(overflow_prefix(&snapshot), 0..0);
        assert_eq!(overflow_prefix(&fixture(&[10])), 0..0);
    }
    #[test]
    fn oversize_but_shrinking_is_adoptable_without_resend() {
        assert_eq!(
            adoption_size(100000, 25000, OutputLimit(20000)),
            Some(AdoptionSize {
                exceeded_output_limit: true
            })
        );
        assert!(adoption_size(25000, 25000, OutputLimit(20000)).is_none());
        assert!(adoption_size(25000, 25001, OutputLimit(20000)).is_none());
        assert_eq!(
            adoption_size(100, 50, OutputLimit(20000)),
            Some(AdoptionSize {
                exceeded_output_limit: false
            })
        );
    }
    #[test]
    fn only_context_refusal_halves_and_ineligible_or_single_group_stops() {
        let snapshot = fixture(&[40, 40, 40, 40]);
        let mut context = model::ModelError::new("provider", "synthetic overflow");
        context.provider_code = Some("context_length_exceeded".into());
        assert!(context.is_context_limit());
        assert_eq!(
            transition(&snapshot, 0..4, Err(&context), true, |prefix| prefix
                == (0..2)),
            Next::RetryPrefix(0..2)
        );
        assert_eq!(
            transition(&snapshot, 0..4, Err(&context), true, |_| false),
            Next::Failed
        );
        assert_eq!(
            transition(&snapshot, 0..1, Err(&context), true, |_| true),
            Next::Failed
        );
        for kind in ["network", "http", "provider"] {
            let error = model::ModelError::new(kind, "synthetic non-context failure");
            assert_eq!(
                transition(&snapshot, 0..4, Err(&error), false, |_| panic!(
                    "transient failure must not select a shorter prefix"
                )),
                Next::Failed
            );
        }
    }

    #[test]
    fn skewed_weights_keep_strict_prefixes_within_the_n_trial_bound() {
        let snapshot = fixture(&[1000, 0, 0, 0]);
        let mut selected = 0..4;
        let mut trials = 1;
        while let Some(next) = half_prefix(&snapshot, selected.clone()) {
            assert_eq!(next.start, 0);
            assert!(next.len() < selected.len());
            selected = next;
            trials += 1;
        }
        assert_eq!(selected, 0..1);
        assert!(
            trials <= 4,
            "four groups admit at most four distinct trials"
        );
        assert_eq!(
            trials, 2,
            "dominant first group reaches the singleton in one shrink"
        );
    }

    #[test]
    fn zero_weights_and_fixed_context_still_terminate_at_one_group() {
        let mut snapshot = fixture(&[0, 0, 0, 0]);
        // Empty projections are measured by the same existing replay API.
        for group in &mut snapshot.groups {
            for source in &mut group.sources {
                source.payload = Value::Null;
            }
        }
        assert_eq!(half_prefix(&snapshot, 0..4), Some(0..3));
        assert_eq!(half_prefix(&snapshot, 0..3), Some(0..2));
        assert_eq!(half_prefix(&snapshot, 0..2), Some(0..1));
        assert_eq!(half_prefix(&snapshot, 0..1), None);
        let mut all_zero = 0..4;
        let mut zero_trials = 1;
        while let Some(next) = half_prefix(&snapshot, all_zero.clone()) {
            assert_eq!(next.start, 0);
            assert_eq!(next.len() + 1, all_zero.len());
            all_zero = next;
            zero_trials += 1;
        }
        assert_eq!(zero_trials, 4);
        let mut last_only = snapshot.clone();
        last_only.groups[3].sources[0].payload =
            json!({"type":"message","role":"user","content":"x"});
        let mut last_range = 0..4;
        let mut last_trials = 1;
        while let Some(next) = half_prefix(&last_only, last_range.clone()) {
            assert_eq!(next.start, 0);
            assert_eq!(next.len() + 1, last_range.len());
            last_range = next;
            last_trials += 1;
        }
        assert_eq!(last_range, 0..1);
        assert_eq!(last_trials, 4);
        snapshot.groups[0].sources[0].payload =
            json!({"type":"message","role":"user","content":"actual"});
        let without = half_prefix(&snapshot, 0..4);
        snapshot.extra_sources.push(super::super::tests::source(
            "fixed",
            None,
            json!({"type":"message","role":"user","content":"x".repeat(100000)}),
        ));
        assert_eq!(
            half_prefix(&snapshot, 0..4),
            without,
            "fixed context must not alter weights"
        );
        let mut overflow = model::ModelError::new("provider", "fixture");
        overflow.provider_code = Some("context_length_exceeded".into());
        assert_eq!(
            transition(&snapshot, 0..1, Err(&overflow), true, |_| true),
            Next::Failed
        );
    }
    #[test]
    fn original_failure_identity_two_slots_reopen_settings_and_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("failure.sqlite");
        let snapshot = fixture(&[1, 2, 3]);
        let limit = OutputLimit(20000);
        let original = failure_identity("t", &snapshot, 0..3, limit).unwrap();
        let smaller = failure_identity("t", &snapshot, 0..1, limit).unwrap();
        assert_ne!(original.0, smaller.0);
        {
            let mut db = rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE app_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);")
                .unwrap();
            let closed = failure_memory::read(&db, &Region::Closed.key("t")).unwrap();
            let active = failure_memory::read(&db, &Region::Active.key("t")).unwrap();
            let tx = db.transaction().unwrap();
            // A failed reduced request records the captured ORIGINAL identity.
            remember_failure(&tx, "t", Region::Closed, &closed, &original.0).unwrap();
            remember_failure(&tx, "t", Region::Active, &active, &smaller.0).unwrap();
            tx.commit().unwrap();
        }
        let mut db = rusqlite::Connection::open(path).unwrap();
        assert!(same_failed_range(&db, "t", Region::Closed, &original).unwrap());
        assert!(same_failed_range(&db, "t", Region::Active, &smaller).unwrap());
        assert!(!same_failed_range(&db, "t", Region::Closed, &smaller).unwrap());
        assert!(!same_failed_range(&db, "other", Region::Closed, &original).unwrap());
        let changed_limit = failure_identity("t", &snapshot, 0..3, OutputLimit(10000)).unwrap();
        assert!(!same_failed_range(&db, "t", Region::Closed, &changed_limit).unwrap());
        let mut changed = snapshot.clone();
        changed.model = "different-model".into();
        assert!(
            !same_failed_range(
                &db,
                "t",
                Region::Closed,
                &failure_identity("t", &changed, 0..3, limit).unwrap()
            )
            .unwrap()
        );
        changed = snapshot.clone();
        changed.profile = "different-connection".into();
        assert!(
            !same_failed_range(
                &db,
                "t",
                Region::Closed,
                &failure_identity("t", &changed, 0..3, limit).unwrap()
            )
            .unwrap()
        );
        assert_eq!(
            transition(&snapshot, 0..1, Ok(()), false, |_| false),
            Next::Done
        );
        assert!(
            same_failed_range(&db, "t", Region::Closed, &original).unwrap(),
            "success does not invent a failure or overwrite prior evidence"
        );
        let closed = failure_memory::read(&db, &Region::Closed.key("t")).unwrap();
        let tx = db.transaction().unwrap();
        remember_failure(&tx, "t", Region::Closed, &closed, &smaller.0).unwrap();
        tx.commit().unwrap();
        assert!(
            !same_failed_range(&db, "t", Region::Closed, &original).unwrap(),
            "same-kind overwrite deliberately has no permanent-history guarantee"
        );
        assert!(same_failed_range(&db, "t", Region::Active, &smaller).unwrap());
        let original_e = failure_identity("t", &snapshot, 0..3, limit).unwrap();
        let mut later_run_same_snapshot = snapshot.clone();
        later_run_same_snapshot.run_fence = Some("legal-later-run".into());
        later_run_same_snapshot.turn_fence = Some(("its-own-current-turn".into(), 7));
        assert_eq!(
            original_e.0,
            failure_identity("t", &later_run_same_snapshot, 0..3, limit)
                .unwrap()
                .0,
            "real Run/Turn/generation lifetime is provider scope, not deterministic E"
        );
        let original_provider_key = failure_memory::provider_turn_key(
            &original_e.0,
            "first-run",
            "first-turn",
            6,
            "same-owner",
        );
        let reopened_provider_key = failure_memory::provider_turn_key(
            &original_e.0,
            "legal-later-run",
            "its-own-current-turn",
            7,
            "same-owner",
        );
        assert_ne!(original_provider_key, reopened_provider_key);

        let mut changed_endpoints = snapshot.clone();
        changed_endpoints.groups[0].sources[0].id = "different-first-source".into();
        assert_ne!(
            failure_identity("t", &snapshot, 0..3, limit).unwrap().0,
            failure_identity("t", &changed_endpoints, 0..3, limit)
                .unwrap()
                .0,
            "E commits to the source endpoint IDs without exposing the digest"
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM app_meta", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
    #[test]
    fn trial_keeps_original_identity_across_half_then_success_or_failure() {
        let snapshot = fixture(&[40, 40, 40, 40]);
        let identity = failure_identity("t", &snapshot, 0..4, OutputLimit(20000)).unwrap();
        let groups = test_material_groups(&snapshot);
        let material = SummaryMaterial {
            thread: &snapshot.thread,
            profile: &snapshot.profile,
            model: &snapshot.model,
            effort: snapshot.effort.as_deref(),
            groups: &groups,
        };
        let mut trial = Trial::with_identity(0..4, identity).unwrap();
        let original = trial.identity.0.clone();
        let mut error = model::ModelError::new("provider", "synthetic context refusal");
        error.provider_code = Some("context_length_exceeded".into());
        assert_eq!(
            trial.finish_input(&material, Err(&error), true, |_| true),
            Next::RetryPrefix(0..2)
        );
        assert_eq!(trial.identity.0, original);
        assert_eq!(trial.selected(), Some(0..2));
        assert_eq!(
            trial.finish_input(&material, Ok(()), false, |_| panic!("success is terminal")),
            Next::Done
        );
        assert_eq!(trial.selected(), None);
        assert_eq!(
            trial.finish_input(&material, Err(&error), true, |_| panic!(
                "no remainder retry"
            )),
            Next::Done
        );
        let mut failed = Trial::with_identity(
            0..4,
            failure_identity("t", &snapshot, 0..4, OutputLimit(20000)).unwrap(),
        )
        .unwrap();
        while matches!(
            failed.finish_input(&material, Err(&error), true, |_| true),
            Next::RetryPrefix(_)
        ) {}
        assert_eq!(failed.selected(), None);
        assert_eq!(
            failed.identity.0, original,
            "terminal one-group failure belongs to original request range"
        );
    }
    #[test]
    fn typed_refusal_is_rejected_even_when_output_also_contains_text() {
        assert!(is_typed_refusal(&[json!({"type":"message","content":[
            {"type":"output_text","text":"partial"},{"type":"refusal","refusal":"no"}
        ]})]));
        assert!(!is_typed_refusal(&[json!({"type":"message","content":[
            {"type":"output_text","text":"summary"}
        ]})]));
    }
    #[test]
    fn owner_connection_thread_and_manual_limits_share_one_resolver() {
        let connection = crate::config::Connection {
            summary_max_chars: Some(4000),
            ..Default::default()
        };
        assert_eq!(
            resolved_limit(None, None, None, &crate::config::Compaction::default()),
            OutputLimit(20000)
        );
        assert_eq!(
            resolved_limit(
                None,
                None,
                Some(&connection),
                &crate::config::Compaction::default()
            ),
            OutputLimit(4000)
        );
        assert_eq!(
            resolved_limit(
                None,
                Some(3000),
                Some(&connection),
                &crate::config::Compaction::default()
            ),
            OutputLimit(3000)
        );
        assert_eq!(
            resolved_limit(
                Some(1000),
                Some(3000),
                Some(&connection),
                &crate::config::Compaction::default()
            ),
            OutputLimit(1000)
        );
        let owner = crate::config::Compaction {
            summary_max_chars: Some(2_500),
            auto_at_tokens: 200_000,
        };
        assert_eq!(resolved_limit(None, None, None, &owner), OutputLimit(2_500));
        assert_eq!(
            resolved_limit(None, None, Some(&connection), &owner),
            OutputLimit(4_000)
        );
        assert_eq!(
            resolved_limit(None, Some(3_000), None, &owner),
            OutputLimit(3_000)
        );
        assert_eq!(
            resolved_limit(Some(1_000), None, None, &owner),
            OutputLimit(1_000)
        );
        for key in ["segment_chars", "reduce_rounds"] {
            assert!(toml::from_str::<crate::config::Connection>(&format!("{key}=4")).is_err());
        }
    }
}
