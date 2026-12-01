CREATE INDEX receipt_terminal_reply_thread ON receipt(target_thread_id,json_extract(result_json,'$.reply.state'),created_at,id)
 WHERE json_extract(result_json,'$.ask_name') IS NULL
   AND json_extract(result_json,'$.reply.state') IN ('replied','cancelled','ignored');
CREATE INDEX receipt_terminal_reply_name ON receipt(json_extract(result_json,'$.ask_name'),json_extract(result_json,'$.reply.state'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('replied','cancelled','ignored');
INSERT INTO schema_migration(version,name) VALUES(82,'next_message_reply_inbox_seek');
PRAGMA user_version=82;
