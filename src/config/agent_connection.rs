//! Only the agent discriminator and handler argv belong to Core.
use super::*;
use serde::{Deserializer, Serializer};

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
}

impl AgentSession {
    pub(crate) fn bind(connection: &str, config: &AgentConnection, session: String) -> Self {
        let definition = config.definition_digest(connection);
        Self {
            definition,
            session,
        }
    }

    pub(crate) fn encode(&self) -> String {
        serde_json::to_string(self).expect("session envelope serializes")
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
