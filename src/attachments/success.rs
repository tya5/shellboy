//! Successful request attachment consumption and detached exclusion acknowledgement.
use super::*;

/// Acknowledge sent attachments atomically with the driver's completed state.
pub fn mark_success_tx(
    tx: &Transaction<'_>,
    prepared: &PreparedAttachments,
    attempt_id: &str,
) -> Result<(), ApiError> {
    let ids: Vec<_> = prepared
        .manifest
        .iter()
        .map(|m| m.attachment_id.clone())
        .collect();
    mark_success_rows_tx(tx, &prepared.thread_id, attempt_id, &ids)
}
pub(super) fn mark_success_rows_tx(
    tx: &Transaction<'_>,
    thread: &str,
    attempt: &str,
    ids: &[String],
) -> Result<(), ApiError> {
    let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM model_attempt a JOIN turn u ON u.id=a.turn_id WHERE a.id=?1 AND (a.state='completed' OR (a.state='incomplete' AND json_extract(a.error_json,'$.error.kind')='output_limit' AND json_extract(a.input_manifest_json,'$.adoption.outcome')='adopted')) AND a.generation=u.generation AND u.thread_id=?2)",params![attempt,thread],|row|row.get(0)).map_err(sql_error)?;
    if !valid {
        return Err(stale());
    }
    acknowledge_rows_tx(tx, thread, attempt, ids)
}

// The delegated writer has already checked its in-flight attempt and Turn
// generation inside this same transaction.
pub(crate) fn acknowledge_delegated_step_tx(
    tx: &Transaction<'_>,
    prepared: &PreparedAttachments,
    attempt: &str,
) -> Result<(), ApiError> {
    let ids: Vec<_> = prepared
        .manifest
        .iter()
        .map(|m| m.attachment_id.clone())
        .collect();
    acknowledge_rows_tx(tx, &prepared.thread_id, attempt, &ids)
}

fn acknowledge_rows_tx(
    tx: &Transaction<'_>,
    thread: &str,
    attempt: &str,
    ids: &[String],
) -> Result<(), ApiError> {
    for id in ids {
        tx.execute(
            "UPDATE attachment_selection SET reason='context_replacement_reported'
             WHERE thread_id=?1 AND attachment_id=?2 AND state='excluded' AND reason='context_replacement'
             AND NOT EXISTS(SELECT 1 FROM attachment_ref a JOIN thread_path p ON p.node_id=a.source_node_id AND p.thread_id=?1 WHERE a.id=?2)",
            params![thread, id],
        ).map_err(sql_error)?;
        tx.execute("UPDATE attachment_send SET state='sent' WHERE attempt_id=?1 AND attachment_id=?2 AND state='ready'",params![attempt,id]).map_err(sql_error)?;
        tx.execute(
            "UPDATE attachment_selection SET protected=0 WHERE thread_id=?1 AND attachment_id=?2 AND EXISTS(SELECT 1 FROM attachment_send s WHERE s.attempt_id=?3 AND s.attachment_id=?2 AND s.state IN ('ready','sent','observed','unavailable','excluded'))",
            params![thread, id, attempt],
        )
        .map_err(sql_error)?;
    }
    Ok(())
}
