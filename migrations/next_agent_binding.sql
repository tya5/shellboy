CREATE TABLE agent_binding(
 thread_id TEXT PRIMARY KEY NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
 kind TEXT NOT NULL CHECK(kind='external_agent'),
 adapter_id TEXT NOT NULL, session_handle TEXT NOT NULL UNIQUE
);
INSERT INTO schema_migration(version,name) VALUES(87,'next_agent_binding');
PRAGMA user_version=87;
