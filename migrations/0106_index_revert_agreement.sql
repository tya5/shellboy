UPDATE app_meta
SET value = json_set(value, '$.requeue_agreed', json('false'))
WHERE key >= 'index.shrink.' AND key < 'index.shrink/';

INSERT INTO schema_migration(version,name) VALUES(106,'0106_index_revert_agreement');
PRAGMA user_version=106;
