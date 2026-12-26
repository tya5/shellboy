UPDATE app_meta
SET value = json_set(value, '$.requeue_agreed', json('false'))
WHERE key >= 'index.shrink.' AND key < 'index.shrink/';
