DROP INDEX artifact_scheme_page;
CREATE INDEX artifact_creation_page ON artifact(created_at DESC,id);
CREATE INDEX artifact_scheme_creation_page ON artifact(current_scheme,created_at DESC,id);
INSERT INTO schema_migration(version,name) VALUES(81,'0081_artifact_creation_page');
PRAGMA user_version=81;
