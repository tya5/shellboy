//! Normalize open v106 duties; runtime never guesses the owner.
use rusqlite::{Transaction, params};

const PAGE: &str = "SELECT created_at,id FROM receipt INDEXED BY receipt_pending_by_time
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask')
 AND (created_at,id)>(?1,?2) ORDER BY created_at,id LIMIT 128";

const ASSIGN: &str = "UPDATE receipt AS r SET result_json=json_set(result_json,'$.reply.owner_run_id',
 CASE WHEN json_extract(r.result_json,'$.reply.reopened_after') IS NOT NULL
    OR r.hold_reason='recovered_at_explicit_resume' THEN
   COALESCE((SELECT live.id FROM run live INDEXED BY one_live_run
    WHERE live.thread_id=r.target_thread_id AND live.state IN ('live','stopping') AND live.state='live'),r.run_id)
 ELSE r.run_id END)
 WHERE r.id=?1 AND r.path_admission='admitted'
 AND json_extract(r.result_json,'$.reply.state')='pending'
 AND json_extract(r.result_json,'$.ask_name') IS NULL
 AND json_extract(r.result_json,'$.to_human') IS NOT 1
 AND json_extract(r.result_json,'$.reply.owner_run_id') IS NULL
 AND (json_extract(r.result_json,'$.reply.reopened_after') IS NULL OR EXISTS(
   SELECT 1 FROM receipt q INDEXED BY receipt_message_node
   JOIN receipt a INDEXED BY receipt_message_node ON a.message_node_id=json_extract(q.result_json,'$.reply.node_id')
    AND a.target_thread_id=r.target_thread_id AND a.path_admission='admitted'
   WHERE q.message_node_id=json_extract(r.result_json,'$.reply.reopened_after')) OR EXISTS(
   SELECT 1 FROM event e JOIN node n ON n.notification_event_id=e.id JOIN turn u ON u.id=n.turn_id
   WHERE e.id='reply-outcome-'||json_extract(r.result_json,'$.reply.reopened_after')
    AND e.target_thread_id=r.target_thread_id AND e.kind='reply_outcome' AND u.thread_id=r.target_thread_id))";

pub(super) fn backfill(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    // The only range walk is the partial open-duty index. Each page updates by
    // primary key; answer, notification and live Run probes are indexed.
    // Recovery's source IDs are inside an event payload under a random event
    // key; the receipt cannot reach it by index. Do not scan events to guess.
    // Turn carry preserves the Run, so its original assignment is sufficient.
    let mut page = tx.prepare(PAGE)?;
    let mut assign = tx.prepare(ASSIGN)?;
    let (mut at, mut id) = (String::new(), String::new());
    loop {
        let rows = page
            .query_map(params![at, id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            return Ok(());
        }
        for (created, receipt) in rows {
            assign.execute([&receipt])?;
            (at, id) = (created, receipt);
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use crate::control::{db::message_details, reply::terminal_tx};
    use rusqlite::Connection;
    use serde_json::{Value, json};

    #[test]
    fn upgrade_paged_open_duties_ignores_large_closed_history() {
        let mut db = crate::storage::historical_memory(69);
        for migration in super::super::pending(69).take_while(|step| step.version <= 106) {
            super::super::apply_migration(&mut db, migration).unwrap();
        }
        let version: i64 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 106);
        db.execute_batch(r#"
            INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at)
            VALUES ('t','/','','p','m','now'),('asker','/','','p','m','now');
            INSERT INTO run(id,thread_id,state,created_at) VALUES
                ('first','t','stopped','1'),('ended-recovery','t','stopped','2'),('unrelated','t','live','3'),('asker-run','asker','live','3');
            WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<20000)
            INSERT INTO node(id,kind,created_at,payload_json) SELECT 'cold-'||n,'user','0','{}' FROM seq;
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json)
            SELECT id,id,'{"kind":"human"}','t',id,'applied','admitted','0','{"reply":{"state":"replied"}}' FROM node;
            INSERT INTO node(id,kind,created_at,payload_json) VALUES
                ('recovered','user','1','{}'),('reopened','user','1','{}'),('question','user','2','{}'),('answer','user','3','{}'),('ordinary','user','1','{}'),('queued','user','4','{}'),('already-owned','user','4','{}');
            INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,run_id,state,path_admission,hold_reason,created_at,result_json) VALUES
                ('recovered','recovered','{"kind":"model","thread_id":"asker","instance_id":"fixture","run_id":"asker-run","turn_id":"asker-turn","execution_id":"asker-shell"}','t','recovered','first','applied','admitted','recovered_at_explicit_resume','1','{"reply":{"state":"pending"}}'),
                ('reopened','reopened','{"kind":"model","thread_id":"asker","instance_id":"fixture","run_id":"asker-run","turn_id":"asker-turn","execution_id":"asker-shell"}','t','reopened','first','applied','admitted',NULL,'1','{"reply":{"state":"pending","reopened_after":"question"}}'),
                ('question','question','{"kind":"human"}','t','question','first','applied','admitted',NULL,'2','{"reply":{"state":"replied","node_id":"answer"}}'),
                ('answer','answer','{"kind":"human"}','t','answer','first','applied','admitted',NULL,'3','{"reply_to":"question"}'),
                ('ordinary','ordinary','{"kind":"human"}','t','ordinary','first','applied','admitted',NULL,'1','{"reply":{"state":"pending"}}'),
                ('queued','queued','{"kind":"human"}','t','queued','first','applied','admitted',NULL,'4','{"reply":{"state":"pending","reopened_after":"unadmitted-question"}}'),
                ('already-owned','already-owned','{"kind":"human"}','t','already-owned','first','applied','admitted',NULL,'4','{"reply":{"state":"pending","owner_run_id":"unrelated"}}');
            INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at) VALUES
                ('synthetic-random-event-id','context_changed','{}','t','{"kind":"interrupted_messages_recovered","change":{"run_id":"ended-recovery","sources":[{"receipt_id":"recovered"}]}}','3');
        "#).unwrap();
        super::super::run(&mut db, 106, &|_, _| {}, &|| {}).unwrap();
        let state = |db: &Connection, message| {
            serde_json::to_value(message_details(db, message).unwrap()).unwrap()["reply"]["state"]
                .clone()
        };
        let notices = |db: &Connection| {
            db.prepare("SELECT e.payload_ref_json FROM event e JOIN delivery d ON d.event_id=e.id WHERE e.target_thread_id='asker' AND d.recipient_id='asker-run' AND e.kind='reply_outcome' AND d.state='pending' ORDER BY e.id")
                .unwrap().query_map([], |row| row.get::<_,String>(0)).unwrap()
                .map(|payload| serde_json::from_str::<Value>(&payload.unwrap()).unwrap())
                .collect::<Vec<_>>()
        };
        for id in ["recovered", "reopened"] {
            assert_eq!(state(&db, id), "pending");
        }
        assert!(notices(&db).is_empty());
        let tx = db.transaction().unwrap();
        tx.execute("UPDATE run SET state='completed' WHERE id='unrelated'", [])
            .unwrap();
        terminal_tx(
            &tx,
            "unrelated",
            "end",
            &mut Vec::new(),
            (&mut Vec::new(), &mut Default::default()),
        )
        .unwrap();
        tx.commit().unwrap();
        for id in ["recovered", "reopened"] {
            assert_eq!(state(&db, id), "ignored");
        }
        assert_eq!(
            notices(&db),
            [
                json!({"kind":"reply_outcome","message_id":"recovered","state":"ignored"}),
                json!({"kind":"reply_outcome","message_id":"reopened","state":"ignored"}),
            ]
        );
    }
}
