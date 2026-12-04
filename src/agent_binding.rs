use crate::{
    config::{AgentConnection, Config, ConnectionKind},
    protocol::{ApiError, ErrorCode},
};
use rusqlite::{Connection, OptionalExtension};

pub(crate) struct Binding {
    pub adapter_id: String,
}

pub(crate) fn read(db: &Connection, thread: &str) -> rusqlite::Result<Option<Binding>> {
    db.query_row(
        "SELECT adapter_id FROM agent_binding WHERE thread_id=?1",
        [thread],
        |row| {
            Ok(Binding {
                adapter_id: row.get(0)?,
            })
        },
    )
    .optional()
}

pub(crate) fn require_model(db: &Connection, thread: &str) -> Result<(), ApiError> {
    if read(db, thread)
        .map_err(|error| crate::storage::StorageError::from(error).into_api_error())?
        .is_some()
    {
        return Err(ApiError::new(
            ErrorCode::InvalidState,
            "Operation is not supported for Agent Threads",
        ));
    }
    Ok(())
}

pub(crate) fn unavailable() -> ApiError {
    ApiError::new(
        ErrorCode::ConfigInvalid,
        "Agent backend unavailable or disallowed by owner policy",
    )
}

pub(crate) fn configured<'a>(
    config: &'a Config,
    alias: &str,
) -> Result<&'a AgentConnection, ApiError> {
    let Some(ConnectionKind::Agent(agent)) = config.connections.get(alias) else {
        return Err(unavailable());
    };
    if !config.agent_allowlist.contains(&agent.adapter_id) {
        return Err(unavailable());
    }
    Ok(agent)
}

impl Binding {
    pub(crate) fn resolve<'a>(
        &self,
        config: &'a Config,
        alias: &str,
        model: &str,
        effort: Option<&str>,
    ) -> Result<&'a AgentConnection, ApiError> {
        let agent = configured(config, alias)?;
        if agent.adapter_id != self.adapter_id || !valid_choice(agent, model, effort) {
            return Err(unavailable());
        }
        Ok(agent)
    }

    pub(crate) fn stub(
        &self,
        config: &Config,
        alias: &str,
        model: &str,
        effort: Option<&str>,
    ) -> Result<(), ApiError> {
        self.resolve(config, alias, model, effort)?;
        Err(ApiError::new(
            ErrorCode::InvalidState,
            "Agent execution is not available in this feature slice",
        ))
    }
}

pub(crate) fn valid_choice(agent: &AgentConnection, model: &str, effort: Option<&str>) -> bool {
    agent.models.get(model).is_some_and(|efforts| {
        effort.is_none_or(|effort| efforts.iter().any(|item| item == effort))
    })
}
