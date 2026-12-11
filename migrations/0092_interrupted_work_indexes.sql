CREATE INDEX receipt_recovery_pending ON receipt(state,hold_reason)
 WHERE state IN ('accepted','held');
CREATE INDEX attachment_delivery_recovery ON attachment_delivery(status)
 WHERE status='accepted' AND (target_run_id IS NOT NULL OR json_extract(origin_json,'$.kind')='shell');
CREATE INDEX service_recovery_enabled ON schedule(id) WHERE kind='service' AND enabled=1;
INSERT INTO schema_migration(version,name) VALUES(92,'0092_interrupted_work_indexes');
PRAGMA user_version=92;
