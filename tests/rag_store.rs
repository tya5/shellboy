//! Anonymous knowledge stores and loopback embedding, never user data.
use serde_json::{Value, json};
use shellboy::rag::{IndexMode, RagCommand, RagOptions, SearchMode, SourceCommand, execute};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{mpsc, oneshot},
};

async fn call(root: &Path, command: RagCommand) -> Value {
    execute(
        RagOptions {
            db: Some(root.join("knowledge.db")),
            command,
        },
        Some(root.join("config.toml")),
        Some(root.join("data")),
        root,
    )
    .await
}
async fn init(root: &Path) {
    assert_eq!(call(root, RagCommand::Init).await["ok"], true);
}
async fn add(root: &Path, name: &str, path: &str) {
    assert_eq!(
        call(
            root,
            RagCommand::Source {
                command: SourceCommand::Add {
                    portable: false,
                    exclude: vec![],
                    clear_excludes: false,
                    path: path.into(),
                    name: name.into()
                }
            }
        )
        .await["ok"],
        true
    );
}
async fn index(root: &Path, source: Option<&str>, mode: IndexMode) -> Value {
    call(
        root,
        RagCommand::Index {
            source: source.map(str::to_owned),
            dry_run: false,
            mode,
        },
    )
    .await
}
#[tokio::test]
async fn a_canonical_source_root_cannot_be_registered_under_two_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init(root).await;
    std::fs::create_dir(root.join("notes")).unwrap();
    std::fs::write(root.join("notes/doc.md"), "distinct needle").unwrap();
    add(root, "notes", "notes").await;
    let duplicate = call(
        root,
        RagCommand::Source {
            command: SourceCommand::Add {
                portable: false,
                path: "notes/.".into(),
                name: "alias".into(),
                exclude: vec!["*.md".into()],
                clear_excludes: false,
            },
        },
    )
    .await;
    assert_eq!(duplicate["error"]["code"], "conflict");
    assert!(
        duplicate["error"]["message"]
            .as_str()
            .unwrap()
            .contains("notes")
    );
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    let listed = call(
        root,
        RagCommand::Source {
            command: SourceCommand::List,
        },
    )
    .await;
    let names = listed["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "file")
        .map(|item| item["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, ["notes"]);
    let found = search(root, "source:notes", "needle", SearchMode::Keyword).await;
    assert_eq!(found["result"]["items"].as_array().unwrap().len(), 1);
}

async fn search(root: &Path, scope: &str, query: &str, mode: SearchMode) -> Value {
    call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: query.into(),
            scope: vec![scope.into()],
            mode,
            limit: 10,
            cursor: None,
        },
    )
    .await
}
async fn history_page(
    root: &Path,
    scope: &str,
    query: &str,
    limit: u32,
    cursor: Option<String>,
) -> Value {
    call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: query.into(),
            scope: vec![scope.into()],
            mode: SearchMode::Keyword,
            limit,
            cursor,
        },
    )
    .await
}
async fn proxy(
    root: &Path,
) -> (
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    proxy_with_gate(root, None).await
}

// Only marked query requests are held. Each arrival owns its response release;
// dropping the test-side sender closes that request instead of orphaning it.
async fn held_query(arrivals: &mut mpsc::Receiver<oneshot::Sender<()>>) -> oneshot::Sender<()> {
    crate::test_watchdog::watchdog("tests/rag_store.rs: held_query", arrivals.recv())
        .await
        .expect("marked query must arrive at the HTTP response gate")
        .expect("HTTP fixture must retain the query arrival sender")
}

async fn proxy_with_gate(
    root: &Path,
    gate: Option<mpsc::Sender<oneshot::Sender<()>>>,
) -> (
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    std::fs::write(root.join("config.toml"),format!("[connections.fixture]\nbase_url='http://{address}/v1'\n[embedding]\nconnection='fixture'\nmodel='synthetic'\n")).unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let fail_at = Arc::new(AtomicUsize::new(usize::MAX));
    let captured = requests.clone();
    let failing = fail_at.clone();
    let task = tokio::spawn(async move {
        // The listener owns all connection tasks. Aborting/joining this fixture
        // drops the JoinSet and cancels any unreleased response gates as well.
        let mut connections = tokio::task::JoinSet::new();
        loop {
            let accepted = tokio::select! {
                accepted = listener.accept() => accepted,
                finished = connections.join_next(), if !connections.is_empty() => {
                    finished.expect("tracked fixture request").expect("fixture request must not panic");
                    continue;
                }
            };
            let Ok((mut stream, _)) = accepted else {
                return;
            };
            let requests = captured.clone();
            let failing = failing.clone();
            let gate = gate.clone();
            connections.spawn(async move {
                let mut bytes = Vec::new();
                let header_end = loop {
                    let mut b = [0; 4096];
                    let n = stream.read(&mut b).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&b[..n]);
                    if let Some(i) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&bytes[..header_end]).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|s| {
                        s.strip_prefix("content-length:")
                            .map(|s| s.trim().parse().unwrap())
                    })
                    .unwrap();
                while bytes.len() < header_end + length {
                    let mut b = [0; 4096];
                    let n = stream.read(&mut b).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&b[..n]);
                }
                let request: Value =
                    serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap();
                let count = requests.fetch_add(1, Ordering::SeqCst) + 1;
                let held = request["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| {
                        let input = s.as_str().unwrap();
                        input.contains("DELAY") || input.contains("SHUTDOWN")
                    });
                if held {
                    let gate = gate.as_ref().expect("marked query requires an explicit test gate");
                    let (release, released) = oneshot::channel();
                    if gate.send(release).await.is_err() || released.await.is_err() {
                        return;
                    }
                }
                let limited = failing.load(Ordering::SeqCst) == usize::MAX - 1;
                let alternate = failing.load(Ordering::SeqCst) == usize::MAX - 2 && count % 2 == 1;
                let always_fail = failing.load(Ordering::SeqCst) == usize::MAX - 3;
                let (failure, body) = if failing.load(Ordering::SeqCst) == count
                    || limited
                    || alternate
                    || always_fail
                {
                    (true, json!({"error":{"message":"synthetic failure"}}))
                } else {
                    let data=request["input"].as_array().unwrap().iter().enumerate().map(|(i,t)|json!({"index":i,"embedding":if t.as_str() == Some("WIDER_QUERY") {vec![0.0,1.0,0.0]}else if t.as_str().unwrap().contains("NEAR"){vec![1.0,0.0]}else{vec![0.0,1.0]}})).collect::<Vec<_>>();
                    (false, json!({"data":data}))
                };
                let body = body.to_string();
                let status = if limited {
                    "429 Too Many Requests"
                } else if failure {
                    "500 Synthetic"
                } else {
                    "200 OK"
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (requests, fail_at, task)
}

#[tokio::test]
async fn semantic_cache_reuses_successful_content_and_unregister_prunes_vectors() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (requests, _, server) = proxy(root).await;
    init(root).await;
    std::fs::write(root.join("near.md"), "NEAR 復旧の一次資料").unwrap();
    std::fs::write(root.join("far.md"), "FAR 別の資料").unwrap();
    add(root, "near", "near.md").await;
    add(root, "far", "far.md").await;
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    let found = search(root, "source:near", "NEAR", SearchMode::Hybrid).await;
    assert_eq!(found["ok"], true, "{found}");
    assert_eq!(found["result"]["items"][0]["method"], "hybrid");
    assert_eq!(found["result"]["items"][0]["distance"], 0.0);
    let reference = found["result"]["items"][0]["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let got = call(
        root,
        RagCommand::Get {
            reference: reference.clone(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["result"]["text"], "NEAR 復旧の一次資料");
    assert_eq!(
        call(
            root,
            RagCommand::Source {
                command: SourceCommand::Remove {
                    source: "near".into()
                }
            }
        )
        .await["ok"],
        true
    );
    let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    assert!(root.join("near.md").is_file());
    assert_eq!(
        call(
            root,
            RagCommand::Get {
                reference,
                limit_bytes: 65536,
                cursor: None
            }
        )
        .await["error"]["code"],
        "revision_unavailable"
    );
    server.abort();
}

#[tokio::test]
async fn publishing_retires_old_revision_while_preserving_paid_embeddings() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (requests, _, server) = proxy(root).await;
    init(root).await;
    std::fs::write(root.join("one.md"), "OLD shared 日本語").unwrap();
    std::fs::write(root.join("two.md"), "OLD shared 日本語").unwrap();
    add(root, "one", "one.md").await;
    add(root, "two", "two.md").await;
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    let found = search(root, "source:one", "OLD", SearchMode::Keyword).await;
    let reference = found["result"]["items"][0]["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    std::fs::write(root.join("one.md"), "NEW 日本語").unwrap();
    assert_eq!(
        index(root, Some("one"), IndexMode::Semantic).await["ok"],
        true
    );
    let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
    let revisions: i64 = db.query_row("SELECT COUNT(*) FROM revisions r JOIN documents d ON d.id=r.document_id JOIN sources s ON s.id=d.source_id WHERE s.name='one'", [], |r| r.get(0)).unwrap();
    assert_eq!(revisions, 1);
    let embeddings: i64 = db
        .query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        embeddings, 2,
        "shared old embedding and new embedding remain"
    );
    let got = call(
        root,
        RagCommand::Get {
            reference,
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["error"]["code"], "revision_unavailable");
    assert_eq!(
        search(root, "source:two", "OLD", SearchMode::Semantic).await["result"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    std::fs::write(root.join("two.md"), "NEW 日本語").unwrap();
    assert_eq!(
        index(root, Some("two"), IndexMode::Semantic).await["ok"],
        true
    );
    let remaining: i64 = db
        .query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 2, "unreferenced paid content remains cached");
    std::fs::write(root.join("one.md"), "OLD shared 日本語").unwrap();
    let before = requests.load(Ordering::SeqCst);
    assert_eq!(
        index(root, Some("one"), IndexMode::Semantic).await["ok"],
        true
    );
    assert_eq!(requests.load(Ordering::SeqCst), before);
    assert_eq!(
        call(
            root,
            RagCommand::Source {
                command: SourceCommand::Remove {
                    source: "one".into()
                }
            }
        )
        .await["ok"],
        true
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2,
        "the other source still owns the old vector"
    );
    assert_eq!(
        call(
            root,
            RagCommand::Source {
                command: SourceCommand::Remove {
                    source: "two".into()
                }
            }
        )
        .await["ok"],
        true
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    server.abort();
}

#[tokio::test]
async fn failed_embedding_keeps_previous_version_and_retry_reuses_successful_batches() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (requests, fail_at, server) = proxy(root).await;
    init(root).await;
    std::fs::write(root.join("notes.md"), "OLD 復旧").unwrap();
    add(root, "notes", "notes.md").await;
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    let body = (0..17)
        .map(|i| format!("NEW-{i:02} {}", "a".repeat(1988)))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(root.join("notes.md"), body).unwrap();
    fail_at.store(requests.load(Ordering::SeqCst) + 2, Ordering::SeqCst);
    let failed = index(root, None, IndexMode::Semantic).await;
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(
        failed["result"]["changed"], 1,
        "attempted change is counted before embedding failure"
    );
    assert_eq!(failed["result"]["unchanged"], 0);
    assert_eq!(
        failed["result"]["processed"], 0,
        "publication failed; old revision remains current"
    );
    let old = search(root, "source:notes", "OLD", SearchMode::Keyword).await;
    assert_eq!(old["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(old["result"]["items"][0]["provenance"]["state"], "stale");
    let before = requests.load(Ordering::SeqCst);
    fail_at.store(usize::MAX, Ordering::SeqCst);
    let retried = index(root, None, IndexMode::Semantic).await;
    assert_eq!(retried["ok"], true, "{retried}");
    assert_eq!(retried["result"]["changed"], 1);
    assert_eq!(retried["result"]["processed"], 1);
    assert!(
        requests.load(Ordering::SeqCst) - before <= 2,
        "saved first batch must be reused"
    );
    assert!(
        search(root, "source:notes", "OLD", SearchMode::Keyword).await["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    server.abort();
}

#[tokio::test]
async fn keyword_crosses_chunk_boundaries_and_cursor_cannot_cross_references() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root).await;
    let text = format!("{}復旧または再開", "あ".repeat(1999));
    std::fs::write(root.join("long.md"), &text).unwrap();
    add(root, "long", "long.md").await;
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    let found = search(root, "source:long", "復旧", SearchMode::Keyword).await;
    assert_eq!(found["result"]["items"].as_array().unwrap().len(), 1);
    let reference = found["result"]["items"][0]["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let page = call(
        root,
        RagCommand::Get {
            reference: reference.clone(),
            limit_bytes: 7,
            cursor: None,
        },
    )
    .await;
    assert_eq!(page["result"]["text"], "ああ");
    let mut raw = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        &reference,
    )
    .unwrap();
    let mut witness: Value = serde_json::from_slice(&raw).unwrap();
    witness["id"] = json!("another-document");
    raw = serde_json::to_vec(&witness).unwrap();
    let other = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw);
    let bad = call(
        root,
        RagCommand::Get {
            reference: other,
            limit_bytes: 7,
            cursor: page["result"]["next_cursor"].as_str().map(str::to_owned),
        },
    )
    .await;
    assert_eq!(bad["ok"], false);
}

#[tokio::test]
async fn readonly_history_semantic_reuses_index_and_rejects_space_change_and_tombstone() {
    use sha2::{Digest, Sha256};
    use shellboy::{config::Config, index::IndexService, storage::DbWorker};
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (gate, mut arrivals) = mpsc::channel(1);
    let (_, _, server) = proxy_with_gate(root, Some(gate)).await;
    std::fs::create_dir(root.join("data")).unwrap();
    let db = DbWorker::open(root.join("data/shellboy.db")).await.unwrap();
    let config =
        Config::parse(&std::fs::read_to_string(root.join("config.toml")).unwrap()).unwrap();
    let payload = json!({"role":"user","content":[{"type":"input_text","text":"NEAR 会話の復旧"}]})
        .to_string();
    let payload_hash = Sha256::digest(payload.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    db.call(move|c|{c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES('history-node','user','2026-01-01T00:00:00Z',?1,?2,?3)",rusqlite::params![payload,payload.len()as i64,payload_hash])?;Ok(())}).await.unwrap();
    let index = IndexService::new(db.clone(), Arc::new(config));
    index.enqueue_new(&["history-node".into()]).await.unwrap();
    while index
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    let found = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(found["ok"], true, "{found}");
    // Coverage is never claimed complete: the kinds left out are named and keyword search is pointed to.
    let status = &found["result"]["scope_status"][0];
    assert_eq!(status["coverage"], "indexed_sources_only", "{found}");
    assert_eq!(
        status["auto_kinds"],
        json!(["user", "summary", "assistant_response"])
    );
    assert_eq!(
        status["kinds_not_auto_indexed"],
        json!(["tool_result", "spill", "event"])
    );
    assert_eq!(
        status["keyword_covers_all_kinds"],
        "rag search --mode keyword"
    );
    assert!(
        found["result"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| {
                w["code"] == "history_kinds_not_indexed"
                    && w["message"].as_str().unwrap().contains("--mode keyword")
            })
    );
    assert_eq!(found["result"]["items"][0]["distance"], 0.0);
    assert_eq!(
        found["result"]["items"][0]["provenance"]["current_thread_paths"],
        json!([])
    );
    let reference = found["result"]["items"][0]["reference"]
        .as_str()
        .unwrap()
        .to_owned();
    let got = call(
        root,
        RagCommand::Get {
            reference: reference.clone(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["result"]["text"], "NEAR 会話の復旧");
    let path = root.to_path_buf();
    let pending =
        tokio::spawn(
            async move { search(&path, "history", "DELAY NEAR", SearchMode::Semantic).await },
        );
    let release = held_query(&mut arrivals).await;
    db.call(|c| {
        c.execute(
            "UPDATE app_meta SET value='removed-space' WHERE key='index.active_space'",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(
        !pending.is_finished(),
        "space changed while query response was held"
    );
    release
        .send(())
        .expect("query must still await response release");
    let changed = crate::test_watchdog::watchdog("tests/rag_store.rs: readonly_history_semantic_reuses_index_and_rejects_space_change_and_tombstone", pending)
        .await
        .expect("released history query must finish")
        .unwrap();
    assert_eq!(changed["ok"], false);
    assert_eq!(
        changed["result"]["scope_errors"][0]["code"],
        "history_changed"
    );
    db.call(|c|{c.execute("UPDATE node SET payload_json=NULL,payload_revision=payload_revision+1,deleted_reason='fixture collected' WHERE id='history-node'",[])?;Ok(())}).await.unwrap();
    let missing = call(
        root,
        RagCommand::Get {
            reference,
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(missing["error"]["code"], "revision_unavailable");
    db.shutdown().await.unwrap();
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn material_query_releases_snapshot_during_api_and_rejects_new_publication() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (gate, mut arrivals) = mpsc::channel(1);
    let (_, _, server) = proxy_with_gate(root, Some(gate)).await;
    init(root).await;
    std::fs::write(root.join("notes.md"), "OLD NEAR").unwrap();
    add(root, "notes", "notes.md").await;
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    let task_root = root.to_path_buf();
    let pending = tokio::spawn(async move {
        search(
            &task_root,
            "source:notes",
            "DELAY NEAR",
            SearchMode::Semantic,
        )
        .await
    });
    let release = held_query(&mut arrivals).await;
    std::fs::write(root.join("notes.md"), "NEW unembedded revision").unwrap();
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
    let busy: i64 = db
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(busy, 0, "network await must not retain a read snapshot");
    assert!(
        !pending.is_finished(),
        "publication and checkpoint completed while response was held"
    );
    release
        .send(())
        .expect("query must still await response release");
    let result = crate::test_watchdog::watchdog("tests/rag_store.rs: material_query_releases_snapshot_during_api_and_rejects_new_publication", pending)
        .await
        .expect("released material query must finish")
        .unwrap();
    assert_eq!(result["ok"], false);
    assert_eq!(
        result["result"]["scope_errors"][0]["code"],
        "source_changed"
    );
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn concurrent_writer_is_bounded_busy_and_short_keywords_survive_partial_file_failure() {
    use fs2::FileExt;
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    init(root).await;
    std::fs::create_dir(root.join("notes")).unwrap();
    std::fs::write(root.join("notes/good.md"), "復旧 GOOD").unwrap();
    add(root, "notes", "notes").await;
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("knowledge.rag-lock"))
        .unwrap();
    lock.lock_exclusive().unwrap();
    let busy = index(root, None, IndexMode::Keyword).await;
    assert_eq!(busy["error"]["code"], "busy");
    // A fork can retain the locked open file description until exec on Unix.
    #[cfg(unix)]
    let inherited = lock.try_clone().unwrap();
    FileExt::unlock(&lock).unwrap();
    drop(lock);
    std::fs::write(root.join("notes/bad.md"), [0xff, 0xfe, 0xfd]).unwrap();
    let partial = index(root, None, IndexMode::Keyword).await;
    #[cfg(unix)]
    drop(inherited);
    assert_eq!(partial["error"]["code"], "partial_failure", "{partial}");
    assert_eq!(partial["result"]["failure_count"], 1);
    assert_eq!(
        search(root, "source:notes", "復旧", SearchMode::Keyword).await["result"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn provider_rate_limit_stops_the_invocation_and_retry_preserves_old_and_cached_work() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (requests, fail_at, server) = proxy(root).await;
    init(root).await;
    std::fs::create_dir(root.join("notes")).unwrap();
    for i in 0..4 {
        std::fs::write(root.join(format!("notes/{i}.md")), format!("OLD-{i}")).unwrap();
    }
    std::fs::write(root.join("notes/deleted.md"), "OLD-deleted").unwrap();
    add(root, "notes", "notes").await;
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    for i in 0..4 {
        std::fs::write(root.join(format!("notes/{i}.md")), format!("NEW-{i} NEAR")).unwrap();
    }
    std::fs::remove_file(root.join("notes/deleted.md")).unwrap();
    fail_at.store(usize::MAX - 1, Ordering::SeqCst);
    let failed = index(root, None, IndexMode::Semantic).await;
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(failed["result"]["embedding_paused"], true);
    assert_eq!(failed["result"]["deferred"], 3);
    assert_eq!(failed["result"]["removed"], 0);
    assert_eq!(failed["result"]["sources"][0]["deletion_detection"], false);
    assert_eq!(
        requests.load(Ordering::SeqCst),
        1,
        "429 must not be retried per file"
    );
    let previous = search(root, "source:notes", "OLD", SearchMode::Keyword).await;
    assert_eq!(previous["result"]["items"].as_array().unwrap().len(), 5);
    let retained = previous["result"]["items"].as_array().unwrap();
    assert!(
        retained
            .iter()
            .all(|hit| hit["provenance"]["state"] == "stale")
    );
    let deferred = retained.iter().find(|hit| hit["title"] == "3.md").unwrap();
    assert_eq!(deferred["provenance"]["reason"], "embedding_paused");
    fail_at.store(usize::MAX, Ordering::SeqCst);
    let retried = index(root, None, IndexMode::Semantic).await;
    assert_eq!(retried["ok"], true);
    assert_eq!(retried["result"]["removed"], 1);
    assert_eq!(retried["result"]["sources"][0]["deletion_detection"], true);
    let current = search(root, "source:notes", "NEW", SearchMode::Keyword).await;
    assert_eq!(current["result"]["items"].as_array().unwrap().len(), 4);
    assert!(
        current["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| hit["provenance"]["state"] == "ready"
                && hit["provenance"].get("reason").is_none())
    );
    let before = requests.load(Ordering::SeqCst);
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    assert_eq!(
        requests.load(Ordering::SeqCst),
        before,
        "successful retry embeddings must be cached"
    );
    server.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_shuts_down_normally_during_history_query_http_and_query_reopens_offline() {
    use sha2::{Digest, Sha256};
    use shellboy::{app::DataOwner, index::IndexService};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let (gate, mut arrivals) = mpsc::channel(1);
    let (_, _, server) = proxy_with_gate(root, Some(gate)).await;
    let owner = DataOwner::start(
        Some(root.join("config.toml")),
        Some(root.join("data")),
        root.into(),
    )
    .await
    .unwrap();
    owner.db.call(|db| {
        let payload = json!({"role":"user","content":[{"type":"input_text","text":"NEAR shutdown fixture"}]}).to_string();
        let content_hash = Sha256::digest(payload.as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash) VALUES('shutdown-node','user','now',?1,?2,?3)", rusqlite::params![payload,payload.len() as i64,content_hash])?;
        Ok(())
    }).await.unwrap();
    let index = IndexService::new(owner.db.clone(), Arc::new(owner.loaded.config.clone()));
    index.enqueue_new(&["shutdown-node".into()]).await.unwrap();
    while index
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    let task_root = root.to_path_buf();
    let pending = tokio::spawn(async move {
        search(&task_root, "history", "SHUTDOWN NEAR", SearchMode::Semantic).await
    });
    let release = held_query(&mut arrivals).await;
    crate::test_watchdog::watchdog("tests/rag_store.rs: owner_shuts_down_normally_during_history_query_http_and_query_reopens_offline", owner.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(
        !pending.is_finished(),
        "query HTTP fixture must still be in flight at owner shutdown"
    );
    release
        .send(())
        .expect("owner shutdown must not cancel independent query HTTP");
    let result = crate::test_watchdog::watchdog("tests/rag_store.rs: owner_shuts_down_normally_during_history_query_http_and_query_reopens_offline", pending)
        .await
        .expect("released shutdown query must finish")
        .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 1);
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn history_keyword_hides_deleted_thread_exclusive_nodes_before_physical_gc() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    std::fs::write(root.join("config.toml"), "").unwrap();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('dead','/','/a','p','m','now'),('live','/','/a','p','m','now');")?;
        for id in ["deleted-only","source","summary"] {
            db.execute("INSERT INTO node(id,kind,created_at,payload_json)VALUES(?1,'user','now',?2)",rusqlite::params![id,json!({"role":"user","content":"visibility_needle"}).to_string()])?;
        }
        db.execute_batch("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('dead',0,'deleted-only'),('dead',1,'source'),('live',0,'summary'); INSERT INTO replacement(id,output_node_id,input_key,format_version,prompt_version,state,created_at)VALUES('r','summary','k','1','1','completed','now'); INSERT INTO replacement_source(replacement_id,ordinal,source_node_id,source_revision)VALUES('r',0,'source',0);")?;
        Ok(())
    }).await.unwrap();
    let store = shellboy::control::db::Store::new(
        db.clone(),
        Arc::new(shellboy::config::Config::default()),
        root.into(),
        "keyword-delete".into(),
    );
    let before = search(root, "history", "visibility_needle", SearchMode::Keyword).await;
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(before["result"]["items"].as_array().unwrap().len(), 3);
    store
        .execute(
            shellboy::protocol::Request::new(
                "keyword-delete.0:dead",
                shellboy::protocol::Command::ThreadDelete(shellboy::protocol::ThreadDeleteArgs {
                    preview_marker: None,
                    thread_id: "dead".into(),
                    descendants: false,
                }),
            ),
            None,
        )
        .await
        .unwrap();
    let found = search(root, "history", "visibility_needle", SearchMode::Keyword).await;
    assert_eq!(found["ok"], true, "{found}");
    let mut ids = found["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["location"]["node_id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    ids.sort();
    assert_eq!(ids, vec!["source", "summary"]);
    db.call(|db| {
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM node WHERE payload_json IS NOT NULL",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            3
        );
        Ok(())
    })
    .await
    .unwrap();
    store
        .execute(
            shellboy::protocol::Request::new(
                "keyword-delete.0:live",
                shellboy::protocol::Command::ThreadDelete(shellboy::protocol::ThreadDeleteArgs {
                    preview_marker: None,
                    thread_id: "live".into(),
                    descendants: false,
                }),
            ),
            None,
        )
        .await
        .unwrap();
    let hidden = search(root, "history", "visibility_needle", SearchMode::Keyword).await;
    assert_eq!(hidden["result"]["items"], json!([]));
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_semantic_requires_query_marker_without_default_embedding_configuration() {
    use sha2::{Digest, Sha256};
    use shellboy::{config::Config, index::IndexService, storage::DbWorker};
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (requests, _, server) = proxy(root).await;
    let original = std::fs::read_to_string(root.join("config.toml")).unwrap();
    let custom = format!("{original}\n[indexing]\nsplit_chars=8\n");
    std::fs::write(root.join("config.toml"), &custom).unwrap();
    let config = Config::parse(&custom).unwrap();
    let endpoint = config.connections["fixture"]
        .http()
        .unwrap()
        .base_url
        .clone();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = DbWorker::open(root.join("data/shellboy.db")).await.unwrap();
    db.call(|db| {
        let payload=json!({"role":"user","content":[{"type":"input_text","text":"NEAR first NEAR second"}]}).to_string();
        let hash=Sha256::digest(payload.as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES('custom','user','now',?1,?2,?3)",rusqlite::params![payload,payload.len()as i64,hash])?;Ok(())
    }).await.unwrap();
    let index = IndexService::new(db.clone(), Arc::new(config));
    index.enqueue_new(&["custom".into()]).await.unwrap();
    while index
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    let indexed = requests.load(Ordering::SeqCst);
    assert!(
        indexed > 1,
        "fixture actually uses non-default segmentation"
    );
    let read_config = custom.replace("[embedding]\nconnection='fixture'\nmodel='synthetic'\n", "");
    assert!(
        Config::parse(&read_config)
            .unwrap()
            .embedding
            .connection
            .is_none()
    );
    std::fs::write(root.join("config.toml"), &read_config).unwrap();
    let current = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(current["ok"], true, "{current}");
    assert!(!current["result"]["items"].as_array().unwrap().is_empty());
    let changed_split = read_config.replace("split_chars=8", "split_chars=12");
    std::fs::write(root.join("config.toml"), &changed_split).unwrap();
    let changed = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(
        changed["ok"], true,
        "query embedding identity is independent of segmentation: {changed}"
    );
    assert!(!changed["result"]["items"].as_array().unwrap().is_empty());
    let query_count = requests.load(Ordering::SeqCst);
    std::fs::write(
        root.join("config.toml"),
        changed_split.replace(&endpoint, "http://127.0.0.1:1/v1"),
    )
    .unwrap();
    let wrong_endpoint = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(
        wrong_endpoint["result"]["scope_errors"][0]["code"],
        "index_incompatible"
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        query_count,
        "reject mismatching endpoint before HTTP"
    );
    std::fs::write(root.join("config.toml"), &changed_split).unwrap();
    db.call(|db| {
        db.execute("DELETE FROM app_meta WHERE key='index.query_profile.'||(SELECT value FROM app_meta WHERE key='index.active_space')", [])?;
        Ok(())
    }).await.unwrap();
    let unverified = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(
        unverified["result"]["scope_errors"][0]["code"], "index_incompatible",
        "do not guess the original split policy: {unverified}"
    );
    assert_eq!(requests.load(Ordering::SeqCst), query_count);
    std::fs::write(root.join("config.toml"), &read_config).unwrap();
    let matching = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(
        matching["result"]["scope_errors"][0]["code"], "index_incompatible",
        "matching current split cannot authorize an unmarked space: {matching}"
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        query_count,
        "missing markers must fail before query embedding, with no source reindex"
    );
    assert_eq!(
        db.call(|db| Ok(db.query_row(
            "SELECT COUNT(*) FROM app_meta WHERE key LIKE 'index.query_profile.%'",
            [],
            |row| row.get::<_, i64>(0)
        )?))
        .await
        .unwrap(),
        0,
        "standalone RAG must not repair owner metadata"
    );
    db.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn history_keyword_streams_large_raw_and_keeps_bounded_witnesses_read_only() {
    use base64::Engine;
    use shellboy::storage::DbWorker;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, _, server) = proxy(root).await;
    std::fs::create_dir(root.join("data")).unwrap();
    let db = DbWorker::open(root.join("data/shellboy.db")).await.unwrap();
    db.call(|c| {
        c.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/tmp','/tmp/AGENTS.md','fixture','model','now');
        INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now');
        INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','t','r','completed','now');
        INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn'),'a','turn',0,0,'fixture','model',0,'completed','{}','now');
        INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','turn','completed','now');")?;
        for (id,ordinal,encoding,canonical) in [("large",0,"UTF-8","CANONICAL"),("bad",1,"not-an-encoding","UNRELATED_CANONICAL")] {
            let payload=json!({"item":{"type":"function_call_output","call_id":id,"output":canonical}}).to_string();
            c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,'tool_result','now',?2,?3)",rusqlite::params![id,payload,payload.len() as i64])?;
            c.execute("INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g',?1,?2,'shell','{}','completed',?1)",rusqlite::params![id,ordinal])?;
            c.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g',?1,?1,'completed')",[id])?;
            c.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,saved_sequence,exit_code,output_complete,started_at,ended_at)VALUES(?1,'r','turn',?1,'exited','/tmp','{}','UTF-8',?2,'closed',1,0,1,'now','now')",rusqlite::params![id,encoding])?;
        }
        let mut bytes = vec![b'x';17*1024*1024];
        // Cross both the 64KiB byte decoder page and 64K-character search window.
        let crossing = "XYあ境界MATCH".as_bytes();
        bytes[65534..65534+crossing.len()].copy_from_slice(crossing);
        bytes.extend_from_slice(b" TAIL_MATCH");
        c.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('large',0,'stdout',0,?1,'now')",[bytes])?;
        c.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('bad',0,'stdout',0,x'FF','now')",[])?;
        Ok(())
    }).await.unwrap();
    for query in ["XYあ境界MATCH", "TAIL_MATCH", "UNRELATED_CANONICAL"] {
        let result = search(root, "history", query, SearchMode::Keyword).await;
        assert_eq!(result["ok"], true, "{result}");
        let hit = &result["result"]["items"][0];
        let reference = hit["reference"].as_str().unwrap().to_owned();
        let mut cursor = None;
        let mut body = String::new();
        loop {
            let got = call(
                root,
                RagCommand::Get {
                    reference: reference.clone(),
                    limit_bytes: 65536,
                    cursor,
                },
            )
            .await;
            assert_eq!(got["ok"], true, "{got}");
            body.push_str(got["result"]["text"].as_str().unwrap());
            cursor = got["result"]["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        assert!(
            body.contains(query),
            "bounded reference must retrieve its match"
        );
        assert!(body.chars().count() <= 65536);
        if query == "TAIL_MATCH" {
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(&reference)
                .unwrap();
            let mut witness: Value = serde_json::from_slice(&raw).unwrap();
            assert!(
                witness["witness"]["raw"]["range"]["start"]
                    .as_u64()
                    .unwrap()
                    > 16 * 1024 * 1024
            );
            witness["witness"]["raw"]
                .as_object_mut()
                .unwrap()
                .remove("range");
            let legacy = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(&witness).unwrap());
            assert_eq!(
                call(
                    root,
                    RagCommand::Get {
                        reference: legacy,
                        limit_bytes: 100,
                        cursor: None
                    }
                )
                .await["error"]["code"],
                "input_limit"
            );
            db.call(|c| {
                c.execute(
                    "UPDATE shell_execution SET output_encoding='windows-1252' WHERE id='large'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
            assert_eq!(
                call(
                    root,
                    RagCommand::Get {
                        reference: reference.clone(),
                        limit_bytes: 100,
                        cursor: None
                    }
                )
                .await["error"]["code"],
                "revision_unavailable"
            );
            db.call(|c| {
                c.execute(
                    "UPDATE shell_execution SET output_encoding='UTF-8' WHERE id='large'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
            db.call(|c|{c.execute("UPDATE shell_execution SET retention_generation=retention_generation+1 WHERE id='large'",[])?;Ok(())}).await.unwrap();
            assert_eq!(
                call(
                    root,
                    RagCommand::Get {
                        reference,
                        limit_bytes: 100,
                        cursor: None
                    }
                )
                .await["error"]["code"],
                "revision_unavailable"
            );
        }
    }
    assert_eq!(
        search(root, "history", "", SearchMode::Keyword).await["error"]["code"],
        "invalid_argument"
    );
    assert_eq!(
        search(root, "history", "   ", SearchMode::Keyword).await["error"]["code"],
        "invalid_argument"
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .env_clear()
        .current_dir(root)
        .arg("--data-dir")
        .arg(root.join("data"))
        .arg("--config")
        .arg(root.join("config.toml"))
        .args([
            "rag",
            "search",
            "--scope",
            "history",
            "--query",
            "TAIL_MATCH",
            "--mode",
            "keyword",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert!(!root.join("knowledge.db").exists());
    assert!(!root.join("data/rag.db").exists());
    db.call(|c| {
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM output_chunk", [], |r| r
                .get::<_, i64>(0))?,
            2
        );
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM embedding_job", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn history_keyword_crosses_finite_id_batches_without_creating_an_index() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c|{
        for ordinal in 0..65 {
            let text=if ordinal==64 {"LAST_BATCH_MATCH"} else {"unrelated"};
            let payload=json!({"role":"user","content":[{"type":"input_text","text":text}]}).to_string();
            c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES(?1,'user','now',?2,?3)",rusqlite::params![format!("node-{ordinal}"),payload,payload.len() as i64])?;
        }
        Ok(())
    }).await.unwrap();
    let result = search(root, "history", "LAST_BATCH_MATCH", SearchMode::Keyword).await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        result["result"]["items"][0]["location"]["node_id"],
        "node-64"
    );
    db.call(|c| {
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM node", [], |r| r.get::<_, i64>(0))?,
            65
        );
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM embedding_job", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM index_space", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
    assert!(!root.join("knowledge.db").exists());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_keyword_warns_when_node_limit_truncates_search() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c| {
        c.execute_batch("WITH RECURSIVE seq(n) AS (VALUES(0) UNION ALL SELECT n+1 FROM seq WHERE n<10000) INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) SELECT 'limit-'||n,'user','now',CASE WHEN n=10000 THEN '{\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"LATEST_LIMIT_MATCH\"}]}' ELSE '{\"role\":\"user\",\"content\":[]}' END,100 FROM seq;")?;
        Ok(())
    }).await.unwrap();
    let found = search(root, "history", "LATEST_LIMIT_MATCH", SearchMode::Keyword).await;
    assert_eq!(found["ok"], true, "{found}");
    assert_eq!(found["result"]["scope_status"][0]["keyword"], "partial");
    assert_eq!(
        found["result"]["warnings"][0]["code"],
        "history_keyword_limit"
    );
    assert_eq!(found["result"]["degraded"], true);
    assert_eq!(
        found["result"]["items"][0]["location"]["node_id"],
        "limit-10000"
    );
    db.call(|c| {
        c.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('old-thread','/','/agents','p','m','now'); INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES('old-thread',0,'limit-0');")?;
        let payload = json!({"role":"user","content":[{"type":"input_text","text":"OLDER_MATCH"}]}).to_string();
        c.execute("UPDATE node SET payload_json=?1 WHERE id='limit-0'", [&payload])?;
        Ok(())
    }).await.unwrap();
    let shared = call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: "NO_SUCH_MATCH".into(),
            scope: vec!["history".into(), "history:old-thread".into()],
            mode: SearchMode::Keyword,
            limit: 10,
            cursor: None,
        },
    )
    .await;
    use base64::Engine;
    let positions: Vec<Value> = shared["result"]["scope_status"]
        .as_array()
        .unwrap()
        .iter()
        .map(|status| {
            serde_json::from_slice(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(status["next_cursor"].as_str().unwrap())
                    .unwrap(),
            )
            .unwrap()
        })
        .collect();
    assert_eq!(
        positions[0]["bound"], 8002,
        "first scope examined exactly 2,000 nodes: {shared}"
    );
    assert_eq!(
        positions[1]["bound"], 10001,
        "second scope resumes without consuming another budget: {shared}"
    );
    assert_eq!(positions[1]["inclusive"], true);
    let scoped = search(
        root,
        "history:old-thread",
        "OLDER_MATCH",
        SearchMode::Keyword,
    )
    .await;
    assert_eq!(
        scoped["result"]["scope_status"][0]["keyword"], "partial",
        "{scoped}"
    );
    assert!(scoped["result"]["items"].as_array().unwrap().is_empty());
    let mut token = scoped["result"]["next_cursor"].as_str().unwrap().to_owned();
    let mut pages = 0;
    loop {
        let page = history_page(root, "history:old-thread", "OLDER_MATCH", 10, Some(token)).await;
        assert_eq!(page["ok"], true, "{page}");
        pages += 1;
        if let Some(item) = page["result"]["items"].as_array().unwrap().first() {
            assert_eq!(item["location"]["node_id"], "limit-0");
            break;
        }
        token = page["result"]["next_cursor"]
            .as_str()
            .expect("older match remains reachable")
            .to_owned();
        assert!(pages < 100);
    }
    db.call(|c| {
        c.execute("DELETE FROM thread_path WHERE thread_id='old-thread'", [])?;
        c.execute("DELETE FROM node WHERE id='limit-0'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    let exact = search(root, "history", "LATEST_LIMIT_MATCH", SearchMode::Keyword).await;
    assert_eq!(exact["ok"], true, "{exact}");
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_cursor_pages_dense_matches_and_checks_scope_query_and_watermark() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c| {
        let tx = c.transaction()?;
        for n in 0..25 {
            let payload = json!({"role":"user","content":[{"type":"input_text","text":"復旧識別"}]}).to_string();
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES(?1,'user','now',?2,100)", rusqlite::params![format!("dense-{n}"), payload])?;
        }
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let mut page = history_page(root, "history", "復旧識別", 3, None).await;
    let first_cursor = page["result"]["next_cursor"].as_str().unwrap().to_owned();
    call(root, RagCommand::Init).await;
    std::fs::write(root.join("cursor-notes.md"), "unrelated note").unwrap();
    add(root, "notes", "cursor-notes.md").await;
    assert_eq!(
        index(root, Some("notes"), IndexMode::Keyword).await["ok"],
        true
    );
    let mixed = call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: "復旧識別".into(),
            scope: vec!["source:notes".into(), "history".into()],
            mode: SearchMode::Keyword,
            limit: 3,
            cursor: None,
        },
    )
    .await;
    let restart = mixed["result"]["scope_status"][1]["next_cursor"]
        .as_str()
        .expect("mixed results provide a focused replay cursor");
    let replay = history_page(root, "history", "復旧識別", 3, Some(restart.into())).await;
    assert_eq!(
        replay["result"]["items"][0]["reference"],
        page["result"]["items"][0]["reference"]
    );
    use base64::Engine;
    let decoded: Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(&first_cursor)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        decoded["bound"], 23,
        "cursor records the last examined rowid"
    );
    assert_eq!(decoded["inclusive"], false);
    let invalid = history_page(root, "history", "DIFFERENT", 3, Some(first_cursor.clone())).await;
    assert_eq!(
        invalid["result"]["scope_errors"][0]["code"], "cursor_expired",
        "{invalid}"
    );
    let malformed = history_page(root, "history", "復旧識別", 3, Some("not-a-cursor".into())).await;
    assert_eq!(
        malformed["result"]["scope_errors"][0]["code"], "cursor_expired",
        "{malformed}"
    );
    db.call(|c| {
        c.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('different-thread','/','/agents','p','m','now')", [])?;
        Ok(())
    }).await.unwrap();
    let wrong_scope = history_page(
        root,
        "history:different-thread",
        "復旧識別",
        3,
        Some(first_cursor.clone()),
    )
    .await;
    assert_eq!(
        wrong_scope["result"]["scope_errors"][0]["code"], "cursor_expired",
        "{wrong_scope}"
    );
    db.call(|c| {
        let payload = json!({"role":"user","content":[{"type":"input_text","text":"復旧識別"}]}).to_string();
        c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES('newer','user','now',?1,100)", [&payload])?;
        Ok(())
    }).await.unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for _ in 0..20 {
        assert_eq!(page["ok"], true, "{page}");
        for item in page["result"]["items"].as_array().unwrap() {
            assert!(
                ids.insert(item["location"]["node_id"].as_str().unwrap().to_owned()),
                "duplicate page hit"
            );
        }
        match page["result"]["next_cursor"].as_str() {
            Some(cursor) => {
                page = history_page(root, "history", "復旧識別", 3, Some(cursor.into())).await
            }
            None => break,
        }
    }
    assert_eq!(ids.len(), 25, "{ids:?}");
    assert!(!ids.contains("newer"));
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(other.path().join("data")).unwrap();
    let other_db = shellboy::storage::DbWorker::open(other.path().join("data/shellboy.db"))
        .await
        .unwrap();
    let wrong_store =
        history_page(other.path(), "history", "復旧識別", 3, Some(first_cursor)).await;
    assert_eq!(
        wrong_store["result"]["scope_errors"][0]["code"], "cursor_expired",
        "{wrong_store}"
    );
    other_db.shutdown().await.unwrap();
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_cursor_preserves_hit_at_output_byte_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c| {
        let tx = c.transaction()?;
        let payload = json!({"role":"user","content":[{"type":"input_text","text":"SIZE_NEEDLE"}]}).to_string();
        for id in ["byte-0", "byte-1"] {
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES(?1,'user','now',?2,100)", rusqlite::params![id, payload])?;
        }
        for n in 0..100 {
            let id = format!("{n:03}-{}", "x".repeat(900));
            tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,'/','/agents','p','m','now')", [&id])?;
            for (ordinal, node) in ["byte-0", "byte-1"].into_iter().enumerate() {
                tx.execute("INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES(?1,?2,?3)", rusqlite::params![id, ordinal as i64, node])?;
            }
        }
        tx.commit()?;
        Ok(())
    }).await.unwrap();
    let first = history_page(root, "history", "SIZE_NEEDLE", 100, None).await;
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["items"].as_array().unwrap().len(), 1);
    let token = first["result"]["next_cursor"].as_str().unwrap();
    use base64::Engine;
    let decoded: Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(token)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(decoded["inclusive"], true);
    assert_eq!(decoded["skip"], 0);
    let second = history_page(root, "history", "SIZE_NEEDLE", 100, Some(token.into())).await;
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["result"]["items"].as_array().unwrap().len(), 1);
    assert_ne!(
        first["result"]["items"][0]["reference"],
        second["result"]["items"][0]["reference"]
    );
    assert!(second["result"]["next_cursor"].is_null());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_cursor_resumes_within_node_and_expires_if_body_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c| {
        let payload = json!({"output":[
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"MULTI_NEEDLE first"}]},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"MULTI_NEEDLE second"}]}
        ]}).to_string();
        c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES('multi','assistant_response','now',?1,100)", [&payload])?;
        Ok(())
    }).await.unwrap();
    let first = history_page(root, "history", "MULTI_NEEDLE", 1, None).await;
    assert_eq!(first["ok"], true, "{first}");
    let token = first["result"]["next_cursor"].as_str().unwrap().to_owned();
    let second = history_page(root, "history", "MULTI_NEEDLE", 1, Some(token.clone())).await;
    assert_eq!(second["ok"], true, "{second}");
    assert_ne!(
        first["result"]["items"][0]["reference"],
        second["result"]["items"][0]["reference"]
    );
    db.call(|c| {
        c.execute("UPDATE node SET payload_json='{}' WHERE id='multi'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    let expired = history_page(root, "history", "MULTI_NEEDLE", 1, Some(token)).await;
    assert_eq!(
        expired["result"]["scope_errors"][0]["code"], "cursor_expired",
        "{expired}"
    );
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn legacy_utf8_chunks_remain_searchable_and_embeddable_after_migration() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (_, _, server) = proxy(root).await;
    init(root).await;
    std::fs::write(
        root.join("notes.md"),
        format!("{}復旧🙂", "あ".repeat(2300)),
    )
    .unwrap();
    add(root, "notes", "notes.md").await;
    assert_eq!(index(root, None, IndexMode::Keyword).await["ok"], true);
    {
        let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
        db.execute_batch("DROP TABLE source_chunk_hashes; ALTER TABLE chunks ADD COLUMN text TEXT; UPDATE chunks SET text=(SELECT CAST(substr(CAST(b.text AS BLOB),chunks.start+1,chunks.end-chunks.start) AS TEXT) FROM blocks b WHERE b.revision_id=chunks.revision_id AND b.ordinal=0); ALTER TABLE revisions DROP COLUMN reference; ALTER TABLE revisions DROP COLUMN reader; PRAGMA user_version=3;").unwrap();
    }
    {
        let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
        db.execute("UPDATE chunks SET text='corrupt' WHERE ordinal=0", [])
            .unwrap();
    }
    let rejected = call(root, RagCommand::Init).await;
    assert_eq!(rejected["error"]["code"], "index_incompatible");
    {
        let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
        db.execute_batch("UPDATE chunks SET text=(SELECT CAST(substr(CAST(b.text AS BLOB),chunks.start+1,chunks.end-chunks.start) AS TEXT) FROM blocks b WHERE b.revision_id=chunks.revision_id AND b.ordinal=0);").unwrap();
    }
    let migrated = call(root, RagCommand::Init).await;
    assert_eq!(migrated["ok"], true, "{migrated}");
    assert_eq!(migrated["result"]["migrated_from_schema"], 3);
    let indexed = index(root, None, IndexMode::Semantic).await;
    assert_eq!(indexed["ok"], true, "{indexed}");
    let result = search(root, "source:notes", "復旧", SearchMode::Keyword).await;
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 1);
    server.abort();
}

#[tokio::test]
async fn retiring_builtin_docs_preserves_embeddings_for_identical_registered_material() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, _, server) = proxy(root).await;
    let initialized = call(root, RagCommand::Init).await;
    assert_eq!(initialized["ok"], true, "{initialized}");
    std::fs::write(
        root.join("guide.md"),
        "# Recovery\n\nUse the saved result.\n",
    )
    .unwrap();
    add(root, "legacy", "guide.md").await;
    assert_eq!(
        index(root, Some("legacy"), IndexMode::Semantic).await["ok"],
        true
    );
    let before = requests.load(Ordering::SeqCst);
    assert!(before > 0);
    {
        let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF;
           UPDATE documents SET source_id='@docs' WHERE source_id=(SELECT id FROM sources WHERE name='legacy');
           UPDATE source_chunk_hashes SET source_id='@docs' WHERE source_id=(SELECT id FROM sources WHERE name='legacy');
           UPDATE sources SET id='@docs',name='@docs',kind='builtin',root='' WHERE name='legacy';
           ALTER TABLE revisions DROP COLUMN reference; ALTER TABLE revisions DROP COLUMN reader; PRAGMA user_version=5;").unwrap();
    }
    let migrated = call(root, RagCommand::Init).await;
    assert_eq!(migrated["ok"], true, "{migrated}");
    let old = search(root, "docs", "recovery", SearchMode::Semantic).await;
    assert_eq!(old["result"]["scope_errors"][0]["code"], "scope_invalid");
    assert_eq!(
        index(root, Some("@docs"), IndexMode::Semantic).await["error"]["code"],
        "source_not_found"
    );
    add(root, "shellboy", "guide.md").await;
    let indexed = index(root, Some("shellboy"), IndexMode::Semantic).await;
    assert_eq!(indexed["ok"], true, "{indexed}");
    assert_eq!(
        requests.load(Ordering::SeqCst),
        before,
        "migration retains paid chunk embeddings"
    );
    let found = search(root, "source:shellboy", "recovery", SearchMode::Semantic).await;
    assert_eq!(found["ok"], true, "{found}");
    assert!(!found["result"]["items"].as_array().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn successful_semantic_scope_breaks_provider_failure_streak_without_extra_authorization() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, fail_at, server) = proxy(root).await;
    init(root).await;
    let mut scopes = Vec::new();
    for i in 0..7 {
        let name = format!("scope{i}");
        std::fs::create_dir(root.join(&name)).unwrap();
        std::fs::write(
            root.join(&name).join("note.md"),
            format!("unique scope {i}"),
        )
        .unwrap();
        add(root, &name, &name).await;
        scopes.push(format!("source:{name}"));
    }
    assert_eq!(index(root, None, IndexMode::Semantic).await["ok"], true);
    requests.store(0, Ordering::SeqCst);
    fail_at.store(usize::MAX - 2, Ordering::SeqCst);
    let result = call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: "explicit bounded query".into(),
            scope: scopes.clone(),
            mode: SearchMode::Semantic,
            limit: 10,
            cursor: None,
        },
    )
    .await;
    assert_eq!(
        requests.load(Ordering::SeqCst),
        2,
        "the first success supplies all remaining equivalent queries: {result}"
    );
    let errors = result["result"]["scope_errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["code"], "embedding_failed");
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 6);
    requests.store(0, Ordering::SeqCst);
    fail_at.store(usize::MAX - 3, Ordering::SeqCst);
    let stopped = call(
        root,
        RagCommand::Search {
            shared: vec![],
            query: "another explicit query".into(),
            scope: scopes,
            mode: SearchMode::Semantic,
            limit: 10,
            cursor: None,
        },
    )
    .await;
    assert_eq!(
        requests.load(Ordering::SeqCst),
        3,
        "three consecutive failures stop later scopes: {stopped}"
    );
    let errors = stopped["result"]["scope_errors"].as_array().unwrap();
    assert_eq!(
        errors
            .iter()
            .filter(|e| e["code"] == "embedding_paused")
            .count(),
        4
    );
    server.abort();
}

#[tokio::test]
async fn successful_derived_revision_breaks_provider_failure_streak_and_retry_reuses_cache() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, fail_at, server) = proxy(root).await;
    init(root).await;
    for i in 0..7 {
        let text = root.join(format!("explanation{i}.md"));
        std::fs::write(&text, format!("unique derived body {i}")).unwrap();
        let ingested = call(
            root,
            RagCommand::Ingest {
                id: format!("explanation{i}"),
                source_file: text.clone(),
                kind: shellboy::rag::IngestKind::LlmExplanation,
                text_file: Some(text),
                text_stdin: false,
                metadata_file: None,
            },
        )
        .await;
        assert_eq!(ingested["ok"], true, "{ingested}");
    }
    fail_at.store(usize::MAX - 2, Ordering::SeqCst);
    let partial = index(root, Some("derived"), IndexMode::Semantic).await;
    assert_eq!(
        requests.load(Ordering::SeqCst),
        7,
        "successful derived revisions must break the streak: {partial}"
    );
    assert_eq!(partial["result"]["failure_count"], 4);
    assert_eq!(partial["result"]["deferred"], 0);
    assert_eq!(partial["result"]["embedding_paused"], false);
    fail_at.store(usize::MAX, Ordering::SeqCst);
    assert_eq!(
        index(root, Some("derived"), IndexMode::Semantic).await["ok"],
        true
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        11,
        "retry only the four failed authorized revisions"
    );
    assert_eq!(
        index(root, Some("derived"), IndexMode::Semantic).await["ok"],
        true
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        11,
        "all successful batches remain cached"
    );
    server.abort();
}

#[tokio::test]
async fn history_semantic_streams_large_raw_spans_and_preserves_valid_hits() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use shellboy::{config::Config, index::IndexService, storage::DbWorker};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, _, server) = proxy(root).await;
    std::fs::create_dir(root.join("data")).unwrap();
    let db = DbWorker::open(root.join("data/shellboy.db")).await.unwrap();
    db.call(|c| {
        c.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('t','/tmp','/tmp/AGENTS.md','fixture','model','now');
        INSERT INTO run(id,thread_id,state,created_at)VALUES('r','t','completed','now');
        INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','t','r','completed','now');
        INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn'),'a','turn',0,0,'fixture','model',0,'completed','{}','now');
        INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('g','a','turn','completed','now');
        INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('g','large',0,'shell','{}','completed','large');
        INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,saved_sequence,exit_code,output_complete,started_at,ended_at)VALUES('large','r','turn','large','exited','/tmp','{}','UTF-8','UTF-8','closed',1,0,1,'now','now');")?;
        for (id, kind, payload) in [
            ("large", "tool_result", json!({"item":{"type":"function_call_output","call_id":"large","output":"NEAR canonical tool result"}})),
            ("normal", "user", json!({"role":"user","content":[{"type":"input_text","text":"NEAR ordinary history"}]})),
        ] {
            let payload = payload.to_string();
            let hash = Sha256::digest(payload.as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
            c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES(?1,?2,'now',?3,?4,?5)",rusqlite::params![id,kind,payload,payload.len() as i64,hash])?;
        }
        c.execute("INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('g','large','large','completed')", [])?;
        c.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at)VALUES('large',0,'stdout',0,?1,'now')",["NEAR あ境界".as_bytes()])?;
        Ok(())
    }).await.unwrap();
    let mut config =
        Config::parse(&std::fs::read_to_string(root.join("config.toml")).unwrap()).unwrap();
    // This test indexes a tool result, which is not an automatic kind by default.
    config.indexing.auto_kinds = vec!["user".into(), "tool_result".into()];
    let service = IndexService::new(db.clone(), Arc::new(config));
    service
        .enqueue_new(&["large".into(), "normal".into()])
        .await
        .unwrap();
    while service
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    let small = search(root, "history", "NEAR", SearchMode::Hybrid).await;
    assert_eq!(small["ok"], true, "{small}");
    let raw = small["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["location"]["body_kind"] == "tool_raw")
        .unwrap();
    assert!(
        raw["location"]["range"].is_null(),
        "small full-body references remain compatible with keyword fusion"
    );
    let reference = raw["reference"].as_str().unwrap();
    let got = call(
        root,
        RagCommand::Get {
            reference: reference.into(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["result"]["text"], "NEAR あ境界");

    // Seed a completed, valid tail span directly: this is the same saved index
    // representation as backfill, without thousands of irrelevant HTTP calls.
    const PREFIX: usize = 17 * 1024 * 1024;
    db.call(|c| {
        let mut bytes = vec![b'x'; PREFIX];
        bytes.extend_from_slice("NEAR あ境界".as_bytes());
        c.execute("UPDATE output_chunk SET bytes=?1 WHERE execution_id='large'",[bytes])?;
        c.execute("UPDATE embedding_job SET span_start=span_start+?1,span_end=span_end+?1 WHERE body_kind='tool_raw'",[PREFIX as i64])?;
        c.execute("UPDATE embedding_chunk SET span_start=span_start+?1,span_end=span_end+?1 WHERE job_id IN(SELECT id FROM embedding_job WHERE body_kind='tool_raw')",[PREFIX as i64])?;
        Ok(())
    }).await.unwrap();
    let before_queries = requests.load(Ordering::SeqCst);
    let found = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(found["ok"], true, "{found}");
    let items = found["result"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|hit| hit["location"]["node_id"] == "normal")
    );
    let raw = items
        .iter()
        .find(|hit| hit["location"]["body_kind"] == "tool_raw")
        .unwrap();
    assert_eq!(raw["location"]["range"]["start"], PREFIX);
    assert_eq!(raw["excerpt"], "NEAR あ境界");
    let reference = raw["reference"].as_str().unwrap().to_owned();
    let got = call(
        root,
        RagCommand::Get {
            reference: reference.clone(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["ok"], true, "{got}");
    assert_eq!(got["result"]["text"], "NEAR あ境界");
    assert_eq!(
        requests.load(Ordering::SeqCst),
        before_queries + 1,
        "only query embedding, no source reindex/get embedding"
    );
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&reference)
        .unwrap();
    let witness: Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(witness["witness"]["raw"]["range"], raw["location"]["range"]);

    // A legal splitter can produce spans larger than the retrieval window.
    // Hash the complete span, but retain and page only its first 64K characters.
    db.call(|c| {
        let mut bytes = vec![b'x'; PREFIX];
        bytes.extend_from_slice("NEAR あ境界".as_bytes());
        let hash = Sha256::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
        let end = PREFIX + "NEAR あ境界".chars().count();
        c.execute("UPDATE embedding_job SET span_start=0,span_end=?1,source_hash=?2 WHERE body_kind='tool_raw'",rusqlite::params![end as i64,hash])?;
        c.execute("UPDATE embedding_chunk SET span_start=0,span_end=?1,content_hash=?2 WHERE job_id IN(SELECT id FROM embedding_job WHERE body_kind='tool_raw')",rusqlite::params![end as i64,hash])?;
        Ok(())
    }).await.unwrap();
    let wide = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(wide["ok"], true, "{wide}");
    let raw = wide["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["location"]["body_kind"] == "tool_raw")
        .unwrap();
    assert_eq!(raw["location"]["range"], json!({"start":0,"end":65536}));
    assert!(raw["location"]["indexed_range"]["end"].as_u64().unwrap() > 16 * 1024 * 1024);
    let wide_reference = raw["reference"].as_str().unwrap().to_owned();
    let got = call(
        root,
        RagCommand::Get {
            reference: wide_reference.clone(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(got["result"]["text"].as_str().unwrap().len(), 65536);

    // Corruption outside the returned prefix still invalidates the indexed
    // span. It must not become an apparently successful empty/partial hit.
    db.call(|c| {
        let mut bytes = vec![b'x'; PREFIX];
        bytes.extend_from_slice("NEAR い境界".as_bytes());
        c.execute(
            "UPDATE output_chunk SET bytes=?1 WHERE execution_id='large'",
            [bytes],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let corrupt = search(root, "history", "NEAR", SearchMode::Semantic).await;
    assert_eq!(corrupt["ok"], false, "{corrupt}");
    assert_eq!(
        corrupt["result"]["scope_errors"][0]["code"],
        "revision_unavailable"
    );
    let stale = call(
        root,
        RagCommand::Get {
            reference,
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(stale["error"]["code"], "revision_unavailable");
    db.call(|c| { c.execute("UPDATE shell_execution SET retention_generation=retention_generation+1 WHERE id='large'", [])?; Ok(()) }).await.unwrap();
    let expired = call(
        root,
        RagCommand::Get {
            reference: wide_reference,
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(expired["error"]["code"], "revision_unavailable");
    db.shutdown().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn large_original_keeps_observed_and_claimed_hashes_and_survives_original_removal() {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    init(root).await;
    let original = root.join("original.pdf");
    std::fs::File::create(&original)
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();
    let expected = Sha256::digest(std::fs::read(&original).unwrap())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    std::fs::write(
        root.join("summary.md"),
        "SYNTHETIC_DERIVED_SUMMARY 日本語の外部解釈",
    )
    .unwrap();
    std::fs::write(root.join("metadata.json"), json!({"model":"fixture-model","generated_at":"2026-10-28T00:00:00Z","source_format":"application/pdf","source_hash":"generation-input-claim","review_required":true}).to_string()).unwrap();
    let ingested = call(
        root,
        RagCommand::Ingest {
            id: "external-summary".into(),
            source_file: original.clone(),
            kind: shellboy::rag::IngestKind::LlmExplanation,
            text_file: Some(root.join("summary.md")),
            text_stdin: false,
            metadata_file: Some(root.join("metadata.json")),
        },
    )
    .await;
    assert_eq!(ingested["ok"], true, "{ingested}");
    std::fs::remove_file(original).unwrap();
    let found = search(
        root,
        "source:derived",
        "SYNTHETIC_DERIVED_SUMMARY",
        SearchMode::Keyword,
    )
    .await;
    assert_eq!(found["ok"], true, "{found}");
    let item = &found["result"]["items"][0];
    assert_eq!(item["kind"], "llm-explanation");
    let source = &item["provenance"]["source"];
    assert_eq!(
        source["original_path"],
        root.join("original.pdf").to_string_lossy().as_ref()
    );
    assert_eq!(source["observed_original_hash"], expected);
    assert_eq!(source["original_hash_claim"], "generation-input-claim");
    assert_eq!(source["metadata"]["review_required"], true);
    assert_ne!(
        source["derived_body_hash"],
        source["observed_original_hash"]
    );
    let fetched = call(
        root,
        RagCommand::Get {
            reference: item["reference"].as_str().unwrap().into(),
            limit_bytes: 65536,
            cursor: None,
        },
    )
    .await;
    assert_eq!(fetched["ok"], true, "{fetched}");
    assert!(
        fetched
            .to_string()
            .contains("at_ingest_not_proof_of_generation_input")
    );
    assert!(fetched.to_string().contains("SYNTHETIC_DERIVED_SUMMARY"));
}

#[tokio::test]
async fn previously_extracted_office_revision_becomes_removed_without_a_failure() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("materials")).unwrap();
    std::fs::write(root.join("materials/legacy.md"), "OLD_OFFICE_DERIVED_TEXT").unwrap();
    init(root).await;
    add(root, "notes", "materials").await;
    assert_eq!(
        index(root, Some("notes"), IndexMode::Keyword).await["ok"],
        true
    );
    // Represent a prior native PDF extraction in the same persisted schema.
    let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
    db.execute(
        "UPDATE documents SET key='legacy.pdf' WHERE key='legacy.md'",
        [],
    )
    .unwrap();
    db.execute("UPDATE revisions SET extractor='xberg:1.3.10'", [])
        .unwrap();
    std::fs::rename(
        root.join("materials/legacy.md"),
        root.join("materials/legacy.pdf"),
    )
    .unwrap();
    let result = index(root, Some("notes"), IndexMode::Keyword).await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["result"]["removed"], 1);
    assert_eq!(result["result"]["failure_count"], 0);
    assert_eq!(
        result["result"]["sources"][0]["selection"]["unsupported"],
        1
    );
    assert_eq!(
        search(
            root,
            "source:notes",
            "OLD_OFFICE_DERIVED_TEXT",
            SearchMode::Keyword
        )
        .await["result"]["items"],
        json!([])
    );
}

#[tokio::test]
async fn scoped_history_deleted_during_query_embedding_reports_thread_not_found() {
    use shellboy::{config::Config, index::IndexService, storage::DbWorker};
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let (gate, mut arrivals) = mpsc::channel(1);
    let (requests, _, server) = proxy_with_gate(root, Some(gate)).await;
    std::fs::create_dir(root.join("data")).unwrap();
    let db = DbWorker::open(root.join("data/shellboy.db")).await.unwrap();
    db.call(|db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('selected','/','/a','fixture','synthetic','now');")?;
        let payload = json!({"role":"user","content":[{"type":"input_text","text":"NEAR retained original"}]}).to_string();
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes)VALUES('selected-node','user','now',?1,?2)",rusqlite::params![payload,payload.len() as i64])?;
        db.execute_batch("INSERT INTO thread_path(thread_id,ordinal,node_id)VALUES('selected',0,'selected-node');")?;
        Ok(())
    }).await.unwrap();
    let config =
        Config::parse(&std::fs::read_to_string(root.join("config.toml")).unwrap()).unwrap();
    let index = IndexService::new(db.clone(), Arc::new(config));
    index.enqueue_new(&["selected-node".into()]).await.unwrap();
    while index
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    let requests_before = requests.load(Ordering::SeqCst);
    let directory = root.to_owned();
    let pending = tokio::spawn(async move {
        search(
            &directory,
            "history:selected",
            "DELAY NEAR",
            SearchMode::Semantic,
        )
        .await
    });
    let release = held_query(&mut arrivals).await;
    db.call(|db| {
        db.execute("UPDATE thread SET deleted_at='now' WHERE id='selected'", [])?;
        Ok(())
    })
    .await
    .unwrap();
    release.send(()).unwrap();
    let found = crate::test_watchdog::watchdog("tests/rag_store.rs: scoped_history_deleted_during_query_embedding_reports_thread_not_found", pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found["ok"], false, "{found}");
    assert_eq!(
        found["result"]["scope_errors"][0]["code"], "thread_not_found",
        "{found}"
    );
    assert_eq!(found["result"]["items"], json!([]));
    assert_eq!(
        requests.load(Ordering::SeqCst),
        requests_before + 1,
        "deletion does not retry embedding"
    );
    db.shutdown().await.unwrap();
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}

#[tokio::test]
async fn docs_index_exports_to_a_stable_generic_rag_source() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (requests, _, provider) = proxy(root).await;
    let data = root.join("data");
    let index = || {
        shellboy::docs::index(
            vec!["shellboy".into()],
            false,
            false,
            Some(root.join("config.toml")),
            Some(data.clone()),
            root,
        )
    };
    let first = index().await;
    assert_eq!(first["ok"], true, "{first}");
    let registration = &first["result"]["sources"][0]["registration"]["result"];
    let id = registration["source_id"].as_str().unwrap();
    let export = data.join("docs-export/shellboy");
    assert_eq!(
        Path::new(registration["root"].as_str().unwrap()),
        export.canonicalize().unwrap()
    );
    let paid = requests.load(Ordering::SeqCst);
    assert!(paid > 0);

    let second = index().await;
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(
        second["result"]["sources"][0]["registration"]["result"]["source_id"],
        id
    );
    assert_eq!(
        requests.load(Ordering::SeqCst),
        paid,
        "unchanged guides reuse their saved chunks"
    );
    let found = execute(
        RagOptions {
            db: None,
            command: RagCommand::Search {
                shared: vec![],
                query: "recovery".into(),
                scope: vec!["source:shellboy".into()],
                mode: SearchMode::Semantic,
                limit: 5,
                cursor: None,
            },
        },
        Some(root.join("config.toml")),
        Some(data.clone()),
        root,
    )
    .await;
    assert_eq!(found["ok"], true, "{found}");
    let reference = found["result"]["items"][0]["reference"].as_str().unwrap();
    let read = execute(
        RagOptions {
            db: None,
            command: RagCommand::Get {
                reference: reference.into(),
                limit_bytes: 512,
                cursor: None,
            },
        },
        Some(root.join("config.toml")),
        Some(data.clone()),
        root,
    )
    .await;
    assert_eq!(read["ok"], true, "{read}");
    assert!(!read["result"]["text"].as_str().unwrap().is_empty());

    std::fs::write(export.join("user-owned.md"), "do not touch").unwrap();
    let refused = index().await;
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["result"]["sources"][0]["export"]["ok"], false);
    assert!(export.join("user-owned.md").is_file());
    provider.abort();
}

#[tokio::test]
async fn shared_semantic_search_uses_matching_spaces_and_reports_incompatible_ones() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path().join("personal");
    let compatible = dir.path().join("compatible");
    let mismatch = dir.path().join("mismatch");
    for root in [&personal, &compatible, &mismatch] {
        std::fs::create_dir(root).unwrap();
    }
    let (gate, mut arrivals) = mpsc::channel(1);
    let (requests, _, fixture) = proxy_with_gate(&personal, Some(gate)).await;
    let config = std::fs::read_to_string(personal.join("config.toml")).unwrap();
    std::fs::write(
        compatible.join("config.toml"),
        config.replace("fixture", "other_alias"),
    )
    .unwrap();
    std::fs::write(
        mismatch.join("config.toml"),
        config.replace("model='synthetic'", "model='other_model'"),
    )
    .unwrap();
    for (root, text) in [
        (&personal, "release personal"),
        (&compatible, "release shared"),
        (&mismatch, "release mismatch"),
    ] {
        init(root).await;
        std::fs::write(root.join("note.txt"), text).unwrap();
        assert_eq!(
            call(
                root,
                RagCommand::Source {
                    command: SourceCommand::Add {
                        path: "note.txt".into(),
                        name: "notes".into(),
                        exclude: vec![],
                        clear_excludes: false,
                        portable: true,
                    }
                }
            )
            .await["ok"],
            true
        );
        let indexed = index(root, None, IndexMode::Semantic).await;
        assert_eq!(indexed["ok"], true, "{indexed}");
    }
    let mismatched = format!("changed={}", mismatch.join("knowledge.db").display());
    let matching = format!("compatible={}", compatible.join("knowledge.db").display());
    let search = |mode, shared, query: &str| RagCommand::Search {
        shared,
        mode,
        cursor: None,
        scope: vec![],
        query: query.into(),
        limit: 10,
    };
    let before = requests.load(Ordering::SeqCst);
    let result = call(
        &personal,
        search(
            SearchMode::Hybrid,
            vec![matching.clone(), mismatched.clone()],
            "release",
        ),
    )
    .await;
    assert_eq!(result["ok"], true, "{result}");
    let status = |v: &Value, name: &str| {
        v["result"]["store_status"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["store"] == name)
            .unwrap()["state"]
            .clone()
    };
    assert_eq!(status(&result, "compatible"), "ok");
    assert_eq!(status(&result, "changed"), "keyword_only");
    assert!(
        result["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["store"] == "compatible" && hit["method"] == "hybrid")
    );
    assert_eq!(requests.load(Ordering::SeqCst), before + 1);
    // The only shared store in this query is incompatible, and the personal
    // store has no material. No store authorizes a provider call.
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    std::fs::write(empty.join("config.toml"), config).unwrap();
    let result = call(
        &empty,
        search(SearchMode::Semantic, vec![mismatched], "release"),
    )
    .await;
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(status(&result, "changed"), "rebuild_needed");
    assert_eq!(requests.load(Ordering::SeqCst), before + 1);
    let result = call(
        &empty,
        search(SearchMode::Hybrid, vec![matching.clone()], "WIDER_QUERY"),
    )
    .await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(status(&result, "compatible"), "keyword_only");
    assert!(result["result"]["items"].as_array().unwrap().is_empty());
    assert_eq!(requests.load(Ordering::SeqCst), before + 2);
    let delayed = search(SearchMode::Semantic, vec![matching], "DELAY release");
    let publish = async {
        let release = held_query(&mut arrivals).await;
        std::fs::write(personal.join("note.txt"), "new personal publication").unwrap();
        assert_eq!(
            index(&personal, None, IndexMode::Semantic).await["ok"],
            true
        );
        let db = rusqlite::Connection::open(personal.join("knowledge.db")).unwrap();
        let busy: i64 = db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(busy, 0, "reader pinned the WAL during embedding");
        release.send(()).unwrap();
    };
    let (result, ()) = tokio::join!(call(&personal, delayed), publish);
    assert_eq!(status(&result, "personal"), "ok", "{result}");
    assert!(
        result["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["store"] == "personal"
                && hit["excerpt"]
                    .as_str()
                    .unwrap()
                    .contains("release personal"))
    );
    fixture.abort();
    assert!(fixture.await.unwrap_err().is_cancelled());
}
