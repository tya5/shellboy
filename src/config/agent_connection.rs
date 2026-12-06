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

impl<'de> Deserialize<'de> for Connection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(transparent)]
        struct Model(#[serde(with = "Connection")] Connection);
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Agent(AgentConnection),
            Model(Box<Model>),
        }
        Ok(match Input::deserialize(deserializer)? {
            Input::Agent(agent) => Self {
                agent: Some(agent),
                ..Self::default()
            },
            Input::Model(model) => model.0,
        })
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let serialized = toml::to_string(&cfg.connections["local_agent"]).unwrap();
        let restored: Connection = toml::from_str(&serialized).unwrap();
        assert!(restored.agent.as_ref() == Some(agent));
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
