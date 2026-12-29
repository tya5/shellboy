DROP INDEX receipt_reply_owner_pending;

INSERT INTO schema_migration(version,name) VALUES(108,'0108_reply_admitting_run');
PRAGMA user_version=108;
