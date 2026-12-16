#![cfg(unix)]
//! Real owner binary, PTY and native shell; all requests stay on loopback.
use serde_json::{Value, json};
use shellboy::{ipc, protocol::*};
use std::{
    fs::File,
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Instant,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn shell_events(directory: &Path, thread: &str, change_cursor: Option<String>) -> String {
    let response = ipc::call(
        directory,
        Command::EventsWait(EventsWaitArgs {
            execution_thread_id: Some(thread.into()),
            thread_ids: vec![thread.into()],
            change_cursor,
            timeout_ms: 30_000,
            include_output: true,
            include_text: false,
            include_reasoning_activity: false,
            history_thread_ids: Vec::new(),
            history_display: false,
            named_request_recipient: None,
            named_request_fence: None,
        }),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(response.ok, "{:?}", response.error);
    let value = response.result.unwrap();
    assert_ne!(value["status"], "timeout", "{value}");
    value["change_cursor"].as_str().unwrap().into()
}

// Observe withdrawal of the specific locator published by the listener.
async fn endpoint_removed(path: &Path, trigger: impl FnOnce()) {
    use std::os::fd::OwnedFd;
    #[cfg(target_os = "linux")]
    let fd = {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        assert!(
            unsafe { libc::inotify_add_watch(fd.as_raw_fd(), name.as_ptr(), libc::IN_DELETE_SELF) }
                >= 0,
            "{}",
            std::io::Error::last_os_error()
        );
        fd
    };
    #[cfg(target_os = "macos")]
    let (_file, fd) = {
        let file = File::open(path).unwrap();
        let kq = unsafe { libc::kqueue() };
        assert!(kq >= 0, "{}", std::io::Error::last_os_error());
        let fd = unsafe { OwnedFd::from_raw_fd(kq) };
        let event = libc::kevent {
            ident: file.as_raw_fd() as _,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_DELETE,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        assert_eq!(
            unsafe { libc::kevent(kq, &event, 1, std::ptr::null_mut(), 0, std::ptr::null()) },
            0
        );
        (file, fd)
    };
    // Wait in the OS with the existing watchdog budget. On Darwin a kqueue
    // cannot be nested inside the reactor's kqueue.
    let waiter = tokio::task::spawn_blocking(move || {
        let deadline = crate::test_watchdog::deadline::Deadline::new("listener withdraws locator");
        loop {
            let left = deadline.at().saturating_duration_since(Instant::now());
            #[cfg(target_os = "linux")]
            let result = {
                let mut poll = libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let result = unsafe { libc::poll(&mut poll, 1, left.as_millis() as i32) };
                if result == 1 {
                    assert_ne!(poll.revents & libc::POLLIN, 0);
                }
                result
            };
            #[cfg(target_os = "macos")]
            let result = {
                let bound = libc::timespec {
                    tv_sec: left.as_secs() as _,
                    tv_nsec: left.subsec_nanos() as _,
                };
                let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
                let result = unsafe {
                    libc::kevent(
                        fd.as_raw_fd(),
                        std::ptr::null(),
                        0,
                        event.as_mut_ptr(),
                        1,
                        &bound,
                    )
                };
                if result == 1 {
                    assert_ne!(unsafe { event.assume_init() }.fflags & libc::NOTE_DELETE, 0);
                }
                result
            };
            if result < 0
                && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
            {
                continue;
            }
            assert_eq!(result, 1, "listener never withdrew its locator");
            break;
        }
    });
    trigger();
    waiter.await.unwrap();
    assert!(!path.exists(), "owner listener retained its locator");
}

struct Owner {
    child: tokio::process::Child,
    terminal: Option<File>,
    native_group: Option<i32>,
    wrapped_owner: Option<i32>,
    terminal_tail: Vec<u8>,
    finished: bool,
}
impl Owner {
    fn drain(&mut self) {
        if let Some(master) = &mut self.terminal {
            for _ in 0..16 {
                let mut bytes = [0; 8192];
                match master.read(&mut bytes) {
                    Ok(n) if n > 0 => {
                        self.terminal_tail.extend_from_slice(&bytes[..n]);
                        if self.terminal_tail.len() > 8192 {
                            self.terminal_tail.drain(..self.terminal_tail.len() - 8192);
                        }
                    }
                    _ => break,
                }
            }
        }
    }
    fn signal(&self, signal: i32) {
        assert_eq!(
            unsafe {
                libc::kill(
                    self.wrapped_owner
                        .unwrap_or(self.child.id().unwrap() as i32),
                    signal,
                )
            },
            0,
            "send signal to owned fixture process"
        );
    }
    async fn wait_for_display(&mut self, marker: &str) {
        let master = self.terminal.as_ref().unwrap().try_clone().unwrap();
        // SAFETY: this fixture owns the duplicated descriptor until deregistration.
        let terminal = unsafe { tokio::io::unix::AsyncFd::register(master) }.unwrap();
        loop {
            if String::from_utf8_lossy(&self.terminal_tail).contains(marker) {
                return;
            }
            let mut readable = terminal.readable().await.unwrap();
            let mut bytes = [0; 8192];
            match readable.try_io(|fd| fd.get_ref().read(&mut bytes)) {
                Ok(Ok(n)) if n > 0 => {
                    self.terminal_tail.extend_from_slice(&bytes[..n]);
                    if self.terminal_tail.len() > 8192 {
                        self.terminal_tail.drain(..self.terminal_tail.len() - 8192);
                    }
                }
                Err(_) => continue,
                result => panic!(
                    "TUI closed before {marker}: {result:?}; {}",
                    String::from_utf8_lossy(&self.terminal_tail)
                ),
            }
        }
    }

    async fn exited(&mut self) -> ExitStatus {
        let terminal = self.terminal.as_ref().map(|master| {
            // The registration owns a duplicate of the nonblocking PTY master.
            unsafe { tokio::io::unix::AsyncFd::register(master.try_clone().unwrap()) }.unwrap()
        });
        let status = crate::test_watchdog::watchdog("owner exits while PTY drains", async {
            if let Some(terminal) = terminal {
                loop {
                    tokio::select! {
                        status = self.child.wait() => return status.unwrap(),
                        ready = terminal.readable() => {
                            let mut ready = ready.unwrap();
                            let mut bytes = [0; 8192];
                            match ready.try_io(|fd| fd.get_ref().read(&mut bytes)) {
                                Ok(Ok(0)) => break,
                                Ok(Ok(n)) => {
                                    self.terminal_tail.extend_from_slice(&bytes[..n]);
                                    if self.terminal_tail.len() > 8192 {
                                        self.terminal_tail.drain(..self.terminal_tail.len() - 8192);
                                    }
                                }
                                Ok(Err(error)) if error.raw_os_error() == Some(libc::EIO) => break,
                                Ok(Err(error)) => panic!("PTY read during owner exit: {error}"),
                                Err(_) => {}
                            }
                        }
                    }
                }
            }
            self.child.wait().await.unwrap()
        })
        .await
        .expect("owner shutdown watchdog");
        self.finished = true;
        self.drain();
        status
    }
}
impl Owner {
    fn terminate(&mut self) {
        if let Some(owner) = self.wrapped_owner.take() {
            unsafe {
                libc::kill(owner, libc::SIGKILL);
            }
        }
        if !self.finished
            && let Some(pid) = self.child.id()
        {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
        if let Some(group) = self.native_group.take()
            && unsafe { libc::kill(-group, 0) } == 0
        {
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.terminate();
    }
}
fn pty_owner(root: &Path, config: &Path, wrapper: Option<&str>, controlling: bool) -> Owner {
    pty_process(root, root, config, wrapper, controlling, true)
}
fn pty_process(
    cwd: &Path,
    root: &Path,
    config: &Path,
    wrapper: Option<&str>,
    controlling: bool,
    serve: bool,
) -> Owner {
    // Test-only override lets the same physical PTY fixture compare a saved
    // baseline binary without changing production configuration or behavior.
    let binary = std::env::var_os("SHELLBOY_SIGNAL_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_shellboy")));
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 35,
        ws_col: 110,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::addr_of_mut!(size),
            )
        },
        0
    );
    let master = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    // The child must not inherit a spare master descriptor: that would keep the
    // terminal alive after the test closes its only master.
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
    let mut command = if let Some(wrapper) = wrapper {
        assert!(serve);
        let quote = |v: &Path| format!("'{}'", v.to_string_lossy().replace('\'', "'\\''"));
        let mut command = std::process::Command::new(wrapper);
        if wrapper.ends_with("bash") {
            command.args(["--noprofile", "--norc"]);
        } else {
            command.arg("-f");
        }
        command.args(["-i", "-c"]).arg(format!(
            "{} --config {} --data-dir {} serve; fixture_status=$?; exit \"$fixture_status\"",
            quote(&binary),
            quote(config),
            quote(&root.join("data"))
        ));
        command
    } else {
        let mut command = std::process::Command::new(&binary);
        command
            .arg("--config")
            .arg(config)
            .arg("--data-dir")
            .arg(root.join("data"));
        if serve {
            command.arg("serve");
        }
        command
    };
    command
        .current_dir(cwd)
        .env("TERM", "xterm-256color")
        .stdin(slave.try_clone().unwrap())
        .stdout(if serve {
            Stdio::piped()
        } else {
            Stdio::from(slave.try_clone().unwrap())
        })
        .stderr(Stdio::from(slave));
    // Establish a real controlling terminal. Closing its master produces the
    // actual terminal-loss/HUP path rather than merely an injected draw error.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if controlling && libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Owner {
        child: tokio::process::Command::from(command)
            .kill_on_drop(true)
            .spawn()
            .unwrap(),
        terminal: Some(master),
        native_group: None,
        wrapped_owner: None,
        terminal_tail: Vec::new(),
        finished: false,
    }
}
struct Fixture {
    root: tempfile::TempDir,
    owner: Owner,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.owner.terminate();
        self.server.abort();
    }
}
impl Fixture {
    async fn running() -> Self {
        Self::running_with(None, false, true, 2000).await
    }
    async fn running_with(
        wrapper: Option<&str>,
        ignore_term: bool,
        controlling: bool,
        term_grace_ms: u64,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let pidfile = root.path().join("native-pid");
        let quoted = format!("'{}'", pidfile.to_string_lossy().replace('\'', "'\\''"));
        let owner_pidfile = root.path().join("owner-pid");
        let owner_quoted = format!(
            "'{}'",
            owner_pidfile.to_string_lossy().replace('\'', "'\\''")
        );
        let workload = if ignore_term {
            "trap '' TERM; while :; do sleep 1; done"
        } else {
            "read fixture_input"
        };
        let shell = format!(
            "printf '%s\\n' \"$$\" > {quoted}; ps -o ppid= -p \"$PPID\" > {owner_quoted}; {prefix}printf SIGNAL_SHELL_READY; {workload}",
            prefix = if ignore_term { "trap '' TERM; " } else { "" }
        );
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.set_nodelay(true).unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut chunk = [0; 65536];
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let len = String::from_utf8_lossy(&bytes[..at])
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= at + 4 + len {
                        break;
                    }
                }
            }
            let body=json!({"id":"signal-shell","status":"completed","output":[{"type":"function_call","call_id":"signal-call","name":"shell","arguments":json!({"command":shell,"stdin_open":true}).to_string()}]}).to_string();
            socket.write_all(format!("HTTP/1.1 200 Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        });
        let config = root.path().join("config.toml");
        std::fs::write(&config,format!("default_connection='fixture'\ndefault_model='fixture'\n[connections.fixture]\nbase_url='http://{address}/v1'\nresponse_max_retries=0\n[io]\nterm_grace_ms={term_grace_ms}\n")).unwrap();
        let owner = pty_owner(root.path(), &config, wrapper, controlling);
        let mut fixture = Self {
            root,
            owner,
            server,
        };
        use tokio::io::AsyncBufReadExt;
        let mut frames =
            tokio::io::BufReader::new(fixture.owner.child.stdout.take().unwrap()).lines();
        crate::test_watchdog::watchdog("real owner publishes ready frame", async {
            while let Some(frame) = frames.next_line().await.unwrap() {
                if serde_json::from_str::<Value>(&frame)
                    .is_ok_and(|event| event["event"] == "ready")
                {
                    return;
                }
            }
            panic!("native owner exited before publishing readiness");
        })
        .await
        .unwrap();
        tokio::spawn(async move { while frames.next_line().await.unwrap().is_some() {} });
        let directory = fixture.root.path().join("data");
        let thread = crate::test_watchdog::watchdog(
            "tests/termination_signals.rs: running_with",
            ipc::call(
                &directory,
                Command::ThreadCreate(ThreadCreateArgs {
                    agents: None,
                    cwd: None,
                    parent_thread_id: None,
                    connection: None,
                    model: None,
                    effort: None,
                }),
                None,
                None,
            ),
        )
        .await
        .unwrap()
        .unwrap_or_else(|error| {
            fixture.owner.drain();
            panic!(
                "wrapper {wrapper:?} initial IPC: {error:?}\n{}",
                fixture.shutdown_diagnostic()
            )
        });
        assert!(thread.ok, "{:?}", thread.error);
        let thread = thread.result.unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let before = shell_events(&directory, &thread, None).await;
        let accepted = crate::test_watchdog::watchdog(
            "tests/termination_signals.rs: running_with",
            ipc::call(
                &directory,
                Command::MessageSend(MessageSendArgs {
                    max_model_requests: None,
                    resume_recovery: false,
                    human: false,
                    sender_label: None,
                    deliver: Deliver::Next,
                    thread_id: Some(thread.clone()),
                    text: "wait for OS termination".into(),
                }),
                None,
                None,
            ),
        )
        .await
        .unwrap()
        .unwrap_or_else(|error| {
            fixture.owner.drain();
            panic!(
                "wrapper {wrapper:?} message IPC: {error:?}\n{}",
                fixture.shutdown_diagnostic()
            )
        });
        assert!(accepted.ok, "{:?}", accepted.error);
        crate::test_watchdog::watchdog("native owner commits shell readiness", async {
            let mut cursor = before;
            loop {
                let ready: bool = {
                    let db = rusqlite::Connection::open_with_flags(directory.join("shellboy.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
                    db.query_row("SELECT EXISTS(SELECT 1 FROM shell_execution s JOIN output_chunk o ON o.execution_id=s.id WHERE s.state='running' AND o.bytes=CAST('SIGNAL_SHELL_READY' AS BLOB))", [], |r| r.get(0)).unwrap()
                };
                if ready { break; }
                cursor = shell_events(&directory, &thread, Some(cursor)).await;
            }
        }).await.unwrap();
        let pid: i32 = std::fs::read_to_string(pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(pid > 1);
        let group = unsafe { libc::getpgid(pid) };
        assert!(group > 1);
        fixture.owner.native_group = Some(group);
        if wrapper.is_some() {
            let owner_pid = std::fs::read_to_string(owner_pidfile)
                .unwrap()
                .trim()
                .parse::<i32>()
                .unwrap();
            assert!(owner_pid > 1 && owner_pid != fixture.owner.child.id().unwrap() as i32);
            fixture.owner.wrapped_owner = Some(owner_pid);
        }
        fixture
    }
    fn database(&self) -> PathBuf {
        self.root.path().join("data/shellboy.db")
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.root.path().join("data/logs/shellboy.log")).unwrap_or_default()
    }
    fn shutdown_diagnostic(&self) -> String {
        // Synthetic fixture data only. Keep failures useful after TempDir drops,
        // without printing output bodies or an unbounded diagnostic stream.
        let log = self.log();
        let mut start = log.len().saturating_sub(16 * 1024);
        while !log.is_char_boundary(start) {
            start += 1;
        }
        let mut states = Vec::new();
        match rusqlite::Connection::open_with_flags(
            self.database(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ) {
            Ok(db) => {
                for table in ["run", "tool_group", "tool_call", "shell_execution"] {
                    let result = (|| -> rusqlite::Result<Vec<(String, i64)>> {
                        let mut query = db.prepare(&format!(
                            "SELECT state,count(*) FROM {table} GROUP BY state LIMIT 16"
                        ))?;
                        query
                            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                            .collect()
                    })();
                    states.push(format!("{table}: {result:?}"));
                }
            }
            Err(error) => states.push(format!("database unavailable: {error}")),
        }
        format!(
            "{}\nlog tail:\n{}\nPTY tail:\n{}",
            states.join("\n"),
            &log[start..],
            String::from_utf8_lossy(&self.owner.terminal_tail)
        )
    }
    fn assert_graceful_database(&self) {
        let db = rusqlite::Connection::open_with_flags(
            self.database(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        for table in ["tool_call", "tool_group"] {
            assert_eq!(
                db.query_row(
                    &format!("SELECT count(*) FROM {table} WHERE state<>'completed'"),
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0,
                "unfinished {table}\n{}",
                self.shutdown_diagnostic()
            );
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM tool_result", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1,
            "{}",
            self.shutdown_diagnostic()
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM run WHERE state IN ('live','stopping')",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0,
            "{}",
            self.shutdown_diagnostic()
        );
        assert_eq!(db.query_row("SELECT count(*) FROM shell_execution WHERE state IN ('starting','running','stopping')",[],|r|r.get::<_,i64>(0)).unwrap(),0,"{}",self.shutdown_diagnostic());
        assert_eq!(
            db.query_row("SELECT state,stop_reason FROM run", [], |r| Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?
            )))
            .unwrap(),
            ("stopped".into(), "app_shutdown".into()),
            "{}",
            self.shutdown_diagnostic()
        );
        assert_eq!(
            db.query_row("SELECT state FROM shell_execution", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "stopped",
            "{}",
            self.shutdown_diagnostic()
        );
    }
    fn assert_graceful(&self) {
        self.assert_graceful_database();
        validate_shutdown_diagnostics(&self.log());
        if let Some(native) = self.owner.native_group {
            assert!(
                unsafe { libc::kill(-native, 0) } < 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH),
                "owned native process group remains: {}",
                self.shutdown_diagnostic()
            );
        }
    }
    async fn signal_and_wait_listener_closed(&mut self, signal: i32) {
        endpoint_removed(&self.root.path().join("data/endpoint.json"), || {
            self.owner.signal(signal)
        })
        .await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tui_quit_and_terminal_loss_leave_existing_serve_instance_running() {
    use std::io::Write;
    crate::test_watchdog::watchdog("attached TUI quit and terminal loss", async {
        let mut fixture = Fixture::running().await;
        let root = fixture.root.path();
        let config = root.join("config.toml");
        let data = root.join("data");
        let profile = shellboy::config::Config::load_with_overrides(
            Some(&config),
            Some(&data),
            root,
            &shellboy::config::PathEnvironment::current(),
        )
        .unwrap();
        let attach = || async {
            shellboy::serve::attach_or_start(&profile, &tokio_util::sync::CancellationToken::new())
                .await
                .unwrap()
                .unwrap()
        };
        let running_shell = || async {
            let response = ipc::call(
                &data,
                Command::ShellList(ShellListArgs {
                    execution_ids: None,
                    active_run_ids: None,
                    thread_id: None,
                    since: None,
                    until: None,
                    command_contains: None,
                    state: Some("running".into()),
                    exit_code: None,
                    limit: DEFAULT_LIST_LIMIT,
                    cursor: None,
                }),
                None,
                None,
            )
            .await
            .unwrap();
            assert!(response.ok, "{:?}", response.error);
            response.result.unwrap()["items"][0]["execution_id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let instance = attach().await.instance_id;
        let execution = running_shell().await;
        let cwd = root.join("attach-lifecycle-probe");
        std::fs::create_dir(&cwd).unwrap();
        for (terminal_loss, controlling) in [(false, true), (true, true), (true, false)] {
            let mut tui = pty_process(&cwd, root, &config, None, controlling, false);
            tui.wait_for_display("attach-lifecycle-probe").await;
            if terminal_loss {
                drop(tui.terminal.take());
            } else {
                tui.terminal
                    .as_mut()
                    .unwrap()
                    .write_all(b"/quit\r")
                    .unwrap();
            }
            let status = tui.exited().await;
            assert!(
                status.success(),
                "TUI exit (terminal_loss={terminal_loss}, controlling={controlling}): {status}"
            );
            assert!(fixture.owner.child.try_wait().unwrap().is_none());
            assert_eq!(attach().await.instance_id, instance);
            assert_eq!(running_shell().await, execution);
        }
        let mut tui = pty_process(&cwd, root, &config, None, true, false);
        tui.wait_for_display("attach-lifecycle-probe").await;
        let stopped = ipc::call(
            &data,
            Command::OwnerShutdown(OwnerShutdownArgs {
                instance_id: instance.to_owned(),
            }),
            None,
            None,
        )
        .await
        .unwrap();
        assert!(stopped.ok, "{:?}", stopped.error);
        assert!(fixture.owner.exited().await.success());
        fixture.assert_graceful();
        fixture.owner.native_group = None;
        tui.wait_for_display("/reconnect").await;
        assert!(tui.child.try_wait().unwrap().is_none());
        tui.terminal
            .as_mut()
            .unwrap()
            .write_all(b"/quit\r")
            .unwrap();
        assert!(tui.exited().await.success());
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn term_and_hup_stop_native_shell_and_save_results_before_success_exit() {
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        let mut fixture = Fixture::running().await;
        fixture.owner.signal(signal);
        let status = fixture.owner.exited().await;
        assert!(
            status.success(),
            "signal {signal}: {status}\n{}",
            fixture.shutdown_diagnostic()
        );
        fixture.assert_graceful();
        fixture.owner.native_group = None;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_real_pty_master_does_not_abandon_owner_cleanup() {
    let mut fixture = Fixture::running().await;
    let started = Instant::now();
    drop(fixture.owner.terminal.take());
    let status = fixture.owner.exited().await;
    assert!(
        status.success(),
        "PTY loss: {status}, elapsed {:?}\n{}",
        started.elapsed(),
        fixture.shutdown_diagnostic()
    );
    fixture.assert_graceful();
    fixture.owner.native_group = None;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn actual_parent_shell_pty_close_kills_term_ignoring_owned_groups_without_force() {
    for wrapper in ["/bin/bash", "/bin/zsh"] {
        if !Path::new(wrapper).exists() {
            eprintln!("native parent shell {wrapper} unavailable; not verified");
            continue;
        }
        let mut fixture = Fixture::running_with(Some(wrapper), true, true, 2000).await;
        let owner = fixture.owner.wrapped_owner.unwrap();
        let native = fixture.owner.native_group.unwrap();
        let started = Instant::now();
        endpoint_removed(&fixture.root.path().join("data/endpoint.json"), || {
            drop(fixture.owner.terminal.take())
        })
        .await;
        let _ = fixture.owner.exited().await;
        crate::test_watchdog::observe_process_disappearance([
            crate::test_watchdog::NativeAbsence::Process(owner),
            crate::test_watchdog::NativeAbsence::Group(native),
        ]).await.unwrap();
        // The wrapper's wait status is not the child owner's status: HUP can
        // terminate it first. Durable cleanup and real process disappearance
        // establish successful owner shutdown independently.
        fixture.owner.wrapped_owner = None;
        eprintln!(
            "parent {wrapper} retired after {:?}; checking durable cleanup",
            started.elapsed()
        );
        fixture.assert_graceful();
        let log = fixture.log();
        assert!(
            !log.contains("signal_force") && !log.contains("signal_deadline"),
            "{wrapper}\n{log}"
        );
        fixture.owner.native_group = None;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn second_signal_forces_without_waiting_for_blocked_database_cleanup() {
    let mut fixture = Fixture::running_with(None, true, true, 2000).await;
    let native = fixture.owner.native_group.unwrap();
    let hold = rusqlite::Connection::open(fixture.database()).unwrap();
    hold.execute_batch("BEGIN IMMEDIATE").unwrap();
    fixture.signal_and_wait_listener_closed(libc::SIGTERM).await;
    fixture.owner.signal(libc::SIGTERM);
    let status = fixture.owner.exited().await;
    assert_eq!(status.code(), Some(1));

    hold.execute_batch("ROLLBACK").unwrap();
    crate::test_watchdog::observe_process_disappearance([
        crate::test_watchdog::NativeAbsence::Group(native),
    ])
    .await
    .expect("forced exit left its known native process group alive");
    fixture.owner.native_group = None;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn term_followed_by_hup_finishes_configured_native_grace() {
    let mut fixture = Fixture::running_with(None, true, true, 5500).await;
    fixture.signal_and_wait_listener_closed(libc::SIGTERM).await;
    fixture.owner.signal(libc::SIGHUP);
    let status = fixture.owner.exited().await;
    assert!(
        status.success(),
        "TERM/HUP during configured grace: {status}\n{}",
        fixture.shutdown_diagnostic()
    );
    fixture.assert_graceful();
    let log = fixture.log();
    assert!(
        !log.contains("signal_force") && !log.contains("signal_deadline"),
        "{log}"
    );
    fixture.owner.native_group = None;
}
#[path = "support/watchdog.rs"]
pub(crate) mod test_watchdog;

// Admission can drop any diagnostic record; durable/process assertions above
// remain mandatory even when no line reached the writer.
fn validate_shutdown_diagnostics(log: &str) {
    for line in log.lines() {
        let record: Value = serde_json::from_str(line).unwrap();
        if record["shutdown"]["scope"] == "signal" {
            assert_eq!(record["shutdown"]["boundary"], "begin");
            assert!(matches!(
                record["shutdown"]["stage"].as_str(),
                Some("signal_term" | "signal_hup" | "terminal_lost")
            ));
        }
    }
}
#[test]
fn shutdown_diagnostics_are_optional_but_present_signal_records_are_validated() {
    validate_shutdown_diagnostics("");
    validate_shutdown_diagnostics(
        r#"{"shutdown":{"scope":"signal","stage":"signal_term","boundary":"begin"}}"#,
    );
}

#[test]
fn malformed_present_signal_diagnostics_are_not_accepted() {
    for (stage, boundary) in [("unknown", "begin"), ("signal_term", "end")] {
        let line =
            json!({"shutdown":{"scope":"signal","stage":stage,"boundary":boundary}}).to_string();
        assert!(std::panic::catch_unwind(|| validate_shutdown_diagnostics(&line)).is_err());
    }
}
