CREATE INDEX attachment_ref_path ON attachment_ref(absolute_path, id);

INSERT INTO schema_migration(version,name) VALUES(103,'0103_attachment_ref_path');
PRAGMA user_version=103;
