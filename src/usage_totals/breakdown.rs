//! Finite saved-attempt scan windows; no write-worker or persistent aggregates.
use super::*;
use crate::protocol::{MAX_FRAME_BYTES, PageCursor, Response, UsageBreakdownCache, UsageGetArgs};
use chrono::{Duration, FixedOffset, Local, Utc};
use sha2::{Digest, Sha256};

const ROW_LIMIT: usize = 10_000;
// A page may hold at most this much summary JSON plus one lookahead row.
const COMPACTION_PAGE_BYTES: usize = 4 * 1024 * 1024;
const GROUP_LIMIT: u32 = 168;
fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn expired() -> ApiError {
    ApiError::new(ErrorCode::CursorExpired, "invalid usage breakdown cursor")
}
fn offset(zone: &str) -> Result<Option<FixedOffset>, ApiError> {
    match zone {
        "local" => Ok(None),
        "UTC" => Ok(FixedOffset::east_opt(0)),
        _ => {
            let b = zone.as_bytes();
            if b.len() != 6
                || !matches!(b[0], b'+' | b'-')
                || b[3] != b':'
                || ![b[1], b[2], b[4], b[5]].iter().all(u8::is_ascii_digit)
            {
                return Err(invalid("timezone must be local, UTC, or +HH:MM/-HH:MM"));
            }
            let hours = (b[1] - b'0') as i32 * 10 + (b[2] - b'0') as i32;
            let minutes = (b[4] - b'0') as i32 * 10 + (b[5] - b'0') as i32;
            if hours > 23 || minutes > 59 {
                return Err(invalid("invalid timezone offset"));
            }
            Ok(FixedOffset::east_opt(
                (hours * 3600 + minutes * 60) * if b[0] == b'-' { -1 } else { 1 },
            ))
        }
    }
}
pub(crate) fn validate(a: &UsageGetArgs) -> Result<(), ApiError> {
    if let Some(group) = &a.group_by {
        if !matches!(
            group.as_ref(),
            "hour" | "day" | "thread" | "model" | "shell-exit"
        ) {
            return Err(invalid(
                "group_by must be hour, day, thread, model, or shell-exit",
            ));
        }
        offset(a.timezone.as_deref().unwrap_or("local"))?;
        if !(1..=GROUP_LIMIT).contains(&a.limit.unwrap_or(GROUP_LIMIT)) {
            return Err(invalid("usage group limit must be 1..=168"));
        }
        if a.include_children && a.thread_id.is_none() {
            return Err(invalid(
                "grouped include_children requires an explicit thread",
            ));
        }
        window(a, None)?;
    } else if a.timezone.is_some() || a.limit.is_some() || a.cursor.is_some() {
        return Err(invalid("timezone, limit and cursor require group_by"));
    }
    Ok(())
}
fn window(a: &UsageGetArgs, saved: Option<&Scan>) -> Result<crate::readback::Window, ApiError> {
    let until = a
        .until
        .clone()
        .or_else(|| saved.map(|s| s.until.clone()))
        .unwrap_or_else(|| Utc::now().to_rfc3339());
    let end = DateTime::parse_from_rfc3339(&until).map_err(|_| invalid("invalid until"))?;
    let since = a
        .since
        .clone()
        .or_else(|| saved.map(|s| s.since.clone().into_boxed_str()))
        .map(Ok)
        .unwrap_or_else(|| {
            end.checked_sub_signed(Duration::hours(24))
                .map(|t| t.to_rfc3339().into_boxed_str())
                .ok_or_else(|| invalid("invalid default period"))
        })?;
    let w = crate::readback::Window::new(Some(&since), Some(&until))?;
    if w.until.unwrap() - w.since.unwrap() > Duration::days(31) {
        return Err(invalid("grouped usage period must not exceed 31 days"));
    }
    Ok(w)
}
#[derive(Clone, Serialize, Deserialize)]
struct Scan {
    since: String,
    until: String,
    after: Option<(String, i64)>,
    compaction_after: Option<(String, i64)>,
    group_offset: usize,
    continued: bool,
}
const SUMMARY_STARTED_AT: &str = "json_extract(input_manifest_json,'$.summary.started_at')";

// Fixed-width UTC seconds and nanoseconds preserve chronological order, including
// pre-epoch dates and leap seconds. Keep the SQL expression and bound in sync.
const SEEK_BIAS: i64 = 100_000_000_000;

fn time_key(column: &str, conversation: bool) -> String {
    // Chrono's saved-time grammar also accepts a space separator and a Unicode minus offset.
    let normalized = format!(
        "(CASE WHEN substr({column},11,1) IN ('T','t',' ') THEN substr({column},1,10)||'T'||substr({column},12,length({column})-17)||replace(substr({column},-6,1),char(8722),'-')||substr({column},-5) END)"
    );
    let time = format!("(CASE WHEN length({column})>19 THEN {normalized} END)");
    // Force SQLite to normalize calendar overflow, even on versions that otherwise echo it.
    let seconds =
        crate::readback::seconds(&time).replace("||'Z')=upper", "||'Z','+0 seconds')=upper");
    let nanos = crate::readback::nanos(&time).replace("||'Z')=upper", "||'Z','+0 seconds')=upper");
    let key = format!("printf('%012lld%010d', ({seconds})+{SEEK_BIAS}, ({nanos}))");
    // SQLite's text length and substring can hide everything after a NUL.
    let format_guard = if conversation {
        format!(" AND length({column})<=64 AND substr({column},-6)='+00:00'")
    } else {
        String::new()
    };
    format!("CASE WHEN instr({column},char(0))=0{format_guard} THEN {key} END")
}

fn time_bound(at: DateTime<Utc>) -> String {
    let seconds = at.timestamp() + SEEK_BIAS;
    let nanos = at.timestamp_subsec_nanos();
    format!("{seconds:012}{nanos:010}")
}

fn candidates(kind: &str, index: &str, time: &str) -> String {
    let take = ROW_LIMIT + 1;
    // Separate the equal-time tail from later timestamps so ties can seek by rowid.
    format!("WITH tied AS MATERIALIZED (
        SELECT rowid AS rid, ({time}) AS time_key FROM model_attempt INDEXED BY {index}
        WHERE kind='{kind}' AND ({time})=?1 AND ?1<?3 AND rowid>?2 AND rowid<=?4 ORDER BY rowid LIMIT {take}
    ), later AS MATERIALIZED (
        SELECT rowid AS rid, ({time}) AS time_key FROM model_attempt INDEXED BY {index}
        WHERE kind='{kind}' AND ({time})>?1 AND ({time})<?3 AND rowid<=?4
        ORDER BY ({time}), rowid LIMIT ({take} - (SELECT count(*) FROM tied))
    ), candidates AS (SELECT * FROM tied UNION ALL SELECT * FROM later)")
}

fn query() -> String {
    format!(
        "{} SELECT c.rid,a.id,a.turn_id,u.run_id,u.thread_id,t.deleted_at,
            a.state,a.started_at,a.ended_at,c.time_key,{},a.profile_id,a.model_id,
            CASE WHEN json_type(a.input_manifest_json,'$.rate_observation.status')='integer' AND typeof(json_extract(a.input_manifest_json,'$.rate_observation.status'))='integer' THEN json_extract(a.input_manifest_json,'$.rate_observation.status') END,
            CASE WHEN json_type(a.input_manifest_json,'$.rate_observation.applied_wait_ms')='integer' AND typeof(json_extract(a.input_manifest_json,'$.rate_observation.applied_wait_ms'))='integer' THEN json_extract(a.input_manifest_json,'$.rate_observation.applied_wait_ms') END
        FROM candidates c JOIN model_attempt a ON a.rowid=c.rid
        JOIN turn u ON u.id=a.turn_id JOIN thread t ON t.id=u.thread_id
        ORDER BY c.time_key,c.rid",
        candidates("conversation", "usage_attempt_time", &time_key("started_at", true)),
        usage::sql_projection("a.usage_json")
    )
}

fn key_time(key: &str) -> Option<DateTime<Utc>> {
    let (seconds, nanos) = key.split_at_checked(12)?;
    DateTime::from_timestamp(
        seconds.parse::<i64>().ok()?.checked_sub(SEEK_BIAS)?,
        nanos.parse().ok()?,
    )
}

struct Row {
    key: (String, i64),
    id: String,
    turn: String,
    run: String,
    thread: String,
    deleted: bool,
    state: String,
    started: Option<String>,
    ended: Option<String>,
    usage: usage::StandardUsage,
    profile: String,
    model: String,
    rate_status: Option<u64>,
    rate_wait: Option<u64>,
}
#[derive(Default, Serialize)]
struct Combined {
    model_attempt_records: u64,
    summary_requests: u64,
    input_tokens: Number,
    cached_tokens: Number,
    cache_creation_tokens: Number,
    output_tokens: Number,
    reasoning_tokens: Number,
    total_tokens: Number,
}
#[derive(Default)]
struct Group {
    attempts: BTreeMap<String, Attempts>,
    compaction: crate::compaction::SummaryUsage,
    compactions: u64,
    rates: BTreeMap<String, RateCounts>,
    combined: Combined,
    inputs: Vec<u64>,
    unknown_inputs: u64,
    max_input: Option<(u64, Value)>,
    paired: u64,
    unpaired: u64,
    paired_input: u128,
    paired_cache: u128,
}
impl Group {
    fn add(&mut self, row: Row) {
        self.rates
            .entry(row.profile.clone())
            .or_default()
            .add(row.rate_status, row.rate_wait);
        let terminal = matches!(row.state.as_str(), "completed" | "failed" | "incomplete");
        let group = self.attempts.entry(row.state.clone()).or_default();
        group.count += 1;
        let u = if terminal {
            row.usage
        } else {
            usage::StandardUsage::default()
        };
        let fields = [
            u.input_tokens,
            u.cached_tokens,
            u.output_tokens,
            u.reasoning_tokens,
            u.total_tokens,
            saved_ms(row.started.as_deref(), row.ended.as_deref())
                .and_then(|n| u64::try_from(n).ok()),
        ];
        self.combined.model_attempt_records = self.combined.model_attempt_records.saturating_add(1);
        for (number, value) in [
            &mut self.combined.input_tokens,
            &mut self.combined.cached_tokens,
            &mut self.combined.output_tokens,
            &mut self.combined.reasoning_tokens,
            &mut self.combined.total_tokens,
        ]
        .into_iter()
        .zip([
            u.input_tokens,
            u.cached_tokens,
            u.output_tokens,
            u.reasoning_tokens,
            u.total_tokens,
        ]) {
            number.add(value.map(u128::from), u64::from(value.is_none()));
        }
        // Grouped SQL intentionally leaves this existing saved counter unread.
        self.combined.cache_creation_tokens.add(None, 1);
        for (number, value) in group.fields().into_iter().zip(fields) {
            number.add(value.map(u128::from), u64::from(value.is_none()));
        }
        let start = start_key(row.started.as_deref());
        if let Some(key) = start {
            if group.first_start_key.as_ref().is_none_or(|v| v > &key) {
                group.first_start_key = Some(key.clone());
            }
            if group.last_start_key.as_ref().is_none_or(|v| v < &key) {
                group.last_start_key = Some(key);
            }
        } else {
            group.unknown_start_count += 1;
        }
        if !terminal {
            return;
        }
        if let Some(input) = u.input_tokens {
            self.inputs.push(input);
            let id = &row.id;
            let replace = self.max_input.as_ref().is_none_or(|(n, r)| {
                input > *n || (input == *n && id.as_str() < r["attempt_id"].as_str().unwrap_or(""))
            });
            if replace {
                self.max_input = Some((
                    input,
                    json!({"attempt_id":id,"turn_id":row.turn,"run_id":row.run,"thread_id":row.thread}),
                ));
            }
        } else {
            self.unknown_inputs += 1;
        }
        if let (Some(input), Some(cache)) = (u.input_tokens, u.cached_tokens) {
            self.paired += 1;
            self.paired_input += input as u128;
            self.paired_cache += cache as u128;
        } else {
            self.unpaired += 1;
        }
    }
    fn add_compaction(&mut self, usage: &crate::compaction::SummaryUsage) {
        self.compactions = self.compactions.saturating_add(1);
        self.compaction.merge(usage);
    }
    fn json(mut self, key: &str, include_compaction: bool) -> Value {
        self.inputs.sort_unstable();
        let n = self.inputs.len();
        let percentile = |p: usize| {
            n.checked_sub(1)
                .map(|_| self.inputs[(n * p).div_ceil(100) - 1])
        };
        let mean =
            (n > 0).then(|| self.inputs.iter().map(|n| *n as u128).sum::<u128>() as f64 / n as f64);
        if include_compaction {
            self.combined.summary_requests = self.compaction.requests;
        }
        for (combined, summary) in [
            (
                &mut self.combined.input_tokens,
                &self.compaction.input_tokens,
            ),
            (
                &mut self.combined.cached_tokens,
                &self.compaction.cached_tokens,
            ),
            (
                &mut self.combined.cache_creation_tokens,
                &self.compaction.cache_creation_tokens,
            ),
            (
                &mut self.combined.output_tokens,
                &self.compaction.output_tokens,
            ),
        ] {
            if include_compaction {
                combined.add(summary.known_sum.map(u128::from), summary.unknown_count);
                if summary.overflow {
                    combined.overflow = true;
                    combined.known_sum = None;
                }
            }
        }
        if include_compaction {
            self.combined
                .reasoning_tokens
                .add(None, self.compaction.requests);
            self.combined
                .total_tokens
                .add(None, self.compaction.requests);
        }
        let compaction = if include_compaction {
            let mut compaction = json!({"compactions":self.compactions});
            if let (Value::Object(target), Value::Object(fields)) =
                (&mut compaction, json!(self.compaction))
            {
                target.extend(fields);
            }
            compaction
        } else {
            json!({"compactions":null,"coverage":"summary usage is not attributed by model"})
        };
        let total = if include_compaction {
            json!(self.combined)
        } else {
            json!({"model_attempt_records":self.combined.model_attempt_records,
                "summary_requests":null,"input_tokens":self.combined.input_tokens,
                "cached_tokens":self.combined.cached_tokens,"cache_creation_tokens":null,
                "output_tokens":self.combined.output_tokens,"reasoning_tokens":self.combined.reasoning_tokens,
                "total_tokens":self.combined.total_tokens,"coverage":"summary usage is not attributed by model"})
        };
        json!({"key":key,"model_attempts":self.attempts,"compaction":compaction,
        "connection_rates":{"by_connection":self.rates,"coverage":"current candidate window; unknown facts excluded from counts"},
        "total":total,
        "input_per_request":{"states":["completed","failed","incomplete"],"known_count":n,"unknown_count":self.unknown_inputs,
        "mean":mean,"max":self.inputs.last(),"p50":percentile(50),"p95":percentile(95),
        "percentile_method":"nearest_rank","max_attempt":self.max_input.map(|(_, r)|r)},
        "cache":UsageBreakdownCache {
            ratio: (self.paired_input > 0).then(|| self.paired_cache as f64 / self.paired_input as f64),
            paired_count: self.paired,
            unknown_pair_count: self.unpaired,
            paired_input_tokens: self.paired_input.to_string(),
            paired_cached_tokens: self.paired_cache.to_string(),
        }})
    }
}
fn bucket_time(time: DateTime<Utc>, group: &str, zone: Option<FixedOffset>) -> String {
    let local = match zone {
        Some(offset) => time.with_timezone(&offset),
        None => time.with_timezone(&Local).fixed_offset(),
    };
    local
        .format(if group == "hour" {
            "%Y-%m-%dT%H:00:00%:z"
        } else {
            "%Y-%m-%d"
        })
        .to_string()
}
fn bucket(row: &Row, group: &str, zone: Option<FixedOffset>) -> Option<String> {
    if group == "thread" {
        return Some(row.thread.clone());
    }
    if group == "model" {
        return Some(row.model.clone());
    }
    let time = key_time(&row.key.0)?;
    Some(bucket_time(time, group, zone))
}
fn compaction_query() -> String {
    // Attribute only the group's first member. The member read shares the original watermark.
    format!(
        "{} SELECT c.rid,c.time_key,a.thread_id,{SUMMARY_ID},{SUMMARY_START},a.profile_id,a.turn_id,u.run_id,t.deleted_at
        FROM candidates c LEFT JOIN model_attempt a ON a.rowid=c.rid AND a.kind='summary' AND c.rid=(
            SELECT g.rowid FROM model_attempt g WHERE g.kind='summary' AND g.thread_id=a.thread_id
            AND json_extract(g.input_manifest_json,'$.summary.id')={SUMMARY_ID} ORDER BY g.rowid LIMIT 1)
        LEFT JOIN turn u ON u.id=a.turn_id LEFT JOIN thread t ON t.id=a.thread_id ORDER BY c.time_key,c.rid",
        candidates("summary", "usage_summary_time", &time_key(SUMMARY_STARTED_AT, false)),
    )
}

#[derive(Serialize, Deserialize)]
struct ShellScan {
    since: String,
    until: String,
    after: i64,
    group_offset: usize,
    continued: bool,
}
fn read_shell_exits(db: &Connection, a: &UsageGetArgs, instance: &str) -> Result<Value, ApiError> {
    let started = std::time::Instant::now();
    let mut filters = a.clone();
    filters.cursor = None;
    let filter = Sha256::digest(serde_json::to_vec(&(instance, &filters)).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let cursor = a
        .cursor
        .as_deref()
        .map(|v| PageCursor::decode(v, "usage.shell-exits.v1", &filter, 0, None))
        .transpose()?;
    let saved: Option<ShellScan> = cursor
        .as_ref()
        .map(|c| serde_json::from_str(&c.last_sort_key).map_err(|_| expired()))
        .transpose()?;
    let w = window(a, None)?;
    let mut scan = saved.unwrap_or_else(|| ShellScan {
        since: w.since.unwrap().to_rfc3339(),
        until: w.until.unwrap().to_rfc3339(),
        after: 0,
        group_offset: 0,
        continued: false,
    });
    if scan.group_offset > ROW_LIMIT {
        return Err(expired());
    }
    let watermark = match &cursor {
        Some(c) => i64::try_from(c.watermark).map_err(|_| expired())?,
        None => db
            .query_row(
                "SELECT COALESCE(max(rowid),0) FROM shell_execution",
                [],
                |r| r.get(0),
            )
            .map_err(error)?,
    };
    let w = crate::readback::Window::new(Some(&scan.since), Some(&scan.until))?;
    let scope_kind = if a.turn_id.is_some() {
        "turn"
    } else if a.run_id.is_some() {
        "run"
    } else if a.thread_id.is_some() {
        "thread"
    } else {
        "all"
    };
    let selected_threads = if scope_kind == "thread" {
        let id = a.thread_id.as_deref().unwrap();
        let sql = if a.include_children {
            "WITH RECURSIVE selected(id) AS (SELECT id FROM thread WHERE id=?1 AND deleted_at IS NULL UNION SELECT t.id FROM thread t JOIN selected s ON t.parent_thread_id=s.id WHERE t.deleted_at IS NULL LIMIT ?2) SELECT id FROM selected"
        } else {
            "SELECT id FROM thread WHERE id=?1 AND deleted_at IS NULL"
        };
        let mut st = db.prepare(sql).map_err(error)?;
        let values = if a.include_children {
            st.query_map(params![id, crate::protocol::MAX_LIST_LIMIT + 1], |r| {
                r.get::<_, String>(0)
            })
            .map_err(error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(error)?
        } else {
            st.query_map([id], |r| r.get::<_, String>(0))
                .map_err(error)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(error)?
        };
        if values.is_empty() {
            return Err(ApiError::new(
                ErrorCode::TargetUnavailable,
                "Usage scope is unavailable",
            ));
        }
        if values.len() > crate::protocol::MAX_LIST_LIMIT as usize {
            return Err(invalid("shell exit thread scope exceeds bounded selection"));
        }
        values
    } else {
        Vec::new()
    };
    if scope_kind == "run"
        && !db.query_row("SELECT EXISTS(SELECT 1 FROM run r JOIN thread t ON t.id=r.thread_id WHERE r.id=?1 AND t.deleted_at IS NULL)", [a.run_id.as_deref().unwrap()], |r| r.get::<_, bool>(0)).map_err(error)?
    {
        return Err(ApiError::new(ErrorCode::TargetUnavailable, "Usage scope is unavailable"));
    }
    if scope_kind == "turn"
        && !db.query_row("SELECT EXISTS(SELECT 1 FROM turn u JOIN thread t ON t.id=u.thread_id WHERE u.id=?1 AND t.deleted_at IS NULL)", [a.turn_id.as_deref().unwrap()], |r| r.get::<_, bool>(0)).map_err(error)?
    {
        return Err(ApiError::new(ErrorCode::TargetUnavailable, "Usage scope is unavailable"));
    }
    let scan_cap = ROW_LIMIT.min(crate::protocol::MAX_LIST_LIMIT as usize);
    let sql = format!(
        "WITH candidates AS MATERIALIZED (SELECT rowid rid,id FROM shell_execution WHERE rowid>?1 AND rowid<=?2 ORDER BY rowid LIMIT {scan_cap}+1) SELECT c.rid,s.owner_run_id,r.thread_id,t.deleted_at,s.turn_id,s.state,s.exit_code,s.started_at FROM candidates c LEFT JOIN shell_execution s ON s.id=c.id LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN thread t ON t.id=r.thread_id ORDER BY c.rid"
    );
    let mut st = db.prepare(&sql).map_err(error)?;
    let mut rows = st.query(params![scan.after, watermark]).map_err(error)?;
    let mut groups: BTreeMap<(String, String), u64> = BTreeMap::new();
    let (mut last, mut scanned, mut matched, mut excluded, mut outside) =
        (scan.after, 0u64, 0u64, 0u64, 0u64);
    while let Some(row) = rows.next().map_err(error)? {
        let rid: i64 = row.get(0).map_err(error)?;
        if scanned as usize == scan_cap {
            break;
        }
        scanned += 1;
        last = rid;
        let Some(thread) = row.get::<_, Option<String>>(2).map_err(error)? else {
            continue;
        };
        let deleted: Option<String> = row.get(3).map_err(error)?;
        if deleted.is_some() {
            continue;
        }
        let turn: Option<String> = row.get(4).map_err(error)?;
        let state: Option<String> = row.get(5).map_err(error)?;
        if !matches!(state.as_deref(), Some("exited" | "failed" | "stopped")) {
            continue;
        }
        let scope_matches = match scope_kind {
            "thread" => selected_threads.iter().any(|id| id == &thread),
            "run" => {
                row.get::<_, Option<String>>(1).map_err(error)?.as_deref() == a.run_id.as_deref()
            }
            "turn" => turn.as_deref() == a.turn_id.as_deref(),
            _ => true,
        };
        if !scope_matches {
            continue;
        }
        let code: Option<i64> = row.get(6).map_err(error)?;
        let raw: Option<String> = row.get(7).map_err(error)?;
        let Some(raw) = raw else {
            excluded += 1;
            continue;
        };
        if raw.len() > 64 {
            excluded += 1;
            continue;
        }
        let Some(at) = DateTime::parse_from_rfc3339(&raw).ok() else {
            excluded += 1;
            continue;
        };
        if at.with_timezone(&Utc) < *w.since.as_ref().unwrap()
            || at.with_timezone(&Utc) >= *w.until.as_ref().unwrap()
        {
            outside += 1;
            continue;
        }
        matched += 1;
        let key = code
            .map(|v| v.to_string())
            .unwrap_or_else(|| "unknown".into());
        *groups.entry((thread, key)).or_default() += 1;
    }
    let row_more = (scanned as usize) == scan_cap && rows.next().map_err(error)?.is_some();
    let size = a.limit.unwrap_or(GROUP_LIMIT) as usize;
    let more_groups = groups.len() > scan.group_offset + size;
    let items=groups.into_iter().skip(scan.group_offset).take(size).map(|((thread,code),count)|json!({"thread_id":thread,"exit_code":if code=="unknown" {Value::Null}else{json!(code.parse::<i64>().unwrap())},"count":count})).collect::<Vec<_>>();
    let more = more_groups || row_more;
    let continued = scan.continued;
    let next = if more {
        if more_groups {
            scan.group_offset += items.len()
        } else {
            scan.after = last;
            scan.group_offset = 0;
            scan.continued = true;
        }
        Some(
            PageCursor {
                version: 1,
                scope: "usage.shell-exits.v1".into(),
                filter,
                last_sort_key: serde_json::to_string(&scan).unwrap(),
                watermark: watermark as u64,
                revision: 0,
                encoding: None,
            }
            .encode()?,
        )
    } else {
        None
    };
    Ok(
        json!({"group_by":"shell-exit","requested_period":w.json(),"items":items,"more":more,"next_cursor":next,"scanned_candidates":scanned,"matched_shell_executions":matched,"excluded_time_count":excluded,"outside_period_count":outside,"row_limit":ROW_LIMIT,"group_limit":size,"scan_truncated":row_more||continued,"statistics_scope":"current_candidate_window","coverage":{"exit_code_null":"unknown, not zero","shell_states":"terminal only"},"elapsed_ms":started.elapsed().as_secs_f64()*1000.0}),
    )
}

pub(crate) fn read(
    db: &Connection,
    a: &UsageGetArgs,
    instance: &str,
    operation_id: &str,
) -> Result<Value, ApiError> {
    validate(a)?;
    if a.group_by.as_deref() == Some("shell-exit") {
        return read_shell_exits(db, a, instance);
    }
    let started = std::time::Instant::now();
    let mut filter_args = a.clone();
    filter_args.cursor = None;
    let filter = Sha256::digest(serde_json::to_vec(&(instance, &filter_args)).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let cursor = a
        .cursor
        .as_deref()
        .map(|s| {
            PageCursor::decode(s, "usage.groups.v3", &filter, 0, None)
                .map_err(|err| err.hint("restart grouped usage without the previous cursor"))
        })
        .transpose()?;
    let saved: Option<Scan> = cursor
        .as_ref()
        .map(|c| serde_json::from_str(&c.last_sort_key).map_err(|_| expired()))
        .transpose()?;
    let w = window(a, saved.as_ref())?;
    let group_by = a
        .group_by
        .as_deref()
        .ok_or_else(|| invalid("group_by required"))?;
    let include_compaction = group_by != "model";
    let scan = saved.unwrap_or_else(|| Scan {
        since: w.since.unwrap().to_rfc3339(),
        until: w.until.unwrap().to_rfc3339(),
        after: None,
        compaction_after: None,
        group_offset: 0,
        continued: false,
    });
    if scan.group_offset > 2 * ROW_LIMIT {
        return Err(expired());
    }
    let watermark = match &cursor {
        Some(c) => i64::try_from(c.watermark).map_err(|_| expired())?,
        None => db
            .query_row(
                "SELECT COALESCE(max(rowid),0) FROM model_attempt",
                [],
                |r| r.get(0),
            )
            .map_err(error)?,
    };
    let scope = if let Some(id) = &a.turn_id {
        Some(Scope::Turn(id.clone()))
    } else if let Some(id) = &a.run_id {
        Some(Scope::Run(id.clone()))
    } else {
        a.thread_id.as_ref().map(|id| Scope::Thread {
            id: id.to_string(),
            children: a.include_children,
        })
    };
    let selection = scope
        .as_ref()
        .map(|s| selection(db, s, &mut Trace::default()))
        .transpose()?;
    let since = w.since.unwrap();
    let until = w.until.unwrap();
    let upper = time_bound(until);
    let initial = (time_bound(since), i64::MIN);
    let (key, rowid) = scan.after.as_ref().unwrap_or(&initial);
    let mut statement = db.prepare(&query()).map_err(error)?;
    let mut rows = statement
        .query_map(params![key, rowid, upper, watermark], |r| {
            Ok(Row {
                key: (r.get(9)?, r.get(0)?),
                id: r.get(1)?,
                turn: r.get(2)?,
                run: r.get(3)?,
                thread: r.get(4)?,
                deleted: r.get::<_, Option<String>>(5)?.is_some(),
                state: r.get(6)?,
                started: r.get(7)?,
                ended: r.get(8)?,
                usage: usage::StandardUsage::read(r, 10)?,
                profile: r.get(15)?,
                model: r.get(16)?,
                rate_status: r
                    .get::<_, Option<i64>>(17)?
                    .and_then(|v| u64::try_from(v).ok()),
                rate_wait: r
                    .get::<_, Option<i64>>(18)?
                    .and_then(|v| u64::try_from(v).ok()),
            })
        })
        .map_err(error)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(error)?;
    let row_more = rows.len() > ROW_LIMIT;
    rows.truncate(ROW_LIMIT);
    let scanned = rows.len();
    let tail = rows.last().map(|r| r.key.clone());
    let mut compaction_rows = Vec::new();
    let mut compaction_bytes = 0;
    let mut compaction_row_more = false;
    if include_compaction {
        let mut query = db.prepare(&compaction_query()).map_err(error)?;
        let (key, rowid) = scan.compaction_after.as_ref().unwrap_or(&initial);
        let mut candidates = query
            .query(params![key, rowid, upper, watermark])
            .map_err(error)?;
        while let Some(row) = candidates.next().map_err(error)? {
            let mut bytes = 0;
            for col in 2..9 {
                if let rusqlite::types::ValueRef::Text(value) = row.get_ref(col).map_err(error)? {
                    bytes += value.len();
                }
            }
            if compaction_rows.len() == ROW_LIMIT
                || (!compaction_rows.is_empty() && compaction_bytes + bytes > COMPACTION_PAGE_BYTES)
            {
                compaction_row_more = true;
                break;
            }
            compaction_bytes += bytes;
            compaction_rows.push((
                (
                    row.get::<_, String>(1).map_err(error)?,
                    row.get::<_, i64>(0).map_err(error)?,
                ),
                row.get::<_, Option<String>>(2).map_err(error)?,
                row.get::<_, Option<String>>(3).map_err(error)?,
                row.get::<_, Option<String>>(4).map_err(error)?,
                row.get::<_, Option<String>>(5).map_err(error)?,
                row.get::<_, Option<String>>(6).map_err(error)?,
                row.get::<_, Option<String>>(7).map_err(error)?,
                row.get::<_, Option<String>>(8).map_err(error)?.is_some(),
            ));
        }
    }
    let compaction_scanned = compaction_rows.len();
    let compaction_tail = compaction_rows.last().map(|row| row.0.clone());
    let zone = offset(a.timezone.as_deref().unwrap_or("local"))?;
    let group_by = a
        .group_by
        .as_deref()
        .ok_or_else(|| invalid("group_by required"))?;
    let mut groups = BTreeMap::<String, Group>::new();
    let mut matched = 0;
    let mut matched_compactions = 0u64;
    let mut malformed_compactions = 0u64;
    for row in rows {
        if row.deleted {
            continue;
        }
        if let Some(s) = &selection {
            let matches = match s.kind {
                "turn" => a.turn_id.as_ref() == Some(&row.turn),
                "run" => a.run_id.as_ref() == Some(&row.run),
                _ => s.threads.contains(&row.thread),
            };
            if !matches {
                continue;
            }
        }
        if let Some(key) = bucket(&row, group_by, zone) {
            matched += 1;
            groups.entry(key).or_default().add(row);
        }
    }
    let member_sql = format!(
        "SELECT {},CASE WHEN json_valid(a.usage_json) THEN {} END,{},{} FROM model_attempt a
        WHERE a.kind='summary' AND a.thread_id=?1 AND {SUMMARY_ID}=?2 AND a.rowid<=?3",
        usage::sql_projection("a.usage_json"),
        usage::sql_valid_integer(
            "a.usage_json",
            "$.input_tokens_details.cache_creation_tokens"
        ),
        usage::sql_valid_integer("a.input_manifest_json", "$.rate_observation.status"),
        usage::sql_valid_integer(
            "a.input_manifest_json",
            "$.rate_observation.applied_wait_ms"
        )
    );
    let mut members = db.prepare(&member_sql).map_err(error)?;
    for ((key, _), thread, id, _, profile, turn, run, deleted) in compaction_rows {
        let Some(thread) = thread else { continue };
        let (Some(id), Some(profile)) = (id, profile) else {
            malformed_compactions += 1;
            continue;
        };
        if deleted
            || selection.as_ref().is_some_and(|s| match s.kind {
                "turn" => turn.as_deref() != a.turn_id.as_deref(),
                "run" => run.as_deref() != a.run_id.as_deref(),
                _ => !s.threads.contains(&thread),
            })
        {
            continue;
        }
        let group_key = if group_by == "thread" {
            thread.clone()
        } else {
            let at = key_time(&key).ok_or_else(|| invalid("invalid saved usage seek key"))?;
            bucket_time(at, group_by, zone)
        };
        let group = groups.entry(group_key).or_default();
        let mut aggregate = crate::compaction::SummaryUsage::default();
        let mut rows = members
            .query(params![thread, id, watermark])
            .map_err(error)?;
        let rates = group.rates.entry(profile).or_default();
        while let Some(row) = rows.next().map_err(error)? {
            let mut usage = usage::StandardUsage::read(row, 0).map_err(error)?;
            usage.cache_creation_tokens = row
                .get::<_, Option<i64>>(5)
                .map_err(error)?
                .map(|v| v as u64);
            aggregate.add_attempt(usage);
            rates.add(
                row.get::<_, Option<i64>>(6)
                    .map_err(error)?
                    .map(|v| v as u64),
                row.get::<_, Option<i64>>(7)
                    .map_err(error)?
                    .map(|v| v as u64),
            );
        }
        matched_compactions += 1;
        group.add_compaction(&aggregate);
    }
    let remaining = groups.len().saturating_sub(scan.group_offset);
    let mut items = Vec::new();
    let mut items_bytes = 0;
    for (key, group) in groups
        .into_iter()
        .skip(scan.group_offset)
        .take(a.limit.map_or(remaining, |limit| limit as usize))
    {
        let item = group.json(&key, include_compaction);
        let bytes = serde_json::to_vec(&item)
            .expect("JSON value serializes")
            .len()
            + usize::from(!items.is_empty());
        if items_bytes + bytes > MAX_FRAME_BYTES {
            break;
        }
        items_bytes += bytes;
        items.push((item, bytes));
    }
    let mut result = json!({"thread_id":selection.as_ref().and_then(|s|s.threads.first()).filter(|id|id.len()<=512),"group_by":group_by,"timezone":a.timezone.as_deref().unwrap_or("local"),"requested_period":w.json(),
        "items":[],"more":false,"next_cursor":null,"scanned_candidates":scanned,"matched_attempts":matched,
        "scanned_compaction_candidates":if include_compaction {json!(compaction_scanned)} else {Value::Null},"scanned_compaction_bytes":if include_compaction {json!(compaction_bytes)} else {Value::Null},"compaction_byte_limit":COMPACTION_PAGE_BYTES,"matched_compactions":if include_compaction {json!(matched_compactions)} else {Value::Null},
        "malformed_compaction_records":if include_compaction {json!(malformed_compactions)} else {Value::Null},
        "row_limit":ROW_LIMIT,"group_limit":0,"scan_truncated":row_more || compaction_row_more || scan.continued,
        "scope_complete":selection.as_ref().is_none_or(|s|s.complete),"statistics_scope":"current_candidate_window",
        "coverage":{"unknown_starts":"missing or malformed starts cannot be assigned to a period","summary":if include_compaction {"recorded_first_request_at"} else {"not_attributed_by_model"},"summary_unknown_time":if include_compaction {"missing or malformed summary starts cannot be assigned to a period"} else {"not_scanned_for_model_group"},"summary_malformed":if include_compaction {"malformed_compaction_records are excluded, never treated as zero"} else {"not_scanned_for_model_group"},"embeddings":"not_recorded"},"elapsed_ms":started.elapsed().as_secs_f64()*1000.0});
    // Size the actual success envelope, including the request ID and whichever
    // cursor this prefix needs. Item bytes are counted once, without re-encoding
    // the assembled page for each candidate group.
    loop {
        let count = items.len();
        let group_more = count < remaining;
        let more = group_more || row_more || compaction_row_more;
        if count == 0 && group_more {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "usage group exceeds the frame byte limit",
            ));
        }
        let next_cursor = if more {
            let mut next = scan.clone();
            if group_more {
                next.group_offset += count;
            } else {
                next.after = tail.clone().or(next.after);
                next.compaction_after = compaction_tail.clone().or(next.compaction_after);
                next.group_offset = 0;
                next.continued = true;
            }
            Some(
                PageCursor {
                    version: 1,
                    scope: "usage.groups.v3".into(),
                    filter: filter.clone(),
                    last_sort_key: serde_json::to_string(&next).unwrap(),
                    watermark: watermark as u64,
                    revision: 0,
                    encoding: None,
                }
                .encode()?,
            )
        } else {
            None
        };
        result["more"] = json!(more);
        result["next_cursor"] = json!(next_cursor);
        result["group_limit"] = json!(a.limit.unwrap_or(count as u32));
        let overhead = serde_json::to_vec(&Response::success(operation_id, &result))
            .expect("JSON response serializes")
            .len();
        if overhead + items_bytes <= MAX_FRAME_BYTES {
            result["items"] = Value::Array(items.into_iter().map(|(item, _)| item).collect());
            return Ok(result);
        }
        let Some((_, bytes)) = items.pop() else {
            return Err(ApiError::new(
                ErrorCode::InputLimit,
                "frame exceeds the byte limit",
            ));
        };
        items_bytes -= bytes;
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests;
