use super::*;

states!(MessageListReplyState { Awaiting => "awaiting", Replied => "replied", Withdrawn => "withdrawn", Ignored => "ignored" });
args!(MessagePendingArgs { thread_ids: Vec<String> });
args!(MessageRecipientsArgs {
    #[serde(default = "list_limit")] limit: u32,
    #[serde(default)] cursor: Option<String>,
});
args!(MessageListArgs { #[serde(default, skip_serializing_if = "Option::is_none")] reply_state: Option<MessageListReplyState>, #[serde(default)] owed_by_thread_id: Option<String>, #[serde(default)] asked_by_thread_id: Option<String>, #[serde(default)] to: Option<String>, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String>, #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_change_cursor: bool });
args!(MessageAskArgs {
    #[serde(default, skip_serializing_if = "is_false")] human: bool,
    /// Self-asserted sender name; at most 64 Unicode characters, without controls or line separators.
    #[serde(default, skip_serializing_if = "Option::is_none")] sender_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] to: Option<String>,
    #[serde(default, skip_serializing_if = "Deliver::is_next")] #[schemars(with = "NewDelivery")] deliver: Deliver,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "answer_schema")]
    #[schemars(with = "serde_json::Map<String, Value>")]
    answer_schema: Option<serde_json::Map<String, Value>>,
    text: String,
});
args!(MessageSendArgs { #[serde(default, skip_serializing_if = "Option::is_none")] max_model_requests: Option<std::num::NonZeroU32>, #[serde(default, skip_serializing_if = "is_false")] human: bool, #[serde(default, skip_serializing_if = "is_false")] resume_recovery: bool, #[serde(default, skip_serializing_if = "Option::is_none")] sender_label: Option<String>, #[serde(default)] thread_id: Option<String>, text: String, #[serde(default, skip_serializing_if = "Deliver::is_next")] #[schemars(with = "NewDelivery")] deliver: Deliver });
fn answer_schema<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<serde_json::Map<String, Value>>, D::Error> {
    serde_json::Map::deserialize(d).map(Some)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum MessageReplyArgs {
    Text {
        message_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_label: Option<String>,
    },
    Typed(TypedMessageReply),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum TypedMessageReply {
    Accept {
        message_id: String,
        answer: serde_json::Map<String, Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_label: Option<String>,
    },
    Decline {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_label: Option<String>,
    },
}

impl MessageReplyArgs {
    pub fn identity(&self) -> (&str, Option<&str>) {
        match self {
            Self::Text {
                message_id,
                sender_label,
                ..
            }
            | Self::Typed(
                TypedMessageReply::Accept {
                    message_id,
                    sender_label,
                    ..
                }
                | TypedMessageReply::Decline {
                    message_id,
                    sender_label,
                },
            ) => (message_id, sender_label.as_deref()),
        }
    }
}
args!(MessageIgnoreArgs { message_id: String });
args!(MessageCancelArgs { message_ids: Vec<String> });
args!(MessageTarget {
    message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_thread_id: Option<String>,
});
args!(NamedRequestFence {
    page_cursor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unit_cursor: Option<String>,
});
args!(EventsWaitArgs { #[serde(default, skip_serializing_if="Option::is_none")] execution_thread_id: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] change_cursor: Option<String>, #[serde(default, skip_serializing_if="Vec::is_empty")] thread_ids: Vec<String>, #[serde(default = "timeout_ms")] timeout_ms: u64, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_text: bool, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_reasoning_activity: bool, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_output: bool, #[serde(default, skip_serializing_if="std::ops::Not::not")] include_calls: bool, #[serde(default, skip_serializing_if="Vec::is_empty")] history_thread_ids: Vec<String>, #[serde(default, skip_serializing_if="Vec::is_empty")] outputs_thread_ids: Vec<String>, #[serde(default, skip_serializing_if="std::ops::Not::not")] history_display: bool, #[serde(default, skip_serializing_if="Option::is_none")] named_request_recipient: Option<String>, #[serde(default, skip_serializing_if="Option::is_none")] named_request_fence: Option<NamedRequestFence> });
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
