//! Version 1 of the Core-to-adapter filter. Slice 1 constructs the request at
//! the owner boundary but refuses execution. Pipe/process ownership is slice 2.
use super::Binding;
use crate::{config::Config, protocol::{ApiError, ErrorCode}};

const VERSION: &str = "1";

struct Run<'a> {
    thread: &'a str,
    turn: &'a str,
    model: &'a str,
    effort: Option<&'a str>,
    session: &'a str,
    resume: bool,
}

impl<'a> Run<'a> {
    fn argv(&self) -> Vec<&'a str> {
        let mut args = vec!["run", "--version", VERSION, "--thread", self.thread,
            "--turn", self.turn, "--model", self.model, "--session", self.session];
        if let Some(effort) = self.effort {
            args.extend(["--effort", effort]);
        }
        if self.resume {
            args.push("--resume");
        }
        args
    }
}

impl Binding {
    pub(crate) fn stub(&self, config: &Config, alias: &str, model: &str,
        effort: Option<&str>, thread: &str, turn: &str) -> ApiError {
        if let Err(error) = self.resolve(config, alias, model, effort) {
            return error;
        }
        // No existing Agent Thread can have launched a vendor Turn in slice 1.
        let request = Run { thread, turn, model, effort, session: &self.session_handle, resume: false };
        refuse_execution(&request.argv())
    }
}

fn refuse_execution(_argv: &[&str]) -> ApiError {
    ApiError::new(ErrorCode::InvalidState, "Agent execution is not available in this feature slice")
}

#[cfg(test)]
mod tests;
