use super::*;

const EXECUTION: &str = "81d14772-5346-4b6b-b4d0-1fa65930a950";

async fn retained_output(
    bytes: Vec<u8>,
    tombstone: Option<&str>,
) -> (tempfile::TempDir, ShellOutputReader) {
    let dir = tempfile::tempdir().unwrap();
    let db = DbWorker::open(dir.path().join("db")).await.unwrap();
    let tombstone = tombstone.map(str::to_owned);
    db.call(move |db| {
        db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/AGENTS.md','p','m','now'); INSERT INTO run(id,thread_id,state,created_at) VALUES('r','t','live','now'); INSERT INTO turn(id,thread_id,run_id,state,created_at) VALUES('u','t','r','running','now');")?;
        db.execute("INSERT INTO shell_execution(id,owner_run_id,turn_id,operation_id,state,cwd,shell_json,input_encoding,output_encoding,stdin_state,started_at,saved_sequence,output_complete,raw_tombstone) VALUES(?1,'r','u','op','exited','/','{}','UTF-8','Shift_JIS','closed','now',1,1,?2)", rusqlite::params![EXECUTION,tombstone])?;
        db.execute("INSERT INTO output_chunk(execution_id,sequence,stream,stream_offset,bytes,received_at) VALUES(?1,0,'stdout',0,?2,'now')", rusqlite::params![EXECUTION,bytes])?;
        Ok(())
    }).await.unwrap();
    (dir, ShellOutputReader::new(db, "instance"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn bounded_excerpt_continues_using_stored_encoding() {
    let text = format!("START{}END", "日本語".repeat(2000));
    let (bytes, _, bad) = encoding_rs::SHIFT_JIS.encode(&text);
    assert!(!bad);
    let (_dir, reader) = retained_output(bytes.into_owned(), None).await;
    let excerpt = reader.excerpt(EXECUTION, 100).await.unwrap();
    assert!(excerpt.text.len() <= 100);
    assert!(excerpt.text.starts_with("START") && excerpt.text.ends_with("END"));
    assert!(!excerpt.text.contains('�'));
    let head: String = text
        .chars()
        .zip(excerpt.text.chars())
        .take_while(|(expected, shown)| expected == shown)
        .map(|(_, shown)| shown)
        .collect();
    assert!(head.starts_with("START日本語"));
    let command = excerpt.read_command.unwrap();
    let cursor = command
        .strip_prefix(&format!(
            "shellboy shell read --execution {EXECUTION} --cursor "
        ))
        .unwrap();
    let read = reader
        .read(ShellReadArgs {
            execution_id: EXECUTION.into(),
            expected_owner: None,
            tail: false,
            segments: false,
            cursor: Some(cursor.into()),
            encoding: None,
            limit_bytes: 65536,
        })
        .await
        .unwrap();
    assert_eq!(head + &read.text, text);
    assert!(!read.decode_errors);
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn expired_excerpt_never_returns_remaining_raw_output_or_a_pointer() {
    let (_dir, reader) = retained_output(
        b"remaining".to_vec(),
        Some(r#"{"reason":"raw_retention_capacity","state":"deleting","generation":1}"#),
    )
    .await;
    let excerpt = reader.excerpt(EXECUTION, 128).await.unwrap();
    assert!(excerpt.text.contains("raw_retention_capacity"));
    assert!(!excerpt.text.contains("remaining"));
    assert!(excerpt.read_command.is_none());
}
