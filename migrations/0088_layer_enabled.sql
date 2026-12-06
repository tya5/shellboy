ALTER TABLE instruction_layer ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1));
ALTER TABLE thread ADD COLUMN agents_enabled INTEGER NOT NULL DEFAULT 1 CHECK(agents_enabled IN (0,1));
CREATE TABLE launch_instruction_disabled (
 id TEXT PRIMARY KEY NOT NULL
) STRICT;
INSERT INTO schema_migration(version,name) VALUES(88,'0088_layer_enabled');
PRAGMA user_version=88;
