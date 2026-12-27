use shellboy_protocol::{
    command_args::WaitCondition, shell_reply::ShellWait, startup::UiLanguage,
    thread_reply::ThreadTitleFallback,
};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LiveWorkTarget {
    Shell {
        execution_id: String,
        turn_id: Option<String>,
    },
    Wait {
        operation_id: String,
        execution_id: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitInfo {
    pub target: Option<WaitTarget>,
    pub timeout: Option<Duration>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitTarget {
    Shell(String),
    Run(String),
    Thread(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveWorkState {
    Starting,
    Running,
    Stopping,
    Waiting,
    Other(String),
}
impl From<String> for LiveWorkState {
    fn from(state: String) -> Self {
        match state.as_str() {
            "starting" => Self::Starting,
            "running" | "live" => Self::Running,
            "stopping" => Self::Stopping,
            "waiting" => Self::Waiting,
            _ => Self::Other(state),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LiveWorkRow {
    pub target: LiveWorkTarget,
    pub label: String,
    pub description: Option<String>,
    pub state: LiveWorkState,
    pub started_at: Option<String>,
    pub elapsed_base: Option<Duration>,
    pub last_output_at: Option<String>,
    pub wait_info: Option<WaitInfo>,
    pub output_age_base: Option<Duration>,
}
impl PartialEq for LiveWorkRow {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target
            && self.label == other.label
            && self.description == other.description
            && self.state == other.state
            && self.started_at == other.started_at
            && self.last_output_at == other.last_output_at
            && self.wait_info == other.wait_info
    }
}
impl Eq for LiveWorkRow {}
#[derive(Clone, Debug)]
pub struct LiveWorkSnapshot {
    pub run_id: String,
    pub rows: Vec<LiveWorkRow>,
    pub shells: u64,

    pub waits: Option<u64>,
    pub overflow: u64,
    pub counts_capped: bool,
    pub observed_at: Instant,
}
impl PartialEq for LiveWorkSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.run_id == other.run_id
            && self.rows == other.rows
            && self.shells == other.shells
            && self.waits == other.waits
            && self.overflow == other.overflow
            && self.counts_capped == other.counts_capped
    }
}
impl Eq for LiveWorkSnapshot {}
impl LiveWorkTarget {
    pub fn retained_bytes(&self) -> usize {
        match self {
            Self::Shell {
                execution_id,
                turn_id,
            } => execution_id.capacity() + opt_string_bytes(turn_id),
            Self::Wait {
                operation_id,
                execution_id,
            } => operation_id.capacity() + execution_id.capacity(),
        }
    }
}
impl LiveWorkSnapshot {
    pub fn retained_bytes(&self) -> usize {
        self.run_id.capacity()
            + self.rows.capacity() * std::mem::size_of::<LiveWorkRow>()
            + self
                .rows
                .iter()
                .map(|row| {
                    row.target.retained_bytes()
                        + row.label.capacity()
                        + match &row.state {
                            LiveWorkState::Other(text) => text.capacity(),
                            _ => 0,
                        }
                        + opt_string_bytes(&row.description)
                        + opt_string_bytes(&row.started_at)
                        + opt_string_bytes(&row.last_output_at)
                        + row
                            .wait_info
                            .as_ref()
                            .and_then(|wait| wait.target.as_ref())
                            .map_or(0, |target| match target {
                                WaitTarget::Shell(id)
                                | WaitTarget::Run(id)
                                | WaitTarget::Thread(id) => id.capacity(),
                            })
                })
                .sum::<usize>()
    }
}

fn opt_string_bytes(value: &Option<String>) -> usize {
    value.as_ref().map_or(0, String::capacity)
}

/// One running shell row of the owner's `shell.list`; only these fields are read.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct RunningShell {
    pub execution_id: String,
    pub run_id: String,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub command_excerpt: Option<String>,
    pub state: String,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub wait: Option<ShellWait>,
}

/// One `shell.list` page of the selected Thread's running shells; `complete`
/// is false when more running shells exist than the page returned.
pub struct RunningPage {
    pub shells: Vec<RunningShell>,
    pub complete: bool,
}

pub struct RawLiveWork {
    run_id: String,
    pub rows: Vec<RawRow>,
    shells: u64,

    waits: Option<u64>,
    known_waits: u64,
    duplicate_shells: u64,
    pub observed_at: Instant,
    pub wall_at: chrono::DateTime<chrono::Utc>,
}
pub struct RawRow {
    pub kind: &'static str,
    pub id: String,
    related: Option<String>,
    execution: String,
    pub label: Option<String>,
    pub title_fallback: Option<ThreadTitleFallback>,
    description: Option<String>,
    state: LiveWorkState,
    started_at: Option<String>,
    pub output_at: Option<String>,
    pub wait: Option<ShellWait>,
    pub wait_target: Option<WaitTarget>,
    pub target_read_failed: bool,
}

fn started(at: Option<&str>) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(at?).ok()
}

/// Order the Run's running shells and waits oldest first (unknown starts last)
/// and keep `limit` rows. A waiting shell is shown as its wait. Counts are the
/// owner's: `owned_shells` includes starting and stopping shells.
pub fn assemble(
    run_id: &str,
    owned_shells: u64,
    page: &RunningPage,
    limit: usize,
) -> Result<RawLiveWork, &'static str> {
    if !(1..=10).contains(&limit) {
        return Err("Live work row limit must be in 1..=10");
    }
    let shells: Vec<_> = page.shells.iter().filter(|s| s.run_id == run_id).collect();
    let known = page.complete;
    let mut rows: Vec<RawRow> = Vec::new();
    let mut waiting = std::collections::BTreeSet::new();
    for shell in &shells {
        match (&shell.wait, known) {
            (Some(wait), true) => {
                waiting.insert(shell.execution_id.clone());
                rows.push(RawRow {
                    kind: "wait",
                    id: wait.operation_id.clone(),
                    related: None,
                    execution: shell.execution_id.clone(),
                    label: None,
                    title_fallback: None,
                    description: None,
                    state: LiveWorkState::Waiting,
                    started_at: Some(wait.accepted_at.clone()),
                    output_at: None,
                    wait: Some(wait.clone()),
                    wait_target: None,
                    target_read_failed: false,
                });
            }
            _ => rows.push(RawRow {
                kind: "shell",
                id: shell.execution_id.clone(),
                related: shell.turn_id.clone(),
                execution: shell.execution_id.clone(),
                label: shell.command_excerpt.clone(),
                title_fallback: None,
                description: shell.description.clone(),
                state: shell.state.clone().into(),
                started_at: shell.started_at.clone(),
                output_at: None,
                wait: None,
                wait_target: None,
                target_read_failed: false,
            }),
        }
    }
    rows.sort_by(|a, b| {
        let (left, right) = (
            started(a.started_at.as_deref()),
            started(b.started_at.as_deref()),
        );
        (left.is_none(), left, &a.id, a.kind).cmp(&(right.is_none(), right, &b.id, b.kind))
    });
    rows.truncate(limit);
    let known_waits = waiting.len() as u64;
    Ok(RawLiveWork {
        run_id: run_id.into(),
        rows,
        shells: owned_shells,
        waits: known.then_some(known_waits),
        known_waits,
        duplicate_shells: known_waits,
        observed_at: Instant::now(),
        wall_at: chrono::Utc::now(),
    })
}

pub fn age(saved: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> Option<Duration> {
    let saved = chrono::DateTime::parse_from_rfc3339(saved?).ok()?;
    now.signed_duration_since(saved).to_std().ok()
}
pub fn label(value: Option<&str>, fallback: &str) -> String {
    let (safe, _) = shellboy_protocol::plain_text::sanitize_plain(value.unwrap_or_default(), 0);
    let safe: String = safe.chars().take(512).collect();
    if safe.trim().is_empty() {
        fallback.into()
    } else {
        safe
    }
}

pub fn prepare_in(raw: RawLiveWork, language: UiLanguage) -> LiveWorkSnapshot {
    let observed_at = raw.observed_at;
    let now = raw.wall_at;
    let overflow = raw
        .shells
        .saturating_add(raw.known_waits)
        .saturating_sub(raw.duplicate_shells)
        .saturating_sub(raw.rows.len() as u64);
    let rows = raw
        .rows
        .into_iter()
        .map(|mut row| {
            let wait_info = (row.kind == "wait").then(|| WaitInfo {
                target: row.wait_target.take(),
                timeout: row
                    .wait
                    .as_ref()
                    .map(|wait| Duration::from_millis(wait.timeout_ms)),
            });
            let (target, display) = match row.kind {
                "shell" => (
                    LiveWorkTarget::Shell {
                        execution_id: row.id,
                        turn_id: row.related,
                    },
                    label(
                        row.label.as_deref(),
                        crate::i18n::local!(
                            language,
                            "コマンド（内容未記録）",
                            "Command (not recorded)"
                        ),
                    ),
                ),
                _ => (
                    LiveWorkTarget::Wait {
                        operation_id: row.id,
                        execution_id: row.execution,
                    },
                    {
                        let condition = row.wait.as_ref().map(|wait| &wait.first_condition);
                        let kind = match condition {
                            Some(WaitCondition::ShellEnded { .. }) => {
                                crate::i18n::local!(language, "shell の終了", "Shell ended")
                            }
                            Some(WaitCondition::ShellOutput { .. }) => {
                                crate::i18n::local!(language, "shell の出力", "Shell output")
                            }
                            Some(WaitCondition::TurnCompleted { .. }) => {
                                crate::i18n::local!(language, "子の回答", "Child response")
                            }
                            Some(WaitCondition::RunEnded { .. }) => {
                                crate::i18n::local!(language, "Run の終了", "Run ended")
                            }
                            Some(WaitCondition::ThreadSettled { .. }) => {
                                crate::i18n::local!(language, "会話の状態", "Conversation state")
                            }
                            _ => {
                                crate::i18n::local!(language, "待機対象不明", "Unknown wait target")
                            }
                        };
                        let title = row.title_fallback.map(|fallback| {
                            crate::display_header::title_fallback(fallback, language)
                        });
                        let name = label(
                            title.as_deref().or(row.label.as_deref()),
                            if row.target_read_failed {
                                crate::i18n::local!(
                                    language,
                                    "対象を取得できません",
                                    "Target read unavailable"
                                )
                            } else {
                                crate::i18n::local!(language, "対象不明", "Unknown target")
                            },
                        );
                        let others = row
                            .wait
                            .as_ref()
                            .map_or(0, |wait| wait.condition_count)
                            .saturating_sub(1);
                        let other_threads = match condition {
                            Some(WaitCondition::ThreadSettled { thread_ids, .. }) => {
                                thread_ids.len().saturating_sub(1)
                            }
                            _ => 0,
                        };
                        let thread_summary = if other_threads > 0 {
                            match language {
                                UiLanguage::Ja => {
                                    crate::text_width::glyphs::formatted!(
                                        " · 他{other_threads}会話",
                                        " | 他{other_threads}会話"
                                    )
                                }
                                UiLanguage::En => {
                                    crate::text_width::glyphs::formatted!(
                                        " · {other_threads} other threads",
                                        " | {other_threads} other threads"
                                    )
                                }
                            }
                        } else {
                            String::new()
                        };
                        crate::text_width::glyphs::formatted!(
                            "{kind} · {name}{thread_summary}{}",
                            "{kind} | {name}{thread_summary}{}",
                            if others > 0 {
                                match language {
                                    UiLanguage::Ja => {
                                        crate::text_width::glyphs::formatted!(
                                            " · 他{others}件",
                                            " | 他{others}件"
                                        )
                                    }
                                    UiLanguage::En => {
                                        crate::text_width::glyphs::formatted!(
                                            " · {others} more",
                                            " | {others} more"
                                        )
                                    }
                                }
                            } else {
                                String::new()
                            }
                        )
                    },
                ),
            };
            LiveWorkRow {
                target,
                label: display,
                description: shellboy_protocol::tool_description::label(row.description.as_deref()),
                state: row.state,
                elapsed_base: age(row.started_at.as_deref(), now),
                output_age_base: age(row.output_at.as_deref(), now),
                started_at: row.started_at,
                last_output_at: row.output_at,
                wait_info,
            }
        })
        .collect();
    LiveWorkSnapshot {
        run_id: raw.run_id,
        rows,
        shells: raw.shells,

        waits: raw.waits,
        overflow,
        counts_capped: raw.shells == 128,
        observed_at,
    }
}
