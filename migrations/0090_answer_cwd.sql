ALTER TABLE node ADD COLUMN cwd TEXT;
INSERT INTO schema_migration(version,name) VALUES(90,'0090_answer_cwd');
PRAGMA user_version=90;
