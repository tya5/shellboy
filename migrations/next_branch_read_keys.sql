-- thread.branches decides "user request" and "pruned" from these keys alone,
-- never from a node or replacement row (#669).
CREATE INDEX node_user_request ON node(id) WHERE kind='user';
CREATE INDEX replacement_pruned ON replacement(id) WHERE state='pruned';
INSERT INTO schema_migration(version,name) VALUES(97,'next_branch_read_keys');
PRAGMA user_version=97;
