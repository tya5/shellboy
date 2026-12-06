ALTER TABLE node ADD COLUMN cwd TEXT;
INSERT INTO schema_migration(version,name) VALUES(90,'next_answer_cwd');
PRAGMA user_version=90;
