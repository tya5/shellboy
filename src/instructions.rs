//! Turn-scoped AGENTS.md snapshots using bounded control-file workers.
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
    pub owner: LayerOwner,
    pub order: i64,
    pub source: LayerSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerOwner {
    User,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(tag = "inclusion", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayerSource {
    Full { path: PathBuf },
}

impl Layer {
    pub(crate) fn validate_global(&self) -> Result<(), &'static str> {
        let prefix = match self.owner {
            LayerOwner::User => "user.",
        };
        if self.id.len() > 256
            || self.id == "user.agents"
            || !self.id.strip_prefix(prefix).is_some_and(|tail| {
                !tail.is_empty()
                    && tail
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            })
        {
            return Err("instruction layer ID must be qualified by its owner");
        }
        let LayerSource::Full { path } = &self.source;
        if !path.is_absolute() || path.to_str().is_none() || path.as_os_str().len() > 4096 {
            return Err("instruction file path must be absolute UTF-8 and at most 4096 bytes");
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
pub(crate) struct ComponentLayer {
    pub(crate) id: String,
    pub(crate) body: String,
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
}
impl InstructionLoader {
    pub fn new(config: &Config) -> Self {
        Self {
            workers: Arc::new(Semaphore::new(config.workers.control_file)),
            worker_capacity: config.workers.control_file,
            timeout: Duration::from_millis(config.io.file_prepare_timeout_ms),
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
    /// Reuse the existing control-file admission; no DB connection may enter it.
    pub(crate) async fn file_work<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let deadline = tokio::time::Instant::now() + self.timeout;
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
        self.file_work(move || {
            let meta = std::fs::metadata(&cwd).map_err(|_| {
                failed("Thread cwd is missing or unreadable; change cwd then retry")
            })?;
            if !meta.is_dir() {
                return Err(failed("Thread cwd is not a directory"));
            }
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
        })
        .await
    }
    /// Compose all explicitly configured files in the existing bounded file lane.
    pub(crate) async fn prepare_with_global_layers(
        &self,
        cwd: PathBuf,
        source_path: PathBuf,
        mut extra: Vec<Layer>,
        components: Vec<ComponentLayer>,
    ) -> Result<
        (
            Option<InstructionSnapshot>,
            Vec<crate::protocol::InstructionWarning>,
        ),
        ApiError,
    > {
        let local = self.prepare(cwd, source_path.clone()).await?;
        if extra.is_empty() && components.is_empty() {
            return Ok((local, Vec::new()));
        }
        self.file_work(move || {
            let mut files = Vec::new();
            let mut warnings = Vec::new();
            extra.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
            for layer in extra {
                let LayerSource::Full { path } = layer.source;
                match read_extra(&path) {
                    Ok(body) => files.push(serde_json::json!({
                        "id": layer.id, "owner": layer.owner, "order": layer.order,
                        "inclusion": "full", "path": path, "hash": crate::digest::sha256_hex(&body),
                        "bytes": body.len(), "body": body,
                    })),
                    Err(reason) => warnings.push(crate::protocol::InstructionWarning {
                        path,
                        reason,
                        hint: None,
                    }),
                }
            }
            if files.is_empty() && components.is_empty() {
                return Ok((local, warnings));
            }
            let body = format!(
                "{}{}",
                BUNDLE_BODY_PREFIX,
                serde_json::json!({"extra":files,"local":local.as_ref().map(|s|s.body.as_ref()), "components": components})
            );
            Ok((
                Some(InstructionSnapshot {
                    source_path,
                    hash: format!("{BUNDLE_HASH_PREFIX}{}", crate::digest::sha256_hex(&body)),
                    size: body.len() as u64,
                    body: Arc::from(body),
                    modified: None,
                }),
                warnings,
            ))
        })
        .await
    }
}
pub(crate) fn decode_warnings(value: Option<&str>) -> Vec<crate::protocol::InstructionWarning> {
    let mut warnings: Vec<crate::protocol::InstructionWarning> = value
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default();
    for warning in &mut warnings {
        warning.hint = Some(instruction_hint(warning.reason).into());
    }
    warnings
}

fn instruction_hint(reason: crate::protocol::InstructionWarningReason) -> &'static str {
    use crate::protocol::InstructionWarningReason::*;
    match reason {
        NotFound => "Check the configured instruction file path.",
        PermissionDenied => "Check that the owner can read the instruction file.",
        IoFailed => "Check whether the instruction file is readable from this host.",
        NotRegularFile => "Point the instruction setting at a regular file.",
        InputLimit => "Reduce the instruction file size.",
        InvalidUtf8 => "Save the instruction file as UTF-8.",
    }
}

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

fn read_extra(path: &std::path::Path) -> Result<String, crate::protocol::InstructionWarningReason> {
    use crate::protocol::InstructionWarningReason as Reason;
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
        .and_then(|f| f.take(8193).read_to_end(&mut bytes))
        .map_err(io_reason)?;
    if bytes.len() > 8192 {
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

/// The hash namespace is persisted by the writer; raw snapshots always have a bare SHA-256.
/// Never inspect user text to determine the saved snapshot's kind.
pub(crate) fn saved_body(body: String, hash: &str) -> String {
    if hash.starts_with(BUNDLE_HASH_PREFIX) {
        body
    } else {
        format!(
            "{}{}",
            BUNDLE_BODY_PREFIX,
            serde_json::json!({"extra":[],"local":body})
        )
    }
}
pub(crate) fn freeze_head(
    prepared: Option<&InstructionSnapshot>,
    preamble: &str,
) -> (String, String) {
    let mut captured = prepared
        .map(|snapshot| saved_body(snapshot.body.to_string(), &snapshot.hash))
        .as_deref()
        .and_then(bundle)
        .unwrap_or_else(|| serde_json::json!({"extra": [], "local": null}));
    captured["preamble"] = preamble.into();
    let body = format!("{BUNDLE_BODY_PREFIX}{captured}");
    let hash = format!("{BUNDLE_HASH_PREFIX}{}", crate::digest::sha256_hex(&body));
    (body, hash)
}

pub(crate) fn has_saved_body(hash: &str, observed: bool) -> bool {
    observed || hash.starts_with(BUNDLE_HASH_PREFIX)
}

pub(crate) fn bundle(body: &str) -> Option<serde_json::Value> {
    serde_json::from_str(body.strip_prefix(BUNDLE_BODY_PREFIX)?).ok()
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    fn layers(paths: Vec<PathBuf>) -> Vec<Layer> {
        paths
            .into_iter()
            .enumerate()
            .map(|(i, path)| Layer {
                id: format!("user.test-{i}"),
                owner: LayerOwner::User,
                order: i as i64,
                source: LayerSource::Full { path },
            })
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
            .prepare_with_global_layers(root.path().into(), local.clone(), vec![], vec![])
            .await
            .unwrap()
            .0
            .unwrap();
        assert_eq!(&*no_extra.body, "thread role");
        let first = loader
            .prepare_with_global_layers(
                root.path().into(),
                local.clone(),
                layers(vec![one.clone(), two.clone()]),
                vec![],
            )
            .await
            .unwrap()
            .0
            .unwrap();
        let same = loader
            .prepare_with_global_layers(
                root.path().into(),
                local.clone(),
                layers(vec![one.clone(), two.clone()]),
                vec![],
            )
            .await
            .unwrap()
            .0
            .unwrap();
        assert_eq!(first.body, same.body);
        assert_eq!(first.hash, same.hash);
        let captured = bundle(&first.body).unwrap();
        assert_eq!(captured["extra"][0]["body"], "client guide");
        assert_eq!(captured["extra"][1]["body"], "user guide");
        assert_eq!(captured["local"], "thread role");
        std::fs::write(&one, "changed").unwrap();
        let next = loader
            .prepare_with_global_layers(
                root.path().into(),
                local.clone(),
                layers(vec![one.clone(), two]),
                vec![],
            )
            .await
            .unwrap()
            .0
            .unwrap();
        assert_ne!(next.hash, first.hash);
        assert_eq!(bundle(&first.body).unwrap(), captured);
        std::fs::remove_file(&local).unwrap();
        let missing_local = loader
            .prepare_with_global_layers(root.path().into(), local, layers(vec![one]), vec![])
            .await
            .unwrap()
            .0
            .unwrap();
        assert!(bundle(&missing_local.body).unwrap()["local"].is_null());
    }

    #[tokio::test]
    async fn extra_instructions_skip_bad_files_and_keep_good_files_in_order() {
        use crate::protocol::InstructionWarningReason::*;
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        std::fs::write(path("one"), "first").unwrap();
        std::fs::write(path("two"), vec![b'a'; 8192]).unwrap();
        std::fs::write(path("big"), vec![b'a'; 8193]).unwrap();
        std::fs::write(path("invalid"), [255]).unwrap();
        let loader = InstructionLoader::new(&Config::default());
        let (snapshot, warnings) = loader
            .prepare_with_global_layers(
                root.path().into(),
                path("AGENTS.md"),
                layers(vec![
                    path("missing"),
                    path("one"),
                    path("big"),
                    root.path().into(),
                    path("invalid"),
                    path("two"),
                ]),
                vec![],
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
        let body = bundle(&snapshot.unwrap().body).unwrap();
        assert_eq!(body["extra"][0]["body"], "first");
        assert_eq!(body["extra"][1]["bytes"], 8192);
        assert_eq!(body["extra"].as_array().unwrap().len(), 2);
        assert!(body["local"].is_null());
    }

    #[test]
    fn instruction_layers_require_bounded_absolute_paths() {
        assert!(Config::parse("extra_instructions=[]").is_err());
        let config = Config {
            instruction_layers: layers(vec![PathBuf::from("relative.md")]),
            ..Config::default()
        };
        assert!(config.validate().is_err());
    }
}
