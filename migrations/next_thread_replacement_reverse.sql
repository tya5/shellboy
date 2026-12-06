CREATE INDEX thread_replacement_reverse ON thread_replacement(replacement_id,thread_id);
INSERT INTO schema_migration(version,name) VALUES(88,'next_thread_replacement_reverse');
PRAGMA user_version=88;
