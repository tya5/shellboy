#![cfg(unix)]
//! The real binary, terminal parser/renderer, local HTTP, database, and shutdown.
use serde_json::json;
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn pty_reader(terminal: &File) -> tokio::io::unix::AsyncFd<File> {
    // The registration owns a duplicate of the nonblocking PTY master.
    unsafe { tokio::io::unix::AsyncFd::register(terminal.try_clone().unwrap()) }.unwrap()
}

async fn read_pty(
    reader: &tokio::io::unix::AsyncFd<File>,
    buffer: &mut [u8],
) -> std::io::Result<usize> {
    loop {
        let mut ready = reader.readable().await?;
        if let Ok(result) = ready.try_io(|fd| fd.get_ref().read(buffer)) {
            return result;
        }
    }
}

async fn read_until(terminal: &mut File, bytes: &mut Vec<u8>, needle: &[u8]) {
    if !bytes.windows(needle.len()).any(|slice| slice == needle) {
        let reader = pty_reader(terminal);
        crate::test_watchdog::watchdog("PTY text", async {
            loop {
                let mut buffer = [0; 8192];
                let count = read_pty(&reader, &mut buffer).await.unwrap();
                assert_ne!(count, 0, "PTY closed before expected text");
                bytes.extend_from_slice(&buffer[..count]);
                assert!(bytes.len() < 4 * 1024 * 1024, "terminal output flood");
                if bytes.windows(needle.len()).any(|slice| slice == needle) {
                    break;
                }
            }
        })
        .await
        .unwrap();
    }
}

// Strip only terminal escape sequences for observing emitted footer labels;
// this is not a screen emulator. Ratatui may style each Unicode character.
fn emitted_text(bytes: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            if bytes[i + 1] == b'[' {
                i += 2;
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if (0x40..=0x7e).contains(&b) {
                        break;
                    }
                }
                continue;
            }
            if bytes[i + 1] == b']' {
                i += 2;
                while i < bytes.len() {
                    if bytes[i] == 7 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            i += 2;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
async fn collect_matching(
    terminal: &mut File,
    output: &mut Vec<u8>,
    label: &'static str,
    predicate: impl Fn(&[u8]) -> bool,
) -> Vec<u8> {
    let start = output.len();
    let reader = pty_reader(terminal);
    crate::test_watchdog::watchdog(label, async {
        loop {
            let mut buffer = [0; 8192];
            let count = read_pty(&reader, &mut buffer).await.unwrap();
            assert_ne!(count, 0, "PTY closed before expected output");
            output.extend_from_slice(&buffer[..count]);
            assert!(output.len() < 4 * 1024 * 1024, "terminal output flood");
            if predicate(&output[start..]) {
                return output[start..].to_vec();
            }
        }
    })
    .await
    .expect("PTY output predicate watchdog")
}
async fn collect_output(terminal: &mut File, output: &mut Vec<u8>) -> Vec<u8> {
    collect_matching(terminal, output, "any PTY output", |bytes| {
        !bytes.is_empty()
    })
    .await
}
async fn read_until_ready(terminal: &mut File, output: &mut Vec<u8>) {
    let saved = compact(emitted_text(output));
    if saved.contains("Readyforinput") || saved.contains("入力できます") {
        return;
    }
    collect_matching(
        terminal,
        output,
        "interactive composer readiness",
        |bytes| {
            let text = compact(emitted_text(bytes));
            text.contains("Readyforinput") || text.contains("入力できます")
        },
    )
    .await;
}
fn compact(text: String) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}
async fn read_until_text(terminal: &mut File, output: &mut Vec<u8>, label: &str) {
    eprintln!("PTY awaiting footer/text: {label}");
    let deadline = crate::test_watchdog::deadline::Deadline::new("PTY readiness/repaint");
    // A terminal diff can move the cursor across unchanged blank cells rather
    // than emitting their spaces. Compare meaningful text independent of those
    // layout bytes; all words, punctuation and numeric counts must still match.
    let compact = |text: &str| {
        text.chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>()
    };
    let needle = compact(label);
    loop {
        if compact(&emitted_text(output)).contains(&needle) {
            return;
        }
        assert!(
            !deadline.expired(),
            "missing footer {label}: {}",
            emitted_text(output)
        );
        collect_output(terminal, output).await;
    }
}
// This observer is not a VT emulator: cursor-diff bytes alone cannot recover
// reused cells. Ask the real UI for a complete repaint, then require all labels
// in that same fresh frame rather than joining unrelated historical diffs.
async fn read_repaint_text(terminal: &mut File, output: &mut Vec<u8>, labels: &[&str]) {
    read_repaint_facts(terminal, output, labels, &[]).await;
}

async fn read_repaint_facts(
    terminal: &mut File,
    output: &mut Vec<u8>,
    labels: &[&str],
    absent: &[&str],
) {
    eprintln!("PTY awaiting fresh repaint: {labels:?}; absent: {absent:?}");
    let mut frame = Vec::new();
    terminal.write_all(&[0x0c]).unwrap();
    let reader = pty_reader(terminal);
    crate::test_watchdog::watchdog("fresh repaint containing expected labels", async {
        loop {
            let mut bytes = [0; 8192];
            let n = read_pty(&reader, &mut bytes).await.unwrap();
            assert_ne!(n, 0, "PTY closed before repaint");
            output.extend_from_slice(&bytes[..n]);
            frame.extend_from_slice(&bytes[..n]);
            assert!(output.len() < 4 * 1024 * 1024, "terminal output flood");
            // A worker reply can change the screen after the first Ctrl+L.
            // Request another repaint only after observed output, not after a
            // presumed settling interval. Never join labels across clear frames.
            if let Some(clear) = frame.windows(4).rposition(|v| v == b"\x1b[2J") {
                frame.drain(..clear);
                let shown = emitted_text(&frame);
                if labels.iter().all(|label| shown.contains(label))
                    && absent.iter().all(|label| !shown.contains(label))
                {
                    break;
                }
            }
            terminal.write_all(&[0x0c]).unwrap();
        }
    })
    .await
    .expect("PTY fresh-frame facts watchdog");
}

fn color_updates(bytes: &[u8]) -> Vec<&[u8]> {
    bytes
        .windows(2)
        .enumerate()
        .filter_map(|(index, prefix)| {
            if prefix != b"\x1b[" {
                return None;
            }
            let tail = &bytes[index + 2..];
            let end = tail.iter().position(|b| (0x40..=0x7e).contains(b))?;
            if tail[end] != b'm' {
                return None;
            }
            let parameters = std::str::from_utf8(&tail[..end]).ok()?;
            parameters
                .split(';')
                .filter_map(|p| p.parse::<u16>().ok())
                .any(|p| matches!(p,30..=37|38|90..=97))
                .then_some(&tail[..end])
        })
        .collect()
}
fn assert_animated_colors(bytes: &[u8], phase: &str) {
    let colors = color_updates(bytes);
    assert!(
        colors.len() >= 3,
        "{phase} footer needs repeated color updates: {:?}",
        String::from_utf8_lossy(bytes)
    );
    assert!(
        colors
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            >= 2,
        "{phase} footer must change colors rather than only emit reset codes"
    );
}

// Synthetic embedding endpoint: one durable authentication pause, then success.
async fn embedding_fixture() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut first = true;
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let split = loop {
                let mut buffer = [0; 4096];
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(i) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                    break i + 4;
                }
            };
            let length = String::from_utf8_lossy(&bytes[..split])
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|n| n.trim().parse::<usize>().ok())
                })
                .unwrap();
            while bytes.len() < split + length {
                let mut buffer = [0; 4096];
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
            }
            let request: serde_json::Value =
                serde_json::from_slice(&bytes[split..split + length]).unwrap();
            assert_eq!(request["model"], "embedding-fixture");
            let (code, body) = if first {
                first = false;
                (
                    401,
                    json!({"error":{"code":"invalid_api_key","message":"synthetic pause"}}),
                )
            } else {
                (200, json!({"data":[{"index":0,"embedding":[1.0,0.0,0.0]}]}))
            };
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 {code} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (url, task)
}
async fn seed_paused_history(data: &std::path::Path, source: &str) -> (String, String) {
    use sha2::{Digest, Sha256};
    use shellboy::{config::Config, index::IndexService, storage::DbWorker};
    use std::sync::Arc;
    std::fs::create_dir_all(data).unwrap();
    let db = DbWorker::open_with_manual_quiet(data.join("shellboy.db"))
        .await
        .unwrap();
    let service = IndexService::new(db.clone(), Arc::new(Config::parse(source).unwrap()));
    let source = json!({"role":"user","content":[{"type":"input_text","text":"synthetic paused index source"}]}).to_string();
    let body_hash = Sha256::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    db.call(move |db| {
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash) VALUES('paused-source','user','2026-10-30T00:00:00Z',?1,?2,?3)", rusqlite::params![source,source.len() as i64,body_hash])?;
        Ok(())
    }).await.unwrap();
    service
        .enqueue_new(&["paused-source".into()])
        .await
        .unwrap();
    service
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap();
    let status = service.status(Default::default()).await.unwrap();
    assert!(status.paused);
    let paused_at = status.paused_at.unwrap();
    while service
        .process_one(tokio_util::sync::CancellationToken::new())
        .await
        .unwrap()
    {}
    assert_eq!(service.status(Default::default()).await.unwrap().failed, 0);
    let thread = uuid::Uuid::new_v4().to_string();
    let target = thread.clone();
    let saved_at = paused_at.clone();
    let cwd = data.parent().unwrap().to_string_lossy().into_owned();
    let agents = data
        .parent()
        .unwrap()
        .join("AGENTS.md")
        .to_string_lossy()
        .into_owned();
    db.call(move |db| {
        let payload = json!({"role":"developer","content":[{"type":"input_text","text":format!("Shellboy event v1: {}",json!({"kind":"context_changed","payload":{"kind":"index_state","change":{"before":null,"after":{"paused":true,"pause_kind":"authentication","paused_at":saved_at,"pause_id":status.pause_id}}}}))}]}).to_string();
        let hash = Sha256::digest(payload.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        db.execute("INSERT INTO thread(id,title,cwd,agents_path,profile_id,model_id,updated_at) VALUES(?1,'Synthetic paused index',?2,?3,'fixture','fixture-model','2026-10-30T00:00:00Z')", rusqlite::params![target,cwd,agents])?;
        db.execute("INSERT INTO node(id,kind,created_at,payload_json,payload_bytes,body_hash) VALUES('pause-history','event','2026-10-30T00:00:00Z',?1,?2,?3)",rusqlite::params![payload,payload.len() as i64,hash])?;
        db.execute("INSERT INTO thread_path(thread_id,ordinal,node_id) VALUES(?1,0,'pause-history')",[&target])?;
        db.execute("UPDATE thread SET cursor_node_id='pause-history',selection_revision=1 WHERE id=?1",[&target])?;
        Ok(())
    }).await.unwrap();
    db.shutdown().await.unwrap();
    (thread, paused_at)
}

#[tokio::test]
async fn tui_startup_can_terminate_while_credential_inspection_is_blocked() {
    use std::os::unix::ffi::OsStrExt;
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    let credentials = root.path().join("credentials.toml");
    std::fs::write(&config, "").unwrap();
    let fifo = std::ffi::CString::new(credentials.as_os_str().as_bytes()).unwrap();
    // No writer: a synchronous inspection on the terminal thread would prevent
    // the startup render and the normal startup cancellation path.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let (mut master, mut slave) = (-1, -1);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 100,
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
    let mut terminal = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    let flags = unsafe { libc::fcntl(master, libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_shellboy"));
    crate::pty_session::isolate_child(&mut command);
    let data = root.path().join("data");
    let mut child = command
        .arg("--config")
        .arg(&config)
        .arg("--data-dir")
        .arg(&data)
        .current_dir(root.path())
        .env("TERM", "xterm-256color")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = Vec::new();
    collect_matching(
        &mut terminal,
        &mut output,
        "startup paints while inspection is blocked",
        |bytes| {
            bytes
                .windows(b"\x1b[?1049h".len())
                .any(|part| part == b"\x1b[?1049h")
                && !emitted_text(bytes).trim().is_empty()
        },
    )
    .await;
    let pid = i32::try_from(child.id().unwrap()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    // Drain the PTY while shutdown repaints and restores the terminal.
    read_until(&mut terminal, &mut output, b"\x1b[?1049l").await;
    let status =
        crate::test_watchdog::watchdog("quit with blocked credential inspection", child.wait())
            .await
            .unwrap()
            .unwrap();
    assert!(status.success(), "{status}");
    assert!(!data.join("endpoint.json").exists());
}

fn open_test_pty() -> (File, File) {
    let mut master = -1;
    let mut slave = -1;
    let mut size = libc::winsize {
        ws_row: 28,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: pointers refer to live output descriptors and an initialized size;
    // ownership of successful returned descriptors transfers immediately to File.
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
    let terminal = unsafe { File::from_raw_fd(master) };
    let slave = unsafe { File::from_raw_fd(slave) };
    // SAFETY: fcntl changes flags on this live owned pty only.
    let flags = unsafe { libc::fcntl(terminal.as_raw_fd(), libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe {
            libc::fcntl(
                terminal.as_raw_fd(),
                libc::F_SETFL,
                flags | libc::O_NONBLOCK,
            )
        },
        0
    );
    (terminal, slave)
}

#[tokio::test]
async fn real_tui_draws_box_borders_after_wezterm_cursor_reports() {
    let binary = std::env::var_os("SHELLBOY_TEST_CLI_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_shellboy").into());
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    let data = root.path().join("data");
    std::fs::write(&config, "").unwrap();
    let _owner =
        crate::pty_session::ServeFixture::start(&binary, root.path(), &config, &data).await;
    let (mut terminal, slave) = open_test_pty();
    let mut command = tokio::process::Command::new(&binary);
    crate::pty_session::isolate_child(&mut command);
    let mut child = command
        .arg("--config")
        .arg(&config)
        .arg("--data-dir")
        .arg(&data)
        .current_dir(root.path())
        .env("TERM", "xterm-256color")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut screen = crate::tui_shutdown::pty_screen::Screen::new(28, 100);
    let mut typed = false;
    const INPUT: &str = "composer-width-witness";
    let reader = pty_reader(&terminal);
    crate::test_watchdog::watchdog("ready composer with a box border", async {
        loop {
            let mut buffer = [0; 8192];
            let count = read_pty(&reader, &mut buffer).await.unwrap();
            assert_ne!(count, 0, "PTY closed before composer readiness");
            for byte in &buffer[..count] {
                screen.feed(std::slice::from_ref(byte));
                if screen.raw.ends_with(b"\x1b[6n") {
                    // The tagged WezTerm answers a standard DSR with one-based CPR
                    // at the current cursor (narrow probe: ESC[11;2R and ESC[11;3R).
                    let (row, col) = screen.cursor_position();
                    write!(terminal, "\x1b[{};{}R", row + 1, col + 1).unwrap();
                }
            }
            let frame = &screen.completed;
            // The interactive composer requests a visible cursor when it owns input.
            if !typed && screen.completed_cursor_visible {
                terminal.write_all(INPUT.as_bytes()).unwrap();
                typed = true;
            }
            let mut lines = frame.lines().peekable();
            while let Some(top) = lines.next() {
                let Some(left) = top.find('\u{250c}') else {
                    continue;
                };
                let Some(input) = lines.peek() else {
                    break;
                };
                // The next row must carry our unsubmitted draft inside this box,
                // with its vertical border aligned to the top-left corner.
                if typed
                    && input.contains(INPUT)
                    && input.chars().nth(top[..left].chars().count()) == Some('\u{2502}')
                {
                    return;
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("No ready composer box:\n{}", screen.diagnostic()));
    let pid = i32::try_from(child.id().unwrap()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    read_until(&mut terminal, &mut screen.raw, b"\x1b[?1049l").await;
    let status = crate::test_watchdog::watchdog("quit after measured composer frame", child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "{status}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_tui_accepts_text_renders_proxy_response_and_exits_cleanly() {
    let binary = std::env::var_os("SHELLBOY_TEST_CLI_BINARY")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_shellboy").into());
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = root.path().join("config.toml");
    let data = root.path().join("data");
    let (embedding_url, embedding_proxy) = embedding_fixture().await;
    let config_source = format!(
        "default_connection='fixture'\ndefault_model='fixture-model'\n[ui]\nlanguage='ja'\n[connections.fixture]\nbase_url='http://{}/v1'\n[connections.embedding]\nbase_url='{embedding_url}'\n[embedding]\nconnection='embedding'\nmodel='embedding-fixture'\n",
        listener.local_addr().unwrap()
    );
    std::fs::write(&config, &config_source).unwrap();
    let (paused_thread, paused_at) = seed_paused_history(&data, &config_source).await;
    let _owner =
        crate::pty_session::ServeFixture::start(&binary, root.path(), &config, &data).await;
    let owner_instance = || {
        serde_json::from_slice::<shellboy::app::Endpoint>(
            &std::fs::read(data.join("endpoint.json")).unwrap(),
        )
        .unwrap()
        .instance_id
    };
    let instance = owner_instance();

    let (allow_delta, delta_ready) = tokio::sync::oneshot::channel();
    let (allow_completion, completion_ready) = tokio::sync::oneshot::channel();
    let proxy = tokio::spawn(async move {
        let (mut stream, _) = crate::test_watchdog::watchdog(
            "tests/tui_process.rs: real_tui_accepts_text_renders_proxy_response_and_exits_cleanly",
            listener.accept(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut bytes = Vec::new();
        let split = loop {
            let mut buffer = [0; 4096];
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(index) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                break index + 4;
            }
        };
        let length = String::from_utf8_lossy(&bytes[..split])
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse::<usize>().ok())
            })
            .unwrap();
        while bytes.len() < split + length {
            let mut buffer = [0; 4096];
            let count = stream.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&buffer[..count]);
        }
        let request: serde_json::Value =
            serde_json::from_slice(&bytes[split..split + length]).unwrap();
        assert_eq!(request["store"], false);
        assert!(request.to_string().contains("hello from actual terminal"));
        let code = (0..100)
            .map(|line| format!("let line_{line:03} = {line};\n"))
            .collect::<String>();
        let answer = format!("# Native scrolling\n\n```rust\n{code}```\n\nSHELLBOY_TUI_OK");
        let response = json!({"id":"tui-fixture","status":"completed","output":[{"type":"message","id":"answer","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":answer}]}]});
        let delta = format!(
            "data: {}\n\n",
            json!({"type":"response.output_text.delta","item_id":"fixture-message","content_index":0,"delta":answer})
        );
        let complete = format!(
            "data: {}\n\n",
            json!({"type":"response.completed","response":response})
        );
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            delta.len() + complete.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        crate::test_watchdog::watchdog(
            "tests/tui_process.rs: real_tui_accepts_text_renders_proxy_response_and_exits_cleanly",
            delta_ready,
        )
        .await
        .unwrap()
        .unwrap();
        stream.write_all(delta.as_bytes()).await.unwrap();
        crate::test_watchdog::watchdog(
            "tests/tui_process.rs: real_tui_accepts_text_renders_proxy_response_and_exits_cleanly",
            completion_ready,
        )
        .await
        .unwrap()
        .unwrap();
        stream.write_all(complete.as_bytes()).await.unwrap();
    });
    let (mut terminal, slave) = open_test_pty();
    let mut foreign_output = slave.try_clone().unwrap();
    let mut child_command = tokio::process::Command::new(&binary);
    crate::pty_session::isolate_child(&mut child_command);
    let mut child = child_command
        .arg("--config")
        .arg(&config)
        .arg("--data-dir")
        .arg(&data)
        .current_dir(root.path())
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = Vec::new();
    // The bootstrap screen also contains F1; only the composer footer proves
    // the interactive UI is ready to accept thread-management input.
    read_until(&mut terminal, &mut output, b"F1").await;
    read_until_ready(&mut terminal, &mut output).await;
    read_repaint_text(
        &mut terminal,
        &mut output,
        &["⌕", "索引停止中", "認証・利用枠"],
    )
    .await;
    // Load an immutable pause observation from disk, then use real management
    // dispatch to clear it after the failed work was discarded.
    terminal
        .write_all(format!("/switch {paused_thread}\r").as_bytes())
        .unwrap();
    read_until_text(&mut terminal, &mut output, "/index > T").await;
    read_until_text(&mut terminal, &mut output, &paused_at).await;
    read_repaint_text(
        &mut terminal,
        &mut output,
        &["⌕", "索引停止中", "認証・利用枠"],
    )
    .await;
    terminal.write_all(b"/index\r").unwrap();
    read_until_text(&mut terminal, &mut output, "P 費用preview").await;
    terminal.write_all(b"p").unwrap();
    read_until_text(&mut terminal, &mut output, "対象を明示してください").await;
    terminal.write_all(b"t").unwrap();
    read_repaint_text(
        &mut terminal,
        &mut output,
        &[
            "索引処理の実行確認",
            "索引作成の一時停止を解除",
            "再開できる資料: 0",
            "Y 実行",
        ],
    )
    .await;
    use shellboy::protocol::{Command, EventsWaitArgs, IndexStatusArgs};
    let index_event = async |change_cursor| {
        let response = shellboy::ipc::call(
            &data,
            Command::EventsWait(EventsWaitArgs {
                change_cursor,
                timeout_ms: crate::test_watchdog::WATCHDOG.as_millis() as u64,
                execution_thread_id: None,
                thread_ids: Vec::new(),
                include_text: false,
                include_reasoning_activity: false,
                include_output: false,
                include_calls: false,
                history_thread_ids: Vec::new(),
                outputs_thread_ids: Vec::new(),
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
        response.result.unwrap()
    };
    let initial = index_event(None).await;
    terminal.write_all(b"y").unwrap();
    let reader = pty_reader(&terminal);
    let saved = async {
        let mut cursor = initial["change_cursor"].as_str().unwrap().to_owned();
        loop {
            let page = index_event(Some(cursor)).await;
            cursor = page["change_cursor"].as_str().unwrap().to_owned();
            if page["index_changed"] == true {
                let response = shellboy::ipc::call(
                    &data,
                    Command::IndexStatus(IndexStatusArgs::default()),
                    None,
                    None,
                )
                .await
                .unwrap();
                assert!(response.ok, "{:?}", response.error);
                if response.result.unwrap()["paused"] == false {
                    break;
                }
            }
        }
    };
    crate::test_watchdog::watchdog("committed index restart while PTY drains", async {
        tokio::pin!(saved);
        loop {
            let mut bytes = [0; 8192];
            tokio::select! {
                () = &mut saved => break,
                received = read_pty(&reader, &mut bytes) => {
                    let received = received.unwrap();
                    assert_ne!(received, 0, "PTY closed before index restart");
                    output.extend_from_slice(&bytes[..received]);
                    assert!(output.len() < 4 * 1024 * 1024, "terminal output flood");
                }
            }
        }
    })
    .await
    .unwrap();
    terminal.write_all(b"s").unwrap();
    read_repaint_text(&mut terminal, &mut output, &["一時停止: false"]).await;
    terminal.write_all(b"\x1b[27u").unwrap();
    read_repaint_facts(&mut terminal, &mut output, &["F1"], &["索引停止中"]).await;
    terminal.write_all(b"hello from actual terminal\r").unwrap();
    // #85: this fixture already delivered HTTP headers, so reception is observed.
    read_until_text(&mut terminal, &mut output, "応答受信中").await;
    let waiting = collect_matching(
        &mut terminal,
        &mut output,
        "waiting color changes",
        |bytes| {
            let colors = color_updates(bytes);
            colors.len() >= 3 && colors.windows(2).any(|pair| pair[0] != pair[1])
        },
    )
    .await;
    assert_animated_colors(&waiting, "waiting");
    // Input is handled while the mocked request is deliberately stalled.
    terminal
        .write_all(b"\x1b[200~EDITABLE_WHILE_WAITING\x1b[201~")
        .unwrap();
    read_until_text(&mut terminal, &mut output, "EDITABLE_WHILE_WAITING").await;
    allow_delta.send(()).unwrap();
    read_until_text(&mut terminal, &mut output, "応答受信中").await;
    read_until_text(&mut terminal, &mut output, "SHELLBOY_TUI_OK").await;
    let receiving = collect_matching(
        &mut terminal,
        &mut output,
        "receiving color changes",
        |bytes| {
            let colors = color_updates(bytes);
            colors.len() >= 3 && colors.windows(2).any(|pair| pair[0] != pair[1])
        },
    )
    .await;
    assert_animated_colors(&receiving, "receiving");
    // A real mouse event pauses on the provisional attempt before the driver
    // commits a distinct persisted assistant node. Exact row identity is
    // asserted by TestBackend; emitted PTY bytes are not a screen emulator.
    terminal.write_all(b"\x1b[<64;10;5M").unwrap();
    read_repaint_text(&mut terminal, &mut output, &["v"]).await;
    allow_completion.send(()).unwrap();
    read_repaint_text(&mut terminal, &mut output, &["✓", "v"]).await;
    // Static-idle redraw is tested with the deterministic draw budget, not a
    // finite window with no PTY bytes (which cannot prove future absence).
    assert!(emitted_text(&output).contains("✓"));
    // An external terminal writer can invalidate the app's remembered screen.
    let foreign_writer = tokio::task::spawn_blocking(move || {
        foreign_output.write_all(b"\x1b[3;79HFOREIGN_SCREEN_MARKER")
    });
    let foreign = collect_matching(
        &mut terminal,
        &mut output,
        "foreign writer marker",
        |bytes| {
            bytes
                .windows(b"FOREIGN_SCREEN_MARKER".len())
                .any(|v| v == b"FOREIGN_SCREEN_MARKER")
        },
    )
    .await;
    assert!(
        foreign
            .windows(b"FOREIGN_SCREEN_MARKER".len())
            .any(|v| v == b"FOREIGN_SCREEN_MARKER")
    );
    crate::test_watchdog::watchdog(
        "foreign PTY writer completes while master drains",
        foreign_writer,
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    terminal.write_all(&[0x0c]).unwrap(); // Ctrl+L
    let repaint = collect_matching(
        &mut terminal,
        &mut output,
        "manual repaint draft",
        |bytes| {
            bytes.windows(4).any(|b| b == b"\x1b[2J")
                && emitted_text(bytes).contains("EDITABLE_WHILE_WAITING")
                && emitted_text(bytes).contains("v")
        },
    )
    .await;
    assert!(
        repaint.windows(4).any(|v| v == b"\x1b[2J"),
        "manual repaint must clear the real terminal"
    );
    let text = emitted_text(&repaint);
    assert!(
        text.contains("EDITABLE_WHILE_WAITING"),
        "draft must survive repaint: {text}"
    );
    assert!(
        text.contains("v"),
        "scroll anchor/follow must survive repaint: {text}"
    );
    assert!(!text.contains("FOREIGN_SCREEN_MARKER"));
    // Explicit return-to-tail must recover the paid response after the paused
    // provisional node was replaced by its canonical saved source.
    terminal.write_all(b"\x1b[1;5F").unwrap();
    read_repaint_text(&mut terminal, &mut output, &["SHELLBOY_TUI_OK"]).await;
    terminal.write_all(&[0x11]).unwrap(); // Ctrl+Q after raw mode has disabled IXON.
    // A terminal emulator keeps reading while its child shuts down. Without
    // draining the master here, a final redraw can fill the PTY buffer and
    // block the child's terminal writer before it can exit.
    let reader = pty_reader(&terminal);
    let status = crate::test_watchdog::watchdog("native PTY exit while output drains", async {
        loop {
            let mut buffer = [0; 8192];
            tokio::select! {
                status = child.wait() => break status.unwrap(),
                read = read_pty(&reader, &mut buffer) => match read {
                    Ok(0) => break child.wait().await.unwrap(),
                    Ok(n) => output.extend_from_slice(&buffer[..n]),
                    Err(error) if error.raw_os_error() == Some(libc::EIO) => break child.wait().await.unwrap(),
                    Err(error) => panic!("PTY read during shutdown: {error}"),
                }
            }
        }
    }).await.unwrap();
    let mut tail = [0; 2048];
    if let Ok(count) = terminal.read(&mut tail) {
        output.extend_from_slice(&tail[..count]);
    }
    assert!(
        status.success(),
        "{status}: {}",
        String::from_utf8_lossy(&output[output.len().saturating_sub(2048)..])
    );
    proxy.await.unwrap();
    let db = rusqlite::Connection::open(data.join("shellboy.db")).unwrap();
    let complete: i64 = db
        .query_row(
            "SELECT count(*) FROM turn WHERE state='completed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(complete, 1);
    let response: String = db
        .query_row(
            "SELECT payload_json FROM node WHERE kind='assistant_response' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(response.contains("let line_000 = 0;"));
    assert!(response.contains("let line_099 = 99;"));
    assert!(response.contains("SHELLBOY_TUI_OK"));
    let draft: String = db
        .query_row(
            "SELECT body_json FROM draft WHERE state='editing' ORDER BY updated_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(draft.contains("EDITABLE_WHILE_WAITING"));
    assert_eq!(owner_instance(), instance);
    let owner_probe = shellboy::ipc::call(
        &data,
        shellboy::protocol::Command::ThreadList(Default::default()),
        None,
        None,
    )
    .await
    .unwrap();
    assert!(owner_probe.ok, "{:?}", owner_probe.error);

    let pauses: i64 = db
        .query_row(
            "SELECT count(*) FROM app_meta WHERE key LIKE 'index.pause.%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pauses, 0, "explicit retry clears the saved pause");
    embedding_proxy.abort();
    let _ = embedding_proxy.await;
}
