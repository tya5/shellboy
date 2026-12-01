//! Model-only projection of an ordinary successful native shell result.
use serde_json::Value;

const ON_DEMAND: [&str; 7] = [
    "command",
    "cwd",
    "thread_id",
    "run_id",
    "turn_id",
    "started_at",
    "elapsed_ms",
];

pub(super) fn project(item: &mut Value) {
    if item["type"] != "function_call_output" {
        return;
    }
    let Some(mut body) = item["output"]
        .as_str()
        .and_then(|text| serde_json::from_str::<serde_json::Map<String, Value>>(text).ok())
    else {
        return;
    };
    let exact = |field: &str, value: Value| body.get(field) == Some(&value);
    if !exact("status", Value::from("exited"))
        || body.get("exit_code").and_then(Value::as_i64) != Some(0)
        || !exact("output_complete", Value::Bool(true))
        || !exact("group_cleanup_confirmed", Value::Bool(true))
        || !exact("forced", Value::Bool(false))
        || !exact("exit_signal", Value::Null)
        || !exact("reason", Value::Null)
        || !exact("wait_release_outcome", Value::Null)
        || !body
            .get("execution_id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty())
        || !body.get("output").is_some_and(Value::is_string)
        || ON_DEMAND.iter().any(|key| {
            body.get(*key).is_some_and(|value| match *key {
                "elapsed_ms" => !value.is_null() && !value.is_u64(),
                _ => !value.is_string(),
            })
        })
        || !body.keys().all(|key| {
            ON_DEMAND.contains(&key.as_str())
                || matches!(
                    key.as_str(),
                    "status"
                        | "execution_id"
                        | "exit_code"
                        | "forced"
                        | "exit_signal"
                        | "group_cleanup_confirmed"
                        | "reason"
                        | "output_complete"
                        | "output"
                        | "wait_release_outcome"
                        | "ended_at"
                        | "output_read"
                        | "warning"
                )
        })
    {
        return;
    }
    if ON_DEMAND.iter().any(|key| body.contains_key(*key)) {
        for key in ON_DEMAND {
            body.remove(key);
        }
        item["output"] = Value::String(Value::Object(body).to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ordinary() -> Value {
        json!({"status":"exited","execution_id":"wrapper","exit_code":0,"output_complete":true,
            "group_cleanup_confirmed":true,"forced":false,"exit_signal":null,"reason":null,
            "wait_release_outcome":null,"ended_at":"end","started_at":"start","elapsed_ms":12,
            "command":"shellboy wait","cwd":"/fixture","thread_id":"thread","run_id":"run","turn_id":"turn",
            "output":"{\"result\":{\"snapshot\":{\"conditions\":[{\"execution_id\":\"target\",\"exit_code\":7,\"output_tail\":{\"cursor\":\"opaque\"}}]}}}",
            "output_read":"shellboy shell read --execution wrapper --cursor exact", "warning":"fixture"})
    }

    fn item(body: &Value) -> Value {
        json!({"type":"function_call_output","call_id":"call","output":body.to_string()})
    }

    #[test]
    fn shell_projection_attempt_marker_requires_an_exact_supported_mode() {
        use crate::control::replay::ShellResultProjection as Mode;
        assert!(Mode::from_attempt(None) == Some(Mode::Full));
        assert!(Mode::from_attempt(Some(&json!("full"))) == Some(Mode::Full));
        assert!(Mode::from_attempt(Some(&json!(Mode::CURRENT.name()))) == Some(Mode::LeanV1));
        assert!(Mode::from_attempt(Some(&json!("lean_v2"))).is_none());
        assert!(Mode::from_attempt(Some(&Value::Null)).is_none());
    }

    #[test]
    fn shell_projection_removes_only_launch_and_timing_fields() {
        let full = ordinary();
        let mut projected = item(&full);
        project(&mut projected);
        let mut expected = full;
        for key in [
            "command",
            "cwd",
            "thread_id",
            "run_id",
            "turn_id",
            "started_at",
            "elapsed_ms",
        ] {
            expected.as_object_mut().unwrap().remove(key).unwrap();
        }
        assert_eq!(projected, item(&expected));
    }

    #[test]
    fn shell_projection_preserves_abnormal_and_unknown_results_byte_exact() {
        let full = ordinary();
        for (key, value) in [
            ("status", json!("running")),
            ("status", json!("stopping")),
            ("status", json!("cancelled")),
            ("exit_code", json!(7)),
            ("exit_signal", json!(15)),
            ("exit_code", json!("0")),
            ("output_complete", json!(false)),
            ("group_cleanup_confirmed", json!(false)),
            ("forced", json!(true)),
            ("reason", json!("shell_backgrounded")),
            ("wait_release_outcome", json!("timeout")),
            ("omitted", json!(true)),
            ("executed", json!(false)),
            ("prerequisite", json!({"call_id":"prior"})),
        ] {
            let mut abnormal = full.clone();
            abnormal[key] = value;
            let mut projected = item(&abnormal);
            project(&mut projected);
            assert_eq!(projected, item(&abnormal), "{key}");
        }
        for key in ON_DEMAND {
            let mut malformed = full.clone();
            malformed[key] = json!({"unexpected": "shape"});
            let mut projected = item(&malformed);
            project(&mut projected);
            assert_eq!(projected, item(&malformed), "malformed {key}");
        }
        for key in [
            "status",
            "exit_code",
            "exit_signal",
            "output_complete",
            "group_cleanup_confirmed",
            "forced",
            "reason",
            "wait_release_outcome",
        ] {
            let mut unknown = full.clone();
            unknown.as_object_mut().unwrap().remove(key);
            let mut projected = item(&unknown);
            project(&mut projected);
            assert_eq!(projected, item(&unknown), "missing {key}");
        }
    }
}
