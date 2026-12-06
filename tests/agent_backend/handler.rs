//! Child entry point, run by the real owner in a fresh test process.

use serde::Deserialize;
use serde_json::Value;
use shellboy::{ipc, protocol::Command};
use shellboy_protocol::agent::{CheckFinishArgs, CheckReport, HandlerKey, WaitArgs};
use std::path::PathBuf;

pub(super) const SCRIPT_FILE: &str = "agent-handler-script.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Script {
    pub(super) check: CheckReport,
    pub(super) turns: Vec<TurnScript>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TurnScript {
    pub(super) input: String,
    pub(super) text_deltas: Vec<String>,
    pub(super) duty: Duty,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub(super) enum Duty {
    None,
    Reply { text: String },
    Ignore,
}

#[test]
fn scripted_handler_child() {
    let Ok(token) = std::env::var("SHELLBOY_AGENT_HANDLER_TOKEN") else {
        return;
    };
    let script: Script = serde_json::from_slice(&std::fs::read(SCRIPT_FILE).unwrap()).unwrap();
    let key = HandlerKey {
        connection: std::env::var("SHELLBOY_AGENT_CONNECTION").unwrap(),
        token,
    };
    let data = PathBuf::from(std::env::var_os("SHELLBOY_DATA_DIR").unwrap());
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let work = call(
                &data,
                Command::AgentTurnWait(WaitArgs {
                    handler: key.clone(),
                }),
            )
            .await;
            assert_eq!(work["kind"], "check", "only check is wired on this stack");
            let args = CheckFinishArgs {
                handler: key,
                check_id: work["check_id"].as_str().unwrap().into(),
                report: script.check,
            };
            let result = call(&data, Command::AgentCheckFinish(args)).await;
            assert_eq!(result["kind"], "reported");
        });
}

pub(super) async fn call(data: &std::path::Path, command: Command) -> Value {
    let name = command.name();
    let reply = ipc::call(data, command, None, None)
        .await
        .unwrap_or_else(|error| panic!("{name} transport: {error}"));
    reply
        .result
        .unwrap_or_else(|| panic!("{name} refused: {:?}", reply.error))
}
