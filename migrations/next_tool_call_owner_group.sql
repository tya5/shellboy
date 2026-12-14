CREATE UNIQUE INDEX tool_call_owner_group ON node(json_extract(payload_json,'$.group_id'))
 WHERE kind='assistant_response' AND json_valid(payload_json)
 AND json_extract(payload_json,'$.delegated_step')=1;
INSERT INTO schema_migration(version,name) VALUES(95,'next_tool_call_owner_group');
PRAGMA user_version=95;
