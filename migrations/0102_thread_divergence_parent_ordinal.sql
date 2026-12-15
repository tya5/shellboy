CREATE INDEX thread_divergence_parent_ordinal ON thread_divergence(parent_thread_id, ordinal);

INSERT INTO schema_migration(version,name) VALUES(102,'0102_thread_divergence_parent_ordinal');
PRAGMA user_version=102;
