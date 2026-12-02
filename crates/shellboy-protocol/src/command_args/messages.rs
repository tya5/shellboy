use super::*;

states!(MessageListReplyState { Awaiting => "awaiting", Replied => "replied", Withdrawn => "withdrawn", Ignored => "ignored" });
args!(MessagePendingArgs { thread_ids: Vec<String> });
args!(MessageRecipientsArgs {
    #[serde(default = "list_limit")] limit: u32,
    #[serde(default)] cursor: Option<String>,
});
args!(MessageListArgs { #[serde(default, skip_serializing_if = "Option::is_none")] reply_state: Option<MessageListReplyState>, #[serde(default)] owed_by_thread_id: Option<String>, #[serde(default)] asked_by_thread_id: Option<String>, #[serde(default)] to: Option<String>, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String> });
args!(MessageAskArgs {
    #[serde(default, skip_serializing_if = "is_false")] human: bool,
    /// Self-asserted sender name; at most 64 Unicode characters, without controls or line separators.
    #[serde(default, skip_serializing_if = "Option::is_none")] sender_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] to: Option<String>,
    #[serde(default, skip_serializing_if = "Deliver::is_next")] #[schemars(with = "NewDelivery")] deliver: Deliver,
    text: String,
});
args!(MessageSendArgs { #[serde(default, skip_serializing_if = "Option::is_none")] max_model_requests: Option<std::num::NonZeroU32>, #[serde(default, skip_serializing_if = "is_false")] human: bool, #[serde(default, skip_serializing_if = "is_false")] resume_recovery: bool, #[serde(default, skip_serializing_if = "Option::is_none")] sender_label: Option<String>, #[serde(default)] thread_id: Option<String>, text: String, #[serde(default, skip_serializing_if = "Deliver::is_next")] #[schemars(with = "NewDelivery")] deliver: Deliver });
args!(MessageReplyArgs {
    message_id: String,
    text: String,
    /// Accepted for existing callers; does not override the saved addressee.
    #[serde(default, skip_serializing_if = "Option::is_none")] sender_label: Option<String>,
});
args!(MessageCancelArgs { message_ids: Vec<String> });
args!(MessageTarget {
    message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_thread_id: Option<String>,
});
args!(EventsWaitArgs { #[serde(default, skip_serializing_if="Option::is_none")] change_cursor: Option<String>, #[serde(default, skip_serializing_if="Vec::is_empty")] thread_ids: Vec<String>, #[serde(default = "timeout_ms")] timeout_ms: u64, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_text: bool, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_reasoning_activity: bool, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_output: bool });
args!(WaitArgs { conditions: Vec<WaitCondition>, #[serde(default = "timeout_ms")] timeout_ms: u64, #[serde(default, skip_serializing_if="Option::is_none")] settlement_cursor: Option<String> });

/// Message delivery timing; `Complete` is Revisit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Deliver {
    #[default]
    Next,
    Now,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum WaitCondition {
    MessageDelivered {
        message_id: String,
    },
    ReplyReceived {
        message_id: String,
    },
    ThreadSettled {
        thread_ids: Vec<String>,
        states: Vec<String>,
    },
    TurnCompleted {
        turn_id: String,
    },
    RunEnded {
        run_id: String,
    },
    ShellEnded {
        execution_id: String,
    },
    ShellOutput {
        execution_id: String,
        cursor: String,
    },
}

impl Deliver {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Now => "now",
            Self::Complete => "complete",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Next, Self::Now, Self::Complete]
            .into_iter()
            .find(|deliver| deliver.as_str() == value)
    }
    pub fn is_next(&self) -> bool {
        *self == Self::Next
    }
}
