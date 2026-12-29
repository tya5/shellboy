CREATE TABLE thread_path_context(
 thread_id TEXT NOT NULL, ordinal INTEGER NOT NULL, node_id TEXT NOT NULL,
 PRIMARY KEY(thread_id,ordinal)
) WITHOUT ROWID;

-- Backfill from context nodes only, then seek their selected memberships.
INSERT INTO thread_path_context(thread_id,ordinal,node_id)
SELECT p.thread_id,p.ordinal,p.node_id
FROM node n INDEXED BY nodes_retention
CROSS JOIN thread_path p INDEXED BY thread_path_node ON p.node_id=n.id
WHERE n.kind='context';

CREATE TRIGGER thread_path_context_insert AFTER INSERT ON thread_path BEGIN
 INSERT INTO thread_path_context(thread_id,ordinal,node_id)
 SELECT NEW.thread_id,NEW.ordinal,NEW.node_id
 WHERE (SELECT kind FROM node WHERE id=NEW.node_id)='context';
END;
CREATE TRIGGER thread_path_context_delete AFTER DELETE ON thread_path BEGIN
 DELETE FROM thread_path_context WHERE thread_id=OLD.thread_id AND ordinal=OLD.ordinal;
END;
CREATE TRIGGER thread_path_context_update AFTER UPDATE ON thread_path
WHEN (OLD.thread_id,OLD.ordinal,OLD.node_id) IS NOT (NEW.thread_id,NEW.ordinal,NEW.node_id)
BEGIN
 DELETE FROM thread_path_context WHERE thread_id=OLD.thread_id AND ordinal=OLD.ordinal;
 INSERT INTO thread_path_context(thread_id,ordinal,node_id)
 SELECT NEW.thread_id,NEW.ordinal,NEW.node_id
 WHERE (SELECT kind FROM node WHERE id=NEW.node_id)='context';
END;
