//! Only the agent discriminator and handler argv belong to Core.
use super::*;
use serde::{Deserializer, Serializer};
use shellboy_protocol::agent::ContextOccupancy;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConnection {
    kind: AgentKind,
    handler: Handler,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AgentKind {
    Agent,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handler {
    command: Vec<String>,
}

impl AgentConnection {
    pub fn command(&self) -> &[String] {
        &self.handler.command
    }

    pub(crate) fn definition_digest(&self, connection: &str) -> String {
        crate::digest::sha256_hex(
            serde_json::to_vec(&("agent-session-v1", connection, self.command()))
                .expect("literal argv serializes"),
        )
    }

    pub(super) fn validate(&self, name: &str) -> Result<(), ConfigError> {
        let argv = self.command();
        if argv.first().is_none_or(|arg| arg.is_empty())
            || argv.iter().any(|arg| arg.contains('\0'))
        {
            return Err(invalid(
                format!("connections.{name}.handler.command"),
                "expected nonempty executable argv without NUL",
            ));
        }
        Ok(())
    }
}

/// The opaque session and its stable definition identity share one Thread column.
#[derive(Serialize, Deserialize)]
pub(crate) struct AgentSession {
    definition: String,
    session: String,
    /// The agent's latest context occupancy for this very session (#745). A new session is a
    /// new envelope, so it starts without one. An older binary ignores the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<ContextOccupancy>,
}

impl AgentSession {
    pub(crate) fn bind(connection: &str, config: &AgentConnection, session: String) -> Self {
        let definition = config.definition_digest(connection);
        Self {
            definition,
            session,
            context: None,
        }
    }

    pub(crate) fn encode(&self) -> String {
        serde_json::to_string(self).expect("session envelope serializes")
    }

    /// The envelope with `context`, when `raw` is the envelope of exactly this session under
    /// this definition; `None` when it is another session's or a stale definition's (nothing
    /// to write) or when the pair is already stored.
    pub(crate) fn with_context(
        raw: &str,
        session: &str,
        definition: &AgentConnection,
        connection: &str,
        context: ContextOccupancy,
    ) -> Option<String> {
        let mut saved: Self = serde_json::from_str(raw).ok()?;
        if saved.session != session
            || saved.definition != definition.definition_digest(connection)
            || saved.context == Some(context)
        {
            return None;
        }
        saved.context = Some(context);
        Some(saved.encode())
    }

    /// The stored pair of the session this Thread's current definition still owns.
    pub(crate) fn context(
        raw: &str,
        connection: &str,
        config: &AgentConnection,
    ) -> Option<ContextOccupancy> {
        let saved: Self = serde_json::from_str(raw).ok()?;
        (saved.definition == config.definition_digest(connection))
            .then_some(saved.context)
            .flatten()
    }

    pub(crate) fn recover(raw: &str, connection: &str, config: &AgentConnection) -> Option<String> {
        let saved: Self = serde_json::from_str(raw).ok()?;
        let current = Self::bind(connection, config, saved.session);
        (saved.definition == current.definition).then_some(current.session)
    }
}

impl<'de> Deserialize<'de> for Connection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::deserialize(deserializer)
    }
}

impl Serialize for Connection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(agent) = &self.agent {
            agent.serialize(serializer)
        } else {
            Self::serialize(self, serializer)
        }
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_session_requires_the_same_literal_connection_definition() {
        let parse = |argv| {
            let text = format!("[connections.agent]\nkind='agent'\nhandler.command={argv}\n");
            Config::parse(&text).unwrap().connections["agent"]
                .agent
                .clone()
                .unwrap()
        };
        let old = parse("['fixture', 'a b']");
        let saved = AgentSession::bind("agent", &old, "opaque".into()).encode();
        assert_eq!(
            AgentSession::recover(&saved, "agent", &parse("['fixture', 'a b']")).as_deref(),
            Some("opaque")
        );
        assert_eq!(
            AgentSession::recover(&saved, "agent", &parse("['fixture', 'a', 'b']")),
            None
        );
        assert_eq!(AgentSession::recover(&saved, "other", &old), None);
        assert_eq!(AgentSession::recover("opaque", "agent", &old), None);
    }

    /// #745: a binary from before the pair (v0.30.1) reads the envelope that carries it: its
    /// `AgentSession` had exactly these two fields and no `deny_unknown_fields`.
    #[test]
    fn an_older_binary_reads_the_envelope_with_a_context_pair() {
        #[derive(Deserialize)]
        struct V0301 {
            definition: String,
            session: String,
        }
        let cfg = Config::parse("[connections.agent]\nkind='agent'\nhandler.command=['fixture']\n")
            .unwrap();
        let agent = cfg.connections["agent"].agent.clone().unwrap();
        let bound = AgentSession::bind("agent", &agent, "opaque".into()).encode();
        assert!(
            !bound.contains("context"),
            "a session without a pair writes no field"
        );
        let pair = ContextOccupancy { used: 5, size: 10 };
        let with = AgentSession::with_context(&bound, "opaque", &agent, "agent", pair).unwrap();
        assert!(with.contains("context"));
        let old: V0301 = serde_json::from_str(&with).unwrap();
        assert_eq!(old.session, "opaque");
        assert_eq!(old.definition, agent.definition_digest("agent"));
        assert_eq!(AgentSession::context(&with, "agent", &agent), Some(pair));
        assert_eq!(
            AgentSession::recover(&with, "agent", &agent).as_deref(),
            Some("opaque")
        );
    }

    #[test]
    fn parses_agent_argv_without_model_http_validation() {
        let cfg = Config::parse(
            r#"
            [connections.local_agent]
            kind = "agent"
            handler = { command = ["test-handler", "", "literal argument"] }
        "#,
        )
        .unwrap();
        let agent = cfg.connections["local_agent"].agent.as_ref().unwrap();
        assert_eq!(agent.command(), ["test-handler", "", "literal argument"]);
        #[derive(Serialize)]
        struct Fixture<'a> {
            connections: BTreeMap<&'a str, &'a Connection>,
        }
        let serialized = toml::to_string(&Fixture {
            connections: BTreeMap::from([("restored", &cfg.connections["local_agent"])]),
        })
        .unwrap();
        let restored = Config::parse(&serialized).unwrap();
        assert!(restored.connections["restored"].agent.as_ref() == Some(agent));
    }

    #[test]
    fn rejects_invalid_argv_and_unknown_agent_fields() {
        for definition in [
            r#"kind = "other"
handler = { command = ["handler"] }"#,
            r#"kind = "agent"
handler = { command = [] }"#,
            r#"kind = "agent"
handler = { command = [""] }"#,
            r#"kind = "agent"
handler = { command = ["handler", "\u0000"] }"#,
            r#"kind = "agent"
handler = { command = ["handler"], shell = true }"#,
            r#"kind = "agent"
handler = { command = "handler" }"#,
            r#"kind = "agent"
handler = { command = ["handler"] }
permission_policy = "ask""#,
            r#"kind = "agent"
handler = { command = ["handler"] }
base_url = "https://model.example/v1""#,
        ] {
            assert!(Config::parse(&format!("[connections.test]\n{definition}\n")).is_err());
        }
    }

    #[test]
    fn changing_a_literal_argument_changes_the_connection_cut() {
        let first = Config::parse(
            "[connections.test]\nkind = 'agent'\nhandler = { command = ['handler', 'one two'] }\n",
        )
        .unwrap();
        let second = Config::parse(
            "[connections.test]\nkind = 'agent'\nhandler = { command = ['handler', 'one', 'two'] }\n",
        ).unwrap();
        let first = &first.connections["test"];
        let second = &second.connections["test"];
        assert!(crate::config_edit::same_connection(first, &first.clone()));
        assert!(!crate::config_edit::same_connection(first, second));
        assert!(
            crate::model::http::HttpModelClient::for_connection("test", first.clone()).is_err()
        );
    }

    #[test]
    fn rejects_agent_embedding_and_preserves_strict_model_keys() {
        let cfg = "[embedding]\nconnection = 'test'\nmodel = 'm'\n[connections.test]\nkind = 'agent'\nhandler = { command = ['handler'] }\n";
        assert!(Config::parse(cfg).is_err());
        let model = "[connections.test]\nbase_url = 'https://model.example/v1'\n";
        assert!(
            Config::parse(model).unwrap().connections["test"]
                .agent
                .is_none()
        );
        assert!(Config::parse(&format!("{model}typo = true\n")).is_err());
    }
}
