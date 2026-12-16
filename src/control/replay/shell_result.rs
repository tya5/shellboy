//! Model-only projection of an ordinary successful native shell result.
use serde_json::Value;

enum Policy {
    Required(fn(&Value) -> bool),
    Retained(fn(&Value) -> bool),
    OnDemand(fn(&Value) -> bool),
}
use Policy::{OnDemand, Required, Retained};

const FIELDS: &[(&str, Policy)] = &[
    ("status", Required(|v| v.as_str() == Some("exited"))),
    ("exit_code", Required(|v| v.as_i64() == Some(0))),
    ("output_complete", Required(|v| v.as_bool() == Some(true))),
    (
        "group_cleanup_confirmed",
        Required(|v| v.as_bool() == Some(true)),
    ),
    ("forced", Required(|v| v.as_bool() == Some(false))),
    ("exit_signal", Required(Value::is_null)),
    ("reason", Required(Value::is_null)),
    ("wait_release_outcome", Required(Value::is_null)),
    (
        "execution_id",
        Required(|v| v.as_str().is_some_and(|id| !id.is_empty())),
    ),
    ("output", Required(Value::is_string)),
    ("ended_at", Retained(Value::is_string)),
    ("output_read", Retained(Value::is_string)),
    ("warning", Retained(Value::is_string)),
    ("command", OnDemand(Value::is_string)),
    ("cwd", OnDemand(Value::is_string)),
    ("thread_id", OnDemand(Value::is_string)),
    ("run_id", OnDemand(Value::is_string)),
    ("turn_id", OnDemand(Value::is_string)),
    ("started_at", OnDemand(Value::is_string)),
    ("elapsed_ms", OnDemand(|v| v.is_null() || v.is_u64())),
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
    if body
        .keys()
        .any(|key| !FIELDS.iter().any(|(field, _)| *field == key))
        || FIELDS.iter().any(|(field, policy)| {
            let value = body.get(*field);
            match policy {
                Required(valid) => !value.is_some_and(valid),
                Retained(valid) | OnDemand(valid) => value.is_some_and(|value| !valid(value)),
            }
        })
    {
        return;
    }
    let mut changed = false;
    for (field, policy) in FIELDS {
        if matches!(policy, OnDemand(_)) {
            changed |= body.remove(*field).is_some();
        }
    }
    if changed {
        item["output"] = Value::String(Value::Object(body).to_string());
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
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
        for key in [
            "command",
            "cwd",
            "thread_id",
            "run_id",
            "turn_id",
            "started_at",
            "elapsed_ms",
            "ended_at",
            "output_read",
            "warning",
        ] {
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
