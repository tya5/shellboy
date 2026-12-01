use serde_json::Value;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum Outcome {
    Adopted,
    /// Proactive attempt found no safe target (`no_target`/`no_safe_reduction`).
    Skipped,
    /// Failed or rejected, so nothing was adopted.
    Rejected,
    Unknown,
}
/// Summary request tokens: a known sum, and whether some requests reported none.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub struct Amount {
    pub known: Option<u64>,
    pub partial: bool,
}
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum After {
    /// No later model request has started yet.
    Pending,
    /// The request exists but the provider reported no input tokens.
    Unreported,
    Tokens(u64),
}
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct MarkerFacts {
    pub automatic: bool,
    pub outcome: Outcome,
    pub has_summary: bool,
    pub fired_at: Option<u64>,
    pub threshold: Option<u64>,
    pub source_nodes: Option<u64>,
    pub summary_chars: Option<u64>,
    pub spilled_groups: Option<u64>,
    /// A spill was adopted but its summary was rejected.
    pub summary_rejected: bool,
    pub cost: Option<(Amount, Amount)>,
    /// None when the item omits the linkage keys (not applicable, e.g. a summary
    /// a fork inherited).
    pub after: Option<After>,
}
fn amount(value: &Value) -> Amount {
    Amount {
        known: value["known_sum"].as_u64(),
        partial: value["unknown_count"].as_u64().is_none_or(|n| n > 0),
    }
}
impl MarkerFacts {
    /// Facts of one `compact list` item; None for kinds that are not markers.
    pub fn from_event(event: &Value) -> Option<Self> {
        let kind = event["kind"].as_str()?;
        if !matches!(kind, "automatic_reduction" | "compact" | "summary") {
            return None;
        }
        let automatic = kind == "automatic_reduction";
        let metrics = &event["metrics"];
        let has_summary = metrics["summary_node_id"].is_string() || kind == "summary";
        let outcome = if has_summary {
            Outcome::Adopted
        } else {
            match event["state"].as_str() {
                Some("adopted") => Outcome::Adopted,
                Some("no_target" | "no_safe_reduction") => Outcome::Skipped,
                Some("rejected") => Outcome::Rejected,
                _ if metrics["no_target"] == true => Outcome::Skipped,
                _ if metrics["summary_rejected"] == true => Outcome::Rejected,
                _ => Outcome::Unknown,
            }
        };
        let usage = &metrics["summary_usage"];
        let after = event.get("post_compaction_attempt_id").map(|id| {
            match (
                id.is_string(),
                event["post_compaction_input_tokens"].as_u64(),
            ) {
                (_, Some(tokens)) => After::Tokens(tokens),
                (true, None) => After::Unreported,
                (false, None) => After::Pending,
            }
        });
        Some(Self {
            automatic,
            outcome,
            has_summary,
            fired_at: event["trigger"]["input_tokens"].as_u64(),
            threshold: event["trigger"]["auto_at_tokens"].as_u64(),
            source_nodes: metrics["source_nodes"].as_u64(),
            summary_chars: metrics["summary_characters"].as_u64(),
            spilled_groups: metrics["spilled_groups"].as_u64(),
            summary_rejected: !has_summary && metrics["summary_rejected"] == true,
            cost: usage.is_object().then(|| {
                (
                    amount(&usage["input_tokens"]),
                    amount(&usage["output_tokens"]),
                )
            }),
            after,
        })
    }
}
