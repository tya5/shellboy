//! Owner-side display outline: bounded, width-independent source facts for positioned history
//! reads. Both producer and client use the protocol leaf's field decoders.
use crate::plain_text::{MAX_LINKS, MAX_METADATA_BYTES, sanitize_plain};
use serde_json::Value;
use std::mem::size_of;

use shellboy_protocol::history_display::summary;

use crate::shared::payload::{LeafKind, visit};
use shellboy_protocol::history_display::HistoryDisplayBlock as Block;
use shellboy_protocol::history_display::HistoryDisplayField as Field;
use shellboy_protocol::history_display::HistoryDisplayLink as Link;
use shellboy_protocol::history_display::HistoryDisplayNode as Node;
use shellboy_protocol::history_display::HistoryDisplayOutline as Outline;
use shellboy_protocol::history_display::HistoryDisplayRange as Range;
use shellboy_protocol::history_display::HistoryDisplayRole as Role;
use shellboy_protocol::history_display::HistoryDisplayText as Text;
use shellboy_protocol::history_display::HistoryDisplayTool as Tool;
use shellboy_protocol::history_display::fields::{
    MAX_BLOCKS, MAX_FIELDS, bounded_plain, fields_of_value, parse_envelope, path_shape,
};

pub(crate) fn display_outline(
    id: &str,
    kind: &str,
    payload: &Value,
    source: &str,
    range: &Range,
) -> Outline {
    let mut budget = Budget::default();
    let summary = matches!(kind, "summary" | "compact_summary")
        .then(|| summary::decode(payload))
        .flatten();
    let node = if crate::history::is_legacy_admission_node(id, kind) {
        Node::HiddenAdmission
    } else if let Some(reason) = detail_text(payload.get("tombstone_reason"), 256) {
        Node::Reclaimed { reason }
    } else if matches!(kind, "incomplete_response" | "model_stream_observation") {
        Node::Received
    } else if matches!(kind, "spill" | "context_trim")
        && let Some(trim) = payload.get("context_trim").filter(|trim| trim.is_object())
    {
        Node::Trim {
            omitted_nodes: trim["omitted_nodes"].as_u64(),
            reason: detail_text(trim.get("reason"), 256),
            first_node_id: exact(trim.get("first_node_id"), &mut budget),
            last_node_id: exact(trim.get("last_node_id"), &mut budget),
        }
    } else if kind == "spill" {
        Node::Spill {
            source_node_ids: source_ids(payload, &mut budget),
        }
    } else if matches!(kind, "summary" | "compact_summary") {
        Node::Summary {
            source_node_ids: source_ids(payload, &mut budget),
            structured: summary.is_some(),
        }
    } else if matches!(
        kind,
        "interruption_context"
            | "interruption_details"
            | "interrupted_run"
            | "interrupted_wait"
            | "interrupted_message"
    ) {
        Node::Interruption
    } else {
        Node::Ordinary
    };
    let mut blocks = Vec::new();
    let default = match kind {
        "assistant" | "assistant_response" | "summary" | "compact_summary" => Role::Prose,
        "reasoning" => Role::Reasoning,
        "tool_result" => Role::ToolResult,
        "event" => Role::Event,
        _ if matches!(node, Node::Interruption) => Role::Event,
        _ => Role::Plain,
    };
    if !matches!(node, Node::HiddenAdmission | Node::Received) {
        let mut push = |start: usize,
                        end: usize,
                        role: Role,
                        text: &str,
                        call: Option<&Value>,
                        ordinal: Option<u32>| {
            let start = range.start.max(start as u64);
            let end = range.end.min(end as u64);
            if start >= end {
                return;
            }
            if blocks.len() == MAX_BLOCKS {
                budget.limited = true;
                return;
            }
            let envelope = matches!(role, Role::ToolCall | Role::ToolResult | Role::Event)
                .then(|| parse_envelope(text))
                .flatten();
            let tool = matches!(role, Role::ToolCall | Role::ToolResult)
                .then(|| tool(call, envelope.as_ref(), payload, ordinal, &mut budget));
            let event_kind = (role == Role::Event)
                .then(|| {
                    let value = envelope.as_ref()?;
                    let event = if value["kind"].as_str() == Some("context_changed") {
                        value.get("payload").unwrap_or(value)
                    } else {
                        value
                    };
                    detail_text(event.get("kind"), 256)
                })
                .flatten();
            let fields = envelope
                .as_ref()
                .map_or_else(Vec::new, |value| budget.fields(value, payload));
            blocks.push(Block {
                range: Range { start, end },
                role,
                tool,
                event_kind,
                fields,
            });
        };
        visit(payload, |leaf| {
            let role = match leaf.context.kind {
                LeafKind::Natural => default,
                LeafKind::Reasoning => Role::Reasoning,
                LeafKind::ToolCall => Role::ToolCall,
                LeafKind::ToolResult => Role::ToolResult,
            };
            if let Some(summary) = summary.as_ref().filter(|summary| summary.body == leaf.text) {
                for part in &summary.parts {
                    push(
                        leaf.start + part.start,
                        leaf.start + part.end,
                        role,
                        part.text,
                        None,
                        None,
                    );
                }
            } else {
                push(
                    leaf.start,
                    leaf.end,
                    role,
                    leaf.text,
                    leaf.context.call,
                    leaf.context.call_ordinal,
                );
            }
        });
    }
    let fields = if matches!(node, Node::HiddenAdmission | Node::Received) {
        Vec::new()
    } else {
        budget.fields(payload, payload)
    };
    let mut links = Vec::new();
    if !matches!(node, Node::HiddenAdmission) {
        let (_, candidates) = sanitize_plain(source, range.start as usize);
        budget.limited |= candidates.len() == MAX_LINKS;
        for link in candidates {
            if blocks.iter().any(|block| {
                matches!(block.role, Role::ToolCall | Role::ToolResult | Role::Event)
                    && block.range.start < link.source_end as u64
                    && (link.source_start as u64) < block.range.end
            }) {
                continue;
            }
            if budget.admit(link.url.len() + link.label.len() + size_of::<Link>()) {
                links.push(Link {
                    range: Range {
                        start: link.source_start as u64,
                        end: link.source_end as u64,
                    },
                    url: link.url,
                    label: link.label,
                });
            }
        }
    }
    Outline {
        node,
        blocks,
        fields,
        links,
        limited: budget.limited,
    }
}

#[derive(Default)]
struct Budget {
    bytes: usize,
    fields: usize,
    limited: bool,
}
impl Budget {
    fn admit(&mut self, bytes: usize) -> bool {
        if bytes > MAX_METADATA_BYTES.saturating_sub(self.bytes) {
            self.limited = true;
            return false;
        }
        self.bytes += bytes;
        true
    }

    /// Labels follow the saved payload's shape (`root`), as in a payload projection.
    fn fields(&mut self, value: &Value, root: &Value) -> Vec<Field> {
        let candidates = fields_of_value(value);
        self.limited |= candidates.len() == MAX_FIELDS;
        candidates
            .into_iter()
            .filter_map(|field| {
                self.limited |= field.value.truncated || field.omitted.is_some();
                if self.fields == MAX_FIELDS {
                    self.limited = true;
                    return None;
                }
                if !self.admit(field.path.len() + field.value.text.len() + size_of::<Field>()) {
                    return None;
                }
                self.fields += 1;
                Some(Field {
                    shape: path_shape(&field.path, root),
                    path: field.path,
                    value: field.value.text,
                    truncated: field.value.truncated,
                    omitted: field.omitted,
                })
            })
            .collect()
    }
}

fn detail_text(value: Option<&Value>, max: usize) -> Option<Text> {
    value?.as_str().map(|value| bounded_plain(value, max))
}

fn exact(value: Option<&Value>, budget: &mut Budget) -> Option<String> {
    let value = value?.as_str()?;
    if value.is_empty() {
        return None;
    }
    if value.len() > 256 || value.chars().any(char::is_control) {
        budget.limited = true;
        return None;
    }
    budget
        .admit(value.len() + size_of::<String>())
        .then(|| value.to_owned())
}

fn source_ids(payload: &Value, budget: &mut Budget) -> Vec<String> {
    let Some(ids) = payload.get("source_node_ids").and_then(Value::as_array) else {
        return vec![];
    };
    budget.limited |= ids.len() > MAX_FIELDS;
    ids.iter()
        .take(MAX_FIELDS)
        .filter_map(|id| exact(Some(id), budget))
        .collect()
}

/// Arguments that name what a call works on, in precedence order (#729).
const MAIN_ARGUMENTS: [&str; 5] = ["command", "file_path", "pattern", "url", "query"];

/// The one owner that turns a saved tool envelope (a `function_call`'s parsed
/// `arguments`, or a tool result envelope) into display facts. The display outline
/// and the `history.window` tool call item both read these; neither parses again.
#[derive(Default)]
pub(crate) struct ArgumentFacts<'a> {
    pub(crate) command: Option<&'a str>,
    pub(crate) description: Option<&'a str>,
    /// The first non-blank of [`MAIN_ARGUMENTS`].
    pub(crate) main: Option<&'a str>,
}

pub(crate) fn argument_facts(envelope: &Value) -> ArgumentFacts<'_> {
    let text = |key: &str| envelope.get(key).and_then(Value::as_str);
    ArgumentFacts {
        command: text("command"),
        description: text("description"),
        main: MAIN_ARGUMENTS
            .iter()
            .find_map(|key| text(key).filter(|value| !value.trim().is_empty())),
    }
}

fn tool(
    call: Option<&Value>,
    envelope: Option<&Value>,
    root: &Value,
    ordinal: Option<u32>,
    budget: &mut Budget,
) -> Tool {
    let get = |key| envelope.and_then(|value| value.get(key));
    let facts = envelope.map(argument_facts).unwrap_or_default();
    let mut text = |value: Option<&str>, size| {
        value
            .map(|value| bounded_plain(value, size))
            .filter(|value| budget.admit(value.text.len() + size_of::<Text>()))
    };
    let command = text(facts.command, 512);
    let description = text(facts.description, 256);
    let status = text(get("status").and_then(Value::as_str), 128);
    Tool {
        call_id: exact(
            call.and_then(|call| call.get("call_id"))
                .or_else(|| get("call_id")),
            budget,
        ),
        ordinal,
        group_id: exact(root.get("group_id").or_else(|| get("group_id")), budget),
        execution_id: exact(get("execution_id"), budget),
        command,
        description,
        status,
        exit_code: get("exit_code").and_then(Value::as_i64),
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::HistoryDisplayOmission as Omission;

    #[test]
    fn tui_outline_renders_typed_facts_without_rewriting_literal_ellipsis() {
        use crate::shared::startup::UiLanguage;
        use shellboy_tui::text_width::{clear_terminal_width, set_terminal_width};
        let mut deep = serde_json::json!("hidden");
        for _ in 0..10 {
            deep = serde_json::json!({"k": deep});
        }
        let payload = serde_json::json!({"deep": deep, "long": "x".repeat(1025), "literal": "x…"});
        let outline = display_outline("fixture", "user", &payload, "", &Range { start: 0, end: 0 });
        set_terminal_width(Some(2));
        let projected = shellboy_tui::presentation::project_display("user", "", 0, &outline);
        let deep = projected
            .fields
            .iter()
            .find(|f| f.omission == Some(Omission::DeepStructure))
            .unwrap();
        let en = shellboy_tui::presentation::localized_value(deep, UiLanguage::En);
        let ja = shellboy_tui::presentation::localized_value(deep, UiLanguage::Ja);
        clear_terminal_width();
        assert!(
            projected
                .fields
                .iter()
                .any(|f| f.key == "/long" && f.value.ends_with("..."))
        );
        assert!(
            projected
                .fields
                .iter()
                .any(|f| f.key == "/literal" && f.value == "x…")
        );
        assert!(deep.value.is_empty());
        assert_ne!(en, ja);
        assert!(en.contains('|') && ja.contains('|'));
    }

    #[test]
    fn owner_outline_reports_truncation_and_deep_omission_without_rendered_text() {
        let mut deep = serde_json::json!("hidden");
        for _ in 0..10 {
            deep = serde_json::json!({ "k": deep });
        }
        let payload = serde_json::json!({"deep": deep, "long": "x".repeat(1025), "literal": "x…"});
        let range = Range { start: 0, end: 0 };
        let outline = display_outline("fixture", "user", &payload, "", &range);
        let long = outline.fields.iter().find(|f| f.path == "/long").unwrap();
        assert_eq!(long.value, "x".repeat(1024));
        assert!(long.truncated);
        let deep = outline.fields.iter().find(|f| f.omitted.is_some()).unwrap();
        assert_eq!(deep.omitted, Some(Omission::DeepStructure));
        assert!(deep.value.is_empty());
        let literal = outline
            .fields
            .iter()
            .find(|f| f.path == "/literal")
            .unwrap();
        assert_eq!(literal.value, "x…");
        assert!(!literal.truncated);
    }
}
