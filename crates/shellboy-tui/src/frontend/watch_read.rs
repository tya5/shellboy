//! Bounded Watch detail composed from independent owner reads.
use crate::protocol::{
    ApiError, Command, HistoryNodeObservation, HistoryNodeSelection, HistoryReadArgs,
    MessagePendingArgs, MessagePendingItem, MessagePendingResult, ShellListArgs, ShellListItem,
    ShellListResult, ThreadListArgs, TurnListArgs, TurnListResult, TurnSummary,
};
use shellboy_protocol::thread_reply::ThreadAvailability;
use shellboy_protocol::thread_reply::ThreadListPage;
use shellboy_protocol::thread_reply::ThreadSummary;
use shellboy_tui::live_work_model::{LiveWorkRow, LiveWorkSnapshot, LiveWorkTarget};
use shellboy_tui::watch::{PreparedWatchDetail, WatchAge, WatchAgeOrigin, WatchDetail};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

type Read<T> = Result<T, ApiError>;

pub(super) struct WatchFacts {
    parents: Read<BTreeMap<String, Parent>>,
    shells: Read<ActiveShells>,
    pending: Read<BTreeMap<String, MessagePendingItem>>,
    turns: Read<BTreeMap<String, TurnSummary>>,
    answers: Read<BTreeMap<String, HistoryNodeObservation>>,
}

#[derive(Default)]
struct ActiveShells {
    by_run: BTreeMap<String, ShellListItem>,
    limited_run_ids: Vec<String>,
}

enum Parent {
    Available(String),
    Deleted,
}

fn distinct<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    ids.cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

pub(super) async fn read_native(
    owner: &crate::tui_host::SelectedOwner<'_>,
    rows: &[ThreadSummary],
    language: crate::shared::startup::UiLanguage,
) -> WatchFacts {
    let parent_ids = distinct(rows.iter().filter_map(|row| row.parent_thread_id.as_ref()));
    let runs = distinct(rows.iter().filter_map(|row| {
        let run = &row.activity_detail.as_ref()?.run;
        (run.owned_shells > 0).then_some(&run.run_id)
    }));
    let thread_ids = distinct(rows.iter().map(|row| &row.thread_id));
    let turns = distinct(
        rows.iter()
            .filter_map(|row| Some(&row.activity_detail.as_ref()?.turn.as_ref()?.turn_id)),
    );
    let (parents, shells, pending, turns) = tokio::join!(
        async {
            let mut facts = BTreeMap::new();
            if !parent_ids.is_empty() {
                let page: ThreadListPage = owner
                    .call(Command::ThreadList(ThreadListArgs {
                        thread_ids: Some(parent_ids),
                        include_availability: true,
                        ..Default::default()
                    }))
                    .await?;
                for row in page.items {
                    let title = row.title_fallback.map_or(row.title, |fallback| {
                        shellboy_tui::display_header::title_fallback(fallback, language)
                    });
                    facts.insert(row.thread_id, Parent::Available(title));
                }
                for entry in page.availability.unwrap_or_default() {
                    if entry.availability == ThreadAvailability::Deleted {
                        facts.insert(entry.thread_id, Parent::Deleted);
                    }
                }
            }
            Ok(facts)
        },
        async {
            if runs.is_empty() {
                return Ok(ActiveShells::default());
            }
            let page: ShellListResult = owner
                .call(Command::ShellList(ShellListArgs {
                    execution_ids: None,
                    active_run_ids: Some(runs),
                    thread_id: None,
                    since: None,
                    until: None,
                    command_contains: None,
                    state: None,
                    exit_code: None,
                    limit: crate::protocol::DEFAULT_LIST_LIMIT,
                    cursor: None,
                }))
                .await?;
            Ok(ActiveShells {
                by_run: page
                    .page
                    .items
                    .into_iter()
                    .filter_map(|row| Some((row.run_id.clone()?, row)))
                    .collect(),
                limited_run_ids: page.limited_run_ids.unwrap_or_default(),
            })
        },
        async {
            if thread_ids.is_empty() {
                return Ok(BTreeMap::new());
            }
            let page: MessagePendingResult = owner
                .call(Command::MessagePending(MessagePendingArgs { thread_ids }))
                .await?;
            Ok(page
                .items
                .into_iter()
                .map(|row| (row.thread_id.clone(), row))
                .collect())
        },
        async {
            if turns.is_empty() {
                return Ok(BTreeMap::new());
            }
            let page: TurnListResult = owner
                .call(Command::TurnList(TurnListArgs { turn_ids: turns }))
                .await?;
            Ok::<BTreeMap<String, TurnSummary>, crate::protocol::ApiError>(
                page.items
                    .into_iter()
                    .map(|row| (row.turn_id.clone(), row))
                    .collect(),
            )
        },
    );
    let node_ids = distinct(
        turns
            .as_ref()
            .ok()
            .into_iter()
            .flat_map(BTreeMap::values)
            .filter_map(|turn| turn.end_message_node_id.as_ref()),
    );
    let answers = async {
        if node_ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let page: HistoryNodeSelection = owner
            .call(Command::HistoryRead(HistoryReadArgs {
                excerpt_chars: Some(512),
                display: None,
                end_message_only: false,
                parts: false,
                node_id: String::new(),
                node_ids: Some(node_ids),
                limit_bytes: crate::protocol::MAX_BODY_BYTES,
                cursor: None,
                encoding: crate::protocol::DEFAULT_ENCODING.to_owned(),
            }))
            .await?;
        Ok(page
            .items
            .into_iter()
            .map(|row| (row.node_id.clone(), row))
            .collect())
    }
    .await;
    WatchFacts {
        parents,
        shells,
        pending,
        turns,
        answers,
    }
}

pub(super) fn prepare_native(
    row: &shellboy_protocol::thread_reply::ThreadSummary,
    evidence: &WatchFacts,
    language: crate::shared::startup::UiLanguage,
) -> PreparedWatchDetail {
    use crate::ui::i18n::local;
    use shellboy_protocol::activity::ActivityPhase;
    use shellboy_tui::watch::WatchReader;
    let observed_at = Instant::now();
    let now = chrono::Utc::now();
    let age = |value: Option<&str>| {
        shellboy_tui::live_work_model::age(value, now).map(|elapsed_base| WatchAge {
            elapsed_base,
            observed_at,
            origin: WatchAgeOrigin::SavedTransition,
            saved_at: value
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|t| t.with_timezone(&chrono::Utc)),
        })
    };
    let activity = row.activity_detail.as_ref();
    let turn = activity.and_then(|a| a.turn.as_ref());
    let run = activity.map(|a| &a.run);
    let saved_turn = turn
        .and_then(|t| evidence.turns.as_ref().ok()?.get(&t.turn_id))
        .filter(|t| t.thread_id == row.thread_id && run.is_some_and(|r| t.run_id == r.run_id));
    let completed = matches!(
        row.activity,
        ActivityPhase::Completed | ActivityPhase::Stopped | ActivityPhase::Failed
    );
    let state_at = if completed {
        run.and_then(|r| r.ended_at.as_deref())
    } else if row.activity == ActivityPhase::Recovery {
        saved_turn
            .and_then(|turn| turn.recovery_error.as_ref())
            .and_then(|e| e.details.as_ref())
            .and_then(|d| d.get("last_failure_at"))
            .and_then(serde_json::Value::as_str)
    } else {
        None
    };
    let model_request_age = matches!(
        row.activity,
        ActivityPhase::AwaitingModel | ActivityPhase::Receiving
    )
    .then(|| {
        age(activity
            .and_then(|a| a.current_attempt.as_ref())
            .and_then(|a| a.started_at.as_deref()))
    })
    .flatten();
    let work = run.filter(|r| r.owned_shells > 0).map(|r| {
        let rows: Vec<_> = evidence
            .shells
            .as_ref()
            .ok()
            .and_then(|shells| shells.by_run.get(&r.run_id))
            .filter(|shell| shell.thread_id == row.thread_id)
            .into_iter()
            .map(|s| LiveWorkRow {
                description: None,
                target: LiveWorkTarget::Shell {
                    execution_id: s.execution_id.clone(),
                    turn_id: s.turn_id.clone(),
                },
                label: shellboy_tui::live_work_model::label(
                    s.command_excerpt.as_deref(),
                    if s.command_excerpt_truncated {
                        local!(
                            language,
                            "shell（コマンドは取得範囲外・詳細で確認）",
                            "shell (command outside retrieval limit; see details)"
                        )
                    } else {
                        local!(
                            language,
                            "shell（コマンドは詳細で確認）",
                            "shell (see details for command)"
                        )
                    },
                ),
                state: s.state.clone(),
                elapsed_base: shellboy_tui::live_work_model::age(s.started_at.as_deref(), now),
                started_at: s.started_at.clone(),
                output_age_base: shellboy_tui::live_work_model::age(
                    s.last_output_at.as_deref(),
                    now,
                ),
                last_output_at: s.last_output_at.clone(),
                wait_info: None,
            })
            .collect();
        LiveWorkSnapshot {
            run_id: r.run_id.clone(),
            overflow: r.owned_shells.saturating_sub(rows.len() as u64),
            rows,
            shells: r.owned_shells,
            waits: None,
            counts_capped: r.owned_shells >= 128,
            observed_at,
        }
    });
    let parent_title = row.parent_thread_id.as_ref().map(|id| {
        match evidence
            .parents
            .as_ref()
            .ok()
            .and_then(|parents| parents.get(id))
        {
            Some(Parent::Deleted) => local!(language, "削除済みの親", "Deleted parent").into(),
            Some(Parent::Available(title)) => title.clone(),
            None => local!(
                language,
                "親の名称は取得範囲外",
                "Parent title outside retrieval limit"
            )
            .into(),
        }
    });
    let answer_id = saved_turn.and_then(|t| t.end_message_node_id.clone());
    let answer = answer_id
        .as_ref()
        .and_then(|id| evidence.answers.as_ref().ok()?.get(id));
    let answer_truncated = answer.and_then(|a| a.excerpt_truncated).unwrap_or(false);
    let answer_preview = if let Some(excerpt) = answer.and_then(|a| a.excerpt.clone()) {
        Some(if answer_truncated {
            format!("{excerpt}…")
        } else {
            excerpt
        })
    } else if answer_truncated {
        Some(
            local!(
                language,
                "回答本文は取得範囲外（会話を開いて確認）",
                "Answer outside retrieval limit (open conversation)"
            )
            .into(),
        )
    } else {
        answer_id.as_ref().map(|_| {
            local!(
                language,
                "回答本文は未取得（会話を開いて確認）",
                "Answer not retrieved (open conversation)"
            )
            .into()
        })
    };
    let state_age = age(state_at);
    let recovery_reason = if saved_turn.is_some_and(|t| t.recovery_limited) {
        Some(
            local!(
                language,
                "復旧理由は取得範囲外（詳細で確認）",
                "Recovery reason outside retrieval limit (see details)"
            )
            .into(),
        )
    } else {
        saved_turn
            .and_then(|t| t.recovery_error.as_ref())
            .map(|error| match language {
                crate::shared::startup::UiLanguage::Ja => crate::config_setup::tui_error(error),
                crate::shared::startup::UiLanguage::En => error.message.clone(),
            })
    };
    let refused_readers = [
        (
            row.parent_thread_id.is_some() && evidence.parents.is_err(),
            WatchReader::Parent,
        ),
        (
            run.is_some_and(|r| r.owned_shells > 0) && evidence.shells.is_err(),
            WatchReader::Shell,
        ),
        (evidence.pending.is_err(), WatchReader::Pending),
        (turn.is_some() && evidence.turns.is_err(), WatchReader::Turn),
        (
            answer_id.is_some() && evidence.answers.is_err(),
            WatchReader::History,
        ),
    ]
    .into_iter()
    .filter_map(|(refused, reader)| refused.then_some(reader))
    .collect();
    WatchDetail {
        thread_id: row.thread_id.clone(),
        latest_run_id: run.map(|r| r.run_id.clone()),
        answer_id,
        turn_id: turn.map(|t| t.turn_id.clone()),
        turn_generation: turn.and_then(|t| u64::try_from(t.generation).ok()),
        phase: row.activity,
        parent_title,
        state_age,
        model_request_age,
        work,
        recovery_reason,
        answer_preview,
        refused_readers,
        shell_selection_limited: run.is_some_and(|r| {
            evidence
                .shells
                .as_ref()
                .is_ok_and(|shells| shells.limited_run_ids.contains(&r.run_id))
        }),
        pending_messages: evidence
            .pending
            .as_ref()
            .ok()
            .and_then(|pending| pending.get(&row.thread_id))
            .map(|item| (item.total, item.total_exact)),
        revisit: row.revisit.clone(),
    }
    .prepare_in(language)
}
