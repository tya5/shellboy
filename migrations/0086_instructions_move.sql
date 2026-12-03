ALTER TABLE instruction_layer ADD COLUMN moved_prefix INTEGER NOT NULL DEFAULT 0 CHECK(moved_prefix IN (0,1) AND (moved_prefix=0 OR thread_id IS NULL));
DROP INDEX instruction_layer_order;
CREATE INDEX instruction_layer_order ON instruction_layer(thread_id,moved_prefix DESC,layer_order,id,owner);
CREATE TABLE instruction_move (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  config_path TEXT NOT NULL,
  content_hash TEXT NOT NULL
) STRICT;
INSERT INTO schema_migration(version,name) VALUES(86,'0086_instructions_move');
PRAGMA user_version=86;
