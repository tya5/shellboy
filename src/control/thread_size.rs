//! On-demand logical bytes from one owner inspection snapshot.
use crate::{
    protocol::{ApiError, ErrorCode, ThreadSizeBytes, ThreadSizeResult},
    storage::{DbWorker, StorageError},
};
use rusqlite::Connection;
use tokio_util::sync::CancellationToken;

const BATCH: usize = 512;

use crate::history::reachability::{LIVE_THREAD_ROOTS, RETAINED_EDGES};

const SCOPE: &str = "scope(id) AS (
    SELECT node_id FROM roots WHERE thread_id=?1 AND node_id IS NOT NULL
    UNION SELECT e.source FROM scope s JOIN retained e ON e.output=s.id
)";

const SHARED: &str = "EXISTS(
    WITH RECURSIVE consumers(id) AS (
        SELECT {node}
        UNION SELECT e.output FROM consumers c JOIN retained e ON e.source=c.id
    ) SELECT 1 FROM consumers c JOIN roots r ON r.node_id=c.id WHERE r.thread_id<>?1
)";

pub(super) async fn measure(
    database: &DbWorker,
    thread: String,
    disconnected: CancellationToken,
    cancel: CancellationToken,
) -> Result<ThreadSizeResult, ApiError> {
    let _stop_if_dropped = cancel.clone().drop_guard();
    let requested = thread.clone();
    let measurement =
        super::db::read_only_with_cancel(database, "ThreadSize", Some(cancel.clone()), move |db| {
            read(db, &requested)
        });
    tokio::pin!(measurement);
    let result = tokio::select! {
        biased;
        _ = disconnected.cancelled() => {
            cancel.cancel();
            measurement.await
        }
        result = &mut measurement => result,
    };
    if cancel.is_cancelled() || disconnected.is_cancelled() {
        return Ok(ThreadSizeResult::Cancelled { thread_id: thread });
    }
    result
}

fn read(db: &Connection, thread: &str) -> Result<ThreadSizeResult, StorageError> {
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM thread WHERE id=?1 AND deleted_at IS NULL)",
        [thread],
        |row| row.get::<_, bool>(0),
    )? {
        return Err(ApiError::new(ErrorCode::TargetUnavailable, "Thread does not exist").into());
    }
    let measured_at = chrono::Utc::now().to_rfc3339();
    let scope = format!(
        "WITH RECURSIVE roots AS NOT MATERIALIZED ({LIVE_THREAD_ROOTS}), retained AS NOT MATERIALIZED ({RETAINED_EDGES}), {SCOPE}"
    );
    let shared = |node: &str| SHARED.replace("{node}", node);
    let history = measure_rows(db, thread, &format!(
        "{scope}, items(key) AS (
           SELECT o.rowid FROM scope s CROSS JOIN output_item o ON o.node_id=s.id
           UNION SELECT o.rowid FROM turn u JOIN model_attempt m ON m.turn_id=u.id JOIN output_item o ON o.attempt_id=m.id
             WHERE u.thread_id=?1 AND o.node_id IS NULL
         )
         SELECT octet_length(n.payload_json),{},0 AS kind,n.rowid AS key FROM scope s CROSS JOIN node n ON n.id=s.id WHERE n.payload_json IS NOT NULL
         UNION ALL
         SELECT octet_length(o.payload_json),{},1,o.rowid FROM items i JOIN output_item o ON o.rowid=i.key
         ORDER BY kind,key", shared("n.id"), shared("o.node_id")
    ))?;
    let raw = measure_rows(db, thread, &format!(
        "{scope}, shells(id) AS (
           SELECT x.id FROM run r JOIN shell_execution x ON x.owner_run_id=r.id WHERE r.thread_id=?1
           UNION SELECT x.id FROM schedule q JOIN shell_execution x ON x.schedule_id=q.id WHERE q.thread_id=?1
           UNION SELECT x.id FROM shell_execution x WHERE x.detached_thread_id=?1
           UNION SELECT c.operation_id FROM scope s JOIN tool_result t ON t.node_id=s.id
               JOIN tool_call c ON c.group_id=t.group_id AND c.call_id=t.call_id WHERE c.operation_id IS NOT NULL
         )
         SELECT length(o.bytes),EXISTS(SELECT 1 FROM shell_execution x JOIN run r ON r.id=x.owner_run_id JOIN thread t ON t.id=r.thread_id WHERE x.id=o.execution_id AND t.id<>?1 AND t.deleted_at IS NULL)
         OR EXISTS(SELECT 1 FROM shell_execution x JOIN schedule q ON q.id=x.schedule_id JOIN thread t ON t.id=q.thread_id WHERE x.id=o.execution_id AND t.id<>?1 AND t.deleted_at IS NULL)
         OR EXISTS(SELECT 1 FROM shell_execution x JOIN thread t ON t.id=x.detached_thread_id WHERE x.id=o.execution_id AND t.id<>?1 AND t.deleted_at IS NULL)
         OR EXISTS(SELECT 1 FROM tool_call c JOIN tool_result t ON t.group_id=c.group_id AND t.call_id=c.call_id WHERE c.operation_id=o.execution_id AND {})
         FROM shells s CROSS JOIN output_chunk o ON o.execution_id=s.id ORDER BY o.rowid", shared("t.node_id")
    ))?;
    let managed = measure_rows(db, thread, &format!(
        "{scope}, candidates(key) AS (
           SELECT m.rowid FROM scope s JOIN attachment_ref a ON a.source_node_id=s.id JOIN managed_file m ON m.absolute_path=a.absolute_path
             WHERE a.ownership='managed_clipboard' AND m.state<>'deleted'
           UNION SELECT m.rowid FROM attachment_selection a JOIN attachment_ref f ON f.id=a.attachment_id
             JOIN managed_file m ON m.absolute_path=f.absolute_path WHERE a.thread_id=?1 AND a.state='active' AND f.ownership='managed_clipboard' AND m.state<>'deleted'
         )
         SELECT COALESCE(m.raw_size,0),EXISTS(SELECT 1 FROM attachment_ref a WHERE a.absolute_path=m.absolute_path
             AND ({} OR EXISTS(SELECT 1 FROM attachment_selection a2 JOIN thread t ON t.id=a2.thread_id
                  WHERE a2.attachment_id=a.id AND a2.state='active' AND t.id<>?1 AND t.deleted_at IS NULL)))
         FROM candidates c JOIN managed_file m ON m.rowid=c.key ORDER BY m.rowid", shared("a.source_node_id")
    ))?;
    Ok(ThreadSizeResult::Measured {
        thread_id: thread.into(),
        measured_at,
        history,
        raw,
        managed,
    })
}

fn measure_rows(db: &Connection, thread: &str, sql: &str) -> rusqlite::Result<ThreadSizeBytes> {
    let mut counts = ThreadSizeBytes {
        own_bytes: 0,
        shared_bytes: 0,
    };
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([thread])?;
    loop {
        for _ in 0..BATCH {
            let Some(row) = rows.next()? else {
                return Ok(counts);
            };
            let bytes = u64::try_from(row.get::<_, i64>(0)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Integer,
                    Box::new(e),
                )
            })?;
            if row.get::<_, bool>(1)? {
                counts.shared_bytes += bytes;
            } else {
                counts.own_bytes += bytes;
            }
        }
        // Keep the cursor and snapshot; do not build or collect another candidate set.
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_size_attributes_deleted_receipts_only_to_the_live_sender_that_retains_them() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch(r#"INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at,deleted_at) VALUES
            ('sender','/','','p','m','now',NULL),('other','/','','p','m','now',NULL),('deleted','/','','p','m','now','now');
            INSERT INTO node(id,kind,created_at,payload_json) VALUES('sent','user','now','[1]'),('saved','user','now','[42]'),('pending','user','now','[123]');
            INSERT INTO thread_path VALUES('other',0,'saved'),('other',1,'pending');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json) VALUES
                ('done','done','{"kind":"model","thread_id":"sender"}','deleted','sent','applied','now','{"reply":{"state":"replied","node_id":"saved"}}'),
                ('open','open','{"kind":"model","thread_id":"sender"}','deleted','pending','applied','now','{"reply":{"state":"pending"}}');"#).unwrap();
        for (id, own_bytes, shared_bytes) in [("sender", 3, 4), ("other", 5, 4)] {
            let ThreadSizeResult::Measured { history, .. } = read(&db, id).unwrap() else {
                panic!("not measured")
            };
            assert_eq!(
                history,
                ThreadSizeBytes {
                    own_bytes,
                    shared_bytes
                }
            );
        }
    }

    #[test]
    fn thread_size_counts_distinct_shared_and_own_payloads_across_batches() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(crate::storage::CURRENT_SCHEMA).unwrap();
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES
            ('t','/','','p','m','now'),('fork','/','','p','m','now'),('unrelated','/','','p','m','now');
            WITH RECURSIVE k(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM k WHERE i<512)
                INSERT INTO node(id,kind,created_at,payload_json) SELECT 'n'||i,'user','now','{}' FROM k;
            INSERT INTO node(id,kind,created_at,payload_json) VALUES('source','user','now','[1]'),('outside','user','now','[123]');
            INSERT INTO thread_path SELECT 't', rowid, id FROM node WHERE id GLOB 'n*';
            INSERT INTO thread_path VALUES('fork',0,'n0'),('unrelated',0,'outside');
            INSERT INTO replacement VALUES('r','n0','k','f','p','completed','now');
            INSERT INTO replacement_source VALUES('r',0,'source',0,NULL);
            INSERT INTO node(id,kind,created_at,payload_json) VALUES('receipt-message','user','now',NULL),('saved-reply','user','now','[42]');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,created_at,result_json)
                VALUES('rt','rt-op','{}','t','receipt-message','applied','now','{\"reply\":{\"state\":\"replied\",\"node_id\":\"saved-reply\"}}'),
                    ('rf','rf-op','{}','fork','receipt-message','applied','now','{\"reply\":{\"state\":\"replied\",\"node_id\":\"saved-reply\"}}');
            INSERT INTO shell_execution(id,detached_thread_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at)
                VALUES('shell','t','shell-op','exited','/','{}','utf-8','utf-8','closed','now');
            INSERT INTO output_chunk VALUES('shell',0,'stdout',0,X'010203','now');
            INSERT INTO attachment_ref VALUES('shared-file','n0','/shared','image','managed_clipboard','now'),
                ('own-file','n1','/own','image','managed_clipboard','now'),('external-file','n1','/external','file','external','now');
            INSERT INTO managed_file(id,absolute_path,attachment_id,state,raw_size,created_at)
                VALUES('m1','/shared','shared-file','ready',13,'now'),('m2','/own','own-file','ready',17,'now'),
                    ('m3','/external','external-file','ready',23,'now');").unwrap();
        let ThreadSizeResult::Measured {
            history,
            raw,
            managed,
            ..
        } = read(&db, "t").unwrap()
        else {
            panic!("not measured")
        };
        assert_eq!(
            history,
            ThreadSizeBytes {
                own_bytes: 1024,
                shared_bytes: 9
            }
        );
        assert_eq!(
            raw,
            ThreadSizeBytes {
                own_bytes: 3,
                shared_bytes: 0
            }
        );
        assert_eq!(
            managed,
            ThreadSizeBytes {
                own_bytes: 17,
                shared_bytes: 13
            }
        );
        assert!(
            matches!(read(&db, "t-prefix"), Err(StorageError::Operation(error)) if error.code==ErrorCode::TargetUnavailable)
        );
    }
}
