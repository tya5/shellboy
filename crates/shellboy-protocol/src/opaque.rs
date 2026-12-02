//! The tag for a saved provider item whose body is not interpreted.
use serde_json::Value;

pub const TYPE: &str = "provider_opaque";

pub fn is_opaque(item: &Value) -> bool {
    item.get("type").and_then(Value::as_str) == Some(TYPE)
}
