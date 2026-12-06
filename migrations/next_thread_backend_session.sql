ALTER TABLE thread ADD COLUMN backend_session TEXT;
INSERT INTO schema_migration(version,name) VALUES(90,'next_thread_backend_session');
PRAGMA user_version=90;
