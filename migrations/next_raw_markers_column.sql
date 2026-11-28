ALTER TABLE shell_execution ADD COLUMN raw_tombstone TEXT;
UPDATE shell_execution
SET raw_tombstone = m.value
FROM app_meta AS m
WHERE m.key >= 'raw_tombstone.' AND m.key < 'raw_tombstone/'
  AND shell_execution.id = substr(m.key, length('raw_tombstone.') + 1);
-- A legacy full sweep could still owe settlement of an older schedule execution.
INSERT OR REPLACE INTO app_meta(key,value)
SELECT DISTINCT 'raw_settle.def.' || schedule_id, ''
FROM shell_execution WHERE raw_tombstone IS NOT NULL AND schedule_id IS NOT NULL;
DELETE FROM app_meta WHERE (key >= 'raw_tombstone.' AND key < 'raw_tombstone/')
  OR key = 'raw_settle.all';
CREATE INDEX shell_raw_deleting ON shell_execution(id)
WHERE CASE WHEN json_valid(raw_tombstone) THEN json_extract(raw_tombstone,'$.state') END='deleting';
INSERT INTO schema_migration(version,name) VALUES(79,'next_raw_markers_column');
PRAGMA user_version=79;
