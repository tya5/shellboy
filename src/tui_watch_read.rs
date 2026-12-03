//! Native reads for the selected Watch page.
use crate::protocol::{
    ApiError, Command, HistoryNodeSelection, HistoryReadArgs, MessagePendingArgs,
    MessagePendingResult, ShellListArgs, ShellListResult, ThreadListArgs, TurnListArgs,
    TurnListResult,
};
use shellboy_protocol::thread_reply::{ThreadAvailability, ThreadListPage, ThreadSummary};
use shellboy_tui::watch::{Parent, WatchFacts, WatchShell, WatchShells, WatchTurn};
use std::collections::{BTreeMap, BTreeSet};

fn distinct<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    ids.cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

pub(crate) async fn read(
    owner: &crate::tui_host::SelectedOwner<'_>,
    rows: &[ThreadSummary],
    language: shellboy_protocol::startup::UiLanguage,
) -> WatchFacts<ApiError> {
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
                return Ok(WatchShells::default());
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
            Ok(WatchShells {
                by_run: page
                    .page
                    .items
                    .into_iter()
                    .filter_map(|row| {
                        Some((
                            row.run_id?,
                            WatchShell {
                                thread_id: row.thread_id,
                                execution_id: row.execution_id,
                                turn_id: row.turn_id,
                                command_excerpt: row.command_excerpt,
                                command_excerpt_truncated: row.command_excerpt_truncated,
                                state: row.state,
                                started_at: row.started_at,
                                last_output_at: row.last_output_at,
                            },
                        ))
                    })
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
                .map(|row| (row.thread_id, (row.total, row.total_exact)))
                .collect())
        },
        async {
            if turns.is_empty() {
                return Ok(BTreeMap::new());
            }
            let page: TurnListResult = owner
                .call(Command::TurnList(TurnListArgs { turn_ids: turns }))
                .await?;
            Ok::<_, ApiError>(
                page.items
                    .into_iter()
                    .map(|row| {
                        let recovery_failure_at = row
                            .recovery_error
                            .as_ref()
                            .and_then(|error| {
                                error.details.as_ref()?.get("last_failure_at")?.as_str()
                            })
                            .map(str::to_owned);
                        (
                            row.turn_id,
                            WatchTurn {
                                thread_id: row.thread_id,
                                run_id: row.run_id,
                                end_message_node_id: row.end_message_node_id,
                                recovery_error: row.recovery_error,
                                recovery_failure_at,
                                recovery_limited: row.recovery_limited,
                            },
                        )
                    })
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
            .map(|row| {
                (
                    row.node_id,
                    (row.excerpt, row.excerpt_truncated.unwrap_or(false)),
                )
            })
            .collect())
    }
    .await;
    WatchFacts {
        parents: parents.map_err(|_: ApiError| ()),
        shells: shells.map_err(|_: ApiError| ()),
        pending: pending.map_err(|_: ApiError| ()),
        turns: turns.map_err(|_: ApiError| ()),
        answers: answers.map_err(|_: ApiError| ()),
    }
}
