//! In-memory per-Thread change clock behind `events.wait` (#243).
//!
//! Owner: `Control` (dropped with it). No task, queue, table or DB access.
//! Bound: at most `MAX_CHANGE_THREADS` entries (latest sequence per Thread);
//! older entries are evicted and raise `floor`, so a reader positioned below it
//! is told to resynchronise instead of silently missing changes.
//!
//! The same lock and sequence also carry unsaved model text and attempt-scoped
//! reasoning activity for clients that opt in (#243 E3, #275), and each shell
//! execution's latest committed-output position (#311): IDs and sequence only,
//! never output bytes, coalesced per execution under the same Thread bound. Both are freed when
//! the attempt ends (`LiveTextGuard`), never saved and never a source of truth.
//! Writers never wait
//! for a reader: the lock is held only for memory updates and copies, never across
//! `.await` or I/O, and a reader that stops reading holds nothing here.
use super::wait::wakes::{Key, Wakes};
use crate::protocol::{MAX_EVENT_CHANGES, MAX_FRAME_BYTES, MAX_OPAQUE_TOKEN_BYTES};
use shellboy_protocol::event_reply::EventAttemptEnd;
use shellboy_protocol::event_reply::EventAttemptOutcome;
use shellboy_protocol::event_reply::EventLiveText;
use shellboy_protocol::event_reply::EventOutput;
use shellboy_protocol::event_reply::EventReasoningActivity;
use shellboy_protocol::event_reply::EventRecoveryTransition;
use shellboy_protocol::event_reply::EventShellPlacementChange;
use shellboy_protocol::event_reply::ThreadExecutionChange;
use shellboy_protocol::event_reply::{
    EventTextDelta, NamedFenceCoverage, NamedFencePosition, NamedRequestChanges,
    NamedRequestFenceResult,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

pub(crate) const MAX_CHANGE_THREADS: usize = 4096;
pub(super) const MAX_SUMMARY_BYTES: usize = 4 * 1024;
use super::wait::wakes::{KeyedSummaries, SummaryScope};
use shellboy_protocol::thread_reply::ActiveThreadSummary;

pub(super) struct NamedFenceJoin {
    pub page: u64,
    pub unit: Option<u64>,
}

pub(super) struct SubscribedPage {
    pub poll: Option<Poll>,
    pub summaries: SummaryOffers,
    pub named: Option<Arc<NamedRequestChanges>>,
    pub named_unit: Option<u64>,
    pub named_fence: Option<NamedRequestFenceResult>,
    pub execution: Option<Arc<ThreadExecutionChange>>,
    /// Absent unless asked for, and on a cut page.
    pub open_calls: Option<OpenCallsPage>,
    pub open_calls_changed: bool,
}

mod open_calls;
pub(super) use open_calls::{OpenCallsGuard, OpenCallsPage};

pub(crate) struct ReplySettlement<'a> {
    clock: &'a ChangeClock,
    thread: String,
    attempt: String,
    turn: String,
    pub(super) node: String,
    pub(super) parts: Vec<PublishedPart>,
}

#[derive(Clone)]
pub(super) struct PublishedPart {
    pub item: crate::model::PublicItem,
    pub text: String,
}

// Charge text against the same canonical payload used by the writer. The
// wider of the two concrete envelopes covers either terminal disposition.
pub(super) fn reply_source_room(attempt: &str) -> usize {
    let kept = serde_json::json!({"output":[super::driver::published_commentary("")],"unadopted_attempt_id":attempt});
    let adopted = super::driver::adopted_reply_payload("", i64::MIN);
    crate::history::items::NODE_SOURCE_BYTES - kept.to_string().len().max(adopted.to_string().len())
}

pub(super) fn admitted_prefix(text: &str, room: usize) -> (usize, usize) {
    let mut bytes = 0;
    for (offset, ch) in text.char_indices() {
        let encoded = match ch {
            '\\' | '"' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\u{0}'..='\u{1f}' => 6,
            _ => ch.len_utf8(),
        };
        if bytes + encoded > room {
            return (offset, bytes);
        }
        bytes += encoded;
    }
    (text.len(), bytes)
}

impl Drop for ReplySettlement<'_> {
    fn drop(&mut self) {
        // A published settlement consumed this permit. If the writer exited
        // without publishing, release the seal on this exact permit only.
        if let Some(permit) = self
            .clock
            .lock()
            .replies
            .get_mut(&self.thread)
            .filter(|permit| permit.attempt == self.attempt && permit.id == self.node)
        {
            permit.sealed = false;
        }
    }
}

pub(crate) struct KeptCommentary<'a> {
    settlement: ReplySettlement<'a>,
    append: Option<crate::history::SelectedAppend>,
}

struct TerminalEffects<'a> {
    db: &'a rusqlite::Connection,
    kept: &'a [KeptCommentary<'a>],
    revisions: &'a [(&'a str, HistoryMutation)],
    delegated: Option<(
        &'a str,
        Option<shellboy_protocol::agent::AgentFailureReason>,
    )>,
    output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
    deleted: &'a [String],
}

pub(super) struct SavedReplyEnd<'a> {
    pub attempt: &'a str,
    pub outcome: EventAttemptOutcome,
    pub output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
}

pub(super) type ThreadChange = (String, u64);
pub(super) type SummaryOffers = HashMap<u64, Arc<ActiveThreadSummary>>;
// A hard count bound. Eviction advances the live cursor floor so clients resync
// from saved history instead of guessing which attempt was discarded.
const MAX_ATTEMPT_ENDS: usize = 256;
/// Streaming attempts holding text at once; further attempts are refused until one ends.
pub(crate) const MAX_LIVE_TEXT_ATTEMPTS: usize = 16;
/// Retained text per attempt, each delta also charged its record size. Same size as
/// the TUI's per-attempt preview window (tui-presentation.md).
pub(crate) const MAX_ATTEMPT_TEXT_BYTES: usize = 64 * 1024;
/// JSON writes a control character as `\u00XX`, the worst expansion of retained bytes.
const JSON_WORST_EXPANSION: usize = 6;
// All retained text always fits one reply, so text needs no paging of its own. The
// margin covers the envelope, IDs and the 64 change entries.
const BASE_EVENT_BYTES: usize = MAX_LIVE_TEXT_ATTEMPTS
    * (MAX_ATTEMPT_TEXT_BYTES + MAX_OPAQUE_TOKEN_BYTES)
    * JSON_WORST_EXPANSION
    + MAX_EVENT_CHANGES * MAX_SUMMARY_BYTES
    + 1024 * 1024;
const MAX_EVENT_HISTORY_BYTES: usize =
    MAX_FRAME_BYTES - BASE_EVENT_BYTES - super::named_requests::MAX_NAMED_BYTES - 16 * 1024 - 2048;

struct OrderedFact<T> {
    first: u64,
    latest: u64,
    latest_superseded: u64,
    mutation: T,
}

impl<T> OrderedFact<T> {
    fn record(facts: &mut HashMap<String, Self>, thread: &str, seq: u64, mutation: T)
    where
        T: Copy,
    {
        facts
            .entry(thread.into())
            .and_modify(|fact| {
                fact.latest_superseded = fact.latest;
                fact.latest = seq;
                fact.mutation = mutation;
            })
            .or_insert(Self {
                first: seq,
                latest: seq,
                latest_superseded: 0,
                mutation,
            });
    }
    fn split(&self, after: u64, cutoff: u64) -> bool {
        // If the cutoff intersects the superseded span, coverage cannot be proved
        // without retaining the discarded positions.
        (after < self.latest && self.latest <= cutoff)
            || (after < self.latest_superseded && self.first <= cutoff)
    }
}

#[derive(Clone, Copy)]
pub(super) enum HistoryMutation {
    Unchanged,
    Revision(u64),
    CoverageLost,
}

impl HistoryMutation {
    pub(super) fn between(before: i64, after: i64) -> Self {
        if before == after {
            Self::Unchanged
        } else {
            u64::try_from(after).map_or(Self::CoverageLost, Self::Revision)
        }
    }

    pub(super) fn since(db: &rusqlite::Connection, thread: &str, before: i64) -> Self {
        crate::history::selection_revision(db, thread, crate::history::ThreadScope::Any)
            .map_or(Self::CoverageLost, |after| Self::between(before, after))
    }

    pub(super) fn rewritten(db: &rusqlite::Connection, thread: &str) -> Self {
        crate::history::selection_revision(db, thread, crate::history::ThreadScope::Any)
            .ok()
            .and_then(|revision| u64::try_from(revision).ok())
            .map_or(Self::CoverageLost, Self::Revision)
    }
}

pub(crate) struct SelectedPathMutation<'a> {
    pub thread: &'a str,
    history: HistoryMutation,
    placement: Option<(String, u64, shellboy_protocol::history_reply::ReplyPosition)>,
}

impl<'a> SelectedPathMutation<'a> {
    pub(super) fn saved(thread: &'a str, history: HistoryMutation) -> Self {
        Self {
            thread,
            history,
            placement: None,
        }
    }
}

struct OrderedHistoryFact {
    first: u64,
    latest: u64,
    latest_superseded: u64,
    mutation: HistoryMutation,
}

impl OrderedHistoryFact {
    fn split(&self, after: u64, cutoff: u64) -> bool {
        // If the cutoff intersects the superseded span, coverage cannot be proved
        // without retaining the discarded positions.
        (after < self.latest && self.latest <= cutoff)
            || (after < self.latest_superseded && self.first <= cutoff)
    }
}

type HistoryNotices = HashMap<u64, HistoryMutation>;

struct Delta {
    seq: u64,
    offset: u64,
    reasoning: bool,
    public_offset: u64,
    text: DeltaText,
}

enum DeltaText {
    Published {
        part: usize,
        start: usize,
        end: usize,
    },
    Owned(Box<str>),
}

impl DeltaText {
    fn len(&self) -> usize {
        match self {
            Self::Published { start, end, .. } => end - start,
            Self::Owned(text) => text.len(),
        }
    }

    fn get<'a>(&'a self, permit: Option<&'a ReplyPermit>) -> &'a str {
        match self {
            Self::Published { part, start, end } => {
                &permit
                    .expect("published delta has its reply permit")
                    .published_parts[*part]
                    .text[*start..*end]
            }
            Self::Owned(text) => text,
        }
    }
}

const DELTA_RECORD_BYTES: usize = std::mem::size_of::<Delta>();

struct AttemptText {
    attempt: String,
    last_receive: Option<std::time::Instant>,
    input_through_node_id: Option<String>,
    input_operation_id: Option<String>,
    /// Ascending by sequence; never empty after the first write.
    deltas: VecDeque<Delta>,
    charged: usize,
    public_end: u64,
    /// Highest sequence whose text is gone. A reader below it has missed text.
    floor: u64,
}

impl AttemptText {
    fn empty(attempt: &str) -> Self {
        Self {
            attempt: attempt.into(),
            last_receive: None,
            input_through_node_id: None,
            input_operation_id: None,
            deltas: VecDeque::new(),
            charged: 0,
            public_end: 0,
            floor: 0,
        }
    }
}

#[derive(Default)]
struct Inner {
    seq: u64,
    read_sequence: u64,
    /// Highest sequence ever evicted. A cursor below it may have missed a change.
    floor: u64,
    /// Latest owner-wide marks; every client compares them to its own cursor.
    config_changed_seq: Option<u64>,
    index_changed_seq: Option<u64>,
    retention_changed_seq: Option<u64>,
    managed_outputs_retention_seq: Option<u64>,
    by_thread: HashMap<String, u64>,
    ordinary_facts: HashMap<String, u64>,
    execution_marks: HashMap<String, (u64, u64)>,
    execution_order: BTreeMap<u64, String>,
    execution_floor: u64,
    by_seq: BTreeMap<u64, String>,
    named_by_recipient: HashMap<String, (u64, u64)>,
    named_by_seq: BTreeMap<(u64, String), ()>,
    named_evicted_through: u64,
    // When the latest Thread notice preserves membership, remember the last relevant mark.
    active_before_notice: HashMap<String, u64>,
    history_facts: HashMap<String, OrderedHistoryFact>,
    pending_hold_facts: HashMap<String, OrderedFact<()>>,
    outputs_facts: HashMap<String, OrderedFact<()>>,
    /// Latest committed-output sequence per execution, with its Thread.
    output_by_execution: HashMap<String, u64>,
    /// Seq -> (Thread, execution, saved output time).
    output_by_seq: BTreeMap<u64, (String, String, String)>,
    recovery: VecDeque<EventRecoveryTransition>,
    shell_placement: VecDeque<EventShellPlacementChange>,
    /// Keyed by Thread: a Thread streams one attempt at a time, and a later attempt replaces it.
    text: HashMap<String, AttemptText>,
    reasoning_activity: HashMap<String, AttemptActivity>,
    attempt_ends: VecDeque<EventAttemptEnd>,
    attempt_end_floor: u64,
    replies: HashMap<String, ReplyPermit>,
    open_calls: open_calls::OpenCalls,
}

impl Inner {
    fn history_floor(&self, thread: &str) -> u64 {
        self.floor
            .max(self.retention_changed_seq.unwrap_or_default())
            .max(self.by_thread.get(thread).copied().unwrap_or_default())
    }
}

fn attempt_end_keys(thread: &str) -> [Key; 4] {
    [
        Key::AttemptEnd(Some(thread.into())),
        Key::AttemptEnd(None),
        Key::Reasoning(Some(thread.into())),
        Key::Reasoning(None),
    ]
}

struct ReplyPermit {
    run: String,
    turn: String,
    attempt: String,
    id: String,
    admitted_seq: u64,
    placement_seq: u64,
    placement: Option<(shellboy_protocol::history_reply::ReplyPosition, u64)>,
    published_parts: Vec<PublishedPart>,
    published_charge: usize,
    text_closed: bool,
    sealed: bool,
}

struct AttemptActivity {
    token: Option<String>,
    attempt: String,
    started: std::time::Instant,
    received_bytes: Option<u64>,
    sequence: u64,
}

pub(crate) struct ChangeClock {
    wakes: Wakes,
    inner: Mutex<Inner>,
    #[cfg(test)]
    receive_observers: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    cap: usize,
}

pub(crate) enum ActiveNotice {
    Unchanged,
    MembershipAt(u64),
}

pub(crate) struct PageNotice {
    pub(super) active: Option<ActiveNotice>,
    pub(super) pending_hold: Option<u64>,
    pub(super) outputs: Option<u64>,
    pub(super) thread_facts_seq: Option<u64>,
}

pub(super) enum Poll {
    /// Cursor older than the retained window.
    Resync {
        head: u64,
        text: Vec<EventLiveText>,
        reasoning_activity: Vec<EventReasoningActivity>,
    },
    Ready {
        changes: Vec<ThreadChange>,
        notices: HashMap<u64, PageNotice>,
        history_notices: Box<HistoryNotices>,
        more: bool,
        /// Position to continue from: last returned change when `more`, else the head.
        cursor: u64,
        /// Live attempts and their text up to `cursor`; empty unless asked for.
        text: Vec<EventLiveText>,
        reply_declared: bool,
        reasoning_activity: Vec<EventReasoningActivity>,
        reasoning_changed: bool,
        recovery_transitions: Vec<EventRecoveryTransition>,
        shell_placement_changes: Vec<EventShellPlacementChange>,
        config_changed: bool,
        index_changed: bool,
        retention_changed: bool,
        /// Empty unless asked for.
        output: Vec<EventOutput>,
        attempt_ends: Vec<EventAttemptEnd>,
    },
}

/// Owner-wide latest-change marks. Each has no Thread and ignores the Thread filter.
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Config,
    /// Saved index state or the profile pause changed (`index.status`).
    Index,
    /// GC made a saved source, raw output or managed file unavailable.
    Retention,
}

/// Closes intake when its producer returns or is cancelled.
pub(crate) struct LiveTextGuard<'a> {
    clock: &'a ChangeClock,
    thread: &'a str,
    attempt: &'a str,
    token: String,
    alive: std::sync::Arc<Mutex<bool>>,
}
impl LiveTextGuard<'_> {
    pub(crate) fn reservation(&self) -> (String, std::sync::Arc<Mutex<bool>>) {
        (self.token.clone(), self.alive.clone())
    }
    pub(crate) fn received(&self, at: std::time::Instant) {
        let mut inner = self.clock.lock();
        if !inner
            .reasoning_activity
            .get(self.thread)
            .is_some_and(|active| {
                active.token.as_deref() == Some(self.token.as_str())
                    && active.attempt == self.attempt
            })
        {
            return;
        }
        if let Some(entry) = inner
            .text
            .get_mut(self.thread)
            .filter(|entry| entry.attempt == self.attempt)
        {
            // Keep the age origin with the text even after intake closes.
            entry.last_receive = Some(entry.last_receive.map_or(at, |last| last.max(at)));
            #[cfg(test)]
            if let Some(observed) = self
                .clock
                .receive_observers
                .lock()
                .unwrap()
                .remove(self.thread)
            {
                let _ = observed.send(());
            }
        }
    }
    pub(crate) fn record(&self, offset: u64, text: &str, reasoning: bool) -> bool {
        self.record_item(
            offset,
            text,
            (!reasoning).then_some(crate::model::PublicItem::Delegated),
        )
    }

    pub(crate) fn record_item(
        &self,
        offset: u64,
        text: &str,
        item: Option<crate::model::PublicItem>,
    ) -> bool {
        self.clock.record_text_inner(
            self.thread,
            self.attempt,
            Some(&self.token),
            offset,
            text,
            item,
        )
    }
}
impl Drop for LiveTextGuard<'_> {
    fn drop(&mut self) {
        let mut alive = self.alive.lock().unwrap_or_else(|p| p.into_inner());
        *alive = false;
        self.clock
            .revoke_live(self.thread, self.attempt, Some(&self.token));
    }
}

impl ChangeClock {
    pub(super) fn new(wakes: Wakes) -> Self {
        Self::with_registry(MAX_CHANGE_THREADS, wakes)
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn with_capacity(cap: usize) -> Self {
        Self::with_registry(cap, Wakes::default())
    }
    fn with_registry(cap: usize, wakes: Wakes) -> Self {
        Self {
            wakes,
            inner: Mutex::new(Inner::default()),
            #[cfg(test)]
            receive_observers: Mutex::default(),
            cap: cap.max(1),
        }
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
    pub(crate) fn record_config_changed(&self) {
        self.record_mark(Mark::Config);
    }
    pub(crate) fn record_mark(&self, mark: Mark) {
        let mut inner = self.lock();
        inner.seq += 1;
        let seq = Some(inner.seq);
        match mark {
            Mark::Config => inner.config_changed_seq = seq,
            Mark::Index => inner.index_changed_seq = seq,
            Mark::Retention => inner.retention_changed_seq = seq,
        }
        drop(inner);
        self.wakes.publish([Key::Marks]);
    }
    pub(crate) fn retained_outputs(
        &self,
        tx: &rusqlite::Transaction<'_>,
        paths: &std::collections::HashSet<String>,
    ) -> rusqlite::Result<super::outputs::Batch> {
        let (readers, threads) = self.wakes.retention_audience();
        let mut batch = super::outputs::Batch::for_retention(tx, threads, paths)?;
        batch.1 = Some(readers);
        Ok(batch)
    }

    pub(crate) fn publish_outputs(&self, db: &rusqlite::Connection, batch: &super::outputs::Batch) {
        self.record_effects_inner(
            std::iter::empty(),
            |id| super::db::committed_summary(db, id),
            None,
            None,
            None,
            |_| None,
            None,
            None,
            None,
            None,
            Some((db, batch)),
        );
    }

    /// A committed output batch. Eviction raises the shared floor, like Thread entries.
    pub(crate) fn record_output(&self, thread_id: &str, execution_id: &str, output_at: &str) {
        let mut inner = self.lock();
        inner.seq += 1;
        let seq = inner.seq;
        if let Some(old) = inner
            .output_by_execution
            .insert(execution_id.to_owned(), seq)
        {
            inner.output_by_seq.remove(&old);
        }
        inner.output_by_seq.insert(
            seq,
            (
                thread_id.to_owned(),
                execution_id.to_owned(),
                output_at.to_owned(),
            ),
        );
        let old_floor = inner.floor;
        while inner.output_by_execution.len() > self.cap {
            let Some((evicted, (_, execution, _))) = inner.output_by_seq.pop_first() else {
                break;
            };
            inner.output_by_execution.remove(&execution);
            inner.floor = inner.floor.max(evicted);
        }
        let floor = if inner.floor != old_floor {
            inner.floor
        } else {
            0
        };
        drop(inner);
        self.wakes.publish_clock(
            [Key::Output(Some(thread_id.into())), Key::Output(None)],
            floor,
            0,
        );
    }
    pub(crate) fn record(&self, thread_id: &str) {
        self.record_change(thread_id, false);
    }
    pub(super) fn record_change(&self, thread_id: &str, recovery: bool) {
        self.record_thread_change(thread_id, recovery, None, false, true, None);
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn record_shell_placement(&self, thread_id: &str, execution_id: &str) {
        self.record_thread_change(thread_id, false, Some(execution_id), true, true, None);
    }
    pub(super) fn record_active_preserving_notice(&self, thread: &str) {
        self.record_thread_change(thread, false, None, true, true, None);
    }
    /// Project only demanded rows while the DB writer still owns the committed cut.
    /// The clock keeps only ordered keys; the wake registry offers bodies once.
    pub(crate) fn record_committed<'a>(
        &self,
        threads: impl IntoIterator<Item = &'a str>,
        project: impl FnMut(&str) -> Option<ActiveThreadSummary>,
    ) {
        self.record_with_history(threads, project, None, None, None, |_| None, None);
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_committed_named<'a>(
        &self,
        threads: impl IntoIterator<Item = &'a str>,
        project: impl FnMut(&str) -> Option<ActiveThreadSummary>,
        db: &rusqlite::Connection,
        batch: &super::named_requests::Batch,
    ) {
        self.record_effects(
            threads,
            project,
            None,
            None,
            None,
            |_| None,
            Some((db, batch)),
            None,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_with_history<'a>(
        &self,
        threads: impl IntoIterator<Item = &'a str>,
        project: impl FnMut(&str) -> Option<ActiveThreadSummary>,
        recovery_thread: Option<&str>,
        history: Option<SelectedPathMutation<'_>>,
        saved_reply: Option<SavedReplyEnd<'_>>,
        project_history: impl Fn(bool) -> Option<shellboy_protocol::history_reply::SelectedHistoryImage>,
        execution: Option<(&rusqlite::Connection, &'a str)>,
    ) {
        self.record_effects(
            threads,
            project,
            recovery_thread,
            history,
            saved_reply,
            project_history,
            None,
            execution.map(|(db, thread)| (db, vec![thread])),
            None,
        );
    }

    pub(crate) fn record_lifecycle_commit<'a>(
        &self,
        db: &rusqlite::Connection,
        threads: impl IntoIterator<Item = &'a str>,
        execution: impl IntoIterator<Item = &'a str>,
        named: Option<&super::named_requests::Batch>,
    ) {
        self.record_effects(
            threads,
            |id| super::db::committed_summary(db, id),
            None,
            None,
            None,
            |_| None,
            named.map(|batch| (db, batch)),
            Some((db, execution.into_iter().collect())),
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_effects<'a>(
        &self,
        threads: impl IntoIterator<Item = &'a str>,
        project: impl FnMut(&str) -> Option<ActiveThreadSummary>,
        recovery_thread: Option<&str>,
        history: Option<SelectedPathMutation<'_>>,
        saved_reply: Option<SavedReplyEnd<'_>>,
        project_history: impl Fn(bool) -> Option<shellboy_protocol::history_reply::SelectedHistoryImage>,
        named: Option<(&rusqlite::Connection, &super::named_requests::Batch)>,
        execution: Option<(&rusqlite::Connection, Vec<&'a str>)>,
        holds: Option<(&rusqlite::Connection, &[&str])>,
    ) {
        self.record_effects_inner(
            threads,
            project,
            recovery_thread,
            history,
            saved_reply,
            project_history,
            named,
            execution,
            holds,
            None,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn record_effects_inner<'a>(
        &self,
        threads: impl IntoIterator<Item = &'a str>,
        mut project: impl FnMut(&str) -> Option<ActiveThreadSummary>,
        recovery_thread: Option<&str>,
        history: Option<SelectedPathMutation<'_>>,
        saved_reply: Option<SavedReplyEnd<'_>>,
        project_history: impl Fn(bool) -> Option<shellboy_protocol::history_reply::SelectedHistoryImage>,
        named: Option<(&rusqlite::Connection, &super::named_requests::Batch)>,
        execution: Option<(&rusqlite::Connection, Vec<&'a str>)>,
        holds: Option<(&rusqlite::Connection, &[&str])>,
        terminal: Option<TerminalEffects<'_>>,
        outputs: Option<(&rusqlite::Connection, &'a super::outputs::Batch)>,
    ) {
        let kept_image = terminal.as_ref().and_then(|cut| match cut.kept {
            [kept] if kept.append.is_some() => Some((cut.db, kept)),
            _ => None,
        });
        let history_thread = history
            .as_ref()
            .map(|change| change.thread)
            .or_else(|| kept_image.map(|(_, kept)| kept.settlement.thread.as_str()));
        let mut seen = std::collections::HashSet::new();
        let affected = execution
            .as_ref()
            .map(|(_, ids)| ids.as_slice())
            .unwrap_or_default();
        let changes: Vec<_> = threads
            .into_iter()
            .chain(affected.iter().copied())
            .chain(outputs.into_iter().flat_map(|(_, batch)| batch.threads()))
            .filter(|id| seen.insert(*id))
            .collect();
        let named = named.filter(|(_, batch)| !batch.recipients().is_empty());
        let retention = outputs.and_then(|(_, batch)| batch.1.as_deref());
        if changes.is_empty() && named.is_none() && retention.is_none() {
            return;
        }
        let (audience, selected, history_offer, named_audience, execution_audience) = {
            let inner = self.lock();
            // If this unit overruns the clock horizon, these waiters will resync.
            let recovery =
                recovery_thread.and_then(|thread| changes.iter().position(|id| *id == thread));
            let execution: Vec<_> = changes
                .iter()
                .copied()
                .filter(|id| affected.contains(id))
                .collect();
            let mut audience = self.wakes.page_audience(&changes, &execution);
            let mut selected = std::collections::BTreeSet::new();
            let mut execution_audience = std::collections::HashSet::new();
            for (scope, readers) in &mut audience {
                let offsets =
                    inner.proposed_summary_page(self.cap, scope, &changes, &seen, recovery);
                if !readers.summaries.is_empty() {
                    selected.extend(offsets.iter().copied());
                }
                readers.execution.retain(|thread, _| {
                    let eligible = scope.after >= inner.execution_floor
                        && offsets.iter().any(|&offset| changes[offset] == *thread);
                    if eligible {
                        execution_audience.insert(*thread);
                    }
                    eligible
                });
            }
            let history_offer = history_thread
                .filter(|thread| changes.as_slice() == [*thread])
                .and_then(|thread| {
                    let audience = self.wakes.history_audience(
                        thread,
                        false,
                        |after, text, filter, output| {
                            inner
                                .admits_history(self.cap, thread, after, text, filter, output)
                                .then(|| inner.page_edition(output))
                        },
                    );
                    (!audience.is_empty()).then_some((thread, audience))
                });
            let named_audience = named
                .into_iter()
                .flat_map(|(_, batch)| batch.recipients())
                .filter_map(|name| {
                    let readers = self
                        .wakes
                        .named_audience(name, |after, text, filter, output| {
                            let (cutoff, more) = inner.page_cutoff(after, filter, output, None);
                            !more
                                && changes.len() < MAX_EVENT_CHANGES
                                && !inner.cursor_expired(after, text)
                                && !inner.splits_page_fact(after, cutoff, filter, &[])
                                && inner.named_coverage(name, after, inner.seq)
                                    == NamedCoverage::Unchanged
                        });
                    (!readers.is_empty()).then_some((name, readers))
                })
                .collect::<Vec<_>>();
            (
                audience,
                selected,
                history_offer,
                named_audience,
                execution_audience,
            )
        };
        // No SQLite I/O under either lock. Recheck coverage before offering.
        let offered: Vec<_> = selected
            .into_iter()
            .filter_map(|offset| {
                let body = project(changes[offset])?;
                (serde_json::to_vec(&body).ok()?.len() <= MAX_SUMMARY_BYTES)
                    .then(|| (offset as u64 + 1, Arc::new(body)))
            })
            .collect();
        let history_offer = history_offer.map(|(thread, audience)| {
            let images = [false, true].map(|display| {
                if !audience.wants(display) {
                    return None;
                }
                let image = if let Some((db, kept)) = kept_image {
                    kept.append
                        .as_ref()?
                        .image(db, thread, &kept.settlement.node, display)?
                } else {
                    project_history(display)?
                };
                (serde_json::to_vec(&image).ok()?.len()
                    <= MAX_EVENT_HISTORY_BYTES.min(crate::history::items::NODE_SOURCE_BYTES))
                .then(|| Arc::new(image))
            });
            (thread, audience, images)
        });
        let named_offers: Vec<_> = named_audience
            .into_iter()
            .filter_map(|(name, readers)| {
                let (db, batch) = named?;
                Some((name, readers, Arc::new(batch.offer(db, name)?)))
            })
            .collect();
        let execution_offers: HashMap<_, _> = execution_audience
            .into_iter()
            .filter_map(|thread| {
                let (db, _) = execution.as_ref()?;
                let execution = super::thread_execution::project(db, thread)
                    .ok()
                    .flatten()?;
                Some((
                    thread,
                    Arc::new(ThreadExecutionChange::Current { execution }),
                ))
            })
            .collect();
        let mut output_offers = HashMap::new();
        if let Some((db, batch)) = outputs {
            let mut remaining = super::outputs::content_budget();
            for thread in batch.threads() {
                let previous = self
                    .lock()
                    .outputs_facts
                    .get(thread)
                    .map_or(0, |fact| fact.latest);
                let readers = self.wakes.outputs_audience(thread, previous);
                let image = (!readers.is_empty() && remaining != 0)
                    .then(|| batch.offer(db, thread, remaining))
                    .flatten()
                    .and_then(|image| {
                        use shellboy_protocol::outputs_reply::OutputsChange;
                        if matches!(image, OutputsChange::Lost) {
                            return None;
                        }
                        let bytes = crate::model::wire_bytes::json_len(&image).ok()? as usize;
                        if bytes > remaining {
                            return None;
                        }
                        remaining -= bytes;
                        Some((Arc::new(image), bytes))
                    });
                output_offers.insert(thread, (readers, image));
            }
        }
        let mut hold_offers: HashMap<_, _> = holds
            .into_iter()
            .flat_map(|(db, threads)| {
                threads
                    .iter()
                    .map(move |&thread| (thread, self.pending_hold_offer(db, thread)))
            })
            .collect();
        let mut inner = self.lock();
        let old_floor = inner.floor;
        let old_execution_floor = inner.execution_floor;
        let old_named_eviction = inner.named_evicted_through;
        let mut keys = vec![Key::Changed(None)];
        let mut end_floor = 0;
        // Settle before marking the append so any page containing that change
        // also covers its disposition, even when the page stops at the append.
        if let (Some(thread), Some(end)) = (history_thread, saved_reply)
            && let Some(floor) = Self::finish_reply_locked(
                &mut inner,
                thread,
                end.attempt,
                end.outcome,
                end.output_limit,
                None,
                true,
            )
        {
            end_floor = floor;
            keys.extend(attempt_end_keys(thread));
        }
        if let Some(cut) = terminal.as_ref() {
            for kept in cut.kept {
                let reply = &kept.settlement;
                let reason = cut
                    .delegated
                    .as_ref()
                    .filter(|(id, _)| *id == reply.attempt)
                    .and_then(|(_, reason)| reason.as_ref());
                if let Some(floor) = Self::finish_reply_locked(
                    &mut inner,
                    &reply.thread,
                    &reply.attempt,
                    EventAttemptOutcome::NotAdopted,
                    cut.output_limit.clone(),
                    reason,
                    reason.is_none(),
                ) {
                    end_floor = end_floor.max(floor);
                    keys.extend(attempt_end_keys(&reply.thread));
                }
            }
            if let Some(&(attempt, ref reason)) = cut.delegated.as_ref()
                && let Some(thread) = recovery_thread
                && !cut
                    .kept
                    .iter()
                    .any(|kept| kept.settlement.attempt == attempt)
                && let Some(floor) = Self::finish_reply_locked(
                    &mut inner,
                    thread,
                    attempt,
                    EventAttemptOutcome::NotAdopted,
                    None,
                    reason.as_ref(),
                    false,
                )
            {
                end_floor = end_floor.max(floor);
                keys.extend(attempt_end_keys(thread));
            }
        }
        let summary_base = inner.seq;
        if let Some((thread, audience, images)) = history_offer {
            self.wakes.offer_history(
                audience,
                inner.seq + 1,
                images,
                |edition, after, text, filter, output| {
                    if edition == inner.page_edition(output) {
                        inner.history_scope_intact(self.cap, thread, after, text)
                    } else {
                        inner.admits_history(self.cap, thread, after, text, filter, output)
                    }
                },
            );
        }
        for id in changes {
            let seq = self.mark_thread(&mut inner, id, false, true);
            if let Some((audience, image)) = hold_offers.remove(id) {
                self.record_pending_hold(&mut inner, id, seq, audience, image);
            }
            if let Some((readers, image)) = output_offers.remove(id) {
                OrderedFact::record(&mut inner.outputs_facts, id, seq, ());
                if let Some((image, bytes)) = image {
                    self.wakes.offer_outputs(&readers, id, seq, image, bytes);
                }
            }
            let change = history.as_ref().filter(|change| change.thread == id);
            let mutation = terminal
                .as_ref()
                .and_then(|cut| {
                    cut.revisions
                        .iter()
                        .find(|(thread, _)| *thread == id)
                        .map(|(_, mutation)| *mutation)
                })
                .or_else(|| change.map(|change| change.history));
            if let Some(mutation) =
                mutation.filter(|mutation| !matches!(mutation, HistoryMutation::Unchanged))
            {
                inner
                    .history_facts
                    .entry(id.into())
                    .and_modify(|fact| {
                        fact.latest_superseded = fact.latest;
                        fact.latest = seq;
                        fact.mutation = mutation;
                    })
                    .or_insert(OrderedHistoryFact {
                        first: seq,
                        latest: seq,
                        latest_superseded: 0,
                        mutation,
                    });
            }
            if let Some(change) = change
                && let Some((reply, notices, position)) = &change.placement
                && let Some(permit) = inner
                    .replies
                    .get_mut(id)
                    .filter(|permit| permit.id == *reply)
                && permit.placement.as_ref().is_some_and(|(old, _)| {
                    old.revision != position.revision || old.ordinal != position.ordinal
                })
            {
                permit.placement = Some((position.clone(), *notices));
                permit.placement_seq = seq;
                keys.extend([Key::Live(Some(id.into())), Key::Live(None)]);
            }
            if recovery_thread == Some(id) {
                self.mark_recovery(&mut inner, id, seq);
            }
            keys.push(Key::Changed(Some(id.into())));
            if affected.contains(&id) {
                inner.mark_execution(self.cap, id, seq);
                keys.push(Key::Execution(id.into()));
            }
        }
        for thread in terminal.as_ref().map_or(&[][..], |cut| cut.deleted) {
            let seq = inner.seq;
            inner.open_calls.delete(thread, seq);
        }
        if inner.execution_floor > old_execution_floor {
            keys.push(Key::ExecutionCoverage);
        }
        if let Some((_, batch)) = named {
            inner.seq += 1;
            let seq = inner.seq;
            for name in batch.recipients() {
                let previous = inner
                    .named_by_recipient
                    .get(name)
                    .map_or(0, |(seq, _)| *seq);
                inner
                    .named_by_recipient
                    .insert(name.clone(), (seq, previous));
                inner.named_by_seq.remove(&(previous, name.clone()));
                inner.named_by_seq.insert((seq, name.clone()), ());
                keys.push(Key::NamedRequest(name.clone()));
            }
            while inner.named_by_recipient.len() > self.cap {
                let Some(((at, name), ())) = inner.named_by_seq.pop_first() else {
                    break;
                };
                inner.named_by_recipient.remove(&name);
                inner.named_evicted_through = inner.named_evicted_through.max(at);
            }
            for (name, readers, page) in named_offers {
                if let Some(&(at, _)) = inner.named_by_recipient.get(name) {
                    self.wakes
                        .offer_named(readers, at, page, |after, text, filter, output| {
                            let (cutoff, _) = inner.page_cutoff(after, filter, output, None);
                            !inner.cursor_expired(after, text)
                                && !inner.splits_page_fact(after, cutoff, filter, &[])
                                && inner.named_coverage(name, after, cutoff)
                                    == NamedCoverage::Eligible(at)
                        });
                }
            }
        }
        if let Some(readers) = retention {
            let previous = inner.managed_outputs_retention_seq.unwrap_or_default();
            inner.seq += 1;
            inner.retention_changed_seq = Some(inner.seq);
            inner.managed_outputs_retention_seq = Some(inner.seq);
            self.wakes
                .offer_retention_proof(readers, previous, inner.seq);
            keys.push(Key::Marks);
        }
        let rows: KeyedSummaries = offered
            .into_iter()
            .map(|(offset, row)| (row.summary.thread_id.clone(), (summary_base + offset, row)))
            .collect();
        for (scope, readers) in audience {
            let cutoff = inner.admitted_page_cutoff(&scope);
            if !readers.summaries.is_empty() {
                let selected =
                    cutoff.map_or_else(HashMap::new, |cutoff| inner.summary_marks(&scope, cutoff));
                self.wakes
                    .offer_summaries(&readers.summaries, &selected, &rows);
            }
            if let Some(cutoff) = cutoff {
                for (thread, readers) in readers.execution {
                    if let (Some(image), Some(&(seq, _))) = (
                        execution_offers.get(thread),
                        inner.execution_marks.get(thread),
                    ) && inner.execution_coverage(thread, scope.after, cutoff)
                        == NamedCoverage::Eligible(seq)
                    {
                        self.wakes.offer_execution(&readers, seq, image);
                    }
                }
            }
        }
        let floor = if inner.floor != old_floor {
            inner.floor
        } else {
            0
        };
        if inner.named_evicted_through > old_named_eviction {
            keys.push(Key::NamedCoverage);
        }
        drop(inner);
        self.wakes.publish_clock(keys, floor, end_floor);
    }

    fn mark_thread(
        &self,
        inner: &mut Inner,
        thread: &str,
        preserves_active: bool,
        ordinary: bool,
    ) -> u64 {
        inner.seq += 1;
        let seq = inner.seq;
        let previous = inner.by_thread.insert(thread.to_owned(), seq);
        if ordinary {
            inner.ordinary_facts.insert(thread.into(), seq);
        }
        if preserves_active {
            inner
                .active_before_notice
                .entry(thread.to_owned())
                .or_insert(previous.unwrap_or_default());
        } else {
            inner.active_before_notice.remove(thread);
        }
        if let Some(old) = previous {
            inner.by_seq.remove(&old);
        }
        inner.by_seq.insert(seq, thread.to_owned());
        while inner.by_thread.len() > self.cap {
            let Some((evicted, thread)) = inner.by_seq.pop_first() else {
                break;
            };
            inner.by_thread.remove(&thread);
            inner.active_before_notice.remove(&thread);
            inner.history_facts.remove(&thread);
            inner.pending_hold_facts.remove(&thread);
            inner.outputs_facts.remove(&thread);
            inner.ordinary_facts.remove(&thread);
            inner.floor = inner.floor.max(evicted);
        }
        seq
    }

    pub(super) fn register_wait(
        &self,
        subscription: &super::wait::wakes::Subscription,
        after: u64,
        text: bool,
        args: &crate::protocol::EventsWaitArgs,
    ) -> Result<(), crate::protocol::ApiError> {
        let inner = self.lock();
        if !inner.cursor_in_range(after) {
            return Err(crate::protocol::ApiError::new(
                crate::protocol::ErrorCode::CursorExpired,
                "Change cursor is ahead of this owner; omit --change-cursor to take a fresh baseline",
            ));
        }
        if !inner.cursor_expired(after, text) {
            subscription.cursor(after, text, args.timeout_ms != 0, args);
        }
        Ok(())
    }

    // Called while the writer owns the saved read cut or commit effect.
    pub(crate) fn next_read_sequence(&self) -> u64 {
        let mut inner = self.lock();
        inner.read_sequence += 1;
        inner.read_sequence
    }

    pub(super) fn head(&self) -> u64 {
        self.lock().seq
    }

    fn mark_recovery(&self, inner: &mut Inner, thread_id: &str, seq: u64) {
        inner.recovery.push_back(EventRecoveryTransition {
            thread_id: thread_id.into(),
            seq,
        });
        if inner.recovery.len() > self.cap
            && let Some(evicted) = inner.recovery.pop_front()
        {
            inner.floor = inner.floor.max(evicted.seq);
        }
    }

    pub(super) fn publish_background_release(
        &self,
        db: &rusqlite::Connection,
        thread: &str,
        released: &str,
    ) {
        self.record_thread_change(
            thread,
            false,
            Some(released),
            true,
            false,
            Some(self.pending_hold_offer(db, thread)),
        );
    }

    pub(crate) fn record_committed_hold(&self, db: &rusqlite::Connection, thread: &str) {
        self.record_effects(
            [thread],
            |id| super::db::committed_summary(db, id),
            None,
            None,
            None,
            |_| None,
            None,
            None,
            Some((db, &[thread])),
        );
    }

    fn pending_hold_offer(
        &self,
        db: &rusqlite::Connection,
        thread: &str,
    ) -> (
        super::wait::wakes::HistoryAudience,
        Option<Arc<shellboy_protocol::event_reply::PendingHoldUpdate>>,
    ) {
        let audience = {
            let inner = self.lock();
            self.wakes
                .history_audience(thread, true, |after, text, filter, output| {
                    inner
                        .admits_history(self.cap, thread, after, text, filter, output)
                        .then(|| inner.page_edition(output))
                })
        };
        let image = (!audience.is_empty())
            .then(|| super::db::pending_hold_image(db, thread, self.next_read_sequence()))
            .flatten()
            .map(Arc::new);
        (audience, image)
    }

    fn record_pending_hold(
        &self,
        inner: &mut Inner,
        thread_id: &str,
        seq: u64,
        audience: super::wait::wakes::HistoryAudience,
        image: Option<Arc<shellboy_protocol::event_reply::PendingHoldUpdate>>,
    ) {
        if let Some(image) = image {
            self.wakes.offer_pending_hold(
                audience,
                seq,
                image,
                |edition, after, text, _, output| {
                    edition == inner.page_edition(output)
                        && inner.history_scope_intact(self.cap, thread_id, after, text)
                },
            );
        }
        OrderedFact::record(&mut inner.pending_hold_facts, thread_id, seq, ());
    }

    fn record_thread_change(
        &self,
        thread_id: &str,
        recovery: bool,
        execution_id: Option<&str>,
        preserves_active: bool,
        ordinary: bool,
        pending_hold: Option<(
            super::wait::wakes::HistoryAudience,
            Option<Arc<shellboy_protocol::event_reply::PendingHoldUpdate>>,
        )>,
    ) {
        let mut inner = self.lock();
        let old_floor = inner.floor;
        let seq = inner.seq + 1;
        if let Some((audience, image)) = pending_hold {
            self.record_pending_hold(&mut inner, thread_id, seq, audience, image);
        }
        self.mark_thread(&mut inner, thread_id, preserves_active, ordinary);
        if recovery {
            self.mark_recovery(&mut inner, thread_id, seq);
        }
        if let Some(execution_id) = execution_id {
            inner.shell_placement.push_back(EventShellPlacementChange {
                thread_id: thread_id.into(),
                execution_id: execution_id.into(),
                seq,
            });
            if inner.shell_placement.len() > self.cap
                && let Some(evicted) = inner.shell_placement.pop_front()
            {
                inner.floor = inner.floor.max(evicted.seq);
            }
        }
        let floor = if inner.floor != old_floor {
            inner.floor
        } else {
            0
        };
        drop(inner);
        self.wakes.publish_clock(
            [Key::Changed(Some(thread_id.into())), Key::Changed(None)],
            floor,
            0,
        );
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn reserve_reply(
        &self,
        thread: &str,
        run: &str,
        turn: &str,
        attempt: &str,
        id: String,
    ) {
        self.reserve_positioned_reply(thread, run, turn, attempt, id, None);
    }

    // Called by the database worker after admission commits, before another
    // admission, adoption, or selected observation can run.
    pub(crate) fn reserve_positioned_reply(
        &self,
        thread: &str,
        run: &str,
        turn: &str,
        attempt: &str,
        id: String,
        placement: Option<(shellboy_protocol::history_reply::ReplyPosition, u64)>,
    ) {
        let mut inner = self.lock();
        inner.reasoning_activity.remove(thread);
        inner.text.remove(thread);
        let published = placement.is_some() && inner.text.len() < MAX_LIVE_TEXT_ATTEMPTS;
        if published {
            inner.seq += 1;
            inner
                .text
                .insert(thread.into(), AttemptText::empty(attempt));
        }
        let seq = inner.seq;
        inner.replies.insert(
            thread.into(),
            ReplyPermit {
                run: run.into(),
                turn: turn.into(),
                attempt: attempt.into(),
                id,
                admitted_seq: seq,
                placement_seq: seq,
                placement,
                published_parts: Vec::new(),
                published_charge: 0,
                text_closed: false,
                sealed: false,
            },
        );
        drop(inner);
        if published {
            self.wakes
                .publish([Key::Live(Some(thread.into())), Key::Live(None)]);
        }
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn reserved_reply(&self, thread: &str, attempt: &str) -> Option<String> {
        let inner = self.lock();
        inner
            .replies
            .get(thread)
            .filter(|permit| permit.attempt == attempt)
            .map(|permit| permit.id.clone())
    }

    /// Freeze admission and copy the exact published prefix for the writer.
    pub(super) fn seal_reply(
        &self,
        thread: &str,
        attempt: Option<&str>,
        run: Option<&str>,
        turn: Option<&str>,
    ) -> Option<ReplySettlement<'_>> {
        let mut inner = self.lock();
        let permit = inner.replies.get_mut(thread).filter(|permit| {
            !permit.sealed
                && attempt.is_none_or(|id| permit.attempt == id)
                && run.is_none_or(|id| permit.run == id)
                && turn.is_none_or(|id| permit.turn == id)
        })?;
        permit.sealed = true;
        Some(ReplySettlement {
            clock: self,
            thread: thread.into(),
            attempt: permit.attempt.clone(),
            turn: permit.turn.clone(),
            node: permit.id.clone(),
            parts: permit.published_parts.clone(),
        })
    }

    /// Called by the serialized writer immediately after a bulk repair commits.
    pub(super) fn invalidate_coverage(&self) {
        let floor = {
            let mut inner = self.lock();
            inner.seq += 1;
            inner.floor = inner.seq;
            inner.floor
        };
        self.wakes.publish_clock([], floor, 0);
    }

    pub(super) fn prepare_selected_path<'a>(
        &self,
        db: &rusqlite::Connection,
        thread: &'a str,
    ) -> Result<SelectedPathMutation<'a>, crate::storage::StorageError> {
        // The writer owns path I/O. Only the exact positioned reply can accept
        // the resulting placement once the transaction has committed.
        let target = self.lock().replies.get(thread).and_then(|permit| {
            let (_, notices) = permit.placement.as_ref()?;
            Some((permit.id.clone(), *notices))
        });
        let placement = target
            .map(|(id, notices)| {
                crate::history::next_reply_position(db, thread, notices)
                    .map(|position| (id, notices, position))
            })
            .transpose()?;
        Ok(SelectedPathMutation {
            thread,
            history: HistoryMutation::rewritten(db, thread),
            placement,
        })
    }

    pub(crate) fn commit_selected_path(
        clock: Option<&Self>,
        tx: rusqlite::Transaction<'_>,
        thread: &str,
    ) -> Result<(), crate::storage::StorageError> {
        let change = clock
            .map(|clock| clock.prepare_selected_path(&tx, thread))
            .transpose()?;
        let mut summary = clock.and_then(|_| super::db::committed_summary(&tx, thread));
        tx.commit()?;
        if let Some(clock) = clock {
            clock.record_with_history(
                [thread],
                |_| summary.take(),
                None,
                change,
                None,
                |_| None,
                None,
            );
        }
        Ok(())
    }

    /// Part of the terminal writer unit. Exact identity is checked while
    /// sealing intake; no clock lock crosses the database mutation.
    pub(crate) fn keep_commentary(
        &self,
        tx: &rusqlite::Transaction<'_>,
        thread: &str,
        attempt: Option<&str>,
        run: Option<&str>,
        turn: Option<&str>,
    ) -> Result<Option<KeptCommentary<'_>>, crate::storage::StorageError> {
        let Some(settlement) = self.seal_reply(thread, attempt, run, turn) else {
            return Ok(None);
        };
        let append = if settlement.parts.is_empty() {
            None
        } else {
            let text: String = settlement
                .parts
                .iter()
                .map(|part| part.text.as_str())
                .collect();
            let payload = serde_json::json!({"output":[super::driver::published_commentary(&text)],"unadopted_attempt_id":settlement.attempt});
            Some(crate::history::append_node_with_cut(
                tx,
                thread,
                &settlement.node,
                Some(&settlement.turn),
                "assistant_response",
                &payload,
                &super::state::now(),
            )?)
        };
        Ok(Some(KeptCommentary { settlement, append }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_terminal<'a>(
        &self,
        db: &rusqlite::Connection,
        threads: impl IntoIterator<Item = &'a str>,
        history: Option<SelectedPathMutation<'_>>,
        named: Option<&super::named_requests::Batch>,
        execution: Vec<&'a str>,
        recovery: Option<&str>,
        kept: &[KeptCommentary<'_>],
        delegated: Option<(&str, Option<shellboy_protocol::agent::AgentFailureReason>)>,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
        holds: &[&str],
    ) {
        self.publish_terminal_with_outputs(
            db,
            threads,
            history,
            named,
            execution,
            recovery,
            kept,
            delegated,
            output_limit,
            holds,
            None,
            &[],
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_terminal_with_outputs<'a>(
        &self,
        db: &rusqlite::Connection,
        threads: impl IntoIterator<Item = &'a str>,
        history: Option<SelectedPathMutation<'_>>,
        named: Option<&super::named_requests::Batch>,
        execution: Vec<&'a str>,
        recovery: Option<&str>,
        kept: &[KeptCommentary<'_>],
        delegated: Option<(&str, Option<shellboy_protocol::agent::AgentFailureReason>)>,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
        holds: &[&str],
        outputs: Option<&'a super::outputs::Batch>,
        deleted: &[String],
    ) {
        let revisions: Vec<_> = kept
            .iter()
            .filter(|kept| kept.append.is_some())
            .map(|kept| {
                let thread = kept.settlement.thread.as_str();
                (thread, HistoryMutation::rewritten(db, thread))
            })
            .collect();
        self.record_effects_inner(
            threads,
            |id| super::db::committed_summary(db, id),
            recovery,
            history,
            None,
            |_| None,
            named.map(|batch| (db, batch)),
            Some((db, execution)),
            Some((db, holds)),
            Some(TerminalEffects {
                db,
                kept,
                revisions: &revisions,
                delegated,
                output_limit,
                deleted,
            }),
            outputs.map(|batch| (db, batch)),
        );
    }

    pub(super) fn selected_reply_facts(
        &self,
        thread: &str,
        key: Option<&str>,
    ) -> (
        Option<shellboy_protocol::history_reply::LiveReplyPlacement>,
        Option<EventAttemptOutcome>,
    ) {
        let inner = self.lock();
        let live = inner.replies.get(thread).and_then(|permit| {
            let (position, _) = permit.placement.as_ref()?;
            Some(shellboy_protocol::history_reply::LiveReplyPlacement {
                reply_id: permit.id.clone(),
                position: position.clone(),
            })
        });
        let terminal = key.and_then(|key| {
            inner
                .attempt_ends
                .iter()
                .rev()
                .find(|end| end.thread_id == thread && end.reply_id.as_deref() == Some(key))
                .map(|end| end.outcome)
        });
        (live, terminal)
    }

    pub(super) fn observe_reply(
        &self,
        thread: &str,
    ) -> Option<shellboy_protocol::history_reply::LiveReply> {
        let inner = self.lock();
        let permit = inner.replies.get(thread)?;
        let entry = inner
            .text
            .get(thread)
            .filter(|entry| entry.attempt == permit.attempt);
        let mut reply = shellboy_protocol::history_reply::LiveReply {
            reply_id: permit.id.clone(),
            input_through_node_id: None,
            start: 0,
            end: 0,
            text: String::new(),
        };
        if let Some(entry) = entry {
            reply.input_through_node_id = entry.input_through_node_id.clone();
            let mut public = entry
                .deltas
                .iter()
                .filter(|delta| !delta.reasoning)
                .peekable();
            reply.end = entry.public_end;
            reply.start = public.peek().map_or(reply.end, |delta| delta.public_offset);
            for delta in public {
                reply.text.push_str(delta.text.get(Some(permit)));
            }
        }
        Some(reply)
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn retire_turn_reply(&self, thread: &str, turn: &str) {
        self.retire_replies(|id, permit| id == thread && permit.turn == turn);
    }

    pub(super) fn retire_thread_reply(&self, thread: &str) {
        self.retire_replies(|id, _| id == thread);
    }

    fn retire_replies(&self, matches: impl Fn(&str, &ReplyPermit) -> bool) {
        let retired: Vec<_> = self
            .lock()
            .replies
            .iter()
            .filter(|(thread, permit)| matches(thread, permit))
            .map(|(thread, permit)| (thread.clone(), permit.attempt.clone()))
            .collect();
        for (thread, attempt) in retired {
            self.finish_reply(
                &thread,
                &attempt,
                EventAttemptOutcome::NotAdopted,
                None,
                None,
                true,
            );
        }
    }

    pub(crate) fn reserve_live<'a>(
        &'a self,
        thread: &'a str,
        attempt: &'a str,
    ) -> LiveTextGuard<'a> {
        LiveTextGuard {
            clock: self,
            thread,
            attempt,
            token: uuid::Uuid::new_v4().to_string(),
            alive: std::sync::Arc::new(Mutex::new(true)),
        }
    }
    // Worker -> reservation -> bounded memory; drop uses the same final two locks.
    pub(crate) fn admit_live(
        &self,
        thread: &str,
        attempt: &str,
        token: &str,
        alive: &Mutex<bool>,
        input_through_node_id: Option<String>,
        input_operation_id: Option<String>,
    ) {
        let live = alive.lock().unwrap_or_else(|p| p.into_inner());
        if !*live {
            return;
        }
        let mut inner = self.lock();
        if inner
            .replies
            .get(thread)
            .is_some_and(|permit| permit.attempt != attempt)
        {
            return;
        }
        if inner.text.len() >= MAX_LIVE_TEXT_ATTEMPTS && !inner.text.contains_key(thread) {
            return;
        }
        inner.seq += 1;
        let sequence = inner.seq;
        let previous = inner
            .text
            .remove(thread)
            .filter(|entry| entry.attempt == attempt);
        let mut entry = AttemptText {
            input_through_node_id,
            input_operation_id,
            ..AttemptText::empty(attempt)
        };
        if let Some(previous) = previous {
            entry.last_receive = previous.last_receive;
        }
        inner.reasoning_activity.insert(
            thread.into(),
            AttemptActivity {
                token: Some(token.into()),
                attempt: attempt.into(),
                started: std::time::Instant::now(),
                received_bytes: None,
                sequence,
            },
        );
        inner.text.insert(thread.into(), entry);
        drop(inner);
        self.wakes
            .publish([Key::Reasoning(Some(thread.into())), Key::Reasoning(None)]);
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn settle_reply(
        &self,
        thread: &str,
        attempt: &str,
        outcome: EventAttemptOutcome,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
    ) {
        self.finish_reply(thread, attempt, outcome, output_limit, None, true);
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_attempt_end(
        &self,
        thread: &str,
        attempt: &str,
        outcome: EventAttemptOutcome,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
    ) {
        self.push_attempt_end(thread, attempt, outcome, output_limit, None);
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn push_attempt_end(
        &self,
        thread: &str,
        attempt: &str,
        outcome: EventAttemptOutcome,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
        agent_failure_reason: Option<shellboy_protocol::agent::AgentFailureReason>,
    ) {
        self.finish_reply(
            thread,
            attempt,
            outcome,
            output_limit,
            agent_failure_reason,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_reply(
        &self,
        thread: &str,
        attempt: &str,
        outcome: EventAttemptOutcome,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
        agent_failure_reason: Option<shellboy_protocol::agent::AgentFailureReason>,
        permit_only: bool,
    ) {
        let mut inner = self.lock();
        let floor = Self::finish_reply_locked(
            &mut inner,
            thread,
            attempt,
            outcome,
            output_limit,
            agent_failure_reason.as_ref(),
            permit_only,
        );
        drop(inner);
        if let Some(floor) = floor {
            self.wakes.publish_clock(attempt_end_keys(thread), 0, floor);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_reply_locked(
        inner: &mut Inner,
        thread: &str,
        attempt: &str,
        outcome: EventAttemptOutcome,
        output_limit: Option<shellboy_protocol::history_reply::AttemptOutputLimit>,
        agent_failure_reason: Option<&shellboy_protocol::agent::AgentFailureReason>,
        permit_only: bool,
    ) -> Option<u64> {
        let permit = inner
            .replies
            .get(thread)
            .filter(|permit| permit.attempt == attempt);
        if permit_only && permit.is_none() {
            return None;
        }
        let reply_id =
            permit.and_then(|permit| permit.placement.as_ref().map(|_| permit.id.clone()));
        if permit.is_some() {
            inner.replies.remove(thread);
        }
        if permit_only && reply_id.is_none() {
            inner.reasoning_activity.remove(thread);
            inner.text.remove(thread);
            return None;
        }
        inner.seq += 1;
        let seq = inner.seq;
        // An end can race a newer stream, but it can revoke only its own slot.
        if inner
            .reasoning_activity
            .get(thread)
            .is_some_and(|live| live.attempt == attempt)
        {
            inner.reasoning_activity.remove(thread);
        }
        if inner
            .text
            .get(thread)
            .is_some_and(|live| live.attempt == attempt)
        {
            inner.text.remove(thread);
        }
        inner.attempt_ends.push_back(EventAttemptEnd {
            thread_id: thread.into(),
            attempt_id: attempt.into(),
            outcome,
            reply_id,
            agent_failure_reason: agent_failure_reason
                .map(shellboy_protocol::agent::AgentFailureReason::event_form),
            output_limit,
            seq,
        });
        let old_floor = inner.attempt_end_floor;
        if inner.attempt_ends.len() > MAX_ATTEMPT_ENDS {
            inner.attempt_end_floor = inner
                .attempt_ends
                .pop_front()
                .expect("end queue exceeds bound")
                .seq;
        }
        Some(if inner.attempt_end_floor != old_floor {
            inner.attempt_end_floor
        } else {
            0
        })
    }
    // Terminal SQL may become visible to an independent reader immediately.
    // Close intake and clear stream data before that write, but keep the
    // reserved reply identity for the subsequent adoption transaction.
    pub(crate) fn commit_terminal_attempt(
        &self,
        tx: rusqlite::Transaction<'_>,
        thread: &str,
        attempt: &str,
    ) -> rusqlite::Result<()> {
        self.seal_terminal_stream(thread, attempt);
        tx.commit()
    }

    fn seal_terminal_stream(&self, thread: &str, attempt: &str) {
        let mut inner = self.lock();
        if inner
            .reasoning_activity
            .get(thread)
            .is_some_and(|entry| entry.attempt == attempt)
        {
            inner.reasoning_activity.remove(thread);
        }
        if inner
            .text
            .get(thread)
            .is_some_and(|entry| entry.attempt == attempt)
        {
            inner.text.remove(thread);
        }
    }

    pub(crate) fn revoke_live(&self, thread: &str, attempt: &str, token: Option<&str>) {
        let mut inner = self.lock();
        let positioned = inner
            .replies
            .get(thread)
            .is_some_and(|reply| reply.attempt == attempt && reply.placement.is_some());
        let Some(activity) = inner.reasoning_activity.get_mut(thread).filter(|a| {
            a.attempt == attempt && token.is_none_or(|t| a.token.as_deref() == Some(t))
        }) else {
            return;
        };
        if positioned {
            // The terminal owner publishes removal of the positioned activity.
            activity.token = None;
            return;
        }
        inner.reasoning_activity.remove(thread);
        if !inner
            .replies
            .get(thread)
            .is_some_and(|reply| reply.attempt == attempt)
        {
            inner.text.remove(thread);
        }
        drop(inner);
        self.record(thread);
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn live_text_guard<'a>(
        &'a self,
        thread: &'a str,
        attempt: &'a str,
    ) -> LiveTextGuard<'a> {
        let guard = self.reserve_live(thread, attempt);
        self.admit_live(thread, attempt, &guard.token, &guard.alive, None, None);
        guard
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn record_text(
        &self,
        thread: &str,
        attempt: &str,
        offset: u64,
        text: &str,
        reasoning: bool,
    ) {
        // Legacy buffer-size tests inject unqualified text; production never does.
        self.record_text_inner(
            thread,
            attempt,
            None,
            offset,
            text,
            (!reasoning).then_some(crate::model::PublicItem::Delegated),
        );
    }
    /// `offset` counts the Unicode scalar values already streamed by this attempt.
    fn record_text_inner(
        &self,
        thread: &str,
        attempt: &str,
        token: Option<&str>,
        offset: u64,
        text: &str,
        item: Option<crate::model::PublicItem>,
    ) -> bool {
        let reasoning = item.is_none();
        if text.is_empty() {
            return false;
        }
        let mut inner = self.lock();
        if let Some(token) = token
            && (!inner
                .reasoning_activity
                .get(thread)
                .is_some_and(|a| a.attempt == attempt && a.token.as_deref() == Some(token))
                || !inner.text.get(thread).is_some_and(|a| a.attempt == attempt))
        {
            return false;
        }
        let mut published = None;
        let text = if let Some(permit) = inner
            .replies
            .get_mut(thread)
            .filter(|permit| token.is_some() && permit.attempt == attempt)
        {
            if permit.sealed || (!reasoning && permit.text_closed) {
                return false;
            }
            if reasoning {
                text
            } else {
                let item = item.expect("public text has proved provenance");
                let next = match permit.published_parts.last() {
                    Some(part) if part.item == item => false,
                    Some(part) if !item.follows(&part.item) => return false,
                    _ => true,
                };
                let room = reply_source_room(attempt).saturating_sub(permit.published_charge);
                let (end, bytes) = admitted_prefix(text, room);
                permit.text_closed = end != text.len();
                if end == 0 {
                    return false;
                }
                if next {
                    permit.published_parts.push(PublishedPart {
                        item,
                        text: String::new(),
                    });
                }
                let text = &text[..end];
                permit.published_charge += bytes;
                let index = permit.published_parts.len() - 1;
                let part = &mut permit.published_parts[index].text;
                published = Some((index, part.len()));
                part.push_str(text);
                text
            }
        } else {
            text
        };
        // Both guarded and tokenless updates share the active-thread bound.
        if !inner.text.contains_key(thread) && inner.text.len() >= MAX_LIVE_TEXT_ATTEMPTS {
            return false;
        }
        inner.seq += 1;
        let seq = inner.seq;
        if inner
            .text
            .get(thread)
            .is_none_or(|current| current.attempt != attempt)
        {
            inner.text.insert(
                thread.to_owned(),
                AttemptText {
                    // Entered mid-attempt after being refused: earlier text is gone.
                    floor: if offset == 0 { 0 } else { seq },
                    ..AttemptText::empty(attempt)
                },
            );
        }
        // A single oversized delta keeps its tail, cut on a character boundary.
        let room = MAX_ATTEMPT_TEXT_BYTES - DELTA_RECORD_BYTES;
        let start = text.ceil_char_boundary(text.len().saturating_sub(room));
        let offset = offset + text[..start].chars().count() as u64;
        let kept = &text[start..];
        if reasoning
            && let Some(activity) = inner
                .reasoning_activity
                .get_mut(thread)
                .filter(|activity| activity.attempt == attempt)
        {
            let bytes = activity.received_bytes.get_or_insert(0);
            *bytes = bytes.saturating_add(text.len() as u64);
            activity.sequence = seq;
        }
        let entry = inner.text.get_mut(thread).expect("entry inserted above");
        if start > 0 {
            entry.floor = seq;
        }
        let public_offset = entry.public_end + text[..start].chars().count() as u64;
        if !reasoning {
            entry.public_end += text.chars().count() as u64;
        }
        entry.charged += DELTA_RECORD_BYTES + kept.len();
        entry.deltas.push_back(Delta {
            seq,
            offset,
            reasoning,
            public_offset,
            text: published.map_or_else(
                || DeltaText::Owned(kept.into()),
                |(part, beginning)| DeltaText::Published {
                    part,
                    start: beginning + start,
                    end: beginning + text.len(),
                },
            ),
        });
        while entry.charged > MAX_ATTEMPT_TEXT_BYTES {
            let Some(oldest) = entry.deltas.pop_front() else {
                break;
            };
            entry.charged -= DELTA_RECORD_BYTES + oldest.text.len();
            entry.floor = entry.floor.max(oldest.seq);
        }
        drop(inner);
        let mut keys = vec![Key::Live(Some(thread.into())), Key::Live(None)];
        if reasoning {
            keys.extend([Key::Reasoning(Some(thread.into())), Key::Reasoning(None)]);
        }
        self.wakes.publish(keys);
        true
    }
    pub(crate) fn thread_position(&self, thread: &str) -> u64 {
        let inner = self.lock();
        inner.by_thread.get(thread).copied().unwrap_or(inner.floor)
    }
    /// The head and, when asked for, everything retained: for a client with no position.
    pub(super) fn wait_snapshot(
        &self,
        args: &crate::protocol::EventsWaitArgs,
    ) -> (
        u64,
        Vec<EventLiveText>,
        Vec<EventReasoningActivity>,
        Option<OpenCallsPage>,
    ) {
        let inner = self.lock();
        let (head, text, activity) = inner.snapshot(
            &args.thread_ids,
            args.include_text,
            args.include_reasoning_activity,
        );
        let calls = args
            .include_calls
            .then(|| inner.open_calls_page(&args.thread_ids));
        (head, text, activity, calls)
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn snapshot(
        &self,
        filter: &[String],
        include_text: bool,
        include_reasoning_activity: bool,
    ) -> (u64, Vec<EventLiveText>, Vec<EventReasoningActivity>) {
        self.lock()
            .snapshot(filter, include_text, include_reasoning_activity)
    }
    /// `None` when `after` is ahead of the clock (a forged or corrupt cursor).
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn poll(
        &self,
        after: u64,
        filter: &[String],
        include_text: bool,
        include_reasoning_activity: bool,
        include_output: bool,
    ) -> Option<Poll> {
        self.lock().poll(
            after,
            filter,
            include_text,
            include_reasoning_activity,
            include_output,
            &[],
            &[],
            None,
        )
    }

    /// Start with scoped loss entries, then admit whole images into the actual
    /// remaining envelope budget. The caller uses normal resync if loss itself
    /// cannot be represented.
    pub(super) fn admit_outputs_page(
        &self,
        operation_id: &str,
        reply: &mut shellboy_protocol::event_reply::EventsWaitResult,
        proofs: &HashMap<u64, PageNotice>,
        subscription: &super::wait::wakes::Subscription,
    ) -> Result<(), ()> {
        use shellboy_protocol::outputs_reply::OutputsChange;
        if !reply.changes.iter().any(|change| change.outputs.is_some()) {
            return Ok(());
        }
        let used = crate::model::wire_bytes::json_len(&crate::protocol::Response::success(
            operation_id,
            &*reply,
        ))
        .map_err(|_| ())? as usize;
        let mut remaining = MAX_FRAME_BYTES.checked_sub(used).ok_or(())?;
        let loss_bytes =
            crate::model::wire_bytes::json_len(&OutputsChange::Lost).map_err(|_| ())? as usize;
        for change in &mut reply.changes {
            let Some(at) = proofs.get(&change.seq).and_then(|notice| notice.outputs) else {
                continue;
            };
            let Some((bytes, image)) = subscription.outputs_snapshot(&change.thread_id, at) else {
                continue;
            };
            let extra = bytes.saturating_sub(loss_bytes);
            if extra <= remaining {
                change.outputs = Some(Arc::unwrap_or_clone(image));
                remaining -= extra;
            }
        }
        Ok(())
    }

    pub(super) fn poll_subscribed(
        &self,
        after: u64,
        args: &crate::protocol::EventsWaitArgs,
        subscription: &super::wait::wakes::Subscription,
        join: Option<&NamedFenceJoin>,
    ) -> SubscribedPage {
        let inner = self.lock();
        let poll = inner.poll(
            after,
            &args.thread_ids,
            args.include_text,
            args.include_reasoning_activity,
            args.include_output,
            &args.history_thread_ids,
            &args.outputs_thread_ids,
            subscription.retention_proof(),
        );
        let mut offers = subscription.summary_snapshot();
        if let Some(Poll::Ready {
            changes, notices, ..
        }) = &poll
        {
            let admitted: std::collections::HashSet<_> = changes
                .iter()
                .filter_map(|(_, seq)| {
                    match notices.get(seq).and_then(|notice| notice.active.as_ref()) {
                        Some(ActiveNotice::Unchanged) => None,
                        Some(ActiveNotice::MembershipAt(prior)) => Some(*prior),
                        None => Some(*seq),
                    }
                })
                .collect();
            offers.retain(|seq, _| admitted.contains(seq));
        } else {
            offers.clear();
        }
        let mut named_unit = None;
        let named = args.named_request_recipient.as_ref().and_then(|name| {
            let Some(Poll::Ready { cursor, .. }) = &poll else {
                return None;
            };
            let gap = || {
                Arc::new(NamedRequestChanges {
                    gap: true,
                    facts: vec![],
                })
            };
            match inner.named_coverage(name, after, *cursor) {
                NamedCoverage::Unchanged => None,
                NamedCoverage::Eligible(seq) => {
                    let body = subscription.named_snapshot(seq).unwrap_or_else(gap);
                    if !body.gap {
                        named_unit = Some(seq);
                    }
                    Some(body)
                }
                NamedCoverage::Gap => Some(gap()),
            }
        });
        let execution = args.execution_thread_id.as_ref().and_then(|thread| {
            let Some(Poll::Ready { cursor, .. }) = &poll else {
                return None;
            };
            let gap = || {
                Arc::new(ThreadExecutionChange::Gap {
                    thread_id: thread.clone(),
                })
            };
            match inner.execution_coverage(thread, after, *cursor) {
                NamedCoverage::Unchanged => None,
                NamedCoverage::Eligible(seq) => {
                    Some(subscription.execution_snapshot(seq).unwrap_or_else(gap))
                }
                NamedCoverage::Gap => Some(gap()),
            }
        });
        let cut = matches!(&poll, Some(Poll::Ready { more: true, .. }));
        let open_calls =
            (args.include_calls && !cut).then(|| inner.open_calls_page(&args.thread_ids));
        let open_calls_changed =
            args.include_calls && inner.open_calls_changed(after, &args.thread_ids);
        let named_fence = match (&poll, join, args.named_request_recipient.as_deref()) {
            (Some(Poll::Ready { .. }), Some(join), Some(name)) => {
                Some(inner.join_named_fence(name, after, join))
            }
            _ => None,
        };
        SubscribedPage {
            poll,
            summaries: offers,
            named,
            execution,
            named_unit,
            named_fence,
            open_calls,
            open_calls_changed,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NamedCoverage {
    Unchanged,
    Eligible(u64),
    Gap,
}

impl Inner {
    fn snapshot(
        &self,
        filter: &[String],
        include_text: bool,
        include_reasoning_activity: bool,
    ) -> (u64, Vec<EventLiveText>, Vec<EventReasoningActivity>) {
        let text = if include_text {
            self.live_text(0, self.seq, filter).0
        } else {
            Vec::new()
        };
        let activity = if include_reasoning_activity {
            self.reasoning_activity_since(filter, 0, self.seq).0
        } else {
            Vec::new()
        };
        (self.seq, text, activity)
    }

    fn mark_execution(&mut self, cap: usize, thread: &str, seq: u64) {
        let previous = self.execution_marks.get(thread).map_or(0, |p| p.0);
        self.execution_marks.insert(thread.into(), (seq, previous));
        self.execution_order.remove(&previous);
        self.execution_order.insert(seq, thread.into());
        if self.execution_order.len() > cap
            && let Some((evicted, id)) = self.execution_order.pop_first()
        {
            self.execution_marks.remove(&id);
            self.execution_floor = evicted;
        }
    }

    fn execution_coverage(&self, thread: &str, after: u64, cutoff: u64) -> NamedCoverage {
        if after < self.execution_floor {
            return NamedCoverage::Gap;
        }
        match self.execution_marks.get(thread).copied() {
            Some((latest, _)) if after < latest && latest <= cutoff => {
                NamedCoverage::Eligible(latest)
            }
            Some((latest, previous))
                if latest > cutoff && after < previous && previous <= cutoff =>
            {
                NamedCoverage::Eligible(previous)
            }
            Some((latest, previous)) if latest > cutoff && previous > cutoff && cutoff > after => {
                NamedCoverage::Gap
            }
            _ => NamedCoverage::Unchanged,
        }
    }

    fn join_named_fence(
        &self,
        name: &str,
        after: u64,
        join: &NamedFenceJoin,
    ) -> NamedRequestFenceResult {
        use std::cmp::Ordering;
        let (position, coverage) = match join.page.cmp(&after) {
            Ordering::Equal => (NamedFencePosition::At, NamedFenceCoverage::Covered),
            Ordering::Greater => (NamedFencePosition::After, NamedFenceCoverage::NotReached),
            Ordering::Less => {
                let coverage = match self.named_coverage(name, join.page, after) {
                    NamedCoverage::Unchanged => NamedFenceCoverage::Covered,
                    NamedCoverage::Eligible(seq) if join.unit == Some(seq) => {
                        NamedFenceCoverage::ApplyUnit
                    }
                    _ => NamedFenceCoverage::Gap,
                };
                (NamedFencePosition::Before, coverage)
            }
        };
        NamedRequestFenceResult { position, coverage }
    }

    fn named_coverage(&self, name: &str, after: u64, cutoff: u64) -> NamedCoverage {
        if after < self.named_evicted_through {
            return NamedCoverage::Gap;
        }
        let Some(&(latest, previous)) = self.named_by_recipient.get(name) else {
            return NamedCoverage::Unchanged;
        };
        // Coalescing loses the lower edge: the predecessor cannot prove an
        // earlier change lies beyond this page's fence.
        if previous > after && cutoff > after {
            NamedCoverage::Gap
        } else if after < latest && latest <= cutoff {
            NamedCoverage::Eligible(latest)
        } else {
            NamedCoverage::Unchanged
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn poll(
        &self,
        after: u64,
        filter: &[String],
        include_text: bool,
        include_reasoning_activity: bool,
        include_output: bool,
        history_filter: &[String],
        outputs_filter: &[String],
        retention_proof: Option<u64>,
    ) -> Option<Poll> {
        let inner = self;
        if !inner.cursor_in_range(after) {
            return None;
        }
        let (cursor, more) = inner.page_cutoff(after, filter, include_output, None);
        if inner.cursor_expired(after, include_text)
            || (!outputs_filter.is_empty()
                && inner.managed_outputs_retention_seq.is_some_and(|seq| {
                    after < seq && (Some(seq) != retention_proof || seq > cursor)
                }))
            || inner.splits_page_fact(after, cursor, filter, history_filter)
            || inner.splits_ordered_fact(cursor, filter, |key| {
                outputs_filter.iter().any(|id| id == key)
                    && inner
                        .outputs_facts
                        .get(key)
                        .is_some_and(|fact| fact.split(after, cursor))
            })
        {
            let text = if include_text {
                inner.live_text(0, inner.seq, filter).0
            } else {
                Vec::new()
            };
            let reasoning_activity = if include_reasoning_activity {
                inner.reasoning_activity_since(filter, after, inner.seq).0
            } else {
                Vec::new()
            };
            return Some(Poll::Resync {
                head: inner.seq,
                text,
                reasoning_activity,
            });
        }
        let changes = inner
            .thread_marks(after, cursor, filter)
            .map(|(seq, thread)| (thread.clone(), *seq))
            .collect();
        let history_notices = inner
            .thread_marks(after, cursor, filter)
            .filter_map(|(seq, thread)| {
                if !history_filter.contains(thread) {
                    return None;
                }
                let fact = inner.history_facts.get(thread)?;
                (fact.latest > after).then_some((*seq, fact.mutation))
            })
            .collect();
        let notices = inner
            .thread_marks(after, cursor, filter)
            .filter_map(|(seq, thread)| {
                let pending_hold = inner
                    .pending_hold_facts
                    .get(thread)
                    .filter(|fact| history_filter.contains(thread) && fact.latest > after)
                    .map(|fact| fact.latest);
                let active = inner.active_before_notice.get(thread).map(|&prior| {
                    if prior > after {
                        ActiveNotice::MembershipAt(prior)
                    } else {
                        ActiveNotice::Unchanged
                    }
                });
                let thread_facts_seq = inner
                    .ordinary_facts
                    .get(thread)
                    .copied()
                    .filter(|&at| after < at && at <= cursor);
                let outputs = inner
                    .outputs_facts
                    .get(thread)
                    .filter(|fact| {
                        outputs_filter.contains(thread)
                            && after < fact.latest
                            && fact.latest <= cursor
                    })
                    .map(|fact| fact.latest);
                (active.is_some()
                    || pending_hold.is_some()
                    || thread_facts_seq.is_some()
                    || outputs.is_some())
                .then_some((
                    *seq,
                    PageNotice {
                        active,
                        pending_hold,
                        outputs,
                        thread_facts_seq,
                    },
                ))
            })
            .collect();
        let recovery_transitions = inner
            .recovery_marks(after, cursor, filter)
            .cloned()
            .collect();
        let shell_placement_changes = inner
            .placement_marks(after, cursor, filter)
            .cloned()
            .collect();
        let output = if include_output {
            inner
                .output_marks(after, cursor, filter)
                .map(|(seq, (thread, execution, output_at))| EventOutput {
                    thread_id: thread.clone(),
                    execution_id: execution.clone(),
                    output_at: output_at.clone(),
                    seq: *seq,
                })
                .collect()
        } else {
            Vec::new()
        };
        let mark = |seq: Option<u64>| seq.is_some_and(|seq| seq > after && seq <= cursor);
        let (text, reply_declared) = if include_text {
            inner.live_text(after, cursor, filter)
        } else {
            (Vec::new(), false)
        };
        let (reasoning_activity, reasoning_changed) = if include_reasoning_activity {
            inner.reasoning_activity_since(filter, after, cursor)
        } else {
            (Vec::new(), false)
        };
        let attempt_ends = if include_text {
            inner
                .attempt_ends
                .iter()
                .filter(|end| {
                    end.seq > after
                        && end.seq <= cursor
                        && (filter.is_empty() || filter.contains(&end.thread_id))
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        Some(Poll::Ready {
            changes,
            notices,
            history_notices: Box::new(history_notices),
            more,
            cursor,
            text,
            reply_declared,
            reasoning_activity,
            reasoning_changed,
            recovery_transitions,
            shell_placement_changes,
            config_changed: mark(inner.config_changed_seq),
            index_changed: mark(inner.index_changed_seq),
            retention_changed: mark(inner.retention_changed_seq),
            output,
            attempt_ends,
        })
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl ChangeClock {
    pub(crate) fn standalone() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self::new(Wakes::default()))
    }
    pub(super) fn observe_accepted_receive(
        &self,
        thread: String,
    ) -> tokio::sync::oneshot::Receiver<()> {
        let (accepted, observed) = tokio::sync::oneshot::channel();
        assert!(
            self.receive_observers
                .lock()
                .unwrap()
                .insert(thread, accepted)
                .is_none()
        );
        observed
    }
    pub(crate) async fn await_index_mark(&self, seen: &mut u64) {
        let subscription = self.wakes.subscribe([Key::Marks]);
        loop {
            let wake = subscription.notify.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            if self.take_mark(Mark::Index, seen) {
                return;
            }
            wake.await;
        }
    }

    /// Whether `mark` is newer than `seen`, read as an events.wait caller would;
    /// `seen` moves to the head.
    pub(crate) fn take_mark(&self, mark: Mark, seen: &mut u64) -> bool {
        let mut found = false;
        loop {
            let Some(Poll::Ready {
                config_changed,
                index_changed,
                retention_changed,
                more,
                cursor,
                ..
            }) = self.poll(*seen, &[], false, false, false)
            else {
                panic!("a test cursor stays inside the retained clock");
            };
            found |= match mark {
                Mark::Config => config_changed,
                Mark::Index => index_changed,
                Mark::Retention => retention_changed,
            };
            *seen = cursor;
            if !more {
                return found;
            }
        }
    }
}

fn matches_thread(filter: &[String], thread: &str) -> bool {
    filter.is_empty() || filter.iter().any(|key| key == thread)
}

fn limit_page(cursor: &mut u64, more: &mut bool, seqs: impl Iterator<Item = u64>) {
    let mut tail = seqs.skip(MAX_EVENT_CHANGES - 1);
    if let Some(last) = tail.next()
        && tail.next().is_some()
    {
        *cursor = last;
        *more = true;
    }
}

type OutputMark = (String, String, String);

impl Inner {
    fn cursor_in_range(&self, after: u64) -> bool {
        after <= self.seq
    }

    fn cursor_expired(&self, after: u64, text: bool) -> bool {
        after < self.floor || (text && after < self.attempt_end_floor)
    }

    // Only marks that can narrow the page contribute to this edition. Volatile
    // text and unrelated attempt dispositions need not restart page selection.
    fn page_edition(&self, output: bool) -> u64 {
        self.by_seq
            .last_key_value()
            .map_or(0, |(seq, _)| *seq)
            .max(self.recovery.back().map_or(0, |event| event.seq))
            .max(self.shell_placement.back().map_or(0, |event| event.seq))
            .max(if output {
                self.output_by_seq
                    .last_key_value()
                    .map_or(0, |(seq, _)| *seq)
            } else {
                0
            })
    }

    fn history_scope_intact(&self, cap: usize, thread: &str, after: u64, text: bool) -> bool {
        let evicted = if self.by_thread.len() == cap && !self.by_thread.contains_key(thread) {
            self.by_seq.first_key_value().map_or(0, |(seq, _)| *seq)
        } else {
            0
        };
        !self.cursor_expired(after, text) && after >= self.history_floor(thread).max(evicted)
    }

    fn admits_history(
        &self,
        cap: usize,
        thread: &str,
        after: u64,
        text: bool,
        filter: &[String],
        output: bool,
    ) -> bool {
        if !self.history_scope_intact(cap, thread, after, text) || !matches_thread(filter, thread) {
            return false;
        }
        // The selected mark is newest and its previous mark was already seen.
        // If there is room in the Thread lane, any earlier lane cutoff can
        // still exclude it. Apply the delivery cutoff to the existing marks.
        let next = self.seq + 1;
        self.page_cutoff(after, filter, output, Some(next)).0 == next
    }

    fn thread_marks<'a>(
        &'a self,
        after: u64,
        upto: u64,
        filter: &'a [String],
    ) -> impl Iterator<Item = (&'a u64, &'a String)> {
        self.by_seq
            .range((
                std::ops::Bound::Excluded(after),
                std::ops::Bound::Included(upto),
            ))
            .filter(move |(_, thread)| matches_thread(filter, thread))
    }

    fn recovery_marks<'a>(
        &'a self,
        after: u64,
        upto: u64,
        filter: &'a [String],
    ) -> impl Iterator<Item = &'a EventRecoveryTransition> {
        self.recovery.iter().filter(move |event| {
            event.seq > after && event.seq <= upto && matches_thread(filter, &event.thread_id)
        })
    }

    fn output_marks<'a>(
        &'a self,
        after: u64,
        upto: u64,
        filter: &'a [String],
    ) -> impl Iterator<Item = (&'a u64, &'a OutputMark)> {
        self.output_by_seq
            .range((
                std::ops::Bound::Excluded(after),
                std::ops::Bound::Included(upto),
            ))
            .filter(move |(_, (thread, _, _))| matches_thread(filter, thread))
    }

    fn placement_marks<'a>(
        &'a self,
        after: u64,
        upto: u64,
        filter: &'a [String],
    ) -> impl Iterator<Item = &'a EventShellPlacementChange> {
        self.shell_placement.iter().filter(move |event| {
            event.seq > after && event.seq <= upto && matches_thread(filter, &event.thread_id)
        })
    }

    // Preview the page without exposing speculative marks or holding the
    // clock during SQL. Requalify against the real marks before publication.
    fn proposed_summary_page(
        &self,
        cap: usize,
        scope: &SummaryScope,
        changed: &[&str],
        changed_keys: &std::collections::HashSet<&str>,
        recovery: Option<usize>,
    ) -> Vec<usize> {
        let SummaryScope {
            after,
            text,
            filter,
            output,
        } = scope;
        let (after, text, output) = (*after, *text, *output);
        if self.cursor_expired(after, text) || changed.len() > cap {
            return Vec::new();
        }
        let old = self
            .by_seq
            .iter()
            .filter(|(_, key)| !changed_keys.contains(key.as_str()));
        let new = changed
            .iter()
            .filter(|key| !self.by_thread.contains_key(**key))
            .count();
        let evict = (self.by_thread.len() + new).saturating_sub(cap);
        let floor = old.clone().take(evict).last().map_or(0, |(seq, _)| *seq);
        if after < floor
            || (recovery.is_some()
                && self.recovery.len() >= cap
                && self.recovery.front().is_some_and(|event| after < event.seq))
        {
            return Vec::new();
        }
        let proposed = || {
            changed
                .iter()
                .enumerate()
                .filter(|(_, key)| matches_thread(filter, key))
                .map(|(offset, _)| (offset, self.seq + offset as u64 + 1))
        };
        let (cutoff, _) = self.page_cutoff_with(
            after,
            filter,
            output,
            self.seq + changed.len() as u64,
            old.skip(evict)
                .filter(|(seq, key)| **seq > after && matches_thread(filter, key))
                .map(|(seq, _)| *seq)
                .chain(proposed().map(|(_, seq)| seq)),
            recovery
                .filter(|offset| matches_thread(filter, changed[*offset]))
                .map(|offset| self.seq + offset as u64 + 1),
        );
        proposed()
            .take_while(|(_, seq)| *seq <= cutoff)
            .map(|(offset, _)| offset)
            .collect()
    }

    // Only the notice can carry the superseded mark's proof. Do not let a
    // normal page fence pass that mark while leaving its notice behind.
    fn splits_ordered_fact(
        &self,
        cutoff: u64,
        filter: &[String],
        is_split: impl Fn(&str) -> bool,
    ) -> bool {
        cutoff < self.seq
            && self
                .thread_marks(cutoff, self.seq, filter)
                .any(|(_, key)| is_split(key))
    }

    fn splits_page_fact(
        &self,
        after: u64,
        cutoff: u64,
        filter: &[String],
        history_filter: &[String],
    ) -> bool {
        self.splits_ordered_fact(cutoff, filter, |key| {
            self.active_before_notice
                .get(key)
                .is_some_and(|&prior| after < prior && prior <= cutoff)
                || self
                    .ordinary_facts
                    .get(key)
                    .is_some_and(|&at| after < at && at <= cutoff)
                || (history_filter.iter().any(|id| id == key)
                    && self
                        .history_facts
                        .get(key)
                        .is_some_and(|fact| fact.split(after, cutoff)))
                || (history_filter.iter().any(|id| id == key)
                    && self
                        .pending_hold_facts
                        .get(key)
                        .is_some_and(|fact| fact.split(after, cutoff)))
        })
    }

    fn admitted_page_cutoff(&self, scope: &SummaryScope) -> Option<u64> {
        if self.cursor_expired(scope.after, scope.text) {
            return None;
        }
        let (cutoff, _) = self.page_cutoff(scope.after, &scope.filter, scope.output, None);
        (!self.splits_page_fact(scope.after, cutoff, &scope.filter, &[])).then_some(cutoff)
    }

    fn summary_marks<'a>(&'a self, scope: &'a SummaryScope, cutoff: u64) -> HashMap<&'a str, u64> {
        let SummaryScope { after, filter, .. } = scope;
        self.thread_marks(*after, cutoff, filter)
            .filter_map(|(seq, thread)| {
                let relevant = self.active_before_notice.get(thread).unwrap_or(seq);
                (*relevant > *after).then_some((thread.as_str(), *relevant))
            })
            .collect()
    }

    fn page_cutoff(
        &self,
        after: u64,
        filter: &[String],
        output: bool,
        append: Option<u64>,
    ) -> (u64, bool) {
        let head = append.unwrap_or(self.seq);
        self.page_cutoff_with(
            after,
            filter,
            output,
            head,
            self.thread_marks(after, head, filter)
                .map(|(seq, _)| *seq)
                .chain(append),
            None,
        )
    }

    fn page_cutoff_with(
        &self,
        after: u64,
        filter: &[String],
        output: bool,
        mut cutoff: u64,
        thread_marks: impl Iterator<Item = u64>,
        recovery: Option<u64>,
    ) -> (u64, bool) {
        let mut more = false;
        limit_page(&mut cutoff, &mut more, thread_marks);
        let upto = cutoff;
        limit_page(
            &mut cutoff,
            &mut more,
            self.recovery_marks(after, upto, filter)
                .map(|event| event.seq)
                .chain(recovery.filter(|seq| *seq <= upto)),
        );
        if output {
            let upto = cutoff;
            limit_page(
                &mut cutoff,
                &mut more,
                self.output_marks(after, upto, filter).map(|(seq, _)| *seq),
            );
        }
        let upto = cutoff;
        limit_page(
            &mut cutoff,
            &mut more,
            self.placement_marks(after, upto, filter)
                .map(|event| event.seq),
        );
        (cutoff, more)
    }

    fn reasoning_activity_since(
        &self,
        filter: &[String],
        after: u64,
        upto: u64,
    ) -> (Vec<EventReasoningActivity>, bool) {
        let now = std::time::Instant::now();
        let changed = self.reasoning_activity.iter().any(|(thread, activity)| {
            (filter.is_empty() || filter.iter().any(|wanted| wanted == thread))
                && activity.sequence > after
                && activity.sequence <= upto
        });
        let mut items: Vec<_> = self
            .reasoning_activity
            .iter()
            .filter(|(thread, activity)| {
                (filter.is_empty() || filter.iter().any(|wanted| wanted == *thread))
                    && activity.sequence <= upto
            })
            .map(|(thread, activity)| EventReasoningActivity {
                thread_id: thread.clone(),
                attempt_id: activity.attempt.clone(),
                elapsed_ms: now
                    .saturating_duration_since(activity.started)
                    .as_millis()
                    .min(u64::MAX as u128) as u64,
                received_bytes: activity.received_bytes,
            })
            .collect();
        items.sort_by(|a, b| a.thread_id.cmp(&b.thread_id));
        (items, changed)
    }

    /// Every live attempt in the filter with its text in `(after, upto]`. Adjacent
    /// deltas of one kind merge; a listed attempt with no text is still live.
    fn live_text(&self, after: u64, upto: u64, filter: &[String]) -> (Vec<EventLiveText>, bool) {
        let mut attempts = Vec::new();
        let mut declaration_changed = false;
        let now = std::time::Instant::now();
        for (thread, entry) in &self.text {
            let permit = self
                .replies
                .get(thread)
                .filter(|permit| permit.attempt == entry.attempt && permit.admitted_seq <= upto);
            let source = self
                .replies
                .get(thread)
                .filter(|reply| reply.attempt == entry.attempt);
            let declared = permit.is_some_and(|permit| {
                permit.placement.is_some()
                    && (permit.admitted_seq > after
                        || (after < permit.placement_seq && permit.placement_seq <= upto))
            });
            // A declaration, retained delta or gap can outlive intake. A
            // receive-only item qualifies only while this attempt has intake.
            if !declared && entry.deltas.is_empty() && entry.floor == 0 {
                let receiving = entry.last_receive.is_some()
                    && self
                        .reasoning_activity
                        .get(thread)
                        .is_some_and(|active| active.attempt == entry.attempt);
                if !receiving {
                    continue;
                }
            }

            if !filter.is_empty() && !filter.iter().any(|wanted| wanted == thread) {
                continue;
            }
            declaration_changed |= declared;
            let mut deltas: Vec<EventTextDelta> = Vec::new();
            let start = entry.deltas.partition_point(|delta| delta.seq <= after);
            for delta in entry.deltas.range(start..) {
                if delta.seq > upto {
                    break;
                }
                if delta.reasoning {
                    continue;
                }
                match deltas.last_mut() {
                    Some(last) if last.reasoning == delta.reasoning => {
                        last.text.push_str(delta.text.get(source));
                    }
                    _ => deltas.push(EventTextDelta {
                        offset: delta.offset,
                        reasoning: delta.reasoning,
                        text: delta.text.get(source).to_owned(),
                    }),
                }
            }
            attempts.push(EventLiveText {
                thread_id: thread.clone(),
                attempt_id: entry.attempt.clone(),
                reply_id: permit.map(|permit| permit.id.clone()),
                position_superseded: permit.is_some_and(|permit| permit.placement_seq > upto),
                position: permit
                    .filter(|permit| permit.placement_seq <= upto)
                    .and_then(|permit| permit.placement.as_ref())
                    .map(|(position, _)| position.clone()),
                input_through_node_id: entry.input_through_node_id.clone(),
                input_operation_id: entry.input_operation_id.clone(),
                receive_age_ms: entry.last_receive.map(|at| {
                    now.saturating_duration_since(at)
                        .as_millis()
                        .min(u64::MAX as u128) as u64
                }),
                gap: after < entry.floor,
                deltas,
            });
        }
        attempts.sort_by(|a, b| a.thread_id.cmp(&b.thread_id));
        (attempts, declaration_changed)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn ready(poll: Option<Poll>) -> (Vec<(String, u64)>, bool, u64) {
        match poll {
            Some(Poll::Ready {
                changes,
                more,
                cursor,
                ..
            }) => (changes, more, cursor),
            _ => panic!("expected ready"),
        }
    }

    #[test]
    fn older_page_declares_a_textless_reply_without_the_rewritten_position() {
        use crate::history;
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute(
            "INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/fixture','/fixture/AGENTS.md','fixture','model','now')",
            [],
        ).unwrap();
        let setup = db.transaction().unwrap();
        history::append_node(
            &setup,
            "thread",
            "input",
            None,
            "message",
            &serde_json::json!({"role":"user","content":"hello"}),
            "now",
        )
        .unwrap();
        setup.commit().unwrap();
        let clock = ChangeClock::new(Wakes::default());
        let position = history::next_reply_position(&db, "thread", 0).unwrap();
        clock.reserve_positioned_reply(
            "thread",
            "run",
            "turn",
            "attempt",
            "reply".into(),
            Some((position.clone(), 0)),
        );
        for i in 0..=MAX_EVENT_CHANGES {
            clock.record(&format!("change-{i}"));
        }
        let rewrite = db.transaction().unwrap();
        history::select_path(&rewrite, "thread", position.revision, &[], "later").unwrap();
        ChangeClock::commit_selected_path(Some(&clock), rewrite, "thread").unwrap();
        let replacement = history::next_reply_position(&db, "thread", 0).unwrap();
        assert!(replacement.revision > position.revision);
        assert!(replacement.ordinal < position.ordinal);
        let Some(Poll::Ready {
            text,
            more: true,
            cursor,
            ..
        }) = clock.poll(0, &[], true, false, false)
        else {
            panic!("expected a bounded page");
        };
        let [frame] = text.as_slice() else {
            panic!("expected one declaration");
        };
        assert_eq!(frame.reply_id.as_deref(), Some("reply"));
        assert!(frame.receive_age_ms.is_none());
        assert!(frame.position_superseded && frame.position.is_none() && frame.deltas.is_empty());
        let Some(Poll::Ready { text, .. }) = clock.poll(cursor, &[], true, false, false) else {
            panic!("expected placement update");
        };
        let [frame] = text.as_slice() else {
            panic!("expected one updated declaration");
        };
        assert_eq!(frame.reply_id.as_deref(), Some("reply"));
        assert!(!frame.position_superseded);
        assert_eq!(frame.position.as_ref(), Some(&replacement));
    }

    #[test]
    fn declaration_budget_does_not_affect_saved_identity_or_exact_retirement() {
        use shellboy_protocol::history_reply::ReplyPosition;
        let clock = ChangeClock::new(Wakes::default());
        for n in 0..=MAX_LIVE_TEXT_ATTEMPTS {
            clock.reserve_positioned_reply(
                &n.to_string(),
                "run",
                "turn",
                "attempt",
                format!("reply-{n}"),
                Some((
                    ReplyPosition {
                        revision: 1,
                        ordinal: 0,
                    },
                    0,
                )),
            );
        }
        let extra = MAX_LIVE_TEXT_ATTEMPTS.to_string();
        assert_eq!(
            clock.reserved_reply(&extra, "attempt"),
            Some(format!("reply-{extra}"))
        );
        let Some(Poll::Ready { text, cursor, .. }) = clock.poll(0, &[], true, false, false) else {
            panic!("live page");
        };
        assert_eq!(text.len(), MAX_LIVE_TEXT_ATTEMPTS);
        assert!(!text.iter().any(|frame| frame.thread_id == extra));
        clock.retire_turn_reply("0", "turn");
        clock.settle_reply("0", "attempt", EventAttemptOutcome::NotAdopted, None);
        let Some(Poll::Ready { attempt_ends, .. }) =
            clock.poll(cursor, &["0".into()], true, false, false)
        else {
            panic!("terminal page");
        };
        assert_eq!(attempt_ends.len(), 1);
        assert_eq!(attempt_ends[0].reply_id.as_deref(), Some("reply-0"));
    }

    #[test]
    fn attempt_ends_page_in_clock_order_and_overflow_requires_resync() {
        let clock = ChangeClock::new(Wakes::default());
        for n in 0..MAX_EVENT_CHANGES {
            clock.record(&format!("hint-{n}"));
        }
        clock.record_attempt_end("t", "first", EventAttemptOutcome::Adopted, None);
        clock.record("next-page");
        clock.record_attempt_end("t", "second", EventAttemptOutcome::NotAdopted, None);
        let Some(Poll::Ready {
            cursor,
            more: true,
            attempt_ends,
            ..
        }) = clock.poll(0, &[], true, false, false)
        else {
            panic!("first page");
        };
        assert!(attempt_ends.is_empty());
        let Some(Poll::Ready { attempt_ends, .. }) =
            clock.poll(cursor, &["t".into()], true, false, false)
        else {
            panic!("second page");
        };
        assert_eq!(
            attempt_ends
                .iter()
                .map(|end| end.attempt_id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(attempt_ends[0].seq < attempt_ends[1].seq);
        for n in 0..MAX_ATTEMPT_ENDS {
            clock.record_attempt_end(
                "t",
                &format!("a-{n}"),
                EventAttemptOutcome::NotAdopted,
                None,
            );
        }
        assert!(matches!(
            clock.poll(cursor, &[], true, false, false),
            Some(Poll::Resync { .. })
        ));
        assert!(matches!(
            clock.poll(cursor, &[], false, false, false),
            Some(Poll::Ready { .. })
        ));
    }

    #[test]
    fn index_and_retention_marks_are_independent_and_ignore_the_thread_filter() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record_mark(Mark::Index);
        clock.record("t");
        let Some(Poll::Ready {
            index_changed,
            retention_changed,
            config_changed,
            cursor,
            ..
        }) = clock.poll(0, &["other".into()], false, false, false)
        else {
            panic!("expected ready");
        };
        assert!(index_changed && !retention_changed && !config_changed);
        clock.record_mark(Mark::Retention);
        let Some(Poll::Ready {
            index_changed,
            retention_changed,
            ..
        }) = clock.poll(cursor, &[], false, false, false)
        else {
            panic!("expected ready");
        };
        assert!(!index_changed && retention_changed);
        let mut seen = 0;
        assert!(clock.take_mark(Mark::Retention, &mut seen));
        assert!(!clock.take_mark(Mark::Retention, &mut seen));
        assert!(!clock.take_mark(Mark::Index, &mut seen));
    }

    #[test]
    fn output_at_the_head_is_empty_until_the_next_commit() {
        let clock = ChangeClock::new(Wakes::default());
        let (head, _, _) = clock.snapshot(&[], false, false);
        assert!(matches!(clock.poll(head, &[], false, false, true),
            Some(Poll::Ready { output, .. }) if output.is_empty()));
        clock.record_output("t", "x", "2026-11-27T00:00:00Z");
        assert!(matches!(clock.poll(head, &[], false, false, true),
            Some(Poll::Ready { output, .. }) if output.len() == 1 && output[0].execution_id == "x"));
    }

    #[test]
    fn output_entries_coalesce_per_execution_page_with_changes_and_honour_the_filter() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record_output("t", "x", "2026-11-27T00:00:00Z");
        clock.record_output("u", "y", "2026-11-27T00:00:00Z");
        clock.record_output("t", "x", "2026-11-27T00:00:01Z");
        let Some(Poll::Ready { output, .. }) = clock.poll(0, &[], false, false, false) else {
            panic!("expected ready");
        };
        assert!(output.is_empty(), "absent unless asked");
        let Some(Poll::Ready { output, cursor, .. }) = clock.poll(0, &[], false, false, true)
        else {
            panic!("expected ready");
        };
        let ids: Vec<_> = output.iter().map(|o| o.execution_id.as_str()).collect();
        assert_eq!(ids, ["y", "x"]);
        assert!(output[0].seq < output[1].seq);
        assert_eq!(
            output[1].output_at, "2026-11-27T00:00:01Z",
            "the latest batch's saved time"
        );
        let Some(Poll::Ready { output, .. }) = clock.poll(0, &["t".into()], false, false, true)
        else {
            panic!("expected ready");
        };
        assert_eq!(output.len(), 1);
        assert_eq!(
            (
                output[0].thread_id.as_str(),
                output[0].execution_id.as_str()
            ),
            ("t", "x")
        );
        for n in 0..=MAX_EVENT_CHANGES {
            clock.record_output("t", &format!("e{n}"), "2026-11-27T00:00:00Z");
        }
        clock.record("after-output");
        let Some(Poll::Ready {
            output,
            changes,
            more: true,
            cursor: page,
            ..
        }) = clock.poll(cursor, &[], false, false, true)
        else {
            panic!("a full output page has more");
        };
        assert_eq!(output.len(), MAX_EVENT_CHANGES);
        assert_eq!(page, output.last().unwrap().seq);
        assert!(changes.is_empty(), "a later change waits for its page");
        let Some(Poll::Ready {
            output,
            changes,
            more: false,
            ..
        }) = clock.poll(page, &[], false, false, true)
        else {
            panic!("second page");
        };
        assert_eq!(output.len(), 1);
        assert_eq!(changes.len(), 1);
    }

    #[test]
    fn output_eviction_raises_the_shared_floor() {
        let clock = ChangeClock::with_capacity(2);
        clock.record_output("t", "a", "2026-11-27T00:00:00Z");
        let cursor = 1;
        clock.record_output("t", "b", "2026-11-27T00:00:00Z");
        clock.record_output("t", "c", "2026-11-27T00:00:00Z");
        assert!(matches!(
            clock.poll(0, &[], false, false, true),
            Some(Poll::Resync { .. })
        ));
        let Some(Poll::Ready { output, .. }) = clock.poll(cursor, &[], false, false, true) else {
            panic!("a cursor at the evicted entry missed nothing");
        };
        assert_eq!(output.len(), 2);
    }

    #[test]
    fn orders_by_sequence_and_merges_repeated_changes() {
        let clock = ChangeClock::new(Wakes::default());
        for id in ["a", "b", "a", "a", "c"] {
            clock.record(id);
        }
        let (changes, more, cursor) = ready(clock.poll(0, &[], false, false, false));
        assert_eq!(
            changes,
            vec![("b".into(), 2), ("a".into(), 4), ("c".into(), 5)]
        );
        assert!(!more);
        assert_eq!(cursor, 5);
        let (changes, _, _) = ready(clock.poll(2, &[], false, false, false));
        assert_eq!(changes.len(), 2);
        let (none, _, cursor) = ready(clock.poll(5, &[], false, false, false));
        assert!(none.is_empty());
        assert_eq!(cursor, 5);
    }

    #[test]
    fn config_change_hint_is_coalesced_and_visible_to_each_independent_cursor() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record("thread");
        let older = 0;
        let newer = 1;
        clock.record_config_changed();
        clock.record_config_changed();

        for after in [older, newer] {
            let Some(Poll::Ready { config_changed, .. }) =
                clock.poll(after, &[], false, false, false)
            else {
                panic!("expected ready");
            };
            assert!(
                config_changed,
                "cursor {after} must independently see the mark"
            );
        }
        let Some(Poll::Ready { config_changed, .. }) = clock.poll(3, &[], false, false, false)
        else {
            panic!("expected ready");
        };
        assert!(!config_changed, "a cursor after the mark must not see it");
    }

    #[test]
    fn filter_limits_changes_but_cursor_still_reaches_head() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record("a");
        clock.record("b");
        let (changes, _, cursor) = ready(clock.poll(0, &["b".into()], false, false, false));
        assert_eq!(changes, vec![("b".into(), 2)]);
        assert_eq!(cursor, 2);
        let (changes, _, cursor) = ready(clock.poll(0, &["zzz".into()], false, false, false));
        assert!(changes.is_empty());
        assert_eq!(cursor, 2);
    }

    #[test]
    fn page_of_sixty_four_reports_more_and_resumes_without_a_gap() {
        let clock = ChangeClock::new(Wakes::default());
        for i in 0..100 {
            clock.record(&format!("t{i}"));
        }
        let (first, more, cursor) = ready(clock.poll(0, &[], false, false, false));
        assert_eq!(first.len(), MAX_EVENT_CHANGES);
        assert!(more);
        assert_eq!(cursor, 64);
        let (rest, more, cursor) = ready(clock.poll(cursor, &[], false, false, false));
        assert_eq!(rest.len(), 36);
        assert!(!more);
        assert_eq!(cursor, 100);
        assert_eq!(rest[0].0, "t64");
    }

    #[test]
    fn eviction_raises_floor_and_demands_resync_only_below_it() {
        let clock = ChangeClock::with_capacity(3);
        for id in ["a", "b", "c", "d"] {
            clock.record(id);
        }
        // "a" (seq 1) was evicted: a reader at 0 may have missed it.
        assert!(matches!(
            clock.poll(0, &[], false, false, false),
            Some(Poll::Resync { head: 4, .. })
        ));
        // A reader at the floor has already seen everything evicted.
        let (changes, _, _) = ready(clock.poll(1, &[], false, false, false));
        assert_eq!(changes.len(), 3);
        assert!(clock.lock().by_thread.len() <= 3);
    }

    #[test]
    fn repeated_changes_to_one_thread_never_evict() {
        let clock = ChangeClock::with_capacity(2);
        for _ in 0..10_000 {
            clock.record("a");
        }
        clock.record("b");
        let (changes, _, _) = ready(clock.poll(0, &[], false, false, false));
        assert_eq!(changes.len(), 2);
    }

    fn text_poll(clock: &ChangeClock, after: u64, filter: &[String]) -> (Vec<EventLiveText>, u64) {
        match clock.poll(after, filter, true, false, false) {
            Some(Poll::Ready { text, cursor, .. }) => (text, cursor),
            _ => panic!("expected ready"),
        }
    }
    fn charged(clock: &ChangeClock, thread: &str) -> usize {
        clock.lock().text[thread].charged
    }

    #[test]
    fn text_shares_the_sequence_without_becoming_a_change() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record("t");
        clock.record_text("t", "a1", 0, "he", false);
        clock.record_text("t", "a1", 2, "llo", false);
        clock.record_text("t", "a1", 5, "hm", true);
        clock.record_text("t", "a1", 7, "m", true);
        clock.record_text("t", "a1", 8, "m", true);
        clock.record_text("t", "a1", 9, "!", false);
        clock.record_text("t", "a1", 10, "", false);
        // Plain poll: no text, one change, cursor past the text.
        let (changes, _, cursor) = ready(clock.poll(1, &[], false, false, false));
        assert!(changes.is_empty());
        assert_eq!(cursor, 7);
        // From seq 2 on: answer text merges; reasoning is excluded but offsets stay global.
        let (text, _) = text_poll(&clock, 1, &[]);
        let deltas = &text[0].deltas;
        assert_eq!(text[0].attempt_id, "a1");
        assert!(!text[0].gap);
        assert_eq!(
            deltas
                .iter()
                .map(|d| (d.offset, d.reasoning, d.text.as_str()))
                .collect::<Vec<_>>(),
            [(0, false, "hello!")]
        );
        let (text, cursor) = text_poll(&clock, 6, &[]);
        assert_eq!(
            text[0]
                .deltas
                .iter()
                .map(|d| (d.offset, d.reasoning, d.text.as_str()))
                .collect::<Vec<_>>(),
            [(9, false, "!")]
        );
        assert_eq!(cursor, 7);
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies exact samples to the receive-age observation without using speed as a success criterion"
    )]
    fn receive_age_tracks_keepalives_without_text_or_retired_attempts() {
        let clock = ChangeClock::new(Wakes::default());
        let first = clock.live_text_guard("selected", "first");
        let baseline = clock.snapshot(&[], true, false).0;
        let now = crate::test_clock::std_now();
        first.received(now - std::time::Duration::from_secs(30));
        first.received(now - std::time::Duration::from_secs(5));
        let Some(Poll::Ready { text, cursor, .. }) =
            clock.poll(baseline, &["selected".into()], true, false, false)
        else {
            panic!("expected a receive update")
        };
        assert_eq!(cursor, baseline);
        assert_eq!(text[0].attempt_id, "first");
        assert!(text[0].deltas.is_empty());
        assert!(text[0].receive_age_ms.unwrap() >= 5_000);
        let (hidden, _) = text_poll(&clock, baseline, &["other".into()]);
        assert!(hidden.is_empty());
        let second = clock.live_text_guard("selected", "second");
        first.received(now);
        let (retired, _) = text_poll(&clock, cursor, &["selected".into()]);
        assert!(retired.is_empty());
        second.received(now);
        let (current, _) = text_poll(&clock, cursor, &["selected".into()]);
        assert_eq!(current[0].attempt_id, "second");
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies exact samples to the receive-age observation without using speed as a success criterion"
    )]
    fn receive_only_item_requires_open_intake_even_with_a_reply_permit() {
        let clock = ChangeClock::new(Wakes::default());
        clock.reserve_reply("thread", "run", "turn", "attempt", "reply".into());
        let producer = clock.live_text_guard("thread", "attempt");
        producer.received(crate::test_clock::std_now());
        assert_eq!(clock.snapshot(&[], true, false).1.len(), 1);

        drop(producer);
        assert!(clock.snapshot(&[], true, false).1.is_empty());
    }

    #[test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies exact samples to the receive-age observation without using speed as a success criterion"
    )]
    fn retained_text_keeps_its_receive_age_after_intake_closes() {
        let clock = ChangeClock::new(Wakes::default());
        clock.reserve_reply("thread", "run", "turn", "attempt", "reply".into());
        let producer = clock.live_text_guard("thread", "attempt");
        let received = crate::test_clock::std_now() - std::time::Duration::from_secs(30);
        producer.received(received);
        assert!(producer.record(0, "reply", false));
        drop(producer);

        let (_, text, activity) = clock.snapshot(&[], true, true);
        assert!(activity.is_empty());
        let [frame] = text.as_slice() else {
            panic!("expected retained text after intake closed");
        };
        assert_eq!(frame.attempt_id, "attempt");
        assert_eq!(frame.deltas[0].text, "reply");
        assert!(frame.receive_age_ms.unwrap() >= 30_000);

        clock.settle_reply("thread", "attempt", EventAttemptOutcome::NotAdopted, None);
        assert!(clock.snapshot(&[], true, true).1.is_empty());
    }

    #[test]
    fn recovery_transitions_page_without_coalescing_or_replay() {
        let clock = ChangeClock::with_capacity(MAX_EVENT_CHANGES * 2);
        for _ in 0..MAX_EVENT_CHANGES + 1 {
            clock.record_change("recovering", true);
        }
        clock.record("recovering");
        let Some(Poll::Ready {
            changes,
            more,
            cursor,
            recovery_transitions,
            ..
        }) = clock.poll(0, &[], false, false, false)
        else {
            panic!("expected first recovery page")
        };
        assert!(more);
        assert!(changes.is_empty());
        assert_eq!(recovery_transitions.len(), MAX_EVENT_CHANGES);
        assert_eq!(recovery_transitions.last().unwrap().seq, cursor);
        let Some(Poll::Ready {
            changes,
            more,
            cursor,
            recovery_transitions,
            ..
        }) = clock.poll(cursor, &[], false, false, false)
        else {
            panic!("expected final recovery page")
        };
        assert!(!more);
        assert_eq!(changes.len(), 1);
        assert_eq!(recovery_transitions.len(), 1);
        assert!(recovery_transitions[0].seq < cursor);
        assert!(
            matches!(clock.poll(cursor, &[], false, false, false), Some(Poll::Ready { recovery_transitions, .. }) if recovery_transitions.is_empty())
        );
        let narrow = ChangeClock::with_capacity(1);
        narrow.record_change("recovering", true);
        narrow.record_change("recovering", true);
        assert!(matches!(
            narrow.poll(0, &[], false, false, false),
            Some(Poll::Resync { .. })
        ));
    }

    #[test]
    fn shell_placement_hints_survive_coalesced_thread_changes_and_page() {
        let clock = ChangeClock::with_capacity(MAX_EVENT_CHANGES + 1);
        let thread = ["selected".into()];
        for n in 0..=MAX_EVENT_CHANGES {
            clock.record_shell_placement("selected", &format!("execution-{n}"));
        }
        clock.record("selected");
        let mut after = 0;
        let mut ids = Vec::new();
        loop {
            let Some(Poll::Ready {
                cursor,
                more,
                shell_placement_changes,
                ..
            }) = clock.poll(after, &thread, false, false, false)
            else {
                panic!("expected placements")
            };
            assert!(shell_placement_changes.len() <= MAX_EVENT_CHANGES);
            assert!(cursor > after);
            ids.extend(
                shell_placement_changes
                    .into_iter()
                    .map(|hint| hint.execution_id),
            );
            after = cursor;
            if !more {
                break;
            }
        }
        assert_eq!(
            ids,
            (0..=MAX_EVENT_CHANGES)
                .map(|n| format!("execution-{n}"))
                .collect::<Vec<_>>()
        );
        clock.record_shell_placement("selected", "new-execution");
        assert!(matches!(
            clock.poll(0, &thread, false, false, false),
            Some(Poll::Resync { .. })
        ));
    }

    #[test]
    fn reasoning_activity_reports_attempt_start_elapsed_and_observed_bytes_only() {
        let clock = ChangeClock::new(Wakes::default());
        let guard = clock.live_text_guard("thread", "attempt");
        let Some(Poll::Ready {
            cursor: start_cursor,
            reasoning_activity,
            reasoning_changed,
            ..
        }) = clock.poll(0, &[], false, true, false)
        else {
            panic!("expected start");
        };
        assert!(reasoning_changed);
        assert_eq!(reasoning_activity.len(), 1);
        assert_eq!(reasoning_activity[0].attempt_id, "attempt");
        assert_eq!(reasoning_activity[0].received_bytes, None);
        let wire = serde_json::to_value(&reasoning_activity[0]).unwrap();
        assert!(wire.get("received_bytes").is_none());
        assert!(wire.get("text").is_none());
        assert!(wire.get("elapsed_ms").is_some());

        // Counts received UTF-8 reasoning bytes, not tokens or retained preview bytes.
        clock.record_text("thread", "attempt", 0, "秘密", true);
        let Some(Poll::Ready {
            reasoning_activity,
            reasoning_changed,
            ..
        }) = clock.poll(start_cursor, &[], false, true, false)
        else {
            panic!("expected reasoning delta");
        };
        assert!(reasoning_changed);
        assert_eq!(
            reasoning_activity[0].received_bytes,
            Some("秘密".len() as u64)
        );
        assert!(
            clock
                .poll(0, &["other".into()], false, true, false)
                .is_some_and(|poll| match poll {
                    Poll::Ready {
                        reasoning_activity, ..
                    } => reasoning_activity.is_empty(),
                    _ => false,
                })
        );
        drop(guard);
        assert!(
            clock
                .poll(start_cursor, &[], false, true, false)
                .is_some_and(|poll| match poll {
                    Poll::Ready {
                        reasoning_activity, ..
                    } => reasoning_activity.is_empty(),
                    _ => false,
                })
        );
    }

    #[test]
    fn eviction_holds_the_bound_for_any_delta_size_and_reports_the_gap() {
        for size in [1, 7, 1024, MAX_ATTEMPT_TEXT_BYTES / 2] {
            let clock = ChangeClock::new(Wakes::default());
            let piece = "x".repeat(size);
            let mut offset = 0;
            for _ in 0..(4 * MAX_ATTEMPT_TEXT_BYTES / size.max(64)).max(4) {
                clock.record_text("t", "a", offset, &piece, false);
                offset += size as u64;
                assert!(charged(&clock, "t") <= MAX_ATTEMPT_TEXT_BYTES);
            }
            let (text, cursor) = text_poll(&clock, 0, &[]);
            assert!(text[0].gap, "size {size}");
            let joined: usize = text[0].deltas.iter().map(|d| d.text.len()).sum();
            assert_eq!(text[0].deltas[0].offset + joined as u64, offset);
            // Having read the tail there is no gap until more is lost.
            let (text, _) = text_poll(&clock, cursor, &[]);
            assert!(!text[0].gap);
        }
    }

    #[test]
    fn an_oversized_delta_keeps_a_whole_character_tail_and_exact_offset() {
        let clock = ChangeClock::new(Wakes::default());
        // Four-byte characters: any cut that is not on a boundary would panic.
        let text = "😀".repeat(MAX_ATTEMPT_TEXT_BYTES);
        clock.record_text("t", "a", 10, &text, false);
        assert!(charged(&clock, "t") <= MAX_ATTEMPT_TEXT_BYTES);
        let (attempts, _) = text_poll(&clock, 0, &[]);
        assert!(attempts[0].gap);
        let delta = &attempts[0].deltas[0];
        assert!(delta.text.chars().all(|c| c == '😀'));
        assert_eq!(
            delta.offset + delta.text.chars().count() as u64,
            10 + MAX_ATTEMPT_TEXT_BYTES as u64
        );
    }

    #[test]
    fn a_new_attempt_replaces_the_old_and_a_stale_guard_frees_nothing_new() {
        let clock = ChangeClock::new(Wakes::default());
        let old = clock.live_text_guard("t", "old");
        assert!(old.record(0, "abc", false));
        let current = clock.live_text_guard("t", "new");
        assert!(current.record(0, "z", false));
        drop(old);
        let (attempts, _) = text_poll(&clock, 0, &[]);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].attempt_id, "new");
        assert_eq!(attempts[0].deltas[0].offset, 0);
        assert!(!attempts[0].gap);
        drop(current);
        assert!(text_poll(&clock, 0, &[]).0.is_empty());
        assert!(clock.lock().text.is_empty());
    }

    #[test]
    fn past_the_attempt_cap_newcomers_wait_and_incumbents_keep_their_previews() {
        let clock = ChangeClock::new(Wakes::default());
        let threads = MAX_LIVE_TEXT_ATTEMPTS + 1;
        let mut at = 0;
        for round in 0..200u64 {
            for i in 0..threads {
                clock.record_text(&format!("t{i:02}"), "a", round, "x", false);
            }
            let (attempts, cursor) = text_poll(&clock, at, &[]);
            at = cursor;
            assert_eq!(attempts.len(), MAX_LIVE_TEXT_ATTEMPTS);
            let late = format!("t{MAX_LIVE_TEXT_ATTEMPTS:02}");
            assert!(!attempts.iter().any(|a| a.thread_id == late));
            // The first read joins at offset 0; every later one is continuous.
            assert!(
                attempts
                    .iter()
                    .all(|a| !a.gap && a.deltas[0].offset == round)
            );
        }
        // An ending attempt makes room: the refused one enters with an explicit gap.
        drop(clock.live_text_guard("t00", "a"));
        let late = format!("t{MAX_LIVE_TEXT_ATTEMPTS:02}");
        clock.record_text(&late, "a", 200, "y", false);
        let (attempts, _) = text_poll(&clock, at, &[]);
        let entered = attempts.iter().find(|a| a.thread_id == late).unwrap();
        assert!(entered.gap);
        assert_eq!(entered.deltas[0].offset, 200);
        assert_eq!(clock.lock().text.len(), MAX_LIVE_TEXT_ATTEMPTS);
    }

    #[test]
    fn filter_limits_text_but_the_cursor_moves_past_it() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record_text("a", "1", 0, "aa", false);
        clock.record_text("b", "2", 0, "bb", false);
        let (attempts, cursor) = text_poll(&clock, 0, &["b".into()]);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].thread_id, "b");
        assert_eq!(cursor, 2);
    }

    #[test]
    fn a_paged_change_reply_only_returns_text_up_to_its_cursor() {
        let clock = ChangeClock::new(Wakes::default());
        for i in 0..MAX_EVENT_CHANGES {
            clock.record(&format!("t{i}"));
        }
        clock.record_text("attempt-thread", "attempt", 0, "x", false);
        let text_start_seq = clock.lock().text["attempt-thread"].deltas[0].seq;
        let guard = clock.live_text_guard("attempt-thread", "attempt");
        let start_seq = clock.lock().reasoning_activity["attempt-thread"].sequence;
        clock.record_text("attempt-thread", "attempt", 1, "x", true);
        for i in 0..MAX_EVENT_CHANGES {
            clock.record(&format!("v{i}"));
        }
        for i in 0..(MAX_EVENT_CHANGES - 4) {
            clock.record(&format!("w{i}"));
        }
        clock.record("attempt-thread");
        let Some(Poll::Ready {
            changes,
            more,
            cursor,
            reasoning_activity,
            ..
        }) = clock.poll(0, &[], false, true, false)
        else {
            panic!("expected first page")
        };
        assert!(more);
        assert_eq!(changes.len(), MAX_EVENT_CHANGES);
        assert!(cursor < start_seq);
        assert_eq!(cursor, MAX_EVENT_CHANGES as u64);
        assert!(text_start_seq > 0);
        assert!(
            reasoning_activity.is_empty(),
            "future attempt leaked into first page"
        );
        let Some(Poll::Ready {
            changes,
            more,
            cursor,
            reasoning_activity,
            ..
        }) = clock.poll(cursor, &[], false, true, false)
        else {
            panic!("expected second page")
        };
        assert!(more);
        assert_eq!(changes.len(), MAX_EVENT_CHANGES);
        assert!(cursor >= start_seq);
        assert_eq!(reasoning_activity.len(), 1);
        assert_eq!(reasoning_activity[0].attempt_id, "attempt");
        drop(guard);
        let end_seq = clock.lock().seq;
        assert!(cursor < end_seq, "attempt end must be on a later page");
        let Some(Poll::Ready {
            changes,
            more,
            cursor,
            reasoning_activity,
            ..
        }) = clock.poll(cursor, &[], false, true, false)
        else {
            panic!("expected final page")
        };
        assert!(!more);
        assert!(changes.iter().any(|(_, seq)| *seq == end_seq));
        assert!(
            reasoning_activity.is_empty(),
            "ended attempt appeared before its end cursor"
        );
        assert_eq!(cursor, end_seq);
    }

    #[test]
    fn the_largest_possible_reply_fits_one_frame() {
        let clock = ChangeClock::new(Wakes::default());
        // Control characters take six JSON bytes each: the worst retained text.
        let piece = "\u{1}".repeat(MAX_ATTEMPT_TEXT_BYTES);
        let id = "i".repeat(128);
        let threads: Vec<_> = (0..MAX_LIVE_TEXT_ATTEMPTS)
            .map(|i| format!("{id}{i}"))
            .collect();
        let mut guards = Vec::new();
        for thread in &threads {
            let guard = clock.reserve_live(thread, &id);
            let (token, alive) = guard.reservation();
            clock.admit_live(
                thread,
                &id,
                &token,
                &alive,
                None,
                Some("\u{1}".repeat(MAX_OPAQUE_TOKEN_BYTES)),
            );
            assert!(guard.record(1, &piece, false));
            guards.push(guard);
        }
        for i in 0..MAX_EVENT_CHANGES {
            clock.record(&format!("{id}{i}"));
        }
        let Some(Poll::Ready { changes, text, .. }) = clock.poll(0, &[], true, true, false) else {
            panic!("expected ready")
        };
        let reply = serde_json::to_vec(&shellboy_protocol::event_reply::EventsWaitResult {
            open_calls: None,
            open_calls_incomplete: false,
            named_request_changes: None,
            execution_change: None,
            named_request_fence: None,
            named_request_unit_cursor: None,
            status: shellboy_protocol::event_reply::EventsWaitStatus::Changed,
            change_cursor: "c".repeat(MAX_OPAQUE_TOKEN_BYTES),
            changes: changes
                .into_iter()
                .map(
                    |(thread_id, seq)| shellboy_protocol::event_reply::EventChange {
                        thread_id,
                        seq,
                        summary: None,
                        history_revision: None,
                        outputs: None,
                        history_coverage_lost: false,
                        pending_hold: None,
                        thread_facts_seq: None,
                        active: None,
                        active_unchanged: false,
                        history: None,
                    },
                )
                .collect(),
            more: false,
            config_changed: false,
            index_changed: false,
            retention_changed: false,
            live_text: Some(text),
            attempt_ends: None,
            output: None,
            recovery_transitions: vec![],
            shell_placement_changes: vec![],
            reasoning_activity: vec![],
        })
        .unwrap();
        assert!(reply.len() <= MAX_FRAME_BYTES, "{}", reply.len());
        // Largest charged state, delta records included, stays under the stated total.
        let total: usize = clock.lock().text.values().map(|t| t.charged).sum();
        assert!(total <= MAX_LIVE_TEXT_ATTEMPTS * MAX_ATTEMPT_TEXT_BYTES);
    }

    #[tokio::test]
    async fn registered_events_wait_disconnects_and_drains_without_a_receipt() {
        use crate::protocol::{Command, EventsWaitArgs, Request};
        use tokio_util::sync::CancellationToken;
        for include_text in [false, true] {
            let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
            let command = |after| {
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec![],
                    timeout_ms: 600_000,
                    include_text,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                    include_reasoning_activity: false,
                })
            };
            let baseline = control
                .request(Request::new(
                    control.store.operation_epoch.mint(),
                    command(None),
                ))
                .await;
            let at = baseline.result.unwrap()["change_cursor"]
                .as_str()
                .unwrap()
                .to_owned();
            for disconnect in [true, false] {
                assert!(control.waits.keyed.is_empty());
                let token = CancellationToken::new();
                let command = command(Some(at.clone()));
                let Command::EventsWait(args) = &command else {
                    unreachable!()
                };
                let admitted = control.observe_events_wait_admission(args.clone());
                let poll = tokio::spawn({
                    let control = control.clone();
                    let token = token.clone();
                    let request = Request::new(control.store.operation_epoch.mint(), command);
                    async move { control.request_cancellable(request, token).await }
                });
                crate::test_watchdog::watchdog("events.wait keyed registration", admitted)
                    .await
                    .unwrap()
                    .unwrap();
                let receipts: i64 = control.store.database.call(|db| Ok(db.query_row(
                    "SELECT (SELECT count(*) FROM operation_receipt)+(SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2)", crate::storage::key_range("wait.pending"), |row| row.get(0),
                )?)).await.unwrap();
                assert_eq!(receipts, 0);
                if disconnect {
                    token.cancel();
                } else {
                    control.shutdown().await.unwrap();
                }
                let response =
                    crate::test_watchdog::watchdog("registered events.wait terminates", poll)
                        .await
                        .unwrap()
                        .unwrap();
                assert!(!response.ok);
                assert!(control.waits.keyed.is_empty());
            }
            server.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_delta_and_its_poll_wake_only_text_waiters_until_a_shutdown_drain() {
        use crate::protocol::{Command, EventsWaitArgs, Request};
        use futures_util::FutureExt;
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let command = |after: Option<String>| {
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: after,
                thread_ids: vec![],
                timeout_ms: 0,
                include_text: true,
                include_reasoning_activity: false,
                include_output: false,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            })
        };
        let changed = control.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let subscription = control.waits.keyed.subscribe([Key::Live(None)]);
        let text = subscription.notify.notified();
        tokio::pin!(text);
        text.as_mut().enable();
        control.stream_delta("t", "a", "x", false, 0);
        assert!(text.as_mut().now_or_never().is_some());
        // A whole text poll completes, returning that delta: still no wake for `changed`.
        let reply = control
            .request(Request::new(
                uuid::Uuid::new_v4().to_string(),
                command(None),
            ))
            .await;
        assert_eq!(reply.result.unwrap()["status"], "baseline");
        assert!(changed.as_mut().now_or_never().is_none());
        // Once admission is closed a finishing poll wakes the drain, like any other request.
        let open = control.admit_request(&command(None)).unwrap();
        let closing = control.admit_request(&command(None)).unwrap();
        let quiet = control.changed.notified();
        tokio::pin!(quiet);
        quiet.as_mut().enable();
        drop(open);
        assert!(quiet.as_mut().now_or_never().is_none());
        control.freeze_owner_admission();
        let drain = control.changed.notified();
        tokio::pin!(drain);
        drain.as_mut().enable();
        drop(closing);
        assert!(drain.as_mut().now_or_never().is_some());
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies exact samples to the receive-age observation without using speed as a success criterion"
    )]
    async fn events_wait_samples_receive_age_without_completing_for_bytes_alone() {
        use crate::protocol::{Command, EventsWaitArgs, Request};
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let guard = control.fixture_live_text("t");
        let request = |after| {
            Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec!["t".into()],
                    timeout_ms: 0,
                    include_text: true,
                    include_reasoning_activity: false,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                }),
            )
        };
        let baseline = control.request(request(None)).await.result.unwrap();
        let cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        guard.received(crate::test_clock::std_now());
        let idle = control
            .request(request(Some(cursor.clone())))
            .await
            .result
            .unwrap();
        assert_eq!(idle["status"], "timeout");
        assert_eq!(idle["change_cursor"], cursor);
        assert_eq!(idle["live_text"][0]["attempt_id"], "fixture-attempt");
        assert!(idle["live_text"][0]["receive_age_ms"].is_number());
        assert_eq!(idle["live_text"][0]["deltas"], serde_json::json!([]));
        assert!(guard.record(0, "answer", false));
        let text = control.request(request(Some(cursor))).await.result.unwrap();
        assert_eq!(text["status"], "text");
        assert_eq!(text["live_text"][0]["deltas"][0]["text"], "answer");
        assert!(text["live_text"][0]["receive_age_ms"].is_number());
        drop(guard);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn saved_response_change_wakes_events_wait_with_durable_cursor() {
        use crate::protocol::{Command, EventCursor, EventsWaitArgs, Request};
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let wait = |after| {
            Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec!["thread".into()],
                    timeout_ms: 3_600_000,
                    include_text: false,
                    include_reasoning_activity: false,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                }),
            )
        };
        let baseline = control.request(wait(None)).await.result.unwrap();
        let cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        let after = EventCursor::decode(&cursor).unwrap();
        let request = wait(Some(cursor));
        let Command::EventsWait(args) = &request.command else {
            unreachable!()
        };
        let admitted = control.observe_events_wait_admission(args.clone());
        let waiting = {
            let control = control.clone();
            tokio::spawn(async move { control.request(request).await })
        };
        crate::test_watchdog::watchdog("saved response EventsWait registration", admitted)
            .await
            .unwrap()
            .unwrap();
        // This is the same post-commit hook used by response adoption: it records
        // before notify, so an events.wait waiter can read the new sequence.
        control.changed("thread");
        let response = crate::test_watchdog::watchdog("saved response EventsWait reply", waiting)
            .await
            .unwrap()
            .unwrap();
        assert!(response.ok, "{:?}", response.error);
        let result = response.result.unwrap();
        assert_eq!(result["status"], "changed");
        assert_eq!(result["changes"][0]["thread_id"], "thread");
        let next = EventCursor::decode(result["change_cursor"].as_str().unwrap()).unwrap();
        assert!(next.seq > after.seq);
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn events_wait_reports_reasoning_activity_start_bytes_and_end() {
        use crate::protocol::{Command, EventsWaitArgs, Request};
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let wait = |after| {
            Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec!["t".into()],
                    timeout_ms: 3_600_000,
                    include_text: false,
                    include_reasoning_activity: true,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                }),
            )
        };
        let baseline_response = control.request(wait(None)).await;
        assert!(baseline_response.ok, "{:?}", baseline_response.error);
        let baseline = baseline_response.result.unwrap();
        let cursor = baseline["change_cursor"].as_str().unwrap().to_owned();
        let guard = control.change_clock.live_text_guard("t", "attempt");
        let started_response = control.request(wait(Some(cursor.clone()))).await;
        assert!(started_response.ok, "{:?}", started_response.error);
        let started = started_response.result.unwrap();
        assert_eq!(started["status"], "text");
        assert_eq!(started["reasoning_activity"][0]["attempt_id"], "attempt");
        assert_eq!(
            started["reasoning_activity"][0]["received_bytes"],
            Value::Null
        );
        let cursor = started["change_cursor"].as_str().unwrap().to_owned();

        control.stream_delta("t", "attempt", "秘密", true, 0);
        let progress_response = control.request(wait(Some(cursor))).await;
        assert!(progress_response.ok, "{:?}", progress_response.error);
        let progress = progress_response.result.unwrap();
        assert_eq!(progress["status"], "text");
        assert_eq!(
            progress["reasoning_activity"][0]["received_bytes"],
            "秘密".len() as u64
        );
        assert_eq!(progress.get("live_text"), None);
        assert_eq!(progress["reasoning_activity"][0].get("text"), None);
        let cursor = progress["change_cursor"].as_str().unwrap().to_owned();
        drop(guard);
        let ended_response = control.request(wait(Some(cursor))).await;
        assert!(ended_response.ok, "{:?}", ended_response.error);
        let ended = ended_response.result.unwrap();
        assert_eq!(ended["status"], "changed");
        assert_eq!(ended["changes"][0]["thread_id"], "t");
        assert_eq!(ended["reasoning_activity"], serde_json::json!([]));
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    /// Lock-step: each delta is written just as the reader re-enters its wait, the window a
    /// lost wake-up would need. The timeout is far beyond the budget, so only a wake-up can
    /// end each poll; a lost one fails the watchdog rather than being rescued by a timeout.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn every_delta_wakes_a_waiting_text_poll_under_racing_writes() {
        use crate::protocol::{Command, EventsWaitArgs, Request};
        const DELTAS: u64 = 3000;
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let wait = |after: Option<String>, thread: &str, include_text| {
            Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec![thread.to_owned()],
                    timeout_ms: 3_600_000,
                    include_text,
                    include_reasoning_activity: false,
                    include_output: false,
                    include_calls: false,
                    history_thread_ids: Vec::new(),
                    outputs_thread_ids: Vec::new(),
                    history_display: false,
                    named_request_recipient: None,
                    named_request_fence: None,
                }),
            )
        };
        let result = control.request(wait(None, "t", true)).await.result.unwrap();
        let mut at = result["change_cursor"].as_str().unwrap().to_owned();
        // A plain poll elsewhere must stay asleep throughout and still get its hint at the end.
        let plain_at = at.clone();
        let plain = {
            let control = control.clone();
            let request = wait(Some(plain_at), "other", false);
            tokio::spawn(async move { control.request(request).await })
        };
        let (progress, mut seen) = tokio::sync::watch::channel(0u64);
        let writer = {
            let control = control.clone();
            tokio::spawn(async move {
                for offset in 0..DELTAS {
                    while *seen.borrow_and_update() < offset {
                        seen.changed().await.unwrap();
                    }
                    control.stream_delta("t", "a", "x", false, offset as usize);
                }
            })
        };
        let finished = crate::test_watchdog::watchdog("every delta to wake the poll", async {
            let mut total = 0u64;
            while total < DELTAS {
                let response = control.request(wait(Some(at.clone()), "t", true)).await;
                assert!(response.ok, "{:?}", response.error);
                let value = response.result.unwrap();
                at = value["change_cursor"].as_str().unwrap().to_owned();
                assert_eq!(value["status"], "text");
                let attempt = &value["live_text"][0];
                assert_eq!(attempt["gap"], false);
                for delta in attempt["deltas"].as_array().unwrap() {
                    assert_eq!(delta["offset"].as_u64().unwrap(), total);
                    total += delta["text"].as_str().unwrap().len() as u64;
                }
                // The writer has gone once it wrote the last delta.
                let _ = progress.send(total);
            }
        })
        .await;
        assert!(finished.is_ok(), "a text poll missed a wake-up");
        writer.await.unwrap();
        assert!(!plain.is_finished(), "text ended a plain poll");
        control.changed("other");
        let response = crate::test_watchdog::watchdog("plain poll hint", plain)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.result.unwrap()["status"], "changed");
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[test]
    fn cursor_ahead_of_the_clock_is_rejected() {
        let clock = ChangeClock::new(Wakes::default());
        clock.record("a");
        assert!(clock.poll(2, &[], false, false, false).is_none());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod admission_fence_tests {
    use super::*;
    #[test]
    fn admission_without_text_keeps_text_baseline_empty_but_reasoning_active() {
        let clock = ChangeClock::new(Wakes::default());
        let guard = clock.live_text_guard("t", "a");
        let before = clock.snapshot(&[], true, true);
        assert!(before.1.is_empty());
        assert_eq!(before.2.len(), 1);
        assert!(guard.record(0, "first", false));
        assert_eq!(clock.snapshot(&[], true, true).1.len(), 1);
    }
    #[test]
    fn admitted_newcomer_at_capacity_has_no_live_publication_authority() {
        let clock = ChangeClock::new(Wakes::default());
        let ids = (0..17).map(|i| format!("t{i}")).collect::<Vec<_>>();
        let guards = ids
            .iter()
            .map(|id| clock.live_text_guard(id, id))
            .collect::<Vec<_>>();
        for guard in guards.iter().take(16) {
            assert!(guard.record(0, "received", false));
        }
        let before = clock.snapshot(&[], true, true);
        assert!(!guards[16].record(0, "denied text", false));
        assert!(!guards[16].record(0, "denied reasoning", true));
        assert_eq!(clock.snapshot(&[], true, true).1.len(), 16);
        assert_eq!(clock.snapshot(&[], true, true).2.len(), before.2.len());
        assert!(guards[0].record(0, "current", false));
    }
    #[test]
    fn terminal_revoke_is_update_only_for_text_and_reasoning() {
        let clock = ChangeClock::new(Wakes::default());
        let guard = clock.live_text_guard("t", "a");
        assert!(guard.record(0, "text", false));
        assert!(guard.record(4, "thinking", true));
        let old_poll = clock.snapshot(&[], true, true);
        clock.revoke_live("t", "a", None);
        assert!(!guard.record(0, "late", false));
        assert!(!guard.record(0, "late", true));
        let fresh = clock.snapshot(&[], true, true);
        assert!(fresh.1.is_empty() && fresh.2.is_empty());
        assert_eq!(old_poll.1.len(), 1); // Already materialized responses remain legal.
    }
    #[test]
    fn duplicate_guard_old_drop_and_old_write_cannot_touch_new_token() {
        let clock = ChangeClock::new(Wakes::default());
        let old = clock.live_text_guard("t", "a");
        let current = clock.live_text_guard("t", "a");
        assert!(!old.record(0, "old", false));
        drop(old);
        assert!(current.record(0, "current", false));
        assert_eq!(
            clock.snapshot(&[], true, true).1[0].deltas[0].text,
            "current"
        );
        let next = clock.live_text_guard("t", "b");
        drop(current);
        assert!(next.record(0, "next", false));
    }
    #[test]
    fn abandoned_admission_and_evicted_guard_cannot_recreate_preview() {
        let clock = ChangeClock::new(Wakes::default());
        let guard = clock.reserve_live("t", "a");
        let (token, alive) = guard.reservation();
        drop(guard);
        clock.admit_live("t", "a", &token, &alive, None, None);
        assert!(clock.snapshot(&[], true, true).1.is_empty());
        let guard = clock.live_text_guard("t", "a");
        {
            clock.lock().text.remove("t");
        }
        assert!(!guard.record(0, "after eviction", false));
    }
    #[test]
    fn bounded_admission_and_other_thread_survive_exact_revoke() {
        let clock = ChangeClock::new(Wakes::default());
        let ids = (0..17).map(|i| format!("t{i}")).collect::<Vec<_>>();
        let guards = ids
            .iter()
            .map(|id| clock.live_text_guard(id, id))
            .collect::<Vec<_>>();
        assert_eq!(clock.snapshot(&[], true, true).2.len(), 16);
        assert!(!guards[16].record(0, "over cap", true));
        clock.revoke_live("t0", "t0", None);
        assert!(guards[1].record(0, "unaffected", true));
        assert!(!guards[16].record(0, "not readmitted", false));
    }
}
