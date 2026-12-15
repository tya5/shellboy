CREATE TABLE turn_foreground_hold(
 turn_id TEXT PRIMARY KEY NOT NULL REFERENCES turn(id) ON DELETE CASCADE,
 execution_id TEXT NOT NULL UNIQUE REFERENCES shell_execution(id) ON DELETE CASCADE
);

INSERT INTO schema_migration(version,name) VALUES(101,'0101_committed_foreground_hold');
PRAGMA user_version=101;
