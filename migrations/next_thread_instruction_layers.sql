CREATE TABLE thread_instruction_layer (
    thread_id TEXT NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
    layer_id TEXT NOT NULL,
    registration_id TEXT NOT NULL,
    PRIMARY KEY (thread_id, layer_id)
) STRICT;
INSERT INTO schema_migration(version,name) VALUES(84,'next_thread_instruction_layers');
PRAGMA user_version=84;
