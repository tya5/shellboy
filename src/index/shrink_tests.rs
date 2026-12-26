//! Int8 conversion on temporary databases. Providers are local fixtures that
//! count requests; nothing here reaches a real API.
use super::*;
use crate::protocol::{IndexRemoveArgs, IndexRequeue};
use crate::storage::DbWorker;
use std::sync::atomic::AtomicUsize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Fixture {
    temp: tempfile::TempDir,
    db: DbWorker,
    config: Arc<Config>,
    service: Arc<IndexService>,
    source: Space,
    requests: Arc<AtomicUsize>,
}

/// Answers every embedding request with one fixed vector and counts them.
async fn embedding_server(vector: Vec<f32>) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = requests.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (counted, vector) = (counted.clone(), vector.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut buffer = [0; 8192];
                loop {
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buffer[..n]);
                    let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
                        continue;
                    };
                    let header = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                    let length = header
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .map_or(0, |value| value.trim().parse::<usize>().unwrap());
                    if bytes.len() >= end + 4 + length {
                        break;
                    }
                }
                counted.fetch_add(1, Ordering::SeqCst);
                let body = json!({"data":[{"index":0,"embedding":vector}],"usage":{"prompt_tokens":1,"total_tokens":1}}).to_string();
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            });
        }
    });
    (url, requests)
}

fn unit_vector(values: impl IntoIterator<Item = f32>) -> Vec<f32> {
    crate::model::http::unit_normalized(values.into_iter().collect()).unwrap()
}

/// Deterministic clustered unit vectors, so nearest neighbours are meaningful.
fn clustered(count: usize, dimension: usize) -> Vec<Vec<f32>> {
    let mut state = 253u64;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) as f32 / (1u64 << 31) as f32) - 0.5
    };
    let centers: Vec<Vec<f32>> = (0..16)
        .map(|_| (0..dimension).map(|_| next()).collect())
        .collect();
    (0..count)
        .map(|i| {
            let center = &centers[i % centers.len()];
            unit_vector(center.iter().map(|value| value + next() * 0.5))
        })
        .collect()
}

fn fixture_body_hash() -> String {
    crate::digest::sha256_hex(b"{}")
}

fn seed_rows(tx: &Transaction<'_>, space: &Space, start: usize, vectors: &[Vec<f32>]) {
    for (offset, vector) in vectors.iter().enumerate() {
        let i = start + offset;
        let (node, watermark) = (
            format!("node-{i:05}"),
            json!({"witness":{"node_id":format!("node-{i:05}"),"revision":0,"body_hash":fixture_body_hash(),"raw":null}}).to_string(),
        );
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash)VALUES(?1,'user','2026-11-07T00:00:00Z','{}',?2)", params![node, fixture_body_hash()]).unwrap();
        tx.execute(
            "INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('thread',?1,?2)",
            params![i as i64, node],
        )
        .unwrap();
        let job = format!("job-{}-{i}", space.id);
        tx.execute("INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state,authorized_watermark)VALUES(?1,?2,?3,0,'canonical','body',0,4,'done',?4)", params![job, space.id, node, watermark]).unwrap();
        let row = i as i64 + 1;
        tx.execute(
            &format!(
                "INSERT INTO {}(rowid,embedding)VALUES(?1,{})",
                space.table,
                space.vector_sql("?2")
            ),
            params![row, space.encode_vector(vector).unwrap()],
        )
        .unwrap();
        tx.execute("INSERT INTO embedding_chunk(id,job_id,space_id,source_node_id,source_revision,span_start,span_end,content_hash,vec_row_id)VALUES(?1,?1,?2,?3,0,0,4,'body',?4)", params![job, space.id, node, row]).unwrap();
        tx.execute(
            "INSERT INTO app_meta(key,value)VALUES(?1,?2)",
            params![IndexKeys::preview(&job), format!("preview {i}")],
        )
        .unwrap();
    }
}

async fn fixture(vectors: Vec<Vec<f32>>, answer: Vec<f32>) -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let db = DbWorker::open(temp.path().join("shrink.sqlite"))
        .await
        .unwrap();
    let (url, requests) = embedding_server(answer).await;
    let mut config = Config::default();
    config.connections.insert(
        "fixture".into(),
        crate::config::Connection {
            base_url: url,
            ..Default::default()
        },
    );
    config.embedding.connection = Some("fixture".into());
    config.embedding.model = Some("synthetic".into());
    let config = Arc::new(config);
    let (seeded, dimension) = (config.clone(), vectors.first().map_or(2, Vec::len));
    let source = db
        .call(move |db| {
            let tx = db.transaction()?;
            let identity = identity::EmbeddingIdentity::configured(
                &seeded,
                identity::profile_key(&seeded).unwrap(),
            );
            let space = store::ensure_space(&tx, &identity, "active", dimension)?;
            tx.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread','/','/a','fixture','synthetic','now');")?;
            seed_rows(&tx, &space, 0, &vectors);
            tx.commit()?;
            Ok(space)
        })
        .await
        .unwrap();
    let service = IndexService::new(db.clone(), config.clone());
    Fixture {
        temp,
        db,
        config,
        service,
        source,
        requests,
    }
}

impl Fixture {
    async fn start(&self) {
        self.service.shrink(Default::default()).await.unwrap();
    }
    /// Run until no unit can progress; returns the units that did something.
    async fn drain(&self) -> usize {
        let mut units = 0;
        while self.service.shrink_unit().await.unwrap() {
            units += 1;
        }
        units
    }
    async fn active(&self) -> Space {
        self.db
            .call(|db| {
                let id = meta(db, IndexKeys::ACTIVE_SPACE)?.unwrap();
                Ok(load_space(db, &id)?.unwrap())
            })
            .await
            .unwrap()
    }
    async fn record(&self) -> Option<Record> {
        self.db.call(|db| read_record(&*db)).await.unwrap()
    }
    async fn space(&self, id: &str) -> Option<Space> {
        let id = id.to_owned();
        self.db.call(move |db| load_space(db, &id)).await.unwrap()
    }
    async fn count(&self, sql: &'static str, space: &str) -> i64 {
        let space = space.to_owned();
        self.db
            .call(move |db| Ok(db.query_row(sql, [space], |row| row.get(0))?))
            .await
            .unwrap()
    }
    /// Rank through the production query on one space, chosen explicitly.
    async fn rank(&self, space: &Space, query: &[f32], limit: u32) -> Vec<IndexHit> {
        let (space, encoded) = (space.clone(), space.encode_vector(query).unwrap());
        self.db
            .call(move |db| {
                Ok(search::filtered_hits(
                    db,
                    &space,
                    &encoded,
                    &HistorySearchArgs {
                        query: "fixture".into(),
                        limit,
                        ..Default::default()
                    },
                )
                .unwrap())
            })
            .await
            .unwrap()
    }
}

const CHUNKS: &str = "SELECT count(*) FROM embedding_chunk WHERE space_id=?1";

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn quantize_scales_rounds_and_saturates_symmetrically() {
    assert_eq!(
        quantize(&[0.0, 0.1, -0.1, 0.2, -0.2, 0.5, -0.5, 1e30], 635.0),
        vec![0, 64, -64, 127, -127, 127, -127, 127]
    );
}

/// The pinned sqlite-vec must do everything the int8 path relies on.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn pinned_sqlite_vec_supports_int8_knn_rowid_filter_exact_and_delete() {
    crate::storage::register_vec().unwrap();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE VIRTUAL TABLE v USING vec0(embedding int8[2]);INSERT INTO v(rowid,embedding)VALUES(1,vec_int8('[0,0]')),(2,vec_int8('[3,4]')),(3,vec_int8('[100,0]')),(4,vec_int8('[6,8]'));").unwrap();
    let knn = |db: &Connection, sql: &str| -> Vec<(i64, f64)> {
        db.prepare(sql)
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        knn(
            &db,
            "SELECT rowid,distance FROM v WHERE embedding MATCH vec_int8('[0,0]') AND k=3 ORDER BY distance"
        ),
        vec![(1, 0.0), (2, 5.0), (4, 10.0)]
    );
    assert_eq!(
        knn(
            &db,
            "SELECT rowid,distance FROM v WHERE embedding MATCH vec_int8('[0,0]') AND k=2 AND rowid IN (SELECT value FROM json_each('[3,4]')) ORDER BY distance"
        ),
        vec![(4, 10.0), (3, 100.0)]
    );
    assert_eq!(
        knn(
            &db,
            "SELECT rowid,vec_distance_L2(embedding,vec_int8('[0,0]')) d FROM v WHERE rowid IN (SELECT value FROM json_each('[2,4]')) ORDER BY d"
        ),
        vec![(2, 5.0), (4, 10.0)]
    );
    // Without the subtype a JSON query is float32 and is refused, never mixed.
    assert!(
        db.prepare("SELECT rowid FROM v WHERE embedding MATCH '[0,0]' AND k=1")
            .unwrap()
            .query_map([], |r| r.get::<_, i64>(0))
            .unwrap()
            .next()
            .unwrap()
            .is_err()
    );
    db.execute("DELETE FROM v WHERE rowid=2", []).unwrap();
    assert_eq!(
        knn(
            &db,
            "SELECT rowid,distance FROM v WHERE embedding MATCH vec_int8('[0,0]') AND k=2 ORDER BY distance"
        ),
        vec![(1, 0.0), (4, 10.0)]
    );
    let stored: Vec<u8> = db
        .query_row("SELECT embedding FROM v WHERE rowid=3", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        stored,
        vec![100, 0],
        "one byte per element, read back as a blob"
    );
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn conversion_calls_no_api_keeps_old_space_serving_and_preserves_rank() {
    let vectors = vec![
        unit_vector([1.0, 0.0]),
        unit_vector([0.6, 0.8]),
        unit_vector([0.0, 1.0]),
    ];
    let query = vectors[0].clone();
    let f = fixture(vectors, query.clone()).await;
    let preview = f
        .service
        .shrink(IndexShrinkArgs {
            dry_run: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(preview["state"], "ready");
    assert_eq!(preview["segments"], 3);
    assert_eq!(preview["vector_payload_bytes"], 3 * 2 * 4);
    assert_eq!(preview["vector_payload_bytes_after"], 3 * 2);
    assert_eq!(preview["embedding_requests"], 0);
    assert!(f.record().await.is_none(), "a preview changes nothing");
    f.start().await;
    let active = f.active().await;
    assert_eq!(active.id, f.source.id);
    let ids = |hits: Vec<IndexHit>| hits.into_iter().map(|hit| hit.node_id).collect::<Vec<_>>();
    let before = ids(f.rank(&active, &query, 3).await);
    assert_eq!(before, ["node-00000", "node-00001", "node-00002"]);
    f.drain().await;
    assert!(
        f.record().await.is_none(),
        "the record ends with the conversion"
    );
    let active = f.active().await;
    assert_eq!(active.state, "active");
    assert_eq!(active.dimension, 2);
    assert_eq!(f.space(&f.source.id).await.unwrap().state, "inactive");
    assert_eq!(
        f.requests.load(Ordering::SeqCst),
        0,
        "no embedding API call"
    );
    assert_eq!(ids(f.rank(&active, &query, 3).await), before);
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn query_uses_saved_scale_and_distance_is_l2_of_the_stored_integers() {
    let vectors = vec![
        unit_vector([1.0, 0.0]),
        unit_vector([0.6, 0.8]),
        unit_vector([0.0, 1.0]),
    ];
    let f = fixture(vectors, unit_vector([0.6, 0.8])).await;
    f.start().await;
    f.drain().await;
    let active = f.active().await;
    assert_eq!(active.int8_scale, Some(127.0));
    let before = f.requests.load(Ordering::SeqCst);
    let hits = f.service.search_detailed("query text", 3).await.unwrap();
    assert_eq!(f.requests.load(Ordering::SeqCst), before + 1);
    assert_eq!(hits[0].node_id, "node-00001");
    assert_eq!(hits[0].distance, 0.0);
    // [76,102] to [127,0] and to [0,127]: integer L2, not a unit-length distance.
    let expect = |a: f64, b: f64| ((a * a + b * b).sqrt() as f32) as f64;
    assert_eq!(hits[1].node_id, "node-00002");
    assert_eq!(hits[1].distance, expect(76.0, 25.0));
    assert_eq!(hits[2].distance, expect(51.0, 102.0));
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn interruption_resumes_at_the_saved_cursor_after_reopening() {
    let vectors = clustered(100, 16);
    let f = fixture(vectors.clone(), vec![1.0; 16]).await;
    let path = f.db.path().to_path_buf();
    f.start().await;
    // Scale pass (4 pages + empty) and part of the copy.
    for _ in 0..7 {
        assert!(f.service.shrink_unit().await.unwrap());
    }
    let saved = f.record().await.unwrap();
    assert_eq!(saved.phase, COPY);
    assert_eq!(saved.cursor, 2 * UNIT.get() as i64);
    let target = saved.target.clone().unwrap();
    assert_eq!(f.count(CHUNKS, &target).await, saved.cursor);
    let Fixture {
        temp,
        db,
        config,
        source,
        ..
    } = f;
    db.shutdown().await.unwrap();
    let db = DbWorker::open(path).await.unwrap();
    let service = IndexService::new(db.clone(), config.clone());
    let active = db
        .call(|db| meta(db, IndexKeys::ACTIVE_SPACE))
        .await
        .unwrap();
    assert_eq!(
        active.as_deref(),
        Some(source.id.as_str()),
        "still the old space"
    );
    while service.shrink_unit().await.unwrap() {}
    let target_id = target.clone();
    let (rows, stored): (i64, Vec<(i64, Vec<u8>)>) = db
        .call(move |db| {
            let space = load_space(db, &target_id)?.unwrap();
            let rows = db.query_row(CHUNKS, [&target_id], |r| r.get(0))?;
            let mut q = db.prepare(&format!(
                "SELECT rowid,embedding FROM {} ORDER BY rowid",
                space.table
            ))?;
            let stored = q
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok((rows, stored))
        })
        .await
        .unwrap();
    assert_eq!(rows, 100);
    assert_eq!(stored.len(), 100);
    let max = vectors
        .iter()
        .flatten()
        .fold(0f64, |max, v| max.max(f64::from(v.abs())));
    for (row, bytes) in stored {
        let expected = quantize(&vectors[row as usize - 1], 127.0 / max);
        assert_eq!(
            bytes,
            expected.iter().map(|v| *v as u8).collect::<Vec<_>>(),
            "row {row}"
        );
    }
    db.shutdown().await.unwrap();
    drop(temp);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn failure_keeps_the_old_space_and_an_explicit_run_resumes() {
    let vectors = clustered(100, 16);
    let f = fixture(vectors.clone(), vec![1.0; 16]).await;
    let source = f.source.id.clone();
    let trigger = source.clone();
    f.db.call(move |db| {
        db.execute_batch(&format!("CREATE TRIGGER refuse_copy BEFORE INSERT ON embedding_chunk WHEN NEW.vec_row_id=50 AND NEW.space_id<>'{trigger}' BEGIN SELECT RAISE(ABORT,'synthetic copy failure'); END;"))?;
        Ok(())
    }).await.unwrap();
    f.start().await;
    f.drain().await;
    let failed = f.record().await.unwrap();
    assert!(
        failed.error.as_ref().unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("synthetic copy failure"),
        "{failed:?}"
    );
    assert_eq!(failed.phase, COPY);
    assert_eq!(f.active().await.id, source);
    assert_eq!(
        f.rank(&f.source, &vectors[3], 1).await[0].node_id,
        "node-00003"
    );
    assert!(
        !f.service.shrink_unit().await.unwrap(),
        "a failure waits for an explicit run"
    );
    let status = f.service.status(Default::default()).await.unwrap();
    assert!(status.shrink.as_ref().unwrap().error.is_some());
    assert_eq!(
        f.service
            .shrink(IndexShrinkArgs {
                dry_run: true,
                ..Default::default()
            })
            .await
            .unwrap()["state"],
        "failed"
    );
    f.db.call(|db| {
        db.execute_batch("DROP TRIGGER refuse_copy")?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(
        f.service.shrink(Default::default()).await.unwrap()["state"],
        "resumed"
    );
    f.drain().await;
    assert!(f.record().await.is_none());
    let active = f.active().await;
    assert_ne!(active.id, source);
    assert_eq!(f.count(CHUNKS, &active.id).await, 100);
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn out_of_scale_embeddings_saturate_after_conversion() {
    let f = fixture(
        vec![unit_vector([0.6, 0.8]), unit_vector([0.8, 0.6])],
        vec![1.0, 0.0],
    )
    .await;
    f.start().await;
    f.drain().await;
    let active = f.active().await;
    assert_eq!(active.int8_scale, Some(127.0 / f64::from(0.8f32)));
    let (space, work) = (
        active.clone(),
        Work::pending(
            Witness {
                node_id: "node-00000".into(),
                revision: 0,
                body_hash: Some(fixture_body_hash()),
                raw: None,
            },
            "extra".into(),
            Segment {
                start: 0,
                end: 1,
                text: "x".into(),
            },
            "active",
            "explicit",
        ),
    );
    let table = active.table.clone();
    let stored: Vec<u8> =
        f.db.call(move |db| {
            let tx = db.transaction()?;
            queue_job(&tx, &space, &work)?;
            let job = job_id_for(&tx, &space, &work)?.unwrap();
            store::adopt_vector_tx(&tx, &space, &job, &work, &[1.0, -1.0])?;
            tx.commit()?;
            Ok(db.query_row(
                &format!("SELECT embedding FROM {table} WHERE rowid=3"),
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(stored, vec![127, (-127i8) as u8]);
    // A query past the scale clips the same way and still ranks.
    let hits = f.rank(&active, &[1.0, 0.0], 3).await;
    assert_eq!(hits.len(), 2);
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn exact_fallback_and_thread_filter_rank_int8() {
    // More than 4096 nearest chunks of one node force the exact path.
    let temp = tempfile::tempdir().unwrap();
    let db = DbWorker::open(temp.path().join("exact.sqlite"))
        .await
        .unwrap();
    let hits = db.call(|db| {
        let tx = db.transaction()?;
        tx.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread','/','/a','p','m','now');")?;
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash)VALUES('near','user','2026-11-07T00:00:00Z','{}',?1),('far','user','2026-11-07T00:00:00Z','{}',?1)", [fixture_body_hash()])?;
        tx.execute_batch("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('thread',0,'near'),('thread',1,'far');CREATE VIRTUAL TABLE shellboy_vec_00000000000000000000000000000001 USING vec0(embedding int8[2]);INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name,int8_scale)VALUES('s','p','m',2,'v','active','shellboy_vec_00000000000000000000000000000001',127.0);")?;
        let space = load_space(&tx, "s")?.unwrap();
        for i in 0..4101i64 {
            let (node, vector) = if i < 4100 { ("near", "[127,1]") } else { ("far", "[0,127]") };
            let watermark = json!({"witness":{"node_id":node,"revision":0,"body_hash":fixture_body_hash(),"raw":null}}).to_string();
            tx.execute("INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state,authorized_watermark)VALUES(?1,'s',?2,0,'canonical','body',?3,?3,'done',?4)", params![format!("j{i}"), node, i, watermark])?;
            tx.execute("INSERT INTO embedding_chunk(id,job_id,space_id,source_node_id,source_revision,span_start,span_end,content_hash,vec_row_id)VALUES(?1,?1,'s',?2,0,?3,?3,'body',?4)", params![format!("j{i}"), node, i, i + 1])?;
            tx.execute(&format!("INSERT INTO {}(rowid,embedding)VALUES(?1,vec_int8(?2))", space.table), params![i + 1, vector])?;
        }
        tx.commit()?;
        let query = space.encode_vector(&[1.0, 0.0]).map_err(|_| serde_error())?;
        let args = HistorySearchArgs { query: "q".into(), limit: 2, ..Default::default() };
        let hits = search::filtered_hits(db, &space, &query, &args).unwrap();
        // A Thread filter narrows the rowid IN set of the same int8 KNN.
        db.execute("DELETE FROM thread_path WHERE node_id='near'", [])?;
        let filtered = search::filtered_hits(db, &space, &query, &HistorySearchArgs { query: "q".into(), limit: 2, thread_id: Some("thread".into()), ..Default::default() }).unwrap();
        Ok((hits, filtered))
    }).await.unwrap();
    assert_eq!(
        hits.0
            .iter()
            .map(|h| h.node_id.as_str())
            .collect::<Vec<_>>(),
        ["near", "far"]
    );
    assert_eq!(hits.0[0].distance, 1.0);
    assert_eq!(hits.0[0].spans.len(), 4100, "exact path groups every span");
    assert!((hits.0[1].distance - (2.0f64 * 127.0 * 127.0).sqrt()).abs() < 1e-3);
    assert_eq!(
        hits.1
            .iter()
            .map(|h| h.node_id.as_str())
            .collect::<Vec<_>>(),
        ["far"]
    );
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn changes_during_conversion_are_never_lost() {
    let vectors = clustered(40, 8);
    let f = fixture(vectors.clone(), vec![1.0; 8]).await;
    f.start().await;
    // Finish the scale pass and the whole copy, stopping before the switch.
    while f.record().await.unwrap().cursor < 40 || f.record().await.unwrap().phase != COPY {
        assert!(f.service.shrink_unit().await.unwrap());
    }
    let source = f.source.clone();
    let added = unit_vector((0..8).map(|i| if i == 3 { 1.0 } else { 0.0 }));
    let adopted = added.clone();
    // Tombstone the newest source, then adopt another while conversion is in flight.
    let row: i64 = f.db.call(move |db| {
        let tx = db.transaction()?;
        tx.execute("UPDATE node SET payload_json=NULL,deleted_reason='collected',payload_revision=payload_revision+1 WHERE id='node-00039'", [])?;
        store::retire_index_source_tx(&tx, "node-00039", false).unwrap();
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash)VALUES('late','user','2026-11-07T00:00:00Z','{}',?1)", [fixture_body_hash()])?;
        tx.execute("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('thread',1000,'late')", [])?;
        let work = Work::pending(
            Witness { node_id: "late".into(), revision: 0, body_hash: Some(fixture_body_hash()), raw: None },
            "user".into(),
            Segment { start: 0, end: 1, text: "x".into() },
            "active",
            "explicit",
        );
        queue_job(&tx, &source, &work)?;
        let job = job_id_for(&tx, &source, &work)?.unwrap();
        store::adopt_vector_tx(&tx, &source, &job, &work, &adopted)?;
        let row = tx.query_row("SELECT vec_row_id FROM embedding_chunk WHERE source_node_id='late'", [], |r| r.get(0))?;
        tx.commit()?;
        Ok(row)
    }).await.unwrap();
    assert_eq!(row, 41, "new vector goes above the conversion cursor");
    let target = f.record().await.unwrap().target.unwrap();
    assert_eq!(f.count("SELECT count(*) FROM embedding_chunk WHERE space_id=?1 AND source_node_id='node-00039'", &target).await, 1, "source retirement retains the candidate vector");
    f.drain().await;
    let active = f.active().await;
    assert_eq!(active.id, target);
    assert_eq!(f.count(CHUNKS, &active.id).await, 41);
    let hits = f.rank(&active, &added, 1).await;
    assert_eq!(hits[0].node_id, "late");
    assert_eq!(
        f.rank(&active, &vectors[39], 40)
            .await
            .iter()
            .filter(|h| h.node_id == "node-00039")
            .count(),
        0
    );
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn unfinished_jobs_follow_the_switch_and_gc_waits_for_them() {
    let f = fixture(clustered(3, 4), vec![1.0; 4]).await;
    let source = f.source.id.clone();
    let seeded = source.clone();
    f.db.call(move |db| {
        for (id, state, span) in [("pending", "pending", 10), ("failed", "failed", 11), ("split", "split", 12), ("running", "running", 13)] {
            let watermark = json!({"witness":{"node_id":"node-00000","revision":0,"body_hash":fixture_body_hash(),"raw":null},"group":"active","authorization":"explicit"}).to_string();
            db.execute("INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state,authorized_watermark)VALUES(?1,?2,'node-00000',0,'canonical','body',?3,?3,?4,?5)", params![id, seeded, span, state, watermark])?;
            db.execute("INSERT INTO app_meta(key,value)VALUES(?1,'saved input')", [IndexKeys::input(id)])?;
        }
        Ok(())
    }).await.unwrap();
    f.start().await;
    f.drain().await;
    // A claim in flight may still add a vector: no switch until it settles.
    assert_eq!(f.active().await.id, source);
    assert_eq!(f.record().await.unwrap().phase, COPY);
    f.db.call(|db| {
        db.execute(
            "UPDATE embedding_job SET state='failed' WHERE id='running'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    // The switch happens, then GC must not collect the old space's unfinished jobs.
    assert!(f.service.shrink_unit().await.unwrap());
    assert_eq!(f.record().await.unwrap().phase, SWEEP);
    let active = f.active().await.id;
    assert_ne!(active, source);
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 0);
    assert!(f.space(&source).await.is_some());
    f.drain().await;
    assert!(f.record().await.is_none());
    let moved = f.count("SELECT count(*) FROM embedding_job WHERE space_id=?1 AND id IN ('pending','failed','split','running')", &active).await;
    assert_eq!(moved, 4);
    let inputs =
        f.db.call(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
                crate::storage::key_range("index.input"),
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(
        inputs, 4,
        "saved inputs stay valid; nothing is re-embedded by the move"
    );
    assert_eq!(
        f.db.call(collect_inactive_spaces).await.unwrap(),
        0,
        "automatic collection never takes a space with vectors"
    );
    f.service
        .remove_space(IndexRemoveArgs {
            space_id: source.clone(),
            dry_run: false,
        })
        .await
        .unwrap();
    assert_eq!(f.space(&source).await.unwrap().state, "removing");
    f.db.call(|db| {
        super::super::space_gc::collect_inactive_spaces(db)?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(f.space(&source).await.is_none());
    // Logical accounting follows one byte per element, and the old float bytes left.
    let (counter, oracle): (i64, i64) = f.db.call(|db| {
        let counter = db.query_row("SELECT logical_bytes FROM quota_counter WHERE category='logical.index'", [], |r| r.get(0))?;
        let oracle = db.query_row("SELECT (SELECT COALESCE(SUM(s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END)),0) FROM embedding_chunk c JOIN index_space s ON s.id=c.space_id)+(SELECT COALESCE(SUM(octet_length(value)),0) FROM app_meta WHERE key LIKE 'index.%')", [], |r| r.get(0))?;
        Ok((counter, oracle))
    }).await.unwrap();
    assert_eq!(counter, oracle);
    let status = f.service.status(Default::default()).await.unwrap();
    let space = status.spaces.iter().find(|s| s.space_id == active).unwrap();
    assert_eq!(space.vector_payload_bytes, Some(3 * 4));
    assert!(space.int8_scale.is_some());
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn paused_source_stays_paused_after_the_switch() {
    let f = fixture(clustered(3, 4), vec![1.0; 4]).await;
    let source = f.source.id.clone();
    f.db.call(move |db| {
        db.execute(
            "UPDATE index_space SET state='paused' WHERE id=?1",
            [source],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    f.start().await;
    f.drain().await;
    let active = f.active().await;
    assert!(active.int8_scale.is_some());
    assert_eq!(active.state, "paused");
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn cancel_refusals_and_a_later_space_choice_end_the_record() {
    let f = fixture(clustered(40, 4), vec![1.0; 4]).await;
    let dry = IndexShrinkArgs {
        dry_run: true,
        ..Default::default()
    };
    let cancel = IndexShrinkArgs {
        cancel: true,
        ..Default::default()
    };
    assert!(
        f.service.shrink(cancel.clone()).await.is_err(),
        "nothing to cancel"
    );
    assert!(
        f.service
            .shrink(IndexShrinkArgs {
                dry_run: true,
                cancel: true,
                ..Default::default()
            })
            .await
            .is_err()
    );
    // Cancel keeps the old space and retires the partial candidate.
    f.start().await;
    while f.record().await.unwrap().phase != COPY {
        assert!(f.service.shrink_unit().await.unwrap());
    }
    assert_eq!(
        f.service.shrink(Default::default()).await.unwrap()["state"],
        "running"
    );
    assert!(f.service.shrink_unit().await.unwrap());
    let target = f.record().await.unwrap().target.unwrap();
    assert_eq!(f.service.shrink(cancel).await.unwrap()["cancelled"], true);
    assert!(f.record().await.is_none());
    assert_eq!(f.active().await.id, f.source.id);
    assert_eq!(f.space(&target).await.unwrap().state, "discarded");
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 1);
    // A leftover rebuild marker, for example of a failed rebuild, never blocks it.
    f.db.call(|db| {
        db.execute(
            "INSERT INTO app_meta(key,value)VALUES('index.rebuild.p','g')",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(
        f.service.shrink(dry.clone()).await.unwrap()["state"],
        "ready"
    );
    // The source stops being active: the conversion abandons itself.
    f.start().await;
    let source = f.source.id.clone();
    f.db.call(move |db| {
        db.execute(
            "UPDATE index_space SET state='inactive' WHERE id=?1",
            [source],
        )?;
        db.execute("DELETE FROM app_meta WHERE key='index.active_space'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    f.drain().await;
    assert!(f.record().await.is_none());
    assert_eq!(
        f.service.shrink(dry.clone()).await.unwrap()["state"],
        "no_active_index"
    );
    assert!(f.service.shrink(Default::default()).await.is_err());
    f.db.shutdown().await.unwrap();
    // Already int8 and empty report instead of converting.
    let f = fixture(clustered(2, 4), vec![1.0; 4]).await;
    f.start().await;
    f.drain().await;
    assert_eq!(
        f.service.shrink(dry.clone()).await.unwrap()["state"],
        "already_int8"
    );
    assert!(f.service.shrink(Default::default()).await.is_err());
    f.db.shutdown().await.unwrap();
    let f = fixture(Vec::new(), vec![1.0; 2]).await;
    assert_eq!(f.service.shrink(dry).await.unwrap()["state"], "empty");
    assert!(f.service.shrink(Default::default()).await.is_err());
    f.db.shutdown().await.unwrap();
}

fn spare_input_job(db: &Connection, id: &str, space: &str, state: &str, span: i64) {
    let watermark = json!({"witness":{"node_id":"node-00000","revision":0,"body_hash":fixture_body_hash(),"raw":null},"group":"active","authorization":"explicit"}).to_string();
    db.execute("INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state,authorized_watermark)VALUES(?1,?2,'node-00000',0,'canonical','body',?3,?3,?4,?5)", params![id, space, span, state, watermark]).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO app_meta(key,value)VALUES(?1,'saved input')",
        [IndexKeys::input(id)],
    )
    .unwrap();
}

async fn logical_total(db: &DbWorker) -> u64 {
    db.call(|db| Ok(db.query_row("SELECT SUM(logical_bytes) FROM quota_counter WHERE category IN ('logical.history','logical.raw','logical.managed','logical.index')", [], |r| r.get::<_, i64>(0))?))
        .await
        .unwrap() as u64
}

/// A maintenance operation must not stop conversations: crossing the cap rolls
/// its page back, saves only its own failure, and pauses or discards nothing.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn reaching_the_logical_cap_fails_only_the_conversion() {
    let f = fixture(clustered(100, 64), vec![1.0; 64]).await;
    let source = f.source.id.clone();
    let seeded = source.clone();
    f.db.call(move |db| {
        spare_input_job(db, "kept", &seeded, "failed", 50);
        Ok(())
    })
    .await
    .unwrap();
    let before = logical_total(&f.db).await;
    // Room for the first page and the metadata, not for the whole conversion.
    let mut limited = (*f.config).clone();
    // Passes the preflight on vector bytes; the previews and metadata cross it.
    limited.limits.data_max_bytes = before + 7_000;
    limited.limits.data_warning_bytes = before + 7_000;
    let limited = Arc::new(limited);
    let service = IndexService::new(f.db.clone(), limited.clone());
    service.shrink(Default::default()).await.unwrap();
    while service.shrink_unit().await.unwrap() {
        // Every committed unit stays under the limit, not only the final state.
        let total = logical_total(&f.db).await;
        assert!(total < limited.limits.data_max_bytes, "{total}");
    }
    let failed = f.record().await.unwrap();
    assert_eq!(failed.error.as_ref().unwrap()["code"], "storage_limit");
    assert_eq!(failed.target, None, "the partial candidate was given back");
    assert_eq!(f.active().await.id, source);
    let collected = f.db.call(collect_inactive_spaces).await.unwrap();
    assert_eq!(collected, 1, "a partial candidate existed and was retired");
    let after = logical_total(&f.db).await;
    assert!(after < limited.limits.data_max_bytes, "{after}");
    let check = limited.clone();
    let (pauses, job, input, capacity) = f.db.call(move |db| {
        Ok((
            db.query_row("SELECT count(*) FROM app_meta WHERE key>='index.pause.' AND key<'index.pause/'", [], |r| r.get::<_, i64>(0))?,
            db.query_row("SELECT count(*) FROM embedding_job WHERE id='kept'", [], |r| r.get::<_, i64>(0))?,
            meta(db, &IndexKeys::input("kept"))?.is_some(),
            crate::gc::require_capacity_tx(db, &check).is_ok(),
        ))
    }).await.unwrap();
    assert_eq!((pauses, job, input, capacity), (0, 1, true, true));
    // The real worker round leaves all of that as it is.
    service.process_one(CancellationToken::new()).await.unwrap();
    let pauses =
        f.db.call(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM app_meta WHERE key>='index.pause.' AND key<'index.pause/'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(pauses, 0);
    assert_eq!(
        f.count(
            "SELECT count(*) FROM embedding_job WHERE space_id=?1 AND id='kept'",
            &source
        )
        .await,
        1
    );
    // A resume checks the room too: with too little it changes nothing.
    let mut tighter = (*f.config).clone();
    tighter.limits.data_warning_bytes = before + 100;
    let resumed = IndexService::new(f.db.clone(), Arc::new(tighter))
        .shrink(Default::default())
        .await
        .unwrap_err();
    assert!(
        resumed.message.contains("data_warning_bytes"),
        "{resumed:?}"
    );
    assert!(f.record().await.unwrap().error.is_some());
    // With room again, an explicit run starts over and completes.
    assert_eq!(
        f.service.shrink(Default::default()).await.unwrap()["state"],
        "resumed"
    );
    f.drain().await;
    assert_ne!(f.active().await.id, source);
    assert_eq!(f.count(CHUNKS, &f.active().await.id).await, 100);
    f.db.shutdown().await.unwrap();
}

/// Free disk space bounds a conversion like the logical level does: refused at
/// start, failed (not paused) mid-run, candidate given back, resumable.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn low_free_disk_refuses_and_fails_only_the_conversion() {
    let f = fixture(clustered(40, 8), vec![1.0; 8]).await;
    let source = f.source.id.clone();
    let mut config = (*f.config).clone();
    config.limits.disk_free_min_bytes = 1000;
    let service = IndexService::new(f.db.clone(), Arc::new(config.clone()));
    let dir = f.temp.path();
    // 40 vectors x 8 bytes added: 1_200 free would leave 880 < 1_000.
    crate::gc::force_free_for_test(dir, Some(1_200));
    let dry = IndexShrinkArgs {
        dry_run: true,
        ..Default::default()
    };
    let preview = service.shrink(dry).await.unwrap();
    assert_eq!(preview["state"], "low_disk");
    assert_eq!(preview["filesystem_free_bytes"], 1_200);
    let message = preview["low_disk"].as_str().unwrap();
    assert!(message.contains("disk_free_min_bytes") && message.contains("index remove"));
    assert!(service.shrink(Default::default()).await.is_err());
    assert!(f.record().await.is_none(), "nothing changed");
    // Unknown free space does not refuse.
    crate::gc::force_free_for_test(dir, None);
    let dry = IndexShrinkArgs {
        dry_run: true,
        ..Default::default()
    };
    assert_eq!(service.shrink(dry).await.unwrap()["state"], "ready");
    // Room at start, then the disk fills while converting.
    crate::gc::force_free_for_test(dir, Some(1_000_000));
    service.shrink(Default::default()).await.unwrap();
    crate::gc::force_free_for_test(dir, Some(500));
    while service.shrink_unit().await.unwrap() {}
    let failed = f.record().await.unwrap();
    assert_eq!(failed.error.as_ref().unwrap()["code"], "storage_limit");
    assert!(
        failed.error.as_ref().unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("free disk space")
    );
    assert_eq!(failed.target, None, "the partial candidate was given back");
    assert_eq!(f.active().await.id, source);
    let pauses =
        f.db.call(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM app_meta WHERE key>='index.pause.' AND key<'index.pause/'",
                [],
                |r| r.get::<_, i64>(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(pauses, 0);
    // A resume with the disk still short changes nothing; with room it completes.
    assert!(service.shrink(Default::default()).await.is_err());
    assert!(f.record().await.unwrap().error.is_some());
    crate::gc::force_free_for_test(dir, Some(1_000_000));
    assert_eq!(
        service.shrink(Default::default()).await.unwrap()["state"],
        "resumed"
    );
    while service.shrink_unit().await.unwrap() {}
    assert_ne!(f.active().await.id, source);
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn a_failed_run_is_released_when_the_source_stops_being_active() {
    let f = fixture(clustered(40, 8), vec![1.0; 8]).await;
    let source = f.source.id.clone();
    let trigger = source.clone();
    f.db.call(move |db| {
        db.execute_batch(&format!("CREATE TRIGGER refuse_copy BEFORE INSERT ON embedding_chunk WHEN NEW.vec_row_id=35 AND NEW.space_id<>'{trigger}' BEGIN SELECT RAISE(ABORT,'synthetic'); END;"))?;
        Ok(())
    }).await.unwrap();
    f.start().await;
    f.drain().await;
    let failed = f.record().await.unwrap();
    assert!(failed.error.is_some());
    let target = failed.target.unwrap();
    assert!(
        !f.service.shrink_unit().await.unwrap(),
        "still waiting for a choice"
    );
    // A rebuild candidate activates: source inactive, another space active.
    let moved = source.clone();
    f.db.call(move |db| {
        db.execute(
            "UPDATE index_space SET state='inactive' WHERE id=?1",
            [moved],
        )?;
        db.execute("DELETE FROM app_meta WHERE key='index.active_space'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(f.service.shrink_unit().await.unwrap());
    assert!(f.record().await.is_none());
    assert_eq!(f.space(&target).await.unwrap().state, "discarded");
    assert_eq!(
        f.db.call(collect_inactive_spaces).await.unwrap(),
        1,
        "the partial candidate; the source holds paid vectors and stays"
    );
    assert!(f.space(&source).await.is_some());
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn sweep_drops_a_job_the_new_space_already_holds_and_survives_cancel_and_reopen() {
    let f = fixture(clustered(3, 4), vec![1.0; 4]).await;
    let source = f.source.id.clone();
    let seeded = source.clone();
    f.db.call(move |db| {
        spare_input_job(db, "duplicate", &seeded, "pending", 60);
        spare_input_job(db, "moved", &seeded, "failed", 61);
        Ok(())
    })
    .await
    .unwrap();
    f.start().await;
    while f.record().await.unwrap().phase != SWEEP {
        assert!(f.service.shrink_unit().await.unwrap());
    }
    let target = f.active().await.id;
    // The new space queued the same segment between the switch and the sweep.
    let queued = target.clone();
    f.db.call(move |db| {
        spare_input_job(db, "newer", &queued, "pending", 60);
        Ok(())
    })
    .await
    .unwrap();
    assert!(
        f.service
            .shrink(IndexShrinkArgs {
                cancel: true,
                ..Default::default()
            })
            .await
            .is_err()
    );
    let Fixture {
        temp, db, config, ..
    } = f;
    let path = db.path().to_path_buf();
    db.shutdown().await.unwrap();
    let db = DbWorker::open(path).await.unwrap();
    let service = IndexService::new(db.clone(), config);
    while service.shrink_unit().await.unwrap() {}
    let (ids, input): (Vec<String>, bool) = db.call(move |db| {
        let mut q = db.prepare("SELECT id FROM embedding_job WHERE space_id=?1 AND id IN ('duplicate','moved','newer') ORDER BY id")?;
        let ids = q.query_map([&target], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok((ids, meta(db, &IndexKeys::input("duplicate"))?.is_some()))
    }).await.unwrap();
    assert_eq!(ids, ["moved", "newer"]);
    assert!(!input, "the dropped job's input goes with it");
    assert_eq!(
        db.call(|db| read_record(&*db))
            .await
            .unwrap()
            .map(|r| r.phase),
        None
    );
    db.shutdown().await.unwrap();
    drop(temp);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn resume_during_the_scale_pass_keeps_its_maximum() {
    let mut vectors = clustered(100, 16);
    vectors[3] = unit_vector((0..16).map(|i| if i == 0 { 1.0 } else { 0.0 }));
    let f = fixture(vectors, vec![1.0; 16]).await;
    f.start().await;
    assert!(f.service.shrink_unit().await.unwrap());
    let saved = f.record().await.unwrap();
    assert_eq!((saved.phase.as_str(), saved.max_abs), (SCALE, 1.0));
    let Fixture {
        temp, db, config, ..
    } = f;
    let path = db.path().to_path_buf();
    db.shutdown().await.unwrap();
    let db = DbWorker::open(path).await.unwrap();
    let service = IndexService::new(db.clone(), config);
    while service.shrink_unit().await.unwrap() {}
    let scale = db
        .call(|db| {
            let id = meta(db, IndexKeys::ACTIVE_SPACE)?.unwrap();
            Ok(load_space(db, &id)?.unwrap().int8_scale)
        })
        .await
        .unwrap();
    assert_eq!(scale, Some(127.0));
    db.shutdown().await.unwrap();
    drop(temp);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn history_backed_rag_ranks_an_int8_space() {
    let vectors = clustered(20, 8);
    let f = fixture(vectors.clone(), vec![1.0; 8]).await;
    f.start().await;
    f.drain().await;
    let query = vectors[5].clone();
    let hits =
        f.db.call(move |db| {
            let descriptor = rag_space(db).unwrap().unwrap();
            Ok(rag_hits(db, &descriptor, &query, 1, None).unwrap())
        })
        .await
        .unwrap();
    assert_eq!(hits[0].node_id, "node-00005");
    assert_eq!(hits[0].distance, 0.0);
    f.db.shutdown().await.unwrap();
}

/// Past the step budget with a foreground request waiting, a unit rolls back and
/// is deferred. That interruption is not a failure and must save no error.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_interrupt_saves_no_error_and_the_unit_runs_again() {
    let f = fixture(clustered(10, 4), vec![1.0; 4]).await;
    f.start().await;
    while f.record().await.unwrap().phase != COPY {
        assert!(f.service.shrink_unit().await.unwrap());
    }
    let source = f.source.id.clone();
    // Far more VM steps than the budget in the first copied row.
    f.db.call(move |db| {
        db.execute_batch(&format!("CREATE TRIGGER slow_copy BEFORE INSERT ON embedding_chunk WHEN NEW.space_id<>'{source}' BEGIN SELECT (WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<3000000) SELECT count(*) FROM n); END;"))?;
        Ok(())
    }).await.unwrap();
    let service = f.service.clone();
    let unit = tokio::spawn(async move { service.shrink_unit().await.unwrap() });
    // This foreground request waits behind the running unit.
    while !unit.is_finished() {
        f.db.call(|_| Ok(())).await.unwrap();
    }
    assert!(unit.await.unwrap(), "deferred units come back");
    let record = f.record().await.unwrap();
    assert!(record.error.is_none(), "{record:?}");
    assert_eq!(record.cursor, 0, "the page was rolled back");
    f.db.call(|db| {
        db.execute_batch("DROP TRIGGER slow_copy")?;
        Ok(())
    })
    .await
    .unwrap();
    f.drain().await;
    assert_eq!(f.count(CHUNKS, &f.active().await.id).await, 10);
    f.db.shutdown().await.unwrap();
    assert!(
        f.db.take_background_steps()
            .iter()
            .any(|s| s.0.contains("shrink") && s.2),
        "the interruption really happened"
    );
}

/// The real path: `Control` dispatches the command and the started workers convert.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_dispatch_and_started_workers_convert_without_any_api_call() {
    use crate::protocol::{Command, Request};
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = embedding_server(vec![1.0; 8]).await;
    let config_path = root.path().join("config.toml");
    std::fs::write(&config_path, format!(
        "default_connection=\"fixture\"\ndefault_model=\"synthetic\"\n[connections.fixture]\nbase_url={url:?}\n[embedding]\nconnection=\"fixture\"\nmodel=\"synthetic\"\n"
    )).unwrap();
    let owner = crate::app::DataOwner::start(
        Some(config_path),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let config = owner.loaded.config.clone();
    let source = owner.db.call(move |db| {
        let tx = db.transaction()?;
        let identity = identity::EmbeddingIdentity::configured(&config, identity::profile_key(&config).unwrap());
        let space = store::ensure_space(&tx, &identity, "active", 8)?;
        tx.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('thread','/','/a','fixture','synthetic','now');")?;
        seed_rows(&tx, &space, 0, &clustered(100, 8));
        tx.commit()?;
        Ok(space)
    }).await.unwrap();
    let control = crate::control::Control::new(&owner, root.path().into());
    control.start().await.unwrap();
    let send = |n: &'static str, command: Command| {
        let control = control.clone();
        let id = format!("{}:{n}", owner.operation_epoch.current());
        async move { control.request(Request::new(id, command)).await }
    };
    let preview = send(
        "preview",
        Command::IndexShrink(IndexShrinkArgs {
            dry_run: true,
            ..Default::default()
        }),
    )
    .await;
    assert!(preview.ok, "{:?}", preview.error);
    let clock = control.index.change_clock.get().unwrap();
    let mut seen = 0;
    clock.take_mark(crate::control::ChangeMark::Index, &mut seen);
    let started = send("start", Command::IndexShrink(Default::default())).await;
    assert!(started.ok, "{:?}", started.error);
    let reader = owner.db.clone();
    let source_id = source.id.clone();
    crate::test_watchdog::watchdog("started index workers publish committed shrink", async {
        loop {
            let id = source_id.clone();
            let done = reader
                .call(move |db| {
                    Ok(read_record(&*db)?.is_none()
                        && meta(db, IndexKeys::ACTIVE_SPACE)?.as_deref() != Some(id.as_str()))
                })
                .await
                .unwrap();
            if done {
                break;
            }
            clock.await_index_mark(&mut seen).await;
        }
    })
    .await
    .unwrap();
    let status = send("status", Command::IndexStatus(Default::default())).await;
    assert!(status.ok, "{:?}", status.error);
    let value = status.result.unwrap();
    assert!(value.get("shrink").is_none(), "{value}");
    let selected = value["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["selected"] == true)
        .unwrap();
    assert!(selected["int8_scale"].as_f64().unwrap() > 0.0);
    assert_eq!(selected["segments"], 100);
    assert_eq!(selected["vector_payload_bytes"], 800);
    assert_eq!(requests.load(Ordering::SeqCst), 0, "no embedding API call");
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn shrink_never_removes_a_space_and_remove_does_only_what_it_previews() {
    let f = fixture(clustered(40, 8), vec![1.0; 8]).await;
    let source = f.source.id.clone();
    f.start().await;
    f.drain().await;
    let active = f.active().await;
    assert_ne!(active.id, source);
    // Maintenance and `storage collect` both end in this routine.
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 0);
    assert_eq!(f.space(&source).await.unwrap().state, "inactive");
    assert_eq!(f.count(CHUNKS, &source).await, 40);
    let status = f.service.status(Default::default()).await.unwrap();
    assert_eq!(status.retained_vector_payload_bytes, Some(40 * 8 * 4));
    let old = status.spaces.iter().find(|s| s.space_id == source).unwrap();
    assert_eq!(
        old.retained_remove_with.as_deref(),
        Some(format!("shellboy index remove --space {source} --dry-run").as_str())
    );
    let dry = IndexShrinkArgs {
        dry_run: true,
        ..Default::default()
    };
    let preview = f.service.shrink(dry).await.unwrap();
    assert_eq!(preview["retained_source"]["space_id"], source.as_str());
    assert_eq!(
        preview["retained_source"]["vector_payload_bytes"],
        40 * 8 * 4
    );
    // Refused for the active index and unknown IDs; a dry run changes nothing.
    let remove = |space_id: &str, dry_run| IndexRemoveArgs {
        space_id: space_id.to_owned(),
        dry_run,
    };
    assert!(
        f.service
            .remove_space(remove(&active.id, false))
            .await
            .is_err()
    );
    assert!(
        f.service
            .remove_space(remove("missing", true))
            .await
            .is_err()
    );
    let blocked = f
        .service
        .remove_space(remove(&active.id, true))
        .await
        .unwrap();
    assert_eq!(blocked["removable"], false);
    let preview = f.service.remove_space(remove(&source, true)).await.unwrap();
    assert_eq!(preview["removable"], true);
    assert_eq!(preview["model"], "synthetic");
    assert_eq!(preview["dimension"], 8);
    assert_eq!(preview["element_type"], "float32");
    assert_eq!(preview["segments"], 40);
    assert_eq!(preview["partial"], false);
    assert_eq!(preview["unfinished_jobs_deleted"], 0);
    assert_eq!(preview["vector_payload_bytes_freed"], 40 * 8 * 4);
    assert!(
        preview["effects"]
            .as_str()
            .unwrap()
            .contains("paid embedding")
    );
    assert_eq!(f.count(CHUNKS, &source).await, 40);
    let snapshot = |db: &DbWorker| {
        let db = db.clone();
        async move {
            db.call(|db| {
                Ok(db.query_row("SELECT (SELECT count(*) FROM node),(SELECT count(*) FROM thread_path),(SELECT count(*) FROM index_space),(SELECT count(*) FROM embedding_chunk),(SELECT logical_bytes FROM quota_counter WHERE category='logical.index')", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))?)
            }).await.unwrap()
        }
    };
    let before = snapshot(&f.db).await;
    let removed = f
        .service
        .remove_space(remove(&source, false))
        .await
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert_eq!(removed["reclaim_pending"], true);
    assert_eq!(removed["vector_payload_bytes_freed"], 0);
    assert!(removed["vector_payload_bytes_pending"].is_null());
    assert!(!removed["counts_exact"].as_bool().unwrap());
    assert_eq!(f.space(&source).await.unwrap().state, "removing");
    assert!(f.service.select_space(&source).await.is_err());
    f.db.call(|db| {
        super::super::space_gc::collect_inactive_spaces(db)?;
        Ok(())
    })
    .await
    .unwrap();
    let after = snapshot(&f.db).await;
    assert_eq!(
        (after.0, after.1),
        (before.0, before.1),
        "history untouched"
    );
    assert_eq!(after.2, before.2 - 1, "exactly the named space");
    assert_eq!(after.3, before.3 - 40);
    assert!(before.4 - after.4 >= 40 * 8 * 4);
    assert_eq!(f.active().await.id, active.id);
    assert_eq!(f.count(CHUNKS, &active.id).await, 40);
    let status = f.service.status(Default::default()).await.unwrap();
    assert_eq!(status.retained_vector_payload_bytes, None);
    // Without its source there is nothing to go back to.
    let revert = IndexShrinkArgs {
        revert: true,
        requeue: Some(IndexRequeue::Automatic),
        ..Default::default()
    };
    assert!(f.service.shrink(revert).await.is_err());
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn low_room_refuses_before_any_change() {
    let f = fixture(clustered(40, 8), vec![1.0; 8]).await;
    let logical = logical_total(&f.db).await;
    let mut tight = (*f.config).clone();
    tight.limits.data_warning_bytes = logical + 8;
    let service = IndexService::new(f.db.clone(), Arc::new(tight));
    let dry = IndexShrinkArgs {
        dry_run: true,
        ..Default::default()
    };
    let preview = service.shrink(dry).await.unwrap();
    assert_eq!(preview["state"], "low_room");
    assert!(
        preview["low_room"]
            .as_str()
            .unwrap()
            .contains("data_warning_bytes")
    );
    assert_eq!(preview["added_vector_payload_bytes"], 40 * 8);
    assert!(service.shrink(Default::default()).await.is_err());
    assert!(f.record().await.is_none());
    f.db.shutdown().await.unwrap();
}

/// Paid vectors stay after a rebuild too: only `index remove` deletes them.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn rebuild_activation_and_a_maintenance_pass_keep_the_old_vectors() {
    let f = fixture(clustered(12, 4), vec![1.0; 4]).await;
    let old = f.source.id.clone();
    let config = f.config.clone();
    let vectors = clustered(5, 4);
    let new =
        f.db.call(move |db| {
            let tx = db.transaction()?;
            let profile = identity::profile_key(&config).unwrap();
            let keys = IndexKeys::new(&profile);
            set_meta(&tx, &keys.rebuild(), "rebuild-x")?;
            let identity = identity::EmbeddingIdentity::configured(&config, profile.clone());
            let space = store::ensure_space(&tx, &identity, "rebuild-x", 4)?;
            seed_rows(&tx, &space, 1000, &vectors);
            assert!(maybe_activate_candidate(&tx, keys, "rebuild-x")?);
            tx.commit()?;
            Ok(space.id)
        })
        .await
        .unwrap();
    assert_eq!(f.active().await.id, new);
    assert_eq!(f.space(&old).await.unwrap().state, "inactive");
    let attachments = Arc::new(crate::attachments::AttachmentService::new(
        f.db.clone(),
        &f.config,
        f.temp.path().into(),
        "fixture".into(),
    ));
    let gc = crate::gc::GcService::new(
        f.db.clone(),
        f.config.clone(),
        f.temp.path().into(),
        attachments,
    );
    let mut pass = crate::maintenance::WorkSet::default();
    pass.insert(crate::maintenance::Work::InactiveSpaces);
    let report = gc.collect_kinds(pass, chrono::Utc::now()).await.unwrap();
    assert_eq!(report.inactive_index_spaces_collected, 0);
    // `storage collect --category index` does not name a space, so it keeps it too.
    let report = gc
        .collect(crate::protocol::StorageCategory::Index, chrono::Utc::now())
        .await
        .unwrap();
    assert_eq!(report.inactive_index_spaces_collected, 0);
    assert_eq!(f.count(CHUNKS, &old).await, 12);
    let status = f.service.status(Default::default()).await.unwrap();
    assert_eq!(status.retained_vector_payload_bytes, Some(12 * 4 * 4));
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn revert_switches_back_requeues_what_is_missing_and_removes_nothing() {
    let f = fixture(clustered(10, 4), vec![1.0; 4]).await;
    let float = f.source.id.clone();
    let seeded = float.clone();
    f.db.call(move |db| {
        spare_input_job(db, "moved", &seeded, "failed", 70);
        Ok(())
    })
    .await
    .unwrap();
    let revert = IndexShrinkArgs {
        revert: true,
        requeue: Some(IndexRequeue::Automatic),
        ..Default::default()
    };
    let dry = IndexShrinkArgs {
        revert: true,
        dry_run: true,
        ..Default::default()
    };
    assert_eq!(
        f.service.shrink(dry.clone()).await.unwrap()["state"],
        "no_retained_source"
    );
    assert!(f.service.shrink(revert.clone()).await.is_err());
    f.start().await;
    f.drain().await;
    let int8 = f.active().await;
    assert!(int8.int8_scale.is_some());
    assert_eq!(
        f.count(
            "SELECT count(*) FROM embedding_job WHERE space_id=?1 AND id='moved'",
            &int8.id
        )
        .await,
        1
    );
    // Indexed after the switch, so only the int8 space has it.
    let space = int8.clone();
    f.db.call(move |db| {
        let tx = db.transaction()?;
        tx.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash)VALUES('late','user','2026-11-07T00:00:00Z','{}',?1)", [fixture_body_hash()])?;
        tx.execute("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('thread',1000,'late')", [])?;
        let work = Work::pending(
            Witness { node_id: "late".into(), revision: 0, body_hash: Some(fixture_body_hash()), raw: None },
            "user".into(),
            Segment { start: 0, end: 1, text: "x".into() },
            "active",
            "explicit",
        );
        queue_job(&tx, &space, &work)?;
        let job = job_id_for(&tx, &space, &work)?.unwrap();
        store::adopt_vector_tx(&tx, &space, &job, &work, &[0.5, 0.5, 0.5, 0.5])?;
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let preview = f.service.shrink(dry.clone()).await.unwrap();
    assert_eq!(preview["state"], "ready");
    assert_eq!(preview["target"]["space_id"], float.as_str());
    assert_eq!(preview["missing_segments"], 1);
    assert_eq!(preview["missing_sources"], 1);
    assert_eq!(f.active().await.id, int8.id, "a dry run changes nothing");
    let started = f.service.shrink(revert.clone()).await.unwrap();
    assert_eq!(started["state"], "reverting");
    assert_eq!(started["missing_segments"], 1);
    assert_eq!(started["requeue"], "automatic");
    f.drain().await;
    assert!(f.record().await.is_none());
    let active = f.active().await;
    assert_eq!(
        (active.id.as_str(), active.state.as_str()),
        (float.as_str(), "active")
    );
    // Neither space lost anything, and the int8 one is retained as well.
    assert_eq!(f.count(CHUNKS, &float).await, 10);
    assert_eq!(f.count(CHUNKS, &int8.id).await, 11);
    assert_eq!(f.space(&int8.id).await.unwrap().state, "inactive");
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 0);
    // Unfinished work came back, and the missing source waits in normal admission.
    assert_eq!(
        f.count(
            "SELECT count(*) FROM embedding_job WHERE space_id=?1 AND id='moved'",
            &float
        )
        .await,
        1
    );
    let config = f.config.clone();
    let queued =
        f.db.call(move |db| {
            let profile = identity::profile_key(&config).unwrap();
            meta(db, &IndexKeys::new(&profile).auto("late"))
        })
        .await
        .unwrap();
    assert!(queued.unwrap().contains("pending"));
    assert_eq!(
        f.requests.load(Ordering::SeqCst),
        0,
        "the revert itself spends nothing"
    );
    assert_eq!(
        f.service.shrink(dry).await.unwrap()["state"],
        "no_retained_source"
    );
    // It can be converted again; the first int8 space still stays.
    f.start().await;
    f.drain().await;
    assert!(f.active().await.int8_scale.is_some());
    assert_ne!(f.active().await.id, int8.id);
    assert!(f.space(&int8.id).await.is_some());
    assert!(f.space(&float).await.is_some());
    f.db.shutdown().await.unwrap();
}

/// A superseded rebuild candidate holds paid vectors: kept, marked partial, never
/// selectable. One without vectors holds nothing and goes.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn a_second_rebuild_keeps_the_paid_vectors_of_the_replaced_candidate() {
    let f = fixture(clustered(6, 4), vec![1.0; 4]).await;
    let config = f.config.clone();
    let vectors = clustered(5, 4);
    let candidate =
        f.db.call(move |db| {
            let tx = db.transaction()?;
            let profile = identity::profile_key(&config).unwrap();
            set_meta(&tx, &IndexKeys::new(&profile).rebuild(), "rebuild-first")?;
            let identity = identity::EmbeddingIdentity::configured(&config, profile.clone());
            let space = store::ensure_space(&tx, &identity, "rebuild-first", 4)?;
            seed_rows(&tx, &space, 1000, &vectors);
            tx.commit()?;
            Ok(space.id)
        })
        .await
        .unwrap();
    f.service
        .rebuild(IndexArgs {
            scope: Some(IndexScope::All),
            ..Default::default()
        })
        .await
        .unwrap();
    let replaced = f.space(&candidate).await.unwrap();
    assert_eq!(replaced.state, "inactive");
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 0);
    assert_eq!(f.count(CHUNKS, &candidate).await, 5, "paid vectors stay");
    assert!(
        f.service
            .select_space(&candidate)
            .await
            .unwrap_err()
            .message
            .contains("Incomplete")
    );
    let status = f.service.status(Default::default()).await.unwrap();
    let listed = status
        .spaces
        .iter()
        .find(|s| s.space_id == candidate)
        .unwrap();
    assert_eq!(listed.partial, Some(true));
    assert!(listed.retained_remove_with.is_some());
    let remove = |dry_run| IndexRemoveArgs {
        space_id: candidate.clone(),
        dry_run,
    };
    let preview = f.service.remove_space(remove(true)).await.unwrap();
    assert_eq!(preview["partial"], true);
    let result = f.service.remove_space(remove(false)).await.unwrap();
    assert_eq!(result["reclaim_pending"], true);
    f.db.call(|db| {
        super::super::space_gc::collect_inactive_spaces(db)?;
        Ok(())
    })
    .await
    .unwrap();
    let marker = IndexKeys::partial(&candidate);
    assert!(
        f.db.call(move |db| meta(db, &marker))
            .await
            .unwrap()
            .is_none()
    );
    // Now the running rebuild is replaced before it has any vector.
    let empty =
        f.db.call(|db| {
            let mut q = db.prepare("SELECT id FROM index_space WHERE state='candidate'")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    assert!(empty.is_empty(), "no candidate exists until a first vector");
    let config = f.config.clone();
    let first =
        f.db.call(move |db| {
            let tx = db.transaction()?;
            let profile = identity::profile_key(&config).unwrap();
            let group = meta(&tx, &IndexKeys::new(&profile).rebuild())?.unwrap();
            let identity = identity::EmbeddingIdentity::configured(&config, profile);
            let space = store::ensure_space(&tx, &identity, &group, 4)?;
            tx.commit()?;
            Ok(space.id)
        })
        .await
        .unwrap();
    f.service
        .rebuild(IndexArgs {
            scope: Some(IndexScope::All),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 1);
    assert!(f.space(&first).await.is_none());
    f.db.shutdown().await.unwrap();
}

/// A revert with automatic indexing off or paused queues nothing: pending
/// admissions would block a later rebuild and spend when the switch is turned on.
#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn revert_queues_nothing_when_automatic_indexing_is_off_or_paused() {
    for paused in [false, true] {
        let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
        f.start().await;
        f.drain().await;
        let int8 = f.active().await;
        let space = int8.clone();
        f.db.call(move |db| {
            let tx = db.transaction()?;
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json,body_hash)VALUES('late','user','2026-11-07T00:00:00Z','{}',?1)", [fixture_body_hash()])?;
            let work = Work::pending(
                Witness { node_id: "late".into(), revision: 0, body_hash: Some(fixture_body_hash()), raw: None },
                "user".into(),
                Segment { start: 0, end: 1, text: "x".into() },
                "active",
                "explicit",
            );
            queue_job(&tx, &space, &work)?;
            let job = job_id_for(&tx, &space, &work)?.unwrap();
            store::adopt_vector_tx(&tx, &space, &job, &work, &[0.5, 0.5, 0.5, 0.5])?;
            tx.commit()?;
            Ok(())
        }).await.unwrap();
        let mut changed = (*f.config).clone();
        let expected = if paused {
            let profile = identity::profile_key(&f.config).unwrap();
            f.db.call(move |db| {
                db.execute(
                    "INSERT INTO app_meta(key,value)VALUES(?1,'{}')",
                    [IndexKeys::new(&profile).pause()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
            "paused"
        } else {
            changed.indexing.auto_history = false;
            "auto_history_off"
        };
        let service = IndexService::new(f.db.clone(), Arc::new(changed));
        let dry = IndexShrinkArgs {
            revert: true,
            dry_run: true,
            ..Default::default()
        };
        let preview = service.shrink(dry).await.unwrap();
        assert_eq!(preview["requeue"], expected);
        assert_eq!(preview["missing_sources"], 1);
        assert!(
            preview["effects"]
                .as_str()
                .unwrap()
                .contains("index backfill")
        );
        let started = service
            .shrink(IndexShrinkArgs {
                revert: true,
                requeue: IndexRequeue::parse(expected),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(started["requeue"], expected);
        while service.shrink_unit().await.unwrap() {}
        assert_eq!(f.active().await.id, f.source.id);
        let admissions =
            f.db.call(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM app_meta WHERE key>='index.auto.' AND key<'index.auto/'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(admissions, 0);
        assert_eq!(f.requests.load(Ordering::SeqCst), 0);
        f.db.shutdown().await.unwrap();
    }
}

fn revert_with(requeue: Option<IndexRequeue>) -> IndexShrinkArgs {
    IndexShrinkArgs {
        revert: true,
        requeue,
        ..Default::default()
    }
}

async fn set_revert_paused(db: &DbWorker, config: &Config, paused: bool) {
    let key = IndexKeys::new(&identity::profile_key(config).unwrap()).pause();
    db.call(move |db| {
        if paused {
            db.execute("INSERT INTO app_meta(key,value) VALUES(?1,'{}')", [key])?;
        } else {
            db.execute("DELETE FROM app_meta WHERE key=?1", [key])?;
        }
        Ok(())
    })
    .await
    .unwrap();
}

async fn requeued_sources(db: &DbWorker, config: &Config) -> i64 {
    let range = IndexKeys::new(&identity::profile_key(config).unwrap()).auto_range();
    db.call(move |db| {
        Ok(db.query_row(
            "SELECT count(*) FROM app_meta WHERE key>=?1 AND key<?2",
            range,
            |r| r.get(0),
        )?)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn revert_requires_review_of_current_policy_before_recording_it() {
    let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
    f.start().await;
    f.drain().await;
    let error = f.service.shrink(revert_with(None)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(f.record().await.is_none());
    let error = f
        .service
        .shrink(revert_with(Some(IndexRequeue::Paused)))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::OperationConflict);
    let details = error.details.unwrap();
    assert_eq!(details["current"], "automatic");
    assert_eq!(details["request_may_have_been_applied"], false);
    assert!(f.record().await.is_none());
    f.db.shutdown().await.unwrap();
}

#[tokio::test]
async fn revert_retains_its_agreement_across_restart_and_honors_pause_before_switch() {
    for (reviewed, paused_at_switch, queued) in [
        (IndexRequeue::Paused, false, 0),
        (IndexRequeue::Automatic, true, 0),
        (IndexRequeue::Automatic, false, 1),
    ] {
        let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
        f.start().await;
        f.drain().await;
        let int8 = f.active().await;
        f.db.call(move |db| {
            let tx = db.transaction()?;
            seed_rows(&tx, &int8, 4, &[vec![0.5; 4]]);
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        let starts_paused = reviewed == IndexRequeue::Paused;
        if starts_paused {
            set_revert_paused(&f.db, &f.config, true).await;
        }
        let preview = f
            .service
            .shrink(IndexShrinkArgs {
                revert: true,
                dry_run: true,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(preview["requeue"], reviewed.as_str());
        f.service.shrink(revert_with(Some(reviewed))).await.unwrap();
        assert_eq!(f.record().await.unwrap().phase, REVERT);
        f.db.shutdown().await.unwrap();
        let db = DbWorker::open(f.temp.path().join("shrink.sqlite"))
            .await
            .unwrap();
        let service = IndexService::new(db.clone(), f.config.clone());
        let status = service
            .status(Default::default())
            .await
            .unwrap()
            .shrink
            .unwrap();
        assert_eq!(status.requeue_agreed, !starts_paused);
        if starts_paused != paused_at_switch {
            set_revert_paused(&db, &f.config, paused_at_switch).await;
        }
        while service.shrink_unit().await.unwrap() {}
        assert_eq!(requeued_sources(&db, &f.config).await, queued);
        db.call(move |db| {
            assert_eq!(
                meta(db, IndexKeys::ACTIVE_SPACE)?.as_deref(),
                Some(f.source.id.as_str())
            );
            Ok(())
        })
        .await
        .unwrap();
        db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn a_pause_or_space_change_between_revert_pages_stops_new_admissions() {
    for pause in [true, false] {
        let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
        f.start().await;
        f.drain().await;
        let int8 = f.active().await;
        let int8_id = int8.id.clone();
        f.db.call(move |db| {
            let tx = db.transaction()?;
            seed_rows(&tx, &int8, 4, &vec![vec![0.5; 4]; 64]);
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
        f.service
            .shrink(revert_with(Some(IndexRequeue::Automatic)))
            .await
            .unwrap();
        assert!(f.service.shrink_unit().await.unwrap()); // switch
        assert!(f.service.shrink_unit().await.unwrap()); // first page
        let queued = requeued_sources(&f.db, &f.config).await;
        assert!(queued > 0 && queued < 64);
        if pause {
            set_revert_paused(&f.db, &f.config, true).await;
        } else {
            f.service.select_space(&int8_id).await.unwrap();
        }
        f.drain().await;
        assert_eq!(requeued_sources(&f.db, &f.config).await, queued);
        f.db.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn migrated_old_revert_finishes_without_agreement() {
    let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
    f.start().await;
    f.drain().await;
    let int8 = f.active().await;
    let float_id = f.source.id.clone();
    f.db.call(move |db| {
        let tx = db.transaction()?;
        seed_rows(&tx, &int8, 4, &[vec![0.5; 4]]);
        let key = IndexKeys::shrink(&int8.id);
        set_json_meta(
            &tx,
            &key,
            &json!({
                "source": int8.id, "target": float_id, "phase": REVERT,
                "cursor": 0, "max_abs": 0.0, "started_at": "now", "error": null,
            }),
        )?;
        // The numbered file writes its own ledger row when it runs.
        tx.execute(
            "DELETE FROM schema_migration WHERE name GLOB '*_index_revert_agreement'",
            [],
        )?;
        tx.execute_batch(include_str!(
            "../../migrations/next_index_revert_agreement.sql"
        ))?;
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(!f.record().await.unwrap().requeue_agreed);
    f.drain().await;
    assert_eq!(requeued_sources(&f.db, &f.config).await, 0);
    f.db.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_rebuild_started_after_revert_agreement_suppresses_requeue() {
    let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
    f.start().await;
    f.drain().await;
    let int8 = f.active().await;
    f.db.call(move |db| {
        let tx = db.transaction()?;
        seed_rows(&tx, &int8, 4, &[vec![0.5; 4]]);
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    f.service
        .shrink(revert_with(Some(IndexRequeue::Automatic)))
        .await
        .unwrap();
    let key = IndexKeys::new(&identity::profile_key(&f.config).unwrap()).rebuild();
    f.db.call(move |db| {
        let tx = db.transaction()?;
        set_meta(&tx, &key, "rebuild-in-flight")?;
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    let preview = f
        .service
        .shrink(IndexShrinkArgs {
            revert: true,
            dry_run: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(preview["requeue"], "rebuild_in_progress");
    f.drain().await;
    assert_eq!(f.active().await.id, f.source.id);
    assert_eq!(requeued_sources(&f.db, &f.config).await, 0);
    f.db.shutdown().await.unwrap();
}

#[tokio::test]
async fn shrink_refuses_a_running_revert_but_resumes_a_failed_one() {
    let f = fixture(clustered(4, 4), vec![1.0; 4]).await;
    f.start().await;
    f.drain().await;
    f.service
        .shrink(revert_with(Some(IndexRequeue::Automatic)))
        .await
        .unwrap();
    assert_eq!(
        f.service.shrink(Default::default()).await.unwrap_err().code,
        ErrorCode::InvalidState
    );
    f.db.call(|db| {
        let tx = db.transaction()?;
        let mut record = read_record(&tx)?.unwrap();
        record.error = Some(json!({"code":"invalid_state"}));
        set_json_meta(&tx, &IndexKeys::shrink(&record.source), &record)?;
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(
        f.service.shrink(Default::default()).await.unwrap()["state"],
        "resumed"
    );
    f.drain().await;
    assert_eq!(f.active().await.id, f.source.id);
    f.db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn a_revert_target_is_protected_and_a_switch_needs_its_target() {
    let f = fixture(clustered(2, 4), vec![1.0; 4]).await;
    let table = "shellboy_vec_00000000000000000000000000000253";
    f.db.call(move |db| {
        db.execute_batch(&format!("CREATE VIRTUAL TABLE {table} USING vec0(embedding float[4]);"))?;
        db.execute("INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name)VALUES('empty','p','m',4,'v','inactive',?1)", [table])?;
        Ok(())
    }).await.unwrap();
    let source = f.source.id.clone();
    let record = json!({"source":source,"target":"empty","requeue_agreed":false,"phase":REVERT,"cursor":0,"max_abs":0.0,"started_at":"now","error":null}).to_string();
    let key = IndexKeys::shrink(&source);
    let (saved, value) = (key.clone(), record);
    f.db.call(move |db| {
        db.execute(
            "INSERT INTO app_meta(key,value)VALUES(?1,?2)",
            [saved, value],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(
        f.db.call(collect_inactive_spaces).await.unwrap(),
        0,
        "the empty target stays"
    );
    f.db.call(move |db| {
        db.execute("DELETE FROM app_meta WHERE key=?1", [key])?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(f.db.call(collect_inactive_spaces).await.unwrap(), 1);
    let source = f.source.clone();
    let active =
        f.db.call(move |db| {
            let tx = db.transaction()?;
            assert!(switch(&tx, &source, "missing").is_err());
            drop(tx);
            meta(db, IndexKeys::ACTIVE_SPACE)
        })
        .await
        .unwrap();
    assert_eq!(active.as_deref(), Some(f.source.id.as_str()), "rolled back");
    f.db.shutdown().await.unwrap();
}
