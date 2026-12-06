ALTER TABLE thread ADD COLUMN backend_session TEXT;
INSERT INTO schema_migration(version,name) VALUES(91,'0091_thread_backend_session');
PRAGMA user_version=91;
