//! Outbound form of a delegated (external agent) step's tool calls and results.
//!
//! A delegated step saves the external agent's own tool names and call IDs,
//! which no provider rule constrains. They replay as a tool pair under one
//! fixed name that is never declared in `tools`, so the agent's tool output
//! stays in the provider's tool-result place, data rather than instruction
//! (#731). The form is a pure function of the saved item, so the replayed
//! prefix stays byte-stable.
use serde_json::{Value, json};

/// The one name every delegated call replays under.
pub(crate) const EXTERNAL_TOOL: &str = "external_tool";

/// A provider-safe call ID derived from the saved one: the same input always
/// gives the same ID, so a call and its result stay paired without a table.
pub(crate) fn call_id(saved: &Value) -> String {
    let digest = crate::digest::sha256_hex(saved.to_string());
    format!("external_{}", &digest[..24])
}

/// The outbound copy of one item of a delegated step, of its result node, or
/// of a spill of them (`spilled`). Assistant text and every other item replay
/// unchanged. A spilled result keeps the spill writer's omitted marker as its
/// output, with the command that reads the saved result back.
pub(super) fn outbound(item: Value, spilled: bool) -> Value {
    let field = |key: &str| item.get(key).unwrap_or(&Value::Null);
    match item.get("type").and_then(Value::as_str) {
        Some("function_call") => {
            // Fixed field order, independent of the JSON map implementation.
            let arguments = format!(
                "{{\"name\":{},\"arguments\":{}}}",
                field("name"),
                field("arguments")
            );
            json!({"type":"function_call","call_id":call_id(field("call_id")),"name":EXTERNAL_TOOL,"arguments":arguments})
        }
        Some("function_call_output") => {
            let mut output = field("output").clone();
            if spilled {
                output = read_back(output);
            }
            json!({"type":"function_call_output","call_id":call_id(field("call_id")),"output":output})
        }
        _ => item,
    }
}

/// The spill marker names the saved result node; a delegated result has no
/// shell execution, so its read command is the History read of that node.
fn read_back(output: Value) -> Value {
    let Some(mut marker) = output
        .as_str()
        .and_then(|text| serde_json::from_str::<serde_json::Map<String, Value>>(text).ok())
    else {
        return output;
    };
    let Some(node) = marker.get("original_node_id").and_then(Value::as_str) else {
        return output;
    };
    let command = format!("shellboy history read --node {node}");
    marker.insert("output_read".into(), Value::String(command));
    Value::String(Value::Object(marker).to_string())
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_and_results_become_one_fixed_tool_pair_and_text_is_unchanged() {
        let call = json!({"type":"function_call","call_id":"call 1/agent","name":"Read File","arguments":"{\"path\":\"notes.txt\"}"});
        let result = json!({"type":"function_call_output","call_id":"call 1/agent","output":"line one\nline \"two\""});
        let text = json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Reading."}]});
        let id = call_id(&json!("call 1/agent"));
        assert!(id.starts_with("external_") && id.len() == 33);
        assert!(id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        assert_eq!(
            outbound(call, false),
            json!({"type":"function_call","call_id":id,"name":"external_tool",
                "arguments":"{\"name\":\"Read File\",\"arguments\":\"{\\\"path\\\":\\\"notes.txt\\\"}\"}"})
        );
        assert_eq!(
            outbound(result, false),
            json!({"type":"function_call_output","call_id":id,"output":"line one\nline \"two\""})
        );
        assert_eq!(outbound(text.clone(), false), text);
        let marker =
            json!({"omitted":true,"call_id":"call 1/agent","original_node_id":"result-node"})
                .to_string();
        let spilled = outbound(
            json!({"type":"function_call_output","call_id":"call 1/agent","output":marker}),
            true,
        );
        let output: Value = serde_json::from_str(spilled["output"].as_str().unwrap()).unwrap();
        assert_eq!(output["omitted"], true);
        assert_eq!(
            output["output_read"],
            "shellboy history read --node result-node"
        );
        assert_eq!(spilled["call_id"], id);
    }

    /// The step's marker decides the call node and its group decides the
    /// result node; a later load reuses the cached frames, the prefix stays
    /// byte-stable and a native group is unchanged.
    #[tokio::test]
    async fn delegated_group_replays_as_a_fixed_tool_pair_with_a_stable_prefix() {
        use crate::control::replay::{ReplayCache, load_uncached};
        let root = tempfile::tempdir().unwrap();
        let worker = crate::storage::DbWorker::open(root.path().join("db"))
            .await
            .unwrap();
        let cache = ReplayCache::new(1_000_000);
        worker.call(move |db| {
            db.execute("INSERT INTO thread(id,cwd,agents_path,profile_id,model_id,updated_at) VALUES('t','/','/AGENTS.md','p','m','now')", [])?;
            let text = json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Reading the notes."}]});
            let call = json!({"type":"function_call","call_id":"call-read","name":"Read File","arguments":"{\"path\":\"notes.txt\"}"});
            let result = json!({"type":"function_call_output","call_id":"call-read","output":"saved notes"});
            let shell = json!({"type":"function_call","call_id":"call-shell","name":"shell","arguments":"{\"command\":\"printf ok\"}"});
            let shell_output = json!({"type":"function_call_output","call_id":"call-shell","output":"ok"});
            let tx = db.transaction()?;
            crate::history::append_node(&tx, "t", "step", None, "assistant_response", &json!({"output":[text.clone(),call.clone()],"reasoning_epoch":0,"group_id":"delegated","delegated_step":true}), "now")?;
            crate::history::append_node(&tx, "t", "result", None, "tool_result", &json!({"item":result.clone(),"group_id":"delegated"}), "now")?;
            tx.commit()?;
            let first = cache.load(db, "t")?.materialize();
            assert_eq!(first, vec![text.clone(), outbound(call.clone(), false), outbound(result.clone(), false)]);
            let tx = db.transaction()?;
            crate::history::append_node(&tx, "t", "native", None, "assistant_response", &json!({"output":[shell.clone()],"reasoning_epoch":0,"group_id":"native"}), "now")?;
            crate::history::append_node(&tx, "t", "native-result", None, "tool_result", &json!({"item":shell_output.clone(),"group_id":"native"}), "now")?;
            tx.commit()?;
            let second = cache.load(db, "t")?.materialize();
            assert_eq!(cache.stats().append_hits, 1);
            assert_eq!(second, vec![text, outbound(call, false), outbound(result, false), shell, shell_output]);
            assert_eq!(second[..first.len()], first[..]);
            assert_eq!(load_uncached(db, "t", None, 0)?.materialize(), second);
            Ok(())
        }).await.unwrap();
        worker.shutdown().await.unwrap();
    }
}
