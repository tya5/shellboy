//! Bounded observations of work owned by the selected saved Run, from the
//! owner's `shell.list` running rows and their waits.
use crate::protocol::{
    ApiError, Command, DEFAULT_LIST_LIMIT, ErrorCode, RunListArgs, RunListResult, ShellListArgs,
    ThreadListArgs, TurnListArgs, TurnListResult, WaitCondition,
};
use shellboy_protocol::thread_reply::ThreadListPage;
use shellboy_tui::live_work_model::{RawLiveWork, RunningPage, RunningShell, WaitTarget, assemble};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

const MAX_SHELLS: u32 = 128;

async fn batch<T: serde::de::DeserializeOwned, V>(
    owner: &crate::tui_host::SelectedOwner<'_>,
    ids: BTreeSet<String>,
    command: impl FnOnce(Vec<String>) -> Command,
    project: impl FnOnce(T) -> BTreeMap<String, V>,
) -> Result<BTreeMap<String, V>, ApiError> {
    if ids.is_empty() {
        Ok(BTreeMap::new())
    } else {
        owner
            .call(command(ids.into_iter().collect()))
            .await
            .map(project)
    }
}

fn lookup<'a, V>(
    batch: &'a Result<BTreeMap<String, V>, ApiError>,
    id: &str,
) -> Result<Option<&'a V>, &'a ApiError> {
    batch.as_ref().map(|items| items.get(id))
}

fn shell_target(condition: &WaitCondition) -> Option<&str> {
    match condition {
        WaitCondition::ShellEnded { execution_id }
        | WaitCondition::ShellOutput { execution_id, .. } => Some(execution_id),
        _ => None,
    }
}

fn shell_list_args() -> ShellListArgs {
    ShellListArgs {
        execution_ids: None,
        active_run_ids: None,
        thread_id: None,
        since: None,
        until: None,
        command_contains: None,
        state: None,
        exit_code: None,
        limit: DEFAULT_LIST_LIMIT,
        cursor: None,
    }
}

/// Keep the base page and read exact facts only for its visible rows.
pub(super) async fn read(
    owner: &crate::tui_host::SelectedOwner<'_>,
    thread: &str,
    run_id: &str,
    owned_shells: u64,
    limit: usize,
) -> Result<RawLiveWork, ApiError> {
    #[derive(serde::Deserialize)]
    struct Page {
        items: Vec<RunningShell>,
        next_cursor: Option<String>,
    }
    let page: Page = owner
        .call(Command::ShellList(ShellListArgs {
            thread_id: Some(thread.to_owned()),
            state: Some("running".into()),
            limit: MAX_SHELLS,
            ..shell_list_args()
        }))
        .await?;
    let page = RunningPage {
        complete: page.next_cursor.is_none(),
        shells: page.items,
    };
    let mut raw = assemble(run_id, owned_shells, &page, limit)
        .map_err(|message| ApiError::new(ErrorCode::InputLimit, message))?;
    let mut shell_ids = BTreeSet::new();
    let mut run_ids = BTreeSet::new();
    let mut turn_ids = BTreeSet::new();
    let mut thread_ids = BTreeSet::new();
    for row in &raw.rows {
        let Some(wait) = &row.wait else {
            shell_ids.insert(row.id.clone());
            continue;
        };
        match &wait.first_condition {
            WaitCondition::RunEnded { run_id } => {
                run_ids.insert(run_id.clone());
            }
            WaitCondition::TurnCompleted { turn_id } => {
                turn_ids.insert(turn_id.clone());
            }
            WaitCondition::ThreadSettled {
                thread_ids: targets,
                ..
            } => {
                thread_ids.extend(targets.first().cloned());
            }
            condition => shell_ids.extend(shell_target(condition).map(str::to_owned)),
        }
    }
    #[derive(serde::Deserialize)]
    struct ShellFact {
        execution_id: String,
        command_excerpt: Option<String>,
        last_output_at: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct ShellFacts {
        items: Vec<ShellFact>,
    }
    let shells = batch(
        owner,
        shell_ids,
        |ids| {
            Command::ShellList(ShellListArgs {
                execution_ids: Some(ids),
                ..shell_list_args()
            })
        },
        |page: ShellFacts| {
            page.items
                .into_iter()
                .map(|row| (row.execution_id.clone(), row))
                .collect()
        },
    )
    .await;
    let runs = batch(
        owner,
        run_ids,
        |run_ids| Command::RunList(RunListArgs { run_ids }),
        |page: RunListResult| {
            page.items
                .into_iter()
                .map(|row| (row.run_id, row.thread_id))
                .collect()
        },
    )
    .await;
    let turns = batch(
        owner,
        turn_ids,
        |turn_ids| Command::TurnList(TurnListArgs { turn_ids }),
        |page: TurnListResult| {
            page.items
                .into_iter()
                .map(|row| (row.turn_id, row.thread_id))
                .collect()
        },
    )
    .await;
    for owners in [&runs, &turns]
        .into_iter()
        .filter_map(|read| read.as_ref().ok())
    {
        thread_ids.extend(owners.values().cloned());
    }
    let titles = batch(
        owner,
        thread_ids,
        |ids| {
            Command::ThreadList(ThreadListArgs {
                thread_ids: Some(ids),
                ..Default::default()
            })
        },
        |page: ThreadListPage| {
            page.items
                .into_iter()
                .map(|row| (row.thread_id, (row.title, row.title_fallback)))
                .collect()
        },
    )
    .await;
    for row in &mut raw.rows {
        let Some(wait) = &row.wait else {
            if let Ok(Some(shell)) = lookup(&shells, &row.id) {
                row.output_at.clone_from(&shell.last_output_at);
            }
            continue;
        };
        let condition = &wait.first_condition;
        if let Some(id) = shell_target(condition) {
            match lookup(&shells, id) {
                Ok(Some(shell)) => {
                    row.label.clone_from(&shell.command_excerpt);
                    row.wait_target = Some(WaitTarget::Shell(id.to_owned()));
                }
                Ok(None) => {}
                Err(_) => row.target_read_failed = true,
            }
            continue;
        }
        let thread = match condition {
            WaitCondition::RunEnded { run_id } => lookup(&runs, run_id),
            WaitCondition::TurnCompleted { turn_id } => lookup(&turns, turn_id),
            WaitCondition::ThreadSettled { thread_ids, .. } => Ok(thread_ids.first()),
            _ => Ok(None),
        };
        let resolved = thread.and_then(|id| match id {
            Some(id) => lookup(&titles, id).map(|title| title.map(|title| (id, title))),
            None => Ok(None),
        });
        match resolved {
            Ok(Some((id, (title, fallback)))) => {
                row.title_fallback = *fallback;
                row.label = Some(title.clone());
                row.wait_target = Some(match condition {
                    WaitCondition::RunEnded { run_id } => WaitTarget::Run(run_id.clone()),
                    _ => WaitTarget::Thread(id.clone()),
                });
            }
            Ok(None) => {}
            Err(_) => row.target_read_failed = true,
        }
    }
    raw.observed_at = Instant::now();
    raw.wall_at = chrono::Utc::now();
    Ok(raw)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
fn prepare(raw: RawLiveWork) -> shellboy_tui::live_work_model::LiveWorkSnapshot {
    shellboy_tui::live_work_model::prepare_in(raw, crate::shared::startup::UiLanguage::Ja)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use shellboy_protocol::shell_reply::ShellWait;
    use shellboy_tui::live_work_model::{LiveWorkTarget, WaitInfo, age, label, prepare_in};
    use std::time::Duration;

    fn shell(id: &str, run: &str, started_at: &str) -> RunningShell {
        RunningShell {
            execution_id: id.into(),
            run_id: run.into(),
            turn_id: Some("u".into()),
            command_excerpt: Some("printf saved\u{1b}[31m command".into()),
            state: "running".into(),
            started_at: Some(started_at.into()),
            description: None,
            wait: None,
        }
    }
    /// The Run `r` with four running shells and one shell of another Run.
    fn page() -> RunningPage {
        RunningPage {
            shells: vec![
                shell("s-old", "r", "2020-01-01T00:00:00Z"),
                shell("s-new", "r", "2020-01-01T00:00:03Z"),
                shell("s-third", "r", "2020-01-01T00:00:04Z"),
                shell("s-fourth", "r", "2020-01-01T00:00:05Z"),
                shell("foreign", "lineage-run", "2010-01-01T00:00:00Z"),
            ],
            complete: true,
        }
    }
    fn wait(operation: &str, conditions: &[serde_json::Value], timeout_ms: u64) -> ShellWait {
        ShellWait {
            operation_id: operation.into(),
            accepted_at: "2020-01-01T00:00:02Z".into(),
            timeout_ms,
            condition_count: conditions.len() as u32,
            first_condition: serde_json::from_value(conditions[0].clone()).unwrap(),
        }
    }
    fn waiting(page: &mut RunningPage, execution: &str, wait: ShellWait) {
        page.shells
            .iter_mut()
            .find(|shell| shell.execution_id == execution)
            .unwrap()
            .wait = Some(wait);
    }
    /// The kept wait row with the label and target the owner reads resolve.
    fn resolved(raw: &mut RawLiveWork, label: &str, target: WaitTarget) {
        let row = raw.rows.iter_mut().find(|row| row.kind == "wait").unwrap();
        row.label = Some(label.into());
        row.wait_target = Some(target);
    }

    #[test]
    fn row_limit_bounds_the_merge_without_changing_counts() {
        for (limit, rows, overflow) in [(1, 1, 3), (3, 3, 1), (10, 4, 0)] {
            let snapshot = prepare(assemble("r", 4, &page(), limit).unwrap());
            assert_eq!(snapshot.rows.len(), rows);
            assert_eq!(snapshot.overflow, overflow);
            assert_eq!(snapshot.shells, 4);
        }
        for invalid in [0, 11] {
            assert!(assemble("r", 4, &page(), invalid).is_err());
        }
    }

    #[test]
    fn owned_count_at_the_bound_is_a_lower_bound() {
        let snapshot = prepare(assemble("r", 128, &page(), 3).unwrap());
        assert_eq!(snapshot.shells, 128);
        assert!(snapshot.counts_capped);
        assert_eq!(snapshot.rows.len(), 3);
        assert_eq!(snapshot.overflow, 125);
    }

    #[test]
    fn selected_wait_describes_first_target_and_replaces_its_shell() {
        let mut page = page();
        waiting(
            &mut page,
            "s-old",
            wait(
                "w",
                &[
                    json!({"type":"shell_ended","execution_id":"s-new"}),
                    json!({"type":"run_ended","run_id":"child-run"}),
                ],
                300000,
            ),
        );
        let raw = || {
            let mut raw = assemble("r", 4, &page, 10).unwrap();
            resolved(&mut raw, "printf saved", WaitTarget::Shell("s-new".into()));
            raw
        };
        let snapshot = prepare(raw());
        assert_eq!(
            (snapshot.shells, snapshot.waits, snapshot.overflow),
            (4, Some(1), 0)
        );
        assert!(!snapshot.rows.iter().any(|r| matches!(&r.target, LiveWorkTarget::Shell { execution_id, .. } if execution_id == "s-old")));
        let wait = snapshot
            .rows
            .iter()
            .find(|r| matches!(r.target, LiveWorkTarget::Wait { .. }))
            .unwrap();
        assert!(
            wait.label.contains("shell の終了")
                && wait.label.contains("printf saved")
                && wait.label.contains("他1件"),
            "{}",
            wait.label
        );
        assert_eq!(
            wait.wait_info,
            Some(WaitInfo {
                target: Some(WaitTarget::Shell("s-new".into())),
                timeout: Some(Duration::from_secs(300))
            })
        );
        let english = prepare_in(raw(), crate::shared::startup::UiLanguage::En);
        let english_wait = english
            .rows
            .iter()
            .find(|row| matches!(row.target, LiveWorkTarget::Wait { .. }))
            .unwrap();
        for expected in ["Shell ended", "1 more", "printf saved"] {
            assert!(
                english_wait.label.contains(expected),
                "{}",
                english_wait.label
            );
        }
        assert!(!english_wait.label.contains("shell の終了"));
    }

    #[test]
    fn multiple_thread_targets_are_summarized_and_missing_target_stays_unknown() {
        for (condition, label, expected) in [
            (
                json!({"type":"thread_settled", "thread_ids":["child","lineage"], "states":["completed"]}),
                Some("First child"),
                "First child | 他1会話",
            ),
            (
                json!({"type":"run_ended", "run_id":"missing-run"}),
                None,
                "対象不明",
            ),
        ] {
            let mut page = page();
            waiting(&mut page, "s-old", wait("w", &[condition], 30000));
            let mut raw = assemble("r", 4, &page, 10).unwrap();
            if let Some(label) = label {
                resolved(&mut raw, label, WaitTarget::Thread("child".into()));
            }
            let snapshot = prepare(raw);
            let wait = snapshot
                .rows
                .iter()
                .find(|r| matches!(r.target, LiveWorkTarget::Wait { .. }))
                .unwrap();
            assert!(wait.label.contains(expected), "{}", wait.label);
        }
    }

    #[test]
    fn common_description_preserves_real_command_label() {
        let mut page = page();
        page.shells[0].description = Some("Inspect files".into());
        let snapshot = prepare(assemble("r", 4, &page, 3).unwrap());
        let first = &snapshot.rows[0];
        assert_eq!(first.description.as_deref(), Some("Inspect files"));
        assert!(first.label.contains("printf saved"));
        assert!(
            matches!(&first.target, LiveWorkTarget::Shell { execution_id, .. } if execution_id == "s-old")
        );
    }

    #[test]
    fn waits_count_only_for_the_selected_run_and_an_incomplete_page_is_unknown() {
        let mut page = page();
        let message = || {
            wait(
                "w",
                &[json!({"type":"message_delivered","message_id":"m"})],
                30000,
            )
        };
        waiting(&mut page, "s-old", message());
        waiting(
            &mut page,
            "foreign",
            wait(
                "other",
                &[json!({"type":"message_delivered","message_id":"m"})],
                30000,
            ),
        );
        let snapshot = prepare(assemble("r", 4, &page, 3).unwrap());
        assert_eq!(
            (snapshot.shells, snapshot.waits, snapshot.overflow),
            (4, Some(1), 1)
        );
        assert!(
            matches!(&snapshot.rows[0].target, LiveWorkTarget::Wait { operation_id, .. } if operation_id == "w")
        );
        assert!(
            matches!(&snapshot.rows[1].target, LiveWorkTarget::Shell { execution_id, .. } if execution_id == "s-new")
        );
        page.complete = false;
        let unknown = prepare(assemble("r", 4, &page, 10).unwrap());
        assert_eq!(unknown.waits, None);
        assert!(
            unknown
                .rows
                .iter()
                .all(|row| !matches!(row.target, LiveWorkTarget::Wait { .. }))
        );
    }

    #[test]
    fn invalid_or_future_saved_times_stay_unknown_and_labels_are_bounded() {
        assert!(age(Some("invalid"), chrono::Utc::now()).is_none());
        assert!(age(Some("2999-01-01T00:00:00Z"), chrono::Utc::now()).is_none());
        assert!(age(None, chrono::Utc::now()).is_none());
        assert_eq!(
            label(Some(&"x".repeat(1000)), "fallback").chars().count(),
            512
        );
    }

    #[test]
    fn chronological_display_handles_fractional_and_offset_times_with_unknown_last() {
        let mut page = page();
        for (id, at) in [
            ("s-old", "2020-01-01T00:00:00Z"),
            ("s-new", "2020-01-01T00:00:00.1Z"),
            ("s-third", "invalid"),
            ("s-fourth", "2020-01-01T01:00:00.2+01:00"),
        ] {
            page.shells
                .iter_mut()
                .find(|shell| shell.execution_id == id)
                .unwrap()
                .started_at = Some(at.into());
        }
        let snapshot = prepare(assemble("r", 4, &page, 10).unwrap());
        let order: Vec<_> = snapshot
            .rows
            .iter()
            .map(|row| match &row.target {
                LiveWorkTarget::Shell { execution_id, .. } => execution_id.as_str(),
                LiveWorkTarget::Wait { operation_id, .. } => operation_id.as_str(),
            })
            .collect();
        assert_eq!(order, ["s-old", "s-new", "s-fourth", "s-third"]);
    }

    #[test]
    fn delayed_preparation_keeps_snapshot_clock_before_new_output_markers() {
        let raw = assemble("r", 4, &page(), 3).unwrap();
        let observed_at = raw.observed_at;
        let expected_elapsed = age(Some("2020-01-01T00:00:00Z"), raw.wall_at);
        // Preparation may run later on the presentation worker; it keeps the
        // DB snapshot's clock, so a newer commit marker still supersedes it.
        let prepared = prepare(raw);
        assert_eq!(prepared.observed_at, observed_at);
        assert_eq!(prepared.rows[0].elapsed_base, expected_elapsed);
    }
}
