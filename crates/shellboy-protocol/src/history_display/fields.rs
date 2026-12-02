//! Shared, bounded field decoding for History production and presentation.
use super::HistoryDisplayText as Text;
use crate::plain_text::{MAX_METADATA_BYTES, sanitize_plain};
use crate::states::HistoryDisplayOmission as Omission;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::mem::size_of;

pub const MAX_FIELDS: usize = 128;
pub const MAX_BLOCKS: usize = 128;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentationField {
    #[serde(default)]
    pub value_omitted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub omission: Option<Omission>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    pub key: String,
    pub label: String,
    pub value: String,
}
impl PresentationField {
    pub fn displayed(&self) -> &str {
        self.display.as_deref().unwrap_or(&self.value)
    }
}
pub fn short(text: &str, limit: usize) -> Text {
    let prefix: String = text.chars().take(limit).collect();
    Text {
        truncated: prefix.len() < text.len(),
        text: prefix,
    }
}

pub struct FieldFact {
    pub path: String,
    pub value: Text,
    pub omitted: Option<Omission>,
    pub count: bool,
}

pub fn secret(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "encrypted_content",
        "encryptedcontent",
        "origin_token",
        "authorization",
        "api_key",
        "api-key",
        "apikey",
        "secret",
        "password",
        "access_token",
        "refresh_token",
    ]
    .iter()
    .any(|s| key.contains(s))
        || key == "token"
}
// Persisted envelope values may be scalar JSON. Detail decoding intentionally
// accepts only containers and trims before checking their shape.
pub fn parse_envelope(text: &str) -> Option<Value> {
    serde_json::from_str(text.strip_prefix("Shellboy event v1: ").unwrap_or(text)).ok()
}
pub fn parse_container_detail(text: &str) -> Option<Value> {
    let body = text
        .strip_prefix("Shellboy event v1: ")
        .unwrap_or(text)
        .trim();
    if body.starts_with('{') || body.starts_with('[') {
        serde_json::from_str(body).ok()
    } else {
        None
    }
}

/// The saved payload's shape along one field pointer, as `human_label_for`
/// navigates it: object keys, array positions, and `Count` after a collection.
pub fn path_shape(pointer: &str, root: &Value) -> Vec<super::HistoryDisplayPathSegment> {
    use super::HistoryDisplayPathSegment as Segment;
    let mut shape = Vec::new();
    let mut value = root;
    for key in pointer
        .trim_start_matches('/')
        .split('/')
        .map(crate::json_pointer::unescape_segment)
    {
        if let Value::Array(items) = value
            && let Ok(position) = key.parse::<usize>()
        {
            value = items.get(position).unwrap_or(&Value::Null);
            shape.push(Segment::Index {
                index: position as u64,
            });
        } else {
            value = value.get(key.as_str()).unwrap_or(&Value::Null);
            shape.push(Segment::Key { key });
        }
        if value.is_array() {
            shape.push(Segment::Count);
        }
    }
    shape
}

pub fn fields_of_value(value: &Value) -> Vec<FieldFact> {
    fn walk(value: &Value, path: &str, out: &mut Vec<FieldFact>, used: &mut usize, depth: usize) {
        if out.len() >= MAX_FIELDS || *used >= MAX_METADATA_BYTES {
            return;
        }
        if depth > 8 {
            out.push(FieldFact {
                path: path.into(),
                value: short("", 0),
                omitted: Some(Omission::DeepStructure),
                count: false,
            });
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    if secret(key) {
                        continue;
                    }
                    let path = if path.is_empty() {
                        format!("/{}", crate::json_pointer::escape_segment(key))
                    } else {
                        format!("{path}/{}", crate::json_pointer::escape_segment(key))
                    };
                    walk(value, &path, out, used, depth + 1);
                }
            }
            Value::Array(items) => {
                out.push(FieldFact {
                    path: path.into(),
                    value: Text {
                        text: items.len().to_string(),
                        truncated: false,
                    },
                    omitted: None,
                    count: true,
                });
                for (i, value) in items.iter().take(MAX_FIELDS).enumerate() {
                    walk(value, &format!("{path}/{i}"), out, used, depth + 1);
                }
            }
            _ => {
                if let Value::String(s) = value
                    && let Some(parsed) = parse_container_detail(s)
                {
                    walk(&parsed, path, out, used, depth + 1);
                    return;
                }
                let value = match value {
                    Value::String(s) => bounded_plain(s, 1024),
                    _ => Text {
                        text: value.to_string(),
                        truncated: false,
                    },
                };
                *used += path.len()
                    + short(path, 256).text.len()
                    + value.text.len()
                    + size_of::<FieldFact>();
                if *used <= MAX_METADATA_BYTES {
                    out.push(FieldFact {
                        path: path.into(),
                        value,
                        omitted: None,
                        count: false,
                    });
                }
            }
        }
    }
    let mut fields = vec![];
    walk(value, "", &mut fields, &mut 0, 0);
    fields
}

pub fn bounded_plain(value: &str, max: usize) -> Text {
    let mut bounded = short(value, max);
    bounded.text = sanitize_plain(&bounded.text, 0).0;
    bounded
}
