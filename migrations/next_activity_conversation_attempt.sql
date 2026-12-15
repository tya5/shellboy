-- Upgrade cost: one index build, proportional to the number of conversation attempts.
CREATE INDEX activity_conversation_attempt ON model_attempt(turn_id,generation) WHERE kind='conversation';

INSERT INTO schema_migration(version,name) VALUES(96,'next_activity_conversation_attempt');
PRAGMA user_version=96;
