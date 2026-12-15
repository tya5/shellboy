-- thread.branches decides "user request" from this key alone, never from a
-- payload-bearing node row (#669).
CREATE INDEX node_user_request ON node(id) WHERE kind='user';
-- The link owner records, per Thread, that a linked replacement was pruned:
-- set at the prune transition and copied with the link (fork, import), so
-- "this Thread holds pruned originals" is one keyed seek (#669).
ALTER TABLE thread_replacement ADD COLUMN pruned INTEGER NOT NULL DEFAULT 0 CHECK(pruned IN (0,1));
UPDATE thread_replacement SET pruned=1 WHERE replacement_id IN (SELECT id FROM replacement WHERE state='pruned');
CREATE INDEX thread_replacement_pruned ON thread_replacement(thread_id) WHERE pruned=1;
-- Branch divergence (#669): per Thread with a live parent, the last node its
-- selected path shares with the parent's. Writers settle it with each path,
-- parent or deletion change; branch reads answer from it alone. The Rust
-- backfill after this script (storage::migrate::branch_divergence) costs
-- (child Threads with a live parent) x (5 + 2*log2 L) point seeks, L = path
-- length; it reads no payloads and does not grow with history size.
CREATE TABLE thread_divergence(
 thread_id TEXT PRIMARY KEY NOT NULL REFERENCES thread(id),
 parent_thread_id TEXT NOT NULL REFERENCES thread(id),
 node_id TEXT NOT NULL, ordinal INTEGER NOT NULL CHECK(ordinal>=0)) WITHOUT ROWID;
CREATE INDEX thread_divergence_parent ON thread_divergence(parent_thread_id,node_id);
INSERT INTO schema_migration(version,name) VALUES(97,'next_branch_read_keys');
PRAGMA user_version=97;
