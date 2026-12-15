CREATE INDEX attempts_thread_adopted_cut ON model_attempt(thread_id,started_at)
 WHERE kind='conversation' AND state='completed' AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted';

INSERT INTO schema_migration(version,name) VALUES(99,'0099_attempts_thread_adopted_cut');
PRAGMA user_version=99;
