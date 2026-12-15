//! `thread branches` (#237) over real fork and rewind results: branches are Threads.
use rusqlite::Connection;
use serde_json::Value;
use shellboy::{
    config::Config,
    control::db::Store,
    history::append_node,
    protocol::{
        ApiError, BranchMarkSpan, Command, ErrorCode, HistoryWindowArgs, Origin, Request,
        ThreadBranchesArgs, ThreadForkArgs, ThreadRewindArgs,
    },
    storage::DbWorker,
};
use std::sync::Arc;

struct Fixture {
    _temp: tempfile::TempDir,
    store: Store,
}

fn scalar(db: &Connection, sql: &str) -> rusqlite::Result<i64> {
    db.query_row(sql, [], |r| r.get(0))
}
// Thread T (title "Keep me"), one completed Run/Turn that owns every node.
const BASE: &str = "
INSERT INTO run(id,thread_id,state,created_at)VALUES('run','T','completed','2026-01-01T00:00:00');
INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','T','run','completed','2026-01-01T00:00:00');";

fn node(id: &str, kind: &str, at: u32, payload: &str) -> String {
    format!(
        "INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('{id}','turn','{kind}','2026-01-01T00:00:{at:02}','{payload}',20);"
    )
}
const REQUESTS: [&str; 3] = ["fix the tests", "make CI pass", "update the README"];
/// A conversation n1..=count: odd nodes are user requests, even ones answers.
fn conversation(count: u32) -> String {
    (1..=count)
        .map(|i| {
            if i % 2 == 1 {
                let text = REQUESTS[(i as usize / 2) % REQUESTS.len()];
                node(
                    &format!("n{i}"),
                    "user",
                    i,
                    &format!("{{\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"{text}\"}}]}}"),
                )
            } else {
                node(&format!("n{i}"), "assistant", i, "{\"role\":\"assistant\",\"content\":[]}")
            }
        })
        .collect()
}
fn path(thread: &str, ids: &[&str]) -> String {
    ids.iter()
        .enumerate()
        .map(|(i, id)| format!("INSERT INTO thread_path VALUES('{thread}',{i},'{id}');"))
        .collect()
}
fn n_path(count: u32) -> String {
    let names: Vec<String> = (1..=count).map(|i| format!("n{i}")).collect();
    path("T", &names.iter().map(String::as_str).collect::<Vec<_>>())
}

impl Fixture {
    async fn new(script: String) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("shellboy.db"))
            .await
            .unwrap();
        let config = Config::parse(
            r#"
            default_connection="test"
            default_model="fixture"
            [connections.test]
            base_url="http://127.0.0.1:1/v1"
            default_effort="custom"
        "#,
        )
        .unwrap();
        let cwd = temp.path().to_string_lossy().into_owned();
        db.call(move |db| {
            db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('T','Keep me',?1,?1,'p','m','now')", [cwd])?;
            db.execute_batch(BASE)?;
            db.execute_batch(&script)?;
            db.execute(
                "UPDATE thread SET cursor_node_id=(SELECT node_id FROM thread_path WHERE thread_id='T' ORDER BY ordinal DESC LIMIT 1) WHERE id='T'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let store = Store::new(
            db,
            Arc::new(config),
            temp.path().join("project"),
            "instance".into(),
        );
        Self { _temp: temp, store }
    }
    async fn query<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> R + Send + 'static,
    ) -> R {
        self.store.database.call(move |db| Ok(f(db))).await.unwrap()
    }
}

impl Fixture {
    async fn run(&self, command: Command) -> Result<Value, ApiError> {
        let request = Request::new(format!("instance.0:{}", uuid::Uuid::new_v4()), command);
        self.store
            .execute(request, None::<Origin>)
            .await
            .map(|result| result.result)
    }
    async fn fork(&self, thread: &str, node: &str) -> String {
        let value = self
            .run(Command::ThreadFork(ThreadForkArgs {
                agents: None,
                thread_id: thread.into(),
                node_id: node.into(),
                cwd: None,
            }))
            .await
            .unwrap();
        value["thread_id"].as_str().unwrap().to_owned()
    }
    async fn rewind_to(&self, thread: &str, node: &str) -> String {
        let value = self
            .run(Command::ThreadRewind(ThreadRewindArgs {
                thread_id: Some(thread.into()),
                node_id: node.into(),
                exclude_node: false,
                dry_run: false,
                recovery_run_id: None,
            }))
            .await
            .unwrap();
        value["branch_thread_id"].as_str().unwrap().to_owned()
    }
    async fn branches(
        &self,
        thread: &str,
        limit: u32,
        cursor: Option<String>,
    ) -> Result<Value, ApiError> {
        self.run(Command::ThreadBranches(ThreadBranchesArgs {
            thread_id: Some(thread.into()),
            limit,
            cursor,
            revision: None,
            spans: None,
        }))
        .await
    }
}
fn branch_span(first_ordinal: u64, last_ordinal: u64) -> BranchMarkSpan {
    BranchMarkSpan {
        first_ordinal,
        last_ordinal,
    }
}
fn history_window(thread: &str) -> Command {
    Command::HistoryWindow(HistoryWindowArgs {
        include_placement: false,
        outstanding_operation_ids: Vec::new(),
        terminal_reply_id: None,
        include_observation: false,
        observe_node_ids: Vec::new(),
        thread_id: thread.into(),
        items: true,
        ordinal: Some(0),
        node_id: None,
        expect_node_id: None,
        before: 0,
        after: 0,
        excerpt_chars: 0,
    })
}
impl Fixture {
    async fn page_marks(&self, thread: &str, spans: &[(u64, u64)]) -> Value {
        let window = self.run(history_window(thread)).await.unwrap();
        let page = self
            .run(Command::ThreadBranches(ThreadBranchesArgs {
                thread_id: Some(thread.into()),
                limit: 50,
                cursor: None,
                revision: window["revision"].as_u64(),
                spans: Some(
                    spans
                        .iter()
                        .map(|&(first, last)| branch_span(first, last))
                        .collect(),
                ),
            }))
            .await
            .unwrap();
        assert_eq!(page["status"], "current");
        Value::Array(
            page["spans"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|span| span["marks"].as_array().unwrap().iter().cloned())
                .collect(),
        )
    }
}
fn item<'a>(value: &'a Value, id: &str) -> &'a Value {
    value["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["thread_id"] == id)
        .unwrap_or_else(|| panic!("{id} not listed in {value}"))
}

#[tokio::test]
async fn fork_and_rewind_children_appear_as_branches_with_their_divergence_points() {
    let f = Fixture::new([conversation(6), n_path(6)].concat()).await;
    let forked = f.fork("T", "n3").await;
    let cut = f.rewind_to("T", "n2").await;
    let value = f.branches("T", 50, None).await.unwrap();
    println!("{}", serde_json::to_string_pretty(&value).unwrap());
    assert_eq!(value["root_thread_id"], "T");
    assert_eq!(value["family_threads"], 3);
    assert_eq!(item(&value, "T")["state"], "current");
    assert_eq!(item(&value, "T")["branch_kind"], "unknown");
    assert_eq!(item(&value, &forked)["branch_kind"], "fork");
    assert_eq!(item(&value, &cut)["branch_kind"], "rewind");
    // The fork shares n1..n3 with the path T had then; T now ends at n2, so the fork extends it.
    assert_eq!(item(&value, &forked)["divergence"]["node_id"], "n2");
    assert_eq!(
        item(&value, &forked)["divergence"]["parent_continues"],
        false
    );
    assert_eq!(item(&value, &cut)["divergence"]["node_id"], "n2");
    assert_eq!(item(&value, &cut)["size"]["path_nodes"], 6);
    assert_eq!(item(&value, &cut)["size"]["nodes_after_divergence"], 4);
    assert_eq!(item(&value, "T")["size"]["path_nodes"], 2);
    // The same family is seen from a branch, which is then the current one.
    let from_cut = f.branches(&cut, 50, None).await.unwrap();
    assert_eq!(from_cut["root_thread_id"], "T");
    assert_eq!(item(&from_cut, &cut)["state"], "current");
    assert_eq!(item(&from_cut, "T")["state"], "ancestor");
}

#[tokio::test]
async fn branch_revision_distinguishes_rewind_and_append_to_equal_length() {
    let f = Fixture::new([conversation(3), n_path(3)].concat()).await;
    let window = |thread: &str| {
        Command::HistoryWindow(HistoryWindowArgs {
            include_placement: false,
            outstanding_operation_ids: Vec::new(),
            terminal_reply_id: None,
            include_observation: false,
            observe_node_ids: Vec::new(),
            thread_id: thread.into(),
            items: true,
            ordinal: None,
            node_id: None,
            expect_node_id: None,
            before: 0,
            after: 0,
            excerpt_chars: 0,
        })
    };
    let before = f.branches("T", 50, None).await.unwrap();
    let before_row = item(&before, "T");
    let before_window = f.run(window("T")).await.unwrap();
    assert_eq!(before_row["selection_revision"], before_window["revision"]);
    assert_eq!(before_row["tip"]["node_id"], "n3");
    let cut = f.rewind_to("T", "n2").await;
    f.store
        .database
        .call(|db| {
            let tx = db.transaction()?;
            append_node(
                &tx,
                "T",
                "new-tip",
                None,
                "user",
                &serde_json::json!({"text":"alternate"}),
                "2026-01-01T00:01:00",
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    let after = f.branches("T", 50, None).await.unwrap();
    let after_row = item(&after, "T");
    let after_window = f.run(window("T")).await.unwrap();
    assert_eq!(
        before_row["size"]["path_nodes"],
        after_row["size"]["path_nodes"]
    );
    assert_eq!(after_row["size"]["path_nodes"], after_window["total"]);
    assert_eq!(after_row["tip"]["node_id"], "new-tip");
    assert_eq!(after_row["selection_revision"], after_window["revision"]);
    assert!(
        after_row["selection_revision"].as_u64().unwrap()
            > before_row["selection_revision"].as_u64().unwrap()
    );
    let child = item(&after, &cut);
    let child_window = f.run(window(&cut)).await.unwrap();
    assert_eq!(child["selection_revision"], child_window["revision"]);
    assert_eq!(child["divergence"]["node_id"], "n2");
    assert_eq!(
        child["divergence"]["parent_selection_revision"],
        after_window["revision"]
    );
}

#[tokio::test]
async fn a_read_is_bounded_validated_and_changes_nothing() {
    let f = Fixture::new([conversation(4), n_path(4)].concat()).await;
    for node in ["n1", "n2", "n3"] {
        f.fork("T", node).await;
    }
    let before = f
        .query(|db| {
            scalar(
                db,
                "SELECT (SELECT count(*) FROM thread)*1000+(SELECT count(*) FROM thread_path)",
            )
            .unwrap()
        })
        .await;
    let first = f.branches("T", 2, None).await.unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    let second = f
        .branches("T", 2, first["next_cursor"].as_str().map(str::to_owned))
        .await
        .unwrap();
    assert_eq!(second["items"].as_array().unwrap().len(), 2);
    assert!(second["next_cursor"].is_null());
    assert_eq!(first["limits"]["family_threads"], 256);
    for bad in [0u32, 201] {
        assert_eq!(
            f.branches("T", bad, None).await.unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
    assert_eq!(
        f.branches("missing", 10, None).await.unwrap_err().code,
        ErrorCode::ThreadNotFound
    );
    let after = f
        .query(|db| {
            scalar(
                db,
                "SELECT (SELECT count(*) FROM thread)*1000+(SELECT count(*) FROM thread_path)",
            )
            .unwrap()
        })
        .await;
    assert_eq!(before, after);
}

#[tokio::test]
async fn a_moved_fork_leaves_its_family_and_a_detached_fork_becomes_its_own_root() {
    let f = Fixture::new([conversation(6), n_path(6)].concat()).await;
    let forked = f.fork("T", "n3").await;
    let other = f
        .run(Command::ThreadCreate(
            shellboy::protocol::ThreadCreateArgs {
                agents: None,
                connection: None,
                cwd: None,
                model: None,
                effort: None,
                parent_thread_id: None,
            },
        ))
        .await
        .unwrap()["thread_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = f.branches("T", 50, None).await.unwrap();
    assert_eq!(before["family_threads"], 2);
    // Move the fork under an unrelated Thread: it leaves T's family and, with no shared
    // path prefix, has an unknown divergence under its new parent.
    f.run(Command::ThreadSet(Box::new(
        shellboy::protocol::ThreadSetArgs {
            thread_id: Some(forked.clone()),
            parent_thread_id: Some(other.clone()),
            ..Default::default()
        },
    )))
    .await
    .unwrap();
    let old_family = f.branches("T", 50, None).await.unwrap();
    assert_eq!(old_family["family_threads"], 1);
    let new_family = f.branches(&forked, 50, None).await.unwrap();
    assert_eq!(new_family["root_thread_id"], other.as_str());
    assert_eq!(
        item(&new_family, &forked)["divergence_unknown"],
        "no_shared_prefix"
    );
    // Detached, the fork is the root of its own family.
    f.run(Command::ThreadSet(Box::new(
        shellboy::protocol::ThreadSetArgs {
            thread_id: Some(forked.clone()),
            parent_thread_id: Some(String::new()),
            ..Default::default()
        },
    )))
    .await
    .unwrap();
    let alone = f.branches(&forked, 50, None).await.unwrap();
    assert_eq!(alone["root_thread_id"], forked.as_str());
    assert_eq!(alone["family_threads"], 1);
}

// Spans include the viewed Thread's own fork point and its direct children's points.
#[tokio::test]
async fn page_read_marks_the_selected_spans_from_real_forks() {
    let f = Fixture::new([conversation(10), n_path(10)].concat()).await;
    let first = f.fork("T", "n4").await;
    f.fork("T", "n4").await;
    f.fork("T", "n8").await;
    let grandchild = f.fork(&first, "n2").await;
    let page = f.page_marks("T", &[(1, 9)]).await;
    assert_eq!(
        page,
        serde_json::json!([
            {"node_id": "n4", "alternatives_count": 2, "role": "child"},
            {"node_id": "n8", "alternatives_count": 1, "role": "child"},
        ])
    );
    let own = f.page_marks(&first, &[(1, 3)]).await;
    assert_eq!(
        own,
        serde_json::json!([
            {"node_id": "n2", "alternatives_count": 1, "role": "child"},
            {"node_id": "n4", "alternatives_count": 1, "role": "fork"},
        ])
    );
    assert_eq!(
        f.page_marks(&grandchild, &[(1, 1)]).await[0]["role"],
        "fork"
    );
}

// A month of history: a long selected path whose visible page holds fork
// points. The page read returns the marks for that page only (#669).
#[tokio::test]
async fn page_read_on_a_month_scale_path_marks_the_visible_page() {
    let f = Fixture::new([conversation(4000), n_path(4000)].concat()).await;
    f.fork("T", "n3950").await;
    f.fork("T", "n3950").await;
    f.fork("T", "n3990").await;
    f.fork("T", "n12").await;
    let value = f.page_marks("T", &[(3800, 3999)]).await;
    assert_eq!(
        value,
        serde_json::json!([
            {"node_id": "n3950", "alternatives_count": 2, "role": "child"},
            {"node_id": "n3990", "alternatives_count": 1, "role": "child"},
        ])
    );
}

// One IPC mark page covers a row with over 200 hidden path nodes and adjacent rows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn branch_modes_hold_over_ipc() {
    use shellboy::{app::DataOwner, control::Control, ipc};
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    let data = root.path().join("data");
    std::fs::write(
        &config,
        "default_connection='fixture'\ndefault_model='mock'\n[connections.fixture]\nbase_url='http://127.0.0.1:1/v1'\n[indexing]\nauto_history=false\n",
    )
    .unwrap();
    let owner = DataOwner::start(Some(config), Some(data.clone()), root.path().into())
        .await
        .unwrap();
    owner
        .db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at)VALUES('T','Keep me','/','','fixture','mock','now');",
            )?;
            db.execute_batch(BASE)?;
            let nodes: String = (1..=215).map(|i| {
                let (kind, payload) = if (2..=212).contains(&i) {
                    ("tool", r#"{"role":"tool","content":"hidden result"}"#)
                } else {
                    ("user", r#"{"role":"user","content":[]}"#)
                };
                node(&format!("n{i}"), kind, i, payload)
            }).collect();
            db.execute_batch(&[nodes, n_path(215)].concat())?;
            Ok(())
        })
        .await
        .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.start().await.unwrap();
    let (send, receive) = tokio::sync::mpsc::channel(16);
    let server = ipc::LocalServer::bind(&owner, send).await.unwrap();
    let serve = tokio::spawn(control.clone().serve(receive));
    let call = async |command| ipc::call(&data, command, None, None).await.unwrap();
    let branches = |spans: Option<Vec<BranchMarkSpan>>, revision, cursor| {
        Command::ThreadBranches(ThreadBranchesArgs {
            thread_id: Some("T".into()),
            limit: 50,
            cursor,
            revision,
            spans,
        })
    };
    for id in ["n3", "n201", "n213"] {
        let forked = call(Command::ThreadFork(ThreadForkArgs {
            agents: None,
            thread_id: "T".into(),
            node_id: id.into(),
            cwd: None,
        }))
        .await;
        assert!(forked.ok, "{:?}", forked.error);
    }
    let family = call(branches(None, None, None)).await.result.unwrap();
    assert_eq!(family["family_threads"], 4, "{family}");
    let window = call(history_window("T")).await.result.unwrap();
    let revision = window["revision"].as_u64().unwrap();
    let spans = vec![
        branch_span(0, 211),
        branch_span(212, 212),
        branch_span(213, 213),
    ];
    let page = call(branches(Some(spans.clone()), Some(revision), None))
        .await
        .result
        .unwrap();
    let mark =
        |node_id| serde_json::json!({"node_id":node_id,"alternatives_count":1,"role":"child"});
    assert_eq!(
        page,
        serde_json::json!({"thread_id":"T","revision":revision,"status":"current","spans":[
            {"first_ordinal":0,"last_ordinal":211,"marks":[mark("n3"), mark("n201")]},
            {"first_ordinal":212,"last_ordinal":212,"marks":[mark("n213")]},
            {"first_ordinal":213,"last_ordinal":213,"marks":[]}
        ]})
    );
    let rewound = call(Command::ThreadRewind(ThreadRewindArgs {
        thread_id: Some("T".into()),
        node_id: "n213".into(),
        exclude_node: false,
        dry_run: false,
        recovery_run_id: None,
    }))
    .await;
    assert!(rewound.ok, "{:?}", rewound.error);
    let current = call(history_window("T")).await.result.unwrap()["revision"].clone();
    assert_ne!(current, revision);
    let stale = call(branches(Some(spans), Some(revision), None))
        .await
        .result
        .unwrap();
    assert_eq!(
        stale,
        serde_json::json!({"thread_id":"T","revision":current,"status":"stale"})
    );
    // The typed IPC client validates before sending a frame. Send the invalid
    // commands directly so this also exercises the owner's wire admission.
    let endpoint: Value =
        serde_json::from_slice(&std::fs::read(data.join("endpoint.json")).unwrap()).unwrap();
    let address = endpoint["address"].as_str().unwrap();
    for command in [
        branches(Some(vec![branch_span(0, 0); 201]), Some(revision), None),
        branches(
            Some(vec![branch_span(0, 0)]),
            Some(revision),
            Some("token".into()),
        ),
        branches(Some(vec![branch_span(9, 8)]), Some(revision), None),
        branches(Some(vec![branch_span(0, u64::MAX)]), Some(revision), None),
        branches(
            Some(vec![branch_span(0, 8191), branch_span(8192, 16384)]),
            Some(revision),
            None,
        ),
        branches(Some(vec![branch_span(0, 0)]), None, None),
    ] {
        use shellboy::protocol::{PROTOCOL_VERSION, Response, read_frame, write_frame};
        crate::test_watchdog::watchdog("native Branches admission", async {
            #[cfg(unix)]
            let mut stream = tokio::net::UnixStream::connect(address).await.unwrap();
            #[cfg(windows)]
            let mut stream = tokio::net::windows::named_pipe::ClientOptions::new()
                .open(address)
                .unwrap();
            write_frame(
                &mut stream,
                &serde_json::json!({"protocol_version": PROTOCOL_VERSION}),
            )
            .await
            .unwrap();
            let _: ipc::Welcome = read_frame(&mut stream).await.unwrap().unwrap();
            let request = Request::new("invalid-branches", command);
            write_frame(&mut stream, &request).await.unwrap();
            let response: Response<Value> = read_frame(&mut stream).await.unwrap().unwrap();
            assert_eq!(response.operation_id, request.operation_id);
            assert_eq!(response.error.unwrap().code, ErrorCode::InvalidArgument);
        })
        .await
        .unwrap();
    }

    server.shutdown().await.unwrap();
    serve.await.unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

// The mark writers survive the ordinary lifecycle (#669): deleting one fork
// and rewriting the parent's path settle without rolling back, and a sibling
// that still leaves at the same node keeps its mark and its divergence.
#[tokio::test]
async fn deletion_and_path_change_keep_a_remaining_sibling_mark() {
    let f = Fixture::new([conversation(8), n_path(8)].concat()).await;
    let gone = f.fork("T", "n3").await;
    let stays = f.fork("T", "n3").await;
    assert_eq!(
        f.page_marks("T", &[(2, 2)]).await,
        serde_json::json!([{"node_id": "n3", "alternatives_count": 2, "role": "child"}])
    );
    f.run(Command::ThreadDelete(
        shellboy::protocol::ThreadDeleteArgs {
            thread_id: gone.clone(),
            descendants: false,
            preview_marker: None,
        },
    ))
    .await
    .unwrap();
    assert_eq!(
        f.page_marks("T", &[(2, 2)]).await,
        serde_json::json!([{"node_id": "n3", "alternatives_count": 1, "role": "child"}])
    );
    // Rewinding T after the fork point rewrites T's path; the sibling's
    // divergence is unchanged and so is its mark.
    f.rewind_to("T", "n6").await;
    let page = f.page_marks("T", &[(2, 5)]).await;
    assert_eq!(
        page[0],
        serde_json::json!({"node_id": "n3", "alternatives_count": 1, "role": "child"})
    );
    let family = f.branches("T", 50, None).await.unwrap();
    assert_eq!(item(&family, &stays)["divergence"]["node_id"], "n3");
    assert!(
        family["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["thread_id"] != gone)
    );
}
