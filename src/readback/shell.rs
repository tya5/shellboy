use super::*;
use crate::protocol::ValidateArgument;
use crate::protocol::{PageCursor, RecordPage, ShellListFilters};
use sha2::{Digest, Sha256};
pub(super) const SCAN_LIMIT: usize = 2000;
fn command_sql() -> &'static str {
    "COALESCE(json_extract(s.shell_json,'$.command'),json_extract(s.shell_json,'$.request.command'))"
}
pub(crate) const SHELL_DESCRIPTION_SQL: &str = "substr(COALESCE(json_extract(s.shell_json,'$.description'),json_extract(s.shell_json,'$.request.description')),1,80)";

pub(crate) fn shell_command_prefix_sql() -> String {
    format!("readback_prefix({})", command_sql())
}

pub(crate) fn shell_display_description(raw: Option<&str>) -> Option<String> {
    crate::tool_description::label(raw).map(|description| snippet(&description).0)
}

pub(crate) fn shell_display_command(raw: Option<&str>) -> (Option<String>, bool) {
    raw.map(snippet)
        .map(|(text, redacted)| (Some(text), redacted))
        .unwrap_or_default()
}

fn projection(sec: &str, nano: &str) -> String {
    let command = command_sql();
    let prefix = shell_command_prefix_sql();
    format!(
        "json_object('execution_id',s.id,'run_id',s.owner_run_id,'thread_id',COALESCE(r.thread_id,q.thread_id,s.detached_thread_id),'schedule_id',s.schedule_id,'turn_id',s.turn_id,'started_at',s.started_at,'ended_at',s.ended_at,'state',s.state,'foreground',json(CASE WHEN EXISTS(SELECT 1 FROM turn_foreground_hold WHERE execution_id=s.id) THEN 'true' ELSE 'false' END),'exit_code',s.exit_code,'sec',{sec},'nano',{nano},'description',{SHELL_DESCRIPTION_SQL},'raw_command',{prefix},'command_characters',readback_chars({command}))"
    )
}

pub(super) fn query(thread: bool, active: bool) -> String {
    let sec = time::seconds("s.started_at");
    let nano = time::nanos("s.started_at");
    let command = command_sql();
    let index = if active {
        "shell_active_owner"
    } else if thread {
        "shell_owner_started_readback"
    } else {
        "shell_started_readback"
    };
    // State must qualify candidates before the history window: terminal rows
    // cannot exhaust an active listing. The literal predicate proves the
    // existing partial-index membership to SQLite; ?10 selects the native state.
    let state = if active {
        "s.state IN ('starting','running','stopping') AND s.state=?10 AND "
    } else {
        ""
    };
    let candidate = |index: &str, scope: &str| {
        format!(
            "SELECT s.id,{sec} sec,{nano} nano FROM shell_execution s INDEXED BY {index} WHERE {scope} AND {state}({sec})>=?2 AND ({sec})<=min(?4,?6) AND ({sec},{nano})>=(?2,?3) AND ({sec},{nano})<(?4,?5) AND ({sec},{nano},s.id)<(?6,?7,?8) AND s.rowid<=?9 AND (?14=0 OR ({sec})>-9223372036854775808) ORDER BY {sec} DESC,{nano} DESC,s.id DESC LIMIT {}",
            SCAN_LIMIT + 1
        )
    };
    let run = candidate(
        index,
        if thread {
            "s.owner_run_id IN (SELECT id FROM run INDEXED BY run_thread_created WHERE thread_id=?1)"
        } else {
            "?1 IS NULL"
        },
    );
    let candidates = if thread {
        let scheduled = candidate(
            if active {
                "shell_active_schedule"
            } else {
                "shell_schedule_started_readback"
            },
            "s.schedule_id IN (SELECT id FROM schedule WHERE thread_id=?1)",
        );
        if active {
            format!("SELECT * FROM ({run}) UNION ALL SELECT * FROM ({scheduled})")
        } else {
            let detached = candidate("shell_detached_started_readback", "s.detached_thread_id=?1");
            format!(
                "SELECT * FROM ({run}) UNION ALL SELECT * FROM ({scheduled}) UNION ALL SELECT * FROM ({detached})"
            )
        }
    } else {
        run
    };
    let projection = projection("m.sec", "m.nano");
    format!(
        "WITH candidates AS MATERIALIZED ({candidates}), window AS MATERIALIZED (SELECT * FROM candidates ORDER BY sec DESC,nano DESC,id DESC LIMIT {SCAN_LIMIT}), matched AS MATERIALIZED (SELECT w.* FROM window w JOIN shell_execution s ON s.id=w.id WHERE (?10 IS NULL OR s.state=?10) AND (?11 IS NULL OR s.exit_code=?11) AND (?12 IS NULL OR instr({command},?12)>0) ORDER BY w.sec DESC,w.nano DESC,w.id DESC LIMIT ?13+1) SELECT json_object('scanned',(SELECT count(*) FROM window),'candidate_more',(SELECT count(*) FROM candidates)>{SCAN_LIMIT},'tail',(SELECT json_array(sec,nano,id) FROM window ORDER BY sec,nano,id LIMIT 1),'items',json((SELECT json_group_array({projection} ORDER BY m.sec DESC,m.nano DESC,m.id DESC) FROM matched m JOIN shell_execution s ON s.id=m.id LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN schedule q ON q.id=s.schedule_id)))"
    )
}
pub(crate) fn list(db: &Connection, a: &ShellListArgs, instance: &str) -> Result<Value, ApiError> {
    a.validate()?;
    super::register(db)?;
    let window = Window::new(a.since.as_deref(), a.until.as_deref())?;
    #[cfg(test)]
    crate::storage::INSPECTION_SNAPSHOT_STARTED.set(true);
    if let Some(ids) = &a.execution_ids {
        const EXACT_ROWS: &str = "FROM json_each(?1) requested CROSS JOIN shell_execution s ON s.id=requested.value LEFT JOIN run r ON r.id=s.owner_run_id LEFT JOIN schedule q ON q.id=s.schedule_id";
        let projection = projection(&time::seconds("s.started_at"), "0");
        let raw: String = db
            .query_row(
                &format!(
                    "SELECT json_group_array(json_set({projection},'$.last_output_at',(SELECT received_at FROM output_chunk WHERE execution_id=s.id ORDER BY sequence DESC LIMIT 1)) ORDER BY requested.key) {EXACT_ROWS}"
                ),
                [json!(ids).to_string()],
                |row| row.get(0),
            )
            .map_err(error)?;
        let rows: Vec<Value> =
            serde_json::from_str(&raw).map_err(|_| invalid("invalid saved shell rows"))?;
        let scanned = rows.len();
        let items = project_rows(db, rows)?;
        let filters = ShellListFilters {
            execution_ids: Some(ids.clone()),
            active_run_ids: None,
            thread_id: None,
            since: None,
            until: None,
            state: None,
            exit_code: None,
            command_contains_omitted: false,
        };
        return Ok(result_page(
            RecordPage::new(ids.len() as u32, filters, items, None),
            json!(scanned),
            crate::protocol::MAX_LIST_LIMIT as usize,
            false,
            &window,
            "request order",
        ));
    }
    if let Some(ids) = &a.active_run_ids {
        return active_by_run(db, ids, &window);
    }
    let digest = Sha256::digest(
        serde_json::to_vec(&(
            instance,
            a.thread_id.as_deref(),
            window.json(),
            a.command_contains.as_deref(),
            a.state.as_deref(),
            a.exit_code,
        ))
        .unwrap(),
    );
    let filter = digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let cursor = a
        .cursor
        .as_ref()
        .map(|c| PageCursor::decode(c, "shell.list", &filter, 0, None))
        .transpose()?;
    let watermark = match &cursor {
        Some(c) => i64::try_from(c.watermark)
            .map_err(|_| ApiError::new(ErrorCode::CursorExpired, "invalid cursor watermark"))?,
        None => db
            .query_row(
                "SELECT COALESCE(max(rowid),0) FROM shell_execution",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(error)?,
    };
    let (cs, cn, ci): (i64, u32, String) = cursor
        .as_ref()
        .map(|c| {
            serde_json::from_str(&c.last_sort_key)
                .map_err(|_| ApiError::new(ErrorCode::CursorExpired, "malformed shell cursor"))
        })
        .transpose()?
        .unwrap_or((i64::MAX, u32::MAX, String::new()));
    let (ls, ln) = window.lower();
    let (us, un) = window.upper();
    let raw: String = db
        .query_row(
            &query(
                a.thread_id.is_some(),
                matches!(
                    a.state.as_deref(),
                    Some("starting" | "running" | "stopping")
                ),
            ),
            params![
                a.thread_id,
                ls,
                ln,
                us,
                un,
                cs,
                cn,
                ci,
                watermark,
                a.state,
                a.exit_code,
                a.command_contains,
                a.limit,
                window.active()
            ],
            |r| r.get(0),
        )
        .map_err(error)?;
    let mut page: Value =
        serde_json::from_str(&raw).map_err(|_| invalid("invalid saved shell page"))?;
    let all = page["items"]
        .as_array_mut()
        .ok_or_else(|| invalid("invalid saved shell rows"))?;
    let more_matches = all.len() > a.limit as usize;
    all.truncate(a.limit as usize);
    let last = all
        .last()
        .map(|v| json!([v["sec"], v["nano"], v["execution_id"]]));
    let items = project_rows(db, std::mem::take(all))?;
    let candidate_more = page["candidate_more"].as_i64() == Some(1);
    let next = if more_matches {
        last
    } else if candidate_more {
        Some(page["tail"].clone())
    } else {
        None
    };
    let next_cursor = next
        .map(|k| {
            PageCursor {
                version: 1,
                scope: "shell.list".into(),
                filter,
                last_sort_key: k.to_string(),
                watermark: watermark.max(0) as u64,
                revision: 0,
                encoding: None,
            }
            .encode()
        })
        .transpose()?;
    let filters = ShellListFilters {
        execution_ids: None,
        active_run_ids: None,
        thread_id: a.thread_id.clone(),
        since: window.since.map(|t| t.to_rfc3339()),
        until: window.until.map(|t| t.to_rfc3339()),
        state: a.state.clone(),
        exit_code: a.exit_code,
        command_contains_omitted: a.command_contains.is_some(),
    };
    Ok(result_page(
        RecordPage::new(a.limit, filters, items, next_cursor),
        page["scanned"].clone(),
        SCAN_LIMIT,
        candidate_more && !more_matches,
        &window,
        "saved start instant descending, then execution ID; unknown starts last",
    ))
}

fn result_page(
    page: RecordPage<Value, ShellListFilters>,
    scanned: Value,
    scan_limit: usize,
    scan_budget_reached: bool,
    window: &Window,
    ordering: &str,
) -> Value {
    let mut result = json!(page);
    result["scanned"] = scanned;
    result["scan_limit"] = json!(scan_limit);
    result["scan_budget_reached"] = json!(scan_budget_reached);
    result["period"] = window.json();
    result["ordering"] = json!(ordering);
    result["redaction"] =
        json!("conservative obvious credential shapes only; not a security boundary");
    result
}

const ACTIVE_LIMIT: usize = 128;
// The partial index excludes terminal history before taking the raw prefix.
// Only sort a complete prefix, using the existing first-shell order.
const ACTIVE_FIRST: &str = "WITH candidates AS MATERIALIZED (
    SELECT id, started_at FROM shell_execution INDEXED BY shell_active_owner
    WHERE owner_run_id=?1 AND state IN ('starting','running','stopping') LIMIT ?2
), size AS (SELECT count(*) AS n FROM candidates)
SELECT n, CASE WHEN n<?2 THEN (
    SELECT id FROM candidates ORDER BY julianday(started_at) IS NULL,julianday(started_at),id LIMIT 1
) END FROM size";

fn active_by_run(db: &Connection, ids: &[String], window: &Window) -> Result<Value, ApiError> {
    let mut first = db.prepare_cached(ACTIVE_FIRST).map_err(error)?;
    let projection = projection(&time::seconds("s.started_at"), "0");
    let mut read = db.prepare_cached(&format!(
        "SELECT json_set({projection},'$.last_output_at', (SELECT received_at FROM output_chunk WHERE execution_id=s.id ORDER BY sequence DESC LIMIT 1))
         FROM shell_execution s JOIN run r ON r.id=s.owner_run_id LEFT JOIN schedule q ON q.id=s.schedule_id WHERE s.id=?1"
    )).map_err(error)?;
    let mut rows = Vec::with_capacity(ids.len());
    let mut limited = Vec::new();
    let mut scanned = 0;
    for id in ids {
        let (count, execution): (u32, Option<String>) = first
            .query_row(params![id, (ACTIVE_LIMIT + 1) as u32], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(error)?;
        scanned += count;
        if count > ACTIVE_LIMIT as u32 {
            limited.push(id);
        } else if let Some(execution) = execution {
            let raw: String = read.query_row([execution], |r| r.get(0)).map_err(error)?;
            rows.push(serde_json::from_str(&raw).map_err(|_| invalid("invalid saved shell rows"))?);
        }
    }
    let items = project_rows(db, rows)?;
    let filters = ShellListFilters {
        execution_ids: None,
        active_run_ids: Some(ids.to_vec()),
        thread_id: None,
        since: None,
        until: None,
        state: None,
        exit_code: None,
        command_contains_omitted: false,
    };
    let mut result = json!(RecordPage::new(ids.len() as u32, filters, items, None));
    result["scanned"] = json!(scanned);
    result["scan_limit"] = json!(ids.len() * (ACTIVE_LIMIT + 1));
    result["scan_budget_reached"] = json!(!limited.is_empty());
    result["limited_run_ids"] = json!(limited);
    result["period"] = window.json();
    result["ordering"] = json!(
        "Run request order; first active Shell by saved start, unknown starts last, then execution ID"
    );
    result["redaction"] =
        json!("conservative obvious credential shapes only; not a security boundary");
    Ok(result)
}

fn project_rows(db: &Connection, rows: Vec<Value>) -> Result<Vec<Value>, ApiError> {
    let mut items = Vec::with_capacity(rows.len());
    for mut value in rows {
        let (excerpt, redacted) = shell_display_command(value["raw_command"].as_str());
        let truncated = value["command_characters"]
            .as_u64()
            .is_some_and(|n| n > 512);
        let valid = value["sec"].as_i64().is_some_and(|s| s != i64::MIN);
        let description = shell_display_description(value["description"].as_str());
        let execution = value["execution_id"]
            .as_str()
            .ok_or_else(|| invalid("missing shell execution id"))?
            .to_owned();
        let obj = value.as_object_mut().unwrap();
        if let Some(description) = description {
            obj.insert("description".into(), json!(description));
        } else {
            obj.remove("description");
        }
        if obj["command_characters"].is_null() {
            // No saved command text: there is no count to report (#452).
            obj.remove("command_characters");
        }
        obj.remove("raw_command");
        obj.remove("sec");
        obj.remove("nano");
        let (stdin_open, stdin_last_write_at) =
            crate::stdin_facts::read(db, &execution).map_err(error)?;
        obj.insert("stdin_open".into(), json!(stdin_open));
        obj.insert("stdin_last_write_at".into(), json!(stdin_last_write_at));
        obj.insert("command_excerpt".into(), json!(excerpt));
        obj.insert("command_excerpt_redacted".into(), json!(redacted));
        obj.insert("command_excerpt_truncated".into(), json!(truncated));
        obj.insert("started_at_known".into(), json!(valid));
        items.push(value);
    }
    Ok(items)
}

pub(super) fn snippet(raw: &str) -> (String, bool) {
    let cleaned:String=raw.chars().filter(|c|!c.is_control() && !matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')).collect();
    let lower = cleaned.to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\'' | '"' | '\\'))
        .collect();
    let obvious = [
        "authorization:",
        "authorization=",
        "bearer ",
        "password=",
        "password:",
        "passwd=",
        "api_key=",
        "api_key:",
        "apikey=",
        "api-key=",
        "api-key:",
        "token=",
        "token:",
        "secret=",
        "secret:",
        "secret_access_key=",
        "access_key_id=",
        "private_key:",
        "convertto-securestring",
        "--password",
        "--secret-access-key",
        "_key=",
        "_token=",
        "_secret=",
        "--api-key",
    ]
    .iter()
    .any(|p| lower.contains(p) || compact.contains(p));
    let tokens = lower
        .split_whitespace()
        .map(|t| t.trim_matches(['\'', '"', '(', ')', ',', ';']));
    let sshpass_password = tokens
        .clone()
        .any(|t| t.rsplit('/').next() == Some("sshpass"))
        && tokens.clone().any(|t| t == "-p");
    let shaped = tokens.clone().any(|t| {
        [
            "--token",
            "--access-token",
            "--auth-token",
            "--client-secret",
            "--api_key",
            "--passwd",
        ]
        .contains(&t)
            || (t.starts_with("-p") && t.len() > 2)
            || t == "-u"
            || t == "--user"
            || t.starts_with("--user=")
            || (t.starts_with("-u") && t.contains(':'))
            || ["sk-", "ghp_", "github_pat_", "akia", "aiza"]
                .iter()
                .any(|p| t.starts_with(p) && t.len() >= 12)
            || (t.starts_with("eyj") && t.matches('.').count() >= 2 && t.len() > 24)
            || (t.contains("://")
                && t.split("://")
                    .nth(1)
                    .is_some_and(|s| s.split('/').next().is_some_and(|s| s.contains('@'))))
    });
    if obvious || shaped || sshpass_password {
        ("[redacted: credential-like command]".into(), true)
    } else {
        (cleaned.chars().take(512).collect(), false)
    }
}
