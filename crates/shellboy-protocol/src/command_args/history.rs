use super::*;

states!(HistoryRelation {
    Previous => "previous", Next => "next", Sources => "sources", Replacements => "replacements"
});
args!(ShellListArgs { #[serde(default, skip_serializing_if = "Option::is_none")] execution_ids: Option<Vec<String>>, #[serde(default, skip_serializing_if = "Option::is_none")] active_run_ids: Option<Vec<String>>, #[serde(default)] thread_id:Option<String>, #[serde(default)] since:Option<String>, #[serde(default)] until:Option<String>, #[serde(default)] command_contains:Option<String>, #[serde(default)] state:Option<String>, #[serde(default)] exit_code:Option<i32>, #[serde(default="list_limit")] limit:u32, #[serde(default)] cursor:Option<String> });
args!(HistoryListArgs { #[serde(default = "history_excerpt_chars")] excerpt_chars: u32, thread_id: String, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] shell_state: Option<String>
});
// Positional read of the selected path: no anchor means its end. `before` and
// `after` count items around the anchor; `before + after + 1` is capped at
// `MAX_LIST_LIMIT`. `expect_node_id` pairs with `ordinal` to detect a path
// that was rewound or compacted since the caller last saw it.
// `observe_node_ids` (with `include_observation`, at most 128) adds the
// mutable tool facts of other saved nodes, read in the same observation.
args!(HistoryWindowArgs { thread_id: String,
    #[serde(default, skip_serializing_if = "is_false")] include_placement: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] outstanding_operation_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] terminal_reply_id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")] include_observation: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] observe_node_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")] items: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] ordinal: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] expect_node_id: Option<String>,
    #[serde(default = "window_side")] before: u32,
    #[serde(default = "window_side")] after: u32,
    #[serde(default = "history_excerpt_chars")] excerpt_chars: u32
});
args!(HistoryPendingCohortArgs { thread_id: String });
args!(SelectedDisplayArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")] anchor_offset: Option<u64>
});
args!(ConversationObserveArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")] display: Option<SelectedDisplayArgs>,
    thread_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] observe_node_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] ordinal: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")] node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] expect_node_id: Option<String>,
    #[serde(default = "window_side")] before: u32,
    #[serde(default = "window_side")] after: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")] painted: Option<PaintedReply>
});
args!(PaintedReply {
    instance_id: String,
    thread_id: String,
    reply_id: String,
    start: u64,
    end: u64,
    sha256: String
});
args!(HistoryReceivedArgs { thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] cursor: Option<String>
});
args!(HistoryRecallArgs { thread_id: String, older: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] anchor: Option<HistoryRecallAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")] expected_revision: Option<u64>
});
args!(HistoryReadArgs { #[serde(default, skip_serializing_if = "Option::is_none")] excerpt_chars: Option<u32>, #[serde(default, skip_serializing_if = "Option::is_none")] display: Option<HistoryDisplayRead>, #[serde(default, skip_serializing_if = "is_false")] end_message_only: bool, #[serde(default, skip_serializing_if = "is_false")] parts: bool, #[serde(default, skip_serializing_if = "String::is_empty")] node_id: String, #[serde(default, skip_serializing_if = "Option::is_none")] node_ids: Option<Vec<String>>, #[serde(default = "body_limit")] limit_bytes: u32, #[serde(default)] cursor: Option<String>, #[serde(default = "utf8")] encoding: String });
args!(HistorySearchArgs {
    query: String,
    #[serde(default = "search_limit")]
    limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    exclude_kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<String>
});
args!(HistoryExportArgs {thread_id: String, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String> });
args!(HistoryRelationsArgs { node_id: String, relation: HistoryRelation, #[serde(default = "list_limit")] limit: u32, #[serde(default, skip_serializing_if = "Option::is_none")] cursor: Option<String> });
args!(ShellReadOwner {
    thread_id: String,
    run_id: String
});
args!(ShellReadArgs { execution_id: String, #[serde(default, skip_serializing_if="Option::is_none")] expected_owner: Option<ShellReadOwner>, #[serde(default, skip_serializing_if="is_false")] tail: bool, #[serde(default, skip_serializing_if="is_false")] segments: bool, #[serde(default)] cursor: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] encoding: Option<String>, #[serde(default = "body_limit")] limit_bytes: u32 });
args!(ShellWriteArgs {
    execution_id: String,
    text: String,
    #[serde(default = "utf8")]
    encoding: String
});

impl Default for HistorySearchArgs {
    fn default() -> Self {
        Self {
            query: String::new(),
            limit: search_limit(),
            thread_id: None,
            kinds: Vec::new(),
            exclude_kinds: Vec::new(),
            from: None,
            to: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryRecallAnchor {
    pub ordinal: u64,
    pub node_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum HistoryDisplayPosition {
    Tail,
    Absolute { offset: u64 },
    FromEnd { offset: u64 },
}
args!(HistoryDisplaySelection { thread_id: String });
args!(HistoryDisplayRead {
    position: HistoryDisplayPosition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<HistoryDisplaySelection>
});
