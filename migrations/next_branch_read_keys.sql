-- thread.branches decides "user request" from this key alone, never from a
-- payload-bearing node row (#669).
CREATE INDEX node_user_request ON node(id) WHERE kind='user';
-- The link owner records, per Thread, that a linked replacement was pruned:
-- set at the prune transition and copied with the link (fork, import), so
-- "this Thread holds pruned originals" is one keyed seek (#669).
ALTER TABLE thread_replacement ADD COLUMN pruned INTEGER NOT NULL DEFAULT 0 CHECK(pruned IN (0,1));
UPDATE thread_replacement SET pruned=1 WHERE replacement_id IN (SELECT id FROM replacement WHERE state='pruned');
CREATE INDEX thread_replacement_pruned ON thread_replacement(thread_id) WHERE pruned=1;
INSERT INTO schema_migration(version,name) VALUES(97,'next_branch_read_keys');
PRAGMA user_version=97;
