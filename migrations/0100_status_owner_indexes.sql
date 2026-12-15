ALTER TABLE shell_execution ADD COLUMN owner_thread_id TEXT;
-- One upgrade-only shell table pass, with one keyed Run lookup and update
-- per Run-owned shell: O(shell rows + owned shell rows * log(Run rows)).
UPDATE shell_execution AS s
SET owner_thread_id = (SELECT r.thread_id FROM run r WHERE r.id=s.owner_run_id)
WHERE s.owner_run_id IS NOT NULL;
-- For the fixed index list below, build cost is O(sum(N_i log N_i)),
-- where N_i is the indexed row count; fresh bootstrap has no saved rows.
CREATE INDEX status_attempt_thread_activity ON model_attempt(thread_id,state,status_activity_key DESC,id) WHERE turn_id IS NOT NULL;
CREATE INDEX status_attempt_thread_source ON model_attempt(thread_id,state,status_source_key DESC) WHERE turn_id IS NOT NULL;
CREATE INDEX status_message_thread_activity ON receipt(target_thread_id,state,status_activity_key DESC,message_node_id);
CREATE INDEX status_message_thread_source ON receipt(target_thread_id,state,status_source_key DESC);
CREATE INDEX status_message_run_activity ON receipt(run_id,state,status_activity_key DESC,message_node_id);
CREATE INDEX status_run_thread_activity ON run(thread_id,state,status_activity_key DESC,id);
CREATE INDEX status_run_thread_source ON run(thread_id,state,status_source_key DESC);
CREATE INDEX status_shell_thread_activity ON shell_execution(owner_thread_id,state,status_activity_key DESC,id) WHERE owner_run_id IS NOT NULL;
CREATE INDEX status_shell_thread_source ON shell_execution(owner_thread_id,state,status_source_key DESC) WHERE owner_run_id IS NOT NULL;
CREATE INDEX status_shell_run_activity ON shell_execution(owner_run_id,state,status_activity_key DESC,id);
CREATE INDEX status_turn_thread_activity ON turn(thread_id,state,status_activity_key DESC,id);
CREATE INDEX status_turn_thread_source ON turn(thread_id,state,status_source_key DESC);
CREATE INDEX status_turn_run_activity ON turn(run_id,state,status_activity_key DESC,id);

INSERT INTO schema_migration(version,name) VALUES(100,'0100_status_owner_indexes');
PRAGMA user_version=100;
