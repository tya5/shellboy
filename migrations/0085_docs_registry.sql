CREATE TABLE docs_source (
  position INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  path TEXT NOT NULL
) STRICT;

CREATE TABLE docs_source_move (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  config_path TEXT NOT NULL,
  content_hash TEXT NOT NULL
) STRICT;

INSERT INTO schema_migration(version,name) VALUES(85,'0085_docs_registry');
PRAGMA user_version=85;
