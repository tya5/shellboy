-- #547(b): persistent marks share the mutation transaction, including autocommit.
-- A 256-rowid bucket bounds candidates, not payload bytes (signed floor division).
CREATE TABLE recovery_dirty_unit (
    kind TEXT NOT NULL CHECK(kind IN ('thread','bucket','prefix')),
    scope TEXT NOT NULL CHECK(length(scope) > 0),
    bucket INTEGER NOT NULL CHECK(kind='bucket' OR bucket=0),
    prefix TEXT NOT NULL CHECK(kind='prefix' OR prefix=''),
    PRIMARY KEY(kind,scope,bucket,prefix)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER recovery_dirty_app_meta_insert AFTER INSERT ON app_meta BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'app_meta', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_app_meta_update AFTER UPDATE ON app_meta BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'app_meta', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'app_meta', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_app_meta_delete AFTER DELETE ON app_meta BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'app_meta', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_artifact_insert AFTER INSERT ON artifact BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'artifact', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_artifact_update AFTER UPDATE ON artifact BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'artifact', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'artifact', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_artifact_delete AFTER DELETE ON artifact BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'artifact', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_artifact_version_insert AFTER INSERT ON artifact_version BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'prefix', 'artifact_version', 0, CAST(NEW.artifact_id AS TEXT) WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_artifact_version_update AFTER UPDATE ON artifact_version BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'prefix', 'artifact_version', 0, CAST(OLD.artifact_id AS TEXT)
    UNION
    SELECT 'prefix', 'artifact_version', 0, CAST(NEW.artifact_id AS TEXT)
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_artifact_version_delete AFTER DELETE ON artifact_version BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'prefix', 'artifact_version', 0, CAST(OLD.artifact_id AS TEXT) WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_attachment_delivery_insert AFTER INSERT ON attachment_delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_delivery', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_delivery_update AFTER UPDATE ON attachment_delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_delivery', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_delivery', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_delivery_delete AFTER DELETE ON attachment_delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_delivery', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_attachment_ref_insert AFTER INSERT ON attachment_ref BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_ref', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_ref_update AFTER UPDATE ON attachment_ref BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_ref', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'attachment_ref', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_ref_delete AFTER DELETE ON attachment_ref BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_ref', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_attachment_selection_insert AFTER INSERT ON attachment_selection BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_selection', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_selection_update AFTER UPDATE ON attachment_selection BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_selection', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_selection', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_selection_delete AFTER DELETE ON attachment_selection BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'attachment_selection', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_attachment_send_insert AFTER INSERT ON attachment_send BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_send', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_send_update AFTER UPDATE ON attachment_send BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_send', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'attachment_send', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_attachment_send_delete AFTER DELETE ON attachment_send BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'attachment_send', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_automatic_compaction_insert AFTER INSERT ON automatic_compaction BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'automatic_compaction', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_automatic_compaction_update AFTER UPDATE ON automatic_compaction BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'automatic_compaction', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'automatic_compaction', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_automatic_compaction_delete AFTER DELETE ON automatic_compaction BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'automatic_compaction', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_branch_mark_insert AFTER INSERT ON branch_mark BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'branch_mark', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_branch_mark_update AFTER UPDATE ON branch_mark BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'branch_mark', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'branch_mark', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_branch_mark_delete AFTER DELETE ON branch_mark BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'branch_mark', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_context_command_insert AFTER INSERT ON context_command BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'context_command', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_context_command_update AFTER UPDATE ON context_command BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'context_command', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'context_command', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_context_command_delete AFTER DELETE ON context_command BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'context_command', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_delivery_insert AFTER INSERT ON delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'delivery', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_delivery_update AFTER UPDATE ON delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'delivery', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'delivery', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_delivery_delete AFTER DELETE ON delivery BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'delivery', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_docs_source_insert AFTER INSERT ON docs_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_docs_source_update AFTER UPDATE ON docs_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'docs_source', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_docs_source_delete AFTER DELETE ON docs_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_docs_source_move_insert AFTER INSERT ON docs_source_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source_move', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_docs_source_move_update AFTER UPDATE ON docs_source_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source_move', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'docs_source_move', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_docs_source_move_delete AFTER DELETE ON docs_source_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'docs_source_move', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_draft_insert AFTER INSERT ON draft BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'draft', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_draft_update AFTER UPDATE ON draft BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'draft', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'draft', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_draft_delete AFTER DELETE ON draft BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'draft', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_edge_insert AFTER INSERT ON edge BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'edge', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_edge_update AFTER UPDATE ON edge BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'edge', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'edge', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_edge_delete AFTER DELETE ON edge BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'edge', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_embedding_chunk_insert AFTER INSERT ON embedding_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_chunk', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_embedding_chunk_update AFTER UPDATE ON embedding_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_chunk', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'embedding_chunk', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_embedding_chunk_delete AFTER DELETE ON embedding_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_chunk', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_embedding_job_insert AFTER INSERT ON embedding_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_job', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_embedding_job_update AFTER UPDATE ON embedding_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_job', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'embedding_job', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_embedding_job_delete AFTER DELETE ON embedding_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'embedding_job', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_event_insert AFTER INSERT ON event BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'event', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_event_update AFTER UPDATE ON event BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'event', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'event', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_event_delete AFTER DELETE ON event BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'event', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_gc_job_insert AFTER INSERT ON gc_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'gc_job', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_gc_job_update AFTER UPDATE ON gc_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'gc_job', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'gc_job', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_gc_job_delete AFTER DELETE ON gc_job BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'gc_job', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_history_reasoning_keep_insert AFTER INSERT ON history_reasoning_keep BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'history_reasoning_keep', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_history_reasoning_keep_update AFTER UPDATE ON history_reasoning_keep BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'history_reasoning_keep', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'history_reasoning_keep', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_history_reasoning_keep_delete AFTER DELETE ON history_reasoning_keep BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'history_reasoning_keep', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_index_space_insert AFTER INSERT ON index_space BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'index_space', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_index_space_update AFTER UPDATE ON index_space BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'index_space', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'index_space', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_index_space_delete AFTER DELETE ON index_space BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'index_space', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_instruction_layer_insert AFTER INSERT ON instruction_layer BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'instruction_layer', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_layer_update AFTER UPDATE ON instruction_layer BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'instruction_layer', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'instruction_layer', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_layer_delete AFTER DELETE ON instruction_layer BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'instruction_layer', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_instruction_move_insert AFTER INSERT ON instruction_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_move', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_move_update AFTER UPDATE ON instruction_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_move', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'instruction_move', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_move_delete AFTER DELETE ON instruction_move BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_move', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_instruction_snapshot_insert AFTER INSERT ON instruction_snapshot BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_snapshot', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_snapshot_update AFTER UPDATE ON instruction_snapshot BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_snapshot', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'instruction_snapshot', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_instruction_snapshot_delete AFTER DELETE ON instruction_snapshot BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'instruction_snapshot', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_launch_instruction_disabled_insert AFTER INSERT ON launch_instruction_disabled BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'launch_instruction_disabled', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_launch_instruction_disabled_update AFTER UPDATE ON launch_instruction_disabled BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'launch_instruction_disabled', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'launch_instruction_disabled', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_launch_instruction_disabled_delete AFTER DELETE ON launch_instruction_disabled BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'launch_instruction_disabled', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_managed_file_insert AFTER INSERT ON managed_file BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'managed_file', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_managed_file_update AFTER UPDATE ON managed_file BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'managed_file', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'managed_file', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_managed_file_delete AFTER DELETE ON managed_file BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'managed_file', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_model_attempt_insert AFTER INSERT ON model_attempt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'model_attempt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_model_attempt_update AFTER UPDATE ON model_attempt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'model_attempt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'model_attempt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_model_attempt_delete AFTER DELETE ON model_attempt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'model_attempt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_node_insert AFTER INSERT ON node BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'node', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_node_update AFTER UPDATE ON node BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'node', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'node', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_node_delete AFTER DELETE ON node BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'node', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_operation_receipt_insert AFTER INSERT ON operation_receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'operation_receipt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_operation_receipt_update AFTER UPDATE ON operation_receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'operation_receipt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'operation_receipt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_operation_receipt_delete AFTER DELETE ON operation_receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'operation_receipt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_output_chunk_insert AFTER INSERT ON output_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_chunk', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_output_chunk_update AFTER UPDATE ON output_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_chunk', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'output_chunk', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_output_chunk_delete AFTER DELETE ON output_chunk BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_chunk', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_output_item_insert AFTER INSERT ON output_item BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_item', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_output_item_update AFTER UPDATE ON output_item BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_item', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'output_item', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_output_item_delete AFTER DELETE ON output_item BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'output_item', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_quota_counter_insert AFTER INSERT ON quota_counter BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'quota_counter', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_quota_counter_update AFTER UPDATE ON quota_counter BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'quota_counter', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'quota_counter', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_quota_counter_delete AFTER DELETE ON quota_counter BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'quota_counter', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_receipt_insert AFTER INSERT ON receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.target_thread_id, 0, '' WHERE NULLIF(NEW.target_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'receipt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.target_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_receipt_update AFTER UPDATE ON receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.target_thread_id, 0, '' WHERE NULLIF(OLD.target_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'receipt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.target_thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.target_thread_id, 0, '' WHERE NULLIF(NEW.target_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'receipt', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.target_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_receipt_delete AFTER DELETE ON receipt BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.target_thread_id, 0, '' WHERE NULLIF(OLD.target_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'receipt', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.target_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_replacement_insert AFTER INSERT ON replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_replacement_update AFTER UPDATE ON replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'replacement', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_replacement_delete AFTER DELETE ON replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_replacement_source_insert AFTER INSERT ON replacement_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement_source', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_replacement_source_update AFTER UPDATE ON replacement_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement_source', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'replacement_source', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_replacement_source_delete AFTER DELETE ON replacement_source BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'replacement_source', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_run_insert AFTER INSERT ON run BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'run', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_run_update AFTER UPDATE ON run BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'run', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'run', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_run_delete AFTER DELETE ON run BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'run', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_runtime_pin_insert AFTER INSERT ON runtime_pin BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'runtime_pin', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_runtime_pin_update AFTER UPDATE ON runtime_pin BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'runtime_pin', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'runtime_pin', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_runtime_pin_delete AFTER DELETE ON runtime_pin BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'runtime_pin', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_schedule_insert AFTER INSERT ON schedule BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'schedule', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_schedule_update AFTER UPDATE ON schedule BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'schedule', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'schedule', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_schedule_delete AFTER DELETE ON schedule BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'schedule', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_schema_migration_insert AFTER INSERT ON schema_migration BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'schema_migration', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_schema_migration_update AFTER UPDATE ON schema_migration BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'schema_migration', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'schema_migration', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_schema_migration_delete AFTER DELETE ON schema_migration BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'schema_migration', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_shell_execution_insert AFTER INSERT ON shell_execution BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'shell_execution', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_shell_execution_update AFTER UPDATE ON shell_execution BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'shell_execution', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'shell_execution', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_shell_execution_delete AFTER DELETE ON shell_execution BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'shell_execution', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_thread_insert AFTER INSERT ON thread BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.id, 0, '' WHERE NULLIF(NEW.id,'') IS NOT NULL
    UNION
    SELECT 'thread', NEW.parent_thread_id, 0, '' WHERE NULLIF(NEW.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.id,'') IS NULL AND NULLIF(NEW.parent_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_update AFTER UPDATE ON thread BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.id, 0, '' WHERE NULLIF(OLD.id,'') IS NOT NULL
    UNION
    SELECT 'thread', OLD.parent_thread_id, 0, '' WHERE NULLIF(OLD.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.id,'') IS NULL AND NULLIF(OLD.parent_thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.id, 0, '' WHERE NULLIF(NEW.id,'') IS NOT NULL
    UNION
    SELECT 'thread', NEW.parent_thread_id, 0, '' WHERE NULLIF(NEW.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.id,'') IS NULL AND NULLIF(NEW.parent_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_delete AFTER DELETE ON thread BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.id, 0, '' WHERE NULLIF(OLD.id,'') IS NOT NULL
    UNION
    SELECT 'thread', OLD.parent_thread_id, 0, '' WHERE NULLIF(OLD.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.id,'') IS NULL AND NULLIF(OLD.parent_thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_thread_divergence_insert AFTER INSERT ON thread_divergence BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.parent_thread_id, 0, '' WHERE NULLIF(NEW.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_divergence', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.parent_thread_id,'') IS NULL AND NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_divergence_update AFTER UPDATE ON thread_divergence BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.parent_thread_id, 0, '' WHERE NULLIF(OLD.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_divergence', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.parent_thread_id,'') IS NULL AND NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.parent_thread_id, 0, '' WHERE NULLIF(NEW.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_divergence', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.parent_thread_id,'') IS NULL AND NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_divergence_delete AFTER DELETE ON thread_divergence BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.parent_thread_id, 0, '' WHERE NULLIF(OLD.parent_thread_id,'') IS NOT NULL
    UNION
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_divergence', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.parent_thread_id,'') IS NULL AND NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_thread_path_insert AFTER INSERT ON thread_path BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_path', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_path_update AFTER UPDATE ON thread_path BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_path', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_path', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_path_delete AFTER DELETE ON thread_path BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_path', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_thread_replacement_insert AFTER INSERT ON thread_replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_replacement', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_replacement_update AFTER UPDATE ON thread_replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_replacement', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_replacement', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_replacement_delete AFTER DELETE ON thread_replacement BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'thread_replacement', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_thread_tag_insert AFTER INSERT ON thread_tag BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_tag', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_tag_update AFTER UPDATE ON thread_tag BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_tag', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_tag', 0, CAST(NEW.thread_id AS TEXT) WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_thread_tag_delete AFTER DELETE ON thread_tag BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'prefix', 'thread_tag', 0, CAST(OLD.thread_id AS TEXT) WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_tool_call_insert AFTER INSERT ON tool_call BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_call', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_call_update AFTER UPDATE ON tool_call BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_call', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'tool_call', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_call_delete AFTER DELETE ON tool_call BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_call', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_tool_group_insert AFTER INSERT ON tool_group BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_group_update AFTER UPDATE ON tool_group BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'tool_group', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_group_delete AFTER DELETE ON tool_group BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_tool_group_recovery_candidate_insert AFTER INSERT ON tool_group_recovery_candidate BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group_recovery_candidate', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_group_recovery_candidate_update AFTER UPDATE ON tool_group_recovery_candidate BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group_recovery_candidate', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'tool_group_recovery_candidate', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_group_recovery_candidate_delete AFTER DELETE ON tool_group_recovery_candidate BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_group_recovery_candidate', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_tool_result_insert AFTER INSERT ON tool_result BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_result', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_result_update AFTER UPDATE ON tool_result BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_result', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'tool_result', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_tool_result_delete AFTER DELETE ON tool_result BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'tool_result', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_turn_insert AFTER INSERT ON turn BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'turn', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_turn_update AFTER UPDATE ON turn BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'turn', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'turn', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_turn_delete AFTER DELETE ON turn BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'turn', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_turn_foreground_hold_insert AFTER INSERT ON turn_foreground_hold BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'turn_foreground_hold', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_turn_foreground_hold_update AFTER UPDATE ON turn_foreground_hold BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'turn_foreground_hold', OLD.rowid / 256 - (OLD.rowid % 256 < 0), ''
    UNION
    SELECT 'bucket', 'turn_foreground_hold', NEW.rowid / 256 - (NEW.rowid % 256 < 0), ''
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_turn_foreground_hold_delete AFTER DELETE ON turn_foreground_hold BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'turn_foreground_hold', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE true
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

CREATE TRIGGER recovery_dirty_view_state_insert AFTER INSERT ON view_state BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'view_state', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_view_state_update AFTER UPDATE ON view_state BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'view_state', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    UNION
    SELECT 'thread', NEW.thread_id, 0, '' WHERE NULLIF(NEW.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'view_state', NEW.rowid / 256 - (NEW.rowid % 256 < 0), '' WHERE NULLIF(NEW.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;
CREATE TRIGGER recovery_dirty_view_state_delete AFTER DELETE ON view_state BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'thread', OLD.thread_id, 0, '' WHERE NULLIF(OLD.thread_id,'') IS NOT NULL
    UNION
    SELECT 'bucket', 'view_state', OLD.rowid / 256 - (OLD.rowid % 256 < 0), '' WHERE NULLIF(OLD.thread_id,'') IS NULL
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

-- REPLACE can delete app_meta's old row without firing its DELETE trigger.
-- Mark the old bucket while the old rowid is still reachable by its key.
CREATE TRIGGER recovery_dirty_app_meta_replace BEFORE INSERT ON app_meta BEGIN
    INSERT INTO recovery_dirty_unit(kind,scope,bucket,prefix)
    SELECT 'bucket', 'app_meta', rowid / 256 - (rowid % 256 < 0), ''
    FROM app_meta WHERE key=NEW.key
    ON CONFLICT(kind,scope,bucket,prefix) DO NOTHING;
END;

INSERT INTO schema_migration(version,name) VALUES(105,'0105_recovery_dirty_units');
PRAGMA user_version=105;
