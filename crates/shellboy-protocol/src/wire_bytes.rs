use serde_json::{Map, Value};

/// The source of request bytes. Names are the stable JSON keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    System,
    Instructions,
    Context,
    User,
    Assistant,
    Reasoning,
    ToolCall,
    ToolResult,
    SpillPlaceholder,
    Summary,
    Notice,
    Attachment,
    Other,
}
impl Category {
    pub const ALL: [Category; 13] = [
        Category::System,
        Category::Instructions,
        Category::Context,
        Category::User,
        Category::Assistant,
        Category::Reasoning,
        Category::ToolCall,
        Category::ToolResult,
        Category::SpillPlaceholder,
        Category::Summary,
        Category::Notice,
        Category::Attachment,
        Category::Other,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Category::System => "system",
            Category::Instructions => "instructions",
            Category::Context => "context",
            Category::User => "user",
            Category::Assistant => "assistant",
            Category::Reasoning => "reasoning",
            Category::ToolCall => "tool_call",
            Category::ToolResult => "tool_result",
            Category::SpillPlaceholder => "spill_placeholder",
            Category::Summary => "summary",
            Category::Notice => "notice",
            Category::Attachment => "attachment",
            Category::Other => "other",
        }
    }
    pub fn index(self) -> usize {
        Category::ALL
            .iter()
            .position(|c| *c == self)
            .expect("listed category")
    }
}

/// Measured bytes of one request body: the exact serialized length and its
/// partition. The categories always sum to `total`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputBytes {
    pub total: u64,
    counts: [u64; 13],
}
impl InputBytes {
    /// Validate the partition produced by a request measurement or read from storage.
    pub fn from_counts(total: u64, counts: [u64; 13]) -> Option<Self> {
        let sum = counts
            .iter()
            .try_fold(0u64, |sum, count| sum.checked_add(*count))?;
        (sum == total).then_some(Self { total, counts })
    }

    pub fn get(&self, category: Category) -> u64 {
        self.counts[category.index()]
    }
    /// `{"unit":"utf8_bytes","total":N,"categories":{name:N,...}}`, every
    /// category present (zero is a measurement).
    pub fn to_value(&self) -> Value {
        let mut categories = Map::new();
        for category in Category::ALL {
            categories.insert(category.name().into(), self.get(category).into());
        }
        serde_json::json!({"unit":"utf8_bytes","total":self.total,"categories":categories})
    }
    /// Validate a saved value: the fixed shape, nonnegative integers, and a sum
    /// equal to the total. Anything else is unknown (`None`), never repaired.
    pub fn from_value(value: &Value) -> Option<Self> {
        if value.get("unit")?.as_str()? != "utf8_bytes" {
            return None;
        }
        let total = value.get("total")?.as_u64()?;
        let saved = value.get("categories")?.as_object()?;
        if saved.len() != Category::ALL.len() {
            return None;
        }
        let mut counts = [0; 13];
        for category in Category::ALL {
            counts[category.index()] = saved.get(category.name())?.as_u64()?;
        }
        Self::from_counts(total, counts)
    }
}

impl Category {
    /// The category of one replayed history item, from its saved node kind
    /// and its own shape. Spill nodes hold tool results as placeholders.
    pub fn of_history(kind: &str, spill: bool, item: &Value) -> Self {
        match kind {
            "context" => return Category::Context,
            "summary" | "compact_summary" => return Category::Summary,
            "event" => return Category::Notice,
            _ => {}
        }
        if crate::opaque::is_opaque(item) {
            return Category::Reasoning;
        }
        match item.get("type").and_then(Value::as_str) {
            Some("reasoning") => Category::Reasoning,
            Some("function_call") => Category::ToolCall,
            Some("function_call_output") if spill => Category::SpillPlaceholder,
            Some("function_call_output") => Category::ToolResult,
            Some("message") | None => match item.get("role").and_then(Value::as_str) {
                Some("user") => Category::User,
                Some("assistant") => Category::Assistant,
                Some("system" | "developer") => Category::Notice,
                _ => Category::Other,
            },
            _ => Category::Other,
        }
    }
}
