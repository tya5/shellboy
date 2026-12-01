//! Shared relational fixtures for terminal attempt transition tests.

use rusqlite::Connection;

/// Build a real thread → run → turn → model-attempt scope with the fields read
/// by both terminal CAS logic and bounded automatic-compaction accounting.
pub(crate) fn terminal_attempt_fixture(attempt_id: &str, state: &str) -> Connection {
    let db = Connection::open_in_memory().expect("open terminal-attempt fixture");
    db.execute_batch(
        "CREATE TABLE thread(id TEXT PRIMARY KEY);
         CREATE TABLE app_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
         CREATE TABLE run(id TEXT PRIMARY KEY,thread_id TEXT NOT NULL,state TEXT NOT NULL);
         CREATE TABLE turn(id TEXT PRIMARY KEY,thread_id TEXT NOT NULL,run_id TEXT NOT NULL,state TEXT NOT NULL,generation INTEGER NOT NULL);
         CREATE TABLE model_attempt(
             id TEXT PRIMARY KEY,kind TEXT NOT NULL,thread_id TEXT NOT NULL,turn_id TEXT NOT NULL,state TEXT NOT NULL,generation INTEGER NOT NULL,
             error_json TEXT,response_id TEXT,usage_json TEXT,ended_at TEXT,
             input_manifest_json TEXT NOT NULL DEFAULT '{}',profile_id TEXT NOT NULL,model_id TEXT NOT NULL
         );
         INSERT INTO thread VALUES('t');
         INSERT INTO run VALUES('run','t','live');
         INSERT INTO turn VALUES('turn','t','run','running',1);",
    )
    .expect("create relational terminal-attempt fixture");
    db.execute(
        "INSERT INTO model_attempt(kind,thread_id,id,turn_id,state,generation,error_json,response_id,usage_json,ended_at,input_manifest_json,profile_id,model_id)
         VALUES('conversation',(SELECT thread_id FROM turn WHERE id='turn'),?1,'turn',?2,1,'{\"original\":true}','original','{}','original','{}','c','m')",
        rusqlite::params![attempt_id, state],
    )
    .expect("insert scoped model-attempt fixture");
    db
}

/// Seed the pre-retention owner state for the cancelled-draft client witness.
pub(crate) async fn seed_cancelled_copy_retention(owner: &crate::app::DataOwner, file: String) {
    use rusqlite::params;
    use serde_json::json;
    owner.db.call(move|db| {
            let tx=db.transaction()?;
            let body=json!({"role":"user","content":[{"type":"input_text","text":"before"},{"type":"attachment_ref","attachment_id":"retention-file"},{"type":"input_text","text":"after"}]}).to_string();
            tx.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash)VALUES('retention-message','user','0',?1,?2,?3)",params![body,body.len()as i64,crate::digest::sha256_hex(body.as_bytes())])?;
            let receipt=json!({"draft_submission":{"operation_id":"retention-op","source_draft_id":"retention-composer","source_revision":7,"message_id":"retention-message"}}).to_string();
            tx.execute("INSERT INTO receipt(id,client_operation_id,sender_json,target_thread_id,message_node_id,state,path_admission,created_at,result_json)VALUES('retention-message','retention-op','null','thread','retention-message','held','unadmitted','0',?1)",[receipt])?;
            tx.execute("INSERT INTO attachment_ref(id,source_node_id,absolute_path,input_kind,ownership,created_at)VALUES('retention-file','retention-message',?1,'file','external','0')",[file])?;
            let body=json!({"draft_id":"retention-composer","revision":7,"text":"beforeafter","attachments":[],"_submission":{"operation_id":"retention-op","source_draft_id":"retention-composer","source_revision":7}}).to_string();
            tx.execute("INSERT INTO draft VALUES(?1,'thread',7,?2,'submitted','0')",params![crate::control::db::DraftSubmission::id_for_operation("retention-op"),body])?;
            tx.commit()?;Ok(())
        }).await.unwrap();
}

/// Fill only the ordinary receipt budget for a disposable owner.
pub(crate) async fn fill_ordinary_receipt_budget(control: &super::Control) {
    let instance = control.store.instance_id.clone();
    let epoch = control.store.operation_epoch.clone();
    control
        .store
        .database
        .call(move |db| {
            super::receipt::fill_ordinary_budget_for_test(db, &epoch, &instance)?;
            Ok(())
        })
        .await
        .unwrap();
}

/// A failed shell result selected in the disposable fixture's History.
pub(crate) fn seed_failed_history_tool(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("INSERT INTO model_attempt(kind,thread_id,id,turn_id,generation,selection_revision,profile_id,model_id,reasoning_epoch,state,input_manifest_json,started_at)VALUES('conversation',(SELECT thread_id FROM turn WHERE id='target-run'),'no-raw-attempt','target-run',0,0,'fixture','fixture-model',0,'completed','{}','now');
              INSERT INTO tool_group(id,attempt_id,turn_id,state,created_at)VALUES('no-raw-group','no-raw-attempt','target-run','completed','now');
              INSERT INTO node(id,turn_id,kind,created_at,payload_json)VALUES('no-raw-node','target-run','tool_result','now','{\"group_id\":\"no-raw-group\",\"item\":{\"type\":\"function_call_output\",\"call_id\":\"one\",\"output\":\"{\\\"status\\\":\\\"exited\\\",\\\"exit_code\\\":1}\"}}');
              INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,exit_code,output_complete,started_at)VALUES('no-raw-exec','target-run','target-run','no-raw-exec','exited','/','{}','UTF-8','UTF-8','closed',1,1,'now');
              INSERT INTO tool_call(group_id,call_id,ordinal,tool_name,arguments_json,state,operation_id)VALUES('no-raw-group','one',0,'shell','{}','completed','no-raw-exec');
              INSERT INTO tool_result(group_id,call_id,node_id,status)VALUES('no-raw-group','one','no-raw-node','exited');
              INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES('thread',0,'no-raw-node');
              UPDATE node SET payload_bytes=octet_length(payload_json) WHERE id='no-raw-node';
              ")
}
