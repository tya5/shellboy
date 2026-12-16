//! Thread artifact metadata and version history.
use crate::protocol::{
    ApiError, ArtifactAddArgs, ArtifactGetArgs, ArtifactGetResult, ArtifactHistory,
    ArtifactListArgs, ArtifactListFilter, ArtifactScopeFilter, ArtifactSelected, ArtifactSummary,
    ArtifactUpdateArgs, ArtifactVersion, ArtifactVersionStamp, ErrorCode, PageCursor, RecordPage,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

/// Scheme used by app metadata.
pub(crate) const APP_SCHEME: &str = "shellboy-app";

/// RFC 3986 scheme: a letter, then letters, digits, `+`, `-` or `.`, then `:`.
pub(crate) fn uri_scheme(uri: &str) -> Option<&str> {
    let (name, _) = uri.split_once(':')?;
    valid_scheme(name).then_some(name)
}

fn valid_scheme(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

type Result<T> = std::result::Result<T, ApiError>;
const THREAD_LIST_ORDER: &str = "updated_at";
const LIST: &str = "artifact.list.updated_at_desc.id_asc";
const OWNER_LIST: &str = "artifact.list.owner.created_at_desc.id_asc";
const SCHEME_LIST: &str = "artifact.list.scheme.updated_at_desc.id_asc";
const VERSIONS: &str = "artifact.versions";

fn sql(error: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&error, format!("artifact database error: {error}"))
}
fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn missing() -> ApiError {
    ApiError::new(
        ErrorCode::TargetUnavailable,
        "Artifact or version not found",
    )
}
fn check_thread(tx: &Connection, thread: &str) -> Result<()> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM thread WHERE id=? AND deleted_at IS NULL)",
            [thread],
            |r| r.get(0),
        )
        .map_err(sql)?;
    if !exists {
        return Err(ApiError::new(ErrorCode::ThreadNotFound, "Thread not found"));
    }
    Ok(())
}
const URI_BYTES: usize = 2048;
const TITLE_BYTES: usize = 256;
const MIME_BYTES: usize = 128;

// UUID IDs, signed version, and the three UTC RFC3339 timestamps are bounded
// by their producers; only URI, title and MIME can require JSON escaping.
pub(crate) const MAX_OUTPUT_ROW_BYTES: usize = {
    const EMPTY: &str = r#"{"artifact_id":"","thread_id":"","created_at":"","updated_at":"","latest":{"version":0,"uri":"","title":"","mime":"","created_at":""}}"#;
    EMPTY.len() + 2 * 36 + 3 * 40 + 19 + 6 * (URI_BYTES + TITLE_BYTES + MIME_BYTES)
};

fn check_fields(uri: &str, title: &str, mime: Option<&str>) -> Result<()> {
    for (field, value, min, max) in [
        ("uri", uri, 1, URI_BYTES),
        ("title", title, 1, TITLE_BYTES),
        ("mime", mime.unwrap_or_default(), 0, MIME_BYTES),
    ] {
        if !(min..=max).contains(&value.len()) {
            return Err(invalid(&format!(
                "artifact {field} must contain {min}-{max} UTF-8 bytes"
            )));
        }
    }
    Ok(())
}
fn version(r: &Row<'_>, i: usize) -> rusqlite::Result<ArtifactVersion> {
    Ok(ArtifactVersion {
        version: r.get(i)?,
        uri: r.get(i + 1)?,
        title: r.get(i + 2)?,
        mime: r.get(i + 3)?,
        created_at: r.get(i + 4)?,
    })
}
fn summary(r: &Row<'_>) -> rusqlite::Result<ArtifactSummary> {
    Ok(ArtifactSummary {
        artifact_id: r.get(0)?,
        thread_id: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
        latest: version(r, 4)?,
        owner_title: None,
    })
}
fn selected(item: ArtifactSummary) -> ArtifactSelected {
    ArtifactSelected {
        artifact_id: item.artifact_id,
        thread_id: item.thread_id,
        created_at: item.created_at,
        updated_at: item.updated_at,
        version: item.latest,
    }
}
const LATEST_JOIN: &str = "JOIN artifact_version v ON v.artifact_id=a.id AND v.version=(SELECT max(version) FROM artifact_version WHERE artifact_id=a.id)";
const FIELDS: &str =
    "a.id,a.thread_id,a.created_at,a.updated_at,v.version,v.uri,v.title,v.mime,v.created_at";
fn find(tx: &Transaction<'_>, id: &str, requested: Option<i64>) -> Result<ArtifactSummary> {
    let exact = "JOIN artifact_version v ON v.artifact_id=a.id AND v.version=?2";
    let join = if requested.is_some() {
        exact
    } else {
        LATEST_JOIN
    };
    let query = format!(
        "SELECT {FIELDS} FROM artifact a {join} JOIN thread t ON t.id=a.thread_id AND t.deleted_at IS NULL WHERE a.id=?1"
    );
    let mut stmt = tx.prepare(&query).map_err(sql)?;
    let row = match requested {
        Some(n) => stmt.query_row(params![id, n], summary),
        None => stmt.query_row([id], summary),
    };
    row.optional().map_err(sql)?.ok_or_else(missing)
}
fn append(tx: &Transaction<'_>, id: &str, version: &ArtifactVersion) -> Result<()> {
    tx.execute("INSERT INTO artifact_version(artifact_id,version,uri,title,mime,created_at) VALUES(?,?,?,?,?,?)", params![id,version.version,version.uri,version.title,version.mime,version.created_at]).map_err(sql)?;
    Ok(())
}
pub(crate) fn add(
    tx: &Transaction<'_>,
    a: &ArtifactAddArgs,
    now: &str,
) -> Result<ArtifactSelected> {
    check_fields(&a.uri, &a.title, a.mime.as_deref())?;
    check_thread(tx, &a.thread_id)?;
    let id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO artifact(id,thread_id,created_at,updated_at,current_scheme) VALUES(?1,?2,?3,?3,?4)",
        params![id, a.thread_id, now, uri_scheme(&a.uri).map(str::to_ascii_lowercase)],
    )
    .map_err(sql)?;
    let version = ArtifactVersion {
        version: 1,
        uri: a.uri.clone(),
        title: a.title.clone(),
        mime: a.mime.clone(),
        created_at: now.into(),
    };
    append(tx, &id, &version)?;
    Ok(ArtifactSelected {
        artifact_id: id,
        thread_id: a.thread_id.clone(),
        created_at: now.into(),
        updated_at: now.into(),
        version,
    })
}
pub(crate) fn update(
    tx: &Transaction<'_>,
    a: &ArtifactUpdateArgs,
    now: &str,
) -> Result<ArtifactSelected> {
    let mut item = find(tx, &a.artifact_id, None)?;
    let title = a.title.as_deref().unwrap_or(&item.latest.title);
    let mime = a.mime.as_deref().or(item.latest.mime.as_deref());
    check_fields(&a.uri, title, mime)?;
    let number = item
        .latest
        .version
        .checked_add(1)
        .ok_or_else(|| invalid("artifact version number exceeds storage range"))?;
    item.latest = ArtifactVersion {
        version: number,
        uri: a.uri.clone(),
        title: title.into(),
        mime: mime.map(str::to_owned),
        created_at: now.into(),
    };
    append(tx, &a.artifact_id, &item.latest)?;
    tx.execute(
        "UPDATE artifact SET updated_at=?2,current_scheme=?3 WHERE id=?1",
        params![
            a.artifact_id,
            now,
            uri_scheme(&a.uri).map(str::to_ascii_lowercase)
        ],
    )
    .map_err(sql)?;
    item.updated_at = now.into();
    Ok(selected(item))
}
pub(crate) fn remove(tx: &Transaction<'_>, id: &str) -> Result<String> {
    tx.query_row("DELETE FROM artifact WHERE id=?1 AND thread_id IN (SELECT id FROM thread WHERE id=artifact.thread_id AND deleted_at IS NULL) RETURNING thread_id",[id],|r|r.get(0)).optional().map_err(sql)?.ok_or_else(missing)
}
fn page_limit(limit: u32) -> Result<usize> {
    if !(1..=crate::protocol::MAX_LIST_LIMIT).contains(&limit) {
        return Err(invalid("artifact page limit must be 1-200"));
    }
    Ok(limit as usize)
}
fn seek(token: Option<&str>, scope: &str, target: &str) -> Result<Option<String>> {
    token
        .map(|s| PageCursor::decode(s, scope, target, 0, None).map(|c| c.last_sort_key))
        .transpose()
}
fn list_cursor(scope: &str, target: &str, key: String) -> Result<String> {
    PageCursor {
        version: 1,
        scope: scope.into(),
        filter: target.into(),
        last_sort_key: key,
        watermark: 0,
        revision: 0,
        encoding: None,
    }
    .encode()
}
fn artifact_sort_key(timestamp: &str, id: &str) -> String {
    serde_json::json!([timestamp, id]).to_string()
}

pub(crate) fn thread_list_cursor(thread: &str, after: &ArtifactSummary) -> Result<String> {
    list_cursor(
        LIST,
        thread,
        artifact_sort_key(&after.updated_at, &after.artifact_id),
    )
}

fn page<T, F>(
    mut items: Vec<T>,
    limit: usize,
    scope: &str,
    target: &str,
    filters: F,
    key: impl Fn(&T) -> String,
) -> Result<RecordPage<T, F>> {
    let next_cursor = if items.len() > limit {
        items.truncate(limit);
        Some(list_cursor(scope, target, key(&items[limit - 1]))?)
    } else {
        None
    };
    Ok(RecordPage::new(limit as u32, filters, items, next_cursor))
}
pub(crate) fn output_item(
    db: &Connection,
    thread: &str,
    id: &str,
) -> Result<Option<ArtifactSummary>> {
    let query =
        format!("SELECT {FIELDS} FROM artifact a {LATEST_JOIN} WHERE a.id=?1 AND a.thread_id=?2");
    db.query_row(&query, params![id, thread], summary)
        .optional()
        .map_err(sql)
}

pub(crate) fn outputs_window(
    db: &Connection,
    thread: &str,
    limit: u32,
) -> Result<Vec<ArtifactSummary>> {
    let query = format!(
        "SELECT {FIELDS} FROM artifact a INDEXED BY artifact_thread_page {LATEST_JOIN}
         WHERE a.thread_id=?1 ORDER BY a.{THREAD_LIST_ORDER} DESC,a.id LIMIT ?2"
    );
    let mut stmt = db.prepare(&query).map_err(sql)?;
    stmt.query_map(params![thread, limit], summary)
        .map_err(sql)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql)
}

pub(crate) fn validate_list_scheme(a: &ArtifactListArgs) -> Result<Option<String>> {
    match a.scheme.as_deref() {
        Some(s) if s.len() < 2048 && valid_scheme(s) => Ok(Some(s.to_ascii_lowercase())),
        Some(_) => Err(invalid(
            "artifact scheme must be a URI scheme name without a colon",
        )),
        None => Ok(None),
    }
}
pub(crate) fn list(
    tx: &Transaction<'_>,
    a: &ArtifactListArgs,
) -> Result<RecordPage<ArtifactSummary, ArtifactListFilter>> {
    let limit = page_limit(a.limit)?;
    let scheme = validate_list_scheme(a)?;
    let thread = a.thread_id.as_deref();
    let (scope, target) = match (&scheme, thread) {
        (_, None) => (OWNER_LIST, serde_json::json!(scheme).to_string()),
        (Some(scheme), Some(thread)) => {
            (SCHEME_LIST, serde_json::json!([scheme, thread]).to_string())
        }
        (None, Some(thread)) => (LIST, thread.to_owned()),
    };
    let after = seek(a.cursor.as_deref(), scope, &target)?
        .map(|key| {
            serde_json::from_str::<(String, String)>(&key).map_err(|_| {
                ApiError::new(ErrorCode::CursorExpired, "invalid artifact list cursor")
            })
        })
        .transpose()?;
    if let Some(thread) = thread {
        check_thread(tx, thread)?;
        if let Some(scheme) = scheme {
            return list_thread_scheme(tx, thread, scheme, &target, after, limit);
        }
    }
    // Deleted Threads have their artifacts removed in the deletion transaction.
    let (index, filter, primary, order, creation_order) = match (thread, scheme.as_deref()) {
        (Some(thread), None) => (
            "artifact_thread_page",
            "a.thread_id=?1",
            Some(thread),
            THREAD_LIST_ORDER,
            false,
        ),
        (None, Some(scheme)) => (
            "artifact_scheme_creation_page",
            "a.current_scheme=?1",
            Some(scheme),
            "created_at",
            true,
        ),
        (None, None) => (
            "artifact_creation_page",
            "?1 IS NULL",
            None,
            "created_at",
            true,
        ),
        (Some(_), Some(_)) => unreachable!("scoped scheme handled above"),
    };
    let mut items = Vec::new();
    let mut read = |range: &str, updated: Option<&str>, id: Option<&str>| -> Result<()> {
        let remaining = (limit + 1 - items.len()) as i64;
        if remaining == 0 {
            return Ok(());
        }
        let query = format!(
            "SELECT {FIELDS} FROM artifact a INDEXED BY {index} {LATEST_JOIN} WHERE {filter} {range}
             ORDER BY a.{order} DESC, a.id LIMIT ?2"
        );
        let mut stmt = tx.prepare(&query).map_err(sql)?;
        let values: [&dyn rusqlite::ToSql; 4] = [&primary, &remaining, &updated, &id];
        let binds = &values[..stmt.parameter_count()];
        for row in stmt.query_map(binds, summary).map_err(sql)? {
            items.push(row.map_err(sql)?);
        }
        Ok(())
    };
    if let Some((updated, id)) = after {
        // Mixed sort directions need two index ranges: the remaining tie, then older rows.
        read(
            &format!("AND a.{order}=?3 AND a.id>?4"),
            Some(&updated),
            Some(&id),
        )?;
        read(&format!("AND a.{order}<?3"), Some(&updated), None)?;
    } else {
        read("", None, None)?;
    }
    page(
        items,
        limit,
        scope,
        &target,
        ArtifactListFilter {
            thread_id: thread.map(str::to_owned),
            scheme,
        },
        |a| {
            let timestamp = if creation_order {
                &a.created_at
            } else {
                &a.updated_at
            };
            artifact_sort_key(timestamp, &a.artifact_id)
        },
    )
}
// Bound owner work independently of how many rows the eligibility check rejects.
const SCHEME_CANDIDATE_LIMIT: usize = 128;

fn list_thread_scheme(
    tx: &Transaction<'_>,
    thread: &str,
    scheme: String,
    target: &str,
    after: Option<(String, String)>,
    limit: usize,
) -> Result<RecordPage<ArtifactSummary, ArtifactListFilter>> {
    let mut candidates = Vec::new();
    let mut read = |range: &str, updated: Option<&str>, id: Option<&str>| -> Result<()> {
        let remaining = (SCHEME_CANDIDATE_LIMIT + 1 - candidates.len()) as i64;
        if remaining == 0 {
            return Ok(());
        }
        let query = format!(
            "SELECT {FIELDS},a.current_scheme,t.title,t.archived_at IS NULL AND t.deleted_at IS NULL
             FROM artifact a INDEXED BY artifact_thread_page {LATEST_JOIN}
             JOIN thread t ON t.id=a.thread_id
             WHERE a.thread_id=?1 {range}
             ORDER BY a.updated_at DESC,a.id LIMIT ?2"
        );
        let mut stmt = tx.prepare(&query).map_err(sql)?;
        let values: [&dyn rusqlite::ToSql; 4] = [&thread, &remaining, &updated, &id];
        for row in stmt
            .query_map(&values[..stmt.parameter_count()], |r| {
                let mut item = summary(r)?;
                item.owner_title = Some(r.get(10)?);
                Ok((item, r.get::<_, Option<String>>(9)?, r.get::<_, bool>(11)?))
            })
            .map_err(sql)?
        {
            candidates.push(row.map_err(sql)?);
        }
        Ok(())
    };
    if let Some((updated, id)) = after {
        // Mixed sort directions need two index ranges: the remaining tie, then older rows.
        read("AND a.updated_at=?3 AND a.id>?4", Some(&updated), Some(&id))?;
        read("AND a.updated_at<?3", Some(&updated), None)?;
    } else {
        read("", None, None)?;
    }

    let mut items = Vec::new();
    let mut last = None;
    let mut candidates = candidates.into_iter().peekable();
    for (item, current, live) in candidates.by_ref().take(SCHEME_CANDIDATE_LIMIT) {
        last = Some((item.updated_at.clone(), item.artifact_id.clone()));
        if live && current.as_deref() == Some(scheme.as_str()) {
            items.push(item);
        }
        if items.len() == limit {
            break;
        }
    }
    let next = if candidates.peek().is_some() {
        last.map(|key| list_cursor(SCHEME_LIST, target, serde_json::json!(key).to_string()))
            .transpose()?
    } else {
        None
    };
    Ok(RecordPage::new(
        limit as u32,
        ArtifactListFilter {
            thread_id: Some(thread.to_owned()),
            scheme: Some(scheme),
        },
        items,
        next,
    ))
}
pub(crate) fn get(tx: &Transaction<'_>, a: &ArtifactGetArgs) -> Result<ArtifactGetResult> {
    if let Some(n) = a.version {
        if n < 1 || a.cursor.is_some() || a.limit.is_some() {
            return Err(invalid(
                "artifact version must be positive and cannot be combined with cursor or limit",
            ));
        }
        return Ok(ArtifactGetResult::Selected(selected(find(
            tx,
            &a.artifact_id,
            Some(n),
        )?)));
    }
    let limit = page_limit(a.limit.unwrap_or(crate::protocol::DEFAULT_LIST_LIMIT))?;
    let artifact = find(tx, &a.artifact_id, None)?;
    let before = seek(a.cursor.as_deref(), VERSIONS, &a.artifact_id)?
        .map(|key| {
            key.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| {
                ApiError::new(ErrorCode::CursorExpired, "invalid artifact version cursor")
            })
        })
        .transpose()?;
    let mut stmt = tx.prepare(if before.is_some() {"SELECT version,created_at FROM artifact_version WHERE artifact_id=?1 AND version<?2 ORDER BY version DESC LIMIT ?3"} else {"SELECT version,created_at FROM artifact_version WHERE artifact_id=?1 ORDER BY version DESC LIMIT ?3"}).map_err(sql)?;
    let items = stmt
        .query_map(params![a.artifact_id, before, limit as i64 + 1], |r| {
            Ok(ArtifactVersionStamp {
                version: r.get(0)?,
                created_at: r.get(1)?,
            })
        })
        .map_err(sql)?
        .collect::<rusqlite::Result<_>>()
        .map_err(sql)?;
    let versions = page(
        items,
        limit,
        VERSIONS,
        &a.artifact_id,
        ArtifactScopeFilter {
            artifact_id: a.artifact_id.clone(),
        },
        |v| v.version.to_string(),
    )?;
    Ok(ArtifactGetResult::History(ArtifactHistory {
        artifact,
        versions,
    }))
}
pub(crate) fn copy_thread(
    tx: &Transaction<'_>,
    source: &str,
    target: &str,
) -> rusqlite::Result<()> {
    let mut stmt =
        tx.prepare("SELECT id,created_at,updated_at,current_scheme FROM artifact WHERE thread_id=?1 ORDER BY id")?;
    let mut rows = stmt.query([source])?;
    while let Some(row) = rows.next()? {
        let old: String = row.get(0)?;
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO artifact(id,thread_id,created_at,updated_at,current_scheme) VALUES(?,?,?,?,?)",
            params![
                id,
                target,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ],
        )?;
        tx.execute("INSERT INTO artifact_version(artifact_id,version,uri,title,mime,created_at) SELECT ?1,version,uri,title,mime,created_at FROM artifact_version WHERE artifact_id=?2",params![id,old])?;
    }
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests;
