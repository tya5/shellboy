//! Bounded standalone search over independently published material stores.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const SQL_PROGRESS_INTERVAL: i32 = 100;
const SQL_PROGRESS_BUDGET: usize = 2_000;

pub(super) fn work_limit() -> Error {
    err(
        "search_work_limit",
        "Shared search reached the store work limit; coverage is incomplete",
    )
}

pub(in crate::rag) async fn search_shared(
    context: &Context,
    shared: &[String],
    text: &str,
    mode: SearchMode,
    limit: u32,
) -> Result<Value> {
    if shared.len() > 4
        || text.trim().is_empty()
        || text.len() > 16384
        || !(1..=100).contains(&limit)
    {
        return Err(err(
            "invalid_argument",
            "Use at most four shared stores, query 1..=16384 bytes, and limit 1..=100",
        ));
    }
    let mut stores = BTreeMap::new();
    for entry in shared {
        let (name, path) = entry
            .split_once('=')
            .ok_or_else(|| err("invalid_argument", "Use NAME=PATH for shared stores"))?;
        if name.is_empty()
            || name.len() > 32
            || name == "personal"
            || path.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || stores
                .insert(name, absolute(Path::new(path), &context.cwd))
                .is_some()
        {
            return Err(err(
                "invalid_argument",
                "Shared stores need unique names (1..=32 ASCII letters, digits, hyphens or underscores) and paths",
            ));
        }
    }
    let stores = std::iter::once(("personal", context.database.clone())).chain(stores);
    let profile = (mode != SearchMode::Keyword).then(|| embedding_profile(context));
    let mut paths = HashSet::new();
    let mut query = QueryEmbedding {
        text,
        vectors: Default::default(),
    };
    let mut breaker = ProviderBreaker::default();
    let mut statuses = Vec::new();
    let mut candidates = BTreeMap::<(String, String), (&str, Hit, f64)>::new();
    let mut fatal = false;
    let mut degraded = false;
    for (name, path) in stores {
        let personal = name == "personal";
        let opened = (|| {
            if personal && !path.exists() {
                return Ok(None);
            }
            let canonical = std::fs::canonicalize(&path)
                .map_err(|_| err("db_not_found", "Knowledge database is unavailable"))?;
            if !paths.insert(canonical.clone()) {
                return Err(err(
                    "conflict",
                    "The same database path was supplied more than once",
                ));
            }
            if personal {
                store::open(&canonical, false)
            } else {
                store::open_shared(&canonical)
            }
            .map(Some)
        })();
        let (lists, state, failure) = match opened {
            Ok(Some(s)) => {
                match retrieve_bounded(&s, &mut query, profile.as_ref(), mode, &mut breaker).await {
                    Ok(value) => value,
                    Err(error) => (Vec::new(), "error", Some(error)),
                }
            }
            Ok(None) => (Vec::new(), "not_initialized", None),
            Err(error) => (Vec::new(), "error", Some(error)),
        };
        fatal |= matches!(state, "error" | "rebuild_needed");
        degraded |= matches!(state, "keyword_only" | "partial");
        let mut status = json!({"store":name,"state":state});
        if state == "partial" {
            status["coverage"] = json!("incomplete");
        } else if state == "ok" {
            status["coverage"] = json!("complete");
        }
        if let Some(error) = failure {
            status["error"] = json!({"code":error.code,"message":error.message});
        }
        statuses.push(status);
        for (rank, mut hit) in lists.into_iter().enumerate() {
            if !personal && let Some(witness) = &mut hit.reference.witness {
                witness["shared"] = json!(true);
            }
            let key = (
                hit.original.reference.clone(),
                hit.original.fingerprint.clone(),
            );
            let score = 1.0 / (61.0 + rank as f64);
            let saved = candidates.entry(key).or_insert_with(|| (name, hit, score));
            // Store order puts the personal hit first. A duplicate may improve
            // its rank but does not vote twice or replace the personal witness.
            saved.2 = saved.2.max(score);
        }
    }
    let mut candidates = candidates.into_values().collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        b.2.total_cmp(&a.2)
            .then_with(|| a.0.cmp(b.0))
            .then_with(|| Hit::compare(&a.1, &b.1))
    });
    let items = candidates
        .into_iter()
        .take(limit as usize)
        .map(|(name, hit, score)| {
            let mut item = hit.value();
            item["store"] = json!(name);
            item["score"] = json!(score);
            item
        })
        .collect::<Vec<_>>();
    let mut result =
        json!({"items":items,"store_status":statuses,"degraded":degraded,"rank_fusion":"rrf_k60"});
    while serde_json::to_vec(&result).expect("result JSON").len() > 512 * 1024 {
        if result["items"]
            .as_array_mut()
            .expect("items")
            .pop()
            .is_none()
        {
            return Err(err(
                "output_limit",
                "Store diagnostics exceed response budget",
            ));
        }
        result["truncated"] = json!(true);
    }
    let mut reply =
        json!({"protocol_version":crate::protocol::PROTOCOL_VERSION,"ok":!fatal,"result":result});
    if fatal {
        reply["error"] = json!({"code":"partial_failure","message":"Some stores could not satisfy the requested search"});
    }
    Ok(reply)
}

async fn retrieve_bounded(
    s: &store::Store,
    query: &mut QueryEmbedding<'_>,
    profile: Option<&Result<Profile>>,
    mode: SearchMode,
    breaker: &mut ProviderBreaker,
) -> Result<(Vec<Hit>, &'static str, Option<Error>)> {
    // Charge SQLite while it scans and sorts, including before the first row
    // and during semantic coverage checks. This connection is owned by this read.
    let interrupted = Arc::new(AtomicBool::new(false));
    let exhausted = Arc::clone(&interrupted);
    let mut remaining = SQL_PROGRESS_BUDGET;
    s.db.progress_handler(
        SQL_PROGRESS_INTERVAL,
        Some(move || {
            remaining = remaining.saturating_sub(1);
            if remaining == 0 {
                exhausted.store(true, Ordering::Relaxed);
            }
            remaining == 0
        }),
    )?;
    let result = retrieve(s, query, profile, mode, breaker).await;
    if interrupted.load(Ordering::Relaxed) {
        return Ok((Vec::new(), "partial", Some(work_limit())));
    }
    match result {
        Err(error) if error.code == "search_work_limit" => Ok((Vec::new(), "partial", Some(error))),
        result => result,
    }
}

async fn retrieve(
    s: &store::Store,
    query: &mut QueryEmbedding<'_>,
    profile: Option<&Result<Profile>>,
    mode: SearchMode,
    breaker: &mut ProviderBreaker,
) -> Result<(Vec<Hit>, &'static str, Option<Error>)> {
    let sources = {
        let mut stmt = s.db.prepare("SELECT id FROM sources WHERE EXISTS (SELECT 1 FROM documents WHERE source_id=sources.id AND active_revision IS NOT NULL) ORDER BY id LIMIT 201")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if sources.len() > 200 {
        return Err(err(
            "input_limit",
            "Store exceeds 200 active material sources",
        ));
    }
    let mut keyword = Vec::new();
    let mut ranked = Vec::new();
    let mut failure = None;
    let mut bytes_left = MAX_INPUT;
    for id in &sources {
        let keyword_hits = if mode != SearchMode::Semantic {
            material_hits(s, id, query.text, Some(&mut bytes_left))?
        } else {
            Vec::new()
        };
        if mode == SearchMode::Hybrid {
            merge(&mut keyword, fuse(vec![keyword_hits.clone()]));
        }
        if let Some(profile) = profile {
            if failure.is_some() {
                continue;
            }
            let semantic = match profile {
                Ok(profile) if !breaker.paused() => material_semantic(s, id, query, profile).await,
                Ok(_) => Err(err("embedding_paused", "Provider paused; no request sent")),
                Err(error) => Err(err(&error.code, error.message.clone())),
            };
            match semantic {
                Ok(hits) => merge(&mut ranked, fuse(vec![keyword_hits, hits])),
                Err(error) => failure = Some(error),
            }
        } else {
            merge(&mut ranked, fuse(vec![keyword_hits]));
        }
    }
    match failure {
        None => {
            if !sources.is_empty() {
                breaker.success();
            }
            Ok((ranked, "ok", None))
        }
        Some(error) => {
            breaker.failure(&error.code);
            let mismatch = matches!(
                error.code.as_str(),
                "rag_semantic_profile_missing"
                    | "rag_semantic_coverage_missing"
                    | "rag_semantic_dimension_mismatch"
            );
            if mismatch && mode == SearchMode::Hybrid {
                Ok((keyword, "keyword_only", Some(error)))
            } else if mismatch {
                Ok((Vec::new(), "rebuild_needed", Some(error)))
            } else {
                Ok((keyword, "error", Some(error)))
            }
        }
    }
}

fn merge(retained: &mut Vec<Hit>, next: Vec<Hit>) {
    retained.extend(next);
    retained.sort_by(Hit::compare);
    retained.truncate(100);
}
