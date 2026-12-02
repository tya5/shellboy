use super::*;

args!(CompactListArgs { #[serde(default)] thread_id:Option<String>, #[serde(default)] since:Option<String>, #[serde(default)] until:Option<String>, #[serde(default="list_limit")] limit:u32 });
args!(ContextEditArgs {
    #[serde(default)] thread_id: Option<String>,
    action: ContextEditAction,
    #[serde(default)] from_node_id: Option<String>,
    #[serde(default)] to_node_id: Option<String>,
    #[serde(default)] max_chars: Option<u64>
});
args!(#[derive(Default)] CompactPreviewArgs {
    #[serde(default)] thread_id: Option<String>,
    #[serde(default)] action: Option<ContextEditAction>,
    #[serde(default)] from_node_id: Option<String>,
    #[serde(default)] to_node_id: Option<String>,
    #[serde(default)] max_chars: Option<u64>
});
// Distinct tag names in byte order, paged; no member counts.
args!(ScheduleTarget {
    schedule_id: String
});
// Changes a timed schedule's description, notices, or both; at least one is present.
args!(ScheduleSetArgs {
    schedule_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notify: Option<Vec<ScheduleNotify>>
});
args!(ContextAddArgs { thread_id: Option<String>, name: String, command: String, timeout_ms: u32 });
args!(ContextListArgs { thread_id: Option<String>, #[serde(default)] cursor: Option<String>, #[serde(default = "list_limit")] limit: u32 });
args!(ContextTarget { thread_id: Option<String>, name: String });
args!(ContextSetArgs { thread_id: Option<String>, name: String, command: Option<String>, timeout_ms: Option<u32> });
args!(ScheduleAddArgs {
    thread_id: Option<String>,
    cron: Option<String>,
    at: Option<String>,
    in_seconds: Option<u64>,
    cwd: Option<String>,
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notify: Vec<ScheduleNotify>,
    command: String
});

/// An owner notice a timed schedule sends to its Thread (#449). `none` stands alone
/// and saves an empty list; the saved list never contains it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleNotify {
    /// One ordinary message per occurrence skipped because the previous execution is still active.
    Skipped,
    None,
}

impl ContextEditArgs {
    /// The single construction point for optional request controls. Builders
    /// and fixtures set only their explicit overrides after constructing it.
    pub fn for_range(
        action: ContextEditAction,
        thread_id: Option<String>,
        from_node_id: Option<String>,
        to_node_id: Option<String>,
    ) -> Self {
        Self {
            thread_id,
            action,
            from_node_id,
            to_node_id,
            max_chars: None,
        }
    }
}

impl ScheduleNotify {
    pub const VALUES: &'static [Self] = &[Self::Skipped, Self::None];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skipped => "skipped",
            Self::None => "none",
        }
    }
}
