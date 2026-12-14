//! Explicit domain links; CLI syntax comes from the clap tree.
use super::*;
use clap::{ArgAction, CommandFactory};
type Meaning = (
    OperationId,
    &'static [&'static str],
    &'static [(&'static str, FieldId)],
    Option<&'static [&'static str]>,
);
const MEANINGS: &[Meaning] = &[
    (
        OperationId::ArtifactAdd,
        &["artifact", "add"],
        &[
            ("thread_id", FieldId::Thread),
            ("uri", FieldId::ArtifactUri),
            ("title", FieldId::ArtifactTitle),
            ("mime", FieldId::ArtifactMime),
        ],
        None,
    ),
    (
        OperationId::ArtifactUpdate,
        &["artifact", "update"],
        &[
            ("artifact_id", FieldId::Artifact),
            ("uri", FieldId::ArtifactUri),
            ("title", FieldId::ArtifactTitle),
            ("mime", FieldId::ArtifactMime),
        ],
        None,
    ),
    (
        OperationId::ArtifactList,
        &["artifact", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("scheme", FieldId::ArtifactScheme),
            ("cursor", FieldId::Cursor),
            ("limit", FieldId::Limit),
        ],
        None,
    ),
    (
        OperationId::ArtifactGet,
        &["artifact", "get"],
        &[
            ("artifact_id", FieldId::Artifact),
            ("artifact_version", FieldId::ArtifactVersion),
            ("cursor", FieldId::Cursor),
            ("limit", FieldId::Limit),
        ],
        None,
    ),
    (
        OperationId::ArtifactRemove,
        &["artifact", "remove"],
        &[("artifact_id", FieldId::Artifact)],
        None,
    ),
    (
        OperationId::ServiceAdd,
        &["service", "add"],
        &[
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ServiceName),
            ("cwd", FieldId::Cwd),
            ("description", FieldId::ScheduleDescription),
            ("command", FieldId::ScheduleCommand),
        ],
        None,
    ),
    (
        OperationId::ServiceList,
        &["service", "list"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::ServiceGet,
        &["service", "get"],
        &[("service_id", FieldId::Service)],
        None,
    ),
    (
        OperationId::ServiceSet,
        &["service", "set"],
        &[
            ("service_id", FieldId::Service),
            ("name", FieldId::ServiceName),
        ],
        None,
    ),
    (
        OperationId::ServiceEndpoint,
        &["service", "endpoint"],
        &[
            ("service_id", FieldId::Service),
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ServiceName),
        ],
        None,
    ),
    (
        OperationId::ServiceStart,
        &["service", "start"],
        &[("service_id", FieldId::Service)],
        None,
    ),
    (
        OperationId::ServiceStop,
        &["service", "stop"],
        &[("service_id", FieldId::Service)],
        None,
    ),
    (
        OperationId::ServiceRemove,
        &["service", "remove"],
        &[("service_id", FieldId::Service)],
        None,
    ),
    (
        OperationId::ContextAdd,
        &["context", "add"],
        &[
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ContextName),
            ("command", FieldId::ScheduleCommand),
            ("timeout_ms", FieldId::ContextTimeout),
        ],
        None,
    ),
    (
        OperationId::ContextList,
        &["context", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::ContextGet,
        &["context", "get"],
        &[
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ContextName),
        ],
        None,
    ),
    (
        OperationId::ContextSet,
        &["context", "set"],
        &[
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ContextName),
            ("command", FieldId::ScheduleCommand),
            ("timeout_ms", FieldId::ContextTimeout),
        ],
        None,
    ),
    (
        OperationId::ContextRemove,
        &["context", "remove"],
        &[
            ("thread_id", FieldId::Thread),
            ("name", FieldId::ContextName),
        ],
        None,
    ),
    (
        OperationId::ScheduleAdd,
        &["schedule", "add"],
        &[
            ("thread_id", FieldId::Thread),
            ("cron", FieldId::Cron),
            ("at", FieldId::At),
            ("delay", FieldId::Delay),
            ("cwd", FieldId::Cwd),
            ("description", FieldId::ScheduleDescription),
            ("notify", FieldId::ScheduleNotify),
            ("command", FieldId::ScheduleCommand),
        ],
        None,
    ),
    (
        OperationId::ScheduleSet,
        &["schedule", "set"],
        &[
            ("schedule_id", FieldId::Schedule),
            ("description", FieldId::ScheduleDescription),
            ("notify", FieldId::ScheduleNotify),
        ],
        None,
    ),
    (
        OperationId::ScheduleEnable,
        &["schedule", "enable"],
        &[("schedule_id", FieldId::Schedule)],
        None,
    ),
    (
        OperationId::ScheduleDisable,
        &["schedule", "disable"],
        &[("schedule_id", FieldId::Schedule)],
        None,
    ),
    (
        OperationId::ScheduleRemove,
        &["schedule", "remove"],
        &[("schedule_id", FieldId::Schedule)],
        None,
    ),
    (
        OperationId::ScheduleList,
        &["schedule", "list"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::CompactList,
        &["compact", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("since", FieldId::Since),
            ("until", FieldId::Until),
            ("limit", FieldId::Limit),
        ],
        None,
    ),
    (
        OperationId::ShellList,
        &["shell", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("since", FieldId::Since),
            ("until", FieldId::Until),
            ("command_contains", FieldId::CommandContains),
            ("state", FieldId::State),
            ("exit_code", FieldId::ExitCode),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::Status,
        &["status"],
        &[
            ("memory", FieldId::Memory),
            ("thread_id", FieldId::Thread),
            ("run_id", FieldId::Run),
            ("since", FieldId::Since),
            ("state", FieldId::States),
            ("all", FieldId::All),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::UsageGet,
        &["usage", "get"],
        &[
            ("group_by", FieldId::GroupBy),
            ("timezone", FieldId::Timezone),
            ("limit", FieldId::GroupLimit),
            ("cursor", FieldId::Cursor),
            ("since", FieldId::Since),
            ("since_node_id", FieldId::SinceNode),
            ("until", FieldId::Until),
            ("thread_id", FieldId::Thread),
            ("run_id", FieldId::Run),
            ("turn_id", FieldId::Turn),
            ("include_children", FieldId::IncludeChildren),
            ("attempt_id", FieldId::Attempt),
        ],
        None,
    ),
    (
        OperationId::ModelList,
        &["model", "list"],
        &[
            ("connection", FieldId::Connection),
            ("thread_id", FieldId::Thread),
        ],
        None,
    ),
    (
        OperationId::ThreadList,
        &["thread", "list"],
        &[
            ("parent", FieldId::Parent),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
            ("query", FieldId::Query),
            ("awaiting", FieldId::Awaiting),
            ("archived", FieldId::Archived),
            ("order", FieldId::ThreadListOrder),
            ("state", FieldId::ThreadListState),
            ("tags", FieldId::Tags),
            ("cwd", FieldId::Cwd),
        ],
        None,
    ),
    (
        OperationId::ThreadGet,
        &["thread", "get"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::ThreadSize,
        &["thread", "size"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::LayerAdd,
        &["layer", "add"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::LayerList,
        &["layer", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::LayerGet,
        &["layer", "get"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::LayerRead,
        &["layer", "read"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::LayerUpdate,
        &["layer", "update"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::LayerRemove,
        &["layer", "remove"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::ThreadCreate,
        &["thread", "create"],
        &[
            ("agents", FieldId::Agents),
            ("cwd", FieldId::Cwd),
            ("connection", FieldId::Connection),
            ("model", FieldId::Model),
            ("effort", FieldId::Effort),
            ("parent_thread_id", FieldId::Parent),
        ],
        None,
    ),
    (
        OperationId::ThreadFork,
        &["thread", "fork"],
        &[
            ("thread_id", FieldId::Thread),
            ("node_id", FieldId::Node),
            ("cwd", FieldId::Cwd),
            ("agents", FieldId::Agents),
        ],
        None,
    ),
    (
        OperationId::ThreadDelete,
        &["thread", "delete"],
        &[
            ("thread_id", FieldId::Thread),
            ("descendants", FieldId::Descendants),
        ],
        None,
    ),
    (
        OperationId::ThreadDeletePreview,
        &["thread", "delete-preview"],
        &[
            ("thread_id", FieldId::Thread),
            ("descendants", FieldId::Descendants),
        ],
        None,
    ),
    (
        OperationId::ThreadPrune,
        &["thread", "prune"],
        &[
            ("thread_id", FieldId::Thread),
            ("before_node_id", FieldId::Before),
            ("dry_run", FieldId::DryRun),
        ],
        None,
    ),
    (
        OperationId::ThreadBranches,
        &["thread", "branches"],
        &[
            ("thread_id", FieldId::Thread),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::ThreadRewind,
        &["thread", "rewind"],
        &[
            ("thread_id", FieldId::Thread),
            ("node_id", FieldId::Node),
            ("exclude_node", FieldId::ExcludeNode),
            ("dry_run", FieldId::DryRun),
            ("run_id", FieldId::RecoveryRun),
        ],
        None,
    ),
    (
        OperationId::ThreadArchive,
        &["thread", "archive"],
        &[
            ("thread_ids", FieldId::Thread),
            ("descendants", FieldId::Descendants),
        ],
        None,
    ),
    (
        OperationId::ThreadUnarchive,
        &["thread", "unarchive"],
        &[
            ("thread_ids", FieldId::Thread),
            ("descendants", FieldId::Descendants),
        ],
        None,
    ),
    (
        OperationId::ThreadTag,
        &["thread", "tag"],
        &[
            ("thread_ids", FieldId::Thread),
            ("add", FieldId::AddTags),
            ("remove", FieldId::RemoveTags),
        ],
        None,
    ),
    (
        OperationId::ThreadTags,
        &["thread", "tags"],
        &[("limit", FieldId::Limit), ("cursor", FieldId::Cursor)],
        None,
    ),
    (
        OperationId::ThreadCwds,
        &["thread", "cwds"],
        &[("limit", FieldId::Limit), ("cursor", FieldId::Cursor)],
        None,
    ),
    (
        OperationId::ThreadSet,
        &["thread", "set"],
        &[
            ("thread_id", FieldId::Thread),
            ("title", FieldId::Title),
            ("cwd", FieldId::Cwd),
            ("connection", FieldId::Connection),
            ("model", FieldId::Model),
            ("effort", FieldId::Effort),
            ("auto_compact_at", FieldId::AutoCompactAt),
            (
                "auto_compact_target_percent",
                FieldId::AutoCompactTargetPercent,
            ),
            ("summary_max_chars", FieldId::SummaryMaxChars),
            ("spill", FieldId::SpillPolicy),
            ("max_tokens", FieldId::MaxTokens),
            ("parent_thread_id", FieldId::Parent),
            ("agents", FieldId::Agents),
        ],
        None,
    ),
    (
        OperationId::MessageSend,
        &["message", "send"],
        &[
            ("thread_id", FieldId::Thread),
            ("sender_label", FieldId::SenderLabel),
            ("deliver", FieldId::Deliver),
            ("resume_recovery", FieldId::ResumeRecovery),
            ("max_model_requests", FieldId::MaxModelRequests),
            ("text", FieldId::Text),
            ("text_stdin", FieldId::Text),
        ],
        None,
    ),
    (
        OperationId::MessageReply,
        &["message", "reply"],
        &[
            ("message_id", FieldId::Message),
            ("sender_label", FieldId::SenderLabel),
            ("text", FieldId::Text),
            ("text_stdin", FieldId::Text),
        ],
        None,
    ),
    (
        OperationId::MessageIgnore,
        &["message", "ignore"],
        &[("message_id", FieldId::Message)],
        None,
    ),
    (
        OperationId::MessagePending,
        &["message", "pending"],
        &[("thread_ids", FieldId::PendingThreadIds)],
        None,
    ),
    (
        OperationId::MessageRecipients,
        &["message", "recipients"],
        &[("limit", FieldId::Limit), ("cursor", FieldId::Cursor)],
        None,
    ),
    (
        OperationId::MessageList,
        &["message", "list"],
        &[
            ("awaiting", FieldId::PendingReplies),
            ("reply_state", FieldId::ReplyState),
            ("owed_by_thread_id", FieldId::OwedBy),
            ("asked_by_thread_id", FieldId::AskedBy),
            ("to", FieldId::RecipientName),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::MessageGet,
        &["message", "get"],
        &[("message_id", FieldId::Message)],
        None,
    ),
    (
        OperationId::MessageCancel,
        &["message", "cancel"],
        &[("message_ids", FieldId::Messages)],
        None,
    ),
    (
        OperationId::OperationGet,
        &["operation", "get"],
        &[("lookup_operation_id", FieldId::Operation)],
        None,
    ),
    (
        OperationId::OperationCancel,
        &["operation", "cancel"],
        &[("lookup_operation_id", FieldId::Operation)],
        None,
    ),
    (
        OperationId::RunGet,
        &["run", "get"],
        &[("run_id", FieldId::Run)],
        None,
    ),
    (
        OperationId::RunList,
        &["run", "list"],
        &[("run_ids", FieldId::RunIds)],
        None,
    ),
    (
        OperationId::RunRetry,
        &["run", "retry"],
        &[("run_id", FieldId::Run)],
        None,
    ),
    (
        OperationId::RunStop,
        &["run", "stop"],
        &[("run_id", FieldId::Run), ("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::TurnInterrupt,
        &["turn", "interrupt"],
        &[("turn_id", FieldId::Turn)],
        None,
    ),
    (
        OperationId::TurnList,
        &["turn", "list"],
        &[("turn_ids", FieldId::TurnIds)],
        None,
    ),
    (
        OperationId::TurnGet,
        &["turn", "get"],
        &[("turn_id", FieldId::Turn)],
        None,
    ),
    (
        OperationId::Wait,
        &["wait"],
        &[
            ("settlement_cursor", FieldId::SettlementCursor),
            ("conditions_json", FieldId::Conditions),
            ("timeout_ms", FieldId::Timeout),
        ],
        None,
    ),
    (
        OperationId::HistoryList,
        &["history", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("run_id", FieldId::Run),
            ("since", FieldId::Since),
            ("shell_state", FieldId::State),
            ("excerpt_chars", FieldId::ExcerptChars),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::HistoryWindow,
        &["history", "window"],
        &[
            ("thread_id", FieldId::Thread),
            ("ordinal", FieldId::Ordinal),
            ("node_id", FieldId::Node),
            ("expect_node_id", FieldId::ExpectNode),
            ("before", FieldId::ItemsBefore),
            ("after", FieldId::ItemsAfter),
            ("excerpt_chars", FieldId::ExcerptChars),
        ],
        None,
    ),
    (
        OperationId::FileRead,
        &["file", "read"],
        &[
            ("path", FieldId::Path),
            ("thread_id", FieldId::Thread),
            ("offset", FieldId::FileOffset),
            ("expect", FieldId::FileIdentity),
        ],
        None,
    ),
    (
        OperationId::HistoryRead,
        &["history", "read"],
        &[
            ("node_ids", FieldId::Node),
            ("limit_bytes", FieldId::LimitBytes),
            ("cursor", FieldId::Cursor),
            ("encoding", FieldId::Encoding),
            ("end_message_only", FieldId::EndMessageOnly),
            ("parts", FieldId::Parts),
            ("display", FieldId::Display),
            ("offset", FieldId::DisplayOffset),
            ("from_end", FieldId::DisplayFromEnd),
        ],
        None,
    ),
    (
        OperationId::HistorySearch,
        &["history", "search"],
        &[
            ("query", FieldId::Query),
            ("thread_id", FieldId::Thread),
            ("kinds", FieldId::Kinds),
            ("exclude_kinds", FieldId::ExcludeKinds),
            ("from", FieldId::From),
            ("to", FieldId::To),
            ("limit", FieldId::Limit),
        ],
        None,
    ),
    (
        OperationId::HistoryRelations,
        &["history", "relations"],
        &[
            ("node_id", FieldId::Node),
            ("relation", FieldId::Relation),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::ShellStart,
        &["shell", "start"],
        &[("command", FieldId::Text)],
        None,
    ),
    (
        OperationId::ShellGet,
        &["shell", "get"],
        &[("execution_id", FieldId::Execution)],
        None,
    ),
    (
        OperationId::ShellRead,
        &["shell", "read"],
        &[
            ("execution_id", FieldId::Execution),
            ("cursor", FieldId::Cursor),
            ("encoding", FieldId::Encoding),
            ("limit_bytes", FieldId::LimitBytes),
            ("segments", FieldId::ShellSegments),
            ("tail", FieldId::ShellTail),
        ],
        None,
    ),
    (
        OperationId::ShellWrite,
        &["shell", "write"],
        &[
            ("execution_id", FieldId::Execution),
            ("text", FieldId::Text),
            ("text_stdin", FieldId::Text),
            ("encoding", FieldId::Encoding),
        ],
        None,
    ),
    (
        OperationId::ShellBackground,
        &["shell", "background"],
        &[("execution_id", FieldId::Execution)],
        None,
    ),
    (
        OperationId::ShellEof,
        &["shell", "eof"],
        &[("execution_id", FieldId::Execution)],
        None,
    ),
    (
        OperationId::ShellStop,
        &["shell", "stop"],
        &[("execution_id", FieldId::Execution)],
        None,
    ),
    (
        OperationId::AttachmentAdd,
        &["attachment", "add"],
        &[
            ("thread_id", FieldId::Thread),
            ("paths", FieldId::Path),
            ("kind", FieldId::AttachmentKind),
        ],
        None,
    ),
    (
        OperationId::AttachmentList,
        &["attachment", "list"],
        &[
            ("thread_id", FieldId::Thread),
            ("attachment_ids", FieldId::Attachment),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::AttachmentReload,
        &["attachment", "reload"],
        &[("thread_id", FieldId::Thread)],
        None,
    ),
    (
        OperationId::AttachmentRemove,
        &["attachment", "remove"],
        &[
            ("thread_id", FieldId::Thread),
            ("attachment_id", FieldId::Attachment),
        ],
        None,
    ),
    (
        OperationId::Compact,
        &["compact"],
        &[
            ("dry_run", FieldId::DryRun),
            ("thread_id", FieldId::Thread),
            ("maximal", FieldId::CompactAction),
            ("spill", FieldId::CompactAction),
            ("summary", FieldId::CompactAction),
            ("trim", FieldId::CompactAction),
            ("omit", FieldId::CompactAction),
            ("restore", FieldId::CompactAction),
            ("from_node_id", FieldId::FromNode),
            ("to_node_id", FieldId::ToNode),
            ("max_chars", FieldId::SummaryMaxChars),
        ],
        None,
    ),
    (
        OperationId::IndexStatus,
        &["index", "status"],
        &[
            ("scope", FieldId::IndexScope),
            ("space_id", FieldId::Space),
            ("thread_ids", FieldId::Threads),
            ("source_ids", FieldId::Sources),
            ("coverage", FieldId::IndexCoverage),
            ("coverage_cursor", FieldId::IndexCoverageCursor),
        ],
        None,
    ),
    (
        OperationId::IndexPreview,
        &["index", "preview"],
        &[
            ("scope", FieldId::IndexScope),
            ("space_id", FieldId::Space),
            ("thread_ids", FieldId::Threads),
            ("source_ids", FieldId::Sources),
            ("kinds", FieldId::IndexKinds),
        ],
        None,
    ),
    (
        OperationId::IndexBackfill,
        &["index", "backfill"],
        &[
            ("scope", FieldId::IndexScope),
            ("space_id", FieldId::Space),
            ("thread_ids", FieldId::Threads),
            ("source_ids", FieldId::Sources),
            ("kinds", FieldId::IndexKinds),
        ],
        None,
    ),
    (
        OperationId::IndexRetry,
        &["index", "retry"],
        &[
            ("scope", FieldId::IndexScope),
            ("space_id", FieldId::Space),
            ("thread_ids", FieldId::Threads),
            ("source_ids", FieldId::Sources),
        ],
        None,
    ),
    (
        OperationId::IndexRebuild,
        &["index", "rebuild"],
        &[
            ("scope", FieldId::IndexScope),
            ("space_id", FieldId::Space),
            ("thread_ids", FieldId::Threads),
            ("source_ids", FieldId::Sources),
            ("kinds", FieldId::IndexKinds),
            ("dimensions", FieldId::Dimensions),
        ],
        None,
    ),
    (
        OperationId::IndexProbe,
        &["index", "probe"],
        &[("dimensions", FieldId::Dimensions)],
        None,
    ),
    (
        OperationId::IndexShrink,
        &["index", "shrink"],
        &[
            ("dry_run", FieldId::DryRun),
            ("cancel", FieldId::ShrinkCancel),
            ("revert", FieldId::ShrinkRevert),
        ],
        None,
    ),
    (
        OperationId::IndexRemove,
        &["index", "remove"],
        &[("space_id", FieldId::Space), ("dry_run", FieldId::DryRun)],
        None,
    ),
    (
        OperationId::StorageStatus,
        &["storage", "status"],
        &[("category", FieldId::Category)],
        None,
    ),
    (
        OperationId::StorageCollect,
        &["storage", "collect"],
        &[("category", FieldId::Category)],
        None,
    ),
    (
        OperationId::Exec,
        &["exec"],
        &[
            ("schema", FieldId::Schema),
            ("thread_id", FieldId::Thread),
            ("agents", FieldId::Agents),
            ("cwd", FieldId::Cwd),
            ("connection", FieldId::Connection),
            ("model", FieldId::Model),
            ("effort", FieldId::Effort),
            ("parent_thread_id", FieldId::Parent),
            ("text", FieldId::Text),
            ("text_stdin", FieldId::Text),
            ("max_repairs", FieldId::MaxRepairs),
            ("result", FieldId::ExecResult),
            ("timeout_ms", FieldId::Timeout),
            ("sender_label", FieldId::SenderLabel),
        ],
        None,
    ),
    (OperationId::ConfigInit, &["config", "init"], &[], None),
    (OperationId::ConfigCheck, &["config", "check"], &[], None),
    (
        OperationId::DocsList,
        &["docs", "list"],
        &[
            ("parent", FieldId::DocParent),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
            ("sources", FieldId::DocSources),
        ],
        None,
    ),
    (
        OperationId::DocsGet,
        &["docs", "get"],
        &[
            ("id", FieldId::Document),
            ("section", FieldId::Section),
            ("limit_bytes", FieldId::LimitBytes),
            ("cursor", FieldId::Cursor),
            ("sources", FieldId::DocSources),
        ],
        None,
    ),
    (
        OperationId::DocsSearch,
        &["docs", "search"],
        &[
            ("query", FieldId::Query),
            ("parent", FieldId::DocParent),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
            ("sources", FieldId::DocSources),
        ],
        None,
    ),
    (OperationId::RagInit, &["rag", "init"], &[], None),
    (
        OperationId::RagSourceAdd,
        &["rag", "source", "add"],
        &[
            ("path", FieldId::Path),
            ("name", FieldId::SourceName),
            ("exclude", FieldId::Excludes),
            ("clear_excludes", FieldId::ClearExcludes),
            ("portable", FieldId::RagPortable),
        ],
        None,
    ),
    (
        OperationId::RagSourceList,
        &["rag", "source", "list"],
        &[],
        None,
    ),
    (
        OperationId::RagSourceRemove,
        &["rag", "source", "remove"],
        &[("source", FieldId::Source)],
        None,
    ),
    (
        OperationId::RagIndex,
        &["rag", "index"],
        &[
            ("source", FieldId::Source),
            ("dry_run", FieldId::DryRun),
            ("mode", FieldId::SearchMode),
        ],
        None,
    ),
    (
        OperationId::RagIngest,
        &["rag", "ingest"],
        &[
            ("id", FieldId::Document),
            ("source_file", FieldId::SourceFile),
            ("kind", FieldId::IngestKind),
            ("text_file", FieldId::TextFile),
            ("text_stdin", FieldId::Text),
            ("metadata_file", FieldId::MetadataFile),
        ],
        None,
    ),
    (OperationId::RagStatus, &["rag", "status"], &[], None),
    (
        OperationId::RagInspect,
        &["rag", "inspect"],
        &[("id", FieldId::Document)],
        None,
    ),
    (
        OperationId::RagSearch,
        &["rag", "search"],
        &[
            ("query", FieldId::Query),
            ("scope", FieldId::RagScopes),
            ("shared", FieldId::RagShared),
            ("mode", FieldId::SearchMode),
            ("limit", FieldId::Limit),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::RagGet,
        &["rag", "get"],
        &[
            ("reference", FieldId::Reference),
            ("limit_bytes", FieldId::LimitBytes),
            ("cursor", FieldId::Cursor),
        ],
        None,
    ),
    (
        OperationId::AttachmentAdd,
        &["attach"],
        &[
            ("thread_id", FieldId::Thread),
            ("path", FieldId::Path),
            ("kind", FieldId::AttachmentKind),
        ],
        Some(&["attachment", "add"]),
    ),
];
pub(super) fn build() -> Vec<CliBinding> {
    let mut parser = crate::cli::Cli::command();
    parser.build();
    MEANINGS
        .iter()
        .map(|(operation, path, fields, alias_of)| {
            let mut command = &parser;
            for name in *path {
                command = command
                    .find_subcommand(name)
                    .expect("typed CLI path exists");
            }
            let arguments = fields
                .iter()
                .map(|(arg_id, field)| {
                    let arg = command
                        .get_arguments()
                        .find(|arg| arg.get_id().as_str() == *arg_id)
                        .expect("typed CLI field exists");
                    CliArgument {
                        spelling: arg
                            .get_long()
                            .map(|name| format!("--{name}"))
                            .unwrap_or_else(|| arg.get_id().to_string()),
                        field: *field,
                        takes_value: arg.get_action().takes_values(),
                        repeat: matches!(arg.get_action(), ArgAction::Append),
                        // Thread list preserves omission until the list owner applies defaults.
                        default: match (operation, field) {
                            (OperationId::ThreadList, FieldId::Limit) => Some(
                                crate::protocol::ThreadListArgs::default()
                                    .page_limit()
                                    .to_string(),
                            ),
                            (OperationId::ThreadList, FieldId::ThreadListOrder) => Some(
                                crate::cli::thread_list_order_name(
                                    crate::protocol::ThreadListArgs::default().page_order(),
                                )
                                .to_owned(),
                            ),
                            _ => arg
                                .get_default_values()
                                .first()
                                .map(|s| s.to_str().expect("CLI defaults are UTF8").to_owned()),
                        },
                        choices: arg
                            .get_possible_values()
                            .iter()
                            .map(|v| v.get_name().to_owned())
                            .collect(),
                    }
                })
                .collect();
            CliBinding {
                operation: *operation,
                path,
                arguments,
                alias_of: *alias_of,
            }
        })
        .collect()
}
