CREATE INDEX thread_child_page ON thread(parent_thread_id,(archived_at IS NOT NULL),created_at DESC,id DESC)
 WHERE deleted_at IS NULL AND parent_thread_id IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(83,'0083_thread_child_page');
PRAGMA user_version=83;
