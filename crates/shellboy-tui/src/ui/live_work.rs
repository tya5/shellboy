//! Bounded fixed-region projection of work owned by the selected Run.
//! Saved elapsed bases are independent of the UI-observed Turn clock.
use super::*;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::region::fit;
use crate::region::{RegionHit, RegionState};
use crate::ui::text_width::glyphs;
use crate::ui_action::UiAction;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use crate::ui_update::UiUpdate;
use shellboy_protocol::startup::UiLanguage;

fn phase_label(state: &str, language: UiLanguage) -> Option<&'static str> {
    use shellboy_protocol::activity::ActivityPhase::*;
    [
        Idle,
        Sending,
        Reflecting,
        Preparing,
        AwaitingModel,
        Retrying,
        Receiving,
        Tools,
        Running,
        Waiting,
        Background,
        Continuing,
        Stopping,
        Recovery,
        Failed,
        Stopped,
        Completed,
    ]
    .into_iter()
    .find(|phase| {
        crate::animation::phase_column_label(*phase, UiLanguage::Ja) == state
            || crate::animation::phase_column_label(*phase, UiLanguage::En) == state
    })
    .map(|phase| crate::watch::phase_label(phase, language, false))
}

#[derive(Clone, Copy)]
enum WorkMessage<'a> {
    State(&'a str),
    Heading { empty: bool, folded: bool },
    Counts { shells: u64, waits: Option<u64> },
    More(u64),
    OutputAge(u64),
    Elapsed(u64),
    Oldest(u64),
    Deadline(Option<u64>),
    PreviewLimit,
    PreviewNotice,
    PreviewLoading,
}
impl<'a> WorkMessage<'a> {
    fn state(row: &'a LiveWorkRow) -> Self {
        Self::State(&row.state)
    }

    fn render(self, language: UiLanguage) -> String {
        use UiLanguage::{En, Ja};
        let rendered: String = match (language, self) {
            (En, Self::State(state)) => phase_label(state, language)
                .unwrap_or(match state {
                    "starting" => "Starting",
                    "running" | "live" => "Running",
                    "stopping" => "Stopping",
                    "waiting" => "Waiting",
                    other => other,
                })
                .into(),
            (Ja, Self::State(state)) => phase_label(state, language)
                .unwrap_or(match state {
                    "starting" => "起動中",
                    "running" | "live" => "実行中",
                    "stopping" => "停止中",
                    "waiting" => "待機中",
                    other => other,
                })
                .into(),
            (lang, Self::Heading { empty: true, .. }) => {
                let heading = Self::Heading {
                    empty: false,
                    folded: false,
                }
                .render(lang);
                format!(
                    "{heading}{}{}",
                    glyphs::separator(),
                    crate::region::empty_heading(lang)
                )
            }
            (En, Self::Heading { folded: true, .. }) => "Owned work | Folded".into(),
            (Ja, Self::Heading { folded: true, .. }) => "抱えている作業 | 折りたたみ".into(),
            (En, Self::Heading { .. }) => "Owned work".into(),
            (Ja, Self::Heading { .. }) => "抱えている作業".into(),
            (
                En,
                Self::Counts {
                    shells,

                    waits: Some(waits),
                },
            ) => format!("Shells: {shells} | Waits: {waits}"),
            (
                En,
                Self::Counts {
                    shells,

                    waits: None,
                },
            ) => format!("Shells: {shells} | Waits: unknown"),
            (
                Ja,
                Self::Counts {
                    shells,

                    waits: Some(waits),
                },
            ) => format!("shell {shells} | 待機 {waits}"),
            (
                Ja,
                Self::Counts {
                    shells,

                    waits: None,
                },
            ) => format!("shell {shells} | 待機 未取得"),
            (En, Self::More(1)) => "1 more item".into(),
            (En, Self::More(count)) => format!("{count} more items"),
            (Ja, Self::More(count)) => format!("他{count}件"),
            (En, Self::Elapsed(seconds)) => format!("{seconds}s"),
            (Ja, Self::Elapsed(seconds)) => {
                crate::presentation::elapsed_text(seconds.saturating_mul(1000), false)
            }
            (En, Self::OutputAge(seconds)) => format!("Last output: {seconds}s ago"),
            (Ja, Self::OutputAge(seconds)) => format!(
                "最後の出力 {}前",
                crate::presentation::elapsed_text(seconds.saturating_mul(1000), false)
            ),
            (En, Self::Oldest(seconds)) => format!("Oldest work: {seconds}s"),
            (Ja, Self::Oldest(seconds)) => format!(
                "最古 {}",
                crate::presentation::elapsed_text(seconds.saturating_mul(1000), false)
            ),
            (En, Self::Deadline(Some(seconds))) => format!("Deadline estimate: {seconds}s"),
            (Ja, Self::Deadline(Some(seconds))) => format!(
                "期限目安 {}",
                crate::presentation::elapsed_text(seconds.saturating_mul(1000), false)
            ),
            (En, Self::Deadline(None)) => "Deadline unknown".into(),
            (Ja, Self::Deadline(None)) => "期限不明".into(),
            (En, Self::PreviewLimit) => "Output exceeds display limit | F6 Details".into(),
            (Ja, Self::PreviewLimit) => "出力の表示上限を超えました | F6 詳細".into(),
            (En, Self::PreviewNotice) => "  |   | . Display excerpt | F6 Details".into(),
            (Ja, Self::PreviewNotice) => "  |   | . 表示用抜粋 | F6 詳細".into(),
            (En, Self::PreviewLoading) => "  |   | Loading output.".into(),
            (Ja, Self::PreviewLoading) => "  |   | 出力を取得中.".into(),
        };
        match self {
            Self::State(_) => rendered,
            Self::PreviewNotice | Self::PreviewLoading => {
                let prefix = format!("  {}   {} ", glyphs::vertical(), glyphs::vertical());
                let body = rendered.strip_prefix("  |   | ").unwrap_or(&rendered);
                let body = match self {
                    Self::PreviewNotice => format!(
                        "{}{}",
                        glyphs::ellipsis(),
                        body.strip_prefix('.').unwrap_or(body)
                    ),
                    Self::PreviewLoading => format!(
                        "{}{}",
                        body.strip_suffix('.').unwrap_or(body),
                        glyphs::ellipsis()
                    ),
                    _ => unreachable!(),
                };
                format!("{prefix}{}", glyphs::decorate(&body))
            }
            _ => glyphs::decorate(&rendered),
        }
    }
}

use crate::live_work_model::{LiveWorkRow, LiveWorkSnapshot, LiveWorkTarget, WaitTarget};

fn counts_text(snapshot: &LiveWorkSnapshot, language: UiLanguage) -> String {
    if !snapshot.counts_capped {
        return WorkMessage::Counts {
            shells: snapshot.shells,

            waits: snapshot.waits,
        }
        .render(language);
    }
    let shells = super::activity::count_label(snapshot.shells, true, language);
    let waits = snapshot.waits.map(|n| n.to_string()).unwrap_or_else(|| {
        match language {
            UiLanguage::En => "unknown",
            UiLanguage::Ja => "未取得",
        }
        .into()
    });
    match language {
        UiLanguage::En => format!("Shells: {shells} | Waits: {waits}"),
        UiLanguage::Ja => format!("shell {shells} | 待機 {waits}"),
    }
}

fn more_text(count: u64, capped: bool, language: UiLanguage) -> String {
    if !capped {
        return WorkMessage::More(count).render(language);
    }
    match language {
        UiLanguage::En => format!("at least {count} more items"),
        UiLanguage::Ja => format!("他{count}件以上"),
    }
}
use crate::selected_preview::LiveOutputPreview;
#[derive(Debug, Default)]
pub(super) struct LiveWorkView {
    language: UiLanguage,
    pub(super) region: RegionState<LiveWorkTarget>,
    snapshot: Option<LiveWorkSnapshot>,
    open: Option<String>,
    preview: Option<LiveOutputPreview>,
    error: Option<String>,
    markers: BTreeMap<String, Instant>,
    seconds: Vec<(Option<u64>, Option<u64>)>,
    clock_origin: Option<Instant>,
    clock_step: Option<u64>,
    revision: u64,
    published: Option<(Vec<String>, Option<String>)>,
}
fn bounded(text: &str, limit: usize) -> String {
    crate::presentation::sanitize_plain(&text.chars().take(limit).collect::<String>(), 0)
        .0
        .replace(['\n', '\r', '\t'], " ")
        .chars()
        .take(limit)
        .collect()
}
fn byte_boundary(text: &str, limit: usize) -> usize {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

impl LiveWorkView {
    pub(super) fn retained_bytes(&self) -> usize {
        self.region.retained_bytes(LiveWorkTarget::retained_bytes)
            + self
                .snapshot
                .as_ref()
                .map_or(0, LiveWorkSnapshot::retained_bytes)
            + view::opt_string_bytes(&self.open)
            + view::opt_string_bytes(&self.error)
            + self.preview.as_ref().map_or(0, |preview| {
                preview.stdout.capacity() + preview.stderr.capacity()
            })
            + self
                .markers
                .keys()
                .map(|id| expanded_id_bytes(id) + std::mem::size_of::<Instant>())
                .sum::<usize>()
            + self.seconds.capacity() * std::mem::size_of::<(Option<u64>, Option<u64>)>()
            + self.published.as_ref().map_or(0, |(ids, open)| {
                view::string_vec_bytes(ids) + view::opt_string_bytes(open)
            })
    }

    pub fn set_language(&mut self, language: UiLanguage) {
        self.language = language;
    }
    pub fn accept(&mut self, snapshot: Option<LiveWorkSnapshot>, now: Instant) -> bool {
        let mut snapshot = snapshot;
        if let Some(snapshot) = &mut snapshot {
            snapshot.rows.truncate(10);
            for row in &mut snapshot.rows {
                row.label = bounded(&row.label, 512);
                row.description =
                    shellboy_protocol::tool_description::label(row.description.as_deref());
                row.state = bounded(&row.state, 64);
            }
        }
        let changed = self.snapshot != snapshot;
        let owner_changed =
            self.snapshot.as_ref().map(|s| &s.run_id) != snapshot.as_ref().map(|s| &s.run_id);
        if owner_changed {
            self.close();
            self.region.selected = None;
            self.markers.clear();
            self.clock_origin = snapshot.as_ref().map(|snapshot| snapshot.observed_at);
        }
        if changed {
            self.clock_step = None;
        }
        // A newer saved output timestamp supersedes an earlier local commit
        // observation. Preserve markers produced after that DB snapshot.
        if let Some(next) = &snapshot {
            for row in &next.rows {
                if let LiveWorkTarget::Shell { execution_id, .. } = &row.target
                    && self
                        .snapshot
                        .as_ref()
                        .and_then(|old| old.rows.iter().find(|old| old.target == row.target))
                        .is_some_and(|old| old.last_output_at != row.last_output_at)
                    && self
                        .markers
                        .get(execution_id)
                        .is_some_and(|at| *at <= next.observed_at)
                {
                    self.markers.remove(execution_id);
                }
            }
        }
        self.snapshot = snapshot;
        if self.snapshot.is_none() {
            self.region.active = false;
        }
        if let Some(key) = &self.region.selected {
            if !self.rows().iter().any(|row| &row.target == key) {
                let replacement = match key {
                    LiveWorkTarget::Shell { execution_id, .. } => {
                        let mut matches = self.rows().iter().filter(|row| matches!(
                            &row.target, LiveWorkTarget::Wait { execution_id: id, .. } if id == execution_id
                        ));
                        let first = matches.next().map(|row| row.target.clone());
                        if matches.next().is_none() { first } else { None }
                    }
                    LiveWorkTarget::Wait { execution_id, .. } => self.rows().iter().find(|row| matches!(
                        &row.target, LiveWorkTarget::Shell { execution_id: id, .. } if id == execution_id
                    )).map(|row| row.target.clone()),
                };
                if let Some(replacement) = replacement {
                    self.region.selected = Some(replacement);
                }
            }
        } else {
            self.region.selected = self.rows().first().map(|row| row.target.clone());
        }
        if self.open.as_ref().is_some_and(|id| {
            !self.rows().iter().any(|row| {
                matches!(
                    &row.target, LiveWorkTarget::Shell { execution_id, .. } if execution_id == id
                )
            })
        }) {
            self.preview = None;
            self.error = None;
        }
        self.markers.retain(|id,_|self.snapshot.as_ref().is_some_and(|s|s.rows.iter().any(|row|matches!(&row.target,LiveWorkTarget::Shell {execution_id,..} if execution_id==id))));
        changed | self.advance(now)
    }
    fn rows(&self) -> &[LiveWorkRow] {
        self.snapshot.as_ref().map_or(&[], |s| s.rows.as_slice())
    }
    /// Apply region layout preferences; preview lifecycle stays domain-owned.
    pub fn configure(&mut self, collapsed: bool, capacity: usize) {
        self.region.configure(collapsed, capacity);
        if collapsed {
            self.close();
        }
    }
    fn has_work(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|s| !s.rows.is_empty() || s.overflow > 0)
    }
    /// Empty work uses only its heading; work keeps the configured open height.
    pub fn height(&self, available: u16) -> u16 {
        let preview = if self
            .open
            .as_ref()
            .is_some_and(|id| self.visible_execution(id))
        {
            3
        } else {
            0
        };
        self.region
            .layout()
            .height(available, preview, self.has_work())
    }
    pub fn set_area(&mut self, area: Rect) {
        let total = self.rows().len();
        let overflow = self.snapshot.as_ref().is_some_and(|s| s.overflow > 0);
        self.region.set_area(area, total, overflow);
        self.region.displayed_keys = self
            .rows()
            .iter()
            .take(self.region.visible_rows)
            .map(|row| row.target.clone())
            .collect();
        if self.region.selected.is_none() && self.region.visible_rows > 0 {
            self.region.selected = self.rows().first().map(|row| row.target.clone());
        }
        if self
            .open
            .as_ref()
            .is_some_and(|execution| !self.visible_execution(execution))
        {
            self.preview = None;
            self.error = None;
        }
    }
    fn visible_execution(&self, execution: &str) -> bool {
        self.region.area.is_some() && self.rows().iter().take(self.region.visible_rows).any(|row|
            matches!(&row.target,LiveWorkTarget::Shell {execution_id,..} if execution_id==execution))
    }
    fn output_age_label(&self, index: usize) -> Option<String> {
        let age = self.seconds.get(index)?.1?;
        Some(format!(
            "{}{}",
            glyphs::separator(),
            WorkMessage::OutputAge(age).render(self.language)
        ))
    }
    /// The heading's blink origin (#90): the section's existing seconds
    /// clock, only while the section is drawn.
    pub fn blink_origin(&self) -> Option<Instant> {
        self.region
            .area
            .filter(|_| self.has_work())
            .and(self.snapshot.as_ref())
            .and(self.clock_origin)
    }
    pub fn advance(&mut self, now: Instant) -> bool {
        let step = self
            .clock_origin
            .map(|origin| now.saturating_duration_since(origin).as_secs());
        if self.clock_step == step && step.is_some() {
            return false;
        }
        self.clock_step = step;
        let count = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.rows.len());
        let mut changed = self.seconds.len() != count;
        self.seconds.resize(count, (None, None));
        if let Some(snapshot) = &self.snapshot {
            let since = now.saturating_duration_since(snapshot.observed_at);
            for (index, row) in snapshot.rows.iter().enumerate() {
                let elapsed = row
                    .elapsed_base
                    .map(|base| base.saturating_add(since).as_secs());
                let output = match &row.target {
                    LiveWorkTarget::Shell { execution_id, .. } => self
                        .markers
                        .get(execution_id)
                        .map(|at| now.saturating_duration_since(*at).as_secs())
                        .or_else(|| {
                            row.output_age_base
                                .map(|base| base.saturating_add(since).as_secs())
                        }),
                    _ => None,
                };
                changed |= self.seconds[index] != (elapsed, output);
                self.seconds[index] = (elapsed, output);
            }
        }
        changed
    }
    pub fn observe<C>(
        &mut self,
        thread: String,
        generation: u64,
        visible: bool,
    ) -> Option<UiAction<C>> {
        let executions = if visible && self.region.area.is_some() {
            self.rows()
                .iter()
                .take(self.region.visible_rows)
                .filter_map(|row| match &row.target {
                    LiveWorkTarget::Shell { execution_id, .. } => Some(execution_id.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        let open = self
            .open
            .as_ref()
            .filter(|id| executions.contains(id))
            .cloned();
        let desired = (executions, open);
        if self.published.as_ref() == Some(&desired)
            || (self.published.is_none() && desired.0.is_empty() && desired.1.is_none())
        {
            return None;
        }
        self.revision = self.revision.wrapping_add(1);
        self.preview = None;
        self.error = None;
        self.published = Some(desired.clone());
        Some(UiAction::ObserveLiveWork {
            thread_id: thread,
            generation,
            revision: self.revision,
            executions: desired.0,
            open: desired.1,
        })
    }
    pub fn deactivate<C>(&mut self, thread: String, generation: u64) -> Option<UiAction<C>> {
        self.region.active = false;
        self.region.area = None;
        self.region.visible_rows = 0;
        self.close();
        self.observe(thread, generation, false)
    }
    fn close(&mut self) {
        self.open = None;
        self.preview = None;
        self.error = None;
    }
    pub fn accept_markers(
        &mut self,
        revision: u64,
        markers: Vec<(String, Instant)>,
        now: Instant,
    ) -> bool {
        if revision != self.revision {
            return false;
        }
        let Some((executions, _)) = &self.published else {
            return false;
        };
        let mut changed = false;
        for (id, at) in markers.into_iter().take(10) {
            if executions.contains(&id)
                && self.visible_execution(&id)
                && self.markers.get(&id).is_none_or(|old| at > *old)
            {
                self.markers.insert(id, at);
                changed = true;
            }
        }
        if changed {
            self.clock_step = None;
        }
        self.advance(now)
    }
    pub fn accept_preview(
        &mut self,
        revision: u64,
        execution: &str,
        result: Result<LiveOutputPreview, String>,
    ) -> bool {
        if revision != self.revision
            || self.open.as_deref() != Some(execution)
            || !self.visible_execution(execution)
            || self
                .published
                .as_ref()
                .and_then(|(_, open)| open.as_deref())
                != Some(execution)
        {
            return false;
        }
        match result {
            Ok(mut preview)
                if preview.stdout.len().saturating_add(preview.stderr.len()) <= 4096 =>
            {
                preview.stdout = crate::presentation::sanitize_plain(&preview.stdout, 0).0;
                preview.stderr = crate::presentation::sanitize_plain(&preview.stderr, 0).0;
                preview
                    .stdout
                    .truncate(byte_boundary(&preview.stdout, 4096));
                let remaining = 4096 - preview.stdout.len();
                preview
                    .stderr
                    .truncate(byte_boundary(&preview.stderr, remaining));
                self.preview = Some(preview);
                self.error = None;
            }
            Ok(_) => self.error = Some(WorkMessage::PreviewLimit.render(self.language)),
            Err(error) => self.error = Some(bounded(&error, 256)),
        }
        true
    }
    fn selected(&self) -> Option<&LiveWorkRow> {
        let selected = self.region.selected.as_ref()?;
        self.rows()
            .iter()
            .take(self.region.visible_rows)
            .find(|row| &row.target == selected)
    }
    pub(super) fn move_focus(&mut self, down: bool) {
        let index = self
            .region
            .next_index(self.region.displayed_keys.iter(), down);
        self.region.selected = self.region.displayed_keys.get(index).cloned();
    }
    fn toggle(&mut self) {
        let Some(LiveWorkRow {
            target: LiveWorkTarget::Shell { execution_id, .. },
            ..
        }) = self.selected()
        else {
            return;
        };
        let id = execution_id.clone();
        if self.open.as_ref() == Some(&id) {
            self.close();
        } else {
            self.open = Some(id);
            self.preview = None;
            self.error = None;
        }
    }
    fn clock_suffix(&self) -> String {
        let timing = self
            .seconds
            .first()
            .filter(|_| {
                self.snapshot
                    .as_ref()
                    .is_none_or(|snapshot| !snapshot.counts_capped)
            })
            .and_then(|(elapsed, _)| *elapsed)
            .map(|s| {
                format!(
                    "{}{}",
                    glyphs::separator(),
                    WorkMessage::Oldest(s).render(self.language)
                )
            })
            .unwrap_or_default();
        let output = self.output_age_label(0).unwrap_or_default();
        format!("{timing}{output}")
    }
    pub fn footer(&self) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let timing = self.clock_suffix();
        Some(format!(
            "{}{sep}{}{timing}",
            WorkMessage::Heading {
                empty: false,
                folded: self.region.collapsed
            }
            .render(self.language),
            counts_text(snapshot, self.language),
            sep = glyphs::separator(),
        ))
    }
}
pub(super) fn draw(
    frame: &mut Frame<'_>,
    area: Rect,
    view: &LiveWorkView,
    palette: theme::Palette,
    describe_calls: bool,
    heading_dim: bool,
) {
    if area.height == 0 {
        return;
    }
    let hidden = view
        .snapshot
        .as_ref()
        .map_or(0, |s| view.region.hidden(s.rows.len(), s.overflow));
    let hidden_label = if view.region.visible_rows == 0 && hidden > 0 {
        format!(
            "{}{}",
            glyphs::separator(),
            more_text(
                hidden,
                view.snapshot.as_ref().is_some_and(|s| s.counts_capped),
                view.language
            )
        )
    } else {
        String::new()
    };
    let counts = view
        .snapshot
        .as_ref()
        .filter(|_| view.has_work())
        .map(|s| format!("{}{}", glyphs::separator(), counts_text(s, view.language)))
        .unwrap_or_default();
    let name = WorkMessage::Heading {
        empty: !view.has_work(),
        folded: view.region.collapsed,
    }
    .render(view.language);
    let heading = crate::region::heading(
        area.width,
        &format!("{name}{hidden_label}{counts}{}", view.clock_suffix()),
        palette,
        heading_dim,
    );
    let separate_overflow = hidden > 0
        && view.region.visible_rows > 0
        && usize::from(area.height.saturating_sub(2)) > view.region.visible_rows;
    let mut lines = crate::region::heading_lines(area, heading);
    for (index, row) in view
        .rows()
        .iter()
        .take(view.region.visible_rows)
        .enumerate()
    {
        let selected = view.region.active && view.region.selected.as_ref() == Some(&row.target);
        // One-cell, East-Asian-narrow kind glyphs; not colour dependent.
        let kind = match row.target {
            LiveWorkTarget::Shell { .. } => glyphs::SHELL,
            LiveWorkTarget::Wait { .. } => glyphs::WAIT,
        };
        let last_item = index + 1 == view.region.visible_rows;

        let elapsed = view
            .seconds
            .get(index)
            .and_then(|(e, _)| *e)
            .map(|s| {
                format!(
                    "{}{}",
                    glyphs::separator(),
                    WorkMessage::Elapsed(s).render(view.language)
                )
            })
            .unwrap_or_default();
        let age = view.output_age_label(index).unwrap_or_default();
        let deadline = row
            .wait_info
            .as_ref()
            .map(|wait| {
                match (
                    wait.timeout,
                    view.seconds.get(index).and_then(|(elapsed, _)| *elapsed),
                ) {
                    (Some(timeout), Some(elapsed)) => format!(
                        "{}{}",
                        glyphs::separator(),
                        WorkMessage::Deadline(Some(
                            timeout
                                .saturating_sub(Duration::from_secs(elapsed))
                                .as_secs()
                        ))
                        .render(view.language)
                    ),
                    _ => format!(
                        "{}{}",
                        glyphs::separator(),
                        WorkMessage::Deadline(None).render(view.language)
                    ),
                }
            })
            .unwrap_or_default();
        let linked = row
            .wait_info
            .as_ref()
            .and_then(|wait| wait.target.as_ref())
            .and_then(|target| {
                view.rows()
                    .iter()
                    .take(view.region.visible_rows)
                    .position(|other| match (target, &other.target) {
                        (WaitTarget::Shell(a), LiveWorkTarget::Shell { execution_id, .. }) => {
                            a == execution_id
                        }
                        _ => false,
                    })
            });

        let extra = if index + 1 == view.region.visible_rows && !separate_overflow {
            view.snapshot.as_ref().map_or(0, |s| {
                s.overflow
                    .saturating_add((s.rows.len() - view.region.visible_rows) as u64)
            })
        } else {
            0
        };
        let overflow = if extra > 0 {
            format!(
                "{}{}",
                glyphs::separator(),
                more_text(
                    extra,
                    view.snapshot.as_ref().is_some_and(|s| s.counts_capped),
                    view.language
                )
            )
        } else {
            String::new()
        };
        let prefix = format!(
            "{}{}",
            crate::region::numbered_branch(last_item && !separate_overflow, index + 1, false, kind),
            linked
                .map(|i| format!("{} [{}] ", glyphs::arrow(), i + 1))
                .unwrap_or_default()
        );
        let state = if matches!(row.target, LiveWorkTarget::Wait { .. }) && row.wait_info.is_some()
        {
            super::i18n::local!(view.language, "結果待ち", "Waiting for result").to_owned()
        } else {
            WorkMessage::state(row).render(view.language)
        };
        let metadata = format!("{state}{elapsed}{deadline}{age}");
        lines.push(
            crate::region::RegionRow {
                prefix,
                label: if describe_calls && !selected {
                    row.description.as_deref().unwrap_or(&row.label)
                } else {
                    &row.label
                },
                metadata: &metadata,
                overflow: &overflow,
                selected,
                metadata_style: if row.state == "stopping" && !palette.plain() {
                    Style::default().fg(theme::ATTENTION)
                } else {
                    Style::default()
                },
            }
            .paint(area.width, palette),
        );
    }
    if separate_overflow {
        lines.push(Line::styled(
            format!(
                "{} {}",
                glyphs::branch(true),
                more_text(
                    hidden,
                    view.snapshot.as_ref().is_some_and(|s| s.counts_capped),
                    view.language
                )
            ),
            palette.live_work(),
        ));
    }
    view.region.layout().pad_body(area, &mut lines);
    if view
        .open
        .as_ref()
        .is_some_and(|id| view.visible_execution(id))
        && lines.len() < usize::from(area.height)
    {
        if let Some(error) = &view.error {
            let rows = error
                .lines()
                .map(|line| Line::styled(line.to_owned(), Style::default().fg(palette.muted())))
                .collect();
            let available = usize::from(area.height).saturating_sub(lines.len());
            lines.extend(
                crate::line_layout::indented_wrap(rows, area.width)
                    .into_iter()
                    .take(available),
            );
        }
        if let Some(preview) = &view.preview {
            for (text, error) in [(&preview.stdout, false), (&preview.stderr, true)] {
                for line in text.lines() {
                    if lines.len() >= usize::from(area.height) {
                        break;
                    }
                    let row = Line::styled(
                        format!("{}   {} {line}", glyphs::vertical(), glyphs::vertical()),
                        if error {
                            Style::default().fg(theme::ATTENTION)
                        } else {
                            Style::default().fg(palette.muted())
                        },
                    );
                    let available = usize::from(area.height).saturating_sub(lines.len());
                    lines.extend(
                        crate::line_layout::indented_wrap(vec![row], area.width)
                            .into_iter()
                            .take(available),
                    );
                }
            }
            if preview.skipped || preview.decode_uncertain {
                let text = WorkMessage::PreviewNotice.render(view.language);
                let text = text.strip_prefix("  ").unwrap_or(&text).to_owned();
                let available = usize::from(area.height).saturating_sub(lines.len());
                lines.extend(
                    crate::line_layout::indented_wrap(
                        vec![Line::styled(text, Style::default().fg(palette.muted()))],
                        area.width,
                    )
                    .into_iter()
                    .take(available),
                );
            }
        } else if view.error.is_none() {
            let text = WorkMessage::PreviewLoading.render(view.language);
            let text = text.strip_prefix("  ").unwrap_or(&text).to_owned();
            let available = usize::from(area.height).saturating_sub(lines.len());
            lines.extend(
                crate::line_layout::indented_wrap(
                    vec![Line::styled(text, Style::default().fg(palette.muted()))],
                    area.width,
                )
                .into_iter()
                .take(available),
            );
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}
impl<H: Host> UiState<H> {
    /// Fold or unfold the owned-work body. Remembered for this UI process.
    pub(super) fn toggle_live_work_section(&mut self) {
        self.live_work_collapsed = !self.live_work_collapsed;
        let (collapsed, rows) = (self.live_work_collapsed, H::live_work_rows(&self.config));
        self.live_work_mut().configure(collapsed, rows);
        self.dirty = true;
    }
    pub(super) fn live_work_key(
        &mut self,
        key: KeyEvent,
    ) -> Option<Vec<UiAction<H::ClientOperation>>> {
        if !self.composer_active() || self.has_completions() {
            return None;
        }
        if !self.view().live_work.region.active || key.modifiers.contains(KeyModifiers::CONTROL) {
            return None;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Tab => self.active_view_mut().live_work.region.active = false,
            KeyCode::Up => self.active_view_mut().live_work.move_focus(false),
            KeyCode::Down => self.active_view_mut().live_work.move_focus(true),
            KeyCode::Enter => self.active_view_mut().live_work.toggle(),
            KeyCode::Char(' ') => {
                self.active_view_mut().live_work.toggle();
            }
            KeyCode::F(6) => {
                let Some(target) = self
                    .view()
                    .live_work
                    .selected()
                    .map(|row| row.target.clone())
                else {
                    return Some(vec![]);
                };
                let mut context = self.operation_context(false);
                let operation = match target {
                    LiveWorkTarget::Shell { execution_id, .. } => {
                        operations::set_reference(
                            &mut context,
                            operations::TargetKind::Execution,
                            execution_id,
                        );
                        crate::operation_kind::OpKind::ShellGet
                    }
                    LiveWorkTarget::Wait { operation_id, .. } => {
                        operations::set_reference(
                            &mut context,
                            operations::TargetKind::Operation,
                            operation_id,
                        );
                        crate::operation_kind::OpKind::OperationGet
                    }
                };
                self.invalidate_management();
                let mut popup = operations::Operations::new(context);
                popup.set_language(H::language(&self.config));
                popup.select(operation);
                self.operations = Some(popup);
            }
            KeyCode::F(7) => {}
            KeyCode::F(_) => return None,
            KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete => {}
            _ => return None,
        }
        self.dirty = true;
        Some(vec![])
    }
    pub(super) fn live_work_click(&mut self, column: u16, row: u16) -> bool {
        let index = match self.view().live_work.region.hit(column, row) {
            RegionHit::Outside => return false,
            RegionHit::Heading => {
                self.region_owner = super::held_input::RegionOwner::Live;
                self.active_view_mut().held_input.active = false;
                self.toggle_live_work_section();
                return true;
            }
            RegionHit::Blank => return true,
            RegionHit::Row(index) => index,
        };
        let target = self
            .view()
            .live_work
            .rows()
            .get(index)
            .map(|row| row.target.clone());
        if let Some(target) = target {
            self.active_view_mut().items.active = false;
            self.active_view_mut().held_input.active = false;
            self.region_owner = super::held_input::RegionOwner::Live;
            let live = &mut self.active_view_mut().live_work;
            live.region.active = true;
            live.region.selected = Some(target);
            self.dirty = true;
        }
        true
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use crate::live_work_model::WaitInfo;
    fn japanese_view() -> LiveWorkView {
        let mut view = LiveWorkView::default();
        view.set_language(UiLanguage::Ja);
        view
    }
    fn japanese_config() -> Facts {
        Facts {
            language: UiLanguage::Ja,
            ..Default::default()
        }
    }

    use super::*;
    use crate::ui::test_host::{Facts, TestHost};
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn capped_counts_and_overflow_are_explicit_lower_bounds() {
        let mut data = snapshot(crate::test_clock::std_now());
        data.counts_capped = true;
        assert!(counts_text(&data, UiLanguage::Ja).contains("2件以上"));
        assert!(counts_text(&data, UiLanguage::En).contains("at least 2"));
        assert_eq!(more_text(7, true, UiLanguage::Ja), "他7件以上");
        assert_eq!(more_text(7, true, UiLanguage::En), "at least 7 more items");
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn capped_footer_does_not_claim_an_exact_oldest_work_time() {
        let at = crate::test_clock::std_now();
        let mut view = LiveWorkView::default();
        view.set_language(UiLanguage::En);
        view.accept(Some(snapshot(at)), at);
        assert!(view.footer().unwrap().contains("Oldest work"));
        let mut capped = snapshot(at);
        capped.counts_capped = true;
        view.accept(Some(capped), at);
        let footer = view.footer().unwrap();
        assert!(footer.contains("at least"));
        assert!(
            !footer.contains("Oldest work"),
            "a truncated sample cannot identify the oldest work: {footer}"
        );
    }

    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn snapshot(at: Instant) -> LiveWorkSnapshot {
        LiveWorkSnapshot {
            run_id: "owner".into(),
            shells: 2,

            waits: Some(1),
            overflow: 1,
            counts_capped: false,
            observed_at: at,
            rows: vec![
                LiveWorkRow {
                    description: None,
                    target: LiveWorkTarget::Shell {
                        execution_id: "execution".into(),
                        turn_id: Some("answered-turn".into()),
                    },
                    label: "printf synthetic-output".into(),
                    state: "running".into(),
                    started_at: Some("2026-10-31T00:00:00Z".into()),
                    elapsed_base: Some(Duration::from_secs(900)),
                    last_output_at: None,
                    wait_info: None,
                    output_age_base: Some(Duration::from_secs(30)),
                },
                LiveWorkRow {
                    description: None,
                    target: LiveWorkTarget::Wait {
                        operation_id: "child-run".into(),
                        execution_id: "child-thread".into(),
                    },
                    label: "child task".into(),
                    state: "live".into(),
                    started_at: None,
                    elapsed_base: None,
                    last_output_at: None,
                    wait_info: None,
                    output_age_base: None,
                },
                LiveWorkRow {
                    description: None,
                    target: LiveWorkTarget::Wait {
                        operation_id: "wait-operation".into(),
                        execution_id: "execution".into(),
                    },
                    label: "saved wait".into(),
                    state: "waiting".into(),
                    started_at: None,
                    elapsed_base: None,
                    last_output_at: None,
                    wait_info: None,
                    output_age_base: None,
                },
            ],
        }
    }
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn ui(at: Instant) -> UiState<TestHost> {
        let mut ui = UiState::<TestHost>::new(&japanese_config(), PathBuf::from("/"));
        ui.select_thread("thread".into());
        ui.apply(UiUpdate::Activity {
            thread_id: "thread".into(),
            generation: ui.view().generation,
            epoch: 1,
            snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                run_id: Some("owner".into()),
                turn_id: Some("answered-turn".into()),
                phase: shellboy_protocol::activity::ActivityPhase::Background,
                turn_in_progress: false,
                live_work: Some(snapshot(at)),
                ..Default::default()
            },
            observed_at: at,
        });
        ui
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn f6_operations_form_uses_configured_language() {
        use ratatui::backend::TestBackend;
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let at = crate::test_clock::std_now();
            let mut ui = ui(at);
            ui.config.language = language;
            ui.view_mut().live_work.set_area(Rect::new(0, 0, 100, 10));
            ui.view_mut().live_work.region.active = true;
            ui.view_mut().live_work.region.selected = Some(LiveWorkTarget::Shell {
                execution_id: "execution".into(),
                turn_id: Some("answered-turn".into()),
            });
            ui.live_work_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
            let popup = ui.operations.as_ref().expect("F6 opens operations");
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal
                .draw(|frame| popup.draw(frame, frame.area(), 0))
                .unwrap();
            let screen: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            let expected = match language {
                UiLanguage::En => "Esc List",
                UiLanguage::Ja => "Esc 一 覧",
            };
            assert!(screen.contains(expected), "{language:?}: {screen}");
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn configured_cap_applies_to_ui_and_counts_hidden_rows() {
        let at = crate::test_clock::std_now();
        let mut config = japanese_config();
        config.live_work_rows = 1;
        let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
        ui.select_thread("thread".into());
        ui.apply(UiUpdate::Activity {
            thread_id: "thread".into(),
            generation: ui.view().generation,
            epoch: 1,
            snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                run_id: Some("owner".into()),
                phase: shellboy_protocol::activity::ActivityPhase::Background,
                live_work: Some(snapshot(at)),
                ..Default::default()
            },
            observed_at: at,
        });
        assert_eq!(ui.view().live_work.rows().len(), 1);
        assert_eq!(ui.view().live_work.snapshot.as_ref().unwrap().overflow, 3);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn tiny_section_shows_header_and_header_click_does_not_select() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        ui.view_mut().live_work.set_area(Rect::new(0, 0, 80, 1));
        let area = Rect::new(0, 0, 80, 1);
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 1)).unwrap();
        terminal
            .draw(|frame| {
                draw(
                    frame,
                    area,
                    &ui.view().live_work,
                    theme::Palette::from_capabilities(
                        shellboy_protocol::startup::PaletteMode::Dark,
                        true,
                        false,
                    ),
                    false,
                    false,
                )
            })
            .unwrap();
        let mut text = String::new();
        let mut x = 0;
        while x < 80 {
            let symbol = terminal.backend().buffer()[(x, 0)].symbol();
            text.push_str(symbol);
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        assert!(text.contains("◉") && text.contains("他4件"), "{text}");
        assert!(ui.live_work_click(0, 0));
        assert!(!ui.view().live_work.region.active);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn saved_work_clock_survives_answer_and_dirties_at_most_once_per_second_without_actions() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        ui.view_mut().live_work.set_area(Rect::new(0, 20, 80, 5));
        let first = ui.take_deferred_actions();
        assert!(
            matches!(first.as_slice(),[UiAction::ObserveLiveWork {executions,open:None,..}] if executions==&vec!["execution".to_string()])
        );
        assert_eq!(
            ui.view().activity.displayed_elapsed_ms(),
            None,
            "completed Turn has no running observed clock"
        );
        let mut redraws = 0;
        for tick in 1..=6000 {
            ui.dirty = false;
            ui.animation_tick(at + Duration::from_millis(tick * 100));
            redraws += usize::from(ui.dirty);
            assert!(
                ui.take_deferred_actions().is_empty(),
                "clock must not produce DB/output reads"
            );
        }
        assert_eq!(redraws, 600);
        assert_eq!(ui.view().live_work.seconds[0].0, Some(1500));
        assert_eq!(
            ui.view().live_work.rows().len(),
            3,
            "answer does not remove owned work"
        );
        let revision = ui.view().history_revision();
        ui.animation_tick(at + Duration::from_secs(601));
        assert_eq!(
            ui.view().history_revision(),
            revision,
            "display clock does not reparse history"
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn quiet_heading_blink_is_one_frame_per_second_and_static_when_motion_or_color_is_off() {
        use shellboy_protocol::startup::{MotionMode, PaletteMode};
        let at = crate::test_clock::std_now();
        for (motion, no_color, expected) in [
            (MotionMode::On, false, 60),
            (MotionMode::Off, false, 0),
            (MotionMode::On, true, 0),
        ] {
            let mut config = japanese_config();
            config.motion = motion;
            let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
            ui.palette = theme::Palette::from_capabilities(PaletteMode::Dark, no_color, true);
            ui.select_thread("thread".into());
            // A child row alone has no ticking seconds: only the blink can move.
            let mut work = snapshot(at);
            work.rows
                .retain(|row| matches!(row.target, LiveWorkTarget::Wait { .. }));
            ui.apply(UiUpdate::Activity {
                thread_id: "thread".into(),
                generation: ui.view().generation,
                epoch: 1,
                snapshot: crate::activity_model::ActivitySnapshot::<
                    crate::ui::test_host::FilterFacts,
                > {
                    run_id: Some("owner".into()),
                    phase: shellboy_protocol::activity::ActivityPhase::Background,
                    live_work: Some(work),
                    ..Default::default()
                },
                observed_at: at,
            });
            ui.view_mut().live_work.set_area(Rect::new(0, 20, 80, 5));
            ui.take_deferred_actions();
            let mut redraws = 0;
            let mut transitions = 0;
            let mut dim = ui.animation.blink_dim(at);
            for tick in 1..=2400u64 {
                ui.dirty = false;
                let now = at + Duration::from_millis(tick * 25);
                ui.animation_tick(now);
                redraws += usize::from(ui.dirty);
                assert!(ui.take_deferred_actions().is_empty(), "no DB/output reads");
                let next = ui.animation.blink_dim(now);
                if next != dim {
                    transitions += 1;
                    assert!(ui.dirty, "every visible blink change has its frame");
                    dim = next;
                }
                assert_eq!(ui.animation.spinner(now), None, "no conversation spinner");
            }
            assert_eq!(redraws, expected, "{motion:?} no_color={no_color}");
            assert_eq!(transitions, expected);
        }
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn heading_blink_changes_only_the_mark_brightness() {
        let at = crate::test_clock::std_now();
        let ui = ui(at);
        let palette = theme::Palette::from_capabilities(
            shellboy_protocol::startup::PaletteMode::Dark,
            false,
            true,
        );
        let render = |dim: bool| {
            let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 5)).unwrap();
            let mut view = japanese_view();
            view.accept(ui.view().live_work.snapshot.clone(), at);
            view.set_area(Rect::new(0, 0, 80, 5));
            terminal
                .draw(|frame| draw(frame, Rect::new(0, 0, 80, 5), &view, palette, false, dim))
                .unwrap();
            terminal.backend().buffer().clone()
        };
        let (bright, dim) = (render(false), render(true));
        for y in 0..5 {
            for x in 0..80 {
                assert_eq!(bright[(x, y)].symbol(), dim[(x, y)].symbol());
                if bright[(x, y)] != dim[(x, y)] {
                    assert_eq!((x, y, bright[(x, y)].symbol()), (0, 1, "◉"));
                }
            }
        }
        assert_ne!(bright[(0, 1)].fg, dim[(0, 1)].fg);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn maximum_rows_share_one_quiet_clock_without_reads() {
        let at = crate::test_clock::std_now();
        let mut config = japanese_config();
        config.live_work_rows = 10;
        let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
        ui.select_thread("thread".into());
        let mut work = snapshot(at);
        let template = work.rows[0].clone();
        work.rows = (0..10)
            .map(|i| {
                let mut row = template.clone();
                row.target = LiveWorkTarget::Shell {
                    execution_id: format!("execution-{i}"),
                    turn_id: None,
                };
                row
            })
            .collect();
        work.shells = 10;

        work.waits = Some(0);
        work.overflow = 0;
        ui.apply(UiUpdate::Activity {
            thread_id: "thread".into(),
            generation: ui.view().generation,
            epoch: 1,
            snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                run_id: Some("owner".into()),
                phase: shellboy_protocol::activity::ActivityPhase::Background,
                live_work: Some(work),
                ..Default::default()
            },
            observed_at: at,
        });
        ui.view_mut().live_work.set_area(Rect::new(0, 0, 80, 12));
        assert_eq!(ui.view().live_work.rows().len(), 10);
        ui.take_deferred_actions();
        let mut redraws = 0;
        for tick in 1..=600 {
            ui.dirty = false;
            ui.animation_tick(at + Duration::from_millis(tick * 100));
            redraws += usize::from(ui.dirty);
            assert!(ui.take_deferred_actions().is_empty());
        }
        assert_eq!(redraws, 60);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn folding_preserves_identity_and_ambiguous_or_evicted_targets_do_not_redirect() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        let mut all = snapshot(at);
        all.overflow = 0;
        let mut original = all.clone();
        original.rows.remove(2);
        let shell = original.rows[0].target.clone();
        ui.view_mut().live_work.region.selected = Some(shell.clone());
        ui.view_mut().live_work.toggle();
        let mut folded = all;
        folded.rows.remove(0);
        ui.view_mut().live_work.accept(Some(folded.clone()), at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        assert!(matches!(&ui.view().live_work.selected().unwrap().target,
            LiveWorkTarget::Wait { operation_id, execution_id } if operation_id == "wait-operation" && execution_id == "execution"));
        assert_eq!(ui.view().live_work.open.as_deref(), Some("execution"));
        ui.view_mut().live_work.accept(Some(original.clone()), at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        assert_eq!(ui.view().live_work.selected().unwrap().target, shell);
        let mut second = folded.rows[1].clone();
        second.target = LiveWorkTarget::Wait {
            operation_id: "other-wait".into(),
            execution_id: "execution".into(),
        };
        folded.rows.push(second);
        ui.view_mut().live_work.accept(Some(folded), at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        assert_eq!(ui.view().live_work.region.selected, Some(shell.clone()));
        assert!(ui.view().live_work.selected().is_none());
        ui.view_mut().live_work.region.active = true;
        assert!(
            matches!(ui.live_work_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE)), Some(actions) if actions.is_empty())
        );
        assert!(ui.operations.is_none());
        ui.view_mut().live_work.accept(Some(original), at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        assert_eq!(ui.view().live_work.selected().unwrap().target, shell);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn scope_revision_and_exact_execution_guard_live_output_and_postcommit_markers() {
        let at = crate::test_clock::std_now();
        let mut view = japanese_view();
        view.accept(Some(snapshot(at)), at);
        view.set_area(Rect::new(0, 0, 80, 5));
        let Some(UiAction::ObserveLiveWork {
            revision: first, ..
        }) = view.observe::<std::convert::Infallible>("thread".into(), 1, true)
        else {
            panic!()
        };
        view.toggle();
        let Some(UiAction::ObserveLiveWork {
            revision: opened,
            open,
            ..
        }) = view.observe::<std::convert::Infallible>("thread".into(), 1, true)
        else {
            panic!()
        };
        assert_eq!(open.as_deref(), Some("execution"));
        assert!(opened > first);
        let preview = || LiveOutputPreview {
            stdout: "paid output".into(),
            stderr: "failure text".into(),
            decode_uncertain: false,
            skipped: false,
            complete: false,
        };
        assert!(!view.accept_preview(first, "execution", Ok(preview())));
        assert!(!view.accept_preview(opened, "unrelated", Ok(preview())));
        assert!(view.accept_preview(opened, "execution", Ok(preview())));
        assert_eq!(view.preview.as_ref().unwrap().stdout, "paid output");
        view.accept_markers(
            opened,
            vec![("other".into(), at + Duration::from_secs(8))],
            at + Duration::from_secs(10),
        );
        assert!(!view.markers.contains_key("other"));
        view.accept_markers(
            opened,
            vec![("execution".into(), at + Duration::from_secs(8))],
            at + Duration::from_secs(10),
        );
        assert_eq!(view.seconds[0].1, Some(2));
        let Some(UiAction::ObserveLiveWork {
            executions,
            open: None,
            ..
        }) = view.observe::<std::convert::Infallible>("thread".into(), 1, false)
        else {
            panic!()
        };
        assert!(executions.is_empty());
        assert!(view.preview.is_none());
        assert!(!view.accept_preview(opened, "execution", Ok(preview())));
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn snapshot_time_reobservation_avoids_redraw_feedback_and_small_layout_preserves_history() {
        let at = crate::test_clock::std_now();
        let mut view = japanese_view();
        assert!(view.accept(Some(snapshot(at)), at));
        let mut newer = snapshot(at + Duration::from_millis(500));
        newer.rows[0].elapsed_base = Some(Duration::from_millis(900_500));
        newer.rows[0].output_age_base = Some(Duration::from_millis(30_500));
        assert!(!view.accept(Some(newer), at + Duration::from_millis(500)));
        view.toggle();
        for available in 0..30 {
            assert!(view.height(available) <= available.saturating_sub(3));
        }
        assert_eq!(view.height(4), 1);
        view.accept(None, at);
        view.configure(false, 3);
        assert_eq!(view.height(3), 0);
        assert!(view.preview.is_none());
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn actual_draw_and_focus_keep_live_work_separate_from_history_and_composer() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        let backend = ratatui::backend::TestBackend::new(80, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| super::super::draw(frame, &mut ui))
            .unwrap();
        let area = ui.view().live_work.region.area.unwrap();
        assert!(ui.view().navigation.scroll.area.unwrap().height >= 3);
        // Wide graphemes own multiple terminal columns. The continuation
        // cell contains a blank, which is geometry rather than an extra space
        // inside the displayed Japanese label. Preserve real spaces/row breaks.
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in buffer.area.y..buffer.area.bottom() {
            let mut x = buffer.area.x;
            while x < buffer.area.right() {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            text.push('\n');
        }
        assert!(text.contains("printf synthetic-output"), "{text}");
        assert!(
            text.contains("他2件"),
            "exact overflow count must remain visible: {text}"
        );
        assert!(!text.contains("answered-turn"));
        assert!(!text.contains("child-run"));
        ui.insert("draft stays", false);
        let anchor = ui.view().navigation.anchor.clone();
        assert!(ui.live_work_click(area.x, area.y + 3));
        assert!(ui.view().live_work.region.active);
        assert_eq!(ui.view().draft.text, "draft stays");
        assert_eq!(ui.view().navigation.anchor, anchor);
        let actions = ui
            .live_work_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE))
            .unwrap();
        assert!(
            actions.is_empty(),
            "owned-child navigation is no longer an action"
        );
        assert!(ui.view().live_work.region.active);
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn wait_target_number_and_approximate_deadline_are_visible() {
        let at = crate::test_clock::std_now();
        let mut view = japanese_view();
        let mut data = snapshot(at);
        data.overflow = 0;
        data.rows[2].wait_info = Some(WaitInfo {
            target: Some(WaitTarget::Shell("execution".into())),
            timeout: Some(Duration::from_secs(300)),
        });
        data.rows[2].elapsed_base = Some(Duration::from_secs(10));
        view.accept(Some(data), at);
        let area = Rect::new(0, 0, 100, 5);
        view.set_area(area);
        let backend = ratatui::backend::TestBackend::new(100, 5);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                draw(
                    frame,
                    area,
                    &view,
                    theme::Palette::from_capabilities(
                        shellboy_protocol::startup::PaletteMode::Dark,
                        false,
                        true,
                    ),
                    false,
                    false,
                )
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..5 {
            let mut x = 0;
            while x < 100 {
                let c = buffer[(x, y)].symbol();
                text.push_str(c);
                x += unicode_width::UnicodeWidthStr::width(c).max(1) as u16;
            }
            text.push('\n');
        }
        assert!(text.contains("◉ 抱えている作業"), "{text}");
        assert!(text.contains("[1] $") && text.contains("> [1]"), "{text}");
        assert!(
            text.contains("期限目安") && text.contains("結果待ち"),
            "{text}"
        );
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn wrong_generation_reply_never_hydrates_and_labels_cannot_inject_terminal_controls() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        let mut source = snapshot(at);
        source.rows[0].label = "unsafe\u{1b}[31m\nnew line".into();
        ui.view_mut().live_work.accept(Some(source), at);
        assert!(
            !ui.view().live_work.rows()[0]
                .label
                .contains(['\u{1b}', '\n'])
        );
        ui.view_mut().live_work.set_area(Rect::new(0, 0, 80, 5));
        ui.view_mut().live_work.toggle();
        let actions = ui.take_deferred_actions();
        let [UiAction::ObserveLiveWork { revision, .. }] = actions.as_slice() else {
            panic!()
        };
        ui.apply(UiUpdate::LiveWorkPreview {
            thread_id: "thread".into(),
            generation: ui.view().generation + 1,
            revision: *revision,
            execution_id: "execution".into(),
            result: Ok(LiveOutputPreview {
                stdout: "wrong generation".into(),
                stderr: String::new(),
                decode_uncertain: false,
                skipped: false,
                complete: false,
            }),
        });
        assert!(ui.view().live_work.preview.is_none());
    }
    fn output(text: &str) -> LiveOutputPreview {
        LiveOutputPreview {
            stdout: text.into(),
            stderr: String::new(),
            decode_uncertain: false,
            skipped: false,
            complete: false,
        }
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn overlay_f2_and_thread_switch_clear_scope_and_reject_reply_before_deferred_clear() {
        for popup in [KeyCode::F(1), KeyCode::F(2)] {
            let at = crate::test_clock::std_now();
            let mut ui = ui(at);
            ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
            ui.view_mut().live_work.toggle();
            let actions = ui.take_deferred_actions();
            let [UiAction::ObserveLiveWork { revision, .. }] = actions.as_slice() else {
                panic!()
            };
            let revision = *revision;
            let generation = ui.view().generation;
            ui.event(Event::Key(KeyEvent::new(popup, KeyModifiers::NONE)));
            assert!(!ui.composer_active());
            ui.apply(UiUpdate::LiveWorkPreview {
                thread_id: "thread".into(),
                generation,
                revision,
                execution_id: "execution".into(),
                result: Ok(output("hidden late text")),
            });
            assert!(
                ui.view().live_work.preview.is_none(),
                "covered consumer must reject before clear delivery"
            );
            let clear = ui.take_deferred_actions();
            assert!(
                matches!(clear.as_slice(),[UiAction::ObserveLiveWork {executions,open:None,..}] if executions.is_empty())
            );
            assert!(ui.take_deferred_actions().is_empty());
            ui.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
            assert!(
                matches!(ui.take_deferred_actions().as_slice(),[UiAction::ObserveLiveWork {open:Some(id),..}] if id=="execution")
            );
            ui.select_thread("another".into());
            ui.apply(UiUpdate::LiveWorkPreview {
                thread_id: "thread".into(),
                generation,
                revision,
                execution_id: "execution".into(),
                result: Ok(output("old Thread text")),
            });
            assert!(ui.view().live_work.preview.is_none());
            let previous = ui
                .views
                .values()
                .find(|view| view.thread_id.as_deref() == Some("thread"))
                .unwrap();
            assert!(previous.live_work.preview.is_none());
            assert!(ui.take_deferred_actions().iter().any(|action|matches!(action,UiAction::ObserveLiveWork {thread_id,executions,open:None,..} if thread_id=="thread" && executions.is_empty())));
        }
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn shrinking_preserves_target_and_rejects_late_preview_without_waiting_for_publication() {
        let at = crate::test_clock::std_now();
        let mut ui = ui(at);
        let mut source = snapshot(at);
        source.rows.swap(0, 1);
        source.overflow = 0;
        ui.view_mut().live_work.accept(Some(source), at);
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        ui.view_mut().live_work.region.selected = Some(LiveWorkTarget::Shell {
            execution_id: "execution".into(),
            turn_id: Some("answered-turn".into()),
        });
        ui.view_mut().live_work.toggle();
        let actions = ui.take_deferred_actions();
        let [UiAction::ObserveLiveWork { revision, .. }] = actions.as_slice() else {
            panic!()
        };
        let revision = *revision;
        assert!(ui.view_mut().live_work.accept_preview(
            revision,
            "execution",
            Ok(output("kept while visible"))
        ));
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 3));
        assert_eq!(ui.view().live_work.open.as_deref(), Some("execution"));
        assert!(ui.view().live_work.preview.is_none());
        assert!(ui.view().live_work.selected().is_none());
        assert!(!ui.view_mut().live_work.accept_preview(
            revision,
            "execution",
            Ok(output("late hidden row"))
        ));
        ui.view_mut().live_work.region.active = true;
        ui.live_work_key(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
        assert!(ui.operations.is_none());
        ui.view_mut().live_work.set_area(Rect::new(0, 10, 80, 5));
        assert!(matches!(
            ui.view().live_work.selected().unwrap().target,
            LiveWorkTarget::Shell { .. }
        ));
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn newer_saved_output_replaces_only_older_commit_observations_and_labels_the_source() {
        let at = crate::test_clock::std_now();
        let mut view = japanese_view();
        view.accept(Some(snapshot(at)), at);
        view.set_area(Rect::new(0, 0, 80, 5));
        let Some(UiAction::ObserveLiveWork { revision, .. }) =
            view.observe::<std::convert::Infallible>("thread".into(), 1, true)
        else {
            panic!()
        };
        view.accept_markers(
            revision,
            vec![("execution".into(), at + Duration::from_secs(2))],
            at + Duration::from_secs(3),
        );
        assert_eq!(
            view.output_age_label(0).as_deref(),
            Some(" | 最後の出力 1秒前")
        );
        let mut saved = snapshot(at + Duration::from_secs(5));
        saved.rows[0].last_output_at = Some("new saved timestamp".into());
        saved.rows[0].output_age_base = Some(Duration::from_secs(1));
        view.accept(Some(saved.clone()), at + Duration::from_secs(5));
        assert!(!view.markers.contains_key("execution"));
        assert_eq!(
            view.output_age_label(0).as_deref(),
            Some(" | 最後の出力 1秒前")
        );
        view.accept_markers(
            revision,
            vec![("execution".into(), at + Duration::from_secs(7))],
            at + Duration::from_secs(8),
        );
        saved.rows[0].last_output_at = Some("snapshot older than marker".into());
        view.accept(Some(saved), at + Duration::from_secs(8));
        assert!(view.markers.contains_key("execution"));
        assert_eq!(
            view.output_age_label(0).as_deref(),
            Some(" | 最後の出力 1秒前")
        );
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn region_extraction_full_cell_style_baseline() {
        let at = crate::test_clock::std_now();
        let mut digest = 0xcbf29ce484222325_u64;
        let mut cases = 0;
        for language in [UiLanguage::En, UiLanguage::Ja] {
            for width in [18, 80, 120] {
                for policy in [None, Some(1), Some(2)] {
                    text_width::set_terminal_width(policy);
                    for (choice, plain) in [
                        (shellboy_protocol::startup::PaletteMode::Dark, false),
                        (shellboy_protocol::startup::PaletteMode::Light, false),
                        (shellboy_protocol::startup::PaletteMode::Dark, true),
                    ] {
                        let palette = theme::Palette::from_capabilities(choice, plain, true);
                        for state in 0..8 {
                            for dim in [false, true] {
                                let mut view = LiveWorkView::default();
                                view.set_language(language);
                                view.configure(state == 2, 3);
                                if state != 0 {
                                    let mut data = snapshot(at);
                                    data.rows[0].label = "synthetic CJK \u{754c} output".into();
                                    data.rows[0].description = Some("synthetic description".into());
                                    if state == 1 {
                                        data.overflow = 0;
                                        data.rows.truncate(1);
                                    }
                                    if state == 7 {
                                        data.rows[0].state = "stopping".into();
                                    }
                                    view.accept(Some(data), at);
                                }
                                let height = if (4..=6).contains(&state) { 8 } else { 5 };
                                let area = Rect::new(1, 1, width, height);
                                view.set_area(area);
                                if state == 3 || state == 7 {
                                    view.region.active = true;
                                }
                                if (4..=6).contains(&state) {
                                    view.open = Some("execution".into());
                                }
                                if state == 5 {
                                    view.error = Some("synthetic error".into());
                                }
                                if state == 6 {
                                    view.preview = Some(LiveOutputPreview {
                                        stdout: "synthetic output".into(),
                                        stderr: "synthetic stderr".into(),
                                        decode_uncertain: false,
                                        skipped: false,
                                        complete: true,
                                    });
                                }
                                let mut terminal = Terminal::new(
                                    ratatui::backend::TestBackend::new(width + 2, height + 2),
                                )
                                .unwrap();
                                terminal
                                    .draw(|frame| draw(frame, area, &view, palette, true, dim))
                                    .unwrap();
                                let mut baseline = terminal.backend().buffer().clone();
                                if state == 3 || state == 7 {
                                    // Prove only the approved caret/style delta, then compare
                                    // every cell against the original, immutable golden.
                                    use ratatui::style::Modifier;
                                    let y = area.y + 2;
                                    let marker_x = area.x + 5; // branch + [1]
                                    assert_eq!(baseline[(marker_x, y)].symbol(), " ");
                                    for x in area.x..area.right() {
                                        // Ratatui resets the non-emitted continuation cell
                                        // of a wide glyph; its leading cell owns the style.
                                        let continuation = x > area.x
                                            && unicode_width::UnicodeWidthStr::width(
                                                baseline[(x - 1, y)].symbol(),
                                            ) > 1;
                                        let cell = &mut baseline[(x, y)];
                                        if !continuation {
                                            assert!(
                                                cell.modifier
                                                    .contains(Modifier::REVERSED | Modifier::BOLD),
                                                "{language:?} {width} {policy:?} {state} x={x} {cell:?}"
                                            );
                                        }
                                        cell.modifier.remove(Modifier::REVERSED | Modifier::BOLD);
                                        if x < area.x + 8 {
                                            cell.modifier |= palette.live_work().add_modifier;
                                        }
                                        // Fresh TestBackend draws omit default blanks. Focus
                                        // emitted them as Some(" "), equal to EMPTY but with
                                        // different Debug bytes; restore only empty cells.
                                        if *cell == ratatui::buffer::Cell::EMPTY {
                                            *cell = ratatui::buffer::Cell::EMPTY;
                                        }
                                    }
                                    baseline[(marker_x, y)]
                                        .set_symbol(glyphs::select(glyphs::SELECTED, ">"));
                                }
                                for cell in &baseline.content {
                                    for byte in format!("{cell:?}\n").bytes() {
                                        digest =
                                            (digest ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                                    }
                                }
                                cases += 1;
                            }
                        }
                    }
                    text_width::clear_terminal_width();
                }
            }
        }
        assert_eq!(cases, 864);
        // Re-captured after removing the child-Run glyph and heading count (#276).
        assert_eq!(digest, 0x59bbb08be0a8ce81);
    }

    fn screen(ui: &mut UiState<TestHost>) -> (String, u16) {
        screen_at(ui, 80, 24)
    }
    fn screen_at(ui: &mut UiState<TestHost>, width: u16, height: u16) -> (String, u16) {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| super::super::draw(frame, ui))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in buffer.area.y..buffer.area.bottom() {
            let mut x = buffer.area.x;
            while x < buffer.area.right() {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            text.push('\n');
        }
        (
            text,
            ui.view().live_work.region.area.map_or(0, |a| a.height),
        )
    }
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn set_work(
        ui: &mut UiState<TestHost>,
        work: Option<LiveWorkSnapshot>,
        epoch: u64,
        at: Instant,
    ) {
        ui.apply(UiUpdate::Activity {
            thread_id: "thread".into(),
            generation: ui.view().generation,
            epoch,
            snapshot: crate::activity_model::ActivitySnapshot::<crate::ui::test_host::FilterFacts> {
                run_id: Some("owner".into()),
                phase: shellboy_protocol::activity::ActivityPhase::Background,
                live_work: work,
                ..Default::default()
            },
            observed_at: at,
        });
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn work_heading_shows_clocks_and_footer_falls_back_when_hidden() {
        for language in [UiLanguage::Ja, UiLanguage::En] {
            let at = crate::test_clock::std_now();
            let config = Facts {
                language,
                ..Default::default()
            };
            let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
            ui.select_thread("thread".into());
            set_work(&mut ui, Some(snapshot(at)), 1, at);
            let (title, oldest, output) = match language {
                UiLanguage::Ja => ("抱えている作業", "最古", "最後の出力"),
                UiLanguage::En => ("Owned work", "Oldest work", "Last output"),
            };
            for (height, collapsed) in [(24, false), (7, false), (24, true), (7, true), (24, false)]
            {
                ui.live_work_collapsed = collapsed;
                let (text, panel_height) = screen_at(&mut ui, 160, height);
                let status = text.lines().nth(usize::from(height - 2)).unwrap();
                if panel_height == 0 {
                    let expected = ui.view().live_work.footer().unwrap();
                    assert!(
                        status.contains(&expected),
                        "{language:?}: {status} / {expected}"
                    );
                } else {
                    let heading = text.lines().find(|line| line.contains(title)).unwrap();
                    assert!(heading.contains(oldest), "{language:?}: {heading}");
                    assert!(heading.contains(output), "{language:?}: {heading}");
                    assert!(!status.contains(title), "{language:?}: {status}");
                    if collapsed {
                        assert!(!text.contains("printf synthetic-output"), "{text}");
                    }
                }
            }
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn answered_run_kept_live_by_one_shell_paints_the_shell_state_and_elapsed_time() {
        // #255: after the Turn ended, the only visible reason the Run has not
        // completed is its owned shell. Nothing here asserts a wall-clock bound.
        for language in [UiLanguage::En, UiLanguage::Ja] {
            let at = crate::test_clock::std_now();
            let config = Facts {
                language,
                ..Default::default()
            };
            let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
            ui.select_thread("thread".into());
            let mut work = snapshot(at);
            work.shells = 1;

            work.waits = Some(0);
            work.overflow = 0;
            work.rows.truncate(1);
            work.rows[0].label = "until false; do sleep 1; done".into();
            set_work(&mut ui, Some(work), 1, at);
            let (text, panel_height) = screen_at(&mut ui, 120, 24);
            assert!(panel_height > 0, "{text}");
            let row = text
                .lines()
                .find(|line| line.contains("until false; do sleep 1; done"))
                .unwrap_or_else(|| panic!("{text}"));
            let (state, elapsed, count) = match language {
                UiLanguage::En => ("Running", "900s", "Shells: 1"),
                UiLanguage::Ja => ("実行中", "15分0秒", "shell 1"),
            };
            assert!(row.contains(state), "{language:?}: {row}");
            assert!(row.contains(elapsed), "{language:?}: {row}");
            assert!(text.contains(count), "{language:?}: {text}");
        }
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn empty_work_uses_one_row_without_blinking_and_work_keeps_its_configured_height() {
        let at = crate::test_clock::std_now();
        let mut ui = UiState::<TestHost>::new(&japanese_config(), PathBuf::from("/"));
        ui.select_thread("thread".into());
        let (text, empty) = screen(&mut ui);
        assert!(text.contains("◉ 抱えている作業 | なし"), "{text}");
        assert_eq!(empty, 1);
        assert!(ui.view().live_work.blink_origin().is_none());
        let mut two = snapshot(at);
        two.rows.truncate(2);
        set_work(&mut ui, Some(two), 1, at);
        let (text, busy) = screen(&mut ui);
        assert!(text.contains("printf synthetic-output"), "{text}");
        assert_eq!(busy, 5);
        set_work(&mut ui, None, 2, at);
        let (_, after) = screen(&mut ui);
        assert_eq!(after, empty);
        let mut empty_snapshot = snapshot(at);
        empty_snapshot.rows.clear();
        empty_snapshot.overflow = 0;
        set_work(&mut ui, Some(empty_snapshot), 3, at);
        screen(&mut ui);
        assert!(ui.view().live_work.blink_origin().is_none());
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn key_and_heading_click_toggle_between_heading_only_and_fixed_rows() {
        for rows in [1, 5] {
            let at = crate::test_clock::std_now();
            let mut config = japanese_config();
            config.live_work_rows = rows;
            let mut ui = UiState::<TestHost>::new(&config, PathBuf::from("/"));
            ui.select_thread("thread".into());
            set_work(&mut ui, Some(snapshot(at)), 1, at);
            let (_, open) = screen(&mut ui);
            assert_eq!(open, 2 + rows as u16);
            let alt_w = KeyEvent::new(KeyCode::Char('w'), KeyModifiers::ALT);
            ui.key(alt_w);
            let (text, closed) = screen(&mut ui);
            assert_eq!(closed, 2);
            assert!(!text.contains("printf synthetic-output"), "{text}");
            ui.key(alt_w);
            assert_eq!(screen(&mut ui).1, open);
            let area = ui.view().live_work.region.area.unwrap();
            assert!(ui.live_work_click(area.x + 2, area.y + 1));
            assert_eq!(screen(&mut ui).1, 2);
            let area = ui.view().live_work.region.area.unwrap();
            assert!(ui.live_work_click(area.x + 2, area.y + 1));
            assert_eq!(screen(&mut ui).1, open);
        }
    }

    #[test]
    fn kind_glyphs_are_one_column_even_under_cjk_variable_width() {
        use crate::ui::text_width::UnicodeWidthStr;
        for glyph in ["$", "◉", "↳", "⋯", "›"] {
            assert_eq!(glyph.width(), 1, "{glyph}");
            assert_eq!(glyph.width_cjk(), 1, "{glyph} ambiguous under CJK");
        }
    }
    fn body_lines(ui: &mut UiState<TestHost>) -> Vec<String> {
        let (text, _) = screen(ui);
        text.lines()
            .filter(|l| {
                let row = l.trim_start();
                row.starts_with("├─[") || row.starts_with("└─[") || row.starts_with("└─ 他")
            })
            .map(str::to_owned)
            .collect()
    }
    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn measured_tree_fits_both_languages_and_terminal_widths() {
        use crate::ui::text_width::{self, UnicodeWidthStr};
        for observed in [Some(1), Some(2), None] {
            text_width::set_terminal_width(observed);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                for width in [80, 120] {
                    let now = crate::test_clock::std_now();
                    let mut view = LiveWorkView::default();
                    view.set_language(language);
                    let mut data = snapshot(now);
                    data.overflow = 0;
                    data.rows[2].wait_info = Some(WaitInfo {
                        target: Some(WaitTarget::Shell("execution".into())),
                        timeout: None,
                    });
                    view.accept(Some(data), now);
                    view.set_area(Rect::new(0, 0, width, 5));
                    view.region.active = true;
                    let mut terminal =
                        Terminal::new(ratatui::backend::TestBackend::new(width, 5)).unwrap();
                    terminal
                        .draw(|frame| {
                            draw(
                                frame,
                                Rect::new(0, 0, width, 5),
                                &view,
                                theme::Palette::from_capabilities(
                                    shellboy_protocol::startup::PaletteMode::Dark,
                                    true,
                                    false,
                                ),
                                false,
                                false,
                            )
                        })
                        .unwrap();
                    let buffer = terminal.backend().buffer();
                    let mut rows = Vec::new();
                    for y in 0..5 {
                        let mut text = String::new();
                        let mut x = 0;
                        while x < width {
                            let cell = buffer[(x, y)].symbol();
                            text.push_str(cell);
                            x += cell.width().max(1) as u16;
                        }
                        assert!(
                            text.width() <= usize::from(width),
                            "{observed:?} {language:?} {width}: {text}"
                        );
                        rows.push(text);
                    }
                    assert!(rows[1].starts_with("◉ "), "{rows:?}");
                    let (first, last, sep) = if observed == Some(1) {
                        ("├─", "└─", " · ")
                    } else {
                        ("+-", "\\-", " | ")
                    };
                    assert!(rows[1].contains(sep), "{rows:?}");
                    assert!(rows[2].starts_with(&format!("{first}[1]")), "{rows:?}");
                    assert!(rows[3].starts_with(&format!("{first}[2]")), "{rows:?}");
                    assert!(rows[4].starts_with(&format!("{last}[3]")), "{rows:?}");
                    let (running, waiting) = match language {
                        UiLanguage::Ja => ("実行中", "結果待ち"),
                        UiLanguage::En => ("Running", "Waiting for result"),
                    };
                    assert!(
                        rows[2].contains(running) && rows[4].contains(waiting),
                        "{rows:?}"
                    );
                    assert!(rows[2].contains("[1] $"), "{rows:?}");
                    assert!(buffer[(0, 2)].modifier.contains(
                        ratatui::style::Modifier::REVERSED | ratatui::style::Modifier::BOLD
                    ));
                    assert!(rows[3].contains("⋯") && rows[4].contains("⋯"), "{rows:?}");
                    let arrow = if observed == Some(1) {
                        "→ [1]"
                    } else {
                        "> [1]"
                    };
                    assert!(rows[4].contains(arrow), "{rows:?}");
                }
            }
        }
        text_width::clear_terminal_width();
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn tree_connectors_cover_single_multiple_and_overflow_rows_and_all_kinds() {
        crate::ui::text_width::set_terminal_width(Some(1));
        let at = crate::test_clock::std_now();
        let mut ui = UiState::<TestHost>::new(&japanese_config(), PathBuf::from("/"));
        ui.select_thread("thread".into());
        let mut one = snapshot(at);
        one.rows.truncate(1);
        one.overflow = 0;
        set_work(&mut ui, Some(one), 1, at);
        let lines = body_lines(&mut ui);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("└─[1]") && lines[0].contains("$ printf"),
            "{lines:?}"
        );
        assert!(!lines[0].contains("shell "), "{lines:?}");
        let mut three = snapshot(at);
        three.overflow = 0;
        set_work(&mut ui, Some(three), 2, at);
        let lines = body_lines(&mut ui);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].starts_with("├─[1]") && lines[0].contains("$ "));
        assert!(lines[1].starts_with("├─[2]") && lines[1].contains("⋯ child task"));
        assert!(lines[2].starts_with("└─[3]") && lines[2].contains("⋯ saved wait"));
        // Padding rows carry no connector: same count with fewer items.
        let mut two = snapshot(at);
        two.rows.truncate(2);
        two.overflow = 0;
        set_work(&mut ui, Some(two), 3, at);
        let lines = body_lines(&mut ui);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].starts_with("└─[2]"));
        // Overflow is its own last line.
        let mut many = snapshot(at);
        many.overflow = 4;
        set_work(&mut ui, Some(many), 4, at);
        let lines = body_lines(&mut ui);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].starts_with("├─[1]") && lines[1].starts_with("├─[2]"));
        assert!(lines[2].starts_with("└─ 他5件"), "{lines:?}");
        crate::ui::text_width::clear_terminal_width();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod language_tests {
    use super::*;
    use crate::ui::test_host::{Facts, TestHost};
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
    )]
    fn populate(ui: &mut UiState<TestHost>) {
        let view = &mut ui.active_view_mut().live_work;
        let targets = [
            LiveWorkTarget::Shell {
                execution_id: "shell-id".into(),
                turn_id: None,
            },
            LiveWorkTarget::Wait {
                operation_id: "child-run".into(),
                execution_id: "child-thread".into(),
            },
            LiveWorkTarget::Wait {
                operation_id: "wait-id".into(),
                execution_id: "shell-id".into(),
            },
        ];
        let rows = targets
            .into_iter()
            .enumerate()
            .map(|(index, target)| LiveWorkRow {
                target,
                label: format!("Synthetic work {index}"),
                description: None,
                state: if index == 2 { "waiting" } else { "running" }.into(),
                started_at: None,
                elapsed_base: None,
                last_output_at: None,
                wait_info: None,
                output_age_base: None,
            })
            .collect();
        assert!(view.accept(
            Some(LiveWorkSnapshot {
                run_id: "owner".into(),
                observed_at: crate::test_clock::std_now(),
                shells: 1,

                waits: Some(1),
                overflow: 0,
                counts_capped: false,
                rows
            }),
            crate::test_clock::std_now()
        ));
    }
    #[test]
    fn owned_work_is_registered_in_both_languages_and_widths() {
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Owned work", "Shells: 1", "Running", "Waiting"],
                UiLanguage::Ja => &["抱えている作業", "shell 1", "実行中", "待機中"],
            }
        }
        super::super::i18n::verify_screen(populate, expected);
    }
    #[test]
    fn folded_and_empty_work_are_registered() {
        fn folded(ui: &mut UiState<TestHost>) {
            populate(ui);
            ui.toggle_live_work_section();
        }
        fn folded_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Owned work", "Folded", "Shells: 1"],
                UiLanguage::Ja => &["抱えている作業", "折りたたみ", "shell 1"],
            }
        }
        fn empty(_: &mut UiState<TestHost>) {}
        fn empty_expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Owned work", "None"],
                UiLanguage::Ja => &["抱えている作業", "なし"],
            }
        }
        super::super::i18n::verify_screen(folded, folded_expected);
        super::super::i18n::verify_screen(empty, empty_expected);
    }
    #[test]
    fn observed_wait_phase_projection_preserves_source_states() {
        use shellboy_protocol::activity::ActivityPhase::*;
        let expected = [
            (Idle, "Idle"),
            (Sending, "Sending"),
            (Reflecting, "Loading saved input"),
            (Preparing, "Preparing"),
            (AwaitingModel, "Awaiting model"),
            (Retrying, "Retrying"),
            (Receiving, "Receiving"),
            (Tools, "Running tools"),
            (Running, "Running"),
            (Waiting, "Waiting"),
            (Background, "Background work"),
            (Continuing, "Continuing"),
            (Stopping, "Stopping"),
            (Recovery, "Recovery needed"),
            (Failed, "Failed"),
            (Stopped, "Stopped"),
            (Completed, "Completed"),
        ];
        let mut ui = UiState::<TestHost>::new(&Facts::default(), PathBuf::new());
        populate(&mut ui);
        let mut row = ui.view().live_work.snapshot.as_ref().unwrap().rows[1].clone();
        assert_eq!(ui.view().live_work.language, UiLanguage::En);
        for (phase, english) in expected {
            row.state = crate::animation::phase_column_label(phase, UiLanguage::Ja).into();
            let source = row.state.clone();
            for observed in [Some(1), Some(2), None] {
                crate::ui::text_width::set_terminal_width(observed);
                assert_eq!(WorkMessage::state(&row).render(UiLanguage::En), english);
                assert_eq!(WorkMessage::state(&row).render(UiLanguage::Ja), source);
                assert_eq!(row.state.as_bytes(), source.as_bytes());
            }
            row.state = crate::animation::phase_column_label(phase, UiLanguage::En).into();
            assert_eq!(WorkMessage::state(&row).render(UiLanguage::En), english);
            assert_eq!(
                WorkMessage::state(&row).render(UiLanguage::Ja),
                crate::animation::phase_column_label(phase, UiLanguage::Ja)
            );
        }
        crate::ui::text_width::clear_terminal_width();
    }
    #[test]
    fn state_projection_preserves_unknown_and_non_child_source_bytes() {
        let mut ui = UiState::<TestHost>::new(&Facts::default(), PathBuf::new());
        populate(&mut ui);
        for mut row in ui.view().live_work.snapshot.as_ref().unwrap().rows.clone() {
            for source in ["external | 値（raw） -> …", "stopping-now"] {
                row.state = source.into();
                for observed in [Some(1), Some(2), None] {
                    crate::ui::text_width::set_terminal_width(observed);
                    for language in [UiLanguage::En, UiLanguage::Ja] {
                        assert_eq!(WorkMessage::state(&row).render(language), source);
                        assert_eq!(row.state.as_bytes(), source.as_bytes());
                    }
                }
            }
            row.state = crate::animation::phase_column_label(
                shellboy_protocol::activity::ActivityPhase::Recovery,
                UiLanguage::Ja,
            )
            .into();
            assert_eq!(
                WorkMessage::state(&row).render(UiLanguage::En),
                "Recovery needed"
            );
            assert_eq!(WorkMessage::state(&row).render(UiLanguage::Ja), row.state);
        }
        crate::ui::text_width::clear_terminal_width();
    }
    #[test]
    fn canonical_wait_states_render_at_both_widths_for_one_two_and_many() {
        #[allow(
            clippy::disallowed_types,
            reason = "Supplies synthetic work snapshot and redraw times; offsets are advanced by the fixture"
        )]
        fn children<const COUNT: usize>(ui: &mut UiState<TestHost>) {
            populate(ui);
            let view = &mut ui.active_view_mut().live_work;
            let mut data = view.snapshot.as_ref().unwrap().clone();
            let child = data.rows[1].clone();
            data.rows = (0..COUNT)
                .map(|index| {
                    let mut row = child.clone();
                    row.target = LiveWorkTarget::Wait {
                        operation_id: format!("child-run-{index}"),
                        execution_id: format!("child-thread-{index}"),
                    };
                    row.state = crate::animation::phase_column_label(
                        shellboy_protocol::activity::ActivityPhase::Recovery,
                        UiLanguage::Ja,
                    )
                    .into();
                    row
                })
                .collect();

            data.shells = 0;
            data.waits = Some(0);
            view.accept(Some(data), crate::test_clock::std_now());
        }
        fn expected(language: UiLanguage) -> &'static [&'static str] {
            match language {
                UiLanguage::En => &["Owned work", "Recovery needed"],
                UiLanguage::Ja => &["抱えている作業", "復旧待ち"],
            }
        }
        super::super::i18n::verify_screen(children::<1>, expected);
        super::super::i18n::verify_screen(children::<2>, expected);
        super::super::i18n::verify_screen(children::<10>, expected);
    }
    #[test]
    fn clipped_live_work_uses_measured_ellipsis_without_exceeding_width() {
        use crate::ui::text_width::UnicodeWidthStr;
        for (observed, ellipsis) in [(Some(1), "…"), (Some(2), "."), (None, ".")] {
            crate::ui::text_width::set_terminal_width(observed);
            assert_eq!(fit("abcdef", 4), format!("abc{ellipsis}"));
            assert_eq!(fit("abcdef", 0), "");
            assert_eq!(fit("ok", 4), "ok");
            for width in 0..10 {
                let value = fit("日e\u{301}本語abcdefgh", width);
                assert!(value.width() <= width, "{observed:?} {width}: {value}");
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn preview_decoration_does_not_rewrite_unknown_state() {
        for observed in [Some(1), Some(2), None] {
            crate::ui::text_width::set_terminal_width(observed);
            for language in [UiLanguage::En, UiLanguage::Ja] {
                let preview = WorkMessage::PreviewNotice.render(language);
                let expected_prefix = if observed == Some(1) {
                    "  │   │ … "
                } else {
                    "  |   | . "
                };
                assert!(preview.starts_with(expected_prefix), "{preview}");
                assert!(preview.contains(glyphs::separator()), "{preview}");
                assert!(
                    WorkMessage::PreviewLoading
                        .render(language)
                        .ends_with(glyphs::ellipsis())
                );
                assert_eq!(
                    WorkMessage::State("external | value").render(language),
                    "external | value"
                );
            }
        }
        crate::ui::text_width::clear_terminal_width();
    }

    #[test]
    fn count_grammar_and_unknown_values_are_explicit() {
        for (count, english) in [(0, "0 more items"), (1, "1 more item"), (2, "2 more items")] {
            assert_eq!(WorkMessage::More(count).render(UiLanguage::En), english);
            assert_eq!(
                WorkMessage::More(count).render(UiLanguage::Ja),
                format!("他{count}件")
            );
        }
        assert_eq!(
            WorkMessage::Deadline(None).render(UiLanguage::En),
            "Deadline unknown"
        );
        assert!(
            WorkMessage::Counts {
                shells: 0,

                waits: None
            }
            .render(UiLanguage::En)
            .ends_with("Waits: unknown")
        );
    }
}
