CREATE INDEX receipt_recovery_pending ON receipt(state,hold_reason)
 WHERE state IN ('accepted','held');
CREATE INDEX attachment_delivery_recovery ON attachment_delivery(status)
 WHERE status='accepted' AND (target_run_id IS NOT NULL OR json_extract(origin_json,'$.kind')='shell');
CREATE INDEX service_recovery_enabled ON schedule(id) WHERE kind='service' AND enabled=1;
-- Maintain the capture count with receipt assignment and retention. Only the
-- upgrade backfill reads assigned history; capture seeks the first row by Run.
ALTER TABLE run ADD COLUMN receipt_count INTEGER NOT NULL DEFAULT 0 CHECK(receipt_count>=0);
CREATE INDEX receipt_run_assignment ON receipt(run_id) WHERE run_id IS NOT NULL;
UPDATE run SET receipt_count=assigned.total FROM (
 SELECT run_id, count(*) AS total FROM receipt WHERE run_id IS NOT NULL GROUP BY run_id
) AS assigned WHERE run.id=assigned.run_id;
CREATE TRIGGER receipt_count_insert AFTER INSERT ON receipt WHEN NEW.run_id IS NOT NULL
 BEGIN UPDATE run SET receipt_count=receipt_count+1 WHERE id=NEW.run_id; END;
CREATE TRIGGER receipt_count_assign AFTER UPDATE OF run_id ON receipt
 WHEN OLD.run_id IS NULL AND NEW.run_id IS NOT NULL
 BEGIN UPDATE run SET receipt_count=receipt_count+1 WHERE id=NEW.run_id; END;
CREATE TRIGGER receipt_count_delete AFTER DELETE ON receipt WHEN OLD.run_id IS NOT NULL
 BEGIN UPDATE run SET receipt_count=receipt_count-1 WHERE id=OLD.run_id; END;
INSERT INTO schema_migration(version,name) VALUES(92,'next_interrupted_work_indexes');
PRAGMA user_version=92;
