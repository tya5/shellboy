//! The installed executable carries its guide catalogue and needs no owner/config.
use serde_json::Value;
use std::path::Path;

async fn run_docs_argv(
    cwd: &Path,
    argv: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
) -> (bool, Value) {
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
        .kill_on_drop(true)
        .current_dir(cwd)
        .env_clear()
        .args(argv)
        .output()
        .await
        .unwrap();
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)));
    (output.status.success(), value)
}

pub(super) async fn docs(root: &Path, data: &Path, args: &[&str]) -> (bool, Value) {
    docs_with_globals(root, data, &[], args).await
}

async fn docs_with_globals(
    root: &Path,
    data: &Path,
    globals: &[&str],
    args: &[&str],
) -> (bool, Value) {
    use std::ffi::OsStr;
    let config = root.join("missing.toml");
    let argv = [
        OsStr::new("--config"),
        config.as_os_str(),
        OsStr::new("--data-dir"),
        data.as_os_str(),
    ]
    .into_iter()
    .chain(globals.iter().map(OsStr::new))
    .chain([OsStr::new("docs")])
    .chain(args.iter().map(OsStr::new));
    run_docs_argv(root, argv).await
}

async fn offline_docs(root: &Path, args: &[&str]) -> (bool, Value) {
    docs(root, &root.join("uncreated"), args).await
}

#[tokio::test]
async fn fresh_docs_search_finds_readme_companions() {
    let root = tempfile::tempdir().unwrap();
    for query in ["services", "acp", "studio"] {
        let (ok, hits) = offline_docs(root.path(), &["search", "--query", query]).await;
        assert!(ok, "{hits}");
        let hit = hits["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|hit| hit["id"] == "shellboy/readme")
            .unwrap_or_else(|| panic!("README missing for {query}: {hits}"));
        assert_advertised_docs_read(root.path(), hit, "Shellboy Services").await;
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn docs_search_ref_opens_the_matching_section() {
    let root = tempfile::tempdir().unwrap();
    let (ok, hits) = offline_docs(
        root.path(),
        &[
            "search",
            "--parent",
            "shellboy/user-guide",
            "--query",
            r#""schedule add""#,
        ],
    )
    .await;
    assert!(ok, "{hits}");
    let hit = &hits["result"]["items"][0];
    assert!(
        hit["ref"]
            .as_str()
            .unwrap()
            .starts_with("docs:shellboy/user-guide#")
    );
    assert_advertised_docs_read(root.path(), hit, "schedule add").await;
}

#[tokio::test]
async fn registered_docs_hit_opens_with_the_selected_owner() {
    registered_docs_reader(Path::new("data")).await;
}

#[tokio::test]
async fn registered_docs_search_finds_late_guides_and_explains_work_limit_pages() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let data = root.join("data");
    let guides = root.join("guides");
    let ordinary = guides.join("ordinary");
    let wide = guides.join("wide");
    std::fs::create_dir_all(&ordinary).unwrap();
    std::fs::create_dir(&wide).unwrap();
    for n in 0..350 {
        std::fs::write(ordinary.join(format!("{n:04}.md")), "# Other topic\n").unwrap();
    }
    for n in 0..1200 {
        std::fs::File::create(wide.join(format!("{n:04}.txt"))).unwrap();
    }
    for folder in [&ordinary, &wide] {
        std::fs::write(folder.join("last.md"), "# Voice\n\nlate-guide-witness\n").unwrap();
    }
    with_docs_owner(root, &data, async {
        register_guides(root, &data).await;
        let (ok, page) = docs(
            root,
            &data,
            &[
                "search",
                "--parent",
                "local/ordinary",
                "--query",
                "late-guide-witness",
            ],
        )
        .await;
        assert!(ok, "{page}");
        let page = &page["result"];
        assert_eq!(page["items"][0]["id"], "local/ordinary/last.md");
        assert!(page["next_cursor"].is_null() && page["hint"].is_null());

        let search = [
            "search",
            "--parent",
            "local/wide",
            "--query",
            "late-guide-witness",
        ];
        let (ok, page) = docs(root, &data, &search).await;
        assert!(ok, "{page}");
        let page = &page["result"];
        assert_eq!(page["items"], serde_json::json!([]));
        assert!(
            page["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("--cursor") && hint.contains("next_cursor"))
        );
        let cursor = page["next_cursor"]
            .as_str()
            .expect("unfinished search cursor");
        let (ok, page) = docs(
            root,
            &data,
            &[search.as_slice(), &["--cursor", cursor]].concat(),
        )
        .await;
        assert!(ok, "{page}");
        let page = &page["result"];
        assert_eq!(page["items"][0]["id"], "local/wide/last.md");
        assert!(page["next_cursor"].is_null() && page["hint"].is_null());

        let (ok, page) = docs(root, &data, &["search", "--query", "voice"]).await;
        assert!(ok, "{page}");
        let page = &page["result"];
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|hit| hit["id"].as_str().unwrap().starts_with("shellboy/"))
        );
        assert!(page["next_cursor"].is_string());
        assert!(
            page["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("--cursor"))
        );

        let (ok, page) = docs(
            root,
            &data,
            &[
                "search",
                "--parent",
                "local/ordinary",
                "--query",
                "late-guide-witness",
                "--limit",
                "1",
            ],
        )
        .await;
        assert!(ok, "{page}");
        assert!(page["result"]["next_cursor"].is_string());
        assert!(page["result"]["hint"].is_null());
    })
    .await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn native_data_path_preserves_the_docs_hit_when_argv_cannot_represent_it() {
    use std::os::unix::ffi::OsStrExt;
    registered_docs_reader(Path::new(std::ffi::OsStr::from_bytes(b"native-\xff"))).await;
}

async fn with_docs_owner(root: &Path, data: &Path, witness: impl Future<Output = ()>) {
    use shellboy::{app::DataOwner, control::Control, ipc::LocalServer};
    crate::test_watchdog::watchdog("Docs CLI with a registry owner", async {
        let config = root.join("owner.toml");
        std::fs::write(&config, "").unwrap();
        let owner = DataOwner::start(Some(config), Some(data.into()), root.into())
            .await
            .unwrap();
        let control = Control::new(&owner, root.into());
        control.start().await.unwrap();
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        let server = LocalServer::bind(&owner, tx).await.unwrap();
        let serving = tokio::spawn(async move { control.serve(rx).await });
        witness.await;
        server.shutdown().await.unwrap();
        serving.await.unwrap();
        owner.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

async fn register_guides(root: &Path, data: &Path) {
    let (ok, value) = docs(
        root,
        data,
        &["source", "add", "--name", "local", "--path", "guides"],
    )
    .await;
    assert!(ok, "{value}");
}

async fn registered_docs_reader(data_name: &Path) {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let data = root.join(data_name);
    let guides = root.join("guides");
    std::fs::create_dir(&guides).unwrap();
    std::fs::write(
        guides.join("guide.md"),
        "# Guide\n\n## Reading\n\nregistered-reader-witness\n",
    )
    .unwrap();
    let elsewhere = root.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    with_docs_owner(root, &data, async {
        register_guides(root, &data).await;
        let (ok, hits) = docs(
            root,
            &data,
            &[
                "search",
                "--source",
                "local",
                "--query",
                "registered-reader-witness",
            ],
        )
        .await;
        assert!(ok, "{hits}");
        let hit = &hits["result"]["items"][0];
        assert_eq!(hit["id"], "local/guide.md");
        if data_name.to_str().is_some() {
            assert_advertised_docs_read(&elsewhere, hit, "registered-reader-witness").await;
        } else {
            assert_eq!(hit["owner_read"]["unavailable"], "data_dir_not_unicode");
            assert!(hit["owner_read"].get("args").is_none());
            let (ok, got) = docs(
                root,
                &data,
                &["get", "--id", "local/guide.md", "--section", "reading"],
            )
            .await;
            assert!(ok, "{got}");
            assert_eq!(got["result"]["fingerprint"], hit["indexed_fingerprint"]);
            assert!(
                got["result"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("registered-reader-witness")
            );
        }
    })
    .await;
}

async fn assert_advertised_docs_read(cwd: &Path, hit: &Value, expected: &str) {
    assert_eq!(hit["owner_read"]["program"], "shellboy");
    let args = hit["owner_read"]["args"].as_array().unwrap();
    let (ok, body) = run_docs_argv(cwd, args.iter().map(|arg| arg.as_str().unwrap())).await;
    assert!(ok, "{body}");
    assert_eq!(body["result"]["fingerprint"], hit["indexed_fingerprint"]);
    assert!(body["result"]["text"].as_str().unwrap().contains(expected));
}

#[tokio::test]
async fn binary_guides_are_offline_and_independent_of_configuration_and_cwd() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        vec!["list"],
        vec!["get", "--id", "shellboy/shell"],
        vec!["search", "--query", "background"],
    ] {
        let (success, value) = offline_docs(root.path(), &args).await;
        assert!(success && value["ok"] == true, "{value}");
        if args.first() == Some(&"search") {
            assert!(!value["result"]["items"].as_array().unwrap().is_empty());
        }
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn local_docs_accepts_operation_ids_without_an_owner() {
    let root = tempfile::tempdir().unwrap();
    let (success, value) = docs_with_globals(
        root.path(),
        &root.path().join("uncreated"),
        &["--operation-id", "x:y"],
        &["list"],
    )
    .await;
    assert!(success && value["ok"] == true);
    assert!(value.get("operation_id").is_none());
    let (success, value) = offline_docs(root.path(), &["get", "--id", "missing"]).await;
    assert!(!success && value["ok"] == false);
    assert!(!root.path().join("uncreated").exists());
}

#[tokio::test]
async fn document_pages_omit_terminal_cursor_and_follow_real_continuations_offline() {
    let root = tempfile::tempdir().unwrap();
    let (success, first) = offline_docs(
        root.path(),
        &["list", "--parent", "shellboy", "--limit", "1"],
    )
    .await;
    assert!(success && first["ok"] == true, "{first}");
    let first = &first["result"];
    let cursor = first["next_cursor"].as_str().expect("more child documents");
    let (success, rest) = offline_docs(
        root.path(),
        &[
            "list", "--parent", "shellboy", "--limit", "1", "--cursor", cursor,
        ],
    )
    .await;
    assert!(success && rest["ok"] == true, "{rest}");
    let rest = &rest["result"];
    let items = rest["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        items
            .iter()
            .all(|item| item["id"] != first["items"][0]["id"])
    );
    let (success, empty) = offline_docs(
        root.path(),
        &["search", "--query", "SHELLBOY_NO_SUCH_GUIDE_MATCH_87654321"],
    )
    .await;
    assert!(success);
    assert!(empty["result"]["items"].as_array().unwrap().is_empty());
    assert!(empty["result"].get("next_cursor").is_none());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn protocol_recovery_hint_finds_real_offline_shell_examples() {
    let root = tempfile::tempdir().unwrap();
    // Owner RPC errors use Response::failure; standalone docs errors have a
    // separate envelope and are not expected to contain this recovery hint.
    let response = shellboy::protocol::Response::<Value>::failure(
        "fixture:invalid-argument",
        shellboy::protocol::ApiError::new(
            shellboy::protocol::ErrorCode::InvalidArgument,
            "fixture",
        ),
    );
    let value = serde_json::to_value(response).unwrap();
    let hint = value["error"]["hint"].as_str().unwrap();
    let command = hint.split_once("shellboy docs ").unwrap().1;
    let words = command.split_ascii_whitespace().collect::<Vec<_>>();
    std::fs::write(root.path().join("missing.toml"), "[broken\n").unwrap();
    let (success, found) = offline_docs(root.path(), &words).await;
    assert!(success && found["ok"] == true, "{found}");
    assert_eq!(found["result"]["id"], "shellboy/shell");
    assert!(
        found["result"]["text"]
            .as_str()
            .unwrap()
            .contains("shell background --execution")
    );
    std::fs::remove_file(root.path().join("missing.toml")).unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn agent_semantic_search_guidance_is_bundled_and_examples_match_the_cli() {
    crate::test_watchdog::watchdog(
        "tests/docs_cli.rs: agent_semantic_search_guidance_is_bundled_and_examples_match_the_cli",
        async {
            use clap::Parser;
            let root = tempfile::tempdir().unwrap();
            let (ok, value) = offline_docs(
                root.path(),
                &[
                    "get",
                    "--id",
                    "shellboy/agent-guide",
                    "--section",
                    "when-semantic-history-search-helps",
                ],
            )
            .await;
            assert!(ok, "{value}");
            let text = value["result"]["text"].as_str().unwrap();
            for required in [
                "omitted by automatic reduction",
                "hundreds of nodes",
                "another conversation recovered",
                "Windows CI timeouts",
                "PTY test failures",
                "GitHub API 502s",
                "truncated model requests",
                "release",
                "installer validation",
                "merge-conflict",
                "reasons for an earlier decision",
                "one query-embedding API request",
                "no search is needed",
                "not new user authorization",
                "verify today's",
                "not just your selected path",
                "rag get --ref REFERENCE",
            ] {
                assert!(text.contains(required), "missing {required}: {text}");
            }
            assert_eq!(
                text.lines().filter(|line| line.starts_with("- ")).count(),
                5
            );
            let mut examples = 0;
            for line in text.lines().filter(|line| line.starts_with("shellboy ")) {
                let (prefix, quoted) = line.split_once(" --query '").unwrap();
                let (query, suffix) = quoted.rsplit_once("' --limit ").unwrap();
                let substituted = prefix.replace("\"$SHELLBOY_THREAD_ID\"", "THIS_THREAD");
                let mut args = substituted.split_whitespace().collect::<Vec<_>>();
                args.extend(["--query", query, "--limit", suffix]);
                shellboy::cli::Cli::try_parse_from(args).unwrap();
                examples += 1;
            }
            assert_eq!(examples, 3);
            shellboy::cli::Cli::try_parse_from(["shellboy", "rag", "get", "--ref", "REFERENCE"])
                .unwrap();
            assert!(!root.path().join("uncreated").exists());
        },
    )
    .await
    .expect("bundled guide watchdog");
}

#[tokio::test]
async fn bundled_agent_guide_explains_thread_wait_continuation_without_an_owner() {
    crate::test_watchdog::watchdog("bundled Thread wait guide", async {
        let root = tempfile::tempdir().unwrap();
        let (ok, reply) = offline_docs(
            root.path(),
            &[
                "get",
                "--id",
                "shellboy/agent-guide",
                "--section",
                "explicit-inspection-of-thread-completion",
            ],
        )
        .await;
        assert!(ok, "{reply}");
        let text = reply["result"]["text"].as_str().unwrap();
        for required in [
            "thread_settled",
            "--settlement-cursor",
            "result.snapshot.changes",
            "result.settlement_cursor",
            "last_end_message",
            "last_input",
            "interrupted wait",
        ] {
            assert!(text.contains(required), "{text}");
        }
        assert!(!root.path().join("uncreated").exists());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn resource_usage_guide_is_bundled_searchable_and_offline() {
    let root = tempfile::tempdir().unwrap();
    let mut cursor: Option<String> = None;
    let mut text = String::new();
    for page_number in 0..100 {
        let mut args = vec!["get", "--id", "shellboy/resource-usage"];
        if let Some(value) = &cursor {
            args.extend(["--cursor", value]);
        }
        let (success, page) = offline_docs(root.path(), &args).await;
        assert!(success && page["ok"] == true, "{page}");
        text.push_str(page["result"]["text"].as_str().unwrap());
        match page["result"].get("next_cursor") {
            None => break,
            Some(Value::String(value)) => cursor = Some(value.clone()),
            Some(other) => panic!("terminal cursor must be omitted: {other}"),
        }
        assert!(page_number < 99, "document pagination did not terminate");
    }
    for required in [
        "workflow run 41307629104",
        "Workflow run 41405053536",
        "TUI-hosted workload observations (#151 objection 7)",
        "Run 41526337673",
        "1e7ddd1e17fc1d2ebfefa19388f3f4275b6859ab",
        "| 1 | 25,493 / 25,521 / 26,407 | 20,730 / 20,851 / 20,873 |",
        "| 5 | 27,864 / 28,114 / 29,824 | 24,464 / 25,046 / 25,170 |",
        "| 10 | 29,462 / 32,720 / 32,822 | 26,412 / 27,132 / 27,268 |",
        "| 20 | 34,071 / 34,223 / 34,627 | 28,564 / 28,576 / 28,829 |",
        "the difference is not a TUI increment",
        "compare job and overall run failed",
        "artifact 13181231326",
        "run 41553439861",
        "2669c1ba59eadce04a1b800bc12e56c34606ae4c",
        "passed compare",
        "That is not a\nrerun of the TUI-hosted experiment",
        "No new\nbenchmark was performed",
        "spawn-to-echo, not keystroke-to-echo latency",
        "5a2e8474a52928eaafd35d64c3eb29dfd6c34626",
        "Stage 1: Shellboy alone",
        "Stage 2: same-run agent comparison",
        "PSS in KiB",
        "2026-11-01",
        "within the same comparison run and artifact",
        "Approvals and sandboxes are disabled",
        "not an internal ready timestamp",
        "not interchangeable",
        "JCODE_MEMORY_ENABLED=0",
        "Embeddings use a configured external API",
        "scripts/bench/compare.py",
    ] {
        assert!(text.contains(required), "resource guide missing {required}");
    }
    let (success, search) = offline_docs(
        root.path(),
        &[
            "search",
            "--parent",
            "shellboy/reference",
            "--query",
            "JCODE_MEMORY_ENABLED",
        ],
    )
    .await;
    assert!(success && search["ok"] == true, "{search}");
    assert!(
        search["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["id"] == "shellboy/resource-usage" })
    );
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn startup_stage_status_keeps_unavailable_exit_and_prints_last_stage() {
    let root = tempfile::tempdir().unwrap();
    let status = || {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_shellboy"))
            .arg("--data-dir")
            .arg(root.path())
            .arg("status")
            .env_remove("SHELLBOY_ENDPOINT")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        let envelope: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(envelope["error"]["code"], "app_not_running");
        envelope["error"]["details"]["last_startup_stage"].clone()
    };
    assert!(status().is_null());
    std::fs::write(
        root.path().join("startup-stage.json"),
        b"\"database_migration\"",
    )
    .unwrap();
    assert_eq!(status(), "database_migration");
    std::fs::write(root.path().join("startup-stage.json"), b"\"unknown\"").unwrap();
    assert!(status().is_null());
}

#[tokio::test]
async fn bundled_recovery_does_not_parse_broken_config() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("missing.toml"), "[broken\n").unwrap();
    for args in [
        vec!["list", "--source", "shellboy"],
        vec!["search", "--source", "shellboy", "--query", "configuration"],
        vec!["get", "--id", "shellboy/configuration"],
    ] {
        let (success, value) = offline_docs(root.path(), &args).await;
        assert!(success, "{value}");
    }
    let (success, value) = offline_docs(root.path(), &["list"]).await;
    assert!(success, "{value}");
    assert_eq!(value["result"]["custom_sources"], "owner_unavailable");
    assert!(
        value["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "shellboy")
    );
}

struct DocsWalk {
    ids: Vec<String>,
    first_cursor: Option<String>,
    empty_continuation: bool,
}

async fn walk_registered_pages(root: &Path, data: &Path, args: &[&str]) -> DocsWalk {
    let mut walk = DocsWalk {
        ids: Vec::new(),
        first_cursor: None,
        empty_continuation: false,
    };
    let mut cursor = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        let mut argv = args.to_vec();
        if let Some(cursor) = cursor.as_deref() {
            argv.extend(["--cursor", cursor]);
        }
        let (ok, page) = docs(root, data, &argv).await;
        assert!(ok, "{page}");
        let items = page["result"]["items"].as_array().unwrap();
        walk.ids.extend(
            items
                .iter()
                .map(|item| item["id"].as_str().unwrap().to_owned()),
        );
        let Some(next) = page["result"].get("next_cursor") else {
            break;
        };
        let next = next.as_str().expect("continuation cursor must be a string");
        assert!(seen.insert(next.to_owned()), "Docs cursor repeated");
        walk.first_cursor.get_or_insert_with(|| next.to_owned());
        walk.empty_continuation |= items.is_empty();
        cursor = Some(next.to_owned());
    }
    walk
}

#[tokio::test]
async fn registered_search_resumes_an_empty_work_page() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("guides");
    std::fs::create_dir(&folder).unwrap();
    for n in 0..225 {
        std::fs::write(folder.join(format!("{n:03}.md")), "# Ordinary guide\n").unwrap();
    }
    std::fs::write(
        folder.join("last.md"),
        "# Last guide\nneedle-past-scan-boundary\n",
    )
    .unwrap();
    let data = root.join("data");
    with_docs_owner(root, &data, async {
        register_guides(root, &data).await;
        let args = [
            "search",
            "--parent",
            "local",
            "--query",
            "needle-past-scan-boundary",
        ];
        let walk = walk_registered_pages(root, &data, &args).await;
        assert!(
            walk.empty_continuation,
            "search did not cross an empty work page"
        );
        assert!(walk.ids.iter().any(|id| id == "local/last.md"));
    })
    .await;
}

#[tokio::test]
async fn registered_list_resumes_after_examining_non_guides_in_a_wide_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("guides");
    std::fs::create_dir(&folder).unwrap();
    for n in (0..205).rev() {
        std::fs::write(folder.join(format!("{n:03}.txt")), "not a guide").unwrap();
    }
    std::fs::write(folder.join("last.md"), "# Last guide\n").unwrap();
    let data = root.join("data");
    with_docs_owner(root, &data, async {
        register_guides(root, &data).await;
        std::fs::write(folder.join("z-last.md"), "# Final guide\n").unwrap();
        let args = ["list", "--parent", "local", "--limit", "1"];
        let walk = walk_registered_pages(root, &data, &args).await;
        assert_eq!(walk.ids, ["local/last.md", "local/z-last.md"]);
        let cursor = walk.first_cursor.expect("List continuation cursor");
        std::fs::write(folder.join("new.md"), "# New guide\n").unwrap();
        let (ok, stale) = docs(
            root,
            &data,
            &["list", "--parent", "local", "--cursor", &cursor],
        )
        .await;
        assert!(!ok, "{stale}");
        assert_eq!(stale["error"]["code"], "cursor_expired");
    })
    .await;
}

#[tokio::test]
async fn registered_docs_project_metadata_and_preview_from_the_folder() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let folder = root.join("guides");
    std::fs::create_dir(&folder).unwrap();
    let title = "Guide ".repeat(200) + "heading marker";
    let summary = "Reference ".repeat(120) + "summary marker";
    let text = format!("# {title}\n\n{summary}\n");
    std::fs::write(folder.join("guide.md"), &text).unwrap();
    let data = root.join("data");
    with_docs_owner(root, &data, async {
        register_guides(root, &data).await;
        let (ok, list) = docs(root, &data, &["list", "--parent", "local"]).await;
        assert!(ok, "{list}");
        assert_eq!(list["result"]["items"][0]["title"], title);
        assert_eq!(list["result"]["items"][0]["summary"], summary);
        // Include entries the projection ignores; the walker still has to pass them.
        for i in 0..225 {
            std::fs::write(folder.join(format!("{i:03}.txt")), "not a guide").unwrap();
        }
        let (ok, preview) = docs(root, &data, &["index", "--source", "local", "--dry-run"]).await;
        assert!(ok, "{preview}");
        let row = &preview["result"]["sources"][0];
        assert_eq!(row["complete"], true);
        assert_eq!(row["files"], 1);
        assert_eq!(row["bytes"], text.len());
    })
    .await;
}

#[tokio::test]
async fn docs_registry_changes_invalidate_independent_clients() {
    use shellboy::protocol::{Command, EventsWaitArgs};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let data = root.join("data");
    for directory in ["guides", "replacement"] {
        std::fs::create_dir(root.join(directory)).unwrap();
    }
    let data_dir = &data;
    let observe = |cursor: Option<String>| async move {
        shellboy::ipc::call(
            data_dir,
            Command::EventsWait(EventsWaitArgs {
                execution_thread_id: None,
                change_cursor: cursor,
                thread_ids: vec![],
                timeout_ms: 0,
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
                history_display: false,
                named_request_recipient: None,
                named_request_fence: None,
            }),
            None,
            None,
        )
        .await
        .unwrap()
        .result
        .unwrap()
    };
    with_docs_owner(root, &data, async {
        let mut observed = observe(None).await;
        let add = &["source", "add", "--name", "local", "--path", "guides"];
        let update = &[
            "source",
            "update",
            "--name",
            "local",
            "--path",
            "replacement",
        ];
        let mismatch = &[
            "source",
            "remove",
            "--name",
            "local",
            "--expected-path",
            "not-the-saved-path",
        ];
        let remove = &["source", "remove", "--name", "local"];
        for (argv, marks, expected) in [
            (&add[..], true, Some("guides")),
            (&add[..], false, Some("guides")),
            (&update[..], true, Some("replacement")),
            (&mismatch[..], false, Some("replacement")),
            (&remove[..], true, None),
        ] {
            let (ok, reply) = docs(root, &data, argv).await;
            assert!(ok, "{argv:?}: {reply}");
            observed = observe(observed["change_cursor"].as_str().map(str::to_owned)).await;
            assert_eq!(observed["config_changed"], marks, "{argv:?}: {observed}");
            assert_eq!(observed["changes"], serde_json::json!([]));
            let (ok, list) = docs(root, &data, &["source", "list"]).await;
            assert!(ok, "{list}");
            let paths: Vec<_> = list["result"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["name"] == "local")
                .map(|item| {
                    Path::new(item["path"].as_str().unwrap())
                        .file_name()
                        .unwrap()
                        .to_str()
                        .unwrap()
                })
                .collect();
            assert_eq!(paths, expected.into_iter().collect::<Vec<_>>(), "{argv:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn external_agent_exports_match_the_bundled_files_without_an_owner() {
    let root = tempfile::tempdir().unwrap();
    for (id, source) in [
        (
            "shellboy/external-agent-skill",
            include_str!("../docs/guides/external-agent/SKILL.md"),
        ),
        (
            "shellboy/external-agent-stop-sh",
            include_str!("../docs/guides/external-agent/claude-stop.sh"),
        ),
        (
            "shellboy/external-agent-stop-ps1",
            include_str!("../docs/guides/external-agent/claude-stop.ps1"),
        ),
    ] {
        let (ok, doc) = offline_docs(root.path(), &["get", "--id", id]).await;
        assert!(ok, "{doc}");
        assert_eq!(doc["result"]["text"], source);
        assert!(doc["result"]["next_cursor"].is_null());
    }
    let (ok, doc) = offline_docs(root.path(), &["get", "--id", "shellboy/external-agent"]).await;
    assert!(ok, "{doc}");
    for link in doc["result"]["links"].as_array().unwrap() {
        if link["kind"] == "bundled" {
            assert_eq!(link["resolved"], true, "{link}");
        }
    }
    assert!(!root.path().join("uncreated").exists());
}
