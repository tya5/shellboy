use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: usize = 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Holder {
    pid: u32,
    started_at: String,
    command: String,
    version: String,
}

impl Holder {
    pub(super) fn record() -> Vec<u8> {
        // Production owner initialization runs in `serve`, including detached TUI launches.
        let program = std::env::args_os()
            .next()
            .and_then(|arg| {
                std::path::Path::new(&arg)
                    .file_name()?
                    .to_str()
                    .map(str::to_owned)
            })
            .filter(|name| valid_text(name, 128))
            .unwrap_or_else(|| "shellboy".into());
        let holder = Self {
            pid: std::process::id(),
            started_at: Utc::now().format("%Y-%m-%d %H:%M UTC").to_string(),
            command: format!("{program} serve"),
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let mut line = serde_json::to_vec(&holder).expect("holder fields serialize");
        line.push(b'\n');
        line
    }

    pub(crate) fn read(file: &std::fs::File) -> Option<Self> {
        let mut line = Vec::new();
        file.take((LIMIT + 1) as u64).read_to_end(&mut line).ok()?;
        let body = line.strip_suffix(b"\n")?;
        if line.len() > LIMIT || body.contains(&b'\n') {
            return None;
        }
        let holder: Self = serde_json::from_slice(body).ok()?;
        (holder.pid != 0
            && chrono::NaiveDateTime::parse_from_str(&holder.started_at, "%Y-%m-%d %H:%M UTC")
                .is_ok()
            && valid_text(&holder.command, 134)
            && valid_text(&holder.version, 64))
        .then_some(holder)
    }

    pub(crate) fn description(&self) -> String {
        format!(
            "held by process {} ({}, Core {}, started {})",
            self.pid, self.command, self.version, self.started_at
        )
    }

    pub(crate) fn hint(&self) -> String {
        format!(
            "If this owner is not responding, verify that PID {} still belongs to this Shellboy owner in your system process viewer (Task Manager on Windows) before ending it. On Unix, use kill {} only after confirming the process.",
            self.pid, self.pid
        )
    }
}

fn valid_text(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}
