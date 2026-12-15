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
-- selected path shares with the parent's, and at each (viewed Thread, node)
-- key the exact mark: direct children leaving there and whether the viewed
-- Thread itself leaves its parent there. Writers settle both with each path,
-- parent or deletion change; branch reads answer from them alone.
-- The Rust backfill after this script (storage::migrate::branch_divergence)
-- costs (child Threads) x (5 + 2*log2 L) point seeks, L = path length, with
-- no payload reads, once at upgrade. It grows with the number of child
-- Threads and log of path length, not with history size.
CREATE TABLE thread_divergence(
 thread_id TEXT PRIMARY KEY NOT NULL REFERENCES thread(id),
 parent_thread_id TEXT NOT NULL REFERENCES thread(id),
 node_id TEXT NOT NULL, ordinal INTEGER NOT NULL CHECK(ordinal>=0)) WITHOUT ROWID;
CREATE INDEX thread_divergence_parent ON thread_divergence(parent_thread_id,node_id);
CREATE TABLE branch_mark(
 thread_id TEXT NOT NULL REFERENCES thread(id), node_id TEXT NOT NULL,
 children INTEGER NOT NULL CHECK(children>=0), own INTEGER NOT NULL CHECK(own IN (0,1)),
 PRIMARY KEY(thread_id,node_id)) WITHOUT ROWID;
INSERT INTO schema_migration(version,name) VALUES(97,'0097_branch_read_keys');
PRAGMA user_version=97;
