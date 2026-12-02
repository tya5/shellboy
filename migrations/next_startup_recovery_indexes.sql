-- Only unresolved rows participate in startup recovery discovery.
CREATE INDEX IF NOT EXISTS recovery_capture_header ON event(target_thread_id,created_at,id)
 WHERE kind='context_changed' AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header';
CREATE INDEX IF NOT EXISTS recovery_service_enabled ON schedule(thread_id) WHERE kind='service' AND enabled=1;
CREATE INDEX IF NOT EXISTS recovery_attachment_accepted ON attachment_delivery(thread_id)
 WHERE status='accepted';
CREATE INDEX IF NOT EXISTS recovery_receipt_unsettled ON receipt(target_thread_id,state)
 WHERE state IN ('accepted','held');
CREATE INDEX IF NOT EXISTS recovery_receipt_run ON receipt(run_id) WHERE run_id IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(85,'next_startup_recovery_indexes');
PRAGMA user_version=85;
