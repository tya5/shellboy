//! Immutable Responses items with one byte-bounded LRU shared by all Threads.
use crate::{
    digest::{SHA256_HEX_BYTES, finish_sha256_hex},
    model::MAX_RESPONSE_BYTES,
    protocol::{ApiError, ErrorCode},
    storage::StorageError,
};
use rusqlite::{Connection, Transaction};
use serde_json::Value;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    mem::size_of,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

mod admission;
pub(crate) mod delegated;
mod inspection;
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod metadata_tests;
mod shell_result;
mod tool_order;

const ADAPTER_VERSION: u32 = 4;
const TOOL_SCHEMA_VERSION: u32 = 1;
#[derive(Clone, Debug, PartialEq, Eq)]
struct Context {
    thread: String,
    path_revision: i64,
    profile_revision: i64,
    profile: String,
    model: String,
    epoch: i64,
    adapter_version: u32,
    tool_schema_version: u32,
}
impl Context {
    fn same_conversion(&self, other: &Self) -> bool {
        self.thread == other.thread
            && self.profile == other.profile
            && self.model == other.model
            && self.epoch == other.epoch
            && self.adapter_version == other.adapter_version
            && self.tool_schema_version == other.tool_schema_version
    }
    fn bytes(&self) -> usize {
        self.thread.capacity() + self.profile.capacity() + self.model.capacity()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    id: String,
    revision: i64,
    tombstone: bool,
    kind: String,
    imported: bool,
    preamble: Option<String>,
}
impl Stamp {
    fn read_admission(&mut self, db: &Connection, thread: &str) -> rusqlite::Result<()> {
        if !self.tombstone && self.kind == "user" {
            self.preamble = admission::preamble(db, &self.id, thread)?;
        }
        Ok(())
    }
}
// Working allowance for a single selected replay, independent of LRU retention.
struct AssemblyBudget(usize);
impl AssemblyBudget {
    fn check(&self, bytes: usize) -> Result<(), StorageError> {
        if bytes > self.0 {
            return Err(ApiError::new(ErrorCode::InputLimit, "Selected history exceeds the resend assembly limit")
                .details(serde_json::json!({"reason": "replay_assembly_limit", "limit_bytes": MAX_RESPONSE_BYTES}))
                .hint("Reduce the selected history before attempting another request")
                .into());
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), StorageError> {
        self.check(bytes)?;
        self.0 -= bytes;
        Ok(())
    }

    fn reserve_stamp_slot(&mut self, stamps: &mut Vec<Stamp>) -> Result<(), StorageError> {
        let capacity = stamps.capacity();
        if stamps.len() == capacity {
            let growth = capacity.max(1);
            let added_bytes = growth * size_of::<Stamp>();
            // A moving reallocation may briefly hold the old and new buffers.
            self.check(capacity * size_of::<Stamp>() + added_bytes)?;
            self.charge(added_bytes)?;
            stamps.reserve_exact(growth);
        }
        Ok(())
    }
}

fn row_text<'a>(row: &'a rusqlite::Row<'_>, column: usize) -> rusqlite::Result<&'a str> {
    let raw = row.get_ref(column)?;
    raw.as_str().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, raw.data_type(), Box::new(error))
    })
}

// Projected assistant rows are History display only. Rebuild this node's
// replay envelope from its canonical ledger items, in provider ordinal order.
fn replay_body<'a>(
    db: &Connection,
    stamp: &Stamp,
    body: Option<&'a str>,
    budget: &AssemblyBudget,
) -> Result<Option<std::borrow::Cow<'a, str>>, StorageError> {
    let Some(body) = body else {
        return Ok(None);
    };
    if stamp.kind != "assistant_response" || stamp.imported {
        return Ok(Some(body.into()));
    }
    #[derive(serde::Deserialize)]
    struct Projection<'a> {
        #[serde(default)]
        canonical_output: bool,
        reasoning_epoch: Option<i64>,
        group_id: Option<&'a str>,
    }
    let saved: Projection<'_> =
        serde_json::from_str(body).map_err(|err| StorageError::Schema(err.to_string()))?;
    if !saved.canonical_output {
        return Ok(Some(body.into()));
    }
    let mut replay = format!(
        "{{\"reasoning_epoch\":{},\"group_id\":{},\"output\":[",
        serde_json::json!(saved.reasoning_epoch),
        serde_json::json!(saved.group_id)
    );
    let mut items = db.prepare_cached(
        "SELECT payload_json FROM output_item WHERE node_id=?1 ORDER BY attempt_id,ordinal",
    )?;
    let mut items = items.query([&stamp.id])?;
    let mut comma = false;
    while let Some(item) = items.next()? {
        let value = row_text(item, 0)?;
        budget.check(replay.len().saturating_add(value.len()).saturating_add(3))?;
        if comma {
            replay.push(',');
        }
        replay.push_str(value);
        comma = true;
    }
    replay.push_str("]}");
    budget.check(replay.len())?;
    Ok(Some(replay.into()))
}

#[derive(Default)]
struct Ledger {
    live: AtomicUsize,
    pinned: AtomicUsize,
}
struct Frame {
    #[cfg(test)]
    ordinal: usize,
    stamp: Stamp,
    items: Vec<Value>,
    group: Option<String>,
    /// A delegated step or one of its result nodes: its tool items replay as
    /// the fixed external tool pair, and a later result node of the group
    /// follows this flag.
    delegated: bool,
    #[cfg(test)]
    spill_result_item: bool,
    #[cfg(test)]
    spill_projection_safe: bool,
    spill_marker: bool,
    bytes: usize,
    pins: AtomicUsize,
    ledger: Arc<Ledger>,
}
impl Drop for Frame {
    fn drop(&mut self) {
        self.ledger.live.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
struct LeaseFrames {
    frames: Vec<Arc<Frame>>,
    witness: PathWitness,
    selected_tail: Option<String>,
}
/// Identifies the exact saved path nodes (in path order, with payload
/// revisions and tombstones) a lease was built from. Recorded in an attempt's
/// input manifest so `shellboy thread request --attempt` can tell whether the
/// current saved path still begins with the same nodes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PathWitness {
    pub nodes: usize,
    pub sha256: String,
}
impl PathWitness {
    fn append_stamp(hash: &mut Sha256, id: &str, revision: i64, tombstone: bool) {
        use std::fmt::{self, Write};
        struct HashWriter<'a>(&'a mut Sha256);
        impl Write for HashWriter<'_> {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0.update(text.as_bytes());
                Ok(())
            }
        }
        write!(
            HashWriter(hash),
            "{id}\u{1f}{revision}\u{1f}{}\u{1e}",
            u8::from(tombstone)
        )
        .expect("SHA-256 writes are infallible");
    }

    fn of<'a>(frames: impl ExactSizeIterator<Item = &'a Frame>) -> Self {
        let nodes = frames.len();
        let mut hash = Sha256::new();
        for frame in frames {
            let stamp = &frame.stamp;
            Self::append_stamp(&mut hash, &stamp.id, stamp.revision, stamp.tombstone);
        }
        Self {
            nodes,
            sha256: finish_sha256_hex(hash),
        }
    }
}

impl Drop for LeaseFrames {
    fn drop(&mut self) {
        for frame in &self.frames {
            if frame.pins.fetch_sub(1, Ordering::AcqRel) == 1 {
                frame.ledger.pinned.fetch_sub(frame.bytes, Ordering::AcqRel);
            }
        }
    }
}
/// Clones share one immutable lease; eviction cannot release an in-flight item.
#[derive(Clone)]
pub struct ReplayLease(Arc<LeaseFrames>);
impl ReplayLease {
    fn new(frames: &[Arc<Frame>], work: Option<&AssemblyBudget>) -> Result<Self, StorageError> {
        let ordering = tool_order::OrderingPlan::of(frames);
        let tail = frames.last().map(|frame| frame.stamp.id.as_str());
        if let Some(work) = work {
            work.check(
                ordering.bytes(frames.len())
                    + size_of::<LeaseFrames>()
                    + 2 * size_of::<usize>()
                    + SHA256_HEX_BYTES
                    + tail.map_or(0, str::len),
            )?;
        }
        let witness = PathWitness::of(frames.iter().map(Arc::as_ref));
        let selected_tail = tail.map(str::to_owned);
        let frames = ordering.order(frames).map_err(StorageError::from)?;
        for frame in &frames {
            if frame.pins.fetch_add(1, Ordering::AcqRel) == 0 {
                frame.ledger.pinned.fetch_add(frame.bytes, Ordering::AcqRel);
            }
        }
        Ok(Self(Arc::new(LeaseFrames {
            frames,
            witness,
            selected_tail,
        })))
    }
    pub(super) fn selected_tail(&self) -> Option<&str> {
        self.0.selected_tail.as_deref()
    }
    pub fn witness(&self) -> &PathWitness {
        &self.0.witness
    }
    /// Recover source order without sorting or copying any model payload.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    fn source_order(&self) -> Option<Vec<Option<&Frame>>> {
        let mut ordered = vec![None; self.0.frames.len()];
        for frame in &self.0.frames {
            let slot = ordered.get_mut(frame.ordinal)?;
            if slot.replace(frame.as_ref()).is_some() {
                return None;
            }
        }
        Some(ordered)
    }
    /// Detect changes to an earlier selected path without copying payloads.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn extends(&self, previous: &PathWitness) -> bool {
        use sha2::{Digest, Sha256};
        if previous.nodes > self.0.frames.len() {
            return false;
        }
        let Some(ordered) = self.source_order() else {
            return false;
        };
        let mut hash = Sha256::new();
        for frame in ordered.into_iter().take(previous.nodes) {
            let Some(frame) = frame else {
                return false;
            };
            let stamp = &frame.stamp;
            PathWitness::append_stamp(&mut hash, &stamp.id, stamp.revision, stamp.tombstone);
        }
        finish_sha256_hex(hash) == previous.sha256
    }
    /// Prove that no older tool span can shrink, using a conservative lower
    /// bound for each replacement and at most 8 MiB of already-replayed JSON.
    /// False means "unknown or possibly reducible", never "reducible".
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn proves_no_reducing_older_tools(&self) -> bool {
        const MAX_BYTES: usize = 8 * 1024 * 1024;
        const MAX_FRAMES: usize = 4096;
        let mut first = None;
        let mut multiple = false;
        for frame in &self.0.frames {
            if let Some(group) = frame.group.as_deref() {
                match first {
                    None => first = Some(group),
                    Some(previous) if previous != group => {
                        multiple = true;
                        break;
                    }
                    _ => {}
                }
            }
        }
        if !multiple {
            return true;
        }
        if self.0.frames.len() > MAX_FRAMES {
            return false;
        }
        let Some(ordered) = self.source_order() else {
            return false;
        };
        let frames = ordered.into_iter().collect::<Option<Vec<_>>>();
        let Some(frames) = frames else {
            return false;
        };
        let mut last = HashMap::new();
        for (index, frame) in frames.iter().enumerate() {
            if let Some(group) = frame.group.as_deref() {
                last.insert(group, index);
            }
        }
        let mut spans = Vec::new();
        let mut start = 0;
        let mut end = 0;
        let mut has_group = false;
        for (index, frame) in frames.iter().enumerate() {
            if let Some(group) = frame.group.as_deref() {
                end = end.max(last[group]);
                has_group = true;
            }
            if index == end {
                if has_group {
                    spans.push(start..index + 1);
                }
                start = index + 1;
                end = index + 1;
                has_group = false;
            }
        }
        // Considering every older span, even one that is incomplete or
        // protected, is conservative: it can only make this proof fail.
        if spans.len() <= 1 {
            return true;
        }
        let mut remaining = MAX_BYTES;
        for span in &spans[..spans.len() - 1] {
            let mut before = 0u64;
            let mut after_lower = 0u64;
            for frame in &frames[span.clone()] {
                if !frame.spill_projection_safe {
                    return false;
                }
                for item in &frame.items {
                    let Some(chars) = bounded_json_characters(item, &mut remaining) else {
                        return false;
                    };
                    before = before.saturating_add(chars.saturating_add(1));
                    if item.get("type").and_then(Value::as_str) == Some("reasoning")
                        || crate::model::opaque::is_opaque(item)
                    {
                        continue;
                    }
                    if frame.spill_result_item
                        && item.get("type").and_then(Value::as_str) == Some("function_call_output")
                    {
                        let call = item.get("call_id").and_then(Value::as_str).unwrap_or("");
                        let minimum = json!({"omitted":true,"call_id":call,"output_bytes":0,"status":0,"execution_id":0,"exit_code":0,"original_node_id":frame.stamp.id});
                        let replacement = json!({"type":"function_call_output","call_id":call,"output":minimum.to_string()});
                        let Some(chars) = bounded_json_characters(&replacement, &mut remaining)
                        else {
                            return false;
                        };
                        after_lower = after_lower.saturating_add(chars.saturating_add(1));
                    } else {
                        after_lower = after_lower.saturating_add(chars.saturating_add(1));
                    }
                }
            }
            if after_lower < before {
                return false;
            }
        }
        true
    }

    /// Only completed groups before the newest can become ordinary spill
    /// targets. Ignore growth of the newest, protected group.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn old_tool_frontier(&self) -> String {
        use sha2::{Digest, Sha256};
        let Some(ordered) = self.source_order() else {
            return crate::digest::sha256_hex(format!("invalid:{}", self.0.witness.sha256));
        };
        let mut groups = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for frame in ordered.iter().flatten().copied() {
            if let Some(group) = frame.group.as_deref()
                && frame
                    .items
                    .iter()
                    .any(|item| item.get("type").and_then(Value::as_str) == Some("function_call"))
                && seen.insert(group)
            {
                groups.push(group);
            }
        }
        let Some(latest) = groups.pop() else {
            return crate::digest::sha256_hex("");
        };
        let prior = groups.into_iter().collect::<std::collections::HashSet<_>>();
        let mut hash = Sha256::new();
        for frame in ordered.into_iter().flatten() {
            if let Some(group) = frame.group.as_deref()
                && group != latest
                && prior.contains(group)
            {
                let stamp = &frame.stamp;
                hash.update(group.as_bytes());
                hash.update([0x1f]);
                hash.update(stamp.id.as_bytes());
                hash.update([0x1f]);
                hash.update(stamp.revision.to_string().as_bytes());
                hash.update([0x1f, b'0' + stamp.tombstone as u8, 0x1e]);
            }
        }
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    }
    pub fn items(&self) -> impl Iterator<Item = &Value> {
        self.0.frames.iter().flat_map(|frame| &frame.items)
    }
    /// Keep provenance with cached conversion; variable attachment bytes are
    /// bound after this immutable text plan has been loaded. The category is
    /// the item's source for request byte accounting (#186), local-only.
    pub(crate) fn sourced_items(
        &self,
    ) -> impl Iterator<Item = (&str, crate::shared::wire_bytes::Category, &Value)> {
        self.0.frames.iter().flat_map(|frame| {
            frame.items.iter().map(|item| {
                (
                    frame.stamp.id.as_str(),
                    crate::shared::wire_bytes::Category::of_history(
                        &frame.stamp.kind,
                        frame.spill_marker,
                        item,
                    ),
                    item,
                )
            })
        })
    }
    pub(crate) fn history_characters(&self) -> u64 {
        // Brackets plus separators; count JSON's UTF-8 scalars without cloning
        // the items or allocating a serialized array.
        let mut remaining = usize::MAX;
        self.items().enumerate().fold(2, |total, (index, item)| {
            total
                + u64::from(index != 0)
                + bounded_json_characters(item, &mut remaining).expect("replay JSON is bounded")
        })
    }
    pub fn materialize(&self) -> Vec<Value> {
        self.items().cloned().collect()
    }
}
struct Entry {
    context: Context,
    frames: Vec<Arc<Frame>>,
    last_ordinal: Option<i64>,
    bytes: usize,
    overhead: usize,
}
#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
    order: VecDeque<String>,
    retained: usize,
    hits: u64,
    append_hits: u64,
    rebuilds: u64,
    parsed_nodes: u64,
    evictions: u64,
    settings_reuses: u64,
}
impl State {
    fn metadata_bytes(&self) -> usize {
        let capacity = self.entries.capacity();
        // HashMap::capacity is usable slots; account for SwissTable's spare
        // buckets/control group as well as the VecDeque's allocated capacity.
        let buckets = if capacity == 0 {
            0
        } else {
            (capacity.saturating_mul(8) / 7).next_power_of_two()
        };
        let map = if buckets == 0 {
            0
        } else {
            buckets
                .saturating_mul(size_of::<(String, Entry)>() + 1)
                .saturating_add(32)
        };
        map.saturating_add(self.order.capacity() * size_of::<String>())
    }
    fn retained_bytes(&self) -> usize {
        self.retained.saturating_add(self.metadata_bytes())
    }
    fn compact_metadata(&mut self) {
        if self.entries.is_empty() {
            self.entries = HashMap::new();
            self.order = VecDeque::new();
        } else if self.entries.capacity() > self.entries.len().saturating_mul(4).max(16) {
            self.entries.shrink_to_fit();
            self.order.shrink_to_fit();
        }
    }
}
/// Byte counts include conservative structure costs, not only JSON wire length.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ReplayStats {
    pub retained_bytes: usize,
    pub live_bytes: usize,
    pub pinned_bytes: usize,
    pub threads: usize,
    pub metadata_bytes: usize,
    pub hits: u64,
    pub append_hits: u64,
    pub rebuilds: u64,
    pub parsed_nodes: u64,
    pub evictions: u64,
    pub settings_reuses: u64,
}
#[derive(Clone)]
pub struct ReplayCache {
    budget: usize,
    state: Arc<Mutex<State>>,
    ledger: Arc<Ledger>,
}
impl ReplayCache {
    pub fn new(budget: u64) -> Self {
        Self {
            budget: usize::try_from(budget).unwrap_or(usize::MAX),
            state: Arc::new(Mutex::new(State::default())),
            ledger: Arc::new(Ledger::default()),
        }
    }
    pub fn stats(&self) -> ReplayStats {
        let state = self.state.lock().expect("replay cache poisoned");
        ReplayStats {
            retained_bytes: state.retained_bytes(),
            live_bytes: self.ledger.live.load(Ordering::Acquire).saturating_add(
                state
                    .entries
                    .values()
                    .map(|entry| entry.overhead)
                    .sum::<usize>()
                    .saturating_add(state.metadata_bytes()),
            ),
            pinned_bytes: self.ledger.pinned.load(Ordering::Acquire),
            threads: state.entries.len(),
            metadata_bytes: state.metadata_bytes(),
            hits: state.hits,
            append_hits: state.append_hits,
            rebuilds: state.rebuilds,
            parsed_nodes: state.parsed_nodes,
            evictions: state.evictions,
            settings_reuses: state.settings_reuses,
        }
    }
    /// Assemble inside the snapshot and publish reuse only after it commits.
    pub fn load_and_commit(
        &self,
        tx: Transaction<'_>,
        thread: &str,
    ) -> Result<ReplayLease, StorageError> {
        let (lease, entry) = self.prepare(&tx, thread)?;
        tx.commit()?;
        self.publish(thread, entry);
        Ok(lease)
    }

    pub fn load(&self, db: &Connection, thread: &str) -> Result<ReplayLease, StorageError> {
        self.load_and_commit(db.unchecked_transaction()?, thread)
    }

    fn prepare(&self, db: &Connection, thread: &str) -> Result<(ReplayLease, Entry), StorageError> {
        let context=db.query_row("SELECT replay_path_revision,profile_revision,profile_id,model_id,reasoning_epoch FROM thread WHERE id=?1 AND deleted_at IS NULL",[thread],|row|Ok(Context{thread:thread.into(),path_revision:row.get(0)?,profile_revision:row.get(1)?,profile:row.get(2)?,model:row.get(3)?,epoch:row.get(4)?,adapter_version:ADAPTER_VERSION,tool_schema_version:TOOL_SCHEMA_VERSION}))?;
        let mut work = AssemblyBudget(MAX_RESPONSE_BYTES);
        work.charge(context.bytes())?;
        let mut state = self.state.lock().expect("replay cache poisoned");
        let reuse = state.entries.get(thread).filter(|entry| {
            entry.context.same_conversion(&context)
                && entry.context.path_revision == context.path_revision
        });
        let reused = reuse.map_or(0, |entry| entry.frames.len());
        let mut last_ordinal = reuse.and_then(|entry| entry.last_ordinal);
        let after = last_ordinal.unwrap_or(-1);
        let settings_reuse =
            reuse.is_some_and(|entry| entry.context.profile_revision != context.profile_revision);
        let reused_prefix = reuse.is_some();
        let mut statement = db.prepare("SELECT n.id,n.payload_revision,n.deleted_reason IS NOT NULL OR n.payload_json IS NULL,n.kind,n.import_origin_json IS NOT NULL,p.ordinal FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 AND p.ordinal>?2 ORDER BY p.ordinal")?;
        let mut rows = statement.query(rusqlite::params![thread, after])?;
        let mut stamps = Vec::new();
        while let Some(row) = rows.next()? {
            let id = row_text(row, 0)?;
            let kind = row_text(row, 3)?;
            work.charge(id.len() + kind.len())?;
            work.reserve_stamp_slot(&mut stamps)?;
            let mut stamp = Stamp {
                id: id.to_owned(),
                revision: row.get(1)?,
                tombstone: row.get(2)?,
                kind: kind.to_owned(),
                imported: row.get(4)?,
                preamble: None,
            };
            stamp.read_admission(db, thread)?;
            work.charge(stamp.preamble.as_ref().map_or(0, String::capacity))?;
            last_ordinal = Some(row.get(5)?);
            stamps.push(stamp);
        }
        let count = reused + stamps.len();
        work.charge(count * size_of::<Arc<Frame>>())?;
        let mut frames = Vec::with_capacity(count);
        if let Some(previous) = reuse {
            for frame in &previous.frames {
                work.charge(frame.bytes)?;
                frames.push(frame.clone());
            }
        }
        if settings_reuse {
            state.settings_reuses += 1;
        }
        if stamps.is_empty() && reused_prefix {
            state.hits += 1;
        } else if reused > 0 {
            state.append_hits += 1;
        } else {
            state.rebuilds += 1;
        }
        if !stamps.is_empty() {
            // Don't read an oversized SQLite value into the result row at all.
            let mut statement = db.prepare(
                "SELECT n.id, octet_length(n.payload_json),
                        CASE WHEN n.deleted_reason IS NULL AND octet_length(n.payload_json)<=?3 THEN n.payload_json END
                 FROM thread_path p JOIN node n ON n.id=p.node_id
                 WHERE p.thread_id=?1 AND p.ordinal>?2 ORDER BY p.ordinal",
            )?;
            let mut rows = statement.query(rusqlite::params![thread, after, work.0 as i64])?;
            let mut offset = reused;
            while let Some(row) = rows.next()? {
                let id = row_text(row, 0)?;
                let stamp = stamps
                    .get(offset - reused)
                    .filter(|stamp| stamp.id == id)
                    .ok_or_else(|| {
                        StorageError::Schema("replay path changed within its DB snapshot".into())
                    })?;
                let body = if stamp.tombstone
                    || crate::history::is_legacy_admission_node(&stamp.id, &stamp.kind)
                {
                    None
                } else {
                    work.check(row.get::<_, u32>(1)? as usize)?;
                    Some(row_text(row, 2)?)
                };
                state.parsed_nodes += u64::from(!stamp.tombstone);
                let kept = body.is_some()
                    && crate::history::keeps_reasoning(db, thread, context.epoch, id)?;
                let body = replay_body(db, stamp, body, &work)?;
                let frame = decode_frame(
                    offset,
                    stamp.clone(),
                    body.as_deref(),
                    context.epoch,
                    kept,
                    delegated_group(&frames),
                    &self.ledger,
                )?;
                work.charge(frame.bytes)?;
                frames.push(Arc::new(frame));
                offset += 1;
            }
            if offset != count {
                return Err(StorageError::Schema(
                    "replay path row count changed within its DB snapshot".into(),
                ));
            }
        }
        let overhead =
            context.bytes() + frames.capacity() * size_of::<Arc<Frame>>() + thread.len() * 2;
        let bytes = overhead.saturating_add(frames.iter().map(|frame| frame.bytes).sum::<usize>());
        drop(stamps);
        let lease = ReplayLease::new(&frames, Some(&work))?;
        Ok((
            lease,
            Entry {
                context,
                frames,
                last_ordinal,
                bytes,
                overhead,
            },
        ))
    }

    fn publish(&self, thread: &str, entry: Entry) {
        let mut state = self.state.lock().expect("replay cache poisoned");
        if let Some(previous) = state.entries.remove(thread) {
            state.retained = state.retained.saturating_sub(previous.bytes);
            state.order.retain(|id| id != thread);
        }
        if self.budget > 0 && entry.bytes <= self.budget {
            state.retained = state.retained.saturating_add(entry.bytes);
            state.order.push_back(thread.into());
            state.entries.insert(thread.into(), entry);
            while state.retained_bytes() > self.budget {
                let Some(old) = state.order.pop_front() else {
                    break;
                };
                if let Some(entry) = state.entries.remove(&old) {
                    state.retained = state.retained.saturating_sub(entry.bytes);
                    state.evictions += 1;
                }
                state.compact_metadata();
            }
        }
        state.compact_metadata();
    }
}
type ReadPreamble = fn(&Connection, &str, &str) -> rusqlite::Result<Option<String>>;

/// Saved input nodes converted one by one, without the path around them. They
/// are messages, notices and attachments: none carries reasoning or a tool group.
fn input_frames(
    db: &Connection,
    thread: &str,
    nodes: &[String],
    epoch: i64,
    preamble: ReadPreamble,
) -> Result<Vec<Frame>, StorageError> {
    let ledger = Arc::new(Ledger::default());
    let mut work = AssemblyBudget(MAX_RESPONSE_BYTES);
    let mut statement = db.prepare_cached(
        "SELECT kind,payload_revision,deleted_reason IS NOT NULL OR payload_json IS NULL,
                import_origin_json IS NOT NULL,octet_length(payload_json),
                CASE WHEN octet_length(payload_json)<=?2 THEN payload_json END
         FROM node WHERE id=?1",
    )?;
    let mut frames = Vec::with_capacity(nodes.len());
    for (ordinal, node) in nodes.iter().enumerate() {
        let mut rows = statement.query(rusqlite::params![node, work.0 as i64])?;
        let row = rows.next()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let mut stamp = Stamp {
            id: node.clone(),
            revision: row.get(1)?,
            tombstone: row.get(2)?,
            kind: row.get(0)?,
            imported: row.get(3)?,
            preamble: None,
        };
        let body = if stamp.tombstone {
            None
        } else {
            work.check(row.get::<_, i64>(4)? as usize)?;
            Some(row_text(row, 5)?)
        };
        if body.is_some() && stamp.kind == "user" {
            stamp.preamble = preamble(db, node, thread)?;
        }
        let frame = decode_frame(ordinal, stamp, body, epoch, false, |_| false, &ledger)?;
        work.charge(frame.bytes)?;
        frames.push(frame);
    }
    Ok(frames)
}

/// One saved message that is not on the selected path yet, projected as a
/// grant projects its input: the sender preamble, then the converted items (#730).
pub(crate) fn project_message_node(
    db: &Connection,
    thread: &str,
    node: &str,
    epoch: i64,
) -> Result<Vec<Value>, StorageError> {
    let frames = input_frames(
        db,
        thread,
        &[node.to_owned()],
        epoch,
        admission::held_preamble,
    )?;
    Ok(frames
        .iter()
        .flat_map(|frame| frame.items.iter().cloned())
        .collect())
}

/// What one agent Turn is granted: its own input nodes, never the History
/// around them (#810).
pub(crate) struct AgentInput {
    pub(crate) items: Vec<Value>,
    witness: AgentInputWitness,
}
/// The granted nodes in path order, recorded in the attempt's manifest so
/// `shellboy thread request --attempt` can show the same input again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AgentInputWitness {
    node_ids: Vec<String>,
    #[serde(flatten)]
    stamps: PathWitness,
}
impl AgentInput {
    pub(crate) fn load(
        db: &Connection,
        thread: &str,
        nodes: &[String],
        epoch: i64,
    ) -> Result<Self, StorageError> {
        let frames = input_frames(db, thread, nodes, epoch, admission::preamble)?;
        Ok(Self {
            witness: AgentInputWitness {
                node_ids: nodes.to_vec(),
                stamps: PathWitness::of(frames.iter()),
            },
            items: frames
                .iter()
                .flat_map(|frame| frame.items.iter().cloned())
                .collect(),
        })
    }
    /// The input a saved attempt was granted; `None` when a node has changed.
    pub(crate) fn load_saved(
        db: &Connection,
        thread: &str,
        saved: &AgentInputWitness,
        epoch: i64,
    ) -> Result<Option<Self>, StorageError> {
        match Self::load(db, thread, &saved.node_ids, epoch) {
            Ok(input) => Ok((input.witness == *saved).then_some(input)),
            Err(StorageError::Sqlite(rusqlite::Error::QueryReturnedNoRows)) => Ok(None),
            Err(error) => Err(error),
        }
    }
    pub(crate) fn witness(&self) -> &AgentInputWitness {
        &self.witness
    }
}

pub(crate) fn convert(value: Value, epoch: i64) -> Vec<Value> {
    convert_source(value, epoch, false, false)
}
/// `kept`: the node lies before an earlier edit point and its reasoning was
/// sendable then, so its prefix is unchanged and it replays as saved (#182).
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn convert_kept(value: Value, epoch: i64, kept: bool) -> Vec<Value> {
    convert_source(value, epoch, kept, false)
}

pub(crate) fn convert_source(
    mut value: Value,
    epoch: i64,
    kept: bool,
    imported: bool,
) -> Vec<Value> {
    let stored_epoch = value.get("reasoning_epoch").and_then(Value::as_i64);
    if let Some(output) = value.get_mut("output").and_then(Value::as_array_mut) {
        return std::mem::take(output)
            .into_iter()
            .filter(|item| {
                // Providers bind reasoning and signed opaque blocks to the
                // model; resend them only while the epoch is unchanged.
                (item.get("type").and_then(Value::as_str) != Some("reasoning")
                    && !crate::model::opaque::is_opaque(item))
                    || (!imported && (stored_epoch == Some(epoch) || kept))
            })
            .map(outbound_item)
            .collect();
    }
    if let Some(object) = value.as_object_mut() {
        if let Some(item) = object.remove("item") {
            return vec![outbound_item(item)];
        }
        if object.contains_key("role") {
            object.remove("event_id");
            return vec![outbound_item(value)];
        }
    }
    Vec::new()
}
// Provider-local item identities are not conversation identities. Normalize only
// the outbound copy; call_id still pairs calls/results and reasoning is opaque.
fn outbound_item(mut item: Value) -> Value {
    // Epochs belong to saved replay metadata, never to a provider input item.
    // Only this outbound copy is changed; content and opaque blocks stay intact.
    if let Some(object) = item.as_object_mut() {
        object.remove("reasoning_epoch");
    }
    // Generic assistant nodes (for example a saved human-approval ask) may
    // store their text using the user-side input_text content tag. Responses
    // accepts output_text/refusal for assistant messages; normalize only the
    // outbound replay copy, never the saved node or user content.
    if item.get("role").and_then(Value::as_str) == Some("assistant")
        && let Some(content) = item.get_mut("content").and_then(Value::as_array_mut)
    {
        for part in content {
            if part.get("type").and_then(Value::as_str) == Some("input_text") {
                part["type"] = Value::String("output_text".into());
            }
        }
    }
    let message_or_call = match item.get("type").and_then(Value::as_str) {
        Some("message" | "function_call") => true,
        None => item.get("role").is_some(),
        _ => false,
    };
    if message_or_call && let Some(object) = item.as_object_mut() {
        object.remove("id");
    }
    item
}
fn bounded_json_characters(item: &Value, remaining: &mut usize) -> Option<u64> {
    struct Counter<'a> {
        remaining: &'a mut usize,
        characters: u64,
    }
    impl std::io::Write for Counter<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > *self.remaining {
                return Err(std::io::ErrorKind::OutOfMemory.into());
            }
            *self.remaining -= bytes.len();
            self.characters = self
                .characters
                .saturating_add(bytes.iter().filter(|byte| **byte & 0xc0 != 0x80).count() as u64);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter {
        remaining,
        characters: 0,
    };
    serde_json::to_writer(&mut counter, item).ok()?;
    Some(counter.characters)
}

enum FrameError {
    Storage(StorageError),
    Tool(tool_order::ToolGroupFault),
}
impl From<StorageError> for FrameError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}
impl From<tool_order::ToolGroupFault> for FrameError {
    fn from(error: tool_order::ToolGroupFault) -> Self {
        Self::Tool(error)
    }
}
impl From<FrameError> for StorageError {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::Storage(error) => error,
            FrameError::Tool(error) => error.into(),
        }
    }
}
/// Whether `group` belongs to a delegated step, read from the earlier selected
/// frames. A result node carries only its `group_id`; the step that owns the
/// group precedes it on the path, since one transaction appends both.
fn delegated_group(frames: &[Arc<Frame>]) -> impl Fn(&str) -> bool + '_ {
    |group| {
        frames
            .iter()
            .rev()
            .find(|frame| frame.group.as_deref() == Some(group))
            .is_some_and(|frame| frame.delegated)
    }
}
fn decode_frame(
    ordinal: usize,
    stamp: Stamp,
    body: Option<&str>,
    epoch: i64,
    kept: bool,
    delegated_group: impl Fn(&str) -> bool,
    ledger: &Arc<Ledger>,
) -> Result<Frame, StorageError> {
    decode_frame_checked(ordinal, stamp, body, epoch, kept, delegated_group, ledger)
        .map_err(StorageError::from)
}
fn decode_frame_checked(
    ordinal: usize,
    stamp: Stamp,
    body: Option<&str>,
    epoch: i64,
    kept: bool,
    delegated_group: impl Fn(&str) -> bool,
    ledger: &Arc<Ledger>,
) -> Result<Frame, FrameError> {
    #[cfg(test)]
    let mut proof = (true, false);
    let body = body.filter(|_| !crate::history::is_legacy_admission_node(&stamp.id, &stamp.kind));
    let (group, mut items, spill_marker, delegated) = match body {
        None => (None, Vec::new(), false, false),
        Some(body) => {
            let value: Value = serde_json::from_str(body)
                .map_err(|error| StorageError::Schema(error.to_string()))?;
            let group = value
                .get("group_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let spill = value.get("spill_version").is_some();
            // The saved origin decides: the step's own marker (kept on a spill
            // of its group), or for a result node the step that owns its group.
            // Never the tool name.
            let delegated = match stamp.kind.as_str() {
                "assistant_response" | "spill" => {
                    value.get("delegated_step").and_then(Value::as_bool) == Some(true)
                }
                "tool_result" => group.as_deref().is_some_and(&delegated_group),
                _ => false,
            };
            #[cfg(test)]
            {
                proof = {
                    let no_output = value.get("output").and_then(Value::as_array).is_none();
                    let safe =
                        !(no_output && value.get("role").is_some() && value.get("item").is_some());
                    let result = safe
                        && no_output
                        && value
                            .get("item")
                            .and_then(|item| item.get("type"))
                            .and_then(Value::as_str)
                            == Some("function_call_output");
                    (safe, result)
                }
            }
            // Only the native shell writer saves a local grouped tool_result
            // as a single item. Never interpret CLI stdout or an imported item.
            let native_shell = stamp.kind == "tool_result"
                && !stamp.imported
                && !spill
                && group.is_some()
                && value.get("output").is_none()
                && value.get("role").is_none()
                && value.get("item").is_some();
            // A failed attempt's published commentary is visible History, not
            // adopted provider input. An import cannot mint that classification.
            let unadopted = stamp.kind == "assistant_response"
                && !stamp.imported
                && value
                    .get("unadopted_attempt_id")
                    .and_then(Value::as_str)
                    .is_some();
            let mut items = if unadopted {
                Vec::new()
            } else {
                convert_source(value, epoch, kept, stamp.imported)
            };
            // A delegated result has the native result's shape: convert it
            // first, never through the native shell projection; the spill
            // pairing check then sees the converted call IDs.
            if delegated {
                items = items
                    .into_iter()
                    .map(|item| delegated::outbound(item, spill))
                    .collect();
            } else if native_shell && let [item] = items.as_mut_slice() {
                shell_result::project(item);
            }
            (
                group,
                if spill {
                    tool_order::inline_spill_checked(items)?
                } else {
                    items
                },
                spill,
                delegated,
            )
        }
    };
    if let Some(text) = stamp.preamble.as_deref().filter(|_| !items.is_empty()) {
        items.insert(
            0,
            serde_json::json!({"role":"developer","content":[{"type":"input_text","text":text}]}),
        );
    }
    #[cfg(not(test))]
    let _ = ordinal;
    let bytes = size_of::<Frame>()
        + 2 * size_of::<usize>()
        + stamp.id.capacity()
        + stamp.kind.capacity()
        + stamp.preamble.as_ref().map_or(0, String::capacity)
        + group.as_ref().map_or(0, String::capacity)
        + items.capacity() * size_of::<Value>()
        + items
            .iter()
            .map(crate::memory::json_retained_bytes)
            .sum::<usize>();
    ledger.live.fetch_add(bytes, Ordering::AcqRel);
    Ok(Frame {
        #[cfg(test)]
        ordinal,
        stamp,
        items,
        group,
        delegated,
        #[cfg(test)]
        spill_result_item: proof.1,
        #[cfg(test)]
        spill_projection_safe: proof.0,
        spill_marker,
        bytes,
        pins: AtomicUsize::new(0),
        ledger: ledger.clone(),
    })
}

/// Uncached read of the first `nodes` saved path nodes (all when `None`),
/// converted for `epoch`. For read-only inspection; it never touches a cache
/// and reads only the Thread's own selected path.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn load_uncached(
    db: &Connection,
    thread: &str,
    nodes: Option<usize>,
    epoch: i64,
) -> Result<ReplayLease, StorageError> {
    load_uncached_mode(db, thread, nodes, epoch, false)
}
pub(crate) fn load_for_inspection(
    db: &Connection,
    thread: &str,
    expected: Option<&PathWitness>,
    epoch: i64,
) -> Result<Option<ReplayLease>, StorageError> {
    if let Some(expected) = expected {
        // Check association before interpreting a different path as this attempt.
        // The caller holds the same read transaction for this and the body read.
        let mut statement = db.prepare("SELECT n.id,n.payload_revision,n.deleted_reason IS NOT NULL OR n.payload_json IS NULL FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 ORDER BY p.ordinal LIMIT ?2")?;
        let mut rows = statement.query(rusqlite::params![
            thread,
            i64::try_from(expected.nodes).unwrap_or(i64::MAX)
        ])?;
        let mut hash = Sha256::new();
        let mut count = 0;
        while let Some(row) = rows.next()? {
            PathWitness::append_stamp(
                &mut hash,
                row_text(row, 0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, bool>(2)?,
            );
            count += 1;
        }
        if count != expected.nodes || finish_sha256_hex(hash) != expected.sha256 {
            return Ok(None);
        }
    }
    load_uncached_mode(db, thread, expected.map(|w| w.nodes), epoch, true).map(Some)
}
fn load_uncached_mode(
    db: &Connection,
    thread: &str,
    nodes: Option<usize>,
    epoch: i64,
    inspect: bool,
) -> Result<ReplayLease, StorageError> {
    let limit = nodes.map_or(-1, |n| i64::try_from(n).unwrap_or(i64::MAX));
    let ledger = Arc::new(Ledger::default());
    let mut statement = db.prepare("SELECT n.id,n.payload_revision,n.deleted_reason IS NOT NULL OR n.payload_json IS NULL,n.payload_json,n.kind,n.import_origin_json IS NOT NULL FROM thread_path p JOIN node n ON n.id=p.node_id WHERE p.thread_id=?1 ORDER BY p.ordinal LIMIT ?2")?;
    let mut rows = statement.query(rusqlite::params![thread, limit])?;
    let mut frames = Vec::new();
    let mut decode_fault = false;
    while let Some(row) = rows.next()? {
        let mut stamp = Stamp {
            id: row.get(0)?,
            revision: row.get(1)?,
            tombstone: row.get(2)?,
            kind: row.get(4)?,
            preamble: None,
            imported: row.get(5)?,
        };
        stamp.read_admission(db, thread)?;
        let body = if stamp.tombstone {
            None
        } else {
            Some(row_text(row, 3)?)
        };
        let kept = body.is_some() && crate::history::keeps_reasoning(db, thread, epoch, &stamp.id)?;
        let body = replay_body(db, &stamp, body, &AssemblyBudget(MAX_RESPONSE_BYTES))?;
        match decode_frame_checked(
            frames.len(),
            stamp,
            body.as_deref(),
            epoch,
            kept,
            delegated_group(&frames),
            &ledger,
        ) {
            Ok(frame) => frames.push(Arc::new(frame)),
            Err(FrameError::Tool(_)) if inspect => decode_fault = true,
            Err(error) => return Err(error.into()),
        }
    }
    if inspect {
        // Finish decoding the selected snapshot before reporting a tool fault.
        if decode_fault {
            return Err(inspection::unassociated_fault());
        }
        inspection::validate(db, thread, &frames)?;
        return ReplayLease::new(&frames, None).map_err(|_| inspection::unassociated_fault());
    }
    ReplayLease::new(&frames, None)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    #[test]
    fn outbound_metadata_boundary_preserves_all_replay_shapes() {
        let shapes = [
            json!({"role":"user","content":[{"type":"input_text","text":"literal reasoning_epoch"}],"reasoning_epoch":7}),
            json!({"item":{"type":"function_call_output","call_id":"call-1","output":"{\"reasoning_epoch\":7}","reasoning_epoch":7}}),
            json!({"reasoning_epoch":7,"output":[
                {"type":"message","id":"provider-message","role":"assistant","content":[{"type":"output_text","text":"answer"}],"reasoning_epoch":7},
                {"type":"function_call","id":"provider-call","call_id":"call-1","name":"shell","arguments":"{\"command\":\"printf reasoning_epoch\"}","reasoning_epoch":7},
                {"type":"reasoning","id":"signed-id","summary":[],"encrypted_content":"signed-opaque","reasoning_epoch":7}
            ]}),
        ];
        for saved in shapes {
            let before = serde_json::to_vec(&saved).unwrap();
            let mut expected = if let Some(items) = saved.get("output") {
                items.as_array().unwrap().clone()
            } else if let Some(item) = saved.get("item") {
                vec![item.clone()]
            } else {
                vec![saved.clone()]
            };
            for item in &mut expected {
                let object = item.as_object_mut().unwrap();
                object.remove("reasoning_epoch");
                if matches!(
                    object.get("type").and_then(Value::as_str),
                    Some("message" | "function_call")
                ) {
                    object.remove("id");
                }
            }
            let wire = crate::model::dialect::encode(
                crate::config::Api::Responses,
                json!({"model":"synthetic","input":convert(saved.clone(), 7)}),
            )
            .unwrap();
            let wire: Value = serde_json::from_slice(&serde_json::to_vec(&wire).unwrap()).unwrap();
            assert_eq!(serde_json::to_vec(&saved).unwrap(), before);
            for item in wire["input"].as_array().unwrap() {
                assert!(
                    item.get("reasoning_epoch").is_none(),
                    "internal epoch leaked to Responses"
                );
            }
            assert_eq!(wire["input"], json!(expected));
        }
    }
    use super::*;
    use serde_json::json;

    #[test]
    fn replay_assembly_refuses_unfunded_stamp_capacity_before_growth() {
        let slot = size_of::<Stamp>();
        let mut work = AssemblyBudget(5 * slot);
        let mut stamps = Vec::new();
        for n in 0..2 {
            work.reserve_stamp_slot(&mut stamps).unwrap();
            stamps.push(Stamp {
                id: String::new(),
                revision: n,
                tombstone: false,
                kind: String::new(),
                imported: false,
                preamble: None,
            });
        }
        assert_eq!(work.0, 3 * slot);
        let error = work.reserve_stamp_slot(&mut stamps).unwrap_err();
        assert_eq!(error.into_api_error().code, ErrorCode::InputLimit);
        assert_eq!(stamps.capacity(), 2);

        let mut work = AssemblyBudget(4 * slot);
        work.reserve_stamp_slot(&mut stamps).unwrap();
        assert_eq!(stamps.capacity(), 4);
        assert_eq!(work.0, 2 * slot);
    }

    #[test]
    fn proactive_witness_ignores_current_suffix_and_tracks_older_tool_groups() {
        fn frame(ordinal: usize, id: &str, group: Option<&str>, item: Value) -> Arc<Frame> {
            let ledger = Arc::new(Ledger::default());
            ledger.live.fetch_add(1, Ordering::AcqRel);
            let spill_result_item =
                item.get("type").and_then(Value::as_str) == Some("function_call_output");
            Arc::new(Frame {
                ordinal,
                stamp: Stamp {
                    id: id.into(),
                    revision: 1,
                    tombstone: false,
                    kind: "fixture".into(),
                    preamble: None,
                    imported: false,
                },
                items: vec![item],
                group: group.map(str::to_owned),
                delegated: false,
                spill_result_item,
                spill_projection_safe: true,
                spill_marker: false,
                bytes: 1,
                pins: AtomicUsize::new(0),
                ledger,
            })
        }
        let call =
            |id: &str| json!({"type":"function_call","call_id":id,"name":"shell","arguments":"{}"});
        let output =
            |id: &str| json!({"type":"function_call_output","call_id":id,"output":"synthetic"});
        let first = vec![
            frame(0, "c1", Some("g1"), call("a")),
            frame(1, "r1", Some("g1"), output("a")),
        ];
        let first_lease = ReplayLease::new(&first, None).unwrap();
        let witness = first_lease.witness().clone();
        let protected = first_lease.old_tool_frontier();
        let mut appended = first.clone();
        appended.push(frame(
            2,
            "current",
            None,
            json!({"type":"message","role":"assistant","content":[]}),
        ));
        let appended_lease = ReplayLease::new(&appended, None).unwrap();
        assert!(appended_lease.extends(&witness));
        assert_eq!(
            appended_lease.old_tool_frontier(),
            protected,
            "ordinary current-turn growth is not a new spill target"
        );
        appended.push(frame(3, "c2", Some("g2"), call("b")));
        appended.push(frame(4, "r2", Some("g2"), output("b")));
        let later = ReplayLease::new(&appended, None).unwrap();
        assert!(
            later.proves_no_reducing_older_tools(),
            "tiny old groups are not reducible"
        );
        assert!(later.extends(&witness));
        assert_ne!(
            later.old_tool_frontier(),
            protected,
            "the first group becomes older than the protected newest group"
        );
        appended[4] = frame(4, "r2-new", Some("g2"), output("b"));
        let latest_changed = ReplayLease::new(&appended, None).unwrap();
        assert_eq!(
            latest_changed.old_tool_frontier(),
            later.old_tool_frontier(),
            "changes to the latest protected group alone do not create a new target"
        );
        let large = ReplayLease::new(&[
            frame(0,"large-c",Some("big"),call("big-call")),
            frame(1,"large-r",Some("big"),json!({"type":"function_call_output","call_id":"big-call","output":"x".repeat(50_000)})),
            frame(2,"new-c",Some("new"),call("new-call")),
            frame(3,"new-r",Some("new"),output("new-call")),
        ], None).unwrap();
        assert!(
            !large.proves_no_reducing_older_tools(),
            "a potentially useful older group is never suppressed"
        );
        let mut ambiguous = frame(
            1,
            "ambiguous-result",
            Some("ambiguous"),
            output("ambiguous-call"),
        );
        Arc::get_mut(&mut ambiguous).unwrap().spill_projection_safe = false;
        let ambiguous = ReplayLease::new(
            &[
                frame(
                    0,
                    "ambiguous-call",
                    Some("ambiguous"),
                    call("ambiguous-call"),
                ),
                ambiguous,
                frame(2, "last-call", Some("last"), call("last-call")),
                frame(3, "last-result", Some("last"), output("last-call")),
            ],
            None,
        )
        .unwrap();
        assert!(
            !ambiguous.proves_no_reducing_older_tools(),
            "ambiguous role/item conversion is never used to prove no target"
        );
        let mut unicode_budget = 4096;
        let unicode = json!({"text":"旧\n🦀\u{1f}é"});
        assert_eq!(
            bounded_json_characters(&unicode, &mut unicode_budget),
            Some(unicode.to_string().chars().count() as u64)
        );
        assert!(bounded_json_characters(&unicode, &mut 1usize).is_none());
        let long: Vec<_> = (0..4097)
            .map(|index| {
                frame(
                    index,
                    &format!("long-{index}"),
                    None,
                    json!({"role":"user","content":"synthetic"}),
                )
            })
            .collect();
        assert!(
            ReplayLease::new(&long, None)
                .unwrap()
                .proves_no_reducing_older_tools(),
            "a long protected Turn with no tools needs no group scan"
        );
        let rewritten = ReplayLease::new(
            &[frame(
                0,
                "changed",
                None,
                json!({"role":"user","content":"synthetic"}),
            )],
            None,
        )
        .unwrap();
        assert!(!rewritten.extends(&witness));
    }

    #[test]
    fn nonreducing_proof_never_hides_a_real_reducing_spill() {
        let ledger = Arc::new(Ledger::default());
        for size in [0, 1, 16, 128, 512, 4096, 50_000] {
            for status in [Value::Null, json!(0), json!(""), json!("completed")] {
                let call = json!({"group_id":"g1","reasoning_epoch":0,"output":[{"type":"function_call","call_id":"a","name":"shell","arguments":"{}"}]});
                let output = json!({"group_id":"g1","item":{"type":"function_call_output","call_id":"a","output":json!({"status":status,"stdout":"x".repeat(size)}).to_string()}});
                let later_call = json!({"group_id":"g2","output":[{"type":"function_call","call_id":"b","name":"shell","arguments":"{}"}]});
                let later_output = json!({"group_id":"g2","item":{"type":"function_call_output","call_id":"b","output":"{}"}});
                let sources = [
                    ("call".to_owned(), call),
                    ("result".to_owned(), output),
                    ("later-call".to_owned(), later_call),
                    ("later-result".to_owned(), later_output),
                ];
                let actual = crate::compaction::test_spill_reduces(&sources[..2], 0);
                let frames: Vec<_> = sources
                    .iter()
                    .enumerate()
                    .map(|(ordinal, (id, payload))| {
                        Arc::new(
                            decode_frame(
                                ordinal,
                                Stamp {
                                    id: id.clone(),
                                    revision: 0,
                                    tombstone: false,
                                    kind: "fixture".into(),
                                    preamble: None,
                                    imported: false,
                                },
                                Some(&payload.to_string()),
                                0,
                                false,
                                |_: &str| false,
                                &ledger,
                            )
                            .unwrap(),
                        )
                    })
                    .collect();
                let replay = ReplayLease::new(&frames, None).unwrap();
                assert!(
                    !(actual && replay.proves_no_reducing_older_tools()),
                    "size={size} actual reducing spill must not be suppressed"
                );
            }
        }
        let sources = [
            (
                "combined-call".to_owned(),
                json!({"group_id":"g1","output":[{"type":"function_call","call_id":"a","name":"shell","arguments":"{}"}]}),
            ),
            (
                "combined-result".to_owned(),
                json!({"group_id":"g1","output":[{"type":"function_call_output","call_id":"a","output":""}]}),
            ),
            (
                "later-call".to_owned(),
                json!({"group_id":"g2","output":[{"type":"function_call","call_id":"b","name":"shell","arguments":"{}"}]}),
            ),
            (
                "later-result".to_owned(),
                json!({"group_id":"g2","item":{"type":"function_call_output","call_id":"b","output":""}}),
            ),
        ];
        assert!(!crate::compaction::test_spill_reduces(&sources[..2], 0));
        let frames: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(ordinal, (id, payload))| {
                Arc::new(
                    decode_frame(
                        ordinal,
                        Stamp {
                            id: id.clone(),
                            revision: 0,
                            tombstone: false,
                            kind: "fixture".into(),
                            preamble: None,
                            imported: false,
                        },
                        Some(&payload.to_string()),
                        0,
                        false,
                        |_: &str| false,
                        &ledger,
                    )
                    .unwrap(),
                )
            })
            .collect();
        let replay = ReplayLease::new(&frames, None).unwrap();
        drop(frames);
        assert!(
            replay.proves_no_reducing_older_tools(),
            "an unchanged output-array group has a valid proof"
        );
        drop(replay);
        assert_eq!(ledger.live.load(Ordering::Acquire), 0);
    }

    #[test]
    fn opaque_items_replay_byte_exact_only_in_their_epoch() {
        let block = json!({"type":"thinking","thinking":"考え\n\"x\"","signature":"EqQB/+=="});
        let item = crate::model::opaque::wrap("anthropic_messages", "thinking", block.clone());
        let saved = json!({"reasoning_epoch":2,"output":[item,
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok"}]}]});
        // Through the stored form, as the history reload does.
        let saved: Value = serde_json::from_str(&saved.to_string()).unwrap();
        let same = convert(saved.clone(), 2);
        assert_eq!(same.len(), 2);
        assert_eq!(same[0]["block"], block);
        assert_eq!(same[0]["block"]["signature"], "EqQB/+==");
        // A model or connection change bumps the epoch: the item stays saved
        // but is not sent again; other items are unaffected.
        let later = convert(saved, 3);
        assert_eq!(later.len(), 1);
        assert_eq!(later[0]["role"], "assistant");
    }

    #[test]
    fn replayed_assistant_input_text_is_normalized_for_responses_without_touching_user_text() {
        use crate::config::Api;

        let assistant = json!({"role":"assistant","content":[
            {"type":"input_text","text":"approval question"},
            {"type":"output_text","text":"existing answer"},
            {"type":"refusal","refusal":"refused"}
        ]});
        let user = json!({"role":"user","content":[{"type":"input_text","text":"reply"}]});
        let assistant_replay = convert(assistant.clone(), 0);
        let user_replay = convert(user.clone(), 0);
        let request = crate::model::response_request(
            "synthetic",
            [user_replay, assistant_replay].concat(),
            None,
            false,
        );
        let wire = crate::model::dialect::encode(Api::Responses, request).unwrap();

        assert_eq!(wire["input"][0]["content"][0]["type"], "input_text");
        assert_eq!(wire["input"][1]["content"][0]["type"], "output_text");
        assert_eq!(wire["input"][1]["content"][1]["type"], "output_text");
        assert_eq!(wire["input"][1]["content"][2]["type"], "refusal");
        for part in wire["input"][1]["content"].as_array().unwrap() {
            assert!(matches!(
                part["type"].as_str(),
                Some("output_text" | "refusal")
            ));
        }
        assert_eq!(
            assistant["content"][0]["type"], "input_text",
            "saved history is immutable"
        );
        assert_eq!(user["content"][0]["type"], "input_text");
    }

    #[tokio::test]
    async fn old_adapter_cache_is_rebuilt_from_unchanged_database() {
        let root = tempfile::tempdir().unwrap();
        let worker = crate::storage::DbWorker::open(root.path().join("db"))
            .await
            .unwrap();
        worker.call(|db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/AGENTS.md','p','m','now')", [])?;
            let tx = db.transaction()?;
            crate::history::append_node(&tx, "t", "n", None, "fixture", &json!({"output":[{"type":"message","id":"chatcmpl-old","role":"assistant","content":[],"status":"completed"}]}), "now")?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let cache = ReplayCache::new(1_000_000);
        let run = cache.clone();
        worker.call(move |db| {
            drop(run.load(db, "t")?);
            {
                let mut state = run.state.lock().unwrap();
                let entry = state.entries.get_mut("t").unwrap();
                entry.context.adapter_version = 1;
                // Simulate a retained old conversion, rather than merely testing
                // version equality: a stale frame must never reach the request.
                let frame = Arc::get_mut(&mut entry.frames[0]).unwrap();
                frame.items[0] = json!({"type":"message","id":"chatcmpl-stale","reasoning_epoch":0});
            }
            let lease = run.load(db, "t")?;
            assert_eq!(lease.materialize(), vec![json!({"type":"message","role":"assistant","content":[],"status":"completed"})]);
            let saved: String = db.query_row("SELECT payload_json FROM node WHERE id='n'", [], |r| r.get(0))?;
            assert_eq!(serde_json::from_str::<Value>(&saved).unwrap()["output"][0]["id"], "chatcmpl-old");
            assert_eq!(run.stats().parsed_nodes, 2);
            assert_eq!(run.stats().hits, 0);
            Ok(())
        }).await.unwrap();
        worker.shutdown().await.unwrap();
    }

    /// #186: each replayed item carries its source from the saved node kind;
    /// a spill's tool results are placeholders.
    #[tokio::test]
    async fn replayed_items_carry_their_saved_source_category() {
        use crate::shared::wire_bytes::Category;
        let root = tempfile::tempdir().unwrap();
        let worker = crate::storage::DbWorker::open(root.path().join("db"))
            .await
            .unwrap();
        worker.call(|db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/AGENTS.md','p','m','now')", [])?;
            let tx = db.transaction()?;
            let text = |role: &str| json!({"role":role,"content":[{"type":"input_text","text":"x"}]});
            crate::history::append_node(&tx, "t", "u", None, "user", &text("user"), "now")?;
            crate::history::append_node(&tx, "t", "s", None, "summary", &text("developer"), "now")?;
            crate::history::append_node(&tx, "t", "c", None, "context", &text("developer"), "now")?;
            crate::history::append_node(&tx, "t", "e", None, "event", &text("developer"), "now")?;
            crate::history::append_node(&tx, "t", "p", None, "spill", &json!({"spill_version":1,"reasoning_epoch":0,"output":[
                {"type":"function_call","call_id":"k","name":"shell","arguments":"{}"},
                {"type":"function_call_output","call_id":"k","output":"{\"omitted\":true}"}]}), "now")?;
            tx.commit()?;
            let lease = load_uncached(db, "t", None, 0)?;
            let categories: Vec<_> = lease.sourced_items().map(|(_, category, _)| category).collect();
            assert_eq!(categories, vec![Category::User, Category::Summary, Category::Context, Category::Notice, Category::ToolCall, Category::SpillPlaceholder]);
            Ok(())
        }).await.unwrap();
        worker.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod prefix_tests;
