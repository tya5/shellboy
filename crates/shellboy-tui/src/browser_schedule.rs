//! One bounded visible-browser observer on existing frontend read admission.
use crate::{lineage_observer, watch::BrowserMode};
use shellboy_protocol::{states::ErrorCode, thread_reply::ThreadSummary};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

mod output;
const LIMIT: usize = 128;
const PERIOD: Duration = Duration::from_millis(500);
#[derive(Clone, Default)]
pub struct Tickets {
    pub browser: Option<Ticket>,
    pub descendants: Option<lineage_observer::Ticket>,
}
impl Tickets {
    fn is_empty(&self) -> bool {
        self.browser.is_none() && self.descendants.is_none()
    }
    pub async fn closed(&self) {
        async fn closed(stop: Option<&tokio_util::sync::CancellationToken>) {
            if let Some(stop) = stop {
                stop.cancelled().await;
            }
        }
        tokio::join!(
            closed(self.browser.as_ref().map(|ticket| &ticket.stop)),
            closed(self.descendants.as_ref().map(|ticket| &ticket.stop)),
        );
    }
}
#[derive(Default)]
pub struct Cadence(Option<Instant>);
impl Cadence {
    pub fn deadline(
        &self,
        browser: &Browser,
        descendants: &lineage_observer::Observer,
    ) -> Option<Instant> {
        self.deadline_at(browser, descendants, Instant::now())
    }
    fn deadline_at(
        &self,
        browser: &Browser,
        descendants: &lineage_observer::Observer,
        at: Instant,
    ) -> Option<Instant> {
        browser
            .deadline(at)
            .into_iter()
            .chain(descendants.deadline(at))
            .min()
            .map(|due| self.0.map_or(due, |next| due.max(next)))
    }
    pub fn take(
        &mut self,
        browser: &mut Browser,
        descendants: &mut lineage_observer::Observer,
        at: Instant,
    ) -> Option<Tickets> {
        if self
            .deadline_at(browser, descendants, at)
            .is_none_or(|due| due > at)
        {
            return None;
        }
        let tickets = Tickets {
            browser: browser.take(at),
            descendants: descendants.take(at),
        };
        if tickets.is_empty() {
            return None;
        }
        self.0 = Some(at + PERIOD);
        Some(tickets)
    }
}
struct Scope {
    generation: u64,
    filter: String,
    selected: Option<String>,
    visible: bool,
    mode: BrowserMode,
    descendant_root: Option<String>,
    stop: CancellationToken,
    detail_ids: BTreeSet<String>,
    detail_parents: BTreeSet<String>,
    detail_stop: CancellationToken,
    known: BTreeMap<String, u64>,
    cached_scope: Option<(bool, Vec<String>)>,
    scope_sequence: u64,
}
#[derive(Clone)]
pub struct Ticket {
    pub generation: u64,
    pub ids: Vec<String>,
    pub selected: Option<String>,
    pub stop: CancellationToken,
    pub mode: BrowserMode,
    pub descendant_root: Option<String>,
    pub detail_ids: Vec<String>,
    pub detail_stop: CancellationToken,
    serial: u64,
}
#[derive(Default)]
pub struct Browser {
    output: output::Output,
    scope: Option<Scope>,
    last_generation: Option<u64>,
    last_visible: bool,
    dirty: BTreeSet<String>,
    detail_dirty: BTreeSet<String>,
    inflight: Option<(u64, Vec<String>, Vec<String>)>,
    serial: u64,
    next: Option<tokio::time::Instant>,
    resync: Option<(u64, String, Option<String>)>,
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.close();
    }
}
impl Browser {
    /// Committed output for a shown Watch shell re-reads that Thread's detail.
    pub fn output(&mut self, output: &[shellboy_protocol::event_reply::EventOutput]) {
        if self
            .scope
            .as_ref()
            .is_some_and(|s| s.visible && s.mode == BrowserMode::Watch)
            && self.resync.is_none()
        {
            self.detail_dirty.extend(self.output.changed(output));
        }
    }
    pub fn accept_details(
        &mut self,
        ticket: &Ticket,
        details: &[crate::watch::PreparedWatchDetail],
    ) {
        if !self.details_current(ticket) || ticket.mode != BrowserMode::Watch {
            return;
        }
        let Some(scope) = self.scope.as_ref() else {
            return;
        };
        for id in ticket
            .detail_ids
            .iter()
            .filter(|id| scope.detail_ids.contains(*id))
        {
            self.output.accept(id.clone(), None);
        }
        for detail in details.iter().take(LIMIT) {
            let facts = detail.facts();
            if !scope.detail_ids.contains(&facts.thread_id)
                || !ticket.detail_ids.contains(&facts.thread_id)
            {
                continue;
            }
            let shell = facts.work.as_ref().and_then(|work| {
                work.rows.iter().find_map(|row| match &row.target {
                    crate::live_work_model::LiveWorkTarget::Shell { execution_id, .. } => {
                        Some(execution_id.clone())
                    }
                    _ => None,
                })
            });
            self.output.accept(facts.thread_id.clone(), shell);
        }
    }
    pub fn generation(&self) -> Option<u64> {
        self.scope.as_ref().map(|scope| scope.generation)
    }
    fn close(&mut self) {
        self.output.clear();
        if let Some(s) = self.scope.take() {
            s.stop.cancel();
            s.detail_stop.cancel();
        }
        self.dirty.clear();
        self.detail_dirty.clear();
        self.inflight = None;
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn observe(
        &mut self,
        generation: u64,
        filter: String,
        selected: Option<String>,
        visible: bool,
    ) -> Result<(), (ErrorCode, &'static str)> {
        self.observe_view(
            generation,
            filter,
            selected,
            visible,
            BrowserMode::List,
            None,
            Vec::new(),
            Vec::new(),
        )
    }
    // One existing UI observation packet is validated atomically, including
    // its mode, root and visible detail dependencies.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_view(
        &mut self,
        generation: u64,
        filter: String,
        selected: Option<String>,
        visible: bool,
        mode: BrowserMode,
        descendant_root: Option<String>,
        detail_ids: Vec<String>,
        detail_parent_ids: Vec<String>,
    ) -> Result<(), (ErrorCode, &'static str)> {
        if self.last_generation.is_some_and(|last| generation < last) {
            return Ok(());
        }
        let valid = |id: &str| !id.is_empty() && id.len() <= 256;
        if filter.chars().count() > 256
            || selected.as_ref().is_some_and(|id| !valid(id))
            || descendant_root.as_ref().is_some_and(|id| !valid(id))
            || detail_ids.len() > LIMIT
            || detail_parent_ids.len() > LIMIT
            || detail_ids
                .iter()
                .chain(&detail_parent_ids)
                .any(|id| !valid(id))
        {
            return Err((ErrorCode::InputLimit, "Invalid browser observation scope"));
        }
        self.last_generation = Some(generation);
        self.last_visible = visible;
        if !visible {
            self.output.clear();
            if let Some(s) = &mut self.scope {
                s.visible = false;
                s.stop.cancel();
                s.detail_stop.cancel();
            }
            if let Some((_, ids, details)) = self.inflight.take() {
                for id in ids {
                    self.changed(&id);
                }
                self.detail_dirty.extend(details);
            }
            return Ok(());
        }
        let replace = self.scope.as_ref().is_none_or(|s| {
            s.generation != generation
                || s.filter != filter
                || s.mode != mode
                || s.descendant_root != descendant_root
        });
        if replace {
            self.close();
            self.resync = None;
            self.scope = Some(Scope {
                generation,
                filter,
                selected: None,
                visible: true,
                mode,
                descendant_root,
                stop: CancellationToken::new(),
                detail_ids: BTreeSet::new(),
                detail_parents: BTreeSet::new(),
                detail_stop: CancellationToken::new(),
                known: BTreeMap::new(),
                cached_scope: None,
                scope_sequence: 0,
            });
        }
        let s = self.scope.as_mut().expect("visible browser owns scope");
        if !s.visible {
            s.stop = CancellationToken::new();
            s.detail_stop = CancellationToken::new();
            s.visible = true;
            self.detail_dirty.extend(s.detail_ids.iter().cloned());
        }
        let detail_ids = detail_ids.into_iter().collect::<BTreeSet<_>>();
        if mode == BrowserMode::Watch {
            self.output.retain(&detail_ids);
        } else {
            self.output.clear();
        }
        let parents = detail_parent_ids.into_iter().collect::<BTreeSet<_>>();
        if s.detail_ids != detail_ids || s.detail_parents != parents {
            s.detail_stop.cancel();
            s.detail_stop = CancellationToken::new();
            self.detail_dirty = detail_ids.clone();
            s.detail_ids = detail_ids;
            s.detail_parents = parents;
        }
        if s.selected != selected {
            s.selected = selected.clone();
            if let Some(id) = selected.filter(|id| !id.starts_with("draft:")) {
                self.changed(&id);
            }
        }
        Ok(())
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn begin_page(
        &mut self,
        generation: u64,
        filter: String,
    ) -> Result<Option<CancellationToken>, (ErrorCode, &'static str)> {
        self.begin_page_view(generation, filter, BrowserMode::List, None)
    }
    pub fn begin_page_view(
        &mut self,
        generation: u64,
        filter: String,
        mode: BrowserMode,
        root: Option<String>,
    ) -> Result<Option<CancellationToken>, (ErrorCode, &'static str)> {
        if self
            .last_generation
            .is_some_and(|last| generation < last || (generation == last && !self.last_visible))
            || self.scope.as_ref().is_some_and(|s| {
                s.generation == generation
                    && (s.filter != filter || s.mode != mode || s.descendant_root != root)
            })
        {
            return Ok(None);
        }
        let (selected, details, parents) = self
            .scope
            .as_ref()
            .filter(|s| s.generation == generation)
            .map(|s| {
                (
                    s.selected.clone(),
                    s.detail_ids.iter().cloned().collect(),
                    s.detail_parents.iter().cloned().collect(),
                )
            })
            .unwrap_or_default();
        self.observe_view(
            generation, filter, selected, true, mode, root, details, parents,
        )?;
        Ok(self.scope.as_ref().map(|s| s.stop.child_token()))
    }
    fn adopt_scope(
        &mut self,
        generation: u64,
        read_sequence: u64,
        (root, available, threads): (&str, bool, &[String]),
    ) {
        if let Some(s) = &mut self.scope
            && s.generation == generation
            && read_sequence >= s.scope_sequence
            && s.descendant_root.as_deref() == Some(root)
        {
            s.cached_scope = Some((
                available,
                threads
                    .iter()
                    .filter(|id| *id != root)
                    .take(256)
                    .cloned()
                    .collect(),
            ));
            s.scope_sequence = read_sequence;
        }
    }
    pub fn adopt_page(
        &mut self,
        generation: u64,
        read_sequence: u64,
        rows: &[ThreadSummary],
        scope: Option<(&str, bool, &[String])>,
    ) {
        self.adopt_patch(generation, read_sequence, rows, scope);
    }
    pub fn adopt_patch(
        &mut self,
        generation: u64,
        read_sequence: u64,
        rows: &[ThreadSummary],
        scope: Option<(&str, bool, &[String])>,
    ) {
        if let Some(scope) = scope {
            self.adopt_scope(generation, read_sequence, scope);
        }
        let Some(s) = self.scope.as_mut().filter(|s| s.generation == generation) else {
            return;
        };
        if s.mode != BrowserMode::Watch {
            return;
        }
        for row in rows {
            if s.known
                .get(&row.thread_id)
                .is_some_and(|seq| *seq > read_sequence)
            {
                continue;
            }
            s.known.insert(row.thread_id.clone(), read_sequence);
        }
        while s.known.len() > 2000 {
            let oldest = s
                .known
                .iter()
                .min_by(|(left, ls), (right, rs)| ls.cmp(rs).then_with(|| left.cmp(right)))
                .map(|(id, _)| id.clone())
                .unwrap();
            s.known.remove(&oldest);
        }
    }
    pub fn changed(&mut self, id: &str) {
        if self.scope.is_none() || self.resync.is_some() || id.starts_with("draft:") {
            return;
        }
        if let Some(s) = &self.scope {
            if s.detail_ids.contains(id) {
                self.detail_dirty.insert(id.into());
            }
            if s.detail_parents.contains(id) {
                self.detail_dirty.extend(s.detail_ids.iter().cloned());
            }
        }
        if self.dirty.contains(id) {
            return;
        }
        if id.is_empty() || id.len() > 256 || self.dirty.len() == LIMIT {
            self.request_resync_localized(
                "会話一覧の変更対象を保持できませんでした。最新のページから再取得します",
                "The change to the conversation list could not be retained. The latest page will be reloaded.",
            );
            return;
        }
        self.dirty.insert(id.into());
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn request_resync(&mut self, reason: &str) {
        self.request_resync_with_english(reason, None);
    }
    pub fn request_resync_localized(&mut self, japanese: &str, english: &str) {
        self.request_resync_with_english(japanese, Some(english));
    }
    fn request_resync_with_english(&mut self, reason: &str, reason_en: Option<&str>) {
        self.output.clear();
        if self.resync.is_some() {
            return;
        }
        if let Some(s) = &self.scope {
            self.resync = Some((s.generation, reason.into(), reason_en.map(str::to_owned)));
            s.stop.cancel();
            s.detail_stop.cancel();
            self.dirty.clear();
            self.detail_dirty.clear();
            self.inflight = None;
        }
    }
    pub fn take_resync(&mut self) -> Option<(u64, String, Option<String>)> {
        if !self.scope.as_ref().is_some_and(|s| s.visible) {
            return None;
        }
        let result = self.resync.take()?;
        self.close();
        self.last_visible = false;
        Some(result)
    }
    fn deadline(&self, at: Instant) -> Option<Instant> {
        (self.scope.as_ref().is_some_and(|s| s.visible)
            && self.resync.is_none()
            && (!self.dirty.is_empty() || !self.detail_dirty.is_empty())
            && self.inflight.is_none())
        .then(|| self.next.unwrap_or(at))
    }
    pub fn take(&mut self, now: tokio::time::Instant) -> Option<Ticket> {
        if self.deadline(now).is_none_or(|due| due > now) {
            return None;
        }
        let s = self.scope.as_ref()?;
        let ids = std::mem::take(&mut self.dirty)
            .into_iter()
            .collect::<Vec<_>>();
        let details = std::mem::take(&mut self.detail_dirty)
            .intersection(&s.detail_ids)
            .cloned()
            .collect::<Vec<_>>();
        let selected = s.selected.as_ref().filter(|id| ids.contains(id)).cloned();
        self.serial = self.serial.wrapping_add(1);
        self.inflight = Some((self.serial, ids.clone(), details.clone()));
        self.next = Some(now + PERIOD);
        Some(Ticket {
            generation: s.generation,
            ids,
            selected,
            stop: s.stop.child_token(),
            mode: s.mode,
            descendant_root: s.descendant_root.clone(),
            detail_ids: details,
            detail_stop: s.detail_stop.child_token(),
            serial: self.serial,
        })
    }
    pub fn complete(&mut self, ticket: &Ticket) -> bool {
        if self.inflight.as_ref().map(|(serial, _, _)| *serial) != Some(ticket.serial)
            || self
                .scope
                .as_ref()
                .is_none_or(|s| s.generation != ticket.generation)
            || ticket.stop.is_cancelled()
        {
            return false;
        }
        self.inflight = None;
        true
    }
    pub fn details_current(&self, ticket: &Ticket) -> bool {
        !ticket.stop.is_cancelled()
            && !ticket.detail_stop.is_cancelled()
            && self
                .scope
                .as_ref()
                .is_some_and(|s| s.visible && s.generation == ticket.generation)
    }
    pub fn failed(&mut self, ticket: &Ticket) {
        if ticket.stop.is_cancelled()
            || self
                .scope
                .as_ref()
                .is_none_or(|s| s.generation != ticket.generation)
            || self
                .inflight
                .as_ref()
                .is_some_and(|(serial, _, _)| *serial != ticket.serial)
        {
            return;
        }
        self.inflight = None;
        for id in &ticket.ids {
            self.changed(id);
        }
        if self.details_current(ticket) {
            self.detail_dirty.extend(ticket.detail_ids.iter().cloned());
        }
    }
}

#[cfg(test)]
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Browser tests supply an origin and drive request boundaries by explicit schedule offsets"
)]
fn browser_test_origin() -> Instant {
    Instant::now()
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_cadence_gates_consumption_without_resetting_independent_due_times() {
        let mut cadence = Cadence::default();
        let mut browser = Browser::default();
        let mut descendants = lineage_observer::Observer::default();
        let at = browser_test_origin();
        browser
            .observe(1, String::new(), Some("browser".into()), true)
            .unwrap();
        let first = cadence.take(&mut browser, &mut descendants, at).unwrap();
        assert!(first.descendants.is_none());
        assert!(browser.complete(&first.browser.unwrap()));
        descendants.observe(1, vec!["lineage".into()]).unwrap();
        assert_eq!(
            cadence.deadline_at(&browser, &descendants, at),
            Some(at + PERIOD)
        );
        assert!(
            cadence
                .take(
                    &mut browser,
                    &mut descendants,
                    at + PERIOD - Duration::from_millis(1)
                )
                .is_none()
        );
        let second = cadence
            .take(&mut browser, &mut descendants, at + PERIOD)
            .unwrap();
        assert!(second.browser.is_none());
        assert_eq!(second.descendants.unwrap().roots, ["lineage"]);
        browser.changed("browser");
        assert!(
            cadence
                .take(&mut browser, &mut descendants, at + PERIOD)
                .is_none()
        );
        assert_eq!(
            cadence
                .take(&mut browser, &mut descendants, at + 2 * PERIOD)
                .unwrap()
                .browser
                .unwrap()
                .ids,
            ["browser"]
        );
    }

    #[test]
    fn browser_keeps_dirty_selected_id_after_its_own_ticket_completes() {
        let mut browser = Browser::default();
        browser
            .observe(1, "".into(), Some("selected".into()), true)
            .unwrap();
        let now = browser_test_origin();
        let previous = browser.take(now).unwrap();
        browser.changed("selected");
        assert!(
            browser.deadline(now).is_none(),
            "the inflight read owns the ticket"
        );
        assert!(browser.complete(&previous));
        assert!(browser.deadline(now).is_some());
        let next = browser.take(now + PERIOD).unwrap();
        assert_eq!(next.selected.as_deref(), Some("selected"));
        assert_eq!(next.ids, ["selected"]);
    }

    #[test]
    fn coalesces_exact_ids_and_keeps_one_flight_with_a_global_start_deadline() {
        let mut browser = Browser::default();
        let now = browser_test_origin();
        browser.changed("hidden");
        assert!(browser.deadline(now).is_none());
        browser.observe(1, "".into(), None, true).unwrap();
        for _ in 0..100 {
            browser.changed("changed");
        }
        let ticket = browser.take(now).unwrap();
        assert_eq!(ticket.ids, vec!["changed"]);
        browser.changed("next");
        assert!(browser.take(now + PERIOD).is_none());
        assert!(browser.complete(&ticket));
        assert!(
            browser
                .take(now + PERIOD - Duration::from_millis(1))
                .is_none()
        );
        let next = browser.take(now + PERIOD).unwrap();
        assert_eq!(next.ids, vec!["next"]);
        browser.observe(1, "".into(), None, false).unwrap();
        assert!(next.stop.is_cancelled() && !browser.complete(&next));
        browser
            .observe(2, "different".into(), Some("selected".into()), true)
            .unwrap();
        assert!(
            browser.take(now + PERIOD).is_none(),
            "switch cannot bypass budget"
        );
        assert_eq!(
            browser.take(now + 2 * PERIOD).unwrap().ids,
            vec!["selected"]
        );
    }
    #[test]
    fn covered_scope_keeps_bounded_changes_without_reads_and_rearms_on_resume() {
        let mut browser = Browser::default();
        browser
            .observe(3, "".into(), Some("selected".into()), true)
            .unwrap();
        let now = browser_test_origin();
        let running = browser.take(now).unwrap();
        browser
            .observe(3, "".into(), Some("selected".into()), false)
            .unwrap();
        browser.changed("unloaded-addition");
        assert!(running.stop.is_cancelled() && !browser.complete(&running));
        assert!(browser.deadline(now).is_none() && browser.take(now + PERIOD).is_none());
        browser
            .observe(3, "".into(), Some("selected".into()), true)
            .unwrap();
        let resumed = browser.take(now + PERIOD).unwrap();
        assert_eq!(resumed.ids, vec!["selected", "unloaded-addition"]);
        assert!(!resumed.stop.is_cancelled());
    }
    #[test]
    fn delayed_page_cannot_reactivate_a_hidden_or_retired_scope() {
        let mut browser = Browser::default();
        let active = browser.begin_page(3, "a".into()).unwrap().unwrap();
        browser.observe(3, "a".into(), None, false).unwrap();
        assert!(active.is_cancelled());
        assert!(browser.begin_page(3, "a".into()).unwrap().is_none());
        browser.observe(3, "a".into(), None, true).unwrap();
        assert!(
            browser
                .begin_page(3, "wrong filter".into())
                .unwrap()
                .is_none()
        );
        let active = browser.begin_page(3, "a".into()).unwrap().unwrap();
        assert!(!active.is_cancelled());
        browser.request_resync("lost IDs");
        assert!(active.is_cancelled());
        browser.take_resync().unwrap();
        assert!(browser.begin_page(3, "a".into()).unwrap().is_none());
        assert!(browser.begin_page(4, "a".into()).unwrap().is_some());
    }
    #[test]
    fn unseen_additions_are_observed_and_overflow_requests_one_resync() {
        let mut browser = Browser::default();
        let _page = browser.begin_page(7, "filter".into()).unwrap();
        for id in 0..128 {
            browser.changed(&format!("unloaded-{id}"));
        }
        assert_eq!(browser.dirty.len(), 128);
        browser.changed("overflow");
        assert!(browser.deadline(browser_test_origin()).is_none() && browser.dirty.is_empty());
        assert_eq!(browser.take_resync().unwrap().0, 7);
        assert!(browser.take_resync().is_none());
        browser.observe(6, "old".into(), None, true).unwrap();
        assert!(browser.scope.is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod watch_tests {
    use super::*;
    use shellboy_protocol::activity::ActivityPhase;
    fn observe(browser: &mut Browser, ids: &[&str], parents: &[&str]) {
        browser
            .observe_view(
                1,
                "".into(),
                None,
                true,
                BrowserMode::Watch,
                None,
                ids.iter().map(|id| (*id).into()).collect(),
                parents.iter().map(|id| (*id).into()).collect(),
            )
            .unwrap();
    }
    #[test]
    fn viewport_retires_only_details_and_failure_requeues_current_bounded_work() {
        let mut browser = Browser::default();
        observe(&mut browser, &["first"], &["parent"]);
        browser.changed("metadata");
        let now = browser_test_origin();
        let old = browser.take(now).unwrap();
        assert_eq!(old.detail_ids, ["first"]);
        observe(&mut browser, &["second"], &["other-parent"]);
        assert!(!old.stop.is_cancelled());
        assert!(old.detail_stop.is_cancelled());
        assert!(browser.complete(&old));
        assert!(!browser.details_current(&old));
        let fresh = browser.take(now + PERIOD).unwrap();
        assert_eq!(fresh.detail_ids, ["second"]);
        browser.failed(&fresh);
        let retry = browser.take(now + 2 * PERIOD).unwrap();
        assert_eq!(retry.detail_ids, ["second"]);
        assert!(browser.complete(&retry));
        assert!(browser.details_current(&retry));
        browser.changed("unrelated");
        let unrelated = browser.take(now + 3 * PERIOD).unwrap();
        assert!(unrelated.detail_ids.is_empty());
        browser.complete(&unrelated);
        browser.changed("other-parent");
        assert_eq!(
            browser.take(now + 4 * PERIOD).unwrap().detail_ids,
            ["second"]
        );
    }
    #[test]
    fn global_watch_admits_dirty_ids_independent_of_the_visible_rows() {
        let mut browser = Browser::default();
        observe(&mut browser, &["child"], &["parent"]);
        let now = browser_test_origin();
        let initial = browser.take(now).unwrap();
        assert!(browser.complete(&initial));
        let changed = [
            "answered", "child", "failed", "idle", "noanswer", "parent", "stopped",
        ];
        for id in changed {
            browser.changed(id);
        }
        let ticket = browser.take(now + PERIOD).unwrap();
        assert_eq!(ticket.ids, changed);
        assert_eq!(ticket.detail_ids, ["child"]);
        assert!(browser.complete(&ticket));
        browser.changed("stopped");
        assert_eq!(browser.take(now + 2 * PERIOD).unwrap().ids, ["stopped"]);
    }

    #[test]
    fn ticket_copies_only_dirty_ids_and_scope_uses_actual_threads() {
        let mut browser = Browser::default();
        observe(&mut browser, &[], &[]);
        let scope = browser.scope.as_mut().unwrap();
        for i in 0..2000 {
            scope.known.insert(format!("t{i}"), 1);
        }
        browser.changed("t42");
        let now = browser_test_origin();
        let ticket = browser.take(now).unwrap();
        assert_eq!(ticket.ids, ["t42"]);
        browser.complete(&ticket);
        browser
            .observe_view(
                2,
                "".into(),
                None,
                true,
                BrowserMode::Watch,
                Some("root".into()),
                Vec::new(),
                Vec::new(),
            )
            .unwrap();
        browser.adopt_scope(2, 8, ("root", true, &["child".into()]));
        browser.adopt_scope(2, 7, ("root", true, &["stale".into()]));
        browser.changed("child");
        let ticket = browser.take(now + PERIOD).unwrap();
        assert_eq!(ticket.ids, ["child"]);
        assert_eq!(
            browser.scope.as_ref().unwrap().cached_scope,
            Some((true, vec!["child".into()]))
        );
    }
    #[allow(
        clippy::disallowed_types,
        reason = "Passes the supplied observation timestamp as shell-detail fixture data"
    )]
    fn shell_detail(
        thread: &str,
        execution: &str,
        at: std::time::Instant,
    ) -> crate::watch::PreparedWatchDetail {
        use crate::live_work_model::{LiveWorkRow, LiveWorkSnapshot, LiveWorkTarget};
        use crate::watch::WatchDetail;
        WatchDetail {
            thread_id: thread.into(),
            latest_run_id: Some(format!("run-{thread}")),
            answer_id: None,
            turn_id: None,
            turn_generation: None,
            phase: ActivityPhase::Background,
            parent_title: None,
            state_age: None,
            model_request_age: None,
            recovery_reason: None,
            answer_preview: None,
            pending_messages: Some((0, true)),
            refused_readers: Vec::new(),
            shell_selection_limited: false,
            revisit: None,
            work: Some(LiveWorkSnapshot {
                run_id: format!("run-{thread}"),
                shells: 1,

                waits: Some(0),
                overflow: 0,
                counts_capped: false,
                observed_at: at,
                rows: vec![LiveWorkRow {
                    description: None,
                    target: LiveWorkTarget::Shell {
                        execution_id: execution.into(),
                        turn_id: None,
                    },
                    label: "shell".into(),
                    state: "running".into(),
                    started_at: None,
                    elapsed_base: None,
                    last_output_at: None,
                    wait_info: None,
                    output_age_base: None,
                }],
            }),
        }
        .prepare()
    }
    #[test]
    fn output_dirties_only_the_current_detail_owner_and_never_metadata_or_hidden_consumers() {
        let entry = |execution: &str| shellboy_protocol::event_reply::EventOutput {
            thread_id: "owner".into(),
            execution_id: execution.into(),
            output_at: "2026-11-27T00:00:00Z".into(),
            seq: 1,
        };
        let mut browser = Browser::default();
        observe(&mut browser, &["a", "b"], &[]);
        let now = browser_test_origin();
        let at = now.into_std();
        let ticket = browser.take(now).unwrap();
        browser.complete(&ticket);
        browser.accept_details(
            &ticket,
            &[shell_detail("a", "sa", at), shell_detail("b", "sb", at)],
        );
        browser.detail_dirty.clear();
        browser.output(&[entry("sa")]);
        assert!(browser.dirty.is_empty());
        assert_eq!(browser.detail_dirty, BTreeSet::from(["a".into()]));
        let refresh = browser.take(now + PERIOD).unwrap();
        assert!(refresh.ids.is_empty());
        assert_eq!(refresh.detail_ids, ["a"]);
        browser.complete(&refresh);
        observe(&mut browser, &["b"], &[]);
        browser.detail_dirty.clear();
        browser.output(&[entry("sa")]);
        assert!(browser.detail_dirty.is_empty(), "retired shell output");
        browser
            .observe_view(
                1,
                "".into(),
                None,
                false,
                BrowserMode::Watch,
                None,
                vec!["b".into()],
                vec![],
            )
            .unwrap();
        browser.output(&[entry("sb")]);
        assert!(
            browser.detail_dirty.is_empty(),
            "a hidden browser reads nothing"
        );
    }
}
