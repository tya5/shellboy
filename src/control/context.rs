//! Append-only context observations. They never create a Turn or wake a wait.
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(crate) fn record(
    tx: &Connection,
    thread: &str,
    kind: &str,
    actor: Value,
    change: Value,
    at: &str,
) -> rusqlite::Result<()> {
    tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,created_at) VALUES(?1,'context_changed',?2,?3,?4,?5)", params![uuid::Uuid::new_v4().to_string(),actor.to_string(),thread,json!({"kind":kind,"actor":actor,"change":change,"observed_at":at,"timezone":chrono::Local::now().offset().to_string()}).to_string(),at])?;
    Ok(())
}
pub(super) fn record_fact(
    tx: &Connection,
    thread: &str,
    kind: &str,
    actor: Value,
    change: Value,
    at: &str,
    fact: super::notification::Fact,
) -> rusqlite::Result<()> {
    insert_fact(
        tx,
        &uuid::Uuid::new_v4().to_string(),
        thread,
        kind,
        actor,
        change,
        at,
        fact,
    )
}

#[allow(clippy::too_many_arguments)]
fn insert_fact(
    tx: &Connection,
    event_id: &str,
    thread: &str,
    kind: &str,
    actor: Value,
    mut change: Value,
    at: &str,
    fact: super::notification::Fact,
) -> rusqlite::Result<()> {
    if let super::notification::Fact::TurnStarted {
        input_operation_id: Some(id),
    } = &fact
    {
        change["input_operation_id"] = json!(id);
    }
    tx.execute("INSERT INTO event(id,kind,source_json,target_thread_id,payload_ref_json,semantic_json,created_at) VALUES(?1,'context_changed',?2,?3,?4,?5,?6)",params![event_id,actor.to_string(),thread,json!({"kind":kind,"actor":actor,"change":change,"observed_at":at,"timezone":chrono::Local::now().offset().to_string()}).to_string(),fact.encoded(),at])?;
    Ok(())
}

/// Attach the effect to the settings notice, not to a separate event kind.
pub(super) fn record_ended_agent_work(
    tx: &Connection,
    thread: &str,
    setting: super::notification::Setting,
    at: &str,
) -> rusqlite::Result<()> {
    use rusqlite::OptionalExtension;
    let key = match setting {
        super::notification::Setting::Cwd => "cwd",
        super::notification::Setting::Connection => "connection",
        _ => unreachable!("only incompatible settings end background work"),
    };
    let event: Option<(String, bool)> = tx.query_row(
        "SELECT e.id,EXISTS(SELECT 1 FROM node WHERE notification_event_id=e.id) FROM event e WHERE e.target_thread_id=?1 AND e.kind='context_changed' AND json_extract(e.payload_ref_json,'$.kind')='thread_settings' AND EXISTS(SELECT 1 FROM json_each(e.semantic_json,'$.changed_fields') WHERE value=?2) ORDER BY e.created_at DESC,e.id DESC LIMIT 1",
        rusqlite::params![thread, key], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    if let Some((id, false)) = event {
        tx.execute("UPDATE event SET payload_ref_json=json_set(payload_ref_json,'$.change.agent_background_ended',json('true')),semantic_json=json_set(semantic_json,'$.agent_background_ended',json('true')) WHERE id=?1", [id])?;
    } else {
        record_fact(
            tx,
            thread,
            "thread_settings",
            json!({"kind":"shellboy"}),
            json!({"agent_background_ended":true}),
            at,
            super::notification::Fact::ThreadSettingsChanged {
                changed_fields: vec![setting],
                agent_background_ended: Some(true),
            },
        )?;
    }
    Ok(())
}

pub(super) fn turn_started(
    tx: &Connection,
    thread: &str,
    run: &str,
    turn: &str,
    at: &str,
    input_operation_id: Option<&str>,
) -> rusqlite::Result<()> {
    let previous: Option<String> = tx.query_row(
        "SELECT max(ended_at) FROM turn WHERE thread_id=?1 AND id<>?2 AND ended_at IS NOT NULL",
        params![thread, turn],
        |row| row.get(0),
    )?;
    // The start event shares its Turn's random key so live admission can find it by primary key.
    insert_fact(
        tx,
        turn,
        thread,
        "turn_started",
        json!({"kind":"shellboy"}),
        json!({"run_id":run,"turn_id":turn,"previous_turn_ended_at":previous}),
        at,
        super::notification::Fact::turn_started(input_operation_id),
    )
}
