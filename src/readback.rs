//! Saved readback projections; no new receipts, provider calls or source writes.
use crate::protocol::{
    ApiError, CompactListArgs, ErrorCode, RunStopSettlementFailure, ShellListArgs,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
mod compact;
mod compact_display;
mod run_wait;
mod shell;
mod time;
pub(crate) use compact::list as compactions;
pub(crate) use compact::{
    RawCompactions, prepare as prepare_compactions, read_tx as read_compactions_tx,
};
pub(crate) use compact_display::last_compaction;
pub(crate) use run_wait::read as run_wait_reason;
pub(crate) use shell::{
    SHELL_DESCRIPTION_SQL, list as shells, shell_command_prefix_sql, shell_display_command,
    shell_display_description,
};
pub(crate) use time::{Window, nanos, seconds};
pub(crate) fn decode_stop_settlement_failure(
    reason: Option<&str>,
) -> Result<Option<RunStopSettlementFailure>, ApiError> {
    reason
        .map(|reason| {
            RunStopSettlementFailure::parse(reason).ok_or_else(|| {
                ApiError::new(
                    ErrorCode::InvalidState,
                    "unknown saved stop settlement failure",
                )
            })
        })
        .transpose()
}

fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::InvalidArgument, message)
}
fn error(e: rusqlite::Error) -> ApiError {
    crate::storage::sqlite_api_error(&e, format!("saved readback failed: {e}"))
}
fn limit(n: u32) -> Result<(), ApiError> {
    if (1..=200).contains(&n) {
        Ok(())
    } else {
        Err(invalid("limit must be in 1..=200"))
    }
}
impl crate::protocol::ValidateArgument for CompactListArgs {
    fn validate(&self) -> Result<(), ApiError> {
        limit(self.limit)?;
        Window::new(self.since.as_deref(), self.until.as_deref())?;
        if self
            .thread_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 1024)
        {
            return Err(invalid("invalid thread ID"));
        }
        Ok(())
    }
}
impl crate::protocol::ValidateArgument for ShellListArgs {
    fn validate(&self) -> Result<(), ApiError> {
        limit(self.limit)?;
        if self.execution_ids.is_some() && self.active_run_ids.is_some() {
            return Err(invalid(
                "Execution IDs and active Run IDs cannot be combined",
            ));
        }
        if let Some(ids) = self.execution_ids.as_ref().or(self.active_run_ids.as_ref()) {
            if self.thread_id.is_some()
                || self.since.is_some()
                || self.until.is_some()
                || self.command_contains.is_some()
                || self.state.is_some()
                || self.exit_code.is_some()
                || self.cursor.is_some()
                || self.limit != crate::protocol::DEFAULT_LIST_LIMIT
            {
                return Err(invalid(
                    "Exact execution or active Run IDs cannot be combined with shell discovery options",
                ));
            }
            if ids.is_empty()
                || ids.len() > crate::protocol::MAX_LIST_LIMIT as usize
                || ids.iter().any(|id| id.trim().is_empty() || id.len() > 256)
                || ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len()
            {
                return Err(invalid(
                    "Expected 1 to 200 distinct execution or Run IDs of at most 256 bytes each",
                ));
            }
            return Ok(());
        }
        Window::new(self.since.as_deref(), self.until.as_deref())?;
        if self
            .thread_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 1024)
            || self
                .command_contains
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.len() > 512)
            || self.cursor.as_ref().is_some_and(|s| s.len() > 8192)
        {
            return Err(invalid("invalid or excessive shell list filter"));
        }
        if self.state.as_deref().is_some_and(|s| {
            ![
                "starting", "running", "stopping", "exited", "failed", "stopped",
            ]
            .contains(&s)
        }) {
            return Err(invalid("unknown shell state"));
        }
        Ok(())
    }
}

pub(crate) fn register(db: &Connection) -> Result<(), ApiError> {
    crate::usage_totals::register(db).map_err(error)?;
    let flags = rusqlite::functions::FunctionFlags::SQLITE_UTF8
        | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function("readback_chars", 1, flags, |ctx| {
        Ok(ctx
            .get_raw(0)
            .as_str()
            .ok()
            .map(|s| s.chars().count() as i64))
    })
    .map_err(error)?;
    register_shell_prefix(db)
}

pub(crate) fn register_shell_prefix(db: &Connection) -> Result<(), ApiError> {
    let flags = rusqlite::functions::FunctionFlags::SQLITE_UTF8
        | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC;
    db.create_scalar_function("readback_prefix", 1, flags, |ctx| {
        Ok(ctx
            .get_raw(0)
            .as_str()
            .ok()
            .map(|s| s.chars().take(8192).collect::<String>()))
    })
    .map_err(error)?;
    Ok(())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
pub(crate) mod tests;
