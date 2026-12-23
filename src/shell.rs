//! Pipe-based shell executions. Callers commit execution intent before `spawn` and
//! persist all output events before publishing the completion notification.
#[cfg(unix)]
use crate::config::ShellKind;
use crate::{
    config::Config,
    protocol::{ApiError, ErrorCode, ShellProcessExitFailure, ShellState, ShellToolArgs},
};
#[cfg(unix)]
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc, watch},
    time::{Duration, Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;

use std::sync::Mutex as StdMutex;
use tokio::io::{AsyncRead, AsyncReadExt};
#[cfg(unix)]
use tokio::process::Command;
#[cfg(unix)]
pub(crate) mod descriptor_budget;
#[cfg(unix)]
mod unix_group;
#[cfg(unix)]
mod unix_lifeline;
#[cfg(unix)]
use unix_group::{cleanup_group, signal_group};

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, any(unix, windows)))]
mod handler_tests;
mod io_session;
pub(crate) mod timing;
use io_session::IoSession;

const READ_CHUNK: usize = 8192;
enum ShellStdin {
    #[cfg(unix)]
    Unix(tokio::process::ChildStdin),
    #[cfg(windows)]
    Windows(windows_stdin::NativeStdin),
}
#[cfg(unix)]
use tokio::io::AsyncWriteExt;
#[cfg(windows)]
mod windows;
#[doc(hidden)]
pub mod windows_command;
#[cfg(windows)]
mod windows_stdin;

pub use shellboy_protocol::shell_reply::OutputStream;

/// Its private semaphore permit accounts for buffered bytes until the caller
/// has committed the chunk and drops it. Do not clone bytes into an unbounded queue.
#[derive(Debug)]
pub struct OutputChunk {
    pub sequence: u64,
    pub stream: OutputStream,
    pub bytes: Vec<u8>,
    _budget: OwnedSemaphorePermit,
    _progress: Arc<std::sync::atomic::AtomicU64>,
}
impl Drop for OutputChunk {
    fn drop(&mut self) {
        self._progress
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}
#[derive(Debug)]
pub enum ShellEvent {
    Output(OutputChunk),
    /// Owner-only persistence barrier; raw supervisor users never receive this.
    Stdin {
        open: bool,
        successful_write_at: Option<String>,
        saved: Option<tokio::sync::oneshot::Sender<Result<(), ApiError>>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCompletion {
    pub execution_id: String,
    pub state: ShellState,
    pub exit_code: Option<i32>,
    pub exit_signal: Option<i32>,
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_exit_failure: Option<ShellProcessExitFailure>,
    pub forced: bool,
    pub output_complete: bool,
    pub group_cleanup_confirmed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StdinWriteStatus {
    Complete,
    Timeout,
    Closed,
    Stopped,
    Failed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StdinWriteResult {
    pub bytes_written: u64,
    pub status: StdinWriteStatus,
    pub stdin_open: bool,
    pub reason: Option<String>,
}

struct HandleInner {
    facts: Option<mpsc::WeakSender<ShellEvent>>,
    stdin: Arc<Mutex<Option<ShellStdin>>>,
    stop: CancellationToken,
    finished: CancellationToken,
    stdin_limit: u64,
    write_timeout: Duration,
}
impl Drop for HandleInner {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
#[derive(Clone)]
pub struct ShellHandle {
    inner: Arc<HandleInner>,
}
impl std::fmt::Debug for ShellHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellHandle").finish_non_exhaustive()
    }
}
impl ShellHandle {
    /// Nonblocking and independent of the stdin writer and output backpressure.
    pub fn stop(&self) {
        self.inner.stop.cancel();
    }
    pub fn is_finished(&self) -> bool {
        self.inner.finished.is_cancelled()
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(all(test, unix))]
    pub(crate) async fn finished_for_test(&self) {
        self.inner.finished.cancelled().await;
    }
    pub async fn write(&self, text: &str, encoding: &str) -> Result<StdinWriteResult, ApiError> {
        let bytes = encode_input(text, encoding, self.inner.stdin_limit)?;
        let deadline = Instant::now() + self.inner.write_timeout;
        let mut stdin = tokio::select! {
            biased;
            _ = self.inner.stop.cancelled() => return Ok(write_result(0,StdinWriteStatus::Stopped,false,None)),
            _ = self.inner.finished.cancelled() => return Err(stdin_closed_error()),
            result = timeout_at(deadline,self.inner.stdin.lock()) => match result { Ok(guard) => guard, Err(_) => return Ok(write_result(0,StdinWriteStatus::Timeout,true,Some("stdin queue deadline exceeded".into()))) }
        };
        if stdin.is_none() {
            return Err(stdin_closed_error());
        }
        // Reserve before the side effect, so cancellation/backpressure cannot lose
        // a successful write. Publish in pipe order, then release its lock before
        // awaiting owner persistence.
        let fact_slot = self.fact_slot().await?;
        let result = write_bytes(
            &mut stdin,
            &bytes,
            deadline,
            &self.inner.stop,
            &self.inner.finished,
        )
        .await;
        let successful_write_at = (result.status == StdinWriteStatus::Complete
            && result.bytes_written > 0)
            .then(|| chrono::Utc::now().to_rfc3339());
        let saved = Self::publish_fact(fact_slot, result.stdin_open, successful_write_at);
        drop(stdin);
        Self::wait_saved(saved).await?;
        Ok(result)
    }
    async fn fact_slot(&self) -> Result<Option<mpsc::OwnedPermit<ShellEvent>>, ApiError> {
        let Some(sender) = &self.inner.facts else {
            return Ok(None);
        };
        let sender = sender
            .upgrade()
            .ok_or_else(|| ApiError::new(ErrorCode::IoFailed, "stdin fact consumer unavailable"))?;
        // Capacity is acquired before any pipe side effect. Unlike the later
        // persistence acknowledgement, this wait is cancellable and bounded.
        tokio::select! {
            biased;
            _ = self.inner.stop.cancelled() => Err(stdin_closed_error()),
            _ = self.inner.finished.cancelled() => Err(stdin_closed_error()),
            permit = tokio::time::timeout(self.inner.write_timeout, sender.reserve_owned()) => {
                permit.map_err(|_| ApiError::new(ErrorCode::IoFailed,"stdin fact capacity wait timed out before writing"))?
                    .map(Some).map_err(|_| ApiError::new(ErrorCode::IoFailed,"stdin fact consumer unavailable"))
            }
        }
    }
    fn publish_fact(
        slot: Option<mpsc::OwnedPermit<ShellEvent>>,
        open: bool,
        successful_write_at: Option<String>,
    ) -> Option<tokio::sync::oneshot::Receiver<Result<(), ApiError>>> {
        slot.map(|slot| {
            let (saved, received) = tokio::sync::oneshot::channel();
            slot.send(ShellEvent::Stdin {
                open,
                successful_write_at,
                saved: Some(saved),
            });
            received
        })
    }
    async fn wait_saved(
        saved: Option<tokio::sync::oneshot::Receiver<Result<(), ApiError>>>,
    ) -> Result<(), ApiError> {
        if let Some(saved) = saved {
            saved.await.map_err(|_| {
                ApiError::new(ErrorCode::IoFailed, "stdin fact was not persisted")
            })??;
        }
        Ok(())
    }
    /// EOF closes an open pipe, in the same serial order as writes.
    pub async fn eof(&self) -> Result<(), ApiError> {
        self.close_stdin(true, true).await
    }
    /// Saved EOF intent can be applied both before and after handle publication.
    pub(crate) async fn reapply_eof(&self) -> Result<(), ApiError> {
        self.close_stdin(false, false).await
    }
    pub(crate) async fn recorded_eof(&self) -> Result<(), ApiError> {
        self.close_stdin(false, true).await
    }
    async fn close_stdin(&self, require_open: bool, wait_saved: bool) -> Result<(), ApiError> {
        let mut stdin = timeout(self.inner.write_timeout, self.inner.stdin.lock())
            .await
            .map_err(|_| ApiError::new(ErrorCode::IoFailed, "stdin EOF queue deadline exceeded"))?;
        if stdin.is_none() {
            if require_open {
                return Err(stdin_closed_error());
            }
            // Registration only reapplies saved intent. The initial/explicit
            // close already published its fact; after a short-lived process
            // finishes there may be no remaining channel sender to reserve.
            if !wait_saved {
                return Ok(());
            }
        }
        let slot = self.fact_slot().await?;
        stdin.take();
        let saved = Self::publish_fact(slot, false, None);
        drop(stdin);
        if wait_saved {
            Self::wait_saved(saved).await
        } else {
            Ok(())
        }
    }
}
/// Saved end reason of a shell whose native start failed: a typed admission
/// refusal keeps its reason, any other start failure is `spawn_failed`.
pub(crate) fn spawn_failure_reason(error: &ApiError) -> &'static str {
    if error
        .details
        .as_ref()
        .is_some_and(|details| details["reason"] == DESCRIPTOR_BUDGET_REASON)
    {
        DESCRIPTOR_BUDGET_REASON
    } else {
        "spawn_failed"
    }
}
/// Typed reason of a Unix shell start refused for descriptor headroom (#450).
pub(crate) const DESCRIPTOR_BUDGET_REASON: &str = "descriptor_budget";
pub(crate) fn stdin_closed_error() -> ApiError {
    ApiError::new(
        ErrorCode::InvalidState,
        "Shell stdin is closed (closed by default); start a new shell with stdin_open: true for interactive input",
    )
}
pub struct ShellExecution {
    pub handle: ShellHandle,
    pub events: mpsc::Receiver<ShellEvent>,
    pub completion: watch::Receiver<Option<ShellCompletion>>,
}

enum SpawnProgram<'a> {
    Shell(&'a str),
    #[cfg(any(unix, windows))]
    Handler {
        executable: &'a str,
        arguments: &'a [String],
    },
}

#[derive(Clone, Copy)]
enum SpawnOwner {
    Run(u64),
    Thread,
}

impl SpawnOwner {
    fn raw_limit(self) -> Option<u64> {
        match self {
            Self::Run(limit) => Some(limit),
            Self::Thread => None,
        }
    }
}

#[derive(Clone)]
pub struct ShellSupervisor {
    config: Config,
    // The owner's IPC admission: its connection cap is the descriptor reserve.
    #[cfg(unix)]
    ipc: Arc<crate::ipc::IpcAdmission>,
    // One-way owner-lifecycle fact, shared with the existing Quit mailbox.
    starts_closed: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(unix)]
    native_groups: Arc<StdMutex<std::collections::BTreeSet<i32>>>,
    #[cfg(unix)]
    force_requested: Arc<std::sync::atomic::AtomicBool>,
    // Tests replace the live descriptor observation; the limit is never lowered.
    #[cfg(all(unix, test))]
    descriptor_fixture: Arc<StdMutex<Option<descriptor_budget::DescriptorUse>>>,
}
fn resolve_configured_shell_env(
    name: &str,
    value: &crate::config::ConfigValue,
) -> Result<String, ApiError> {
    let field = format!("shell.env.{name}");
    value
        .resolve(&field, |name| std::env::var(name).ok())
        .map_err(|error| {
            ApiError::new(ErrorCode::ConfigInvalid, error.to_string()).hint(
                "Set the variable in the running owner's environment before starting the shell.",
            )
        })
}

#[derive(Debug)]
pub(crate) enum SpawnRefusal {
    Deadline,
    Interrupted,
    Shutdown,
    HandlerLaunch(shellboy_protocol::agent::LaunchFailure),
    Other(ApiError),
}
impl From<ApiError> for SpawnRefusal {
    fn from(error: ApiError) -> Self {
        Self::Other(error)
    }
}
impl From<SpawnRefusal> for ApiError {
    fn from(error: SpawnRefusal) -> Self {
        let (message, reason) = match error {
            SpawnRefusal::Deadline => (
                "Shell deadline expired before process creation",
                "deadline_before_spawn",
            ),
            SpawnRefusal::Interrupted => (
                "Turn interrupted before shell spawn",
                "turn_interrupted_before_spawn",
            ),
            SpawnRefusal::Shutdown => (
                "Owner shutdown cancelled this shell before process creation",
                "shutdown_before_spawn",
            ),
            SpawnRefusal::HandlerLaunch(reason) => {
                return ApiError::new(ErrorCode::IoFailed, "Cannot start agent handler")
                    .details(serde_json::json!({"launch_failure":reason}));
            }
            SpawnRefusal::Other(error) => return error,
        };
        ApiError::new(ErrorCode::InvalidState, message)
            .details(serde_json::json!({"reason":reason}))
    }
}

#[cfg(any(unix, windows))]
async fn lock_start_gate(
    gate: &tokio::sync::Mutex<bool>,
    deadline: Option<tokio::time::Instant>,
) -> Result<tokio::sync::MutexGuard<'_, bool>, SpawnRefusal> {
    match deadline {
        Some(deadline) => tokio::time::timeout_at(deadline, gate.lock())
            .await
            .map_err(|_| SpawnRefusal::Deadline),
        None => Ok(gate.lock().await),
    }
}

impl ShellSupervisor {
    /// A supervisor outside an owner: no live handler slot widens its reserve.
    pub fn new(config: &Config) -> Self {
        Self::with_ipc(config, Arc::default())
    }
    /// The owner's supervisor keeps free one descriptor per connection its
    /// listener may hold, including every live handler slot's bound (#738).
    pub(crate) fn with_ipc(config: &Config, ipc: Arc<crate::ipc::IpcAdmission>) -> Self {
        #[cfg(unix)]
        descriptor_budget::ensure_floor();
        // Only the Unix descriptor budget reads the connection cap.
        #[cfg(not(unix))]
        drop(ipc);
        Self {
            config: config.clone(),
            #[cfg(unix)]
            ipc,
            starts_closed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            #[cfg(unix)]
            native_groups: Arc::new(StdMutex::new(std::collections::BTreeSet::new())),
            #[cfg(unix)]
            force_requested: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            #[cfg(all(unix, test))]
            descriptor_fixture: Arc::new(StdMutex::new(None)),
        }
    }
    #[deny(clippy::disallowed_methods, clippy::disallowed_types)]
    #[cfg(all(unix, test))]
    pub(crate) fn set_descriptor_fixture(&self, used: Option<descriptor_budget::DescriptorUse>) {
        *self.descriptor_fixture.lock().unwrap() = used;
    }
    #[cfg(unix)]
    fn observe_descriptors(&self) -> std::io::Result<descriptor_budget::DescriptorUse> {
        #[cfg(test)]
        if let Some(used) = *self.descriptor_fixture.lock().unwrap() {
            return Ok(used);
        }
        descriptor_budget::observe()
    }
    pub(crate) fn start_gate(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.starts_closed.clone()
    }
    pub(crate) fn close_start_admission(&self) {
        self.starts_closed
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    /// Final best effort before process::exit; only this live supervisor's
    /// groups are eligible, never identifiers restored from saved metadata.
    pub fn force_kill_live(&self) {
        self.close_start_admission();
        #[cfg(unix)]
        {
            self.force_requested
                .store(true, std::sync::atomic::Ordering::SeqCst);
            // A native spawn may own this lock. Forced exit must never wait
            // behind it on either the UI or the independent deadline observer.
            let groups = match self.native_groups.try_lock() {
                Ok(groups) => Some(groups),
                Err(std::sync::TryLockError::Poisoned(error)) => Some(error.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            if let Some(groups) = groups {
                for group in groups.iter() {
                    let _ = signal_group(*group, libc::SIGKILL);
                }
            }
        }
        // Windows kernel Job handles already use kill-on-close; process exit
        // closes those owned handles even though Rust destructors do not run.
    }
    pub(crate) fn starts_closed(&self) -> bool {
        self.starts_closed.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn admit_start(&self, deadline: Option<tokio::time::Instant>) -> Result<(), SpawnRefusal> {
        // This load is the start-admission linearization point relative to the
        // Quit store. No await may occur between admission and native creation.
        if self.starts_closed() {
            Err(SpawnRefusal::Shutdown)
        } else {
            // Unix only: the caller holds the native ownership lock, so starts
            // are serialized against each other and this live count (#450).
            #[cfg(unix)]
            descriptor_budget::admit(self.observe_descriptors(), self.ipc.max_connections())?;
            if deadline.is_some_and(|deadline| tokio::time::Instant::now() >= deadline) {
                return Err(SpawnRefusal::Deadline);
            }
            Ok(())
        }
    }
    /// This method never commits DB state. A successful call means OS process
    /// creation, not durable acceptance. The Control lane owns that boundary.
    pub async fn spawn(
        &self,
        execution_id: String,
        cwd: PathBuf,
        args: ShellToolArgs,
        env: BTreeMap<String, String>,
    ) -> Result<ShellExecution, ApiError> {
        self.spawn_inner(
            execution_id,
            cwd,
            args,
            env,
            None,
            None,
            SpawnOwner::Run(self.config.limits.shell_raw_bytes),
        )
        .await
        .map_err(Into::into)
    }
    pub(crate) async fn spawn_thread_owned(
        &self,
        execution_id: String,
        cwd: PathBuf,
        args: ShellToolArgs,
        env: BTreeMap<String, String>,
    ) -> Result<ShellExecution, ApiError> {
        self.spawn_inner(execution_id, cwd, args, env, None, None, SpawnOwner::Thread)
            .await
            .map_err(Into::into)
    }
    pub(crate) async fn spawn_guarded(
        &self,
        execution_id: String,
        cwd: PathBuf,
        args: ShellToolArgs,
        env: BTreeMap<String, String>,
        gate: Arc<tokio::sync::Mutex<bool>>,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<ShellExecution, SpawnRefusal> {
        self.spawn_inner(
            execution_id,
            cwd,
            args,
            env,
            Some(gate),
            deadline,
            SpawnOwner::Run(self.config.limits.shell_raw_bytes),
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn spawn_inner(
        &self,
        execution_id: String,
        cwd: PathBuf,
        args: ShellToolArgs,
        env: BTreeMap<String, String>,
        gate: Option<Arc<tokio::sync::Mutex<bool>>>,
        deadline: Option<tokio::time::Instant>,
        owner: SpawnOwner,
    ) -> Result<ShellExecution, SpawnRefusal> {
        args.validate().map_err(|error| {
            error.hint("Check the shell tool arguments with shellboy docs get --id shellboy/shell.")
        })?;
        if execution_id.trim().is_empty() {
            return Err(ApiError::new(
                ErrorCode::InvalidArgument,
                "execution_id must not be empty",
            )
            .into());
        }
        // Resolve both encodings before any process or external side effect.
        resolve_encoding(&args.input_encoding)
            .map_err(|error| error.hint("Set input_encoding to utf-8."))?;
        resolve_encoding(&args.output_encoding)
            .map_err(|error| error.hint("Set output_encoding to utf-8."))?;
        let initial = args
            .initial_stdin
            .as_deref()
            .map(|text| {
                encode_input(
                    text,
                    &args.input_encoding,
                    self.config.limits.shell_stdin_bytes,
                )
            })
            .transpose()?;
        self.spawn_native(
            execution_id,
            cwd,
            SpawnProgram::Shell(&args.command),
            args.stdin_open,
            env,
            initial,
            gate,
            deadline,
            owner,
        )
        .await
    }

    #[cfg(any(unix, windows))]
    pub(crate) async fn spawn_handler(
        &self,
        execution_id: String,
        cwd: PathBuf,
        argv: &[String],
        env: BTreeMap<String, String>,
    ) -> Result<ShellExecution, SpawnRefusal> {
        let (executable, arguments) = argv
            .split_first()
            .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgument, "Handler command is empty"))?;
        self.spawn_native(
            execution_id,
            cwd,
            SpawnProgram::Handler {
                executable,
                arguments,
            },
            false,
            env,
            None,
            None,
            None,
            SpawnOwner::Thread,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_native(
        &self,
        execution_id: String,
        cwd: PathBuf,
        program: SpawnProgram<'_>,
        stdin_open: bool,
        env: BTreeMap<String, String>,
        initial: Option<Vec<u8>>,
        gate: Option<Arc<tokio::sync::Mutex<bool>>>,
        deadline: Option<tokio::time::Instant>,
        owner: SpawnOwner,
    ) -> Result<ShellExecution, SpawnRefusal> {
        let budget_size = usize::try_from(self.config.io.output_buffer_bytes)
            .ok()
            .filter(|n| *n > 0 && *n <= Semaphore::MAX_PERMITS)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::ConfigInvalid,
                    "output buffer budget is unsupported",
                )
                .hint("Check io.output_buffer_bytes with shellboy config check.")
            })?;
        #[cfg(windows)]
        {
            self.spawn_windows(
                execution_id,
                cwd,
                program,
                stdin_open,
                env,
                initial,
                budget_size,
                gate,
                deadline,
                owner,
            )
            .await
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (
                execution_id,
                cwd,
                program,
                stdin_open,
                env,
                initial,
                budget_size,
                gate,
                deadline,
                owner,
            );
            Err(ApiError::new(
                ErrorCode::InvalidState,
                "shell executions are unsupported on this platform",
            )
            .into())
        }
        #[cfg(unix)]
        {
            self.spawn_unix(
                execution_id,
                cwd,
                program,
                stdin_open,
                env,
                initial,
                budget_size,
                gate,
                deadline,
                owner,
            )
            .await
        }
    }

    #[cfg(unix)]
    #[allow(clippy::too_many_arguments)]
    async fn spawn_unix(
        &self,
        execution_id: String,
        cwd: PathBuf,
        program: SpawnProgram<'_>,
        stdin_open: bool,
        env: BTreeMap<String, String>,
        initial: Option<Vec<u8>>,
        budget_size: usize,
        gate: Option<Arc<tokio::sync::Mutex<bool>>>,
        deadline: Option<tokio::time::Instant>,
        owner: SpawnOwner,
    ) -> Result<ShellExecution, SpawnRefusal> {
        use std::process::Stdio;
        let handler = matches!(program, SpawnProgram::Handler { .. });
        let (mut command, configured) = match program {
            SpawnProgram::Shell(script) => (
                launch_command(&self.config, script),
                self.config
                    .shell
                    .env
                    .iter()
                    .filter(|(name, _)| !env.contains_key(*name))
                    .map(|(name, value)| {
                        Ok((name.clone(), resolve_configured_shell_env(name, value)?))
                    })
                    .collect::<Result<BTreeMap<_, _>, ApiError>>()?,
            ),
            SpawnProgram::Handler {
                executable,
                arguments,
            } => {
                let mut command = Command::new(executable);
                command.args(arguments);
                (command, BTreeMap::new())
            }
        };
        let path = env
            .get("PATH")
            .or_else(|| configured.get("PATH"))
            .map(std::ffi::OsString::from)
            .or_else(|| std::env::var_os("PATH"));
        let path = prepend_cli_path(path.as_deref());
        command
            .current_dir(cwd)
            .envs(configured)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0);
        if let Some(path) = path {
            command.env("PATH", path);
        }
        let turn_gate = match &gate {
            Some(gate) => Some(lock_start_gate(gate, deadline).await?),
            None => None,
        };
        if turn_gate.as_ref().is_some_and(|guard| **guard) {
            return Err(SpawnRefusal::Interrupted);
        }
        let lifeline = unix_lifeline::Prepared::configure(&mut command).map_err(|error| {
            unix_launch_error("Shell lifeline setup failed", error, LAUNCH_INSPECT)
        })?;
        let spawned_at = Instant::now();
        // Serialize native publication with emergency force cleanup. No await
        // or DB/file work occurs while this short native ownership lock is held.
        let mut groups = self.native_groups.lock().unwrap_or_else(|e| e.into_inner());
        self.admit_start(deadline)?;
        let child = command.spawn();
        // Release the parent's copies of guardian/exec-error endpoints before
        // observing EOF on the private launch acknowledgment.
        drop(command);
        let mut child = lifeline
            .attached(child.map_err(|error| unix_handler_launch(error, handler, unix_spawn_error))?)
            .map_err(|error| {
                unix_handler_launch(error, handler, |error| {
                    let action = match error.kind() {
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                            SHELL_EXECUTABLE
                        }
                        _ => LAUNCH_INSPECT,
                    };
                    unix_launch_error("Shell exec failed", error, action)
                })
            })?;
        let pgid = child.child.id().ok_or_else(|| {
            ApiError::new(ErrorCode::IoFailed, "Spawned shell has no process handle")
                .hint(LAUNCH_INSPECT)
        })? as i32;
        groups.insert(pgid);
        if self
            .force_requested
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            let _ = signal_group(pgid, libc::SIGKILL);
        }
        drop(groups);
        drop(turn_gate);
        let owned_group = unix_group::OwnedGroup::new(self.native_groups.clone(), pgid);
        let stdin = Arc::new(Mutex::new(child.child.stdin.take().map(ShellStdin::Unix)));
        let stdout = child
            .child
            .stdout
            .take()
            .expect("stdout configured as piped");
        let stderr = child
            .child
            .stderr
            .take()
            .expect("stderr configured as piped");
        let (io, handle, rx) = IoSession::start(
            stdin,
            stdout,
            stderr,
            initial,
            stdin_open,
            gate.is_some(),
            budget_size,
            owner.raw_limit(),
            &self.config,
        );
        let (done_tx, done_rx) = watch::channel(None);
        let term_grace = Duration::from_millis(self.config.io.term_grace_ms);
        let drain_timeout = Duration::from_millis(self.config.io.drain_timeout_ms);
        tokio::spawn(async move {
            let mut forced = false;
            let mut stopped_before_exit = false;
            let mut kill_at = None;
            let status = tokio::select! {
                biased;
                result = child.wait() => result,
                _ = io.stop.cancelled() => {
                    stopped_before_exit = true;
                    let _ = signal_group(pgid,libc::SIGTERM);
                    kill_at = Some(Instant::now()+term_grace);
                    match timeout(term_grace,child.wait()).await {
                        Ok(result) => result,
                        Err(_) => {
                            forced = true;
                            let _ = signal_group(pgid,libc::SIGKILL);
                            match timeout(drain_timeout,child.wait()).await {
                                Ok(result) => result,
                                Err(_) => Err(std::io::Error::new(std::io::ErrorKind::TimedOut,"direct shell reap deadline exceeded")),
                            }
                        }
                    }
                }
            };
            let reap_confirmed = status.is_ok() && confirm_unix_reap(child.reap_shell()).await;
            let (group_confirmed, group_forced) =
                cleanup_group(pgid, kill_at, term_grace, drain_timeout).await;
            owned_group.complete(group_confirmed);
            child.release();
            let guardian_confirmed = confirm_unix_reap(child.child.wait()).await;
            let completion = finish_unix_shell(
                io,
                status,
                drain_timeout,
                stopped_before_exit,
                UnixCleanup {
                    reap_confirmed,
                    group_confirmed,
                    guardian_confirmed,
                    forced: forced || group_forced,
                },
                execution_id,
                spawned_at,
            )
            .await;
            let _ = done_tx.send(Some(completion));
        });
        Ok(ShellExecution {
            handle,
            events: rx,
            completion: done_rx,
        })
    }
}

// Native reap confirmation has its own budget, independent of output progress.
// Keep the former default bound; completion remains correct if it expires.
#[cfg(unix)]
const UNIX_REAP_TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(unix)]
async fn confirm_unix_reap<T>(wait: impl Future<Output = std::io::Result<T>>) -> bool {
    matches!(timeout(UNIX_REAP_TIMEOUT, wait).await, Ok(Ok(_)))
}

#[cfg(unix)]
struct UnixCleanup {
    reap_confirmed: bool,
    group_confirmed: bool,
    guardian_confirmed: bool,
    forced: bool,
}

#[cfg(unix)]
async fn finish_unix_shell(
    io: IoSession,
    status: std::io::Result<std::process::ExitStatus>,
    drain_timeout: Duration,
    stopped_before_exit: bool,
    cleanup: UnixCleanup,
    execution_id: String,
    spawned_at: Instant,
) -> ShellCompletion {
    use std::os::unix::process::ExitStatusExt;

    if let Err(error) = &status {
        record_failure(
            &io.failure,
            FailureKind::ProcessWait,
            format!("shell wait failed: {error}"),
        );
    }
    let (state, reason, output_complete) = io.finish(drain_timeout, stopped_before_exit).await;
    let reasons = [
        reason.as_deref(),
        (status.is_ok() && !cleanup.reap_confirmed).then_some("Unix shell reap was not confirmed"),
        (!cleanup.guardian_confirmed).then_some("Unix guardian reap was not confirmed"),
        (!cleanup.group_confirmed).then_some("Unix process group cleanup was not confirmed"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    ShellCompletion {
        execution_id,
        state,
        exit_code: status.as_ref().ok().and_then(|status| status.code()),
        exit_signal: status.ok().and_then(|status| status.signal()),
        reason: (!reasons.is_empty()).then(|| reasons.join("; ")),
        process_exit_failure: None,
        forced: cleanup.forced,
        output_complete,
        group_cleanup_confirmed: cleanup.reap_confirmed
            && cleanup.group_confirmed
            && cleanup.guardian_confirmed,
        elapsed_ms: Some(completion_elapsed_ms(spawned_at)),
    }
}

// A stored duration is a terminal supervisor observation, independent of epoch
// time and of subsequent DB/consumer work. SQLite JSON integers are signed.
fn completion_elapsed_ms(spawned_at: Instant) -> u64 {
    spawned_at.elapsed().as_millis().min(i64::MAX as u128) as u64
}

#[cfg(any(unix, windows))]
fn prepend_cli_path(path: Option<&std::ffi::OsStr>) -> Option<std::ffi::OsString> {
    let executable = std::env::current_exe().ok()?;
    let parent = executable.parent()?;
    let mut paths = vec![parent.to_path_buf()];
    if let Some(path) = path {
        paths.extend(std::env::split_paths(path));
    }
    std::env::join_paths(paths).ok()
}

// Shared by Unix Bash and the native Windows Git Bash argv adapter.
fn bash_arguments(command: &str) -> [&str; 5] {
    ["--noprofile", "--norc", "-c", "--", command]
}

const LAUNCH_INSPECT: &str =
    "Inspect failed executions with shellboy shell list --thread THREAD_ID --state failed.";
#[cfg(unix)]
const SHELL_EXECUTABLE: &str =
    "Check the shell.executable setting for an installed executable for shell.kind.";
#[cfg(unix)]
const SHELL_CWD: &str =
    "Inspect the working directory with shellboy thread get --thread THREAD_ID.";

#[cfg(unix)]
fn unix_launch_error(stage: &str, error: std::io::Error, action: &str) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, format!("{stage}: {error}")).hint(action)
}

#[cfg(unix)]
fn unix_handler_launch(
    error: std::io::Error,
    handler: bool,
    other: impl FnOnce(std::io::Error) -> ApiError,
) -> SpawnRefusal {
    use shellboy_protocol::agent::LaunchFailure;
    use std::io::ErrorKind;
    if handler {
        match error.kind() {
            ErrorKind::NotFound | ErrorKind::NotADirectory => {
                return SpawnRefusal::HandlerLaunch(LaunchFailure::NotFound);
            }
            ErrorKind::PermissionDenied => {
                return SpawnRefusal::HandlerLaunch(LaunchFailure::NotExecutable);
            }
            _ if error.raw_os_error() == Some(libc::ENOEXEC) => {
                return SpawnRefusal::HandlerLaunch(LaunchFailure::NotExecutable);
            }
            _ => {}
        }
    }
    other(error).into()
}

#[cfg(unix)]
fn unix_spawn_error(error: std::io::Error) -> ApiError {
    use std::io::ErrorKind;
    let action = match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied => SHELL_CWD,
        _ => LAUNCH_INSPECT,
    };
    unix_launch_error("Shell spawn failed", error, action)
}

#[cfg(unix)]
fn launch_command(config: &Config, command: &str) -> Command {
    match config.shell.kind {
        ShellKind::Bash => {
            let mut cmd = Command::new(
                config
                    .shell
                    .executable
                    .clone()
                    .unwrap_or_else(|| PathBuf::from("bash")),
            );
            cmd.args(bash_arguments(command));
            cmd
        }
        ShellKind::Powershell => {
            let mut cmd = Command::new(config.shell.executable.clone().unwrap_or_else(|| {
                PathBuf::from(if cfg!(windows) {
                    "powershell.exe"
                } else {
                    "pwsh"
                })
            }));
            let utf16: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
            cmd.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-OutputFormat",
                "Text",
                "-EncodedCommand",
                &STANDARD.encode(utf16),
            ]);
            cmd
        }
    }
}

struct Publisher {
    tx: mpsc::Sender<ShellEvent>,
    sequence: u64,
    total: u64,
    raw_limit: Option<u64>,
}
struct OutputSink {
    publisher: Mutex<Publisher>,
    budget: Arc<Semaphore>,
    chunk_size: usize,
    stop: CancellationToken,
    failure: Arc<StdMutex<ShellFailures>>,
}

async fn pump<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: OutputStream,
    sink: Arc<OutputSink>,
    waiting_for_sink: Arc<std::sync::atomic::AtomicBool>,
    progress: Arc<std::sync::atomic::AtomicU64>,
) -> bool {
    loop {
        let mut bytes = vec![0; sink.chunk_size];
        waiting_for_sink.store(true, std::sync::atomic::Ordering::Relaxed);
        let n = match reader.read(&mut bytes).await {
            Ok(0) => return true,
            Ok(n) => n,
            Err(error) => {
                record_failure(
                    &sink.failure,
                    FailureKind::OutputRead(stream),
                    format!("output read failed: {error}"),
                );
                sink.stop.cancel();
                return false;
            }
        };
        bytes.truncate(n);
        progress.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Each pipe owns one fixed read buffer outside the queued-byte budget.
        // Reserving the whole budget before read could starve the other stream.
        let permit = match sink.budget.clone().acquire_many_owned(n as u32).await {
            Ok(p) => p,
            Err(_) => return false,
        };
        let mut publisher = sink.publisher.lock().await;
        if let Some(limit) = publisher.raw_limit
            && n as u64 > limit.saturating_sub(publisher.total)
        {
            let remaining = limit.saturating_sub(publisher.total);
            bytes.truncate(remaining as usize);
            record_failure(
                &sink.failure,
                FailureKind::RawLimit,
                "raw output limit exceeded; execution stopped and output truncated".into(),
            );
            sink.stop.cancel();
        }
        if publisher.raw_limit.is_some() {
            publisher.total += bytes.len() as u64;
        }
        if bytes.is_empty() {
            waiting_for_sink.store(false, std::sync::atomic::Ordering::Relaxed);
            continue;
        }
        let sequence = publisher.sequence;
        publisher.sequence += 1;
        let event = ShellEvent::Output(OutputChunk {
            sequence,
            stream,
            bytes,
            _budget: permit,
            _progress: progress.clone(),
        });
        if publisher.tx.send(event).await.is_err() {
            record_failure(
                &sink.failure,
                FailureKind::OutputReceiver(stream),
                "output receiver disconnected".into(),
            );
            sink.stop.cancel();
            return false;
        }
        waiting_for_sink.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    InitialStdin,
    ProcessWait,
    #[cfg(windows)]
    Terminate,
    #[cfg(windows)]
    ActiveProcesses,
    #[cfg(windows)]
    GroupConfirm,
    OutputRead(OutputStream),
    OutputReceiver(OutputStream),
    RawLimit,
    Drain,
}

#[derive(Default)]
struct ShellFailures {
    // One reason per finite failure kind (including stream) bounds diagnostics
    // even when a stopped producer continues to exceed the raw-byte limit.
    reasons: Vec<(FailureKind, String)>,
    truncated: bool,
}
impl ShellFailures {
    fn completion_state(&self, stopped: bool) -> ShellState {
        if self
            .reasons
            .iter()
            .any(|(kind, _)| *kind != FailureKind::Drain)
        {
            ShellState::Failed
        } else if stopped {
            ShellState::Stopped
        } else {
            ShellState::Exited
        }
    }
    fn reason(&self) -> Option<String> {
        (!self.reasons.is_empty()).then(|| {
            self.reasons
                .iter()
                .map(|(_, reason)| reason.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
    fn output_complete(&self, drained: bool) -> bool {
        drained
            && !self.truncated
            && !self.reasons.iter().any(|(kind, _)| {
                matches!(
                    kind,
                    FailureKind::OutputRead(_)
                        | FailureKind::OutputReceiver(_)
                        | FailureKind::Drain
                )
            })
    }
}
fn record_failure(failure: &StdMutex<ShellFailures>, kind: FailureKind, reason: String) {
    let mut value = failure.lock().expect("failure mutex");
    value.truncated |= kind == FailureKind::RawLimit;
    if !value.reasons.iter().any(|(previous, _)| *previous == kind) {
        value.reasons.push((kind, reason));
    }
}
fn write_result(
    bytes_written: u64,
    status: StdinWriteStatus,
    stdin_open: bool,
    reason: Option<String>,
) -> StdinWriteResult {
    StdinWriteResult {
        bytes_written,
        status,
        stdin_open,
        reason,
    }
}
async fn write_bytes(
    stdin: &mut Option<ShellStdin>,
    bytes: &[u8],
    deadline: Instant,
    stop: &CancellationToken,
    finished: &CancellationToken,
) -> StdinWriteResult {
    #[cfg(windows)]
    {
        let Some(ShellStdin::Windows(pipe)) = stdin.as_mut() else {
            return write_result(0, StdinWriteStatus::Closed, false, None);
        };
        let result = pipe.write(bytes, deadline, stop, finished).await;
        if !result.stdin_open {
            stdin.take();
        }
        result
    }
    #[cfg(unix)]
    {
        let Some(ShellStdin::Unix(pipe)) = stdin.as_mut() else {
            return write_result(0, StdinWriteStatus::Closed, false, None);
        };
        let mut written = 0;
        while written < bytes.len() {
            let result = tokio::select! {
                biased;
                _=stop.cancelled()=>return write_result(written as u64,StdinWriteStatus::Stopped,false,None),
                _=finished.cancelled()=>return write_result(written as u64,StdinWriteStatus::Closed,false,None),
                result=timeout_at(deadline,pipe.write(&bytes[written..]))=>result,
            };
            match result {
                Err(_) => {
                    return write_result(
                        written as u64,
                        StdinWriteStatus::Timeout,
                        true,
                        Some("stdin write deadline exceeded; do not automatically resend".into()),
                    );
                }
                Ok(Err(error)) => {
                    stdin.take();
                    return write_result(
                        written as u64,
                        StdinWriteStatus::Failed,
                        false,
                        Some(format!("stdin write failed: {error}")),
                    );
                }
                Ok(Ok(0)) => {
                    stdin.take();
                    return write_result(written as u64, StdinWriteStatus::Closed, false, None);
                }
                Ok(Ok(n)) => written += n,
            }
        }
        write_result(written as u64, StdinWriteStatus::Complete, true, None)
    }
}

enum InputEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Legacy(&'static encoding_rs::Encoding),
}
fn resolve_encoding(label: &str) -> Result<InputEncoding, ApiError> {
    let normalized = label.trim().to_ascii_lowercase().replace('_', "-");
    match normalized.as_str() {
        "utf8" | "utf-8" => Ok(InputEncoding::Utf8),
        "utf16le" | "utf-16le" => Ok(InputEncoding::Utf16Le),
        "utf16be" | "utf-16be" => Ok(InputEncoding::Utf16Be),
        "utf16" | "utf-16" => Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "UTF-16 requires explicit LE or BE byte order",
        )),
        "cp932" | "windows-31j" | "ms932" => Ok(InputEncoding::Legacy(encoding_rs::SHIFT_JIS)),
        _ => encoding_rs::Encoding::for_label(normalized.as_bytes())
            .map(|encoding| {
                if encoding == encoding_rs::UTF_16LE {
                    InputEncoding::Utf16Le
                } else if encoding == encoding_rs::UTF_16BE {
                    InputEncoding::Utf16Be
                } else if encoding == encoding_rs::UTF_8 {
                    InputEncoding::Utf8
                } else {
                    InputEncoding::Legacy(encoding)
                }
            })
            .ok_or_else(|| ApiError::new(ErrorCode::InvalidArgument, "unknown text encoding")),
    }
}
/// Strictly encode the complete input before exposing any bytes to the process.
pub fn encode_input(text: &str, label: &str, limit: u64) -> Result<Vec<u8>, ApiError> {
    let bytes = match resolve_encoding(label)? {
        InputEncoding::Utf8 => text.as_bytes().to_vec(),
        InputEncoding::Utf16Le => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        InputEncoding::Utf16Be => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        InputEncoding::Legacy(encoding) => {
            let (bytes, _, errors) = encoding.encode(text);
            if errors {
                return Err(ApiError::new(
                    ErrorCode::InvalidArgument,
                    "stdin cannot be represented in the selected encoding",
                ));
            }
            bytes.into_owned()
        }
    };
    if bytes.len() as u64 > limit {
        return Err(ApiError::new(
            ErrorCode::InputLimit,
            "encoded stdin exceeds the byte limit",
        ));
    }
    Ok(bytes)
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod output_failure_tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies the paused clock deadlines for shell reap and the saved exit result"
    )]
    async fn unix_reap_deadline_does_not_replace_a_known_shell_exit() {
        use std::os::unix::process::ExitStatusExt;

        for status in [
            Ok(std::process::ExitStatus::from_raw(7 << 8)),
            Ok(std::process::ExitStatus::from_raw(libc::SIGTERM)),
            Err(std::io::Error::other("status unavailable")),
        ] {
            let expected = status
                .as_ref()
                .ok()
                .map(|status| (status.code(), status.signal()));
            let started = crate::test_clock::tokio_now();
            let reap_confirmed = status.is_ok()
                && confirm_unix_reap(async {
                    tokio::time::sleep(UNIX_REAP_TIMEOUT + Duration::from_millis(1)).await;
                    Ok(())
                })
                .await;
            assert!(!reap_confirmed);
            let (io, _handle, _events) = IoSession::start(
                Arc::new(Mutex::new(None)),
                tokio::io::empty(),
                tokio::io::empty(),
                None,
                false,
                false,
                8192,
                None,
                &Config::default(),
            );
            let completion = finish_unix_shell(
                io,
                status,
                Duration::from_millis(100),
                false,
                UnixCleanup {
                    reap_confirmed,
                    group_confirmed: true,
                    guardian_confirmed: true,
                    forced: false,
                },
                "synthetic-reap".into(),
                started,
            )
            .await;
            assert!(completion.output_complete);
            assert!(!completion.group_cleanup_confirmed);
            if let Some((code, signal)) = expected {
                assert_eq!(completion.state, ShellState::Exited);
                assert_eq!(
                    (completion.exit_code, completion.exit_signal),
                    (code, signal)
                );
                assert_eq!(
                    completion.reason.as_deref(),
                    Some("Unix shell reap was not confirmed")
                );
            } else {
                assert_eq!(completion.state, ShellState::Failed);
                assert_eq!((completion.exit_code, completion.exit_signal), (None, None));
                assert_eq!(
                    completion.reason.as_deref(),
                    Some("shell wait failed: status unavailable")
                );
            }
        }
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    #[allow(
        clippy::disallowed_types,
        reason = "Supplies the paused clock deadlines for shell reap and the saved exit result"
    )]
    async fn unix_guardian_reap_timeout_preserves_known_exit() {
        use std::os::unix::process::ExitStatusExt;

        let started = crate::test_clock::tokio_now();
        let guardian_confirmed = confirm_unix_reap(async {
            tokio::time::sleep(UNIX_REAP_TIMEOUT + Duration::from_millis(1)).await;
            Ok(())
        })
        .await;
        assert!(!guardian_confirmed);
        let (io, _handle, _events) = IoSession::start(
            Arc::new(Mutex::new(None)),
            tokio::io::empty(),
            tokio::io::empty(),
            None,
            false,
            false,
            8192,
            None,
            &Config::default(),
        );
        let completion = finish_unix_shell(
            io,
            Ok(std::process::ExitStatus::from_raw(7 << 8)),
            Duration::from_millis(100),
            false,
            UnixCleanup {
                reap_confirmed: true,
                group_confirmed: true,
                guardian_confirmed,
                forced: false,
            },
            "synthetic-guardian-reap".into(),
            started,
        )
        .await;
        assert_eq!(completion.state, ShellState::Exited);
        assert_eq!(completion.exit_code, Some(7));
        assert_eq!(completion.exit_signal, None);
        assert!(completion.output_complete);
        assert!(!completion.group_cleanup_confirmed);
        assert_eq!(
            completion.reason.as_deref(),
            Some("Unix guardian reap was not confirmed")
        );
    }

    #[test]
    fn drain_only_failure_keeps_successful_process_exited_but_output_incomplete() {
        let failure = Arc::new(StdMutex::new(ShellFailures::default()));
        record_failure(
            &failure,
            FailureKind::Drain,
            "output drain incomplete".into(),
        );
        let failure = failure.lock().unwrap();
        assert_eq!(failure.completion_state(false), ShellState::Exited);
        assert_eq!(failure.reason().as_deref(), Some("output drain incomplete"));
        assert!(!failure.output_complete(true));
    }

    #[test]
    fn non_drain_process_wait_failure_is_failed_not_successful_exit() {
        let failure = Arc::new(StdMutex::new(ShellFailures::default()));
        record_failure(
            &failure,
            FailureKind::ProcessWait,
            "shell wait failed: exit status unknown".into(),
        );
        {
            let failure = failure.lock().unwrap();
            assert_eq!(failure.completion_state(false), ShellState::Failed);
            assert!(
                failure.output_complete(true),
                "process wait failure does not imply output loss"
            );
        }
        record_failure(
            &failure,
            FailureKind::Drain,
            "output drain incomplete".into(),
        );
        let failure = failure.lock().unwrap();
        assert_eq!(
            failure.completion_state(false),
            ShellState::Failed,
            "a non-drain process failure remains Failed when drain also fails"
        );
        assert!(!failure.output_complete(true));
    }

    #[tokio::test]
    async fn raw_limit_preserves_truncation_after_an_initial_stdin_failure() {
        let failure = Arc::new(StdMutex::new(ShellFailures::default()));
        record_failure(
            &failure,
            FailureKind::InitialStdin,
            "initial_stdin_Timeout: 0 bytes delivered".into(),
        );
        let (mut writer, reader) = tokio::io::duplex(32);
        writer.write_all(b"abcdefghijkl").await.unwrap();
        drop(writer);
        let (tx, mut events) = mpsc::channel(4);
        let stop = CancellationToken::new();
        let progress = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let sink = Arc::new(OutputSink {
            publisher: Mutex::new(Publisher {
                tx,
                sequence: 0,
                total: 0,
                raw_limit: Some(4),
            }),
            budget: Arc::new(Semaphore::new(32)),
            chunk_size: 16,
            stop: stop.clone(),
            failure: failure.clone(),
        });
        let pump = tokio::spawn(pump(
            reader,
            OutputStream::Stdout,
            sink,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            progress,
        ));
        let ShellEvent::Output(chunk) = events.recv().await.unwrap() else {
            panic!("raw shell emitted owner-only fact")
        };
        assert_eq!(chunk.bytes, b"abcd");
        drop(chunk);
        assert!(events.recv().await.is_none());
        assert!(pump.await.unwrap());
        assert!(stop.is_cancelled());
        let failure = failure.lock().unwrap();
        assert!(failure.truncated);
        assert!(!failure.output_complete(true));
        let reason = failure.reason().unwrap();
        assert!(reason.contains("initial_stdin_Timeout"));
        assert!(
            reason.contains("raw output limit"),
            "truncation must not disappear behind the first failure: {reason}"
        );
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod stdin_fact_ack_tests {
    use super::*;

    #[tokio::test]
    async fn stdin_owner_fact_ack_is_lossless_ordered_and_outside_the_pipe_lock() {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("cat >/dev/null")
            .stdin(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (send, mut events) = mpsc::channel(1);
        let handle = ShellHandle {
            inner: Arc::new(HandleInner {
                facts: Some(send.downgrade()),
                stdin: Arc::new(Mutex::new(child.stdin.take().map(ShellStdin::Unix))),
                stop: CancellationToken::new(),
                finished: CancellationToken::new(),
                stdin_limit: 1024,
                write_timeout: Duration::from_secs(1),
            }),
        };
        let writer = handle.clone();
        let writing = tokio::spawn(async move { writer.write("actual", "UTF-8").await });
        let ShellEvent::Stdin {
            open,
            successful_write_at,
            saved,
        } = events.recv().await.unwrap()
        else {
            panic!("expected fact")
        };
        assert!(open);
        assert!(successful_write_at.is_some());
        assert!(
            !writing.is_finished(),
            "successful writes must wait for persistence acknowledgement"
        );
        assert!(
            handle.inner.stdin.try_lock().is_ok(),
            "database persistence must never retain the pipe lock"
        );
        saved.unwrap().send(Ok(())).unwrap();
        assert_eq!(
            writing.await.unwrap().unwrap().status,
            StdinWriteStatus::Complete
        );
        let eof_handle = handle.clone();
        let closing = tokio::spawn(async move { eof_handle.eof().await });
        let ShellEvent::Stdin {
            open,
            successful_write_at,
            saved,
        } = events.recv().await.unwrap()
        else {
            panic!("expected EOF fact")
        };
        assert!(!open);
        assert_eq!(successful_write_at, None);
        assert!(!closing.is_finished());
        assert!(handle.inner.stdin.try_lock().is_ok());
        saved.unwrap().send(Ok(())).unwrap();
        closing.await.unwrap().unwrap();
        assert_eq!(
            handle.eof().await.unwrap_err().code,
            ErrorCode::InvalidState
        );
        // A confirmed, already-closed pipe needs no duplicate fact on replay.
        handle.reapply_eof().await.unwrap();
        assert!(events.try_recv().is_err());
        child.wait().await.unwrap();
    }
    #[tokio::test]
    async fn stdin_fact_capacity_is_reserved_before_writing_and_storage_failure_is_not_success() {
        use tokio::io::AsyncReadExt;
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("cat")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut output = child.stdout.take().unwrap();
        let (send, mut events) = mpsc::channel(1);
        send.send(ShellEvent::Stdin {
            open: true,
            successful_write_at: None,
            saved: None,
        })
        .await
        .unwrap();
        let handle = ShellHandle {
            inner: Arc::new(HandleInner {
                facts: Some(send.downgrade()),
                stdin: Arc::new(Mutex::new(child.stdin.take().map(ShellStdin::Unix))),
                stop: CancellationToken::new(),
                finished: CancellationToken::new(),
                stdin_limit: 1024,
                write_timeout: Duration::from_secs(1),
            }),
        };
        use futures_util::FutureExt;
        let mut writing = Box::pin(handle.write("X", "UTF-8"));
        // Poll the real write into the full reservation queue deterministically.
        assert!(writing.as_mut().now_or_never().is_none());
        assert!(
            handle.inner.stdin.try_lock().is_err(),
            "writer is waiting inside capacity reservation"
        );
        let mut byte = [0u8];
        assert!(
            output.read_exact(&mut byte).now_or_never().is_none(),
            "a full fact channel must prevent the write side effect"
        );
        events.recv().await.unwrap();
        let fact=crate::test_watchdog::watchdog("reserved write publishes its fact",async {
            tokio::select! {
                fact=events.recv()=>fact.unwrap(),
                result=&mut writing=>panic!("write returned before persistence acknowledgement: {result:?}"),
            }
        }).await.unwrap();
        let ShellEvent::Stdin {
            successful_write_at,
            saved,
            ..
        } = fact
        else {
            panic!("fact missing")
        };
        assert!(successful_write_at.is_some());
        crate::test_watchdog::watchdog(
            "successful reserved write reaches the native child",
            output.read_exact(&mut byte),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(&byte, b"X");
        saved
            .unwrap()
            .send(Err(ApiError::new(
                ErrorCode::TargetUnavailable,
                "synthetic persistence failure",
            )))
            .unwrap();
        assert_eq!(
            crate::test_watchdog::watchdog("storage failure reaches the writer", writing.as_mut())
                .await
                .unwrap()
                .unwrap_err()
                .code,
            ErrorCode::TargetUnavailable
        );
        drop(writing);
        drop(events);
        drop(send);
        drop(handle);
        crate::test_watchdog::watchdog("terminate synthetic pipe child", child.kill())
            .await
            .unwrap()
            .unwrap();
        crate::test_watchdog::watchdog("join synthetic pipe child", child.wait())
            .await
            .unwrap()
            .unwrap();
    }
    #[tokio::test]
    async fn stdin_full_fact_channel_deadline_stop_and_finish_release_without_side_effects() {
        use tokio::io::AsyncReadExt;
        for mode in ["deadline", "stop", "finished"] {
            let mut child = Command::new("sh")
                .arg("-c")
                .arg("cat")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let mut output = child.stdout.take().unwrap();
            let (send, mut events) = mpsc::channel(1);
            send.send(ShellEvent::Stdin {
                open: true,
                successful_write_at: None,
                saved: None,
            })
            .await
            .unwrap();
            let handle = ShellHandle {
                inner: Arc::new(HandleInner {
                    facts: Some(send.downgrade()),
                    stdin: Arc::new(Mutex::new(child.stdin.take().map(ShellStdin::Unix))),
                    stop: CancellationToken::new(),
                    finished: CancellationToken::new(),
                    stdin_limit: 1024,
                    write_timeout: Duration::from_millis(50),
                }),
            };
            let writer = handle.clone();
            let writing =
                tokio::spawn(async move { writer.write("must not write", "UTF-8").await });
            tokio::task::yield_now().await;
            match mode {
                "stop" => handle.stop(),
                "finished" => handle.inner.finished.cancel(),
                _ => {}
            }
            let error = crate::test_watchdog::watchdog(
                "fact capacity cancellation releases the writer",
                writing,
            )
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
            assert_eq!(
                error.code,
                if mode == "deadline" {
                    ErrorCode::IoFailed
                } else {
                    ErrorCode::InvalidState
                }
            );
            assert!(handle.inner.stdin.try_lock().is_ok());
            // Close our still-open pipe and drain the child to EOF. This proves
            // zero bytes, rather than inferring it from a short quiet interval.
            drop(handle.inner.stdin.lock().await.take());
            let mut bytes = Vec::new();
            crate::test_watchdog::watchdog(
                "cancelled pre-write pipe drains without input",
                output.read_to_end(&mut bytes),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(bytes.is_empty());
            events.recv().await.unwrap();
            assert!(
                events.try_recv().is_err(),
                "no failed/pre-write fact may be fabricated"
            );
            crate::test_watchdog::watchdog(
                "cancelled pre-write child exits after EOF",
                child.wait(),
            )
            .await
            .unwrap()
            .unwrap();
        }
    }
    #[tokio::test]
    async fn private_eof_reapplication_after_closed_pipe_does_not_require_a_live_fact_sender() {
        let (send, events) = mpsc::channel(1);
        let weak = send.downgrade();
        drop(send);
        let handle = ShellHandle {
            inner: Arc::new(HandleInner {
                facts: Some(weak),
                stdin: Arc::new(Mutex::new(None)),
                stop: CancellationToken::new(),
                finished: CancellationToken::new(),
                stdin_limit: 1024,
                write_timeout: Duration::from_secs(1),
            }),
        };
        handle.reapply_eof().await.expect(
            "registration must not turn an already-closed short-lived execution into a spawn error",
        );
        assert_eq!(
            handle.eof().await.unwrap_err().code,
            ErrorCode::InvalidState
        );
        drop(events);
    }
    #[tokio::test]
    async fn private_eof_reapplication_of_open_pipe_still_queues_closed_fact_without_waiting() {
        let mut child = Command::new("sh")
            .arg("-c")
            .arg("cat >/dev/null")
            .stdin(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (send, mut events) = mpsc::channel(1);
        let handle = ShellHandle {
            inner: Arc::new(HandleInner {
                facts: Some(send.downgrade()),
                stdin: Arc::new(Mutex::new(child.stdin.take().map(ShellStdin::Unix))),
                stop: CancellationToken::new(),
                finished: CancellationToken::new(),
                stdin_limit: 1024,
                write_timeout: Duration::from_secs(1),
            }),
        };
        crate::test_watchdog::watchdog(
            "private open EOF publishes without a collector acknowledgement",
            handle.reapply_eof(),
        )
        .await
        .unwrap()
        .unwrap();
        let ShellEvent::Stdin {
            open,
            successful_write_at,
            ..
        } = events.recv().await.unwrap()
        else {
            panic!("missing close fact")
        };
        assert!(!open);
        assert_eq!(successful_write_at, None);
        assert!(handle.inner.stdin.lock().await.is_none());
        assert_eq!(
            handle.eof().await.unwrap_err().code,
            ErrorCode::InvalidState
        );
        crate::test_watchdog::watchdog("join private EOF child", child.wait())
            .await
            .unwrap()
            .unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod next_action_tests {
    use super::*;

    #[test]
    fn next_action_for_spawn_permission_and_unclassified_errors() {
        assert_eq!(serde_json::to_value(ShellState::Failed).unwrap(), "failed");
        for (errno, expected) in [
            (libc::EACCES, SHELL_CWD),
            (
                libc::ENOMEM,
                "Inspect failed executions with shellboy shell list --thread THREAD_ID --state failed.",
            ),
        ] {
            let os = std::io::Error::from_raw_os_error(errno);
            let evidence = format!("Shell spawn failed: {os}");
            let error = unix_spawn_error(os);
            assert_eq!(error.code, ErrorCode::IoFailed);
            assert_eq!(error.message, evidence);
            assert_eq!(error.hint.as_deref(), Some(expected));
            assert!(error.details.is_none());
        }
    }

    #[tokio::test]
    async fn next_action_distinguishes_exec_from_cwd_failure() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("missing");
        let ordinary_file = root.path().join("ordinary-file");
        std::fs::write(&ordinary_file, b"not executable").unwrap();
        std::fs::set_permissions(&ordinary_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        for (exe, cwd, stage, errno, hint) in [
            (
                missing.as_path(),
                root.path(),
                "Shell exec failed",
                libc::ENOENT,
                SHELL_EXECUTABLE,
            ),
            (
                ordinary_file.as_path(),
                root.path(),
                "Shell exec failed",
                libc::EACCES,
                SHELL_EXECUTABLE,
            ),
            (
                std::path::Path::new("/bin/sh"),
                missing.as_path(),
                "Shell spawn failed",
                libc::ENOENT,
                SHELL_CWD,
            ),
            (
                std::path::Path::new("/bin/sh"),
                ordinary_file.as_path(),
                "Shell spawn failed",
                libc::ENOTDIR,
                SHELL_CWD,
            ),
        ] {
            let mut config = Config::default();
            config.shell.executable = Some(exe.to_path_buf());
            let args = serde_json::from_value(serde_json::json!({"command":"exit 0"})).unwrap();
            let result = ShellSupervisor::new(&config)
                .spawn(
                    "launch-witness".into(),
                    cwd.to_path_buf(),
                    args,
                    BTreeMap::new(),
                )
                .await;
            let Err(error) = result else {
                panic!("native launch must fail");
            };
            let saved = serde_json::to_value(error).unwrap();
            assert_eq!(saved["code"], "io_failed");
            assert_eq!(
                saved["message"],
                format!("{stage}: {}", std::io::Error::from_raw_os_error(errno))
            );
            assert_eq!(saved["hint"], hint);
        }
    }
}
