//! Owner-local, coalescing invalidations. The registry never stores predicate values.
use shellboy_protocol::{history_reply::SelectedHistoryImage, thread_reply::ThreadSummary};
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
    AgentHandler(String),
    ShellTerminal(String),
    ShellOutput(String),
    CallerInput(String),
    Foreground(String),
    Changed(Option<String>),
    Live(Option<String>),
    Reasoning(Option<String>),
    AttemptEnd(Option<String>),
    /// Committed shell output for `events.wait` callers that include it.
    Output(Option<String>),
    /// Owner-wide latest-change marks (config, index, retention).
    Marks,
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
    publications: HashMap<Key, usize>,
}
struct Cursor {
    after: u64,
    admission: u64,
    text: bool,
    notify: Arc<Notify>,
    summaries: Option<HashMap<u64, Arc<ThreadSummary>>>,
    history_threads: Vec<String>,
    change_filter: Vec<String>,
    include_output: bool,
    history: Option<(u64, Arc<SelectedHistoryImage>)>,
}

pub(in crate::control) struct HistoryAudience(Vec<(u64, u64)>);

impl HistoryAudience {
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
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        let index = self.0.lock().unwrap();
        index.by_key.is_empty() && index.cursors.is_empty()
    }

    #[cfg(test)]
    pub(super) fn track_publications(&self, keys: impl IntoIterator<Item = Key>) {
        self.0
            .lock()
            .unwrap()
            .publications
            .extend(keys.into_iter().map(|key| (key, 0)));
    }

    #[cfg(test)]
    pub(super) fn publications(&self, key: &Key) -> usize {
        self.0.lock().unwrap().publications[key]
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

    pub(in crate::control) fn summary_page<'a>(
        &self,
        after: u64,
        changes: impl Iterator<Item = &'a str>,
        limit: usize,
    ) -> (u64, Vec<(usize, &'a str)>) {
        let index = self.0.lock().unwrap();
        let demanded = |key| {
            index.by_key.get(&key).is_some_and(|subscribers| {
                subscribers.keys().any(|id| {
                    index.cursors.get(id).is_some_and(|cursor| {
                        cursor.after == after
                            && cursor.summaries.as_ref().is_some_and(HashMap::is_empty)
                    })
                })
            })
        };
        let all = demanded(Key::Changed(None));
        let page = changes
            .enumerate()
            .filter(|(_, id)| all || demanded(Key::Changed(Some((*id).into()))))
            .take(limit)
            .collect();
        (index.next, page)
    }

    /// One page of in-flight delivery per eligible wait, never replayed.
    /// Called under the clock lock before the committed marks become readable.
    pub(in crate::control) fn offer_summaries(
        &self,
        after: u64,
        admission: u64,
        rows: Vec<(u64, Arc<ThreadSummary>)>,
    ) {
        if rows.is_empty() {
            return;
        }
        let mut index = self.0.lock().unwrap();
        let Index {
            by_key, cursors, ..
        } = &mut *index;
        for (seq, row) in rows {
            for id in [
                Key::Changed(None),
                Key::Changed(Some(row.thread_id.clone())),
            ]
            .iter()
            .filter_map(|key| by_key.get(key))
            .flat_map(|bucket| bucket.keys())
            {
                if let Some(cursor) = cursors.get_mut(id)
                    && cursor.after == after
                    && cursor.admission <= admission
                    && let Some(slot) = &mut cursor.summaries
                    && slot.len() < crate::protocol::MAX_EVENT_CHANGES
                {
                    slot.insert(seq, row.clone());
                }
            }
        }
    }

    pub(in crate::control) fn history_audience(
        &self,
        thread: &str,
        qualify: impl Fn(u64, bool, &[String], bool) -> Option<u64>,
    ) -> HistoryAudience {
        let index = self.0.lock().unwrap();
        HistoryAudience(
            index
                .cursors
                .iter()
                .filter_map(|(&id, cursor)| {
                    if cursor.history.is_some()
                        || !cursor.history_threads.iter().any(|key| key == thread)
                    {
                        return None;
                    }
                    qualify(
                        cursor.after,
                        cursor.text,
                        &cursor.change_filter,
                        cursor.include_output,
                    )
                    .map(|edition| (id, edition))
                })
                .collect(),
        )
    }

    pub(in crate::control) fn offer_history(
        &self,
        audience: HistoryAudience,
        seq: u64,
        image: Arc<SelectedHistoryImage>,
        qualifies: impl Fn(u64, u64, bool, &[String], bool) -> bool,
    ) {
        let mut index = self.0.lock().unwrap();
        for (id, edition) in audience.0 {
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
            let mut index = index;
            let mut listeners = HashMap::new();
            for key in keys {
                #[cfg(test)]
                if let Some(count) = index.publications.get_mut(&key) {
                    *count += 1;
                }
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
        index.next = index
            .next
            .checked_add(1)
            .expect("wait registration ID exhausted");
        let admission = index.next;
        index.cursors.insert(
            self.id,
            Cursor {
                after,
                admission,
                text,
                notify: self.notify.clone(),
                summaries: accept_summaries.then(HashMap::new),
                history_threads: if args.timeout_ms != 0 {
                    args.history_thread_ids.clone()
                } else {
                    Vec::new()
                },
                change_filter: if args.timeout_ms != 0 && !args.history_thread_ids.is_empty() {
                    args.thread_ids.clone()
                } else {
                    Vec::new()
                },
                include_output: args.include_output,
                history: None,
            },
        );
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

    pub(in crate::control) fn take_summaries(&self) -> HashMap<u64, Arc<ThreadSummary>> {
        self.wakes
            .0
            .lock()
            .unwrap()
            .cursors
            .get_mut(&self.id)
            .and_then(|cursor| cursor.summaries.take())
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
