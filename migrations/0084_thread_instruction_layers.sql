CREATE TABLE instruction_layer (
    thread_id TEXT REFERENCES thread(id) ON DELETE CASCADE,
    owner TEXT NOT NULL,
    id TEXT NOT NULL,
    registration_id TEXT NOT NULL,
    layer_order INTEGER NOT NULL,
    source_json TEXT NOT NULL,
    UNIQUE (thread_id, owner, id)
) STRICT;
CREATE UNIQUE INDEX instruction_layer_global ON instruction_layer(owner, id) WHERE thread_id IS NULL;
CREATE INDEX instruction_layer_order ON instruction_layer(thread_id, layer_order, id, owner);
CREATE TRIGGER logical_history_instruction_layer_insert AFTER INSERT ON instruction_layer BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+((octet_length(NEW.owner)+octet_length(NEW.id)+octet_length(NEW.registration_id)+octet_length(NEW.source_json))),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_instruction_layer_update AFTER UPDATE ON instruction_layer BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+((octet_length(NEW.owner)+octet_length(NEW.id)+octet_length(NEW.registration_id)+octet_length(NEW.source_json))-(octet_length(OLD.owner)+octet_length(OLD.id)+octet_length(OLD.registration_id)+octet_length(OLD.source_json))),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_instruction_layer_delete AFTER DELETE ON instruction_layer BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(-(octet_length(OLD.owner)+octet_length(OLD.id)+octet_length(OLD.registration_id)+octet_length(OLD.source_json))),revision=revision+1 WHERE category='logical.history';
END;
INSERT INTO schema_migration(version,name) VALUES(84,'0084_thread_instruction_layers');
PRAGMA user_version=84;
