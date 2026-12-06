//! `thread prune` (#235): release a Thread's hold on originals of adopted
//! summaries and spills; the existing reachability GC reclaims them.
use chrono::{TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};
use shellboy::{
    attachments::AttachmentService,
    config::Config,
    control::db::Store,
    gc::GcService,
    history::{prune::prune_thread, reachability_for_tests, read_node_body},
    protocol::{Command, ErrorCode, HistoryReadArgs, Request, Response, ThreadPruneArgs},
    storage::DbWorker,
};
use std::sync::Arc;

struct Fixture {
    _temp: tempfile::TempDir,
    db: DbWorker,
    gc: GcService,
}

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 7, 0, 0, 0).unwrap()
}
fn scalar(db: &Connection, sql: &str) -> rusqlite::Result<i64> {
    db.query_row(sql, [], |r| r.get(0))
}
fn get(node: &str) -> HistoryReadArgs {
    HistoryReadArgs {
        excerpt_chars: None,
        node_ids: None,
        display: None,
        end_message_only: false,
        parts: false,
        node_id: node.into(),
        limit_bytes: 4096,
        cursor: None,
        encoding: "UTF-8".into(),
    }
}

// Threads: live (T, owner of every node's Turn) and fork (F, no Turn nodes).
// Layout of T's path is written by each test; R-rows and sources likewise.
const BASE: &str = "
INSERT INTO run(id,thread_id,state,created_at)VALUES('run','live','completed','now');
INSERT INTO turn(id,thread_id,run_id,state,created_at)VALUES('turn','live','run','completed','now');";

impl Fixture {
    async fn new(script: &'static str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let db = DbWorker::open(temp.path().join("shellboy.db"))
            .await
            .unwrap();
        let cwd = temp.path().to_string_lossy().into_owned();
        db.call(move |db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('live',?1,?1,'p','m','now'),('fork',?1,?1,'p','m','now')", [cwd])?;
            db.execute_batch(BASE)?;
            db.execute_batch(script)?;
            Ok(())
        })
        .await
        .unwrap();
        Self::from_open_db(temp, db)
    }
    fn from_open_db(temp: tempfile::TempDir, db: DbWorker) -> Self {
        let config = Config::default();
        let attachments = Arc::new(AttachmentService::new(
            db.clone(),
            &config,
            temp.path().to_owned(),
            "fixture".into(),
        ));
        let gc = GcService::new(
            db.clone(),
            Arc::new(config),
            temp.path().to_owned(),
            attachments,
        );
        Self {
            _temp: temp,
            db,
            gc,
        }
    }
    async fn prune(
        &self,
        before: &str,
        dry_run: bool,
    ) -> Result<Value, shellboy::protocol::ApiError> {
        let before = before.to_owned();
        self.db
            .call(move |db| {
                let tx = db.transaction()?;
                let preview = prune_thread(&tx, "live", Some(&before), None, "test-operation");
                let result = if dry_run {
                    preview
                } else {
                    preview.and_then(|p| {
                        prune_thread(
                            &tx,
                            "live",
                            Some(&before),
                            p["preview_marker"].as_str(),
                            "test-operation",
                        )
                    })
                };
                if result.is_ok() {
                    tx.commit()?;
                }
                Ok(result)
            })
            .await
            .unwrap()
    }
    async fn collect(&self) {
        crate::history_collection::collect_history(&self.gc, now())
            .await
            .unwrap();
    }
    async fn alive(&self, ids: &[&str]) -> Vec<bool> {
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        self.db
            .call(move |db| {
                Ok(ids
                    .iter()
                    .map(|id| {
                        db.query_row(
                            "SELECT payload_json IS NOT NULL FROM node WHERE id=?1",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .unwrap()
                    })
                    .collect())
            })
            .await
            .unwrap()
    }
}

fn fixture_payload(id: &str) -> String {
    format!(r#"{{"text":"{id}-body"}}"#)
}

fn node(id: &str, kind: &str) -> String {
    format!(
        "INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('{id}','turn','{kind}','1900','{}',20);",
        fixture_payload(id)
    )
}
fn nodes(spec: &[(&str, &str)]) -> String {
    spec.iter().map(|(i, k)| node(i, k)).collect()
}
fn path(thread: &str, ids: &[&str]) -> String {
    ids.iter()
        .enumerate()
        .map(|(i, id)| format!("INSERT INTO thread_path VALUES('{thread}',{i},'{id}');"))
        .collect()
}
fn replacement(id: &str, output: &str, sources: &[&str], holders: &[&str]) -> String {
    let mut sql = format!(
        "INSERT INTO replacement VALUES('{id}','{output}','key-{id}','1','1','completed','now');"
    );
    for (i, s) in sources.iter().enumerate() {
        sql += &format!("INSERT INTO replacement_source VALUES('{id}',{i},'{s}',0,NULL);");
    }
    for h in holders {
        sql += &format!(
            "INSERT INTO thread_replacement(thread_id,replacement_id) VALUES('{h}','{id}');"
        );
    }
    sql
}

// Summary R1 over a,b and spill R2 over big; T path: s1, sp, tail.
fn basic() -> &'static str {
    Box::leak(
        [
            nodes(&[
                ("a", "message"),
                ("b", "message"),
                ("big", "tool_result"),
                ("s1", "summary"),
                ("sp", "spill"),
                ("tail", "message"),
            ]),
            path("live", &["s1", "sp", "tail"]),
            replacement("r1", "s1", &["a", "b"], &["live"]),
            replacement("r2", "sp", &["big"], &["live"]),
        ]
        .concat()
        .into_boxed_str(),
    )
}

#[tokio::test]
async fn dry_run_counts_summaries_and_spills_separately_and_changes_nothing() {
    let f = Fixture::new(basic()).await;
    let value = f.prune("tail", true).await.unwrap();
    assert_eq!(value["dry_run"], true);
    assert_eq!(
        value["replacements"],
        json!({"summaries":1,"spills":1,"nested":0})
    );
    assert_eq!(
        value["shared_replacements_kept"],
        json!({"summaries":0,"spills":0})
    );
    assert_eq!(value["source_nodes"], 3);
    assert_eq!(value["source_node_ids"], json!(["a", "b", "big"]));
    let expected = ["a", "b", "big"]
        .map(|id| fixture_payload(id).len())
        .iter()
        .sum::<usize>();
    assert_eq!(value["releasable_payload_bytes"], expected);
    assert_eq!(value["spill_retrieval_lost"], true);
    assert!(value["gc_job_id"].is_null());
    f.db.call(|db| {
        assert_eq!(
            scalar(db, "SELECT count(*) FROM replacement WHERE state='pruned'")?,
            0
        );
        assert_eq!(scalar(db, "SELECT count(*) FROM gc_job")?, 0);
        Ok(())
    })
    .await
    .unwrap();
    // The real run reports the same counts and enqueues a normal history job.
    let real = f.prune("tail", false).await.unwrap();
    assert_eq!(real["replacements"], value["replacements"]);
    assert_eq!(real["preview_marker"], value["preview_marker"]);
    let job = real["gc_job_id"].as_str().unwrap().to_owned();
    f.db.call(move |db| {
        let kind_and_state: (String, String) =
            db.query_row("SELECT kind,state FROM gc_job WHERE id=?1", [&job], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        assert_eq!(kind_and_state, ("history".into(), "pending".into()));
        Ok(())
    })
    .await
    .unwrap();
    // Boundary: only replacements strictly before NODE; s1 (ordinal 0) is before sp.
    let f2 = Fixture::new(basic()).await;
    let value = f2.prune("sp", true).await.unwrap();
    assert_eq!(
        value["replacements"],
        json!({"summaries":1,"spills":0,"nested":0})
    );
}

#[tokio::test]
async fn prune_releases_summary_and_spill_originals_for_the_existing_gc() {
    let f = Fixture::new(basic()).await;
    assert_eq!(f.alive(&["a", "b", "big"]).await, [true, true, true]);
    // Without prune the history GC keeps every original: the Turn owns them.
    f.db.call(|db| {
        db.execute_batch("INSERT INTO gc_job VALUES('plain','history',(SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'),NULL,'pending',NULL)")?;
        Ok(())
    })
    .await
    .unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "big"]).await, [true, true, true]);
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "big"]).await, [false, false, false]);
    // Replacement outputs, the later tail and the audit rows stay.
    assert_eq!(f.alive(&["s1", "sp", "tail"]).await, [true, true, true]);
    f.db.call(|db| {
        assert_eq!(
            db.query_row("SELECT deleted_reason FROM node WHERE id='a'", [], |r| {
                r.get::<_, String>(0)
            })?,
            "pruned_unreachable"
        );
        assert_eq!(scalar(db, "SELECT count(*) FROM replacement_source")?, 3);
        // A second prune finds nothing new.
        Ok(())
    })
    .await
    .unwrap();
    let again = f.prune("tail", true).await.unwrap();
    assert_eq!(
        again["replacements"],
        json!({"summaries":0,"spills":0,"nested":0})
    );
    assert_eq!(again["already_pruned_replacements"], 2);
}

#[tokio::test]
async fn shared_replacement_and_shared_originals_survive_and_are_counted() {
    // F forked after adoption (holds s1 and a copy of r1) and F2-like prefix: `a`
    // is also on F's path through an earlier fork point.
    let script = [
        nodes(&[
            ("a", "message"),
            ("b", "message"),
            ("c", "message"),
            ("d", "message"),
            ("s1", "summary"),
            ("s2", "summary"),
            ("tail", "message"),
        ]),
        path("live", &["s1", "s2", "tail"]),
        // r1 is shared with the fork (it holds s1 on its path and registers r1).
        replacement("r1", "s1", &["a", "b"], &["live", "fork"]),
        // r2 is only T's; its source `c` is also on the fork's path, `d` is not.
        replacement("r2", "s2", &["c", "d"], &["live"]),
        path("fork", &["s1", "c"]),
    ]
    .concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    let value = f.prune("tail", true).await.unwrap();
    assert_eq!(
        value["replacements"],
        json!({"summaries":0,"spills":0,"nested":0})
    );
    assert_eq!(
        value["shared_replacements_kept"],
        json!({"summaries":1,"spills":0})
    );
    assert_eq!(value["protected_source_nodes_kept"], 1);
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    // r1 is shared; the fork holding c also protects all of r2.
    assert_eq!(
        f.alive(&["a", "b", "c", "d"]).await,
        [true, true, true, true]
    );
    assert_eq!(f.alive(&["s1", "s2"]).await, [true, true]);
}

#[tokio::test]
async fn nested_summaries_are_released_together() {
    let script = [
        nodes(&[
            ("a", "message"),
            ("b", "message"),
            ("c", "message"),
            ("s1", "summary"),
            ("s2", "summary"),
            ("tail", "message"),
        ]),
        path("live", &["s2", "tail"]),
        replacement("r1", "s1", &["a", "b"], &["live"]),
        replacement("r2", "s2", &["s1", "b", "c"], &["live"]),
    ]
    .concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    let value = f.prune("tail", true).await.unwrap();
    assert_eq!(
        value["replacements"],
        json!({"summaries":2,"spills":0,"nested":1})
    );
    assert_eq!(value["source_node_ids"], json!(["a", "b", "c"]));
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "c"]).await, [false, false, false]);
    // The inner summary is still registered by T, the outer is on its path.
    assert_eq!(f.alive(&["s1", "s2", "tail"]).await, [true, true, true]);
}

#[tokio::test]
async fn nested_inner_summary_held_by_a_fork_keeps_its_originals() {
    let script = [
        nodes(&[
            ("a", "message"),
            ("b", "message"),
            ("c", "message"),
            ("s1", "summary"),
            ("s2", "summary"),
            ("tail", "message"),
        ]),
        path("live", &["s2", "tail"]),
        path("fork", &["s1"]),
        replacement("r1", "s1", &["a", "b"], &["live", "fork"]),
        replacement("r2", "s2", &["s1", "c"], &["live"]),
    ]
    .concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    let value = f.prune("tail", false).await.unwrap();
    assert_eq!(
        value["replacements"],
        json!({"summaries":1,"spills":0,"nested":0})
    );
    assert_eq!(
        value["shared_replacements_kept"],
        json!({"summaries":1,"spills":0})
    );
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "c"]).await, [true, true, false]);
}

#[tokio::test]
async fn a_new_pin_stales_the_preview_and_unpin_does_not_release_a_skipped_unit() {
    let f = Fixture::new(basic()).await;
    let preview = f.prune("tail", true).await.unwrap();
    let marker = preview["preview_marker"].as_str().unwrap().to_owned();
    f.db.call(|db| {
        db.execute_batch("INSERT INTO runtime_pin VALUES('pin','fixture','node','a',0,'now');")?;
        Ok(())
    })
    .await
    .unwrap();
    f.db.call(move |db| {
        let tx = db.transaction()?;
        let error =
            prune_thread(&tx, "live", Some("tail"), Some(&marker), "test-operation").unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewStale);
        assert_eq!(scalar(&tx, "SELECT count(*) FROM gc_job")?, 0);
        assert_eq!(
            scalar(&tx, "SELECT count(*) FROM replacement WHERE state='pruned'")?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "big"]).await, [true, true, false]);
    // Unpinning alone does not release an unconfirmed restore unit.
    f.db.call(|db| {
        db.execute_batch("DELETE FROM runtime_pin; INSERT INTO gc_job VALUES('again','history',(SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'),NULL,'pending',NULL)")?;
        Ok(())
    })
    .await
    .unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "b"]).await, [true, true]);
}

#[tokio::test]
async fn changing_an_original_without_changing_counts_or_bytes_stales_confirmation() {
    let f = Fixture::new(basic()).await;
    let previous = f.prune("tail", true).await.unwrap();
    f.db.call(|db| {
        db.execute("UPDATE node SET payload_json=replace(payload_json,'a-body','x-body'),payload_revision=payload_revision+1 WHERE id='a'", [])?;
        Ok(())
    }).await.unwrap();
    let current = f.prune("tail", true).await.unwrap();
    for field in [
        "source_node_ids",
        "releasable_payload_bytes",
        "replacements",
    ] {
        assert_eq!(previous[field], current[field]);
    }
    assert_ne!(previous["preview_marker"], current["preview_marker"]);
    f.db.call(move |db| {
        let tx = db.transaction()?;
        let error = prune_thread(
            &tx,
            "live",
            Some("tail"),
            previous["preview_marker"].as_str(),
            "test-operation",
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewStale);
        assert_eq!(scalar(&tx, "SELECT count(*) FROM gc_job")?, 0);
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_gc_job_in_progress_before_the_prune_is_conservative_and_the_next_job_reclaims() {
    let f = Fixture::new(basic()).await;
    f.db.call(|db| {
        db.execute_batch("INSERT INTO gc_job VALUES('early','history',(SELECT CAST(value AS INTEGER) FROM app_meta WHERE key='root_revision'),NULL,'pending',NULL)")?;
        Ok(())
    })
    .await
    .unwrap();
    let job = f.gc.start_history().await.unwrap().unwrap();
    loop {
        if f.gc.history_step(&job).await.unwrap().stage == "sweep" {
            break;
        }
    }
    // The older job has already marked the originals when confirmation lands.
    f.prune("tail", false).await.unwrap();
    while !f.gc.history_step(&job).await.unwrap().complete {}
    assert_eq!(f.alive(&["a", "b", "big"]).await, [true, true, true]);
    f.collect().await;
    assert_eq!(f.alive(&["a", "b", "big"]).await, [false, false, false]);
}

#[tokio::test]
async fn fetching_a_pruned_original_fails_clearly_before_and_after_collection() {
    let f = Fixture::new(basic()).await;
    let keyword = || {
        shellboy::rag::execute(
            shellboy::rag::RagOptions {
                db: Some(f._temp.path().join("unused-rag.db")),
                command: shellboy::rag::RagCommand::Search {
                    shared: vec![],
                    query: "big-body".into(),
                    scope: vec!["history:live".into()],
                    mode: shellboy::rag::SearchMode::Keyword,
                    limit: 10,
                    cursor: None,
                },
            },
            Some(f._temp.path().join("absent-config.toml")),
            Some(f._temp.path().to_owned()),
            f._temp.path(),
        )
    };
    f.db.call(|db| {
        db.execute_batch("CREATE VIRTUAL TABLE shellboy_vec_00000000000000000000000000000000 USING vec0(embedding float[2]);
            INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name) VALUES('space','p','m',2,'1','inactive','shellboy_vec_00000000000000000000000000000000');
            INSERT INTO shellboy_vec_00000000000000000000000000000000(rowid,embedding)VALUES(1,'[1,2]');
            INSERT INTO embedding_job(id,space_id,source_node_id,source_revision,body_kind,source_hash,span_start,span_end,state)VALUES('embed','space','big',0,'text','hash',0,2,'done');
            INSERT INTO embedding_chunk VALUES('chunk','embed','space','big',0,0,2,'hash',1);")?;
        assert!(read_node_body(db, &get("big")).is_ok());
        Ok(())
    })
    .await
    .unwrap();
    let before = keyword().await;
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(
        before["result"]["items"][0]["location"]["node_id"], "big",
        "{before}"
    );
    f.prune("tail", false).await.unwrap();
    for collected in [false, true] {
        if collected {
            f.collect().await;
        }
        let after = keyword().await;
        assert_eq!(after["ok"], true, "{after}");
        assert_eq!(after["result"]["items"], json!([]));
        f.db.call(|db| {
            assert_eq!(scalar(db, "SELECT count(*) FROM shellboy_vec_00000000000000000000000000000000 WHERE rowid=1")?, 1);
            assert_eq!(scalar(db, "SELECT count(*) FROM embedding_chunk WHERE id='chunk' AND source_node_id='big'")?, 1);
            for id in ["a", "big"] {
                let error = read_node_body(db, &get(id)).unwrap_err();
                assert_eq!(error.code, ErrorCode::TargetUnavailable);
                assert!(
                    !reachability_for_tests(db, id)?,
                    "pruned original must not be searchable"
                );
            }
            // The summary and the spill placeholder remain readable.
            assert!(read_node_body(db, &get("s1")).is_ok());
            assert!(read_node_body(db, &get("sp")).is_ok());
            Ok(())
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn an_original_held_by_another_thread_is_not_pruned_and_stays_readable() {
    let script = [
        nodes(&[("a", "message"), ("s1", "summary"), ("tail", "message")]),
        path("live", &["s1", "tail"]),
        path("fork", &["a"]),
        replacement("r1", "s1", &["a"], &["live"]),
    ]
    .concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    f.db.call(|db| {
        assert!(read_node_body(db, &get("a")).is_ok());
        assert!(reachability_for_tests(db, "a")?);
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn invalid_boundaries_and_threads_are_rejected_without_writes() {
    let f = Fixture::new(basic()).await;
    let error = f.prune("a", true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    let error =
        f.db.call(|db| {
            let tx = db.transaction()?;
            Ok(prune_thread(&tx, "missing", Some("tail"), None, "test-operation").unwrap_err())
        })
        .await
        .unwrap();
    assert_eq!(error.code, ErrorCode::ThreadNotFound);
    assert_prune_did_not_write(&f.db).await;
}

#[tokio::test]
async fn command_requires_an_explicit_thread_and_signals_the_existing_gc() {
    let directory = tempfile::tempdir().unwrap();
    let database = DbWorker::open(directory.path().join("db")).await.unwrap();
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
    let store = Store::new(
        database,
        Arc::new(config),
        directory.path().join("project"),
        "instance".into(),
    );
    let cwd = directory.path().to_string_lossy().into_owned();
    store
        .database
        .call(move |db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)VALUES('live',?1,?1,'p','m','now')", [cwd])?;
            db.execute_batch(BASE)?;
            db.execute_batch(basic())?;
            Ok(())
        })
        .await
        .unwrap();
    let request = |args: ThreadPruneArgs| {
        Request::new(
            format!("instance.0:{}", uuid::Uuid::new_v4()),
            Command::ThreadPrune(args),
        )
    };
    store.database.signals().take();
    let error = store
        .execute(
            request(ThreadPruneArgs {
                thread_id: None,
                before_node_id: Some("tail".into()),
                dry_run: true,
                preview_marker: None,
            }),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    // A valid target cannot confirm without a marker.
    let error = store
        .execute(
            request(ThreadPruneArgs {
                thread_id: Some("live".into()),
                before_node_id: Some("tail".into()),
                preview_marker: None,
                dry_run: false,
            }),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_prune_did_not_write(&store.database).await;
    // Dry-run neither changes state nor signals.
    let dry = store
        .execute(
            request(ThreadPruneArgs {
                thread_id: Some("live".into()),
                before_node_id: Some("tail".into()),
                preview_marker: None,
                dry_run: true,
            }),
            None,
        )
        .await
        .unwrap();
    assert_eq!(dry.result["replacements"]["spills"], 1);
    assert!(
        !store
            .database
            .signals()
            .take()
            .contains(shellboy::maintenance::Work::History)
    );
    let origin = shellboy::protocol::Origin {
        instance_id: "instance".into(),
        thread_id: "live".into(),
        run_id: "run".into(),
        turn_id: "turn".into(),
        execution_id: "execution".into(),
        token: "synthetic".into(),
    };
    let error = store
        .execute(
            request(ThreadPruneArgs {
                thread_id: Some("live".into()),
                before_node_id: Some("tail".into()),
                preview_marker: Some(dry.result["preview_marker"].as_str().unwrap().into()),
                dry_run: false,
            }),
            Some(origin),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert_prune_did_not_write(&store.database).await;
    // The real run signals the same work thread delete does.
    let real = store
        .execute(
            request(ThreadPruneArgs {
                thread_id: Some("live".into()),
                before_node_id: Some("tail".into()),
                preview_marker: Some(dry.result["preview_marker"].as_str().unwrap().into()),
                dry_run: false,
            }),
            None,
        )
        .await
        .unwrap();
    let job = real.result["gc_job_id"].as_str().unwrap().to_owned();
    assert_eq!(real.changed_threads, ["live"]);
    let marked = store.database.signals().take();
    for work in shellboy::maintenance::Work::DELETION {
        assert!(marked.contains(work), "{work:?} not signalled by prune");
    }
    store
        .database
        .call(move |db| {
            let actual: String = db.query_row(
                "SELECT id FROM gc_job WHERE kind='history' AND state='pending'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(actual, job);
            assert_eq!(
                scalar(
                    db,
                    "SELECT count(*) FROM gc_job WHERE kind='history' AND state='pending'"
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn messages_with_a_live_receipt_are_reported_apart_and_survive() {
    let script = [
        nodes(&[("a", "message"), ("msg", "message"), ("s1", "summary"), ("tail", "message")]),
        path("live", &["s1", "tail"]),
        replacement("r1", "s1", &["a", "msg"], &["live"]),
        "INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)VALUES('rc','op','{\"kind\":\"human\"}','live','msg','applied','now');".to_string(),
    ]
    .concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    let value = f.prune("tail", true).await.unwrap();
    assert_eq!(value["source_nodes"], 0);
    assert_eq!(value["protected_source_nodes_kept"], 1);
    assert_eq!(value["releasable_payload_bytes"], 0);
    f.prune("tail", false).await.unwrap();
    f.collect().await;
    assert_eq!(f.alive(&["a", "msg"]).await, [true, true]);
}

#[tokio::test]
async fn closure_limit_trips_with_input_limit_and_writes_nothing() {
    let script = "
WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<65537)
INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes) SELECT 'm'||x,'turn','message','1900','{}',2 FROM n;
INSERT INTO node(id,turn_id,kind,created_at,payload_json,payload_bytes)VALUES('s1','turn','summary','1900','{}',2),('tail','turn','message','1900','{}',2);
INSERT INTO thread_path VALUES('live',0,'s1'),('live',1,'tail');
INSERT INTO replacement VALUES('r1','s1','k','1','1','completed','now');
INSERT INTO thread_replacement(thread_id,replacement_id) VALUES('live','r1');
WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<65537)
INSERT INTO replacement_source SELECT 'r1',x,'m'||x,0,NULL FROM n;";
    let f = Fixture::new(script).await;
    let error = f.prune("tail", false).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InputLimit);
    f.db.call(|db| {
        assert_eq!(
            scalar(db, "SELECT count(*) FROM replacement WHERE state='pruned'")?,
            0
        );
        assert_eq!(scalar(db, "SELECT count(*) FROM gc_job")?, 0);
        Ok(())
    })
    .await
    .unwrap();
}

async fn assert_prune_did_not_write(db: &DbWorker) {
    db.call(|db| {
        assert_eq!(scalar(db, "SELECT count(*) FROM gc_job")?, 0);
        assert_eq!(
            scalar(db, "SELECT count(*) FROM replacement WHERE state='pruned'")?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rejected_units_cascade_without_removing_unrelated_survivors() {
    let script = [
        nodes(&[("pin", "message"), ("a", "message"), ("b", "message"), ("c", "message"), ("free", "message"), ("s1", "summary"), ("s2", "summary"), ("s3", "summary"), ("s4", "summary"), ("tail", "message")]),
        path("live", &["s1", "s2", "s3", "s4", "tail"]),
        replacement("r1", "s1", &["pin", "a"], &["live"]),
        replacement("r2", "s2", &["a", "b"], &["live"]),
        replacement("r3", "s3", &["b", "c"], &["live"]),
        replacement("r4", "s4", &["free"], &["live"]),
        "INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at)VALUES('rc','op','{}','live','pin','applied','now');".into(),
    ].concat();
    let f = Fixture::new(Box::leak(script.into_boxed_str())).await;
    let preview = f.prune("tail", true).await.unwrap();
    assert_eq!(preview["source_node_ids"], json!(["free"]));
    assert_eq!(preview["protected_replacements_kept"], 3);
    let confirmed = f.prune("tail", false).await.unwrap();
    assert_eq!(confirmed["source_node_ids"], json!(["free"]));
    f.collect().await;
    assert_eq!(
        f.alive(&["pin", "a", "b", "c", "free"]).await,
        [true, true, true, true, false]
    );
}

#[tokio::test]
async fn oversized_prune_success_envelope_refuses_without_writing() {
    use shellboy::protocol::{ApiError, write_frame};

    const FIXTURE: &str = "INSERT INTO node(id,kind,created_at,payload_json) VALUES('s1','summary','now','{}'),('tail','user','now','{}');
INSERT INTO thread_path VALUES('live',0,'s1'),('live',1,'tail');
INSERT INTO replacement VALUES('r1','s1','k','1','1','completed','now');
INSERT INTO thread_replacement(thread_id,replacement_id) VALUES('live','r1');
WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1368)
INSERT INTO node(id,kind,created_at,payload_json) SELECT printf('%04d',x)||replace(hex(zeroblob(510)),'0',char(1)),'user','now','{}' FROM n;
INSERT INTO replacement_source SELECT 'r1',rowid,id,0,NULL FROM node WHERE length(id)=1024;";
    const PREVIEW: &str = "test-preview";
    const PROBE_CONFIRM: &str = "probe-confirm";

    fn add_source(db: &Connection, variant: usize) -> rusqlite::Result<()> {
        let id = format!("padding{}", "\u{1}".repeat(variant));
        db.execute(
            "INSERT INTO node(id,kind,created_at,payload_json) VALUES(?1,'message','now','{}')",
            [&id],
        )?;
        db.execute(
            "INSERT INTO replacement_source VALUES('r1',2000,?1,0,NULL)",
            [&id],
        )?;
        Ok(())
    }

    async fn probe(db: &DbWorker, variant: usize, operation_id: &str) -> Result<bool, ApiError> {
        // Obtain the actual confirmation result on a disposable transaction, with
        // a shorter operation ID so it can succeed near the boundary under test.
        let result = db
            .call(move |db| {
                let tx = db.transaction()?;
                add_source(&tx, variant)?;
                let preview = match prune_thread(&tx, "live", Some("tail"), None, PREVIEW) {
                    Ok(preview) => preview,
                    Err(error) => return Ok(Err(error)),
                };
                Ok(prune_thread(
                    &tx,
                    "live",
                    Some("tail"),
                    preview["preview_marker"].as_str(),
                    PROBE_CONFIRM,
                ))
            })
            .await
            .unwrap();
        let sized = match result {
            Ok(result) => {
                write_frame(
                    &mut tokio::io::sink(),
                    &Response::success(operation_id, result),
                )
                .await
            }
            Err(error) => Err(error),
        };
        match sized {
            Ok(()) => Ok(true),
            Err(error) if error.code == ErrorCode::InputLimit => Ok(false),
            Err(error) => Err(error),
        }
    }

    let isolated = Fixture::new(FIXTURE).await;
    let confirm_id = format!("test-confirm-{}", "x".repeat(128));
    let preview_id = confirm_id.replacen("confirm", "preview", 1);
    let (mut fits, mut refuses) = (0, 2048);
    assert!(probe(&isolated.db, fits, &confirm_id).await.unwrap());
    assert!(!probe(&isolated.db, refuses, &confirm_id).await.unwrap());
    while refuses - fits > 1 {
        let variant = fits + (refuses - fits) / 2;
        if probe(&isolated.db, variant, &confirm_id).await.unwrap() {
            fits = variant;
        } else {
            refuses = variant;
        }
    }

    let preview = isolated
        .db
        .call(move |db| {
            let tx = db.transaction()?;
            add_source(&tx, refuses)?;
            let preview = prune_thread(&tx, "live", Some("tail"), None, PREVIEW).unwrap();
            let confirmed = prune_thread(
                &tx,
                "live",
                Some("tail"),
                preview["preview_marker"].as_str(),
                PROBE_CONFIRM,
            )
            .unwrap();
            assert_eq!(preview["preview_marker"], confirmed["preview_marker"]);
            Ok((preview, confirmed))
        })
        .await
        .unwrap();
    let error = write_frame(
        &mut tokio::io::sink(),
        &Response::success(&confirm_id, preview.1),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::InputLimit);

    let f = Fixture::new(FIXTURE).await;
    f.db.call(move |db| Ok(add_source(db, refuses)?))
        .await
        .unwrap();
    f.db.call(move |db| {
        let tx = db.transaction()?;
        let preview_result = prune_thread(&tx, "live", Some("tail"), None, &preview_id).unwrap();
        assert_eq!(
            preview_result["preview_marker"],
            preview.0["preview_marker"]
        );
        let error = prune_thread(
            &tx,
            "live",
            Some("tail"),
            preview_result["preview_marker"].as_str(),
            &confirm_id,
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InputLimit);
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    assert_prune_did_not_write(&f.db).await;
}
