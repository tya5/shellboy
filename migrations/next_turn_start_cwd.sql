ALTER TABLE turn ADD COLUMN cwd TEXT;
INSERT INTO schema_migration(version,name) VALUES(90,'next_turn_start_cwd');
PRAGMA user_version=90;
