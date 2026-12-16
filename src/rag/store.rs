mod migrate;
mod observation;
pub(super) mod portable;

mod records;
mod scan;
mod sync;
use super::*;
use fs2::FileExt;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    time::Duration,
};
use sync::{FileIndexPolicy, SyncCounts, collect_missing, index_derived};

const SCHEMA_VERSION: i64 = 7;
const SCHEMA: &str = "
CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
CREATE TABLE sources(id TEXT PRIMARY KEY,name TEXT UNIQUE NOT NULL,root TEXT NOT NULL,kind TEXT NOT NULL,last_scan TEXT,error TEXT,exclude_json TEXT NOT NULL DEFAULT '[]');
CREATE TABLE documents(id TEXT PRIMARY KEY,source_id TEXT NOT NULL REFERENCES sources(id),key TEXT NOT NULL,active_revision TEXT,status TEXT NOT NULL DEFAULT 'ready',error TEXT,UNIQUE(source_id,key));
CREATE TABLE revisions(id TEXT PRIMARY KEY,document_id TEXT NOT NULL REFERENCES documents(id),source_hash TEXT NOT NULL,body_hash TEXT NOT NULL,extractor TEXT NOT NULL,kind TEXT NOT NULL,title TEXT NOT NULL,provenance TEXT NOT NULL,created_at TEXT NOT NULL,reference TEXT NOT NULL,reader TEXT NOT NULL);
CREATE TABLE blocks(revision_id TEXT NOT NULL REFERENCES revisions(id),ordinal INTEGER NOT NULL,text TEXT NOT NULL,location TEXT NOT NULL,PRIMARY KEY(revision_id,ordinal));
CREATE TABLE chunks(id TEXT PRIMARY KEY,revision_id TEXT NOT NULL REFERENCES revisions(id),ordinal INTEGER NOT NULL,start INTEGER NOT NULL,end INTEGER NOT NULL,hash TEXT NOT NULL,location TEXT NOT NULL,UNIQUE(revision_id,ordinal));
CREATE TABLE spaces(id TEXT PRIMARY KEY,dimension INTEGER NOT NULL,profile TEXT NOT NULL,model TEXT NOT NULL,endpoint_hash TEXT NOT NULL,table_name TEXT NOT NULL);
CREATE TABLE embeddings(space_id TEXT NOT NULL REFERENCES spaces(id),hash TEXT NOT NULL,vec_rowid INTEGER NOT NULL,PRIMARY KEY(space_id,hash));
";
const SOURCE_HASH_SCHEMA: &str = "CREATE TABLE source_chunk_hashes(
    source_id TEXT NOT NULL REFERENCES sources(id),hash TEXT NOT NULL,PRIMARY KEY(source_id,hash));
CREATE INDEX source_chunk_hashes_by_hash ON source_chunk_hashes(hash,source_id);";

// Proven hot paths: max vector row allocation and orphan-hash cleanup (#26).
const HOT_QUERY_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS embeddings_vec_rowid ON embeddings(space_id,vec_rowid);
CREATE INDEX IF NOT EXISTS chunks_hash ON chunks(hash);
CREATE INDEX IF NOT EXISTS documents_active_revision ON documents(active_revision,id,source_id) WHERE active_revision IS NOT NULL;";

pub(super) struct BlockRanges {
    blocks: Vec<String>,
    starts: Vec<usize>,
}
impl BlockRanges {
    pub(super) fn load(db: &Connection, revision: &str) -> Result<Self> {
        let blocks = {
            let mut q =
                db.prepare("SELECT text FROM blocks WHERE revision_id=?1 ORDER BY ordinal")?;
            q.query_map([revision], |row| row.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut starts = Vec::with_capacity(blocks.len());
        let mut offset = 0usize;
        for block in &blocks {
            starts.push(offset);
            offset = offset
                .checked_add(block.len())
                .and_then(|n| n.checked_add(1))
                .ok_or_else(|| err("index_incompatible", "Saved block ranges overflow"))?;
        }
        Ok(Self { blocks, starts })
    }
    pub(super) fn get(&self, start: i64, end: i64) -> Option<&str> {
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        let index = self
            .starts
            .partition_point(|&position| position <= start)
            .checked_sub(1)?;
        self.blocks[index]
            .get(start.checked_sub(self.starts[index])?..end.checked_sub(self.starts[index])?)
    }
}
pub(super) struct Store {
    pub db: Connection,
    pub uuid: String,
    pub path: PathBuf,
    pub shared: bool,
    migrated_from_schema: Option<i64>,
    _lock: Option<WriterLock>,
}
pub(super) fn open(path: &Path, write: bool) -> Result<Store> {
    open_mode(path, write, false)
}
pub(super) fn open_shared(path: &Path) -> Result<Store> {
    open_mode(path, false, true)
}
fn open_mode(path: &Path, write: bool, shared: bool) -> Result<Store> {
    if !path.is_file() {
        return Err(err(
            "db_not_found",
            "Knowledge database is not initialized; run shellboy rag init",
        ));
    }
    let lock = if write {
        Some(writer_lock(path)?)
    } else {
        None
    };
    crate::storage::register_vec()
        .map_err(|_| err("database_failed", "Cannot initialize sqlite-vec"))?;
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let canonical = std::fs::canonicalize(path)?;
    let db = if shared {
        for suffix in ["-wal", "-journal"] {
            let mut sidecar = canonical.as_os_str().to_owned();
            sidecar.push(suffix);
            match std::fs::metadata(sidecar) {
                Ok(meta) if meta.len() > 0 => {
                    return Err(err(
                        "snapshot_unavailable",
                        "Shared snapshot has an active journal; publish a closed database",
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut url = url::Url::from_file_path(&canonical).map_err(|_| {
            err(
                "invalid_argument",
                "Shared snapshot path cannot be represented as a file URL",
            )
        })?;
        url.set_query(Some("immutable=1"));
        Connection::open_with_flags(url.as_str(), flags | OpenFlags::SQLITE_OPEN_URI)?
    } else {
        Connection::open_with_flags(&canonical, flags)?
    };
    db.busy_timeout(Duration::from_secs(2))?;
    if !write {
        db.execute_batch("PRAGMA query_only=ON;")?;
    }
    if shared {
        db.execute_batch("PRAGMA trusted_schema=OFF;")?;
    }
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if !matches!(version, 1..=SCHEMA_VERSION) {
        return Err(err(
            "schema_unsupported",
            "Knowledge database schema is not supported; no migration was attempted",
        ));
    }
    let uuid: String = db
        .query_row("SELECT value FROM meta WHERE key='uuid'", [], |r| r.get(0))
        .map_err(|_| err("schema_unsupported", "Not a Shellboy document database"))?;
    if uuid
        .strip_prefix("rag-")
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .is_none()
    {
        return Err(err(
            "schema_unsupported",
            "Not a Shellboy document database",
        ));
    }
    if write {
        migrate::run(&db, version)?;
    }
    validate_schema(&db)?;
    if write {
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
    }
    Ok(Store {
        db,
        uuid,
        path: canonical,
        shared,
        migrated_from_schema: (write && version < SCHEMA_VERSION).then_some(version),
        _lock: lock,
    })
}
fn validate_schema(db: &Connection) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version != SCHEMA_VERSION {
        return Err(err(
            "schema_unsupported",
            "Knowledge database schema requires migration before reading",
        )
        .with_action("Run shellboy rag init for the selected store."));
    }
    Ok(())
}
/// Release the command's lock before closing its handle, even if a duplicate
/// still refers to the same open file description. Store drops its DB first.
struct WriterLock(File);
impl Drop for WriterLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.0);
    }
}
fn writer_lock(path: &Path) -> Result<WriterLock> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("rag-lock"))?;
    file.try_lock_exclusive().map_err(|_| {
        err(
            "busy",
            "Another retrieval writer is active; retry after it finishes",
        )
    })?;
    Ok(WriterLock(file))
}
fn remove_source_embeddings(db: &Connection, source: &str) -> Result<()> {
    let spaces = {
        let mut q = db.prepare("SELECT id,table_name FROM spaces")?;
        q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (space, table) in spaces {
        if space.len() != 64
            || !space.bytes().all(|c| c.is_ascii_hexdigit())
            || table != format!("rag_vec_{}", space.get(..32).unwrap_or(""))
        {
            return Err(err("schema_unsupported", "Invalid vector table identity"));
        }
        let rows = {
            let mut q=db.prepare("SELECT e.vec_rowid FROM source_chunk_hashes owned JOIN embeddings e ON e.space_id=?1 AND e.hash=owned.hash WHERE owned.source_id=?2 AND NOT EXISTS(SELECT 1 FROM source_chunk_hashes other WHERE other.hash=owned.hash AND other.source_id!=?2)")?;
            q.query_map(params![space, source], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        for row in rows {
            db.execute(&format!("DELETE FROM {table} WHERE rowid=?1"), [row])?;
            db.execute(
                "DELETE FROM embeddings WHERE space_id=?1 AND vec_rowid=?2",
                params![space, row],
            )?;
        }
    }
    Ok(())
}
pub(super) fn initialize(path: &Path) -> Result<Value> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = writer_lock(path)?;
    if path.exists() {
        drop(_lock);
        let s = open(path, true)?;
        return Ok(
            json!({"database_uuid":s.uuid,"already_initialized":true,"schema_version":SCHEMA_VERSION,"migrated_from_schema":s.migrated_from_schema,"next":"Knowledge database is ready. Optional: register materials with rag source add PATH --name NAME, then rag index --dry-run"}),
        );
    }
    crate::storage::register_vec()
        .map_err(|_| err("database_failed", "Cannot initialize sqlite-vec"))?;
    let mut db = Connection::open(path)?;
    db.execute_batch("PRAGMA journal_mode=WAL;PRAGMA synchronous=FULL;PRAGMA foreign_keys=ON;")?;
    let tx = db.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.execute_batch(SOURCE_HASH_SCHEMA)?;
    tx.execute_batch(HOT_QUERY_INDEXES)?;
    let uuid = format!("rag-{}", uuid::Uuid::new_v4());
    tx.execute("INSERT INTO meta VALUES('uuid',?1)", [&uuid])?;
    tx.execute("INSERT INTO meta VALUES('generation','0')", [])?;
    tx.execute(
        "INSERT INTO sources(id,name,root,kind) VALUES('@derived','derived','','derived')",
        [],
    )?;
    tx.commit()?;
    Ok(
        json!({"database_uuid":uuid,"already_initialized":false,"schema_version":SCHEMA_VERSION,"migrated_from_schema":null,"next":"Register materials with rag source add PATH --name NAME, then rag index --dry-run"}),
    )
}
pub(super) fn resolve_source(db: &Connection, id: &str) -> Result<String> {
    db.query_row("SELECT id FROM sources WHERE (id=?1 OR name=?1) ORDER BY CASE WHEN id=?1 THEN 0 ELSE 1 END",[id],|r|r.get(0)).optional()?.ok_or_else(||err("source_not_found","Registered source does not exist"))
}
fn registered_folder(s: &Store, canonical: &Path, requested_name: &str) -> Result<Option<String>> {
    let mut stmt = s.db.prepare("SELECT name,root,kind FROM sources WHERE kind IN ('file','portable') AND name<>?1 ORDER BY name LIMIT 201")?;
    let mut rows = stmt.query([requested_name])?;
    let mut visited = 0;
    while let Some(row) = rows.next()? {
        visited += 1;
        if visited > 200 {
            return Err(err(
                "input_limit",
                "Knowledge database supports at most 200 sources",
            ));
        }
        let root: String = row.get(1)?;
        let resolved = if row.get::<_, String>(2)? == "portable" {
            portable::resolve(&s.path, &root).ok()
        } else {
            std::fs::canonicalize(&root).ok()
        };
        if resolved.as_deref() == Some(canonical) {
            return Ok(Some(row.get(0)?));
        }
    }
    Ok(None)
}

pub(super) fn source_command(path: &Path, command: SourceCommand, cwd: &Path) -> Result<Value> {
    let write = !matches!(command, SourceCommand::List);
    let mut s = open(path, write)?;
    match command {
        SourceCommand::Add {
            path,
            name,
            exclude,
            clear_excludes,
            portable,
        } => {
            if clear_excludes && !exclude.is_empty() {
                return Err(err(
                    "invalid_argument",
                    "Cannot combine exclude patterns with clear-excludes",
                ));
            }
            scan::validate_patterns(&exclude)?;
            if name.is_empty()
                || name.len() > 128
                || name.starts_with('@')
                || name.contains(':')
                || matches!(name.as_str(), "history" | "derived")
            {
                return Err(err(
                    "invalid_argument",
                    "Source name is empty, reserved, or exceeds 128 bytes",
                ));
            }
            let path_string = |path: &Path| {
                path.to_str()
                    .ok_or_else(|| err("invalid_argument", "Source path must be Unicode"))
                    .map(str::to_owned)
            };
            let (canonical, root) = if portable {
                let root = path_string(&path)?;
                (portable::resolve(&s.path, &root)?, root)
            } else {
                let path = std::fs::canonicalize(absolute(&path, cwd))
                    .map_err(|_| err("source_unavailable", "Source path is unavailable"))?;
                let root = path_string(&path)?;
                (path, root)
            };
            if let Some(registered) = registered_folder(&s, &canonical, &name)? {
                return Err(err(
                    "conflict",
                    format!("Path is already registered as {registered}; use that source name"),
                ));
            }
            let root = root.as_str();
            let kind = if portable { "portable" } else { "file" };
            let existing: Option<(String, String, String)> =
                s.db.query_row(
                    "SELECT id,root,kind FROM sources WHERE name=?1",
                    [&name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((id, previous, previous_kind)) = existing {
                if previous != root || previous_kind != kind {
                    return Err(err(
                        "conflict",
                        "Source name already refers to another path",
                    ));
                }
                if clear_excludes || !exclude.is_empty() {
                    s.db.execute(
                        "UPDATE sources SET exclude_json=?2 WHERE id=?1",
                        params![id, serde_json::to_string(&exclude).expect("patterns")],
                    )?;
                }
                let patterns: String = s.db.query_row(
                    "SELECT exclude_json FROM sources WHERE id=?1",
                    [&id],
                    |row| row.get(0),
                )?;
                return Ok(
                    json!({"source_id":id,"name":name,"root":root,"existing":true,"exclude":serde_json::from_str::<Value>(&patterns).unwrap_or(Value::Null)}),
                );
            }
            let count: i64 =
                s.db.query_row("SELECT COUNT(*) FROM sources", [], |r| r.get(0))?;
            if count >= 200 {
                return Err(err(
                    "input_limit",
                    "Knowledge database supports at most 200 sources",
                ));
            }
            let id = uuid::Uuid::new_v4().to_string();
            s.db.execute(
                "INSERT INTO sources(id,name,root,kind,exclude_json) VALUES(?1,?2,?3,?4,?5)",
                params![
                    id,
                    name,
                    root,
                    kind,
                    serde_json::to_string(&exclude).expect("patterns")
                ],
            )?;
            Ok(json!({"source_id":id,"name":name,"root":root,"existing":false,"exclude":exclude}))
        }
        SourceCommand::List => {
            let mut q=s.db.prepare("SELECT id,name,root,kind,last_scan,error,exclude_json FROM sources ORDER BY name LIMIT 201")?;
            let items=q.query_map([],|r|Ok(json!({"source_id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"root":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"last_scan":r.get::<_,Option<String>>(4)?,"error":r.get::<_,Option<String>>(5)?,"exclude":serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or(Value::Null)})))?.collect::<std::result::Result<Vec<_>,_>>()?;
            if items.len() > 200 {
                return Err(err(
                    "output_limit",
                    "More than 200 sources; use a separate knowledge database",
                ));
            }
            Ok(json!({"items":items}))
        }
        SourceCommand::Remove { source } => {
            let id = resolve_source(&s.db, &source)?;
            let tx = s.db.transaction()?;
            tx.execute("DELETE FROM chunks WHERE revision_id IN(SELECT r.id FROM revisions r JOIN documents d ON d.id=r.document_id WHERE d.source_id=?1)",[&id])?;
            tx.execute("DELETE FROM blocks WHERE revision_id IN(SELECT r.id FROM revisions r JOIN documents d ON d.id=r.document_id WHERE d.source_id=?1)",[&id])?;
            tx.execute("DELETE FROM revisions WHERE document_id IN(SELECT id FROM documents WHERE source_id=?1)",[&id])?;
            tx.execute("DELETE FROM documents WHERE source_id=?1", [&id])?;
            remove_source_embeddings(&tx, &id)?;
            tx.execute("DELETE FROM source_chunk_hashes WHERE source_id=?1", [&id])?;
            if id != "@derived" {
                tx.execute("DELETE FROM sources WHERE id=?1", [&id])?;
            }
            tx.execute(
                "UPDATE meta SET value=CAST(value AS INTEGER)+1 WHERE key='generation'",
                [],
            )?;
            tx.commit()?;
            Ok(json!({"source_id":id,"removed":true,"original_files_unchanged":true}))
        }
    }
}

pub(super) struct RevisionInput<'a> {
    pub source: &'a str,
    pub key: &'a str,
    pub source_hash: &'a str,
    pub extracted: &'a extract::Extracted,
    pub kind: &'a str,
    pub title: &'a str,
    pub provenance: &'a Value,
}
pub(super) struct Chunk<'a> {
    pub text: String,
    pub digest: String,
    block: usize,
    part: usize,
    start: usize,
    location: &'a Value,
}

fn prepare_chunks(extracted: &extract::Extracted) -> Vec<Chunk<'_>> {
    let mut chunks = Vec::new();
    let mut offset = 0;
    for (ordinal, block) in extracted.blocks.iter().enumerate() {
        let mut local_scalar = 0;
        let mut local_byte = 0;
        for (part, segment) in crate::index::split_text(&block.text, SPLIT, 0)
            .into_iter()
            .enumerate()
        {
            let remaining = &block.text[local_byte..];
            let gap = segment.start - local_scalar;
            local_byte += remaining
                .char_indices()
                .nth(gap)
                .map_or(remaining.len(), |(i, _)| i);
            let start = offset + local_byte;
            local_byte += segment.text.len();
            local_scalar = segment.end;
            chunks.push(Chunk {
                digest: hash(segment.text.as_bytes()),
                text: segment.text,
                block: ordinal,
                part,
                start,
                location: &block.location,
            });
        }
        offset += block.text.len() + 1;
    }
    chunks
}

fn document_id(source: &str, key: &str) -> String {
    hash(format!("{source}\0{key}").as_bytes())
}

fn prepare(
    tx: &rusqlite::Transaction<'_>,
    input: RevisionInput<'_>,
    reference: &str,
    reader: &str,
    chunks: &[Chunk<'_>],
) -> Result<(String, String, bool)> {
    let RevisionInput {
        source,
        key,
        source_hash,
        extracted,
        kind,
        title,
        provenance,
    } = input;
    let document = document_id(source, key);
    let body_hash = hash(extracted.text.as_bytes());
    let revision = hash(
        format!(
            "{document}\0{source_hash}\0{body_hash}\0{}\0{kind}\0{}",
            extracted.extractor, provenance
        )
        .as_bytes(),
    );
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM revisions WHERE id=?1)",
        [&revision],
        |r| r.get(0),
    )?;
    if exists {
        return Ok((document, revision, false));
    }
    tx.execute(
        "INSERT OR IGNORE INTO documents(id,source_id,key)VALUES(?1,?2,?3)",
        params![document, source, key],
    )?;
    tx.execute(
        "INSERT INTO revisions VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            revision,
            document,
            source_hash,
            body_hash,
            extracted.extractor,
            kind,
            title,
            provenance.to_string(),
            chrono::Utc::now().to_rfc3339(),
            reference,
            reader
        ],
    )?;
    for (ordinal, block) in extracted.blocks.iter().enumerate() {
        tx.execute(
            "INSERT INTO blocks VALUES(?1,?2,?3,?4)",
            params![
                revision,
                ordinal as i64,
                block.text,
                block.location.to_string()
            ],
        )?;
    }
    for (ordinal, chunk) in chunks.iter().enumerate() {
        let id = hash(format!("{revision}:{}:{}", chunk.block, chunk.part).as_bytes());
        tx.execute(
            "INSERT OR IGNORE INTO source_chunk_hashes VALUES(?1,?2)",
            params![source, chunk.digest],
        )?;
        tx.execute(
            "INSERT INTO chunks VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                id,
                revision,
                ordinal as i64,
                chunk.start as i64,
                (chunk.start + chunk.text.len()) as i64,
                chunk.digest,
                chunk.location.to_string()
            ],
        )?;
    }
    Ok((document, revision, true))
}
pub(super) fn publish(s: &mut Store, document: &str, revision: &str) -> Result<()> {
    let tx = s.db.transaction()?;
    activate(&tx, document, revision)?;
    tx.commit()?;
    Ok(())
}

fn activate(tx: &rusqlite::Transaction<'_>, document: &str, revision: &str) -> Result<()> {
    let previous: Option<String> = tx.query_row(
        "SELECT active_revision FROM documents WHERE id=?1",
        [document],
        |row| row.get(0),
    )?;
    tx.execute(
        "UPDATE documents SET active_revision=?2,status='ready',error=NULL WHERE id=?1",
        params![document, revision],
    )?;
    if previous.as_deref() != Some(revision) {
        // Publication and retirement share a transaction: failed indexing keeps
        // the previous version, and readers see either complete snapshot.
        tx.execute("DELETE FROM chunks WHERE revision_id IN (SELECT id FROM revisions WHERE document_id=?1 AND id!=?2)", params![document, revision])?;
        tx.execute("DELETE FROM blocks WHERE revision_id IN (SELECT id FROM revisions WHERE document_id=?1 AND id!=?2)", params![document, revision])?;
        tx.execute(
            "DELETE FROM revisions WHERE document_id=?1 AND id!=?2",
            params![document, revision],
        )?;
    }
    tx.execute(
        "UPDATE meta SET value=CAST(value AS INTEGER)+1 WHERE key='generation'",
        [],
    )?;
    Ok(())
}

pub(super) async fn index(
    context: &search::Context,
    source: Option<&str>,
    dry_run: bool,
    mode: IndexMode,
) -> Result<Value> {
    let mut s = open(&context.database, !dry_run)?;
    let selected = source.map(|id| resolve_source(&s.db, id)).transpose()?;
    let sources = {
        let mut q = s.db.prepare(
            "SELECT id,root,exclude_json,name,kind FROM sources WHERE kind IN ('portable','file') AND (?1 IS NULL OR id=?1) ORDER BY id",
        )?;
        q.query_map([selected.as_deref()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?
    };
    let mut counts = SyncCounts::default();
    let mut removed = 0;
    let mut failures = Vec::new();
    let mut failure_count = 0usize;
    let mut breaker = ProviderBreaker::default();
    let mut deferred = 0usize;
    let mut skipped = 0usize;
    let mut source_results = Vec::new();
    let profile = if !dry_run && mode == IndexMode::Semantic {
        Some(search::embedding_profile(context)?)
    } else {
        None
    };
    let policy = FileIndexPolicy { dry_run, profile };
    for (source, root, patterns, name, kind) in sources {
        let patterns: Vec<String> = serde_json::from_str(&patterns)
            .map_err(|_| err("schema_unsupported", "Invalid persisted source exclusions"))?;
        let portable = kind == "portable";
        let resolved = if portable {
            portable::resolve(&s.path, &root)
        } else {
            Ok(PathBuf::from(&root))
        };
        let scanned = resolved.and_then(|path| scan::collect(&path, &s.path, &patterns));
        let scan = match scanned {
            Ok(scan) => scan,
            Err(error) => {
                failure_count += 1;
                if failures.len() < 50 {
                    failures.push(
                        json!({"source_id":source,"code":error.code,"message":error.message,"hint":error.hint()}),
                    );
                }
                if !dry_run {
                    s.db.execute(
                    "UPDATE sources SET error=?2,last_scan=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
                    params![source, error.code],
                )?;
                    s.db.execute(
                    "UPDATE documents SET status=CASE WHEN active_revision IS NULL THEN 'failed' ELSE 'stale' END,error=?2 WHERE source_id=?1 AND (active_revision IS NOT NULL OR status!='missing')",
                    params![source, error.code],
                )?;
                }
                source_results
                    .push(json!({"source_id":source,"scan_complete":false,"error":error.code,"message":error.message,"hint":error.hint()}));
                continue;
            }
        };
        let mut summary = serde_json::to_value(&scan).expect("scan summary");
        summary["target_examples_truncated"] = json!(scan.targets > scan.target_examples.len());
        summary["excluded_examples_truncated"] =
            json!(scan.excluded > scan.excluded_examples.len());
        summary["unsupported_examples_truncated"] =
            json!(scan.unsupported > scan.unsupported_examples.len());
        skipped += scan.excluded + scan.unsupported + scan.symlinks;
        let before_counts = (counts.changed, counts.unchanged, counts.processed);
        let before_failures = failure_count;
        let seen: HashSet<String> = scan.files.iter().map(|(k, _)| k.clone()).collect();
        let mut source_failed = false;
        let mut source_deferred = false;
        let mut attempted = Vec::new();
        for (key, path) in scan.files {
            if breaker.paused() {
                deferred += 1;
                source_failed = true;
                source_deferred = true;
                continue;
            }
            attempted.push(key.clone());
            let resolved = if portable {
                portable::original(&s.path, &root, &key)
            } else {
                Ok(path)
            };
            let result = match resolved {
                Ok(path) => {
                    policy
                        .synchronize(
                            &mut s,
                            &source,
                            &key,
                            &path,
                            portable.then_some(name.as_str()),
                            &mut counts,
                        )
                        .await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                source_failed = true;
                breaker.failure(&error.code);
                failure_count += 1;
                if failures.len() < 50 {
                    failures.push(json!({"source_id":source,"key":key,"code":error.code,"message":error.message,"hint":error.hint(),"previous_revision_retained":s.db.query_row("SELECT EXISTS(SELECT 1 FROM documents WHERE source_id=?1 AND key=?2 AND active_revision IS NOT NULL)",params![source,key],|row|row.get::<_,bool>(0))?}));
                }
                if !dry_run {
                    let saved_error = json!({"code":error.code,"message":error.message.chars().take(2048).collect::<String>(),"hint":error.hint()}).to_string();
                    s.db.execute(
                        "INSERT INTO documents(id,source_id,key,status,error) VALUES(?1,?2,?3,'failed',?4)
                         ON CONFLICT(source_id,key) DO UPDATE SET
                           status=CASE WHEN documents.active_revision IS NULL THEN 'failed' ELSE 'stale' END,
                           error=excluded.error",
                        params![document_id(&source, &key), source, key, saved_error],
                    )?;
                }
            } else {
                breaker.success();
            }
        }
        if source_deferred {
            let tx = s.db.transaction()?;
            let reason = json!({"code":"embedding_paused","message":"Synchronization was deferred after an embedding provider failure"}).to_string();
            let attempted = serde_json::to_string(&attempted).expect("source keys");
            let changed = tx.execute(
                "UPDATE documents SET status='stale',error=?2
                 WHERE source_id=?1 AND active_revision IS NOT NULL
                 AND key NOT IN (SELECT value FROM json_each(?3))
                 AND (status!='stale' OR error IS NOT ?2)",
                params![source, reason, attempted],
            )?;
            if changed != 0 {
                tx.execute(
                    "UPDATE meta SET value=CAST(value AS INTEGER)+1 WHERE key='generation'",
                    [],
                )?;
            }
            tx.commit()?;
        }
        // The complete walk already observed failed files in `seen`. Their old
        // revisions stay stale without retaining unrelated deleted documents.
        // Preserve the conservative guard when provider work was deferred.
        let source_removed = collect_missing(&mut s, &source, &seen, dry_run, source_deferred)?;
        removed += source_removed;
        source_results.push(json!({"source_id":source,"scan_complete":true,"deletion_detection":!source_deferred,"changed":counts.changed-before_counts.0,"unchanged":counts.unchanged-before_counts.1,"processed":counts.processed-before_counts.2,"removed":source_removed,"failure_count":failure_count-before_failures,"selection":summary}));
        if !dry_run {
            s.db.execute(
                "UPDATE sources SET last_scan=?2,error=?3 WHERE id=?1",
                params![
                    source,
                    chrono::Utc::now().to_rfc3339(),
                    source_failed.then_some("partial_failure")
                ],
            )?;
        }
    }
    if dry_run && selected.as_deref().is_none_or(|id| id == "@derived") {
        let (documents, segments, bytes): (i64,i64,i64) = s.db.query_row("SELECT (SELECT COUNT(*) FROM documents WHERE source_id='@derived' AND active_revision IS NOT NULL),COUNT(*),COALESCE(SUM(c.end-c.start),0) FROM chunks c JOIN documents d ON d.active_revision=c.revision_id WHERE d.source_id='@derived'", [], |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
        counts.unchanged += documents as usize;
        counts.segments += segments as usize;
        counts.text_bytes += bytes as usize;
    }
    // Ingest documents participate in explicit semantic indexing but never in a
    // file walk; ordinary synchronization cannot overwrite their supplied body.
    if !dry_run
        && let Some(profile) = &policy.profile
        && selected.as_deref().is_none_or(|id| id == "@derived")
    {
        index_derived(
            &mut s,
            profile,
            &mut breaker,
            &mut failures,
            &mut failure_count,
            &mut deferred,
        )
        .await?;
    }
    Ok(
        json!({"dry_run":dry_run,"sources":source_results,"skipped":skipped,"text_bytes":counts.text_bytes,"segments":counts.segments,"segments_complete":true,"unmeasured_documents":0,"embedding_may_charge":mode==IndexMode::Semantic && (counts.changed+counts.unchanged>0),"billing":if dry_run {"This preview makes no external requests. Explicit semantic indexing may charge; unit price is unknown."}else{"Explicit semantic indexing may call the configured embedding API; successful cached content is reused and unit price is unknown."},"changed":counts.changed,"unchanged":counts.unchanged,"removed":removed,"processed":counts.processed,"failures":failures,"failure_count":failure_count,"failures_truncated":failure_count>failures.len(),"partial_failure":failure_count>0,"embedding_paused":breaker.paused(),"deferred":deferred,"retry_hint":breaker.paused().then_some("Resolve provider rate/auth/credit issue, then rerun the same index command; successful embeddings are retained")}),
    )
}

/// Hash the original with fixed memory; only the derived text is retained.
fn original_file_hash(path: &Path) -> Result<String> {
    use std::io::Read;
    if !std::fs::metadata(path)?.is_file() {
        return Err(err(
            "invalid_argument",
            "Original source must be a regular file",
        ));
    }
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(err(
            "invalid_argument",
            "Original source must be a regular file",
        ));
    }
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) async fn ingest(
    path: &Path,
    id: &str,
    source_file: &Path,
    kind: IngestKind,
    text_file: Option<&Path>,
    owned_text: Option<String>,
    metadata_file: Option<&Path>,
) -> Result<Value> {
    const MAX_ID_BYTES: usize = 512;
    if id.is_empty() || id.len() > MAX_ID_BYTES {
        return Err(err(
            "invalid_argument",
            format!("Ingest id must contain 1..={MAX_ID_BYTES} bytes"),
        ));
    }
    let text = if let Some(text) = owned_text {
        if text.len() > MAX_INPUT {
            return Err(err("input_limit", "Input exceeds 16 MiB"));
        }
        text
    } else {
        let bytes = bounded_read(
            text_file.ok_or_else(|| err("invalid_argument", "Specify text-file or owned text"))?,
        )?;
        String::from_utf8(bytes)
            .map_err(|_| err("invalid_argument", "Derived text must be UTF-8"))?
    };
    let metadata = metadata_file
        .map(|p| {
            bounded_read(p).and_then(|b| {
                if b.len() > 65536 {
                    return Err(err("input_limit", "Metadata exceeds 64 KiB"));
                }
                serde_json::from_slice::<Value>(&b)
                    .map_err(|_| err("invalid_argument", "Invalid metadata JSON"))
            })
        })
        .transpose()?
        .unwrap_or(json!({}));
    if !metadata.is_object() {
        return Err(err("invalid_argument", "Metadata must be a JSON object"));
    }
    let original_hash = original_file_hash(source_file)?;
    let kind = match kind {
        IngestKind::Extracted => "extracted",
        IngestKind::LlmExplanation => "llm-explanation",
        IngestKind::Summary => "summary",
    };
    let provenance = json!({"original_path":source_file.to_string_lossy(),"observed_original_hash":original_hash,"original_hash_claim":metadata.get("source_hash"),"hash_observation":"at_ingest_not_proof_of_generation_input","derived_body_hash":hash(text.as_bytes()),"metadata":metadata});
    let extracted = extract::Extracted {
        text: text.clone(),
        blocks: vec![extract::Block {
            text,
            location: json!({"kind":"document"}),
        }],
        extractor: "external-ingest-v1".into(),
    };
    let mut s = open(path, true)?;
    let reference = records::file_ref("@derived", id);
    let records::Admission {
        document,
        revision,
        created,
        ..
    } = records::admit_batch(
        &mut s,
        [records::Record {
            reference: &reference,
            reader: &json!({"path": source_file.to_string_lossy()}),
            metadata: &metadata,
            material: RevisionInput {
                source: "@derived",
                key: id,
                source_hash: &original_hash,
                extracted: &extracted,
                kind,
                title: id,
                provenance: &provenance,
            },
        }],
        None,
    )
    .await?
    .pop()
    .expect("single record outcome")?;
    Ok(
        json!({"document_id":document,"revision":revision,"created":created,"source_id":"@derived","kind":kind}),
    )
}

pub(super) fn status(context: &search::Context) -> Result<Value> {
    observation::status(context)
}
pub(super) fn inspect(path: &Path, id: &str) -> Result<Value> {
    let s = open(path, false)?;
    let source=s.db.query_row("SELECT id,name,root,kind,last_scan,error,exclude_json FROM sources WHERE id=?1 OR name=?1",[id],|r|Ok(json!({"source_id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"root":r.get::<_,String>(2)?,"kind":r.get::<_,String>(3)?,"last_scan":r.get::<_,Option<String>>(4)?,"error":r.get::<_,Option<String>>(5)?,"exclude":serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or(Value::Null)}))).optional()?;
    if let Some(value) = source {
        return Ok(value);
    }
    s.db.query_row("SELECT d.id,d.source_id,d.key,d.active_revision,d.status,d.error,r.provenance FROM documents d LEFT JOIN revisions r ON r.id=d.active_revision WHERE d.id=?1 OR d.key=?1",[id],|r|Ok(json!({"document_id":r.get::<_,String>(0)?,"source_id":r.get::<_,String>(1)?,"key":r.get::<_,String>(2)?,"revision":r.get::<_,Option<String>>(3)?,"state":r.get::<_,String>(4)?,"error":r.get::<_,Option<String>>(5)?,"provenance":r.get::<_,Option<String>>(6)?.and_then(|s|serde_json::from_str::<Value>(&s).ok())}))).optional()?.ok_or_else(||err("not_found","Source or document does not exist"))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn block_ranges_check_utf8_boundaries_and_block_separators() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE blocks(revision_id TEXT,ordinal INTEGER,text TEXT); INSERT INTO blocks VALUES('r',0,'あい'),('r',1,'🙂え');").unwrap();
        let blocks = BlockRanges::load(&db, "r").unwrap();
        assert_eq!(blocks.get(0, 3), Some("あ"));
        assert_eq!(blocks.get(7, 11), Some("🙂"));
        assert_eq!(blocks.get(11, 14), Some("え"));
        assert_eq!(blocks.get(1, 3), None);
        assert_eq!(blocks.get(6, 7), None);
        assert_eq!(blocks.get(3, 11), None);
        assert_eq!(blocks.get(-1, 3), None);
        assert_eq!(blocks.get(11, 7), None);
    }

    #[test]
    fn writer_lease_ends_after_store_even_while_its_duplicate_handle_remains_open() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("knowledge.db");
        initialize(&path).unwrap();
        let store = open(&path, true).unwrap();
        let duplicate = store._lock.as_ref().unwrap().0.try_clone().unwrap();
        let error = open(&path, true)
            .err()
            .expect("a live Store must exclude another writer");
        assert_eq!(error.code, "busy");
        drop(store);
        assert!(duplicate.metadata().is_ok(), "the duplicate is still live");
        // Merely closing the original File leaves an OFD/flock lock held by
        // its duplicate. The command lease must deliberately release it.
        let next = open(&path, true).expect("Store completion must release its writer lease");
        assert_eq!(open(&path, true).err().unwrap().code, "busy");
        drop(duplicate);
        assert_eq!(
            open(&path, true).err().unwrap().code,
            "busy",
            "dropping a stale duplicate must not release the next owner's lock"
        );
        drop(next);
        let reopened = open(&path, true).unwrap();
        drop(reopened);
    }
}
