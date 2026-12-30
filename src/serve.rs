//! Terminal-free adapter over the shared owner bootstrap and shutdown path.
use crate::{
    app::lock_holder::Holder,
    owner_session,
    protocol::{ApiError, ErrorCode, PROTOCOL_VERSION},
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{ExitCode, ExitStatus},
};
use tokio_util::sync::CancellationToken;

pub fn startup_error(error: ApiError) -> ExitCode {
    let value = json!({"protocol_version":PROTOCOL_VERSION,"ok":false,"error":error});
    let _ = writeln!(std::io::stderr().lock(), "{value}");
    ExitCode::FAILURE
}
fn emit(value: &Value) -> bool {
    let mut output = std::io::stdout().lock();
    writeln!(output, "{value}")
        .and_then(|()| output.flush())
        .is_ok()
}
async fn listener_failure(
    failures: &mut tokio::sync::watch::Receiver<Option<ApiError>>,
) -> ApiError {
    loop {
        if let Some(error) = failures.borrow().clone() {
            return error;
        }
        if failures.changed().await.is_err() {
            return ApiError::new(ErrorCode::IoFailed, "Owner listener ended unexpectedly");
        }
    }
}

/// Err is startup-only. Forced Unix exit skips the final stdout record.
pub async fn run(
    config: Option<PathBuf>,
    data: PathBuf,
    options: crate::cli::ServeArgs,
) -> Result<bool, ApiError> {
    #[cfg(unix)]
    {
        let termination = crate::owner_termination::Termination::install_serve(
            &tokio::runtime::Handle::current(),
        )
        .map_err(|_| signal_error())?;
        run_unix(config, data, options, &termination).await
    }
    #[cfg(windows)]
    {
        let mut signals = crate::os_signals::ServeSignals::new().map_err(|_| signal_error())?;
        run_observed(config, data, options, signals.recv(), |_| {}, emit)
            .await
            .map(|frame| write_stopped(frame, emit))
    }
    #[cfg(not(any(unix, windows)))]
    run_observed(config, data, options, std::future::pending(), |_| {}, emit)
        .await
        .map(|frame| write_stopped(frame, emit))
}

#[cfg(any(unix, windows))]
fn signal_error() -> ApiError {
    ApiError::new(
        ErrorCode::IoFailed,
        "Cannot observe owner termination signals",
    )
}

#[cfg(unix)]
async fn run_unix(
    config: Option<PathBuf>,
    data: PathBuf,
    options: crate::cli::ServeArgs,
    termination: &crate::owner_termination::Termination,
) -> Result<bool, ApiError> {
    let result = run_observed(
        config,
        data,
        options,
        termination.stop_requested(),
        |prepared| {
            termination.configure_shutdown(&prepared.owner.loaded.config);
            termination.bind_shell(prepared.control.shell_shutdown_handle());
            termination.bind_diagnostics(prepared.owner.diagnostics.clone());
        },
        emit,
    )
    .await;
    if !termination.finish_serve() {
        // The observer owns final native cleanup and exit after selecting force.
        std::future::pending().await
    } else {
        result.map(|frame| write_stopped(frame, emit))
    }
}

fn write_stopped(frame: Value, emit: impl Fn(&Value) -> bool) -> bool {
    emit(&frame) && frame["ok"] == true
}

async fn run_observed(
    config: Option<PathBuf>,
    data: PathBuf,
    options: crate::cli::ServeArgs,
    stop: impl std::future::Future<Output = ()>,
    on_ready: impl FnOnce(&owner_session::Prepared),
    emit_lifecycle: impl Fn(&Value) -> bool + Clone + Send + 'static,
) -> Result<Value, ApiError> {
    let cancel = CancellationToken::new();
    let emit_starting = emit_lifecycle.clone();
    let startup = owner_session::initialize_headless(
        config,
        data,
        cancel.clone(),
        options,
        move |data, instance| {
            let data = data.to_str().ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidArgument,
                    "serve requires a UTF-8 data directory for its JSON startup records",
                )
            })?;
            if emit_starting(
                &json!({"protocol_version":PROTOCOL_VERSION,"event":"starting",
                "instance_id":instance,"data_dir":data}),
            ) {
                Ok(())
            } else {
                Err(ApiError::new(
                    ErrorCode::IoFailed,
                    "Cannot write owner starting line",
                ))
            }
        },
    );
    tokio::pin!(startup);
    tokio::pin!(stop);
    let prepared = tokio::select! { biased;
        _ = &mut stop => { cancel.cancel(); startup.await },
        result = &mut startup => result,
    }?;
    let Some(prepared) = prepared else {
        return Ok(
            json!({"protocol_version":PROTOCOL_VERSION,"event":"stopped",
            "state":"cancelled","ok":true,"data_dir":null,"instance_id":null}),
        );
    };
    on_ready(&prepared);
    close_prepared(
        prepared,
        async {
            if !cancel.is_cancelled() {
                stop.await;
            }
        },
        emit_lifecycle,
    )
    .await
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) async fn run_prepared(
    prepared: owner_session::Prepared,
    stop_signal: impl std::future::Future<Output = ()>,
    emit: impl Fn(&Value) -> bool,
) -> Result<bool, ApiError> {
    close_prepared(prepared, stop_signal, &emit)
        .await
        .map(|frame| write_stopped(frame, emit))
}

async fn close_prepared(
    prepared: owner_session::Prepared,
    stop_signal: impl std::future::Future<Output = ()>,
    emit: impl Fn(&Value) -> bool,
) -> Result<Value, ApiError> {
    let requested = prepared.control.owner_shutdown_signal();
    let mut failures = prepared.server.failures();
    let dispatcher = tokio::spawn(prepared.control.clone().serve(prepared.requests));
    let owner_session::Prepared {
        owner,
        control,
        server,
        ..
    } = prepared;
    let data = owner.loaded.data_dir.clone();
    let instance = owner.instance_id.clone();
    enum ExitReason {
        ReadyRefused,
        Stopping(Result<(), ApiError>),
    }
    let reason = if emit(
        &json!({"protocol_version":PROTOCOL_VERSION,"event":"ready","state":"ready",
        "data_dir":data,"instance_id":instance}),
    ) {
        ExitReason::Stopping(tokio::select! { biased;
            _ = requested.cancelled() => Ok(()),
            _ = stop_signal => Ok(()),
            _ = control.stopping() => Ok(()),
            error = listener_failure(&mut failures) => Err(error),
        })
    } else {
        ExitReason::ReadyRefused
    };
    control.freeze_owner_admission();
    let closed = owner_session::close(owner, Some(control), Some(server)).await;
    let dispatched = dispatcher
        .await
        .map_err(|_| ApiError::new(ErrorCode::InvalidState, "Owner dispatcher failed"));
    let result = match reason {
        ExitReason::ReadyRefused => {
            return Err(ApiError::new(
                ErrorCode::IoFailed,
                "Cannot write owner ready line",
            ));
        }
        ExitReason::Stopping(reason) => reason.and(closed).and(dispatched),
    };
    let ok = result.is_ok();
    Ok(
        json!({"protocol_version":PROTOCOL_VERSION,"event":"stopped",
        "state":if ok {"stopped"} else {"failed"},"ok":ok,"data_dir":data,
        "instance_id":instance,"error":result.err()}),
    )
}

/// Attach to the selected owner, or attempt one detached `serve` launch.
/// Cancellation ends only this observation, including after the child acquires ownership.
#[doc(hidden)]
pub async fn attach_or_start(
    profile: &crate::config::LoadedConfig,
    cancel: &CancellationToken,
) -> Result<Option<crate::ipc::Welcome>, ApiError> {
    let data = &profile.data_dir;
    let result = async {
        if let Some(welcome) = crate::ipc::probe_selected(data).await? {
            return Ok(Some(welcome));
        }
        let lock_path = data.clone();
        let free = tokio::task::spawn_blocking(move || profile_is_unowned(&lock_path))
            .await
            .map_err(|_| attach_error("Owner lock inspection failed"))??;
        let child = if free {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            Some(spawn_detached(profile.config_path.as_deref(), data)?)
        } else {
            None
        };
        wait_for_owner(data, child, !free, observe_last_owner).await
    };
    tokio::select! { biased;
        _ = cancel.cancelled() => Ok(None),
        result = result => result,
    }
}

const ATTACH_READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

async fn wait_for_owner(
    data: &std::path::Path,
    mut child: Option<DetachedChild>,
    mut lock_held: bool,
    observe: impl FnOnce(&std::path::Path) -> tokio::sync::oneshot::Receiver<Option<Holder>>,
) -> Result<Option<crate::ipc::Welcome>, ApiError> {
    use tokio::time::{Duration, Instant};

    let deadline = Instant::now() + ATTACH_READY_TIMEOUT;
    let mut observe = Some(observe);
    let mut observation = if lock_held {
        observe.take().map(|start| start(data))
    } else {
        None
    };
    let mut exit = None;
    let readiness = async {
        loop {
            if let Some(welcome) = crate::ipc::probe_selected(data).await? {
                return Ok(Some(welcome));
            }
            if let Some(status) = detached_exit(&mut child)? {
                exit = Some(status);
                child = None;
                let lock_path = data.to_path_buf();
                lock_held = !tokio::task::spawn_blocking(move || profile_is_unowned(&lock_path))
                    .await
                    .map_err(|_| attach_error("Owner lock inspection failed"))??;
                if !lock_held {
                    // A concurrent launcher can publish readiness after the last probe.
                    return crate::ipc::probe_selected(data)
                        .await?
                        .map(Some)
                        .ok_or_else(|| owner_exited(data, status));
                }
                observation = observe.take().map(|start| start(data));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    match tokio::time::timeout_at(deadline, readiness).await {
        Ok(result) => result,
        Err(_) if lock_held => {
            // The deadline owns the refusal; a stalled diagnostic read cannot extend it.
            let holder = observation.and_then(|mut read| read.try_recv().ok().flatten());
            let mut error = owner_lock_refused(data, ErrorCode::IoFailed, holder.as_ref());
            error
                .message
                .insert_str(0, "No owner answered before the startup deadline. ");
            if let Some(status) = exit {
                error
                    .message
                    .push_str(&format!("\nThe started owner exited ({status})."));
                add_exit_status(&mut error, status);
            }
            Err(error.hint("If no other Shellboy window is open, use your system process viewer (Task Manager on Windows) to identify the Shellboy process for this data directory before ending it and trying again."))
        }
        Err(_) => Err(match detached_exit(&mut child)?.or(exit) {
            Some(status) => owner_exited(data, status),
            None => startup_diagnostic(
                data,
                ErrorCode::IoFailed,
                "owner_still_starting",
                "The started owner is still running but has not answered the startup probe",
                "Check the owner log for the latest startup activity.",
            ),
        }),
    }
}

fn detached_exit(child: &mut Option<DetachedChild>) -> Result<Option<ExitStatus>, ApiError> {
    child
        .as_mut()
        .map(DetachedChild::exit_status)
        .transpose()
        .map(Option::flatten)
        .map_err(|_| attach_error("Cannot observe owner process"))
}

fn observe_last_owner(data: &std::path::Path) -> tokio::sync::oneshot::Receiver<Option<Holder>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let path = data.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if !send.is_closed() {
            let holder = crate::app::open_owner_lock(&path, false)
                .ok()
                .and_then(|file| Holder::read(&file));
            let _ = send.send(holder);
        }
    });
    receive
}

pub(crate) fn startup_diagnostic(
    data: &std::path::Path,
    code: ErrorCode,
    reason: &str,
    message: impl std::fmt::Display,
    hint: &str,
) -> ApiError {
    let log = data.join("logs/shellboy.log");
    ApiError::new(code, format!("{message}\nData directory: {}\nOwner log: {}", data.display(), log.display()))
        .details(json!({"reason": reason, "data_dir": data.to_string_lossy(), "startup_log": log.to_string_lossy()}))
        .hint(hint)
}

pub(crate) fn owner_lock_refused(
    data: &std::path::Path,
    code: ErrorCode,
    holder: Option<&Holder>,
) -> ApiError {
    let message = "The selected data directory did not allow startup: its Shellboy owner lock was already held";
    let message = match holder {
        Some(holder) => format!("{message}\n{}", holder.description()),
        None => message.into(),
    };
    let mut error = startup_diagnostic(
        data,
        code,
        "owner_lock_held",
        message,
        "Use a different data directory to start a separate owner.",
    );
    if let (Some(holder), Some(details)) = (holder, &mut error.details) {
        details["last_recorded_owner"] = json!(holder);
    }
    error
}

fn owner_exited(data: &std::path::Path, status: ExitStatus) -> ApiError {
    let mut error = startup_diagnostic(
        data,
        ErrorCode::IoFailed,
        "owner_exited",
        format_args!("The started owner exited before answering the startup probe ({status})"),
        "Open the owner log and check its last startup error.",
    );
    add_exit_status(&mut error, status);
    error
}

fn add_exit_status(error: &mut ApiError, status: ExitStatus) {
    if let Some(details) = error.details.as_mut() {
        details["exit_status"] = json!(status.to_string());
        details["exit_code"] = json!(status.code());
    }
}

fn attach_error(message: &'static str) -> ApiError {
    ApiError::new(ErrorCode::IoFailed, message)
        .hint("Run shellboy serve explicitly for startup diagnostics")
}

pub(crate) fn profile_is_unowned(data: &std::path::Path) -> Result<bool, ApiError> {
    use std::io::ErrorKind;
    match std::fs::symlink_metadata(data) {
        Ok(metadata) if metadata.is_dir() && !metadata.is_symlink() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if metadata.uid() != unsafe { libc::geteuid() } {
                    return Err(attach_error(
                        "The selected data directory belongs to another user",
                    ));
                }
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(true),
        _ => {
            return Err(attach_error(
                "The selected data directory cannot be verified",
            ));
        }
    }
    let file = match crate::app::open_owner_lock(data, false) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(true),
        Err(_) => {
            return Err(attach_error(
                "The selected owner lock cannot be opened safely",
            ));
        }
    };
    match crate::app::try_lock_owner_file(&file) {
        Ok(()) => {
            crate::app::unlock_owner_file(&file)
                .map_err(|_| attach_error("Cannot release owner lock inspection"))?;
            Ok(true)
        }
        Err(error) if crate::app::is_owner_lock_contended(&error) => Ok(false),
        Err(_) => Err(attach_error(
            "The selected owner lock state cannot be verified",
        )),
    }
}

#[cfg(unix)]
struct DetachedChild(tokio::process::Child);

#[cfg(windows)]
struct DetachedChild(std::os::windows::io::OwnedHandle);

impl DetachedChild {
    fn exit_status(&mut self) -> std::io::Result<Option<ExitStatus>> {
        #[cfg(unix)]
        return self.0.try_wait();
        #[cfg(windows)]
        {
            use std::os::windows::{io::AsRawHandle, process::ExitStatusExt};
            use windows_sys::Win32::{
                Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
                System::Threading::{GetExitCodeProcess, WaitForSingleObject},
            };
            match unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) } {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    if unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &mut code) } == 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(Some(ExitStatus::from_raw(code)))
                }
                WAIT_TIMEOUT => Ok(None),
                _ => Err(std::io::Error::last_os_error()),
            }
        }
    }
}

fn spawn_detached(
    config: Option<&std::path::Path>,
    data: &std::path::Path,
) -> Result<DetachedChild, ApiError> {
    use std::ffi::OsStr;
    if !data.is_absolute() || data.to_str().is_none() {
        return Err(ApiError::new(
            ErrorCode::InvalidArgument,
            "serve requires an absolute UTF-8 data directory",
        ));
    }
    let executable = std::env::current_exe()
        .map_err(|_| attach_error("Cannot identify the Shellboy executable"))?;
    let mut args = vec![OsStr::new("--data-dir"), data.as_os_str()];
    if let Some(config) = config {
        args.extend([OsStr::new("--config"), config.as_os_str()]);
    }
    args.push(OsStr::new("serve"));
    spawn_owner(&executable, &args)
}

#[cfg(unix)]
fn spawn_owner(
    executable: &std::path::Path,
    args: &[&std::ffi::OsStr],
) -> Result<DetachedChild, ApiError> {
    use std::process::Stdio;
    let mut command = tokio::process::Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detached_child::configure_detached_child(command.as_std_mut())
        .map_err(|_| attach_error("Cannot determine the owner descriptor boundary"))?;
    command
        .spawn()
        .map(DetachedChild)
        .map_err(|_| attach_error("Cannot launch detached Shellboy owner"))
}

#[cfg(unix)]
#[path = "serve/detached_child.rs"]
mod detached_child;

#[cfg(windows)]
fn spawn_owner(
    executable: &std::path::Path,
    args: &[&std::ffi::OsStr],
) -> Result<DetachedChild, ApiError> {
    use std::{
        os::windows::{
            ffi::OsStrExt,
            io::{FromRawHandle, OwnedHandle},
        },
        ptr::null,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION,
        STARTUPINFOW,
    };
    let mut exe = executable.as_os_str().encode_wide().collect::<Vec<_>>();
    let args = args
        .iter()
        .map(|arg| arg.encode_wide().collect())
        .collect::<Vec<_>>();
    let mut line = crate::shell::windows_command::command_line(&exe, &args)?;
    exe.push(0);
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // No inherited handles (including standard streams) and no console.
    if unsafe {
        CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            null(),
            null(),
            &startup,
            &mut info,
        )
    } == 0
    {
        return Err(attach_error("Cannot launch detached Shellboy owner"));
    }
    unsafe {
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok(DetachedChild(OwnedHandle::from_raw_handle(info.hProcess)))
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[tokio::test]
    async fn failed_ready_write_removes_bound_endpoint_and_releases_owner_lock() {
        crate::test_watchdog::watchdog("failed Ready output releases the bound owner", async {
            let root = tempfile::tempdir().unwrap();
            let config = root.path().join("config.toml");
            std::fs::write(&config, "").unwrap();
            let data = root.path().join("data");
            let endpoint = data.join("endpoint.json");
            let emitted_endpoint = endpoint.clone();
            let emitted_data = data.clone();
            let error = run_observed(
                Some(config),
                data.clone(),
                Default::default(),
                std::future::pending(),
                |_| {},
                move |event| match event["event"].as_str() {
                    Some("starting") => true,
                    Some("ready") => {
                        assert!(
                            emitted_endpoint.is_file(),
                            "the endpoint must be published before Ready"
                        );
                        assert!(crate::app::OwnerLock::acquire(&emitted_data).is_err());
                        false
                    }
                    _ => panic!("unexpected lifecycle frame: {event}"),
                },
            )
            .await
            .unwrap_err();
            assert_eq!(error.code, ErrorCode::IoFailed);
            assert!(!endpoint.exists());
            let _lock = crate::app::OwnerLock::acquire(&data).unwrap();
        })
        .await
        .unwrap();
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod attach_deadline_tests {
    use super::{ATTACH_READY_TIMEOUT, wait_for_owner};
    use crate::protocol::ErrorCode;
    use serde_json::json;

    #[tokio::test(start_paused = true)]
    async fn attach_refusal_uses_completed_owner_observation_without_waiting_for_pending_read() {
        let root = tempfile::tempdir().unwrap();
        let recorded = json!({
            "pid": 1234,
            "command": "shellboy serve",
            "core_version": "0.20.0",
            "started_at": "2026-12-01 06:14 UTC",
            "mode": "serve",
            "verify_required": false
        });
        for completed in [true, false] {
            let (send, receive) = tokio::sync::oneshot::channel();
            let wait = wait_for_owner(root.path(), None, true, |_| receive);
            tokio::pin!(wait);
            assert!(futures_util::poll!(&mut wait).is_pending());
            let unfinished = if completed {
                assert!(
                    send.send(Some(serde_json::from_value(recorded.clone()).unwrap()))
                        .is_ok()
                );
                None
            } else {
                Some(send)
            };
            tokio::time::advance(ATTACH_READY_TIMEOUT).await;
            let error =
                crate::test_watchdog::watchdog("attach refusal at the startup deadline", wait)
                    .await
                    .unwrap()
                    .err()
                    .expect("the owner never answered");
            assert_eq!(error.code, ErrorCode::IoFailed);
            let details = error.details.unwrap();
            assert_eq!(details["reason"], "owner_lock_held");
            if let Some(send) = unfinished {
                // The sender stayed alive without publishing until after the refusal.
                assert!(send.is_closed());
                assert!(details.get("last_recorded_owner").is_none());
            } else {
                assert_eq!(details["last_recorded_owner"], recorded);
            }
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod detached_tests {
    use std::process::Stdio;

    #[tokio::test(start_paused = true)]
    async fn attach_wait_distinguishes_live_child_from_exit_and_keeps_exit_on_contention() {
        use super::{DetachedChild, observe_last_owner, wait_for_owner};
        let root = tempfile::tempdir().unwrap();
        let data = root.path();
        let child = tokio::process::Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let error = wait_for_owner(data, Some(DetachedChild(child)), false, observe_last_owner)
            .await
            .err()
            .expect("a running child without a listener is not ready");
        assert_eq!(error.details.unwrap()["reason"], "owner_still_starting");

        for contention in [false, true] {
            let mut child = tokio::process::Command::new("/bin/sh")
                .args(["-c", "exit 23"])
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            child.wait().await.unwrap();
            let _competitor = contention.then(|| crate::app::OwnerLock::acquire(data).unwrap());
            let error = wait_for_owner(data, Some(DetachedChild(child)), false, observe_last_owner)
                .await
                .err()
                .expect("the exited child never listened");
            let details = error.details.unwrap();
            assert_eq!(
                details["reason"],
                if contention {
                    "owner_lock_held"
                } else {
                    "owner_exited"
                }
            );
            assert_eq!(details["exit_code"], 23);
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod storage_failure_tests {
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn serve_storage_failure_stops_and_reports_error() {
        let (root, owner, control, server) = crate::tui_attached_fixture::fixture().await;
        let (requests, dispatch) = tokio::sync::mpsc::channel(1);
        let report = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let emit = report.clone();
        let task = tokio::spawn(crate::serve::run_prepared(
            crate::owner_session::Prepared {
                owner,
                control: control.clone(),
                server,
                requests: dispatch,
                cwd: root.path().into(),
            },
            std::future::pending(),
            move |value| {
                emit.lock().unwrap().push(value.clone());
                true
            },
        ));
        drop(requests);
        control.fail_storage(None).await;
        assert!(
            !crate::test_watchdog::watchdog("serve reports fatal storage stop", task)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        );
        let records = report.lock().unwrap();
        assert_eq!(records.last().unwrap()["error"]["code"], "save_failed");
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
#[path = "serve_termination_tests.rs"]
mod termination_tests;
