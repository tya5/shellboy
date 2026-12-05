CREATE INDEX interruption_capture_headers ON event(target_thread_id, created_at, id)
 WHERE kind='context_changed' AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header';
INSERT INTO schema_migration(version,name) VALUES(87,'0087_interruption_capture_headers');
PRAGMA user_version=87;
