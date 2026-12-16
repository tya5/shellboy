use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::io::Read;

const LIMIT: usize = 1024;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Serve,
    Vacuum,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Holder {
    pid: u32,
    started_at: String,
    command: String,
    core_version: String,
    mode: Mode,
    verify_required: bool,
}

impl Holder {
    pub(super) fn record(mode: Mode, verify_required: bool) -> Vec<u8> {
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
            command: match mode {
                Mode::Serve => format!("{program} serve"),
                Mode::Vacuum => format!("{program} storage vacuum"),
            },
            core_version: env!("CARGO_PKG_VERSION").into(),
            mode,
            verify_required,
        };
        let mut line = serde_json::to_vec(&holder).expect("holder fields serialize");
        line.push(b'\n');
        line
    }

    pub(crate) fn read(file: &std::fs::File) -> Option<Self> {
        let mut line = Vec::new();
        file.take((LIMIT + 1) as u64).read_to_end(&mut line).ok()?;
        Self::parse(&line)
    }

    pub(super) fn permits_scoped_recovery(&self) -> bool {
        matches!(self.mode, Mode::Serve) && !self.verify_required
    }

    pub(super) fn parse(line: &[u8]) -> Option<Self> {
        let body = line.strip_suffix(b"\n")?;
        if line.len() > LIMIT || body.contains(&b'\n') {
            return None;
        }
        let holder: Self = serde_json::from_slice(body).ok()?;
        (holder.pid != 0
            && valid_text(&holder.started_at, 32)
            && chrono::NaiveDateTime::parse_from_str(&holder.started_at, "%Y-%m-%d %H:%M UTC")
                .is_ok()
            && valid_text(&holder.command, 143)
            && valid_text(&holder.core_version, 64))
        .then_some(holder)
    }

    pub(crate) fn description(&self) -> String {
        format!(
            "last recorded owner: process {} ({}, Core {}, started {})",
            self.pid, self.command, self.core_version, self.started_at
        )
    }
}

fn valid_text(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}
