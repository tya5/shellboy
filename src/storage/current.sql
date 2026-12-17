-- Current conversation schema. Historical upgrades live in storage::migrate.
-- Keep this definition equivalent to the completed historical migrations.

CREATE TABLE app_meta(key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);

CREATE TABLE thread(
 id TEXT PRIMARY KEY NOT NULL, parent_thread_id TEXT REFERENCES thread(id),
 title TEXT NOT NULL DEFAULT '', cwd TEXT NOT NULL, agents_path TEXT NOT NULL,
 profile_id TEXT NOT NULL, model_id TEXT NOT NULL, effort TEXT,
 revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0), reasoning_epoch INTEGER NOT NULL DEFAULT 0 CHECK(reasoning_epoch>=0),
 cursor_node_id TEXT REFERENCES node(id), deleted_at TEXT, updated_at TEXT NOT NULL,
 selection_revision INTEGER NOT NULL DEFAULT 0 CHECK(selection_revision>=0),
 profile_revision INTEGER NOT NULL DEFAULT 0 CHECK(profile_revision>=0), auto_compact_at INTEGER CHECK(auto_compact_at IS NULL OR auto_compact_at>=0), archived_at TEXT, branch_kind TEXT CHECK(branch_kind IS NULL OR branch_kind IN ('fork','rewind')));

CREATE INDEX threads_updated ON thread(deleted_at,updated_at DESC,id);
CREATE INDEX threads_visible_updated ON thread(updated_at DESC,id DESC) WHERE deleted_at IS NULL AND archived_at IS NULL;
CREATE INDEX threads_archived_updated ON thread(updated_at DESC,id DESC) WHERE deleted_at IS NULL AND archived_at IS NOT NULL;
CREATE INDEX threads_cwd_updated ON thread(cwd,updated_at DESC,id DESC) WHERE deleted_at IS NULL;

CREATE TABLE thread_tag(
 thread_id TEXT NOT NULL REFERENCES thread(id), tag TEXT NOT NULL CHECK(length(tag) BETWEEN 1 AND 128),
 PRIMARY KEY(thread_id,tag)) WITHOUT ROWID;
CREATE INDEX thread_tag_by_tag ON thread_tag(tag,thread_id);

CREATE TABLE thread_path(
 thread_id TEXT NOT NULL REFERENCES thread(id), ordinal INTEGER NOT NULL CHECK(ordinal>=0),
 node_id TEXT NOT NULL REFERENCES node(id), PRIMARY KEY(thread_id,ordinal), UNIQUE(thread_id,node_id));

CREATE INDEX thread_path_node ON thread_path(node_id,thread_id);

CREATE TABLE "run"(
 id TEXT PRIMARY KEY NOT NULL, thread_id TEXT NOT NULL REFERENCES thread(id),
 state TEXT NOT NULL CHECK(state IN ('live','stopping','completed','stopped','failed')),
 created_at TEXT NOT NULL, ended_at TEXT, stop_reason TEXT, status_source_text TEXT GENERATED ALWAYS AS ((substr(created_at,1,10)||replace(substr(created_at,11,1),' ','T')||replace(substr(created_at,12),char(8722),'-'))) VIRTUAL, status_source_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_source_text,char(0))=0 AND CAST(substr(status_source_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')=upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END) AND (CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE substr(status_source_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_source_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_source_text,20,1)='.' THEN length(substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_source_text)=19+(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_source_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_source_text,-5,2) AS INTEGER)*3600+CAST(substr(status_source_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_source_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_source_text,20,1)='.' THEN CAST(substr((substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_source_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_source_key BLOB GENERATED ALWAYS AS (CASE WHEN created_at IS NULL THEN x'' WHEN instr(substr(created_at,1,19),char(8722))<>0 OR instr(created_at,char(0))<>0 OR status_source_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_source_sec|-9223372036854775808)&~(status_source_sec&-9223372036854775808),status_source_nano)) END) VIRTUAL, status_secondary_text TEXT GENERATED ALWAYS AS ((substr(ended_at,1,10)||replace(substr(ended_at,11,1),' ','T')||replace(substr(ended_at,12),char(8722),'-'))) VIRTUAL, status_secondary_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_secondary_text,char(0))=0 AND CAST(substr(status_secondary_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')=upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END) AND (CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE substr(status_secondary_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_secondary_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_secondary_text,20,1)='.' THEN length(substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_secondary_text)=19+(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_secondary_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_secondary_text,-5,2) AS INTEGER)*3600+CAST(substr(status_secondary_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_secondary_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_secondary_text,20,1)='.' THEN CAST(substr((substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_secondary_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_secondary_key BLOB GENERATED ALWAYS AS (CASE WHEN ended_at IS NULL THEN x'' WHEN instr(substr(ended_at,1,19),char(8722))<>0 OR instr(ended_at,char(0))<>0 OR status_secondary_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_secondary_sec|-9223372036854775808)&~(status_secondary_sec&-9223372036854775808),status_secondary_nano)) END) VIRTUAL, status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL, UNIQUE(id,thread_id));

CREATE UNIQUE INDEX one_live_run ON run(thread_id) WHERE state IN ('live','stopping');



CREATE TABLE turn(
 id TEXT PRIMARY KEY NOT NULL, thread_id TEXT NOT NULL REFERENCES thread(id), run_id TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('preparing','running','waiting','recovery_wait','completed','stopped','failed')),
 generation INTEGER NOT NULL DEFAULT 0 CHECK(generation>=0), instruction_snapshot_id TEXT REFERENCES instruction_snapshot(id),
 answer_node_id TEXT REFERENCES node(id), created_at TEXT NOT NULL, ended_at TEXT,
 recovery_reason_json TEXT CHECK(recovery_reason_json IS NULL OR json_valid(recovery_reason_json)), interrupt_requested_at TEXT, status_source_text TEXT GENERATED ALWAYS AS ((substr(created_at,1,10)||replace(substr(created_at,11,1),' ','T')||replace(substr(created_at,12),char(8722),'-'))) VIRTUAL, status_source_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_source_text,char(0))=0 AND CAST(substr(status_source_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')=upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END) AND (CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE substr(status_source_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_source_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_source_text,20,1)='.' THEN length(substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_source_text)=19+(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_source_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_source_text,-5,2) AS INTEGER)*3600+CAST(substr(status_source_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_source_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_source_text,20,1)='.' THEN CAST(substr((substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_source_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_source_key BLOB GENERATED ALWAYS AS (CASE WHEN created_at IS NULL THEN x'' WHEN instr(substr(created_at,1,19),char(8722))<>0 OR instr(created_at,char(0))<>0 OR status_source_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_source_sec|-9223372036854775808)&~(status_source_sec&-9223372036854775808),status_source_nano)) END) VIRTUAL, status_secondary_text TEXT GENERATED ALWAYS AS ((substr(ended_at,1,10)||replace(substr(ended_at,11,1),' ','T')||replace(substr(ended_at,12),char(8722),'-'))) VIRTUAL, status_secondary_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_secondary_text,char(0))=0 AND CAST(substr(status_secondary_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')=upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END) AND (CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE substr(status_secondary_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_secondary_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_secondary_text,20,1)='.' THEN length(substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_secondary_text)=19+(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_secondary_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_secondary_text,-5,2) AS INTEGER)*3600+CAST(substr(status_secondary_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_secondary_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_secondary_text,20,1)='.' THEN CAST(substr((substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_secondary_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_secondary_key BLOB GENERATED ALWAYS AS (CASE WHEN ended_at IS NULL THEN x'' WHEN instr(substr(ended_at,1,19),char(8722))<>0 OR instr(ended_at,char(0))<>0 OR status_secondary_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_secondary_sec|-9223372036854775808)&~(status_secondary_sec&-9223372036854775808),status_secondary_nano)) END) VIRTUAL, status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL,
 FOREIGN KEY(run_id,thread_id) REFERENCES run(id,thread_id));

CREATE UNIQUE INDEX one_open_turn ON turn(thread_id)
 WHERE state IN ('preparing','running','waiting','recovery_wait');

CREATE INDEX turns_by_run ON turn(run_id,created_at);

CREATE TABLE node(
 id TEXT PRIMARY KEY NOT NULL, turn_id TEXT REFERENCES turn(id), kind TEXT NOT NULL,
 created_at TEXT NOT NULL, payload_revision INTEGER NOT NULL DEFAULT 0 CHECK(payload_revision>=0),
 payload_json TEXT CHECK(payload_json IS NULL OR json_valid(payload_json)), payload_bytes INTEGER NOT NULL DEFAULT 0 CHECK(payload_bytes>=0),
 body_hash TEXT, deleted_reason TEXT, spill_tools_json TEXT CHECK(spill_tools_json IS NULL OR octet_length(spill_tools_json)<=16384));
CREATE INDEX node_spill_tools ON node(id,spill_tools_json);

CREATE TABLE edge(
 src TEXT NOT NULL REFERENCES node(id), dst TEXT NOT NULL REFERENCES node(id),
 PRIMARY KEY(src,dst), CHECK(src<>dst));

CREATE INDEX edge_reverse ON edge(dst,src);

CREATE TRIGGER reject_edge_cycle BEFORE INSERT ON edge
 WHEN EXISTS(
 WITH RECURSIVE reached(id) AS(
 SELECT NEW.dst UNION SELECT e.dst FROM edge e JOIN reached r ON e.src=r.id)
 SELECT 1 FROM reached WHERE id=NEW.src)
 BEGIN SELECT RAISE(ABORT,'conversation edge cycle'); END;

CREATE TRIGGER reject_edge_update_cycle BEFORE UPDATE OF src,dst ON edge
 WHEN EXISTS(
 WITH RECURSIVE reached(id) AS(
 SELECT NEW.dst UNION SELECT e.dst FROM edge e JOIN reached r ON e.src=r.id
 WHERE NOT(e.src=OLD.src AND e.dst=OLD.dst))
 SELECT 1 FROM reached WHERE id=NEW.src)
 BEGIN SELECT RAISE(ABORT,'conversation edge cycle'); END;





CREATE TABLE instruction_snapshot(
 id TEXT PRIMARY KEY NOT NULL, source_path TEXT NOT NULL, content_hash TEXT NOT NULL,
 body TEXT NOT NULL, observed_size INTEGER, observed_mtime TEXT, created_at TEXT NOT NULL);

CREATE TABLE receipt(
 id TEXT PRIMARY KEY NOT NULL, client_operation_id TEXT NOT NULL UNIQUE,
 sender_json TEXT NOT NULL CHECK(json_valid(sender_json)), target_thread_id TEXT NOT NULL REFERENCES thread(id),
 message_node_id TEXT NOT NULL REFERENCES node(id), run_id TEXT REFERENCES run(id),
 turn_id TEXT REFERENCES turn(id), state TEXT NOT NULL CHECK(state IN ('accepted','held','applied','cancelled')),
 created_at TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT '',
 generation INTEGER NOT NULL DEFAULT 0 CHECK(generation>=0), hold_reason TEXT,
 result_json TEXT CHECK(result_json IS NULL OR json_valid(result_json)), path_admission TEXT NOT NULL DEFAULT 'unadmitted' CHECK(path_admission IN ('unadmitted','admitted','unknown')), status_source_text TEXT GENERATED ALWAYS AS ((substr(created_at,1,10)||replace(substr(created_at,11,1),' ','T')||replace(substr(created_at,12),char(8722),'-'))) VIRTUAL, status_source_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_source_text,char(0))=0 AND CAST(substr(status_source_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')=upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END) AND (CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE substr(status_source_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_source_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_source_text,20,1)='.' THEN length(substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_source_text)=19+(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_source_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_source_text,-5,2) AS INTEGER)*3600+CAST(substr(status_source_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_source_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_source_text,20,1)='.' THEN CAST(substr((substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_source_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_source_key BLOB GENERATED ALWAYS AS (CASE WHEN created_at IS NULL THEN x'' WHEN instr(substr(created_at,1,19),char(8722))<>0 OR instr(created_at,char(0))<>0 OR status_source_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_source_sec|-9223372036854775808)&~(status_source_sec&-9223372036854775808),status_source_nano)) END) VIRTUAL, status_secondary_text TEXT GENERATED ALWAYS AS ((substr(NULLIF(updated_at,''),1,10)||replace(substr(NULLIF(updated_at,''),11,1),' ','T')||replace(substr(NULLIF(updated_at,''),12),char(8722),'-'))) VIRTUAL, status_secondary_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_secondary_text,char(0))=0 AND CAST(substr(status_secondary_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')=upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END) AND (CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE substr(status_secondary_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_secondary_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_secondary_text,20,1)='.' THEN length(substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_secondary_text)=19+(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_secondary_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_secondary_text,-5,2) AS INTEGER)*3600+CAST(substr(status_secondary_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_secondary_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_secondary_text,20,1)='.' THEN CAST(substr((substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_secondary_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_secondary_key BLOB GENERATED ALWAYS AS (CASE WHEN NULLIF(updated_at,'') IS NULL THEN x'' WHEN instr(substr(NULLIF(updated_at,''),1,19),char(8722))<>0 OR instr(NULLIF(updated_at,''),char(0))<>0 OR status_secondary_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_secondary_sec|-9223372036854775808)&~(status_secondary_sec&-9223372036854775808),status_secondary_nano)) END) VIRTUAL, status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL,
 CHECK(turn_id IS NULL OR run_id IS NOT NULL));

CREATE TRIGGER immutable_receipt_assignment BEFORE UPDATE OF run_id,turn_id ON receipt
 WHEN (OLD.run_id IS NOT NULL AND NEW.run_id IS NOT OLD.run_id)
 OR (OLD.turn_id IS NOT NULL AND NEW.turn_id IS NOT OLD.turn_id)
 BEGIN SELECT RAISE(ABORT,'receipt assignment is immutable'); END;

CREATE INDEX receipt_target ON receipt(target_thread_id,state,created_at);

CREATE TABLE draft(
 id TEXT PRIMARY KEY NOT NULL, thread_id TEXT REFERENCES thread(id), revision INTEGER NOT NULL CHECK(revision>=0),
 body_json TEXT NOT NULL CHECK(json_valid(body_json)), state TEXT NOT NULL, updated_at TEXT NOT NULL);

CREATE INDEX draft_state_thread_updated ON draft(state,thread_id,updated_at DESC,id DESC);
CREATE INDEX draft_submitted_source_revision ON draft(json_extract(body_json,'$._submission.source_draft_id'),json_extract(body_json,'$._submission.source_revision')) WHERE state='submitted';

CREATE TABLE view_state(
 thread_id TEXT PRIMARY KEY NOT NULL REFERENCES thread(id), anchor_node_id TEXT,
 anchor_offset INTEGER NOT NULL DEFAULT 0 CHECK(anchor_offset>=0), follow_tail INTEGER NOT NULL DEFAULT 1 CHECK(follow_tail IN (0,1)),
 input_state_json TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(input_state_json)));

CREATE TABLE "model_attempt"(
 id TEXT PRIMARY KEY NOT NULL, turn_id TEXT REFERENCES turn(id),
 kind TEXT NOT NULL CHECK(kind IN ('conversation','summary')) CHECK(kind='summary' OR turn_id IS NOT NULL),
 thread_id TEXT NOT NULL REFERENCES thread(id),
 generation INTEGER NOT NULL CHECK(generation>=0), selection_revision INTEGER NOT NULL CHECK(selection_revision>=0),
 profile_id TEXT NOT NULL, model_id TEXT NOT NULL, effort TEXT,
 reasoning_epoch INTEGER NOT NULL CHECK(reasoning_epoch>=0), state TEXT NOT NULL CHECK(state IN ('preparing','inflight','completed','failed','incomplete','cancelled')), input_manifest_json TEXT NOT NULL CHECK(json_valid(input_manifest_json)),
 response_id TEXT, error_json TEXT, usage_json TEXT, started_at TEXT NOT NULL, ended_at TEXT, status_source_text TEXT GENERATED ALWAYS AS ((substr(started_at,1,10)||replace(substr(started_at,11,1),' ','T')||replace(substr(started_at,12),char(8722),'-'))) VIRTUAL, status_source_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_source_text,char(0))=0 AND CAST(substr(status_source_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')=upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END) AND (CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE substr(status_source_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_source_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_source_text,20,1)='.' THEN length(substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_source_text)=19+(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_source_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_source_text,-5,2) AS INTEGER)*3600+CAST(substr(status_source_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_source_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_source_text,20,1)='.' THEN CAST(substr((substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_source_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_source_key BLOB GENERATED ALWAYS AS (CASE WHEN started_at IS NULL THEN x'' WHEN instr(substr(started_at,1,19),char(8722))<>0 OR instr(started_at,char(0))<>0 OR status_source_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_source_sec|-9223372036854775808)&~(status_source_sec&-9223372036854775808),status_source_nano)) END) VIRTUAL, status_secondary_text TEXT GENERATED ALWAYS AS ((substr(ended_at,1,10)||replace(substr(ended_at,11,1),' ','T')||replace(substr(ended_at,12),char(8722),'-'))) VIRTUAL, status_secondary_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_secondary_text,char(0))=0 AND CAST(substr(status_secondary_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')=upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END) AND (CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE substr(status_secondary_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_secondary_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_secondary_text,20,1)='.' THEN length(substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_secondary_text)=19+(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_secondary_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_secondary_text,-5,2) AS INTEGER)*3600+CAST(substr(status_secondary_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_secondary_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_secondary_text,20,1)='.' THEN CAST(substr((substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_secondary_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_secondary_key BLOB GENERATED ALWAYS AS (CASE WHEN ended_at IS NULL THEN x'' WHEN instr(substr(ended_at,1,19),char(8722))<>0 OR instr(ended_at,char(0))<>0 OR status_secondary_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_secondary_sec|-9223372036854775808)&~(status_secondary_sec&-9223372036854775808),status_secondary_nano)) END) VIRTUAL, status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL);

CREATE INDEX attempts_by_turn ON model_attempt(turn_id,started_at);
CREATE INDEX attempts_by_thread_kind ON model_attempt(thread_id,kind,started_at);
CREATE INDEX summary_attempt_group ON model_attempt(thread_id,json_extract(input_manifest_json,'$.summary.id')) WHERE kind='summary';
CREATE INDEX attempts_by_kind ON model_attempt(kind);

CREATE TABLE output_item(
 attempt_id TEXT NOT NULL REFERENCES model_attempt(id), ordinal INTEGER NOT NULL CHECK(ordinal>=0),
 item_id TEXT, item_type TEXT NOT NULL, phase TEXT, status TEXT NOT NULL,
 payload_json TEXT NOT NULL CHECK(json_valid(payload_json)), node_id TEXT REFERENCES node(id), PRIMARY KEY(attempt_id,ordinal));

CREATE TABLE tool_group(
 id TEXT PRIMARY KEY NOT NULL, attempt_id TEXT NOT NULL REFERENCES model_attempt(id),
 turn_id TEXT NOT NULL REFERENCES turn(id), state TEXT NOT NULL, created_at TEXT NOT NULL);

CREATE TABLE tool_call(
 group_id TEXT NOT NULL REFERENCES tool_group(id), call_id TEXT NOT NULL,
 ordinal INTEGER NOT NULL CHECK(ordinal>=0), tool_name TEXT NOT NULL, arguments_json TEXT NOT NULL,
 state TEXT NOT NULL, operation_id TEXT UNIQUE, PRIMARY KEY(group_id,call_id),
 UNIQUE(group_id,ordinal));

CREATE TABLE tool_result(
 group_id TEXT NOT NULL, call_id TEXT NOT NULL, node_id TEXT NOT NULL REFERENCES node(id),
 status TEXT NOT NULL, FOREIGN KEY(group_id,call_id) REFERENCES tool_call(group_id,call_id),
 PRIMARY KEY(group_id,call_id));

CREATE TABLE "schedule"(
 id TEXT PRIMARY KEY NOT NULL, thread_id TEXT NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
 kind TEXT NOT NULL DEFAULT 'time' CHECK(kind IN ('time','service')),
 cron TEXT, once_at INTEGER, next_at INTEGER, enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
 cwd TEXT NOT NULL, command TEXT NOT NULL, description TEXT, last_skipped_at INTEGER,
 CHECK((kind='time' AND ((cron IS NULL) <> (once_at IS NULL)))
    OR (kind='service' AND cron IS NULL AND once_at IS NULL)));
CREATE INDEX schedule_thread ON schedule(thread_id,id);
CREATE INDEX schedule_due ON schedule(next_at,id) WHERE enabled=1 AND next_at IS NOT NULL;

CREATE TABLE "shell_execution"(
 id TEXT PRIMARY KEY NOT NULL, owner_run_id TEXT REFERENCES run(id),
 turn_id TEXT REFERENCES turn(id), schedule_id TEXT REFERENCES schedule(id) ON DELETE CASCADE, detached_thread_id TEXT REFERENCES thread(id) ON DELETE CASCADE, operation_id TEXT NOT NULL UNIQUE,
 state TEXT NOT NULL CHECK(state IN ('starting','running','stopping','exited','failed','stopped')), cwd TEXT NOT NULL, shell_json TEXT NOT NULL CHECK(json_valid(shell_json)),
 input_encoding TEXT NOT NULL, output_encoding TEXT NOT NULL, stdin_state TEXT NOT NULL,
 saved_sequence INTEGER NOT NULL DEFAULT 0 CHECK(saved_sequence>=0), retention_generation INTEGER NOT NULL DEFAULT 0 CHECK(retention_generation>=0),
 exit_code INTEGER, end_reason TEXT, output_complete INTEGER CHECK(output_complete IS NULL OR output_complete IN (0,1)), started_at TEXT NOT NULL, ended_at TEXT, status_source_text TEXT GENERATED ALWAYS AS ((substr(started_at,1,10)||replace(substr(started_at,11,1),' ','T')||replace(substr(started_at,12),char(8722),'-'))) VIRTUAL, status_source_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_source_text,char(0))=0 AND CAST(substr(status_source_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')=upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END) AND (CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE substr(status_source_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_source_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_source_text,20,1)='.' THEN length(substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_source_text)=19+(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_source_text,1,17)||CASE WHEN substr(status_source_text,18,2)='60' THEN '59' ELSE substr(status_source_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_source_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_source_text,-5,2) AS INTEGER)*3600+CAST(substr(status_source_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_source_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_source_text,20,1)='.' THEN CAST(substr((substr(status_source_text,21,length(status_source_text)-20-(CASE WHEN lower(substr(status_source_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_source_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_source_key BLOB GENERATED ALWAYS AS (CASE WHEN started_at IS NULL THEN x'' WHEN instr(substr(started_at,1,19),char(8722))<>0 OR instr(started_at,char(0))<>0 OR status_source_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_source_sec|-9223372036854775808)&~(status_source_sec&-9223372036854775808),status_source_nano)) END) VIRTUAL, status_secondary_text TEXT GENERATED ALWAYS AS ((substr(ended_at,1,10)||replace(substr(ended_at,11,1),' ','T')||replace(substr(ended_at,12),char(8722),'-'))) VIRTUAL, status_secondary_sec INTEGER GENERATED ALWAYS AS (CASE WHEN instr(status_secondary_text,char(0))=0 AND CAST(substr(status_secondary_text,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')=upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END) AND (CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE substr(status_secondary_text,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(status_secondary_text,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(status_secondary_text,20,1)='.' THEN length(substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(status_secondary_text)=19+(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(status_secondary_text,1,17)||CASE WHEN substr(status_secondary_text,18,2)='60' THEN '59' ELSE substr(status_secondary_text,18,2) END)||'Z')-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 0 ELSE (CASE WHEN substr(status_secondary_text,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(status_secondary_text,-5,2) AS INTEGER)*3600+CAST(substr(status_secondary_text,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END) VIRTUAL, status_secondary_nano INTEGER GENERATED ALWAYS AS ((CASE WHEN substr(status_secondary_text,20,1)='.' THEN CAST(substr((substr(status_secondary_text,21,length(status_secondary_text)-20-(CASE WHEN lower(substr(status_secondary_text,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(status_secondary_text,18,2)='60' THEN 1000000000 ELSE 0 END)) VIRTUAL, status_secondary_key BLOB GENERATED ALWAYS AS (CASE WHEN ended_at IS NULL THEN x'' WHEN instr(substr(ended_at,1,19),char(8722))<>0 OR instr(ended_at,char(0))<>0 OR status_secondary_sec=-9223372036854775808 THEN x'ffffffffffffffffffffffff' ELSE unhex(printf('%016llx%08x',(status_secondary_sec|-9223372036854775808)&~(status_secondary_sec&-9223372036854775808),status_secondary_nano)) END) VIRTUAL, status_activity_key BLOB GENERATED ALWAYS AS (max(status_source_key,status_secondary_key)) VIRTUAL,
 CHECK((detached_thread_id IS NULL AND ((schedule_id IS NULL AND owner_run_id IS NOT NULL AND turn_id IS NOT NULL)
    OR (schedule_id IS NOT NULL AND owner_run_id IS NULL AND turn_id IS NULL)))
    OR (detached_thread_id IS NOT NULL AND schedule_id IS NULL AND owner_run_id IS NULL AND turn_id IS NULL AND state IN ('exited','failed','stopped'))));
CREATE INDEX shell_schedule_latest ON shell_execution(schedule_id,started_at DESC,id DESC) WHERE schedule_id IS NOT NULL;
CREATE INDEX shell_active_schedule ON shell_execution(schedule_id,state) WHERE state IN ('starting','running','stopping');
CREATE INDEX shell_schedule_started_readback ON shell_execution(schedule_id,(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')-(CASE WHEN lower(substr(started_at,-1))='z' THEN 0 ELSE (CASE WHEN substr(started_at,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(started_at,-5,2) AS INTEGER)*3600+CAST(substr(started_at,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END),(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr(started_at,20,1)='.' THEN CAST(substr((substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(started_at,18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END),id);

CREATE TABLE "output_chunk"(
 execution_id TEXT NOT NULL REFERENCES shell_execution(id) ON DELETE CASCADE, sequence INTEGER NOT NULL CHECK(sequence>=0),
 stream TEXT NOT NULL CHECK(stream IN ('stdout','stderr')),
 stream_offset INTEGER NOT NULL CHECK(stream_offset>=0), bytes BLOB NOT NULL,
 received_at TEXT NOT NULL, PRIMARY KEY(execution_id,sequence));

CREATE INDEX output_stream ON output_chunk(execution_id,stream,stream_offset);

CREATE TABLE replacement(
 id TEXT PRIMARY KEY NOT NULL, output_node_id TEXT NOT NULL REFERENCES node(id),
 input_key TEXT NOT NULL, format_version TEXT NOT NULL, prompt_version TEXT NOT NULL,
 state TEXT NOT NULL, created_at TEXT NOT NULL);

CREATE INDEX replacement_reuse ON replacement(input_key,state);

CREATE TABLE replacement_source(
 replacement_id TEXT NOT NULL REFERENCES replacement(id), ordinal INTEGER NOT NULL CHECK(ordinal>=0),
 source_node_id TEXT NOT NULL REFERENCES node(id), source_revision INTEGER NOT NULL CHECK(source_revision>=0),
 source_hash TEXT, PRIMARY KEY(replacement_id,ordinal));

CREATE INDEX replacement_source_reverse ON replacement_source(source_node_id);

CREATE TABLE thread_replacement(
 thread_id TEXT NOT NULL REFERENCES thread(id), replacement_id TEXT NOT NULL REFERENCES replacement(id),
 PRIMARY KEY(thread_id,replacement_id));

CREATE TABLE attachment_ref(
 id TEXT PRIMARY KEY NOT NULL, source_node_id TEXT REFERENCES node(id), absolute_path TEXT NOT NULL,
 input_kind TEXT NOT NULL CHECK(input_kind IN ('image','file')),
 ownership TEXT NOT NULL CHECK(ownership IN ('external','managed_clipboard')),
 created_at TEXT NOT NULL);

CREATE TABLE attachment_selection(
 thread_id TEXT NOT NULL REFERENCES thread(id), attachment_id TEXT NOT NULL REFERENCES attachment_ref(id),
 state TEXT NOT NULL CHECK(state IN ('active','excluded')), reason TEXT,
 selected_at TEXT NOT NULL, selected_order INTEGER NOT NULL CHECK(selected_order>=0),
 revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0), protected INTEGER NOT NULL DEFAULT 1 CHECK(protected IN (0,1)), PRIMARY KEY(thread_id,attachment_id));

CREATE INDEX active_attachments ON attachment_selection(thread_id,state,selected_order);
CREATE INDEX attachment_page_order ON attachment_selection(thread_id,selected_order,attachment_id);

CREATE TABLE attachment_send(
 attempt_id TEXT NOT NULL REFERENCES model_attempt(id), ordinal INTEGER NOT NULL CHECK(ordinal>=0),
 attachment_id TEXT NOT NULL REFERENCES attachment_ref(id), state TEXT NOT NULL,
 raw_size INTEGER CHECK(raw_size IS NULL OR raw_size>=0), content_hash TEXT, mime_type TEXT, error_json TEXT,
 PRIMARY KEY(attempt_id,ordinal));

CREATE TABLE managed_file(
 id TEXT PRIMARY KEY NOT NULL, absolute_path TEXT NOT NULL UNIQUE, attachment_id TEXT REFERENCES attachment_ref(id),
 state TEXT NOT NULL CHECK(state IN ('creating','ready','deleting','deleted','failed')),
 raw_size INTEGER CHECK(raw_size IS NULL OR raw_size>=0), created_at TEXT NOT NULL, deleted_reason TEXT);

CREATE TABLE event(
 id TEXT PRIMARY KEY NOT NULL, kind TEXT NOT NULL, source_json TEXT NOT NULL,
 target_thread_id TEXT NOT NULL REFERENCES thread(id),
 target_run_id TEXT REFERENCES run(id), payload_ref_json TEXT NOT NULL, created_at TEXT NOT NULL);

CREATE TABLE delivery(
 event_id TEXT NOT NULL REFERENCES event(id), recipient_id TEXT NOT NULL,
 state TEXT NOT NULL, included_attempt_id TEXT REFERENCES model_attempt(id),
 processed_attempt_id TEXT REFERENCES model_attempt(id), PRIMARY KEY(event_id,recipient_id));

CREATE INDEX delivery_pending ON delivery(recipient_id,state);

CREATE TABLE index_space(
 id TEXT PRIMARY KEY NOT NULL, profile_id TEXT NOT NULL, model_id TEXT NOT NULL,
 dimension INTEGER NOT NULL CHECK(dimension>0), splitter_version TEXT NOT NULL,
 state TEXT NOT NULL, vec_table_name TEXT NOT NULL UNIQUE, int8_scale REAL CHECK(int8_scale IS NULL OR int8_scale>0));

CREATE TABLE embedding_job(
 id TEXT PRIMARY KEY NOT NULL, space_id TEXT NOT NULL REFERENCES index_space(id),
 source_node_id TEXT NOT NULL REFERENCES node(id), source_revision INTEGER NOT NULL CHECK(source_revision>=0),
 body_kind TEXT NOT NULL, source_hash TEXT NOT NULL, span_start INTEGER NOT NULL CHECK(span_start>=0),
 span_end INTEGER NOT NULL CHECK(span_end>=span_start), state TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts>=0),
 error_json TEXT, next_attempt_at TEXT, authorized_watermark TEXT,
 UNIQUE(space_id,source_node_id,source_revision,body_kind,span_start,span_end,source_hash));

CREATE INDEX jobs_ready ON embedding_job(space_id,state,next_attempt_at);

CREATE TABLE embedding_chunk(
 id TEXT PRIMARY KEY NOT NULL, job_id TEXT NOT NULL REFERENCES embedding_job(id),
 space_id TEXT NOT NULL REFERENCES index_space(id), source_node_id TEXT NOT NULL REFERENCES node(id),
 source_revision INTEGER NOT NULL CHECK(source_revision>=0), span_start INTEGER NOT NULL CHECK(span_start>=0), span_end INTEGER NOT NULL CHECK(span_end>=span_start),
 content_hash TEXT NOT NULL, vec_row_id INTEGER NOT NULL, UNIQUE(space_id,vec_row_id));

CREATE INDEX chunks_source ON embedding_chunk(source_node_id,space_id);
CREATE INDEX chunks_job ON embedding_chunk(job_id);

CREATE TABLE runtime_pin(
 id TEXT PRIMARY KEY NOT NULL, instance_id TEXT NOT NULL, resource_kind TEXT NOT NULL,
 resource_id TEXT NOT NULL, generation INTEGER NOT NULL CHECK(generation>=0), created_at TEXT NOT NULL);

CREATE INDEX pins_resource ON runtime_pin(resource_kind,resource_id);

CREATE TABLE gc_job(
 id TEXT PRIMARY KEY NOT NULL, kind TEXT NOT NULL, root_revision INTEGER NOT NULL CHECK(root_revision>=0),
 cursor_json TEXT, state TEXT NOT NULL, error_json TEXT);

CREATE TABLE quota_counter(
 category TEXT PRIMARY KEY NOT NULL, logical_bytes INTEGER NOT NULL CHECK(logical_bytes>=0),
 revision INTEGER NOT NULL);

CREATE TABLE operation_receipt(
 operation_id TEXT PRIMARY KEY NOT NULL, instance_id TEXT NOT NULL, origin_json TEXT NOT NULL,
 request_hash TEXT NOT NULL, state TEXT NOT NULL, result_ref_json TEXT CHECK(result_ref_json IS NULL OR json_valid(result_ref_json)), created_at TEXT NOT NULL, reserved_bytes INTEGER NOT NULL DEFAULT 0 CHECK(reserved_bytes>=0));

CREATE INDEX nodes_retention ON node(kind,created_at);

CREATE INDEX managed_retention ON managed_file(state,created_at);

CREATE INDEX receipt_created ON receipt(created_at);

CREATE INDEX operation_instance ON operation_receipt(instance_id,created_at);

CREATE TABLE schema_migration(
 version INTEGER PRIMARY KEY CHECK(version>0), name TEXT NOT NULL UNIQUE,
 applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));

CREATE TRIGGER immutable_instruction_snapshot BEFORE UPDATE ON instruction_snapshot
 BEGIN SELECT RAISE(ABORT,'instruction snapshot is immutable'); END;

CREATE INDEX receipt_message_node ON receipt(message_node_id);

CREATE INDEX replacement_output_node ON replacement(output_node_id);

CREATE INDEX tool_result_node ON tool_result(node_id);

CREATE INDEX output_item_node ON output_item(node_id);

CREATE INDEX context_pending_by_thread ON event(target_thread_id,created_at,id)
 WHERE kind='context_changed' AND target_run_id IS NULL;

CREATE INDEX turns_by_thread ON turn(thread_id,created_at);

CREATE INDEX turns_by_thread_end ON turn(thread_id,ended_at) WHERE ended_at IS NOT NULL;

CREATE TABLE attachment_delivery(
 node_id TEXT NOT NULL REFERENCES node(id),
 thread_id TEXT NOT NULL REFERENCES thread(id),
 target_run_id TEXT REFERENCES run(id),
 status TEXT NOT NULL CHECK(status IN ('accepted','held','applied','cancelled')),
 operation_id TEXT NOT NULL, origin_json TEXT NOT NULL CHECK(json_valid(origin_json)),
 created_at TEXT NOT NULL, PRIMARY KEY(node_id,thread_id));

CREATE INDEX attachment_delivery_pending ON attachment_delivery(thread_id,status,created_at,node_id);

CREATE INDEX attachment_source ON attachment_ref(source_node_id);

CREATE TRIGGER attachment_source_required_insert BEFORE INSERT ON attachment_ref
 WHEN NEW.source_node_id IS NULL BEGIN SELECT RAISE(ABORT,'attachment source is required'); END;

CREATE TRIGGER attachment_source_required_update BEFORE UPDATE OF source_node_id ON attachment_ref
 WHEN NEW.source_node_id IS NULL BEGIN SELECT RAISE(ABORT,'attachment source is required'); END;

CREATE INDEX operation_receipt_pending_budget ON operation_receipt(instance_id) WHERE state='pending';

CREATE TRIGGER operation_receipt_budget_insert AFTER INSERT ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(512+length(CAST(NEW.operation_id AS BLOB))+length(CAST(NEW.instance_id AS BLOB))+length(CAST(NEW.origin_json AS BLOB))+length(CAST(NEW.request_hash AS BLOB))+length(CAST(NEW.created_at AS BLOB))+COALESCE(length(CAST(NEW.result_ref_json AS BLOB)),0)),revision=revision+1 WHERE category='operation_receipt';
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.state='pending' THEN 512+length(CAST(NEW.operation_id AS BLOB))+length(CAST(NEW.instance_id AS BLOB))+length(CAST(NEW.origin_json AS BLOB))+length(CAST(NEW.request_hash AS BLOB))+length(CAST(NEW.created_at AS BLOB))+COALESCE(length(CAST(NEW.result_ref_json AS BLOB)),0) ELSE 0 END),revision=revision+1 WHERE category='operation_receipt.pending_actual';
END;

CREATE TRIGGER operation_receipt_budget_delete AFTER DELETE ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes-(512+length(CAST(OLD.operation_id AS BLOB))+length(CAST(OLD.instance_id AS BLOB))+length(CAST(OLD.origin_json AS BLOB))+length(CAST(OLD.request_hash AS BLOB))+length(CAST(OLD.created_at AS BLOB))+COALESCE(length(CAST(OLD.result_ref_json AS BLOB)),0)),revision=revision+1 WHERE category='operation_receipt';
 UPDATE quota_counter SET logical_bytes=logical_bytes-(CASE WHEN OLD.state='pending' THEN 512+length(CAST(OLD.operation_id AS BLOB))+length(CAST(OLD.instance_id AS BLOB))+length(CAST(OLD.origin_json AS BLOB))+length(CAST(OLD.request_hash AS BLOB))+length(CAST(OLD.created_at AS BLOB))+COALESCE(length(CAST(OLD.result_ref_json AS BLOB)),0) ELSE 0 END),revision=revision+1 WHERE category='operation_receipt.pending_actual';
END;

CREATE TRIGGER operation_receipt_budget_update AFTER UPDATE ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(512+length(CAST(NEW.operation_id AS BLOB))+length(CAST(NEW.instance_id AS BLOB))+length(CAST(NEW.origin_json AS BLOB))+length(CAST(NEW.request_hash AS BLOB))+length(CAST(NEW.created_at AS BLOB))+COALESCE(length(CAST(NEW.result_ref_json AS BLOB)),0))-(512+length(CAST(OLD.operation_id AS BLOB))+length(CAST(OLD.instance_id AS BLOB))+length(CAST(OLD.origin_json AS BLOB))+length(CAST(OLD.request_hash AS BLOB))+length(CAST(OLD.created_at AS BLOB))+COALESCE(length(CAST(OLD.result_ref_json AS BLOB)),0)),revision=revision+1 WHERE category='operation_receipt';
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.state='pending' THEN 512+length(CAST(NEW.operation_id AS BLOB))+length(CAST(NEW.instance_id AS BLOB))+length(CAST(NEW.origin_json AS BLOB))+length(CAST(NEW.request_hash AS BLOB))+length(CAST(NEW.created_at AS BLOB))+COALESCE(length(CAST(NEW.result_ref_json AS BLOB)),0) ELSE 0 END)-(CASE WHEN OLD.state='pending' THEN 512+length(CAST(OLD.operation_id AS BLOB))+length(CAST(OLD.instance_id AS BLOB))+length(CAST(OLD.origin_json AS BLOB))+length(CAST(OLD.request_hash AS BLOB))+length(CAST(OLD.created_at AS BLOB))+COALESCE(length(CAST(OLD.result_ref_json AS BLOB)),0) ELSE 0 END),revision=revision+1 WHERE category='operation_receipt.pending_actual';
END;

CREATE INDEX gc_bytes_node ON node(octet_length(payload_json));

CREATE INDEX gc_bytes_output_item ON output_item(octet_length(payload_json));

CREATE INDEX gc_bytes_instruction_snapshot ON instruction_snapshot(octet_length(body));

CREATE INDEX gc_bytes_draft ON draft(octet_length(body_json));

CREATE INDEX gc_bytes_model_attempt ON model_attempt(COALESCE(octet_length(input_manifest_json),0)+COALESCE(octet_length(error_json),0)+COALESCE(octet_length(usage_json),0));

CREATE INDEX gc_bytes_event ON event(octet_length(payload_ref_json)+octet_length(source_json));

CREATE INDEX gc_bytes_receipt ON receipt(octet_length(sender_json)+COALESCE(octet_length(result_json),0));

CREATE INDEX gc_bytes_operation_receipt ON operation_receipt(octet_length(origin_json)+COALESCE(octet_length(result_ref_json),0));

CREATE INDEX gc_bytes_tool_call ON tool_call(octet_length(arguments_json));

CREATE INDEX gc_bytes_app_meta_history ON app_meta(octet_length(value)) WHERE key LIKE 'summary.part.%' OR key LIKE 'wait.pending.%' OR key LIKE 'compact.result.%' OR key LIKE 'revisit.%';

CREATE INDEX gc_bytes_output_chunk ON output_chunk(length(bytes));

CREATE INDEX gc_bytes_managed_file ON managed_file(raw_size) WHERE state<>'deleted';

CREATE INDEX gc_bytes_app_meta_index ON app_meta(octet_length(value)) WHERE key LIKE 'index.%';

CREATE INDEX index_bootstrap_source ON app_meta(json_extract(value,'$.witness.node_id')) WHERE key LIKE 'index.bootstrap.%' AND json_valid(value);

CREATE INDEX index_auto_source ON app_meta(json_extract(value,'$.node_id')) WHERE key LIKE 'index.auto.%' AND json_valid(value);

CREATE INDEX node_turn ON node(turn_id,id);


CREATE INDEX shell_active_owner ON shell_execution(owner_run_id,state)
 WHERE state IN ('starting','running','stopping');

CREATE INDEX run_thread_created ON run(thread_id,created_at DESC,id DESC);

CREATE INDEX shell_terminal_time ON shell_execution(COALESCE(ended_at,started_at))
 WHERE state IN ('exited','failed','stopped');

INSERT INTO app_meta VALUES('root_revision','0');
INSERT INTO app_meta VALUES('payload_format_version','1');
INSERT INTO quota_counter VALUES('operation_receipt',0,1);
INSERT INTO quota_counter VALUES('operation_receipt.pending_actual',0,1);
INSERT INTO schema_migration(version,name) VALUES(1,'0001_initial');
INSERT INTO schema_migration(version,name) VALUES(2,'0002_gc_indexes');
INSERT INTO schema_migration(version,name) VALUES(3,'0003_context_indexes');
INSERT INTO schema_migration(version,name) VALUES(4,'0004_attachment_provenance');
INSERT INTO schema_migration(version,name) VALUES(5,'0005_origin_credentials');
INSERT INTO schema_migration(version,name) VALUES(6,'0006_receipt_budget');
INSERT INTO schema_migration(version,name) VALUES(7,'0007_usage_and_source_indexes');
INSERT INTO schema_migration(version,name) VALUES(8,'0008_receipt_accounting_compat');
INSERT INTO schema_migration(version,name) VALUES(9,'0009_compaction_turn_indexes');
INSERT INTO schema_migration(version,name) VALUES(10,'0010_hot_query_indexes');
INSERT INTO schema_migration(version,name) VALUES(11,'0011_current_index_metadata');
INSERT INTO schema_migration(version,name) VALUES(12,'0012_revisit_metadata');
INSERT INTO schema_migration(version,name) VALUES(13,'0013_message_path_admission');
INSERT INTO schema_migration(version,name) VALUES(14,'0014_turn_interrupt');
PRAGMA user_version=14;

-- Derived readback paths only: no new source records or counters.
CREATE INDEX shell_started_readback ON shell_execution((CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')-(CASE WHEN lower(substr(started_at,-1))='z' THEN 0 ELSE (CASE WHEN substr(started_at,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(started_at,-5,2) AS INTEGER)*3600+CAST(substr(started_at,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END),(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr(started_at,20,1)='.' THEN CAST(substr((substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(started_at,18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END),id);
CREATE INDEX shell_owner_started_readback ON shell_execution(owner_run_id,(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')-(CASE WHEN lower(substr(started_at,-1))='z' THEN 0 ELSE (CASE WHEN substr(started_at,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(started_at,-5,2) AS INTEGER)*3600+CAST(substr(started_at,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END),(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr(started_at,20,1)='.' THEN CAST(substr((substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(started_at,18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END),id);
CREATE INDEX compact_operation_thread ON operation_receipt(json_extract(result_ref_json,'$.result.thread_id'),created_at,operation_id) WHERE CASE WHEN json_valid(result_ref_json) THEN json_extract(result_ref_json,'$.result.status')='queued' ELSE 0 END;
INSERT INTO schema_migration(version,name) VALUES(15,'0015_readback_indexes');
PRAGMA user_version=15;

-- Implicit trailing rowid provides a durable insertion-order range seek.
CREATE INDEX wait_run_state ON run(thread_id,state);
CREATE INDEX wait_recovery_thread ON event(json_extract(payload_ref_json,'$.thread_id')) WHERE kind='recovery_wait';
CREATE INDEX thread_answer_latest ON turn(thread_id) WHERE answer_node_id IS NOT NULL;
CREATE INDEX receipt_thread_order ON receipt(target_thread_id);
INSERT INTO schema_migration(version,name) VALUES(16,'0016_thread_observation');
PRAGMA user_version=16;

CREATE INDEX thread_parent ON thread(parent_thread_id,id);
INSERT INTO schema_migration(version,name) VALUES(17,'0017_thread_parent');
PRAGMA user_version=17;

INSERT INTO schema_migration(version,name) VALUES(18,'0018_summary_usage_metadata');
PRAGMA user_version=18;

-- Display context usage (#141): exact newest matching completed attempt per
-- turn in one seek. Derived index only; implicit trailing rowid orders it.
CREATE INDEX attempts_completed_scope ON model_attempt(turn_id,profile_id,model_id) WHERE state='completed' AND kind='conversation' AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted';
INSERT INTO schema_migration(version,name) VALUES(19,'0019_context_attempt_scope');
PRAGMA user_version=19;

-- Index-source GC (#164): find payload-less/deleted nodes that still own
-- embedding jobs or chunks by seek instead of a correlated embedding_job scan
-- per node. Derived indexes only.
CREATE INDEX jobs_source ON embedding_job(source_node_id);
CREATE INDEX nodes_index_gc ON node(id) WHERE payload_json IS NULL OR deleted_reason IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(20,'0020_gc_index_source');
PRAGMA user_version=20;

-- Reverse lookups keep each retention candidate independent of history size.
CREATE INDEX node_event_retention ON node(CAST(json_extract(payload_json,'$.event_id') AS TEXT)) WHERE kind='event' AND json_valid(payload_json);
CREATE INDEX delivery_event_state ON delivery(event_id,state);
INSERT INTO schema_migration(version,name) VALUES(21,'0021_event_retention');
PRAGMA user_version=21;

-- Logical usage counters and receipt-collection index (#171).
-- Targeted Run-end event retention (#170/#171): one Run's shell events by seek.
CREATE INDEX event_run_shell_ended ON event(target_run_id) WHERE kind='shell_ended';
CREATE INDEX attachment_delivery_operation ON attachment_delivery(operation_id) WHERE status IN ('accepted','held');
INSERT INTO quota_counter VALUES('logical.history',0,1);
INSERT INTO quota_counter VALUES('logical.raw',0,1);
INSERT INTO quota_counter VALUES('logical.managed',0,1);
INSERT INTO quota_counter VALUES('logical.index',0,1);
CREATE TRIGGER logical_history_node_insert AFTER INSERT ON node BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_node_delete AFTER DELETE ON node BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_node_update AFTER UPDATE OF payload_json ON node BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_json),0))-(COALESCE(octet_length(OLD.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_output_item_insert AFTER INSERT ON output_item BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_output_item_delete AFTER DELETE ON output_item BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_output_item_update AFTER UPDATE OF payload_json ON output_item BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_json),0))-(COALESCE(octet_length(OLD.payload_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_instruction_snapshot_insert AFTER INSERT ON instruction_snapshot BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.body),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_instruction_snapshot_delete AFTER DELETE ON instruction_snapshot BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.body),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_instruction_snapshot_update AFTER UPDATE OF body ON instruction_snapshot BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.body),0))-(COALESCE(octet_length(OLD.body),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_draft_insert AFTER INSERT ON draft BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.body_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_draft_delete AFTER DELETE ON draft BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.body_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_draft_update AFTER UPDATE OF body_json ON draft BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.body_json),0))-(COALESCE(octet_length(OLD.body_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_model_attempt_insert AFTER INSERT ON model_attempt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.input_manifest_json),0)+COALESCE(octet_length(NEW.error_json),0)+COALESCE(octet_length(NEW.usage_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_model_attempt_delete AFTER DELETE ON model_attempt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.input_manifest_json),0)+COALESCE(octet_length(OLD.error_json),0)+COALESCE(octet_length(OLD.usage_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_model_attempt_update AFTER UPDATE OF input_manifest_json,error_json,usage_json ON model_attempt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.input_manifest_json),0)+COALESCE(octet_length(NEW.error_json),0)+COALESCE(octet_length(NEW.usage_json),0))-(COALESCE(octet_length(OLD.input_manifest_json),0)+COALESCE(octet_length(OLD.error_json),0)+COALESCE(octet_length(OLD.usage_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_event_insert AFTER INSERT ON event BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_ref_json)+octet_length(NEW.source_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_event_delete AFTER DELETE ON event BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.payload_ref_json)+octet_length(OLD.source_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_event_update AFTER UPDATE OF payload_ref_json,source_json ON event BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.payload_ref_json)+octet_length(NEW.source_json),0))-(COALESCE(octet_length(OLD.payload_ref_json)+octet_length(OLD.source_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_receipt_insert AFTER INSERT ON receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.sender_json)+COALESCE(octet_length(NEW.result_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_receipt_delete AFTER DELETE ON receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.sender_json)+COALESCE(octet_length(OLD.result_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_receipt_update AFTER UPDATE OF sender_json,result_json ON receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.sender_json)+COALESCE(octet_length(NEW.result_json),0),0))-(COALESCE(octet_length(OLD.sender_json)+COALESCE(octet_length(OLD.result_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_operation_receipt_insert AFTER INSERT ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.origin_json)+COALESCE(octet_length(NEW.result_ref_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_operation_receipt_delete AFTER DELETE ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.origin_json)+COALESCE(octet_length(OLD.result_ref_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_operation_receipt_update AFTER UPDATE OF origin_json,result_ref_json ON operation_receipt BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.origin_json)+COALESCE(octet_length(NEW.result_ref_json),0),0))-(COALESCE(octet_length(OLD.origin_json)+COALESCE(octet_length(OLD.result_ref_json),0),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_tool_call_insert AFTER INSERT ON tool_call BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.arguments_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_tool_call_delete AFTER DELETE ON tool_call BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(octet_length(OLD.arguments_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_tool_call_update AFTER UPDATE OF arguments_json ON tool_call BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.arguments_json),0))-(COALESCE(octet_length(OLD.arguments_json),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_app_meta_insert AFTER INSERT ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN (NEW.key LIKE 'summary.part.%' OR NEW.key LIKE 'wait.pending.%' OR NEW.key LIKE 'compact.result.%' OR NEW.key LIKE 'revisit.%') THEN COALESCE(octet_length(NEW.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_app_meta_delete AFTER DELETE ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(CASE WHEN (OLD.key LIKE 'summary.part.%' OR OLD.key LIKE 'wait.pending.%' OR OLD.key LIKE 'compact.result.%' OR OLD.key LIKE 'revisit.%') THEN COALESCE(octet_length(OLD.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_app_meta_update AFTER UPDATE OF key,value ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN (NEW.key LIKE 'summary.part.%' OR NEW.key LIKE 'wait.pending.%' OR NEW.key LIKE 'compact.result.%' OR NEW.key LIKE 'revisit.%') THEN COALESCE(octet_length(NEW.value),0) ELSE 0 END)-(CASE WHEN (OLD.key LIKE 'summary.part.%' OR OLD.key LIKE 'wait.pending.%' OR OLD.key LIKE 'compact.result.%' OR OLD.key LIKE 'revisit.%') THEN COALESCE(octet_length(OLD.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_raw_output_chunk_insert AFTER INSERT ON output_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(length(NEW.bytes),0)),revision=revision+1 WHERE category='logical.raw';
END;
CREATE TRIGGER logical_raw_output_chunk_delete AFTER DELETE ON output_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE(length(OLD.bytes),0)),revision=revision+1 WHERE category='logical.raw';
END;
CREATE TRIGGER logical_raw_output_chunk_update AFTER UPDATE OF bytes ON output_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(length(NEW.bytes),0))-(COALESCE(length(OLD.bytes),0)),revision=revision+1 WHERE category='logical.raw';
END;
CREATE TRIGGER logical_managed_managed_file_insert AFTER INSERT ON managed_file BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.state<>'deleted' THEN COALESCE(NEW.raw_size,0) ELSE 0 END),revision=revision+1 WHERE category='logical.managed';
END;
CREATE TRIGGER logical_managed_managed_file_delete AFTER DELETE ON managed_file BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(CASE WHEN OLD.state<>'deleted' THEN COALESCE(OLD.raw_size,0) ELSE 0 END),revision=revision+1 WHERE category='logical.managed';
END;
CREATE TRIGGER logical_managed_managed_file_update AFTER UPDATE OF raw_size,state ON managed_file BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.state<>'deleted' THEN COALESCE(NEW.raw_size,0) ELSE 0 END)-(CASE WHEN OLD.state<>'deleted' THEN COALESCE(OLD.raw_size,0) ELSE 0 END),revision=revision+1 WHERE category='logical.managed';
END;
CREATE TRIGGER logical_index_app_meta_insert AFTER INSERT ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.key LIKE 'index.%' THEN COALESCE(octet_length(NEW.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_app_meta_delete AFTER DELETE ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(CASE WHEN OLD.key LIKE 'index.%' THEN COALESCE(octet_length(OLD.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_app_meta_update AFTER UPDATE OF key,value ON app_meta BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(CASE WHEN NEW.key LIKE 'index.%' THEN COALESCE(octet_length(NEW.value),0) ELSE 0 END)-(CASE WHEN OLD.key LIKE 'index.%' THEN COALESCE(octet_length(OLD.value),0) ELSE 0 END),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_embedding_chunk_insert AFTER INSERT ON embedding_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE((SELECT s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END) FROM index_space s WHERE s.id=NEW.space_id),0)),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_embedding_chunk_delete AFTER DELETE ON embedding_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+-(COALESCE((SELECT s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END) FROM index_space s WHERE s.id=OLD.space_id),0)),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_embedding_chunk_update AFTER UPDATE OF space_id ON embedding_chunk BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE((SELECT s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END) FROM index_space s WHERE s.id=NEW.space_id),0))-(COALESCE((SELECT s.dimension*(CASE WHEN s.int8_scale IS NULL THEN 4 ELSE 1 END) FROM index_space s WHERE s.id=OLD.space_id),0)),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_space_insert AFTER INSERT ON index_space BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(SELECT count(*) FROM embedding_chunk c WHERE c.space_id=NEW.id)*NEW.dimension*(CASE WHEN NEW.int8_scale IS NULL THEN 4 ELSE 1 END),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_space_delete AFTER DELETE ON index_space BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes-(SELECT count(*) FROM embedding_chunk c WHERE c.space_id=OLD.id)*OLD.dimension*(CASE WHEN OLD.int8_scale IS NULL THEN 4 ELSE 1 END),revision=revision+1 WHERE category='logical.index';
END;
CREATE TRIGGER logical_index_space_update AFTER UPDATE OF id,dimension ON index_space BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(SELECT count(*) FROM embedding_chunk c WHERE c.space_id=NEW.id)*NEW.dimension*(CASE WHEN NEW.int8_scale IS NULL THEN 4 ELSE 1 END)-(SELECT count(*) FROM embedding_chunk c WHERE c.space_id=OLD.id)*OLD.dimension*(CASE WHEN OLD.int8_scale IS NULL THEN 4 ELSE 1 END),revision=revision+1 WHERE category='logical.index';
END;
INSERT INTO schema_migration(version,name) VALUES(22,'0022_logical_usage_counters');
PRAGMA user_version=22;

-- Activity lookups: exact membership and bounded matching counts.
CREATE INDEX activity_attempt_turn ON model_attempt(turn_id);
CREATE INDEX activity_turn_run ON turn(run_id,created_at,id);
CREATE INDEX activity_turn_run_state ON turn(run_id,state);
CREATE INDEX activity_group_turn_state ON tool_group(turn_id,state);
CREATE INDEX activity_shell_spawned_turn ON shell_execution(turn_id) WHERE CASE WHEN json_valid(shell_json) THEN json_extract(shell_json,'$.spawned')=1 ELSE 1 END;
CREATE INDEX activity_shell_uncollected_owner ON shell_execution(owner_run_id) WHERE state IN ('exited','failed','stopped') AND output_complete=0;
INSERT INTO schema_migration(version,name) VALUES(23,'0023_activity_bounded');
PRAGMA user_version=23;

-- Revisit is an ordinary held message (#187): count completion deliveries per Run.
CREATE INDEX receipt_run_completion ON receipt(run_id) WHERE json_extract(result_json,'$.deliver')='complete';
INSERT INTO schema_migration(version,name) VALUES(24,'0024_revisit_messages');
PRAGMA user_version=24;

-- Execution links seek groups by saved attempt without scanning other groups.
CREATE INDEX history_tool_group_attempt ON tool_group(attempt_id);
INSERT INTO schema_migration(version,name) VALUES(25,'0025_history_attempt_index');
PRAGMA user_version=25;

-- Bounded pending reply lookup (#194).
CREATE INDEX receipt_reply_pending ON receipt(target_thread_id)
  WHERE json_extract(result_json,'$.reply.state')='pending';
INSERT INTO schema_migration(version,name) VALUES(26,'0026_reply_expected');
PRAGMA user_version=26;

-- Seek interrupted jobs during bounded startup recovery (#172).
CREATE INDEX jobs_running_recovery ON embedding_job(id) WHERE state='running';
INSERT INTO schema_migration(version,name) VALUES(27,'0027_index_recovery');
PRAGMA user_version=27;


CREATE TABLE tool_group_recovery_candidate(
 group_id TEXT PRIMARY KEY NOT NULL
);

CREATE TRIGGER tool_group_recovery_group_insert AFTER INSERT ON tool_group BEGIN
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT NEW.id WHERE NEW.state<>'completed';
END;
CREATE TRIGGER tool_group_recovery_group_update AFTER UPDATE OF id,state ON tool_group BEGIN
 DELETE FROM tool_group_recovery_candidate WHERE group_id=OLD.id;
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT NEW.id WHERE NEW.state<>'completed'
 OR EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=NEW.id AND
   (c.state IN ('pending','running') OR NOT EXISTS(
     SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)));
END;
CREATE TRIGGER tool_group_recovery_group_delete AFTER DELETE ON tool_group BEGIN
 DELETE FROM tool_group_recovery_candidate WHERE group_id=OLD.id;
END;

CREATE TRIGGER tool_group_recovery_call_insert AFTER INSERT ON tool_call BEGIN
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT g.id FROM tool_group g WHERE g.id=NEW.group_id AND
 (g.state<>'completed' OR NEW.state IN ('pending','running') OR NOT EXISTS(
   SELECT 1 FROM tool_result r WHERE r.group_id=NEW.group_id AND r.call_id=NEW.call_id));
END;
CREATE TRIGGER tool_group_recovery_call_update AFTER UPDATE OF group_id,call_id,state ON tool_call BEGIN
 DELETE FROM tool_group_recovery_candidate WHERE group_id=OLD.group_id AND NOT EXISTS(
  SELECT 1 FROM tool_group g WHERE g.id=OLD.group_id AND (g.state<>'completed' OR EXISTS(
   SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
    (c.state IN ('pending','running') OR NOT EXISTS(
      SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)))));
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT g.id FROM tool_group g WHERE g.id=NEW.group_id AND
 (g.state<>'completed' OR EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
   (c.state IN ('pending','running') OR NOT EXISTS(
     SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id))));
END;
CREATE TRIGGER tool_group_recovery_call_delete AFTER DELETE ON tool_call BEGIN
 DELETE FROM tool_group_recovery_candidate WHERE group_id=OLD.group_id AND NOT EXISTS(
  SELECT 1 FROM tool_group g WHERE g.id=OLD.group_id AND (g.state<>'completed' OR EXISTS(
   SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
    (c.state IN ('pending','running') OR NOT EXISTS(
      SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)))));
END;

CREATE TRIGGER tool_group_recovery_result_insert AFTER INSERT ON tool_result BEGIN
 DELETE FROM tool_group_recovery_candidate WHERE group_id=NEW.group_id AND NOT EXISTS(
  SELECT 1 FROM tool_group g WHERE g.id=NEW.group_id AND (g.state<>'completed' OR EXISTS(
   SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
    (c.state IN ('pending','running') OR NOT EXISTS(
      SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)))));
END;
CREATE TRIGGER tool_group_recovery_result_update AFTER UPDATE OF group_id,call_id ON tool_result BEGIN
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT g.id FROM tool_group g WHERE g.id=OLD.group_id AND
 (g.state<>'completed' OR EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
   (c.state IN ('pending','running') OR NOT EXISTS(
     SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id))));
 DELETE FROM tool_group_recovery_candidate WHERE group_id=OLD.group_id AND NOT EXISTS(
  SELECT 1 FROM tool_group g WHERE g.id=OLD.group_id AND (g.state<>'completed' OR EXISTS(
   SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
    (c.state IN ('pending','running') OR NOT EXISTS(
      SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)))));
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT g.id FROM tool_group g WHERE g.id=NEW.group_id AND
 (g.state<>'completed' OR EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
   (c.state IN ('pending','running') OR NOT EXISTS(
     SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id))));
 DELETE FROM tool_group_recovery_candidate WHERE group_id=NEW.group_id AND NOT EXISTS(
  SELECT 1 FROM tool_group g WHERE g.id=NEW.group_id AND (g.state<>'completed' OR EXISTS(
   SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
    (c.state IN ('pending','running') OR NOT EXISTS(
      SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)))));
END;
CREATE TRIGGER tool_group_recovery_result_delete AFTER DELETE ON tool_result BEGIN
 INSERT OR IGNORE INTO tool_group_recovery_candidate(group_id)
 SELECT g.id FROM tool_group g WHERE g.id=OLD.group_id AND
 (g.state<>'completed' OR EXISTS(SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
   (c.state IN ('pending','running') OR NOT EXISTS(
     SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id))));
END;

INSERT INTO tool_group_recovery_candidate(group_id)
SELECT g.id FROM tool_group g WHERE g.state<>'completed' OR EXISTS(
 SELECT 1 FROM tool_call c WHERE c.group_id=g.id AND
 (c.state IN ('pending','running') OR NOT EXISTS(
  SELECT 1 FROM tool_result r WHERE r.group_id=c.group_id AND r.call_id=c.call_id)));
INSERT INTO schema_migration(version,name) VALUES(28,'0028_tool_group_recovery_candidates');
PRAGMA user_version=28;

-- Startup recovery probes only the states eligible for interruption.
CREATE INDEX model_attempt_active_recovery ON model_attempt(state) WHERE state IN ('preparing','inflight');
INSERT INTO schema_migration(version,name) VALUES(29,'0029_active_attempt_recovery_index');
INSERT INTO schema_migration(version,name) VALUES(30,'0030_thread_auto_compact_at');
INSERT INTO schema_migration(version,name) VALUES(31,'0031_thread_summary_parameters');
INSERT INTO schema_migration(version,name) VALUES(32,'0032_thread_archive');
INSERT INTO schema_migration(version,name) VALUES(33,'0033_index_int8_scale');
INSERT INTO schema_migration(version,name) VALUES(34,'0034_thread_tags');
PRAGMA user_version=34;
-- Bounded reclaim resumes from rows that remain, not an additional cursor table.
CREATE INDEX IF NOT EXISTS index_reclaim_state ON index_space(state,id);
CREATE INDEX IF NOT EXISTS index_reclaim_group_value ON app_meta(value,key) WHERE key>='index.group.' AND key<'index.group/';
INSERT INTO schema_migration(version,name) VALUES(35,'0035_index_reclaim_lookup');
PRAGMA user_version=35;
INSERT INTO schema_migration(version,name) VALUES(36,'0036_spill_tool_metadata');
PRAGMA user_version=36;

INSERT INTO schema_migration(version,name) VALUES(37,'0037_thread_branch_kind');
PRAGMA user_version=37;

-- Indexed cross-Thread enumeration of only human-directed pending replies.
CREATE INDEX receipt_human_reply_pending ON receipt(target_thread_id,created_at)
  WHERE json_extract(result_json,'$.reply.state')='pending'
    AND json_extract(result_json,'$.to_human')=1;
INSERT INTO schema_migration(version,name) VALUES(38,'0038_human_reply_pending');
PRAGMA user_version=38;

CREATE INDEX receipt_reply_run_pending ON receipt(run_id,state) WHERE json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.to_human') IS NOT 1;
INSERT INTO schema_migration(version,name) VALUES(39,'0039_independent_runs');

PRAGMA user_version=39;

-- Retained from migration 40: existing Thread owners are never replaced by conflict insert.
CREATE TRIGGER IF NOT EXISTS selection_thread_conflict BEFORE INSERT ON thread
WHEN EXISTS(SELECT 1 FROM thread WHERE id=NEW.id)
BEGIN SELECT RAISE(ABORT,'thread conflict insert is not supported'); END;

INSERT INTO schema_migration(version,name) VALUES(40,'0040_selection_nonappend_generation');
PRAGMA user_version=40;

CREATE INDEX receipt_reply_node_lookup ON receipt(
 (CASE WHEN json_valid(result_json) THEN
    CASE WHEN json_type(result_json,'$.reply.node_id')='text'
      THEN json_extract(result_json,'$.reply.node_id') END
  END),
 target_thread_id
);

INSERT INTO schema_migration(version,name) VALUES(41,'0041_receipt_reply_node_lookup');
PRAGMA user_version=41;

ALTER TABLE event ADD COLUMN semantic_json TEXT;
ALTER TABLE node ADD COLUMN notification_event_id TEXT REFERENCES event(id) ON DELETE NO ACTION;
CREATE INDEX node_notification_event ON node(notification_event_id) WHERE notification_event_id IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(42,'0042_notification_semantic_descriptor');
PRAGMA user_version=42;

ALTER TABLE thread ADD COLUMN auto_compact_target_percent INTEGER CHECK(auto_compact_target_percent IS NULL OR (typeof(auto_compact_target_percent)='integer' AND auto_compact_target_percent BETWEEN 1 AND 100));
ALTER TABLE thread ADD COLUMN summary_max_chars INTEGER CHECK(summary_max_chars IS NULL OR (typeof(summary_max_chars)='integer' AND summary_max_chars BETWEEN 1 AND 9223372036854775807));
INSERT INTO schema_migration(version,name) VALUES(43,'0043_thread_single_summary_settings');
ALTER TABLE thread ADD COLUMN max_tokens INTEGER CHECK(max_tokens IS NULL OR (typeof(max_tokens)='integer' AND max_tokens>=1));
INSERT INTO schema_migration(version,name) VALUES(44,'0044_thread_max_tokens');
ALTER TABLE thread ADD COLUMN spill_override INTEGER CHECK(spill_override IS NULL OR (typeof(spill_override)='integer' AND spill_override IN (0,1)));
INSERT INTO schema_migration(version,name) VALUES(45,'0045_thread_spill_override');
INSERT INTO schema_migration(version,name) VALUES(46,'0046_scope_identity_v2');
PRAGMA user_version=46;
INSERT INTO schema_migration(version,name) VALUES(47,'0047_drop_selection_nonappend_generation');
PRAGMA user_version=47;

INSERT INTO schema_migration(version,name) VALUES(48,'0048_human_question_path_admission');
INSERT INTO schema_migration(version,name) VALUES(49,'0049_generated_summary_user_role');
INSERT INTO schema_migration(version,name) VALUES(50,'0050_attachment_page_order');
INSERT INTO schema_migration(version,name) VALUES(51,'0051_thread_schedule');
INSERT INTO schema_migration(version,name) VALUES(52,'0052_unified_model_attempt');
PRAGMA user_version=52;
CREATE INDEX shell_detached_started_readback ON shell_execution(detached_thread_id,(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')-(CASE WHEN lower(substr(started_at,-1))='z' THEN 0 ELSE (CASE WHEN substr(started_at,-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr(started_at,-5,2) AS INTEGER)*3600+CAST(substr(started_at,-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END),(CASE WHEN instr(started_at,char(0))=0 AND CAST(substr(started_at,12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END)||'Z')=upper(substr(started_at,1,17)||CASE WHEN substr(started_at,18,2)='60' THEN '59' ELSE substr(started_at,18,2) END) AND (CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE substr(started_at,-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr(started_at,-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr(started_at,20,1)='.' THEN length(substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))>0 AND substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length(started_at)=19+(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr(started_at,20,1)='.' THEN CAST(substr((substr(started_at,21,length(started_at)-20-(CASE WHEN lower(substr(started_at,-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr(started_at,18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END),id);
INSERT INTO schema_migration(version,name) VALUES(53,'0053_retired_schedule_shells');
PRAGMA user_version=53;

ALTER TABLE thread ADD COLUMN created_at TEXT;
CREATE INDEX threads_created ON thread((archived_at IS NOT NULL),created_at DESC,id DESC) WHERE deleted_at IS NULL;
INSERT INTO schema_migration(version,name) VALUES(54,'0054_thread_created_at');
PRAGMA user_version=54;

CREATE TABLE automatic_compaction (
 attempt_id TEXT PRIMARY KEY NOT NULL REFERENCES model_attempt(id) ON DELETE CASCADE,
 turn_id TEXT NOT NULL REFERENCES turn(id) ON DELETE CASCADE,
 attempt_started_at TEXT NOT NULL,
 token TEXT,
 reason TEXT,
 trigger_json TEXT,
 closed_spill TEXT,
 active_spill TEXT,
 closed_summary TEXT,
 active_summary TEXT,
 failure_json TEXT,
 outcome TEXT,
 result_json TEXT,
 ended_at TEXT
);
CREATE INDEX automatic_compaction_turn ON automatic_compaction(turn_id,attempt_started_at,attempt_id);
CREATE TRIGGER logical_history_automatic_compaction_insert AFTER INSERT ON automatic_compaction BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(COALESCE(octet_length(NEW.token),0)+COALESCE(octet_length(NEW.reason),0)+COALESCE(octet_length(NEW.trigger_json),0)+COALESCE(octet_length(NEW.closed_spill),0)+COALESCE(octet_length(NEW.active_spill),0)+COALESCE(octet_length(NEW.closed_summary),0)+COALESCE(octet_length(NEW.active_summary),0)+COALESCE(octet_length(NEW.failure_json),0)+COALESCE(octet_length(NEW.outcome),0)+COALESCE(octet_length(NEW.result_json),0)+COALESCE(octet_length(NEW.ended_at),0)),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_automatic_compaction_delete AFTER DELETE ON automatic_compaction BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+(-(COALESCE(octet_length(OLD.token),0)+COALESCE(octet_length(OLD.reason),0)+COALESCE(octet_length(OLD.trigger_json),0)+COALESCE(octet_length(OLD.closed_spill),0)+COALESCE(octet_length(OLD.active_spill),0)+COALESCE(octet_length(OLD.closed_summary),0)+COALESCE(octet_length(OLD.active_summary),0)+COALESCE(octet_length(OLD.failure_json),0)+COALESCE(octet_length(OLD.outcome),0)+COALESCE(octet_length(OLD.result_json),0)+COALESCE(octet_length(OLD.ended_at),0))),revision=revision+1 WHERE category='logical.history';
END;
CREATE TRIGGER logical_history_automatic_compaction_update AFTER UPDATE ON automatic_compaction BEGIN
 UPDATE quota_counter SET logical_bytes=logical_bytes+((COALESCE(octet_length(NEW.token),0)+COALESCE(octet_length(NEW.reason),0)+COALESCE(octet_length(NEW.trigger_json),0)+COALESCE(octet_length(NEW.closed_spill),0)+COALESCE(octet_length(NEW.active_spill),0)+COALESCE(octet_length(NEW.closed_summary),0)+COALESCE(octet_length(NEW.active_summary),0)+COALESCE(octet_length(NEW.failure_json),0)+COALESCE(octet_length(NEW.outcome),0)+COALESCE(octet_length(NEW.result_json),0)+COALESCE(octet_length(NEW.ended_at),0))-(COALESCE(octet_length(OLD.token),0)+COALESCE(octet_length(OLD.reason),0)+COALESCE(octet_length(OLD.trigger_json),0)+COALESCE(octet_length(OLD.closed_spill),0)+COALESCE(octet_length(OLD.active_spill),0)+COALESCE(octet_length(OLD.closed_summary),0)+COALESCE(octet_length(OLD.active_summary),0)+COALESCE(octet_length(OLD.failure_json),0)+COALESCE(octet_length(OLD.outcome),0)+COALESCE(octet_length(OLD.result_json),0)+COALESCE(octet_length(OLD.ended_at),0))),revision=revision+1 WHERE category='logical.history';
END;
INSERT INTO schema_migration(version,name) VALUES(55,'0055_automatic_compaction');
PRAGMA user_version=55;

CREATE INDEX receipt_named_reply_pending ON receipt(json_extract(result_json,'$.ask_name'),target_thread_id,created_at)
 WHERE json_extract(result_json,'$.reply.state')='pending';
CREATE INDEX receipt_pending_by_time ON receipt(created_at,id)
 WHERE json_extract(result_json,'$.reply.state')='pending';
CREATE INDEX receipt_pending_owed ON receipt(target_thread_id,created_at,id)
 WHERE json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.ask_name') IS NULL;
CREATE INDEX receipt_pending_asked ON receipt(json_extract(sender_json,'$.thread_id'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state')='pending' AND json_extract(sender_json,'$.kind')='model';
CREATE INDEX receipt_pending_to ON receipt(json_extract(result_json,'$.ask_name'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state')='pending';
INSERT INTO schema_migration(version,name) VALUES(56,'0056_directional_reply_pending');
PRAGMA user_version=56;

ALTER TABLE node ADD COLUMN output_limit_attempt_id TEXT REFERENCES model_attempt(id);
INSERT INTO schema_migration(version,name) VALUES(57,'0057_answer_output_limit');
PRAGMA user_version=57;

ALTER TABLE node ADD COLUMN import_origin_json TEXT;
INSERT INTO schema_migration(version,name) VALUES(58,'0058_thread_import_origin');
PRAGMA user_version=58;
PRAGMA user_version=58;

CREATE TABLE artifact (
 id TEXT PRIMARY KEY NOT NULL,
 thread_id TEXT NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
 created_at TEXT NOT NULL,
 updated_at TEXT NOT NULL
);
CREATE INDEX artifact_thread_page ON artifact(thread_id,updated_at DESC,id);
CREATE TABLE artifact_version (
 artifact_id TEXT NOT NULL REFERENCES artifact(id) ON DELETE CASCADE,
 version INTEGER NOT NULL CHECK(version>=1),
 uri TEXT NOT NULL CHECK(length(CAST(uri AS BLOB)) BETWEEN 1 AND 2048),
 title TEXT NOT NULL CHECK(length(CAST(title AS BLOB)) BETWEEN 1 AND 256),
 mime TEXT CHECK(length(CAST(mime AS BLOB))<=128),
 created_at TEXT NOT NULL,
 PRIMARY KEY(artifact_id,version)
) WITHOUT ROWID;
INSERT INTO schema_migration(version,name) VALUES(59,'0059_thread_artifacts');
PRAGMA user_version=59;

-- SQLite ADD COLUMN with CHECK also checks legacy columns. The new default is
-- always valid; leave pre-existing corruption for the unchanged startup quick_check.
PRAGMA ignore_check_constraints=ON;
ALTER TABLE operation_receipt ADD COLUMN lane TEXT NOT NULL DEFAULT 'normal' CHECK(lane IN ('normal','wait'));
PRAGMA ignore_check_constraints=OFF;
INSERT INTO schema_migration(version,name) VALUES(60,'0060_operation_receipt_lane');
PRAGMA user_version=60;

INSERT INTO schema_migration(version,name) VALUES(61,'0061_schedule_service_kind');
PRAGMA user_version=61;
ALTER TABLE run ADD COLUMN instruction_warnings_json TEXT;
INSERT INTO schema_migration(version,name) VALUES(62,'0062_instruction_warnings');
PRAGMA user_version=62;

CREATE INDEX receipt_other_reply_pending ON receipt(target_thread_id)
 WHERE json_extract(result_json,'$.reply.state')='pending'
   AND COALESCE(json_extract(result_json,'$.to_human'),0)<>1;
CREATE INDEX threads_updated_seek ON thread(updated_at DESC,id DESC) WHERE deleted_at IS NULL;

INSERT INTO schema_migration(version,name) VALUES(63,'0063_thread_reply_summary');
PRAGMA user_version=63;

CREATE INDEX threads_visible_cwd_updated ON thread(cwd,updated_at DESC,id DESC) WHERE deleted_at IS NULL AND archived_at IS NULL;
CREATE INDEX threads_archived_cwd_updated ON thread(cwd,updated_at DESC,id DESC) WHERE deleted_at IS NULL AND archived_at IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(64,'0064_thread_cwd_partitions');
PRAGMA user_version=64;

ALTER TABLE run ADD COLUMN max_model_requests INTEGER CHECK(max_model_requests > 0);
ALTER TABLE run ADD COLUMN model_requests_used INTEGER NOT NULL DEFAULT 0 CHECK(model_requests_used >= 0 AND (max_model_requests IS NULL OR model_requests_used <= max_model_requests));
INSERT INTO schema_migration(version,name) VALUES(65,'0065_run_request_ceiling');
PRAGMA user_version=65;
ALTER TABLE run ADD COLUMN stop_settlement_failure TEXT CHECK(stop_settlement_failure IS NULL OR (state = 'stopping' AND stop_settlement_failure IN ('storage', 'invariant')));
INSERT INTO schema_migration(version,name) VALUES(66,'0066_run_stop_settlement_failure');
PRAGMA user_version=66;
-- Reply duties are open while pending or awaiting_own_ask (#433). Open-duty reads
-- stay on state-qualified indexes covering both open states; Run-end settlement
-- seeks a pending duty by its owner Run, which a reopened duty saves in
-- reply.owner_run_id without changing its delivery run_id.
DROP INDEX receipt_reply_pending;
CREATE INDEX receipt_reply_pending ON receipt(target_thread_id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask');
DROP INDEX receipt_other_reply_pending;
CREATE INDEX receipt_other_reply_pending ON receipt(target_thread_id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask')
   AND COALESCE(json_extract(result_json,'$.to_human'),0)<>1;
DROP INDEX receipt_pending_by_time;
CREATE INDEX receipt_pending_by_time ON receipt(created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask');
DROP INDEX receipt_pending_owed;
CREATE INDEX receipt_pending_owed ON receipt(target_thread_id,created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask') AND json_extract(result_json,'$.ask_name') IS NULL;
DROP INDEX receipt_pending_asked;
CREATE INDEX receipt_pending_asked ON receipt(json_extract(sender_json,'$.thread_id'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask') AND json_extract(sender_json,'$.kind')='model';
DROP INDEX receipt_pending_to;
CREATE INDEX receipt_pending_to ON receipt(json_extract(result_json,'$.ask_name'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('pending','awaiting_own_ask');
DROP INDEX receipt_reply_run_pending;
CREATE INDEX receipt_reply_owner_pending ON receipt(IIF(json_extract(result_json,'$.reply.reopened_after') IS NULL,run_id,json_extract(result_json,'$.reply.owner_run_id')),state)
 WHERE json_extract(result_json,'$.reply.state')='pending' AND json_extract(result_json,'$.to_human') IS NOT 1;
CREATE INDEX reply_outcome_unadmitted ON event(target_thread_id)
 WHERE kind='reply_outcome' AND target_run_id IS NULL;
INSERT INTO schema_migration(version,name) VALUES(67,'0067_open_reply_duties');
PRAGMA user_version=67;
-- A timed schedule's opt-in owner notices (#449): a JSON array of notice kinds,
-- empty by default. `skipped` sends one message per skipped occurrence.
ALTER TABLE schedule ADD COLUMN notify_json TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(notify_json) AND json_type(notify_json)='array');
INSERT INTO schema_migration(version,name) VALUES(68,'0068_schedule_notify');
PRAGMA user_version=68;
-- Turns share an unchanged instruction snapshot (#450). History GC deletes a
-- snapshot no Turn references; this index makes that check, and the foreign-key
-- check of the delete, a seek instead of a scan of every Turn.
CREATE INDEX turns_by_instruction_snapshot ON turn(instruction_snapshot_id);
INSERT INTO schema_migration(version,name) VALUES(69,'0069_instruction_snapshot_turns');
PRAGMA user_version=69;
ALTER TABLE artifact ADD COLUMN current_scheme TEXT;

-- Match artifact add/update. Check the original URI before text substr can stop at NUL.
UPDATE artifact AS a SET current_scheme = (
    SELECT CASE
        WHEN instr(uri, ':') > 1
            AND substr(uri, 1, 1) GLOB '[A-Za-z]'
            AND substr(uri, 1, instr(uri, ':') - 1) NOT GLOB '*[^A-Za-z0-9+.-]*'
            AND (instr(uri, char(0)) = 0 OR instr(uri, char(0)) > instr(uri, ':'))
        THEN lower(substr(uri, 1, instr(uri, ':') - 1))
        END
    FROM artifact_version
    WHERE artifact_id = a.id
    ORDER BY version DESC LIMIT 1
);
CREATE INDEX artifact_scheme_page ON artifact(current_scheme,updated_at DESC,id);

INSERT INTO schema_migration(version,name) VALUES(70,'0070_artifact_current_scheme');
PRAGMA user_version=70;
-- Optional exact names belong to one Thread's services (#462).
ALTER TABLE schedule ADD COLUMN name TEXT CHECK(name IS NULL OR kind='service');
CREATE UNIQUE INDEX service_thread_name ON schedule(thread_id,name) WHERE name IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(71,'0071_service_name');
PRAGMA user_version=71;

ALTER TABLE attachment_send ADD COLUMN omission_reason TEXT CHECK(omission_reason IN ('attachment_changed','attachment_unavailable'));
UPDATE attachment_send AS sent
SET omission_reason='attachment_unavailable'
WHERE sent.state='unavailable' AND EXISTS (
    SELECT 1 FROM model_attempt AS attempt
    WHERE attempt.id=sent.attempt_id
      AND json_extract(attempt.input_manifest_json,'$.adoption.outcome')='adopted'
);
INSERT INTO schema_migration(version,name) VALUES(72,'0072_attachment_omission');
PRAGMA user_version=72;
-- Exact accepted Turn input, in delivery order (rowid breaks timestamp ties).
CREATE INDEX receipt_accepted_turn ON receipt(turn_id,created_at) WHERE state='accepted';
INSERT INTO schema_migration(version,name) VALUES(73,'0073_accepted_receipt_turn');
PRAGMA user_version=73;
-- Equality on all three keys permits a reverse walk of the implicit rowid tie-breaker.
CREATE INDEX attempts_latest_adopted ON model_attempt(thread_id,profile_id,model_id)
 WHERE kind='conversation' AND state='completed' AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted';
INSERT INTO schema_migration(version,name) VALUES(74,'0074_latest_adopted_attempt');
PRAGMA user_version=74;
-- History owns the replay-prefix revision. Tail append preserves the prefix;
-- every edit invalidates it in the same transaction, including shared nodes.
ALTER TABLE thread ADD COLUMN replay_path_revision INTEGER NOT NULL DEFAULT 0
 CHECK(typeof(replay_path_revision)='integer' AND replay_path_revision>=0);
CREATE TRIGGER replay_path_insert BEFORE INSERT ON thread_path
WHEN NEW.ordinal != COALESCE((SELECT max(ordinal)+1 FROM thread_path WHERE thread_id=NEW.thread_id),0)
 OR EXISTS(SELECT 1 FROM thread_path WHERE thread_id=NEW.thread_id AND node_id=NEW.node_id)
BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id=NEW.thread_id;
END;
CREATE TRIGGER replay_path_remove AFTER DELETE ON thread_path BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id=OLD.thread_id;
END;
CREATE TRIGGER replay_path_edit AFTER UPDATE OF thread_id,ordinal,node_id ON thread_path BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id IN (OLD.thread_id,NEW.thread_id);
END;
CREATE TRIGGER replay_node_edit AFTER UPDATE OF payload_json,payload_revision,deleted_reason,kind,import_origin_json,turn_id ON node
WHEN OLD.payload_revision IS NOT NEW.payload_revision OR OLD.deleted_reason IS NOT NEW.deleted_reason
 OR OLD.kind IS NOT NEW.kind OR (OLD.import_origin_json IS NULL) != (NEW.import_origin_json IS NULL)
 OR OLD.turn_id IS NOT NEW.turn_id OR OLD.payload_json IS NOT NEW.payload_json
BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1
 WHERE id IN (SELECT thread_id FROM thread_path WHERE node_id=NEW.id);
END;
CREATE TRIGGER replay_replacement_state AFTER UPDATE OF state,output_node_id ON replacement
WHEN OLD.state IS NOT NEW.state OR OLD.output_node_id IS NOT NEW.output_node_id
BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1
 WHERE id IN (SELECT thread_id FROM thread_path WHERE node_id IN (OLD.output_node_id,NEW.output_node_id));
END;
CREATE TRIGGER replay_replacement_add AFTER INSERT ON thread_replacement BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id=NEW.thread_id;
END;
CREATE TRIGGER replay_replacement_remove AFTER DELETE ON thread_replacement BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id=OLD.thread_id;
END;
CREATE TRIGGER replay_replacement_edit AFTER UPDATE OF thread_id,replacement_id ON thread_replacement BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1 WHERE id IN (OLD.thread_id,NEW.thread_id);
END;
-- Preamble inputs belong to the receipt, not the immutable message body.
-- Exclude delivery-only JSON patches and non-admitted receipts.
CREATE TRIGGER replay_receipt_add AFTER INSERT ON receipt WHEN NEW.path_admission='admitted' BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1
 WHERE id IN (SELECT thread_id FROM thread_path WHERE node_id=NEW.message_node_id);
END;
CREATE TRIGGER replay_receipt_remove AFTER DELETE ON receipt WHEN OLD.path_admission='admitted' BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1
 WHERE id IN (SELECT thread_id FROM thread_path WHERE node_id=OLD.message_node_id);
END;
CREATE TRIGGER replay_receipt_edit AFTER UPDATE OF message_node_id,target_thread_id,path_admission,sender_json,result_json ON receipt
WHEN (OLD.path_admission='admitted' OR NEW.path_admission='admitted') AND (
 OLD.path_admission IS NOT NEW.path_admission OR OLD.sender_json IS NOT NEW.sender_json
 OR OLD.message_node_id IS NOT NEW.message_node_id OR OLD.target_thread_id IS NOT NEW.target_thread_id
 OR json_extract(OLD.result_json,'$.expect_reply') IS NOT json_extract(NEW.result_json,'$.expect_reply')
 OR json_type(OLD.result_json,'$.reply_to') IS NOT json_type(NEW.result_json,'$.reply_to')
 OR json_extract(OLD.result_json,'$.reply_to') IS NOT json_extract(NEW.result_json,'$.reply_to')
 OR json_extract(OLD.result_json,'$.to_human') IS NOT json_extract(NEW.result_json,'$.to_human'))
BEGIN
 UPDATE thread SET replay_path_revision=replay_path_revision+1
 WHERE id IN (SELECT thread_id FROM thread_path WHERE node_id IN (OLD.message_node_id,NEW.message_node_id));
END;
INSERT INTO schema_migration(version,name) VALUES(75,'0075_replay_path_revision');
PRAGMA user_version=75;
CREATE TABLE history_reasoning_keep(
 thread_id TEXT NOT NULL REFERENCES thread(id), epoch INTEGER NOT NULL, node_id TEXT NOT NULL,
 PRIMARY KEY(thread_id,epoch,node_id)) WITHOUT ROWID;
INSERT OR IGNORE INTO history_reasoning_keep(thread_id,epoch,node_id)
 SELECT t.id,t.reasoning_epoch,j.value FROM app_meta m
 JOIN thread t ON m.key='reasoning.keep.'||t.id
 CROSS JOIN json_each(CASE WHEN json_valid(m.value) THEN m.value ELSE '{}' END,'$.nodes') j
 WHERE j.type='text' AND json_type(CASE WHEN json_valid(m.value) THEN m.value ELSE '{}' END,'$.nodes')='array'
 AND json_type(CASE WHEN json_valid(m.value) THEN m.value ELSE '{}' END,'$.epoch')='integer'
 AND json_extract(CASE WHEN json_valid(m.value) THEN m.value ELSE '{}' END,'$.epoch')=t.reasoning_epoch;
DELETE FROM app_meta WHERE key GLOB 'reasoning.keep.*';
INSERT INTO schema_migration(version,name) VALUES(76,'0076_history_reasoning_keep');
PRAGMA user_version=76;
-- The replacement owner maintains the creation key alongside membership.
ALTER TABLE thread_replacement ADD COLUMN replacement_created_at TEXT;
UPDATE thread_replacement SET replacement_created_at=(SELECT created_at FROM replacement WHERE id=thread_replacement.replacement_id);
CREATE INDEX thread_replacement_created ON thread_replacement(thread_id,replacement_created_at);
CREATE TRIGGER thread_replacement_created_insert AFTER INSERT ON thread_replacement BEGIN
 UPDATE thread_replacement SET replacement_created_at=(SELECT created_at FROM replacement WHERE id=NEW.replacement_id)
 WHERE thread_id=NEW.thread_id AND replacement_id=NEW.replacement_id;
END;
INSERT INTO schema_migration(version,name) VALUES(77,'0077_ordered_thread_replacement');
PRAGMA user_version=77;

CREATE TABLE context_command (
 id INTEGER PRIMARY KEY,
 thread_id TEXT NOT NULL REFERENCES thread(id) ON DELETE CASCADE,
 name TEXT NOT NULL,
 command TEXT NOT NULL,
 timeout_ms INTEGER NOT NULL CHECK(timeout_ms BETWEEN 1 AND 4294967295),
 UNIQUE(thread_id,name)
);
CREATE INDEX context_command_order ON context_command(thread_id,id);
INSERT INTO schema_migration(version,name) VALUES(78,'0078_context_command');
PRAGMA user_version=78;

ALTER TABLE shell_execution ADD COLUMN raw_tombstone TEXT;
CREATE INDEX shell_raw_deleting ON shell_execution(id)
WHERE CASE WHEN json_valid(raw_tombstone) THEN json_extract(raw_tombstone,'$.state') END='deleting';
INSERT INTO schema_migration(version,name) VALUES(79,'0079_raw_markers_column');
PRAGMA user_version=79;
CREATE INDEX usage_attempt_time ON model_attempt((CASE WHEN instr(started_at,char(0))=0 AND length(started_at)<=64 AND substr(started_at,-6)='+00:00' THEN printf('%012lld%010d', (CASE WHEN instr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),char(0))=0 AND CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2) END)||'Z','+0 seconds')=upper(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2) END) AND (CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),20,1)='.' THEN length(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),21,length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END)))>0 AND substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),21,length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))=19+(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2) END)||'Z')-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 0 ELSE (CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-5,2) AS INTEGER)*3600+CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END)+100000000000, (CASE WHEN instr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),char(0))=0 AND CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2) END)||'Z','+0 seconds')=upper(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2) END) AND (CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),20,1)='.' THEN length(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),21,length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END)))>0 AND substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),21,length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))=19+(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),20,1)='.' THEN CAST(substr((substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),21,length((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr((CASE WHEN length(started_at)>19 THEN (CASE WHEN substr(started_at,11,1) IN ('T','t',' ') THEN substr(started_at,1,10)||'T'||substr(started_at,12,length(started_at)-17)||replace(substr(started_at,-6,1),char(8722),'-')||substr(started_at,-5) END) END),18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END)) END)) WHERE kind='conversation';
CREATE INDEX usage_summary_time ON model_attempt((CASE WHEN instr(json_extract(input_manifest_json,'$.summary.started_at'),char(0))=0 THEN printf('%012lld%010d', (CASE WHEN instr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),char(0))=0 AND CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2) END)||'Z','+0 seconds')=upper(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2) END) AND (CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),20,1)='.' THEN length(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),21,length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END)))>0 AND substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),21,length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))=19+(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END) END) THEN unixepoch(upper(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2) END)||'Z')-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 0 ELSE (CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-6,1)='-' THEN -1 ELSE 1 END)*(CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-5,2) AS INTEGER)*3600+CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-2) AS INTEGER)*60) END) ELSE -9223372036854775808 END)+100000000000, (CASE WHEN instr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),char(0))=0 AND CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),12,2) AS INTEGER)<=23 AND strftime('%Y-%m-%dT%H:%M:%S',upper(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2) END)||'Z','+0 seconds')=upper(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),1,17)||CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN '59' ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2) END) AND (CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-6) GLOB '[+-][0-2][0-9]:[0-5][0-9]' AND CAST(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-5,2) AS INTEGER)<=23 END) AND (CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),20,1)='.' THEN length(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),21,length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END)))>0 AND substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),21,length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END)) NOT GLOB '*[^0-9]*' ELSE length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))=19+(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END) END) THEN (CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),20,1)='.' THEN CAST(substr((substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),21,length((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END))-20-(CASE WHEN lower(substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),-1))='z' THEN 1 ELSE 6 END)))||'000000000',1,9) AS INTEGER) ELSE 0 END)+(CASE WHEN substr((CASE WHEN length(json_extract(input_manifest_json,'$.summary.started_at'))>19 THEN (CASE WHEN substr(json_extract(input_manifest_json,'$.summary.started_at'),11,1) IN ('T','t',' ') THEN substr(json_extract(input_manifest_json,'$.summary.started_at'),1,10)||'T'||substr(json_extract(input_manifest_json,'$.summary.started_at'),12,length(json_extract(input_manifest_json,'$.summary.started_at'))-17)||replace(substr(json_extract(input_manifest_json,'$.summary.started_at'),-6,1),char(8722),'-')||substr(json_extract(input_manifest_json,'$.summary.started_at'),-5) END) END),18,2)='60' THEN 1000000000 ELSE 0 END) ELSE 0 END)) END)) WHERE kind='summary';
INSERT INTO schema_migration(version,name) VALUES(80,'0080_usage_period_seek');
PRAGMA user_version=80;
DROP INDEX artifact_scheme_page;
CREATE INDEX artifact_creation_page ON artifact(created_at DESC,id);
CREATE INDEX artifact_scheme_creation_page ON artifact(current_scheme,created_at DESC,id);
INSERT INTO schema_migration(version,name) VALUES(81,'0081_artifact_creation_page');
PRAGMA user_version=81;

CREATE INDEX receipt_terminal_reply_thread ON receipt(target_thread_id,json_extract(result_json,'$.reply.state'),created_at,id)
 WHERE json_extract(result_json,'$.ask_name') IS NULL
   AND json_extract(result_json,'$.reply.state') IN ('replied','cancelled','ignored');
CREATE INDEX receipt_terminal_reply_name ON receipt(json_extract(result_json,'$.ask_name'),json_extract(result_json,'$.reply.state'),created_at,id)
 WHERE json_extract(result_json,'$.reply.state') IN ('replied','cancelled','ignored');
INSERT INTO schema_migration(version,name) VALUES(82,'0082_message_reply_inbox_seek');
PRAGMA user_version=82;

CREATE INDEX thread_child_page ON thread(parent_thread_id,(archived_at IS NOT NULL),created_at DESC,id DESC)
 WHERE deleted_at IS NULL AND parent_thread_id IS NOT NULL;
INSERT INTO schema_migration(version,name) VALUES(83,'0083_thread_child_page');
PRAGMA user_version=83;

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
CREATE TABLE docs_source (
  position INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  path TEXT NOT NULL
) STRICT;

CREATE TABLE docs_source_move (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  config_path TEXT NOT NULL,
  content_hash TEXT NOT NULL
) STRICT;

INSERT INTO schema_migration(version,name) VALUES(85,'0085_docs_registry');
PRAGMA user_version=85;
ALTER TABLE instruction_layer ADD COLUMN moved_prefix INTEGER NOT NULL DEFAULT 0 CHECK(moved_prefix IN (0,1) AND (moved_prefix=0 OR thread_id IS NULL));
DROP INDEX instruction_layer_order;
CREATE INDEX instruction_layer_order ON instruction_layer(thread_id,moved_prefix DESC,layer_order,id,owner);
CREATE TABLE instruction_move (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  config_path TEXT NOT NULL,
  content_hash TEXT NOT NULL
) STRICT;
INSERT INTO schema_migration(version,name) VALUES(86,'0086_instructions_move');
PRAGMA user_version=86;
CREATE INDEX interruption_capture_headers ON event(target_thread_id, created_at, id)
 WHERE kind='context_changed' AND json_extract(payload_ref_json,'$.kind')='interruption_capture_header';
INSERT INTO schema_migration(version,name) VALUES(87,'0087_interruption_capture_headers');
PRAGMA user_version=87;
ALTER TABLE instruction_layer ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1));
ALTER TABLE thread ADD COLUMN agents_enabled INTEGER NOT NULL DEFAULT 1 CHECK(agents_enabled IN (0,1));
CREATE TABLE launch_instruction_disabled (
 id TEXT PRIMARY KEY NOT NULL
) STRICT;
INSERT INTO schema_migration(version,name) VALUES(88,'0088_layer_enabled');
PRAGMA user_version=88;
CREATE INDEX thread_replacement_reverse ON thread_replacement(replacement_id,thread_id);
INSERT INTO schema_migration(version,name) VALUES(89,'0089_thread_replacement_reverse');
PRAGMA user_version=89;
ALTER TABLE node ADD COLUMN cwd TEXT;
INSERT INTO schema_migration(version,name) VALUES(90,'0090_answer_cwd');
PRAGMA user_version=90;
ALTER TABLE thread ADD COLUMN backend_session TEXT;
INSERT INTO schema_migration(version,name) VALUES(91,'0091_thread_backend_session');
PRAGMA user_version=91;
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
INSERT INTO schema_migration(version,name) VALUES(92,'0092_interrupted_work_indexes');
PRAGMA user_version=92;
ALTER TABLE thread ADD COLUMN detail_revision INTEGER NOT NULL DEFAULT 0
 CHECK(typeof(detail_revision)='integer' AND detail_revision BETWEEN 0 AND 9007199254740991);

INSERT INTO schema_migration(version,name) VALUES(93,'0093_thread_detail_revision');
PRAGMA user_version=93;

INSERT INTO schema_migration(version,name) VALUES(94,'0094_attachment_source_hash');
PRAGMA user_version=94;
-- Saved-time keys as src/status/keys.rs writes them; status reads the columns by name.
-- Each saved time is four chained VIRTUAL columns (text, seconds, nanoseconds, key), so every
-- step is computed once per written row. Only the indexes keep their values.
CREATE INDEX status_attempt_activity ON model_attempt(state,status_activity_key DESC,id);
CREATE INDEX status_attempt_source ON model_attempt(state,status_source_key DESC);
CREATE INDEX status_message_activity ON receipt(state,status_activity_key DESC,message_node_id);
CREATE INDEX status_message_source ON receipt(state,status_source_key DESC);
CREATE INDEX status_run_activity ON run(state,status_activity_key DESC,id);
CREATE INDEX status_run_source ON run(state,status_source_key DESC);
CREATE INDEX status_shell_activity ON shell_execution(state,status_activity_key DESC,id);
CREATE INDEX status_shell_source ON shell_execution(state,status_source_key DESC);
CREATE INDEX status_turn_activity ON turn(state,status_activity_key DESC,id);
CREATE INDEX status_turn_source ON turn(state,status_source_key DESC);
INSERT INTO schema_migration(version,name) VALUES(95,'0095_status_candidate_indexes');
PRAGMA user_version=95;

CREATE INDEX activity_conversation_attempt ON model_attempt(turn_id,generation) WHERE kind='conversation';

INSERT INTO schema_migration(version,name) VALUES(96,'0096_activity_conversation_attempt');
PRAGMA user_version=96;
-- thread.branches decides "user request" from this key alone, never from a
-- payload-bearing node row (#669).
CREATE INDEX node_user_request ON node(id) WHERE kind='user';
-- The link owner records, per Thread, that a linked replacement was pruned:
-- set at the prune transition and copied with the link (fork, import), so
-- "this Thread holds pruned originals" is one keyed seek (#669).
ALTER TABLE thread_replacement ADD COLUMN pruned INTEGER NOT NULL DEFAULT 0 CHECK(pruned IN (0,1));
UPDATE thread_replacement SET pruned=1 WHERE replacement_id IN (SELECT id FROM replacement WHERE state='pruned');
CREATE INDEX thread_replacement_pruned ON thread_replacement(thread_id) WHERE pruned=1;
-- Branch divergence (#669): per Thread with a live parent, the last node its
-- selected path shares with the parent's, and at each (viewed Thread, node)
-- key the exact mark: direct children leaving there and whether the viewed
-- Thread itself leaves its parent there. Writers settle both with each path,
-- parent or deletion change; branch reads answer from them alone.
-- The Rust backfill after this script (storage::migrate::branch_divergence)
-- costs (child Threads) x (5 + 2*log2 L) point seeks, L = path length, with
-- no payload reads, once at upgrade. It grows with the number of child
-- Threads and log of path length, not with history size.
CREATE TABLE thread_divergence(
 thread_id TEXT PRIMARY KEY NOT NULL REFERENCES thread(id),
 parent_thread_id TEXT NOT NULL REFERENCES thread(id),
 node_id TEXT NOT NULL, ordinal INTEGER NOT NULL CHECK(ordinal>=0)) WITHOUT ROWID;
CREATE INDEX thread_divergence_parent ON thread_divergence(parent_thread_id,node_id);
CREATE TABLE branch_mark(
 thread_id TEXT NOT NULL REFERENCES thread(id), node_id TEXT NOT NULL,
 children INTEGER NOT NULL CHECK(children>=0), own INTEGER NOT NULL CHECK(own IN (0,1)),
 PRIMARY KEY(thread_id,node_id)) WITHOUT ROWID;
INSERT INTO schema_migration(version,name) VALUES(97,'0097_branch_read_keys');
PRAGMA user_version=97;

ALTER TABLE tool_group ADD COLUMN call_owner_node_id TEXT REFERENCES node(id) ON DELETE SET NULL;
CREATE INDEX tool_group_call_owner_node ON tool_group(call_owner_node_id) WHERE call_owner_node_id IS NOT NULL;

INSERT INTO schema_migration(version,name) VALUES(98,'0098_tool_group_call_owner');
PRAGMA user_version=98;

CREATE INDEX attempts_thread_adopted_cut ON model_attempt(thread_id,started_at)
 WHERE kind='conversation' AND state='completed' AND json_extract(input_manifest_json,'$.adoption.outcome')='adopted';

INSERT INTO schema_migration(version,name) VALUES(99,'0099_attempts_thread_adopted_cut');
PRAGMA user_version=99;

ALTER TABLE shell_execution ADD COLUMN owner_thread_id TEXT;
CREATE INDEX status_attempt_thread_activity ON model_attempt(thread_id,state,status_activity_key DESC,id) WHERE turn_id IS NOT NULL;
CREATE INDEX status_attempt_thread_source ON model_attempt(thread_id,state,status_source_key DESC) WHERE turn_id IS NOT NULL;
CREATE INDEX status_message_thread_activity ON receipt(target_thread_id,state,status_activity_key DESC,message_node_id);
CREATE INDEX status_message_thread_source ON receipt(target_thread_id,state,status_source_key DESC);
CREATE INDEX status_message_run_activity ON receipt(run_id,state,status_activity_key DESC,message_node_id);
CREATE INDEX status_run_thread_activity ON run(thread_id,state,status_activity_key DESC,id);
CREATE INDEX status_run_thread_source ON run(thread_id,state,status_source_key DESC);
CREATE INDEX status_shell_thread_activity ON shell_execution(owner_thread_id,state,status_activity_key DESC,id) WHERE owner_run_id IS NOT NULL;
CREATE INDEX status_shell_thread_source ON shell_execution(owner_thread_id,state,status_source_key DESC) WHERE owner_run_id IS NOT NULL;
CREATE INDEX status_shell_run_activity ON shell_execution(owner_run_id,state,status_activity_key DESC,id);
CREATE INDEX status_turn_thread_activity ON turn(thread_id,state,status_activity_key DESC,id);
CREATE INDEX status_turn_thread_source ON turn(thread_id,state,status_source_key DESC);
CREATE INDEX status_turn_run_activity ON turn(run_id,state,status_activity_key DESC,id);

INSERT INTO schema_migration(version,name) VALUES(100,'0100_status_owner_indexes');
PRAGMA user_version=100;

CREATE TABLE turn_foreground_hold(
 turn_id TEXT PRIMARY KEY NOT NULL REFERENCES turn(id) ON DELETE CASCADE,
 execution_id TEXT NOT NULL UNIQUE REFERENCES shell_execution(id) ON DELETE CASCADE
);

INSERT INTO schema_migration(version,name) VALUES(101,'0101_committed_foreground_hold');
PRAGMA user_version=101;

CREATE INDEX thread_divergence_parent_ordinal ON thread_divergence(parent_thread_id, ordinal);

INSERT INTO schema_migration(version,name) VALUES(102,'0102_thread_divergence_parent_ordinal');
PRAGMA user_version=102;

CREATE INDEX attachment_ref_path ON attachment_ref(absolute_path, id);

INSERT INTO schema_migration(version,name) VALUES(103,'0103_attachment_ref_path');
PRAGMA user_version=103;

ALTER TABLE thread ADD COLUMN attachment_order_watermark INTEGER NOT NULL DEFAULT 0 CHECK(attachment_order_watermark >= 0);
UPDATE thread SET attachment_order_watermark = COALESCE((
    SELECT MAX(selected_order) + 1 FROM attachment_selection WHERE thread_id = thread.id
), 0);

INSERT INTO schema_migration(version,name) VALUES(104,'0104_attachment_order_watermark');
PRAGMA user_version=104;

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
