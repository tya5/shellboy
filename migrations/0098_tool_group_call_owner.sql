ALTER TABLE tool_group ADD COLUMN call_owner_node_id TEXT REFERENCES node(id) ON DELETE SET NULL;
CREATE INDEX tool_group_call_owner_node ON tool_group(call_owner_node_id) WHERE call_owner_node_id IS NOT NULL;

INSERT INTO schema_migration(version,name) VALUES(98,'0098_tool_group_call_owner');
PRAGMA user_version=98;
