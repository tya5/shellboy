//! Compose Watch display from independent bounded reads.
use shellboy_tui::{
    host::Host,
    live_work_model::{LiveWorkRow, LiveWorkSnapshot, LiveWorkTarget},
    watch::{PreparedWatchDetail, WatchDetail, WatchFacts, answer_label, parent_label, saved_age},
};
use std::time::Instant;

pub(super) fn prepare_native<H: Host>(
    row: &shellboy_protocol::thread_reply::ThreadSummary,
    evidence: &WatchFacts<H::Error>,
    language: shellboy_protocol::startup::UiLanguage,
) -> PreparedWatchDetail {
    use shellboy_protocol::activity::ActivityPhase;
    use shellboy_tui::i18n::local;
    use shellboy_tui::watch::WatchReader;
    let observed_at = Instant::now();
    let now = chrono::Utc::now();
    let age = |value| saved_age(value, observed_at, now);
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
        saved_turn.and_then(|turn| turn.recovery_failure_at.as_deref())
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
        parent_label(
            evidence
                .parents
                .as_ref()
                .ok()
                .and_then(|parents| parents.get(id)),
            language,
        )
    });
    let answer_id = saved_turn.and_then(|t| t.end_message_node_id.clone());
    let answer = answer_id
        .as_ref()
        .and_then(|id| evidence.answers.as_ref().ok()?.get(id));
    let answer_preview = answer_label(
        answer.and_then(|a| a.0.as_deref()),
        answer.map(|a| a.1).unwrap_or(false),
        answer_id.is_some(),
        language,
    );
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
                shellboy_protocol::startup::UiLanguage::Ja => H::display_error(error),
                shellboy_protocol::startup::UiLanguage::En => H::error_message(error).to_owned(),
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
            .copied(),
        revisit: row.revisit.clone(),
    }
    .prepare_in(language)
}
