ALTER TABLE thread ADD COLUMN detail_revision INTEGER NOT NULL DEFAULT 0
 CHECK(typeof(detail_revision)='integer' AND detail_revision BETWEEN 0 AND 9007199254740991);

INSERT INTO schema_migration(version,name) VALUES(93,'next_thread_detail_revision');
PRAGMA user_version=93;
