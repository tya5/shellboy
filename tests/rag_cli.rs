//! Native standalone CLI: synthetic materials only, no server or credentials.
use serde_json::Value;
use std::path::Path;

fn call(root: &Path, args: &[&str], success: bool) -> Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .current_dir(root)
        .env_clear()
        .arg("--data-dir")
        .arg(root.join("data"))
        .arg("--config")
        .arg(root.join("not-configured.toml"))
        .arg("rag")
        .arg("--db")
        .arg(root.join("knowledge.db"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], success, "{value}");
    value
}
fn setup(root: &Path) {
    std::fs::create_dir(root.join("materials")).unwrap();
    std::fs::write(
        root.join("materials/notes.md"),
        "初期の復旧手順 SHELLBOY_KNOWLEDGE_OLD 100%_literal",
    )
    .unwrap();
    call(root, &["init"], true);
    call(
        root,
        &["source", "add", "materials", "--name", "notes"],
        true,
    );
    call(root, &["index", "--source", "notes"], true);
}
fn search(root: &Path, query: &str) -> Value {
    call(
        root,
        &["search", "--scope", "source:notes", "--query", query],
        true,
    )
}

#[test]
fn retired_docs_scope_does_not_create_a_database() {
    let root = tempfile::tempdir().unwrap();
    let result = call(
        root.path(),
        &["search", "--scope", "docs", "--query", "recovery"],
        false,
    );
    assert_eq!(result["result"]["scope_errors"][0]["code"], "scope_invalid");
    assert!(!root.path().join("knowledge.db").exists());
    assert!(!root.path().join("data").exists());
}

#[test]
fn file_locators_leave_original_reads_to_the_filesystem() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    let found = search(root, "SHELLBOY_KNOWLEDGE_OLD");
    let hit = &found["result"]["items"][0];
    let locator = hit["ref"].as_str().unwrap();
    assert!(locator.starts_with("file:") && locator.ends_with("/notes.md"));
    let path = Path::new(hit["owner_read"]["path"].as_str().unwrap());
    let bytes = std::fs::read(path).unwrap();
    use sha2::{Digest, Sha256};
    assert_eq!(
        hit["indexed_fingerprint"],
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    std::fs::remove_file(path).unwrap();
    let token = hit["reference"].as_str().unwrap();
    let saved = call(root, &["get", "--ref", token], true);
    assert_eq!(saved["result"]["text"], String::from_utf8(bytes).unwrap());
    let again = search(root, "SHELLBOY_KNOWLEDGE_OLD");
    assert_eq!(again["result"]["items"][0]["excerpt"], hit["excerpt"]);
}

#[test]
fn directly_registered_file_advertises_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("direct.md"), "direct fixture contents").unwrap();
    call(root, &["init"], true);
    call(
        root,
        &["source", "add", "direct.md", "--name", "notes"],
        true,
    );
    call(root, &["index", "--source", "notes"], true);
    let hits = search(root, "direct fixture");
    let hit = &hits["result"]["items"][0];
    let path = hit["owner_read"]["path"].as_str().unwrap();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "direct fixture contents"
    );
}

#[test]
fn literal_japanese_search_diff_sync_saved_revision_and_unregister_preserve_originals() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    let result = search(root, "復旧");
    let reference = result["result"]["items"][0]["reference"].as_str().unwrap();
    assert_eq!(
        search(root, "100%_literal")["result"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        search(root, "100anythingliteral")["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(root, &["index", "--source", "notes"], true)["result"]["changed"],
        0
    );
    std::fs::write(
        root.join("materials/notes.md"),
        "変更した再開手順 SHELLBOY_KNOWLEDGE_NEW",
    )
    .unwrap();
    call(root, &["index", "--source", "notes", "--dry-run"], true);
    assert!(
        !search(root, "SHELLBOY_KNOWLEDGE_OLD")["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let saved = call(root, &["get", "--ref", reference], true);
    assert!(
        saved["result"]["text"]
            .as_str()
            .unwrap()
            .contains("SHELLBOY_KNOWLEDGE_OLD")
    );
    call(root, &["index", "--source", "notes"], true);
    assert!(
        search(root, "SHELLBOY_KNOWLEDGE_OLD")["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let expired = call(root, &["get", "--ref", reference], false);
    assert_eq!(expired["error"]["code"], "revision_unavailable");
    std::fs::rename(
        root.join("materials/notes.md"),
        root.join("materials/renamed.md"),
    )
    .unwrap();
    let renamed = call(root, &["index", "--source", "notes"], true);
    assert_eq!(renamed["result"]["removed"], 1);
    assert_eq!(
        search(root, "SHELLBOY_KNOWLEDGE_NEW")["result"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    std::fs::remove_file(root.join("materials/renamed.md")).unwrap();
    let deleted = call(root, &["index", "--source", "notes"], true);
    assert_eq!(deleted["result"]["removed"], 1);
    assert!(
        search(root, "SHELLBOY_KNOWLEDGE_NEW")["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        call(root, &["get", "--ref", reference], false)["error"]["code"],
        "revision_unavailable"
    );
    std::fs::write(
        root.join("materials/notes.md"),
        "変更した再開手順 SHELLBOY_KNOWLEDGE_NEW",
    )
    .unwrap();
    call(root, &["index", "--source", "notes"], true);
    call(root, &["source", "remove", "--source", "notes"], true);
    assert_eq!(
        std::fs::read_to_string(root.join("materials/notes.md")).unwrap(),
        "変更した再開手順 SHELLBOY_KNOWLEDGE_NEW"
    );
    let removed = call(root, &["get", "--ref", reference], false);
    assert_eq!(removed["error"]["code"], "revision_unavailable");
    assert!(!root.join("data").exists());
}

#[test]
fn missing_source_root_retains_the_published_revision_and_reports_failure() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    std::fs::rename(root.join("materials"), root.join("temporarily-offline")).unwrap();
    let result = call(root, &["index", "--source", "notes"], false);
    assert!(result["result"]["partial_failure"] == true || result["error"]["code"].is_string());
    assert!(
        !search(root, "SHELLBOY_KNOWLEDGE_OLD")["result"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn external_explanations_are_idempotent_and_not_overwritten_by_file_sync() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    std::fs::write(
        root.join("explanation.md"),
        "外部生成済み SHELLBOY_DERIVED_V1",
    )
    .unwrap();
    let words = [
        "ingest",
        "--id",
        "explanation",
        "--source-file",
        "materials/notes.md",
        "--kind",
        "llm-explanation",
        "--text-file",
        "explanation.md",
    ];
    let first = call(root, &words, true);
    let found = call(
        root,
        &[
            "search",
            "--scope",
            "source:derived",
            "--query",
            "SHELLBOY_DERIVED_V1",
        ],
        true,
    );
    let reference = found["result"]["items"][0]["reference"].as_str().unwrap();
    {
        // Build the previous schema shape without changing any saved identity or payload.
        let db = rusqlite::Connection::open(root.join("knowledge.db")).unwrap();
        db.execute_batch("ALTER TABLE revisions DROP COLUMN reader; ALTER TABLE revisions DROP COLUMN reference; PRAGMA user_version=6;").unwrap();
    }
    let again = call(root, &words, true);
    assert_eq!(
        first["result"]["document_id"],
        again["result"]["document_id"]
    );
    assert_eq!(first["result"]["revision"], again["result"]["revision"]);
    assert_eq!(again["result"]["created"], false);
    call(root, &["index"], true);
    let mut cursor: Option<String> = None;
    let mut text = String::new();
    loop {
        let mut words = vec!["get", "--ref", reference, "--limit-bytes", "7"];
        if let Some(value) = &cursor {
            words.extend(["--cursor", value]);
        }
        let page = call(root, &words, true);
        text.push_str(page["result"]["text"].as_str().unwrap());
        cursor = page["result"]["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(text, "外部生成済み SHELLBOY_DERIVED_V1");
}

#[test]
fn semantic_mode_requires_configuration_and_does_not_implicitly_fall_back() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    let value = call(
        root,
        &[
            "search",
            "--scope",
            "source:notes",
            "--query",
            "復旧",
            "--mode",
            "semantic",
        ],
        false,
    );
    assert!(
        value["result"]["items"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
}

#[test]
fn keyword_match_crosses_chunk_boundaries_and_reference_cursors_cannot_be_swapped() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    setup(root);
    let text = format!(
        "{}SHELLBOY_CROSS_BOUNDARY_V1{}",
        "界".repeat(1995),
        "終".repeat(40)
    );
    std::fs::write(root.join("materials/notes.md"), &text).unwrap();
    call(root, &["index"], true);
    let found = search(root, "SHELLBOY_CROSS_BOUNDARY_V1");
    let reference = found["result"]["items"][0]["reference"].as_str().unwrap();
    let page = call(
        root,
        &["get", "--ref", reference, "--limit-bytes", "7"],
        true,
    );
    let cursor = page["result"]["next_cursor"].as_str().unwrap();
    std::fs::write(
        root.join("materials/other.md"),
        "別の復旧文書 SHELLBOY_OTHER_V1",
    )
    .unwrap();
    call(root, &["index"], true);
    let other = search(root, "SHELLBOY_OTHER_V1");
    let other_ref = other["result"]["items"][0]["reference"].as_str().unwrap();
    let failure = call(
        root,
        &["get", "--ref", other_ref, "--cursor", cursor],
        false,
    );
    assert_eq!(failure["error"]["code"], "cursor_expired");
    assert_eq!(found["result"]["items"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn history_reader_works_with_live_and_stopped_owner_and_expires_replaced_db() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let config = root.join("owner.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n").unwrap();
    let owner = shellboy::app::DataOwner::start(Some(config), Some(root.join("data")), root.into())
        .await
        .unwrap();
    owner.db.call(|db| {
        let tx = db.transaction()?;
        tx.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/','/AGENTS.md','fixture','fixture','now')", [])?;
        shellboy::history::append_node(&tx, "thread", "history-source", None, "user", &serde_json::json!({"role":"user","content":[{"type":"input_text","text":"履歴復旧 SHELLBOY_READ_ONLY_HISTORY_V1"}]}), "now")?;
        tx.commit()?; Ok(())
    }).await.unwrap();
    let args = [
        "search",
        "--scope",
        "history",
        "--query",
        "SHELLBOY_READ_ONLY_HISTORY_V1",
    ];
    let live = call(root, &args, true);
    assert_eq!(live["result"]["items"][0]["ref"], "history:history-source");
    let control = shellboy::control::Control::new(&owner, root.into());
    control.start().await.unwrap();
    let (send, receive) = tokio::sync::mpsc::channel(8);
    let server = shellboy::ipc::LocalServer::bind(&owner, send)
        .await
        .unwrap();
    let serving = tokio::spawn(control.clone().serve(receive));
    let hit = &live["result"]["items"][0];
    let advertised = hit["owner_read"]["args"].as_array().unwrap();
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .current_dir(root)
        .env_clear()
        .args(advertised.iter().map(|arg| arg.as_str().unwrap()))
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let read: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        read["result"]["text"]
            .as_str()
            .unwrap()
            .contains("SHELLBOY_READ_ONLY_HISTORY_V1")
    );
    let fingerprint = read["result"]["fingerprint"].as_str().unwrap();
    assert_eq!(hit["indexed_fingerprint"], fingerprint);
    server.shutdown().await.unwrap();
    serving.await.unwrap();
    control.shutdown().await.unwrap();
    let reference = live["result"]["items"][0]["reference"].as_str().unwrap();
    assert_eq!(
        live["result"]["items"][0]["provenance"]["current_thread_paths"][0],
        "thread"
    );
    call(root, &["get", "--ref", reference], true);
    owner.shutdown().await.unwrap();
    let stopped = call(root, &args, true);
    assert_eq!(
        live["result"]["items"][0]["reference"],
        stopped["result"]["items"][0]["reference"]
    );
    let db = root.join("data/shellboy.db");
    std::fs::copy(&db, root.join("replacement.db")).unwrap();
    std::fs::rename(root.join("replacement.db"), &db).unwrap();
    let replaced = call(root, &["get", "--ref", reference], false);
    assert_eq!(replaced["error"]["code"], "revision_unavailable");
    assert!(!root.join("knowledge.db").exists());
}

#[test]
fn bundled_guide_preview_does_not_initialize_or_export() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .current_dir(root)
        .env_clear()
        .args([
            "--config",
            "config.toml",
            "--data-dir",
            "data",
            "docs",
            "index",
            "--source",
            "shellboy",
            "--dry-run",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(preview["result"]["sources"][0]["files"].as_u64().unwrap() > 0);
    assert!(preview["result"]["sources"][0]["bytes"].as_u64().unwrap() > 0);
    assert_eq!(preview["result"]["embedding_may_charge"], true);
    assert!(!root.join("data").exists());
}

#[tokio::test]
async fn history_keyword_cursor_round_trips_through_cli() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("data")).unwrap();
    let db = shellboy::storage::DbWorker::open(root.join("data/shellboy.db"))
        .await
        .unwrap();
    db.call(|c| {
        let payload = serde_json::json!({"role":"user","content":[{"type":"input_text","text":"CLI復旧"}]}).to_string();
        for n in 0..3 {
            c.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes) VALUES(?1,'user','now',?2,100)", rusqlite::params![format!("cli-{n}"), payload])?;
        }
        Ok(())
    }).await.unwrap();
    let first = call(
        root,
        &[
            "search", "--scope", "history", "--mode", "keyword", "--query", "復旧", "--limit", "1",
        ],
        true,
    );
    let cursor = first["result"]["next_cursor"].as_str().unwrap();
    let second = call(
        root,
        &[
            "search", "--scope", "history", "--mode", "keyword", "--query", "復旧", "--limit", "1",
            "--cursor", cursor,
        ],
        true,
    );
    assert_ne!(
        first["result"]["items"][0]["reference"],
        second["result"]["items"][0]["reference"]
    );
    db.shutdown().await.unwrap();
}

#[test]
fn portable_snapshot_moves_and_fuses_with_personal_knowledge() {
    let temp = tempfile::tempdir().unwrap();
    let builder = temp.path().join("builder");
    let checkout = temp.path().join("fresh checkout #1");
    let personal = temp.path().join("personal");
    for dir in [&builder, &checkout, &personal] {
        std::fs::create_dir_all(dir.join("knowledge")).unwrap();
    }
    for dir in [&builder, &personal] {
        std::fs::write(dir.join("knowledge/common.md"), "release common").unwrap();
        std::fs::write(
            dir.join("knowledge/variant.md"),
            format!(
                "release version in {}",
                dir.file_name().unwrap().to_str().unwrap()
            ),
        )
        .unwrap();
    }
    std::fs::write(builder.join("knowledge/shared.md"), "release shared").unwrap();
    for dir in [&builder, &personal] {
        call(dir, &["init"], true);
        call(
            dir,
            &[
                "source",
                "add",
                "knowledge",
                "--name",
                "handbook",
                "--portable",
            ],
            true,
        );
        call(dir, &["index"], true);
    }
    let duplicate = call(
        &builder,
        &["source", "add", "./knowledge", "--name", "local-copy"],
        false,
    );
    assert_eq!(duplicate["error"]["code"], "conflict");
    let database = checkout.join("knowledge.db");
    std::fs::copy(builder.join("knowledge.db"), &database).unwrap();
    for file in ["common.md", "variant.md", "shared.md"] {
        std::fs::copy(
            builder.join("knowledge").join(file),
            checkout.join("knowledge").join(file),
        )
        .unwrap();
    }
    let snapshot = std::fs::read(&database).unwrap();
    let selector = format!("team={}", database.display());
    let query = || {
        call(
            &personal,
            &["search", "--query", "release", "--shared", &selector],
            true,
        )
    };
    let found = query();
    let hits = found["result"]["items"].as_array().unwrap();
    assert_eq!(hits.len(), 4, "{found}");
    let common = hits.iter().find(|hit| hit["title"] == "common.md").unwrap();
    assert_eq!(common["store"], "personal");
    assert_eq!(
        hits.iter()
            .filter(|hit| hit["title"] == "variant.md")
            .count(),
        2
    );
    let shared = hits.iter().find(|hit| hit["title"] == "shared.md").unwrap();
    assert_eq!(shared["store"], "team");
    let path = Path::new(shared["owner_read"]["path"].as_str().unwrap());
    assert_eq!(
        std::fs::canonicalize(path).unwrap(),
        std::fs::canonicalize(checkout.join("knowledge/shared.md")).unwrap()
    );
    assert!(!shared["provenance"].to_string().contains("builder"));
    let token = shared["reference"].as_str().unwrap();
    assert_eq!(
        call(&checkout, &["get", "--ref", token], true)["result"]["text"],
        "release shared"
    );
    assert_eq!(
        call(&personal, &["get", "--ref", token], false)["error"]["code"],
        "revision_unavailable"
    );
    std::fs::rename(checkout.join("knowledge"), checkout.join("unavailable")).unwrap();
    let missing = query();
    let shared = missing["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["title"] == "shared.md")
        .unwrap();
    assert_eq!(shared["owner_read"]["state"], "unavailable");
    assert_eq!(shared["excerpt"], "release shared");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(builder.join("knowledge"), checkout.join("knowledge")).unwrap();
        let escaped = query();
        let hit = escaped["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|hit| hit["title"] == "shared.md")
            .unwrap();
        assert_eq!(hit["owner_read"]["state"], "unavailable");
    }
    assert_eq!(std::fs::read(&database).unwrap(), snapshot);
    for suffix in ["-shm", "-wal", "-journal"] {
        assert!(!checkout.join(format!("knowledge.db{suffix}")).exists());
    }
}

#[test]
fn shared_search_reports_incomplete_coverage_even_with_a_small_output_limit() {
    let personal = tempfile::tempdir().unwrap();
    setup(personal.path());
    let shared = tempfile::tempdir().unwrap();
    let root = shared.path();
    std::fs::create_dir(root.join("knowledge")).unwrap();
    // One document beyond the existing retrieval page, with small inputs so
    // coverage does not depend on corpus size or SQLite's query plan.
    for index in 0..=shellboy::protocol::MAX_LIST_LIMIT {
        std::fs::write(
            root.join("knowledge").join(format!("note-{index:03}.md")),
            format!("SHELLBOY_KNOWLEDGE_OLD team note {index}"),
        )
        .unwrap();
    }
    call(root, &["init"], true);
    call(
        root,
        &["source", "add", "knowledge", "--name", "team", "--portable"],
        true,
    );
    call(root, &["index"], true);
    let selector = format!("team={}", root.join("knowledge.db").display());
    let search = |limit, ok| {
        call(
            personal.path(),
            &[
                "search",
                "--query",
                "SHELLBOY_KNOWLEDGE_OLD",
                "--shared",
                &selector,
                "--limit",
                limit,
            ],
            ok,
        )
    };
    let found = search("1", true);
    assert_eq!(found["result"]["items"][0]["store"], "personal");
    let statuses = found["result"]["store_status"].as_array().unwrap();
    for (name, coverage) in [("personal", "complete"), ("team", "incomplete")] {
        let status = statuses.iter().find(|item| item["store"] == name).unwrap();
        assert_eq!(status["coverage"], coverage, "{found}");
    }
    for index in 1..=shellboy::protocol::MAX_LIST_LIMIT {
        std::fs::remove_file(root.join("knowledge").join(format!("note-{index:03}.md"))).unwrap();
    }
    call(root, &["index"], true);
    assert!(
        search("2", true)["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["store"] == "team" && hit["title"] == "note-000.md")
    );
    rusqlite::Connection::open(root.join("knowledge.db"))
        .unwrap()
        .execute_batch("DROP INDEX documents_active_revision; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    assert_eq!(
        search("2", false)["result"]["store_status"][1]["state"],
        "rebuild_needed"
    );
    call(root, &["init"], true);
    assert_eq!(
        search("2", true)["result"]["store_status"][1]["state"],
        "ok"
    );
}
