//! Real registry/transport adoption against temporary storage and loopback only.
use super::*;
use std::{
    future::Future,
    task::{Context, Poll, Waker},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};

fn take_signal(signal: &Notify) -> bool {
    let mut future = std::pin::pin!(signal.notified());
    matches!(
        future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(())
    )
}

/// Whether an index mark is newer than `seen`, as an events.wait caller observes it.
fn take_mark(index: &IndexService, seen: &mut u64) -> bool {
    index
        .change_clock
        .get()
        .expect("fixture installs a change clock")
        .take_mark(crate::control::ChangeMark::Index, seen)
}

async fn fixture(url: String) -> (tempfile::TempDir, DbWorker, Arc<IndexService>) {
    let root = tempfile::tempdir().unwrap();
    let db = DbWorker::open(root.path().join("shellboy.db"))
        .await
        .unwrap();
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
    config.indexing.auto_history = true;
    config.indexing.retries = 0;
    let service = IndexService::new(db.clone(), Arc::new(config));
    service.set_change_clock(crate::control::ChangeClock::standalone());
    db.call(|db| {
        let body = json!({"role":"user","content":[{"type":"input_text","text":"synthetic source"}]}).to_string();
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES('source','user','2026-01-01T00:00:00Z',?1,?2,?3)", params![body,body.len() as i64,hash(body.as_bytes())])?;
        Ok(())
    }).await.unwrap();
    (root, db, service)
}

async fn proxy() -> (
    String,
    oneshot::Receiver<()>,
    oneshot::Sender<bool>,
    JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (entered, started) = oneshot::channel();
    let (release, outcome) = oneshot::channel();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut part = [0; 4096];
            let n = socket.read(&mut part).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&part[..n]);
            assert!(bytes.len() <= 64 * 1024);
            if let Some(at) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                let length = String::from_utf8_lossy(&bytes[..at])
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|n| n.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= at + 4 + length {
                    let request: Value =
                        serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap();
                    assert_eq!(request["input"].as_array().unwrap().len(), 1);
                    break;
                }
            }
        }
        entered.send(()).unwrap();
        let success = outcome.await.unwrap();
        let (status, body) = if success {
            (200, json!({"data":[{"index":0,"embedding":[1.0,2.0]}]}))
        } else {
            (
                401,
                json!({"error":{"code":"invalid_api_key","message":"synthetic authorization failure"}}),
            )
        };
        let body = body.to_string();
        socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    });
    (url, started, release, task)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn saved_signal_is_distinct_from_wake_and_observes_claim_then_finished_or_failed_without_ui()
{
    for success in [false, true] {
        let (url, started, release, server) = proxy().await;
        let (_root, db, service) = fixture(url).await;
        let mut seen = 0;
        let args = IndexArgs::default();
        assert!(!take_mark(&service, &mut seen));
        service.status(args.clone().into()).await.unwrap();
        service.wake();
        assert!(take_signal(&service.notify));
        assert!(
            !take_mark(&service, &mut seen),
            "read/wake is not saved progress"
        );
        assert_eq!(
            service
                .enqueue_new(&["source".into()])
                .await
                .unwrap()
                .segments,
            1
        );
        assert!(take_mark(&service, &mut seen));
        let duplicate = service.enqueue_new(&["source".into()]).await.unwrap();
        assert_eq!(duplicate.segments, 0);
        assert!(
            !take_mark(&service, &mut seen),
            "INSERT OR IGNORE no-op is quiet"
        );
        let worker = service.clone();
        let processing =
            tokio::spawn(async move { worker.process_one(CancellationToken::new()).await });
        crate::test_watchdog::watchdog("committed index fixture", started)
            .await
            .unwrap()
            .unwrap();
        assert!(
            take_mark(&service, &mut seen),
            "claim is observable before HTTP completes"
        );
        assert_eq!(
            service.status(args.clone().into()).await.unwrap().running,
            1
        );
        assert!(
            !take_mark(&service, &mut seen),
            "status is a simple saved read"
        );
        release.send(success).unwrap();
        assert!(
            crate::test_watchdog::watchdog("committed index fixture", processing)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        );
        crate::test_watchdog::watchdog("committed index fixture", server)
            .await
            .unwrap()
            .unwrap();
        let status = service.status(args.into()).await.unwrap();
        assert_eq!(status.running, 0);
        assert_eq!(status.done, Some(u64::from(success)));
        assert_eq!(status.failed, u64::from(!success));
        assert_eq!(status.paused, !success);
        assert!(
            take_mark(&service, &mut seen),
            "adoption leaves one permit without a visible UI waiter"
        );
        assert!(
            !take_mark(&service, &mut seen),
            "coalesced, not an event queue"
        );
        if !success {
            assert!(service.process_one(CancellationToken::new()).await.unwrap());
            assert!(
                take_mark(&service, &mut seen),
                "paused discard is saved progress"
            );
            assert_eq!(service.status(Default::default()).await.unwrap().failed, 0);
        }
        assert!(!service.process_one(CancellationToken::new()).await.unwrap());
        assert!(!take_mark(&service, &mut seen), "idle work is quiet");
        if success {
            let space = service
                .status(Default::default())
                .await
                .unwrap()
                .space_id
                .unwrap();
            service.select_space(&space).await.unwrap();
            service.retry(IndexArgs::default()).await.unwrap();
            assert!(
                !take_mark(&service, &mut seen),
                "already-selected space and retry without failed work are no-ops"
            );
        }
        db.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn rejected_enqueue_rolls_back_without_signal_or_saved_job_and_retry_noop_is_quiet() {
    let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    let mut seen = 0;
    service.retry(IndexArgs::default()).await.unwrap();
    assert!(!take_mark(&service, &mut seen));
    db.call(|db| {
        db.execute_batch("CREATE TRIGGER reject_bootstrap BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'index.bootstrap.%' AND json_extract(NEW.value,'$.segment.start')=1 BEGIN SELECT RAISE(ABORT,'synthetic enqueue rollback'); END;")?;
        Ok(())
    }).await.unwrap();
    let source = service.load_source("source").await.unwrap().unwrap();
    let body_kind = source_bodies(&source)[0].0.clone();
    let work = [0, 1]
        .into_iter()
        .map(|start| {
            Work::pending(
                source.witness.canonical(),
                body_kind.clone(),
                Segment {
                    start,
                    end: start + 1,
                    text: if start == 0 { "s" } else { "y" }.into(),
                },
                "active",
                "synthetic-rollback",
            )
        })
        .collect();
    let error = service
        .enqueue_batch(service.key().unwrap(), work)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SaveFailed);
    assert!(!take_mark(&service, &mut seen));
    db.call(|db| {
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM app_meta WHERE key>=?1 AND key<?2",
                crate::storage::key_range("index.bootstrap"),
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM embedding_job", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn startup_partial_authorization_recovery_preserves_commit_signal_before_later_decode_error()
{
    let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    let mut seen = 0;
    db.call(|db| {
        db.execute(
            "INSERT INTO app_meta(key,value)VALUES('index.auto.a',?1)",
            [r#"{"node_id":"source","state":"running","error":null}"#],
        )?;
        db.execute(
            "INSERT INTO app_meta(key,value)VALUES('index.auto.b',?1)",
            [r#"{"state":"running"}"#],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let workers = service.start().unwrap();
    assert!(service.wait_ready(&CancellationToken::new()).await.is_err());
    workers.shutdown().await;
    assert!(
        take_mark(&service, &mut seen),
        "earlier per-row autocommit survives later decode failure"
    );
    assert!(!take_mark(&service, &mut seen));
    db.call(|db| {
        let first: AutoAdmission = json_meta(db, "index.auto.a")?.unwrap();
        assert_eq!(first.state, "failed");
        let second: Value = json_meta(db, "index.auto.b")?.unwrap();
        assert_eq!(second["state"], "running");
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn shutdown_between_recovery_pages_commits_only_the_finished_page() {
    crate::test_watchdog::watchdog("index shutdown between recovery pages", async {
        let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
        let keys = IndexKeys::new(service.profile_key.as_deref().unwrap());
        let first = keys.auto("000");
        let pending = keys.auto("pending");
        let tail = keys.auto("zzz");
        let (seed_first, seed_pending, seed_tail) = (first.clone(), pending.clone(), tail.clone());
        db.call(move |db| {
            let running = r#"{"node_id":"source","state":"running","error":null}"#;
            for key in [seed_first, seed_tail.clone()] {
                db.execute(
                    "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
                    params![key, running],
                )?;
            }
            db.execute(
                "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
                params![
                    seed_pending,
                    r#"{"node_id":"source","state":"pending","error":null}"#
                ],
            )?;
            // Force another page through the existing byte bound without
            // depending on the implementation's row count.
            for i in 0..3 {
                let key = seed_tail.replace("zzz", &format!("mid{i}"));
                let value =
                    json!({"node_id":"source","state":"failed","error":"x".repeat(384*1024)})
                        .to_string();
                db.execute(
                    "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
                    params![key, value],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
        let (entered, observed) = tokio::sync::oneshot::channel();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let mut gate = Some((entered, held));
        service.set_recovery_page_hook(move |pages| {
            if pages != 1 {
                return None;
            }
            let (entered, held) = gate.take().unwrap();
            entered.send(()).unwrap();
            Some(Box::pin(async move {
                let _ = held.await;
            }))
        });
        let workers = service.start().unwrap();
        observed.await.unwrap();
        let saved_states = || {
            let (first, pending, tail) = (first.clone(), pending.clone(), tail.clone());
            db.call(move |db| {
                let state = |key| -> Result<String, StorageError> {
                    Ok(db.query_row(
                        "SELECT json_extract(value,'$.state') FROM app_meta WHERE key=?1",
                        [key],
                        |row| row.get(0),
                    )?)
                };
                Ok((state(first)?, state(pending)?, state(tail)?))
            })
        };
        let before_stop = saved_states().await.unwrap();
        assert_eq!(
            before_stop,
            ("failed".into(), "pending".into(), "running".into()),
            "first and last rows must be in distinct recovery pages"
        );
        workers.shutdown().await;
        drop(release);
        assert_eq!(
            saved_states().await.unwrap(),
            before_stop,
            "shutdown must not run the next page or admit claims"
        );
        db.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn actual_control_index_retry_receipt_replay_does_not_clear_new_pause_or_notify_again() {
    use crate::{
        app::DataOwner,
        control::Control,
        protocol::{Command, Request},
    };
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "default_connection='fixture'\ndefault_model='synthetic'\n[connections.fixture]\nbase_url='http://127.0.0.1:9/v1'\n[embedding]\nconnection='fixture'\nmodel='synthetic'\n").unwrap();
    let owner = DataOwner::start(
        Some(config),
        Some(root.path().join("data")),
        root.path().into(),
    )
    .await
    .unwrap();
    let control = Control::new(&owner, root.path().into());
    control.start().await.unwrap();
    let mut seen = 0;
    assert!(!take_mark(&control.index, &mut seen));
    let key = IndexKeys::new(control.index.profile_key.as_deref().unwrap()).pause();
    let seed_key = key.clone();
    owner
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_meta(key,value)VALUES(?1,?2)",
                params![seed_key, json!({"kind":"synthetic_pause"}).to_string()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let request = Request::new(
        format!(
            "{}:index-notification-retry",
            owner.operation_epoch.current()
        ),
        Command::IndexRetry(IndexArgs::default()),
    );
    let first = control.request(request.clone()).await;
    assert!(first.ok, "{first:?}");
    assert!(take_mark(&control.index, &mut seen));
    assert!(!take_mark(&control.index, &mut seen));
    let seed_key = key.clone();
    owner
        .db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_meta(key,value)VALUES(?1,?2)",
                params![seed_key, json!({"kind":"later_pause"}).to_string()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let replay = control.request(request).await;
    assert!(replay.ok, "{replay:?}");
    assert_eq!(replay.result, first.result);
    assert!(
        !take_mark(&control.index, &mut seen),
        "replay never invokes the mutator again"
    );
    owner
        .db
        .call(move |db| {
            assert_eq!(
                meta(db, &key)?,
                Some(json!({"kind":"later_pause"}).to_string())
            );
            Ok(())
        })
        .await
        .unwrap();
    control.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn failed_rebuild_enqueue_releases_fence_and_blocks_activation() {
    let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    let profile = service.key().unwrap().to_owned();
    let group = "rebuild-failure";
    let current = IndexKeys::new(&profile).rebuild();
    db.call(move |db| {
        db.execute("INSERT INTO app_meta(key,value) VALUES(?1,'rebuild-failure')", [current])?;
        db.execute_batch("CREATE TRIGGER reject_bootstrap BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'index.bootstrap.%' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;")?;
        Ok(())
    }).await.unwrap();
    assert!(
        service
            .enqueue(&["source".into()], group, "explicit-rebuild", None)
            .await
            .is_err()
    );
    db.call(move |db| {
        let tx = db.transaction()?;
        let keys = IndexKeys::new(&profile);
        assert!(meta(&tx, &keys.enqueueing(group))?.is_none());
        assert!(meta(&tx, &keys.enqueue_failed(group))?.is_some());
        assert!(!maybe_activate_candidate(&tx, keys, group)?);
        tx.commit()?;
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn failed_activation_does_not_restore_released_enqueue_barrier() {
    let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    let profile = service.key().unwrap().to_owned();
    let p = profile.clone();
    db.call(move |db| {
        let keys = IndexKeys::new(&p);
        db.execute("INSERT INTO app_meta(key,value) VALUES(?1,'activation-failure')", [keys.rebuild()])?;
        // An empty candidate can activate; fail during the activation writes.
        db.execute("INSERT INTO index_space(id,profile_id,model_id,dimension,splitter_version,state,vec_table_name) VALUES('candidate','fixture','synthetic',2,?1,'candidate','unused')", [keys.splitter()])?;
        db.execute("INSERT INTO app_meta(key,value) VALUES(?1,'candidate')", [keys.group("activation-failure")])?;
        db.execute_batch("CREATE TRIGGER reject_activation BEFORE UPDATE ON index_space WHEN NEW.state='active' BEGIN SELECT RAISE(ABORT,'synthetic activation failure'); END;")?;
        Ok(())
    }).await.unwrap();
    assert!(
        service
            .enqueue(&[], "activation-failure", "explicit-rebuild", None)
            .await
            .is_err()
    );
    db.call(move |db| {
        let keys = IndexKeys::new(&profile);
        assert!(meta(db, &keys.enqueueing("activation-failure"))?.is_none());
        assert_eq!(
            meta(db, &keys.rebuild())?.as_deref(),
            Some("activation-failure")
        );
        assert_eq!(
            db.query_row(
                "SELECT state FROM index_space WHERE id='candidate'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "candidate"
        );
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn recovered_explicit_admissions_keep_authorization_with_automatic_history_disabled() {
    for authorization in ["explicit-backfill", "explicit-rebuild", "explicit-retry"] {
        let (_root, db, original) = fixture("http://127.0.0.1:9/v1".into()).await;
        let mut config = (*original.config).clone();
        config.indexing.auto_history = false;
        let service = IndexService::new(db.clone(), Arc::new(config));
        let profile = service.key().unwrap().to_owned();
        let p = profile.clone();
        db.call(move |db| {
            let witness = Witness {
                node_id: "source".into(),
                revision: 0,
                body_hash: Some(db.query_row(
                    "SELECT body_hash FROM node WHERE id='source'",
                    [],
                    |r| r.get(0),
                )?),
                raw: None,
            };
            let work = Work::pending(
                witness,
                "text".into(),
                Segment {
                    start: 0,
                    end: 1_100_000,
                    text: "x".repeat(1_100_000),
                },
                "active",
                authorization,
            );
            db.execute(
                "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
                params![IndexKeys::new(&p).bootstrap("legacy"), encode_json(&work)?],
            )?;
            queue::recover_inflight_page(db, None)?;
            Ok(())
        })
        .await
        .unwrap();
        let pause = IndexKeys::new(&profile).pause();
        let paused = pause.clone();
        db.call(move |db| {
            db.execute(
                "INSERT INTO app_meta(key,value) VALUES(?1,'paused')",
                [paused],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        assert!(!service.drain_authorization(&profile).await.unwrap());
        db.call(move |db| {
            db.execute("DELETE FROM app_meta WHERE key=?1", [pause])?;
            Ok(())
        })
        .await
        .unwrap();
        assert!(service.drain_authorization(&profile).await.unwrap());
        db.call(move |db| {
            let keys = IndexKeys::new(&profile);
            let value: String = db.query_row(
                "SELECT value FROM app_meta WHERE key>=?1 AND key<?2",
                keys.bootstrap_range(),
                |r| r.get(0),
            )?;
            let work: Work = decode_json(&value)?;
            assert_eq!(work.authorization, authorization);
            assert!(work.recovery);
            assert_eq!(work.segment.text, "synthetic source");
            db.execute(
                "INSERT INTO app_meta(key,value) VALUES(?1,'paused')",
                [keys.pause()],
            )?;
            assert_eq!(claim::discard_paused(db, &profile, None)?, Some(false));
            db.execute("DELETE FROM app_meta WHERE key=?1", [keys.pause()])?;
            let ClaimResult::Ready(claims) = claim::claim(db, keys, 1, 64_000, false, None)? else {
                panic!("recovered explicit work must be claimable with auto_history=false");
            };
            assert_eq!(claims[0].work.authorization, authorization);
            assert!(claims[0].work.recovery);
            Ok(())
        })
        .await
        .unwrap();
        db.shutdown().await.unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn failed_failure_marker_save_still_releases_enqueue_barrier() {
    let (_root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    let profile = service.key().unwrap().to_owned();
    let p = profile.clone();
    db.call(move |db| {
        db.execute("INSERT INTO app_meta(key,value) VALUES(?1,'marker-failure')", [IndexKeys::new(&p).rebuild()])?;
        db.execute_batch("CREATE TRIGGER reject_enqueue BEFORE INSERT ON app_meta WHEN NEW.key LIKE 'index.bootstrap.%' OR NEW.key LIKE 'index.enqueue_failed.%' BEGIN SELECT RAISE(ABORT,'synthetic enqueue or marker failure'); END;")?;
        Ok(())
    }).await.unwrap();
    assert!(
        service
            .enqueue(
                &["source".into()],
                "marker-failure",
                "explicit-rebuild",
                None
            )
            .await
            .is_err()
    );
    db.call(move |db| {
        assert!(meta(db, &IndexKeys::new(&profile).enqueueing("marker-failure"))?.is_none());
        Ok(())
    })
    .await
    .unwrap();
    db.shutdown().await.unwrap();
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn low_disk_holds_indexing_without_a_pause_or_discarding_the_queue() {
    let (root, db, service) = fixture("http://127.0.0.1:9/v1".into()).await;
    assert_eq!(
        service
            .enqueue_new(&["source".into()])
            .await
            .unwrap()
            .segments,
        1
    );
    // Injected free space for this temporary directory; below the 5 GiB default.
    crate::gc::force_free_for_test(root.path(), Some(1 << 30));
    assert!(!service.process_one(CancellationToken::new()).await.unwrap());
    assert!(service.capacity_allowed("k").await.unwrap() == Gate::DiskLow);
    assert!(service.disk_held.load(Ordering::Relaxed));
    let held = service.status(Default::default()).await.unwrap();
    assert!(!held.paused, "a transient hold saves no pause");
    assert_eq!((held.pending, held.running, held.failed), (1, 0, 0));
    // Space returns: the gate opens, the queue is intact and nothing was discarded.
    crate::gc::force_free_for_test(root.path(), Some(100 << 30));
    assert!(service.capacity_allowed("k").await.unwrap() == Gate::Open);
    assert!(!service.disk_held.load(Ordering::Relaxed));
    let after = service.status(Default::default()).await.unwrap();
    assert!(!after.paused);
    assert_eq!((after.pending, after.failed), (1, 0));
    db.shutdown().await.unwrap();
}
