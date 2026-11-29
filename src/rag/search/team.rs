//! Bounded standalone search over independently published material stores.
use super::*;
pub(in crate::rag) async fn search_shared(
    context: &Context,
    shared: &[String],
    text: &str,
    mode: SearchMode,
    limit: u32,
) -> Result<Value> {
    validate_query(text, limit)?;
    if shared.len() > 4 {
        return Err(err("invalid_argument", "Use at most four shared stores"));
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
                match retrieve(&s, &mut query, profile.as_ref(), mode, &mut breaker).await {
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
    ranked_output(&mut result, false)?;
    let mut reply =
        json!({"protocol_version":crate::protocol::PROTOCOL_VERSION,"ok":!fatal,"result":result});
    if fatal {
        reply["error"] = json!({"code":"partial_failure","message":"Some stores could not satisfy the requested search"});
    }
    Ok(reply)
}

async fn retrieve(
    s: &store::Store,
    query: &mut QueryEmbedding<'_>,
    profile: Option<&Result<Profile>>,
    mode: SearchMode,
    breaker: &mut ProviderBreaker,
) -> Result<(Vec<Hit>, &'static str, Option<Error>)> {
    let snapshot = s.db.unchecked_transaction()?;
    if !snapshot.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='index' AND name='documents_active_revision')", [], |row| row.get::<_, bool>(0))? {
        return Ok((Vec::new(), "rebuild_needed", Some(err("schema_unsupported", "Run rag init on a writable copy before searching or publishing this store"))));
    }
    let Some(ids) = admit_material(&snapshot, mode)? else {
        return Ok((
            Vec::new(),
            "partial",
            Some(err(
                "search_work_limit",
                "Shared search reached the store work limit; coverage is incomplete",
            )),
        ));
    };
    if ids == "[]" {
        return Ok((Vec::new(), "ok", None));
    }
    let keyword = if mode != SearchMode::Semantic {
        material_keyword(s, ADMITTED_DOCUMENTS, &ids, query.text)?
    } else {
        Vec::new()
    };
    let semantic = async {
        let Some(profile) = profile else {
            return Ok(Vec::new());
        };
        let profile = profile
            .as_ref()
            .map_err(|e| err(&e.code, e.message.clone()))?;
        if breaker.paused() {
            return Err(err("embedding_paused", "Provider paused; no request sent"));
        }
        let (dimension, table) = material_space(s, ADMITTED_DOCUMENTS, &ids, profile)?;
        let candidates =
            material_candidates(s, (ADMITTED_DOCUMENTS, &ids), &profile.id, &table, None)?;
        snapshot.commit()?;
        let vector = json!(query.vector(profile, dimension).await?).to_string();
        // The scalar reads only the two owned inputs, not any store table.
        let mut distance = s.db.prepare("SELECT vec_distance_L2(?1,?2)")?;
        let mut hits = Vec::with_capacity(candidates.len());
        for (mut hit, embedding) in candidates {
            hit.score = distance.query_row(params![embedding, vector], |row| row.get(0))?;
            hit.distance = Some(hit.score);
            hits.push(hit);
        }
        hits.sort_by(|a, b| a.score.total_cmp(&b.score));
        let mut seen = HashSet::new();
        hits.retain(|hit| {
            let ordinal = hit.location["block_ordinal"].as_i64();
            seen.insert((hit.reference.revision.clone(), ordinal))
        });
        Ok(hits)
    }
    .await;
    let error = match semantic {
        Ok(hits) => {
            breaker.success();
            return Ok((fuse(vec![keyword, hits]), "ok", None));
        }
        Err(error) => error,
    };
    breaker.failure(&error.code);
    let mismatch = matches!(
        error.code.as_str(),
        "rag_semantic_profile_missing"
            | "rag_semantic_coverage_missing"
            | "rag_semantic_dimension_mismatch"
    );
    if mismatch && mode == SearchMode::Hybrid {
        Ok((fuse(vec![keyword]), "keyword_only", Some(error)))
    } else if mismatch {
        Ok((Vec::new(), "rebuild_needed", Some(error)))
    } else {
        Ok((fuse(vec![keyword]), "error", Some(error)))
    }
}
