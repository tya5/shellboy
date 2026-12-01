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
INSERT INTO schema_migration(version,name) VALUES(84,'next_thread_instruction_layers');
PRAGMA user_version=84;
