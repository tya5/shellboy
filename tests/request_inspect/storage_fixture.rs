use super::*;

// Provision a separate pre-capture attempt. Copy the replay manifest written by
// the real attempt owner, rather than building a second encoder in the fixture.
pub(super) async fn historical_attempt_without_preamble(
    control: &Control,
    captured: &str,
) -> String {
    let captured = captured.to_owned();
    control.store.database.call(move |db| {
        let tx = db.transaction()?;
        let snapshot = uuid::Uuid::new_v4().to_string();
        let turn = uuid::Uuid::new_v4().to_string();
        let attempt = uuid::Uuid::new_v4().to_string();
        let project = "Historical project instructions";
        tx.execute("INSERT INTO instruction_snapshot(id,source_path,content_hash,body,observed_size,created_at) SELECT ?1,t.agents_path,?2,?3,?4,a.started_at FROM model_attempt a JOIN thread t ON t.id=a.thread_id WHERE a.id=?5", rusqlite::params![snapshot, sha256(project.as_bytes()), project, project.len() as i64, captured])?;
        tx.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at,instruction_snapshot_id) SELECT ?1,t.thread_id,t.run_id,'completed',t.created_at,?2 FROM model_attempt a JOIN turn t ON t.id=a.turn_id WHERE a.id=?3", rusqlite::params![turn, snapshot, captured])?;
        tx.execute("INSERT INTO model_attempt(id,turn_id,kind,thread_id,generation,selection_revision,profile_id,model_id,effort,reasoning_epoch,state,input_manifest_json,started_at) SELECT ?1,?2,kind,thread_id,generation,selection_revision,profile_id,model_id,effort,reasoning_epoch,state,input_manifest_json,started_at FROM model_attempt WHERE id=?3", rusqlite::params![attempt, turn, captured])?;
        tx.commit()?;
        Ok(attempt)
    }).await.unwrap()
}
