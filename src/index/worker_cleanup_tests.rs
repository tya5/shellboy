use super::{Config, DbWorker, IndexService};
use crate as shellboy;
use crate::{control::ChangeClock, protocol::IndexArgs};
use serde_json::Value;
#[path = "../../tests/support/index_worker_fixture.rs"]
#[allow(dead_code)] // This module and the integration suite share their loopback fixture.
mod fixture;
#[path = "../../tests/support/legacy_rows.rs"]
#[allow(dead_code)] // The integration suite also uses seed() without extra rows.
mod legacy_rows;
use crate::storage as schema42_fixture;
use fixture::{Fixture, Reply};

fn args() -> IndexArgs {
    IndexArgs::default()
}

async fn run_until_pause_is_drained(
    f: &Fixture,
) -> (super::IndexWorkers, crate::protocol::IndexStatus) {
    let clock = ChangeClock::standalone();
    f.service.set_change_clock(clock.clone());
    let mut seen = 0;
    let workers = f.service.start().unwrap();
    f.service
        .wait_ready(&tokio_util::sync::CancellationToken::new())
        .await
        .unwrap();
    let status = crate::test_watchdog::watchdog("workers publish saved pause cleanup", async {
        loop {
            let status = f.service.status(args().into()).await.unwrap();
            if status.paused && status.failed == 0 && status.pending == 0 {
                break status;
            }
            clock.await_index_mark(&mut seen).await;
        }
    })
    .await
    .unwrap();
    (workers, status)
}

#[tokio::test]
async fn old_integer_reset_migrates_before_real_workers_and_exhausted_failures_trip_breaker() {
    let mut config = Config::default();
    config.indexing.retries = 0;
    config.indexing.retry_delays_ms.clear();
    let mut f = Fixture::new(config).await;
    f.node("seed", "cat seed").await;
    f.service.enqueue_new(&["seed".into()]).await.unwrap();
    f.drain().await;
    for i in 0..4 {
        let id = format!("failed-{i}");
        f.node(&id, "dog").await;
        f.service.enqueue_new(&[id]).await.unwrap();
    }
    let path = f._temp.path().join("shellboy.db");
    f.db.shutdown().await.unwrap();
    legacy_rows::seed_with(
        &path,
        10,
        &[
            "thread",
            "run",
            "turn",
            "node",
            "thread_path",
            "index_space",
            "embedding_job",
            "embedding_chunk",
        ],
        |tx| {
            tx.execute_batch("INSERT INTO app_meta SELECT key,value FROM generated.app_meta WHERE key GLOB 'index.*';
                INSERT OR REPLACE INTO app_meta(key,value) SELECT 'index.common_failures.'||value,'0' FROM app_meta WHERE key GLOB 'index.query_profile.*';").unwrap();
            let tables: Vec<(String, String)> = tx.prepare(
                "SELECT s.name,s.sql FROM generated.sqlite_schema s JOIN main.index_space i ON i.vec_table_name=s.name"
            ).unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
            for (table, ddl) in tables {
                assert!(
                    table.starts_with("shellboy_vec_")
                        && table
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                );
                tx.execute_batch(&ddl).unwrap();
                tx.execute_batch(&format!("INSERT INTO main.{table}(rowid,embedding) SELECT rowid,embedding FROM generated.{table}")).unwrap();
            }
        },
    );
    f.db = DbWorker::open(&path).await.unwrap();
    f.service = IndexService::new(f.db.clone(), f.config.clone());
    for _ in 0..3 {
        f.proxy.push(Reply::Error(503, "server_error"));
    }
    let (workers, status) = run_until_pause_is_drained(&f).await;
    assert_eq!(
        (status.done, status.failed, status.pending),
        (Some(1), 0, 0)
    );
    assert!(status.reason.unwrap().contains("server_error"));
    workers.shutdown().await;
    assert_eq!(
        f.proxy.count(),
        4,
        "one seed plus exactly three exhausted terminal failures"
    );
    f.db.call(|db| {
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM embedding_job WHERE state='running'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        let value: String = db.query_row(
            "SELECT value FROM app_meta WHERE key GLOB 'index.common_failures.*'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(serde_json::from_str::<Value>(&value).unwrap()["count"], 3);
        Ok(())
    })
    .await
    .unwrap();
    f.close().await;
}

#[tokio::test]
async fn malformed_current_counter_preserves_provider_failure_and_pauses_real_worker() {
    let f = Fixture::new(Config::default()).await;
    f.node("seed", "cat seed").await;
    f.service.enqueue_new(&["seed".into()]).await.unwrap();
    f.drain().await;
    f.db.call(|db| {
        db.execute("INSERT OR REPLACE INTO app_meta(key,value) SELECT 'index.common_failures.'||value,'{\"cause\":\"bad\",\"count\":\"broken\"}' FROM app_meta WHERE key GLOB 'index.query_profile.*'",[])?;
        Ok(())
    }).await.unwrap();
    for i in 0..2 {
        let id = format!("pending-{i}");
        f.node(&id, "dog").await;
        f.service.enqueue_new(&[id]).await.unwrap();
    }
    f.proxy.push(Reply::Error(400, "unknown_failure"));
    let (workers, status) = run_until_pause_is_drained(&f).await;
    assert_eq!(
        (status.done, status.failed, status.pending),
        (Some(1), 0, 0)
    );
    let reason = status.reason.unwrap();
    assert!(reason.contains("index_failure_adoption"), "{reason}");
    assert!(reason.contains("unknown_failure"), "{reason}");
    assert!(reason.contains("Stored index job is malformed"), "{reason}");
    workers.shutdown().await;
    assert_eq!(
        f.proxy.count(),
        2,
        "the paused worker must not request the second input"
    );
    f.db.call(|db| {
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM embedding_job WHERE state='running'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM app_meta WHERE key GLOB 'index.input.*'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        Ok(())
    })
    .await
    .unwrap();
    f.service.retry(args()).await.unwrap();
    f.drain().await;
    let status = f.service.status(args().into()).await.unwrap();
    assert!(!status.paused);
    assert_eq!(
        (status.done, status.failed, status.pending),
        (Some(1), 0, 0)
    );
    let mut gap = args();
    gap.source_ids = vec!["pending-0".into(), "pending-1".into()];
    f.service.backfill(gap).await.unwrap();
    f.drain().await;
    let status = f.service.status(args().into()).await.unwrap();
    assert_eq!(
        (status.done, status.failed, status.pending),
        (Some(3), 0, 0)
    );
    f.close().await;
}
