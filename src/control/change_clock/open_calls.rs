//! The calls external agents run now (#820): a live fact of the running
//! attempt, for `events.wait` callers that ask for it. Never saved.
//!
//! Owner: the change clock, one entry per Thread under its lock. The lane that
//! runs the Turn fills it through a token of its attempt, so a late end of an
//! old lane never touches a newer attempt's calls. An entry lives as long as
//! its lane; one number for all removed entries answers older cursors.
use super::{ChangeClock, Inner, Key, MAX_ATTEMPT_TEXT_BYTES};
use serde_json::Value;
use shellboy_protocol::event_reply::{EventOpenCall, EventOpenCalls};
use std::collections::HashMap;
use std::sync::MutexGuard;

/// Encoded bytes of both reply fields with their keys.
const MAX_OPEN_CALLS_BYTES: usize = MAX_ATTEMPT_TEXT_BYTES;
/// The bytes of an agent's tool name History keeps for display.
const MAX_NAME_BYTES: usize = 256;
const FIELDS: &str = r#","open_calls":[],"open_calls_incomplete":true"#;

#[derive(Default)]
pub(super) struct OpenCalls {
    running: HashMap<String, Entry>,
    /// The latest last change of any removed entry.
    removed: u64,
}

struct Entry {
    token: String,
    attempt: String,
    /// The latest change of `calls`; 0 before the first.
    seq: u64,
    /// In order of arrival, each with its arrival sequence and encoded size.
    calls: Vec<(u64, usize, EventOpenCall)>,
}

/// A complete list at one cut of the clock.
pub(in crate::control) struct OpenCallsPage {
    pub threads: Vec<EventOpenCalls>,
    /// A Thread with open calls did not fit.
    pub incomplete: bool,
}

impl OpenCallsPage {
    /// A reply's list takes its bytes from the space of the History image.
    pub(in crate::control) fn leaves_room_for(
        &self,
        image: &shellboy_protocol::history_reply::SelectedHistoryImage,
    ) -> bool {
        self.threads.is_empty()
            || encoded(&self.threads) + encoded(image) <= super::MAX_EVENT_HISTORY_BYTES
    }
}

/// One attempt's right to change its Thread's entry; its calls leave with it.
pub(in crate::control) struct OpenCallsGuard<'a> {
    clock: &'a ChangeClock,
    thread: &'a str,
    token: String,
}

impl OpenCallsGuard<'_> {
    /// `item` is the call as it will be saved, so its label stays the same.
    pub(in crate::control) fn enter(
        &self,
        id: &str,
        item: &Value,
        received_at: chrono::DateTime<chrono::Utc>,
    ) {
        let name = item["name"].as_str().unwrap_or_default();
        let call = EventOpenCall {
            id: id.into(),
            name: name[..name.floor_char_boundary(MAX_NAME_BYTES)].into(),
            display: crate::history::items::call_display(item),
            received_at: received_at.to_rfc3339(),
        };
        let bytes = encoded(&call) + 1;
        self.change(|entry, seq| entry.calls.push((seq, bytes, call)));
    }

    pub(in crate::control) fn leave(&self, id: &str) {
        self.change(|entry, _| entry.calls.retain(|(_, _, call)| call.id != id));
    }

    pub(in crate::control) fn clear(&self) {
        self.change(|entry, _| entry.calls.clear());
    }

    /// Publishes only when the list changed, and only to waits that asked.
    fn change(&self, change: impl FnOnce(&mut Entry, u64)) {
        let mut inner = self.clock.lock();
        let seq = inner.seq + 1;
        let Some(entry) = inner
            .open_calls
            .running
            .get_mut(self.thread)
            .filter(|entry| entry.token == self.token)
        else {
            return;
        };
        let before = entry.calls.len();
        change(entry, seq);
        if entry.calls.len() == before {
            return;
        }
        entry.seq = seq;
        inner.seq = seq;
        drop(inner);
        self.clock.publish_open_calls(self.thread);
    }
}

impl Drop for OpenCallsGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.clock.lock();
        let running = inner.open_calls.running.get(self.thread);
        if running.is_some_and(|entry| entry.token == self.token) {
            let old = inner.open_calls.running.remove(self.thread);
            self.clock.retire_open_calls(inner, self.thread, old);
        }
    }
}

fn encoded(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value)
        .expect("open call facts serialize")
        .len()
}

impl ChangeClock {
    /// The attempt becomes the only one that may change the Thread's list.
    pub(in crate::control) fn open_calls<'a>(
        &'a self,
        thread: &'a str,
        attempt: &str,
    ) -> OpenCallsGuard<'a> {
        let token = uuid::Uuid::new_v4().to_string();
        let entry = Entry {
            token: token.clone(),
            attempt: attempt.into(),
            seq: 0,
            calls: Vec::new(),
        };
        let mut inner = self.lock();
        let old = inner.open_calls.running.insert(thread.into(), entry);
        self.retire_open_calls(inner, thread, old);
        OpenCallsGuard {
            clock: self,
            thread,
            token,
        }
    }

    /// The entry goes; calls it still had leave in a publication of their own.
    fn retire_open_calls(
        &self,
        mut inner: MutexGuard<'_, Inner>,
        thread: &str,
        old: Option<Entry>,
    ) {
        let seq = inner.seq + 1;
        if inner.open_calls.retire(old, seq) {
            inner.seq = seq;
            drop(inner);
            self.publish_open_calls(thread);
        }
    }

    fn publish_open_calls(&self, thread: &str) {
        self.wakes.publish_clock(
            [Key::OpenCalls(Some(thread.into())), Key::OpenCalls(None)],
            0,
            0,
        );
    }
}

impl OpenCalls {
    /// Returns whether calls left, which `seq` then publishes.
    fn retire(&mut self, old: Option<Entry>, seq: u64) -> bool {
        let Some(old) = old else { return false };
        let left = !old.calls.is_empty();
        self.removed = self.removed.max(if left { seq } else { old.seq });
        left
    }

    /// Part of the deletion's publication `seq`: the list and the lane's right
    /// to fill it end at the same cut.
    pub(super) fn delete(&mut self, thread: &str, seq: u64) {
        let old = self.running.remove(thread);
        self.retire(old, seq);
    }
}

impl Inner {
    pub(super) fn open_calls_changed(&self, after: u64, filter: &[String]) -> bool {
        self.open_calls.removed > after
            || self.open_calls.running.iter().any(|(thread, entry)| {
                entry.seq > after && (filter.is_empty() || filter.contains(thread))
            })
    }

    /// Threads and their calls, oldest first, within the one encoded limit.
    pub(super) fn open_calls_page(&self, filter: &[String]) -> OpenCallsPage {
        let mut running: Vec<_> = self
            .open_calls
            .running
            .iter()
            .filter(|(thread, _)| filter.is_empty() || filter.contains(thread))
            .filter_map(|(thread, entry)| Some((entry.calls.first()?.0, thread, entry)))
            .collect();
        running.sort_unstable_by_key(|(oldest, ..)| *oldest);
        let mut room = MAX_OPEN_CALLS_BYTES - FIELDS.len();
        let mut page = OpenCallsPage {
            threads: Vec::new(),
            incomplete: false,
        };
        for (_, thread, entry) in running {
            let mut row = EventOpenCalls {
                thread_id: thread.clone(),
                attempt_id: entry.attempt.clone(),
                calls: Vec::new(),
                omitted: entry.calls.len() as u64,
            };
            let Some(rest) = room.checked_sub(encoded(&row) + 1) else {
                page.incomplete = true;
                break;
            };
            room = rest;
            for (_, bytes, call) in &entry.calls {
                let Some(rest) = room.checked_sub(*bytes) else {
                    break;
                };
                room = rest;
                row.calls.push(call.clone());
            }
            row.omitted -= row.calls.len() as u64;
            page.threads.push(row);
        }
        page
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::Control;
    use crate::protocol::{Command, EventsWaitArgs, Request, ThreadDeleteArgs};
    use serde_json::json;
    use shellboy_protocol::event_reply::{EventsWaitResult, EventsWaitStatus};
    use shellboy_protocol::history_reply::SelectedHistoryImage;
    use std::sync::Arc;

    fn call(name: &str) -> Value {
        json!({"type":"function_call","call_id":"c","name":name,"arguments":"{}"})
    }

    fn listed(page: &OpenCallsPage) -> Vec<(&str, Vec<&str>)> {
        page.threads
            .iter()
            .map(|row| {
                let calls = row.calls.iter().map(|call| call.id.as_str()).collect();
                (row.thread_id.as_str(), calls)
            })
            .collect()
    }

    #[test]
    fn a_late_end_of_an_old_lane_leaves_the_newer_attempts_calls() {
        let clock = ChangeClock::standalone();
        let old = clock.open_calls("t", "old");
        old.enter("first", &call("a"), chrono::Utc::now());
        let new = clock.open_calls("t", "new");
        assert!(clock.lock().open_calls_page(&[]).threads.is_empty());
        new.enter("second", &call("b"), chrono::Utc::now());
        old.enter("late", &call("a"), chrono::Utc::now());
        old.clear();
        drop(old);
        let page = clock.lock().open_calls_page(&[]);
        assert_eq!(listed(&page), [("t", vec!["second"])]);
        assert_eq!(page.threads[0].attempt_id, "new");
        // An abandoned lane takes its calls with it.
        drop(new);
        assert!(clock.lock().open_calls_page(&[]).threads.is_empty());
    }

    #[test]
    fn one_encoded_limit_lists_the_oldest_and_says_what_it_leaves_out() {
        let clock = ChangeClock::standalone();
        let name = "n".repeat(4 * MAX_NAME_BYTES);
        let many = clock.open_calls("many", "a");
        for index in 0..1000 {
            many.enter(&format!("{index:04}"), &call(&name), chrono::Utc::now());
        }
        let guards: Vec<_> = ["x".repeat(128), "y".repeat(128)]
            .map(|thread| &*thread.leak())
            .map(|thread| clock.open_calls(thread, "a"))
            .into_iter()
            .collect();
        for guard in &guards {
            guard.enter("c", &call("short"), chrono::Utc::now());
        }
        let page = clock.lock().open_calls_page(&[]);
        let fields = json!({"open_calls": page.threads, "open_calls_incomplete": page.incomplete});
        assert!(encoded(&fields) <= MAX_OPEN_CALLS_BYTES);
        let first = &page.threads[0];
        assert_eq!(first.calls[0].id, "0000");
        assert_eq!(first.calls[0].name.len(), MAX_NAME_BYTES);
        assert!(!first.calls.is_empty() && first.omitted > 0);
        assert_eq!(first.calls.len() as u64 + first.omitted, 1000);
        // Each later Thread is either in the list with its count or flagged.
        assert!(page.incomplete || page.threads.len() == 3);
        // A wait for one Thread has the whole limit for it.
        let page = clock.lock().open_calls_page(&["x".repeat(128)]);
        assert_eq!((page.threads[0].calls.len(), page.incomplete), (1, false));
        // Threads beyond the limit are flagged, never silently absent.
        let ids: Vec<_> = (0..600).map(|i| format!("{i:0128}")).collect();
        let crowd: Vec<_> = ids.iter().map(|id| clock.open_calls(id, "a")).collect();
        for guard in &crowd {
            guard.enter("c", &call("short"), chrono::Utc::now());
        }
        let page = clock.lock().open_calls_page(&ids);
        assert!(page.incomplete && page.threads.len() < ids.len());
        assert_eq!(page.threads[0].thread_id, ids[0]);
    }

    fn args(thread: &str, change_cursor: Option<&str>, calls: bool) -> EventsWaitArgs {
        EventsWaitArgs {
            execution_thread_id: None,
            change_cursor: change_cursor.map(str::to_owned),
            thread_ids: vec![thread.into()],
            timeout_ms: 0,
            include_text: !calls,
            include_reasoning_activity: false,
            include_output: false,
            include_calls: calls,
            history_thread_ids: Vec::new(),
            outputs_thread_ids: Vec::new(),
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
        }
    }

    async fn request(control: &Arc<Control>, command: Command) -> Value {
        let id = control.store.operation_epoch.mint();
        let response = control.request(Request::new(id, command)).await;
        response
            .result
            .unwrap_or_else(|| panic!("{:?}", response.error))
    }

    async fn wait(control: &Arc<Control>, args: EventsWaitArgs) -> EventsWaitResult {
        serde_json::from_value(request(control, Command::EventsWait(args)).await).unwrap()
    }

    #[tokio::test]
    async fn only_waits_that_asked_are_answered_and_deletion_ends_the_entry() {
        crate::test_watchdog::watchdog("open calls wake their own waits", async {
            let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
            let thread = async || {
                let created = Command::ThreadCreate(crate::protocol::ThreadCreateArgs {
                    agents: None,
                    connection: None,
                    cwd: None,
                    model: None,
                    effort: None,
                    parent_thread_id: None,
                });
                request(&control, created).await["thread_id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            let (busy, other) = (thread().await, thread().await);
            let guard = control.change_clock.open_calls(&busy, "attempt");
            let base = wait(&control, args(&busy, None, true)).await;
            assert_eq!(base.open_calls, Some(vec![]));
            let cursor = base.change_cursor;
            let park = |args: EventsWaitArgs| {
                let control = control.clone();
                let args = EventsWaitArgs {
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                    ..args
                };
                tokio::spawn(async move { wait(&control, args).await })
            };
            let asked = park(args(&busy, Some(&cursor), true));
            let text_only = park(args(&busy, Some(&cursor), false));
            let unrelated = park(args(&other, Some(&cursor), true));
            for key in [
                Key::OpenCalls(Some(busy.clone())),
                Key::Live(Some(busy.clone())),
                Key::OpenCalls(Some(other.clone())),
            ] {
                crate::test_watchdog::wait_for_condition("the wait is parked", async || {
                    control.waits.keyed.has_subscriber(&key).then_some(())
                })
                .await
                .unwrap();
            }
            guard.enter("call", &call("Bash"), chrono::Utc::now());
            let entered = asked.await.unwrap();
            assert_eq!(entered.status, EventsWaitStatus::Text);
            assert!(entered.changes.is_empty());
            assert_eq!(entered.open_calls.unwrap()[0].calls[0].id, "call");
            // The lane ends while the client is between two waits.
            drop(guard);
            let ended = wait(&control, args(&busy, Some(&entered.change_cursor), true)).await;
            assert_eq!(
                (ended.status, ended.open_calls),
                (EventsWaitStatus::Text, Some(vec![]))
            );
            let guard = control.change_clock.open_calls(&busy, "next");
            guard.enter("call", &call("Bash"), chrono::Utc::now());
            let entered = wait(&control, args(&busy, Some(&ended.change_cursor), true)).await;
            // A list that is not empty is no change by itself.
            let quiet = wait(&control, args(&busy, Some(&entered.change_cursor), true)).await;
            assert_eq!(quiet.status, EventsWaitStatus::Timeout);
            assert_eq!(quiet.open_calls.unwrap().len(), 1);
            // The other two return once, for a Thread change, so they stayed parked.
            control.change_clock.record(&busy);
            control.change_clock.record(&other);
            let text_only = text_only.await.unwrap();
            assert_eq!(
                (text_only.status, text_only.open_calls),
                (EventsWaitStatus::Changed, None)
            );
            let unrelated = unrelated.await.unwrap();
            assert_eq!(
                (unrelated.status, unrelated.open_calls),
                (EventsWaitStatus::Changed, Some(vec![]))
            );
            // A cut page carries no list; the page that reaches the head does.
            let before = wait(&control, args(&busy, None, true)).await.change_cursor;
            for index in 0..=crate::protocol::MAX_EVENT_CHANGES {
                control.change_clock.record(&format!("noise-{index}"));
            }
            let all = |cursor: &str| EventsWaitArgs {
                thread_ids: Vec::new(),
                ..args(&busy, Some(cursor), true)
            };
            let cut = wait(&control, all(&before)).await;
            assert!(cut.more && cut.open_calls.is_none());
            let rest = wait(&control, all(&cut.change_cursor)).await;
            assert!(!rest.more);
            assert_eq!(rest.open_calls.unwrap().len(), 1);

            let delete = Command::ThreadDelete(ThreadDeleteArgs {
                thread_id: busy.clone(),
                descendants: false,
                preview_marker: None,
            });
            request(&control, delete).await;
            guard.enter("late", &call("Bash"), chrono::Utc::now());
            let deleted = wait(&control, args(&busy, Some(&rest.change_cursor), true)).await;
            assert_eq!(deleted.changes[0].thread_id, busy);
            assert_eq!(deleted.open_calls, Some(vec![]));
            drop(guard);
            server.shutdown().await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// One commit that changes only "thread", so its History image is offered.
    fn save_node(
        clock: &ChangeClock,
        db: &mut rusqlite::Connection,
        texts: &[&str],
        shape: impl Fn(SelectedHistoryImage) -> SelectedHistoryImage,
    ) {
        let output: Vec<_> = texts
            .iter()
            .map(|text| {
                json!({"type":"message","role":"assistant","content":[
                    {"type":"output_text","text":text}]})
            })
            .collect();
        let tx = db.transaction().unwrap();
        let append = crate::history::append_node_with_cut(
            &tx,
            "thread",
            "node",
            None,
            "assistant_response",
            &json!({"output": output}),
            "now",
        )
        .unwrap();
        tx.commit().unwrap();
        clock.record_with_history(
            ["thread"],
            |_| crate::control::db::committed_summary(db, "thread"),
            None,
            Some(super::super::SelectedPathMutation::saved(
                "thread",
                super::super::HistoryMutation::rewritten(db, "thread"),
            )),
            None,
            |display| append.image(db, "thread", "node", display).map(&shape),
            None,
        );
    }

    /// The list takes its space only in the reply that carries it.
    #[tokio::test]
    async fn only_a_reply_with_the_list_leaves_out_the_largest_image() {
        crate::test_watchdog::watchdog("the largest image", async {
            let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
            let guard = control.change_clock.open_calls("thread", "attempt");
            guard.enter("call", &call("Bash"), chrono::Utc::now());
            let cursor = wait(&control, args("thread", None, true))
                .await
                .change_cursor;
            let [plain, asked] = [false, true].map(|calls| {
                let control = control.clone();
                let args = EventsWaitArgs {
                    timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
                    history_thread_ids: vec!["thread".into()],
                    ..args("thread", Some(&cursor), calls)
                };
                tokio::spawn(async move { wait(&control, args).await })
            });
            for key in [
                Key::Live(Some("thread".into())),
                Key::OpenCalls(Some("thread".into())),
            ] {
                crate::test_watchdog::wait_for_condition("the wait is parked", async || {
                    control.waits.keyed.has_subscriber(&key).then_some(())
                })
                .await
                .unwrap();
            }
            let clock = control.change_clock.clone();
            owner
                .db
                .call(move |db| {
                    save_node(&clock, db, &["saved"], |mut image| {
                        let room = super::super::MAX_EVENT_HISTORY_BYTES - encoded(&image);
                        image.row.excerpt.push_str(&"h".repeat(room));
                        image
                    });
                    Ok(())
                })
                .await
                .unwrap();
            let [plain, asked] = [plain.await.unwrap(), asked.await.unwrap()];
            assert_eq!(plain.open_calls, None);
            assert!(plain.changes[0].history.is_some());
            assert_eq!(asked.open_calls.unwrap()[0].calls[0].id, "call");
            let change = &asked.changes[0];
            assert_eq!(change.thread_id, "thread");
            assert!(change.history_revision.is_some() && change.history.is_none());
            drop(guard);
            server.shutdown().await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    /// A parked wait gets everything one reply can admit: full live text,
    /// summaries, more calls than fit and a large History image.
    async fn fullest_reply() {
        const CALLS: usize = 300;
        let (_root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let clock = &control.change_clock;
        let baseline = wait(&control, args("thread", None, true)).await;
        let asked = EventsWaitArgs {
            thread_ids: Vec::new(),
            timeout_ms: crate::protocol::DEFAULT_WAIT_TIMEOUT_MS,
            include_text: true,
            history_thread_ids: vec!["thread".into()],
            ..args("thread", Some(&baseline.change_cursor), true)
        };
        let (admitted, ready) = tokio::sync::oneshot::channel();
        let (deliver, resume) = tokio::sync::oneshot::channel();
        let probe = crate::control::EventsWaitAdmission {
            args: asked.clone(),
            admitted,
            resume: Some(resume),
        };
        let free = control.events_wait_admission.lock().unwrap().replace(probe);
        assert!(free.is_none());
        let reply = tokio::spawn({
            let control = control.clone();
            let id = control.store.operation_epoch.mint();
            async move {
                control
                    .request(Request::new(id, Command::EventsWait(asked)))
                    .await
            }
        });
        ready.await.unwrap();
        let ids: Vec<_> = (0..super::super::MAX_LIVE_TEXT_ATTEMPTS)
            .map(|index| format!("{index:0128}"))
            .collect();
        // Control characters take six JSON bytes each: the worst live text.
        let worst = "\u{1}".repeat(MAX_ATTEMPT_TEXT_BYTES);
        let live: Vec<_> = ids.iter().map(|id| clock.live_text_guard(id, id)).collect();
        assert!(live.iter().all(|guard| guard.record(0, &worst, false)));
        let running: Vec<_> = ids.iter().map(|id| clock.open_calls(id, id)).collect();
        let long = json!({
            "name": "n".repeat(MAX_NAME_BYTES),
            "arguments": json!({"description": "\u{1}".repeat(80)}).to_string(),
        });
        for index in 0..CALLS {
            for guard in &running {
                guard.enter(&index.to_string(), &long, chrono::Utc::now());
            }
        }
        let publisher = clock.clone();
        owner
            .db
            .call(move |db| {
                let others: Vec<_> = (0..60).map(|index| format!("other-{index}")).collect();
                publisher.record_with_history(
                    others.iter().map(String::as_str),
                    |id| {
                        let mut row = crate::control::db::committed_summary(db, "thread")?;
                        row.summary.thread_id = id.into();
                        row.summary.title = "t".repeat(2048);
                        Some(row)
                    },
                    None,
                    None,
                    None,
                    |_| None,
                    None,
                );
                let text = "h".repeat(crate::history::items::ITEM_TEXT_BYTES);
                let mut texts = vec![text.as_str(); 34];
                texts.push("the end of the image");
                save_node(&publisher, db, &texts, |image| image);
                Ok(())
            })
            .await
            .unwrap();
        deliver.send(()).unwrap();
        let response = reply.await.unwrap();
        let frame = crate::protocol::encode_frame(&response).expect("the reply fits its frame");
        assert!(frame.len() <= crate::protocol::MAX_FRAME_BYTES + 4);
        let reply: EventsWaitResult = serde_json::from_value(response.result.unwrap()).unwrap();
        // Live text keeps its newest part.
        let text = reply.live_text.unwrap();
        let shown = &text[0].deltas.last().unwrap().text;
        assert!(!shown.is_empty() && worst.ends_with(shown.as_str()));
        let saved = reply.changes.iter().find(|row| row.thread_id == "thread");
        let image = serde_json::to_string(&saved.unwrap().history).unwrap();
        assert!(image.contains("the end of the image"));
        // The oldest calls of the oldest Threads; what is left out is told.
        let listed = reply.open_calls.unwrap();
        assert!(!listed.is_empty() && listed.len() < ids.len());
        assert!(reply.open_calls_incomplete);
        for (row, thread) in listed.iter().zip(&ids) {
            assert_eq!(&row.thread_id, thread);
            assert_eq!(row.calls.len() + row.omitted as usize, CALLS);
            for (index, call) in row.calls.iter().enumerate() {
                assert_eq!(call.id, index.to_string());
            }
        }
        assert!(!listed[0].calls.is_empty() && listed[0].omitted > 0);
        drop((live, running));
        server.shutdown().await.unwrap();
        control.shutdown().await.unwrap();
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn the_fullest_reply_keeps_its_calls_and_fits_one_frame() {
        crate::test_watchdog::watchdog("the fullest reply", fullest_reply())
            .await
            .unwrap();
    }
}
