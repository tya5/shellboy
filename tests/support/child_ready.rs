//! Fixture-child readiness on its own loopback connection (#716).
//!
//! A child test binary never reports readiness on stdout. With one test thread
//! libtest writes `test <name> ... ` there without a newline before the test
//! runs, so a printed ready line arrives behind that prefix.
#![allow(dead_code)] // Each test binary and OS uses its own subset.
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

/// The child reads the parent's readiness port from this variable.
pub const PORT_ENV: &str = "SHELLBOY_FIXTURE_READY_PORT";

pub struct Readiness {
    listener: TcpListener,
}

impl Readiness {
    pub async fn bind() -> Self {
        Self {
            listener: TcpListener::bind("127.0.0.1:0").await.unwrap(),
        }
    }

    pub fn port(&self) -> String {
        self.listener.local_addr().unwrap().port().to_string()
    }

    /// Accept the next child connection and return its first complete line.
    /// The stream is returned open for a child that waits on it.
    pub async fn line(&self, waiting_for: &'static str) -> (String, TcpStream) {
        crate::test_watchdog::watchdog(waiting_for, async {
            let (stream, _) = self.listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let complete = line
                .strip_suffix('\n')
                .unwrap_or_else(|| panic!("{waiting_for}: incomplete line read: {line:?}"));
            (
                complete.strip_suffix('\r').unwrap_or(complete).to_owned(),
                reader.into_inner(),
            )
        })
        .await
        .unwrap()
    }

    /// Accept the next child connection and require exactly `frame`.
    pub async fn frame(&self, frame: &str) -> TcpStream {
        let (line, stream) = self.line("owned child reaches fixture boundary").await;
        assert_eq!(line, frame, "child readiness: last line read was {line:?}");
        stream
    }
}

/// Child side: send one ready line to the parent's readiness listener.
pub async fn announce(frame: &str) -> TcpStream {
    let port = std::env::var(PORT_ENV).expect("only invoke as an owned fixture child");
    let mut stream = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap()))
        .await
        .unwrap();
    stream
        .write_all(format!("{frame}\n").as_bytes())
        .await
        .unwrap();
    stream.flush().await.unwrap();
    stream
}
