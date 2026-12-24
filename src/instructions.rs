//! Turn-scoped AGENTS.md snapshots using bounded control-file workers.
pub(crate) mod move_legacy;

use crate::{
    config::Config,
    protocol::{ApiError, ErrorCode},
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio::sync::Semaphore;

/// A declaration in its owning store; scope is supplied by the store key.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: String,
    pub owner: String,
    pub order: i64,
    pub enabled: bool,
    pub source: LayerSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayerSource {
    File { path: PathBuf },
    Text { text: String },
}

pub(crate) struct CaptureLayer {
    pub layer: Layer,
    pub launch_provided: bool,
}

impl From<Layer> for CaptureLayer {
    fn from(layer: Layer) -> Self {
        Self {
            layer,
            launch_provided: false,
        }
    }
}

/// The reserved read-only entry exists only in an exact Thread.
#[derive(Clone, Copy)]
pub(crate) struct ProjectLayer<T> {
    pub(crate) thread: T,
}

impl<'a> ProjectLayer<&'a str> {
    const KEY: (&str, &str) = ("user", "agents");

    pub(crate) fn for_thread(thread: Option<&'a str>) -> Option<Self> {
        thread.map(|thread| Self { thread })
    }

    pub(crate) fn select(
        get_thread: Option<&'a str>,
        owner: &str,
        id: &str,
    ) -> Result<Option<Self>, &'static str> {
        if [owner, id].into_iter().any(|key| {
            key.trim().is_empty() || key.len() > 256 || key.chars().any(char::is_control)
        }) {
            return Err("Layer owner and ID must be nonempty and at most 256 bytes");
        }
        if (owner, id) == Self::KEY {
            return Self::for_thread(get_thread).map(Some).ok_or(
                "AGENTS.md is a read-only instruction layer available only in an exact Thread",
            );
        }
        Ok(None)
    }

    pub(crate) fn into_owned(self) -> ProjectLayer<String> {
        ProjectLayer {
            thread: self.thread.into(),
        }
    }

    pub(crate) fn declaration(self, path: PathBuf, enabled: bool) -> Layer {
        Layer {
            id: Self::KEY.1.into(),
            owner: Self::KEY.0.into(),
            order: 0,
            enabled,
            registration_id: None,
            source: LayerSource::File { path },
        }
    }
}

fn valid_file_path(path: &std::path::Path) -> bool {
    path.is_absolute() && path.to_str().is_some() && path.as_os_str().len() <= 4096
}

impl LayerSource {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::File { path } if valid_file_path(path) => Ok(()),
            Self::Text { text } if !text.trim().is_empty() && text.len() <= 4096 => Ok(()),
            Self::File { .. } => {
                Err("Instruction file path must be absolute UTF-8 and at most 4096 bytes")
            }
            Self::Text { .. } => Err("Instruction text must be nonempty and at most 4096 bytes"),
        }
    }

    pub(crate) fn observe_with_project_limit(
        &self,
        project: bool,
    ) -> Result<String, shellboy_protocol::thread_reply::InstructionWarningReason> {
        match self {
            Self::File { path } if project => read_bounded(path, MAX_INSTRUCTION_BYTES),
            _ => self.observe(),
        }
    }

    pub(crate) fn observe(
        &self,
    ) -> Result<String, shellboy_protocol::thread_reply::InstructionWarningReason> {
        match self {
            Self::File { path } => read_bounded(path, 8192),
            Self::Text { text } => Ok(text.clone()),
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) fn static_layers(paths: &[PathBuf]) -> Vec<CaptureLayer> {
    paths
        .iter()
        .enumerate()
        .map(|(i, path)| Layer {
            id: format!("static-{i}"),
            owner: "user".into(),
            order: i as i64,
            enabled: true,
            source: LayerSource::File { path: path.clone() },
            registration_id: None,
        })
        .map(CaptureLayer::from)
        .collect()
}

const MAX_INSTRUCTION_BYTES: u64 = 8 * 1024 * 1024;
#[derive(Clone, Debug)]
pub struct InstructionSnapshot {
    pub source_path: PathBuf,
    pub body: Arc<str>,
    pub hash: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
}
#[derive(Clone)]
pub struct InstructionLoader {
    workers: Arc<Semaphore>,
    worker_capacity: usize,
    timeout: Duration,
    #[cfg(test)]
    queued_probe: Arc<std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>>,
}
impl InstructionLoader {
    pub fn new(config: &Config) -> Self {
        Self {
            workers: Arc::new(Semaphore::new(config.workers.control_file)),
            worker_capacity: config.workers.control_file,
            timeout: Duration::from_millis(config.io.file_prepare_timeout_ms),
            #[cfg(test)]
            queued_probe: Arc::default(),
        }
    }
    pub async fn wait_idle(&self) -> Result<(), ApiError> {
        let count = u32::try_from(self.worker_capacity).map_err(|_| {
            ApiError::new(
                ErrorCode::ConfigInvalid,
                "Control-file worker count exceeds supported capacity",
            )
        })?;
        let _all = self
            .workers
            .clone()
            .acquire_many_owned(count)
            .await
            .map_err(|_| failed("Control-file workers closed during shutdown"))?;
        Ok(())
    }
    /// The file workers, and a signal sent when the next `file_work` call
    /// finds every worker busy and starts waiting.
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(test)]
    pub(crate) fn file_work_queued_for_test(
        &self,
    ) -> (Arc<Semaphore>, tokio::sync::oneshot::Receiver<()>) {
        let (queued, receiver) = tokio::sync::oneshot::channel();
        *self.queued_probe.lock().unwrap() = Some(queued);
        (self.workers.clone(), receiver)
    }
    /// Reuse the existing control-file admission; no DB connection may enter it.
    pub(crate) async fn file_work<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let deadline = tokio::time::Instant::now() + self.timeout;
        #[cfg(test)]
        if self.workers.available_permits() == 0
            && let Some(queued) = self.queued_probe.lock().unwrap().take()
        {
            let _ = queued.send(());
        }
        let permit = tokio::time::timeout_at(deadline, self.workers.clone().acquire_owned())
            .await
            .map_err(|_| failed("Control file worker deadline exceeded"))?
            .map_err(|_| failed("Control file worker closed"))?;
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        });
        tokio::time::timeout_at(deadline, task).await
            .map_err(|_| failed("Control file preparation timed out; the underlying file task may still be running"))?
            .map_err(|_| failed("Control file worker failed"))?
    }
    /// The owned permit lives in the actual blocking task even after timeout.
    pub async fn prepare(
        &self,
        cwd: PathBuf,
        source_path: PathBuf,
    ) -> Result<Option<InstructionSnapshot>, ApiError> {
        self.file_work(move || load_project(&cwd, source_path))
            .await
    }
    /// Compose all explicitly configured files in the existing bounded file lane.
    pub(crate) async fn prepare_head(
        &self,
        cwd: PathBuf,
        source_path: PathBuf,
        project_enabled: bool,
        extra: Vec<CaptureLayer>,
        components: Vec<Layer>,
        preamble: &str,
    ) -> Result<
        (
            CapturedHead,
            Vec<shellboy_protocol::thread_reply::InstructionWarning>,
        ),
        ApiError,
    > {
        let local = if project_enabled {
            self.prepare(cwd, source_path).await?
        } else {
            self.file_work(move || validate_cwd(&cwd)).await?;
            None
        };
        let mut head = CapturedHead {
            preamble: Some(preamble.into()),
            local_hash: local.as_ref().map(|s| s.hash.clone()),
            local: local.map(|s| s.body.to_string()),
            components: Vec::new(),
            extra: Vec::new(),
        };
        if extra.is_empty() && components.is_empty() {
            return Ok((head, Vec::new()));
        }
        self.file_work(move || {
            let mut warnings = Vec::new();
            head.extra = capture_layers(extra, &mut warnings);
            head.components = capture_layers(
                components.into_iter().map(CaptureLayer::from),
                &mut warnings,
            );
            Ok((head, warnings))
        })
        .await
    }
}

fn validate_cwd(cwd: &std::path::Path) -> Result<(), ApiError> {
    let meta = std::fs::metadata(cwd)
        .map_err(|_| failed("Thread cwd is missing or unreadable; change cwd then retry"))?;
    if !meta.is_dir() {
        return Err(failed("Thread cwd is not a directory"));
    }
    Ok(())
}

pub(crate) fn load_project(
    cwd: &std::path::Path,
    source_path: PathBuf,
) -> Result<Option<InstructionSnapshot>, ApiError> {
    validate_cwd(cwd)?;
    let meta = match std::fs::metadata(&source_path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(_) => {
            return Err(failed(
                "AGENTS.md exists but cannot be inspected; fix access then retry",
            ));
        }
    };
    if !meta.is_file() {
        return Err(failed("AGENTS.md is not a readable regular file"));
    }
    if meta.len() > MAX_INSTRUCTION_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "AGENTS.md exceeds the 8 MiB instruction limit",
        ));
    }
    read_snapshot(source_path, meta).map(Some)
}

fn capture_layers(
    layers: impl IntoIterator<Item = CaptureLayer>,
    warnings: &mut Vec<shellboy_protocol::thread_reply::InstructionWarning>,
) -> Vec<CapturedLayer> {
    layers
        .into_iter()
        .filter_map(
            |CaptureLayer {
                 layer,
                 launch_provided,
             }| {
                if !layer.enabled {
                    return None;
                }
                let launch_provided = launch_provided.then_some(true);
                let path = match &layer.source {
                    LayerSource::File { path } => Some(path.clone()),
                    LayerSource::Text { .. } => None,
                };
                match layer.source.observe() {
                    Ok(body) => Some(CapturedLayer {
                        metadata: FileMetadata {
                            id: Some(layer.id),
                            owner: Some(layer.owner),
                            order: Some(layer.order),
                            registration_id: layer.registration_id,
                            hash: crate::digest::sha256_hex(&body),
                            bytes: body.len(),
                            path,
                            launch_provided,
                        },
                        body,
                    }),
                    Err(reason) => {
                        warnings.push(shellboy_protocol::thread_reply::InstructionWarning {
                            path: path.expect("file read warning"),
                            reason,
                            hint: None,
                            launch_provided,
                        });
                        None
                    }
                }
            },
        )
        .collect()
}

pub(crate) fn decode_warnings(
    value: Option<&str>,
) -> Vec<shellboy_protocol::thread_reply::InstructionWarning> {
    let mut warnings: Vec<shellboy_protocol::thread_reply::InstructionWarning> = value
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default();
    for warning in &mut warnings {
        warning.hint = Some(instruction_hint(warning.reason).into());
    }
    warnings
}

fn instruction_hint(
    reason: shellboy_protocol::thread_reply::InstructionWarningReason,
) -> &'static str {
    use shellboy_protocol::thread_reply::InstructionWarningReason::*;
    match reason {
        NotFound => "Check the configured instruction file path.",
        PermissionDenied => "Check that the owner can read the instruction file.",
        IoFailed => "Check whether the instruction file is readable from this host.",
        NotRegularFile => "Point the instruction setting at a regular file.",
        InputLimit => "Reduce the instruction file size.",
        InvalidUtf8 => "Save the instruction file as UTF-8.",
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn saved_instruction_warnings_get_one_action_for_each_reason() {
    for (reason, action) in [
        ("not_found", "Check the configured instruction file path."),
        (
            "permission_denied",
            "Check that the owner can read the instruction file.",
        ),
        (
            "io_failed",
            "Check whether the instruction file is readable from this host.",
        ),
        (
            "not_regular_file",
            "Point the instruction setting at a regular file.",
        ),
        ("input_limit", "Reduce the instruction file size."),
        ("invalid_utf8", "Save the instruction file as UTF-8."),
    ] {
        let saved = serde_json::json!([{ "path": "instructions.md", "reason": reason }]);
        let warnings = decode_warnings(Some(&saved.to_string()));
        assert_eq!(
            serde_json::to_value(warnings).unwrap(),
            serde_json::json!([
                { "path": "instructions.md", "reason": reason, "hint": action }
            ])
        );
    }
}

fn read_bounded(
    path: &std::path::Path,
    limit: u64,
) -> Result<String, shellboy_protocol::thread_reply::InstructionWarningReason> {
    use shellboy_protocol::thread_reply::InstructionWarningReason as Reason;
    let io_reason = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::NotFound => Reason::NotFound,
        std::io::ErrorKind::PermissionDenied => Reason::PermissionDenied,
        _ => Reason::IoFailed,
    };
    if !std::fs::metadata(path).map_err(io_reason)?.is_file() {
        return Err(Reason::NotRegularFile);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(io_reason)?;
    if bytes.len() as u64 > limit {
        return Err(Reason::InputLimit);
    }
    String::from_utf8(bytes).map_err(|_| Reason::InvalidUtf8)
}

// Keep the stat/read boundary explicit: file changes between them must not
// let observed attributes substitute for the captured body/hash.
fn read_snapshot(
    source_path: PathBuf,
    meta: std::fs::Metadata,
) -> Result<InstructionSnapshot, ApiError> {
    let modified = meta.modified().ok();
    // The driver persists and reuses a Turn's fixed snapshot. A new
    // Turn reads current bytes; history_bytes belongs to API replay.
    // Limit the read itself too: a file can grow after metadata was read.
    use std::io::Read;
    let file = std::fs::File::open(&source_path)
        .map_err(|_| failed("AGENTS.md cannot be opened; fix access then retry"))?;
    let mut bytes = Vec::new();
    file.take(MAX_INSTRUCTION_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("AGENTS.md read failed; fix access then retry"))?;
    if bytes.len() as u64 > MAX_INSTRUCTION_BYTES {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "AGENTS.md grew past its byte limit",
        ));
    }
    let body = String::from_utf8(bytes).map_err(|_| failed("AGENTS.md must contain UTF-8 text"))?;
    let hash = Sha256::digest(body.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let captured_size = body.len() as u64;
    let snapshot = InstructionSnapshot {
        source_path: source_path.clone(),
        body: Arc::from(body),
        hash,
        size: captured_size,
        modified,
    };
    Ok(snapshot)
}

fn failed(message: &str) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, message)
        .hint("Correct the path or access permissions and explicitly retry this Run")
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[tokio::test]
    async fn shared_file_work_holds_existing_permit_until_real_exit() {
        crate::test_watchdog::watchdog("control-file observation admission", async {
            let mut config = Config::default();
            config.workers.control_file = 1;
            let loader = InstructionLoader::new(&config);
            let (entered, ready) = tokio::sync::oneshot::channel();
            let (release, gate) = std::sync::mpsc::channel();
            let worker = loader.clone();
            let pending = tokio::spawn(async move {
                worker
                    .file_work(move || {
                        entered.send(()).unwrap();
                        gate.recv().unwrap();
                        Ok(7)
                    })
                    .await
            });
            ready.await.unwrap();
            assert_eq!(loader.workers.available_permits(), 0);
            release.send(()).unwrap();
            assert_eq!(pending.await.unwrap().unwrap(), 7);
            loader.wait_idle().await.unwrap();
            assert_eq!(loader.workers.available_permits(), 1);
        })
        .await
        .unwrap();
    }

    #[test]
    fn stat_read_race_size_describes_captured_body_and_growth_stays_bounded() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("AGENTS.md");
        std::fs::write(&path, "old").unwrap();
        let observed = std::fs::metadata(&path).unwrap();
        // Inject a change at the exact metadata/read boundary without racing a
        // scheduler or relying on filesystem timestamp resolution.
        std::fs::write(&path, "新しい captured bytes").unwrap();
        let snapshot = read_snapshot(path.clone(), observed).unwrap();
        assert_eq!(&*snapshot.body, "新しい captured bytes");
        assert_eq!(snapshot.size, snapshot.body.len() as u64);
        assert_eq!(
            snapshot.hash,
            "36c18882fd4215c6d604a3984152a629f151b8b006d905b8eb65aaa67621b7b7"
        );
        let observed = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, vec![b'x'; MAX_INSTRUCTION_BYTES as usize + 1]).unwrap();
        assert_eq!(
            read_snapshot(path, observed).unwrap_err().code,
            ErrorCode::InputLimit
        );
    }
}

/// Saved structured body, not live filesystem data; same-Turn replay never re-reads files.
const BUNDLE_HASH_PREFIX: &str = "instruction-bundle-v1:sha256:";
const BUNDLE_BODY_PREFIX: &str = "shellboy-saved-instruction-bundle-v1\n";

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CapturedHead {
    pub(crate) preamble: Option<String>,
    #[serde(default)]
    pub(crate) extra: Vec<CapturedLayer>,
    pub(crate) local: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) local_hash: Option<String>,
    #[serde(default)]
    pub(crate) components: Vec<CapturedLayer>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CapturedLayer {
    #[serde(flatten)]
    metadata: FileMetadata,
    pub(crate) body: String,
}

// The declared Rust field names are also their persisted JSON keys.
macro_rules! file_metadata {
    ($($(#[$attr:meta])* $vis:vis $field:ident: $ty:ty),+ $(,)?) => {
        #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub(crate) struct FileMetadata {
            $($(#[$attr])* $vis $field: $ty),+
        }
        const METADATA_FIELDS: &[&str] = &[$(stringify!($field)),+];
    };
}

file_metadata! {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    registration_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch_provided: Option<bool>,
    #[serde(default)]
    hash: String,
    #[serde(default)]
    bytes: usize,
}

#[derive(PartialEq, Eq, serde::Serialize)]
pub(crate) struct FileFacts {
    path: String,
    hash: Option<String>,
    present: bool,
    extra: Vec<(PathBuf, String)>,
}

impl FileFacts {
    fn new<'a>(
        path: String,
        hash: Option<String>,
        present: bool,
        extra: impl Iterator<Item = &'a FileMetadata>,
    ) -> Self {
        Self {
            path,
            hash,
            present,
            extra: extra
                .filter_map(|file| Some((file.path.clone()?, file.hash.clone())))
                .collect(),
        }
    }

    pub(crate) fn any_present(&self) -> bool {
        self.present || !self.extra.is_empty()
    }
}

impl CapturedHead {
    pub(crate) fn encode(&self) -> (String, String) {
        let body = format!(
            "{BUNDLE_BODY_PREFIX}{}",
            serde_json::to_string(self).expect("captured head serializes")
        );
        let hash = format!("{BUNDLE_HASH_PREFIX}{}", crate::digest::sha256_hex(&body));
        (body, hash)
    }

    pub(crate) fn decode(body: String, hash: &str, observed: bool) -> Result<Self, ApiError> {
        if hash.starts_with(BUNDLE_HASH_PREFIX) {
            return body
                .strip_prefix(BUNDLE_BODY_PREFIX)
                .and_then(|s| serde_json::from_str(s).ok())
                .ok_or_else(|| failed("Invalid saved instruction head"));
        }
        Ok(Self {
            local: observed.then_some(body),
            ..Self::default()
        })
    }

    pub(crate) fn file_facts(&self, path: String) -> FileFacts {
        FileFacts::new(
            path,
            self.local_hash.clone(),
            self.local.is_some(),
            self.extra
                .iter()
                .chain(&self.components)
                .map(|file| &file.metadata),
        )
    }

    pub(crate) fn file_metadata(&self) -> Vec<&FileMetadata> {
        self.extra.iter().map(|file| &file.metadata).collect()
    }
}

impl CapturedLayer {
    pub(crate) fn path(&self) -> Option<&std::path::Path> {
        self.metadata.path.as_deref()
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub(crate) enum PageLayer<'a> {
    Project,
    Layer {
        thread: bool,
        launch: bool,
        owner: &'a str,
        id: &'a str,
        registration: Option<&'a str>,
    },
}

enum FileSnapshot<'a> {
    Exact(&'a str),
    Latest(&'a str),
    Page(&'a str, &'a str),
}

struct ProjectedFiles {
    local_hash: Option<String>,
    local_present: bool,
    extra: Vec<FileMetadata>,
    thread_files: Vec<FileMetadata>,
    applied: Vec<bool>,
}

// Select either an exact snapshot for comparison or the latest for Thread details.
// SQLite projects metadata without returning any instruction text to Rust.
fn projected_files(
    db: &rusqlite::Connection,
    source: FileSnapshot<'_>,
) -> rusqlite::Result<Option<ProjectedFiles>> {
    use rusqlite::OptionalExtension;
    static QUERY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let fields = METADATA_FIELDS
            .iter()
            .map(|key| format!("'{key}', value -> '$.{key}'"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("
WITH saved AS (
    SELECT body, content_hash, observed_size FROM instruction_snapshot WHERE id = COALESCE(?1, (
        SELECT instruction_snapshot_id FROM turn WHERE thread_id=?2 AND instruction_snapshot_id IS NOT NULL
        ORDER BY created_at DESC,rowid DESC LIMIT 1
    ))
), document AS (
    SELECT content_hash, observed_size, substr(content_hash,1,length(?3))=?3 AS bundled,
           CASE WHEN substr(content_hash,1,length(?3))=?3 AND substr(body,1,length(?4))=?4
                          AND json_valid(substr(body,length(?4)+1))
                THEN substr(body,length(?4)+1) END AS doc
    FROM saved
), projected AS (
    SELECT *, CASE WHEN bundled THEN COALESCE(json_type(doc, '$.local') = 'text',0)
                   ELSE observed_size IS NOT NULL END AS local_present
    FROM document
)
SELECT CASE WHEN bundled THEN CASE WHEN json_type(doc, '$.local_hash') = 'text'
                                  THEN doc ->> '$.local_hash' END
            WHEN observed_size IS NOT NULL THEN content_hash END,
       local_present,
       CASE WHEN ?5 IS NOT NULL OR NOT bundled THEN '[]' WHEN json_type(doc, '$.extra') = 'array' THEN (
           SELECT json_group_array(CASE WHEN type = 'object' AND (value -> '$.path') IS NOT NULL THEN json_object({fields}) END)
           FROM json_each(doc, '$.extra') WHERE CASE WHEN type = 'object' THEN json_type(value, '$.path') IS NOT NULL ELSE 1 END
       ) END,
       CASE WHEN ?1 IS NOT NULL AND bundled AND json_type(doc, '$.local') = 'text'
                     AND json_type(doc, '$.local_hash') IS NULL
            THEN doc ->> '$.local' END,
       CASE WHEN ?1 IS NOT NULL THEN (
           SELECT json_group_array(json_object({fields})) FROM json_each(doc, '$.components')
           WHERE CASE WHEN type = 'object' THEN json_type(value, '$.path') = 'text' ELSE 0 END
       ) END,
       CASE WHEN ?5 IS NOT NULL THEN (
           WITH page_keys AS MATERIALIZED (
               SELECT key AS position, value ->> '$.scope' AS scope,
                      value ->> '$.thread' AS thread, value ->> '$.owner' AS owner,
                      value ->> '$.id' AS id, value ->> '$.registration' AS registration,
                      value ->> '$.launch' AS launch
               FROM json_each(?5)
           ), sections(thread, path) AS (VALUES (0, '$.extra'), (1, '$.components')),
           matches AS MATERIALIZED (
               -- Keep the manifest walks outside the page-key lookup.
               SELECT DISTINCT page.position
               FROM sections
               CROSS JOIN json_each(doc, sections.path) AS entry
               CROSS JOIN page_keys AS page
               WHERE entry.type = 'object'
                 AND page.thread = sections.thread
                 AND page.owner = entry.value ->> '$.owner'
                 AND page.id = entry.value ->> '$.id'
                 AND page.registration IS entry.value ->> '$.registration_id'
                 AND page.launch = COALESCE(entry.value ->> '$.launch_provided',0)
           )
           SELECT json_group_array(
               CASE WHEN page.scope = 'project' THEN local_present ELSE matches.position IS NOT NULL END
               ORDER BY page.position
           )
           FROM page_keys AS page LEFT JOIN matches USING (position)
       ) END
FROM projected")
    });
    let (snapshot, thread, page) = match source {
        FileSnapshot::Exact(id) => (Some(id), None, None),
        FileSnapshot::Latest(thread) => (None, Some(thread), None),
        FileSnapshot::Page(thread, page) => (None, Some(thread), Some(page)),
    };
    let row = db
        .query_row(
            &QUERY,
            (
                snapshot,
                thread,
                BUNDLE_HASH_PREFIX,
                BUNDLE_BODY_PREFIX,
                page,
            ),
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(
        |(local_hash, local_present, extra, legacy_local, thread_files, applied)| {
            Some(ProjectedFiles {
                local_hash: local_hash.or_else(|| legacy_local.map(crate::digest::sha256_hex)),
                local_present,
                applied: match applied {
                    Some(flags) => serde_json::from_str::<Vec<u8>>(&flags)
                        .ok()?
                        .into_iter()
                        .map(|flag| flag != 0)
                        .collect(),
                    None => Vec::new(),
                },
                extra: serde_json::from_str(extra.as_deref()?).ok()?,
                thread_files: thread_files
                    .as_deref()
                    .and_then(|value| serde_json::from_str(value).ok())
                    .unwrap_or_default(),
            })
        },
    ))
}

pub(crate) fn latest_page_membership(
    db: &rusqlite::Connection,
    thread: &str,
    page: &[PageLayer<'_>],
) -> rusqlite::Result<Vec<bool>> {
    if page.is_empty() {
        return Ok(Vec::new());
    }
    let keys = serde_json::to_string(page).expect("layer identities encode");
    Ok(projected_files(db, FileSnapshot::Page(thread, &keys))?
        .map_or_else(|| vec![false; page.len()], |saved| saved.applied))
}

pub(crate) fn saved_file_facts(
    db: &rusqlite::Connection,
    snapshot: &str,
    path: String,
) -> rusqlite::Result<Option<FileFacts>> {
    Ok(
        projected_files(db, FileSnapshot::Exact(snapshot))?.map(|files| {
            FileFacts::new(
                path,
                files.local_hash,
                files.local_present,
                files.extra.iter().chain(&files.thread_files),
            )
        }),
    )
}

pub(crate) fn latest_global_metadata(
    db: &rusqlite::Connection,
    thread: &str,
) -> rusqlite::Result<Vec<FileMetadata>> {
    Ok(projected_files(db, FileSnapshot::Latest(thread))?
        .map_or_else(Vec::new, |files| files.extra))
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn released_bundle_compares_equal_until_a_file_changes() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("AGENTS.md");
    let global = root.path().join("global.md");
    let original = "original project instructions";
    let common = "unchanged global instructions";
    std::fs::write(&local, original).unwrap();
    std::fs::write(&global, common).unwrap();
    let db = rusqlite::Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    let path = local.to_str().unwrap();
    let loader = InstructionLoader::new(&Config::default());
    let capture = || {
        loader.prepare_head(
            root.path().into(),
            local.clone(),
            true,
            vec![
                Layer {
                    id: "user.migrated-0".into(),
                    owner: "user".into(),
                    registration_id: None,
                    enabled: true,
                    order: 0,
                    source: LayerSource::File {
                        path: global.clone(),
                    },
                }
                .into(),
            ],
            Vec::new(),
            "preamble",
        )
    };
    // Copied verbatim from an isolated v0.21.0 owner with synthetic source files.
    let body = include_str!("../tests/fixtures/instructions/v0.21.0-bundle");
    let hash = include_str!("../tests/fixtures/instructions/v0.21.0-content-hash");
    db.execute("INSERT INTO instruction_snapshot(id,source_path,content_hash,body,observed_size,created_at) VALUES('released',?1,?2,?3,?4,'1')",
        (path, hash, body, body.len() as i64)).unwrap();
    let mut before = saved_file_facts(&db, "released", path.into())
        .unwrap()
        .unwrap();
    // Relocate the captured global file for this test without altering the saved bytes.
    let [(recorded_path, _)] = before.extra.as_mut_slice() else {
        panic!("released global file was not recovered");
    };
    assert!(recorded_path.ends_with("global.md"));
    *recorded_path = global.clone();
    let (same, _) = capture().await.unwrap();
    assert!(before == same.file_facts(path.into()));
    std::fs::write(&local, "edited project instructions").unwrap();
    let (edited, _) = capture().await.unwrap();
    assert!(before != edited.file_facts(path.into()));
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[tokio::test]
async fn thread_details_project_the_latest_global_file_metadata_without_bodies() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    crate::storage::bootstrap_current(&db).unwrap();
    db.execute_batch("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('thread','/','/AGENTS.md','fixture','fixture','1');
        INSERT INTO run(id,thread_id,state,created_at) VALUES('run','thread','completed','1');").unwrap();
    let prepare = |turn: &str, body: &str, hash: &str| {
        db.execute("INSERT INTO instruction_snapshot(id,source_path,content_hash,body,created_at) VALUES(?1,'/AGENTS.md',?2,?3,?1)", (turn, hash, body)).unwrap();
        db.execute("INSERT INTO turn(id,thread_id,run_id,state,created_at,instruction_snapshot_id) VALUES(?1,'thread','run','completed',?1,?1)", [turn]).unwrap();
    };
    let root = tempfile::tempdir().unwrap();
    let common = root.path().join("common.md");
    std::fs::write(&common, "private body").unwrap();
    let (head, _) = InstructionLoader::new(&Config::default())
        .prepare_head(
            root.path().into(),
            root.path().join("AGENTS.md"),
            true,
            static_layers(std::slice::from_ref(&common)),
            vec![],
            "preamble",
        )
        .await
        .unwrap();
    let (body, hash) = head.encode();
    prepare("1", &body, &hash);
    let details = crate::control::db::thread_details(&db, "thread").unwrap();
    let sources = details.instruction_sources.unwrap();
    let file = sources["extra"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == common.to_str().unwrap())
        .unwrap();
    assert!(file.get("body").is_none());

    // A truncated saved record must not leak the previous Turn's metadata.
    let truncated = &body[..body.len() - 1];
    prepare("2", truncated, &hash);
    let details = crate::control::db::thread_details(&db, "thread").unwrap();
    assert!(details.instruction_sources.is_none());
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod extra_tests {
    use super::*;

    fn layers(paths: Vec<PathBuf>) -> Vec<CaptureLayer> {
        paths
            .into_iter()
            .enumerate()
            .map(|(i, path)| Layer {
                id: format!("user.test-{i}"),
                owner: "user".into(),
                registration_id: None,
                order: i as i64,
                enabled: true,
                source: LayerSource::File { path },
            })
            .map(CaptureLayer::from)
            .collect()
    }

    #[tokio::test]
    async fn extra_instructions_are_explicit_ordered_stable_and_refreshed_only_on_prepare() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("AGENTS.md");
        let one = root.path().join("client.md");
        let two = root.path().join("user.md");
        std::fs::write(&local, "thread role").unwrap();
        std::fs::write(&one, "client guide").unwrap();
        std::fs::write(&two, "user guide").unwrap();
        let loader = InstructionLoader::new(&Config::default());
        let no_extra = loader
            .prepare_head(
                root.path().into(),
                local.clone(),
                true,
                vec![],
                vec![],
                "preamble",
            )
            .await
            .unwrap()
            .0;
        assert_eq!(no_extra.local.as_deref(), Some("thread role"));
        let first = loader
            .prepare_head(
                root.path().into(),
                local.clone(),
                true,
                layers(vec![one.clone(), two.clone()]),
                vec![],
                "preamble",
            )
            .await
            .unwrap()
            .0;
        let same = loader
            .prepare_head(
                root.path().into(),
                local.clone(),
                true,
                layers(vec![one.clone(), two.clone()]),
                vec![],
                "preamble",
            )
            .await
            .unwrap()
            .0;
        let facts = |head: &CapturedHead| head.file_facts(local.display().to_string());
        assert!(facts(&first) == facts(&same));
        assert_eq!(first.extra[0].body, "client guide");
        assert_eq!(first.extra[1].body, "user guide");
        assert_eq!(first.local.as_deref(), Some("thread role"));
        std::fs::write(&one, "changed").unwrap();
        let next = loader
            .prepare_head(
                root.path().into(),
                local.clone(),
                true,
                layers(vec![one.clone(), two]),
                vec![],
                "preamble",
            )
            .await
            .unwrap()
            .0;
        assert!(facts(&next) != facts(&first));
        assert_eq!(next.extra[0].body, "changed");
        assert_eq!(first.extra[0].body, "client guide");
        std::fs::remove_file(&local).unwrap();
        let missing_local = loader
            .prepare_head(
                root.path().into(),
                local,
                true,
                layers(vec![one]),
                vec![],
                "preamble",
            )
            .await
            .unwrap()
            .0;
        assert!(missing_local.local.is_none());
    }

    #[tokio::test]
    async fn extra_instructions_skip_bad_files_and_keep_good_files_in_order() {
        use shellboy_protocol::thread_reply::InstructionWarningReason::*;
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        std::fs::write(path("one"), "first").unwrap();
        std::fs::write(path("two"), vec![b'a'; 8192]).unwrap();
        std::fs::write(path("big"), vec![b'a'; 8193]).unwrap();
        std::fs::write(path("invalid"), [255]).unwrap();
        let loader = InstructionLoader::new(&Config::default());
        let (snapshot, warnings) = loader
            .prepare_head(
                root.path().into(),
                path("AGENTS.md"),
                true,
                layers(vec![
                    path("missing"),
                    path("one"),
                    path("big"),
                    root.path().into(),
                    path("invalid"),
                    path("two"),
                ]),
                vec![],
                "preamble",
            )
            .await
            .unwrap();
        assert_eq!(
            warnings
                .into_iter()
                .map(|w| (w.path, w.reason))
                .collect::<Vec<_>>(),
            vec![
                (path("missing"), NotFound),
                (path("big"), InputLimit),
                (root.path().into(), NotRegularFile),
                (path("invalid"), InvalidUtf8)
            ]
        );
        let body = snapshot;
        assert_eq!(body.extra[0].body, "first");
        assert_eq!(body.extra[1].metadata.bytes, 8192);
        assert_eq!(body.extra.len(), 2);
        assert!(body.local.is_none());
    }

    /// A body that looks like a saved bundle stays literal text: only the saved
    /// hash kind decides how a snapshot is read, never the body's JSON fields.
    #[test]
    fn raw_json_and_a_saved_raw_snapshot_never_become_internal_bundles() {
        for body in [
            r#"{"shellboy_instruction_bundle_v1":true,"local":"must remain literal JSON"}"#,
            r#"{"shellboy_instruction_bundle_v1":true,"extra":[{"path":"fake","body":"not an instruction source"}]}"#,
            "shellboy-saved-instruction-bundle-v1\n{\"extra\":[],\"local\":\"literal prefix\"}",
        ] {
            let head = CapturedHead {
                local: Some(body.to_owned()),
                ..CapturedHead::default()
            };
            let (saved, hash) = head.encode();
            assert_eq!(CapturedHead::decode(saved, &hash, true).unwrap(), head);
            let raw = CapturedHead::decode(body.to_owned(), &crate::digest::sha256_hex(body), true)
                .unwrap();
            assert_eq!(raw, head, "{body}");
        }
    }

    #[test]
    fn instruction_layers_require_bounded_absolute_paths() {
        assert!(Config::parse("instruction_layers=[]").is_err());
    }
}
