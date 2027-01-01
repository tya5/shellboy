//! Owner-local, coalescing invalidations. The registry never stores predicate values.
use shellboy_protocol::{event_reply::PendingHoldUpdate, outputs_reply::OutputsChange};
use shellboy_protocol::{history_reply::SelectedHistoryImage, thread_reply::ActiveThreadSummary};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Key {
    Reply(String),
    Turn(String),
    Run(String),
    ThreadSettled(String),
    ThreadUnavailable(String),
    AgentHandler(String, Option<String>),
    ShellTerminal(String),
    ShellOutput(String),
    CallerInput(String),
    Foreground(String),
    Changed(Option<String>),
    Execution(String),
    ExecutionCoverage,
    Live(Option<String>),
    Reasoning(Option<String>),
    AttemptEnd(Option<String>),
    /// The calls external agents run now, for `events.wait` callers that include them.
    OpenCalls(Option<String>),
    /// Committed shell output for `events.wait` callers that include it.
    Output(Option<String>),
    /// Owner-wide latest-change marks (config, index, retention).
    Marks,
    NamedRequest(String),
    NamedCoverage,
}

impl Key {
    pub(crate) fn recovery(thread: String, run: String, turn: String) -> [Self; 3] {
        [
            Self::ThreadSettled(thread),
            Self::Run(run),
            Self::Turn(turn),
        ]
    }
    pub(crate) fn shell_terminal(execution: String) -> [Self; 2] {
        [
            Self::ShellTerminal(execution.clone()),
            Self::ShellOutput(execution),
        ]
    }
}

#[derive(Default)]
struct Index {
    next: u64,
    by_key: HashMap<Key, HashMap<u64, Arc<Notify>>>,
    cursors: HashMap<u64, Cursor>,
    #[cfg(test)]
    publications: HashMap<Key, tokio::sync::oneshot::Sender<HashSet<u64>>>,
}
struct Cursor {
    execution: Option<(
        u64,
        Arc<shellboy_protocol::event_reply::ThreadExecutionChange>,
    )>,
    after: u64,
    text: bool,
    notify: Arc<Notify>,
    summaries: Option<KeyedSummaries>,
    history_threads: Vec<String>,
    outputs_threads: Vec<String>,
    retention_proof: Option<u64>,
    outputs: HashMap<String, (u64, usize, Arc<OutputsChange>)>,
    outputs_bytes: usize,
    history_display: bool,
    change_filter: Vec<String>,
    include_output: bool,
    history: Option<(u64, Arc<SelectedHistoryImage>)>,
    named_request: Option<(
        u64,
        Arc<shellboy_protocol::event_reply::NamedRequestChanges>,
    )>,
    pending_hold: Option<(u64, Arc<PendingHoldUpdate>)>,
}

#[derive(Eq, Hash, PartialEq)]
pub(in crate::control) struct SummaryScope {
    pub after: u64,
    pub text: bool,
    pub filter: Vec<String>,
    pub output: bool,
}

fn page_scope(cursor: &Cursor) -> SummaryScope {
    let mut filter = cursor.change_filter.clone();
    filter.sort_unstable();
    SummaryScope {
        after: cursor.after,
        text: cursor.text,
        filter,
        output: cursor.include_output,
    }
}

#[derive(Default)]
pub(in crate::control) struct PageReaders<'a> {
    pub summaries: Vec<u64>,
    pub execution: HashMap<&'a str, Vec<u64>>,
}
pub(in crate::control) type KeyedSummaries = HashMap<String, (u64, Arc<ActiveThreadSummary>)>;

pub(in crate::control) struct HistoryAudience(Vec<(u64, u64, bool)>);

impl HistoryAudience {
    pub(in crate::control) fn wants(&self, display: bool) -> bool {
        self.0.iter().any(|&(_, _, profile)| profile == display)
    }

    pub(in crate::control) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Default)]
pub(crate) struct Wakes(Arc<Mutex<Index>>);

pub(crate) struct Subscription {
    wakes: Wakes,
    id: u64,
    keys: Mutex<HashSet<Key>>,
    pub(crate) notify: Arc<Notify>,
}

impl Wakes {
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        let index = self.0.lock().unwrap();
        index.by_key.is_empty() && index.cursors.is_empty()
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(in crate::control) fn has_subscriber(&self, key: &Key) -> bool {
        self.0
            .lock()
            .unwrap()
            .by_key
            .get(key)
            .is_some_and(|subscribers| !subscribers.is_empty())
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(super) fn subscriber_for(&self, key: &Key) -> u64 {
        let index = self.0.lock().unwrap();
        let mut ids = index.by_key[key].keys();
        let id = *ids.next().expect("expected a subscriber for the test key");
        assert!(
            ids.next().is_none(),
            "test key must identify one subscriber"
        );
        id
    }

    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(in crate::control) fn observe_publication(
        &self,
        key: Key,
    ) -> tokio::sync::oneshot::Receiver<HashSet<u64>> {
        let (send, receive) = tokio::sync::oneshot::channel();
        assert!(
            self.0
                .lock()
                .unwrap()
                .publications
                .insert(key, send)
                .is_none()
        );
        receive
    }

    pub(in crate::control) fn subscribe(
        &self,
        keys: impl IntoIterator<Item = Key>,
    ) -> Subscription {
        let id = {
            let mut index = self.0.lock().unwrap();
            index.next = index
                .next
                .checked_add(1)
                .expect("wait subscription ID exhausted");
            index.next
        };
        let subscription = Subscription {
            wakes: self.clone(),
            id,
            keys: Mutex::default(),
            notify: Arc::default(),
        };
        subscription.add(keys);
        subscription
    }

    pub(in crate::control) fn page_audience<'a>(
        &self,
        changed: &[&str],
        execution: &[&'a str],
    ) -> HashMap<SummaryScope, PageReaders<'a>> {
        let index = self.0.lock().unwrap();
        let mut audience = HashMap::<_, PageReaders>::new();
        let mut seen = HashSet::new();
        for id in std::iter::once(Key::Changed(None))
            .chain(
                changed
                    .iter()
                    .map(|key| Key::Changed(Some((*key).to_owned()))),
            )
            .filter_map(|key| index.by_key.get(&key))
            .flat_map(|bucket| bucket.keys().copied())
            .filter(|id| seen.insert(*id))
        {
            let Some(cursor) = index
                .cursors
                .get(&id)
                .filter(|cursor| cursor.summaries.is_some())
            else {
                continue;
            };
            audience
                .entry(page_scope(cursor))
                .or_default()
                .summaries
                .push(id);
        }
        for &thread in execution {
            if let Some(bucket) = index.by_key.get(&Key::Execution(thread.into())) {
                for id in bucket.keys() {
                    if let Some(cursor) = index.cursors.get(id) {
                        audience
                            .entry(page_scope(cursor))
                            .or_default()
                            .execution
                            .entry(thread)
                            .or_default()
                            .push(*id);
                    }
                }
            }
        }
        audience
    }

    /// Route shared images selected by the clock, never select a page here.
    pub(in crate::control) fn offer_summaries(
        &self,
        audience: &[u64],
        selected: &HashMap<&str, u64>,
        rows: &KeyedSummaries,
    ) {
        let mut index = self.0.lock().unwrap();
        for id in audience {
            let Some(slot) = index
                .cursors
                .get_mut(id)
                .and_then(|cursor| cursor.summaries.as_mut())
            else {
                continue;
            };
            slot.retain(|key, (seq, _)| selected.get(key.as_str()) == Some(seq));
            for (&key, seq) in selected {
                if let Some((at, row)) = rows.get(key).filter(|(at, _)| at == seq) {
                    slot.insert(key.to_owned(), (*at, row.clone()));
                }
            }
        }
    }

    pub(in crate::control) fn history_audience(
        &self,
        thread: &str,
        pending_hold: bool,
        qualify: impl Fn(u64, bool, &[String], bool) -> Option<u64>,
    ) -> HistoryAudience {
        let index = self.0.lock().unwrap();
        HistoryAudience(
            index
                .cursors
                .iter()
                .filter_map(|(&id, cursor)| {
                    if (if pending_hold {
                        cursor.pending_hold.is_some()
                    } else {
                        cursor.history.is_some()
                    }) || !cursor.history_threads.iter().any(|key| key == thread)
                    {
                        return None;
                    }
                    qualify(
                        cursor.after,
                        cursor.text,
                        &cursor.change_filter,
                        cursor.include_output,
                    )
                    .map(|edition| (id, edition, cursor.history_display))
                })
                .collect(),
        )
    }

    pub(in crate::control) fn offer_history(
        &self,
        audience: HistoryAudience,
        seq: u64,
        images: [Option<Arc<SelectedHistoryImage>>; 2],
        qualifies: impl Fn(u64, u64, bool, &[String], bool) -> bool,
    ) {
        let mut index = self.0.lock().unwrap();
        for (id, edition, display) in audience.0 {
            let Some(image) = &images[usize::from(display)] else {
                continue;
            };
            if let Some(cursor) = index.cursors.get_mut(&id)
                && cursor.history.is_none()
                && qualifies(
                    edition,
                    cursor.after,
                    cursor.text,
                    &cursor.change_filter,
                    cursor.include_output,
                )
            {
                cursor.history = Some((seq, image.clone()));
            }
        }
    }

    pub(in crate::control) fn named_audience(
        &self,
        name: &str,
        qualify: impl Fn(u64, bool, &[String], bool) -> bool,
    ) -> Vec<u64> {
        let index = self.0.lock().unwrap();
        index
            .by_key
            .get(&Key::NamedRequest(name.to_owned()))
            .into_iter()
            .flat_map(|bucket| bucket.keys())
            .copied()
            .filter(|id| {
                index.cursors.get(id).is_some_and(|cursor| {
                    cursor.named_request.is_none()
                        && qualify(
                            cursor.after,
                            cursor.text,
                            &cursor.change_filter,
                            cursor.include_output,
                        )
                })
            })
            .collect()
    }

    pub(in crate::control) fn offer_named(
        &self,
        audience: Vec<u64>,
        seq: u64,
        page: Arc<shellboy_protocol::event_reply::NamedRequestChanges>,
        qualify: impl Fn(u64, bool, &[String], bool) -> bool,
    ) {
        let mut index = self.0.lock().unwrap();
        for id in audience {
            if let Some(cursor) = index.cursors.get_mut(&id)
                && cursor.named_request.is_none()
                && qualify(
                    cursor.after,
                    cursor.text,
                    &cursor.change_filter,
                    cursor.include_output,
                )
            {
                cursor.named_request = Some((seq, page.clone()));
            }
        }
    }

    pub(in crate::control) fn offer_execution(
        &self,
        readers: &[u64],
        seq: u64,
        image: &Arc<shellboy_protocol::event_reply::ThreadExecutionChange>,
    ) {
        let mut index = self.0.lock().unwrap();
        for id in readers {
            if let Some(cursor) = index.cursors.get_mut(id) {
                cursor.execution = Some((seq, image.clone()));
            }
        }
    }

    pub(in crate::control) fn retention_audience(&self) -> (Vec<u64>, HashSet<String>) {
        let index = self.0.lock().unwrap();
        let mut ids = Vec::new();
        let mut threads = HashSet::new();
        for (&id, cursor) in &index.cursors {
            if !cursor.outputs_threads.is_empty() {
                ids.push(id);
                threads.extend(cursor.outputs_threads.iter().cloned());
            }
        }
        (ids, threads)
    }

    pub(in crate::control) fn offer_retention_proof(
        &self,
        readers: &[u64],
        previous: u64,
        seq: u64,
    ) {
        let mut index = self.0.lock().unwrap();
        for id in readers {
            if let Some(cursor) = index.cursors.get_mut(id)
                && cursor.after >= previous
            {
                cursor.retention_proof = Some(seq);
            }
        }
    }

    pub(in crate::control) fn outputs_audience(&self, thread: &str, previous: u64) -> Vec<u64> {
        self.0
            .lock()
            .unwrap()
            .cursors
            .iter()
            .filter_map(|(&id, cursor)| {
                (cursor.after >= previous && cursor.outputs_threads.iter().any(|key| key == thread))
                    .then_some(id)
            })
            .collect()
    }

    pub(in crate::control) fn offer_outputs(
        &self,
        readers: &[u64],
        thread: &str,
        seq: u64,
        image: Arc<OutputsChange>,
        bytes: usize,
    ) {
        let mut index = self.0.lock().unwrap();
        for id in readers {
            if let Some(cursor) = index.cursors.get_mut(id) {
                if let Some((_, old_bytes, _)) = cursor.outputs.remove(thread) {
                    cursor.outputs_bytes -= old_bytes;
                }
                if bytes <= crate::control::outputs::content_budget() - cursor.outputs_bytes {
                    cursor
                        .outputs
                        .insert(thread.into(), (seq, bytes, image.clone()));
                    cursor.outputs_bytes += bytes;
                }
            }
        }
    }

    pub(in crate::control) fn offer_pending_hold(
        &self,
        audience: HistoryAudience,
        seq: u64,
        image: Arc<PendingHoldUpdate>,
        qualifies: impl Fn(u64, u64, bool, &[String], bool) -> bool,
    ) {
        let mut index = self.0.lock().unwrap();
        for (id, edition, _) in audience.0 {
            if let Some(cursor) = index.cursors.get_mut(&id)
                && cursor.pending_hold.is_none()
                && qualifies(
                    edition,
                    cursor.after,
                    cursor.text,
                    &cursor.change_filter,
                    cursor.include_output,
                )
            {
                cursor.pending_hold = Some((seq, image.clone()));
            }
        }
    }

    pub(crate) fn publish(&self, keys: impl IntoIterator<Item = Key>) {
        self.publish_clock(keys, 0, 0);
    }

    pub(crate) fn publish_clock(
        &self,
        keys: impl IntoIterator<Item = Key>,
        floor: u64,
        end_floor: u64,
    ) {
        let listeners = {
            let index = self.0.lock().unwrap();
            #[cfg(test)]
            let (mut index, mut observed) = (index, Vec::new());
            let mut listeners = HashMap::new();
            for key in keys {
                #[cfg(test)]
                observed.extend(index.publications.remove(&key));
                if let Some(bucket) = index.by_key.get(&key) {
                    listeners.extend(bucket.iter().map(|(&id, notify)| (id, notify.clone())));
                }
            }
            if floor != 0 || end_floor != 0 {
                listeners.extend(
                    index
                        .cursors
                        .iter()
                        .filter(|(_, cursor)| {
                            cursor.after < floor || cursor.text && cursor.after < end_floor
                        })
                        .map(|(&id, cursor)| (id, cursor.notify.clone())),
                );
            }
            #[cfg(test)]
            for observer in observed {
                // Report only this publication's fan-out, not other deliveries to its listeners.
                let _ = observer.send(listeners.keys().copied().collect());
            }
            listeners
        };
        for notify in listeners.into_values() {
            notify.notify_one();
        }
    }
}

impl Subscription {
    pub(super) fn add(&self, keys: impl IntoIterator<Item = Key>) {
        let mut own = self.keys.lock().unwrap();
        let mut index = self.wakes.0.lock().unwrap();
        for key in keys {
            if own.insert(key.clone()) {
                index
                    .by_key
                    .entry(key)
                    .or_default()
                    .insert(self.id, self.notify.clone());
            }
        }
    }

    pub(in crate::control) fn cursor(
        &self,
        after: u64,
        text: bool,
        accept_summaries: bool,
        args: &crate::protocol::EventsWaitArgs,
    ) {
        let mut index = self.wakes.0.lock().unwrap();
        index.cursors.insert(
            self.id,
            Cursor {
                execution: None,
                after,
                text,
                notify: self.notify.clone(),
                summaries: accept_summaries.then(HashMap::new),
                history_threads: if args.timeout_ms != 0 {
                    args.history_thread_ids.clone()
                } else {
                    Vec::new()
                },
                history_display: args.history_display,
                outputs_threads: if args.timeout_ms != 0 {
                    args.outputs_thread_ids.clone()
                } else {
                    Vec::new()
                },
                outputs: HashMap::new(),
                outputs_bytes: 0,
                retention_proof: None,
                change_filter: if args.timeout_ms != 0 {
                    args.thread_ids.clone()
                } else {
                    Vec::new()
                },
                include_output: args.include_output,
                history: None,
                named_request: None,
                pending_hold: None,
            },
        );
    }
    pub(in crate::control) fn execution_snapshot(
        &self,
        seq: u64,
    ) -> Option<Arc<shellboy_protocol::event_reply::ThreadExecutionChange>> {
        let index = self.wakes.0.lock().unwrap();
        let (at, image) = index.cursors.get(&self.id)?.execution.as_ref()?;
        (*at == seq).then(|| Arc::clone(image))
    }
    pub(in crate::control) fn retention_proof(&self) -> Option<u64> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get(&self.id)?
            .retention_proof
    }

    pub(in crate::control) fn outputs_snapshot(
        &self,
        thread: &str,
        seq: u64,
    ) -> Option<(usize, Arc<OutputsChange>)> {
        let index = self.wakes.0.lock().unwrap();
        let (at, bytes, image) = index.cursors.get(&self.id)?.outputs.get(thread)?;
        (*at == seq).then(|| (*bytes, Arc::clone(image)))
    }

    pub(in crate::control) fn take_pending_hold(&self) -> Option<(u64, Arc<PendingHoldUpdate>)> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get_mut(&self.id)?
            .pending_hold
            .take()
    }

    pub(in crate::control) fn take_history(&self) -> Option<(u64, Arc<SelectedHistoryImage>)> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get_mut(&self.id)?
            .history
            .take()
    }

    pub(in crate::control) fn named_snapshot(
        &self,
        seq: u64,
    ) -> Option<Arc<shellboy_protocol::event_reply::NamedRequestChanges>> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get(&self.id)?
            .named_request
            .as_ref()
            .filter(|(at, _)| *at == seq)
            .map(|(_, page)| Arc::clone(page))
    }

    pub(in crate::control) fn summary_snapshot(&self) -> HashMap<u64, Arc<ActiveThreadSummary>> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get(&self.id)
            .and_then(|cursor| cursor.summaries.as_ref())
            .map(|slot| slot.values().cloned().collect())
            .unwrap_or_default()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let mut index = self.wakes.0.lock().unwrap();
        index.cursors.remove(&self.id);
        for key in self.keys.get_mut().unwrap().drain() {
            if let Some(bucket) = index.by_key.get_mut(&key) {
                bucket.remove(&self.id);
                if bucket.is_empty() {
                    index.by_key.remove(&key);
                }
            }
        }
    }
}
