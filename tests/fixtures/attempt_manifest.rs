//! Storage fixture for historical attempt manifests in disposable test databases.
use std::path::Path;

pub(crate) fn provision_markerless_shell_attempt(data: &Path, source: &str) -> String {
    let attempt = uuid::Uuid::new_v4().to_string();
    let db = rusqlite::Connection::open(data.join("shellboy.db")).unwrap();
    // Reuse a genuine replay prefix without changing the captured attempt.
    db.execute(
        "INSERT INTO model_attempt (
            id, kind, thread_id, turn_id, generation, selection_revision,
            profile_id, model_id, effort, reasoning_epoch, state, input_manifest_json, started_at
        ) SELECT ?1, kind, thread_id, turn_id, generation, selection_revision,
                 profile_id, model_id, effort, reasoning_epoch, state,
                 json_remove(input_manifest_json, '$.shell_result_projection'), started_at
          FROM model_attempt WHERE id=?2",
        rusqlite::params![attempt, source],
    )
    .expect("provision historical attempt fixture");
    attempt
}
