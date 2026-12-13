ALTER TABLE thread ADD COLUMN detail_revision INTEGER NOT NULL DEFAULT 0
 CHECK(typeof(detail_revision)='integer' AND detail_revision BETWEEN 0 AND 9007199254740991);

CREATE TRIGGER thread_detail_revision_update
AFTER UPDATE OF profile_id,model_id,effort,agents_path,auto_compact_at,auto_compact_target_percent,summary_max_chars,max_tokens,spill_override ON thread
WHEN OLD.profile_id IS NOT NEW.profile_id
  OR OLD.model_id IS NOT NEW.model_id
  OR OLD.effort IS NOT NEW.effort
  OR OLD.agents_path IS NOT NEW.agents_path
  OR OLD.auto_compact_at IS NOT NEW.auto_compact_at
  OR OLD.auto_compact_target_percent IS NOT NEW.auto_compact_target_percent
  OR OLD.summary_max_chars IS NOT NEW.summary_max_chars
  OR OLD.max_tokens IS NOT NEW.max_tokens
  OR OLD.spill_override IS NOT NEW.spill_override
BEGIN
 UPDATE thread SET detail_revision=OLD.detail_revision+1 WHERE id=NEW.id;
END;
INSERT INTO schema_migration(version,name) VALUES(93,'next_thread_detail_revision');
PRAGMA user_version=93;
