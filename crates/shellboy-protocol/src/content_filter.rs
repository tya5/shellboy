use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterFact {
    pub path: String,
    /// None is missing evidence; JSON null remains a provider-returned value.
    pub value: Option<Value>,
    pub recorded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentFilterFacts {
    pub reason: Option<Value>,
    pub reason_recorded: bool,
    pub facts: Vec<FilterFact>,
    pub limited: bool,
    pub next_actions: Vec<String>,
}

impl ContentFilterFacts {
    pub fn is_content_filter(&self) -> bool {
        self.reason.as_ref().and_then(Value::as_str) == Some("content_filter")
    }
}
