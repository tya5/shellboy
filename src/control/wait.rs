//! Bounded-duration explicit observations without resource dependency policy.
pub(crate) mod wakes;
use super::{Control, foreground::ForegroundSlot};
use crate::protocol::*;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use shellboy_protocol::shell_reply::ShellWait;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

struct WaitKeys<'a>(&'a str);
impl<'a> WaitKeys<'a> {
    fn new(operation: &'a str) -> Self {
        Self(operation)
    }
    fn pending(self) -> String {
        format!("wait.pending.{}", self.0)
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod metadata_keys_tests {
    use super::WaitKeys;
    #[test]
    fn pending_wait_key_keeps_owner_and_operation_bytes() {
        assert_eq!(
            WaitKeys::new("owner:operation:日本").pending(),
            "wait.pending.owner:operation:日本"
        );
        assert_eq!(WaitKeys::new("").pending(), "wait.pending.");
    }
}

type Result<T> = std::result::Result<T, ApiError>;
const WAIT_BINDING_BYTES: usize = r#","turn_wait_generation":9223372036854775807"#.len();
#[derive(Default)]
pub(super) struct WaitRegistry {
    pub(super) keyed: wakes::Wakes,
    #[cfg(test)]
    pub(super) output_commits: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(super) output_save_micros: StdMutex<Vec<u128>>,
    #[cfg(test)]
    parked_operations: StdMutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    #[cfg(test)]
    committed_registrations: StdMutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    #[cfg(test)]
    bound_operations: StdMutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    entries: Arc<StdMutex<HashMap<String, Registration>>>,
}
impl WaitRegistry {
    pub(super) fn new(keyed: wakes::Wakes) -> Self {
        Self {
            keyed,
            ..Self::default()
        }
    }
}
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
impl Control {
    pub(super) fn observe_wait_park(&self, operation: &str) -> tokio::sync::oneshot::Receiver<()> {
        let (parked, observed) = tokio::sync::oneshot::channel();
        assert!(
            self.waits
                .parked_operations
                .lock()
                .unwrap()
                .insert(operation.into(), parked)
                .is_none()
        );
        observed
    }

    fn observe_wait_binding(&self, operation: &str) -> tokio::sync::oneshot::Receiver<()> {
        let (bound, observed) = tokio::sync::oneshot::channel();
        assert!(
            self.waits
                .bound_operations
                .lock()
                .unwrap()
                .insert(operation.into(), bound)
                .is_none()
        );
        observed
    }

    pub(crate) fn observe_wait_registrations<const N: usize>(
        &self,
        operations: [String; N],
    ) -> [tokio::sync::oneshot::Receiver<()>; N] {
        let mut observers = self.waits.committed_registrations.lock().unwrap();
        operations.map(|operation| {
            let (committed, observed) = tokio::sync::oneshot::channel();
            assert!(observers.insert(operation, committed).is_none());
            observed
        })
    }
}

#[derive(Clone)]
struct Registration {
    source: String,
}
struct Guard {
    entries: Arc<StdMutex<HashMap<String, Registration>>>,
    id: String,
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.entries
            .lock()
            .expect("wait registry poisoned")
            .remove(&self.id);
    }
}

/// The saved pending record fields that prove a live wait for one shell.
#[derive(serde::Deserialize)]
struct PendingRecord {
    operation_id: String,
    caller: Option<PendingCaller>,
    conditions: Vec<WaitCondition>,
    timeout_ms: u64,
    accepted_at: String,
}
#[derive(serde::Deserialize)]
struct PendingCaller {
    run_id: String,
    execution_id: String,
}
impl PendingRecord {
    /// The wait this record proves for `execution`: its caller's Run, accepted
    /// instant and wire fact.
    fn shell_wait(
        self,
        operation: &str,
        execution: &str,
    ) -> Option<(String, chrono::DateTime<chrono::FixedOffset>, ShellWait)> {
        let caller = self.caller?;
        let first = self.conditions.first()?.clone();
        let accepted = chrono::DateTime::parse_from_rfc3339(&self.accepted_at).ok()?;
        (self.operation_id == operation && caller.execution_id == execution).then(|| {
            (
                caller.run_id,
                accepted,
                ShellWait {
                    operation_id: self.operation_id,
                    accepted_at: self.accepted_at,
                    timeout_ms: self.timeout_ms,
                    condition_count: u32::try_from(self.conditions.len()).unwrap_or(u32::MAX),
                    first_condition: first,
                },
            )
        })
    }
}

impl Control {
    /// Write `wait` on shell rows whose live registration matches its saved
    /// pending record (same operation, Run and shell), read on the inspection
    /// lane. Registrations exist only for admitted IPC waits, so the lookup is
    /// bounded by `MAX_WAIT_WORK`.
    pub(super) async fn project_shell_waits<'a>(
        &self,
        rows: impl IntoIterator<Item = &'a mut Value>,
        cancel: CancellationToken,
    ) -> Result<()> {
        let mut rows: Vec<_> = rows.into_iter().collect();
        let candidates: Vec<(String, String)> = {
            let entries = self.waits.entries.lock().expect("wait registry poisoned");
            entries
                .iter()
                .filter_map(|(operation, registration)| {
                    let execution = registration.source.strip_prefix("shell:")?;
                    rows.iter()
                        .any(|row| row["execution_id"] == execution)
                        .then(|| (operation.clone(), execution.to_owned()))
                })
                .collect()
        };
        if candidates.is_empty() {
            return Ok(());
        }
        let saved = super::db::read_only_with_cancel(
            &self.store.database,
            "ShellWait",
            Some(cancel),
            move |db| {
                let mut saved = Vec::new();
                for (operation, execution) in candidates {
                    let body: Option<String> = db
                        .query_row(
                            "SELECT value FROM app_meta WHERE key=?1",
                            [WaitKeys::new(&operation).pending()],
                            |row| row.get(0),
                        )
                        .optional()?;
                    let proved = body
                        .and_then(|body| serde_json::from_str::<PendingRecord>(&body).ok())
                        .and_then(|record| record.shell_wait(&operation, &execution));
                    if let Some((run, accepted, wait)) = proved {
                        saved.push((execution, run, accepted, wait));
                    }
                }
                Ok(saved)
            },
        )
        .await?;
        for row in &mut rows {
            let earliest = saved
                .iter()
                .filter(|(execution, run, ..)| {
                    row["execution_id"] == execution.as_str() && row["run_id"] == run.as_str()
                })
                .min_by_key(|(_, _, accepted, wait)| (*accepted, &wait.operation_id))
                .map(|(.., wait)| wait);
            if let Some(wait) = earliest {
                row["wait"] =
                    serde_json::to_value(wait).map_err(|_| invalid("cannot encode shell wait"))?;
            }
        }
        Ok(())
    }
}
struct Observation {
    matched: Vec<WaitCondition>,
    snapshot: Value,
    recovery: bool,
    unavailable: bool,
    interrupted: bool,
    cursor: Option<String>,
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(super) async fn observe(
    control: Arc<Control>,
    operation_id: String,
    args: WaitArgs,
    caller: Option<Origin>,
    disconnected: CancellationToken,
) -> Result<Value> {
    let mut observation = Lifetime::new(disconnected, None, None);
    observe_cancellable(control, operation_id, args, caller, &mut observation).await
}

pub(super) struct Lifetime {
    disconnected: CancellationToken,
    explicit: Option<CancellationToken>,
    admission: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl Lifetime {
    pub(super) fn new(
        disconnected: CancellationToken,
        explicit: Option<CancellationToken>,
        admission: Option<tokio::sync::OwnedSemaphorePermit>,
    ) -> Self {
        Self {
            disconnected,
            explicit,
            admission,
        }
    }

    pub(super) fn with_explicit(mut self, cancel: CancellationToken) -> Self {
        self.explicit = Some(cancel);
        self
    }

    pub(super) async fn cancelled(&self) {
        tokio::select! {
            _ = self.disconnected.cancelled() => {},
            _ = async {
                match &self.explicit {
                    Some(token) => token.cancelled().await,
                    None => std::future::pending().await,
                }
            } => {},
        }
    }

    fn status(&self) -> Option<WaitStatus> {
        if self
            .explicit
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            Some(WaitStatus::Cancelled)
        } else if self.disconnected.is_cancelled() {
            Some(WaitStatus::Interrupted)
        } else {
            None
        }
    }

    pub(super) fn finish(&mut self) {
        self.admission.take();
    }

    async fn storage<T: Send + 'static>(
        &self,
        database: &crate::storage::DbWorker,
        operation: impl FnOnce(
            &mut rusqlite::Connection,
        ) -> std::result::Result<T, crate::storage::StorageError>
        + Send
        + 'static,
    ) -> std::result::Result<T, crate::storage::StorageError> {
        let cancel = self.disconnected.child_token();
        let observed = async {
            database
                .admit_observation(None, cancel.clone(), operation)
                .await?
                .await
        };
        tokio::pin!(observed);
        tokio::select! {
            biased;
            _ = self.cancelled() => { cancel.cancel(); observed.await }
            result = &mut observed => result,
        }
    }
}

pub(super) async fn observe_cancellable(
    control: Arc<Control>,
    operation_id: String,
    args: WaitArgs,
    caller: Option<Origin>,
    lifetime: &mut Lifetime,
) -> Result<Value> {
    let foreground = if let Some(origin) = &caller {
        tokio::select! {
            biased;
            _ = lifetime.cancelled() => {
                lifetime.finish();
                return unobserved_cancellation(&args, args.settlement_cursor.clone(), lifetime.status());
            }
            slot = control.live.foreground_for_run(&origin.thread_id, &origin.run_id) => slot,
        }
    } else {
        None
    };
    let cleanup_id = operation_id.clone();
    let result = observe_inner(
        control.clone(),
        operation_id,
        args,
        caller.clone(),
        foreground.clone(),
        lifetime,
    )
    .await;
    // Storage acknowledged the end of observation; the runtime still owns settlement.
    lifetime.finish();
    let cleanup_caller = caller.clone();
    let changed_thread = caller.as_ref().map(|origin| origin.thread_id.clone());
    let clock = control.change_clock.clone();
    let changed = control
        .store
        .database
        .call(move |db| {
            let tx = db.transaction()?;
            let key = WaitKeys::new(&cleanup_id).pending();
            let generation: Option<i64> = tx.query_row("SELECT json_extract(value,'$.turn_wait_generation') FROM app_meta WHERE key=?1",[&key],|r|r.get(0)).optional()?.flatten();
            let removed = tx.execute("DELETE FROM app_meta WHERE key=?1", [&key])?;
            let changed = if let (Some(origin),Some(foreground),Some(generation)) = (cleanup_caller,foreground,generation) {
                foreground.with_current(&origin.execution_id, || {
                    tx.execute("UPDATE turn SET state='running' WHERE id=?1 AND generation=?2 AND state='waiting' AND EXISTS(SELECT 1 FROM run WHERE id=?3 AND state='live') AND NOT EXISTS(SELECT 1 FROM app_meta WHERE key>='wait.pending.' AND key<'wait.pending/' AND json_extract(value,'$.caller.turn_id')=?1 AND json_extract(value,'$.caller.execution_id')=?4 AND json_extract(value,'$.turn_wait_generation')=?2)",rusqlite::params![origin.turn_id,generation,origin.run_id,origin.execution_id])
                }).unwrap_or(Ok(0))?
            } else { 0 };
            tx.commit()?;
            if (removed > 0 || changed > 0) && let Some(thread) = &changed_thread {
                clock.record_committed([thread.as_str()], |id| super::db::committed_summary(db, id));
            }
            Ok(removed > 0 || changed > 0)
        })
        .await
        .map_err(crate::app::storage_error)?;
    if changed && let Some(origin) = caller {
        control.notify_thread_changed(&origin.thread_id, false);
    }
    result
}

async fn observe_inner(
    control: Arc<Control>,
    operation_id: String,
    args: WaitArgs,
    caller: Option<Origin>,
    foreground: Option<Arc<ForegroundSlot>>,
    lifetime: &Lifetime,
) -> Result<Value> {
    if args.conditions.is_empty() {
        return Err(invalid("wait requires at least one condition"));
    }
    crate::thread_observation::validate(&args.conditions, args.settlement_cursor.as_deref())?;
    if let Some(origin) = &caller {
        let own = args.conditions.iter().any(|condition| match condition {
            WaitCondition::ThreadSettled { thread_ids, .. } => {
                thread_ids.contains(&origin.thread_id)
            }
            WaitCondition::RunEnded { run_id } => run_id == &origin.run_id,
            WaitCondition::TurnCompleted { turn_id } => turn_id == &origin.turn_id,
            WaitCondition::ShellEnded { execution_id }
            | WaitCondition::ShellOutput { execution_id, .. } => {
                execution_id == &origin.execution_id
            }
            _ => false,
        });
        if own {
            return Err(ApiError::new(
                ErrorCode::SelfWait,
                "Cannot wait for the invoking Thread, Run, Turn or shell",
            ));
        }
    }
    use wakes::Key;
    let mut keys = Vec::new();
    for condition in &args.conditions {
        match condition {
            WaitCondition::MessageDelivered { .. } => {}
            WaitCondition::ReplyReceived { message_id } => {
                keys.push(Key::Reply(message_id.clone()))
            }
            WaitCondition::ThreadSettled { thread_ids, .. } => {
                for thread in thread_ids {
                    keys.extend([
                        Key::ThreadSettled(thread.clone()),
                        Key::ThreadUnavailable(thread.clone()),
                    ]);
                }
            }
            WaitCondition::TurnCompleted { turn_id } => keys.push(Key::Turn(turn_id.clone())),
            WaitCondition::RunEnded { run_id } => keys.push(Key::Run(run_id.clone())),
            WaitCondition::ShellEnded { execution_id } => {
                keys.push(Key::ShellTerminal(execution_id.clone()))
            }
            WaitCondition::ShellOutput { execution_id, .. } => {
                keys.push(Key::ShellOutput(execution_id.clone()))
            }
        }
    }
    if let Some(caller) = &caller {
        keys.extend([
            Key::CallerInput(caller.thread_id.clone()),
            Key::Foreground(caller.execution_id.clone()),
        ]);
    }
    let subscription = Arc::new(control.waits.keyed.subscribe(keys));
    let mut thread_after = args.settlement_cursor.clone();
    let duration = Duration::from_millis(args.timeout_ms);
    let started = tokio::time::Instant::now();
    let mut guard = None;
    let mut initial = true;
    loop {
        let keyed = subscription.notify.notified();
        tokio::pin!(keyed);
        keyed.as_mut().enable();
        let registration = subscription.clone();
        let mut query = args.clone();
        query.settlement_cursor = thread_after.clone();
        let origin = caller.clone();
        let durable_id = operation_id.clone();
        let first = initial;
        #[cfg(test)]
        let registration_observers = control.clone();
        let observation = lifetime.storage(&control.store.database, move |db| {
                if first {
                    // Install the parent dependency before taking the predicate snapshot.
                    for condition in &query.conditions {
                        // Delivery commits already invalidate their recipient's saved state.
                        // Install that scoped key on the DB worker before the first snapshot.
                        if let WaitCondition::MessageDelivered { message_id } = condition {
                            let thread: Option<String> = db.query_row(
                                "SELECT target_thread_id FROM receipt WHERE message_node_id=?1",
                                [message_id], |row| row.get(0),
                            ).optional()?;
                            if let Some(thread) = thread {
                                registration.add([Key::Changed(Some(thread.clone())), Key::ThreadUnavailable(thread)]);
                            }
                            continue;
                        }
                        let (sql, id) = match condition {
                            WaitCondition::TurnCompleted { turn_id } => ("SELECT thread_id FROM turn WHERE id=?1", turn_id),
                            WaitCondition::RunEnded { run_id } => ("SELECT thread_id FROM run WHERE id=?1", run_id),
                            WaitCondition::ShellEnded { execution_id } | WaitCondition::ShellOutput { execution_id, .. } =>
                                ("SELECT r.thread_id FROM shell_execution s JOIN run r ON r.id=s.owner_run_id WHERE s.id=?1", execution_id),
                            _ => continue,
                        };
                        let thread = db.query_row(sql, [id], |row| row.get::<_, String>(0)).optional()?;
                        registration.add(thread.map(Key::ThreadUnavailable));
                    }
                }
                let tx=db.transaction()?;
                let observation=inspect(&tx,&query,origin.as_ref(),first);

                let persist = first && observation.as_ref().is_ok_and(|observation|outcome(&query,observation,None).is_ok_and(|value|value.is_none()));
                if persist {
                    let caller=origin.as_ref().map(|origin|json!({"thread_id":origin.thread_id,"run_id":origin.run_id,"turn_id":origin.turn_id,"execution_id":origin.execution_id}));
                    let body=json!({"operation_id":durable_id,"caller":caller,"conditions":query.conditions,"timeout_ms":query.timeout_ms,"after_cursor":observation.as_ref().ok().and_then(|o|o.cursor.as_ref()),"accepted_at":chrono::Utc::now().to_rfc3339()}).to_string();
                    if body.len().saturating_add(WAIT_BINDING_BYTES)>MAX_FRAME_BYTES{return Err(ApiError::new(ErrorCode::InputLimit,"Wait observation metadata exceeds the public frame bound").into());}
                    tx.execute("INSERT INTO app_meta(key,value)VALUES(?1,?2)",rusqlite::params![WaitKeys::new(&durable_id).pending(),body])?;
                }
                tx.commit()?;
                #[cfg(test)]
                if persist && let Some(observer) = registration_observers.waits.committed_registrations.lock().unwrap().remove(&durable_id) {
                    let _ = observer.send(());
                }
                observation.map_err(crate::storage::StorageError::from)
            })
        .await;
        if matches!(
            observation,
            Err(crate::storage::StorageError::ObservationCancelled)
        ) && let Some(status) = lifetime.status()
        {
            return unobserved_cancellation(&args, thread_after, Some(status));
        }
        let observation = observation.map_err(crate::app::storage_error)?;
        if observation.cursor.is_some() {
            thread_after = observation.cursor.clone();
        }
        if let Some(result) = outcome(&args, &observation, None)? {
            return Ok(result);
        }
        if (guard.is_none()
            || args
                .conditions
                .iter()
                .any(|condition| matches!(condition, WaitCondition::ReplyReceived { .. })))
            && let Some(caller) = &caller
        {
            let mut entries = control
                .waits
                .entries
                .lock()
                .expect("wait registry poisoned");
            let registration = Registration {
                source: format!("shell:{}", caller.execution_id),
            };
            entries.insert(operation_id.clone(), registration);
            if guard.is_none() {
                guard = Some(Guard {
                    entries: control.waits.entries.clone(),
                    id: operation_id.clone(),
                });
            }
        }
        if initial
            && guard.is_some()
            && let Some(origin) = &caller
        {
            // The initial pending record committed before installing the first
            // registration. Background observers have no Turn state transition
            // that could otherwise make this newly owned wait visible.
            control.changed(&origin.thread_id);
        }
        initial = false;
        if let Some(status) = lifetime.status() {
            return outcome(&args, &observation, Some(status))?
                .ok_or_else(|| invalid("wait cancellation did not produce a result"));
        }
        if started.elapsed() >= duration {
            return outcome(&args, &observation, Some(WaitStatus::Timeout))?
                .ok_or_else(|| invalid("wait deadline did not produce a result"));
        }
        if let (Some(origin), Some(foreground)) = (&caller, &foreground) {
            let thread = origin.thread_id.clone();
            let origin = origin.clone();
            let foreground = foreground.clone();
            let durable_id = operation_id.clone();
            let clock = control.change_clock.clone();
            #[cfg(test)]
            let binding_observers = control.clone();
            let changed = lifetime.storage(&control.store.database, move |db| {
                Ok(foreground.with_current(&origin.execution_id, || {
                    let tx = db.transaction()?;
                    let generation: Option<i64> = tx.query_row(
                        "SELECT u.generation FROM turn u JOIN run r ON r.id=u.run_id JOIN shell_execution s ON s.turn_id=u.id AND s.owner_run_id=r.id JOIN tool_call c ON c.operation_id=s.id JOIN tool_group g ON g.id=c.group_id JOIN model_attempt a ON a.id=g.attempt_id WHERE u.id=?1 AND r.id=?2 AND r.thread_id=?3 AND s.id=?4 AND u.state IN ('running','waiting') AND r.state='live' AND s.state IN ('starting','running') AND c.state='running' AND g.state='running' AND a.generation=u.generation",
                        rusqlite::params![origin.turn_id,origin.run_id,origin.thread_id,origin.execution_id], |row| row.get(0),
                    ).optional()?;
                    let changed = if let Some(generation) = generation {
                        tx.execute("UPDATE app_meta SET value=json_set(value,'$.turn_wait_generation',?2) WHERE key=?1 AND json_extract(value,'$.turn_wait_generation') IS NOT ?2",rusqlite::params![WaitKeys::new(&durable_id).pending(),generation])?;
                        tx.execute("UPDATE turn SET state='waiting' WHERE id=?1 AND generation=?2 AND state='running'",rusqlite::params![origin.turn_id,generation])?
                    } else { 0 };
                    tx.commit()?;
                    #[cfg(test)]
                    if generation.is_some() && let Some(ack) = binding_observers.waits.bound_operations.lock().unwrap().remove(&durable_id) {
                        let _ = ack.send(());
                    }
                    if changed > 0 {
                        clock.record_committed([origin.thread_id.as_str()], |id| super::db::committed_summary(db, id));
                    }
                    Ok::<_,rusqlite::Error>(changed > 0)
                }).unwrap_or(Ok(false))?)
            }).await;
            if matches!(
                changed,
                Err(crate::storage::StorageError::ObservationCancelled)
            ) && let Some(status) = lifetime.status()
            {
                return outcome(&args, &observation, Some(status))?
                    .ok_or_else(|| invalid("wait cancellation did not produce a result"));
            }
            let changed = changed.map_err(crate::app::storage_error)?;
            if changed {
                control.notify_thread_changed(&thread, false);
            }
        }
        #[cfg(test)]
        {
            if let Some(ack) = control
                .waits
                .parked_operations
                .lock()
                .unwrap()
                .remove(&operation_id)
            {
                let _ = ack.send(());
            }
        }
        tokio::select! {
            _=keyed=>{},
            _=lifetime.cancelled()=>return outcome(&args,&observation,lifetime.status())?.ok_or_else(||invalid("wait cancellation did not produce a result")),
            _=tokio::time::sleep(duration.saturating_sub(started.elapsed()).min(Duration::from_secs(86_400)))=>{},
            _=control.stop.cancelled()=>return outcome(&args,&observation,Some(WaitStatus::Interrupted))?.ok_or_else(||invalid("shutdown wait result missing")),
        }
    }
}
fn unobserved_cancellation(
    args: &WaitArgs,
    cursor: Option<String>,
    status: Option<WaitStatus>,
) -> Result<Value> {
    outcome(
        args,
        &Observation {
            matched: Vec::new(),
            snapshot: json!({"conditions": []}),
            recovery: false,
            unavailable: false,
            interrupted: false,
            cursor,
        },
        status,
    )?
    .ok_or_else(|| invalid("wait cancellation did not produce a result"))
}

fn outcome(
    args: &WaitArgs,
    observation: &Observation,
    fallback: Option<WaitStatus>,
) -> Result<Option<Value>> {
    let status = if !observation.matched.is_empty() {
        Some(WaitStatus::Satisfied)
    } else if observation.unavailable {
        Some(WaitStatus::Unavailable)
    } else if observation.recovery {
        Some(WaitStatus::RecoveryWait)
    } else if observation.interrupted {
        Some(WaitStatus::Interrupted)
    } else {
        fallback
    };
    let Some(status) = status else {
        return Ok(None);
    };
    let reason = match status {
        WaitStatus::Timeout => Some(crate::protocol::wait_timeout_reason(args.timeout_ms)),
        WaitStatus::Cancelled => Some("observation cancelled; targets continue".into()),
        WaitStatus::Interrupted => Some("observation interrupted; targets continue".into()),
        WaitStatus::RecoveryWait => Some("target requires an explicit recovery decision".into()),
        WaitStatus::Unavailable => Some("a wait target became unavailable".into()),
        _ => None,
    };
    serde_json::to_value(WaitResult {
        status,
        matched: observation.matched.clone(),
        snapshot: observation.snapshot.clone(),
        settlement_cursor: observation.cursor.clone(),
        reason,
        hint: None,
        admission_wait_ms: None,
        admission_refusals: None,
    })
    .map(Some)
    .map_err(|_| invalid("cannot encode wait snapshot"))
}

fn inspect(
    db: &Connection,
    args: &WaitArgs,
    caller: Option<&Origin>,
    initial: bool,
) -> Result<Observation> {
    let mut observation = Observation {
        matched: vec![],
        snapshot: Value::Null,
        recovery: false,
        unavailable: false,
        interrupted: false,
        cursor: None,
    };
    let thread_report = crate::thread_observation::observe(
        db,
        &args.conditions,
        args.settlement_cursor.as_deref(),
        initial,
    )?;
    let mut snapshots = Vec::new();
    let mut tail_bytes = super::output::MAX_TAIL_BYTES as u32;
    for condition in &args.conditions {
        match condition {
            WaitCondition::MessageDelivered { message_id } => {
                let target = db.query_row(
                    "SELECT r.state, COALESCE(json_extract(r.result_json,'$.to_human')=1,0), t.deleted_at IS NULL AND t.id IS NOT NULL FROM receipt r LEFT JOIN thread t ON t.id=r.target_thread_id WHERE r.message_node_id=?1",
                    [message_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, bool>(2)?)),
                ).optional().map_err(sql_error)?;
                match target {
                    Some((_, true, _)) => return Err(invalid("message is not model input")),
                    Some((state, false, true)) => {
                        if state == "applied" {
                            observation.matched.push(condition.clone());
                        } else if state == "cancelled" {
                            observation.unavailable = true;
                        }
                        snapshots.push(json!({"type":"message_delivered","message_id":message_id,"state":state}));
                    }
                    _ => missing(&mut observation, initial, "Message", message_id)?,
                }
            }
            WaitCondition::ReplyReceived { message_id } => {
                let row = db
                    .query_row(
                        "SELECT r.result_json FROM receipt r WHERE r.message_node_id=?1",
                        [message_id],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()
                    .map_err(sql_error)?;
                if let Some(saved) = row {
                    let saved: Value = saved
                        .as_deref()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or(Value::Null);
                    if saved["expect_reply"] != true {
                        return Err(invalid("message does not expect a reply"));
                    }
                    let reply = &saved["reply"];
                    let state = reply["state"].as_str().unwrap_or("pending");
                    snapshots.push(json!({"type":"reply","message_id":message_id,"state":state,"reply_node_id":reply["node_id"],"at":reply["at"],"by":reply["by"]}));
                    if !super::reply::is_open(Some(state)) {
                        observation.matched.push(condition.clone());
                    }
                } else {
                    missing(&mut observation, initial, "Message", message_id)?;
                }
            }
            WaitCondition::ThreadSettled { thread_ids, states } => {
                let report = thread_report.as_ref().expect("Thread condition projection");
                let changes: Vec<_> = report
                    .changes
                    .iter()
                    .filter(|change| {
                        thread_ids.iter().any(|id| change["thread_id"] == *id)
                            && states.iter().any(|state| change["state"] == *state)
                    })
                    .cloned()
                    .collect();
                if !changes.is_empty() {
                    observation.matched.push(condition.clone());
                }
                let mut snapshot = json!({"type":"thread_settled","thread_ids":thread_ids,"states":states,"changes":changes});
                let shells = owned_live_shells(db, thread_ids)?;
                if !shells.is_empty() {
                    snapshot["owned_shells"] = json!(shells);
                }
                snapshots.push(snapshot);
            }
            WaitCondition::TurnCompleted { turn_id } => {
                let row=db.query_row("SELECT u.state,u.run_id,u.answer_node_id,t.deleted_at FROM turn u JOIN thread t ON t.id=u.thread_id WHERE u.id=?1",[turn_id],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<String>>(2)?,row.get::<_,Option<String>>(3)?))).optional().map_err(sql_error)?;
                if let Some((state, run, answer, deleted)) = row {
                    snapshots.push(json!({"type":"turn","turn_id":turn_id,"run_id":run,"state":state,"end_message_node_id":answer,"unavailable":deleted.is_some()}));
                    if deleted.is_some() {
                        observation.unavailable = true;
                    } else if terminal(&state) {
                        observation.matched.push(condition.clone());
                    } else if state == "recovery_wait" {
                        observation.recovery = true;
                    }
                } else {
                    missing(&mut observation, initial, "Turn", turn_id)?;
                }
            }
            WaitCondition::RunEnded { run_id } => {
                let row=db.query_row("SELECT r.state,t.deleted_at,EXISTS(SELECT 1 FROM turn WHERE run_id=r.id AND state='recovery_wait') FROM run r JOIN thread t ON t.id=r.thread_id WHERE r.id=?1",[run_id],|row|Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?,row.get::<_,bool>(2)?))).optional().map_err(sql_error)?;
                if let Some((state, deleted, recovery)) = row {
                    snapshots.push(json!({"type":"run","run_id":run_id,"state":state,"recovery_wait":recovery,"unavailable":deleted.is_some()}));
                    if deleted.is_some() {
                        observation.unavailable = true;
                    } else if terminal(&state) {
                        observation.matched.push(condition.clone());
                    } else if recovery {
                        observation.recovery = true;
                    }
                } else {
                    missing(&mut observation, initial, "Run", run_id)?;
                }
            }
            WaitCondition::ShellEnded { execution_id }
            | WaitCondition::ShellOutput { execution_id, .. } => {
                let row=db.query_row(&format!("SELECT s.state,s.owner_run_id,s.exit_code,s.output_complete,t.deleted_at {} JOIN thread t ON t.id={} WHERE s.id=?1",super::output::SHELL_THREAD_JOIN,super::output::SHELL_THREAD_ID),[execution_id],|row|Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?,row.get::<_,Option<i32>>(2)?,row.get::<_,Option<bool>>(3)?,row.get::<_,Option<String>>(4)?))).optional().map_err(sql_error)?;
                if let Some((state, run, exit, complete, deleted)) = row {
                    let mut snapshot = json!({"type":"shell","execution_id":execution_id,"run_id":run,"state":state,"exit_code":exit,"output_complete":complete,"unavailable":deleted.is_some()});
                    if deleted.is_some() {
                        observation.unavailable = true;
                    } else if let WaitCondition::ShellOutput { cursor, .. } = condition {
                        if super::output::wait_position(db, execution_id, cursor)? {
                            observation.matched.push(condition.clone());
                        }
                    } else if terminal(&state) {
                        observation.matched.push(condition.clone());
                        if tail_bytes == 0 {
                            snapshot["output_tail_unavailable"] = json!("wait_budget_exhausted");
                        } else {
                            let args = ShellReadArgs {
                                execution_id: execution_id.clone(),
                                expected_owner: None,
                                tail: true,
                                segments: false,
                                cursor: None,
                                encoding: None,
                                limit_bytes: tail_bytes,
                            };
                            match super::output::read_tail(
                                db,
                                &args,
                                None,
                                super::output::StreamSelection::Both,
                            ) {
                                Ok(tail) => {
                                    tail_bytes -= tail.raw_bytes as u32;
                                    snapshot["output_tail"] = json!(tail);
                                }
                                Err(error) if error.code == ErrorCode::OutputExpired => {
                                    snapshot["output_tail_unavailable"] = json!(error.code);
                                }
                                Err(error) => return Err(error),
                            }
                        }
                    } else if matches!(state.as_str(), "starting" | "running" | "stopping") {
                        snapshot["notice"] = json!("wait ended, target still running");
                    }
                    snapshots.push(snapshot);
                } else {
                    missing(&mut observation, initial, "shell", execution_id)?;
                }
            }
        }
    }
    if let Some(caller) = caller {
        observation.interrupted=db.query_row("SELECT EXISTS(SELECT 1 FROM receipt WHERE target_thread_id=?1 AND state='accepted')",[&caller.thread_id],|row|row.get(0)).map_err(sql_error)?;
    }
    observation.snapshot = json!({"conditions":snapshots});
    if let Some(report) = thread_report {
        observation.snapshot["changes"] = json!(report.changes);
        observation.snapshot["more"] = json!(report.more);
        observation.unavailable |= report.unavailable;
        observation.snapshot["thread_unavailable"] = json!(report.unavailable);
        observation.cursor = Some(report.cursor);
    }
    Ok(observation)
}
/// Live shells that keep a watched Thread's Run from completing: saved
/// execution ID and elapsed time only, bounded, so a parent that is still
/// waiting can see why without a separate query.
fn owned_live_shells(db: &Connection, thread_ids: &[String]) -> Result<Vec<Value>> {
    const LIMIT: usize = 16;
    let observed = chrono::Utc::now();
    let mut shells = Vec::new();
    let mut statement = db
        .prepare("SELECT s.id,r.id FROM run r JOIN shell_execution s ON s.owner_run_id=r.id WHERE r.thread_id=?1 AND r.state IN ('live','stopping') AND s.state IN ('starting','running','stopping') ORDER BY s.started_at,s.id LIMIT ?2")
        .map_err(sql_error)?;
    for thread in thread_ids {
        let rows = statement
            .query_map(
                rusqlite::params![thread, (LIMIT - shells.len()) as i64],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .map_err(sql_error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sql_error)?;
        for (execution, run) in rows {
            let elapsed = crate::shell::timing::read(db, &execution, observed)
                .map_err(sql_error)?
                .elapsed_ms;
            shells.push(json!({"thread_id":thread,"run_id":run,"execution_id":execution,"elapsed_ms":elapsed}));
        }
        if shells.len() >= LIMIT {
            break;
        }
    }
    Ok(shells)
}
fn missing(observation: &mut Observation, initial: bool, kind: &str, id: &str) -> Result<()> {
    if initial {
        return Err(ApiError::new(
            ErrorCode::TargetUnavailable,
            format!("unknown {kind} wait target"),
        )
        .details(json!({"target_id":id})));
    }
    observation.unavailable = true;
    Ok(())
}
fn terminal(state: &str) -> bool {
    matches!(state, "completed" | "stopped" | "failed" | "exited")
}
fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn sql_error(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, format!("wait database observation failed: {error}"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::wakes::Key;
    use super::*;
    use crate::app::DataOwner;

    async fn fixture() -> (tempfile::TempDir, DataOwner, Arc<Control>) {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(
            Some(config),
            Some(directory.path().join("data")),
            directory.path().to_path_buf(),
        )
        .await
        .unwrap();
        let control = Control::new(&owner, directory.path().to_path_buf());
        control.store.database.call(|db| {
            let tx=db.transaction()?;
            for (thread,run,turn,shell) in [("parent","rp","tp","sp"),("a","ra","ta","sa"),("b","rb","tb","sb")] {
                tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES(?1,'/','/AGENTS.md','','','now')",[thread])?;
                tx.execute("INSERT INTO run(id,thread_id,state,created_at) VALUES(?1,?2,'live','now')",rusqlite::params![run,thread])?;
                tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES(?1,?2,?3,'running','now')",rusqlite::params![turn,thread,run])?;
                tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES(?1,?2,?3,?1,'running','/','{}','UTF-8','UTF-8','open','now')",rusqlite::params![shell,run,turn])?;
            }
            tx.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)VALUES('sa2','ra','ta','sa2','running','/','{}','UTF-8','UTF-8','open','now')",[])?;
            tx.commit()?;Ok(())
        }).await.unwrap();
        (directory, owner, control)
    }
    fn origin(thread: &str, run: &str, turn: &str, shell: &str) -> Origin {
        Origin {
            instance_id: "fixture".into(),
            thread_id: thread.into(),
            run_id: run.into(),
            turn_id: turn.into(),
            execution_id: shell.into(),
            token: "fixture".into(),
        }
    }
    fn args(condition: WaitCondition, timeout_ms: u64) -> WaitArgs {
        WaitArgs {
            settlement_cursor: None,
            conditions: vec![condition],
            timeout_ms,
        }
    }
    #[tokio::test]
    async fn shell_completion_wait_reports_terminal_evidence_when_output_is_bounded_or_expired() {
        let (_directory, owner, control) = fixture().await;
        let condition = |execution_id: &str| WaitCondition::ShellEnded {
            execution_id: execution_id.into(),
        };
        owner.db.call(|db| {
            let body = format!("{}last line", "x".repeat(crate::control::output::MAX_TAIL_BYTES));
            for shell in ["sa", "sb"] {
                db.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES(?1,0,'stdout',0,?2,'now')", rusqlite::params![shell, body.as_bytes()])?;
                db.execute("UPDATE shell_execution SET state='exited',exit_code=7,output_complete=1,saved_sequence=1 WHERE id=?1", [shell])?;
            }
            db.execute("UPDATE shell_execution SET state='exited',exit_code=9,output_complete=1,saved_sequence=1,raw_tombstone=?1 WHERE id='sp'", [r#"{"reason":"raw_retention_age"}"#])?;
            Ok(())
        }).await.unwrap();
        let settled = observe(
            control.clone(),
            "settled-shells".into(),
            WaitArgs {
                conditions: vec![condition("sp"), condition("sa"), condition("sb")],
                timeout_ms: 0,
                settlement_cursor: None,
            },
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(settled["status"], "satisfied");
        assert_eq!(settled["matched"].as_array().unwrap().len(), 3);
        let snapshots = settled["snapshot"]["conditions"].as_array().unwrap();
        let expired = &snapshots[0];
        assert_eq!(expired["execution_id"], "sp");
        assert_eq!(expired["exit_code"], 9);
        assert_eq!(expired["output_tail_unavailable"], "output_expired");
        assert!(expired.get("output_tail").is_none());
        let first = &snapshots[1];
        assert_eq!(first["execution_id"], "sa");
        assert_eq!(first["state"], "exited");
        assert_eq!(first["exit_code"], 7);
        assert!(first.get("notice").is_none());
        let tail = &first["output_tail"];
        assert!(tail["text"].as_str().unwrap().ends_with("last line"));
        assert_eq!(tail["raw_bytes"], crate::control::output::MAX_TAIL_BYTES);
        assert_eq!(tail["tail_skipped"], true);
        assert_eq!(snapshots[2]["execution_id"], "sb");
        assert_eq!(
            snapshots[2]["output_tail_unavailable"],
            "wait_budget_exhausted"
        );
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn ipc_model_thread_wait_rejects_a_condition_containing_its_own_thread() {
        crate::test_watchdog::watchdog("model Thread self-wait over IPC", async {
            let (_directory, owner, control) = fixture().await;
            let (send, receive) = tokio::sync::mpsc::channel(8);
            let server = crate::ipc::LocalServer::bind(&owner, send).await.unwrap();
            let serving = tokio::spawn(control.clone().serve(receive));
            let mut caller = origin("parent", "rp", "tp", "sp");
            caller.instance_id = owner.instance_id.clone();
            control
                .origins
                .lock()
                .await
                .insert(caller.token.clone(), caller.clone().into());
            let command = Command::Wait(args(
                WaitCondition::ThreadSettled {
                    thread_ids: vec!["a".into(), "parent".into()],
                    states: vec!["completed".into()],
                },
                0,
            ));
            let result = crate::ipc::call(&owner.loaded.data_dir, command, None, Some(caller))
                .await
                .unwrap();
            server.shutdown().await.unwrap();
            serving.await.unwrap();
            control.shutdown().await.unwrap();
            owner.shutdown().await.unwrap();
            assert_eq!(result.error.unwrap().code, ErrorCode::SelfWait);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn ipc_shell_completion_reobserves_only_its_wait() {
        crate::test_watchdog::watchdog("keyed IPC shell waits", async {
            let (directory, owner, control) = fixture().await;
            let mut ipc = crate::ipc::TestServer::for_instance(&owner.instance_id);
            let (_unused, receive) = tokio::sync::mpsc::channel(1);
            let incoming = std::mem::replace(&mut ipc.incoming, receive);
            let dispatch = tokio::spawn(control.clone().serve(incoming));
            let mut clients = Vec::new();
            for (n, id) in ["sa", "sb"].into_iter().enumerate() {
                let [committed] =
                    control.observe_wait_registrations([format!("{}.0:{n}", owner.instance_id)]);
                clients.push(
                    ipc.connect_command(
                        n,
                        Command::Wait(args(
                            WaitCondition::ShellEnded {
                                execution_id: id.into(),
                            },
                            30_000,
                        )),
                    )
                    .await,
                );
                acknowledged(committed).await;
            }
            let keyed = &control.waits.keyed;
            let [a, b] =
                ["sa", "sb"].map(|id| keyed.subscriber_for(&Key::ShellTerminal(id.into())));
            let unrelated_publication =
                keyed.observe_publication(Key::Changed(Some("parent".into())));
            let unrelated = Command::ThreadSet(Box::new(ThreadSetArgs {
                thread_id: Some("parent".into()),
                title: Some("unrelated change".into()),
                ..Default::default()
            }));
            assert!(
                ipc.connect_command(3, unrelated)
                    .await
                    .await
                    .unwrap()
                    .unwrap()
                    .ok
            );
            let targets = unrelated_publication.await.unwrap();
            assert!(
                !targets.contains(&a) && !targets.contains(&b),
                "unrelated Thread publication must target neither Wait"
            );

            // B has a saved running row and a real IPC Wait, but no native writer.
            // A can exit immediately: its exact terminal publication is already armed.
            let completion = keyed.observe_publication(Key::ShellTerminal("sa".into()));
            let shell = crate::shell::ShellSupervisor::new(&crate::config::Config::default())
                .spawn(
                    "sa".into(),
                    directory.path().into(),
                    serde_json::from_value(json!({
                        "command": "exit 7"
                    }))
                    .unwrap(),
                    Default::default(),
                )
                .await
                .unwrap();
            let native = super::super::driver::shell_output::collect_shell(
                &control,
                &mut super::super::driver::shell_output::ShellOwner::Run {
                    thread: "a".into(),
                    run: "ra".into(),
                    turn: "ta".into(),
                },
                "sa",
                shell,
            )
            .await
            .unwrap();
            assert_eq!(native.exit_code, Some(7));
            let targets = completion.await.unwrap();
            assert!(
                targets.contains(&a),
                "A must be targeted for its saved completion"
            );
            assert!(!targets.contains(&b), "A's settlement must not wake B");
            let read = |id: &str| {
                Command::ShellGet(ExecutionTarget {
                    execution_id: id.into(),
                })
            };
            let saved = clients.remove(0).await.unwrap().unwrap().result.unwrap();
            assert_eq!(saved["status"], "satisfied");
            let shell = ipc
                .connect_command(4, read("sa"))
                .await
                .await
                .unwrap()
                .unwrap()
                .result
                .unwrap();
            for key in ["state", "exit_code", "output_complete"] {
                assert_eq!(saved["snapshot"]["conditions"][0][key], shell[key]);
            }
            clients.remove(0).abort();
            control.shutdown().await.unwrap();
            ipc.server.shutdown().await.unwrap();
            dispatch.await.unwrap();
            assert!(control.waits.keyed.is_empty());
            owner.shutdown().await.unwrap();
        })
        .await
        .unwrap();
    }

    async fn acknowledged(observed: tokio::sync::oneshot::Receiver<()>) {
        crate::test_watchdog::watchdog("Wait owner acknowledgement", observed)
            .await
            .unwrap()
            .unwrap();
    }
    async fn read(control: &Arc<Control>, command: Command) -> Value {
        let response = control
            .request(Request::new(
                format!("{}:{}", control.store.instance_id, uuid::Uuid::new_v4()),
                command,
            ))
            .await;
        assert!(response.ok, "{:?}", response.error);
        response.result.unwrap()
    }
    async fn shell_wait(control: &Arc<Control>, execution: &str) -> Value {
        let shell = read(
            control,
            Command::ShellGet(ExecutionTarget {
                execution_id: execution.into(),
            }),
        )
        .await;
        shell.get("wait").cloned().unwrap_or(Value::Null)
    }
    #[tokio::test]
    async fn shell_wait_exists_only_while_its_registration_matches_the_saved_record() {
        let (_dir, owner, control) = fixture().await;
        assert_eq!(shell_wait(&control, "sa").await, Value::Null);
        let cancel = CancellationToken::new();
        let ack = control.observe_wait_park("visible");
        let task = spawn_wait(
            &control,
            "visible",
            Some(origin("a", "ra", "ta", "sa")),
            cancel.clone(),
        );
        acknowledged(ack).await;
        let wait = shell_wait(&control, "sa").await;
        assert_eq!(wait["operation_id"], "visible");
        assert_eq!(wait["timeout_ms"], 30000);
        assert_eq!(wait["condition_count"], 1);
        assert_eq!(
            wait["first_condition"],
            json!({"type":"shell_ended","execution_id":"sa2"})
        );
        assert!(
            chrono::DateTime::parse_from_rfc3339(wait["accepted_at"].as_str().unwrap()).is_ok()
        );
        let listed = read(
            &control,
            Command::ShellList(ShellListArgs {
                execution_ids: None,
                active_run_ids: None,
                thread_id: Some("a".into()),
                since: None,
                until: None,
                command_contains: None,
                state: Some("running".into()),
                exit_code: None,
                limit: 10,
                cursor: None,
            }),
        )
        .await;
        let waits: Vec<_> = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| (item["execution_id"].clone(), item.get("wait").cloned()))
            .collect();
        assert!(
            waits.contains(&(json!("sa"), Some(wait.clone()))),
            "{waits:?}"
        );
        assert!(waits.contains(&(json!("sa2"), None)), "{waits:?}");
        // A saved record for another caller Run does not prove this shell's wait.
        let rewrite = |run: &'static str| {
            owner.db.call(move |db| {
                db.execute(
                    "UPDATE app_meta SET value=json_set(value,'$.caller.run_id',?1) WHERE key='wait.pending.visible'",
                    [run],
                )?;
                Ok(())
            })
        };
        rewrite("rb").await.unwrap();
        assert_eq!(shell_wait(&control, "sa").await, Value::Null);
        rewrite("ra").await.unwrap();
        assert_eq!(shell_wait(&control, "sa").await, wait);
        cancel.cancel();
        assert_eq!(task.await.unwrap().unwrap()["status"], "interrupted");
        assert_eq!(shell_wait(&control, "sa").await, Value::Null);
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn background_wait_creation_and_cleanup_notify_committed_facts_without_turn_changes() {
        let (_dir, owner, control) = fixture().await;
        let mut events = control.subscribe();
        let task = spawn_wait(
            &control,
            "background-visible",
            Some(origin("a", "ra", "ta", "sa")),
            CancellationToken::new(),
        );
        assert!(
            matches!(crate::test_watchdog::watchdog("background wait creation and cleanup notify committed facts without turn changes", events.recv()).await.unwrap().unwrap(),super::super::EngineEvent::Changed {thread_id,recovery:false} if thread_id=="a")
        );
        owner
            .db
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM app_meta WHERE key='wait.pending.background-visible'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )?,
                    1
                );
                assert_eq!(
                    db.query_row("SELECT state FROM turn WHERE id='ta'", [], |row| row
                        .get::<_, String>(0))?,
                    "running"
                );
                Ok(())
            })
            .await
            .unwrap();
        assert!(matches!(
            events.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));
        owner.db.call(|db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO node(id,kind,payload_json,created_at)VALUES('input','user','{}','now')", [])?;
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)VALUES('input','input','{}','a','input','accepted','now')", [])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        control.waits.keyed.publish([Key::CallerInput("a".into())]);
        let interrupted = crate::test_watchdog::watchdog(
            "admitted shell wait interrupted by committed input",
            task,
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        assert_eq!(interrupted["status"], "interrupted");
        assert_eq!(interrupted["matched"], json!([]));
        let snapshot = &interrupted["snapshot"]["conditions"][0];
        assert_eq!(snapshot["execution_id"], "sa2");
        assert_eq!(snapshot["state"], "running");
        assert!(
            snapshot["notice"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(snapshot.get("output_tail").is_none());
        assert!(
            matches!(events.try_recv(),Ok(super::super::EngineEvent::Changed {thread_id,recovery:false}) if thread_id=="a")
        );
        owner
            .db
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT count(*) FROM app_meta WHERE key='wait.pending.background-visible'",
                        [],
                        |row| row.get::<_, i64>(0)
                    )?,
                    0
                );
                assert_eq!(
                    db.query_row("SELECT state FROM turn WHERE id='ta'", [], |row| row
                        .get::<_, String>(0))?,
                    "running"
                );
                assert_eq!(
                    db.query_row(
                        "SELECT state FROM shell_execution WHERE id='sa2'",
                        [],
                        |row| row.get::<_, String>(0)
                    )?,
                    "running"
                );
                Ok(())
            })
            .await
            .unwrap();
        assert!(matches!(
            events.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn failed_pending_insert_or_delete_does_not_publish_a_rolled_back_fact() {
        for fail_insert in [true, false] {
            let (_dir, owner, control) = fixture().await;
            let mut events = control.subscribe();
            if fail_insert {
                owner.db.call(|db| {db.execute_batch("CREATE TRIGGER reject_pending BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'wait.pending.%' BEGIN SELECT RAISE(ABORT,'synthetic pending insertion failure'); END;")?;Ok(())}).await.unwrap();
                let error = observe(
                    control.clone(),
                    "failed-pending".into(),
                    args(
                        WaitCondition::ShellEnded {
                            execution_id: "sa2".into(),
                        },
                        30_000,
                    ),
                    Some(origin("a", "ra", "ta", "sa")),
                    CancellationToken::new(),
                )
                .await
                .unwrap_err();
                assert_eq!(error.code, ErrorCode::SaveFailed);
            } else {
                let cancel = CancellationToken::new();
                let task = spawn_wait(
                    &control,
                    "failed-pending",
                    Some(origin("a", "ra", "ta", "sa")),
                    cancel.clone(),
                );
                assert!(
                    matches!(crate::test_watchdog::watchdog("failed pending insert or delete does not publish a rolled back fact", events.recv()).await.unwrap().unwrap(),super::super::EngineEvent::Changed {thread_id,recovery:false} if thread_id=="a")
                );
                owner.db.call(|db| {db.execute_batch("CREATE TRIGGER reject_pending BEFORE DELETE ON app_meta WHEN OLD.key LIKE 'wait.pending.%' BEGIN SELECT RAISE(ABORT,'synthetic pending cleanup failure'); END;")?;Ok(())}).await.unwrap();
                cancel.cancel();
                assert_eq!(task.await.unwrap().unwrap_err().code, ErrorCode::SaveFailed);
            }
            assert!(matches!(
                events.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ));
            assert_eq!(
                shell_wait(&control, "sa").await,
                Value::Null,
                "Guard cleanup is independent of the failed DB mutation"
            );
            owner
                .db
                .call(move |db| {
                    assert_eq!(
                        db.query_row(
                            "SELECT count(*) FROM app_meta WHERE key='wait.pending.failed-pending'",
                            [],
                            |row| row.get::<_, i64>(0)
                        )?,
                        i64::from(!fail_insert)
                    );
                    assert_eq!(
                        db.query_row("SELECT state FROM turn WHERE id='ta'", [], |row| row
                            .get::<_, String>(0))?,
                        "running"
                    );
                    Ok(())
                })
                .await
                .unwrap();
            owner.shutdown().await.unwrap();
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn self_ancestor_and_composed_waits_are_observations_without_cycle_policy() {
        let (_dir, owner, control) = fixture().await;
        let a = origin("a", "ra", "ta", "sa");
        for condition in [
            WaitCondition::RunEnded {
                run_id: "rp".into(),
            },
            WaitCondition::TurnCompleted {
                turn_id: "tp".into(),
            },
        ] {
            let result = observe(
                control.clone(),
                uuid::Uuid::new_v4().to_string(),
                args(condition, 0),
                Some(a.clone()),
                CancellationToken::new(),
            )
            .await
            .unwrap();
            assert_eq!(result["status"], "timeout");
        }
        for condition in [
            WaitCondition::RunEnded {
                run_id: "ra".into(),
            },
            WaitCondition::TurnCompleted {
                turn_id: "ta".into(),
            },
            WaitCondition::ShellEnded {
                execution_id: "sa".into(),
            },
            WaitCondition::ShellOutput {
                execution_id: "sa".into(),
                cursor: String::new(),
            },
        ] {
            let error = observe(
                control.clone(),
                uuid::Uuid::new_v4().to_string(),
                args(condition, 30_000),
                Some(a.clone()),
                CancellationToken::new(),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code, ErrorCode::SelfWait);
        }
        let other = observe(
            control.clone(),
            "other-shell".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                0,
            ),
            Some(a.clone()),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(other["status"], "timeout");
        let cancel = CancellationToken::new();
        let first_control = control.clone();
        let first_cancel = cancel.clone();
        let ack = control.observe_wait_park("a-waits-b");
        let first = tokio::spawn(async move {
            observe(
                first_control,
                "a-waits-b".into(),
                args(
                    WaitCondition::ShellEnded {
                        execution_id: "sb".into(),
                    },
                    5000,
                ),
                Some(a),
                first_cancel,
            )
            .await
        });
        acknowledged(ack).await;
        let result = observe(
            control.clone(),
            "b-waits-a".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa".into(),
                },
                0,
            ),
            Some(origin("b", "rb", "tb", "sb")),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(result["status"], "timeout");
        cancel.cancel();
        assert_eq!(first.await.unwrap().unwrap()["status"], "interrupted");
        assert!(control.waits.entries.lock().unwrap().is_empty());
        owner.shutdown().await.unwrap();
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn completion_registration_any_snapshot_recovery_deletion_and_disconnect_preserve_targets()
     {
        let (_dir, owner, control) = fixture().await;
        let cancel = CancellationToken::new();
        let waiting_control = control.clone();
        let observer_cancel = cancel.clone();
        let [ack] = control.observe_wait_registrations(["completion".into()]);
        let waiting = tokio::spawn(async move {
            observe(
                waiting_control,
                "completion".into(),
                args(
                    WaitCondition::TurnCompleted {
                        turn_id: "tb".into(),
                    },
                    5000,
                ),
                Some(origin("a", "ra", "ta", "sa")),
                observer_cancel,
            )
            .await
        });
        acknowledged(ack).await;
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE turn SET state='completed' WHERE id='tb'", [])?;
                db.execute("UPDATE run SET state='completed' WHERE id='rb'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        control
            .waits
            .keyed
            .publish([Key::Turn("tb".into()), Key::Run("rb".into())]);
        assert_eq!(waiting.await.unwrap().unwrap()["status"], "satisfied");
        let any = observe(
            control.clone(),
            "any".into(),
            WaitArgs {
                settlement_cursor: None,
                conditions: vec![
                    WaitCondition::TurnCompleted {
                        turn_id: "tb".into(),
                    },
                    WaitCondition::RunEnded {
                        run_id: "rb".into(),
                    },
                ],
                timeout_ms: 0,
            },
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(any["matched"].as_array().unwrap().len(), 2);
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE turn SET state='recovery_wait' WHERE id='ta'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        let recovery = observe(
            control.clone(),
            "recovery".into(),
            args(
                WaitCondition::TurnCompleted {
                    turn_id: "ta".into(),
                },
                0,
            ),
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(recovery["status"], "recovery_wait");
        control
            .store
            .database
            .call(|db| {
                db.execute("UPDATE thread SET deleted_at='now' WHERE id='b'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        let deleted = observe(
            control.clone(),
            "deleted".into(),
            args(
                WaitCondition::RunEnded {
                    run_id: "rb".into(),
                },
                0,
            ),
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(deleted["status"], "unavailable");
        let unknown = observe(
            control.clone(),
            "unknown".into(),
            args(
                WaitCondition::RunEnded {
                    run_id: "missing".into(),
                },
                0,
            ),
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(unknown.code, ErrorCode::TargetUnavailable);
        let disconnected = CancellationToken::new();
        disconnected.cancel();
        let disconnected = observe(
            control.clone(),
            "disconnected".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                5000,
            ),
            None,
            disconnected,
        )
        .await
        .unwrap();
        assert_eq!(disconnected["status"], "interrupted");
        control
            .store
            .database
            .call(|db| {
                assert_eq!(
                    db.query_row(
                        "SELECT state FROM shell_execution WHERE id='sa2'",
                        [],
                        |row| row.get::<_, String>(0)
                    )?,
                    "running"
                );
                Ok(())
            })
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pending_wait_is_durable_without_token_and_removed_on_disconnect_or_save_failure() {
        let (_dir, owner, control) = fixture().await;
        let disconnected = CancellationToken::new();
        let [ack] = control.observe_wait_registrations(["durable".into()]);
        let task = tokio::spawn(observe(
            control.clone(),
            "durable".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                30000,
            ),
            Some(origin("a", "ra", "ta", "sa")),
            disconnected.clone(),
        ));
        acknowledged(ack).await;
        let body: String = control
            .store
            .database
            .call(|db| {
                Ok(db.query_row(
                    "SELECT value FROM app_meta WHERE key='wait.pending.durable'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["caller"]["execution_id"], "sa");
        assert!(body["caller"].get("token").is_none());
        assert_eq!(body["conditions"][0]["execution_id"], "sa2");
        disconnected.cancel();
        assert_eq!(task.await.unwrap().unwrap()["status"], "interrupted");
        assert!(control.waits.entries.lock().unwrap().is_empty());
        control.store.database.call(|db|{
            assert_eq!(db.query_row("SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",crate::storage::key_range("wait.pending"),|r|r.get::<_,i64>(0))?,0);
            assert_eq!(db.query_row("SELECT state FROM shell_execution WHERE id='sa2'",[],|r|r.get::<_,String>(0))?,"running");
            db.execute_batch("CREATE TRIGGER reject_wait_snapshot BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'wait.pending.%' BEGIN SELECT RAISE(ABORT,'injected wait snapshot failure'); END;")?;Ok(())
        }).await.unwrap();
        let error = observe(
            control.clone(),
            "failed-save".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                30000,
            ),
            Some(origin("a", "ra", "ta", "sa")),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::SaveFailed);
        assert!(control.waits.entries.lock().unwrap().is_empty());
        owner.shutdown().await.unwrap();
    }
    async fn foreground_fixture() -> (
        tempfile::TempDir,
        DataOwner,
        Arc<Control>,
        Arc<ForegroundSlot>,
        super::super::foreground::ForegroundReceiver,
    ) {
        let (directory, owner, control) = fixture().await;
        control.store.database.call(|db| {
            db.execute_batch("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at) VALUES('conversation',(SELECT thread_id FROM turn WHERE id='ta'),'attempt','ta',0,0,'','','0','completed','{}','now'); INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at) VALUES('group','attempt','ta','running','now'); INSERT INTO tool_call VALUES('group','call',0,'shell','{}','running','sa');")?;
            Ok(())
        }).await.unwrap();
        let foreground = Arc::new(ForegroundSlot::default());
        let receive = foreground.register("sa");
        control.live.test_drivers().lock().await.insert(
            "a".into(),
            super::super::DriverSlot {
                id: "fixture".into(),
                run_id: "ra".into(),
                stop: CancellationToken::new(),
                nudge: Arc::new(tokio::sync::Notify::new()),
                foreground: foreground.clone(),
                turn: Arc::new(tokio::sync::Mutex::new(None)),

                ..super::super::DriverSlot::default()
            },
        );
        (directory, owner, control, foreground, receive)
    }
    async fn pending_count(control: &Control, expected: i64) {
        let count = control
            .store
            .database
            .call(|db| {
                Ok(db.query_row(
                    "SELECT COUNT(*) FROM app_meta WHERE key>=?1 AND key<?2",
                    crate::storage::key_range("wait.pending"),
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(count, expected);
    }
    async fn waiting_state(control: &Control, expected: &str) {
        let state = control
            .store
            .database
            .call(|db| {
                Ok(
                    db.query_row("SELECT state FROM turn WHERE id='ta'", [], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .await
            .unwrap();
        assert_eq!(state, expected);
    }
    fn spawn_wait(
        control: &Arc<Control>,
        id: &str,
        caller: Option<Origin>,
        cancel: CancellationToken,
    ) -> tokio::task::JoinHandle<Result<Value>> {
        let control = control.clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            observe(
                control,
                id,
                args(
                    WaitCondition::ShellEnded {
                        execution_id: "sa2".into(),
                    },
                    30000,
                ),
                caller,
                cancel,
            )
            .await
        })
    }
    #[tokio::test]
    async fn cancelled_shell_wait_returns_admission_while_foreground_registry_is_held() {
        let (_directory, owner, control, _foreground, _receive) = foreground_fixture().await;
        let registry = control.live.test_drivers().lock().await;
        let slots = Arc::new(tokio::sync::Semaphore::new(1));
        let permit = slots.clone().try_acquire_owned().unwrap();
        let cancel = CancellationToken::new();
        let mut lifetime =
            Lifetime::new(CancellationToken::new(), Some(cancel.clone()), Some(permit));
        let mut wait = std::pin::pin!(observe_cancellable(
            control.clone(),
            "blocked".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into()
                },
                30000
            ),
            Some(origin("a", "ra", "ta", "sa")),
            &mut lifetime,
        ));
        tokio::select! { biased; result = &mut wait => panic!("Wait finished under the held registry: {result:?}"), _ = std::future::ready(()) => {} }
        cancel.cancel();
        let result = crate::test_watchdog::watchdog("cancel before foreground lookup", wait)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result["status"], "cancelled");
        assert_eq!(slots.available_permits(), 1);
        drop(registry);
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn disconnected_duplicate_wait_returns_only_its_own_admission() {
        use crate::protocol::{Command, Request};
        let (_directory, owner, control) = fixture().await;
        let request = Request::new(
            owner.operation_epoch.mint(),
            Command::Wait(args(
                WaitCondition::ShellEnded {
                    execution_id: "sb".into(),
                },
                30000,
            )),
        );
        let slots = Arc::new(tokio::sync::Semaphore::new(2));
        let original_signal = CancellationToken::new();
        let mut original = std::pin::pin!(control.runtime_request(
            request.clone(),
            None,
            original_signal.clone(),
            Some(slots.clone().try_acquire_owned().unwrap()),
        ));
        tokio::select! { biased; result = &mut original => panic!("Original Wait settled before joining: {result:?}"), _ = std::future::ready(()) => {} }
        let operations = control.runtime_operations.lock().await;
        let map_cancel = CancellationToken::new();
        let mut unclassified = std::pin::pin!(control.runtime_request(
            request.clone(),
            None,
            map_cancel.clone(),
            Some(slots.clone().try_acquire_owned().unwrap()),
        ));
        tokio::select! { biased; result = &mut unclassified => panic!("Duplicate passed the held operation map: {result:?}"), _ = std::future::ready(()) => {} }
        map_cancel.cancel();
        let error =
            crate::test_watchdog::watchdog("disconnect before Wait classification", unclassified)
                .await
                .unwrap()
                .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert_eq!(slots.available_permits(), 1);
        drop(operations);
        let duplicate_signal = CancellationToken::new();
        let mut duplicate = std::pin::pin!(control.runtime_request(
            request.clone(),
            None,
            duplicate_signal.clone(),
            Some(slots.clone().try_acquire_owned().unwrap()),
        ));
        tokio::select! { biased; result = &mut duplicate => panic!("Duplicate did not join pending Wait: {result:?}"), _ = std::future::ready(()) => {} }
        assert_eq!(slots.available_permits(), 0);
        duplicate_signal.cancel();
        let error =
            crate::test_watchdog::watchdog("duplicate disconnect returns admission", duplicate)
                .await
                .unwrap()
                .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidState);
        assert_eq!(slots.available_permits(), 1);
        tokio::select! { biased; result = &mut original => panic!("Duplicate settled original Wait: {result:?}"), _ = std::future::ready(()) => {} }
        original_signal.cancel();
        let result = crate::test_watchdog::watchdog("original Wait settles separately", original)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result["status"], "interrupted");
        assert_eq!(slots.available_permits(), 2);
        let saved = control
            .runtime_request(request, None, CancellationToken::new(), None)
            .await
            .unwrap();
        assert_eq!(saved, result);
        owner.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn last_foreground_wait_restores_running_but_human_and_background_observers_do_not_change_it()
     {
        let (_directory, owner, control, foreground, _receive) = foreground_fixture().await;
        let caller = origin("a", "ra", "ta", "sa");
        control.store.database.call(|db| {db.execute_batch("CREATE TRIGGER forbid_observer_wait BEFORE UPDATE OF state ON turn WHEN NEW.state='waiting' BEGIN SELECT RAISE(ABORT,'observer cannot pause the model'); END;")?;Ok(())}).await.unwrap();
        for source in [None, Some(origin("a", "ra", "ta", "sa2"))] {
            let cancel = CancellationToken::new();
            // A background shell can observe another live shell without being
            // the execution that blocks the model. Avoid the own-shell cycle.
            let ack = control.observe_wait_park(if source.is_some() {
                "background"
            } else {
                "human"
            });
            let task = if source.is_some() {
                let control = control.clone();
                let cancel = cancel.clone();
                tokio::spawn(async move {
                    observe(
                        control,
                        "background".into(),
                        args(
                            WaitCondition::ShellEnded {
                                execution_id: "sa".into(),
                            },
                            30000,
                        ),
                        source,
                        cancel,
                    )
                    .await
                })
            } else {
                spawn_wait(&control, "human", source, cancel.clone())
            };
            acknowledged(ack).await;
            pending_count(&control, 1).await;
            waiting_state(&control, "running").await;
            cancel.cancel();
            assert_eq!(task.await.unwrap().unwrap()["status"], "interrupted");
        }
        control
            .store
            .database
            .call(|db| {
                db.execute_batch("DROP TRIGGER forbid_observer_wait;")?;
                Ok(())
            })
            .await
            .unwrap();
        let first_cancel = CancellationToken::new();
        let second_cancel = CancellationToken::new();
        let ack = control.observe_wait_park("first");
        let first = spawn_wait(
            &control,
            "first",
            Some(caller.clone()),
            first_cancel.clone(),
        );
        acknowledged(ack).await;
        let ack = control.observe_wait_park("second");
        let second = spawn_wait(&control, "second", Some(caller), second_cancel.clone());
        acknowledged(ack).await;
        waiting_state(&control, "waiting").await;
        pending_count(&control, 2).await;
        control.store.database.call(|db| {
            for id in ["first", "second"] {
                let matches: bool = db.query_row("SELECT json_extract(value, '$.turn_wait_generation') = (SELECT generation FROM turn WHERE id='ta') FROM app_meta WHERE key=?1", [WaitKeys::new(id).pending()], |r| r.get(0))?;
                assert!(matches, "{id} must bind to the saved Turn generation");
            }
            Ok(())
        }).await.unwrap();
        first_cancel.cancel();
        first.await.unwrap().unwrap();
        waiting_state(&control, "waiting").await;
        second_cancel.cancel();
        second.await.unwrap().unwrap();
        waiting_state(&control, "running").await;
        pending_count(&control, 0).await;
        foreground.clear();
        control.live.test_drivers().lock().await.clear();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn old_wait_cleanup_does_not_resume_a_new_generation_or_terminal_turn() {
        for next in ["generation", "recovery_wait", "stopped"] {
            let (_directory, owner, control, foreground, _receive) = foreground_fixture().await;
            let cancel = CancellationToken::new();
            let ack = control.observe_wait_park("old");
            let task = spawn_wait(
                &control,
                "old",
                Some(origin("a", "ra", "ta", "sa")),
                cancel.clone(),
            );
            acknowledged(ack).await;
            waiting_state(&control, "waiting").await;
            let updated = next.to_owned();
            control
                .store
                .database
                .call(move |db| {
                    if updated == "generation" {
                        db.execute_batch("UPDATE turn SET generation=1 WHERE id='ta';")?;
                    } else {
                        db.execute("UPDATE turn SET state=?1 WHERE id='ta'", [updated])?;
                    }
                    Ok(())
                })
                .await
                .unwrap();
            cancel.cancel();
            task.await.unwrap().unwrap();
            let expected = if next == "generation" {
                "waiting"
            } else {
                next
            };
            waiting_state(&control, expected).await;
            pending_count(&control, 0).await;
            foreground.clear();
            control.live.test_drivers().lock().await.clear();
            owner.shutdown().await.unwrap();
        }
    }
    #[tokio::test]
    async fn wait_registered_before_foreground_slot_is_reobserved_and_immediate_results_never_pause()
     {
        let (_directory, owner, control, foreground, _receive) = foreground_fixture().await;
        control.store.database.call(|db| {db.execute_batch("CREATE TRIGGER forbid_immediate_wait BEFORE UPDATE OF state ON turn WHEN NEW.state='waiting' BEGIN SELECT RAISE(ABORT,'immediate result cannot pause'); END;")?;Ok(())}).await.unwrap();
        let caller = origin("a", "ra", "ta", "sa");
        let result = observe(
            control.clone(),
            "zero".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                0,
            ),
            Some(caller.clone()),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(result["status"], "timeout");
        control.store.database.call(|db| {db.execute_batch("UPDATE shell_execution SET state='exited',exit_code=0,ended_at='now',output_complete=1 WHERE id='sa2';")?;Ok(())}).await.unwrap();
        let result = observe(
            control.clone(),
            "ready".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                30000,
            ),
            Some(caller.clone()),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(result["status"], "satisfied");
        control.store.database.call(|db| {db.execute_batch("DROP TRIGGER forbid_immediate_wait; UPDATE shell_execution SET state='running',exit_code=NULL,ended_at=NULL,output_complete=NULL WHERE id='sa2';")?;Ok(())}).await.unwrap();
        foreground.clear();
        let cancel = CancellationToken::new();
        let ack = control.observe_wait_park("early");
        let task = spawn_wait(&control, "early", Some(caller), cancel.clone());
        acknowledged(ack).await;
        pending_count(&control, 1).await;
        waiting_state(&control, "running").await;
        let ack = control.observe_wait_binding("early");
        let _current = foreground.register("sa");
        control.waits.keyed.publish([Key::Foreground("sa".into())]);
        acknowledged(ack).await;
        waiting_state(&control, "waiting").await;
        cancel.cancel();
        task.await.unwrap().unwrap();
        waiting_state(&control, "running").await;
        foreground.clear();
        control.live.test_drivers().lock().await.clear();
        owner.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn wait_state_save_failure_rolls_back_binding_and_releases_registration() {
        let (_directory, owner, control, foreground, _receive) = foreground_fixture().await;
        control.store.database.call(|db| {
            db.execute_batch("CREATE TRIGGER fail_wait_state BEFORE UPDATE OF state ON turn WHEN NEW.state='waiting' BEGIN SELECT RAISE(ABORT,'fixture waiting save failure'); END;")?;
            Ok(())
        }).await.unwrap();
        let result = observe(
            control.clone(),
            "failed-state".into(),
            args(
                WaitCondition::ShellEnded {
                    execution_id: "sa2".into(),
                },
                30000,
            ),
            Some(origin("a", "ra", "ta", "sa")),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(result.code, ErrorCode::SaveFailed);
        waiting_state(&control, "running").await;
        pending_count(&control, 0).await;
        assert!(control.waits.entries.lock().unwrap().is_empty());
        foreground.clear();
        control.live.test_drivers().lock().await.clear();
        owner.shutdown().await.unwrap();
    }
    /// One parked `wait` stays parked through a client looping `events.wait` with text.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_looping_text_client_does_not_reobserve_parked_waits() {
        let (_directory, owner, control) = fixture().await;
        let watching = control.clone();
        let [ack] = control.observe_wait_registrations(["parked-through-text".into()]);
        let observer = tokio::spawn(async move {
            observe(
                watching,
                "parked-through-text".into(),
                args(
                    WaitCondition::TurnCompleted {
                        turn_id: "ta".into(),
                    },
                    600_000,
                ),
                None,
                CancellationToken::new(),
            )
            .await
            .unwrap()
        });
        acknowledged(ack).await;
        pending_count(&control, 1).await;
        let poll = |after: Option<String>| {
            Request::new(
                uuid::Uuid::new_v4().to_string(),
                Command::EventsWait(EventsWaitArgs {
                    execution_thread_id: None,
                    change_cursor: after,
                    thread_ids: vec!["streaming".into()],
                    timeout_ms: 600_000,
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
        let first = control.request(poll(None)).await.result.unwrap();
        let at = first["change_cursor"].as_str().unwrap().to_owned();
        let keyed = &control.waits.keyed;
        let lifecycle = keyed.subscriber_for(&Key::Turn("ta".into()));
        let text = keyed.observe_publication(Key::Live(Some("streaming".into())));
        control.stream_delta("streaming", "attempt", "x", false, 0);
        let value = control.request(poll(Some(at))).await.result.unwrap();
        assert_eq!(value["status"], "text");
        let targets = crate::test_watchdog::watchdog("stream text fan-out", text)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !targets.contains(&lifecycle),
            "text must not target the lifecycle Wait"
        );
        // A saved change still reaches it.
        owner
            .db
            .call(|db| {
                db.execute_batch("UPDATE turn SET state='completed' WHERE id='ta'")?;
                Ok(())
            })
            .await
            .unwrap();
        control.waits.keyed.publish([Key::Turn("ta".into())]);
        let value = crate::test_watchdog::watchdog("parked wait", observer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(value["status"], "satisfied");
        owner.shutdown().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_notifications_do_not_reobserve_lifecycle_waits_but_terminal_changes_do() {
        for case in 0..4 {
            let (_directory, owner, control) = fixture().await;
            let condition = match case {
                0 => WaitCondition::ShellEnded {
                    execution_id: "sa".into(),
                },
                1 | 3 => WaitCondition::TurnCompleted {
                    turn_id: "ta".into(),
                },
                _ => WaitCondition::RunEnded {
                    run_id: "ra".into(),
                },
            };
            let watching = control.clone();
            let [ack] = control.observe_wait_registrations([format!("lifecycle-{case}")]);
            let observer = tokio::spawn(async move {
                observe(
                    watching,
                    format!("lifecycle-{case}"),
                    args(condition, 30_000),
                    None,
                    CancellationToken::new(),
                )
                .await
                .unwrap()
            });
            acknowledged(ack).await;
            pending_count(&control, 1).await;
            let terminal = match case {
                0 => Key::ShellTerminal("sa".into()),
                2 => Key::Run("ra".into()),
                _ => Key::Turn("ta".into()),
            };
            let keyed = &control.waits.keyed;
            let lifecycle = keyed.subscriber_for(&terminal);
            let output = Key::ShellOutput("sa".into());
            let published = keyed.observe_publication(output.clone());
            keyed.publish([output]);
            let targets = crate::test_watchdog::watchdog("shell output fan-out", published)
                .await
                .unwrap()
                .unwrap();
            assert!(
                !targets.contains(&lifecycle),
                "output must not target the lifecycle Wait"
            );
            owner.db.call(move |db| {
                db.execute_batch(match case {
                    0 => "UPDATE shell_execution SET state='exited',output_complete=1,exit_code=0 WHERE id='sa'",
                    1 => "UPDATE turn SET state='completed' WHERE id='ta'",
                    2 => "UPDATE run SET state='completed' WHERE id='ra'",
                    _ => "UPDATE turn SET state='recovery_wait' WHERE id='ta'",
                })?; Ok(())
            }).await.unwrap();
            control.waits.keyed.publish([terminal]);
            let value = crate::test_watchdog::watchdog(
                "output notifications do not reobserve lifecycle waits but terminal changes do",
                observer,
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                value["status"],
                if case == 3 {
                    "recovery_wait"
                } else {
                    "satisfied"
                }
            );
            owner.shutdown().await.unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn output_condition_in_any_wait_observes_committed_bytes_without_lifecycle_change() {
        let (_directory, owner, control) = fixture().await;
        let reader = super::super::output::ShellOutputReader::new(
            owner.db.clone(),
            control.store.instance_id.clone(),
        );
        let empty = reader
            .read(ShellReadArgs {
                expected_owner: None,
                tail: false,
                segments: false,
                execution_id: "sa".into(),
                cursor: None,
                encoding: Some("UTF-8".into()),
                limit_bytes: 100,
            })
            .await
            .unwrap();
        let query = WaitArgs {
            settlement_cursor: None,
            conditions: vec![
                WaitCondition::ShellEnded {
                    execution_id: "sa".into(),
                },
                WaitCondition::ShellOutput {
                    execution_id: "sa".into(),
                    cursor: empty.cursor,
                },
            ],
            timeout_ms: 30_000,
        };
        let watching = control.clone();
        let [ack] = control.observe_wait_registrations(["output-any".into()]);
        let observer = tokio::spawn(async move {
            observe(
                watching,
                "output-any".into(),
                query,
                None,
                CancellationToken::new(),
            )
            .await
            .unwrap()
        });
        acknowledged(ack).await;
        pending_count(&control, 1).await;
        owner.db.call(|db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('sa',0,'stdout',0,x'5245414459','now')",[])?;
            tx.execute("UPDATE shell_execution SET saved_sequence=1 WHERE id='sa'",[])?;
            tx.commit()?; Ok(())
        }).await.unwrap();
        control.waits.keyed.publish([Key::ShellOutput("sa".into())]);
        let value = crate::test_watchdog::watchdog(
            "output condition in any wait observes committed bytes without lifecycle change",
            observer,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(value["status"], "satisfied");
        assert_eq!(value["matched"].as_array().unwrap().len(), 1);
        assert_eq!(value["matched"][0]["type"], "shell_output");
        // The same condition already satisfied before subscription must return
        // from its initial inspection without needing a saved Notify permit.
        let read = reader
            .read(ShellReadArgs {
                expected_owner: None,
                tail: false,
                segments: false,
                execution_id: "sa".into(),
                cursor: None,
                encoding: Some("UTF-8".into()),
                limit_bytes: 1,
            })
            .await
            .unwrap();
        let immediate = observe(
            control,
            "already-output".into(),
            args(
                WaitCondition::ShellOutput {
                    execution_id: "sa".into(),
                    cursor: read.cursor,
                },
                0,
            ),
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(immediate["status"], "satisfied");
        owner.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod thread_tests;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod reply_received_tests {
    use super::*;
    #[test]
    fn pending_reply_has_no_deadline_and_all_terminal_reasons_satisfy() {
        let db = Connection::open_in_memory().unwrap();
        crate::storage::bootstrap_current(&db).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/','/a','p','m','0'); INSERT INTO node(id,kind,created_at,payload_json)VALUES('m','user','0','{}'); INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)VALUES('m','op','{}','t','m','held','0','{\"expect_reply\":true,\"reply\":{\"state\":\"pending\"}}');").unwrap();
        let args = WaitArgs {
            conditions: vec![WaitCondition::ReplyReceived {
                message_id: "m".into(),
            }],
            timeout_ms: 0,
            settlement_cursor: None,
        };
        let pending = inspect(&db, &args, None, true).unwrap();
        assert!(pending.matched.is_empty());
        assert!(!pending.recovery);
        assert_eq!(
            outcome(&args, &pending, Some(WaitStatus::Timeout))
                .unwrap()
                .unwrap()["status"],
            "timeout"
        );
        for state in ["replied", "ignored", "cancelled", "recipient_deleted"] {
            db.execute(
                "UPDATE receipt SET result_json=json_set(result_json,'$.reply.state',?1,'$.reply.by',json('{\"kind\":\"model\",\"thread_id\":\"responder\"}'))",
                [state],
            )
            .unwrap();
            let terminal = inspect(&db, &args, None, true).unwrap();
            assert_eq!(terminal.matched, args.conditions);
            assert_eq!(terminal.snapshot["conditions"][0]["state"], state);
            assert_eq!(
                terminal.snapshot["conditions"][0]["by"]["thread_id"],
                "responder"
            );
            assert_eq!(
                outcome(&args, &terminal, Some(WaitStatus::Interrupted))
                    .unwrap()
                    .unwrap()["status"],
                "satisfied"
            );
        }
        db.execute("UPDATE receipt SET result_json='{}'", [])
            .unwrap();
        assert_eq!(
            inspect(&db, &args, None, true).err().unwrap().code,
            ErrorCode::InvalidArgument
        );
    }
}
